//! T-SVD-14 (SVD-140, SVD-143) on a real server database backup and the CSV export made from the same database;
//! ignored by default. `CS_BAK_FILE` names the backup and `CS_BAK_EXPORT` the export folder (SVD-100); the
//! conversion test also needs the client (`CS_KO_CLIENT_DIR`). Work folders go under `CS_CONVERT_TEST_OUTPUT` when
//! it is set. Only counts, table names and differing paths are printed, never cell text.

use std::{
    collections::BTreeMap,
    env, fs,
    path::{Path, PathBuf},
    process::Command,
};

use ko_formats::server_export::{Cell, ServerExport};
use sha2::{Digest, Sha256};

fn inputs() -> Option<(PathBuf, PathBuf)> {
    match (env::var_os("CS_BAK_FILE"), env::var_os("CS_BAK_EXPORT")) {
        (Some(file), Some(export)) => Some((file.into(), export.into())),
        _ => {
            eprintln!("CS_BAK_FILE and CS_BAK_EXPORT are not both set; nothing to compare");
            None
        }
    }
}

fn work_dir() -> tempfile::TempDir {
    match env::var_os("CS_CONVERT_TEST_OUTPUT") {
        Some(dir) => {
            fs::create_dir_all(&dir).unwrap();
            tempfile::tempdir_in(dir).unwrap()
        }
        None => tempfile::tempdir().unwrap(),
    }
}

/// Copies a file or folder (the export folder refuses links, SVD-105).
fn copy(from: &Path, to: &Path) {
    if from.is_dir() {
        fs::create_dir_all(to).unwrap();
        for entry in fs::read_dir(from).unwrap() {
            let entry = entry.unwrap();
            copy(&entry.path(), &to.join(entry.file_name()));
        }
    } else {
        fs::copy(from, to).unwrap();
    }
}

/// Two `--server` folders: the export as it is, and the backup with the same `maps/`.
fn folders(work: &Path, file: &Path, export: &Path) -> (PathBuf, PathBuf) {
    let csv = work.join("server-csv");
    copy(export, &csv);
    let bak = work.join("server-bak");
    fs::create_dir_all(&bak).unwrap();
    copy(file, &bak.join(file.file_name().unwrap()));
    copy(&export.join("maps"), &bak.join("maps"));
    (csv, bak)
}

fn cells_equal(a: &Cell, b: &Cell) -> bool {
    match (a, b) {
        // SVD-143: reals compare by value.
        (Cell::Real(x), Cell::Real(y)) => x == y,
        _ => a == b,
    }
}

/// The read tables of both folders, compared in memory row by row and cell by cell.
#[test]
#[ignore = "needs a real backup and its export (CS_BAK_FILE, CS_BAK_EXPORT)"]
fn t_svd_14_backup_tables_equal_the_export() {
    let Some((file, export)) = inputs() else {
        return;
    };
    let work = work_dir();
    let (csv, bak) = folders(work.path(), &file, &export);
    let from_csv = ServerExport::open(&csv, None).unwrap();
    let from_bak = ServerExport::open(&bak, None).unwrap();
    assert_eq!(
        from_csv.tables.keys().collect::<Vec<_>>(),
        from_bak.tables.keys().collect::<Vec<_>>()
    );
    let mut differing = 0;
    println!("table rows_csv rows_backup dropped_csv dropped_backup differing_rows");
    for (name, left) in &from_csv.tables {
        let right = &from_bak.tables[name];
        let rows =
            |table: &ko_formats::server_export::Table| table.rows.iter().chain(&table.dropped_rows).count();
        let mut diff = 0;
        for (a, b) in left
            .rows
            .iter()
            .zip(&right.rows)
            .chain(left.dropped_rows.iter().zip(&right.dropped_rows))
        {
            let same = a.line == b.line
                && a.cells.len() == b.cells.len()
                && a.cells.iter().zip(&b.cells).all(|(x, y)| cells_equal(x, y));
            diff += usize::from(!same);
        }
        diff += rows(left).abs_diff(rows(right));
        differing += diff;
        println!(
            "{name} {} {} {} {} {diff}",
            left.rows.len(),
            right.rows.len(),
            left.dropped_rows.len(),
            right.dropped_rows.len()
        );
    }
    let backup = from_bak.backup.as_ref().unwrap();
    println!(
        "backup: {} (software version {}.{}), {} catalog tables, {} decoded, log {} bytes",
        backup.release,
        backup.software_version.0,
        backup.software_version.1,
        backup.tables.len(),
        backup.read_trace.len(),
        backup.log_bytes
    );
    assert_eq!(differing, 0, "rows differ");
}

fn hashes(root: &Path) -> BTreeMap<PathBuf, [u8; 32]> {
    fn visit(root: &Path, path: &Path, files: &mut BTreeMap<PathBuf, [u8; 32]>) {
        for entry in fs::read_dir(path).unwrap() {
            let path = entry.unwrap().path();
            if path.is_dir() {
                visit(root, &path, files);
            } else {
                let digest = Sha256::digest(fs::read(&path).unwrap());
                files.insert(path.strip_prefix(root).unwrap().to_owned(), digest.into());
            }
        }
    }
    let mut files = BTreeMap::new();
    visit(root, root, &mut files);
    files
}

/// Both folders converted with the client: the packages must be byte-identical. The reports differ by design (the
/// backup's adds `server_backup`, and findings name `<backup>:<TABLE>` for `<TABLE>.csv`), so only the package is
/// compared.
#[test]
#[ignore = "needs a real backup, its export and the client (CS_BAK_FILE, CS_BAK_EXPORT, CS_KO_CLIENT_DIR)"]
fn t_svd_14_backup_converts_like_the_export() {
    let Some((file, export)) = inputs() else {
        return;
    };
    let Some(client) = env::var_os("CS_KO_CLIENT_DIR") else {
        eprintln!("CS_KO_CLIENT_DIR is not set; nothing to convert");
        return;
    };
    let work = work_dir();
    let (csv, bak) = folders(work.path(), &file, &export);
    let mut packages = Vec::new();
    for (label, server) in [("csv", &csv), ("backup", &bak)] {
        let out = work.path().join(format!("out-{label}"));
        let output = Command::new(env!("CARGO_BIN_EXE_cs-convert"))
            .arg("convert")
            .arg("--client")
            .arg(&client)
            .arg("--server")
            .arg(server)
            .arg("--out")
            .arg(&out)
            .output()
            .unwrap();
        println!("{label}: exit {:?}", output.status.code());
        assert!(output.status.success(), "the {label} conversion failed");
        packages.push(hashes(&out.join("ko1534.base")));
    }
    let (left, right) = (&packages[0], &packages[1]);
    let only_csv: Vec<_> = left.keys().filter(|k| !right.contains_key(*k)).collect();
    let only_bak: Vec<_> = right.keys().filter(|k| !left.contains_key(*k)).collect();
    let differing: Vec<_> = left
        .iter()
        .filter(|(k, v)| right.get(*k).is_some_and(|w| w != *v))
        .map(|(k, _)| k)
        .collect();
    println!(
        "package files: csv {}, backup {}; only in csv {}, only in backup {}, differing {}",
        left.len(),
        right.len(),
        only_csv.len(),
        only_bak.len(),
        differing.len()
    );
    for path in only_csv.iter().chain(&only_bak).chain(&differing) {
        println!("  {}", path.display());
    }
    assert!(only_csv.is_empty() && only_bak.is_empty() && differing.is_empty());
}
