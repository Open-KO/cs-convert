//! The hidden `bak info` diagnostic on synthetic SQL Server 2000 and 2019 backups: it lists the catalog and decodes
//! no record. There is no `bak dump` or `bak compare`: conversion reads a backup through `--server`.

use std::process::{Command, Output};

use mssql_bak::fixture::{
    ColumnSpec, ContainerOptions, DatabaseSpec, PageSpec, TableSpec, TableStorage, container, data_record,
    pid, software_major_for,
};

/// A personal value placed in the synthetic account table; it must never appear in any output.
const SECRET: &[u8] = b"synthetic-secret";

fn backup(version: u16) -> Vec<u8> {
    let mut db = DatabaseSpec::new("game");
    db.version = version;
    let mut id = ColumnSpec::new("zoneId", 52, 2, 1, 4);
    id.nullable = false;
    let mut name = ColumnSpec::new("strName", 167, 20, 2, -1);
    name.collation = 0x3400_D008;
    let page = PageSpec::new(pid(41), 1, 101, 0)
        .record(data_record(
            &21i16.to_le_bytes(),
            2,
            &[],
            &[(b"alpha, \"b\"", false)],
        ))
        .record(data_record(&22i16.to_le_bytes(), 2, &[1], &[]));
    db.pages
        .extend([DatabaseSpec::iam_page(pid(40), 101, 0, &[pid(41)], &[]), page]);
    db.tables.push(TableSpec::new(
        101,
        "ZONE_INFO",
        vec![id, name],
        TableStorage::Heap {
            iam: pid(40),
            singles: vec![pid(41)],
            extents: vec![],
        },
        2,
    ));

    let account = ColumnSpec::new("strAccountID", 167, 20, 1, -1);
    let page = PageSpec::new(pid(43), 1, 102, 0).record(data_record(&[], 1, &[], &[(SECRET, false)]));
    db.pages
        .extend([DatabaseSpec::iam_page(pid(42), 102, 0, &[pid(43)], &[]), page]);
    db.tables.push(TableSpec::new(
        102,
        "TB_USER",
        vec![account],
        TableStorage::Heap {
            iam: pid(42),
            singles: vec![pid(43)],
            extents: vec![],
        },
        1,
    ));
    container(
        &db.data_stream(),
        ContainerOptions {
            software_major: Some(software_major_for(version)),
            ..Default::default()
        },
    )
}

fn run(args: &[&std::ffi::OsStr]) -> Output {
    Command::new(env!("CARGO_BIN_EXE_cs-convert"))
        .arg("bak")
        .args(args)
        .output()
        .unwrap()
}

fn contains(haystack: &[u8], needle: &[u8]) -> bool {
    haystack.windows(needle.len()).any(|w| w == needle)
}

#[test]
fn bak_info_lists_the_catalog_and_nothing_else() {
    for (version, release, database, name) in [
        (539, "SQL Server 2000", "539 (boot page; created at 539)", "game"),
        (
            904,
            "SQL Server 2019",
            "not read for this release",
            "not read for this release",
        ),
    ] {
        info_lists_the_catalog(version, release, database, name);
    }
}

fn info_lists_the_catalog(version: u16, release: &str, database: &str, name: &str) {
    let tmp = tempfile::tempdir().unwrap();
    let file = tmp.path().join("synthetic.bak");
    std::fs::write(&file, backup(version)).unwrap();

    let info = run(&["info".as_ref(), file.as_os_str()]);
    assert!(info.status.success(), "{}", String::from_utf8_lossy(&info.stderr));
    let text = String::from_utf8(info.stdout).unwrap();
    assert!(
        text.contains(&format!(
            "backup software version: {}.0",
            software_major_for(version)
        )),
        "{text}"
    );
    assert!(text.contains("written: 2003-04-05 06:07:08"), "{text}");
    assert!(
        text.contains(&format!("release: {release} (from the backup set)")),
        "{text}"
    );
    assert!(text.contains(&format!("database version: {database}")), "{text}");
    assert!(text.contains(&format!("database name: {name}")), "{text}");
    assert!(
        text.contains(
            "ZONE_INFO (heap; rows 2 by the catalog, 2 slots by page headers) [read by a conversion]"
        ),
        "{text}"
    );
    assert!(
        text.contains(
            "TB_USER (heap; rows 1 by the catalog, 1 slots by page headers) [personal: never read]"
        ),
        "{text}"
    );
    assert!(
        text.contains("strName varchar(20) NULL collation code page 1252"),
        "{text}"
    );
    assert!(!contains(text.as_bytes(), SECRET));
    assert!(!contains(text.as_bytes(), b"alpha"), "no record is decoded");

    for gone in ["dump", "compare"] {
        let output = run(&[gone.as_ref(), file.as_os_str()]);
        assert_eq!(output.status.code(), Some(2), "bak {gone} is not a command");
        assert!(output.stdout.is_empty());
    }
}
