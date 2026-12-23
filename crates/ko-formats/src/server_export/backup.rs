//! SVD-140 to SVD-144: the server database's full backup (`.bak`) in place of the CSV tables.
//!
//! The backup's tables pass through the same row reader as CSV files ([`Input`]): each read table's records become
//! rows of cells in the database's own order, and from there SVD-110 to SVD-122 apply unchanged. Records are
//! decoded only for the tables SVD-103 and SVD-104 name (SVD-142); every other table is described from the catalog
//! alone, and the reader's read trace shows which tables were decoded. Within a read table only the columns SVD-103
//! reads are decoded (Q-1995); the others are skipped by their stored length and listed in the inventory.

use std::borrow::Cow;
use std::collections::{BTreeMap, BTreeSet};
use std::path::{Path, PathBuf};

use mssql_bak::{Backup, Compression, Database, ErrorKind, Refusal, ScanStats, SqlType, Value};

use super::{
    ExportError, Field, Finding, Input, Manifest, Severity, Table, classify, finding, forbidden, manifest,
    schema::{self, TABLES},
};

/// What the report says about the backup (SVD-144). It holds names, types and counts, never a record. The release,
/// software version and date come from the backup set's own header (the MTF start-of-set block). The database's name
/// and version are not given: the backup keeps them where no published document says, and the boot page is not read
/// for SQL Server 2008 and later (Q-1798).
#[derive(Debug, Clone, PartialEq)]
pub struct BackupInventory {
    /// The game database's backup, relative to the export folder.
    pub file: PathBuf,
    /// The backup software's version from the backup set (SQL Server's major and minor version).
    pub software_version: (u8, u8),
    /// The SQL Server release the backup set's software version names.
    pub release: &'static str,
    /// When the backup was written, `YYYY-MM-DD HH:MM:SS`, with the offset from UTC in minutes when the backup
    /// records one.
    pub written: Option<String>,
    pub utc_offset_minutes: Option<i32>,
    /// The size of the backup's transaction log section; the log is not replayed (SVD-141).
    pub log_bytes: u64,
    /// Every user table of the catalog, by name.
    pub tables: Vec<CatalogTable>,
    /// Features refused per table (SVD-141), with the table they were met in.
    pub refused: Vec<RefusedFeature>,
    /// The reader's read trace: the tables whose records were decoded.
    pub read_trace: Vec<String>,
    /// Other backups in the folder (an account or log database): read up to their catalog, never further.
    pub other_backups: Vec<OtherBackup>,
    /// SVD-144: the file offsets of the data blocks skipped as not pages (SVD-143).
    pub skipped_blocks: Vec<u64>,
}

/// Another backup in the folder, noted by its file name.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct OtherBackup {
    pub file: PathBuf,
}

/// A feature refused in one table.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct RefusedFeature {
    pub table: String,
    pub reason: String,
}

/// How SVD-144 marks a catalog table.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord)]
pub enum TableStatus {
    /// A table SVD-103 or SVD-104 names: its records were decoded.
    Read,
    /// Player, account, clan or log data (SVD-105): not read.
    Personal,
    /// Any other table: not read.
    Unknown,
}

/// One user table of the catalog, as SVD-144 lists it.
#[derive(Debug, Clone, PartialEq)]
pub struct CatalogTable {
    pub name: String,
    pub status: TableStatus,
    /// Column names with their SQL types, in column order.
    pub columns: Vec<(String, String)>,
    /// The row count the catalog keeps.
    pub catalog_rows: i64,
    /// The record slots of the table's data pages, counted from the page headers alone; absent when its pages
    /// could not be listed.
    pub slots: Option<u64>,
    /// For a read table: the rows read.
    pub rows_read: Option<u64>,
    /// For a read table: pages of its extents marked unallocated, which hold no live rows and are not read.
    pub pages_skipped: Option<u64>,
    /// For a read table: its data pages that carry a page checksum, which the reader cannot verify (their structure
    /// is checked); absent when there are none.
    pub unverified_checksums: Option<u64>,
    /// For a read table: its data pages that name it as a database upgraded from SQL Server 2000 does (SVD-143);
    /// absent when there are none.
    pub upgraded_pages: Option<u64>,
    /// For a read table: rows left out because a large text value of theirs could not be followed (SVD-143);
    /// absent when there are none.
    pub rows_failed: Option<u64>,
    /// For a read table: the columns not decoded, skipped by their stored length (SVD-143, Q-1995), in column order.
    pub skipped_columns: Vec<SkippedColumn>,
}

/// A column of a read table whose values were skipped by their stored length, never decoded (SVD-143, Q-1995).
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct SkippedColumn {
    pub name: String,
    pub reason: &'static str,
}

/// Why a column of an SVD-103 table was not decoded.
const NOT_READ_COLUMN: &str = "not a column SVD-103 reads for this table";
/// Why a column of an SVD-104 table was not decoded.
const NOT_READ_TABLE: &str = "the table is accepted but not read (SVD-104)";

