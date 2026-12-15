use std::io;

use crate::n3vmesh::{Reader, invalid};

/// 51e §1.11 (Q-1895): the `later_grid` that is not reported, 1, 1, 1; a part that does not store one holds it.
pub const PLAIN_GRID: [u32; 3] = [1, 1, 1];

#[derive(Debug, PartialEq)]
pub enum PartData {
    Particle(Particle),
    Billboard(Billboard),
    Mesh(Mesh),
    GroundBoard(GroundBoard),
}

#[derive(Debug, PartialEq)]
pub struct Particle {
    pub max_particles: u32,
    pub size_min: f32,
    pub size_max: f32,
    pub particle_life_min: f32,
    pub particle_life_max: f32,
    pub spawn_box_min: [f32; 3],
    pub spawn_box_max: [f32; 3],
    pub emit_interval: f32,
    pub burst_count: u32,
    pub emission: Emission,
    pub emit_direction: [f32; 3],
    pub particle_speed: f32,
    pub particle_acceleration: f32,
    pub particle_spin: f32,
    pub particle_gravity: f32,
    /// Stored ARGB keys. The remaining keys up to 100 default to opaque white.
    pub colour_keys: Option<Vec<u32>>,
    pub emitter_shape: Option<EmitterShape>,
    pub texture_spin: f32,
    pub growth: [f32; 2],
    pub no_distance_thinning: bool,
    pub upright: bool,
    /// 51e §1.11, type version 8: a `u8` and three `u32` whose meaning is not settled (0 when not stored).
    pub later_8: (u8, [u32; 3]),
    /// 51e §1.11, type version 9: the distances distance thinning runs between; 0 keeps 10 and 30 m.
    pub thin_near: f32,
    pub thin_far: f32,
    /// 51e §1.11, type version 10: a `u32` and a `u8` whose meaning is not settled (0 when not stored).
    pub later_10: (u32, u8),
    /// 51e §1.11 (Q-1895), type version 11: three `u32` whose meaning is not settled, read as columns, rows and frame
    /// count but unconfirmed ([`PLAIN_GRID`] when not stored).
    pub later_grid: [u32; 3],
}

#[derive(Debug, PartialEq)]
pub enum Emission {
    None,
    Spread { angle: f32 },
    Gather { point: [f32; 3] },
}

#[derive(Debug, PartialEq)]
pub struct EmitterShape {
    pub fps: f32,
    pub shape: String,
}

#[derive(Debug, PartialEq)]
pub struct Billboard {
    pub board_count: u32,
    pub width: f32,
    pub height: f32,
    pub loop_frames: bool,
    pub camera_pull: f32,
    pub upright: bool,
    pub grow_rate: [f32; 2],
    pub grow_acceleration: [f32; 2],
    /// Stored row-major orientation. Versions before 5 omit it.
    pub orientation: Option<[f32; 16]>,
    pub on_screen: bool,
    pub turning: bool,
    /// 51e §1.11, type version 8: a `u8` and three `u32` whose meaning is not settled (0 when not stored).
    pub later_8: (u8, [u32; 3]),
    /// 51e §1.11 (Q-1895), type version 9: three `u32` whose meaning is not settled, read as columns, rows and frame
    /// count but unconfirmed ([`PLAIN_GRID`] when not stored).
    pub later_grid: [u32; 3],
}

#[derive(Debug, PartialEq)]
pub struct Mesh {
    pub shape: String,
    pub uv_scroll: u8,
    pub scroll_u: f32,
    pub scroll_v: f32,
    pub grow_rate: [f32; 3],
    pub loop_frames: bool,
    pub grow_acceleration: [f32; 3],
    pub shape_fps: Option<f32>,
    /// Older versions take their initial scale from the referenced shape.
    pub base_scale: Option<[f32; 3]>,
    pub loop_shape: bool,
    pub face_camera: bool,
    pub blink_fade: bool,
    /// 51e §1.11, type version 9: a second shape name whose meaning is not settled (empty when not stored).
    pub shape_2: String,
}

#[derive(Debug, PartialEq)]
pub struct GroundBoard {
    pub size_x: f32,
    pub size_z: f32,
    pub grow_x: f32,
    pub grow_z: f32,
    pub loop_frames: bool,
    pub lift: f32,
    pub on_objects: bool,
    /// 51e §1.11, type version 3: a `u8` whose meaning is not settled (0 when not stored).
    pub later_3: u8,
}

