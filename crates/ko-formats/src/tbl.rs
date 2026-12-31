//! Obfuscated stock data tables (51g §1).

use std::{
    collections::BTreeMap,
    io::{self, Read},
};

const MAX_BYTES: usize = 16 * 1024 * 1024;
const MAX_CELLS: usize = 1_000_000;
const MAX_COLUMNS: usize = 1024;

/// How a table in the later container (51g §1.5) that does not decode is reported: recognised by its magic and
/// length, and its blocks or layout do not read.
pub const LATER_CONTAINER: &str = "table in the later container (51g §1.5) that does not decode";
/// How a table in no container this reader decodes is reported (CONV-065): neither the later container, nor a 51g
/// §1.2 container that parses, nor the later stream alone that parses.
pub const CONTAINER_NOT_DECODED: &str = "table container not decoded";
/// The later container's 16-byte magic (51g §1.5).
pub const LATER_MAGIC: [u8; 16] = [
    0x4c, 0x26, 0x43, 0x7f, 0x80, 0xf1, 0x57, 0x98, 0x79, 0xfc, 0xaf, 0x26, 0x86, 0xd6, 0x20, 0x8e,
];
/// The magic, then the plain length as a big-endian `u32`.
const LATER_HEADER: usize = LATER_MAGIC.len() + 4;
const LATER_BLOCK: u64 = 8;

/// A table file's container (51g §1.2, §1.5), tried in 51g §1.5's order: the later container's magic, then 1.2, then
/// the later stream alone.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Container {
    /// 51g §1.5 (1861 and later): the magic, the plain length, then whole 8-byte blocks at most 7 bytes longer than
    /// it.
    Later,
    /// 51g §1.2: the stream obfuscation over 1.3's layout, which parses.
    Stock,
    /// 51g §1.5: the later stream alone over 1.3's layout, which parses (the 1705 client, a few later tables).
    LaterStream,
    /// None of these: no table container this reader knows. It is not decoded.
    NotDecoded,
}

impl Container {
    /// The container of a whole table file.
    pub fn of(bytes: &[u8]) -> Self {
        if is_later(bytes) {
            Self::Later
        } else if bytes.len() <= MAX_BYTES && Table::decode_stock(bytes.to_vec()).is_ok() {
            Self::Stock
        } else if bytes.len() <= MAX_BYTES && Table::parse(&crate::later::later_stream(bytes)).is_ok() {
            Self::LaterStream
        } else {
            Self::NotDecoded
        }
    }

    pub fn as_str(self) -> &'static str {
        match self {
            Self::Later => "51g §1.5",
            Self::Stock => "51g §1.2",
            Self::LaterStream => "51g §1.5 stream",
            Self::NotDecoded => "not decoded",
        }
    }
}

/// 51g §1.5: the magic, and whole 8-byte blocks after the header that hold the plain length with at most 7 to spare.
fn is_later(bytes: &[u8]) -> bool {
    let Some((header, blocks)) = bytes.split_at_checked(LATER_HEADER) else {
        return false;
    };
    let (magic, length) = header.split_at(LATER_MAGIC.len());
    let plain = u64::from(u32::from_be_bytes([length[0], length[1], length[2], length[3]]));
    let blocks = blocks.len() as u64;
    magic == LATER_MAGIC
        && blocks.is_multiple_of(LATER_BLOCK)
        && blocks >= plain
        && blocks - plain < LATER_BLOCK
}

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
    /// 51g §1.5: later clients only, 8 bytes, read signed.
    I64 = 10,
}