/// SVD-144's rule for a table outside SVD-103 and SVD-104: it is `personal` when its name holds one of these parts
/// (ignoring case), or one of its columns is a personal-data column by SVD-105 step 3 (`account`, `user`, `char`
/// except `strName`, `passwd`, `password`, `knights`, `clan`). The parts name player, account, login, character,
/// inventory and storage, clan, ranking, mail, friend and log data (SVD-105's list). Every other table is
/// `unknown`. The rule errs towards `personal`; neither kind is read.
const PERSONAL_NAME_PARTS: &[&str] = &[
    "ACCOUNT",
    "LOGIN",
    "USER",
    "CHAR",
    "PLAYER",
    "INVEN",
    "WAREHOUSE",
    "STORAGE",
    "BELONG",
    "KNIGHTS",
    "CLAN",
    "RANK",
    "MAIL",
    "LETTER",
    "FRIEND",
    "LOG",
    "PASSWD",
    "PASSWORD",
    "PREMIUM",
    "BAN",
    "SESSION",
    "CONCURRENT",
];

/// Whether `name` is a table SVD-103 or SVD-104 names, the only tables whose records are decoded (SVD-142).
pub fn is_game_table(name: &str) -> bool {
    TABLES.iter().any(|schema| schema.name.eq_ignore_ascii_case(name)) || classify::is_accepted(name)
}

/// SVD-144: how a catalog table is marked, from its name and column names alone.
pub fn table_status<'a>(name: &str, mut columns: impl Iterator<Item = &'a str>) -> TableStatus {
    if is_game_table(name) {
        return TableStatus::Read;
    }
    let upper = name.to_ascii_uppercase();
    if PERSONAL_NAME_PARTS.iter().any(|part| upper.contains(part)) || columns.any(forbidden) {
        TableStatus::Personal
    } else {
        TableStatus::Unknown
    }
}

/// A column's SQL type as the report and `bak info` show it.
pub fn type_text(column: &mssql_bak::Column) -> String {
    let name = column.sql_type.name();
    match column.sql_type {
        SqlType::Char | SqlType::VarChar | SqlType::Binary | SqlType::VarBinary => {
            format!("{name}({})", column.length)
        }
        SqlType::NChar | SqlType::NVarChar => format!("{name}({})", column.length / 2),
        SqlType::Decimal | SqlType::Numeric => format!("{name}({},{})", column.precision, column.scale),
        _ => name,
    }
}

/// SVD-141: the operator's way out for each refused feature.
fn advice(refusal: Option<Refusal>) -> &'static str {
    match refusal {
        Some(Refusal::Version) => {
            "this version of cs-convert reads backups of SQL Server 2000 databases (database version 539) and of \
             SQL Server 2008 to 2022 databases (655 to 957); make the CSV export instead (docs/server-export.md)"
        }
        Some(Refusal::Sql2005) => {
            "restore the backup on a server running SQL Server 2008 to 2022 and make a new full backup there, or \
             make the CSV export instead (docs/server-export.md)"
        }
        Some(Refusal::Compressed) => "make an uncompressed full backup with the server's own backup tool",
        Some(Refusal::Encrypted) => {
            "make an unencrypted full backup (for a database with transparent data encryption, turn the \
             encryption off first), or make the CSV export instead"
        }
        Some(Refusal::CompressedOrEncrypted) => {
            "make a full backup without compression or encryption (WITH NO_COMPRESSION and no ENCRYPTION option), \
             or make the CSV export instead"
        }
        Some(Refusal::Differential) => {
            "make a full database backup; differential backups lack unchanged pages"
        }
        Some(Refusal::Log) => {
            "this is a transaction log backup or another kind without the database's pages; make a full database \
             backup"
        }
        Some(Refusal::Striped) => "make the full backup to a single file",
        Some(Refusal::TableCompression) => {
            "rebuild the table without compression and make a new full backup, or make the CSV export instead"
        }
        Some(Refusal::TextTree) => {
            "the row is left out; restore the backup on a SQL Server and make the CSV export to keep every row"
        }
        None => "make a new full backup with the server's own backup tool, or make the CSV export instead",
    }
}

/// An error for a whole backup file (SVD-141): what was found, and what the operator can do.
fn backup_error(file: &Path, error: &mssql_bak::Error) -> ExportError {
    let what = match error.kind() {
        ErrorKind::Io => "cannot read the backup",
        ErrorKind::Malformed => "damaged backup",
        _ => "unsupported backup",
    };
    let reason = if error.kind() == ErrorKind::Io {
        format!("{what}: {}", error.message())
    } else {
        format!("{what}: {}; {}", error.message(), advice(error.refusal()))
    };
    ExportError::new(file, None, reason)
}

/// The path findings and errors name for a table of a backup: `<backup>:<TABLE>`.
fn table_path(file: &Path, table: &str) -> PathBuf {
    PathBuf::from(format!("{}:{table}", file.to_string_lossy().replace('\\', "/")))
}

/// One cell from a decoded value (SVD-143): code-page text keeps its stored bytes for the manifest's encoding;
/// UTF-16 text is already text; every other value takes its plain text form (reals the shortest form that reads
/// back to the same value).
fn field(value: Value) -> Field<'static> {
    match value {
        Value::Null => Field::Null,
        Value::Text(bytes) => Field::Stored(Cow::Owned(bytes)),
        Value::Unicode(text) => Field::Text(Cow::Owned(text)),
        other => Field::Text(Cow::Owned(other.to_string())),
    }
}

