//! The reader against synthetic backups built from the documented layouts: every supported row and column feature,
//! the refusals, and bounds on malformed input.

use mssql_bak::{
    Backup, Database, ErrorKind, Flavour, PageId, Refusal, SqlType, Storage, Value,
    fixture::{
        ColumnSpec, ContainerOptions, DatabaseSpec, HeapColumn, PageSpec, TableSpec, TableStorage, container,
        data_record, forwarding_stub, pid, record_of_type, small_lob_record, software_major_for, stream_of,
        sysindexes_row, text_pointer, utf16,
    },
};

const CP1252_COLLATION: u32 = 0x3400_D008;
const PAGE: usize = 8192;

fn col(name: &str, xtype: u8, length: i16, colid: i16, xoffset: i16) -> ColumnSpec {
    ColumnSpec::new(name, xtype, length, colid, xoffset)
}

/// The TYPES table: one column of every fixed and variable-length type.
fn types_columns() -> Vec<ColumnSpec> {
    let mut columns = vec![
        col("id", 56, 4, 1, 4),
        col("flag1", 104, 1, 2, 8),
        col("flag2", 104, 1, 3, 8),
        col("tiny", 48, 1, 4, 9),
        col("small", 52, 2, 5, 10),
        col("big", 127, 8, 6, 12),
        col("r", 59, 4, 7, 20),
        col("f", 62, 8, 8, 24),
        col("d", 106, 5, 9, 32),
        col("n", 108, 9, 10, 37),
        col("m", 60, 8, 11, 46),
        col("sm", 122, 4, 12, 54),
        col("dt", 61, 8, 13, 58),
        col("sdt", 58, 4, 14, 66),
        col("c", 175, 4, 15, 70),
        col("nc", 239, 4, 16, 74),
        col("b", 173, 3, 17, 78),
        col("vc", 167, 10, 18, -1),
        col("nvc", 231, 20, 19, -2),
        col("vb", 165, 8, 20, -3),
    ];
    columns[0].nullable = false;
    columns[2].bitpos = 1;
    columns[8].precision = 9;
    columns[8].scale = 2;
    columns[9].precision = 19;
    columns[9].scale = 4;
    columns[14].collation = CP1252_COLLATION;
    columns[17].collation = CP1252_COLLATION;
    columns
}

fn types_fixed(id: i32) -> Vec<u8> {
    let mut f = Vec::new();
    f.extend_from_slice(&id.to_le_bytes()); // 4
    f.push(0b10); // 8: flag1 = 0, flag2 = 1
    f.push(250); // 9
    f.extend_from_slice(&(-300i16).to_le_bytes()); // 10
    f.extend_from_slice(&(-5_000_000_000i64).to_le_bytes()); // 12
    f.extend_from_slice(&1.5f32.to_le_bytes()); // 20
    f.extend_from_slice(&(-0.25f64).to_le_bytes()); // 24
    f.extend_from_slice(&[0, 0x39, 0x30, 0, 0]); // 32: -123.45
    f.extend_from_slice(&[1, 0x40, 0x42, 0x0f, 0, 0, 0, 0, 0]); // 37: 100.0000
    f.extend_from_slice(&25_000i64.to_le_bytes()); // 46: money 2.5000
    f.extend_from_slice(&(-10_000i32).to_le_bytes()); // 54: -1.0000
    f.extend_from_slice(&(300u32 * 3661 + 1).to_le_bytes()); // 58: 01:01:01.003
    f.extend_from_slice(&36_524i32.to_le_bytes()); //     2000-01-01
    f.extend_from_slice(&61u16.to_le_bytes()); // 66: 01:01
    f.extend_from_slice(&1u16.to_le_bytes()); //     1900-01-02
    f.extend_from_slice(b"ab  "); // 70
    f.extend_from_slice(&utf16("\u{d55c}x")); // 74
    f.extend_from_slice(&[1, 2, 3]); // 78
    assert_eq!(f.len(), 77);
    f
}

/// The standard synthetic database: a heap of every type (one torn page, one stale unallocated page), a heap with a
/// forwarded row and a ghost, a clustered table over two pages, a heap with text values, a table with a dropped
/// column, and a personal-data table.
fn standard() -> DatabaseSpec {
    standard_at(539)
}

/// The SQL Server 2000 database version and a later one (SQL Server 2019): most tests run on both catalogs.
const FLAVOURS: [u16; 2] = [539, 904];