#[derive(Debug, Clone, PartialEq)]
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
    I64(i64),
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
        // CONV-065, 51g §1.5: the later container when its magic and length rule hold; else 1.2's stream, then the
        // later stream alone.
        if is_later(&bytes) {
            let plain = crate::later::unwrap_table(&bytes).map_err(later_failure)?;
            let fields = plain
                .get(crate::later::TABLE_HEADER..)
                .ok_or_else(|| later_failure("truncated"))?;
            return Self::parse(fields).map_err(|error| later_failure(&error.to_string()));
        }
        match Self::decode_stock(bytes.clone()) {
            Ok(table) => Ok(table),
            Err(error) => Self::parse(&crate::later::later_stream(&bytes)).map_err(|_| error),
        }
    }

    /// 51g §1.2's container alone.
    fn decode_stock(bytes: Vec<u8>) -> io::Result<Self> {
        Self::parse(&deobfuscate(bytes))
    }

    fn parse(mut fields: &[u8]) -> io::Result<Self> {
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
            10 => Ok(Self::I64),
            _ => Err(invalid("invalid table column type")),
        }
    }

    /// Whether cells of this type are integers (51g §1.3, §1.5).
    pub fn is_integer(self) -> bool {
        matches!(
            self,
            Self::I8 | Self::U8 | Self::I16 | Self::U16 | Self::I32 | Self::U32 | Self::I64
        )
    }

    fn min_bytes(self) -> usize {
        match self {
            Self::I8 | Self::U8 => 1,
            Self::I16 | Self::U16 => 2,
            Self::I32 | Self::U32 | Self::String | Self::F32 => 4,
            Self::F64 | Self::I64 => 8,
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
            Self::I64 => Cell::I64(i64::from_le_bytes(array(fields)?)),
        })
    }
}

/// Where one column of an adapted table (`adapt`) takes its cells from.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Fill {
    /// The source table's column with this index (from 0), whose type must equal the target column's.
    Column(usize),
    /// The source table's integer column with this index, its value written in the target column's integer type; a
    /// value that type cannot hold is refused.
    Convert(usize),
    /// The type's zero: 0, or an empty string.
    Zero,
    /// The source table's integer column with this index, times the factor, written in the target column's integer
    /// type; a product that type cannot hold is refused. It may fill the key (a client keyed by a zone's number,
    /// whose ID is ten times it).
    Times(usize, u32),
}

/// Rewrites a stock table (51g §1) into another column layout: the source must have exactly `source` columns, and
/// the result has `target` columns, each filled as `fill` says. Every stored row is rewritten in source order,
/// duplicate keys and bytes after the last row included, so the result reads as the source would, in the target
/// layout. The source may be in any container the reader takes (51g §1.2, §1.5); the result is obfuscated as stock
/// tables are (51g §1.2).
pub fn adapt(bytes: &[u8], source: &[Column], target: &[Column], fill: &[Fill]) -> io::Result<Vec<u8>> {
    if bytes.len() > MAX_BYTES {
        return Err(invalid("table exceeds the reader size limit"));
    }
    if target.len() != fill.len()
        || target.first() != Some(&Column::U32)
        || !matches!(fill.first(), Some(Fill::Column(0) | Fill::Times(0, _)))
    {
        return Err(invalid("invalid table adaptation"));
    }
    for (column, fill) in target.iter().zip(fill) {
        let valid = match fill {
            Fill::Column(index) => source.get(*index) == Some(column),
            Fill::Convert(index) | Fill::Times(index, _) => {
                column.is_integer() && source.get(*index).is_some_and(|source| source.is_integer())
            }
            Fill::Zero => true,
        };
        if !valid {
            return Err(invalid("invalid table adaptation"));
        }
    }
    let plain = layout_bytes(bytes, source)?;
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
                Fill::Convert(index) => convert(cells[*index], source[*index], *column, 1, &mut out)?,
                Fill::Times(index, factor) => {
                    convert(
                        cells[*index],
                        source[*index],
                        *column,
                        i64::from(*factor),
                        &mut out,
                    )?;
                }
                Fill::Zero => out.extend(std::iter::repeat_n(0, column.min_bytes())),
            }
        }
    }
    out.extend_from_slice(fields);
    Ok(obfuscate(out))
}

/// 51g §1.2, §1.5: a table file's 1.3 layout, from the later container when its magic and length rule hold, else
/// from 1.2's stream, else from the later stream alone when only that gives `source`'s header.
fn layout_bytes(bytes: &[u8], source: &[Column]) -> io::Result<Vec<u8>> {
    if is_later(bytes) {
        let plain = crate::later::unwrap_table(bytes).map_err(later_failure)?;
        return plain
            .get(crate::later::TABLE_HEADER..)
            .map(<[u8]>::to_vec)
            .ok_or_else(|| later_failure("truncated"));
    }
    let stock = deobfuscate(bytes.to_vec());
    let has_source = |plain: &[u8]| header_columns(plain).is_ok_and(|found| found == source);
    if !has_source(&stock) {
        let streamed = crate::later::later_stream(bytes);
        if has_source(&streamed) {
            return Ok(streamed);
        }
    }
    Ok(stock)
}

