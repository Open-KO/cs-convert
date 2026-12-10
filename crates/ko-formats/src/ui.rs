//! Stock UI layout files (51f §1).

use std::io::{self, Read};

use crate::{
    n3vmesh::{Reader, invalid, read_file},
    text::decode_cp949,
};

// Bound both the recursive stack and the number of allocated controls independently of file size.
const MAX_DEPTH: usize = 32;
const MAX_NODES: usize = 4096;
const MIN_NODE_BYTES: usize = 64;

/// The file omits the root type. Its caller chooses how to open it.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum RootKind {
    #[default]
    Window,
    Tooltip,
}

#[derive(Debug, PartialEq)]
pub struct Layout {
    pub root: Node,
}

#[derive(Debug, PartialEq)]
pub struct Node {
    pub name: String,
    pub version: i16,
    /// File order, which is also the stock draw order.
    pub children: Vec<Node>,
    pub id: String,
    pub region: [i32; 4],
    pub drag_rect: [i32; 4],
    pub style: u32,
    pub role_index: u32,
    pub tooltip_text: String,
    pub open_sound: String,
    pub close_sound: String,
    pub texture_residency: Option<i16>,
    pub control: Control,
}

#[derive(Debug, PartialEq)]
pub enum Control {
    Window,
    Button {
        click_rect: [i32; 4],
        hover_sound: String,
        click_sound: String,
    },
    Static {
        click_sound: String,
    },
    Progress,
    Image {
        texture: String,
        uv: [f32; 4],
        frame_rate: f32,
    },
    ScrollBar,
    Text {
        font: Option<TextFont>,
        color: u32,
        text: String,
        text_had_errors: bool,
        line_spacing: Option<i32>,
    },
    TrackBar,
    Entry {
        click_sound: String,
        typing_sound: String,
    },
    HotArea {
        kind: i32,
    },
    Tooltip {
        click_sound: String,
        omitted_tail: bool,
    },
    List {
        font: Option<ListFont>,
    },
    Tree,
    TreeNode,
}

#[derive(Debug, PartialEq, Eq)]
pub struct TextFont {
    pub face: String,
    pub point_size: u32,
    pub flags: u32,
}

#[derive(Debug, PartialEq, Eq)]
pub struct ListFont {
    pub face: String,
    pub point_size: u32,
    pub color: u32,
    pub bold: i32,
    pub italic: i32,
}

impl Layout {
    pub fn read(input: impl Read) -> io::Result<Self> {
        Self::read_as(input, RootKind::Window)
    }

    pub fn from_slice(bytes: &[u8]) -> io::Result<Self> {
        Self::from_slice_as(bytes, RootKind::Window)
    }

    pub fn read_as(input: impl Read, root_kind: RootKind) -> io::Result<Self> {
        Self::from_slice_as(&read_file(input)?, root_kind)
    }

    pub fn from_slice_as(bytes: &[u8], root_kind: RootKind) -> io::Result<Self> {
        let mut r = Reader(bytes);
        let kind = match root_kind {
            RootKind::Window => 0,
            RootKind::Tooltip => 10,
        };
        let mut nodes_left = MAX_NODES;
        let root = Node::read(&mut r, kind, 1, &mut nodes_left)?;
        r.finish()?;
        Ok(Self { root })
    }
}

impl Node {
    fn read(r: &mut Reader<'_>, kind: i32, depth: usize, nodes_left: &mut usize) -> io::Result<Self> {
        if depth > MAX_DEPTH || *nodes_left == 0 {
            return Err(invalid("UI layout exceeds the node or nesting limit"));
        }
        *nodes_left -= 1;
        let name = r.string(255)?;
        let count = usize::try_from(short(r)?).map_err(|_| invalid("negative UI child count"))?;
        let version = short(r)?;
        if !(0..=2).contains(&version) {
            return Err(invalid("unsupported UI node version"));
        }
        if count > *nodes_left || count > r.0.len() / (MIN_NODE_BYTES + 4) {
            return Err(invalid("UI child count exceeds remaining node budget or data"));
        }
        let children = (0..count)
            .map(|index| {
                let child_kind = r.i32()?;
                if !matches!(child_kind, 0..=9 | 14..=16) {
                    return Err(invalid("unsupported UI child type"));
                }
                Self::read(r, child_kind, depth + 1, nodes_left).map_err(|error| {
                    io::Error::new(
                        error.kind(),
                        format!("UI child {index} (type {child_kind}): {error}"),
                    )
                })
            })
            .collect::<io::Result<_>>()?;
        Ok(Self {
            name,
            version,
            children,
            id: r.string(r.0.len())?,
            region: rect(r)?,
            drag_rect: rect(r)?,
            style: r.u32()?,
            role_index: r.u32()?,
            tooltip_text: r.string(r.0.len())?,
            open_sound: r.string(r.0.len())?,
            close_sound: r.string(r.0.len())?,
            texture_residency: (version == 2).then(|| short(r)).transpose()?,
            control: Control::read(r, kind, version)?,
        })
    }

