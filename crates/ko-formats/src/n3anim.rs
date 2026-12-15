//! Stock animation tables (51b §3), and the later clients' framed clip tables (51b §5.6, [`crate::later_clips`]).

use std::io::{self, Read};

use crate::character_binary::{Fields, invalid, read_bytes};

const MAX_BYTES: usize = 4 * 1024 * 1024;
const RECORD_MIN_BYTES: usize = 52;

#[derive(Clone, Debug, PartialEq)]
pub struct AnimationTable {
    pub clips: Vec<Clip>,
}

#[derive(Clone, Debug, PartialEq)]
pub struct Clip {
    pub unused: u32,
    pub start: f32,
    pub end: f32,
    pub rate: f32,
    pub trail: [f32; 2],
    pub sound: [f32; 2],
    pub blend_time: f32,
    pub blend_flags: i32,
    pub hit: [f32; 2],
    pub name: String,
}

impl AnimationTable {
    pub fn read(reader: impl Read) -> io::Result<Self> {
        Self::from_slice(&read_bytes(reader, MAX_BYTES)?)
    }

    /// Reads a clip table: 51b §3.2's layout, else a framed table (51b §5.6: "a clip table that is not framed is read
    /// as §3.2"). The plain layout is tried first, so every table that read before reads as it did.
    pub fn from_slice(bytes: &[u8]) -> io::Result<Self> {
        if bytes.len() > MAX_BYTES {
            return Err(invalid("animation table exceeds the reader size limit"));
        }
        Self::plain(bytes).or_else(|error| {
            crate::later_clips::read_framed(bytes, MAX_BYTES)
                .map(|clips| Self { clips })
                .map_err(|_| error)
        })
    }

    /// 51b §3.2's layout.
    fn plain(bytes: &[u8]) -> io::Result<Self> {
        let mut fields = Fields(bytes);
        let count = usize::try_from(fields.i32()?).map_err(|_| invalid("negative clip count"))?;
        if count > fields.0.len() / RECORD_MIN_BYTES {
            return Err(invalid("truncated clip table"));
        }
        let mut clips = Vec::new();
        clips.try_reserve_exact(count).map_err(io::Error::other)?;
        for _ in 0..count {
            let unused = fields.u32()?;
            let [
                start,
                end,
                rate,
                trail_start,
                trail_end,
                sound0,
                sound1,
                blend_time,
            ] = fields.floats()?;
            let blend_flags = fields.i32()?;
            let hit = fields.floats()?;
            let name = fields.string(MAX_BYTES)?;
            clips.push(Clip {
                unused,
                start,
                end,
                rate,
                trail: [trail_start, trail_end],
                sound: [sound0, sound1],
                blend_time,
                blend_flags,
                hit,
                name,
            });
        }
        fields.finish()?;
        Ok(Self { clips })
    }
}
