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
    studio::{Cancel, FileRecord, HashCache, NOT_REFERENCED, Source, SourceKind, SourceScan, Status},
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
    pub(crate) role: &'static str,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub(crate) form: Option<&'static str>,
    pub(crate) path: String,
    pub(crate) version: &'static str,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub(crate) client_says: Option<String>,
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
    pub(crate) why: Option<String>,
    /// CONV-082's coverage area, for `report.html` only (not a CONV-081 field).
    #[serde(skip)]
    pub(crate) area: Area,
}

/// CONV-082: the coverage areas of `report.html`, in its order.
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord)]
pub(crate) enum Area {
    World,
    Characters,
    Items,
    Skills,
    Ui,
    Quests,
    ServerData,
    Other,
}

impl Area {
    pub(crate) const ALL: [Area; 8] = [
        Area::World,
        Area::Characters,
        Area::Items,
        Area::Skills,
        Area::Ui,
        Area::Quests,
        Area::ServerData,
        Area::Other,
    ];

    pub(crate) fn name(self) -> &'static str {
        match self {
            Area::World => "World",
            Area::Characters => "Characters",
            Area::Items => "Items",
            Area::Skills => "Skills and effects",
            Area::Ui => "Interface",
            Area::Quests => "Quests",
            Area::ServerData => "Server data",
            Area::Other => "Textures, sound and other files",
        }
    }

    /// A scanned file's area, from its kind and, for a table, its name.
    fn of(file: &FileRecord, role: SourceKind) -> Self {
        use crate::studio::EntryKind as K;
        let name = file.path.rsplit('/').next().unwrap_or_default();
        let named = |words: &[&str]| words.iter().any(|word| name.contains(word));
        match file.kind {
            _ if role == SourceKind::Server && named(&["quest", "event"]) => Area::Quests,
            K::ServerTable => Area::ServerData,
            _ if role == SourceKind::Server && file.format == "backup" => Area::ServerData,
            K::Zone | K::Terrain => Area::World,
            K::Model | K::CharacterLook | K::Animation => Area::Characters,
            K::ItemTableRowGroup => Area::Items,
            K::Effect => Area::Skills,
            K::LayoutWindow | K::LayoutSet | K::StringSet => Area::Ui,
            K::ClientTable if named(&["quest"]) => Area::Quests,
            K::ClientTable if named(&["skill", "magic"]) => Area::Skills,
            K::ClientTable if named(&["item"]) => Area::Items,
            K::ClientTable if named(&["zone", "map"]) => Area::World,
            K::ClientTable if named(&["texts", "ui", "help"]) => Area::Ui,
            K::ClientTable if named(&["look", "race", "class", "npc", "mob", "monster"]) => Area::Characters,
            _ => Area::Other,
        }
    }
}

#[derive(Debug, Serialize)]
pub(crate) struct TableEntry {
    pub(crate) source: String,
    pub(crate) file: String,
    pub(crate) name: String,
    pub(crate) status: &'static str,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub(crate) why: Option<String>,
    pub(crate) rows: i64,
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
    /// Q-2185: the files a run with `--all` writes although nothing refers to them: its unused list (CONV-012)
    /// without the files the front end and the helper leave out.
    carried: std::collections::BTreeSet<String>,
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
                if report["options"]["all"].as_bool() == Some(true) {
                    let listed = |key: &str| -> Vec<String> {
                        report[key]
                            .as_array()
                            .into_iter()
                            .flatten()
                            .filter_map(Value::as_str)
                            .map(str::to_lowercase)
                            .collect()
                    };
                    let omitted: std::collections::BTreeSet<String> =
                        [listed("front_omitted"), listed("helper_omitted")]
                            .concat()
                            .into_iter()
                            .collect();
                    outcome.carried = listed("unused_files")
                        .into_iter()
                        .filter(|file| !omitted.contains(file))
                        .collect();
                }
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

/// Scans `clients` and `servers` (ids `client-N` and `server-N`, in order) and builds the inventory, returned with
/// the scans. `report` is the conversion's report of the first client and the first server, when it wrote one.
pub(crate) fn build(
    registry: &Registry,
    clients: &[PathBuf],
    servers: &[PathBuf],
    report: Option<&Value>,
) -> Result<(Inventory, Vec<SourceScan>), String> {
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
            let (status, why) = if source.kind == SourceKind::Server
                && ko_formats::server_export::is_checksum_list(Path::new(&file.path))
            {
                // SVD-105 (Q-2217): a checksum list beside the export is not part of it.
                ("unused", Some(CHECKSUM_LIST.to_owned()))
            } else {
                file_status(file, converted, &outcome)
            };
            inventory.files.push(FileEntry {
                source: source.id.clone(),
                path: file.path.clone(),
                size: file.size,
                sha256: file.sha256.clone(),
                format: file.format.clone(),
                variant: file.variant.clone(),
                status,
                why,
                area: Area::of(file, source.kind),
            });
            if source.kind == SourceKind::Server && file.format == "backup" {
                let folder = ko_formats::server_export::source_folder(&source.path);
                let path = if source.path.is_file() {
                    source.path.clone()
                } else {
                    folder.join(&file.path)
                };
                let converted = converted && status == "converted";
                inventory.tables.extend(backup_tables(
                    &source.id,
                    &file.path,
                    &path,
                    converted.then(|| refused_tables(report)),
                ));
            }
        }
    }
    Ok((inventory, scans))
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

