//! Read-only reader for stock server game-data exports: a folder of CSV tables (SVD-100), or the server database's
//! full backup in their place (SVD-140).

mod backup;
mod classify;
mod csv;
mod manifest;
mod rates;
mod schema;
mod validate;

#[cfg(test)]
mod tests;

use std::borrow::Cow;
use std::collections::{BTreeMap, BTreeSet};
use std::fmt;
use std::fs::File;
use std::io::{BufReader, Read};
use std::path::{Path, PathBuf};

pub use backup::{
    BackupInventory, CatalogTable, OtherBackup, RefusedFeature, SkippedColumn, TableStatus, is_game_table,
    table_status, type_text,
};
pub use classify::is_checksum_list;
pub use csv::{check_csv, check_csv_cells};
pub use manifest::{Encoding, Manifest, RowOrder, Timer};
pub use rates::{MAX_RATE_ENTRIES, MAX_RATES_BYTES, RateTable, Rates};
pub use schema::{Column, Storage};
use schema::{Schema, TABLES};

/// One table SVD-103 names, as the export reader checks it.
#[derive(Clone, Copy, Debug)]
pub struct KnownTable {
    pub name: &'static str,
    /// Whether a conversion refuses an export without it.
    pub required: bool,
    /// The columns that key its rows.
    pub key: &'static [&'static str],
    /// Its columns in schema order; those without a default must be present.
    pub columns: &'static [Column],
}

/// The tables SVD-103 names, in the reader's order.
pub fn known_tables() -> impl Iterator<Item = KnownTable> {
    TABLES.iter().map(|schema| KnownTable {
        name: schema.name,
        required: schema.required,
        key: schema.key,
        columns: schema.columns,
    })
}

const MAX_FILE_BYTES: u64 = 1 << 30;
/// SVD-112 (Q-1127): the end of the warning about `LEVEL_UP` rows that ask 1 or do not rise. The converter appends
/// MAP-259's client levels to it (Q-1331).
pub const LEVEL_TABLE_EDITED: &str = "the table may be edited";
/// 51r §4.3: an `EVENT` row of type 3 (a trap area), which is skipped like every type other than 1; the converter
/// counts these findings (MAP-579).
pub const TRAP_EVENT_SKIPPED: &str = "trap event type 3; row skipped";
const MAX_ROW_BYTES: usize = 1 << 16;

/// Normalize a ZONE_INFO map filename for comparison with a map directory entry.
///
/// SVD-112 (Q-355): remove trailing ASCII spaces and fold ASCII case. The stored name is a whole file name
/// (51k §2), so nothing is added to it.
pub fn map_file_name(raw: &str) -> String {
    raw.trim_end_matches(' ').to_ascii_lowercase()
}

/// A folder's classified map files by [`map_file_name`]: of two files with one name (under `maps/` and `Map/`), the
/// later in lower-case path order.
pub fn map_index(maps: &[PathBuf]) -> BTreeMap<String, PathBuf> {
    let mut sorted: Vec<&PathBuf> = maps.iter().collect();
    sorted.sort_by_key(|path| crate::paths::slash(path).to_ascii_lowercase());
    sorted
        .into_iter()
        .filter_map(|path| Some((path.file_name()?.to_str()?.to_ascii_lowercase(), path.clone())))
        .collect()
}

/// SVD-145 (Q-1995): where a zone's map comes from.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum MapSource {
    /// The source's own map folder.
    Own,
    /// The other source's map folder, by the file name `strZoneName` gives.
    OtherByName,
    /// The other source's map folder, by the map its `ZONE_INFO` gives for the same zone number.
    OtherByZone,
    /// Neither folder has a map for the zone (SVD-116: no server data).
    None,
}

/// SVD-145: one `ZONE_INFO` row's map and where it comes from.
#[derive(Clone, Debug, Eq, PartialEq)]
pub struct ZoneMap {
    pub zone: u16,
    /// The row's line in its table (SVD-115).
    pub line: usize,
    /// `strZoneName` without its padding.
    pub name: String,
    pub source: MapSource,
    /// The map file taken, relative to the folder it comes from; `None` when there is none.
    pub file: Option<PathBuf>,
    /// For a map taken from the other source, that folder's zone event script for the zone, when it has one (Q-1997:
    /// event areas go with their map), relative to that folder.
    pub events: Option<PathBuf>,
}

/// SVD-145 (Q-1995): another server source of the same client version (`--server-maps`), read only for its map files
/// and its `ZONE_INFO`.
#[derive(Debug)]
pub struct OtherMaps {
    /// The folder, as given.
    pub root: PathBuf,
    /// Its map files by [`map_index`].
    files: BTreeMap<String, PathBuf>,
    /// Its kept `ZONE_INFO` rows: the map file name each zone names, which its own map folder holds (SVD-112).
    zones: BTreeMap<u16, String>,
}

