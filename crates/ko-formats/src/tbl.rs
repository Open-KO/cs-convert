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

    fn decode(bytes: Vec<u8>) -> io::Result<Self> {
        if bytes.len() > MAX_BYTES {
            return Err(invalid("table exceeds the reader size limit"));
        }
        let bytes = deobfuscate(bytes);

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

/// Where one column of an adapted table (`adapt`) takes its cells from.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Fill {
    /// The source table's column with this index (from 0), whose type must equal the target column's.
    Column(usize),
    /// The type's zero: 0, or an empty string.
    Zero,
}

/// Rewrites a stock table (51g §1) into another column layout: the source must have exactly `source` columns, and
/// the result has `target` columns, each filled as `fill` says. Every stored row is rewritten in source order,
/// duplicate keys and bytes after the last row included, so the result reads as the source would, in the target
/// layout. The result is obfuscated as stock tables are.
pub fn adapt(bytes: &[u8], source: &[Column], target: &[Column], fill: &[Fill]) -> io::Result<Vec<u8>> {
    if bytes.len() > MAX_BYTES {
        return Err(invalid("table exceeds the reader size limit"));
    }
    if target.len() != fill.len()
        || target.first() != Some(&Column::U32)
        || fill.first() != Some(&Fill::Column(0))
    {
        return Err(invalid("invalid table adaptation"));
    }
    for (column, fill) in target.iter().zip(fill) {
        if let Fill::Column(index) = fill
            && source.get(*index) != Some(column)
        {
            return Err(invalid("invalid table adaptation"));
        }
    }
    let plain = deobfuscate(bytes.to_vec());
    let mut fields = plain.as_slice();
    let column_count = count(&mut fields)?;
    if column_count != source.len() || column_count > fields.len() / 4 {
        return Err(invalid("unexpected table column count"));
    }
    let columns = (0..column_count)
        .map(|_| Column::read(&mut fields))
        .collect::<io::Result<Vec<_>>>()?;
    if columns != source {
        return Err(invalid("unexpected table column types"));
    }
    let row_count = count(&mut fields)?;
    let mut out = Vec::with_capacity(plain.len() + row_count * 8);
    out.extend_from_slice(&(target.len() as i32).to_le_bytes());
    for column in target {
        out.extend_from_slice(&(*column as u32).to_le_bytes());
    }
    out.extend_from_slice(&(row_count as i32).to_le_bytes());
    let mut cells = Vec::with_capacity(source.len());
    for _ in 0..row_count {
        cells.clear();
        for column in source {
            let start = fields;
            column.read_cell(&mut fields)?;
            cells.push(&start[..start.len() - fields.len()]);
        }
        for (column, fill) in target.iter().zip(fill) {
            match fill {
                Fill::Column(index) => out.extend_from_slice(cells[*index]),
                Fill::Zero => out.extend(std::iter::repeat_n(0, column.min_bytes())),
            }
        }
    }
    out.extend_from_slice(fields);
    Ok(obfuscate(out))
}

/// 51g §1.2: the table obfuscation, as the stock tables are stored.
pub fn obfuscate(mut bytes: Vec<u8>) -> Vec<u8> {
    let mut key = 0x0816_u16;
    for byte in &mut bytes {
        let stored = *byte ^ (key >> 8) as u8;
        *byte = stored;
        key = key
            .wrapping_add(u16::from(stored))
            .wrapping_mul(0x6081)
            .wrapping_add(0x1608);
    }
    bytes
}

fn deobfuscate(mut bytes: Vec<u8>) -> Vec<u8> {
    let mut key = 0x0816_u16;
    for byte in &mut bytes {
        let stored = *byte;
        *byte = stored ^ (key >> 8) as u8;
        key = key
            .wrapping_add(u16::from(stored))
            .wrapping_mul(0x6081)
            .wrapping_add(0x1608);
    }
    bytes
}

