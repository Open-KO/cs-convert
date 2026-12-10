use std::io;

use crate::{
    n3shape::Transform,
    n3vmesh::{Reader, invalid},
};

use super::{Layout, binary::*, placement::layout_error};

#[derive(Debug, PartialEq)]
pub struct ObjectEffects {
    pub version: Option<i32>,
    pub entries: Vec<Option<ObjectEffect>>,
    pub ignored_bytes: usize,
}

#[derive(Debug, PartialEq)]
pub struct ObjectEffect {
    pub effect_file: String,
    pub offset: [f32; 3],
    pub scale: f32,
    pub rotation: [f32; 4],
}

impl ObjectEffects {
    pub fn from_slice(bytes: &[u8]) -> io::Result<Self> {
        // The specified current version is zero. A positive first word can
        // be both a future version and a legacy count (e.g. one empty entry).
        if bytes
            .first_chunk::<4>()
            .is_some_and(|word| i32::from_le_bytes(*word) > 0)
            && let Ok(legacy) = Self::read_layout(bytes, Layout::Legacy)
        {
            return Ok(legacy);
        }
        Self::read_layout(bytes, Layout::Current).or_else(|current| {
            Self::read_layout(bytes, Layout::Legacy).map_err(|legacy| layout_error(current, legacy))
        })
    }

    pub fn read_layout(bytes: &[u8], layout: Layout) -> io::Result<Self> {
        let mut r = reader(bytes)?;
        let version = (layout == Layout::Current).then(|| r.i32()).transpose()?;
        if version.is_some_and(|version| version < 0) {
            return Ok(Self {
                version,
                entries: Vec::new(),
                ignored_bytes: r.0.len(),
            });
        }
        let count = r.count()?;
        let entries = records(&mut r, count, 4, |r| {
            let effect_file = r.string(259)?;
            if effect_file.is_empty() {
                return Ok(None);
            }
            let offset = r.floats()?;
            let [scale] = r.floats()?;
            let rotation = r.floats()?;
            Ok(Some(ObjectEffect {
                effect_file,
                offset,
                scale,
                rotation,
            }))
        })?;
        r.finish()?;
        Ok(Self {
            version,
            entries,
            ignored_bytes: 0,
        })
    }
}

/// The four signed values as stored, in terrain tiles.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct TileRect {
    pub left: i32,
    pub top: i32,
    pub right: i32,
    pub bottom: i32,
}

impl TileRect {
    fn read(r: &mut Reader<'_>) -> io::Result<Self> {
        Ok(Self {
            left: r.i32()?,
            top: r.i32()?,
            right: r.i32()?,
            bottom: r.i32()?,
        })
    }

    /// [left, top, right, bottom] in metres, widened before scaling.
    pub fn metres(self) -> [i64; 4] {
        [self.left, self.top, self.right, self.bottom].map(|tile| i64::from(tile) * 4)
    }

    pub fn normalize_x(&mut self) {
        if self.left > self.right {
            std::mem::swap(&mut self.left, &mut self.right);
        }
    }

    pub fn normalize_z(&mut self, top_is_max: bool) {
        if (top_is_max && self.top < self.bottom) || (!top_is_max && self.top > self.bottom) {
            std::mem::swap(&mut self.top, &mut self.bottom);
        }
    }
}

#[derive(Debug, PartialEq, Eq)]
pub struct EventCells(pub Vec<EventCell>);

#[derive(Debug, PartialEq, Eq)]
pub struct EventCell {
    pub rect: TileRect,
    pub event_type: i16,
}

impl EventCell {
    pub fn bounds_metres(&self) -> [i64; 4] {
        let mut rect = self.rect;
        rect.normalize_x();
        rect.normalize_z(false);
        rect.metres()
    }
}

impl EventCells {
    pub fn from_slice(bytes: &[u8]) -> io::Result<Self> {
        let mut r = reader(bytes)?;
        let count = r.count()?;
        let cells = records(&mut r, count, 18, |r| {
            Ok(EventCell {
                rect: TileRect::read(r)?,
                event_type: field(r, i16::from_le_bytes)?,
            })
        })?;
        r.finish()?;
        Ok(Self(cells))
    }
}

#[derive(Debug, PartialEq, Eq)]
pub struct EventAreas {
    pub version: Option<u8>,
    pub areas: Vec<EventArea>,
}

#[derive(Debug, PartialEq, Eq)]
pub struct EventArea {
    pub name: String,
    pub event_type: i16,
    pub legacy_byte: Option<u8>,
    pub rect: TileRect,
}

impl EventArea {
    pub fn bounds_metres(&self) -> [i64; 4] {
        let mut rect = self.rect;
        rect.normalize_x();
        rect.normalize_z(true);
        rect.metres()
    }
}

impl EventAreas {
    pub fn from_slice(bytes: &[u8]) -> io::Result<Self> {
        Self::read_layout(bytes, Layout::Current).or_else(|current| {
            Self::read_layout(bytes, Layout::Legacy).map_err(|legacy| layout_error(current, legacy))
        })
    }

    pub fn read_layout(bytes: &[u8], layout: Layout) -> io::Result<Self> {
        let mut r = reader(bytes)?;
        let version = (layout == Layout::Current)
            .then(|| field(&mut r, u8::from_le_bytes))
            .transpose()?;
        let count = r.count()?;
        let areas = records(&mut r, count, if version.is_some() { 98 } else { 99 }, |r| {
            let name = fixed_text(r, 80)?;
            let event_type = field(r, i16::from_le_bytes)?;
            let legacy_byte = (layout == Layout::Legacy)
                .then(|| field(r, u8::from_le_bytes))
                .transpose()?;
            Ok(EventArea {
                name,
                event_type,
                legacy_byte,
                rect: TileRect::read(r)?,
            })
        })?;
        r.finish()?;
        Ok(Self { version, areas })
    }
}