impl OtherMaps {
    /// Opens an export or backup folder as SVD-105 and SVD-140 allow and reads its `ZONE_INFO` alone: no other table
    /// of it is opened or decoded. Its own findings are not reported; a row whose map its folder lacks gives no map.
    pub fn open(dir: &Path) -> Result<Self, ExportError> {
        let opened = open_source(dir, None, &|_| false, None, true, false)?;
        let files = map_index(&opened.export.maps);
        let table = opened
            .export
            .tables
            .get("ZONE_INFO")
            .ok_or_else(|| ExportError::new(Path::new("ZONE_INFO"), None, "missing required table"))?;
        let zones = table
            .rows
            .iter()
            .filter_map(|row| {
                let zone = match table.cell(row, "ZoneNo") {
                    Some(Cell::Integer(zone)) => u16::try_from(*zone).ok()?,
                    _ => return None,
                };
                let name = match table.cell(row, "strZoneName") {
                    Some(Cell::Text(name)) => map_file_name(name),
                    _ => return None,
                };
                files.contains_key(&name).then_some((zone, name))
            })
            .collect();
        Ok(Self {
            root: dir.to_owned(),
            files,
            zones,
        })
    }

    /// The map file of this name, relative to [`OtherMaps::root`].
    pub fn file(&self, name: &str) -> Option<&Path> {
        self.files.get(&map_file_name(name)).map(PathBuf::as_path)
    }

    /// The map file name this source's `ZONE_INFO` gives for `zone`, when its folder holds it.
    pub fn zone_map(&self, zone: u16) -> Option<&str> {
        self.zones.get(&zone).map(String::as_str)
    }

    /// The zone event script for `zone` in this source's map folder: a `.evt` whose name is the zone number, as a
    /// source's own scripts are found (SVD-116); of two (`21.evt` and `021.evt`), the later by name.
    pub fn zone_events(&self, zone: u16) -> Option<&Path> {
        self.files
            .iter()
            .filter(|(name, _)| {
                name.strip_suffix(".evt")
                    .and_then(|stem| stem.parse::<u16>().ok())
                    == Some(zone)
            })
            .map(|(_, file)| file.as_path())
            .next_back()
    }
}

/// SVD-145: the other source whose maps a conversion takes, and every zone's map with where it came from, in zone
/// order.
#[derive(Debug)]
pub struct MapSubstitution {
    pub other: OtherMaps,
    pub zones: Vec<ZoneMap>,
}

/// The map files a source's `ZONE_INFO` rows may name (SVD-112), and with `--server-maps` the other source's
/// (SVD-145), recording where each row's map comes from.
pub(super) struct MapNames<'a> {
    own: BTreeMap<String, PathBuf>,
    other: Option<&'a OtherMaps>,
    found: std::cell::RefCell<Vec<ZoneMap>>,
}

impl MapNames<'_> {
    /// Where the map of the `ZONE_INFO` row at `line`, for zone `zone` naming `raw`, comes from: the own folder, else
    /// the other folder by name, else by the other `ZONE_INFO`'s map for the zone. A map taken by zone number whose
    /// name the own folder also holds (a different map) is not taken.
    fn find(&self, zone: i32, line: usize, raw: &str) -> MapSource {
        let name = map_file_name(raw);
        if let Some(file) = self.own.get(&name) {
            self.record(zone, line, raw, MapSource::Own, Some(file));
            return MapSource::Own;
        }
        let Some(other) = self.other else {
            return MapSource::None;
        };
        let (source, file) = if let Some(file) = other.files.get(&name) {
            (MapSource::OtherByName, Some(file))
        } else if let Some(file) = u16::try_from(zone)
            .ok()
            .and_then(|zone| other.zones.get(&zone))
            .filter(|name| !self.own.contains_key(*name))
            .and_then(|name| other.files.get(name))
        {
            (MapSource::OtherByZone, Some(file))
        } else {
            (MapSource::None, None)
        };
        self.record(zone, line, raw, source, file);
        source
    }

    fn record(&self, zone: i32, line: usize, raw: &str, source: MapSource, file: Option<&PathBuf>) {
        let Some(other) = self.other else {
            return;
        };
        let Some(zone) = u16::try_from(zone).ok().filter(|&zone| zone >= 1) else {
            return;
        };
        // Q-1997: a zone that takes a map also takes that folder's event script for the zone.
        let events = matches!(source, MapSource::OtherByName | MapSource::OtherByZone)
            .then(|| other.zone_events(zone))
            .flatten()
            .map(Path::to_path_buf);
        self.found.borrow_mut().push(ZoneMap {
            zone,
            line,
            name: raw.trim_end_matches(' ').to_owned(),
            source,
            file: file.cloned(),
            events,
        });
    }
}

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum Severity {
    Error,
    Warning,
}

#[derive(Debug, Eq, PartialEq)]
pub struct Finding {
    pub severity: Severity,
    pub file: PathBuf,
    pub line: usize,
    pub column: Option<String>,
    pub reason: String,
}

#[derive(Debug)]
pub struct ExportError {
    pub file: PathBuf,
    pub line: Option<usize>,
    pub reason: String,
}

