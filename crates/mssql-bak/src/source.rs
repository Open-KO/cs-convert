//! Positioned reads over a file or a byte buffer. Every read names its exact range and is checked against the
//! source's length first, so a malformed offset is an error, never a panic or an oversized allocation.

use std::{
    cell::RefCell,
    fs::File,
    io::{Read, Seek, SeekFrom},
    path::Path,
};

use crate::error::{Error, Result};

/// A read-only byte source with positioned reads.
pub(crate) enum Source {
    File { file: RefCell<File>, len: u64 },
    Bytes(Vec<u8>),
}

impl Source {
    pub(crate) fn open(path: &Path) -> Result<Self> {
        let file = File::open(path)?;
        let len = file.metadata()?.len();
        Ok(Self::File {
            file: RefCell::new(file),
            len,
        })
    }

    pub(crate) fn len(&self) -> u64 {
        match self {
            Self::File { len, .. } => *len,
            Self::Bytes(bytes) => bytes.len() as u64,
        }
    }

    /// Fills `buf` from `offset`; the whole range must lie inside the source.
    pub(crate) fn read_at(&self, offset: u64, buf: &mut [u8]) -> Result<()> {
        let end = offset
            .checked_add(buf.len() as u64)
            .filter(|&end| end <= self.len())
            .ok_or_else(|| {
                Error::malformed(format!(
                    "read of {} bytes at offset {offset} runs past the end of the file ({} bytes)",
                    buf.len(),
                    self.len()
                ))
            })?;
        match self {
            Self::File { file, .. } => {
                let mut file = file.borrow_mut();
                file.seek(SeekFrom::Start(offset))?;
                file.read_exact(buf)?;
            }
            Self::Bytes(bytes) => {
                // In range: checked above, and `end` fits in usize because it is at most `bytes.len()`.
                buf.copy_from_slice(&bytes[offset as usize..end as usize]);
            }
        }
        Ok(())
    }
}