/// The tables read from a backup folder.
pub(super) struct Read {
    pub tables: BTreeMap<&'static str, Table>,
    pub accepted_not_read: BTreeMap<&'static str, PathBuf>,
    pub inventory: BackupInventory,
    pub selections: manifest::Choices,
}

/// Reads the game database's tables from the backups in `dir`.
#[allow(clippy::too_many_arguments)]
pub(super) fn read(
    dir: &Path,
    backups: &[PathBuf],
    manifest: &Manifest,
    maps: &super::MapNames<'_>,
    choices: Option<&Path>,
    ko1298: &dyn Fn(Option<&BackupInventory>) -> bool,
    only_zone_info: bool,
    event_trigger: bool,
    findings: &mut Vec<Finding>,
) -> Result<Read, ExportError> {
    let opened = backups
        .iter()
        .map(|file| Backup::open(&dir.join(file)).map_err(|e| backup_error(file, &e)))
        .collect::<Result<Vec<_>, _>>()?;
    let databases = opened
        .iter()
        .zip(backups)
        .map(|(backup, file)| backup.database().map_err(|e| backup_error(file, &e)))
        .collect::<Result<Vec<_>, _>>()?;
    let games: Vec<usize> = (0..databases.len())
        .filter(|&i| databases[i].table("K_MONSTER").is_ok())
        .collect();
    let names = |indices: &[usize]| {
        indices
            .iter()
            .map(|&i| backups[i].to_string_lossy().replace('\\', "/"))
            .collect::<Vec<_>>()
            .join(", ")
    };
    let game = match games.as_slice() {
        [game] => *game,
        // A single backup is the game database; its lack of K_MONSTER is SVD-110's missing required table.
        [] if databases.len() == 1 => 0,
        [] => {
            let all: Vec<usize> = (0..databases.len()).collect();
            return Err(ExportError::new(
                dir,
                None,
                format!(
                    "none of the backups ({}) is the game database: none holds the table K_MONSTER",
                    names(&all)
                ),
            ));
        }
        several => {
            return Err(ExportError::new(
                dir,
                None,
                format!(
                    "more than one backup holds a game database (a table K_MONSTER): {}; keep only one",
                    names(several)
                ),
            ));
        }
    };
    let file = &backups[game];
    let database = &databases[game];
    let backup = &opened[game];

    let mut inventory = inventory(file, backup, database);
    inventory.other_backups = (0..databases.len())
        .filter(|&i| i != game)
        .map(|i| OtherBackup {
            file: backups[i].clone(),
        })
        .collect();
    // SVD-112 (Q-1836): whether the database is ko1298's, from its catalog, before any row is read.
    let ko1298 = ko1298(Some(&inventory));

    // Every header first (SVD-105's column check before any row), as for CSV files.
    let mut inputs = Vec::new();
    // SVD-145: another source's `ZONE_INFO` alone.
    for schema in TABLES
        .iter()
        .filter(|schema| !only_zone_info || schema.name == "ZONE_INFO")
        .filter(|schema| !schema::left_out(schema.name, event_trigger))
    {
        let path = table_path(file, schema.name);
        let Ok(table) = database.table(schema.name) else {
            if schema.required {
                return Err(ExportError::new(&path, None, "missing required table"));
            }
            finding(
                findings,
                Severity::Warning,
                &path,
                1,
                None,
                schema::optional_table_absence(schema.name),
            );
            continue;
        };
        if table.compression != Compression::None {
            let kind = match table.compression {
                Compression::Row => "row".to_owned(),
                Compression::Page => "page".to_owned(),
                Compression::Other(level) => format!("columnstore or unknown (level {level})"),
                Compression::None => unreachable!("checked above"),
            };
            let reason = format!(
                "table {} uses {kind} compression; {}",
                table.name,
                advice(Some(Refusal::TableCompression))
            );
            refuse_table(
                schema.required,
                &path,
                &table.name,
                reason,
                &mut inventory,
                findings,
            )?;
            continue;
        }
        let header = table.columns.iter().map(|c| c.name.clone()).collect();
        let mut input = Input::bind(&path, schema, header, findings)?;
        input.ko1298 = ko1298;
        inputs.push((schema.name, path.clone(), table, input));
    }
    let selections = super::load_choices(choices)?;
    let mut selections = selections;
    let mut tables = BTreeMap::new();
    for (name, path, table, mut input) in inputs {
        let required = TABLES.iter().any(|s| s.name == name && s.required);
        let mut failure = None;
        // SVD-143 (Q-1832): a row whose large text value cannot be followed is left out, named by its line and key,
        // and counted; the table is read on.
        let key = TABLES.iter().find(|s| s.name == name).map_or(&[][..], |s| s.key);
        let key_columns: Vec<(&str, usize)> = key
            .iter()
            .filter_map(|k| {
                table
                    .columns
                    .iter()
                    .position(|c| c.name.eq_ignore_ascii_case(k))
                    .map(|i| (*k, i))
            })
            .collect();
        let mut left_out = Vec::new();
        let line_cell = std::cell::Cell::new(1usize);
        // SVD-143 (Q-1995): only the columns SVD-103 reads are decoded; the others are skipped by their stored
        // length, so what they hold fails neither the row nor the table.
        let unread: BTreeSet<String> = input
            .unread_columns
            .iter()
            .map(|(_, column)| column.to_ascii_lowercase())
            .collect();
        let scanned = database.scan_columns(
            table,
            |column| !unread.contains(&column.name.to_ascii_lowercase()),
            |values| {
                line_cell.set(line_cell.get() + 1);
                let line = line_cell.get();
                input.table.input_rows += 1;
                let fields: Vec<Field<'_>> = values.into_iter().map(field).collect();
                match input.row(name, line, &fields, manifest, maps, findings) {
                    Ok(()) => Ok(()),
                    Err(error) => {
                        failure = Some(error);
                        Err(mssql_bak::Error::interrupted())
                    }
                }
            },
            |row| {
                line_cell.set(line_cell.get() + 1);
                let key: Vec<String> = key_columns
                    .iter()
                    .map(|(k, i)| format!("{k} {}", row.values[*i]))
                    .collect();
                left_out.push((line_cell.get(), key, row.reason));
                Ok(())
            },
        );
        for (line, key, reason) in left_out {
            let named = if key.is_empty() {
                format!("row {}", line - 1)
            } else {
                format!("row {} ({})", line - 1, key.join(", "))
            };
            finding(
                findings,
                Severity::Warning,
                &path,
                line,
                None,
                format!("{named} left out: {reason}; {}", advice(Some(Refusal::TextTree))),
            );
        }
        if let Some(error) = failure {
            return Err(error);
        }
        match scanned {
            Ok(stats) => {
                note_read(&mut inventory, table, &stats, |column| {
                    unread
                        .contains(&column.name.to_ascii_lowercase())
                        .then_some(NOT_READ_COLUMN)
                });
                tables.insert(
                    name,
                    input.finish(name, manifest.row_order, &mut selections, findings),
                );
            }
            Err(error) => table_failure(required, &path, &table.name, &error, &mut inventory, findings)?,
        }
    }

    // SVD-104 tables: their rows counted for the inventory, never converted. SVD-104 names none of their columns, so
    // none is decoded (Q-1995).
    let mut accepted_not_read = BTreeMap::new();
    for table in database.tables().iter().filter(|_| !only_zone_info) {
        let Some(name) = classify::accepted_name(&table.name) else {
            continue;
        };
        // SVD-103 (Q-2192): read above as a table.
        if event_trigger && name == schema::EVENT_TRIGGER_TABLE {
            continue;
        }
        let path = table_path(file, name);
        if table.compression == Compression::None {
            match database.scan_columns(table, |_| false, |_| Ok(()), |_| Ok(())) {
                Ok(stats) => note_read(&mut inventory, table, &stats, |_| Some(NOT_READ_TABLE)),
                Err(error) => finding(
                    findings,
                    Severity::Warning,
                    &path,
                    1,
                    None,
                    format!("accepted table could not be read: {}", error.message()),
                ),
            }
        }
        finding(
            findings,
            Severity::Warning,
            &path,
            1,
            None,
            "accepted table left unread",
        );
        accepted_not_read.insert(name, path);
    }
    inventory.read_trace = database.read_trace();
    Ok(Read {
        tables,
        accepted_not_read,
        inventory,
        selections,
    })
}