impl ExportError {
    fn new(file: &Path, line: Option<usize>, reason: impl fmt::Display) -> Self {
        Self {
            file: file.into(),
            line,
            reason: reason.to_string(),
        }
    }
}

impl fmt::Display for ExportError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(f, "{}", crate::paths::slash(&self.file))?;
        if let Some(line) = self.line {
            write!(f, ":{line}")?;
        }
        write!(f, ": {}", self.reason)
    }
}

impl std::error::Error for ExportError {}

#[derive(Clone, Debug, PartialEq)]
pub enum Cell {
    Integer(i32),
    Real(f64),
    Text(String),
}

#[derive(Debug, PartialEq)]
pub struct Row {
    pub line: usize,
    /// Cells are in the table's schema order.
    pub cells: Vec<Cell>,
}

#[derive(Debug)]
pub struct Table {
    pub file: PathBuf,
    pub columns: Vec<Column>,
    pub rows: Vec<Row>,
    /// Number of physical CSV data lines, including rejected and duplicate rows.
    pub input_rows: usize,
    pub identical_duplicates: usize,
    /// Distinct typed keys before duplicate selection and reference checks.
    pub distinct_keys: usize,
    /// MAP-492 reading, determined before duplicate selection.
    pub magic_type3_shifted: bool,
    /// SVD-115: rows removed by duplicate selection, in file order. MAP-252 (Q-1332) reads every row of a
    /// template for its experience.
    pub dropped_rows: Vec<Row>,
    /// Rows read whole that a domain (SVD-112) or reference (SVD-113) check left out, by `line`. MAP-255 (Q-2014)
    /// counts every `K_NPCPOS` row's `NumNPC`, kept or not.
    pub rejected_rows: Vec<Row>,
}

impl Table {
    pub fn cell<'a>(&self, row: &'a Row, column: &str) -> Option<&'a Cell> {
        self.columns
            .iter()
            .position(|field| field.name.eq_ignore_ascii_case(column))
            .and_then(|index| row.cells.get(index))
    }
}

#[derive(Debug)]
pub struct ServerExport {
    pub manifest: Manifest,
    pub tables: BTreeMap<&'static str, Table>,
    /// Paths relative to the export folder.
    pub maps: Vec<PathBuf>,
    /// SVD-146: the zone event scripts of a `quests/` folder, relative to the export folder; when there are any, they
    /// are the zone scripts and the map folder's `.evt` files are not.
    pub quests: Vec<PathBuf>,
    pub accepted_not_read: BTreeMap<&'static str, PathBuf>,
    /// SVD-105(2) (Q-2163): the source's files on none of SVD-105's lists, relative to its folder; never opened.
    pub unknown_files: Vec<PathBuf>,
    pub findings: Vec<Finding>,
    /// SVD-144: the backup's inventory when the tables came from a database backup.
    pub backup: Option<BackupInventory>,
}

fn read_toml(path: &Path) -> Result<Vec<u8>, ExportError> {
    let file = File::open(path).map_err(|e| ExportError::new(path, None, e))?;
    if file
        .metadata()
        .map_err(|e| ExportError::new(path, None, e))?
        .len()
        > MAX_FILE_BYTES
    {
        return Err(ExportError::new(path, None, "file exceeds 1 GiB"));
    }
    let mut bytes = Vec::new();
    file.take(MAX_FILE_BYTES + 1)
        .read_to_end(&mut bytes)
        .map_err(|e| ExportError::new(path, None, e))?;
    Ok(bytes)
}

fn finding(
    findings: &mut Vec<Finding>,
    severity: Severity,
    file: &Path,
    line: usize,
    column: Option<&str>,
    reason: impl Into<String>,
) {
    findings.push(Finding {
        severity,
        file: file.into(),
        line,
        column: column.map(str::to_owned),
        reason: reason.into(),
    });
}

fn forbidden(name: &str) -> bool {
    let name = name.to_ascii_lowercase();
    name != "strname"
        && ["account", "user", "char", "passwd", "password", "knights", "clan"]
            .iter()
            .any(|part| name.contains(part))
}

