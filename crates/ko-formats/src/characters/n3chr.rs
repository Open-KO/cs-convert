//! Stock whole-character references and split ranges (51b §1).

use std::io::Read;

use super::{CharacterError, Result, binary::Cursor, read_bytes};

#[derive(Debug, PartialEq)]
pub enum TrackKeys {
    Empty,
    Vectors(Vec<[f32; 3]>),
    Quaternions(Vec<[f32; 4]>),
    Unusable,
}

#[derive(Debug, PartialEq)]
pub struct Track {
    pub count: i32,
    pub kind: Option<u32>,
    pub rate: Option<f32>,
    pub keys: TrackKeys,
}

impl Track {
    fn read(input: &mut Cursor<'_>) -> Result<Self> {
        let count = input.i32()?;
        if count <= 0 {
            return Ok(Self {
                count,
                kind: None,
                rate: None,
                keys: TrackKeys::Empty,
            });
        }
        let kind = input.u32()?;
        let [rate] = input.floats()?;
        let keys = match kind {
            0 if rate > 0.0 => TrackKeys::Vectors(input.records(count as usize, 12, Cursor::floats)?),
            1 if rate > 0.0 => TrackKeys::Quaternions(input.records(count as usize, 16, Cursor::floats)?),
            _ => TrackKeys::Unusable,
        };
        Ok(Self {
            count,
            kind: Some(kind),
            rate: Some(rate),
            keys,
        })
    }
}

#[derive(Debug, PartialEq)]
pub struct Character {
    pub name: String,
    pub position: [f32; 3],
    pub rotation: [f32; 4],
    pub scale: [f32; 3],
    pub position_keys: Track,
    pub rotation_keys: Track,
    pub scale_keys: Track,
    pub collision_volume: String,
    pub climb_volume: String,
    pub skeleton: String,
    pub parts: Vec<String>,
    pub plugs: Vec<String>,
    pub animation: String,
    pub split_starts: [i32; 2],
    pub split_ends: [i32; 2],
    pub effect_plug: String,
    pub collision_skin: String,
    pub unread_tail_bytes: usize,
}

impl Character {
    pub fn read(reader: impl Read) -> Result<Self> {
        Self::from_slice(&read_bytes(reader)?)
    }

    pub fn from_slice(bytes: &[u8]) -> Result<Self> {
        let mut input = Cursor::new(bytes)?;
        let mut character = Self::head(&mut input)?;
        if input.remaining().is_empty() {
            return Ok(character);
        }
        let tail = input.remaining();
        character.effect_plug = input.path()?;
        if !input.remaining().is_empty() {
            character.collision_skin = input.path()?;
        }
        // 51b §1.2 documents repeated -1 sentinels after the split ranges.
        if tail.len().is_multiple_of(4) && tail.iter().all(|&byte| byte == u8::MAX) {
            character.unread_tail_bytes = input.remaining().len();
        } else {
            input.finish()?;
        }
        Ok(character)
    }

    /// A skeletal plug's inner character (51b §5.6): read through its split ranges; what follows (a copy of the plug
    /// record) is not read, and its length is `unread_tail_bytes`, counted in the report (Q-1873).
    pub fn from_slice_head(bytes: &[u8]) -> Result<Self> {
        let mut input = Cursor::new(bytes)?;
        let mut character = Self::head(&mut input)?;
        character.unread_tail_bytes = input.remaining().len();
        Ok(character)
    }

    /// 51b §1.2 up to the split ranges.
    fn head(input: &mut Cursor<'_>) -> Result<Self> {
        Ok(Self {
            name: input.name()?,
            position: input.floats()?,
            rotation: input.floats()?,
            scale: input.floats()?,
            position_keys: Track::read(input)?,
            rotation_keys: Track::read(input)?,
            scale_keys: Track::read(input)?,
            collision_volume: input.path()?,
            climb_volume: input.path()?,
            skeleton: input.path()?,
            parts: slots(input)?,
            plugs: slots(input)?,
            animation: input.path()?,
            split_starts: [input.i32()?, input.i32()?],
            split_ends: [input.i32()?, input.i32()?],
            effect_plug: String::new(),
            collision_skin: String::new(),
            unread_tail_bytes: 0,
        })
    }
}

fn slots(input: &mut Cursor<'_>) -> Result<Vec<String>> {
    let count = usize::try_from(input.i32()?).map_err(|_| CharacterError::Invalid("negative slot count"))?;
    if count > 64 {
        return Err(CharacterError::Invalid("too many character slots"));
    }
    input.records(count, 4, Cursor::path)
}