/// [`standard`] for the database version `version`.
fn standard_at(version: u16) -> DatabaseSpec {
    let mut db = DatabaseSpec::new("synthetic_db");
    db.version = version;

    // TYPES (101): heap, IAM 40, extent 6 (pages 48..55): 48 and 49 hold rows, 50 is stale and unallocated.
    let mut p48 = PageSpec::new(pid(48), 1, 101, 0)
        .record(data_record(
            &types_fixed(1),
            20,
            &[],
            &[(b"hello", false), (&utf16("w"), false), (&[9, 8], false)],
        ))
        .record(data_record(
            &types_fixed(2),
            20,
            &[3, 19],
            &[(b"", false), (&utf16("z"), false)],
        ));
    p48.torn = true;
    let p49 = PageSpec::new(pid(49), 1, 101, 0).record(data_record(&types_fixed(3), 20, &[], &[]));
    let p50 = PageSpec::new(pid(50), 1, 101, 0).record(data_record(&types_fixed(99), 20, &[], &[]));
    db.unallocated.push(pid(50));
    db.pages
        .extend([DatabaseSpec::iam_page(pid(40), 101, 0, &[], &[6]), p48, p49, p50]);
    db.tables.push(TableSpec::new(
        101,
        "TYPES",
        types_columns(),
        TableStorage::Heap {
            iam: pid(40),
            singles: vec![],
            extents: vec![6],
        },
        3,
    ));

    // FWD (102): heap on single pages 42 and 43; slot 0 of 42 is a stub to the forwarded row on 43.
    let fwd_columns = vec![col("id", 56, 4, 1, 4), col("name", 167, 20, 2, -1)];
    let p42 = PageSpec::new(pid(42), 1, 102, 0)
        .record(forwarding_stub(pid(43), 0))
        .record(data_record(&2i32.to_le_bytes(), 2, &[], &[(b"second", false)]));
    let mut p43 = PageSpec::new(pid(43), 1, 102, 0)
        .record(record_of_type(
            1,
            &1i32.to_le_bytes(),
            2,
            &[],
            &[(b"first-moved", false)],
        ))
        .record(record_of_type(
            6,
            &7i32.to_le_bytes(),
            2,
            &[],
            &[(b"ghost", false)],
        ));
    p43.records.push(None);
    db.pages.extend([
        DatabaseSpec::iam_page(pid(44), 102, 0, &[pid(42), pid(43)], &[]),
        p42,
        p43,
    ]);
    db.tables.push(TableSpec::new(
        102,
        "FWD",
        fwd_columns,
        TableStorage::Heap {
            iam: pid(44),
            singles: vec![pid(42), pid(43)],
            extents: vec![],
        },
        2,
    ));

    // CL (103): clustered over pages 60 -> 61.
    let mut p60 = PageSpec::new(pid(60), 1, 103, 0)
        .record(data_record(&10i32.to_le_bytes(), 1, &[], &[]))
        .record(data_record(&11i32.to_le_bytes(), 1, &[], &[]));
    p60.next = pid(61);
    let mut p61 = PageSpec::new(pid(61), 1, 103, 0).record(data_record(&12i32.to_le_bytes(), 1, &[], &[]));
    p61.prev = pid(60);
    db.pages.extend([p60, p61]);
    let mut cl_id = col("id", 56, 4, 1, 4);
    cl_id.nullable = false;
    db.tables.push(TableSpec::new(
        103,
        "CL",
        vec![cl_id],
        TableStorage::Clustered { first: pid(60) },
        3,
    ));

    // LOBS (104): ntext, text and image values behind text pointers to page 47.
    let lob_columns = vec![
        col("id", 56, 4, 1, 4),
        col("nt", 99, 16, 2, -1),
        col("t", 35, 16, 3, -2),
        col("img", 34, 16, 4, -3),
    ];
    let p45 = PageSpec::new(pid(45), 1, 104, 0).record(data_record(
        &1i32.to_le_bytes(),
        4,
        &[],
        &[
            (&text_pointer(0x11, pid(47), 0), true),
            (&text_pointer(0x12, pid(47), 1), true),
            (&text_pointer(0x13, pid(47), 2), true),
        ],
    ));
    let p47 = PageSpec::new(pid(47), 3, 104, 255)
        .record(small_lob_record(0x11, &utf16("<NULL>"), 0))
        .record(small_lob_record(0x12, b"0123456789", 0))
        .record(small_lob_record(0x13, &[0xde, 0xad], 0));
    db.pages
        .extend([DatabaseSpec::iam_page(pid(46), 104, 0, &[pid(45)], &[]), p45, p47]);
    db.tables.push(TableSpec {
        lob_iam: Some(pid(57)),
        ..TableSpec::new(
            104,
            "LOBS",
            lob_columns,
            TableStorage::Heap {
                iam: pid(46),
                singles: vec![pid(45)],
                extents: vec![],
            },
            1,
        )
    });

    // DROPPED (105): column 2 was dropped; records still carry its bytes and a third column count.
    let mut fixed = Vec::new();
    fixed.extend_from_slice(&5i32.to_le_bytes());
    fixed.extend_from_slice(&[0xee, 0xee]);
    fixed.extend_from_slice(&77i16.to_le_bytes());
    let p62 = PageSpec::new(pid(62), 1, 105, 0).record(data_record(&fixed, 4, &[], &[]));
    db.pages
        .extend([DatabaseSpec::iam_page(pid(63), 105, 0, &[pid(62)], &[]), p62]);
    db.tables.push(TableSpec::new(
        105,
        "DROPPED",
        vec![col("id", 56, 4, 1, 4), col("v", 52, 2, 3, 10)],
        TableStorage::Heap {
            iam: pid(63),
            singles: vec![pid(62)],
            extents: vec![],
        },
        1,
    ));

    // TB_USER (106): a personal-data table, present so its catalog entry can be listed.
    db.pages.push(DatabaseSpec::iam_page(pid(64), 106, 0, &[], &[]));
    db.tables.push(TableSpec::new(
        106,
        "TB_USER",
        vec![col("strAccountID", 175, 21, 1, 4)],
        TableStorage::Heap {
            iam: pid(64),
            singles: vec![],
            extents: vec![],
        },
        0,
    ));
    db
}

/// The backup of `db`, written by its release unless `options` names another.
/// Whether TYPES.id reads as nullable (SQL Server 2000 keeps the flag; later catalogs' flag is not read).
fn types_nullable_id(database: &Database<'_>) -> bool {
    database.table("TYPES").unwrap().column("id").unwrap().nullable
}

fn build(db: &DatabaseSpec, options: ContainerOptions) -> Vec<u8> {
    let options = ContainerOptions {
        software_major: options
            .software_major
            .or_else(|| Some(software_major_for(db.version))),
        ..options
    };
    container(&db.data_stream(), options)
}