/// The column types of a stock table (51g §1), from its header alone.
pub fn columns(bytes: &[u8]) -> io::Result<Vec<Column>> {
    // The header is at most 4 + 4 × MAX_COLUMNS bytes; the obfuscation runs from the first byte.
    let plain = deobfuscate(bytes[..bytes.len().min(4 + 4 * MAX_COLUMNS)].to_vec());
    let mut fields = plain.as_slice();
    let column_count = count(&mut fields)?;
    if !(1..=MAX_COLUMNS).contains(&column_count) || column_count > fields.len() / 4 {
        return Err(invalid("invalid table column count"));
    }
    (0..column_count).map(|_| Column::read(&mut fields)).collect()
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

#[cfg(test)]
mod tests {
    use super::*;

    /// A synthetic table: the header, the rows' raw cell bytes, then `trailing`.
    fn table(columns: &[Column], rows: &[Vec<u8>], trailing: &[u8]) -> Vec<u8> {
        let mut plain = (columns.len() as i32).to_le_bytes().to_vec();
        for column in columns {
            plain.extend_from_slice(&(*column as u32).to_le_bytes());
        }
        plain.extend_from_slice(&(rows.len() as i32).to_le_bytes());
        for row in rows {
            plain.extend_from_slice(row);
        }
        plain.extend_from_slice(trailing);
        obfuscate(plain)
    }

    fn row(key: u32, text: &[u8], number: u8) -> Vec<u8> {
        let mut bytes = key.to_le_bytes().to_vec();
        bytes.extend_from_slice(&(text.len() as i32).to_le_bytes());
        bytes.extend_from_slice(text);
        bytes.push(number);
        bytes
    }

    #[test]
    fn obfuscation_round_trips_through_the_reader() {
        let bytes = table(
            &[Column::U32, Column::String, Column::U8],
            &[row(7, b"ab", 3)],
            &[],
        );
        let table = Table::from_slice(&bytes).unwrap();
        assert_eq!(table.columns, [Column::U32, Column::String, Column::U8]);
        assert_eq!(
            table.rows[&7],
            [Cell::U32(7), Cell::String(b"ab".to_vec()), Cell::U8(3)]
        );
        assert_eq!(columns(&bytes).unwrap(), table.columns);
    }

    #[test]
    fn adapt_moves_columns_fills_zeros_and_keeps_duplicates_and_trailing_bytes() {
        let source = [Column::U32, Column::String, Column::U8];
        let bytes = table(
            &source,
            &[row(7, b"ab", 3), row(9, b"", 4), row(7, b"x", 5)],
            &[1, 2],
        );
        let target = [
            Column::U32,
            Column::U8,
            Column::U32,
            Column::String,
            Column::String,
        ];
        let fill = [
            Fill::Column(0),
            Fill::Column(2),
            Fill::Zero,
            Fill::Column(1),
            Fill::Zero,
        ];
        let adapted = Table::from_slice(&adapt(&bytes, &source, &target, &fill).unwrap()).unwrap();
        assert_eq!(adapted.columns, target);
        assert_eq!(
            adapted.rows[&7],
            [
                Cell::U32(7),
                Cell::U8(3),
                Cell::U32(0),
                Cell::String(b"ab".to_vec()),
                Cell::String(Vec::new())
            ]
        );
        assert_eq!(adapted.rows[&9][1], Cell::U8(4));
        assert_eq!(adapted.row_order, [7, 9]);
        assert_eq!(adapted.duplicate_rows, 1);
        assert_eq!(adapted.trailing_bytes, 2);
    }

    #[test]
    fn adapt_refuses_another_source_layout_or_a_mistyped_fill() {
        let source = [Column::U32, Column::String, Column::U8];
        let bytes = table(&source, &[row(7, b"ab", 3)], &[]);
        let target = [Column::U32, Column::String];
        let other = [Column::U32, Column::String, Column::I8];
        assert!(adapt(&bytes, &other, &target, &[Fill::Column(0), Fill::Column(1)]).is_err());
        assert!(adapt(&bytes, &source, &target, &[Fill::Column(0), Fill::Column(2)]).is_err());
        assert!(adapt(&bytes, &source, &target, &[Fill::Column(0)]).is_err());
        assert!(adapt(&bytes, &source, &target, &[Fill::Column(0), Fill::Column(1)]).is_ok());
    }
}
