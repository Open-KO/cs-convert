//! Stock character-part material and references (51b §4).

use std::io::Read;

use super::{Result, binary::Cursor, read_bytes};
use crate::meshes::material::Material;

#[derive(Debug, PartialEq)]
pub struct Part {
    pub name: String,
    pub flags: u32,
    pub material: Material,
    pub texture: String,
    pub alternate_texture: Option<String>,
    pub skins: String,
}

impl Part {
    pub fn read(reader: impl Read) -> Result<Self> {
        Self::from_slice(&read_bytes(reader)?)
    }

    pub fn from_slice(bytes: &[u8]) -> Result<Self> {
        let mut input = Cursor::new(bytes)?;
        let name = input.name()?;
        let flags = input.u32()?;
        let part = Self {
            name,
            flags,
            material: input.material()?,
            texture: input.path()?,
            alternate_texture: (flags == 1).then(|| input.path()).transpose()?,
            skins: input.path()?,
        };
        input.finish()?;
        Ok(part)
    }
}
