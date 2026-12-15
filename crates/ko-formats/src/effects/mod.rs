//! Stock effect bundles, attachment plugs and table columns (51e and 51g).

mod bundle;
/// Synthetic bundles of every version the readers read, for tests (51e §1.11).
pub mod fixture;
mod parts;
mod plug;
mod tables;

#[cfg(test)]
mod tests;

pub use bundle::*;
pub use parts::*;
pub use plug::*;
pub use tables::*;

use std::io::{self, Read};

use crate::{
    n3vmesh::{Reader, invalid},
    text::decode_cp949,
};

const MAX_FILE_BYTES: usize = 16 * 1024 * 1024;

fn read_bytes(input: impl Read) -> io::Result<Vec<u8>> {
    let mut bytes = Vec::new();
    input.take(MAX_FILE_BYTES as u64 + 1).read_to_end(&mut bytes)?;
    Ok(bytes)
}

fn check_size(bytes: &[u8]) -> io::Result<()> {
    if bytes.len() > MAX_FILE_BYTES {
        return Err(invalid("effect file exceeds the reader size limit"));
    }
    Ok(())
}

impl Reader<'_> {
    fn byte(&mut self) -> io::Result<u8> {
        let &[byte] = self.items(1, 1)? else {
            return Err(invalid("missing effect byte"));
        };
        Ok(byte)
    }

    fn bool8(&mut self) -> io::Result<bool> {
        Ok(self.byte()? != 0)
    }

    fn f32(&mut self) -> io::Result<f32> {
        let [value] = self.floats()?;
        Ok(value)
    }

    fn fixed_name(&mut self) -> io::Result<String> {
        let field = self.items(260, 1)?;
        let name = field.split(|&byte| byte == 0).next().unwrap_or_default();
        decode_cp949(name)
            .map(|name| name.into_owned())
            .map_err(|error| io::Error::new(io::ErrorKind::InvalidData, error))
    }
}
