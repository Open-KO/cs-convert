//! The SQL Server 2008 to 2022 catalog flavour against synthetic backups: allocation units in page headers,
//! row-overflow and LOB values, the `max` types, page checksums, per-table refusals and the catalog's check of its
//! own layout.

use mssql_bak::{
    Backup, Compression, Database, ErrorKind, Flavour, Refusal, SqlType, Storage, Value,
    fixture::{
        ColumnSpec, ContainerOptions, DatabaseSpec, PageSpec, TableSpec, TableStorage, allocation_unit,
        container, data_fragment, data_record, inline_root, internal_node, large_root, observed_root, pid,
        small_lob_record, software_major_for, stream_of, text_pointer, unit_row, utf16,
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

/// A `sys.syscolpars` row whose name is NULL, as a procedure's return value has, carries no variable-length column.
/// It belongs to no table, so the catalog reads and the tables are as without it.
#[test]
fn reads_a_catalog_with_a_nameless_parameter_row() {
    let mut db = later_db();
    db.nameless_parameters = vec![(1_977_058_079, 0), (1_977_058_079, 1)];
    let backup = Backup::from_bytes(build(&db)).unwrap();
    let database = backup.database().unwrap();
    let names: Vec<&str> = database.tables().iter().map(|t| t.name.as_str()).collect();
    assert_eq!(names, ["BIG", "CALC", "PAGED", "PARTS"]);
    assert_eq!(database.table("big").unwrap().catalog_row_count, 2);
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
    let database = backup.database().unwrap();
    let error = database
        .header_slot_count(database.table("BIG").unwrap())
        .unwrap_err();
    assert!(
        error.message().contains("of BIG is not one of its data pages"),
        "{error}"
    );

    // An off-row link to a page of another table.
    let mut db = later_db();
    with_page(&mut db, 72, |p| p.object = 999);
    let backup = Backup::from_bytes(build(&db)).unwrap();
    let error = rows(&backup.database().unwrap(), "BIG").unwrap_err();
    assert_eq!(error.kind(), ErrorKind::Unsupported);
    assert!(error.message().contains("another allocation unit"), "{error}");
}

/// Replaces BIG's second row with one whose `m` column holds `root`, and returns the scan's error.
/// SVD-143 (Q-1832): in a database upgraded from SQL Server 2000, a page may still name its table by SQL Server 2000's
/// object and index ids; it belongs to the table, and the scan counts it. A page naming neither is damaged.
#[test]
fn reads_pages_an_upgraded_database_names_by_object_id() {
    let mut db = later_db();
    with_page(&mut db, 70, |p| {
        (p.object, p.index, p.upgraded) = (201, 0, true);
    });
    with_page(&mut db, 73, |p| {
        (p.object, p.index, p.upgraded) = (201, 255, true);
    });
    let backup = Backup::from_bytes(build(&db)).unwrap();
    let database = backup.database().unwrap();
    let (read, stats) = rows(&database, "BIG").unwrap();
    let (reference, _) = rows(
        &Backup::from_bytes(build(&later_db()))
            .unwrap()
            .database()
            .unwrap(),
        "BIG",
    )
    .unwrap();
    assert_eq!(read, reference);
    assert_eq!(stats.upgraded_pages, 1);
    assert_eq!(
        database
            .header_slot_count(database.table("BIG").unwrap())
            .unwrap(),
        2
    );

    // Another object's id, kept as an upgraded database keeps it, is not the table's.
    let mut db = later_db();
    with_page(&mut db, 70, |p| {
        (p.object, p.index, p.upgraded) = (202, 0, true);
    });
    let backup = Backup::from_bytes(build(&db)).unwrap();
    let error = rows(&backup.database().unwrap(), "BIG").unwrap_err();
    assert_eq!(error.kind(), ErrorKind::Malformed);
}

/// The four made-up pieces of the text tree value, 2,000 bytes each but the last.
fn tree_pieces() -> Vec<Vec<u8>> {
    vec![
        vec![b'p'; 2000],
        vec![b'q'; 2000],
        vec![b'r'; 2000],
        b"tail".to_vec(),
    ]
}

/// `later_db` with BIG's `b` value of row 1 stored as a text tree, laid out as the published descriptions give it:
/// the root (structure type 5) on page 73 links to two intermediate nodes (type 2) on page 77, a text tree page,
/// each linking to two DATA fragments on page 76. `root_fields` and `node_fields` give each link's 4-byte field.
fn tree_db(root_fields: [u32; 2], node_fields: [[u32; 2]; 2]) -> DatabaseSpec {
    let mut db = later_db();
    let lob = db.tables[0].unit_headers()[1];
    let pieces = tree_pieces();
    with_page(&mut db, 73, |p| {
        p.records[0] = Some(large_root(
            0x99,
            1,
            5,
            &[(root_fields[0], pid(77), 0), (root_fields[1], pid(77), 1)],
        ));
    });
    let mut p76 = PageSpec::new(pid(76), 3, lob.0, lob.1);
    for piece in &pieces {
        p76 = p76.record(data_fragment(0x99, piece));
    }
    let p77 = PageSpec::new(pid(77), 4, lob.0, lob.1)
        .record(internal_node(
            0x99,
            0,
            501,
            &[(node_fields[0][0], pid(76), 0), (node_fields[0][1], pid(76), 1)],
        ))
        .record(internal_node(
            0x99,
            0,
            501,
            &[(node_fields[1][0], pid(76), 2), (node_fields[1][1], pid(76), 3)],
        ));
    db.pages.extend([p76, p77]);
    db
}

/// Scans BIG with failed rows: the rows read, and the rows failed.
fn scan_big(db: &DatabaseSpec) -> (Vec<Vec<Value>>, Vec<mssql_bak::FailedRow>) {
    let backup = Backup::from_bytes(build(db)).unwrap();
    let database = backup.database().unwrap();
    let (mut read, mut failed) = (Vec::new(), Vec::new());
    database
        .scan_with_failed_rows(
            database.table("BIG").unwrap(),
            |row| {
                read.push(row);
                Ok(())
            },
            |row| {
                failed.push(row);
                Ok(())
            },
        )
        .unwrap();
    (read, failed)
}

/// SVD-143 (Q-1836): a text value stored as a tree of text records is followed from its root through intermediate
/// nodes to its DATA fragments, whatever the published reading of the links' 4-byte fields (each child's size, or
/// the running offset of its end, from the node's first byte or the value's).
#[test]
fn reads_a_text_tree() {
    let whole: Vec<u8> = tree_pieces().concat();
    for (root, nodes) in [
        // Offsets from the value's first byte.
        ([4000, 6004], [[2000, 4000], [6000, 6004]]),
        // Sizes.
        ([4000, 2004], [[2000, 2000], [2000, 4]]),
        // Offsets from each node's first byte.
        ([4000, 6004], [[2000, 4000], [2000, 2004]]),
    ] {
        let db = tree_db(root, nodes);
        let backup = Backup::from_bytes(build(&db)).unwrap();
        let (read, stats) = rows(&backup.database().unwrap(), "BIG").unwrap();
        assert_eq!(read[0][4], Value::Binary(whole.clone()), "{root:?} {nodes:?}");
        assert_eq!(stats.rows_failed, 0);
    }

    // A root linking straight to DATA fragments (a value under 32 KB), with room for five links.
    let mut db = tree_db([4000, 6004], [[2000, 4000], [6000, 6004]]);
    with_page(&mut db, 73, |p| {
        p.records[0] = Some(large_root(0x99, 0, 5, &[(2000, pid(76), 1), (2004, pid(76), 3)]));
    });
    let backup = Backup::from_bytes(build(&db)).unwrap();
    let (read, _) = rows(&backup.database().unwrap(), "BIG").unwrap();
    let pieces = tree_pieces();
    assert_eq!(
        read[0][4],
        Value::Binary([pieces[1].clone(), pieces[3].clone()].concat())
    );
}

/// SVD-143: a text tree that cannot be followed fails its row: links that disagree with the data below them, a
/// link to a record of another structure type, two links to one record, or more links than the node holds.
#[test]
fn a_text_tree_that_cannot_be_followed_fails_its_row() {
    let cases: Vec<(DatabaseSpec, &str)> = vec![
        (
            tree_db([4000, 6004], [[2000, 4000], [6000, 6005]]),
            "do not match the 2004 bytes",
        ),
        (
            tree_db([4000, 6000], [[2000, 4000], [6000, 6004]]),
            "do not match the 6004 bytes",
        ),
        (
            {
                let mut db = tree_db([4000, 6004], [[2000, 4000], [6000, 6004]]);
                with_page(&mut db, 76, |p| {
                    p.records[3] = Some(small_lob_record(0x99, b"tail", 0))
                });
                db
            },
            "structure type 0",
        ),
        (
            {
                let mut db = tree_db([4000, 6004], [[2000, 4000], [6000, 6004]]);
                with_page(&mut db, 73, |p| {
                    p.records[0] = Some(large_root(0x99, 1, 5, &[(4000, pid(77), 0), (8000, pid(77), 0)]));
                });
                db
            },
            "two links lead to slot 0 of page (1:77)",
        ),
        (
            {
                let mut db = tree_db([4000, 6004], [[2000, 4000], [6000, 6004]]);
                with_page(&mut db, 73, |p| {
                    let mut root = large_root(0x99, 1, 5, &[(4000, pid(77), 0), (6004, pid(77), 1)]);
                    root[16] = 6;
                    p.records[0] = Some(root);
                });
                db
            },
            "holds 6 of at most 5 links",
        ),
    ];
    for (db, reason) in cases {
        let (read, failed) = scan_big(&db);
        assert_eq!((read.len(), failed.len()), (1, 1), "{reason}");
        assert_eq!(failed[0].values[0], Value::Int(1));
        assert_eq!(failed[0].values[4], Value::Null);
        assert!(failed[0].reason.contains(reason), "{}", failed[0].reason);
    }
}

/// SVD-143 (Q-1845): a root of structure type 4 is read by its observed layout, straight to DATA fragments, when the
/// value has the length its root declares and every link leads to a text record in the backup; otherwise its row
/// fails, as it does when the root links to an intermediate node, a case not observed.
#[test]
fn reads_an_observed_type_4_root() {
    let pieces = tree_pieces();
    let with_root = |root: Vec<u8>| {
        let mut db = tree_db([4000, 6004], [[2000, 4000], [6000, 6004]]);
        with_page(&mut db, 73, |p| p.records[0] = Some(root));
        db
    };
    // One link, as observed: its field is the value's length.
    let (read, failed) = scan_big(&with_root(observed_root(0x99, 5, &[(2000, pid(76), 2)])));
    assert!(failed.is_empty(), "{:?}", failed[0].reason);
    assert_eq!(read[0][4], Value::Binary(pieces[2].clone()));
    // Two links, the last field the offset of the value's end.
    let (read, failed) = scan_big(&with_root(observed_root(
        0x99,
        5,
        &[(2000, pid(76), 0), (2004, pid(76), 3)],
    )));
    assert!(failed.is_empty(), "{:?}", failed[0].reason);
    assert_eq!(
        read[0][4],
        Value::Binary([pieces[0].clone(), pieces[3].clone()].concat())
    );

    for (root, reason) in [
        // The declared length disagrees with the data.
        (observed_root(0x99, 5, &[(2001, pid(76), 2)]), "do not match"),
        // Two links read as sizes: the last field is not the value's length.
        (
            observed_root(0x99, 5, &[(2000, pid(76), 0), (4, pid(76), 3)]),
            "declares 4 bytes, but its data holds 2004",
        ),
        // A link to a page the backup does not hold.
        (
            observed_root(0x99, 5, &[(2000, pid(999), 0)]),
            "a link to page (1:999)",
        ),
        // A link to an intermediate node.
        (observed_root(0x99, 5, &[(4000, pid(77), 0)]), "structure type 2"),
    ] {
        let (read, failed) = scan_big(&with_root(root));
        assert_eq!((read.len(), failed.len()), (1, 1), "{reason}");
        assert!(failed[0].reason.contains(reason), "{}", failed[0].reason);
    }
}

/// SVD-143 (Q-1832, Q-1836): a text value whose tree root is of a structure type neither published nor observed
/// (type 1 here) fails its row, not the table: the scan with failed rows gives the row (the value NULL) and its
/// reason, and reads the other rows; the plain scan refuses.
#[test]
fn a_text_tree_fails_its_row() {
    let mut db = later_db();
    with_page(&mut db, 73, |p| {
        p.records[0] = Some(small_lob_record(0x99, &[0xca, 0xfe], 1));
    });
    let backup = Backup::from_bytes(build(&db)).unwrap();
    let database = backup.database().unwrap();
    let table = database.table("BIG").unwrap();
    let mut read = Vec::new();
    let mut failed = Vec::new();
    let stats = database
        .scan_with_failed_rows(
            table,
            |row| {
                read.push(row);
                Ok(())
            },
            |row| {
                failed.push(row);
                Ok(())
            },
        )
        .unwrap();
    assert_eq!((stats.rows, stats.rows_failed), (1, 1));
    assert_eq!(read[0][0], Value::Int(2));
    assert_eq!(failed.len(), 1);
    assert_eq!(failed[0].values[0], Value::Int(1));
    assert_eq!(failed[0].values[4], Value::Null);
    assert!(failed[0].reason.contains("column b"), "{}", failed[0].reason);
    assert!(
        failed[0].reason.contains("structure type 1"),
        "{}",
        failed[0].reason
    );
    let error = rows(&database, "BIG").unwrap_err();
    assert_eq!(error.refusal(), Some(Refusal::TextTree));
}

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

/// An in-row root of 10 bytes and type 1024, a layout no published source gives.
fn unknown_root() -> Vec<u8> {
    let mut root = 1024u16.to_le_bytes().to_vec();
    root.resize(10, 0x5a);
    root
}

/// SVD-143 (Q-1995): a column the scan is not asked to decode is skipped by its stored length, so an in-row root the
/// reader cannot read in it fails neither the row nor the table; the wanted columns' values are as without it, and
/// the skipped cells come back NULL. The same root in a wanted column refuses the table as before.
#[test]
fn skips_columns_it_is_not_asked_to_decode() {
    let mut db = later_db();
    with_page(&mut db, 70, |p| {
        p.records[1] = Some(data_record(
            &2i32.to_le_bytes(),
            5,
            &[],
            &[(b"abc", false), (&unknown_root(), true)],
        ));
    });
    let backup = Backup::from_bytes(build(&db)).unwrap();
    let database = backup.database().unwrap();
    let table = database.table("BIG").unwrap();
    let mut read = Vec::new();
    let stats = database
        .scan_columns(
            table,
            |column| column.name != "m",
            |row| {
                read.push(row);
                Ok(())
            },
            |row| panic!("row failed: {}", row.reason),
        )
        .unwrap();
    assert_eq!((stats.rows, stats.rows_failed, stats.cells_skipped), (2, 0, 2));
    assert_eq!(read.len(), 2);
    assert_eq!(read[0][0], Value::Int(1));
    assert_eq!(read[0][1], Value::Text(vec![b'x'; 5000]));
    assert_eq!(read[0][2], Value::Null);
    assert_eq!(read[0][3], Value::Unicode(WIDE.into()));
    assert_eq!(
        read[1][..3],
        [Value::Int(2), Value::Text(b"abc".to_vec()), Value::Null]
    );
    assert_eq!(database.read_trace(), ["BIG"]);

    // Wanted, the same root refuses the table, with a filter or without one.
    let wanted = database
        .scan_columns(table, |_| true, |_| Ok(()), |_| Ok(()))
        .unwrap_err();
    let plain = rows(&database, "BIG").unwrap_err();
    for error in [wanted, plain] {
        assert_eq!(error.kind(), ErrorKind::Unsupported);
        assert!(
            error.message().contains(
                "column m: a value behind an in-row root of 10 bytes (type 1024), not a row-overflow pointer"
            ),
            "{error}"
        );
    }

    // A scan that wants every column reads the unchanged table as a plain scan does.
    let backup = Backup::from_bytes(build(&later_db())).unwrap();
    let database = backup.database().unwrap();
    let (plain, plain_stats) = rows(&database, "BIG").unwrap();
    let mut all = Vec::new();
    let stats = database
        .scan_columns(
            database.table("BIG").unwrap(),
            |_| true,
            |row| {
                all.push(row);
                Ok(())
            },
            |_| Ok(()),
        )
        .unwrap();
    assert_eq!((all, stats.clone()), (plain, plain_stats));
    assert_eq!(stats.cells_skipped, 0);

    // A computed column the scan does not want is skipped too; wanted, it refuses the table.
    let calc = database.table("CALC").unwrap();
    let stats = database
        .scan_columns(calc, |column| column.name != "c", |_| Ok(()), |_| Ok(()))
        .unwrap();
    assert_eq!(stats.rows, 0);
    let error = database
        .scan_columns(calc, |_| true, |_| Ok(()), |_| Ok(()))
        .unwrap_err();
    assert!(error.message().contains("computed column c"), "{error}");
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
            &stream_of(&pages),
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
        &stream_of(&pages),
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
    // At the first place of an extent, as page 0 is in its own.
    while !(stream.len() / 8192).is_multiple_of(8) {
        stream.extend([0; 8192]);
    }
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

/// Rewrites `at` bytes into each row of the catalog pages whose header names object `object` that `matches`; returns
/// how many rows it rewrote.
fn patch_catalog_rows(
    pages: &mut [Vec<u8>],
    object: u32,
    matches: impl Fn(&[u8]) -> bool,
    at: usize,
    value: &[u8],
) -> usize {
    let mut patched = 0;
    for page in pages.iter_mut() {
        if page[1] != 1 || page[24..28] != object.to_le_bytes() || page[32..36] == [0; 4] {
            continue;
        }
        let slots = usize::from(u16::from_le_bytes([page[22], page[23]]));
        for slot in 0..slots {
            let s = 8192 - 2 - 2 * slot;
            let start = usize::from(u16::from_le_bytes([page[s], page[s + 1]]));
            if start != 0 && matches(&page[start..]) {
                page[start + at..start + at + value.len()].copy_from_slice(value);
                patched += 1;
            }
        }
    }
    patched
}

fn open_pages(pages: &[Vec<u8>]) -> Backup {
    let bytes = container(
        &stream_of(pages),
        ContainerOptions {
            software_major: Some(16),
            ..Default::default()
        },
    );
    Backup::from_bytes(bytes).unwrap()
}

fn catalog_error(pages: &[Vec<u8>]) -> mssql_bak::Error {
    match open_pages(pages).database() {
        Ok(_) => panic!("expected the catalog to be refused"),
        Err(error) => error,
    }
}

/// A bootstrap table's rowset must be its object's clustered index (index 1).
#[test]
fn refuses_a_bootstrap_rowset_of_another_index() {
    let mut pages = later_db().build_pages();
    let rowset = allocation_unit(3, 0).to_le_bytes();
    // sys.sysrowsets (object 5): idminor at record offset 17.
    let patched = patch_catalog_rows(&mut pages, 5, |r| r[4..12] == rowset, 17, &2i32.to_le_bytes());
    assert_eq!(patched, 1);
    let error = catalog_error(&pages);
    assert!(
        error
            .message()
            .contains("sys.sysrscols: its rowset belongs to object 3 index 2"),
        "{error}"
    );
}

/// Where a sys.sysschobjs row's name starts: the header, 40 fixed bytes, the column count, a 2-byte null bitmap, the
/// variable column count and the name's end offset.
const NAME_AT: usize = 52;

/// sys.sysschobjs must list itself, by id, name and type together.
#[test]
fn refuses_an_object_list_without_its_own_row() {
    let mut pages = later_db().build_pages();
    let name = utf16("sysschobjs");
    let own = |r: &[u8]| r[4..8] == 34i32.to_le_bytes() && r[NAME_AT..NAME_AT + name.len()] == name[..];
    assert_eq!(
        patch_catalog_rows(&mut pages, 34, own, 4, &35i32.to_le_bytes()),
        1
    );
    let error = catalog_error(&pages);
    assert!(
        error
            .message()
            .contains("sys.sysschobjs does not list sys.sysschobjs as object 34"),
        "{error}"
    );
}

/// A catalog table's first page must be a data page of its own allocation unit.
#[test]
fn refuses_a_catalog_table_whose_first_page_is_another_unit_s() {
    let mut pages = later_db().build_pages();
    let first = pages
        .iter_mut()
        .find(|p| p[32..36] == 20u32.to_le_bytes())
        .expect("sysschobjs' page");
    assert_eq!(first[24..28], 34u32.to_le_bytes());
    first[24..28].copy_from_slice(&35u32.to_le_bytes());
    let error = catalog_error(&pages);
    assert!(
        error
            .message()
            .contains("sys.sysschobjs: page (1:20) is not its first data page"),
        "{error}"
    );
}

/// A page of sys.sysallocunits' unit whose rows name it as another unit's first page is not sys.sysallocunits.
#[test]
fn finds_the_allocation_units_by_their_own_row() {
    let mut db = later_db();
    db.pages.push(PageSpec::new(pid(300), 1, 7, 0).record(unit_row(
        allocation_unit(999, 0),
        1,
        allocation_unit(999, 0),
        pid(300),
        pid(0),
    )));
    let backup = Backup::from_bytes(build(&db)).unwrap();
    let names: Vec<String> = backup
        .database()
        .unwrap()
        .tables()
        .iter()
        .map(|t| t.name.clone())
        .collect();
    assert_eq!(names, ["BIG", "CALC", "PAGED", "PARTS"]);
}

/// A user table outside the sys schema must have a rowset.
#[test]
fn refuses_a_user_table_without_a_rowset() {
    let mut pages = later_db().build_pages();
    let name = utf16("trace_xe_action_map");
    let listed = |r: &[u8]| r[NAME_AT..NAME_AT + name.len()] == name[..];
    // nsid at record offset 8: the dbo schema.
    assert_eq!(
        patch_catalog_rows(&mut pages, 34, listed, 8, &1i32.to_le_bytes()),
        1
    );
    let error = catalog_error(&pages);
    assert!(
        error
            .message()
            .contains("table trace_xe_action_map has no heap or clustered rowset"),
        "{error}"
    );
}

/// A table with two heap or clustered rowsets is partitioned, whatever its partition count says.
#[test]
fn refuses_a_table_with_two_rowsets() {
    let mut db = later_db();
    db.tables
        .iter_mut()
        .find(|t| t.name == "BIG")
        .unwrap()
        .second_rowset = true;
    let backup = Backup::from_bytes(build(&db)).unwrap();
    let error = rows(&backup.database().unwrap(), "BIG").unwrap_err();
    assert!(
        error.message().contains("table BIG is partitioned (2 rowsets)"),
        "{error}"
    );
}

/// A column without a null bit in its rowset has no record position.
#[test]
fn refuses_a_column_without_a_null_bit() {
    let db = later_db();
    let rowset = db
        .tables
        .iter()
        .find(|t| t.name == "BIG")
        .unwrap()
        .rowset_id()
        .to_le_bytes();
    let mut pages = db.build_pages();
    // sys.sysrscols (object 3): rscolid at record offset 12, nullbit at 48.
    let column = |r: &[u8]| r[4..12] == rowset && r[12..16] == 1u32.to_le_bytes();
    assert_eq!(
        patch_catalog_rows(&mut pages, 3, column, 48, &0u32.to_le_bytes()),
        1
    );
    let backup = open_pages(&pages);
    let error = rows(&backup.database().unwrap(), "BIG").unwrap_err();
    assert!(
        error
            .message()
            .contains("table BIG: column id has no record position in its rowset"),
        "{error}"
    );
}

/// A text page that names the table by its object id is the table's only with SQL Server 2000's text index id, 255.
#[test]
fn a_text_page_of_the_table_s_object_and_another_index_belongs_elsewhere() {
    let mut db = later_db();
    with_page(&mut db, 72, |p| {
        p.upgraded = true;
        p.object = 201;
        p.index = 1;
    });
    let backup = Backup::from_bytes(build(&db)).unwrap();
    let error = rows(&backup.database().unwrap(), "BIG").unwrap_err();
    assert_eq!(error.kind(), ErrorKind::Unsupported);
    assert!(error.message().contains("another allocation unit"), "{error}");
}

/// A row-overflow value may be as long as its column.
#[test]
fn a_row_overflow_value_may_fill_its_type() {
    let mut db = later_db();
    let big = db.tables.iter_mut().find(|t| t.name == "BIG").unwrap();
    big.columns.iter_mut().find(|c| c.name == "v").unwrap().length = 5000;
    let backup = Backup::from_bytes(build(&db)).unwrap();
    let (rows, _) = rows(&backup.database().unwrap(), "BIG").unwrap();
    assert_eq!(rows[0][1], Value::Text(vec![b'x'; 5000]));
}
