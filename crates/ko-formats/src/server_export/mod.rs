//! Read-only reader for stock server game-data exports.

mod classify;
mod csv;
mod manifest;
mod rates;
mod schema;
mod validate;

#[cfg(test)]
mod tests;

use std::collections::{BTreeMap, BTreeSet};
use std::fmt;
use std::fs::File;
use std::io::{BufReader, Read};
use std::path::{Path, PathBuf};

pub use csv::{check_csv, check_csv_cells};
pub use manifest::{Encoding, Manifest, RowOrder, Timer};
pub use rates::{MAX_RATE_ENTRIES, MAX_RATES_BYTES, RateTable, Rates};
pub use schema::{Column, Storage};
use schema::{Schema, TABLES};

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
    pub accepted_not_read: BTreeMap<&'static str, PathBuf>,
    pub findings: Vec<Finding>,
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

struct Input {
    table: Table,
    file: File,
    header_bytes: usize,
    field_count: usize,
    unread_columns: Vec<(usize, String)>,
    indices: Vec<Option<usize>>,
    key_indices: Vec<usize>,
}

const TEXT_DECODE_WARNING: &str =
    "cannot decode CSV text cell in the declared encoding; using absent-value default";

impl Input {
    fn open(
        root: &Path,
        path: &Path,
        schema: &Schema,
        encoding: Encoding,
        findings: &mut Vec<Finding>,
    ) -> Result<Self, ExportError> {
        let error = |reason: &str| ExportError::new(path, Some(1), reason);
        let mut file = File::open(root.join(path)).map_err(|e| ExportError::new(path, None, e))?;
        let bytes = csv::header(&mut file).map_err(|e| ExportError::new(path, Some(1), e))?;
        let fields = csv::header_fields(&bytes, encoding).map_err(error)?;
        let mut names = BTreeMap::new();
        let mut unread_columns = Vec::new();
        let mut decoded = Vec::with_capacity(fields.len());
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
            if forbidden(&name) {
                return Err(error(&format!("forbidden column {name}")));
            }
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
            unread_columns.push((index, name.to_string()));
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
            },
            file,
            header_bytes: bytes.len() + 1,
            field_count: fields.len(),
            unread_columns,
            indices,
            key_indices,
        })
    }

    fn read(
        mut self,
        name: &'static str,
        manifest: &Manifest,
        maps: &BTreeSet<String>,
        choices: &mut manifest::Choices,
        findings: &mut Vec<Finding>,
    ) -> Result<Table, ExportError> {
        let mut records = csv::Records::new(BufReader::new(&mut self.file), self.header_bytes);
        let mut bytes = Vec::new();
        let mut groups = BTreeMap::<Vec<i32>, Vec<usize>>::new();
        let mut keys = BTreeSet::new();
        let mut undecodable_columns = BTreeSet::new();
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
            let mut row = Row {
                line,
                cells: Vec::with_capacity(self.indices.len()),
            };
            for (position, (column, index)) in self.table.columns.iter().zip(&self.indices).enumerate() {
                let raw = match index
                    .map(|index| csv::decode(&fields[index], manifest.encoding))
                    .transpose()
                {
                    Ok(raw) => raw,
                    // SVD-103: default of Q-892 for read text cells.
                    Err(_) if column.storage == Storage::Text && !self.key_indices.contains(&position) => {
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
                    Err(reason) => return Err(error(&format!("column {}: {reason}", column.name))),
                };
                let value = raw
                    .as_deref()
                    .filter(|&raw| raw != manifest.null)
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
                if !undecodable_columns.contains(index)
                    && csv::decode(&fields[*index], manifest.encoding).is_err()
                {
                    undecodable_columns.insert(*index);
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
                continue;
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
                keys.insert(key.clone());
            }
            if !validate::domains(name, &self.table, &mut row, maps, findings) {
                continue;
            }
            if !key.is_empty() {
                groups.entry(key).or_default().push(self.table.rows.len());
            }
            self.table.rows.push(row);
        }
        self.table.distinct_keys = keys.len();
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
        self.select_duplicates(name, groups, manifest.row_order, choices, findings);
        Ok(self.table)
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

impl ServerExport {
    pub fn open(dir: &Path, choices: Option<&Path>) -> Result<Self, ExportError> {
        let files = classify::classify(dir)?;
        let manifest_path = files
            .manifest
            .as_deref()
            .ok_or_else(|| ExportError::new(Path::new("export.toml"), None, "missing manifest"))?;
        let manifest = Manifest::parse(&read_toml(&dir.join(manifest_path))?)
            .map_err(|e| ExportError::new(manifest_path, None, e))?;
        let mut findings = Vec::new();
        let mut headers = BTreeMap::new();
        for schema in TABLES {
            if let Some(path) = files.tables.get(schema.name) {
                headers.insert(
                    schema.name,
                    Input::open(dir, path, schema, manifest.encoding, &mut findings)?,
                );
            } else {
                let path = PathBuf::from(format!("{}.csv", schema.name));
                if schema.required {
                    return Err(ExportError::new(&path, None, "missing required table"));
                }
                finding(
                    &mut findings,
                    Severity::Warning,
                    &path,
                    1,
                    None,
                    schema::optional_table_absence(schema.name),
                );
            }
        }
        for path in files.unread.values() {
            finding(
                &mut findings,
                Severity::Warning,
                path,
                1,
                None,
                "accepted table left unread",
            );
        }
        let mut selections = match choices {
            Some(path) => {
                manifest::parse_choices(&read_toml(path)?).map_err(|e| ExportError::new(path, None, e))?
            }
            None => manifest::Choices::new(),
        };
        let maps = files
            .maps
            .iter()
            .filter_map(|path| path.to_str())
            .map(|path| path[5..].to_ascii_lowercase())
            .collect();
        let mut tables = BTreeMap::new();
        for (name, input) in headers {
            tables.insert(
                name,
                input.read(name, &manifest, &maps, &mut selections, &mut findings)?,
            );
        }
        if let Some(((table, key), line)) = selections.first_key_value() {
            return Err(ExportError::new(
                choices.expect("choices supplied"),
                None,
                format!("{table} key {key:?} line {line} names no duplicate"),
            ));
        }
        validate::references(&mut tables, &mut findings);
        Ok(Self {
            manifest,
            tables,
            maps: files.maps,
            accepted_not_read: files.unread,
            findings,
        })
    }
}
