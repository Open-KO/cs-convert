#![no_main]

//! The backup reader on arbitrary bytes, and on a valid synthetic backup with the input's bytes written over it:
//! opening, listing the catalog, counting slots and scanning every table must give a result or an error, never a
//! panic, a hang or an oversized allocation.

use std::sync::OnceLock;

use libfuzzer_sys::fuzz_target;
use mssql_bak::{
    Backup,
    fixture::{ContainerOptions, DatabaseSpec, HeapColumn, container, utf16},
};

/// A small valid backup: one heap of several column types over a few pages.
fn synthetic() -> &'static [u8] {
    static BACKUP: OnceLock<Vec<u8>> = OnceLock::new();
    BACKUP.get_or_init(|| {
        let mut db = DatabaseSpec::new("fuzz");
        let columns = [
            HeapColumn::int("id"),
            HeapColumn::smallint("s"),
            HeapColumn::float("f"),
            HeapColumn::money("m"),
            HeapColumn::char("c", 4),
            HeapColumn::varchar("v", 32),
            HeapColumn::nvarchar("n", 8),
        ];
        let rows: Vec<Vec<Option<Vec<u8>>>> = (0..200i32)
            .map(|i| {
                vec![
                    Some(i.to_le_bytes().to_vec()),
                    Some((i as i16).to_le_bytes().to_vec()),
                    Some(f64::from(i).to_le_bytes().to_vec()),
                    Some(i64::from(i).to_le_bytes().to_vec()),
                    Some(b"abcd".to_vec()),
                    (i % 2 == 0).then(|| format!("value {i}").into_bytes()),
                    (i % 3 == 0).then(|| utf16("text")),
                ]
            })
            .collect();
        db.add_heap(101, "T", &columns, &rows, 64);
        container(&db.data_stream(), ContainerOptions::default())
    })
}

fn read_everything(bytes: Vec<u8>) {
    let Ok(backup) = Backup::from_bytes(bytes) else {
        return;
    };
    let _ = backup.page_counts();
    let Ok(database) = backup.database() else {
        return;
    };
    for table in database.tables() {
        let _ = database.header_slot_count(table);
        let _ = database.scan(table, |row| {
            for value in &row {
                let _ = value.to_string();
            }
            Ok(())
        });
    }
}

fuzz_target!(|data: &[u8]| {
    match data.split_first() {
        // Mutate the valid backup: each 5-byte chunk is a 4-byte offset and a byte to write there.
        Some((0, edits)) => {
            let mut bytes = synthetic().to_vec();
            for chunk in edits.chunks_exact(5).take(64) {
                let at = u32::from_le_bytes([chunk[0], chunk[1], chunk[2], chunk[3]]) as usize % bytes.len();
                bytes[at] = chunk[4];
            }
            read_everything(bytes);
        }
        _ => read_everything(data.to_vec()),
    }
});
