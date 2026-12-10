use super::{CharacterError, MAX_FILE_BYTES, Result};
use crate::{meshes::material::Material, text::decode_cp949};

pub(super) struct Cursor<'a>(&'a [u8]);

impl<'a> Cursor<'a> {
    pub fn new(bytes: &'a [u8]) -> Result<Self> {
        if bytes.len() > MAX_FILE_BYTES {
            return Err(CharacterError::Invalid("character file exceeds the byte limit"));
        }
        Ok(Self(bytes))
    }

    pub fn remaining(&self) -> &'a [u8] {
        self.0
    }

    pub fn take(&mut self, count: usize) -> Result<&'a [u8]> {
        let (bytes, rest) = self
            .0
            .split_at_checked(count)
            .ok_or(CharacterError::Invalid("truncated character record"))?;
        self.0 = rest;
        Ok(bytes)
    }

    fn array<const N: usize>(&mut self) -> Result<[u8; N]> {
        self.take(N)?
            .try_into()
            .map_err(|_| CharacterError::Invalid("truncated field"))
    }

    pub fn u16(&mut self) -> Result<u16> {
        Ok(u16::from_le_bytes(self.array()?))
    }

    pub fn u32(&mut self) -> Result<u32> {
        Ok(u32::from_le_bytes(self.array()?))
    }

    pub fn i32(&mut self) -> Result<i32> {
        Ok(i32::from_le_bytes(self.array()?))
    }

    pub fn floats<const N: usize>(&mut self) -> Result<[f32; N]> {
        let values = self.raw_floats()?;
        if values.iter().any(|value| !value.is_finite()) {
            return Err(CharacterError::Invalid("non-finite character field"));
        }
        Ok(values)
    }

    pub fn raw_floats<const N: usize>(&mut self) -> Result<[f32; N]> {
        let mut values = [0.0; N];
        for value in &mut values {
            *value = f32::from_bits(self.u32()?);
        }
        Ok(values)
    }

    pub fn string(&mut self, max_bytes: usize) -> Result<String> {
        let len = self.i32()?.max(0) as usize;
        if len > max_bytes {
            return Err(CharacterError::Invalid("character string exceeds its byte limit"));
        }
        Ok(decode_cp949(self.take(len)?)
            .map_err(|_| CharacterError::Invalid("invalid CP949 character string"))?
            .into_owned())
    }

    pub fn name(&mut self) -> Result<String> {
        self.string(255)
    }

    pub fn path(&mut self) -> Result<String> {
        self.string(4096)
    }

    pub fn material(&mut self) -> Result<Material> {
        Ok(Material::from_slice(self.take(Material::BYTE_LEN)?)?)
    }

    pub fn records<T>(
        &mut self,
        count: usize,
        min_stride: usize,
        mut read: impl FnMut(&mut Self) -> Result<T>,
    ) -> Result<Vec<T>> {
        if count > self.0.len() / min_stride {
            return Err(CharacterError::Invalid("character array exceeds the input"));
        }
        (0..count).map(|_| read(self)).collect()
    }

    pub fn finish(self) -> Result<()> {
        if !self.0.is_empty() {
            return Err(CharacterError::Invalid("unexpected trailing character bytes"));
        }
        Ok(())
    }
}
