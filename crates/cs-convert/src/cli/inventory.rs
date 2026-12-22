//! CONV-081: `import`'s `inventory.json`. Every source is scanned as the studio scans it (CONV-052); each file and
//! each backup table gets one status, from the scan and, for the converted client and server, from the conversion's
//! report. Names, sizes, hashes, types and counts only: no row of any table. Ordered by source then path, with no
//! wall-clock time, so the same input gives the same bytes.

use std::{
    collections::{BTreeMap, BTreeSet},
    path::{Path, PathBuf},
};

use serde::Serialize;
use serde_json::Value;

use crate::{
    plugin::Registry,
    studio::{Cancel, FileRecord, HashCache, Source, SourceKind, SourceScan, Status},
};

/// The inventory's format.
const FORMAT: u32 = 1;

/// Why an understood file of a source the conversion does not take is unused.
const NOT_TAKEN: &str = "inventoried only: the conversion takes the first source of each role (CONV-080)";

#[derive(Debug, Serialize)]
pub(crate) struct Inventory {
    format: u32,
    converter: &'static str,
    pub(crate) sources: Vec<SourceEntry>,
    pub(crate) files: Vec<FileEntry>,
    pub(crate) tables: Vec<TableEntry>,
}

#[derive(Debug, Serialize)]
pub(crate) struct SourceEntry {
    pub(crate) id: String,
    role: &'static str,
    #[serde(skip_serializing_if = "Option::is_none")]
    form: Option<&'static str>,
    path: String,
    version: &'static str,
    #[serde(skip_serializing_if = "Option::is_none")]
    client_says: Option<String>,
    fingerprint: String,
}

#[derive(Debug, Serialize)]
pub(crate) struct FileEntry {
    pub(crate) source: String,
    pub(crate) path: String,
    pub(crate) size: u64,
    #[serde(skip_serializing_if = "Option::is_none")]
    sha256: Option<String>,
    format: String,
    #[serde(skip_serializing_if = "Option::is_none")]
    variant: Option<String>,
    pub(crate) status: &'static str,
    #[serde(skip_serializing_if = "Option::is_none")]
    why: Option<String>,
}

#[derive(Debug, Serialize)]
pub(crate) struct TableEntry {
    source: String,
    file: String,
    name: String,
    pub(crate) status: &'static str,
    rows: i64,
    columns: Vec<Column>,
}

#[derive(Debug, Serialize)]
struct Column {
    name: String,
    #[serde(rename = "type")]
    sql_type: String,
}

/// What the conversion's report says of its files, by path.
#[derive(Default)]
struct Outcome {
    /// Refused by its reader in a later client (CONV-065) or unlisted in the server source (SVD-105).
    unknown: BTreeMap<String, String>,
    /// Refused by its reader.
    damaged: BTreeMap<String, String>,
    /// Read, but its conversion stopped.
    failed: BTreeMap<String, String>,
}

impl Outcome {
    fn read(report: Option<&Value>, role: SourceKind) -> Self {
        let mut outcome = Self::default();
        let Some(report) = report else {
            return outcome;
        };
        let entries = |list: &Value| -> Vec<(String, String)> {
            list.as_array()
                .into_iter()
                .flatten()
                .filter_map(|entry| {
                    let file = entry
                        .get("file")
                        .and_then(Value::as_str)
                        .or_else(|| entry.as_str())?;
                    let reason = entry.get("reason").and_then(Value::as_str).unwrap_or_default();
                    Some((file.to_lowercase(), reason.to_owned()))
                })
                .collect()
        };
        match role {
            SourceKind::Client => {
                outcome.unknown.extend(entries(&report["unknown_files"]));
                for error in report["errors"].as_array().into_iter().flatten() {
                    let (Some(file), Some(reason)) = (
                        error.get("file").and_then(Value::as_str),
                        error.get("reason").and_then(Value::as_str),
                    ) else {
                        continue;
                    };
                    let list = if error.get("stage").and_then(Value::as_str) == Some("read") {
                        &mut outcome.damaged
                    } else {
                        &mut outcome.failed
                    };
                    list.insert(file.to_lowercase(), reason.to_owned());
                }
            }
            SourceKind::Server => {
                for (file, _) in entries(&report["server"]["unknown_files"]) {
                    outcome
                        .unknown
                        .insert(file, "not a file of the export (SVD-105)".into());
                }
            }
        }
        outcome
    }
}

