//! T-CONV-07 and T-CONV-08, and the scan's unit tests, on synthetic sources built here.

use std::{
    fs,
    path::Path,
    sync::{Arc, mpsc},
    time::{Duration, SystemTime},
};

use ko_formats::{server_export::known_tables, tbl::Column};

use super::*;
use crate::test_support::{ITEM_BASE, ITEM_EXTENSION, sparse_tbl, tbl, write_program};

/// A synthetic sound (a fuzz seed of the converter's own).
const PCM8: &[u8] = include_bytes!("../../../ko-formats/fuzz/seeds/wav_read/pcm8-odd-chunks.wav");

pub(super) fn write(path: &Path, bytes: impl AsRef<[u8]>) {
    fs::create_dir_all(path.parent().unwrap()).unwrap();
    fs::write(path, bytes).unwrap();
}

fn column(code: u32) -> Column {
    match code {
        1 => Column::I8,
        2 => Column::U8,
        3 => Column::I16,
        4 => Column::U16,
        5 => Column::I32,
        6 => Column::U32,
        7 => Column::String,
        8 => Column::F32,
        9 => Column::F64,
        _ => unreachable!("a table type code"),
    }
}

/// A synthetic client holding the program and every table of the ko1534 fingerprint with its layout, each with one
/// row of its own key (so no two tables are identical).
pub(super) fn fingerprinted_client(root: &Path) {
    write_program(root);
    for (key, (file, layout)) in detect::fingerprints()[0].tables.iter().enumerate() {
        let columns: Vec<Column> = layout.iter().copied().map(column).collect();
        write(&root.join(file), sparse_tbl(&columns, &[&[(1, key as i64 + 1)]]));
    }
}

/// A synthetic export (SVD-100): every required table with its required columns, `ITEM` rows keyed by the numbers
/// given, and `K_MONSTER` and `K_NPC` rows as (number, looks number) pairs (other cells 1).
pub(super) fn export(root: &Path, items: &[i64], monsters: &[(i64, i64)], npcs: &[(i64, i64)]) {
    write(
        &root.join("export.toml"),
        "format = 1\nencoding = 'utf-8'\nexported = 'synthetic tool'\n",
    );
    for table in known_tables().filter(|table| table.required) {
        let columns: Vec<&str> = table
            .columns
            .iter()
            .filter(|column| column.default.is_none())
            .map(|column| column.name.as_ref())
            .collect();
        let mut csv = columns.join(",") + "\n";
        let rows: Vec<(i64, i64)> = match table.name {
            "ITEM" => items.iter().map(|&number| (number, 1)).collect(),
            "K_MONSTER" => monsters.to_vec(),
            "K_NPC" => npcs.to_vec(),
            _ => Vec::new(),
        };
        for (key, look) in rows {
            let cells: Vec<String> = columns
                .iter()
                .map(|column| {
                    if *column == table.key[0] {
                        key.to_string()
                    } else if *column == "sPid" {
                        look.to_string()
                    } else {
                        "1".into()
                    }
                })
                .collect();
            csv += &(cells.join(",") + "\n");
        }
        write(&root.join(format!("{}.csv", table.name)), csv);
    }
}

fn studio(root: &Path) -> Studio {
    Studio::open(Workspace::open(&root.join("workspace")).unwrap())
}

fn scan_all(studio: &mut Studio) {
    let registry = crate::stock_registry().unwrap();
    studio.scan(&registry, &mut |_| {}, &Cancel::default()).unwrap();
}