fn open(bytes: Vec<u8>) -> Backup {
    Backup::from_bytes(bytes).expect("synthetic backup opens")
}

fn rows(database: &Database<'_>, table: &str) -> Vec<Vec<Value>> {
    let table = database.table(table).unwrap();
    let mut rows = Vec::new();
    database
        .scan(table, |row| {
            rows.push(row);
            Ok(())
        })
        .unwrap();
    rows
}

#[test]
fn reads_the_container_and_catalog() {
    for version in FLAVOURS {
        let backup = open(build(&standard_at(version), ContainerOptions::default()));
        let info = backup.mtf_info();
        assert_eq!(info.software_version, (software_major_for(version), 0));
        assert_eq!(info.format_logical_block, 1024);
        let (pages, empty) = backup.page_counts();
        assert!(pages > 10);
        // The never-formatted pages: the gaps inside the extents and the two the stream ends with.
        let stream = standard_at(version).data_stream();
        let zeros = |pages: &[u8]| {
            pages
                .chunks(PAGE)
                .filter(|page| page.iter().all(|&b| b == 0))
                .count()
        };
        // SQL Server 2019 and 2022 repeat the first 16 pages in a second data stream.
        let repeated = if software_major_for(version) >= 15 {
            zeros(&stream[..16 * PAGE])
        } else {
            0
        };
        assert!(zeros(&stream) >= 2);
        assert_eq!(empty, zeros(&stream) + repeated);
        let database = backup.database().unwrap();
        assert_eq!(database.version(), (version == 539).then_some(539));
        if version == 539 {
            assert_eq!(
                (database.name(), database.create_version()),
                (Some("synthetic_db"), Some(539))
            );
            assert!(!types_nullable_id(&database));
        } else {
            assert_eq!((database.name(), database.create_version()), (None, None));
        }
        let names: Vec<&str> = database.tables().iter().map(|t| t.name.as_str()).collect();
        assert_eq!(names, ["CL", "DROPPED", "FWD", "LOBS", "TB_USER", "TYPES"]);
        let types = database.table("types").unwrap();
        assert_eq!(types.columns.len(), 20);
        assert_eq!(types.catalog_row_count, 3);
        assert!(matches!(types.storage, Storage::Heap { .. }));
        assert!(matches!(
            database.table("CL").unwrap().storage,
            Storage::Clustered { .. }
        ));
        let c = types.column("c").unwrap();
        assert_eq!(
            (c.sql_type, c.length, c.code_page()),
            (SqlType::Char, 4, Some(1252))
        );
        assert_eq!(database.table("LOBS").unwrap().lob_first_iam, Some(pid(57)));
        assert_eq!(database.table("nope").unwrap_err().kind(), ErrorKind::NotFound);
    }
}

#[test]
fn decodes_every_column_type() {
    for version in FLAVOURS {
        let backup = open(build(&standard_at(version), ContainerOptions::default()));
        let database = backup.database().unwrap();
        let rows = rows(&database, "TYPES");
        assert_eq!(rows.len(), 3, "the stale unallocated page is not read");
        let r = &rows[0];
        assert_eq!(r[0], Value::Int(1));
        assert_eq!(
            (r[1].clone(), r[2].clone()),
            (Value::Bit(false), Value::Bit(true))
        );
        assert_eq!(r[3], Value::Int(250));
        assert_eq!(r[4], Value::Int(-300));
        assert_eq!(r[5], Value::Int(-5_000_000_000));
        assert_eq!(r[6], Value::Real(1.5));
        assert_eq!(r[7], Value::Float(-0.25));
        assert_eq!(r[8].to_string(), "-123.45");
        assert_eq!(r[9].to_string(), "100.0000");
        assert_eq!(r[10].to_string(), "2.5000");
        assert_eq!(r[11].to_string(), "-1.0000");
        assert_eq!(r[12].to_string(), "2000-01-01 01:01:01.003");
        assert_eq!(r[13].to_string(), "1900-01-02 01:01:00");
        assert_eq!(r[14], Value::Text(b"ab  ".to_vec()));
        assert_eq!(r[15], Value::Unicode("\u{d55c}x".into()));
        assert_eq!(r[16], Value::Binary(vec![1, 2, 3]));
        assert_eq!(r[17], Value::Text(b"hello".to_vec()));
        assert_eq!(r[18], Value::Unicode("w".into()));
        assert_eq!(r[19], Value::Binary(vec![9, 8]));
        // Row 2: NULLs from the bitmap (a fixed column and a trailing variable one), an empty varchar.
        assert_eq!(rows[1][3], Value::Null);
        assert_eq!(rows[1][19], Value::Null);
        assert_eq!(rows[1][17], Value::Text(Vec::new()));
        assert_eq!(rows[1][18], Value::Unicode("z".into()));
        // Row 3: variable columns left out at the end of a record are NULL.
        assert_eq!(rows[2][17], Value::Null);
        assert_eq!(rows[2][18], Value::Null);
        assert_eq!(rows[2][19], Value::Null);
    }
}

#[test]
fn follows_forwarded_rows_and_skips_ghosts() {
    for version in FLAVOURS {
        let backup = open(build(&standard_at(version), ContainerOptions::default()));
        let database = backup.database().unwrap();
        let table = database.table("FWD").unwrap();
        let mut rows = Vec::new();
        let stats = database
            .scan(table, |row| {
                rows.push(row);
                Ok(())
            })
            .unwrap();
        assert_eq!(
            rows,
            [
                vec![Value::Int(1), Value::Text(b"first-moved".to_vec())],
                vec![Value::Int(2), Value::Text(b"second".to_vec())],
            ]
        );
        assert_eq!(
            (stats.forwarding_stubs, stats.ghost_records, stats.rows),
            (1, 1, 2)
        );
        // Header slot counts include the stub, the forwarded record and the ghost.
        assert_eq!(database.header_slot_count(table).unwrap(), 5);
    }
}

