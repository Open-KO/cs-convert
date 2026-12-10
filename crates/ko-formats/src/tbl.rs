//! Obfuscated stock data tables (51g §1).

use std::{
    collections::BTreeMap,
    io::{self, Read},
};

const MAX_BYTES: usize = 16 * 1024 * 1024;
const MAX_CELLS: usize = 1_000_000;
const MAX_COLUMNS: usize = 1024;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
#[repr(u32)]
pub enum Column {
    I8 = 1,
    U8 = 2,
    I16 = 3,
    U16 = 4,
    I32 = 5,
    U32 = 6,
    String = 7,
    F32 = 8,
    F64 = 9,
}

#[derive(Debug, PartialEq)]
pub enum Cell {
    I8(i8),
    U8(u8),
    I16(i16),
    U16(u16),
    I32(i32),
    U32(u32),
    /// The reading table decides which text encoding applies to the cell.
    String(Vec<u8>),
    F32(f32),
    F64(f64),
}

impl Cell {
    pub fn string_bytes(&self) -> Option<&[u8]> {
        match self {
            Self::String(bytes) => Some(bytes),
            _ => None,
        }
    }
}

#[derive(Debug)]
pub struct Table {
    pub columns: Vec<Column>,
    /// The first column is used as the key. The cells still include that column.
    pub rows: BTreeMap<u32, Vec<Cell>>,
    /// First occurrence of each key, in source order.
    pub row_order: Vec<u32>,
    pub duplicate_rows: usize,
    pub trailing_bytes: usize,
}

impl Table {
    pub fn read(reader: impl Read) -> io::Result<Self> {
        let mut bytes = Vec::new();
        reader.take(MAX_BYTES as u64 + 1).read_to_end(&mut bytes)?;
        Self::decode(bytes)
    }

    pub fn from_slice(bytes: &[u8]) -> io::Result<Self> {
        if bytes.len() > MAX_BYTES {
            return Err(invalid("table exceeds the reader size limit"));
        }
        Self::decode(bytes.to_vec())
    }

    fn decode(mut bytes: Vec<u8>) -> io::Result<Self> {
        if bytes.len() > MAX_BYTES {
            return Err(invalid("table exceeds the reader size limit"));
        }
        let mut key = 0x0816_u16;
        for byte in &mut bytes {
            let stored = *byte;
            *byte = stored ^ (key >> 8) as u8;
            key = key
                .wrapping_add(u16::from(stored))
                .wrapping_mul(0x6081)
                .wrapping_add(0x1608);
        }

        let mut fields = bytes.as_slice();
        let column_count = count(&mut fields)?;
        if !(1..=MAX_COLUMNS).contains(&column_count) || column_count > fields.len() / 4 {
            return Err(invalid("invalid table column count"));
        }
        let columns = (0..column_count)
            .map(|_| Column::read(&mut fields))
            .collect::<io::Result<Vec<_>>>()?;
        if columns.first() != Some(&Column::U32) {
            return Err(invalid("table key must be a u32"));
        }
        let row_count = count(&mut fields)?;
        let row_bytes: usize = columns.iter().map(|column| column.min_bytes()).sum();
        if row_count > MAX_CELLS / column_count || row_count > fields.len() / row_bytes {
            return Err(invalid("invalid table row count"));
        }
        let mut rows = BTreeMap::new();
        let mut row_order = Vec::new();
        for _ in 0..row_count {
            let key = u32::from_le_bytes(array(&mut fields)?);
            let mut cells = Vec::with_capacity(column_count);
            cells.push(Cell::U32(key));
            for column in &columns[1..] {
                cells.push(column.read_cell(&mut fields)?);
            }
            if let std::collections::btree_map::Entry::Vacant(entry) = rows.entry(key) {
                row_order.push(key);
                entry.insert(cells);
            }
        }
        Ok(Self {
            columns,
            duplicate_rows: row_count - rows.len(),
            rows,
            row_order,
            trailing_bytes: fields.len(),
        })
    }
}

impl Column {
    fn read(fields: &mut &[u8]) -> io::Result<Self> {
        match u32::from_le_bytes(array(fields)?) {
            1 => Ok(Self::I8),
            2 => Ok(Self::U8),
            3 => Ok(Self::I16),
            4 => Ok(Self::U16),
            5 => Ok(Self::I32),
            6 => Ok(Self::U32),
            7 => Ok(Self::String),
            8 => Ok(Self::F32),
            9 => Ok(Self::F64),
            _ => Err(invalid("invalid table column type")),
        }
    }

    fn min_bytes(self) -> usize {
        match self {
            Self::I8 | Self::U8 => 1,
            Self::I16 | Self::U16 => 2,
            Self::I32 | Self::U32 | Self::String | Self::F32 => 4,
            Self::F64 => 8,
        }
    }

    fn read_cell(self, fields: &mut &[u8]) -> io::Result<Cell> {
        Ok(match self {
            Self::I8 => Cell::I8(i8::from_le_bytes(array(fields)?)),
            Self::U8 => Cell::U8(u8::from_le_bytes(array(fields)?)),
            Self::I16 => Cell::I16(i16::from_le_bytes(array(fields)?)),
            Self::U16 => Cell::U16(u16::from_le_bytes(array(fields)?)),
            Self::I32 => Cell::I32(i32::from_le_bytes(array(fields)?)),
            Self::U32 => Cell::U32(u32::from_le_bytes(array(fields)?)),
            Self::String => {
                let len = i32::from_le_bytes(array(fields)?).max(0) as usize;
                let (string, rest) = fields
                    .split_at_checked(len)
                    .ok_or_else(|| invalid("truncated table string"))?;
                *fields = rest;
                Cell::String(string.to_vec())
            }
            Self::F32 => Cell::F32(f32::from_le_bytes(array(fields)?)),
            Self::F64 => Cell::F64(f64::from_le_bytes(array(fields)?)),
        })
    }
}

fn count(fields: &mut &[u8]) -> io::Result<usize> {
    usize::try_from(i32::from_le_bytes(array(fields)?)).map_err(|_| invalid("negative table count"))
}

fn array<const N: usize>(fields: &mut &[u8]) -> io::Result<[u8; N]> {
    let mut bytes = [0; N];
    fields.read_exact(&mut bytes)?;
    Ok(bytes)
}

fn invalid(reason: &'static str) -> io::Error {
    io::Error::new(io::ErrorKind::InvalidData, reason)
}
