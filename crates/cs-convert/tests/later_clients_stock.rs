//! T-CONV-13 (CONV-016, CONV-065): with `CS_KO_CLIENTS_DIR` naming a folder of client folders (`<version>/client`),
//! the studio scans each one and lists the formats it found and, by format, the files that fail to parse. Every pack
//! index parses, and in a client whose UI is packed every layout parses. Version 7 textures whose key the client's programs do not yield, and tables in the later
//! container that do not decode, are counted.
//! and reader reasons cut before any quoted text, never the files' contents.

use std::{
    collections::BTreeMap,
    path::{Path, PathBuf},
};

use cs_convert::{
    asset::Target,
    index::ClientIndex,
    ko_formats::{
        tbl::{CONTAINER_NOT_DECODED, LATER_CONTAINER, Table},
        textures::dxt::ENCRYPTED,
    },
    studio::{
        Cancel, HashCache, Source, SourceKind, SourceScan, Status, Workspace,
        preview::{self, PreviewRequest, PreviewScope, PreviewSubject},
        scan,
    },
};

/// The client folders under `root`, by version folder name.
fn clients(root: &Path) -> Vec<(String, PathBuf)> {
    let mut clients: Vec<(String, PathBuf)> = std::fs::read_dir(root)
        .unwrap()
        .filter_map(|entry| {
            let entry = entry.ok()?;
            let client = entry.path().join("client");
            client
                .is_dir()
                .then(|| (entry.file_name().to_string_lossy().into_owned(), client))
        })
        .collect();
    clients.sort();
    clients
}

/// A reader's reason without anything quoted or numbered in it, so that it never carries a file's own text and
/// reasons of one kind count together.
fn reason_class(why: &str) -> String {
    let unquoted = why.split(['"', '\'']).next().unwrap_or_default();
    let mut class = String::new();
    for character in unquoted.chars() {
        if character.is_ascii_digit() {
            if !class.ends_with('#') {
                class.push('#');
            }
        } else {
            class.push(character);
        }
    }
    class.chars().take(100).collect()
}

/// The extension of a record's path, for files of no known format.
fn extension(path: &str) -> &str {
    let name = path.rsplit('/').next().unwrap_or(path);
    name.rsplit_once('.').map_or("(none)", |(_, extension)| extension)
}

struct Summary {
    formats: BTreeMap<String, usize>,
    /// Damaged files: format → reason class → count.
    failures: BTreeMap<String, BTreeMap<String, usize>>,
    /// Files of no known format, by extension.
    unknown: BTreeMap<String, usize>,
    encrypted_textures: usize,
    later_tables: usize,
    /// Tables in neither the later container nor a 1.2 container that parses (51g §1.5's later stream alone).
    tables_not_decoded: usize,
}

fn summarise(scan: &SourceScan) -> Summary {
    let mut summary = Summary {
        formats: scan.formats_found(),
        failures: BTreeMap::new(),
        unknown: BTreeMap::new(),
        encrypted_textures: 0,
        later_tables: 0,
        tables_not_decoded: 0,
    };
    for file in &scan.files {
        match &file.status {
            Status::Damaged { why } if why.contains(CONTAINER_NOT_DECODED) => summary.tables_not_decoded += 1,
            Status::Damaged { why } if why.contains(LATER_CONTAINER) => summary.later_tables += 1,
            Status::Damaged { why } => {
                *summary
                    .failures
                    .entry(file.format.clone())
                    .or_default()
                    .entry(reason_class(why))
                    .or_default() += 1;
            }
            Status::Unused { why } if why.contains(ENCRYPTED) => summary.encrypted_textures += 1,
            Status::Unknown => {
                *summary
                    .unknown
                    .entry(extension(&file.path).to_owned())
                    .or_default() += 1
            }
            _ => {}
        }
    }
    summary
}

#[test]
fn t_conv_13_later_clients_scan_and_report_their_formats() {
    let Some(root) = std::env::var_os("CS_KO_CLIENTS_DIR") else {
        eprintln!("SKIPPED: CS_KO_CLIENTS_DIR is not set");
        return;
    };
    let registry = cs_convert::stock_registry().unwrap();
    let mut problems = Vec::new();
    for (version, client) in clients(Path::new(&root)) {
        let source = Source {
            id: "client".into(),
            kind: SourceKind::Client,
            path: client,
        };
        let started = std::time::Instant::now();
        let scans = scan(
            std::slice::from_ref(&source),
            &mut HashCache::default(),
            &registry,
            &mut |_| {},
            &Cancel::default(),
        );
        let scan = match scans {
            Ok(mut scans) => scans.remove(0),
            Err(error) => {
                problems.push(format!("{version}: the scan failed: {error}"));
                continue;
            }
        };
        let summary = summarise(&scan);
        let packed = scan.files.iter().filter(|file| file.format == "pack").count();
        eprintln!(
            "== {version}: version {}; {} files ({packed} pack files); scanned in {:.0} s",
            scan.version,
            scan.files.len(),
            started.elapsed().as_secs_f64()
        );
        eprintln!("   formats found: {:?}", summary.formats);
        eprintln!(
            "   not decoded: {} version 7 textures (no key in the client's programs), {} tables in the later container \
             that do not decode; {} tables whose container is not decoded",
            summary.encrypted_textures, summary.later_tables, summary.tables_not_decoded
        );
        for (format, reasons) in &summary.failures {
            let total: usize = reasons.values().sum();
            eprintln!("   fails to parse: {format}: {total} {reasons:?}");
        }
        eprintln!("   unknown format, by extension: {:?}", summary.unknown);
        eprintln!("   reference walk: {}", reason_class(&scan.reference_walk));

        // CONV-016: every pack index parses.
        for file in scan
            .files
            .iter()
            .filter(|file| file.format == "pack" && file.path.ends_with(".hdr"))
        {
            if file.variant.is_none() || matches!(file.status, Status::Damaged { .. }) {
                problems.push(format!(
                    "{version}: {}: {}",
                    file.path,
                    reason_class(&file.status.to_string())
                ));
            }
        }
        // 51f §1.2 (Q-1846): in a client whose UI is packed, every layout parses.
        if scan.file("ui/ui.hdr").is_some() {
            let layouts: Vec<_> = scan
                .files
                .iter()
                .filter(|file| file.format == "uif" && file.path.starts_with("ui/"))
                .collect();
            let failed = layouts
                .iter()
                .filter(|file| matches!(file.status, Status::Damaged { .. }))
                .count();
            eprintln!("   UI layouts: {} in the UI folder, {failed} fail", layouts.len());
            if failed > 0 {
                problems.push(format!(
                    "{version}: {failed} of {} UI layouts fail",
                    layouts.len()
                ));
            }
        }
    }
    assert!(problems.is_empty(), "{problems:#?}");
}

