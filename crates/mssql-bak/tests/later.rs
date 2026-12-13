//! The SQL Server 2008 to 2022 catalog flavour against synthetic backups: allocation units in page headers,
//! row-overflow and LOB values, the `max` types, page checksums, per-table refusals and the catalog's check of its
//! own layout.

use mssql_bak::{
    Backup, Compression, Database, ErrorKind, Flavour, Refusal, SqlType, Storage, Value,
    fixture::{
        ColumnSpec, ContainerOptions, DatabaseSpec, PageSpec, TableSpec, TableStorage, allocation_unit,
        container, data_fragment, data_record, inline_root, pid, small_lob_record, software_major_for,
        text_pointer, utf16,
    },
};

const VERSION: u16 = 957;

fn col(name: &str, xtype: u8, length: i16, colid: i16, xoffset: i16) -> ColumnSpec {
    ColumnSpec::new(name, xtype, length, colid, xoffset)
}

/// The text of the nvarchar(max) value on a row-overflow page.
const WIDE: &str = "\u{d55c}\u{ae00} made-up text on a row-overflow page";

/// BIG (201): a heap with a varchar(8000) column on row-overflow
/// pages and three `max` columns (in-row, on a row-overflow page, behind a 16-byte text pointer).
fn later_db() -> DatabaseSpec {
    let mut db = DatabaseSpec::new("later");
    db.version = VERSION;
    let columns = vec![
        col("id", 56, 4, 1, 4),
        col("v", 167, 8000, 2, -1),
        col("m", 167, -1, 3, -2),
        col("n", 231, -1, 4, -3),
        col("b", 165, -1, 5, -4),
    ];
    let table = TableSpec {
        lob_iam: Some(pid(75)),
        overflow_iam: Some(pid(74)),
        ..TableSpec::new(
            201,
            "BIG",
            columns,
            TableStorage::Heap {
                iam: pid(71),
                singles: vec![pid(70)],
                extents: vec![],
            },
            2,
        )
    };
    let [in_row, lob, overflow] = table.unit_headers();
    let long = vec![b'x'; 5000];
    let wide = utf16(WIDE);
    let row1 = data_record(
        &1i32.to_le_bytes(),
        5,
        &[],
        &[
            (&inline_root(2, 0, 7, &[(5000, pid(72), 0)]), true),
            (b"short", false),
            (&inline_root(2, 0, 8, &[(wide.len() as u32, pid(72), 1)]), true),
            (&text_pointer(0x99, pid(73), 0), true),
        ],
    );
    let row2 = data_record(
        &2i32.to_le_bytes(),
        5,
        &[3],
        &[
            (b"abc", false),
            (b"onemore", false),
            (&[], false),
            (&[1, 2, 3], false),
        ],
    );
    let mut p70 = PageSpec::new(pid(70), 1, in_row.0, in_row.1)
        .record(row1)
        .record(row2);
    p70.checksum = true;
    let p72 = PageSpec::new(pid(72), 3, overflow.0, overflow.1)
        .record(data_fragment(7, &long))
        .record(data_fragment(8, &wide))
        .record(data_fragment(9, b"one"));
    let p73 = PageSpec::new(pid(73), 3, lob.0, lob.1).record(small_lob_record(0x99, &[0xca, 0xfe], 0));
    db.pages.extend([
        DatabaseSpec::iam_page(pid(71), in_row.0, in_row.1, &[pid(70)], &[]),
        p70,
        p72,
        p73,
    ]);
    db.tables.push(table);

    // PAGED (202): page compression; PARTS (203): two partitions; CALC (204): a computed column. Each has one
    // empty heap.
    for (id, name, compression, partitions, computed) in [
        (202, "PAGED", 2, 1, false),
        (203, "PARTS", 0, 2, false),
        (204, "CALC", 0, 1, true),
    ] {
        let iam = pid(80 + id as u32 - 202);
        db.pages.push(DatabaseSpec::iam_page(iam, id as u32, 0, &[], &[]));
        let mut extra = col("c", 56, 4, 2, 8);
        extra.computed = computed;
        db.tables.push(TableSpec {
            compression,
            partitions,
            ..TableSpec::new(
                id,
                name,
                vec![col("id", 56, 4, 1, 4), extra],
                TableStorage::Heap {
                    iam,
                    singles: vec![],
                    extents: vec![],
                },
                0,
            )
        });
    }
    db
}

fn build(db: &DatabaseSpec) -> Vec<u8> {
    container(
        &db.data_stream(),
        ContainerOptions {
            software_major: Some(software_major_for(db.version)),
            ..Default::default()
        },
    )
}