    pub fn preorder(&self) -> impl Iterator<Item = &Self> {
        let mut pending = vec![self];
        std::iter::from_fn(move || {
            let node = pending.pop()?;
            pending.extend(node.children.iter().rev());
            Some(node)
        })
    }
}

impl Control {
    fn read(r: &mut Reader<'_>, kind: i32, version: i16) -> io::Result<Self> {
        Ok(match kind {
            0 => Self::Window,
            1 => Self::Button {
                click_rect: rect(r)?,
                hover_sound: r.string(r.0.len())?,
                click_sound: r.string(r.0.len())?,
            },
            2 => Self::Static {
                click_sound: r.string(r.0.len())?,
            },
            3 => Self::Progress,
            4 => Self::Image {
                texture: r.string(259)?,
                uv: r.floats()?,
                frame_rate: r.floats::<1>()?[0],
            },
            5 => Self::ScrollBar,
            6 => {
                let font = face(r)?
                    .map(|face| -> io::Result<_> {
                        Ok(TextFont {
                            face,
                            point_size: r.u32()?,
                            flags: r.u32()?,
                        })
                    })
                    .transpose()?;
                let color = r.u32()?;
                let len = r.i32()?.max(0) as usize;
                // Preserve the rest of a display label when the stock bytes are malformed.
                let (text, text_had_errors) =
                    encoding_rs::EUC_KR.decode_without_bom_handling(r.items(len, 1)?);
                Self::Text {
                    font,
                    color,
                    text: text.into_owned(),
                    text_had_errors,
                    line_spacing: (version >= 1).then(|| r.i32()).transpose()?,
                }
            }
            7 => Self::TrackBar,
            8 => Self::Entry {
                click_sound: r.string(r.0.len())?,
                typing_sound: r.string(r.0.len())?,
            },
            9 => Self::HotArea { kind: r.i32()? },
            10 => Self::Tooltip {
                omitted_tail: r.0.is_empty(),
                click_sound: if r.0.is_empty() {
                    String::new()
                } else {
                    r.string(r.0.len())?
                },
            },
            14 => Self::List {
                font: face(r)?
                    .map(|face| -> io::Result<_> {
                        Ok(ListFont {
                            face,
                            point_size: r.u32()?,
                            color: r.u32()?,
                            bold: r.i32()?,
                            italic: r.i32()?,
                        })
                    })
                    .transpose()?,
            },
            15 => Self::Tree,
            16 => Self::TreeNode,
            _ => return Err(invalid("unsupported UI control type")),
        })
    }

    pub fn type_code(&self) -> i32 {
        match self {
            Self::Window => 0,
            Self::Button { .. } => 1,
            Self::Static { .. } => 2,
            Self::Progress => 3,
            Self::Image { .. } => 4,
            Self::ScrollBar => 5,
            Self::Text { .. } => 6,
            Self::TrackBar => 7,
            Self::Entry { .. } => 8,
            Self::HotArea { .. } => 9,
            Self::Tooltip { .. } => 10,
            Self::List { .. } => 14,
            Self::Tree => 15,
            Self::TreeNode => 16,
        }
    }
}

fn short(r: &mut Reader<'_>) -> io::Result<i16> {
    let mut bytes = [0; 2];
    bytes.copy_from_slice(r.items(1, 2)?);
    Ok(i16::from_le_bytes(bytes))
}

fn rect(r: &mut Reader<'_>) -> io::Result<[i32; 4]> {
    Ok([r.i32()?, r.i32()?, r.i32()?, r.i32()?])
}

fn face(r: &mut Reader<'_>) -> io::Result<Option<String>> {
    let len = r.i32()?.max(0) as usize;
    if len == 0 {
        return Ok(None);
    }
    let bytes = r.items(len, 1)?;
    // MAP-124: the MingLiU family name is the documented Big5 exception.
    if let Some(name) = encoding_rs::BIG5.decode_without_bom_handling_and_without_replacement(bytes)
        && name == "細明體"
    {
        return Ok(Some(name.into_owned()));
    }
    decode_cp949(bytes)
        .map(|name| Some(name.into_owned()))
        .map_err(|error| io::Error::new(io::ErrorKind::InvalidData, error))
}