/// The 1534 UI table's column of the login window (51g §2.4, one-based), the layout previewed when the client's table
/// names one there.
const LOGIN_COLUMN: usize = 119;

/// The layout a client's preview shows: the one its UI table names in the login window's column, else the first
/// layout it names, else the first layout file of the client. File names only, never their contents.
fn preview_layout(index: &ClientIndex) -> Option<String> {
    let named: Vec<Vec<String>> = index
        .open("data/uis_us.tbl")
        .ok()
        .and_then(|file| Table::read(file).ok())
        .map(|table| {
            table
                .rows
                .values()
                .map(|row| {
                    row.iter()
                        .map(|cell| {
                            cell.string_bytes()
                                .map(|bytes| String::from_utf8_lossy(bytes).into_owned())
                                .unwrap_or_default()
                        })
                        .collect()
                })
                .collect()
        })
        .unwrap_or_default();
    let layout = |path: &str| {
        index
            .lookup(path)
            .map(|file| file.key().to_owned())
            .filter(|key| key.ends_with(".uif"))
    };
    named
        .iter()
        .find_map(|row| layout(row.get(LOGIN_COLUMN - 1)?))
        .or_else(|| named.iter().flatten().find_map(|path| layout(path)))
        .or_else(|| {
            index
                .files()
                .map(|file| file.key())
                .find(|key| key.starts_with("ui") && key.ends_with(".uif"))
                .map(str::to_owned)
        })
}

/// Q-1853 (CONV-056, CONV-060): with `CS_KO_CLIENTS_DIR` naming a folder of client folders, a layout preview opens in
/// every client, headless as the studio's preview worker runs it: the preview conversion, the registry fallback when
/// it wrote no window registry, and the package opened as the viewer opens it, with its profile. Prints per client the
/// language tail found and the preview's result, by file names, counts and the report's reasons only.
#[test]
fn q_1853_a_layout_preview_opens_in_every_client() {
    let Some(root) = std::env::var_os("CS_KO_CLIENTS_DIR") else {
        eprintln!("SKIPPED: CS_KO_CLIENTS_DIR is not set");
        return;
    };
    let registry = cs_convert::stock_registry().unwrap();
    let temp = tempfile::tempdir().unwrap();
    let workspace = Workspace::open(&temp.path().join("workspace")).unwrap();
    let mut problems = Vec::new();
    for (version, client) in clients(Path::new(&root)) {
        let started = std::time::Instant::now();
        let index = ClientIndex::build(&client).unwrap();
        let tail = match index.tail() {
            "" => "none".to_owned(),
            tail => tail.to_owned(),
        };
        let Some(layout) = preview_layout(&index) else {
            problems.push(format!("{version}: no layout to preview"));
            continue;
        };
        let request = PreviewRequest {
            title: format!("Layout {layout}"),
            client: Source {
                id: "client".into(),
                kind: SourceKind::Client,
                path: client.clone(),
            },
            only: vec!["uif", "ui_table", "strings"],
            scope: PreviewScope::Entry(layout.clone()),
            subject: PreviewSubject::Layout {
                layout: Target::Layout.asset_id(&layout).unwrap().to_string(),
            },
        };
        let converted = preview::convert(&registry, &workspace, &request);
        let opened = converted
            .package
            .as_deref()
            .filter(|_| converted.shown())
            .map(|package| preview::open_package(package, &mut Vec::new()));
        let result = match (&converted.subject, &opened, converted.alone()) {
            (Ok(_), Some(Ok(_)), None) => "opens in its registry window".to_owned(),
            // The converter's own reason: the UI table's file name and column counts, no file contents.
            (Ok(_), Some(Ok(_)), Some(why)) => format!("opens alone ({why})"),
            (Ok(_), Some(Err(error)), _) => format!("FAILS to open: {}", reason_class(error)),
            (Err(why), _, _) => format!("FAILS: {}", reason_class(why)),
            (Ok(_), None, _) => "FAILS: no package".to_owned(),
        };
        eprintln!(
            "== {version}: tail {tail} (UIs tails found {:?}); layout {layout}: {result}; exit {}, {} report errors; \
             {:.1} s",
            index.tails_found(),
            converted.code,
            converted.report.len(),
            started.elapsed().as_secs_f64()
        );
        for line in &converted.report {
            eprintln!("   report: {}", reason_class(line));
        }
        if result.contains("FAILS") {
            problems.push(format!("{version}: {result}"));
        }
        preview::clear_previews(&workspace, None).unwrap();
    }
    assert!(problems.is_empty(), "{problems:#?}");
}