fn rows(database: &Database<'_>, name: &str) -> mssql_bak::Result<(Vec<Vec<Value>>, mssql_bak::ScanStats)> {
    let mut rows = Vec::new();
    let stats = database.scan(database.table(name)?, |row| {
        rows.push(row);
        Ok(())
    })?;
    Ok((rows, stats))
}

fn with_page(db: &mut DatabaseSpec, id: u32, change: impl FnOnce(&mut PageSpec)) {
    change(db.pages.iter_mut().find(|p| p.id == pid(id)).expect("page"));
}

#[test]
fn reads_the_later_catalog() {
    let backup = Backup::from_bytes(build(&later_db())).unwrap();
    let database = backup.database().unwrap();
    assert_eq!(
        (database.flavour(), database.version(), database.name()),
        (Flavour::Sql2008, None, None)
    );
    // The sys schema's trace_xe_action_map and trace_xe_event_map, listed as user tables but without a rowset, are
    // left out.
    let names: Vec<&str> = database.tables().iter().map(|t| t.name.as_str()).collect();
    assert_eq!(names, ["BIG", "CALC", "PAGED", "PARTS"]);
    let big = database.table("big").unwrap();
    assert!(matches!(big.storage, Storage::Heap { first_iam } if first_iam == pid(71)));
    assert_eq!(big.lob_first_iam, Some(pid(75)));
    assert_eq!(big.catalog_row_count, 2);
    let m = big.column("m").unwrap();
    assert_eq!((m.sql_type, m.is_max, m.length), (SqlType::VarChar, true, 0));
    let v = big.column("v").unwrap();
    assert_eq!((v.sql_type, v.is_max, v.length), (SqlType::VarChar, false, 8000));
    assert_eq!(database.table("PAGED").unwrap().compression, Compression::Page);
    assert_eq!(database.header_slot_count(big).unwrap(), 2);
}

#[test]
fn reads_row_overflow_and_text_pointer_values() {
    let backup = Backup::from_bytes(build(&later_db())).unwrap();
    let database = backup.database().unwrap();
    let (rows, stats) = rows(&database, "BIG").unwrap();
    assert_eq!(
        rows,
        [
            vec![
                Value::Int(1),
                Value::Text(vec![b'x'; 5000]),
                Value::Text(b"short".to_vec()),
                Value::Unicode(WIDE.into()),
                Value::Binary(vec![0xca, 0xfe]),
            ],
            vec![
                Value::Int(2),
                Value::Text(b"abc".to_vec()),
                Value::Text(b"onemore".to_vec()),
                Value::Null,
                Value::Binary(vec![1, 2, 3]),
            ],
        ]
    );
    assert_eq!(
        (stats.off_row_values, stats.lob_values, stats.unverified_checksums),
        (2, 1, 1)
    );
    assert_eq!(database.read_trace(), ["BIG"]);
}

#[test]
fn refuses_compressed_partitioned_and_computed_tables() {
    let backup = Backup::from_bytes(build(&later_db())).unwrap();
    let database = backup.database().unwrap();
    let error = rows(&database, "PAGED").unwrap_err();
    assert_eq!(error.refusal(), Some(Refusal::TableCompression));
    assert!(error.message().contains("PAGED uses page compression"), "{error}");
    let error = rows(&database, "PARTS").unwrap_err();
    assert_eq!(error.kind(), ErrorKind::Unsupported);
    assert!(error.message().contains("partitioned"), "{error}");
    let error = rows(&database, "CALC").unwrap_err();
    assert!(error.message().contains("computed column c"), "{error}");
    // Row compression too.
    let mut db = later_db();
    db.tables
        .iter_mut()
        .find(|t| t.name == "PAGED")
        .unwrap()
        .compression = 1;
    let backup = Backup::from_bytes(build(&db)).unwrap();
    let database = backup.database().unwrap();
    assert_eq!(database.table("PAGED").unwrap().compression, Compression::Row);
    let error = rows(&database, "PAGED").unwrap_err();
    assert!(error.message().contains("row compression"), "{error}");
}

#[test]
fn checks_page_owners() {
    // A data page of another allocation unit in the table's IAM map.
    let mut db = later_db();
    with_page(&mut db, 70, |p| p.index = 0);
    let backup = Backup::from_bytes(build(&db)).unwrap();
    let error = rows(&backup.database().unwrap(), "BIG").unwrap_err();
    assert_eq!(error.kind(), ErrorKind::Malformed);

    // An off-row link to a page of another table.
    let mut db = later_db();
    with_page(&mut db, 72, |p| p.object = 999);
    let backup = Backup::from_bytes(build(&db)).unwrap();
    let error = rows(&backup.database().unwrap(), "BIG").unwrap_err();
    assert_eq!(error.kind(), ErrorKind::Unsupported);
    assert!(error.message().contains("another allocation unit"), "{error}");
}