#[test]
fn reads_clustered_tables_in_chain_order() {
    for version in FLAVOURS {
        let backup = open(build(&standard_at(version), ContainerOptions::default()));
        let database = backup.database().unwrap();
        assert_eq!(
            rows(&database, "CL"),
            [[Value::Int(10)], [Value::Int(11)], [Value::Int(12)]]
        );
    }
}

#[test]
fn reads_small_text_values() {
    for version in FLAVOURS {
        let backup = open(build(&standard_at(version), ContainerOptions::default()));
        let database = backup.database().unwrap();
        assert_eq!(
            rows(&database, "LOBS"),
            [vec![
                Value::Int(1),
                Value::Unicode("<NULL>".into()),
                Value::Text(b"0123456789".to_vec()),
                Value::Binary(vec![0xde, 0xad]),
            ]]
        );
    }
}

#[test]
fn ignores_dropped_columns() {
    for version in FLAVOURS {
        let backup = open(build(&standard_at(version), ContainerOptions::default()));
        let database = backup.database().unwrap();
        let table = database.table("DROPPED").unwrap();
        let mut rows = Vec::new();
        let stats = database
            .scan(table, |row| {
                rows.push(row);
                Ok(())
            })
            .unwrap();
        assert_eq!(rows, [[Value::Int(5), Value::Int(77)]]);
        assert_eq!(stats.records_with_dropped_columns, 1);
    }
}

fn open_error(bytes: Vec<u8>) -> mssql_bak::Error {
    match Backup::from_bytes(bytes) {
        Ok(_) => panic!("expected an error"),
        Err(error) => error,
    }
}

#[test]
fn refuses_compressed_and_encrypted_backups() {
    let db = standard();
    let compressed = open_error(build(
        &db,
        ContainerOptions {
            block_attributes: 1 << 2,
            ..Default::default()
        },
    ));
    assert_eq!(compressed.kind(), ErrorKind::Unsupported);
    assert_eq!(compressed.refusal(), Some(Refusal::Compressed));
    assert!(compressed.message().contains("compressed"), "{compressed}");
    let software = open_error(build(
        &db,
        ContainerOptions {
            software_compression: 3,
            ..Default::default()
        },
    ));
    assert!(software.message().contains("compressed"), "{software}");
    assert_eq!(software.refusal(), Some(Refusal::Compressed));
    let stream = open_error(build(
        &db,
        ContainerOptions {
            stream_media_attributes: 1 << 4,
            ..Default::default()
        },
    ));
    assert!(stream.message().contains("compressed stream"), "{stream}");
    let encrypted = open_error(build(
        &db,
        ContainerOptions {
            stream_media_attributes: 1 << 3,
            ..Default::default()
        },
    ));
    assert_eq!(encrypted.kind(), ErrorKind::Unsupported);
    assert_eq!(encrypted.refusal(), Some(Refusal::Encrypted));
    assert!(encrypted.message().contains("encrypted"), "{encrypted}");
}

#[test]
fn refuses_differential_and_log_backups() {
    let db = standard();
    for bits in [1 << 3, 1 << 4] {
        let error = open_error(build(
            &db,
            ContainerOptions {
                set_attributes: Some(bits),
                ..Default::default()
            },
        ));
        assert_eq!(error.kind(), ErrorKind::Unsupported);
        assert_eq!(error.refusal(), Some(Refusal::Differential));
        assert!(error.message().contains("differential"), "{error}");
    }
    let log = open_error(build(
        &db,
        ContainerOptions {
            omit_data: true,
            ..Default::default()
        },
    ));
    assert_eq!(log.kind(), ErrorKind::Unsupported);
    assert_eq!(log.refusal(), Some(Refusal::Log));
    assert!(log.message().contains("no database data stream"), "{log}");
}

#[test]
fn refuses_other_database_versions() {
    // A SQL Server 2005 database in a backup that claims SQL Server 2000.
    let mut db = standard();
    db.version = 611;
    let with_major = |major| ContainerOptions {
        software_major: Some(major),
        ..Default::default()
    };
    let backup = open(build(&db, with_major(8)));
    let error = backup.database().err().expect("version refused");
    assert_eq!(error.kind(), ErrorKind::Unsupported);
    assert_eq!(error.refusal(), Some(Refusal::Version));
    assert!(
        error
            .message()
            .contains("SQL Server 2005 database (database version 611)"),
        "{error}"
    );

    // The start-of-set block names the release before the boot page is read: SQL Server 2005 has its own
    // refusal; other releases are not read at all.
    let backup = open(build(&standard(), with_major(9)));
    let error = backup.database().err().expect("SQL Server 2005 refused");
    assert_eq!(error.refusal(), Some(Refusal::Sql2005));
    assert!(
        error
            .message()
            .contains("a backup written by SQL Server 2005 (backup software version 9)"),
        "{error}"
    );
    for (major, release) in [
        (7, "an unknown release (backup software version 7)"),
        (17, "an unknown release (backup software version 17)"),
    ] {
        let backup = open(build(&standard(), with_major(major)));
        let error = backup.database().err().expect("release refused");
        assert_eq!(error.refusal(), Some(Refusal::Version));
        assert!(error.message().contains(release), "{error}");
    }

    // A later release's boot page is not read: the backup set's release alone chooses the catalog.
    let backup = open(build(&standard_at(904), with_major(16)));
    let database = backup.database().unwrap();
    assert_eq!((database.flavour(), database.version()), (Flavour::Sql2008, None));

    // Every release from SQL Server 2008 to 2022 is read.
    for version in [655, 660, 661, 706, 782, 852, 868, 869, 904, 957] {
        let backup = open(build(&standard_at(version), ContainerOptions::default()));
        let database = backup.database().unwrap();
        assert_eq!((database.flavour(), database.version()), (Flavour::Sql2008, None));
    }
}

