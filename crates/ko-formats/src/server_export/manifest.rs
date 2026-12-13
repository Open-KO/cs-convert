use std::collections::BTreeMap;

use encoding_rs::{EUC_KR, UTF_8, WINDOWS_1252};
use toml::{Table, Value};

use super::MAX_FILE_BYTES;

#[derive(Clone, Copy, Debug, Default, Eq, PartialEq)]
pub enum Encoding {
    #[default]
    Utf8,
    Cp949,
    Windows1252,
}

impl Encoding {
    pub(super) fn decode(self, bytes: &[u8]) -> Option<std::borrow::Cow<'_, str>> {
        let encoding = match self {
            Self::Utf8 => UTF_8,
            Self::Cp949 => EUC_KR,
            Self::Windows1252 => {
                // encoding_rs follows WHATWG and maps these unassigned code-page bytes to controls.
                if bytes
                    .iter()
                    .any(|byte| matches!(byte, 0x81 | 0x8d | 0x8f | 0x90 | 0x9d))
                {
                    return None;
                }
                WINDOWS_1252
            }
        };
        encoding.decode_without_bom_handling_and_without_replacement(bytes)
    }
}

#[derive(Clone, Copy, Debug, Default, Eq, PartialEq)]
pub enum RowOrder {
    Database,
    #[default]
    Unknown,
}

/// SVD-101 (Q-1549): the stock server's settings-file TIMER section (51r §4.2), copied into the manifest by hand.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub struct Timer {
    pub year: u32,
    /// 0 to 12 (51r §4.2: after month 12 the year goes up).
    pub month: u8,
    /// 0 to 30 (51r §4.2: months have 30 days).
    pub date: u8,
    /// 0 to 23.
    pub hour: u8,
    pub weather: i32,
}

impl Timer {
    fn parse(value: Value) -> Result<Self, String> {
        let Value::Table(mut table) = value else {
            return Err("timer must be a table".into());
        };
        let mut integer = |key: &str, max: i64| match table.remove(key) {
            Some(Value::Integer(value)) if (0..=max).contains(&value) => Ok(value),
            Some(Value::Integer(_)) => Err(format!("timer.{key} must be from 0 to {max}")),
            Some(_) => Err(format!("timer.{key} must be an integer")),
            None => Err(format!("timer requires {key}")),
        };
        let year = integer("year", i64::from(u32::MAX))? as u32;
        let month = integer("month", 12)? as u8;
        let date = integer("date", 30)? as u8;
        let hour = integer("hour", 23)? as u8;
        let weather = match table.remove("weather") {
            Some(Value::Integer(value)) => i32::try_from(value).map_err(|_| "timer.weather outside int32")?,
            Some(_) => return Err("timer.weather must be an integer".into()),
            None => return Err("timer requires weather".into()),
        };
        if let Some(key) = table.keys().next() {
            return Err(format!("unknown key timer.{key}"));
        }
        Ok(Self {
            year,
            month,
            date,
            hour,
            weather,
        })
    }
}

#[derive(Debug, Default, Eq, PartialEq)]
pub struct Manifest {
    pub encoding: Encoding,
    pub null: String,
    pub row_order: RowOrder,
    pub exported: Option<String>,
    /// SVD-101 (Q-1549): absent unless the manifest has a `timer` table.
    pub timer: Option<Timer>,
}

impl Manifest {
    pub const FORMAT: i64 = 1;

    pub fn parse(bytes: &[u8]) -> Result<Self, String> {
        Self::parse_with(bytes, Encoding::Utf8, RowOrder::Unknown)
    }

    /// SVD-140: the manifest beside a backup, whose `encoding` defaults to `cp949` and `row_order` to `database`.
    pub fn parse_for_backup(bytes: &[u8]) -> Result<Self, String> {
        Self::parse_with(bytes, Encoding::Cp949, RowOrder::Database)
    }

    /// SVD-140: the manifest of a backup folder without `export.toml`.
    pub fn backup_default() -> Self {
        Self {
            encoding: Encoding::Cp949,
            row_order: RowOrder::Database,
            ..Self::default()
        }
    }

