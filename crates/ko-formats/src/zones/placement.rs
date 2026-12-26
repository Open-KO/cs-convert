use std::{io, ops::Range};

use crate::{
    n3shape::{Material, Part, Placement, Shape},
    n3vmesh::{Reader, invalid},
    text::decode_cp949,
};

use super::{Layout, binary::*};

/// 51d §3.3 (Q-2297): a later client's version 1 placement stores its object count XOR this (51c §2.8's constant);
/// its version 2 extra collision stores the last check name's length so.
const MASK: u32 = crate::terrain::LATER_COUNT_MASK;

/// A masked reading of a file whose version has no masked counts: the plain reading's fault stands.
fn not_masked() -> io::Error {
    io::Error::new(io::ErrorKind::Unsupported, "no masked counts in this version")
}

/// The plain reading, else, for a version that may mask counts, the masked one (whose fault then stands).
fn plain_then_masked<T>(read: impl Fn(u32) -> io::Result<T>) -> io::Result<T> {
    read(0).or_else(|plain| {
        read(MASK).map_err(|masked| {
            if masked.kind() == io::ErrorKind::Unsupported {
                plain
            } else {
                masked
            }
        })
    })
}

#[derive(Debug, PartialEq)]
pub struct CheckNames {
    pub first: String,
    pub second: Option<String>,
    pub last: String,
}

impl CheckNames {
    pub fn matches(&self, name: &str) -> bool {
        [
            &self.first,
            self.second.as_ref().unwrap_or(&self.first),
            &self.last,
        ]
        .into_iter()
        .all(|check| {
            check
                .chars()
                .flat_map(char::to_lowercase)
                .eq(name.chars().flat_map(char::to_lowercase))
        })
    }
}

#[derive(Debug, PartialEq)]
pub enum MapHeader<V> {
    Current { version: V, names: CheckNames },
    Legacy { name: String },
}

impl<V> MapHeader<V> {
    pub fn layout(&self) -> Layout {
        match self {
            Self::Current { .. } => Layout::Current,
            Self::Legacy { .. } => Layout::Legacy,
        }
    }
}

#[derive(Debug, PartialEq)]
pub struct Grid<C> {
    pub size: [f32; 2],
    pub columns: usize,
    pub rows: usize,
    /// Main cells in z-major order. Missing cells have no record body.
    pub cells: Vec<Option<Box<C>>>,
    /// Three consecutive vertices per face, in file order.
    pub vertices: Vec<[f32; 3]>,
}

pub type SubCells = [Vec<[u32; 3]>; 16];

#[derive(Debug, PartialEq)]
pub struct MainCell {
    pub cell_type: i32,
    pub objects: Vec<u16>,
    pub faces: SubCells,
}

#[derive(Debug, PartialEq)]
pub struct ExtraCell {
    pub cell_type: i32,
    pub version: i16,
    pub faces: Option<SubCells>,
}

#[derive(Debug, PartialEq)]
pub struct PlacedObject {
    pub kind: u32,
    pub shape: Shape,
    /// Offset range of the complete embedded shape in the original placement input.
    pub shape_bytes: Range<usize>,
}

impl PlacedObject {
    pub fn movable(&self) -> bool {
        self.kind & 0x1000 != 0
    }
}

#[derive(Debug, PartialEq)]
pub struct ObjectPlacement {
    pub header: MapHeader<i32>,
    pub grid: Option<Grid<MainCell>>,
    pub objects: Vec<PlacedObject>,
}

#[derive(Debug, PartialEq)]
pub struct ExtraCollision {
    pub header: MapHeader<i16>,
    pub inner_version: Option<i16>,
    pub grid: Option<Grid<ExtraCell>>,
    pub ordinary_face_count: Option<usize>,
}

impl ObjectPlacement {
    pub fn from_slice(bytes: &[u8]) -> io::Result<Self> {
        match Self::read_layout(bytes, Layout::Current) {
            Ok(value) => Ok(value),
            Err(current) if legacy_name(bytes, 4) && bytes.starts_with(&1_i32.to_le_bytes()) => {
                Self::read_layout(bytes, Layout::Legacy).map_err(|legacy| layout_error(current, legacy))
            }
            // The 1.097 client's placements are headerless: read whole that way, or the current layout's error.
            Err(current) => Self::read_headerless(bytes).map_err(|_| current),
        }
    }

    pub fn read_layout(bytes: &[u8], layout: Layout) -> io::Result<Self> {
        plain_then_masked(|mask| Self::read(bytes, layout, true, mask))
    }

    /// One headerless placement: 51d §3.4's legacy layout without its marker and map name, which the 1.097 client
    /// ships. It reads as a legacy placement with an empty map name.
    pub fn read_headerless(bytes: &[u8]) -> io::Result<Self> {
        Self::read(bytes, Layout::Legacy, false, 0)
    }

