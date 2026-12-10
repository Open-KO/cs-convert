//! Zone content and environment files (51d, 51g §2.5).

mod binary;
mod content;
mod placement;
mod sky;
mod table;

pub use content::*;
pub use placement::*;
pub use sky::*;
pub use table::*;

use std::io::{self, Read};

/// Bound input buffering independently of counts in a file.
pub fn read_bytes(input: impl Read) -> io::Result<Vec<u8>> {
    use crate::n3vmesh::invalid;
    let mut bytes = Vec::new();
    input.take(binary::MAX_FILE as u64 + 1).read_to_end(&mut bytes)?;
    if bytes.len() > binary::MAX_FILE {
        return Err(invalid("zone file exceeds the reader size limit"));
    }
    Ok(bytes)
}

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum Layout {
    Current,
    Legacy,
}