/// One integer cell of type `from`, times `factor`, written as type `to`; a value `to` cannot hold is refused.
fn convert(mut cell: &[u8], from: Column, to: Column, factor: i64, out: &mut Vec<u8>) -> io::Result<()> {
    let value = match from.read_cell(&mut cell)? {
        Cell::I8(value) => i64::from(value),
        Cell::U8(value) => i64::from(value),
        Cell::I16(value) => i64::from(value),
        Cell::U16(value) => i64::from(value),
        Cell::I32(value) => i64::from(value),
        Cell::U32(value) => i64::from(value),
        Cell::I64(value) => value,
        _ => return Err(invalid("invalid table adaptation")),
    };
    let range = || invalid("table cell out of range for the adapted column type");
    let value = value.checked_mul(factor).ok_or_else(range)?;
    match to {
        Column::I8 => out.extend(i8::try_from(value).map_err(|_| range())?.to_le_bytes()),
        Column::U8 => out.extend(u8::try_from(value).map_err(|_| range())?.to_le_bytes()),
        Column::I16 => out.extend(i16::try_from(value).map_err(|_| range())?.to_le_bytes()),
        Column::U16 => out.extend(u16::try_from(value).map_err(|_| range())?.to_le_bytes()),
        Column::I32 => out.extend(i32::try_from(value).map_err(|_| range())?.to_le_bytes()),
        Column::U32 => out.extend(u32::try_from(value).map_err(|_| range())?.to_le_bytes()),
        Column::I64 => out.extend(value.to_le_bytes()),
        _ => return Err(invalid("invalid table adaptation")),
    }
    Ok(())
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
    // 51g §1.5: a later container is unwrapped whole (its blocks hide the header).
    if crate::later::is_table_container(bytes) {
        let plain = crate::later::unwrap_table(bytes).map_err(invalid)?;
        return header_columns(
            plain
                .get(crate::later::TABLE_HEADER..)
                .ok_or_else(|| invalid("truncated later table"))?,
        );
    }
    // The header is at most 4 + 4 × MAX_COLUMNS bytes; the obfuscation runs from the first byte.
    let head = &bytes[..bytes.len().min(4 + 4 * MAX_COLUMNS)];
    header_columns(&deobfuscate(head.to_vec()))
        .or_else(|error| header_columns(&crate::later::later_stream(head)).map_err(|_| error))
}