#[derive(Debug, PartialEq)]
pub struct AreaSounds {
    pub version: i32,
    pub rows: Vec<SoundRow>,
    pub areas: Vec<SoundArea>,
}

#[derive(Debug, PartialEq)]
pub struct SoundRow {
    pub name: String,
    pub row_id: i32,
    pub loop_sounds: [String; 4],
    pub loop_intervals: [f32; 4],
    pub point_sounds: [String; 4],
    pub point_intervals: [f32; 4],
    pub music: Option<String>,
}

#[derive(Debug, PartialEq, Eq)]
pub struct SoundArea {
    pub unused: i32,
    pub row_id: i32,
    pub rect: TileRect,
}

impl SoundArea {
    pub fn bounds_metres(&self) -> [i64; 4] {
        let mut rect = self.rect;
        rect.normalize_z(false);
        rect.metres()
    }
}

impl AreaSounds {
    pub fn from_slice(bytes: &[u8]) -> io::Result<Self> {
        let mut r = reader(bytes)?;
        let version = r.i32()?;
        let stride = match version {
            1 => 2340,
            2 => 2596,
            _ => return Err(invalid("unsupported area sound version")),
        };
        let count = r.count()?;
        let rows = records(&mut r, count, stride, |r| {
            Ok(SoundRow {
                name: fixed_text(r, 256)?,
                row_id: r.i32()?,
                loop_sounds: sound_names(r)?,
                loop_intervals: r.floats()?,
                point_sounds: sound_names(r)?,
                point_intervals: r.floats()?,
                music: (version == 2).then(|| fixed_text(r, 256)).transpose()?,
            })
        })?;
        let count = r.count()?;
        let areas = records(&mut r, count, 24, |r| {
            Ok(SoundArea {
                unused: r.i32()?,
                row_id: r.i32()?,
                rect: TileRect::read(r)?,
            })
        })?;
        r.finish()?;
        Ok(Self { version, rows, areas })
    }
}

fn sound_names(r: &mut Reader<'_>) -> io::Result<[String; 4]> {
    Ok([
        fixed_text(r, 256)?,
        fixed_text(r, 256)?,
        fixed_text(r, 256)?,
        fixed_text(r, 256)?,
    ])
}

#[derive(Debug, PartialEq)]
pub struct ZoneLights {
    pub version: i32,
    pub lights: Vec<ZoneLight>,
}

#[derive(Debug, PartialEq)]
pub struct ZoneLight {
    pub transform: Transform,
    pub light_type: u32,
    pub diffuse: [f32; 4],
    pub specular: [f32; 4],
    pub ambient: [f32; 4],
    pub position: [f32; 3],
    pub direction: [f32; 3],
    pub range: f32,
    pub falloff: f32,
    pub attenuation: [f32; 3],
    pub inner_cone: f32,
    pub outer_cone: f32,
    pub enabled: i32,
    pub slot: i32,
}

impl ZoneLights {
    pub fn from_slice(bytes: &[u8]) -> io::Result<Self> {
        let mut r = reader(bytes)?;
        let version = r.i32()?;
        let count = r.count()?;
        let lights = records(&mut r, count, 168, |r| {
            Ok(ZoneLight {
                transform: transform(r)?,
                light_type: r.u32()?,
                diffuse: r.floats()?,
                specular: r.floats()?,
                ambient: r.floats()?,
                position: r.floats()?,
                direction: r.floats()?,
                range: r.floats::<1>()?[0],
                falloff: r.floats::<1>()?[0],
                attenuation: r.floats()?,
                inner_cone: r.floats::<1>()?[0],
                outer_cone: r.floats::<1>()?[0],
                enabled: r.i32()?,
                slot: r.i32()?,
            })
        })?;
        r.finish()?;
        Ok(Self { version, lights })
    }
}

#[derive(Debug, PartialEq, Eq)]
pub struct MonsterList {
    pub version: i32,
    pub ids: Vec<u32>,
}

impl MonsterList {
    pub fn from_slice(bytes: &[u8]) -> io::Result<Self> {
        let mut r = reader(bytes)?;
        let version = r.i32()?;
        let count = r.count()?;
        let ids = records(&mut r, count, 4, |r| r.u32())?;
        r.finish()?;
        Ok(Self { version, ids })
    }
}

#[derive(Debug, PartialEq)]
pub struct Flags {
    pub version: i32,
    pub flags: Vec<Flag>,
    pub ignored_bytes: usize,
}

#[derive(Debug, PartialEq)]
pub struct Flag {
    pub id: String,
    pub transform: Transform,
    pub texture: String,
    pub cloth_type: i32,
}

impl Flag {
    pub fn texture_filename(&self) -> &str {
        self.texture.rsplit(['\\', '/']).next().unwrap_or_default()
    }
}

impl Flags {
    pub fn from_slice(bytes: &[u8]) -> io::Result<Self> {
        let mut r = reader(bytes)?;
        let version = r.i32()?;
        if version > 1 {
            return Ok(Self {
                version,
                flags: Vec::new(),
                ignored_bytes: r.0.len(),
            });
        }
        let count = r.count()?;
        let flags = records(&mut r, count, 144, |r| {
            Ok(Flag {
                id: fixed_text(r, 80)?,
                transform: transform(r)?,
                texture: r.string(32_767)?,
                cloth_type: r.i32()?,
            })
        })?;
        r.finish()?;
        Ok(Self {
            version,
            flags,
            ignored_bytes: 0,
        })
    }
}
