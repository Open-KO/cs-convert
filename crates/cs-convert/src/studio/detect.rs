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
            let version = match Version::from_id(&entry.id) {
                Some(Version::Unknown) | None => return Err(format!("unknown version {:?}", entry.id)),
                Some(version) => version,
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
        match scan.client_file(file).map(|record| record.layout.as_ref()) {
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
            // CONV-054 (Q-2163): the zones whose map the source lacks, by ZONE_INFO's `strZoneName` (SVD-112). The
            // reference check leaves such a row out (SVD-113), so the kept and the left-out rows are both looked at.
            let maps = ko_formats::server_export::map_index(&export.maps);
            scan.zones_without_map = export.tables.get("ZONE_INFO").and_then(|table| {
                let rows: Vec<_> = table.rows.iter().chain(&table.rejected_rows).collect();
                if rows.is_empty() {
                    return None;
                }
                let mut zones: Vec<i64> = rows
                    .into_iter()
                    .filter(|row| {
                        !matches!(table.cell(row, "strZoneName"), Some(Cell::Text(name))
                            if maps.contains_key(&ko_formats::server_export::map_file_name(name)))
                    })
                    .filter_map(|row| match table.cell(row, "ZoneNo") {
                        Some(Cell::Integer(zone)) => Some(i64::from(*zone)),
                        _ => None,
                    })
                    .collect();
                zones.sort_unstable();
                zones.dedup();
                Some(zones)
            });
            // CONV-060, CONV-064: a backup's catalog also shows which server's schema it has.
            let shape = export.backup.as_ref().map(|backup| {
                crate::version::server_version(backup.tables.iter().map(|table| {
                    (
                        table.name.as_str(),
                        table.columns.iter().map(|(name, _)| name.as_str()),
                    )
                }))
            });
            scan.version = if shape == Some(crate::version::ClientVersion::Ko1298) {
                Version::Ko1298
            } else {
                Version::Ko1534
            };
            scan.version_detail = match (&export.backup, scan.version) {
                (Some(_), Version::Ko1298) => {
                    "the backup's tables match the stock schema (SVD-140, SVD-103), in the 1.298 server's shape".into()
                }
                (Some(_), _) => "the backup's tables match the stock schema (SVD-140, SVD-103)".into(),
                (None, _) => "the export's tables match the stock schema (SVD-100, SVD-103)".into(),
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
        None if crate::version::server_version(
            record
                .tables
                .iter()
                .map(|table| (table.name.as_str(), table.columns.iter().map(String::as_str))),
        ) == crate::version::ClientVersion::Ko1298 =>
        {
            scan.version = Version::Ko1298;
            "the backup's catalog holds every table and column the stock schema requires (SVD-103), in the 1.298 \
             server's shape"
                .into()
        }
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

    /// The shipped fingerprints: ko1534 holds every start-up table of 51g §2.1 (42 names and the 43 extension
    /// tables); ko1298 the 17 of them in the 1.298 client and its 24 extension tables, in their 1.298 layouts; ko1264
    /// its 17 and 24 extension tables, ko1268 the same with its shorter window table, ko1453 38 of 1534's and its 43 extension tables, and ko1097 its 10 untailed ones and 24
    /// extension tables (CONV-060).
    #[test]
    fn the_shipped_fingerprints_parse() {
        let [ko1534, ko1298, ko1264, ko1268, ko1453, ko1097, later @ ..] = fingerprints() else {
            panic!("eleven versions");
        };
        // CONV-065 (Q-2135): the later clients, each by its base, first extension and window tables.
        let later: Vec<_> = later
            .iter()
            .map(|fingerprint| (fingerprint.version, fingerprint.tables.len()))
            .collect();
        assert_eq!(
            later,
            [
                (Version::Ko1705, 3),
                (Version::Ko1861, 3),
                (Version::Ko2145, 3),
                (Version::Ko2613, 3),
                (Version::UskoSteam, 3),
            ]
        );
        assert_eq!(ko1264.version, Version::Ko1264);
        assert_eq!(ko1264.tables.len(), 24 + 17);
        assert_eq!(ko1264.tables["data/uis_us.tbl"].len(), 131);
        assert_eq!(ko1264.tables["data/item_org_us.tbl"].len(), 36);
        assert_eq!(ko1268.version, Version::Ko1268);
        assert_eq!(ko1268.tables.len(), 24 + 17);
        assert_eq!(ko1268.tables["data/uis_us.tbl"].len(), 117);
        assert_eq!(ko1453.version, Version::Ko1453);
        assert_eq!(ko1453.tables.len(), 43 + 38);
        assert_eq!(ko1453.tables["data/uis_us.tbl"].len(), 198);
        assert_eq!(ko1453.tables["data/seed_msg_us.tbl"].len(), 22);
        assert_eq!(ko1097.version, Version::Ko1097);
        assert_eq!(ko1097.tables.len(), 24 + 10);
        assert_eq!(ko1097.tables["data/uis.tbl"].len(), 58);
        assert_eq!(ko1097.tables["data/item_ext_23.tbl"].len(), 50);
        assert_eq!(ko1534.version, Version::Ko1534);
        assert_eq!(ko1534.tables.len(), 43 + 42);
        assert_eq!(ko1534.tables["data/item_org_us.tbl"].len(), 39);
        assert_eq!(ko1534.tables["data/item_ext_42_us.tbl"].len(), 53);
        assert_eq!(ko1534.tables["data/item_exchange_us.tbl"].len(), 26);
        assert_eq!(ko1298.version, Version::Ko1298);
        assert_eq!(ko1298.tables.len(), 24 + 17);
        assert_eq!(ko1298.tables["data/uis_us.tbl"].len(), 145);
        assert_eq!(ko1298.tables["data/zones.tbl"].len(), 24);
        // CONV-061: each table whose layout differs from 1534 carries its 1.298 layout in the converter too.
        for table in crate::version::ClientVersion::Ko1298.tables() {
            let layout: Vec<u32> = expand::layout(table.layout)
                .unwrap()
                .into_iter()
                .map(|column| column as u32)
                .collect();
            // A table outside the start-up set (51g §2.13) is in neither fingerprint and names its 1534 layout.
            let Some(found) = ko1298.tables.get(table.file) else {
                assert!(
                    table.target.is_some() && !ko1534.tables.contains_key(table.file),
                    "{}",
                    table.file
                );
                continue;
            };
            assert_eq!(*found, layout, "{}", table.file);
            assert_ne!(ko1534.tables[table.file], layout, "{}", table.file);
        }
    }
}