/// T-CONV-07 (CONV-052, CONV-053): a client and a server source with one file in both and one unknown file. The
/// scan records every file; the duplicate is one index entry; the unknown file and the source of unknown version
/// are reported unknown; a rescan after touching one file reads only that file.
#[test]
fn t_conv_07_scan_index_duplicates_unknowns_and_rescan() {
    let temp = tempfile::tempdir().unwrap();
    let (client, server) = (temp.path().join("client"), temp.path().join("server"));
    fingerprinted_client(&client);
    let unknown = b"synthetic bytes of no known kind\0\x01\x02";
    write(&client.join("extras/unknown.dat"), unknown);
    export(&server, &[1000], &[], &[]);
    // A sound file nothing refers to: understood, and unused as not referenced (CONV-052).
    write(&client.join("snd/orphan.wav"), PCM8);
    // The duplicate: one client table also lies in the server folder, where it is an unknown file (SVD-105(2)).
    let duplicate = fs::read(client.join("data/mob_us.tbl")).unwrap();
    write(&server.join("copies/mob_us.tbl"), &duplicate);

    let mut studio = studio(temp.path());
    let client_id = studio.add_source(SourceKind::Client, &client).unwrap();
    let server_id = studio.add_source(SourceKind::Server, &server).unwrap();
    scan_all(&mut studio);

    // Every file is recorded.
    for (id, root) in [(&client_id, &client), (&server_id, &server)] {
        let scan = studio.scan_of(id).unwrap();
        let mut walked = Vec::new();
        let mut folders = vec![root.clone()];
        while let Some(folder) = folders.pop() {
            for entry in fs::read_dir(folder).unwrap() {
                let path = entry.unwrap().path();
                if path.is_dir() {
                    folders.push(path);
                } else {
                    let relative = path
                        .strip_prefix(root)
                        .unwrap()
                        .to_str()
                        .unwrap()
                        .replace('\\', "/");
                    walked.push(relative.to_lowercase());
                }
            }
        }
        walked.sort();
        let recorded: Vec<&str> = scan.files.iter().map(|file| file.path.as_str()).collect();
        assert_eq!(recorded, walked, "{id}");
        let opened = scan.files.iter().filter(|file| file.sha256.is_some()).count();
        assert_eq!(
            opened,
            walked.len() - usize::from(*id == client_id),
            "{id}: only the program is never opened"
        );
        assert_eq!(
            scan.files_read.len(),
            opened,
            "{id}: the first scan reads every other file"
        );
    }
    let client_scan = studio.scan_of(&client_id).unwrap();
    assert_eq!(
        client_scan.version,
        Version::Ko1534,
        "{}",
        client_scan.version_detail
    );
    let program = client_scan.file("knightonline.exe").unwrap();
    assert!(program.sha256.is_none(), "CONV-011: the program is never opened");
    assert!(matches!(program.status, Status::Unused { .. }));
    let item_base = client_scan.file("data/item_org_us.tbl").unwrap();
    assert_eq!(
        (item_base.kind, &item_base.status),
        (EntryKind::ItemTableRowGroup, &Status::Understood)
    );

    // The converter's reference walk ran over the client: the sound nothing refers to is not referenced, and the
    // tables the converter reads are not.
    let orphan = client_scan.file("snd/orphan.wav").unwrap();
    assert_eq!(orphan.format, "audio");
    assert!(orphan.status.is_not_referenced(), "{}", orphan.status);
    assert_eq!(
        orphan.status.to_string(),
        format!("understood but unused: {NOT_REFERENCED}")
    );
    assert!(
        client_scan.reference_walk.contains("not referenced"),
        "{}",
        client_scan.reference_walk
    );
    for read in ["data/mob_us.tbl", "data/npc_looks.tbl", "data/item_org_us.tbl"] {
        assert_eq!(
            client_scan.file(read).unwrap().status,
            Status::Understood,
            "{read}"
        );
    }
    assert_eq!(
        client_scan.file("data/mob_us.tbl").unwrap().kind,
        EntryKind::ClientTable
    );

    // The unknown file, and the server source, which opens with its unknown file listed (SVD-105(2), Q-2163).
    let unknown_file = client_scan.file("extras/unknown.dat").unwrap();
    assert_eq!(
        (unknown_file.kind, &unknown_file.status),
        (EntryKind::Unknown, &Status::Unknown)
    );
    let server_scan = studio.scan_of(&server_id).unwrap();
    assert_eq!(server_scan.version, Version::Ko1534);
    assert_eq!(
        server_scan.file("copies/mob_us.tbl").unwrap().status,
        Status::Unknown
    );

    // The duplicate is one index entry, found in both sources.
    let index = studio.index();
    let copies: Vec<&Entry> = index
        .entries()
        .iter()
        .filter(|entry| {
            entry
                .locations
                .iter()
                .any(|location| location.path.ends_with("mob_us.tbl"))
        })
        .collect();
    assert_eq!(copies.len(), 1);
    let sources: Vec<(&str, &str, Version)> = copies[0]
        .locations
        .iter()
        .map(|location| (location.source.as_str(), location.path.as_str(), location.era))
        .collect();
    assert_eq!(
        sources,
        [
            (client_id.as_str(), "data/mob_us.tbl", Version::Ko1534),
            (server_id.as_str(), "copies/mob_us.tbl", Version::Ko1534),
        ]
    );
    // Every distinct file is one entry; files never opened (the program) are one entry each.
    let files = studio.scans().iter().flat_map(|scan| &scan.files);
    let distinct: std::collections::BTreeSet<_> =
        files.clone().filter_map(|file| file.sha256.as_ref()).collect();
    let unopened = files.filter(|file| file.sha256.is_none()).count();
    assert_eq!(index.entries().len(), distinct.len() + unopened);
    let unknowns: Vec<&str> = index
        .filter(&Filter {
            status: Some(StatusKind::Unknown),
            source: Some(client_id.clone()),
            ..Filter::default()
        })
        .iter()
        .map(|entry| entry.name.as_str())
        .collect();
    assert_eq!(unknowns, ["extras/unknown.dat"]);
    let unused: Vec<&str> = index
        .filter(&Filter {
            status: Some(StatusKind::Unused),
            text: Some("orphan".into()),
            ..Filter::default()
        })
        .iter()
        .map(|entry| entry.name.as_str())
        .collect();
    assert_eq!(unused, ["snd/orphan.wav"]);
    let found = index.search("ITEM_ORG");
    assert_eq!(found.len(), 1);
    assert_eq!(found[0].name, "data/item_org_us.tbl");
    let tables = index.filter(&Filter {
        kind: Some(EntryKind::ServerTable),
        ..Filter::default()
    });
    assert!(tables.iter().any(|entry| entry.name == "ITEM"));

    // A rescan, with a fresh studio on the same workspace, after touching one file, reads only that file.
    let touched = client.join("data/fx.tbl");
    let file = fs::File::options().write(true).open(&touched).unwrap();
    file.set_modified(SystemTime::now() + Duration::from_secs(5))
        .unwrap();
    drop(file);
    let mut again = self::studio(temp.path());
    again
        .add_source_with_id(&client_id, SourceKind::Client, &client)
        .unwrap();
    again
        .add_source_with_id(&server_id, SourceKind::Server, &server)
        .unwrap();
    scan_all(&mut again);
    assert_eq!(again.scan_of(&client_id).unwrap().files_read, ["data/fx.tbl"]);
    let server_again = again.scan_of(&server_id).unwrap();
    assert!(server_again.files_read.is_empty());
    assert!(!server_again.export_checked);
    assert_eq!(server_again.version_detail, server_scan.version_detail);
    for (before, after) in studio.scans().iter().zip(again.scans()) {
        for (old, new) in before.files.iter().zip(&after.files) {
            assert_eq!(
                (&old.path, &old.sha256, &old.status),
                (&new.path, &new.sha256, &new.status)
            );
        }
    }
}

