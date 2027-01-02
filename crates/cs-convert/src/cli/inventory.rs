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
    /// CONV-086: the code of its status and `why`; none for a converted file with no `why`.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub(crate) code: Option<&'static str>,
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
    /// CONV-086: the code of its status and `why`; none for a converted table.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub(crate) code: Option<&'static str>,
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
                code: crate::codes::inventory(status, why.as_deref()),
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
                code: crate::codes::inventory(status, why.as_deref()),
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
                    code: crate::codes::inventory(status, *why),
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

    /// A scanned file of `kind` and `format` at `path`.
    fn kind_file(path: &str, kind: EntryKind, format: &str) -> FileRecord {
        FileRecord {
            kind,
            format: format.into(),
            ..file(path, Status::Understood)
        }
    }

    /// CONV-082: a file's area, from its kind and, for a table, its name; a server source's quest or event files are
    /// quests and its backup is server data, whatever their kind, and a client's are not.
    #[test]
    fn conv_082_each_file_has_its_area() {
        use EntryKind as K;
        let (client, server) = (SourceKind::Client, SourceKind::Server);
        for (path, kind, format, role, area) in [
            ("quest_helper.csv", K::ServerTable, "csv", server, Area::Quests),
            ("data/event.n3chr", K::Model, "n3chr", client, Area::Characters),
            ("data/quest.n3chr", K::Model, "n3chr", client, Area::Characters),
            ("item.csv", K::ServerTable, "csv", server, Area::ServerData),
            ("game.bak", K::Other, "backup", server, Area::ServerData),
            ("game.bak", K::Other, "backup", client, Area::Other),
            ("notes.dat", K::Other, "unknown", server, Area::Other),
            ("zones/a.gtd", K::Zone, "gtd", client, Area::World),
            ("zones/a.opd", K::Terrain, "opd", client, Area::World),
            ("chr/a.n3chr", K::Model, "n3chr", client, Area::Characters),
            ("chr/a.look", K::CharacterLook, "look", client, Area::Characters),
            ("chr/a.n3anim", K::Animation, "n3anim", client, Area::Characters),
            (
                "data/item_ext_0_us.tbl",
                K::ItemTableRowGroup,
                "tbl",
                client,
                Area::Items,
            ),
            ("fx/a.fxb", K::Effect, "fxb", client, Area::Skills),
            ("ui/a.uif", K::LayoutWindow, "uif", client, Area::Ui),
            ("ui/set.uif", K::LayoutSet, "uif", client, Area::Ui),
            ("data/texts_us.tbl", K::StringSet, "tbl", client, Area::Ui),
            (
                "data/quest_menu_us.tbl",
                K::ClientTable,
                "tbl",
                client,
                Area::Quests,
            ),
            (
                "data/skill_magic_1.tbl",
                K::ClientTable,
                "tbl",
                client,
                Area::Skills,
            ),
            ("data/item_org_us.tbl", K::ClientTable, "tbl", client, Area::Items),
            ("data/zones.tbl", K::ClientTable, "tbl", client, Area::World),
            ("data/help_us.tbl", K::ClientTable, "tbl", client, Area::Ui),
            (
                "data/upc_defaultlooks.tbl",
                K::ClientTable,
                "tbl",
                client,
                Area::Characters,
            ),
            ("data/fortune_us.tbl", K::ClientTable, "tbl", client, Area::Other),
            ("ui/a.dxt", K::Texture, "texture", client, Area::Other),
        ] {
            assert_eq!(
                Area::of(&kind_file(path, kind, format), role),
                area,
                "{path} {role:?}"
            );
        }
        let names: Vec<&str> = Area::ALL.iter().map(|area| area.name()).collect();
        assert_eq!(
            names,
            [
                "World",
                "Characters",
                "Items",
                "Skills and effects",
                "Interface",
                "Quests",
                "Server data",
                "Textures, sound and other files",
            ]
        );
    }

    /// CONV-081: the conversion's errors at the read stage are damaged files, the others failed ones; a known file
    /// is converted when its source was converted and unused when not; the backup's refused tables come with their
    /// reasons.
    #[test]
    fn conv_081_outcomes_statuses_and_refused_tables() {
        let report = serde_json::json!({
            "errors": [
                {"file": "A.dxt", "stage": "read", "reason": "bad header"},
                {"file": "b.dxt", "stage": "convert", "reason": "no parts"},
            ],
            "server_backup": {"refused": [{"table": "ITEM", "reason": "a column"}, {"reason": "no table"}]},
        });
        let outcome = Outcome::read(Some(&report), SourceKind::Client);
        assert_eq!(
            outcome.damaged,
            BTreeMap::from([("a.dxt".to_owned(), "bad header".to_owned())])
        );
        assert_eq!(
            outcome.failed,
            BTreeMap::from([("b.dxt".to_owned(), "no parts".to_owned())])
        );
        let known = file("ui/c.dxt", Status::Understood);
        assert_eq!(
            file_status(&known, true, &Outcome::default()),
            ("converted", None)
        );
        assert_eq!(
            file_status(&known, false, &Outcome::default()),
            ("unused", Some(NOT_TAKEN.into()))
        );
        assert_eq!(
            refused_tables(Some(&report)),
            BTreeMap::from([("ITEM".to_owned(), "a column".to_owned())])
        );
        assert!(refused_tables(None).is_empty());
    }

    /// A backup with one game table (`ITEM`, an int column) and a personal one, from the reader's fixture builder.
    fn backup() -> Vec<u8> {
        use mssql_bak::fixture::{ContainerOptions, DatabaseSpec, HeapColumn, container, software_major_for};
        let mut db = DatabaseSpec::new("unit_game");
        db.version = 957;
        let page = db.add_heap(
            100,
            "ITEM",
            &[HeapColumn::int("Num")],
            &[vec![Some(1i32.to_le_bytes().to_vec())]],
            64,
        );
        db.add_heap(
            900,
            "TB_USER",
            &[HeapColumn::varchar("strAccountID", 16)],
            &[vec![Some(b"unit-marker".to_vec())]],
            page,
        );
        let options = ContainerOptions {
            software_major: Some(software_major_for(957)),
            ..ContainerOptions::default()
        };
        container(&db.data_stream(), options)
    }

    /// CONV-081 (SVD-141, SVD-144, Q-2217): `build` lists each source with its form, a backup folder's checksum list
    /// as unused, and the converted backup's tables: the one the conversion refused as unknown with its reason. The
    /// same backup in a second server source, not converted, has no table converted; a CSV export's form is csv.
    #[test]
    fn conv_081_build_lists_a_backup_s_tables_and_forms() {
        let temp = tempfile::tempdir().unwrap();
        let (client, bak, other, csv) = (
            temp.path().join("client"),
            temp.path().join("bak"),
            temp.path().join("other"),
            temp.path().join("csv"),
        );
        crate::test_support::write_program(&client);
        std::fs::write(client.join("game.bak"), backup()).unwrap();
        for folder in [&bak, &other] {
            std::fs::create_dir_all(folder).unwrap();
            std::fs::write(folder.join("game.bak"), backup()).unwrap();
        }
        std::fs::write(bak.join("SHA256SUMS"), "unit").unwrap();
        crate::studio::tests::export(&csv, &[], &[], &[]);
        let report = serde_json::json!({
            "server_backup": {"refused": [{"table": "ITEM", "reason": "a refused column"}]},
        });
        let (inventory, _) = build(
            &crate::test_support::registry(),
            std::slice::from_ref(&client),
            &[bak.clone(), other.clone(), csv.clone()],
            Some(&report),
        )
        .unwrap();
        let forms: Vec<Option<&str>> = inventory.sources.iter().map(|source| source.form).collect();
        assert_eq!(forms, [None, Some("backup"), Some("backup"), Some("csv")]);
        let checksum = inventory
            .files
            .iter()
            .find(|file| file.source == "server-1" && file.path == "sha256sums")
            .unwrap();
        assert_eq!(
            (checksum.status, checksum.why.as_deref()),
            ("unused", Some(CHECKSUM_LIST))
        );
        let table = |source: &str, name: &str| {
            inventory
                .tables
                .iter()
                .find(|table| table.source == source && table.name == name)
                .map(|table| (table.status, table.why.clone()))
        };
        assert_eq!(
            table("server-1", "ITEM"),
            Some(("unknown", Some("a refused column".to_owned()))),
            "{:?}",
            inventory.tables
        );
        assert_eq!(
            table("server-1", "TB_USER").map(|(status, _)| status),
            Some("personal")
        );
        assert_ne!(
            table("server-2", "ITEM").map(|(status, _)| status),
            Some("converted")
        );
        assert!(table("server-2", "ITEM").is_some());
        // A client's own backup file is not read as one.
        assert!(
            !inventory.tables.iter().any(|table| table.source == "client-1"),
            "{:?}",
            inventory.tables
        );

        // The converted server's backup that the conversion did not take (listed unknown, SVD-105): its tables are not
        // read as converted, and the refusals are not theirs.
        let report = serde_json::json!({
            "server": {"unknown_files": ["game.bak"]},
            "server_backup": {"refused": [{"table": "ITEM", "reason": "a refused column"}]},
        });
        let (inventory, _) = build(
            &crate::test_support::registry(),
            std::slice::from_ref(&client),
            std::slice::from_ref(&bak),
            Some(&report),
        )
        .unwrap();
        let item = inventory
            .tables
            .iter()
            .find(|table| table.source == "server-1" && table.name == "ITEM")
            .unwrap();
        assert_eq!(item.status, "unused", "{:?}", item.why);
    }
}
