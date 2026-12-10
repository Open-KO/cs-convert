use std::io::{self, Read};

use crate::{
    n3vmesh::invalid,
    tbl::{Cell, Column, Table},
    text::decode_cp949,
};

#[derive(Debug, PartialEq, Eq)]
pub struct FxTable {
    pub rows: Vec<FxRow>,
    pub duplicate_rows: usize,
    pub trailing_bytes: usize,
}

#[derive(Debug, PartialEq, Eq)]
pub struct FxRow {
    pub id: u32,
    pub description: String,
    pub bundle: String,
    pub sound_id: i32,
    pub area_flag: u8,
}

impl FxTable {
    pub fn read(input: impl Read) -> io::Result<Self> {
        Self::from_table(&Table::read(input)?)
    }

    pub fn from_table(table: &Table) -> io::Result<Self> {
        use Column::{I32, String, U8, U32};
        if table.columns != [U32, String, String, I32, U8] {
            return Err(invalid("invalid fx.tbl columns"));
        }
        let rows = table
            .rows
            .values()
            .map(|row| {
                let [
                    Cell::U32(id),
                    Cell::String(description),
                    Cell::String(bundle),
                    Cell::I32(sound_id),
                    Cell::U8(area_flag),
                ] = row.as_slice()
                else {
                    return Err(invalid("invalid fx.tbl row"));
                };
                Ok(FxRow {
                    id: *id,
                    description: decode(description)?,
                    bundle: decode(bundle)?,
                    sound_id: *sound_id,
                    area_flag: *area_flag,
                })
            })
            .collect::<io::Result<_>>()?;
        Ok(Self {
            rows,
            duplicate_rows: table.duplicate_rows,
            trailing_bytes: table.trailing_bytes,
        })
    }
}

impl FxRow {
    /// Return the usable bundle spelling for case-insensitive client index lookup.
    /// Keep the original spelling separately for inspection and diagnostics.
    pub fn bundle_reference(&self) -> Option<&str> {
        let bundle = self.bundle.trim_end_matches(' ');
        let filename = bundle.rsplit(['/', '\\']).next()?;
        let (_, ext) = filename.rsplit_once('.')?;
        (!bundle.contains('%') && ext.eq_ignore_ascii_case("fxb")).then_some(bundle)
    }
}

/// Columns from 51g §2.6 needed to find and classify item glow candidates.
#[derive(Debug, PartialEq, Eq)]
pub struct ItemBaseEffects {
    pub item_id: u32,
    pub extension_table: u8,
    pub item_kind: u8,
    pub wear_position: u8,
    /// The raw value. The elemental effect ID is this column divided by 1000.
    pub element_effect: u32,
}

impl ItemBaseEffects {
    pub fn from_table(table: &Table) -> io::Result<Vec<Self>> {
        use Column::{U8, U32};
        let columns = [(1, U32), (2, U8), (11, U8), (13, U8), (26, U32)];
        project(table, columns, |cells| {
            let [
                Some(Cell::U32(item_id)),
                Some(Cell::U8(extension_table)),
                Some(Cell::U8(item_kind)),
                Some(Cell::U8(wear_position)),
                Some(Cell::U32(element_effect)),
            ] = cells
            else {
                return Err(invalid("invalid item base effect row"));
            };
            Ok(Self {
                item_id: *item_id,
                extension_table: *extension_table,
                item_kind: *item_kind,
                wear_position: *wear_position,
                element_effect: *element_effect,
            })
        })
    }
}

/// Columns from 51g §2.7 that accompany the extension's weapon effect ID.
#[derive(Debug, PartialEq, Eq)]
pub struct ItemExtensionEffects {
    pub extension_id: u32,
    pub owning_base_item: u32,
    pub weapon_effect: u32,
    pub variant_kind: u8,
    /// Fire, ice, lightning and poison damage, in that order.
    pub elemental_damage: [u8; 4],
}

impl ItemExtensionEffects {
    pub fn from_table(table: &Table) -> io::Result<Vec<Self>> {
        use Column::{U8, U32};
        let columns = [
            (1, U32),
            (3, U32),
            (5, U32),
            (8, U8),
            (22, U8),
            (23, U8),
            (24, U8),
            (25, U8),
        ];
        project(table, columns, |cells| {
            let [
                Some(Cell::U32(extension_id)),
                Some(Cell::U32(owning_base_item)),
                Some(Cell::U32(weapon_effect)),
                Some(Cell::U8(variant_kind)),
                Some(Cell::U8(fire)),
                Some(Cell::U8(ice)),
                Some(Cell::U8(lightning)),
                Some(Cell::U8(poison)),
            ] = cells
            else {
                return Err(invalid("invalid item extension effect row"));
            };
            Ok(Self {
                extension_id: *extension_id,
                owning_base_item: *owning_base_item,
                weapon_effect: *weapon_effect,
                variant_kind: *variant_kind,
                elemental_damage: [*fire, *ice, *lightning, *poison],
            })
        })
    }
}

fn project<R, const N: usize>(
    table: &Table,
    columns: [(usize, Column); N],
    read: impl Fn([Option<&Cell>; N]) -> io::Result<R>,
) -> io::Result<Vec<R>> {
    if columns
        .iter()
        .any(|&(number, kind)| table.columns.get(number - 1) != Some(&kind))
    {
        return Err(invalid("invalid item effect columns"));
    }
    table
        .rows
        .values()
        .map(|row| read(columns.map(|(number, _)| row.get(number - 1))))
        .collect()
}

fn decode(bytes: &[u8]) -> io::Result<String> {
    decode_cp949(bytes)
        .map(|value| value.into_owned())
        .map_err(|error| io::Error::new(io::ErrorKind::InvalidData, error))
}