#[test]
fn refuses_striped_and_spanning_backups() {
    let error = open_error(build(
        &standard(),
        ContainerOptions {
            media_sequence: Some(2),
            ..Default::default()
        },
    ));
    assert_eq!(error.refusal(), Some(Refusal::Striped));
    assert!(error.message().contains("medium 2"), "{error}");

    // One stripe of a striped backup: the other file holds the boot page.
    let pages = standard().build_pages();
    let stripe: Vec<Vec<u8>> = pages
        .into_iter()
        .filter(|p| p[32..36] != 9u32.to_le_bytes())
        .collect();
    let stripe = stream_of(&stripe);
    let backup = open(container(&stripe, ContainerOptions::default()));
    let error = backup.database().err().expect("stripe refused");
    assert_eq!(error.refusal(), Some(Refusal::Striped));
    assert!(error.message().contains("(1:9)"), "{error}");
}

#[test]
fn reports_the_container_facts() {
    let backup = open(build(
        &standard(),
        ContainerOptions {
            log_bytes: 3000,
            ..Default::default()
        },
    ));
    let info = backup.mtf_info();
    assert_eq!(info.written.unwrap().to_string(), "2003-04-05 06:07:08");
    assert_eq!(info.time_zone_quarters, None);
    assert_eq!(info.log_bytes, 3000);
    assert_eq!(backup.database().unwrap().flavour(), Flavour::Sql2000);
    let none = open(build(&standard(), ContainerOptions::default()));
    assert_eq!(none.mtf_info().log_bytes, 0);
}

#[test]
fn traces_the_tables_whose_records_were_decoded() {
    for version in FLAVOURS {
        let backup = open(build(&standard_at(version), ContainerOptions::default()));
        let database = backup.database().unwrap();
        assert!(
            database.read_trace().is_empty(),
            "the catalog alone decodes no user record"
        );
        let user = database.table("TB_USER").unwrap();
        database.header_slot_count(user).unwrap();
        assert!(
            database.read_trace().is_empty(),
            "slot counts come from page headers"
        );
        rows(&database, "FWD");
        rows(&database, "CL");
        assert_eq!(database.read_trace(), ["CL", "FWD"]);
    }
}

#[test]
fn counts_skipped_unallocated_pages() {
    for version in FLAVOURS {
        let backup = open(build(&standard_at(version), ContainerOptions::default()));
        let database = backup.database().unwrap();
        let stats = database
            .scan(database.table("TYPES").unwrap(), |_| Ok(()))
            .unwrap();
        // Extent 6 maps pages 48 to 55: 48 and 49 hold rows; 50 is stale and 51 to 55 were never allocated.
        assert_eq!((stats.pages, stats.pages_skipped, stats.rows), (2, 6, 3));
    }
}

#[test]
fn reads_built_heaps_of_every_numeric_and_text_type_over_extents() {
    for version in FLAVOURS {
        let mut db = DatabaseSpec::new("built");
        db.version = version;
        let columns = [
            HeapColumn::int("id"),
            HeapColumn::smallint("s"),
            HeapColumn::tinyint("t"),
            HeapColumn::real("r"),
            HeapColumn::float("f"),
            HeapColumn::money("m"),
            HeapColumn::decimal("d", 9, 3, 5),
            HeapColumn::char("c", 3),
            HeapColumn::varchar("v", 40),
            HeapColumn::nvarchar("n", 10),
        ];
        let rows: Vec<Vec<Option<Vec<u8>>>> = (0..900i32)
            .map(|i| {
                vec![
                    Some(i.to_le_bytes().to_vec()),
                    Some((-(i as i16)).to_le_bytes().to_vec()),
                    Some(vec![(i % 256) as u8]),
                    Some((i as f32 / 4.0).to_le_bytes().to_vec()),
                    Some((f64::from(i) * 1e-3).to_le_bytes().to_vec()),
                    Some((i64::from(i) * -10_001).to_le_bytes().to_vec()),
                    Some({
                        let mut d = vec![u8::from(i % 2 == 0)];
                        d.extend_from_slice(&(i as u32 * 7).to_le_bytes());
                        d
                    }),
                    Some(b"ab ".to_vec()),
                    (i % 3 != 0).then(|| format!("row {i} with some padding text").into_bytes()),
                    (i % 5 == 0).then(|| utf16("\u{d55c}\u{ae00}")),
                ]
            })
            .collect();
        let next = db.add_heap(200, "BUILT", &columns, &rows, 64);
        assert!(next > 72, "more than eight pages, so whole extents");
        let backup = open(build(&db, ContainerOptions::default()));
        let database = backup.database().unwrap();
        let read = rows_of(&database, "BUILT");
        assert_eq!(read.len(), 900);
        for (i, row) in read.iter().enumerate() {
            let i = i as i32;
            assert_eq!(row[0], Value::Int(i64::from(i)));
            assert_eq!(row[1], Value::Int(-i64::from(i)));
            assert_eq!(row[3], Value::Real(i as f32 / 4.0));
            assert_eq!(row[4], Value::Float(f64::from(i) * 1e-3));
            assert_eq!(row[5], Value::Money(i64::from(i) * -10_001));
            let sign = if i % 2 == 0 || i == 0 { "" } else { "-" };
            let magnitude = i * 7;
            assert_eq!(
                row[6].to_string(),
                format!("{sign}{}.{:03}", magnitude / 1000, magnitude % 1000)
            );
            assert_eq!(row[7], Value::Text(b"ab ".to_vec()));
            assert_eq!(
                row[8],
                if i % 3 != 0 {
                    Value::Text(format!("row {i} with some padding text").into_bytes())
                } else {
                    Value::Null
                }
            );
            assert_eq!(
                row[9],
                if i % 5 == 0 {
                    Value::Unicode("\u{d55c}\u{ae00}".into())
                } else {
                    Value::Null
                }
            );
        }
    }
}

