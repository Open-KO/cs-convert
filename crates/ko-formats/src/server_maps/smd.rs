//! Stock server map file reader (`.smd`, 51k §2.2 and §2.5, SVD-116).
//!
//! All coordinates and values are kept in stock coordinates with no conversion.

use std::{error, fmt};

use crate::text::decode_cp949;

/// Maximum accepted `.smd` file size (64 MiB).
pub const MAX_BYTES: usize = 64 * 1024 * 1024;
/// Upper bound on vertices per side (`n`). Stock files use up to 513.
const MAX_GRID_SIZE: usize = 4097;
/// Upper bound on 16 m collision cells per axis. Stock files use up to 128.
const MAX_CELL_AXIS: f64 = 4096.0;
const OBJECT_RECORD_BYTES: usize = 24;
const RESPAWN_AREA_BYTES: usize = 20;
const WARP_RECORD_BYTES: usize = 320;
const WARP_NAME_BYTES: usize = 32;
const WARP_ANNOUNCEMENT_BYTES: usize = 256;

/// 4 × 4 sub-cells of 4 m within one 16 m collision cell (`z` outer, `x` inner).
/// Each triangle stores three vertex indices into [`CollisionMesh::vertices`].
pub type SubCells = [Vec<[u32; 3]>; 16];

/// Parsed stock server map (`.smd`, 51k §2.2) in stock coordinates.
#[derive(Clone, Debug, PartialEq)]
pub struct Smd {
    /// Vertices per side (`n`, 51k §2.2.1).
    pub grid_size: usize,
    /// Metres between adjacent vertices (51k §2.2.1; stock files use `4.0`).
    pub grid_unit: f32,
    /// Terrain heights in metres, stored z-major (`vz * grid_size + vx`, 51k §2.2.2).
    pub heights: Vec<f32>,
    /// Map width along `x` in metres (51k §2.2.3).
    pub map_width: f32,
    /// Map length along `z` in metres (51k §2.2.3).
    pub map_length: f32,
    /// Collision faces and 16 m spatial cell grid (51k §2.2.4, §2.2.5).
    pub collision: CollisionMesh,
    /// Interactive zone objects in file order (51k §2.2.6).
    pub objects: Vec<MapObject>,
    /// Walkability and zone-event grid, stored x-major (`tx * grid_size + tz`, 51k §2.2.7).
    pub tiles: Vec<i16>,
    /// Respawn areas in file order (51k §2.2.8).
    pub respawn_areas: Vec<RespawnArea>,
    /// Warp list records in file order (51k §2.2.9).
    pub warps: Vec<Warp>,
    /// Fields replaced with empty text, in record order.
    pub warp_text_warnings: Vec<WarpTextWarning>,
    /// Collision vertices with a non-finite coordinate, kept as read (51k §2.2.4).
    pub non_finite_collision_vertices: usize,
}

/// An undecodable warp text field, with a zero-based record index.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub struct WarpTextWarning {
    pub warp_index: usize,
    pub field: &'static str,
}

impl fmt::Display for WarpTextWarning {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(
            f,
            "warp record {} field '{}': invalid CP949 text; using empty text",
            self.warp_index, self.field
        )
    }
}

impl Smd {
    /// Parse and validate one `.smd` file from a byte slice.
    pub fn from_slice(bytes: &[u8]) -> Result<Self, SmdError> {
        read_smd(bytes)
    }

    /// Terrain vertex height at `(vx, vz)` (`z`-major: `vz * n + vx`, 51k §2.2.2).
    pub fn height(&self, vx: usize, vz: usize) -> Option<f32> {
        (vx < self.grid_size && vz < self.grid_size).then(|| self.heights[vz * self.grid_size + vx])
    }

    /// Walkability / event tile at `(tx, tz)` (`x`-major: `tx * n + tz`, 51k §2.2.7).
    pub fn tile(&self, tx: usize, tz: usize) -> Option<i16> {
        (tx < self.grid_size && tz < self.grid_size).then(|| self.tiles[tx * self.grid_size + tz])
    }

    /// Expected map extent `(n - 1) * unit` (51k §2.2.3).
    pub fn expected_extent(&self) -> f32 {
        (self.grid_size.saturating_sub(1) as f32) * self.grid_unit
    }
}

