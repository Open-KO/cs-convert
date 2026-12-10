use std::io::{self, Read};

use crate::n3vmesh::{Reader, invalid};

use super::{MAX_FILE_BYTES, check_size, read_bytes};

#[derive(Debug, PartialEq)]
pub struct FxPlug {
    pub name: String,
    pub oversized_name: bool,
    pub entries: Vec<FxPlugEntry>,
}

#[derive(Debug, PartialEq)]
pub struct FxPlugEntry {
    pub name: String,
    pub oversized_name: bool,
    pub bundle: String,
    pub joint: i32,
    pub offset: [f32; 3],
    pub direction: [f32; 3],
    pub scale: f32,
    pub behaviour: PlugBehaviour,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
#[repr(i32)]
pub enum PlugBehaviour {
    Always = -1,
    Moving = 1,
    Periodic = 2,
}

impl FxPlug {
    pub fn read(input: impl Read) -> io::Result<Self> {
        Self::from_slice(&read_bytes(input)?)
    }

    pub fn from_slice(bytes: &[u8]) -> io::Result<Self> {
        check_size(bytes)?;
        let mut r = Reader(bytes);
        let (name, oversized_name) = r.object_name()?;
        let count = r.count()?;
        // Two lengths, the joint, two vectors, the scale and the behaviour.
        const MIN_ENTRY_BYTES: usize = 11 * 4;
        if count > r.0.len() / MIN_ENTRY_BYTES {
            return Err(invalid("effect plug entry count exceeds the remaining data"));
        }
        let entries = (0..count)
            .map(|_| FxPlugEntry::read(&mut r))
            .collect::<io::Result<_>>()?;
        r.finish()?;
        Ok(Self {
            name,
            oversized_name,
            entries,
        })
    }
}

impl FxPlugEntry {
    fn read(r: &mut Reader<'_>) -> io::Result<Self> {
        let (name, oversized_name) = r.object_name()?;
        let bundle = r.string(MAX_FILE_BYTES)?;
        let joint = r.i32()?;
        let offset = r.floats()?;
        let direction = r.floats()?;
        let scale = r.f32()?;
        let behaviour = match r.i32()? {
            -1 => PlugBehaviour::Always,
            1 => PlugBehaviour::Moving,
            2 => PlugBehaviour::Periodic,
            _ => return Err(invalid("unknown effect plug behaviour")),
        };
        Ok(Self {
            name,
            oversized_name,
            bundle,
            joint,
            offset,
            direction,
            scale,
            behaviour,
        })
    }
}