/// A PFS page starts the extent of each later PFS interval (page 8088, 16176, ...), and that extent's other pages can be
/// a heap's: the heap's IAM maps the whole extent, the PFS page is skipped as the allocation map's own, and the heap's
/// rows on the extent's other pages are read.
#[test]
fn reads_a_heap_whose_extent_starts_with_a_pfs_page() {
    for version in FLAVOURS {
        let mut db = DatabaseSpec::new("pfs");
        db.version = version;
        let columns = [HeapColumn::int("id"), HeapColumn::char("c", 200)];
        let rows: Vec<Vec<Option<Vec<u8>>>> = (0..900i32)
            .map(|i| vec![Some(i.to_le_bytes().to_vec()), Some(vec![b'x'; 200])])
            .collect();
        // The IAM at 8087, so the data starts in the extent at 8088, whose first page is the second PFS page.
        db.add_heap(200, "LATE", &columns, &rows, 8087);
        let backup = open(build(&db, ContainerOptions::default()));
        let database = backup.database().unwrap();
        let read = rows_of(&database, "LATE");
        assert_eq!(read.len(), 900);
        for (i, row) in read.iter().enumerate() {
            assert_eq!(row[0], Value::Int(i as i64));
        }
        let stats = database
            .scan(database.table("LATE").unwrap(), |_| Ok(()))
            .unwrap();
        assert!(stats.pages > 8, "the heap spans whole extents");
        assert_eq!(stats.rows, 900);
    }
}

fn rows_of(database: &Database<'_>, table: &str) -> Vec<Vec<Value>> {
    rows(database, table)
}

#[test]
fn refuses_files_that_are_not_backups() {
    let error = open_error(b"PK\x03\x04 not a tape".repeat(10));
    assert_eq!(error.kind(), ErrorKind::Unsupported);
    let error = open_error(Vec::new());
    assert_eq!(error.kind(), ErrorKind::Unsupported);
}

#[test]
fn refuses_unknown_text_structures() {
    // A root of structure type 1, whose layout is neither published nor observed; roots of types 5 and 4 whose
    // bytes are not a tree's root (no links).
    for (structure, expected) in [
        (1, "structure type 1"),
        (5, "holds 0 of at most"),
        (4, "holds 0 of at most"),
    ] {
        for version in FLAVOURS {
            let mut db = standard_at(version);
            for page in &mut db.pages {
                if page.id == pid(47) {
                    page.records[1] = Some(small_lob_record(0x12, b"0123456789", structure));
                }
            }
            let backup = open(build(&db, ContainerOptions::default()));
            let database = backup.database().unwrap();
            let error = database
                .scan(database.table("LOBS").unwrap(), |_| Ok(()))
                .unwrap_err();
            assert_eq!(error.kind(), ErrorKind::Unsupported);
            assert_eq!(error.refusal(), Some(Refusal::TextTree));
            assert!(error.message().contains(expected), "{error}");
        }
    }
}

/// SVD-143 (Q-1830): blocks of the data stream that are not pages (a header version other than 1, a page type no
/// published source names, a page id out of its place in its extent) are skipped and counted with their offsets,
/// never read; the tables read as before.
#[test]
fn skips_and_counts_blocks_that_are_not_pages() {
    for version in FLAVOURS {
        let db = standard_at(version);
        let mut data = db.data_stream();
        let blocks = data.len() / PAGE;
        // The stream ends with two never-formatted pages; append three blocks that are not pages after them.
        let mut stale = vec![0x5a_u8; PAGE];
        stale[0] = 0x22;
        let mut unknown_kind = vec![0u8; PAGE];
        unknown_kind[0] = 1;
        unknown_kind[1] = 101;
        // A copy of page 0 whose page id is not the id of its place (block `blocks + 2`) within an extent.
        let mut misplaced = data[..PAGE].to_vec();
        misplaced[32..36].copy_from_slice(&(blocks as u32 + 3).to_le_bytes());
        for block in [&stale, &unknown_kind, &misplaced] {
            data.extend_from_slice(block);
        }
        let backup = open(container(
            &data,
            ContainerOptions {
                software_major: Some(software_major_for(version)),
                ..ContainerOptions::default()
            },
        ));
        let skipped = backup.skipped_blocks();
        assert_eq!(skipped.len(), 3, "{version}");
        assert!(
            skipped.windows(2).all(|pair| pair[1] - pair[0] == PAGE as u64),
            "{version}"
        );
        let reference = open(build(&db, ContainerOptions::default()));
        assert!(reference.skipped_blocks().is_empty());
        assert_eq!(backup.page_counts(), reference.page_counts(), "{version}");
        let database = backup.database().unwrap();
        let reference_database = reference.database().unwrap();
        assert_eq!(
            rows(&database, "TYPES"),
            rows(&reference_database, "TYPES"),
            "{version}"
        );
    }
}