/// T-CONV-08 (CONV-054, CONV-055): a source missing one need of a feature shows it partial, naming the need; a
/// second source that supplies it is named; a server item number with no client row is a mismatch.
#[test]
fn t_conv_08_feature_needs_suppliers_and_number_mismatch() {
    let temp = tempfile::tempdir().unwrap();
    let (first, second, server) = (
        temp.path().join("first"),
        temp.path().join("second"),
        temp.path().join("server"),
    );
    write_program(&first);
    write(
        &first.join("data/item_org_us.tbl"),
        sparse_tbl(&ITEM_BASE, &[&[(1, 1000)], &[(1, 2000)]]),
    );
    for n in 0..42 {
        write(
            &first.join(format!("data/item_ext_{n}_us.tbl")),
            tbl(&ITEM_EXTENSION, &[]),
        );
    }
    // 51g §2.14: the monster and NPC name tables; 51g §2.10: the NPC looks table, one looks row 100.
    write(
        &first.join("data/mob_us.tbl"),
        sparse_tbl(
            &[Column::U32, Column::String, Column::U32, Column::U32],
            &[&[(1, 7)], &[(1, 9)]],
        ),
    );
    let mut npc_names = vec![Column::U32, Column::String];
    npc_names.extend([Column::U32; 5]);
    write(
        &first.join("data/npc_us.tbl"),
        sparse_tbl(&npc_names, &[&[(1, 20)], &[(1, 22)]]),
    );
    let mut looks = vec![Column::U32];
    looks.extend([Column::String; 16]);
    looks.extend([Column::I32; 18]);
    looks.extend([Column::U8; 3]);
    write(
        &first.join("data/npc_looks.tbl"),
        sparse_tbl(&looks, &[&[(1, 100)]]),
    );
    write_program(&second);
    write(&second.join("data/item_ext_42_us.tbl"), tbl(&ITEM_EXTENSION, &[]));
    // Item 1005 has its base row 1000; item 3001 has no base row 3000, and no server item uses base row 2000.
    // Monster 7 and NPC 20 have their looks row 100; monster 8 (looks 101) and NPC 21 (looks 102) do not. The
    // client names monster 9 and NPC 22, which the server lacks.
    export(
        &server,
        &[1005, 3001],
        &[(7, 100), (8, 101)],
        &[(20, 100), (21, 102)],
    );

    let mut studio = studio(temp.path());
    let client = studio.add_source(SourceKind::Client, &first).unwrap();
    let server_id = studio.add_source(SourceKind::Server, &server).unwrap();
    scan_all(&mut studio);
    assert_eq!(
        studio.scan_of(&server_id).unwrap().version,
        Version::Ko1534,
        "{}",
        studio.scan_of(&server_id).unwrap().version_detail
    );

    let items =
        |states: Vec<FeatureState>| states.into_iter().find(|state| state.feature == "items").unwrap();
    let missing = |state: &FeatureState| -> Vec<(String, Vec<String>)> {
        state
            .missing
            .iter()
            .map(|missing| (missing.need.to_string(), missing.suppliers.clone()))
            .collect()
    };
    let ext_42 = "item_table_row_group data/item_ext_42_us.tbl".to_owned();
    let from_client = items(studio.features_for_source(&client));
    assert_eq!(from_client.state, Completeness::Partial);
    assert_eq!(
        missing(&from_client),
        [
            (ext_42.clone(), vec![]),
            ("server table ITEM".to_owned(), vec![server_id.clone()])
        ]
    );
    let from_server = items(studio.features_for_source(&server_id));
    assert_eq!(from_server.state, Completeness::Partial);

    // A second client source supplies the missing table.
    let other = studio.add_source(SourceKind::Client, &second).unwrap();
    scan_all(&mut studio);
    let from_client = items(studio.features_for_source(&client));
    assert_eq!(missing(&from_client)[0], (ext_42.clone(), vec![other.clone()]));

    // The choices: the first client and the server. Items stay partial, the second client named for the table.
    studio.choose_client(&client).unwrap();
    studio.choose(Layer::Server, &server_id).unwrap();
    let chosen = items(studio.features_for_choices().unwrap());
    assert_eq!(chosen.state, Completeness::Partial);
    assert_eq!(missing(&chosen), [(ext_42, vec![other.clone()])]);
    let king = studio
        .features_for_choices()
        .unwrap()
        .into_iter()
        .find(|state| state.feature == "king")
        .unwrap();
    assert_eq!(king.state, Completeness::Absent);

    // The number check, both ways: server numbers the client lacks are errors, client rows the server lacks notes.
    let check = studio.number_check().unwrap();
    assert_eq!((check.items, check.monsters, check.npcs), (2, 2, 2));
    assert!(check.not_checked.is_empty(), "{:?}", check.not_checked);
    let mismatches: Vec<(NumberKind, Severity, i64)> = check
        .mismatches
        .iter()
        .map(|m| (m.kind, m.severity, m.number))
        .collect();
    assert_eq!(
        mismatches,
        [
            (NumberKind::Item, Severity::Error, 3001),
            (NumberKind::Item, Severity::Note, 2000),
            (NumberKind::Monster, Severity::Error, 8),
            (NumberKind::Monster, Severity::Note, 9),
            (NumberKind::Npc, Severity::Error, 21),
            (NumberKind::Npc, Severity::Note, 22),
        ]
    );
    assert_eq!(check.errors().count(), 3);
    assert_eq!(check.notes().count(), 3);
    assert!(
        check.mismatches[0].reason.contains("3000"),
        "{}",
        check.mismatches[0].reason
    );
    assert!(
        check.mismatches[4].reason.contains("102") && check.mismatches[4].reason.contains("npc_looks"),
        "{}",
        check.mismatches[4].reason
    );

    // A choice that mixes client sources is not yet supported.
    studio.choose(Layer::Zones, &other).unwrap();
    let error = studio.features_for_choices().unwrap_err().to_string();
    assert!(error.contains("not yet supported"), "{error}");
    assert!(studio.number_check().is_err());
}

