//! UI resource table (51g §2.4).

use std::io::{self, Read};

use crate::tbl::{Column, Table};

use super::Rows;

pub const COLUMN_COUNT: usize = 226;
const COLUMNS: [Column; COLUMN_COUNT] = {
    let mut columns = [Column::String; COLUMN_COUNT];
    columns[0] = Column::U32;
    columns
};

pub type UiTable = Rows<UiRow>;

#[derive(Debug, PartialEq, Eq)]
pub struct UiRow {
    pub nation: u32,
    /// Original path spelling, in column order, including empty entries and the target shape.
    pub paths: Vec<String>,
}

impl UiTable {
    pub fn read(input: impl Read) -> io::Result<Self> {
        Self::from_table(&Table::read(input)?)
    }

    pub fn from_slice(bytes: &[u8]) -> io::Result<Self> {
        Self::from_table(&Table::from_slice(bytes)?)
    }

    pub fn from_table(table: &Table) -> io::Result<Self> {
        Self::project(table, &COLUMNS, |row| {
            Ok(UiRow {
                nation: row.u32()?,
                paths: (1..COLUMN_COUNT)
                    .map(|_| row.cp949())
                    .collect::<io::Result<_>>()?,
            })
        })
    }
}

impl UiRow {
    /// Look up a path by its one-based column number in 51g §2.4.
    pub fn path(&self, column: usize) -> Option<&str> {
        self.paths.get(column.checked_sub(2)?).map(String::as_str)
    }
}