fn header_columns(mut fields: &[u8]) -> io::Result<Vec<Column>> {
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

/// A later container whose blocks or layout do not read.
fn later_failure(reason: &str) -> io::Error {
    io::Error::new(io::ErrorKind::InvalidData, format!("{LATER_CONTAINER}: {reason}"))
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

    /// A file in the later container (51g §1.5): the magic, the plain length big-endian, then whole 8-byte blocks.
    /// The blocks' bytes are arbitrary: nothing of them is decoded.
    fn later(plain: u32) -> Vec<u8> {
        let mut bytes = LATER_MAGIC.to_vec();
        bytes.extend(plain.to_be_bytes());
        bytes.extend(std::iter::repeat_n(0x3c, plain.div_ceil(8) as usize * 8));
        bytes
    }

    // CONV-065, 51g §1.5: the later container is told by its magic and length rule, before 1.2; the reader names it
    // as found and not decoded. A file that is neither, or a 1.2 header that does not parse, is not decoded.
    #[test]
    fn containers_are_told_apart_and_the_later_one_is_not_decoded() {
        let stock = table(&[Column::U32, Column::U8], &[], &[]);
        assert_eq!(Container::of(&stock), Container::Stock);
        for plain in [0, 1, 8, 13] {
            let bytes = later(plain);
            assert_eq!(Container::of(&bytes), Container::Later, "{plain}");
            let error = Table::from_slice(&bytes).unwrap_err();
            assert!(error.to_string().starts_with(LATER_CONTAINER), "{error}");
        }
        // A length the blocks do not hold, more than 7 bytes to spare, a partial block, another magic or a short
        // file is no later container.
        let mut long = later(13);
        long[19] = 17;
        let mut spare = later(8);
        spare[19] = 0;
        let mut partial = later(8);
        partial.push(0);
        let mut magic = later(8);
        magic[0] ^= 1;
        let cut = stock[..stock.len() - 1].to_vec();
        for bytes in [long, spare, partial, magic, LATER_MAGIC.to_vec(), cut] {
            assert_eq!(Container::of(&bytes), Container::NotDecoded);
            assert!(
                !Table::from_slice(&bytes)
                    .unwrap_err()
                    .to_string()
                    .starts_with(LATER_CONTAINER)
            );
        }
    }

    // 51g §1.5: a table in the later container and one in the later stream alone both decode.
    #[test]
    fn the_later_container_and_the_later_stream_decode() {
        let stock = table(&[Column::U32, Column::I64], &[], &[]);
        let plain = deobfuscate(stock.clone());
        let mut framed = vec![0; crate::later::TABLE_HEADER];
        framed.extend_from_slice(&plain);
        let wrapped = crate::later::wrap_table(&framed);
        assert_eq!(Container::of(&wrapped), Container::Later);
        let streamed = crate::later::later_stream_encode(&plain);
        assert_eq!(Container::of(&streamed), Container::LaterStream);
        let expected = Table::from_slice(&stock).unwrap();
        for bytes in [wrapped, streamed] {
            let decoded = Table::from_slice(&bytes).unwrap();
            assert_eq!(decoded.columns, expected.columns);
            assert_eq!(decoded.rows, expected.rows);
        }
    }

    // CONV-070, 51g §1.5: a table in the later container or the later stream alone adapts as a 1.2 table does, into
    // a 1.2 table; an integer column converts to the target's integer type, and a value it cannot hold is refused.
    #[test]
    fn adapt_reads_the_later_containers_and_converts_integers() {
        let source = [Column::U32, Column::String, Column::U32];
        let mut cells = 7_u32.to_le_bytes().to_vec();
        cells.extend_from_slice(&1_i32.to_le_bytes());
        cells.push(b'a');
        cells.extend_from_slice(&300_u32.to_le_bytes());
        let stock = table(&source, &[cells], &[]);
        let plain = deobfuscate(stock.clone());
        let mut framed = vec![0; crate::later::TABLE_HEADER];
        framed.extend_from_slice(&plain);
        let target = [Column::U32, Column::I32, Column::String];
        let fill = [Fill::Column(0), Fill::Convert(2), Fill::Column(1)];
        for bytes in [
            stock,
            crate::later::wrap_table(&framed),
            crate::later::later_stream_encode(&plain),
        ] {
            let adapted = adapt(&bytes, &source, &target, &fill).unwrap();
            assert_eq!(Container::of(&adapted), Container::Stock);
            let adapted = Table::from_slice(&adapted).unwrap();
            assert_eq!(
                adapted.rows[&7],
                [Cell::U32(7), Cell::I32(300), Cell::String(b"a".to_vec())]
            );
            let narrow = [Column::U32, Column::U8];
            let error = adapt(&bytes, &source, &narrow, &[Fill::Column(0), Fill::Convert(2)]).unwrap_err();
            assert!(error.to_string().contains("out of range"), "{error}");
        }
        // A string is no integer to convert.
        let bytes = table(&source, &[], &[]);
        assert!(
            adapt(
                &bytes,
                &source,
                &target,
                &[Fill::Column(0), Fill::Convert(1), Fill::Column(1)]
            )
            .is_err()
        );
    }

    #[test]
    fn adapt_scales_an_integer_column_and_the_key() {
        let source = [Column::U32, Column::String, Column::U8];
        let bytes = table(&source, &[row(7, b"ab", 3), row(21, b"", 4)], &[]);
        let target = [Column::U32, Column::String, Column::I32];
        let fill = [Fill::Times(0, 10), Fill::Column(1), Fill::Times(2, 100)];
        let adapted = Table::from_slice(&adapt(&bytes, &source, &target, &fill).unwrap()).unwrap();
        assert_eq!(adapted.row_order, [70, 210]);
        assert_eq!(
            adapted.rows[&70],
            [Cell::U32(70), Cell::String(b"ab".to_vec()), Cell::I32(300)]
        );
        // A product the column's type cannot hold is refused, and a text column cannot be scaled.
        let narrow = [Column::U32, Column::String, Column::U8];
        assert!(adapt(&bytes, &source, &narrow, &fill).is_err());
        assert!(
            adapt(
                &bytes,
                &source,
                &target,
                &[Fill::Times(0, 10), Fill::Times(1, 2), Fill::Zero]
            )
            .is_err()
        );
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