impl PartData {
    pub(super) fn read(r: &mut Reader<'_>, kind: u8, version: u8) -> io::Result<Self> {
        match (kind, version) {
            // 51e §1.4–1.7 and, above 1534's, §1.11 (particle 11 and billboard 9: Q-1895).
            (1, 3..=11) => Particle::read(r, version).map(Self::Particle),
            (2, 0..=9) => Billboard::read(r, version).map(Self::Billboard),
            (3, 1..=9) => Mesh::read(r, version).map(Self::Mesh),
            (4, 0..=3) => GroundBoard::read(r, version).map(Self::GroundBoard),
            _ => Err(invalid("unsupported effect part type version")),
        }
    }

    /// 51e §1.11: whether type version `version` is one only the later clients read.
    pub(super) fn is_later(&self, version: u8) -> bool {
        match self {
            Self::Particle(_) => version > 7,
            Self::Billboard(_) => version > 7,
            Self::Mesh(_) => version > 8,
            Self::GroundBoard(_) => version > 2,
        }
    }

    /// 51e §1.11: the type block's fields whose meaning is not settled, each with whether it holds anything but 0.
    pub(super) fn unsettled(&self) -> Vec<(&'static str, bool)> {
        let later_8 = |(byte, words): (u8, [u32; 3])| byte != 0 || words.iter().any(|&word| word != 0);
        match self {
            Self::Particle(p) => vec![
                ("later_8", later_8(p.later_8)),
                ("later_10", p.later_10 != (0, 0)),
            ],
            Self::Billboard(b) => vec![("later_8", later_8(b.later_8))],
            Self::Mesh(m) => vec![("shape_2", !m.shape_2.is_empty())],
            Self::GroundBoard(g) => vec![("later_3", g.later_3 != 0)],
        }
    }

    /// 51e §1.11 (Q-1895): a particle's or billboard's `later_grid` (columns, rows and frame count, unconfirmed), as
    /// stored by particle type 11 and billboard type 9 and [`PLAIN_GRID`] for the lower versions; `None` for the other
    /// kinds.
    pub fn later_grid(&self) -> Option<[u32; 3]> {
        match self {
            Self::Particle(p) => Some(p.later_grid),
            Self::Billboard(b) => Some(b.later_grid),
            Self::Mesh(_) | Self::GroundBoard(_) => None,
        }
    }

    /// A client-root .n3shape reference. The shape's own meshes and textures are
    /// resolved relative to its directory using the existing effect-shape rules.
    pub fn shape_reference(&self) -> Option<&str> {
        match self {
            Self::Mesh(mesh) => Some(&mesh.shape),
            Self::Particle(particle) => particle.emitter_shape.as_ref().map(|shape| shape.shape.as_str()),
            Self::Billboard(_) | Self::GroundBoard(_) => None,
        }
    }
}

/// 51e §1.11: the `u8` and three `u32` of a particle's or billboard's type version 8.
fn later_8(r: &mut Reader<'_>) -> io::Result<(u8, [u32; 3])> {
    Ok((r.byte()?, [r.u32()?, r.u32()?, r.u32()?]))
}

/// 51e §1.11 (Q-1895): the three `u32` that particle type 11 and billboard type 9 add to type 10 and type 8.
fn later_grid(r: &mut Reader<'_>) -> io::Result<[u32; 3]> {
    Ok([r.u32()?, r.u32()?, r.u32()?])
}

