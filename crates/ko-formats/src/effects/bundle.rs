use std::io::{self, Read};

use crate::n3vmesh::{Reader, invalid};

use super::{PLAIN_GRID, PartData, check_size, read_bytes};

/// The highest bundle version a reader of the later clients reads (51e §1.11); 1534's is 3.
pub const MAX_BUNDLE_VERSION: i32 = 6;
/// The highest common-block version (51e §1.11); 1534's is 3.
pub const MAX_COMMON_VERSION: u8 = 4;
/// 51e §1.11: the lowest bundle version whose bytes after the last field are reported (Q-1879); a bundle of a lower
/// version keeps §1.10's reading.
pub const FIRST_REPORTED_TAIL_VERSION: i32 = 4;

#[derive(Debug, PartialEq)]
pub struct FxBundle {
    pub version: i32,
    /// Lifetime as stored. The stock loader caps it at ten seconds unless `long_life` is set.
    pub life: f32,
    pub speed: f32,
    pub depends_on_target_size: bool,
    /// Complete slots in file order. Unstored legacy slots are implicitly empty.
    pub slots: Vec<FxSlot>,
    pub static_flag: bool,
    pub quake_flag: bool,
    pub quake_delay: f32,
    /// 51e §1.11, bundle version 4: a `u32` and a `u8` whose meaning is not settled (0 when not stored).
    pub later_4a: u32,
    pub later_4b: u8,
    /// 51e §1.11, bundle version 5: the bundle's life is not clamped to ten seconds.
    pub long_life: bool,
    /// 51e §1.11, bundle version 6: a `u8` whose meaning is not settled (0 when not stored).
    pub later_6: u8,
    pub consumed_bytes: usize,
    pub trailing_bytes: usize,
    /// Whether any byte after the last field is not 0.
    pub trailing_non_zero: bool,
}

/// 51e §1.11 (Q-1879): the bytes after a later bundle's last field, which are not read: how many, and whether any is
/// not 0.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct LaterTail {
    pub bytes: usize,
    pub non_zero: bool,
}

/// 51e §1.11 (Q-1895): a particle type 11 or billboard type 9 whose `later_grid` is not 1, 1, 1: the part's index among
/// the bundle's parts and the three values as stored. The part draws as its type 10 or type 8 does; the grid is not
/// applied.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct LaterGrid {
    pub part: usize,
    pub grid: [u32; 3],
}

/// 51e §1.11: a stored field whose meaning is not settled, holding something other than 0: where it is (`part` the
/// part's index among the bundle's parts, `None` for the bundle's own) and its name.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct UnsettledField {
    pub part: Option<usize>,
    pub field: &'static str,
    pub drawn: Drawn,
}

/// 51e §1.11: how an unsettled field is drawn.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Drawn {
    /// A number, drawn as if it held 0.
    AsZero,
    /// A second name (`texture_2`, `shape_2`), drawn as absent (Q-1879).
    Absent,
}

impl Drawn {
    fn of(field: &str) -> Self {
        match field {
            "texture_2" | "shape_2" => Self::Absent,
            _ => Self::AsZero,
        }
    }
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
    /// 51e §1.11, common version 4: a second texture name whose meaning is not settled (empty when not stored).
    pub texture_2: String,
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
        if !(0..=MAX_BUNDLE_VERSION).contains(&version) {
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
        // 51e §1.11: each later field follows the lower versions' fields.
        let later_4a = if version >= 4 { r.u32()? } else { 0 };
        let later_4b = if version >= 4 { r.byte()? } else { 0 };
        let long_life = version >= 5 && r.bool8()?;
        let later_6 = if version >= 6 { r.byte()? } else { 0 };
        let bundle = Self {
            version,
            life,
            speed,
            depends_on_target_size,
            slots,
            static_flag,
            quake_flag,
            quake_delay,
            later_4a,
            later_4b,
            long_life,
            later_6,
            consumed_bytes: bytes.len() - r.0.len(),
            trailing_bytes: r.0.len(),
            trailing_non_zero: r.0.iter().any(|&byte| byte != 0),
        };
        // 51e §1.10, §1.11 (Q-1879): the bytes after the last field are never read, whatever the version.
        Ok(bundle)
    }