    fn parse_with(bytes: &[u8], encoding: Encoding, row_order: RowOrder) -> Result<Self, String> {
        let (default_encoding, default_order) = (encoding, row_order);
        let mut table = parse_toml(bytes)?;
        if table.remove("format") != Some(Value::Integer(Self::FORMAT)) {
            return Err("format must be the integer 1".into());
        }
        let encoding = match string(&mut table, "encoding")?.as_deref() {
            None => default_encoding,
            Some("utf-8") => Encoding::Utf8,
            Some("cp949") => Encoding::Cp949,
            Some("windows-1252") => Encoding::Windows1252,
            _ => return Err("encoding must be utf-8, cp949 or windows-1252".into()),
        };
        let row_order = match string(&mut table, "row_order")?.as_deref() {
            None => default_order,
            Some("unknown") => RowOrder::Unknown,
            Some("database") => RowOrder::Database,
            _ => return Err("row_order must be database or unknown".into()),
        };
        let null = string(&mut table, "null")?.unwrap_or_default();
        let exported = string(&mut table, "exported")?;
        let timer = table.remove("timer").map(Timer::parse).transpose()?;
        no_unknown_keys(&table)?;
        Ok(Self {
            encoding,
            null,
            row_order,
            exported,
            timer,
        })
    }
}

pub(super) fn parse_toml(bytes: &[u8]) -> Result<Table, String> {
    if bytes.len() as u64 > MAX_FILE_BYTES {
        return Err("file exceeds 1 GiB".into());
    }
    let source = std::str::from_utf8(bytes).map_err(|_| "TOML must be UTF-8")?;
    source.parse::<Table>().map_err(|error| {
        // The source excerpt can be arbitrarily long and need not be part of a finding.
        error.message().to_string()
    })
}

pub(super) fn string(table: &mut Table, key: &str) -> Result<Option<String>, String> {
    match table.remove(key) {
        None => Ok(None),
        Some(Value::String(value)) => Ok(Some(value)),
        Some(_) => Err(format!("{key} must be a string")),
    }
}

pub(super) fn no_unknown_keys(table: &Table) -> Result<(), String> {
    if let Some(key) = table.keys().next() {
        return Err(format!("unknown key {key}"));
    }
    Ok(())
}

pub(super) type Choices = BTreeMap<(String, Vec<i32>), usize>;

pub(super) fn parse_choices(bytes: &[u8]) -> Result<Choices, String> {
    let mut root = parse_toml(bytes)?;
    let entries = root.remove("choices");
    no_unknown_keys(&root)?;
    let Some(entries) = entries else {
        return Ok(Choices::new());
    };
    let Value::Array(entries) = entries else {
        return Err("choices must be an array of tables".into());
    };
    let mut choices = Choices::new();
    for entry in entries {
        let Value::Table(mut entry) = entry else {
            return Err("each choice must be a table".into());
        };
        let table = string(&mut entry, "table")?.ok_or("choice requires table")?;
        let key = match entry.remove("key") {
            Some(Value::Integer(key)) => vec![i32::try_from(key).map_err(|_| "key outside int32")?],
            Some(Value::Array(parts)) if parts.len() == 2 => parts
                .iter()
                .map(|part| {
                    part.as_integer()
                        .and_then(|key| i32::try_from(key).ok())
                        .ok_or("key outside int32")
                })
                .collect::<Result<_, _>>()?,
            _ => return Err("choice requires an integer key or a pair of integer keys".into()),
        };
        let line = entry
            .remove("line")
            .and_then(|line| line.as_integer())
            .and_then(|line| usize::try_from(line).ok())
            .filter(|line| *line >= 2)
            .ok_or("choice requires an integer line of at least 2")?;
        no_unknown_keys(&entry)?;
        if choices.insert((table.to_ascii_uppercase(), key), line).is_some() {
            return Err("multiple choices for the same table and key".into());
        }
    }
    Ok(choices)
}
