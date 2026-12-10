use std::io::{self, Read};

use crate::n3vmesh::{Reader, invalid};

use super::{PartData, check_size, read_bytes};

#[derive(Debug, PartialEq)]
pub struct FxBundle {
    pub version: i32,
    /// Lifetime as stored. The stock loader caps it at ten seconds.
    pub life: f32,
    pub speed: f32,
    pub depends_on_target_size: bool,
    /// Complete slots in file order. Unstored legacy slots are implicitly empty.
    pub slots: Vec<FxSlot>,
    pub static_flag: bool,
    pub quake_flag: bool,
    pub quake_delay: f32,
    pub consumed_bytes: usize,
    pub trailing_bytes: usize,
}

#[derive(Debug, PartialEq)]
pub enum FxSlot {
    Empty,
    Part(Box<FxPart>),
    /// Stock skips the type word and continues with the next slot.
    Unknown(i32),
}

#[derive(Debug, PartialEq)]
pub struct FxPart {
    pub start_time: f32,
    pub type_version: u8,
    pub common: PartCommon,
    pub data: PartData,
}

#[derive(Debug, PartialEq)]
pub struct PartCommon {
    pub version: u8,
    /// Lifetime as stored. The stock loader caps it at ten seconds.
    pub life: f32,
    pub blink: Option<Blink>,
    pub velocity: [f32; 3],
    pub acceleration: [f32; 3],
    pub spin_rate: [f32; 3],
    pub on_ground: bool,
    pub offset: [f32; 3],
    pub texture_count: u32,
    pub frames_per_second: f32,
    pub texture_base: String,
    pub alpha_blend: bool,
    pub source_blend: u32,
    pub destination_blend: u32,
    pub fade_out: f32,
    pub fade_in: f32,
    /// Defaults to 0xC7 in common version 1, where alpha_blend is stored separately.
    pub render_flags: u32,
}

#[derive(Debug, PartialEq)]
pub struct Blink {
    pub hide_time: f32,
    pub show_time: f32,
}

impl FxBundle {
    pub fn read(input: impl Read) -> io::Result<Self> {
        Self::from_slice(&read_bytes(input)?)
    }

    pub fn from_slice(bytes: &[u8]) -> io::Result<Self> {
        check_size(bytes)?;
        let mut r = Reader(bytes);
        let version = r.i32()?;
        if !(0..=3).contains(&version) {
            return Err(invalid("unsupported effect bundle version"));
        }
        let life = r.f32()?;
        let speed = r.f32()?;
        let depends_on_target_size = r.bool8()?;
        let slot_count = if version == 0 { 8 } else { 26 };
        let mut slots = Vec::with_capacity(slot_count);
        for _ in 0..slot_count {
            match (version, r.0) {
                (1 | 2, []) => break,
                (2, [0]) => {
                    // The stock slot read absorbs the legacy static byte.
                    r.byte()?;
                    break;
                }
                _ => {}
            }
            let kind = r.i32()?;
            slots.push(match kind {
                0 => FxSlot::Empty,
                1..=4 => FxSlot::Part(Box::new(FxPart::read(&mut r, kind as u8)?)),
                _ => FxSlot::Unknown(kind),
            });
        }
        let static_flag = version >= 2 && slots.len() == slot_count && r.bool8()?;
        let quake_flag = version >= 3 && r.bool8()?;
        let quake_delay = if version >= 3 { r.f32()? } else { 0.0 };
        Ok(Self {
            version,
            life,
            speed,
            depends_on_target_size,
            slots,
            static_flag,
            quake_flag,
            quake_delay,
            consumed_bytes: bytes.len() - r.0.len(),
            trailing_bytes: r.0.len(),
        })
    }

    pub fn loaded_life(&self) -> f32 {
        self.life.min(10.0)
    }

    pub fn parts(&self) -> impl Iterator<Item = &FxPart> {
        self.slots.iter().filter_map(|slot| match slot {
            FxSlot::Part(part) => Some(part.as_ref()),
            FxSlot::Empty | FxSlot::Unknown(_) => None,
        })
    }
}

impl FxPart {
    fn read(r: &mut Reader<'_>, kind: u8) -> io::Result<Self> {
        let start_time = r.f32()?;
        let type_version = r.byte()?;
        let common = PartCommon::read(r, kind)?;
        let data = PartData::read(r, kind, type_version)?;
        Ok(Self {
            start_time,
            type_version,
            common,
            data,
        })
    }
}

impl PartCommon {
    fn read(r: &mut Reader<'_>, kind: u8) -> io::Result<Self> {
        let version = r.byte()?;
        if !(1..=3).contains(&version) {
            return Err(invalid("unsupported effect common part version"));
        }
        let life = r.f32()?;
        let blink = if version >= 3 {
            Some(Blink {
                hide_time: r.f32()?,
                show_time: r.f32()?,
            })
        } else {
            None
        };
        if r.byte()? != kind {
            return Err(invalid("effect part type does not match the slot type"));
        }
        let velocity = r.floats()?;
        let acceleration = r.floats()?;
        let spin_rate = r.floats()?;
        let on_ground = r.bool8()?;
        let offset = r.floats()?;
        let texture_count = r.count()?;
        if texture_count > 100_000_000 {
            return Err(invalid("effect texture count exceeds the stock limit"));
        }
        let frames_per_second = r.f32()?;
        let texture_base = r.fixed_name()?;
        let legacy_alpha = version == 1 && r.i32()? != 0;
        let source_blend = r.u32()?;
        let destination_blend = r.u32()?;
        let fade_out = r.f32()?;
        let fade_in = r.f32()?;
        let render_flags = if version >= 2 { r.u32()? } else { 0xc7 };
        let alpha_blend = if version >= 2 {
            render_flags & 1 != 0
        } else {
            legacy_alpha
        };
        Ok(Self {
            version,
            life,
            blink,
            velocity,
            acceleration,
            spin_rate,
            on_ground,
            offset,
            texture_count: texture_count as u32,
            frames_per_second,
            texture_base,
            alpha_blend,
            source_blend,
            destination_blend,
            fade_out,
            fade_in,
            render_flags,
        })
    }

    pub fn loaded_life(&self) -> f32 {
        self.life.min(10.0)
    }

    /// Resolve this client-root reference through the converter's client index.
    pub fn frame_reference(&self, index: u32) -> Option<String> {
        (index < self.texture_count).then(|| format!("{}{index:04}.dxt", self.texture_base))
    }
}