/// A feature refused in one table: SVD-110's error for a required table; for an optional one, a warning, and the
/// table is treated as absent.
fn refuse_table(
    required: bool,
    path: &Path,
    table: &str,
    reason: String,
    inventory: &mut BackupInventory,
    findings: &mut Vec<Finding>,
) -> Result<(), ExportError> {
    if required {
        return Err(ExportError::new(path, None, reason));
    }
    finding(
        findings,
        Severity::Warning,
        path,
        1,
        None,
        format!("{reason}; the table is treated as absent"),
    );
    inventory.refused.push(RefusedFeature {
        table: table.to_owned(),
        reason,
    });
    Ok(())
}

/// A read table that failed: a damaged page fails the run as SVD-110 does, naming the page; a structure the reader
/// refuses is treated as a refused feature of that table.
fn table_failure(
    required: bool,
    path: &Path,
    table: &str,
    error: &mssql_bak::Error,
    inventory: &mut BackupInventory,
    findings: &mut Vec<Finding>,
) -> Result<(), ExportError> {
    match error.kind() {
        ErrorKind::Unsupported => refuse_table(
            required,
            path,
            table,
            format!("{}; {}", error.message(), advice(error.refusal())),
            inventory,
            findings,
        ),
        _ => Err(ExportError::new(
            path,
            None,
            format!("damaged table: {}", error.message()),
        )),
    }
}

/// Notes a read table's counts, and the columns `skipped` gives a reason for, which were not decoded.
fn note_read(
    inventory: &mut BackupInventory,
    table: &mssql_bak::Table,
    stats: &ScanStats,
    skipped: impl Fn(&mssql_bak::Column) -> Option<&'static str>,
) {
    if let Some(entry) = inventory.tables.iter_mut().find(|t| t.name == table.name) {
        entry.skipped_columns = table
            .columns
            .iter()
            .filter_map(|column| {
                skipped(column).map(|reason| SkippedColumn {
                    name: column.name.clone(),
                    reason,
                })
            })
            .collect();
        entry.rows_read = Some(stats.rows);
        entry.pages_skipped = Some(stats.pages_skipped);
        entry.unverified_checksums = (stats.unverified_checksums > 0).then_some(stats.unverified_checksums);
        entry.upgraded_pages = (stats.upgraded_pages > 0).then_some(stats.upgraded_pages);
        entry.rows_failed = (stats.rows_failed > 0).then_some(stats.rows_failed);
    }
}