/// The cache's rule: a record stands only while the file's size and modification time are both unchanged.
#[test]
fn the_cache_reads_a_file_again_when_its_size_or_time_changes() {
    let temp = tempfile::tempdir().unwrap();
    let client = temp.path().join("client");
    write_program(&client);
    let file = client.join("data/a.tbl");
    write(&file, tbl(&[Column::U32], &[]));
    let mut studio = studio(temp.path());
    let id = studio.add_source(SourceKind::Client, &client).unwrap();
    let read = |studio: &mut Studio| {
        scan_all(studio);
        studio.scan_of(&id).unwrap().files_read.clone()
    };
    assert_eq!(read(&mut studio), ["data/a.tbl"]);
    assert!(read(&mut studio).is_empty());
    let time = fs::metadata(&file).unwrap().modified().unwrap();
    // Same size, other time.
    fs::File::options()
        .write(true)
        .open(&file)
        .unwrap()
        .set_modified(time + Duration::from_secs(60))
        .unwrap();
    assert_eq!(read(&mut studio), ["data/a.tbl"]);
    // Other size, the time put back.
    write(&file, tbl(&[Column::U32, Column::U32], &[]));
    fs::File::options()
        .write(true)
        .open(&file)
        .unwrap()
        .set_modified(time)
        .unwrap();
    assert_eq!(read(&mut studio), ["data/a.tbl"]);
    assert_eq!(
        studio.scan_of(&id).unwrap().file("data/a.tbl").unwrap().layout,
        Some(vec![6, 6])
    );

    let record = studio.scan_of(&id).unwrap().file("data/a.tbl").unwrap().clone();
    assert!(HashCache::still_valid(&record, record.size, record.modified));
    assert!(!HashCache::still_valid(&record, record.size + 1, record.modified));
    assert!(!HashCache::still_valid(&record, record.size, Some((0, 0))));
    assert!(!HashCache::still_valid(&record, record.size, None));
}

