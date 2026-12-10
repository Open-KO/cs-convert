//! Client base and extension item tables (51g §2.6–2.7).

use std::io::{self, Read};

use crate::tbl::{Column, Table};

use super::{Row, Rows};

pub const VARIANT_DIVISOR: u32 = 1000;
pub const EXTENSION_TABLES: u8 = 43;

const BASE_COLUMNS: [Column; 39] = {
    use Column::{I8, I16, I32, String, U8, U32};
    [
        U32, U8, String, String, U32, U8, U32, U32, U32, U32, U8, U8, U8, U8, U8, I16, I16, I16, I16, I16,
        I32, I32, I16, U8, U32, U32, I8, I8, U8, U8, U8, U8, U8, U8, U8, U8, U8, I32, I16,
    ]
};

const EXTENSION_COLUMNS: [Column; 53] = {
    use Column::{I16, String, U8, U32};
    [
        U32, String, U32, String, U32, U32, U32, U8, I16, I16, I16, I16, I16, I16, I16, I16, I16, I16, I16,
        I16, I16, U8, U8, U8, U8, U8, U8, U8, U8, U8, I16, I16, I16, I16, I16, I16, I16, I16, I16, I16, I16,
        I16, I16, U32, U32, I16, I16, I16, I16, I16, I16, I16, I16,
    ]
};

pub type ItemBaseTable = Rows<ItemBase>;
pub type ItemExtensionTable = Rows<ItemExtension>;

#[derive(Debug, PartialEq, Eq)]
pub struct ItemBase {
    pub item_id: u32,
    pub extension_table: u8,
    pub name: String,
    pub description: String,
    pub unused: u32,
    pub shop_filter: u8,
    pub model_resource: u32,
    pub icon_resource: u32,
    pub attack_sound: u32,
    pub struck_sound: u32,
    pub item_kind: u8,
    pub robe: u8,
    pub wear_position: u8,
    pub race: u8,
    pub class: u8,
    pub damage: i16,
    pub attack_interval: i16,
    pub reach: i16,
    pub weight: i16,
    pub durability: i16,
    pub price: i32,
    pub sale_kind: i32,
    pub armour_class: i16,
    pub stacking: u8,
    pub use_skill: u32,
    pub element_effect: u32,
    pub level_min: i8,
    pub level_max: i8,
    pub rank: u8,
    pub title: u8,
    /// Strength, stamina, dexterity, intelligence and magic power requirements.
    pub required_stats: [u8; 5],
    pub shop_group: u8,
    pub grade: u8,
    pub national_point_price: i32,
    pub fixed_shop_slot: i16,
}

#[derive(Debug, PartialEq, Eq)]
pub struct ItemExtension {
    pub extension_id: u32,
    pub name: String,
    pub owning_base_item: u32,
    pub designer_note: String,
    pub weapon_effect: u32,
    pub model_resource: u32,
    pub icon_resource: u32,
    pub variant_kind: u8,
    pub damage: i16,
    pub attack_interval_percent: i16,
    pub hit_rate: i16,
    pub evasion_rate: i16,
    pub durability: i16,
    pub price_multiplier: i16,
    pub armour_class: i16,
    /// Dagger, sword, club, axe, spear and arrow.
    pub weapon_defence: [i16; 6],
    /// Fire, ice, lightning and poison.
    pub elemental_damage: [u8; 4],
    pub health_drain: u8,
    pub mana_damage: u8,
    pub mana_drain: u8,
    pub physical_repel: u8,
    pub grade_addend: u8,
    /// Strength, stamina, dexterity, intelligence, magic power, health and mana.
    pub bonus_stats: [i16; 7],
    /// Fire, ice, lightning, magic, poison and curse.
    pub resistances: [i16; 6],
    pub skill_or_grade: u32,
    pub unused: u32,
    pub level: i16,
    pub rank: i16,
    pub title: i16,
    /// Strength, stamina, dexterity, intelligence and magic power requirement addends.
    pub required_stats: [i16; 5],
}

