//! Character-creation values (51g §2.11).

use std::io::{self, Read};

use crate::tbl::{Column, Table};

use super::{Row, Rows};

const COLUMNS: [Column; 20] = {
    use Column::{I32, String, U32};
    [
        U32, String, I32, I32, I32, I32, I32, I32, U32, U32, U32, U32, U32, U32, U32, U32, U32, U32, U32, U32,
    ]
};

pub type CreationTable = Rows<CreationRow>;

#[derive(Debug, PartialEq, Eq)]
pub struct CreationRow {
    pub key: u32,
    pub race_name: String,
    /// Strength, stamina, dexterity, intelligence and magic power.
    pub stats: [i32; 5],
    pub free_points: i32,
    pub right_hand: u32,
    pub left_hand: u32,
    /// Upper, lower, face, hands, feet, hair and four extra parts.
    pub body_items: [u32; 10],
}

impl CreationTable {
    pub fn read(input: impl Read) -> io::Result<Self> {
        Self::from_table(&Table::read(input)?)
    }

    pub fn from_slice(bytes: &[u8]) -> io::Result<Self> {
        Self::from_table(&Table::from_slice(bytes)?)
    }

    pub fn from_table(table: &Table) -> io::Result<Self> {
        Self::project(table, &COLUMNS, |row| {
            Ok(CreationRow {
                key: row.u32()?,
                race_name: row.cp949()?,
                stats: row.array(Row::i32)?,
                free_points: row.i32()?,
                right_hand: row.u32()?,
                left_hand: row.u32()?,
                body_items: row.array(Row::u32)?,
            })
        })
    }
}

impl CreationRow {
    pub fn race(&self) -> u32 {
        self.key / 10_000
    }

    pub fn class(&self) -> u32 {
        self.key % 10_000
    }
}