/// Scans `clients` and `servers` (ids `client-N` and `server-N`, in order) and builds the inventory. `report` is the
/// conversion's report of the first client and the first server, when it wrote one.
pub(crate) fn build(
    registry: &Registry,
    clients: &[PathBuf],
    servers: &[PathBuf],
    report: Option<&Value>,
) -> Result<Inventory, String> {
    let sources: Vec<(Source, &PathBuf)> = [
        (SourceKind::Client, "client", clients),
        (SourceKind::Server, "server", servers),
    ]
    .into_iter()
    .flat_map(|(kind, role, paths)| {
        paths.iter().enumerate().map(move |(number, path)| {
            (
                Source {
                    id: format!("{role}-{}", number + 1),
                    kind,
                    path: std::fs::canonicalize(path).unwrap_or_else(|_| path.clone()),
                },
                path,
            )
        })
    })
    .collect();
    let scans = crate::studio::scan(
        &sources
            .iter()
            .map(|(source, _)| source.clone())
            .collect::<Vec<_>>(),
        &mut HashCache::default(),
        registry,
        &mut |_| {},
        &Cancel::default(),
    )
    .map_err(|error| error.to_string())?;
    let mut inventory = Inventory {
        format: FORMAT,
        converter: env!("CARGO_PKG_VERSION"),
        sources: Vec::new(),
        files: Vec::new(),
        tables: Vec::new(),
    };
    for ((source, given), scan) in sources.iter().zip(&scans) {
        let converted = source.id.ends_with("-1");
        inventory.sources.push(source_entry(source, given, scan));
        let outcome = if converted {
            Outcome::read(report, source.kind)
        } else {
            Outcome::default()
        };
        let mut files: Vec<&FileRecord> = scan.files.iter().collect();
        files.sort_by(|a, b| a.path.cmp(&b.path));
        for file in files {
            let (status, why) = file_status(file, converted, &outcome);
            inventory.files.push(FileEntry {
                source: source.id.clone(),
                path: file.path.clone(),
                size: file.size,
                sha256: file.sha256.clone(),
                format: file.format.clone(),
                variant: file.variant.clone(),
                status,
                why,
            });
            if source.kind == SourceKind::Server && file.format == "backup" {
                let folder = ko_formats::server_export::source_folder(&source.path);
                let path = if source.path.is_file() {
                    source.path.clone()
                } else {
                    folder.join(&file.path)
                };
                inventory.tables.extend(backup_tables(
                    &source.id,
                    &file.path,
                    &path,
                    converted && status == "converted",
                ));
            }
        }
    }
    Ok(inventory)
}

fn source_entry(source: &Source, given: &Path, scan: &SourceScan) -> SourceEntry {
    let form = (source.kind == SourceKind::Server).then(|| {
        if source.path.is_file() || scan.files.iter().any(|file| file.format == "backup") {
            "backup"
        } else {
            "csv"
        }
    });
    SourceEntry {
        id: source.id.clone(),
        role: match source.kind {
            SourceKind::Client => "client",
            SourceKind::Server => "server",
        },
        form,
        path: given.to_string_lossy().into_owned(),
        version: scan.version.as_str(),
        client_says: scan.client_says.clone(),
        fingerprint: scan.version_detail.clone(),
    }
}

/// CONV-081: a file's one status.
fn file_status(file: &FileRecord, converted: bool, outcome: &Outcome) -> (&'static str, Option<String>) {
    let reported = |list: &BTreeMap<String, String>| list.get(&file.path).cloned();
    if let Some(why) = reported(&outcome.unknown) {
        return ("unknown", Some(why));
    }
    if let Some(why) = reported(&outcome.damaged) {
        return ("damaged", Some(why));
    }
    if let Some(why) = reported(&outcome.failed) {
        return ("failed", Some(why));
    }
    match &file.status {
        Status::Understood if converted => ("converted", None),
        Status::Understood => ("unused", Some(NOT_TAKEN.into())),
        Status::Unused { why } => ("unused", Some(why.clone())),
        Status::Unknown => ("unknown", None),
        Status::Damaged { why } => ("damaged", Some(why.clone())),
    }
}

/// A backup's tables from its catalog alone (SVD-142, SVD-144): names, typed columns and catalog row counts; no
/// record is decoded. A table the conversion reads is `converted` in the converted backup, else `unused`.
fn backup_tables(source: &str, file: &str, path: &Path, converted: bool) -> Vec<TableEntry> {
    use ko_formats::server_export::{TableStatus, table_status, type_text};
    let Ok(backup) = mssql_bak::Backup::open(path) else {
        return Vec::new();
    };
    let Ok(database) = backup.database() else {
        return Vec::new();
    };
    let mut tables: Vec<TableEntry> = database
        .tables()
        .iter()
        .map(|table| TableEntry {
            source: source.to_owned(),
            file: file.to_owned(),
            name: table.name.clone(),
            status: match table_status(
                &table.name,
                table.columns.iter().map(|column| column.name.as_str()),
            ) {
                TableStatus::Read if converted => "converted",
                TableStatus::Read => "unused",
                TableStatus::Personal => "personal",
                TableStatus::Unknown => "unknown",
            },
            rows: table.catalog_row_count,
            columns: table
                .columns
                .iter()
                .map(|column| Column {
                    name: column.name.clone(),
                    sql_type: type_text(column),
                })
                .collect(),
        })
        .collect();
    tables.sort_by(|a, b| a.name.cmp(&b.name));
    tables
}

impl Inventory {
    /// The statuses that make a run's exit code 1 (CONV-080): unknown, damaged or failed parts.
    pub(crate) fn not_known(&self) -> BTreeSet<&'static str> {
        self.files
            .iter()
            .map(|file| file.status)
            .chain(self.tables.iter().map(|table| table.status))
            .filter(|status| matches!(*status, "unknown" | "damaged" | "failed"))
            .collect()
    }

    /// The inventory as `inventory.json` holds it.
    pub(crate) fn to_json(&self) -> Vec<u8> {
        let mut bytes = serde_json::to_vec_pretty(self).expect("the inventory serialises");
        bytes.push(b'\n');
        bytes
    }
}
