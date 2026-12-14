//! T-CONV-13 (CONV-016, CONV-065): with `CS_KO_CLIENTS_DIR` naming a folder of client folders (`<version>/client`),
//! the studio scans each one and lists the formats it found and, by format, the files that fail to parse. Every pack
//! index parses, and in a client whose UI is packed every layout parses. Version 7 textures and tables in the later
//! container are counted as found and not decoded. Skipped when the variable is unset. Prints file formats, counts
//! and reader reasons cut before any quoted text, never the files' contents.

use std::{
    collections::BTreeMap,
    path::{Path, PathBuf},
};

use cs_convert::{
    ko_formats::{
        tbl::{CONTAINER_NOT_DECODED, LATER_CONTAINER},
        textures::dxt::ENCRYPTED,
    },
    studio::{Cancel, HashCache, Source, SourceKind, SourceScan, Status, scan},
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
            Status::Damaged { why } => {
                *summary
                    .failures
                    .entry(file.format.clone())
                    .or_default()
                    .entry(reason_class(why))
                    .or_default() += 1;
            }
            Status::Unused { why } if why.contains(ENCRYPTED) => summary.encrypted_textures += 1,
            Status::Unused { why } if why.contains(LATER_CONTAINER) => summary.later_tables += 1,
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
            "   found, not decoded: {} files with version 7 textures, {} tables in the later container; {} tables \
             whose container is not decoded",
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
