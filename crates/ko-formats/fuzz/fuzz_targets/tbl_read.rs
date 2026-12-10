#![no_main]
#![forbid(unsafe_code)]

use ko_formats::{
    tables::{
        creation::CreationTable,
        items::{ItemBaseTable, ItemExtensionTable},
        texts::TextTable,
        uis::UiTable,
    },
    tbl::Table,
};
use libfuzzer_sys::fuzz_target;

fuzz_target!(|data: &[u8]| {
    if let Ok(table) = Table::from_slice(data) {
        let _ = CreationTable::from_table(&table);
        let _ = ItemBaseTable::from_table(&table);
        let _ = ItemExtensionTable::from_table(&table);
        let _ = TextTable::from_table(&table);
        let _ = UiTable::from_table(&table);
    }
});