/// One cell as a row source hands it to the shared row reader.
pub(super) enum Field<'a> {
    /// A CSV cell's bytes in the manifest's encoding; a cell equal to the manifest's `null` text is NULL.
    Csv(Cow<'a, [u8]>),
    /// A backup's stored code-page text, decoded in the manifest's encoding (SVD-143: the collation is not trusted).
    Stored(Cow<'a, [u8]>),
    /// A backup value already in text form: a number, a date, or text stored as UTF-16.
    Text(Cow<'a, str>),
    /// A backup's NULL. A backup marks NULL itself, so the manifest's `null` text does not apply to it.
    Null,
}

impl Field<'_> {
    /// The cell's text, `None` for NULL, or the decoding error.
    fn text(&self, manifest: &Manifest) -> Result<Option<Cow<'_, str>>, &'static str> {
        match self {
            Field::Csv(bytes) => {
                let text = csv::decode(bytes, manifest.encoding)?;
                Ok((text != manifest.null).then_some(text))
            }
            Field::Stored(bytes) => csv::decode(bytes, manifest.encoding).map(Some),
            Field::Text(text) => Ok(Some(Cow::Borrowed(text))),
            Field::Null => Ok(None),
        }
    }

    /// Whether the cell decodes in `encoding` (the check SVD-110 makes on columns the converter does not read).
    fn decodes(&self, encoding: Encoding) -> bool {
        match self {
            Field::Csv(bytes) | Field::Stored(bytes) => csv::decode(bytes, encoding).is_ok(),
            Field::Text(_) | Field::Null => true,
        }
    }
}

/// A text value without its trailing spaces (SVD-102), and up to its first NUL: a fixed-width field that holds a
/// NUL-terminated string, whose bytes after the terminator are undefined.
fn without_padding(text: Cow<'_, str>) -> Cow<'_, str> {
    let text = match text {
        Cow::Borrowed(text) => Cow::Borrowed(text.split('\0').next().unwrap_or_default()),
        Cow::Owned(mut text) => {
            if let Some(end) = text.find('\0') {
                text.truncate(end);
            }
            Cow::Owned(text)
        }
    };
    match text {
        Cow::Borrowed(text) => Cow::Borrowed(text.trim_end_matches(' ')),
        Cow::Owned(text) if text.ends_with(' ') => Cow::Owned(text.trim_end_matches(' ').to_owned()),
        text => text,
    }
}

/// One table being read: its header bound to the schema, and the rows read so far. CSV files and backups feed it
/// the same way, row by row (SVD-143), so both pass through the same checks (SVD-110 to SVD-115).
struct Input {
    table: Table,
    field_count: usize,
    unread_columns: Vec<(usize, String)>,
    indices: Vec<Option<usize>>,
    key_indices: Vec<usize>,
    groups: BTreeMap<Vec<i32>, Vec<usize>>,
    keys: BTreeSet<Vec<i32>>,
    undecodable_columns: BTreeSet<usize>,
    /// SVD-112 (Q-1836): the source is ko1298, whose `K_NPCPOS` ActType 4 and 104 rows place stationary spawns.
    ko1298: bool,
}

/// A CSV table's open file and where its rows start.
struct CsvRows {
    file: File,
    header_bytes: usize,
}

const TEXT_DECODE_WARNING: &str =
    "cannot decode CSV text cell in the declared encoding; using absent-value default";

/// SVD-105 step 3 for one header name: a personal-data column stops the run before any row is read.
fn check_column_name(name: &str, error: &impl Fn(&str) -> ExportError) -> Result<(), ExportError> {
    if forbidden(name) {
        return Err(error(&format!("forbidden column {name}")));
    }
    Ok(())
}

impl Input {
    fn open(
        root: &Path,
        path: &Path,
        schema: &Schema,
        encoding: Encoding,
        findings: &mut Vec<Finding>,
    ) -> Result<(Self, CsvRows), ExportError> {
        let error = |reason: &str| ExportError::new(path, Some(1), reason);
        let mut file = File::open(root.join(path)).map_err(|e| ExportError::new(path, None, e))?;
        let bytes = csv::header(&mut file).map_err(|e| ExportError::new(path, Some(1), e))?;
        let fields = csv::header_fields(&bytes, encoding).map_err(error)?;
        let mut names = Vec::with_capacity(fields.len());
        for (index, field) in fields.iter().enumerate() {
            let name = match csv::decode(field, encoding) {
                Ok(name) => name,
                Err(reason) => {
                    // Check ASCII identifiers even when surrounding header bytes are damaged.
                    // This identifier is only used for validation, never to bind a column.
                    let ascii: String = field
                        .iter()
                        .copied()
                        .filter(u8::is_ascii)
                        .map(char::from)
                        .collect();
                    let position = format!("column #{}", index + 1);
                    if forbidden(&ascii) {
                        return Err(error(&format!("{position}: forbidden column")));
                    }
                    if let Some(column) = schema
                        .columns
                        .iter()
                        .find(|column| column.name.eq_ignore_ascii_case(&ascii))
                    {
                        return Err(error(&format!("{position} ({}): {reason}", column.name)));
                    }
                    return Err(error(&format!("{position}: {reason}")));
                }
            };
            check_column_name(&name, &error)?;
            names.push(name.into_owned());
        }
        let input = Self::bind(path, schema, names, findings)?;
        Ok((
            input,
            CsvRows {
                file,
                header_bytes: bytes.len() + 1,
            },
        ))
    }

    /// Binds a table's header (its column names in order) to the schema: SVD-105's column check, then SVD-110's
    /// structure checks and SVD-103's required and optional columns.
    fn bind(
        path: &Path,
        schema: &Schema,
        header: Vec<String>,
        findings: &mut Vec<Finding>,
    ) -> Result<Self, ExportError> {
        let error = |reason: &str| ExportError::new(path, Some(1), reason);
        let mut names = BTreeMap::new();
        let field_count = header.len();
        let mut decoded = Vec::with_capacity(header.len());
        for (index, name) in header.into_iter().enumerate() {
            check_column_name(&name, &error)?;
            if name.is_empty() {
                return Err(error("empty column name"));
            }
            if names.insert(name.to_ascii_lowercase(), index).is_some() {
                return Err(error(&format!("duplicate column {name}")));
            }
            decoded.push((index, name));
        }
        let columns = schema.columns.to_vec();
        let mut indices = Vec::new();
        let mut missing = Vec::new();
        for column in &columns {
            let index = names.remove(&column.name.to_ascii_lowercase());
            if index.is_none() {
                if column.default.is_none() {
                    return Err(error(&format!("missing required column {}", column.name)));
                }
                missing.push(column.name.as_ref());
            }
            indices.push(index);
        }
        if !missing.is_empty() {
            finding(
                findings,
                Severity::Warning,
                path,
                1,
                None,
                format!("optional columns defaulted: {}", missing.join(", ")),
            );
        }
        let mut unread_columns = Vec::new();
        for (index, name) in decoded {
            let lower = name.to_ascii_lowercase();
            let unread_gate = schema.name == "START_POSITION"
                && matches!(
                    lower.as_str(),
                    "skarusgatex" | "skarusgatez" | "selmogatex" | "selmogatez"
                );
            if !names.contains_key(&lower) {
                continue;
            }
            if !unread_gate {
                finding(
                    findings,
                    Severity::Warning,
                    path,
                    1,
                    Some(&name),
                    "unrecognized column ignored",
                );
            }
            unread_columns.push((index, name));
        }
        let key_indices = schema
            .key
            .iter()
            .map(|key| {
                columns
                    .iter()
                    .position(|column| column.name == *key)
                    .expect("schema key")
            })
            .collect();
        Ok(Self {
            table: Table {
                file: path.into(),
                columns,
                rows: Vec::new(),
                input_rows: 0,
                identical_duplicates: 0,
                distinct_keys: 0,
                magic_type3_shifted: false,
                dropped_rows: Vec::new(),
                rejected_rows: Vec::new(),
            },
            field_count,
            unread_columns,
            indices,
            key_indices,
            groups: BTreeMap::new(),
            keys: BTreeSet::new(),
            undecodable_columns: BTreeSet::new(),
            ko1298: false,
        })
    }

    /// Reads a CSV table's rows.
    fn read_csv(
        mut self,
        rows: CsvRows,
        name: &'static str,
        manifest: &Manifest,
        maps: &MapNames<'_>,
        choices: &mut manifest::Choices,
        findings: &mut Vec<Finding>,
    ) -> Result<Table, ExportError> {
        let CsvRows {
            mut file,
            header_bytes,
        } = rows;
        let mut records = csv::Records::new(BufReader::new(&mut file), header_bytes);
        let mut bytes = Vec::new();
        loop {
            let line = records.line + 1;
            let path = &self.table.file;
            let error = |reason: &str| ExportError::new(path, Some(line), reason);
            if !records.next(&mut bytes).map_err(|e| error(&e.to_string()))? {
                break;
            }
            self.table.input_rows += 1;
            let fields = match csv::fields(&bytes) {
                Ok(fields) if fields.len() == self.field_count => fields,
                result => {
                    finding(
                        findings,
                        Severity::Error,
                        path,
                        line,
                        None,
                        result.err().unwrap_or("wrong number of cells"),
                    );
                    continue;
                }
            };
            let fields: Vec<Field<'_>> = fields.into_iter().map(Field::Csv).collect();
            self.row(name, line, &fields, manifest, maps, findings)?;
        }
        Ok(self.finish(name, manifest.row_order, choices, findings))
    }

    /// Reads one row: decodes and parses the cells the schema reads (SVD-110, SVD-111), checks the domains
    /// (SVD-112) and records its key for duplicate selection (SVD-115). `fields` follow the header's columns.
    fn row(
        &mut self,
        name: &'static str,
        line: usize,
        fields: &[Field<'_>],
        manifest: &Manifest,
        maps: &MapNames<'_>,
        findings: &mut Vec<Finding>,
    ) -> Result<(), ExportError> {
        let path = &self.table.file;
        let error = |reason: &str| ExportError::new(path, Some(line), reason);
        let mut row = Row {
            line,
            cells: Vec::with_capacity(self.indices.len()),
        };
        for (position, (column, index)) in self.table.columns.iter().zip(&self.indices).enumerate() {
            let text = match index.map(|index| fields[index].text(manifest)) {
                None => None,
                Some(Ok(text)) => text,
                // SVD-103: default of Q-892 for read text cells.
                Some(Err(_)) if column.storage == Storage::Text && !self.key_indices.contains(&position) => {
                    finding(
                        findings,
                        Severity::Warning,
                        path,
                        line,
                        Some(&column.name),
                        TEXT_DECODE_WARNING,
                    );
                    None
                }
                Some(Err(reason)) => return Err(error(&format!("column {}: {reason}", column.name))),
            };
            // SVD-102 (Q-1836, Q-1845): every text value loses its trailing spaces before any check, whatever the
            // column's type in the source, as the stock server's reads ignore a fixed-width column's padding. A
            // value ends at its first NUL, as a NUL-terminated string in a fixed field does. A value that is empty
            // after that is the empty string, not NULL.
            let text = match text {
                Some(text) if column.storage == Storage::Text => Some(without_padding(text)),
                text => text,
            };
            let value = text
                .as_deref()
                .or(column.default)
                .or_else(|| (column.storage == Storage::Text).then_some(""));
            match value.and_then(|value| column.parse(value)) {
                Some(cell) => row.cells.push(cell),
                None => finding(
                    findings,
                    Severity::Error,
                    path,
                    line,
                    Some(&column.name),
                    if value.is_none() {
                        "NULL in required numeric column".into()
                    } else {
                        format!("invalid {:?} value", column.storage)
                    },
                ),
            }
        }
        for (index, column) in &self.unread_columns {
            if !self.undecodable_columns.contains(index) && !fields[*index].decodes(manifest.encoding) {
                self.undecodable_columns.insert(*index);
                finding(
                    findings,
                    Severity::Warning,
                    path,
                    line,
                    Some(column),
                    csv::UNREAD_DECODE_WARNING,
                );
            }
        }
        if row.cells.len() != self.indices.len() {
            return Ok(());
        }
        let key: Vec<_> = self
            .key_indices
            .iter()
            .map(|&index| match row.cells[index] {
                Cell::Integer(key) => key,
                _ => unreachable!("schema key is integer"),
            })
            .collect();
        if !key.is_empty() {
            self.keys.insert(key.clone());
        }
        if !validate::domains(name, &self.table, &mut row, maps, self.ko1298, findings) {
            self.table.rejected_rows.push(row);
            return Ok(());
        }
        if !key.is_empty() {
            self.groups.entry(key).or_default().push(self.table.rows.len());
        }
        self.table.rows.push(row);
        Ok(())
    }

    /// Ends the table: MAP-492's reading of `MAGIC_TYPE3`, then duplicate selection (SVD-115).
    fn finish(
        mut self,
        name: &'static str,
        order: RowOrder,
        choices: &mut manifest::Choices,
        findings: &mut Vec<Finding>,
    ) -> Table {
        self.table.distinct_keys = self.keys.len();
        if name == "MAGIC_TYPE3" {
            let table = &mut self.table;
            let nonzero = table
                .rows
                .iter()
                .filter(|row| {
                    ["Duration", "Attribute"]
                        .iter()
                        .any(|column| table.cell(row, column) != Some(&Cell::Integer(0)))
                })
                .count();
            table.magic_type3_shifted = nonzero == 0;
            let reading = if table.magic_type3_shifted {
                "shifted"
            } else {
                "real"
            };
            finding(
                findings,
                Severity::Warning,
                &table.file,
                1,
                None,
                format!(
                    "MAP-492: {reading} reading; {nonzero} of {} valid rows before duplicate selection have nonzero Duration or Attribute",
                    table.rows.len()
                ),
            );
        }
        let groups = std::mem::take(&mut self.groups);
        self.select_duplicates(name, groups, order, choices, findings);
        self.table
    }

    fn select_duplicates(
        &mut self,
        name: &str,
        groups: BTreeMap<Vec<i32>, Vec<usize>>,
        order: RowOrder,
        choices: &mut manifest::Choices,
        findings: &mut Vec<Finding>,
    ) {
        let table = &mut self.table;
        let mut dropped = BTreeSet::new();
        for (key, indices) in groups.into_iter().filter(|(_, group)| group.len() > 1) {
            let choice_key = (name.to_owned(), key.clone());
            let mut kept = indices[0];
            if let Some(&line) = choices.get(&choice_key)
                && let Some(&index) = indices.iter().find(|&&index| table.rows[index].line == line)
            {
                kept = index;
                choices.remove(&choice_key);
            }
            let kept_row = &table.rows[kept];
            let mut differs = false;
            for index in indices.into_iter().filter(|&index| index != kept) {
                dropped.insert(index);
                let row = &table.rows[index];
                let columns: Vec<_> = table
                    .columns
                    .iter()
                    .zip(row.cells.iter().zip(&kept_row.cells))
                    .filter(|(_, (left, right))| left != right)
                    .map(|(column, _)| column.name.as_ref())
                    .collect();
                if columns.is_empty() {
                    table.identical_duplicates += 1;
                } else {
                    differs = true;
                    finding(
                        findings,
                        Severity::Warning,
                        &table.file,
                        row.line,
                        None,
                        format!(
                            "duplicate key {key:?}: kept line {}, dropped line {}; differing columns: {}",
                            kept_row.line,
                            row.line,
                            columns.join(", ")
                        ),
                    );
                }
            }
            if differs && order == RowOrder::Unknown {
                finding(
                    findings,
                    Severity::Warning,
                    &table.file,
                    kept_row.line,
                    None,
                    format!("duplicate key {key:?}: choice may differ from the stock server"),
                );
            }
        }
        for (index, row) in std::mem::take(&mut table.rows).into_iter().enumerate() {
            if dropped.contains(&index) {
                table.dropped_rows.push(row);
            } else {
                table.rows.push(row);
            }
        }
    }
}

/// Reads the `--server-choices` file, when one is named.
fn load_choices(choices: Option<&Path>) -> Result<manifest::Choices, ExportError> {
    match choices {
        Some(path) => manifest::parse_choices(&read_toml(path)?).map_err(|e| ExportError::new(path, None, e)),
        None => Ok(manifest::Choices::new()),
    }
}

/// How a server source is read (SVD-103).
#[derive(Clone, Copy, Debug, Default)]
pub struct OpenOptions {
    /// SVD-103 (MAP-560, Q-2192): read `EVENT_TRIGGER`'s four columns, for a conversion whose client has no
    /// `Quest_Helper`; otherwise the table is one of SVD-104's accepted tables, left unread.
    pub event_trigger: bool,
}

impl ServerExport {
    pub fn open(dir: &Path, choices: Option<&Path>) -> Result<Self, ExportError> {
        Self::open_with(dir, choices, &|_| false)
    }

    /// As [`ServerExport::open`], for a source that may be ko1298 (SVD-112, Q-1836): `ko1298` tells from the backup's
    /// inventory, or from nothing for a CSV export, whether it is. A ko1298 source's `K_NPCPOS` rows of ActType 4 and
    /// 104 are kept, each with a warning, to be placed as stationary spawns.
    pub fn open_with(
        dir: &Path,
        choices: Option<&Path>,
        ko1298: &dyn Fn(Option<&BackupInventory>) -> bool,
    ) -> Result<Self, ExportError> {
        Self::open_with_maps(dir, choices, ko1298, None).map(|(export, _)| export)
    }

    /// As [`ServerExport::open_with`], taking the maps its own folder lacks from `other` (SVD-145, Q-1995): a
    /// `ZONE_INFO` row whose map `other` supplies is kept, and each such row is a warning. With `other`, also returns
    /// every zone's map and where it came from; without, the export is exactly [`ServerExport::open_with`]'s.
    pub fn open_with_maps(
        dir: &Path,
        choices: Option<&Path>,
        ko1298: &dyn Fn(Option<&BackupInventory>) -> bool,
        other: Option<OtherMaps>,
    ) -> Result<(Self, Option<MapSubstitution>), ExportError> {
        Self::open_with_options(dir, choices, ko1298, other, OpenOptions::default())
    }

    /// As [`ServerExport::open_with_maps`], with `options` (SVD-103, Q-2192).
    pub fn open_with_options(
        dir: &Path,
        choices: Option<&Path>,
        ko1298: &dyn Fn(Option<&BackupInventory>) -> bool,
        other: Option<OtherMaps>,
        options: OpenOptions,
    ) -> Result<(Self, Option<MapSubstitution>), ExportError> {
        let Opened { mut export, found } =
            open_source(dir, choices, ko1298, other.as_ref(), false, options.event_trigger)?;
        let Some(other) = other else {
            return Ok((export, None));
        };
        let zone_info = &export.tables["ZONE_INFO"];
        let kept: BTreeSet<usize> = zone_info.rows.iter().map(|row| row.line).collect();
        let kept_zones: BTreeSet<u16> = found
            .iter()
            .filter(|map| kept.contains(&map.line))
            .map(|map| map.zone)
            .collect();
        // Every zone's map: the kept rows', and a zone none of whose rows has a map (its rows are SVD-112 errors).
        let mut zones: Vec<ZoneMap> = found
            .into_iter()
            .filter(|map| {
                kept.contains(&map.line) || map.source == MapSource::None && !kept_zones.contains(&map.zone)
            })
            .collect();
        zones.sort_by_key(|map| (map.zone, map.line));
        for map in &zones {
            let slash = |file: &Option<PathBuf>| file.as_deref().map(crate::paths::slash).unwrap_or_default();
            // Q-1997: the event script taken with the map.
            let taken = match &map.events {
                Some(_) => format!("map {} and events {}", slash(&map.file), slash(&map.events)),
                None => format!("map {}", slash(&map.file)),
            };
            let reason = match map.source {
                MapSource::Own => continue,
                MapSource::OtherByName => {
                    format!("SVD-145: {taken} taken from the other server source by name")
                }
                MapSource::OtherByZone => format!(
                    "SVD-145: {taken} taken from the other server source, whose ZONE_INFO gives the map for zone {}",
                    map.zone
                ),
                MapSource::None => match other.zone_map(map.zone).and_then(|name| other.file(name)) {
                    Some(file) => format!(
                        "SVD-145: the other server source's map for zone {}, {}, not taken: this source has a \
                         different map of that name",
                        map.zone,
                        crate::paths::slash(file)
                    ),
                    None => continue,
                },
            };
            finding(
                &mut export.findings,
                Severity::Warning,
                &zone_info.file,
                map.line,
                Some("strZoneName"),
                reason,
            );
        }
        Ok((export, Some(MapSubstitution { other, zones })))
    }
}

/// A source as [`open_source`] read it, with the `ZONE_INFO` rows' maps it recorded (SVD-145).
struct Opened {
    export: ServerExport,
    found: Vec<ZoneMap>,
}

/// SVD-140 (Q-2163): the folder a server source's files are read from: the source itself, or the folder of the `.bak`
/// file named as the source.
pub fn source_folder(source: &Path) -> PathBuf {
    classify::source_folder(source).0
}

/// Opens a server source (SVD-100, SVD-140). `other`: the source to take missing maps from (SVD-145).
/// `only_zone_info`: read `ZONE_INFO` alone, opening and decoding no other table (SVD-145's other source).
fn open_source(
    dir: &Path,
    choices: Option<&Path>,
    ko1298: &dyn Fn(Option<&BackupInventory>) -> bool,
    other: Option<&OtherMaps>,
    only_zone_info: bool,
    event_trigger: bool,
) -> Result<Opened, ExportError> {
    // SVD-140 (Q-2163): a `.bak` file named as the source is read from its folder.
    let (folder, named) = classify::source_folder(dir);
    let dir = folder.as_path();
    let files = classify::classify(dir, named.as_deref(), event_trigger)?;
    let from_backup = !files.backups.is_empty();
    let manifest = match files.manifest.as_deref() {
        Some(path) => {
            let bytes = read_toml(&dir.join(path))?;
            if from_backup {
                Manifest::parse_for_backup(&bytes)
            } else {
                Manifest::parse(&bytes)
            }
            .map_err(|e| ExportError::new(path, None, e))?
        }
        // SVD-140: beside a backup the manifest is optional.
        None if from_backup => Manifest::backup_default(),
        None => {
            return Err(ExportError::new(
                Path::new("export.toml"),
                None,
                "missing manifest",
            ));
        }
    };
    let maps = MapNames {
        own: map_index(&files.maps),
        other,
        found: Default::default(),
    };
    let mut findings = Vec::new();
    let (mut tables, accepted_not_read, backup, selections) = if from_backup {
        let read = backup::read(
            dir,
            &files.backups,
            &manifest,
            &maps,
            choices,
            ko1298,
            only_zone_info,
            event_trigger,
            &mut findings,
        )?;
        (
            read.tables,
            read.accepted_not_read,
            Some(read.inventory),
            read.selections,
        )
    } else {
        let (tables, selections) = read_csv_tables(
            dir,
            &files,
            &manifest,
            &maps,
            choices,
            ko1298(None),
            only_zone_info,
            &mut findings,
        )?;
        (tables, files.unread.clone(), None, selections)
    };
    if let Some(((table, key), line)) = selections.first_key_value() {
        return Err(ExportError::new(
            choices.expect("choices supplied"),
            None,
            format!("{table} key {key:?} line {line} names no duplicate"),
        ));
    }
    if !only_zone_info {
        validate::references(&mut tables, &mut findings);
    }
    let mut found_maps = maps.found.into_inner();
    // SVD-146: with its own `quests/` scripts, a source takes no script with a map from the other source.
    if !files.quests.is_empty() {
        for map in &mut found_maps {
            map.events = None;
        }
    }
    Ok(Opened {
        export: ServerExport {
            manifest,
            tables,
            maps: files.maps,
            quests: files.quests,
            accepted_not_read,
            unknown_files: files.unknown,
            findings,
            backup,
        },
        found: found_maps,
    })
}

type ReadTables = (BTreeMap<&'static str, Table>, manifest::Choices);

/// Reads the CSV tables of an export folder (SVD-100).
#[allow(clippy::too_many_arguments)]
fn read_csv_tables(
    dir: &Path,
    files: &classify::Files,
    manifest: &Manifest,
    maps: &MapNames<'_>,
    choices: Option<&Path>,
    ko1298: bool,
    only_zone_info: bool,
    findings: &mut Vec<Finding>,
) -> Result<ReadTables, ExportError> {
    let mut headers = BTreeMap::new();
    for schema in TABLES
        .iter()
        .filter(|schema| !only_zone_info || schema.name == "ZONE_INFO")
        .filter(|schema| !schema::left_out(schema.name, files.event_trigger))
    {
        if let Some(path) = files.tables.get(schema.name) {
            headers.insert(
                schema.name,
                Input::open(dir, path, schema, manifest.encoding, findings)?,
            );
        } else {
            let path = PathBuf::from(format!("{}.csv", schema.name));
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
        }
    }
    for path in files.unread.values().filter(|_| !only_zone_info) {
        finding(
            findings,
            Severity::Warning,
            path,
            1,
            None,
            "accepted table left unread",
        );
    }
    let mut selections = load_choices(choices)?;
    let mut tables = BTreeMap::new();
    for (name, (mut input, rows)) in headers {
        input.ko1298 = ko1298;
        tables.insert(
            name,
            input.read_csv(rows, name, manifest, maps, &mut selections, findings)?,
        );
    }
    Ok((tables, selections))
}