#[test]
fn refuses_a_data_stream_that_is_not_whole_pages() {
    for version in FLAVOURS {
        let mut data = standard_at(version).data_stream();
        data.truncate(data.len() - 100);
        let error = open_error(container(&data, ContainerOptions::default()));
        assert_eq!(error.kind(), ErrorKind::Unsupported);
        assert!(error.message().contains("whole number of 8 KB pages"), "{error}");
    }
}

#[test]
fn detects_checksum_and_pointer_corruption() {
    let good = build(&standard(), ContainerOptions::default());
    // The SSET block's header checksum (SSET at 1536 after TAPE and the soft filemark).
    let mut bad = good.clone();
    bad[1536 + 20] ^= 1;
    assert_eq!(open_error(bad).kind(), ErrorKind::Malformed);

    // A NULL in a NOT NULL column.
    let mut db = standard();
    for page in &mut db.pages {
        if page.id == pid(60) {
            page.records[0] = Some(data_record(&10i32.to_le_bytes(), 1, &[0], &[]));
        }
    }
    let backup = open(build(&db, ContainerOptions::default()));
    let database = backup.database().unwrap();
    let error = database
        .scan(database.table("CL").unwrap(), |_| Ok(()))
        .unwrap_err();
    assert_eq!(error.kind(), ErrorKind::Malformed);

    // An IAM chain that loops back to itself.
    let mut db = standard();
    for page in &mut db.pages {
        if page.id == pid(44) {
            page.next = pid(44);
        }
    }
    let backup = open(build(&db, ContainerOptions::default()));
    let database = backup.database().unwrap();
    let error = database
        .scan(database.table("FWD").unwrap(), |_| Ok(()))
        .unwrap_err();
    assert!(error.message().contains("loops"), "{error}");

    // A variable column that ends past the page's records.
    let mut db = standard();
    for page in &mut db.pages {
        if page.id == pid(42) {
            let mut r = data_record(&2i32.to_le_bytes(), 2, &[], &[(b"second", false)]);
            let n = r.len();
            r[n - 8] = 0xff;
            r[n - 7] = 0x1f;
            page.records[1] = Some(r);
        }
    }
    let backup = open(build(&db, ContainerOptions::default()));
    let database = backup.database().unwrap();
    let error = database
        .scan(database.table("FWD").unwrap(), |_| Ok(()))
        .unwrap_err();
    assert_eq!(error.kind(), ErrorKind::Malformed);
}

/// Opens, lists and scans everything, returning whether it all succeeded; never panics.
fn read_everything(bytes: Vec<u8>) -> bool {
    let Ok(backup) = Backup::from_bytes(bytes) else {
        return false;
    };
    let Ok(database) = backup.database() else {
        return false;
    };
    let mut ok = true;
    for table in database.tables() {
        ok &= database.scan(table, |_| Ok(())).is_ok();
        ok &= database.header_slot_count(table).is_ok();
    }
    ok
}

#[test]
fn truncated_files_are_errors() {
    for version in FLAVOURS {
        let good = build(&standard_at(version), ContainerOptions::default());
        assert!(read_everything(good.clone()));
        for len in (0..good.len() - 1).step_by(509) {
            assert!(!read_everything(good[..len].to_vec()), "truncated to {len} bytes");
        }
    }
}

#[test]
fn corrupted_bytes_never_panic() {
    for version in FLAVOURS {
        let good = build(&standard_at(version), ContainerOptions::default());
        let mut state = 0x2545_f491_4f6c_dd1du64;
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
            read_everything(bytes);
        }
    }
}

#[test]
fn restores_torn_page_bits() {
    for version in FLAVOURS {
        // Page 48 is written with torn-page bits; its rows only decode once they are restored.
        let db = standard_at(version);
        let built = db.build_pages();
        let torn = built.iter().find(|p| p[32..36] == 48u32.to_le_bytes()).unwrap();
        assert_eq!(u16::from_le_bytes([torn[4], torn[5]]) & 0x100, 0x100);
        let backup = open(build(&db, ContainerOptions::default()));
        let database = backup.database().unwrap();
        assert_eq!(rows(&database, "TYPES")[0][0], Value::Int(1));
    }
}

/// The SQL Server 2000 boot record (52 bytes, then the 256-byte database name) may end at the slot array, not past it.
#[test]
fn reads_a_boot_record_that_ends_at_the_slot_array() {
    for (slots, fits) in [(3894u16, true), (3895, false)] {
        let mut pages = standard().build_pages();
        let boot = pages
            .iter_mut()
            .find(|p| p[32..36] == 9u32.to_le_bytes())
            .expect("boot page");
        assert_eq!(boot[8190..8192], 96u16.to_le_bytes());
        boot[22..24].copy_from_slice(&slots.to_le_bytes());
        let backup = open(container(&stream_of(&pages), ContainerOptions::default()));
        match backup.database() {
            Ok(database) => {
                assert!(fits, "{slots} slots: the record runs past them");
                assert_eq!(database.name(), Some("synthetic_db"));
            }
            Err(error) => {
                assert!(!fits, "{slots} slots: {error}");
                assert!(error.message().contains("boot record too short"), "{error}");
            }
        }
    }
}