/// The catalog part of the inventory: every table with its columns, counts and mark. No record is decoded.
fn inventory(file: &Path, backup: &Backup, database: &Database<'_>) -> BackupInventory {
    let info = backup.mtf_info();
    let tables = database
        .tables()
        .iter()
        .map(|table| CatalogTable {
            name: table.name.clone(),
            status: table_status(&table.name, table.columns.iter().map(|c| c.name.as_str())),
            columns: table
                .columns
                .iter()
                .map(|c| (c.name.clone(), type_text(c)))
                .collect(),
            catalog_rows: table.catalog_row_count,
            slots: database.header_slot_count(table).ok(),
            rows_read: None,
            pages_skipped: None,
            unverified_checksums: None,
            upgraded_pages: None,
            rows_failed: None,
            skipped_columns: Vec::new(),
        })
        .collect();
    BackupInventory {
        file: file.to_owned(),
        software_version: info.software_version,
        release: mssql_bak::version::release_for_software_version(
            info.software_version.0,
            info.software_version.1,
        )
        .unwrap_or("an unknown release"),
        written: info.written.map(|date| date.to_string()),
        utc_offset_minutes: info.time_zone_quarters.map(|q| i32::from(q) * 15),
        log_bytes: info.log_bytes,
        tables,
        refused: Vec::new(),
        read_trace: Vec::new(),
        other_backups: Vec::new(),
        skipped_blocks: backup.skipped_blocks().to_vec(),
    }
}

#[cfg(test)]
mod tests {
    use std::fs;

    use mssql_bak::fixture::{ContainerOptions, DatabaseSpec, HeapColumn, container, software_major_for};

    use super::*;
    use crate::server_export::{Cell, Encoding, ServerExport, schema::Storage};

    /// A fresh folder under the system's temporary folder, removed on drop.
    struct TempDir(PathBuf);

    impl TempDir {
        fn new() -> Self {
            static SEQUENCE: std::sync::atomic::AtomicUsize = std::sync::atomic::AtomicUsize::new(0);
            let dir = std::env::temp_dir().join(format!(
                "server-backup-{}-{}",
                std::process::id(),
                SEQUENCE.fetch_add(1, std::sync::atomic::Ordering::Relaxed)
            ));
            fs::create_dir(&dir).unwrap();
            Self(dir)
        }

        fn path(&self) -> &Path {
            &self.0
        }
    }

    impl Drop for TempDir {
        fn drop(&mut self) {
            let _ = fs::remove_dir_all(&self.0);
        }
    }

    /// A backup holding every table SVD-103 requires (one row of plain values each) and a personal table.
    fn game_backup() -> Vec<u8> {
        game_backup_without("")
    }

    fn game_backup_without(missing: &str) -> Vec<u8> {
        game_backup_of(missing, &|_, _| None)
    }

    /// A column whose type and value `cell` gives (table and column name) in place of the plain ones.
    type Override<'a> = &'a dyn Fn(&str, &str) -> Option<(HeapColumn, Vec<u8>)>;

    fn game_backup_of(missing: &str, cell: Override<'_>) -> Vec<u8> {
        game_backup_at(539, &|s| s.required && s.name != missing, cell, None)
    }

