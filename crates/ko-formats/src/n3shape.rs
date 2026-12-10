//! Stock shapes, including their local transforms and part records (51a §0.2 and §5).

use std::io::{self, Read};

pub use crate::meshes::material::Material;
use crate::n3vmesh::{Reader, invalid, read_file};

#[derive(Debug, PartialEq)]
pub struct Shape {
    pub transform: Transform,
    pub collision_mesh: String,
    pub climb_mesh: String,
    pub parts: Vec<Part>,
    pub placement: Placement,
}

#[derive(Debug, PartialEq)]
pub struct Transform {
    pub name: String,
    pub oversized_name: bool,
    pub position: [f32; 3],
    pub rotation: [f32; 4],
    pub scale: [f32; 3],
    pub position_track: Option<Track<3>>,
    pub rotation_track: Option<Track<4>>,
    pub scale_track: Option<Track<3>>,
}

#[derive(Debug, PartialEq)]
pub struct Track<const N: usize> {
    pub keys_per_second: f32,
    pub keys: Vec<[f32; N]>,
}

#[derive(Debug, PartialEq)]
pub struct Part {
    pub pivot: [f32; 3],
    pub mesh: String,
    pub material: Material,
    pub texture_fps: f32,
    pub textures: Vec<String>,
}

#[derive(Debug, PartialEq)]
pub struct Placement {
    pub affiliation: i32,
    pub event_id: i32,
    pub event_type: i32,
    pub npc_id: i32,
    pub npc_state: i32,
    pub fields_present: usize,
}

impl Shape {
    pub fn read(input: impl Read) -> io::Result<Self> {
        Self::from_slice(&read_file(input)?)
    }

    pub fn from_slice(bytes: &[u8]) -> io::Result<Self> {
        let mut r = Reader(bytes);
        let transform = Transform::read(&mut r)?;
        let collision_mesh = r.string(511)?;
        let climb_mesh = r.string(511)?;
        let count = r.count()?;
        // Each part needs a pivot, a string length, a material, a texture count, and a rate.
        if count > r.0.len() / 116 {
            return Err(invalid("part count exceeds remaining shape data"));
        }
        let parts = (0..count)
            .map(|_| Part::read(&mut r))
            .collect::<io::Result<_>>()?;
        let placement = Placement::read(&mut r)?;
        r.finish()?;
        Ok(Self {
            transform,
            collision_mesh,
            climb_mesh,
            parts,
            placement,
        })
    }
}

impl Transform {
    pub(crate) fn read(r: &mut Reader<'_>) -> io::Result<Self> {
        let (name, oversized_name) = r.object_name()?;
        Ok(Self {
            name,
            oversized_name,
            position: r.floats()?,
            rotation: r.floats()?,
            scale: r.floats()?,
            position_track: Track::read(r, 0)?,
            rotation_track: Track::read(r, 1)?,
            scale_track: Track::read(r, 0)?,
        })
    }
}

impl<const N: usize> Track<N> {
    pub(crate) fn read(r: &mut Reader<'_>, kind: u32) -> io::Result<Option<Self>> {
        let count = r.i32()?;
        if count <= 0 {
            return Ok(None);
        }
        if r.u32()? != kind {
            return Err(invalid("unexpected key kind in shape track"));
        }
        let [keys_per_second] = r.floats()?;
        if keys_per_second <= 0.0 {
            return Err(invalid("shape key rate must be positive"));
        }
        let keys = r.floats_array(count as usize)?;
        Ok(Some(Self {
            keys_per_second,
            keys,
        }))
    }
}

impl Part {
    fn read(r: &mut Reader<'_>) -> io::Result<Self> {
        let pivot = r.floats()?;
        let mesh = r.string(255)?;
        let material = Material::from_slice(r.items(1, Material::BYTE_LEN)?)
            .map_err(|error| io::Error::new(io::ErrorKind::InvalidData, error))?;
        let count = r.count()?;
        let [texture_fps] = r.floats()?;
        if count > r.0.len() / 4 {
            return Err(invalid("texture count exceeds remaining shape data"));
        }
        let textures = (0..count).map(|_| r.string(255)).collect::<io::Result<_>>()?;
        Ok(Self {
            pivot,
            mesh,
            material,
            texture_fps,
            textures,
        })
    }
}

impl Placement {
    fn read(r: &mut Reader<'_>) -> io::Result<Self> {
        let mut fields = [0; 5];
        let fields_present = (r.0.len() / 4).min(fields.len());
        for field in &mut fields[..fields_present] {
            *field = r.i32()?;
        }
        let [affiliation, event_id, event_type, npc_id, npc_state] = fields;
        Ok(Self {
            affiliation,
            event_id,
            event_type,
            npc_id,
            npc_state,
            fields_present,
        })
    }
}