/// Collision faces and 16 m spatial cell grid (51k §2.2.4, §2.2.5).
#[derive(Clone, Debug, PartialEq)]
pub struct CollisionMesh {
    /// Three consecutive world-space vertices `(x, y, z)` per face (`len == 3 * face_count`).
    pub vertices: Vec<[f32; 3]>,
    /// Number of 16 m cells along `x`: `ceil(map_width / 16)`.
    pub columns: usize,
    /// Number of 16 m cells along `z`: `ceil(map_length / 16)`.
    pub rows: usize,
    /// 16 m cells in z-major order (`cell_z * columns + cell_x`). `None` when present flag is 0.
    pub cells: Vec<Option<Box<CollisionCell>>>,
}

impl CollisionMesh {
    /// Number of collision triangles (`vertices.len() / 3`).
    pub fn face_count(&self) -> usize {
        self.vertices.len() / 3
    }

    /// Look up the 16 m collision cell at `(cell_x, cell_z)`.
    pub fn cell(&self, cell_x: usize, cell_z: usize) -> Option<&CollisionCell> {
        (cell_x < self.columns && cell_z < self.rows)
            .then(|| self.cells[cell_z * self.columns + cell_x].as_deref())
            .flatten()
    }
}

/// Non-empty 16 m collision cell (51k §2.2.5).
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct CollisionCell {
    /// Non-zero present flag stored in the file (stock files use `1` and `2`).
    pub present_flag: i32,
    /// Placed object shape ids touching this cell.
    pub shape_ids: Vec<u16>,
    /// 4 × 4 sub-cells of 4 m (`z` outer, `x` inner).
    pub sub_cells: SubCells,
}

/// Interactive object record (24 bytes, 51k §2.2.6).
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct MapObject {
    pub nation: i32,
    pub index: i16,
    pub kind: i16,
    pub controlled_number: i16,
    pub status: i16,
    pub x: f32,
    pub y: f32,
    pub z: f32,
}

impl MapObject {
    /// World-space position `[x, y, z]` in metres.
    pub fn position(&self) -> [f32; 3] {
        [self.x, self.y, self.z]
    }
}

/// Respawn area record (20 bytes, 51k §2.2.8).
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct RespawnArea {
    pub x: f32,
    pub y: f32,
    pub z: f32,
    /// Depth along `z` in metres.
    pub depth: f32,
    /// Width along `x` in metres.
    pub width: f32,
}

impl RespawnArea {
    /// World-space origin `[x, y, z]` in metres.
    pub fn position(&self) -> [f32; 3] {
        [self.x, self.y, self.z]
    }
}

/// Warp list record (320 bytes, 51k §2.2.9).
#[derive(Clone, Debug, PartialEq)]
pub struct Warp {
    pub id: i16,
    pub name: String,
    pub announcement: String,
    /// The name field's bytes before its first zero, as stored (52 `[[warp]]`, Q-2288).
    pub name_bytes: Vec<u8>,
    /// The announcement field's bytes before its first zero, as stored.
    pub announcement_bytes: Vec<u8>,
    pub price: u32,
    pub destination_zone: i16,
    pub x: f32,
    pub y: f32,
    pub z: f32,
    pub radius: f32,
    pub nation: i16,
}

impl Warp {
    /// Warp group (`id / 10`, truncating toward zero, 51k §2.2.9).
    pub fn group(&self) -> i16 {
        self.id / 10
    }

    /// Destination world position `[x, y, z]` in metres.
    pub fn destination(&self) -> [f32; 3] {
        [self.x, self.y, self.z]
    }
}