impl ItemBaseTable {
    pub fn read(input: impl Read) -> io::Result<Self> {
        Self::from_table(&Table::read(input)?)
    }

    pub fn from_slice(bytes: &[u8]) -> io::Result<Self> {
        Self::from_table(&Table::from_slice(bytes)?)
    }

    pub fn from_table(table: &Table) -> io::Result<Self> {
        Self::project(table, &BASE_COLUMNS, |row| {
            Ok(ItemBase {
                item_id: row.u32()?,
                extension_table: row.u8()?,
                name: row.windows1252()?,
                description: row.windows1252()?,
                unused: row.u32()?,
                shop_filter: row.u8()?,
                model_resource: row.u32()?,
                icon_resource: row.u32()?,
                attack_sound: row.u32()?,
                struck_sound: row.u32()?,
                item_kind: row.u8()?,
                robe: row.u8()?,
                wear_position: row.u8()?,
                race: row.u8()?,
                class: row.u8()?,
                damage: row.i16()?,
                attack_interval: row.i16()?,
                reach: row.i16()?,
                weight: row.i16()?,
                durability: row.i16()?,
                price: row.i32()?,
                sale_kind: row.i32()?,
                armour_class: row.i16()?,
                stacking: row.u8()?,
                use_skill: row.u32()?,
                element_effect: row.u32()?,
                level_min: row.i8()?,
                level_max: row.i8()?,
                rank: row.u8()?,
                title: row.u8()?,
                required_stats: row.array(Row::u8)?,
                shop_group: row.u8()?,
                grade: row.u8()?,
                national_point_price: row.i32()?,
                fixed_shop_slot: row.i16()?,
            })
        })
    }

    pub fn kept_rows(&self) -> impl Iterator<Item = &ItemBase> {
        self.rows.iter().filter(|row| row.has_reachable_key())
    }
}

impl ItemBase {
    /// The source row is retained for raw-table inspection even when MAP-321 drops its key.
    pub fn has_reachable_key(&self) -> bool {
        self.item_id.is_multiple_of(VARIANT_DIVISOR)
    }

    pub fn variant_set(&self) -> Option<u8> {
        (self.extension_table < EXTENSION_TABLES).then_some(self.extension_table)
    }
}

impl ItemExtensionTable {
    pub fn read(input: impl Read) -> io::Result<Self> {
        Self::from_table(&Table::read(input)?)
    }

    pub fn from_slice(bytes: &[u8]) -> io::Result<Self> {
        Self::from_table(&Table::from_slice(bytes)?)
    }

    pub fn from_table(table: &Table) -> io::Result<Self> {
        Self::project(table, &EXTENSION_COLUMNS, |row| {
            Ok(ItemExtension {
                extension_id: row.u32()?,
                name: row.windows1252()?,
                owning_base_item: row.u32()?,
                designer_note: row.cp949()?,
                weapon_effect: row.u32()?,
                model_resource: row.u32()?,
                icon_resource: row.u32()?,
                variant_kind: row.u8()?,
                damage: row.i16()?,
                attack_interval_percent: row.i16()?,
                hit_rate: row.i16()?,
                evasion_rate: row.i16()?,
                durability: row.i16()?,
                price_multiplier: row.i16()?,
                armour_class: row.i16()?,
                weapon_defence: row.array(Row::i16)?,
                elemental_damage: row.array(Row::u8)?,
                health_drain: row.u8()?,
                mana_damage: row.u8()?,
                mana_drain: row.u8()?,
                physical_repel: row.u8()?,
                grade_addend: row.u8()?,
                bonus_stats: row.array(Row::i16)?,
                resistances: row.array(Row::i16)?,
                skill_or_grade: row.u32()?,
                unused: row.u32()?,
                level: row.i16()?,
                rank: row.i16()?,
                title: row.i16()?,
                required_stats: row.array(Row::i16)?,
            })
        })
    }
}