/// A scan stops at its next file when cancelled, on the caller's thread or on its own.
#[test]
fn a_scan_can_be_cancelled() {
    let temp = tempfile::tempdir().unwrap();
    let client = temp.path().join("client");
    write_program(&client);
    for n in 0..4 {
        write(&client.join(format!("data/t{n}.tbl")), tbl(&[Column::U32], &[]));
    }
    let mut studio = studio(temp.path());
    studio.add_source(SourceKind::Client, &client).unwrap();
    let registry = Arc::new(crate::stock_registry().unwrap());

    let cancel = Cancel::default();
    let flag = cancel.clone();
    let mut calls = 0;
    let result = studio.scan(
        &registry,
        &mut |_| {
            calls += 1;
            flag.cancel();
        },
        &cancel,
    );
    assert!(matches!(result, Err(StudioError::Scan(ScanError::Cancelled))));
    assert_eq!(calls, 1);
    assert!(studio.scans().is_empty());

    let (started, wait) = (mpsc::channel(), mpsc::channel::<()>());
    let (started_tx, started_rx) = started;
    let (go_tx, go_rx) = wait;
    let job = studio.start_scan(Arc::clone(&registry), move |progress| {
        if progress.done == 0 {
            started_tx.send(()).unwrap();
            go_rx.recv().unwrap();
        }
    });
    started_rx.recv().unwrap();
    job.cancel();
    go_tx.send(()).unwrap();
    assert!(matches!(
        studio.finish_scan(job),
        Err(StudioError::Scan(ScanError::Cancelled))
    ));

    // Uncancelled, the job on its own thread gives the same scan as the caller's thread.
    let job = studio.start_scan(registry, |_| {});
    studio.finish_scan(job).unwrap();
    assert_eq!(studio.scans()[0].files.len(), 5);
}

/// CONV-052: a fingerprint table of another layout, or a missing one, leaves the version unknown, naming it.
#[test]
fn conv_052_a_changed_layout_is_unknown() {
    let temp = tempfile::tempdir().unwrap();
    let client = temp.path().join("client");
    fingerprinted_client(&client);
    write(
        &client.join("data/caption_us.tbl"),
        tbl(&[Column::U32, Column::String], &[]),
    );
    let mut studio = studio(temp.path());
    let id = studio.add_source(SourceKind::Client, &client).unwrap();
    scan_all(&mut studio);
    let scan = studio.scan_of(&id).unwrap();
    assert_eq!(scan.version, Version::Unknown);
    assert!(
        scan.version_detail.contains("data/caption_us.tbl"),
        "{}",
        scan.version_detail
    );
    fs::remove_file(client.join("data/caption_us.tbl")).unwrap();
    scan_all(&mut studio);
    let scan = studio.scan_of(&id).unwrap();
    assert!(
        scan.version_detail.contains("data/caption_us.tbl is missing"),
        "{}",
        scan.version_detail
    );
}

/// Nothing is written into a source: the workspace may not lie in one, nor a recipe.
#[test]
fn conv_050_nothing_is_written_into_a_source() {
    let temp = tempfile::tempdir().unwrap();
    let client = temp.path().join("client");
    write_program(&client);
    let mut inside = Studio::open(Workspace::open(&client.join("studio")).unwrap());
    assert!(matches!(
        inside.add_source(SourceKind::Client, &client),
        Err(StudioError::InsideSource(_))
    ));
    let mut studio = studio(temp.path());
    let id = studio.add_source(SourceKind::Client, &client).unwrap();
    studio.choose_client(&id).unwrap();
    let output = Output {
        dir: temp.path().join("out"),
        ..Output::default()
    };
    assert!(matches!(
        studio.save_recipe(&client.join("recipe.toml"), output.clone(), Vec::new()),
        Err(StudioError::InsideSource(_))
    ));
    let path = studio.workspace().recipes_dir().join("recipe.toml");
    let recipe = studio.save_recipe(&path, output, Vec::new()).unwrap();
    assert_eq!(Recipe::load(&path).unwrap(), recipe);
}