/// 51k §2.5 / SVD-116 validation failure reason for `.smd` files.
#[derive(Clone, Debug, PartialEq)]
pub enum SmdCheckError {
    /// Map width or length does not equal `(grid_size - 1) * grid_unit`.
    ExtentMismatch { width: f32, length: f32, expected: f32 },
    /// A sub-cell face vertex index is `>= 3 * face_count`.
    FaceIndexOutOfRange {
        cell_x: usize,
        cell_z: usize,
        sub_x: usize,
        sub_z: usize,
        index: u32,
        vertex_count: usize,
    },
    /// A warp record text field (`name` or `announcement`) lacks a NUL terminator.
    UnterminatedText { warp_index: usize, field: &'static str },
    /// Unconsumed bytes remain after the warp list.
    TrailingBytes { count: usize, offset: usize },
}

impl fmt::Display for SmdCheckError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::ExtentMismatch {
                width,
                length,
                expected,
            } => write!(
                f,
                "map extent ({width}, {length}) does not equal (n - 1) * unit ({expected})"
            ),
            Self::FaceIndexOutOfRange {
                cell_x,
                cell_z,
                sub_x,
                sub_z,
                index,
                vertex_count,
            } => write!(
                f,
                "collision face vertex index {index} out of range (vertex count {vertex_count}) in cell ({cell_x}, {cell_z}) sub-cell ({sub_x}, {sub_z})"
            ),
            Self::UnterminatedText { warp_index, field } => {
                write!(
                    f,
                    "warp record {warp_index} field '{field}' is not NUL-terminated"
                )
            }
            Self::TrailingBytes { count, offset } => {
                write!(f, "{count} trailing bytes at offset {offset}")
            }
        }
    }
}

impl error::Error for SmdCheckError {}

/// Errors returned by [`read_smd`].
#[derive(Clone, Debug, PartialEq)]
pub enum SmdError {
    InputTooLarge {
        len: usize,
        limit: usize,
    },
    Truncated {
        offset: usize,
        field: &'static str,
    },
    InvalidGridSize {
        grid_size: i32,
    },
    InvalidGridUnit {
        grid_unit: f32,
    },
    NonFiniteFloat {
        offset: usize,
        field: &'static str,
    },
    NegativeCount {
        offset: usize,
        field: &'static str,
        value: i32,
    },
    CountExceedsRemaining {
        offset: usize,
        field: &'static str,
        count: usize,
        remaining: usize,
    },
    CheckFailed(SmdCheckError),
}

impl fmt::Display for SmdError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::InputTooLarge { len, limit } => {
                write!(f, "SMD input size {len} exceeds limit {limit}")
            }
            Self::Truncated { offset, field } => {
                write!(f, "truncated {field} at byte {offset}")
            }
            Self::InvalidGridSize { grid_size } => {
                write!(f, "invalid SMD grid size {grid_size}")
            }
            Self::InvalidGridUnit { grid_unit } => {
                write!(f, "invalid SMD grid unit {grid_unit}")
            }
            Self::NonFiniteFloat { offset, field } => {
                write!(f, "non-finite float in {field} at byte {offset}")
            }
            Self::NegativeCount { offset, field, value } => {
                write!(f, "negative {field} ({value}) at byte {offset}")
            }
            Self::CountExceedsRemaining {
                offset,
                field,
                count,
                remaining,
            } => write!(
                f,
                "{field} count {count} exceeds remaining {remaining} bytes at byte {offset}"
            ),
            Self::CheckFailed(check) => write!(f, "SMD check failed: {check}"),
        }
    }
}

impl error::Error for SmdError {
    fn source(&self) -> Option<&(dyn error::Error + 'static)> {
        match self {
            Self::CheckFailed(check) => Some(check),
            _ => None,
        }
    }
}

/// Run the structural 51k §2.5 checks that apply to an already-parsed [`Smd`]
/// (extent consistency and sub-cell face vertex index bounds).
///
/// [`read_smd`] runs all four §2.5 checks (including NUL-terminated warp text and
/// no trailing bytes) during parsing and returns [`SmdError::CheckFailed`] on any failure.
pub fn check_smd(smd: &Smd) -> Vec<SmdCheckError> {
    let mut errors = Vec::new();
    let expected = smd.expected_extent();
    if !expected.is_finite() || smd.map_width != expected || smd.map_length != expected {
        errors.push(SmdCheckError::ExtentMismatch {
            width: smd.map_width,
            length: smd.map_length,
            expected,
        });
    }
    let vertex_count = smd.collision.vertices.len();
    for (cell_index, cell) in smd.collision.cells.iter().enumerate() {
        let Some(cell) = cell.as_deref() else {
            continue;
        };
        let cell_z = cell_index.checked_div(smd.collision.columns).unwrap_or(0);
        let cell_x = cell_index.checked_rem(smd.collision.columns).unwrap_or(0);
        for (sub_index, faces) in cell.sub_cells.iter().enumerate() {
            let sub_z = sub_index / 4;
            let sub_x = sub_index % 4;
            for triangle in faces {
                for &index in triangle {
                    if index as usize >= vertex_count {
                        errors.push(SmdCheckError::FaceIndexOutOfRange {
                            cell_x,
                            cell_z,
                            sub_x,
                            sub_z,
                            index,
                            vertex_count,
                        });
                    }
                }
            }
        }
    }
    errors
}

