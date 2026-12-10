//! Stock position-only collision meshes (51a §3).

use std::io::{self, ErrorKind, Read};

use crate::text::decode_cp949;

#[derive(Debug, PartialEq)]
pub struct CollisionMesh {
    pub name: String,
    pub oversized_name: bool,
    pub positions: Vec<[f32; 3]>,
    pub indices: Vec<u16>,
}

impl CollisionMesh {
    pub fn read(input: impl Read) -> io::Result<Self> {
        Self::from_slice(&read_file(input)?)
    }

    pub fn from_slice(bytes: &[u8]) -> io::Result<Self> {
        let mut r = Reader(bytes);
        let (name, oversized_name) = r.object_name()?;
        let count = r.count()?;
        let positions = r.floats_array(count)?;
        let count = r.count()?;
        let indices = r
            .items(count, 2)?
            .as_chunks::<2>()
            .0
            .iter()
            .copied()
            .map(u16::from_le_bytes)
            .collect::<Vec<_>>();
        r.finish()?;
        let corners = if indices.is_empty() {
            positions.len()
        } else {
            indices.len()
        };
        if !corners.is_multiple_of(3) {
            return Err(invalid("collision corners do not form a triangle list"));
        }
        if indices.iter().any(|&index| usize::from(index) >= positions.len()) {
            return Err(invalid("collision index is out of range"));
        }
        Ok(Self {
            name,
            oversized_name,
            positions,
            indices,
        })
    }
}

pub(crate) fn invalid(reason: &'static str) -> io::Error {
    io::Error::new(ErrorKind::InvalidData, reason)
}

pub(crate) fn read_file(input: impl Read) -> io::Result<Vec<u8>> {
    const LIMIT: u64 = 16 * 1024 * 1024;
    let mut bytes = Vec::new();
    input.take(LIMIT + 1).read_to_end(&mut bytes)?;
    if bytes.len() as u64 > LIMIT {
        return Err(invalid(
            "stock shape or collision mesh exceeds the file size limit",
        ));
    }
    Ok(bytes)
}

/// Checked fields shared by the adjacent 51a readers.
pub(crate) struct Reader<'a>(pub(crate) &'a [u8]);

impl<'a> Reader<'a> {
    pub(crate) fn items(&mut self, count: usize, width: usize) -> io::Result<&'a [u8]> {
        let size = count
            .checked_mul(width)
            .ok_or_else(|| invalid("stock field size overflow"))?;
        let (bytes, rest) = self
            .0
            .split_at_checked(size)
            .ok_or_else(|| io::Error::from(ErrorKind::UnexpectedEof))?;
        self.0 = rest;
        Ok(bytes)
    }

    pub(crate) fn finish(self) -> io::Result<()> {
        if self.0.is_empty() {
            Ok(())
        } else {
            Err(invalid("unexpected bytes at end of stock file"))
        }
    }

    pub(crate) fn u32(&mut self) -> io::Result<u32> {
        let mut bytes = [0; 4];
        bytes.copy_from_slice(self.items(1, 4)?);
        Ok(u32::from_le_bytes(bytes))
    }

    pub(crate) fn i32(&mut self) -> io::Result<i32> {
        Ok(self.u32()?.cast_signed())
    }

    pub(crate) fn count(&mut self) -> io::Result<usize> {
        self.i32()?
            .try_into()
            .map_err(|_| invalid("negative stock element count"))
    }

    pub(crate) fn floats<const N: usize>(&mut self) -> io::Result<[f32; N]> {
        let mut values = [0.0; N];
        for value in &mut values {
            *value = f32::from_bits(self.u32()?);
            if !value.is_finite() {
                return Err(invalid("non-finite stock float"));
            }
        }
        Ok(values)
    }

    pub(crate) fn floats_array<const N: usize>(&mut self, count: usize) -> io::Result<Vec<[f32; N]>> {
        let mut block = Reader(self.items(count, 4 * N)?);
        (0..count).map(|_| block.floats()).collect()
    }

    pub(crate) fn string(&mut self, max: usize) -> io::Result<String> {
        let len = self.i32()?.max(0) as usize;
        if len > max {
            return Err(invalid("stock string exceeds its length limit"));
        }
        self.text(len)
    }

    pub(crate) fn object_name(&mut self) -> io::Result<(String, bool)> {
        let len = self.i32()?.max(0) as usize;
        if len >= 256 {
            // The stock caller continues immediately after the failed header.
            return Ok((String::new(), true));
        }
        Ok((self.text(len)?, false))
    }

    fn text(&mut self, len: usize) -> io::Result<String> {
        decode_cp949(self.items(len, 1)?)
            .map(|text| text.into_owned())
            .map_err(|error| io::Error::new(ErrorKind::InvalidData, error))
    }
}
