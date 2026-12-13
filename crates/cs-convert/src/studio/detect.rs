//! CONV-052: settling a source's version from fingerprints. A client is a version when its file set and table
//! layouts match that version's fingerprint (`fingerprints.toml`); a server source when the export reader accepts its
//! tables (SVD-100, SVD-140), or, for a lone backup file, when its catalog holds every table and column SVD-103
//! requires. Anything else is unknown, with the first reason.

use std::{collections::BTreeMap, sync::OnceLock};

use ko_formats::server_export::{Cell, ServerExport, known_tables};
use serde::Deserialize;

use super::{
    expand,
    record::{FileRecord, Status},
    scan::SourceScan,
    source::Version,
};

const FINGERPRINTS: &str = include_str!("fingerprints.toml");

/// One known client version's fingerprint.
pub(crate) struct Fingerprint {
    pub version: Version,
    pub files: Vec<String>,
    /// Table file → column type codes.
    pub tables: BTreeMap<String, Vec<u32>>,
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct FingerprintFile {
    format: u32,
    version: Vec<VersionEntry>,
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct VersionEntry {
    id: String,
    files: Vec<String>,
    tables: Vec<TableEntry>,
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct TableEntry {
    file: String,
    columns: String,
}

pub(crate) fn parse_fingerprints(text: &str) -> Result<Vec<Fingerprint>, String> {
    let file: FingerprintFile = toml::from_str(text).map_err(|error| error.to_string())?;
    if file.format != 1 {
        return Err(format!("unsupported fingerprint format {}", file.format));
    }
    file.version
        .into_iter()
        .map(|entry| {
            let version = match entry.id.as_str() {
                "ko1534" => Version::Ko1534,
                other => return Err(format!("unknown version {other:?}")),
            };
            let mut tables = BTreeMap::new();
            for table in entry.tables {
                let layout: Vec<u32> = expand::layout(&table.columns)?
                    .into_iter()
                    .map(|column| column as u32)
                    .collect();
                for file in expand::names(&table.file)? {
                    if tables.insert(file.clone(), layout.clone()).is_some() {
                        return Err(format!("{file} listed twice"));
                    }
                }
            }
            Ok(Fingerprint {
                version,
                files: entry.files,
                tables,
            })
        })
        .collect()
}

pub(crate) fn fingerprints() -> &'static [Fingerprint] {
    static PARSED: OnceLock<Vec<Fingerprint>> = OnceLock::new();
    PARSED.get_or_init(|| parse_fingerprints(FINGERPRINTS).expect("the shipped fingerprints parse"))
}

/// Settles a client source's version from its records alone: nothing is read again.
pub(crate) fn client(scan: &mut SourceScan) {
    client_with(scan, fingerprints());
}

pub(crate) fn client_with(scan: &mut SourceScan, fingerprints: &[Fingerprint]) {
    let mut first_miss = None;
    for fingerprint in fingerprints {
        match client_miss(scan, fingerprint) {
            None => {
                scan.version = fingerprint.version;
                scan.version_detail = format!(
                    "the file set and the {} table layouts of {} match",
                    fingerprint.tables.len(),
                    fingerprint.version
                );
                return;
            }
            Some(miss) => {
                first_miss.get_or_insert(format!("not {}: {miss}", fingerprint.version));
            }
        }
    }
    scan.version = Version::Unknown;
    scan.version_detail = first_miss.unwrap_or_else(|| "no fingerprint matches".into());
}

fn client_miss(scan: &SourceScan, fingerprint: &Fingerprint) -> Option<String> {
    if let Some(file) = fingerprint.files.iter().find(|file| scan.file(file).is_none()) {
        return Some(format!("{file} is missing"));
    }
    for (file, layout) in &fingerprint.tables {
        match scan.file(file).map(|record| record.layout.as_ref()) {
            None => return Some(format!("{file} is missing")),
            Some(None) => return Some(format!("{file} is not a readable table")),
            Some(Some(found)) if found != layout => {
                return Some(format!(
                    "{file} has {} columns of other types than the fingerprint's {}",
                    found.len(),
                    layout.len()
                ));
            }
            Some(Some(_)) => {}
        }
    }
    None
}

/// The server's monster and NPC template tables (SVD-103).
pub(crate) const TEMPLATE_TABLES: [&str; 2] = ["K_MONSTER", "K_NPC"];

/// Settles a server source's version, and its tables' statuses and row keys, with the converter's export reader.
pub(crate) fn server(scan: &mut SourceScan) {
    let path = scan.source.path.clone();
    if path.is_file() {
        lone_backup(scan);
        return;
    }
    match ServerExport::open(&path, None) {
        Ok(export) => {
            let keys = |name: &str| -> Option<Vec<i64>> {
                let table = export.tables.get(name)?;
                let schema = known_tables().find(|schema| schema.name == name)?;
                let [key] = schema.key else {
                    return None;
                };
                let mut rows: Vec<i64> = table
                    .rows
                    .iter()
                    .filter_map(|row| match table.cell(row, key) {
                        Some(Cell::Integer(value)) => Some(i64::from(*value)),
                        _ => None,
                    })
                    .collect();
                rows.sort_unstable();
                rows.dedup();
                Some(rows)
            };
            // MAP-251: a template's looks number.
            let looks = |name: &str| -> Option<Vec<(i64, i64)>> {
                if !TEMPLATE_TABLES.contains(&name) {
                    return None;
                }
                let table = export.tables.get(name)?;
                let mut looks: Vec<(i64, i64)> = table
                    .rows
                    .iter()
                    .filter_map(|row| match (table.cell(row, "sSid"), table.cell(row, "sPid")) {
                        (Some(Cell::Integer(number)), Some(Cell::Integer(look))) => {
                            Some((i64::from(*number), i64::from(*look)))
                        }
                        _ => None,
                    })
                    .collect();
                looks.sort_unstable();
                looks.dedup_by_key(|(number, _)| *number);
                Some(looks)
            };
            let name_of = |table: &str| {
                export
                    .tables
                    .keys()
                    .find(|name| name.eq_ignore_ascii_case(table))
                    .copied()
            };
            for record in &mut scan.files {
                if let Some(table) = record.csv_table().map(str::to_owned) {
                    if let Some(name) = name_of(&table) {
                        record.status = Status::Understood;
                        record.rows = keys(name);
                        record.looks = looks(name);
                    } else if export
                        .accepted_not_read
                        .keys()
                        .any(|name| name.eq_ignore_ascii_case(&table))
                    {
                        record.status = Status::Unused {
                            why: "accepted, not read (SVD-104)".into(),
                        };
                    }
                }
                for table in &mut record.tables {
                    if let Some(name) = name_of(&table.name) {
                        table.rows = keys(name);
                        table.looks = looks(name);
                    }
                }
            }
            scan.version = Version::Ko1534;
            scan.version_detail = if export.backup.is_some() {
                "the backup's tables match the stock schema (SVD-140, SVD-103)".into()
            } else {
                "the export's tables match the stock schema (SVD-100, SVD-103)".into()
            };
        }
        Err(error) => {
            let named = error.file.to_string_lossy().replace('\\', "/").to_lowercase();
            for record in &mut scan.files {
                record.rows = None;
                record.looks = None;
                for table in &mut record.tables {
                    table.rows = None;
                    table.looks = None;
                }
                if record.path == named {
                    record.status = Status::Damaged {
                        why: error.reason.clone(),
                    };
                } else if record.csv_table().is_some() {
                    record.status = Status::Unused {
                        why: "not checked: the export reader refused the source".into(),
                    };
                }
            }
            scan.version = Version::Unknown;
            scan.version_detail = format!("the export reader refused it: {error}");
        }
    }
}

/// A backup given as a file: its catalog against SVD-103's required tables and columns. No record is decoded.
fn lone_backup(scan: &mut SourceScan) {
    let Some(record) = scan.files.first() else {
        return;
    };
    scan.version = Version::Unknown;
    if let Status::Damaged { why } = &record.status {
        scan.version_detail = format!("the backup cannot be read: {why}");
        return;
    }
    scan.version_detail = match backup_miss(record) {
        None => {
            scan.version = Version::Ko1534;
            "the backup's catalog holds every table and column the stock schema requires (SVD-103)".into()
        }
        Some(miss) => format!("not ko1534: {miss}"),
    };
}

fn backup_miss(record: &FileRecord) -> Option<String> {
    for schema in known_tables().filter(|schema| schema.required) {
        let Some(table) = record
            .tables
            .iter()
            .find(|table| table.name.eq_ignore_ascii_case(schema.name))
        else {
            return Some(format!("the table {} is missing", schema.name));
        };
        if let Some(column) = schema
            .columns
            .iter()
            .filter(|column| column.default.is_none())
            .find(|column| {
                !table
                    .columns
                    .iter()
                    .any(|name| name.eq_ignore_ascii_case(&column.name))
            })
        {
            return Some(format!("the table {} has no column {}", schema.name, column.name));
        }
    }
    None
}

#[cfg(test)]
mod tests {
    use super::*;

    /// The shipped fingerprint holds every start-up table of 51g §2.1: 42 names and the 43 extension tables.
    #[test]
    fn the_ko1534_fingerprint_parses() {
        let [fingerprint] = fingerprints() else {
            panic!("one version");
        };
        assert_eq!(fingerprint.version, Version::Ko1534);
        assert_eq!(fingerprint.tables.len(), 43 + 42);
        assert_eq!(fingerprint.tables["data/item_org_us.tbl"].len(), 39);
        assert_eq!(fingerprint.tables["data/item_ext_42_us.tbl"].len(), 53);
        assert_eq!(fingerprint.tables["data/item_exchange_us.tbl"].len(), 26);
    }
}
