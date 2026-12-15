//! Bounded readers for the character records of 51b.

mod binary;
pub mod n3chr;
pub mod n3chrplug;
pub mod n3cpart;
pub mod n3cplug;
pub mod n3cskin;

use std::{
    error::Error,
    fmt,
    io::{self, Read},
};

const MAX_FILE_BYTES: usize = 16 * 1024 * 1024;

#[derive(Debug)]
pub enum CharacterError {
    Io(io::Error),
    Invalid(&'static str),
    Mesh(crate::meshes::MeshError),
}

impl fmt::Display for CharacterError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::Io(error) => error.fmt(f),
            Self::Invalid(reason) => f.write_str(reason),
            Self::Mesh(error) => error.fmt(f),
        }
    }
}

impl Error for CharacterError {
    fn source(&self) -> Option<&(dyn Error + 'static)> {
        match self {
            Self::Io(error) => Some(error),
            Self::Invalid(_) => None,
            Self::Mesh(error) => Some(error),
        }
    }
}

impl From<crate::meshes::MeshError> for CharacterError {
    fn from(error: crate::meshes::MeshError) -> Self {
        Self::Mesh(error)
    }
}

type Result<T> = std::result::Result<T, CharacterError>;

fn read_bytes(reader: impl Read) -> Result<Vec<u8>> {
    let mut bytes = Vec::new();
    reader
        .take(MAX_FILE_BYTES as u64 + 1)
        .read_to_end(&mut bytes)
        .map_err(CharacterError::Io)?;
    if bytes.len() > MAX_FILE_BYTES {
        return Err(CharacterError::Invalid("character file exceeds the byte limit"));
    }
    Ok(bytes)
}