/// Parse and check a stock `.smd` file (51k §2.2, §2.5, SVD-116).
pub fn read_smd(bytes: &[u8]) -> Result<Smd, SmdError> {
    if bytes.len() > MAX_BYTES {
        return Err(SmdError::InputTooLarge {
            len: bytes.len(),
            limit: MAX_BYTES,
        });
    }
    let mut r = Cursor::new(bytes);

    // 2.2.1 Terrain header
    let grid_size_i32 = r.i32("grid size")?;
    if grid_size_i32 < 1 {
        return Err(SmdError::InvalidGridSize {
            grid_size: grid_size_i32,
        });
    }
    let grid_size = grid_size_i32 as usize;
    let grid_unit = r.f32_raw("grid unit")?;
    if !grid_unit.is_finite() || grid_unit <= 0.0 {
        return Err(SmdError::InvalidGridUnit { grid_unit });
    }
    let expected_extent = ((grid_size - 1) as f32) * grid_unit;
    if !expected_extent.is_finite() {
        return Err(SmdError::InvalidGridUnit { grid_unit });
    }

    // 2.2.2 Heights (f32 * n * n, z-major)
    let grid_cells = grid_size
        .checked_mul(grid_size)
        .ok_or(SmdError::CountExceedsRemaining {
            offset: r.offset,
            field: "heights",
            count: grid_size,
            remaining: r.remaining(),
        })?;
    r.ensure_items(grid_cells, 4, "heights")?;
    if grid_size > MAX_GRID_SIZE {
        return Err(SmdError::InvalidGridSize {
            grid_size: grid_size_i32,
        });
    }
    let mut heights = Vec::with_capacity(grid_cells);
    for _ in 0..grid_cells {
        heights.push(r.f32("height")?);
    }

    // 2.2.3 Map extent
    let map_width = r.f32("map width")?;
    let map_length = r.f32("map length")?;
    if map_width != expected_extent || map_length != expected_extent {
        return Err(SmdError::CheckFailed(SmdCheckError::ExtentMismatch {
            width: map_width,
            length: map_length,
            expected: expected_extent,
        }));
    }

    // 2.2.4 Collision faces
    let face_count = r.count("collision face count")?;
    let vertex_count = face_count.checked_mul(3).ok_or(SmdError::CountExceedsRemaining {
        offset: r.offset,
        field: "collision face vertices",
        count: face_count,
        remaining: r.remaining(),
    })?;
    r.ensure_items(vertex_count, 12, "collision face vertices")?;
    // 51k §2.5 parses every stock file, and MAP-144/MAP-264 convert no collision faces: keep a non-finite vertex
    // coordinate as read and count it, rather than refusing the file.
    let mut vertices = Vec::with_capacity(vertex_count);
    let mut non_finite_collision_vertices = 0;
    for _ in 0..vertex_count {
        let vertex = [
            r.f32_raw("collision vertex x")?,
            r.f32_raw("collision vertex y")?,
            r.f32_raw("collision vertex z")?,
        ];
        if vertex.iter().any(|value| !value.is_finite()) {
            non_finite_collision_vertices += 1;
        }
        vertices.push(vertex);
    }

    // 2.2.5 Collision cell grid (16 m cells, z outer, x inner)
    let cols_f = (f64::from(map_width) / 16.0).ceil();
    let rows_f = (f64::from(map_length) / 16.0).ceil();
    if cols_f > MAX_CELL_AXIS || rows_f > MAX_CELL_AXIS {
        return Err(SmdError::CountExceedsRemaining {
            offset: r.offset,
            field: "collision cell grid",
            count: usize::MAX,
            remaining: r.remaining(),
        });
    }
    let columns = cols_f as usize;
    let rows = rows_f as usize;
    let cell_count = columns.checked_mul(rows).ok_or(SmdError::CountExceedsRemaining {
        offset: r.offset,
        field: "collision cell grid",
        count: columns,
        remaining: r.remaining(),
    })?;
    r.ensure_items(cell_count, 4, "collision cell grid")?;
    let mut cells = Vec::with_capacity(cell_count);
    for cell_z in 0..rows {
        for cell_x in 0..columns {
            let present_flag = r.i32("collision cell present flag")?;
            if present_flag == 0 {
                cells.push(None);
                continue;
            }
            let shape_count = r.count("collision cell shape count")?;
            r.ensure_items(shape_count, 2, "collision cell shape ids")?;
            let mut shape_ids = Vec::with_capacity(shape_count);
            for _ in 0..shape_count {
                shape_ids.push(r.u16("collision cell shape id")?);
            }
            let mut sub_cells: SubCells = std::array::from_fn(|_| Vec::new());
            for (sub_index, sub_cell) in sub_cells.iter_mut().enumerate() {
                let sub_z = sub_index / 4;
                let sub_x = sub_index % 4;
                let sub_face_count = r.count("sub-cell face count")?;
                r.ensure_items(sub_face_count, 12, "sub-cell face indices")?;
                sub_cell.reserve_exact(sub_face_count);
                for _ in 0..sub_face_count {
                    let triangle = [
                        r.u32("sub-cell vertex index")?,
                        r.u32("sub-cell vertex index")?,
                        r.u32("sub-cell vertex index")?,
                    ];
                    for index in triangle {
                        if index as usize >= vertex_count {
                            return Err(SmdError::CheckFailed(SmdCheckError::FaceIndexOutOfRange {
                                cell_x,
                                cell_z,
                                sub_x,
                                sub_z,
                                index,
                                vertex_count,
                            }));
                        }
                    }
                    sub_cell.push(triangle);
                }
            }
            cells.push(Some(Box::new(CollisionCell {
                present_flag,
                shape_ids,
                sub_cells,
            })));
        }
    }

    // 2.2.6 Objects
    let object_count = r.count("object count")?;
    r.ensure_items(object_count, OBJECT_RECORD_BYTES, "object records")?;
    let mut objects = Vec::with_capacity(object_count);
    for _ in 0..object_count {
        objects.push(MapObject {
            nation: r.i32("object nation")?,
            index: r.i16("object index")?,
            kind: r.i16("object kind")?,
            controlled_number: r.i16("object controlled number")?,
            status: r.i16("object status")?,
            x: r.f32("object x")?,
            y: r.f32("object y")?,
            z: r.f32("object z")?,
        });
    }

    // 2.2.7 Walkability and event grid (i16 * n * n, x-major)
    r.ensure_items(grid_cells, 2, "tile grid")?;
    let mut tiles = Vec::with_capacity(grid_cells);
    for _ in 0..grid_cells {
        tiles.push(r.i16("tile")?);
    }

    // 2.2.8 Respawn areas
    let area_count = r.count("respawn area count")?;
    r.ensure_items(area_count, RESPAWN_AREA_BYTES, "respawn areas")?;
    let mut respawn_areas = Vec::with_capacity(area_count);
    for _ in 0..area_count {
        respawn_areas.push(RespawnArea {
            x: r.f32("respawn area x")?,
            y: r.f32("respawn area y")?,
            z: r.f32("respawn area z")?,
            depth: r.f32("respawn area depth")?,
            width: r.f32("respawn area width")?,
        });
    }

    // 2.2.9 Warp list
    let warp_count = r.count("warp count")?;
    r.ensure_items(warp_count, WARP_RECORD_BYTES, "warp records")?;
    let mut warps = Vec::with_capacity(warp_count);
    let mut warp_text_warnings = Vec::new();
    for warp_index in 0..warp_count {
        let id = r.i16("warp id")?;
        let (name, name_bytes) =
            r.nul_terminated_cp949(WARP_NAME_BYTES, warp_index, "name", &mut warp_text_warnings)?;
        let (announcement, announcement_bytes) = r.nul_terminated_cp949(
            WARP_ANNOUNCEMENT_BYTES,
            warp_index,
            "announcement",
            &mut warp_text_warnings,
        )?;
        let _pad_290 = r.take(2, "warp padding")?;
        let price = r.u32("warp price")?;
        let destination_zone = r.i16("warp destination zone")?;
        let _pad_298 = r.take(2, "warp padding")?;
        let x = r.f32("warp x")?;
        let y = r.f32("warp y")?;
        let z = r.f32("warp z")?;
        let radius = r.f32("warp radius")?;
        let nation = r.i16("warp nation")?;
        let _pad_318 = r.take(2, "warp trailing padding")?;
        warps.push(Warp {
            id,
            name,
            announcement,
            name_bytes,
            announcement_bytes,
            price,
            destination_zone,
            x,
            y,
            z,
            radius,
            nation,
        });
    }

    // 2.5 No trailing bytes
    if r.remaining() != 0 {
        return Err(SmdError::CheckFailed(SmdCheckError::TrailingBytes {
            count: r.remaining(),
            offset: r.offset,
        }));
    }

    Ok(Smd {
        grid_size,
        grid_unit,
        heights,
        map_width,
        map_length,
        collision: CollisionMesh {
            vertices,
            columns,
            rows,
            cells,
        },
        objects,
        tiles,
        respawn_areas,
        warps,
        warp_text_warnings,
        non_finite_collision_vertices,
    })
}

