//! Client text table (51g §2.3).

use std::io::{self, Read};

use crate::tbl::{Column, Table};

use super::Rows;

pub type TextTable = Rows<TextRow>;

#[derive(Debug, PartialEq, Eq)]
pub struct TextRow {
    pub id: u32,
    /// Decoded display text with original line breaks, markup and format tokens.
    pub text: String,
}

impl TextTable {
    pub fn read(input: impl Read) -> io::Result<Self> {
        Self::from_table(&Table::read(input)?)
    }

    pub fn from_slice(bytes: &[u8]) -> io::Result<Self> {
        Self::from_table(&Table::from_slice(bytes)?)
    }

    pub fn from_table(table: &Table) -> io::Result<Self> {
        Self::project(table, &[Column::U32, Column::String], |row| {
            Ok(TextRow {
                id: row.u32()?,
                text: row.windows1252()?,
            })
        })
    }
}