impl Particle {
    fn read(r: &mut Reader<'_>, version: u8) -> io::Result<Self> {
        let max_particles = r.count()? as u32;
        let size_min = r.f32()?;
        let size_max = if version >= 4 { r.f32()? } else { size_min };
        let particle_life_min = r.f32()?;
        let particle_life_max = r.f32()?;
        let spawn_box_min = r.floats()?;
        let spawn_box_max = r.floats()?;
        let emit_interval = r.f32()?;
        let burst_count = r.count()? as u32;
        let emission = match r.u32()? {
            0 => Emission::None,
            1 => Emission::Spread { angle: r.f32()? },
            2 => Emission::Gather { point: r.floats()? },
            _ => return Err(invalid("unknown particle emission kind")),
        };
        let emit_direction = r.floats()?;
        let particle_speed = r.f32()?;
        let particle_acceleration = r.f32()?;
        let particle_spin = r.f32()?;
        let particle_gravity = r.f32()?;
        let colour_keys = if r.bool8()? {
            let count = r.count()?;
            if count > 100 {
                return Err(invalid("particle colour key count exceeds 100"));
            }
            Some((0..count).map(|_| r.u32()).collect::<io::Result<Vec<_>>>()?)
        } else {
            None
        };
        let emitter_shape = if r.bool8()? {
            Some(EmitterShape {
                fps: r.f32()?,
                shape: r.fixed_name()?,
            })
        } else {
            None
        };
        Ok(Self {
            max_particles,
            size_min,
            size_max,
            particle_life_min,
            particle_life_max,
            spawn_box_min,
            spawn_box_max,
            emit_interval,
            burst_count,
            emission,
            emit_direction,
            particle_speed,
            particle_acceleration,
            particle_spin,
            particle_gravity,
            colour_keys,
            emitter_shape,
            texture_spin: if version >= 5 { r.f32()? } else { 0.0 },
            growth: if version >= 5 { r.floats()? } else { [0.0; 2] },
            no_distance_thinning: version >= 6 && r.bool8()?,
            upright: version >= 7 && r.bool8()?,
            later_8: if version >= 8 { later_8(r)? } else { (0, [0; 3]) },
            thin_near: if version >= 9 { r.f32()? } else { 0.0 },
            thin_far: if version >= 9 { r.f32()? } else { 0.0 },
            later_10: if version >= 10 {
                (r.u32()?, r.byte()?)
            } else {
                (0, 0)
            },
            later_grid: if version >= 11 { later_grid(r)? } else { PLAIN_GRID },
        })
    }
}

impl Billboard {
    fn read(r: &mut Reader<'_>, version: u8) -> io::Result<Self> {
        Ok(Self {
            board_count: r.count()? as u32,
            width: r.f32()?,
            height: r.f32()?,
            loop_frames: r.bool8()?,
            camera_pull: r.f32()?,
            upright: version >= 3 && r.bool8()?,
            grow_rate: if version >= 4 { r.floats()? } else { [0.0; 2] },
            grow_acceleration: if version >= 4 { r.floats()? } else { [0.0; 2] },
            orientation: (version >= 5).then(|| r.floats()).transpose()?,
            on_screen: version >= 6 && r.bool8()?,
            turning: version >= 7 && r.bool8()?,
            later_8: if version >= 8 { later_8(r)? } else { (0, [0; 3]) },
            later_grid: if version >= 9 { later_grid(r)? } else { PLAIN_GRID },
        })
    }
}

impl Mesh {
    fn read(r: &mut Reader<'_>, version: u8) -> io::Result<Self> {
        Ok(Self {
            shape: r.fixed_name()?,
            uv_scroll: r.byte()?,
            scroll_u: r.f32()?,
            scroll_v: r.f32()?,
            grow_rate: r.floats()?,
            loop_frames: version >= 2 && r.bool8()?,
            grow_acceleration: if version >= 3 { r.floats()? } else { [0.0; 3] },
            shape_fps: (version >= 4).then(|| r.f32()).transpose()?,
            base_scale: (version >= 5).then(|| r.floats()).transpose()?,
            loop_shape: version >= 6 && r.bool8()?,
            face_camera: version >= 7 && r.bool8()?,
            blink_fade: version >= 8 && r.bool8()?,
            shape_2: if version >= 9 {
                r.fixed_name()?
            } else {
                String::new()
            },
        })
    }
}

impl GroundBoard {
    fn read(r: &mut Reader<'_>, version: u8) -> io::Result<Self> {
        Ok(Self {
            size_x: r.f32()?,
            size_z: r.f32()?,
            grow_x: r.f32()?,
            grow_z: r.f32()?,
            loop_frames: r.bool8()?,
            lift: if version >= 1 { r.f32()? } else { 0.0 },
            on_objects: version >= 2 && r.bool8()?,
            later_3: if version >= 3 { r.byte()? } else { 0 },
        })
    }
}