/// Replaces BIG's second row with one whose `m` column holds `root`, and returns the scan's error.
fn with_root(root: Vec<u8>) -> mssql_bak::Error {
    let mut db = later_db();
    with_page(&mut db, 70, |p| {
        p.records[1] = Some(data_record(
            &2i32.to_le_bytes(),
            5,
            &[],
            &[(b"abc", false), (&root, true)],
        ));
    });
    let backup = Backup::from_bytes(build(&db)).unwrap();
    rows(&backup.database().unwrap(), "BIG").unwrap_err()
}

#[test]
fn refuses_off_row_structures_it_cannot_read() {
    // A LOB value's in-row root (type 1, two links): no published source gives its layout, so its table is refused.
    let lob_root = with_root(inline_root(1, 0, 9, &[(3, pid(72), 2), (4, pid(72), 2)]));
    assert_eq!(lob_root.kind(), ErrorKind::Unsupported);
    assert!(
        lob_root.message().contains(
            "column m: a value behind an in-row root of 36 bytes (type 1), not a row-overflow pointer"
        ),
        "{lob_root}"
    );
    let short_root = with_root(inline_root(1, 0, 9, &[(3, pid(72), 2)]));
    assert!(short_root.message().contains("(type 1)"), "{short_root}");

    let tree = with_root(inline_root(2, 1, 9, &[(3, pid(72), 2)]));
    assert_eq!(tree.kind(), ErrorKind::Unsupported);
    assert!(tree.message().contains("pointer of level 1"), "{tree}");

    let to_root = with_root(inline_root(2, 0, 9, &[(2, pid(73), 0)]));
    assert_eq!(to_root.kind(), ErrorKind::Unsupported);
    assert!(to_root.message().contains("structure type 0"), "{to_root}");

    let size = with_root(inline_root(2, 0, 9, &[(5, pid(72), 2)]));
    assert_eq!(size.kind(), ErrorKind::Malformed);
    assert!(
        size.message().contains("gives 5 bytes, but its data holds 3"),
        "{size}"
    );

    let kind = with_root(inline_root(4, 0, 9, &[(3, pid(72), 2)]));
    assert_eq!(kind.kind(), ErrorKind::Unsupported);
    assert!(kind.message().contains("(type 4)"), "{kind}");

    // The same root read as intended gives the fragment's bytes.
    let mut db = later_db();
    with_page(&mut db, 70, |p| {
        p.records[1] = Some(data_record(
            &2i32.to_le_bytes(),
            5,
            &[],
            &[(b"abc", false), (&inline_root(2, 0, 9, &[(3, pid(72), 2)]), true)],
        ));
    });
    let backup = Backup::from_bytes(build(&db)).unwrap();
    let (read, _) = rows(&backup.database().unwrap(), "BIG").unwrap();
    assert_eq!(read[1][2], Value::Text(b"one".to_vec()));

    // A row-overflow value longer than its column.
    let mut db = later_db();
    db.tables[0].columns[1].length = 100;
    let backup = Backup::from_bytes(build(&db)).unwrap();
    let error = rows(&backup.database().unwrap(), "BIG").unwrap_err();
    assert_eq!(error.kind(), ErrorKind::Malformed);
}

/// Changes the record offset `sys.sysrscols` gives for column `colid` of the system rowset of `object`.
fn patch_rscols(pages: &mut [Vec<u8>], object: u64, colid: u32, offset: i32) {
    // The bootstrap tables' rowset ids are `object << 16`; the other catalog tables' add index id 1 at bit 48.
    let index = if matches!(object, 3 | 5 | 7) { 0 } else { 1 };
    let rowset = allocation_unit(object as u32, index).to_le_bytes();
    let mut found = false;
    for page in pages.iter_mut() {
        let id = u32::from_le_bytes([page[32], page[33], page[34], page[35]]);
        let owner = u32::from_le_bytes([page[24], page[25], page[26], page[27]]);
        if page[1] != 1 || owner != 3 || id == 0 {
            continue;
        }
        let slots = usize::from(u16::from_le_bytes([page[22], page[23]]));
        for slot in 0..slots {
            let at = 8192 - 2 - 2 * slot;
            let start = usize::from(u16::from_le_bytes([page[at], page[at + 1]]));
            if page[start + 4..start + 12] == rowset && page[start + 12..start + 16] == colid.to_le_bytes() {
                page[start + 44..start + 48].copy_from_slice(&offset.to_le_bytes());
                found = true;
            }
        }
    }
    assert!(found, "sysrscols row of object {object} column {colid}");
}

