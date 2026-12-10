//! Binary fields common to the 51b readers.

use std::io::{self, Read};

use crate::text::decode_cp949;

pub(crate) fn invalid(reason: &'static str) -> io::Error {
    io::Error::new(io::ErrorKind::InvalidData, reason)
}

pub(crate) fn read_bytes(reader: impl Read, limit: usize) -> io::Result<Vec<u8>> {
    let mut bytes = Vec::new();
    reader.take(limit as u64 + 1).read_to_end(&mut bytes)?;
    if bytes.len() > limit {
        return Err(invalid("character file exceeds the reader size limit"));
    }
    Ok(bytes)
}

pub(crate) struct Fields<'a>(pub(crate) &'a [u8]);

impl<'a> Fields<'a> {
    pub(crate) fn take(&mut self, len: usize) -> io::Result<&'a [u8]> {
        let (value, rest) = self
            .0
            .split_at_checked(len)
            .ok_or_else(|| invalid("truncated character field"))?;
        self.0 = rest;
        Ok(value)
    }

    pub(crate) fn u32(&mut self) -> io::Result<u32> {
        let bytes = self.take(4)?.try_into().map_err(io::Error::other)?;
        Ok(u32::from_le_bytes(bytes))
    }

    pub(crate) fn i32(&mut self) -> io::Result<i32> {
        self.u32().map(|word| word as i32)
    }

    pub(crate) fn floats<const N: usize>(&mut self) -> io::Result<[f32; N]> {
        let mut values = [0.0; N];
        for value in &mut values {
            *value = f32::from_bits(self.u32()?);
            if !value.is_finite() {
                return Err(invalid("non-finite character field"));
            }
        }
        Ok(values)
    }

    pub(crate) fn string(&mut self, max_len: usize) -> io::Result<String> {
        let len = self.i32()?.max(0) as usize;
        if len > max_len {
            return Err(invalid("character string exceeds the reader size limit"));
        }
        decode_cp949(self.take(len)?)
            .map(|name| name.into_owned())
            .map_err(io::Error::other)
    }

    pub(crate) fn finish(self) -> io::Result<()> {
        if !self.0.is_empty() {
            return Err(invalid("unexpected trailing character bytes"));
        }
        Ok(())
    }
}