    /// `mask`: 0, or `MASK` for a current-layout version 1 file's object count.
    fn read(bytes: &[u8], layout: Layout, headed: bool, mask: u32) -> io::Result<Self> {
        let mut r = reader(bytes)?;
        let (first, version) = match layout {
            Layout::Current => (check_name(&mut r, 0)?, r.i32()?),
            Layout::Legacy if !headed => (String::new(), 0),
            Layout::Legacy => {
                if r.i32()? != 1 {
                    return Err(invalid("invalid legacy placement marker"));
                }
                (r.string(255)?, 0)
            }
        };
        if mask != 0 && (layout != Layout::Current || version != 1) {
            return Err(not_masked());
        }
        let mut second = None;
        let (grid, objects) = if version >= 0 {
            let grid = grid(&mut r, |r, cell_type, vertices| {
                let count = r.count()?;
                let objects = r
                    .items(count, 2)?
                    .as_chunks::<2>()
                    .0
                    .iter()
                    .copied()
                    .map(u16::from_le_bytes)
                    .collect();
                Ok(MainCell {
                    cell_type,
                    objects,
                    faces: sub_cells(r, vertices)?,
                })
            })?;
            let count = masked_count(&mut r, mask)?;
            let mut index = 0;
            let objects = records(&mut r, count, 92, |r| {
                if layout == Layout::Current && index == count / 2 {
                    second = Some(check_name(r, 1)?);
                }
                index += 1;
                let kind = r.u32()?;
                let start = bytes.len() - r.0.len();
                let shape = shape(r)?;
                let end = bytes.len() - r.0.len();
                Ok(PlacedObject {
                    kind,
                    shape,
                    shape_bytes: start..end,
                })
            })?;
            if grid
                .cells
                .iter()
                .flatten()
                .flat_map(|cell| &cell.objects)
                .any(|&index| usize::from(index) >= count)
            {
                return Err(invalid("zone object index out of range"));
            }
            (Some(grid), objects)
        } else {
            (None, Vec::new())
        };
        let header = match layout {
            Layout::Current => MapHeader::Current {
                version,
                names: CheckNames {
                    first,
                    second,
                    last: masked_check_name(&mut r, 2, mask)?,
                },
            },
            Layout::Legacy => MapHeader::Legacy { name: first },
        };
        r.finish()?;
        Ok(Self {
            header,
            grid,
            objects,
        })
    }
}

impl ExtraCollision {
    pub fn from_slice(bytes: &[u8]) -> io::Result<Self> {
        match Self::read_layout(bytes, Layout::Current) {
            Ok(value) => Ok(value),
            Err(current) if legacy_name(bytes, 2) && bytes.starts_with(&1_i16.to_le_bytes()) => {
                Self::read_layout(bytes, Layout::Legacy).map_err(|legacy| layout_error(current, legacy))
            }
            Err(error) => Err(error),
        }
    }

    pub fn read_layout(bytes: &[u8], layout: Layout) -> io::Result<Self> {
        plain_then_masked(|mask| Self::read(bytes, layout, mask))
    }

    /// `mask`: 0, or `MASK` for a current-layout version 2 file's last check name length.
    fn read(bytes: &[u8], layout: Layout, mask: u32) -> io::Result<Self> {
        let mut r = reader(bytes)?;
        let (first, version) = match layout {
            Layout::Current => (check_name(&mut r, 0)?, field(&mut r, i16::from_le_bytes)?),
            Layout::Legacy => {
                let version = field(&mut r, i16::from_le_bytes)?;
                // 51d §4.3 gives 1. Version 0 (one 1.298 file) has no ordinary face count, as in 4.2.
                if !matches!(version, 0 | 1) {
                    return Err(invalid("invalid legacy extra collision marker"));
                }
                (r.string(255)?, version)
            }
        };
        let (inner_version, grid) = if version >= 0 {
            let inner_version = field(&mut r, i16::from_le_bytes)?;
            let grid = grid(&mut r, |r, cell_type, vertices| {
                let version = field(r, i16::from_le_bytes)?;
                let faces = (version >= 0).then(|| sub_cells(r, vertices)).transpose()?;
                Ok(ExtraCell {
                    cell_type,
                    version,
                    faces,
                })
            })?;
            (Some(inner_version), Some(grid))
        } else {
            (None, None)
        };
        let second = (layout == Layout::Current)
            .then(|| check_name(&mut r, 1))
            .transpose()?;
        if mask != 0 && (layout != Layout::Current || version != 2) {
            return Err(not_masked());
        }
        let ordinary_face_count = (version >= 1).then(|| r.count()).transpose()?;
        let header = match layout {
            Layout::Current => MapHeader::Current {
                version,
                names: CheckNames {
                    first,
                    second,
                    last: masked_check_name(&mut r, 2, mask)?,
                },
            },
            Layout::Legacy => MapHeader::Legacy { name: first },
        };
        r.finish()?;
        Ok(Self {
            header,
            inner_version,
            grid,
            ordinary_face_count,
        })
    }
}