/// Only a leaf page of sysindexes' own clustered index, whose rows name it as sysindexes' first page, is sysindexes:
/// a page of its index id 1 and a page whose rows name it as another table's first page are not.
#[test]
fn finds_sysindexes_by_its_header_and_its_own_row() {
    let mut db = standard();
    db.pages
        .push(PageSpec::new(pid(300), 1, 2, 1).record(sysindexes_row(
            2,
            1,
            pid(300),
            PageId { file: 0, page: 0 },
            0,
        )));
    db.pages
        .push(PageSpec::new(pid(301), 1, 2, 0).record(sysindexes_row(
            99,
            1,
            pid(301),
            PageId { file: 0, page: 0 },
            0,
        )));
    let backup = open(build(&db, ContainerOptions::default()));
    let database = backup.database().unwrap();
    assert_eq!(rows(&database, "TYPES")[0][0], Value::Int(1));

    // A second page that passes both is refused.
    let mut db = standard();
    db.pages
        .push(PageSpec::new(pid(300), 1, 2, 0).record(sysindexes_row(
            2,
            1,
            pid(300),
            PageId { file: 0, page: 0 },
            0,
        )));
    let error = open(build(&db, ContainerOptions::default()))
        .database()
        .err()
        .expect("refused");
    assert!(
        error
            .message()
            .contains("two page chains both claim to be sysindexes"),
        "{error}"
    );
}

/// Rewrites, in built pages, `at` bytes into syscolumns' row for column `name` of system table `table`.
fn patch_syscolumns(pages: &mut [Vec<u8>], table: u32, name: &str, at: usize, value: &[u8]) {
    let name = utf16(name);
    let mut found = 0;
    for page in pages
        .iter_mut()
        .filter(|p| p[1] == 1 && p[24..28] == 3u32.to_le_bytes())
    {
        let slots = usize::from(u16::from_le_bytes([page[22], page[23]]));
        for slot in 0..slots {
            let s = 8192 - 2 - 2 * slot;
            let start = usize::from(u16::from_le_bytes([page[s], page[s + 1]]));
            // The header, 42 fixed bytes, the column count and 3-byte null bitmap, one variable column: the name.
            let end = start + usize::from(u16::from_le_bytes([page[start + 53], page[start + 54]]));
            if page[start + 4..start + 8] == table.to_le_bytes() && page[start + 55..end] == name[..] {
                page[start + at..start + at + value.len()].copy_from_slice(value);
                found += 1;
            }
        }
    }
    assert_eq!(found, 1, "syscolumns row");
}

/// A system table column is read only where SQL Server 2000 keeps it: at its offset, with its type and length.
#[test]
fn refuses_a_2000_catalog_whose_layout_differs() {
    // syscolumns.xoffset (record offset 18 of its row) at another offset, and syscolumns.colid of another type.
    for (column, at, value) in [("xoffset", 18, 30u16.to_le_bytes()), ("colid", 8, [56, 0])] {
        let mut pages = standard().build_pages();
        patch_syscolumns(&mut pages, 3, column, at, &value);
        if at == 8 {
            patch_syscolumns(&mut pages, 3, column, 10, &[56, 0]);
        }
        let error = open(container(&stream_of(&pages), ContainerOptions::default()))
            .database()
            .err()
            .expect("refused");
        assert_eq!(error.kind(), ErrorKind::Unsupported, "{error}");
        assert!(
            error.message().contains(&format!(
                "syscolumns.{column} is not stored where SQL Server 2000 keeps it"
            )),
            "{error}"
        );
    }
}

fn page_of(db: &mut DatabaseSpec, id: u32) -> &mut PageSpec {
    db.pages.iter_mut().find(|p| p.id == pid(id)).expect("page")
}

/// A clustered table's scan counts its pages, ghosts, unverified checksums and (in a later release) pages an upgraded
/// database names by object id; its header slot count includes the ghost.
#[test]
fn counts_a_clustered_table_s_pages() {
    for version in FLAVOURS {
        let mut db = standard_at(version);
        let first = page_of(&mut db, 60);
        first.checksum = true;
        first
            .records
            .push(Some(record_of_type(6, &13i32.to_le_bytes(), 1, &[], &[])));
        if version != 539 {
            page_of(&mut db, 61).upgraded = true;
        }
        let backup = open(build(&db, ContainerOptions::default()));
        let database = backup.database().unwrap();
        let cl = database.table("CL").unwrap();
        let stats = database.scan(cl, |_| Ok(())).unwrap();
        assert_eq!(
            (
                stats.pages,
                stats.rows,
                stats.ghost_records,
                stats.unverified_checksums
            ),
            (2, 3, 1, 1),
            "{version}"
        );
        assert_eq!(stats.upgraded_pages, u64::from(version != 539), "{version}");
        assert_eq!(database.header_slot_count(cl).unwrap(), 4, "{version}");
    }
}

/// A forwarding stub must lead to a slot of one of the heap's own data pages.
#[test]
fn a_forwarding_stub_that_leads_elsewhere_is_damage() {
    // A text page of the heap's own object, a data page of another table, and a slot past the target's slot array.
    for (target, slot) in [(56, 0), (48, 0), (43, 9)] {
        let mut db = standard();
        db.pages
            .push(PageSpec::new(pid(56), 3, 102, 0).record(small_lob_record(1, b"x", 0)));
        page_of(&mut db, 42).records[0] = Some(forwarding_stub(pid(target), slot));
        let backup = open(build(&db, ContainerOptions::default()));
        let database = backup.database().unwrap();
        let error = database
            .scan(database.table("FWD").unwrap(), |_| Ok(()))
            .unwrap_err();
        assert!(
            error
                .message()
                .contains("forwarding stub on page (1:42) points away"),
            "({target}, {slot}): {error}"
        );
    }
}