    /// 51e §1.11 (Q-1879): the bytes after the last field of a bundle of version 4 or above, when it has any; a bundle
    /// of a lower version follows §1.10.
    pub fn later_tail(&self) -> Option<LaterTail> {
        (self.version >= FIRST_REPORTED_TAIL_VERSION && self.trailing_bytes != 0).then_some(LaterTail {
            bytes: self.trailing_bytes,
            non_zero: self.trailing_non_zero,
        })
    }

    /// The bundle's life as loaded: clamped to ten seconds unless `long_life` is set (51e §1.2, §1.11).
    pub fn loaded_life(&self) -> f32 {
        if self.long_life {
            self.life
        } else {
            self.life.min(10.0)
        }
    }

    /// 51e §1.11: whether the bundle or one of its parts has a version only the later clients read.
    pub fn is_later(&self) -> bool {
        self.version > 3 || self.parts().any(FxPart::is_later)
    }

    /// 51e §1.11: the stored fields whose meaning is not settled that hold something other than 0, the bundle's first,
    /// then each part's in order.
    pub fn unsettled(&self) -> Vec<UnsettledField> {
        let bundle = [
            ("later_4a", self.later_4a != 0),
            ("later_4b", self.later_4b != 0),
            ("later_6", self.later_6 != 0),
        ];
        let mut fields: Vec<UnsettledField> = bundle
            .into_iter()
            .filter(|(_, set)| *set)
            .map(|(field, _)| UnsettledField {
                part: None,
                field,
                drawn: Drawn::of(field),
            })
            .collect();
        for (index, part) in self.parts().enumerate() {
            let common = [("texture_2", !part.common.texture_2.is_empty())];
            fields.extend(
                common
                    .into_iter()
                    .chain(part.data.unsettled())
                    .filter(|(_, set)| *set)
                    .map(|(field, _)| UnsettledField {
                        part: Some(index),
                        field,
                        drawn: Drawn::of(field),
                    }),
            );
        }
        fields
    }

    /// 51e §1.11 (Q-1895): the parts whose `later_grid` is not 1, 1, 1, in order.
    pub fn later_grids(&self) -> Vec<LaterGrid> {
        self.parts()
            .enumerate()
            .filter_map(|(index, part)| {
                let grid = part.data.later_grid()?;
                (grid != PLAIN_GRID).then_some(LaterGrid { part: index, grid })
            })
            .collect()
    }

    pub fn parts(&self) -> impl Iterator<Item = &FxPart> {
        self.slots.iter().filter_map(|slot| match slot {
            FxSlot::Part(part) => Some(part.as_ref()),
            FxSlot::Empty | FxSlot::Unknown(_) => None,
        })
    }
}

impl FxPart {
    /// 51e §1.11: whether the part's common block or type block has a version only the later clients read.
    pub fn is_later(&self) -> bool {
        self.common.version > 3 || self.data.is_later(self.type_version)
    }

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
        if !(1..=MAX_COMMON_VERSION).contains(&version) {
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
        // 51e §1.11: common version 4's second texture name follows the render flags.
        let texture_2 = if version >= 4 {
            r.fixed_name()?
        } else {
            String::new()
        };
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
            texture_2,
        })
    }

    /// The part's life as 1534 loads it: clamped to ten seconds (51e §1.3; from 2145 on it is not, §1.11).
    pub fn loaded_life(&self) -> f32 {
        self.life.min(10.0)
    }

    /// Resolve this client-root reference through the converter's client index.
    pub fn frame_reference(&self, index: u32) -> Option<String> {
        (index < self.texture_count).then(|| format!("{}{index:04}.dxt", self.texture_base))
    }
}