fn grid<C>(
    r: &mut Reader<'_>,
    mut body: impl FnMut(&mut Reader<'_>, i32, usize) -> io::Result<C>,
) -> io::Result<Grid<C>> {
    let size = r.floats()?;
    if size.iter().any(|&extent| extent > 4096.0) {
        return Err(invalid("zone grid exceeds 256 main cells per axis"));
    }
    let [columns, rows] = size.map(|extent| (f64::from(extent) / 16.0).ceil() as usize);
    let vertex_count = r
        .count()?
        .checked_mul(3)
        .ok_or_else(|| invalid("zone face count overflow"))?;
    let vertices = r.floats_array(vertex_count)?;
    let cells = records(r, columns * rows, 4, |r| match r.i32()? {
        0 => Ok(None),
        cell_type => body(r, cell_type, vertex_count).map(|cell| Some(Box::new(cell))),
    })?;
    Ok(Grid {
        size,
        columns,
        rows,
        cells,
        vertices,
    })
}

fn sub_cells(r: &mut Reader<'_>, vertices: usize) -> io::Result<SubCells> {
    let mut cells = std::array::from_fn(|_| Vec::new());
    for cell in &mut cells {
        let count = r.count()?;
        let bytes = r.items(count, 12)?;
        for face in bytes.as_chunks::<12>().0 {
            let indices = face.as_chunks::<4>().0;
            let triangle = [
                u32::from_le_bytes(indices[0]),
                u32::from_le_bytes(indices[1]),
                u32::from_le_bytes(indices[2]),
            ];
            if triangle.iter().any(|&index| index as usize >= vertices) {
                return Err(invalid("zone collision vertex index out of range"));
            }
            cell.push(triangle);
        }
    }
    Ok(cells)
}

fn legacy_name(bytes: &[u8], offset: usize) -> bool {
    let Some((length, rest)) = bytes.get(offset..).and_then(|tail| tail.split_first_chunk::<4>()) else {
        return false;
    };
    let len = i32::from_le_bytes(*length);
    (1..=255).contains(&len)
        && rest
            .get(..len as usize)
            .is_some_and(|name| !name.contains(&0) && decode_cp949(name).is_ok())
}

pub(super) fn layout_error(current: io::Error, legacy: io::Error) -> io::Error {
    io::Error::new(
        io::ErrorKind::InvalidData,
        format!("current layout: {current}; legacy layout: {legacy}"),
    )
}

fn masked_count(r: &mut Reader<'_>, mask: u32) -> io::Result<usize> {
    (r.u32()? ^ mask)
        .cast_signed()
        .try_into()
        .map_err(|_| invalid("negative stock element count"))
}

fn check_name(r: &mut Reader<'_>, kind: usize) -> io::Result<String> {
    masked_check_name(r, kind, 0)
}

/// A check name whose length is stored XOR `mask` (0 for a plain one).
fn masked_check_name(r: &mut Reader<'_>, kind: usize, mask: u32) -> io::Result<String> {
    let len = (r.u32()? ^ mask).cast_signed().max(0) as usize;
    if len > 255 {
        return Err(invalid("zone check name exceeds the reader length limit"));
    }
    let (mut key, multiplier, addend) = [
        (0x0816_u16, 0x6081, 0x1608),
        (0x1608, 0x0816, 0x6081),
        (0x6081, 0x1608, 0x0816),
    ][kind];
    let mut plain = [0; 255];
    for (&stored, output) in r.items(len, 1)?.iter().zip(&mut plain) {
        *output = stored ^ (key >> 8) as u8;
        key = key
            .wrapping_add(u16::from(stored))
            .wrapping_mul(multiplier)
            .wrapping_add(addend);
    }
    decode_cp949(&plain[..len])
        .map(|s| s.into_owned())
        .map_err(|error| io::Error::new(io::ErrorKind::InvalidData, error))
}

fn shape(r: &mut Reader<'_>) -> io::Result<Shape> {
    let transform = transform(r)?;
    let collision_mesh = r.string(511)?;
    let climb_mesh = r.string(511)?;
    let count = r.count()?;
    let parts = records(r, count, 116, |r| {
        let pivot = r.floats()?;
        let mesh = r.string(255)?;
        let material = Material::from_slice(r.items(1, Material::BYTE_LEN)?)
            .map_err(|error| io::Error::new(io::ErrorKind::InvalidData, error))?;
        let count = r.count()?;
        let [texture_fps] = r.floats()?;
        let textures = records(r, count, 4, |r| r.string(255))?;
        Ok(Part {
            pivot,
            mesh,
            material,
            texture_fps,
            textures,
        })
    })?;
    let placement = Placement {
        affiliation: r.i32()?,
        event_id: r.i32()?,
        event_type: r.i32()?,
        npc_id: r.i32()?,
        npc_state: r.i32()?,
        fields_present: 5,
    };
    Ok(Shape {
        transform,
        collision_mesh,
        climb_mesh,
        parts,
        placement,
    })
}
