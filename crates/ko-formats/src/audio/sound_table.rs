use std::{collections::BTreeMap, io};

use crate::{
    tbl::{Cell, Column, Table},
    text::decode_cp949,
};

use super::invalid;

#[derive(Debug, PartialEq, Eq)]
pub struct SoundRow {
    /// The original client-root relative path. Empty means silence.
    pub path: String,
    pub kind: i32,
    pub instance_count: i32,
}

#[derive(Debug)]
pub struct SoundTable {
    /// Keyed by sound ID, with the first row kept on duplicates.
    pub rows: BTreeMap<u32, SoundRow>,
    pub duplicate_rows: usize,
    pub trailing_bytes: usize,
}

impl SoundTable {
    pub fn from_slice(bytes: &[u8]) -> io::Result<Self> {
        Self::decode(Table::from_slice(bytes)?)
    }

    pub fn read(reader: impl io::Read) -> io::Result<Self> {
        Self::decode(Table::read(reader)?)
    }

    fn decode(table: Table) -> io::Result<Self> {
        if table.columns != [Column::U32, Column::String, Column::I32, Column::I32] {
            return Err(invalid("unexpected sound.tbl column schema"));
        }
        let rows = table
            .rows
            .into_iter()
            .map(|(id, cells)| {
                let [
                    Cell::U32(_),
                    Cell::String(path),
                    Cell::I32(kind),
                    Cell::I32(instance_count),
                ] = cells.as_slice()
                else {
                    return Err(invalid("unexpected sound.tbl row schema"));
                };
                let path = decode_cp949(path)
                    .map_err(|error| io::Error::new(io::ErrorKind::InvalidData, error))?
                    .into_owned();
                Ok((
                    id,
                    SoundRow {
                        path,
                        kind: *kind,
                        instance_count: *instance_count,
                    },
                ))
            })
            .collect::<io::Result<_>>()?;
        Ok(Self {
            rows,
            duplicate_rows: table.duplicate_rows,
            trailing_bytes: table.trailing_bytes,
        })
    }
}