    /// A column added after a table's schema columns: the table's name, the column and its stored value.
    type Extra<'a> = Option<(&'a str, HeapColumn, Vec<u8>)>;

    /// A backup of a database of `version` holding the tables `tables` accepts (one row of plain values each, the
    /// cells `cell` gives in place of the plain ones, and `extra` after a table's own columns) and a personal table.
    fn game_backup_at(
        version: u16,
        tables: &dyn Fn(&schema::Schema) -> bool,
        cell: Override<'_>,
        extra: Extra<'_>,
    ) -> Vec<u8> {
        let mut db = DatabaseSpec::new("unit_game");
        db.version = version;
        let mut page = 64;
        for (i, schema) in TABLES.iter().filter(|s| tables(s)).enumerate() {
            let mut columns: Vec<HeapColumn> = schema
                .columns
                .iter()
                .map(|c| match (cell(schema.name, &c.name), c.storage) {
                    (Some((column, _)), _) => column,
                    (None, Storage::Text) => HeapColumn::varchar(&c.name, 32),
                    (None, Storage::Float64) => HeapColumn::float(&c.name),
                    (None, _) => HeapColumn::int(&c.name),
                })
                .collect();
            let mut row: Vec<Option<Vec<u8>>> = schema
                .columns
                .iter()
                .map(|c| match (cell(schema.name, &c.name), c.storage) {
                    (Some((_, value)), _) => Some(value),
                    (None, Storage::Text) => Some(b"a.smd".to_vec()),
                    (None, Storage::Float64) => Some(1.5f64.to_le_bytes().to_vec()),
                    (None, _) => Some(1i32.to_le_bytes().to_vec()),
                })
                .collect();
            if let Some((table, column, value)) = &extra
                && *table == schema.name
            {
                columns.push(column.clone());
                row.push(Some(value.clone()));
            }
            page = db.add_heap(100 + i as i32, schema.name, &columns, &[row], page);
        }
        db.add_heap(
            900,
            "TB_USER",
            &[HeapColumn::varchar("strAccountID", 16)],
            &[vec![Some(b"unit-marker".to_vec())]],
            page,
        );
        let options = ContainerOptions {
            software_major: Some(software_major_for(version)),
            ..ContainerOptions::default()
        };
        container(&db.data_stream(), options)
    }

    /// A varchar column whose value is an in-row root of 10 bytes and type 1024, a layout the reader cannot read.
    fn unknown_root(name: &str) -> (HeapColumn, Vec<u8>) {
        let mut column = HeapColumn::varchar(name, 64);
        column.complex = true;
        let mut root = 1024u16.to_le_bytes().to_vec();
        root.resize(10, 0x5a);
        (column, root)
    }

    /// SVD-143 (Q-1995, Q-1997): a SQL Server 2022 backup whose `MAGIC.Description`, a column SVD-103 does not read,
    /// holds a structure the reader cannot follow: the column is skipped by its stored length, the table is read with
    /// its columns' values, and the inventory lists the column with its reason. The same structure in a column SVD-103
    /// reads still refuses the table.
    #[test]
    fn skips_the_columns_it_does_not_read() {
        let with_magic = |s: &schema::Schema| s.required || s.name == "MAGIC";
        let (column, root) = unknown_root("Description");
        let backup = game_backup_at(957, &with_magic, &|_, _| None, Some(("MAGIC", column, root)));
        let dir = TempDir::new();
        fs::write(dir.path().join("game.bak"), backup).unwrap();
        let export = ServerExport::open(dir.path(), None).unwrap();
        let inventory = export.backup.as_ref().unwrap();
        assert_eq!(inventory.release, "SQL Server 2022");
        assert_eq!(inventory.refused, [], "{:?}", export.findings);
        let magic = &export.tables["MAGIC"];
        assert_eq!(magic.input_rows, 1, "{:?}", export.findings);
        assert_eq!(magic.rows.len(), 1, "{:?}", export.findings);
        let row = &magic.rows[0];
        assert_eq!(magic.cell(row, "MagicNum"), Some(&Cell::Integer(1)));
        assert_eq!(magic.cell(row, "EnName"), Some(&Cell::Text("a.smd".into())));
        let entry = inventory.tables.iter().find(|t| t.name == "MAGIC").unwrap();
        assert_eq!((entry.rows_read, entry.rows_failed), (Some(1), None));
        assert_eq!(
            entry.skipped_columns,
            [SkippedColumn {
                name: "Description".into(),
                reason: NOT_READ_COLUMN
            }]
        );
        let monsters = inventory.tables.iter().find(|t| t.name == "K_MONSTER").unwrap();
        assert_eq!(monsters.skipped_columns, []);

        // In a column SVD-103 reads, the same structure refuses the table, which is then treated as absent.
        let backup = game_backup_at(
            957,
            &with_magic,
            &|table, column| (table == "MAGIC" && column == "EnName").then(|| unknown_root(column)),
            None,
        );
        fs::write(dir.path().join("game.bak"), backup).unwrap();
        let export = ServerExport::open(dir.path(), None).unwrap();
        assert!(!export.tables.contains_key("MAGIC"));
        let refused = &export.backup.as_ref().unwrap().refused;
        assert_eq!(refused.len(), 1);
        assert_eq!(refused[0].table, "MAGIC");
        assert!(
            refused[0].reason.starts_with(
                "column EnName: a value behind an in-row root of 10 bytes (type 1024), not a row-overflow pointer"
            ),
            "{}",
            refused[0].reason
        );
    }

    #[test]
    fn reads_a_backup_folder_and_inventories_it() {
        let dir = TempDir::new();
        fs::write(dir.path().join("game.bak"), game_backup()).unwrap();
        let export = ServerExport::open(dir.path(), None).unwrap();
        assert_eq!(export.manifest, Manifest::backup_default());
        assert_eq!(export.tables["LEVEL_UP"].rows.len(), 1);
        assert_eq!(export.tables["LEVEL_UP"].file, Path::new("game.bak:LEVEL_UP"));
        let inventory = export.backup.unwrap();
        assert_eq!(
            (inventory.release, inventory.software_version),
            ("SQL Server 2000", (8, 0))
        );
        let user = inventory.tables.iter().find(|t| t.name == "TB_USER").unwrap();
        assert_eq!(
            (user.status, user.catalog_rows, user.slots, user.rows_read),
            (TableStatus::Personal, 1, Some(1), None)
        );
        assert!(!inventory.read_trace.iter().any(|t| t == "TB_USER"));
        assert!(inventory.read_trace.iter().any(|t| t == "K_MONSTER"));
    }

    /// SVD-145 (Q-1995): a backup folder named as the other source gives its maps and its `ZONE_INFO`; no other
    /// table's records are decoded, the SVD-104 tables' included.
    #[test]
    fn another_sources_backup_is_read_for_its_zone_info_alone() {
        let dir = TempDir::new();
        fs::write(dir.path().join("game.bak"), game_backup()).unwrap();
        fs::create_dir(dir.path().join("Map")).unwrap();
        fs::write(dir.path().join("Map/A.smd"), [0xff]).unwrap();
        let opened = super::super::open_source(dir.path(), None, &|_| false, None, true, false).unwrap();
        assert_eq!(
            opened.export.tables.keys().copied().collect::<Vec<_>>(),
            ["ZONE_INFO"]
        );
        assert!(opened.export.accepted_not_read.is_empty());
        let trace = opened.export.backup.unwrap().read_trace;
        assert_eq!(trace, ["ZONE_INFO"]);
        let other = crate::server_export::OtherMaps::open(dir.path()).unwrap();
        assert_eq!(other.zone_map(1), Some("a.smd"));
        assert_eq!(other.file("a.smd"), Some(Path::new("Map/A.smd")));
    }

    /// SVD-140 (Q-2163): the backup file itself may be the source: it is read from its folder, with that folder's
    /// maps, and the folder's other files are unread and unlisted. Another file in place of a folder, or a missing
    /// folder, is refused naming the path.
    #[test]
    fn svd_140_a_backup_file_is_a_source() {
        let dir = TempDir::new();
        let file = dir.path().join("game.bak");
        fs::write(&file, game_backup()).unwrap();
        fs::create_dir(dir.path().join("Map")).unwrap();
        fs::write(dir.path().join("Map/a.smd"), [0xff]).unwrap();
        fs::write(dir.path().join("notes.txt"), "unit").unwrap();
        fs::write(dir.path().join("other.bak"), "not read").unwrap();
        fs::write(dir.path().join("LEVEL_UP.csv"), "not read").unwrap();
        let export = ServerExport::open(&file, None).unwrap();
        assert_eq!(export.tables["LEVEL_UP"].rows.len(), 1);
        assert_eq!(export.maps, [Path::new("Map/a.smd")]);
        assert!(export.unknown_files.is_empty());
        assert_eq!(crate::server_export::source_folder(&file), dir.path());

        let notes = dir.path().join("notes.txt");
        let error = ServerExport::open(&notes, None).unwrap_err();
        assert_eq!(error.file, notes);
        assert!(
            error.reason.starts_with("not a folder or a database backup"),
            "{}",
            error.reason
        );
        assert!(
            error.to_string().starts_with(&crate::paths::slash(&notes)),
            "{error}"
        );
        let missing = dir.path().join("missing");
        let error = ServerExport::open(&missing, None).unwrap_err();
        assert_eq!(
            (error.file.as_path(), error.reason.as_str()),
            (missing.as_path(), "no such folder")
        );
    }

    /// SVD-105(2) (Q-2163): a file on none of the lists is never opened: it is listed as unknown and the run goes on.
    /// A backup or map folder linked into the server folder is not followed, and is listed the same way. A checksum list
    /// is neither (Q-2217).
    #[cfg(unix)]
    #[test]
    fn svd_105_unknown_and_linked_files_are_listed_and_never_opened() {
        use std::os::unix::fs::symlink;

        let source = TempDir::new();
        fs::create_dir(source.path().join("Map")).unwrap();
        fs::write(source.path().join("Map/a.smd"), [0xff]).unwrap();
        let dir = TempDir::new();
        fs::write(dir.path().join("game.bak"), game_backup()).unwrap();
        symlink(source.path().join("Map"), dir.path().join("Map")).unwrap();
        fs::write(dir.path().join("SHA256SUMS"), "unit").unwrap();
        let export = ServerExport::open(dir.path(), None).unwrap();
        assert_eq!(export.tables["LEVEL_UP"].rows.len(), 1);
        assert!(export.maps.is_empty());
        // Q-2217: a checksum list is not part of the export: not unknown, and never opened.
        assert_eq!(export.unknown_files, [Path::new("Map")]);
    }

    /// SVD-105 (Q-2217): checksum lists by name, in any case; nothing else.
    #[test]
    fn svd_105_q_2217_checksum_lists_by_name() {
        for name in [
            "SHA256SUMS",
            "md5sums",
            "pack.sha256",
            "game.MD5",
            "disc.sfv",
            "Map/SHA256SUMS",
        ] {
            assert!(super::super::is_checksum_list(Path::new(name)), "{name}");
        }
        for name in ["SHA256SUMS.txt", "sums", "game.bak", "LEVEL_UP.csv", "pack.sha1"] {
            assert!(!super::super::is_checksum_list(Path::new(name)), "{name}");
        }
    }

    /// SVD-142: a required table the backup lacks is SVD-110's error, as a missing CSV file is; an `export.toml`
    /// beside a backup takes the backup's defaults for the keys it leaves out.
    #[test]
    fn a_missing_required_table_stops_the_run() {
        let dir = TempDir::new();
        fs::write(dir.path().join("game.bak"), game_backup_without("LEVEL_UP")).unwrap();
        fs::write(dir.path().join("export.toml"), "format = 1\nexported = 'unit'\n").unwrap();
        let error = ServerExport::open(dir.path(), None).unwrap_err();
        assert_eq!(error.to_string(), "game.bak:LEVEL_UP: missing required table");
        fs::write(dir.path().join("game.bak"), game_backup()).unwrap();
        let export = ServerExport::open(dir.path(), None).unwrap();
        assert_eq!(
            (export.manifest.encoding, export.manifest.row_order),
            (Encoding::Cp949, crate::server_export::RowOrder::Database)
        );
    }

    /// SVD-102 (Q-1836, Q-1845): every text value of a backup loses its trailing spaces before any check, `char` and
    /// `varchar` alike; a value of spaces alone is the empty string, not NULL.
    #[test]
    fn removes_the_trailing_spaces_of_text_values() {
        let dir = TempDir::new();
        let backup = game_backup_of("", &|table, column| match (table, column) {
            ("EVENT", "Exec1" | "Exec2" | "Exec3") => {
                Some((HeapColumn::char(column, 8), b"1       ".to_vec()))
            }
            ("EVENT", "Cond1") => Some((HeapColumn::varchar(column, 8), b"0  ".to_vec())),
            ("EVENT", "Cond2") => Some((HeapColumn::char(column, 4), b"    ".to_vec())),
            _ => None,
        });
        fs::write(dir.path().join("game.bak"), backup).unwrap();
        // The zone the event row names, so that the row is kept.
        fs::create_dir(dir.path().join("maps")).unwrap();
        fs::write(dir.path().join("maps/a.smd"), [0xff]).unwrap();
        let export = ServerExport::open(dir.path(), None).unwrap();
        let event = &export.tables["EVENT"];
        assert_eq!(event.rows.len(), 1, "{:?}", export.findings);
        for column in ["Exec1", "Exec2", "Exec3"] {
            assert_eq!(event.cell(&event.rows[0], column), Some(&Cell::Text("1".into())));
        }
        assert_eq!(event.cell(&event.rows[0], "Cond1"), Some(&Cell::Text("0".into())));
        assert_eq!(
            event.cell(&event.rows[0], "Cond2"),
            Some(&Cell::Text(String::new()))
        );
    }

    #[test]
    fn corrupted_backups_never_crash_the_export_reader() {
        let good = game_backup();
        let dir = TempDir::new();
        let path = dir.path().join("game.bak");
        let mut state = 0x9e37_79b9_7f4a_7c15u64;
        let mut next = || {
            state ^= state << 13;
            state ^= state >> 7;
            state ^= state << 17;
            state
        };
        for _ in 0..300 {
            let mut bytes = good.clone();
            for _ in 0..1 + next() % 4 {
                let at = (next() % bytes.len() as u64) as usize;
                bytes[at] = next() as u8;
            }
            fs::write(&path, &bytes).unwrap();
            let _ = ServerExport::open(dir.path(), None);
        }
    }

    #[test]
    fn marks_tables_by_the_documented_rule() {
        let none = std::iter::empty::<&str>;
        assert_eq!(table_status("k_monster", none()), TableStatus::Read);
        assert_eq!(table_status("KNIGHTS_CAPE", none()), TableStatus::Read);
        for personal in [
            "TB_USER",
            "USERDATA",
            "KNIGHTS",
            "WAREHOUSE",
            "FRIEND_LIST",
            "MAIL_ITEM",
            "ELMO_RANK",
            "GAME_LOG",
        ] {
            assert_eq!(
                table_status(personal, none()),
                TableStatus::Personal,
                "{personal}"
            );
        }
        assert_eq!(
            table_status("NOTES", ["nId", "strCharID"].into_iter()),
            TableStatus::Personal
        );
        assert_eq!(
            table_status("NOTES", ["nId", "strName"].into_iter()),
            TableStatus::Unknown
        );
        assert_eq!(
            table_status("VERSION", ["sVersion"].into_iter()),
            TableStatus::Unknown
        );
    }

    /// SVD-141's per-table refusal, as a later catalog flavour reports a compressed table: a required table stops the
    /// run; an optional one is left out with a warning and listed. (SQL Server 2000 has no data compression, so no
    /// synthetic SQL Server 2000 backup can carry one.)
    #[test]
    fn refuses_compressed_tables_per_table() {
        let mut inventory = inventory_for_test();
        let mut findings = Vec::new();
        let path = Path::new("game.bak:MAGIC");
        let reason = format!(
            "table MAGIC uses page compression; {}",
            advice(Some(Refusal::TableCompression))
        );
        refuse_table(
            false,
            path,
            "MAGIC",
            reason.clone(),
            &mut inventory,
            &mut findings,
        )
        .unwrap();
        assert_eq!(
            inventory.refused,
            [RefusedFeature {
                table: "MAGIC".into(),
                reason: reason.clone()
            }]
        );
        assert!(
            findings[0]
                .reason
                .contains("rebuild the table without compression")
        );
        let error = refuse_table(
            true,
            Path::new("game.bak:ITEM"),
            "ITEM",
            reason,
            &mut inventory,
            &mut findings,
        )
        .unwrap_err();
        assert!(
            error
                .to_string()
                .starts_with("game.bak:ITEM: table MAGIC uses page compression"),
            "{error}"
        );
    }

    fn inventory_for_test() -> BackupInventory {
        BackupInventory {
            file: "game.bak".into(),
            software_version: (8, 0),
            release: "SQL Server 2000",
            written: None,
            utc_offset_minutes: None,
            log_bytes: 0,
            tables: Vec::new(),
            refused: Vec::new(),
            read_trace: Vec::new(),
            other_backups: Vec::new(),
            skipped_blocks: Vec::new(),
        }
    }
}
