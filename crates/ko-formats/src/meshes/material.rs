//! The 92-byte material embedded in shape parts, character parts and plugs.

use super::{Result, binary::Cursor};

#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Material {
    pub diffuse: [f32; 4],
    pub ambient: [f32; 4],
    pub specular: [f32; 4],
    pub emissive: [f32; 4],
    pub specular_power: f32,
    pub colour_op: u32,
    pub colour_arg1: u32,
    pub colour_arg2: u32,
    pub render_flags: u32,
    pub source_blend: u32,
    pub dest_blend: u32,
}

impl Material {
    pub const BYTE_LEN: usize = 92;

    pub fn from_slice(bytes: &[u8]) -> Result<Self> {
        let mut block = Cursor::new(bytes);
        let material = Self {
            diffuse: block.floats()?,
            ambient: block.floats()?,
            specular: block.floats()?,
            emissive: block.floats()?,
            specular_power: block.floats::<1>()?[0],
            colour_op: block.u32()?,
            colour_arg1: block.u32()?,
            colour_arg2: block.u32()?,
            render_flags: block.u32()?,
            source_blend: block.u32()?,
            dest_blend: block.u32()?,
        };
        block.finish()?;
        Ok(material)
    }
}
