//! Stock rigid attachments and their embedded effect meshes (51b §5).

use std::io::Read;

use super::{Result, binary::Cursor, read_bytes};
use crate::meshes::{material::Material, n3pmesh::ProgressiveMesh};

#[derive(Debug, PartialEq)]
pub struct Trail {
    pub argb: u32,
    pub point_a: f32,
    pub point_b: f32,
}

#[derive(Debug, PartialEq)]
pub struct Plug {
    pub name: String,
    pub kind: u32,
    pub joint: i32,
    pub offset: [f32; 3],
    pub orientation: [[f32; 4]; 4],
    pub scale: [f32; 3],
    pub material: Material,
    pub mesh: String,
    pub texture: String,
    pub trail_steps: Option<i32>,
    pub trail: Option<Trail>,
    pub effect_mesh: Option<ProgressiveMesh>,
}

impl Plug {
    pub fn read(reader: impl Read) -> Result<Self> {
        Self::from_slice(&read_bytes(reader)?)
    }

    pub fn from_slice(bytes: &[u8]) -> Result<Self> {
        let mut input = Cursor::new(bytes)?;
        let mut plug = Self {
            name: input.name()?,
            kind: input.u32()?,
            joint: input.i32()?,
            offset: input.floats()?,
            orientation: [input.floats()?, input.floats()?, input.floats()?, input.floats()?],
            scale: input.floats()?,
            material: input.material()?,
            mesh: input.path()?,
            texture: input.path()?,
            trail_steps: None,
            trail: None,
            effect_mesh: None,
        };
        if input.remaining().is_empty() {
            return Ok(plug);
        }
        let steps = input.i32()?;
        plug.trail_steps = Some(steps);
        if steps > 0 {
            let argb = input.u32()?;
            let [point_a, point_b] = input.floats()?;
            plug.trail = Some(Trail {
                argb,
                point_a,
                point_b,
            });
        }
        if !input.remaining().is_empty() && input.i32()? != 0 {
            plug.effect_mesh = Some(ProgressiveMesh::from_slice(input.remaining())?);
        } else {
            input.finish()?;
        }
        Ok(plug)
    }
}