/// The `why` of a file of no kind the converter reads, which the release does not need (Q-2180).
/// The `why` of a file in the release only because the run had `--all` (CONV-081, Q-2185).
const CARRIED_BY_ALL: &str = "carried by --all";

/// SVD-105 (Q-2217): the `why` of a checksum list in a server source.
const CHECKSUM_LIST: &str = "a checksum list, not part of the export";

const NOT_A_KIND_READ: &str = "not a kind of file the converter reads; the release does not need it";

/// CONV-081: a file's one status. Only a file the conversion names (needed and not read, or not converted) is
/// `unknown`, `damaged` or `failed`; one it lists as unused or never opens is `unused`, its scan's reading kept as
/// `why` (Q-2180), so a release that misses nothing exits 0. A file nothing refers to that a run with `--all` writes
/// anyway is `converted`, its `why` "carried by --all" (Q-2185).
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
    if let Status::Unused { why } = &file.status
        && why == NOT_REFERENCED
        && outcome.carried.contains(&file.path)
    {
        return ("converted", Some(CARRIED_BY_ALL.into()));
    }
    match &file.status {
        Status::Understood if converted => ("converted", None),
        Status::Understood => ("unused", Some(NOT_TAKEN.into())),
        Status::Unused { why } => ("unused", Some(why.clone())),
        Status::Unknown => ("unused", Some(NOT_A_KIND_READ.into())),
        Status::Damaged { why } => (
            "unused",
            Some(format!(
                "its reader refuses it ({why}); the release does not need it"
            )),
        ),
    }
}

/// The tables of the converted backup that the conversion knows but refused, with its reasons (SVD-141).
fn refused_tables(report: Option<&Value>) -> BTreeMap<String, String> {
    report
        .and_then(|report| report["server_backup"]["refused"].as_array())
        .into_iter()
        .flatten()
        .filter_map(|refusal| {
            Some((
                refusal["table"].as_str()?.to_owned(),
                refusal["reason"].as_str().unwrap_or_default().to_owned(),
            ))
        })
        .collect()
}

/// The `why` of a game table in a backup the conversion did not read.
const OTHER_BACKUP: &str = "not read: the conversion took another source or backup";

/// The `why` of a backup table the converter does not read, which the release does not need (Q-2183).
const NOT_A_TABLE_READ: &str = "not a table the converter reads; the release does not need it";

