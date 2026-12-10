//! Stock plain triangle lists (51a §2), with no common name header.

use std::io::Read;

use super::{Result, Vertex, bounded_bytes, indices, mesh_cursor, vertices};

#[derive(Debug, PartialEq)]
pub struct PlainMesh {
    pub vertices: Vec<Vertex>,
    pub indices: Vec<u16>,
}

impl PlainMesh {
    pub fn read(reader: impl Read) -> Result<Self> {
        Self::from_slice(&bounded_bytes(reader)?)
    }

    pub fn from_slice(bytes: &[u8]) -> Result<Self> {
        let mut input = mesh_cursor(bytes)?;
        let vertex_count = input.count()?;
        let vertices = vertices(&mut input, vertex_count)?;
        let index_count = input.count()?;
        let indices = indices(&mut input, index_count, vertex_count)?;
        input.finish()?;
        Ok(Self { vertices, indices })
    }

    /// Stock loads these meshes after warning (51a §2.2).
    pub fn exceeds_stock_warning_threshold(&self) -> bool {
        self.vertices.len() > 32_768 || self.indices.len() > 32_768
    }
}