/// CONV-057: `build` is listed in the help.
#[test]
fn conv_057_build_is_in_the_help() {
    let (mut stdout, mut stderr) = (Vec::new(), Vec::new());
    let code = crate::cli::run(
        &crate::plugin::Registry::default(),
        ["cs-convert", "--help"],
        &mut stdout,
        &mut stderr,
    );
    assert_eq!(code, 0);
    let help = String::from_utf8(stdout).unwrap();
    assert!(help.contains("build"), "{help}");
}

/// Optional: the stock client in `CS_KO_CLIENT_DIR` is detected as ko1534. Prints only the verdict and counts.
#[test]
fn ko1534_stock_client_is_detected() {
    let Some(dir) = std::env::var_os("CS_KO_CLIENT_DIR") else {
        eprintln!("SKIPPED: CS_KO_CLIENT_DIR is not set");
        return;
    };
    let temp = tempfile::tempdir().unwrap();
    let mut studio = studio(temp.path());
    let id = studio.add_source(SourceKind::Client, Path::new(&dir)).unwrap();
    scan_all(&mut studio);
    let scan = studio.scan_of(&id).unwrap();
    let mut counts = std::collections::BTreeMap::new();
    for file in &scan.files {
        *counts.entry(format!("{:?}", file.status.kind())).or_insert(0) += 1;
    }
    eprintln!(
        "verdict: {}; files: {}; by status: {counts:?}; {}",
        scan.version,
        scan.files.len(),
        scan.reference_walk
    );
    assert_eq!(scan.version, Version::Ko1534, "{}", scan.version_detail);
    assert!(
        !scan.reference_walk.starts_with("the reference walk failed"),
        "{}",
        scan.reference_walk
    );
}

/// Optional (T-CONV-12): the 1.298 server backup's folder in `CS_KO_SERVER_1298_DIR` is detected as ko1298 by its
/// schema shape. Prints only the verdict.
#[test]
fn ko1298_stock_server_is_detected() {
    let Some(dir) = std::env::var_os("CS_KO_SERVER_1298_DIR") else {
        eprintln!("SKIPPED: CS_KO_SERVER_1298_DIR is not set");
        return;
    };
    let temp = tempfile::tempdir().unwrap();
    let mut studio = studio(temp.path());
    let id = studio.add_source(SourceKind::Server, Path::new(&dir)).unwrap();
    scan_all(&mut studio);
    let scan = studio.scan_of(&id).unwrap();
    eprintln!("verdict: {}", scan.version);
    assert_eq!(scan.version, Version::Ko1298, "{}", scan.version_detail);
}

/// Optional (T-CONV-12): the 1.298 client in `CS_KO_CLIENT_1298_DIR` is detected as ko1298. Prints only the verdict
/// and counts.
#[test]
fn ko1298_stock_client_is_detected() {
    let Some(dir) = std::env::var_os("CS_KO_CLIENT_1298_DIR") else {
        eprintln!("SKIPPED: CS_KO_CLIENT_1298_DIR is not set");
        return;
    };
    let temp = tempfile::tempdir().unwrap();
    let mut studio = studio(temp.path());
    let id = studio.add_source(SourceKind::Client, Path::new(&dir)).unwrap();
    scan_all(&mut studio);
    let scan = studio.scan_of(&id).unwrap();
    let mut counts = std::collections::BTreeMap::new();
    for file in &scan.files {
        *counts.entry(format!("{:?}", file.status.kind())).or_insert(0) += 1;
    }
    eprintln!(
        "verdict: {}; files: {}; by status: {counts:?}",
        scan.version,
        scan.files.len()
    );
    assert_eq!(scan.version, Version::Ko1298, "{}", scan.version_detail);
    for table in crate::version::ClientVersion::Ko1298.tables() {
        if let Some(record) = scan.file(table.file) {
            assert!(
                !matches!(record.status, Status::Damaged { .. }),
                "{}: {:?}",
                table.file,
                record.status
            );
        }
    }
}

