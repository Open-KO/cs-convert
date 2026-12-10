//! Bounded readers for 51a's plain and progressive meshes and material block.

mod binary;
pub mod material;
pub mod n3mesh;
pub mod n3pmesh;

use std::{
    error::Error,
    fmt,
    io::{self, Read},
};

use binary::Cursor;

/// Cap file buffering and decoded arrays, independently of the counts in the file.
const MAX_MESH_BYTES: usize = 32 * 1024 * 1024;

#[derive(Debug)]
pub enum MeshError {
    Io(io::Error),
    Invalid(&'static str),
}

impl fmt::Display for MeshError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::Io(error) => error.fmt(f),
            Self::Invalid(reason) => f.write_str(reason),
        }
    }
}

impl Error for MeshError {
    fn source(&self) -> Option<&(dyn Error + 'static)> {
        match self {
            Self::Io(error) => Some(error),
            Self::Invalid(_) => None,
        }
    }
}

impl From<io::Error> for MeshError {
    fn from(error: io::Error) -> Self {
        Self::Io(error)
    }
}

type Result<T> = std::result::Result<T, MeshError>;

fn bounded_bytes(reader: impl Read) -> Result<Vec<u8>> {
    let mut bytes = Vec::new();
    reader.take(MAX_MESH_BYTES as u64 + 1).read_to_end(&mut bytes)?;
    if bytes.len() > MAX_MESH_BYTES {
        return Err(MeshError::Invalid("mesh exceeds the byte limit"));
    }
    Ok(bytes)
}

fn mesh_cursor(bytes: &[u8]) -> Result<Cursor<'_>> {
    if bytes.len() > MAX_MESH_BYTES {
        return Err(MeshError::Invalid("mesh exceeds the byte limit"));
    }
    Ok(Cursor::new(bytes))
}

#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Vertex {
    pub position: [f32; 3],
    pub normal: [f32; 3],
    pub uv: [f32; 2],
}

fn vertices(cursor: &mut Cursor<'_>, count: usize) -> Result<Vec<Vertex>> {
    cursor.records(count, 32, |record| {
        Ok(Vertex {
            position: record.floats()?,
            normal: record.floats()?,
            uv: record.floats()?,
        })
    })
}

fn indices(cursor: &mut Cursor<'_>, count: usize, vertex_count: usize) -> Result<Vec<u16>> {
    if !count.is_multiple_of(3) {
        return Err(MeshError::Invalid("index count is not a triangle list"));
    }
    cursor.records(count, 2, |record| {
        let index = u16::from_le_bytes(record.array()?);
        if usize::from(index) >= vertex_count {
            return Err(MeshError::Invalid("stored index exceeds the vertex array"));
        }
        Ok(index)
    })
}
