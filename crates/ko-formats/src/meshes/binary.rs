use super::{MeshError, Result};

pub(super) struct Cursor<'a>(&'a [u8]);

impl<'a> Cursor<'a> {
    pub(super) fn new(bytes: &'a [u8]) -> Self {
        Self(bytes)
    }

    pub(super) fn take(&mut self, byte_count: usize) -> Result<&'a [u8]> {
        let (taken, remaining) = self
            .0
            .split_at_checked(byte_count)
            .ok_or(MeshError::Invalid("truncated mesh or material block"))?;
        self.0 = remaining;
        Ok(taken)
    }

    pub(super) fn array<const N: usize>(&mut self) -> Result<[u8; N]> {
        self.take(N)?
            .try_into()
            .map_err(|_| MeshError::Invalid("truncated field"))
    }

    pub(super) fn u32(&mut self) -> Result<u32> {
        Ok(u32::from_le_bytes(self.array()?))
    }

    pub(super) fn i32(&mut self) -> Result<i32> {
        Ok(i32::from_le_bytes(self.array()?))
    }

    pub(super) fn count(&mut self) -> Result<usize> {
        usize::try_from(self.i32()?).map_err(|_| MeshError::Invalid("negative count or index"))
    }

    pub(super) fn floats<const N: usize>(&mut self) -> Result<[f32; N]> {
        let mut floats = [0.0; N];
        for value in &mut floats {
            *value = f32::from_bits(self.u32()?);
            if !value.is_finite() {
                return Err(MeshError::Invalid("non-finite mesh or material value"));
            }
        }
        Ok(floats)
    }

    pub(super) fn records<T>(
        &mut self,
        count: usize,
        stride: usize,
        mut parse: impl FnMut(&mut Cursor<'_>) -> Result<T>,
    ) -> Result<Vec<T>> {
        let size = count
            .checked_mul(stride)
            .ok_or(MeshError::Invalid("array size overflow"))?;
        let bytes = self.take(size)?;
        let mut records = Vec::new();
        records
            .try_reserve_exact(count)
            .map_err(|_| MeshError::Invalid("cannot allocate mesh array"))?;
        for record in bytes.chunks_exact(stride) {
            let mut fields = Cursor::new(record);
            records.push(parse(&mut fields)?);
            fields.finish()?;
        }
        Ok(records)
    }

    /// The bytes not read yet.
    pub(super) fn remaining(&self) -> &'a [u8] {
        self.0
    }

    pub(super) fn finish(self) -> Result<()> {
        if !self.0.is_empty() {
            return Err(MeshError::Invalid("unexpected trailing mesh or material bytes"));
        }
        Ok(())
    }
}