/// A backup's tables from its catalog alone (SVD-142, SVD-144): names, typed columns and catalog row counts; no
/// record is decoded. In the converted backup (`refused` given) a table the conversion reads is `converted`, and one
/// it knows but refused is `unknown` with the reason; any other table is `unused` with its `why` (Q-2183).
fn backup_tables(
    source: &str,
    file: &str,
    path: &Path,
    refused: Option<BTreeMap<String, String>>,
) -> Vec<TableEntry> {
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
        .map(|table| {
            let (status, why) = match (
                table_status(
                    &table.name,
                    table.columns.iter().map(|column| column.name.as_str()),
                ),
                &refused,
            ) {
                (TableStatus::Read, Some(refused)) => match refused.get(&table.name) {
                    Some(reason) => ("unknown", Some(reason.clone())),
                    None => ("converted", None),
                },
                (TableStatus::Read, None) => ("unused", Some(OTHER_BACKUP.into())),
                (TableStatus::Personal, _) => ("personal", None),
                (TableStatus::Unknown, _) => ("unused", Some(NOT_A_TABLE_READ.into())),
            };
            TableEntry {
                source: source.to_owned(),
                file: file.to_owned(),
                name: table.name.clone(),
                status,
                why,
                rows: table.catalog_row_count,
                columns: table
                    .columns
                    .iter()
                    .map(|column| Column {
                        name: column.name.clone(),
                        sql_type: type_text(column),
                    })
                    .collect(),
            }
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

    /// An inventory of one client with `files` (path, status, why), for tests.
    #[cfg(test)]
    pub(crate) fn of_files(files: &[(&str, &'static str, Option<&str>)]) -> Self {
        Self {
            format: 1,
            converter: env!("CARGO_PKG_VERSION"),
            sources: vec![SourceEntry {
                id: "client-1".into(),
                role: "client",
                form: None,
                path: "<client>".into(),
                version: "ko1534",
                client_says: None,
                fingerprint: String::new(),
            }],
            files: files
                .iter()
                .map(|(path, status, why)| FileEntry {
                    source: "client-1".into(),
                    path: (*path).into(),
                    size: 10,
                    sha256: None,
                    format: "unknown".into(),
                    variant: None,
                    status,
                    why: why.map(str::to_owned),
                    area: Area::Other,
                })
                .collect(),
            tables: Vec::new(),
        }
    }

    /// The inventory as `inventory.json` holds it.
    pub(crate) fn to_json(&self) -> Vec<u8> {
        let mut bytes = serde_json::to_vec_pretty(self).expect("the inventory serialises");
        bytes.push(b'\n');
        bytes
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::studio::EntryKind;

    fn file(path: &str, status: Status) -> FileRecord {
        FileRecord {
            path: path.into(),
            size: 4,
            modified: None,
            sha256: None,
            format: "texture".into(),
            kind: EntryKind::ALL[0],
            status,
            layout: None,
            rows: None,
            looks: None,
            tables: Vec::new(),
            variant: None,
        }
    }

    /// CONV-081 (Q-2185): a file nothing refers to that a run with `--all` writes is `converted`, "carried by --all";
    /// without `--all`, or for one the front end leaves out, it stays `unused` with the scan's reading.
    #[test]
    fn conv_081_q_2185_a_file_carried_by_all_is_converted() {
        let report = |all: bool| {
            serde_json::json!({
                "options": {"all": all},
                "unused_files": ["ui/orphan.dxt", "chrselect/omitted.dxt"],
                "front_omitted": ["chrselect/omitted.dxt"],
                "helper_omitted": [],
            })
        };
        let unreferenced = |path: &str| {
            file(
                path,
                Status::Unused {
                    why: NOT_REFERENCED.into(),
                },
            )
        };
        let with_all = Outcome::read(Some(&report(true)), SourceKind::Client);
        assert_eq!(
            file_status(&unreferenced("ui/orphan.dxt"), true, &with_all),
            ("converted", Some(CARRIED_BY_ALL.into()))
        );
        assert_eq!(
            file_status(&unreferenced("chrselect/omitted.dxt"), true, &with_all),
            ("unused", Some(NOT_REFERENCED.into()))
        );
        let known_defect = file(
            "ui/orphan.dxt",
            Status::Unused {
                why: "a known stock defect leaves it unavailable (CONV-032)".into(),
            },
        );
        assert_eq!(file_status(&known_defect, true, &with_all).0, "unused");
        let without = Outcome::read(Some(&report(false)), SourceKind::Client);
        assert_eq!(
            file_status(&unreferenced("ui/orphan.dxt"), true, &without),
            ("unused", Some(NOT_REFERENCED.into()))
        );
    }
}