struct Cursor<'a> {
    bytes: &'a [u8],
    offset: usize,
}

impl<'a> Cursor<'a> {
    fn new(bytes: &'a [u8]) -> Self {
        Self { bytes, offset: 0 }
    }

    fn remaining(&self) -> usize {
        self.bytes.len()
    }

    fn ensure_items(&self, count: usize, item_bytes: usize, field: &'static str) -> Result<(), SmdError> {
        if count > self.remaining() / item_bytes {
            return Err(SmdError::CountExceedsRemaining {
                offset: self.offset,
                field,
                count,
                remaining: self.remaining(),
            });
        }
        Ok(())
    }

    fn take(&mut self, len: usize, field: &'static str) -> Result<&'a [u8], SmdError> {
        let (head, rest) = self.bytes.split_at_checked(len).ok_or(SmdError::Truncated {
            offset: self.offset,
            field,
        })?;
        self.bytes = rest;
        self.offset += len;
        Ok(head)
    }

    fn u16(&mut self, field: &'static str) -> Result<u16, SmdError> {
        let bytes = self.take(2, field)?;
        Ok(u16::from_le_bytes([bytes[0], bytes[1]]))
    }

    fn i16(&mut self, field: &'static str) -> Result<i16, SmdError> {
        let bytes = self.take(2, field)?;
        Ok(i16::from_le_bytes([bytes[0], bytes[1]]))
    }

    fn u32(&mut self, field: &'static str) -> Result<u32, SmdError> {
        let bytes = self.take(4, field)?;
        Ok(u32::from_le_bytes([bytes[0], bytes[1], bytes[2], bytes[3]]))
    }

    fn i32(&mut self, field: &'static str) -> Result<i32, SmdError> {
        Ok(self.u32(field)?.cast_signed())
    }

    fn count(&mut self, field: &'static str) -> Result<usize, SmdError> {
        let offset = self.offset;
        let value = self.i32(field)?;
        usize::try_from(value).map_err(|_| SmdError::NegativeCount { offset, field, value })
    }

    fn f32_raw(&mut self, field: &'static str) -> Result<f32, SmdError> {
        Ok(f32::from_bits(self.u32(field)?))
    }

    fn f32(&mut self, field: &'static str) -> Result<f32, SmdError> {
        let offset = self.offset;
        let value = self.f32_raw(field)?;
        if !value.is_finite() {
            return Err(SmdError::NonFiniteFloat { offset, field });
        }
        Ok(value)
    }

    fn nul_terminated_cp949(
        &mut self,
        len: usize,
        warp_index: usize,
        field: &'static str,
        warnings: &mut Vec<WarpTextWarning>,
    ) -> Result<(String, Vec<u8>), SmdError> {
        let bytes = self.take(len, field)?;
        let Some(end) = bytes.iter().position(|&b| b == 0) else {
            return Err(SmdError::CheckFailed(SmdCheckError::UnterminatedText {
                warp_index,
                field,
            }));
        };
        let raw = bytes[..end].to_vec();
        match decode_cp949(&raw) {
            Ok(text) => Ok((text.into_owned(), raw)),
            // SVD-116: default of Q-892 for warp text.
            Err(_) => {
                warnings.push(WarpTextWarning { warp_index, field });
                Ok((String::new(), raw))
            }
        }
    }
}