#[test]
fn refuses_a_catalog_whose_layout_differs() {
    for (object, colid, column) in [
        (5, 9, "sys.sysrowsets.cmprlevel"),
        (3, 10, "sys.sysrscols.offset"),
        (41, 4, "sys.syscolpars.name"),
        (7, 3, "sys.sysallocunits.ownerid"),
        (34, 6, "sys.sysschobjs.type"),
    ] {
        let mut pages = later_db().build_pages();
        patch_rscols(&mut pages, object, colid, 1000);
        let bytes = container(
            &pages.concat(),
            ContainerOptions {
                software_major: Some(16),
                ..Default::default()
            },
        );
        let error = Backup::from_bytes(bytes).unwrap().database().err().unwrap();
        assert_eq!(error.kind(), ErrorKind::Unsupported, "{error}");
        assert!(
            error.message().contains(&format!("{column} is not stored")),
            "{error}"
        );
    }

    // Without sys.sysallocunits' first page the catalog cannot be found.
    let pages: Vec<Vec<u8>> = later_db()
        .build_pages()
        .into_iter()
        .filter(|p| p[32..36] != 16u32.to_le_bytes())
        .collect();
    let bytes = container(
        &pages.concat(),
        ContainerOptions {
            software_major: Some(16),
            ..Default::default()
        },
    );
    let error = Backup::from_bytes(bytes).unwrap().database().err().unwrap();
    assert!(error.message().contains("sys.sysallocunits"), "{error}");
}

#[test]
fn corrupted_later_backups_never_panic() {
    let good = build(&later_db());
    let mut state = 0x1234_5678_9abc_def1u64;
    let mut next = || {
        state ^= state << 13;
        state ^= state >> 7;
        state ^= state << 17;
        state
    };
    for _ in 0..300 {
        let mut bytes = good.clone();
        for _ in 0..1 + next() % 4 {
            let at = (next() % bytes.len() as u64) as usize;
            bytes[at] = next() as u8;
        }
        let Ok(backup) = Backup::from_bytes(bytes) else {
            continue;
        };
        let Ok(database) = backup.database() else {
            continue;
        };
        for table in database.tables() {
            let _ = database.scan(table, |_| Ok(()));
            let _ = database.header_slot_count(table);
        }
    }
}

#[test]
fn a_later_data_block_repeats_pages() {
    // SQL Server 2019 and 2022 write the data file's first 16 pages again in a second data block; the backup reads
    // as one copy of each page.
    let db = later_db();
    for major in [14, 15, 16] {
        let bytes = container(
            &db.data_stream(),
            ContainerOptions {
                software_major: Some(major),
                ..Default::default()
            },
        );
        let backup = Backup::from_bytes(bytes).unwrap();
        let blocks: usize = backup
            .mtf_info()
            .blocks
            .iter()
            .filter(|(kind, _)| kind == b"MSDA")
            .map(|(_, count)| count)
            .sum();
        assert_eq!(blocks, if major >= 15 { 2 } else { 1 });
        let (read, _) = rows(&backup.database().unwrap(), "BIG").unwrap();
        assert_eq!(read.len(), 2);
    }

    // Within one data stream, a page appearing twice is damage.
    let mut stream = db.data_stream();
    let first = stream[..8192].to_vec();
    stream.extend(first);
    let error = Backup::from_bytes(container(
        &stream,
        ContainerOptions {
            software_major: Some(16),
            ..Default::default()
        },
    ))
    .err()
    .unwrap();
    assert_eq!(error.kind(), ErrorKind::Malformed);
    assert!(
        error.message().contains("appears twice in one data stream"),
        "{error}"
    );
}

#[test]
fn refuses_the_wrapped_compressed_or_encrypted_format() {
    let mut bytes = b"MSSQLBAK".to_vec();
    bytes.extend([2, 0, 0, 0, 3, 0, 0, 0]);
    bytes.resize(4096, 0);
    let error = Backup::from_bytes(bytes).err().unwrap();
    assert_eq!(error.refusal(), Some(Refusal::CompressedOrEncrypted));
    assert!(
        error.message().contains("a compressed or encrypted backup"),
        "{error}"
    );
}
