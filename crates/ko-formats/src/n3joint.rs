//! Stock skeletons in depth-first file order (51b §0.1 and §2).

use std::io::{self, Read};

use crate::character_binary::{Fields, invalid, read_bytes};

const MAX_BYTES: usize = 64 * 1024 * 1024;
const MAX_JOINTS: usize = 16_384;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Layout {
    Current,
    Legacy,
}

#[derive(Clone, Debug, PartialEq)]
pub struct Skeleton {
    pub layout: Layout,
    pub joints: Vec<Joint>,
}

#[derive(Clone, Debug, PartialEq)]
pub struct Joint {
    pub name: String,
    pub parent: Option<usize>,
    pub position: [f32; 3],
    pub rotation: [f32; 4],
    pub scale: [f32; 3],
    pub position_keys: Track,
    pub rotation_keys: Track,
    pub scale_keys: Track,
    pub orientation_keys: Track,
}

#[derive(Clone, Debug, PartialEq)]
pub struct Keys<const N: usize> {
    pub rate: f32,
    pub values: Vec<[f32; N]>,
}

#[derive(Clone, Debug, PartialEq)]
pub enum Track {
    Empty(i32),
    Vectors(Keys<3>),
    Quaternions(Keys<4>),
    /// An unknown kind or a nonpositive rate consumes only the track header.
    Unusable {
        count: i32,
        kind: u32,
        rate: f32,
    },
}

impl Track {
    pub fn vectors(&self) -> Option<&Keys<3>> {
        match self {
            Self::Vectors(keys) => Some(keys),
            _ => None,
        }
    }

    pub fn quaternions(&self) -> Option<&Keys<4>> {
        match self {
            Self::Quaternions(keys) => Some(keys),
            _ => None,
        }
    }

    pub fn count(&self) -> i32 {
        match self {
            Self::Empty(count) | Self::Unusable { count, .. } => *count,
            Self::Vectors(keys) => keys.values.len() as i32,
            Self::Quaternions(keys) => keys.values.len() as i32,
        }
    }

    fn parse(fields: &mut Fields<'_>) -> io::Result<Self> {
        let count = fields.i32()?;
        if count <= 0 {
            return Ok(Self::Empty(count));
        }
        let kind = fields.u32()?;
        let [rate] = fields.floats()?;
        if rate <= 0.0 || kind > 1 {
            return Ok(Self::Unusable { count, kind, rate });
        }
        match kind {
            0 => read_keys(fields, count as usize, rate).map(Self::Vectors),
            _ => read_keys(fields, count as usize, rate).map(Self::Quaternions),
        }
    }
}

fn read_keys<const N: usize>(fields: &mut Fields<'_>, count: usize, rate: f32) -> io::Result<Keys<N>> {
    let size = count
        .checked_mul(N * 4)
        .ok_or_else(|| invalid("joint key array size overflow"))?;
    let mut fields = Fields(fields.take(size)?);
    let mut values = Vec::new();
    values.try_reserve_exact(count).map_err(io::Error::other)?;
    for _ in 0..count {
        values.push(fields.floats()?);
    }
    Ok(Keys { rate, values })
}

impl Skeleton {
    pub fn read(reader: impl Read) -> io::Result<Self> {
        Self::from_slice(&read_bytes(reader, MAX_BYTES)?)
    }

    pub fn from_slice(bytes: &[u8]) -> io::Result<Self> {
        if bytes.len() > MAX_BYTES {
            return Err(invalid("skeleton exceeds the reader size limit"));
        }
        Self::parse(bytes, Layout::Current)
            .or_else(|current_error| Self::parse(bytes, Layout::Legacy).map_err(|_| current_error))
    }

    fn parse(bytes: &[u8], layout: Layout) -> io::Result<Self> {
        let mut fields = Fields(bytes);
        let mut joints = Vec::new();
        let mut pending = vec![(None, 1)];
        while let Some((parent, remaining)) = pending.last_mut() {
            let parent = *parent;
            *remaining -= 1;
            if *remaining == 0 {
                pending.pop();
            }
            let index = joints.len();
            if index == MAX_JOINTS {
                return Err(invalid("too many joints"));
            }
            let joint = Joint {
                name: fields.string(255)?,
                parent,
                position: fields.floats()?,
                rotation: fields.floats()?,
                scale: fields.floats()?,
                position_keys: Track::parse(&mut fields)?,
                rotation_keys: Track::parse(&mut fields)?,
                scale_keys: Track::parse(&mut fields)?,
                orientation_keys: match layout {
                    Layout::Current => Track::parse(&mut fields)?,
                    Layout::Legacy => Track::Empty(0),
                },
            };
            let children =
                usize::try_from(fields.i32()?).map_err(|_| invalid("negative joint child count"))?;
            // A joint occupies at least 60 bytes even in the legacy layout.
            if children > fields.0.len() / 60 {
                return Err(invalid("truncated joint children"));
            }
            if children != 0 {
                pending.push((Some(index), children));
            }
            joints.push(joint);
        }
        fields.finish()?;
        Ok(Self { layout, joints })
    }
}
