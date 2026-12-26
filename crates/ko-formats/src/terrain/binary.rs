use super::{Error, MAX_FILE_BYTES};
use crate::{text::decode_cp949, textures::dxt};

#[derive(Clone)]
pub(super) struct Fields<'a> {
    bytes: &'a [u8],
    offset: usize,
}

impl<'a> Fields<'a> {
    pub(super) fn new(bytes: &'a [u8]) -> Result<Self, Error> {
        let fields = Self::at(bytes, 0);
        if bytes.len() > MAX_FILE_BYTES {
            return Err(fields.invalid("file", "reader size limit exceeded"));
        }
        Ok(fields)
    }

    pub(super) fn at(bytes: &'a [u8], offset: usize) -> Self {
        Self { bytes, offset }
    }

    pub(super) fn invalid(&self, field: &'static str, reason: &'static str) -> Error {
        Error::Invalid {
            offset: self.offset,
            field,
            reason,
        }
    }

    /// The next `i32`, not consumed.
    pub(super) fn peek_i32(&self) -> Option<i32> {
        let bytes = self.bytes.first_chunk::<4>()?;
        Some(i32::from_le_bytes(*bytes))
    }

    pub(super) fn remaining(&self) -> usize {
        self.bytes.len()
    }

    pub(super) fn ensure_items(&self, count: usize, size: usize, field: &'static str) -> Result<(), Error> {
        if count > self.remaining() / size {
            return Err(self.invalid(field, "count exceeds remaining bytes"));
        }
        Ok(())
    }

    pub(super) fn take(&mut self, count: usize, field: &'static str) -> Result<&'a [u8], Error> {
        let (bytes, rest) = self
            .bytes
            .split_at_checked(count)
            .ok_or_else(|| self.invalid(field, "truncated field"))?;
        self.bytes = rest;
        self.offset += count;
        Ok(bytes)
    }

    pub(super) fn i16(&mut self, field: &'static str) -> Result<i16, Error> {
        let bytes = self.take(2, field)?;
        Ok(i16::from_le_bytes([bytes[0], bytes[1]]))
    }

    pub(super) fn u32(&mut self, field: &'static str) -> Result<u32, Error> {
        let bytes = self.take(4, field)?;
        Ok(u32::from_le_bytes([bytes[0], bytes[1], bytes[2], bytes[3]]))
    }

    pub(super) fn i32(&mut self, field: &'static str) -> Result<i32, Error> {
        Ok(self.u32(field)? as i32)
    }

    pub(super) fn count(&mut self, field: &'static str) -> Result<usize, Error> {
        usize::try_from(self.i32(field)?).map_err(|_| self.invalid(field, "negative count"))
    }

    /// A count stored XOR `mask` (0 for a plain one); unmasked, it must be a valid count.
    pub(super) fn masked_count(&mut self, field: &'static str, mask: u32) -> Result<usize, Error> {
        let count = self.u32(field)? ^ mask;
        i32::try_from(count)
            .ok()
            .and_then(|count| usize::try_from(count).ok())
            .ok_or_else(|| self.invalid(field, "negative count"))
    }

    pub(super) fn floats<const N: usize>(&mut self, field: &'static str) -> Result<[f32; N], Error> {
        let mut values = [0.0; N];
        for value in &mut values {
            *value = f32::from_bits(self.u32(field)?);
            if !value.is_finite() {
                return Err(self.invalid(field, "non-finite float"));
            }
        }
        Ok(values)
    }

    pub(super) fn fixed_name(&mut self, len: usize, field: &'static str) -> Result<String, Error> {
        let bytes = self.take(len, field)?;
        let end = bytes
            .iter()
            .position(|&byte| byte == 0)
            .ok_or_else(|| self.invalid(field, "missing NUL terminator"))?;
        self.decode(&bytes[..end], field)
    }

    pub(super) fn terminated_name(&mut self, len: usize, field: &'static str) -> Result<String, Error> {
        let bytes = self
            .take(len, field)?
            .strip_suffix(&[0])
            .filter(|bytes| !bytes.contains(&0))
            .ok_or_else(|| self.invalid(field, "expected a single trailing NUL"))?;
        self.decode(bytes, field)
    }

    pub(super) fn encrypted_name(
        &mut self,
        [mut key, multiplier, addend]: [u16; 3],
        field: &'static str,
    ) -> Result<String, Error> {
        let len = self.i32(field)?.max(0) as usize;
        if len > 4096 {
            return Err(self.invalid(field, "reader name size limit exceeded"));
        }
        let encrypted = self.take(len, field)?;
        let mut plain = Vec::new();
        for &byte in encrypted {
            let decoded = byte ^ (key >> 8) as u8;
            if decoded == 0 {
                break;
            }
            plain.push(decoded);
            key = key
                .wrapping_add(u16::from(byte))
                .wrapping_mul(multiplier)
                .wrapping_add(addend);
        }
        self.decode(&plain, field)
    }

    fn decode(&self, bytes: &[u8], field: &'static str) -> Result<String, Error> {
        decode_cp949(bytes)
            .map(|name| name.into_owned())
            .map_err(|_| self.invalid(field, "invalid CP949 text"))
    }

    pub(super) fn texture(&mut self) -> Result<dxt::Record, Error> {
        let before = self.bytes.len();
        let record = dxt::read_prefix(&mut self.bytes).map_err(|source| Error::Texture {
            offset: self.offset,
            source,
        })?;
        self.offset += before - self.bytes.len();
        Ok(record)
    }

    pub(super) fn finish(self, field: &'static str) -> Result<(), Error> {
        if self.remaining() != 0 {
            return Err(self.invalid(field, "trailing bytes"));
        }
        Ok(())
    }
}