/// CONV-065, CONV-016: a later client, synthetic: packs of both forms, a layout of node version 3, a version 7
/// texture, a table in the later container and one whose container is not decoded (51g §1.5). The scan indexes
/// the packs' entries, reports the formats it found, records the version 7 texture and the later-container table as
/// found and not decoded, fails the unreadable table on its own, and settles the version as unknown.
#[test]
fn conv_065_a_later_clients_formats_are_found() {
    use crate::test_support::{PackForm, later_container_table, pack, version_3_layout, version_7_texture};

    let temp = tempfile::tempdir().unwrap();
    let client = temp.path().join("client");
    fingerprinted_client(&client);
    write(&client.join("data/zones.tbl"), later_container_table());
    write(&client.join("data/other.tbl"), [0xff; 13]);
    pack(
        &client,
        "UI",
        PackForm::A,
        &[
            ("co_later.uif", &version_3_layout()),
            ("Art\\Locked.dxt", &version_7_texture()),
        ],
    );
    pack(&client, "Snd", PackForm::B, &[("a.wav", PCM8)]);
    let mut studio = studio(temp.path());
    let id = studio.add_source(SourceKind::Client, &client).unwrap();
    scan_all(&mut studio);
    let scan = studio.scan_of(&id).unwrap();

    assert_eq!(scan.version, Version::Unknown);
    assert!(
        scan.version_detail.contains("data/zones.tbl"),
        "{}",
        scan.version_detail
    );
    let found = scan.formats_found();
    let tables = detect::fingerprints()[0].tables.len();
    assert_eq!(
        found,
        [
            ("layout node version 3", 1),
            ("pack index form A", 1),
            ("pack index form B", 1),
            ("table container 51g §1.2", tables - 1),
            ("table container 51g §1.5", 1),
            ("table container not decoded", 1),
            ("texture version 7", 1),
        ]
        .map(|(label, count)| (label.to_owned(), count))
        .into()
    );
    let status = |path: &str| scan.file(path).unwrap_or_else(|| panic!("{path}")).status.clone();
    assert!(
        matches!(
            status("ui/co_later.uif"),
            Status::Understood | Status::Unused { .. }
        ),
        "{:?}",
        status("ui/co_later.uif")
    );
    assert_eq!(
        status("ui/art/locked.dxt"),
        Status::Unused {
            why: ko_formats::textures::dxt::ENCRYPTED.into()
        }
    );
    assert!(
        matches!(status("data/zones.tbl"), Status::Damaged { why } if why.contains(ko_formats::tbl::LATER_CONTAINER))
    );
    assert!(
        matches!(status("data/other.tbl"), Status::Damaged { why } if why.contains(ko_formats::tbl::CONTAINER_NOT_DECODED)),
        "{:?}",
        status("data/other.tbl")
    );
    for pack in ["ui/ui.hdr", "snd/snd.hdr", "ui/ui.src", "snd/snd.src"] {
        let record = scan.file(pack).unwrap();
        assert_eq!(
            (record.format.as_str(), &record.status),
            ("pack", &Status::Understood),
            "{pack}"
        );
        assert!(record.sha256.is_some());
    }
    let sound = scan.file("snd/a.wav").unwrap();
    assert_eq!(sound.format, "audio");
    assert!(sound.sha256.is_some());
}

/// The studio's counts take the singular for one ("1 file converted", not "1 files").
#[test]
fn a_count_of_one_is_singular() {
    assert_eq!(counted(0, "file", "files"), "0 files");
    assert_eq!(counted(1, "file", "files"), "1 file");
    assert_eq!(counted(2, "index entry", "index entries"), "2 index entries");
    assert_eq!(counted(1, "index entry", "index entries"), "1 index entry");
}

/// CONV-054 (Q-2163): zones need the server source's maps. A `ZONE_INFO` zone whose map the source lacks leaves the
/// zones feature short of that need, and the scan names the zone; with the map in place the need is met.
#[test]
fn conv_054_q_2163_zones_need_the_server_maps() {
    let temp = tempfile::tempdir().unwrap();
    let server = temp.path().join("server");
    export(&server, &[], &[], &[]);
    write(
        &server.join("ZONE_INFO.csv"),
        "ZoneNo,strZoneName,InitX,InitZ\n21,zone21.smd,1,1\n",
    );
    let mut studio = studio(temp.path());
    let server_id = studio.add_source(SourceKind::Server, &server).unwrap();
    scan_all(&mut studio);
    let maps_need = "the server's map for every ZONE_INFO zone";
    let zones_missing = |studio: &Studio| -> Vec<String> {
        studio
            .features_for_source(&server_id)
            .into_iter()
            .find(|state| state.feature == "zones")
            .unwrap()
            .missing
            .iter()
            .map(|missing| missing.need.to_string())
            .collect()
    };
    let scan = studio.scan_of(&server_id).unwrap();
    assert_eq!(scan.zones_without_map, Some(vec![21]), "{}", scan.version_detail);
    assert!(
        zones_missing(&studio).iter().any(|need| need == maps_need),
        "{:?}",
        zones_missing(&studio)
    );

    write(&server.join("maps/Zone21.SMD"), [0xff]);
    scan_all(&mut studio);
    assert_eq!(
        studio.scan_of(&server_id).unwrap().zones_without_map,
        Some(vec![])
    );
    assert!(
        !zones_missing(&studio).iter().any(|need| need == maps_need),
        "{:?}",
        zones_missing(&studio)
    );
}

