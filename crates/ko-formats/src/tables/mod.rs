//! Stock client tables for spec 52 MAP-126, MAP-195, MAP-197–198 and MAP-321–325.
//! Raw client-table preservation is covered by spec 53 KOP-010 and KOP-012.

pub mod creation;
pub mod items;
pub mod texts;
pub mod uis;

use std::{io, slice};

use crate::{
    n3vmesh::invalid,
    tbl::{Cell, Column, Table},
    text::decode_cp949,
};

/// A typed projection in ascending key order, with the container's read diagnostics.
#[derive(Debug, PartialEq, Eq)]
pub struct Rows<R> {
    pub rows: Vec<R>,
    pub duplicate_rows: usize,
    pub trailing_bytes: usize,
}

impl<R> Rows<R> {
    fn project(
        table: &Table,
        columns: &[Column],
        read: impl Fn(&mut Row<'_>) -> io::Result<R>,
    ) -> io::Result<Self> {
        if table.columns != columns {
            return Err(invalid("unexpected stock table columns"));
        }
        let rows = table
            .rows
            .iter()
            .map(|(&key, cells)| {
                if cells.len() != columns.len() || cells.first() != Some(&Cell::U32(key)) {
                    return Err(invalid("invalid stock table row"));
                }
                read(&mut Row(cells.iter()))
            })
            .collect::<io::Result<_>>()?;
        Ok(Self {
            rows,
            duplicate_rows: table.duplicate_rows,
            trailing_bytes: table.trailing_bytes,
        })
    }

    pub fn rows_read(&self) -> usize {
        self.rows.len().saturating_add(self.duplicate_rows)
    }
}

struct Row<'a>(slice::Iter<'a, Cell>);

macro_rules! number {
    ($name:ident, $kind:ident) => {
        fn $name(&mut self) -> io::Result<$name> {
            match self.0.next() {
                Some(Cell::$kind(value)) => Ok(*value),
                _ => Err(invalid("unexpected stock table cell type")),
            }
        }
    };
}

impl Row<'_> {
    number!(u8, U8);
    number!(i8, I8);
    number!(i16, I16);
    number!(u32, U32);
    number!(i32, I32);

    fn bytes(&mut self) -> io::Result<&[u8]> {
        self.0
            .next()
            .and_then(Cell::string_bytes)
            .ok_or_else(|| invalid("expected a stock table string"))
    }

    fn cp949(&mut self) -> io::Result<String> {
        decode_cp949(self.bytes()?)
            .map(|text| text.into_owned())
            .map_err(|error| io::Error::new(io::ErrorKind::InvalidData, error))
    }

    fn windows1252(&mut self) -> io::Result<String> {
        let (text, _) = encoding_rs::WINDOWS_1252.decode_without_bom_handling(self.bytes()?);
        Ok(text.into_owned())
    }

    /// 52 MAP-325 (Q-2285): Windows-1252 text with its cp949 punctuation read as signs.
    fn western(&mut self) -> io::Result<String> {
        Ok(crate::text::decode_western(self.bytes()?).into_owned())
    }

    fn array<T: Copy + Default, const N: usize>(
        &mut self,
        read: fn(&mut Self) -> io::Result<T>,
    ) -> io::Result<[T; N]> {
        let mut values = [T::default(); N];
        for value in &mut values {
            *value = read(self)?;
        }
        Ok(values)
    }
}
