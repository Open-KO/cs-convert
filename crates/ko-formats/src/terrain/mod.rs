//! Terrain, colour maps, light maps and embedded water (51c).

mod binary;
pub mod gtd;
pub mod tct;
pub mod tlt;
pub mod water;

use std::{error, fmt};

use crate::textures::dxt;

pub const TILES_PER_PATCH: usize = 8;
pub const MAX_FILE_BYTES: usize = 128 * 1024 * 1024;
const MAX_PATCHES_PER_SIDE: usize = 512;

#[derive(Debug)]
pub enum Error {
    OldLayout {
        version: i32,
        samples_per_side: usize,
    },
    Invalid {
        offset: usize,
        field: &'static str,
        reason: &'static str,
    },
    Texture {
        offset: usize,
        source: dxt::Error,
    },
}

impl fmt::Display for Error {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::OldLayout {
                version,
                samples_per_side,
            } => write!(
                f,
                "unsupported old GTD layout version {version} ({samples_per_side} samples per side)"
            ),
            Self::Invalid {
                offset,
                field,
                reason,
            } => {
                write!(f, "invalid {field} at byte {offset}: {reason}")
            }
            Self::Texture { offset, source } => write!(f, "texture at byte {offset}: {source}"),
        }
    }
}

impl error::Error for Error {
    fn source(&self) -> Option<&(dyn error::Error + 'static)> {
        match self {
            Self::Texture { source, .. } => Some(source),
            _ => None,
        }
    }
}
