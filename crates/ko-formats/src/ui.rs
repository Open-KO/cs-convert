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
    /// The byte after the residency in node version 3 (2145 and later, Q-1846); not interpreted.
    pub version_3_byte: Option<u8>,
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
    /// Type 17, the frame bar of 2145 and later (Q-1846). It has no tail.
    FrameBar,
    /// Type 18, a Flash movie of 2145 and later (Q-1846).
    Flash {
        /// Not interpreted (0 or leftover bytes).
        uninterpreted: u32,
        /// The movie's path (`.swf`).
        movie: String,
        uv: [f32; 4],
    },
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
        if !(0..=3).contains(&version) {
            return Err(invalid("unsupported UI node version"));
        }
        if count > *nodes_left || count > r.0.len() / (MIN_NODE_BYTES + 4) {
            return Err(invalid("UI child count exceeds remaining node budget or data"));
        }
        let children = (0..count)
            .map(|index| {
                let child_kind = r.i32()?;
                if !matches!(child_kind, 0..=9 | 14..=18) {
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
            texture_residency: (version >= 2).then(|| short(r)).transpose()?,
            version_3_byte: (version == 3)
                .then(|| r.items(1, 1).map(|byte| byte[0]))
                .transpose()?,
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
            17 => Self::FrameBar,
            18 => Self::Flash {
                uninterpreted: r.u32()?,
                movie: r.string(r.0.len())?,
                uv: r.floats()?,
            },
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
            Self::FrameBar => 17,
            Self::Flash { .. } => 18,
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

#[cfg(test)]
mod tests {
    use super::*;

    fn string(bytes: &mut Vec<u8>, text: &str) {
        bytes.extend((text.len() as i32).to_le_bytes());
        bytes.extend(text.bytes());
    }

    /// One node record of `version` (51f §1.2.1): its children (each already prefixed with its type code), then
    /// `tail`.
    fn node(version: i16, id: &str, region: [i32; 4], children: &[(i32, Vec<u8>)], tail: &[u8]) -> Vec<u8> {
        let mut bytes = Vec::new();
        string(&mut bytes, "");
        bytes.extend((children.len() as i16).to_le_bytes());
        bytes.extend(version.to_le_bytes());
        for (kind, child) in children {
            bytes.extend(kind.to_le_bytes());
            bytes.extend(child);
        }
        string(&mut bytes, id);
        bytes.extend(region.into_iter().flat_map(i32::to_le_bytes));
        bytes.extend([0; 16 + 8]);
        for _ in 0..3 {
            string(&mut bytes, "");
        }
        if version >= 2 {
            bytes.extend(1_i16.to_le_bytes());
        }
        if version == 3 {
            bytes.push(1);
        }
        bytes.extend(tail);
        bytes
    }

    fn flash_tail(movie: &str) -> Vec<u8> {
        let mut tail = 7_u32.to_le_bytes().to_vec();
        string(&mut tail, movie);
        tail.extend([0.0_f32, 0.0, 1.0, 1.0].into_iter().flat_map(f32::to_le_bytes));
        tail
    }

    // 51f §1.2.1, §1.2.2 (Q-1846): node version 3 carries one byte after the residency; type 17 has no tail, type 18
    // a `u32`, the movie path and a UV rectangle. An inverted region is kept as stored.
    #[test]
    fn version_3_nodes_with_frame_bars_and_flash_movies() {
        let frame = node(3, "frame", [10, 10, 50, 20], &[], &[]);
        let flash = node(3, "movie", [60, 40, 20, 30], &[], &flash_tail("ui\\movie.swf"));
        let bytes = node(3, "base", [0, 0, 100, 100], &[(17, frame), (18, flash)], &[]);
        let layout = Layout::from_slice(&bytes).unwrap();
        let root = &layout.root;
        assert_eq!(
            (root.version, root.texture_residency, root.version_3_byte),
            (3, Some(1), Some(1))
        );
        assert_eq!(root.children[0].control, Control::FrameBar);
        assert_eq!(root.children[0].control.type_code(), 17);
        assert_eq!(
            root.children[1].control,
            Control::Flash {
                uninterpreted: 7,
                movie: "ui\\movie.swf".into(),
                uv: [0.0, 0.0, 1.0, 1.0],
            }
        );
        assert_eq!(root.children[1].control.type_code(), 18);
        assert_eq!(root.children[1].region, [60, 40, 20, 30]);
        // Earlier versions have no such byte.
        let older = Layout::from_slice(&node(2, "base", [0, 0, 1, 1], &[], &[])).unwrap();
        assert_eq!(
            (older.root.texture_residency, older.root.version_3_byte),
            (Some(1), None)
        );
    }

    // A version past 3, a type code past 18, and a version 3 record missing its byte or a Flash tail cut short are
    // refused.
    #[test]
    fn unknown_versions_and_types_and_short_version_3_records_are_refused() {
        let mut bytes = node(3, "base", [0, 0, 1, 1], &[], &[]);
        bytes[6] = 4;
        assert!(Layout::from_slice(&bytes).is_err());
        let child = node(3, "x", [0, 0, 1, 1], &[], &[]);
        assert!(Layout::from_slice(&node(3, "base", [0, 0, 1, 1], &[(19, child)], &[])).is_err());
        let mut short = node(3, "base", [0, 0, 1, 1], &[], &[]);
        short.pop();
        assert!(Layout::from_slice(&short).is_err());
        let mut tail = flash_tail("a.swf");
        tail.truncate(tail.len() - 4);
        let flash = node(3, "movie", [0, 0, 1, 1], &[], &tail);
        assert!(Layout::from_slice(&node(3, "base", [0, 0, 1, 1], &[(18, flash)], &[])).is_err());
    }
}
