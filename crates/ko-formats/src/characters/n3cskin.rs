//! Stock separately indexed skinned geometry (51b §6).

use std::io::Read;

use super::{CharacterError, Result, binary::Cursor, read_bytes};

#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Influence {
    pub joint: u16,
    pub weight: f32,
}

#[derive(Debug, PartialEq)]
pub struct SkinVertex {
    pub position: [f32; 3],
    pub normal: [f32; 3],
    pub bind_position: [f32; 3],
    pub influences: Vec<Influence>,
}

#[derive(Debug, PartialEq)]
pub struct Skin {
    pub name: String,
    pub counts: [i32; 3],
    pub vertices: Vec<SkinVertex>,
    pub position_indices: Vec<u16>,
    pub uvs: Vec<[f32; 2]>,
    pub uv_indices: Vec<u16>,
}

impl Skin {
    pub fn read(reader: impl Read) -> Result<Self> {
        Self::from_slice(&read_bytes(reader)?)
    }

    pub fn from_slice(bytes: &[u8]) -> Result<Self> {
        let mut input = Cursor::new(bytes)?;
        let skin = Self::read_record(&mut input)?;
        input.finish()?;
        Ok(skin)
    }

    fn read_record(input: &mut Cursor<'_>) -> Result<Self> {
        let name = input.name()?;
        let counts @ [faces, vertices, uvs] = [input.i32()?, input.i32()?, input.i32()?];
        let mut skin = Self {
            name,
            counts,
            vertices: Vec::new(),
            position_indices: Vec::new(),
            uvs: Vec::new(),
            uv_indices: Vec::new(),
        };
        if faces <= 0 || vertices <= 0 {
            return Ok(skin);
        }
        let corner_count = (faces as usize)
            .checked_mul(3)
            .ok_or(CharacterError::Invalid("skin corner count overflows"))?;
        skin.vertices = input.records(vertices as usize, 24, |input| {
            Ok(SkinVertex {
                position: input
                    .floats()
                    .map_err(|_| CharacterError::Invalid("invalid skin mesh position"))?,
                normal: input.raw_floats()?,
                bind_position: [0.0; 3],
                influences: Vec::new(),
            })
        })?;
        skin.position_indices = indices(input, corner_count, skin.vertices.len())?;
        if uvs > 0 {
            skin.uvs = input.records(uvs as usize, 8, Cursor::floats)?;
            skin.uv_indices = indices(input, corner_count, skin.uvs.len())?;
        }
        for vertex in &mut skin.vertices {
            vertex.bind_position = input
                .floats()
                .map_err(|_| CharacterError::Invalid("invalid skin bind position"))?;
            let count = usize::try_from(input.i32()?)
                .map_err(|_| CharacterError::Invalid("negative skin influence count"))?;
            input.take(8)?; // Unused words.
            vertex.influences = input.records(count, if count == 1 { 4 } else { 8 }, |input| {
                let joint = u16::try_from(input.i32()?)
                    .map_err(|_| CharacterError::Invalid("skin joint exceeds the index type"))?;
                Ok(Influence { joint, weight: 1.0 })
            })?;
            if count > 1 {
                for influence in &mut vertex.influences {
                    [influence.weight] = input
                        .floats()
                        .map_err(|_| CharacterError::Invalid("invalid skin weight"))?;
                }
            }
        }
        Ok(skin)
    }
}

fn indices(input: &mut Cursor<'_>, count: usize, limit: usize) -> Result<Vec<u16>> {
    input.records(count, 2, |input| {
        let index = input.u16()?;
        if usize::from(index) >= limit {
            return Err(CharacterError::Invalid("skin index exceeds its array"));
        }
        Ok(index)
    })
}

#[derive(Debug, PartialEq)]
pub struct SkinSet {
    pub name: String,
    pub lods: [Skin; 4],
}

impl SkinSet {
    pub fn read(reader: impl Read) -> Result<Self> {
        Self::from_slice(&read_bytes(reader)?)
    }

    pub fn from_slice(bytes: &[u8]) -> Result<Self> {
        let mut input = Cursor::new(bytes)?;
        let set = Self {
            name: input.name()?,
            lods: [
                Skin::read_record(&mut input)?,
                Skin::read_record(&mut input)?,
                Skin::read_record(&mut input)?,
                Skin::read_record(&mut input)?,
            ],
        };
        input.finish()?;
        Ok(set)
    }
}
