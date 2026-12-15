//! Stock skeletal plugs (51b §5.6, later clients): a whole animated character carried on a hand joint.

use std::io::Read;

use super::{CharacterError, Result, binary::Cursor, n3cplug::Trail, read_bytes};
use crate::meshes::{material::Material, n3pmesh::ProgressiveMesh};

/// The names of a texture block after the inner character's name (51b §5.6): read, never used.
const TEXTURE_BLOCK_NAMES: usize = 5;

#[derive(Debug, PartialEq)]
pub struct SkeletalPlug {
    pub name: String,
    pub joint: u32,
    pub offset: [f32; 3],
    pub orientation: [[f32; 4]; 4],
    pub scale: [f32; 3],
    pub material: Material,
    pub mesh: String,
    pub texture: String,
    /// The trace step count (§5.2's trail steps).
    pub trail_steps: u32,
    pub trail: Option<Trail>,
    pub effect_mesh: Option<ProgressiveMesh>,
    /// The inner character's `.n3chr`.
    pub character: String,
    /// Whether a texture block follows the character's name.
    pub texture_block: bool,
    /// The bytes after the texture block (a copy of the plug record), which the stock client does not read: counted,
    /// not read (51b §5.6, Q-1873).
    pub unread_tail_bytes: usize,
}

impl SkeletalPlug {
    pub fn read(reader: impl Read) -> Result<Self> {
        Self::from_slice(&read_bytes(reader)?)
    }

    /// 51b §5.6's layout: the name block; a u32 read and dropped; the joint (u32); position (3 f32); a 16-f32
    /// rotation matrix; scale (3 f32); the material; mesh and texture names; the trace step count (u32) and, when
    /// above 0, three 4-byte values; a mesh flag (u32) and, when set, an embedded progressive mesh; the inner
    /// character's `.n3chr` name; then, only while bytes remain, a texture block: a u32 count and, when 1 or more, 4
    /// bytes and five names. Nothing after the texture block is read.
    pub fn from_slice(bytes: &[u8]) -> Result<Self> {
        let mut input = Cursor::new(bytes)?;
        let name = input.name()?;
        input.u32()?;
        let joint = input.u32()?;
        let offset = input.floats()?;
        let orientation = [input.floats()?, input.floats()?, input.floats()?, input.floats()?];
        let scale = input.floats()?;
        let material = input.material()?;
        let mesh = input.path()?;
        let texture = input.path()?;
        let trail_steps = input.u32()?;
        let trail = if trail_steps > 0 {
            let argb = input.u32()?;
            let [point_a, point_b] = input.floats()?;
            Some(Trail {
                argb,
                point_a,
                point_b,
            })
        } else {
            None
        };
        let effect_mesh = if input.u32()? != 0 {
            let remaining = input.remaining();
            let (mesh, rest) = ProgressiveMesh::from_prefix(remaining)?;
            input.take(remaining.len() - rest)?;
            Some(mesh)
        } else {
            None
        };
        let character = input.path()?;
        let texture_block = !input.remaining().is_empty();
        if texture_block && input.u32()? >= 1 {
            input.take(4)?;
            for _ in 0..TEXTURE_BLOCK_NAMES {
                input.path()?;
            }
        }
        if character.is_empty() {
            return Err(CharacterError::Invalid("skeletal plug names no character"));
        }
        Ok(Self {
            name,
            joint,
            offset,
            orientation,
            scale,
            material,
            mesh,
            texture,
            trail_steps,
            trail,
            effect_mesh,
            character,
            texture_block,
            unread_tail_bytes: input.remaining().len(),
        })
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn string(bytes: &mut Vec<u8>, text: &str) {
        bytes.extend((text.len() as i32).to_le_bytes());
        bytes.extend(text.as_bytes());
    }

    /// A synthetic `.n3chrplug` of 51b §5.6's layout.
    fn skeletal_plug(joint: u32, character: &str, trail: bool, blocks: &[u32]) -> Vec<u8> {
        let mut bytes = Vec::new();
        string(&mut bytes, "plug");
        bytes.extend(7_u32.to_le_bytes());
        bytes.extend(joint.to_le_bytes());
        for value in [0.5_f32, 0.25, -1.0] {
            bytes.extend(value.to_le_bytes());
        }
        for row in 0..4 {
            for column in 0..4 {
                bytes.extend(if row == column { 1.0_f32 } else { 0.0 }.to_le_bytes());
            }
        }
        for value in [1.0_f32, 2.0, 1.0] {
            bytes.extend(value.to_le_bytes());
        }
        bytes.extend([0; Material::BYTE_LEN]);
        string(&mut bytes, "");
        string(&mut bytes, "");
        if trail {
            bytes.extend(30_u32.to_le_bytes());
            bytes.extend(0xFF80_4020_u32.to_le_bytes());
            bytes.extend(0.25_f32.to_le_bytes());
            bytes.extend(1.5_f32.to_le_bytes());
        } else {
            bytes.extend(0_u32.to_le_bytes());
        }
        bytes.extend(0_u32.to_le_bytes());
        string(&mut bytes, character);
        for &count in blocks {
            bytes.extend(count.to_le_bytes());
            if count >= 1 {
                bytes.extend([1, 2, 3, 4]);
                for name in ["a", "", "b", "", "c"] {
                    string(&mut bytes, name);
                }
            }
        }
        bytes
    }

    #[test]
    fn a_skeletal_plug_reads_with_its_character_and_texture_blocks() {
        let plug = SkeletalPlug::from_slice(&skeletal_plug(12, "Item\\Bow.N3Chr", true, &[1, 0])).unwrap();
        assert_eq!((plug.joint, plug.trail_steps), (12, 30));
        assert_eq!(plug.offset, [0.5, 0.25, -1.0]);
        assert_eq!(plug.scale, [1.0, 2.0, 1.0]);
        assert_eq!(plug.trail.as_ref().unwrap().argb, 0xFF80_4020);
        assert_eq!(plug.character, "Item\\Bow.N3Chr");
        // One texture block is read; what follows is not.
        assert!(plug.texture_block);
        assert_eq!(plug.unread_tail_bytes, 4);
        assert!(plug.effect_mesh.is_none());
        let bare = SkeletalPlug::from_slice(&skeletal_plug(3, "Item\\Bow.N3Chr", false, &[])).unwrap();
        assert_eq!(
            (bare.trail, bare.texture_block, bare.unread_tail_bytes),
            (None, false, 0)
        );
        // A truncated texture block and a missing character are refused.
        let mut cut = skeletal_plug(3, "Item\\Bow.N3Chr", false, &[1]);
        cut.truncate(cut.len() - 2);
        assert!(SkeletalPlug::from_slice(&cut).is_err());
        assert!(SkeletalPlug::from_slice(&skeletal_plug(3, "", false, &[])).is_err());
    }
}