/// CONV-055, CONV-057 (Q-2219): a chosen server source short of maps that another server source of its version has
/// is offered "maps from" it, on by default. The recipe keeps that source as a `[[source]]` and names it by
/// `server-maps`, so `build` gets the maps with no hand edit; loading the recipe keeps both sources and the choice;
/// turned off, the recipe has neither.
#[test]
fn conv_055_q_2219_maps_from_another_server_source() {
    let temp = tempfile::tempdir().unwrap();
    let client = temp.path().join("client");
    write_program(&client);
    let (bare, mapped) = (temp.path().join("bare"), temp.path().join("mapped"));
    for server in [&bare, &mapped] {
        export(server, &[], &[], &[]);
        write(
            &server.join("ZONE_INFO.csv"),
            "ZoneNo,strZoneName,InitX,InitZ\n21,zone21.smd,1,1\n",
        );
    }
    write(&mapped.join("maps/Zone21.SMD"), [0xff]);
    let mut studio = studio(temp.path());
    let client_id = studio.add_source(SourceKind::Client, &client).unwrap();
    let bare_id = studio.add_source(SourceKind::Server, &bare).unwrap();
    let mapped_id = studio.add_source(SourceKind::Server, &mapped).unwrap();
    scan_all(&mut studio);
    studio.choose_client(&client_id).unwrap();
    // With the mapped source chosen, nothing is missing and nothing is offered.
    studio.choose(Layer::Server, &mapped_id).unwrap();
    assert!(studio.maps_from_offers().is_empty());
    studio.choose(Layer::Server, &bare_id).unwrap();
    assert_eq!(studio.maps_from_offers(), std::slice::from_ref(&mapped_id));
    assert_eq!(studio.maps_from().as_deref(), Some(mapped_id.as_str()));

    let output = Output {
        dir: temp.path().join("out"),
        ..Output::default()
    };
    let path = studio.workspace().recipes_dir().join("maps.toml");
    let recipe = studio.save_recipe(&path, output.clone(), Vec::new()).unwrap();
    let ids: Vec<&str> = recipe.sources.iter().map(|source| source.id.as_str()).collect();
    assert!(
        ids.contains(&mapped_id.as_str()) && ids.contains(&bare_id.as_str()),
        "{ids:?}"
    );
    let mapped_path = studio
        .sources()
        .iter()
        .find(|source| source.id == mapped_id)
        .unwrap()
        .path
        .to_string_lossy()
        .into_owned();
    assert_eq!(
        recipe.options.get("server-maps"),
        Some(&OptionValue::Text(mapped_path.clone()))
    );
    let args: Vec<String> = recipe
        .convert_args()
        .unwrap()
        .into_iter()
        .map(|arg| arg.to_string_lossy().into_owned())
        .collect();
    assert!(args.contains(&format!("--server-maps={mapped_path}")), "{args:?}");

    // Loading keeps every source and the choice; saving again gives the same recipe.
    let loaded_recipe = Recipe::load(&path).unwrap();
    let mut loaded = Studio::open(Workspace::open(&temp.path().join("studio-2")).unwrap());
    loaded.load_recipe(&loaded_recipe).unwrap();
    assert_eq!(loaded.sources().len(), 3);
    scan_all(&mut loaded);
    assert_eq!(loaded.maps_from_choice(), &MapsFrom::Source(mapped_id.clone()));
    let again = loaded
        .recipe(
            output.clone(),
            loaded_recipe.options.clone().into_iter().collect(),
        )
        .unwrap();
    assert_eq!(again, recipe);

    // The Recipe tab's note follows the choice: the options the recipe carries.
    let names = |studio: &Studio| -> Vec<String> {
        studio
            .recipe_options(loaded_recipe.options.clone().into_iter().collect())
            .into_iter()
            .map(|(name, _)| name)
            .collect()
    };
    assert_eq!(names(&loaded), ["server-maps"]);

    // Off: no `server-maps` and no maps source, even with the loaded options passed back.
    loaded.set_maps_from(MapsFrom::Off);
    assert!(names(&loaded).is_empty(), "{:?}", names(&loaded));
    let off = loaded
        .recipe(output, loaded_recipe.options.into_iter().collect())
        .unwrap();
    assert!(!off.options.contains_key("server-maps"), "{:?}", off.options);
    assert!(!off.sources.iter().any(|source| source.id == mapped_id));
}
