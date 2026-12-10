//! SVD-117 (Q-1332): the realm owner's rates override file.

use std::{collections::BTreeMap, fs::File, io::Read, path::Path};

use toml::Value;

use super::{
    Cell, ExportError, ServerExport,
    manifest::{no_unknown_keys, parse_toml, string},
};

/// Largest accepted rates file. 65,536 entries of the longest legal form fit well inside it.
pub const MAX_RATES_BYTES: u64 = 16 << 20;
/// SVD-117: at most 65,536 `experience` entries.
pub const MAX_RATE_ENTRIES: usize = 65_536;
const MAX_VALUE: i64 = i32::MAX as i64;

/// The template table an SVD-117 entry names.
#[derive(Clone, Copy, Debug, Eq, Ord, PartialEq, PartialOrd)]
pub enum RateTable {
    Monster,
    Npc,
}

impl RateTable {
    pub fn name(self) -> &'static str {
        match self {
            Self::Monster => "K_MONSTER",
            Self::Npc => "K_NPC",
        }
    }

    fn parse(name: &str) -> Option<Self> {
        match name {
            "K_MONSTER" => Some(Self::Monster),
            "K_NPC" => Some(Self::Npc),
            _ => None,
        }
    }
}

/// SVD-117: experience values keyed by (table, `sSid`).
#[derive(Debug, Default, Eq, PartialEq)]
pub struct Rates {
    pub experience: BTreeMap<(RateTable, i32), u32>,
}

impl Rates {
    pub const FORMAT: i64 = 1;

    /// Parse a rates file. Keys are checked against the export by [`ServerExport::read_rates`].
    pub fn parse(bytes: &[u8]) -> Result<Self, String> {
        if bytes.len() as u64 > MAX_RATES_BYTES {
            return Err("rates file exceeds 16 MiB".into());
        }
        let mut root = parse_toml(bytes)?;
        if root.remove("format") != Some(Value::Integer(Self::FORMAT)) {
            return Err("format must be the integer 1".into());
        }
        let entries = root.remove("experience");
        no_unknown_keys(&root)?;
        let entries = match entries {
            None => Vec::new(),
            Some(Value::Array(entries)) => entries,
            Some(_) => return Err("experience must be an array of tables".into()),
        };
        if entries.len() > MAX_RATE_ENTRIES {
            return Err(format!(
                "experience has {} entries; at most {MAX_RATE_ENTRIES} are allowed",
                entries.len()
            ));
        }
        let mut experience = BTreeMap::new();
        for entry in entries {
            let Value::Table(mut entry) = entry else {
                return Err("each experience entry must be a table".into());
            };
            let table = string(&mut entry, "table")?.ok_or("experience entry requires table")?;
            let table = RateTable::parse(&table).ok_or("table must be \"K_MONSTER\" or \"K_NPC\"")?;
            let key = match entry.remove("key") {
                Some(Value::Integer(key)) => i32::try_from(key).map_err(|_| "key outside int32")?,
                _ => return Err("experience entry requires an integer key".into()),
            };
            let value = match entry.remove("value") {
                Some(Value::Integer(value)) if (0..=MAX_VALUE).contains(&value) => {
                    u32::try_from(value).expect("checked range")
                }
                _ => return Err("experience entry requires an integer value from 0 to 2147483647".into()),
            };
            no_unknown_keys(&entry)?;
            if experience.insert((table, key), value).is_some() {
                return Err(format!(
                    "{} key {key}: a second entry for the same table and key",
                    table.name()
                ));
            }
        }
        Ok(Self { experience })
    }

    pub fn experience(&self, table: RateTable, key: i32) -> Option<u32> {
        self.experience.get(&(table, key)).copied()
    }
}

impl ServerExport {
    /// SVD-117: read the rates file and check that every entry names a template of its table.
    pub fn read_rates(&self, path: &Path) -> Result<Rates, ExportError> {
        let file = File::open(path).map_err(|e| ExportError::new(path, None, e))?;
        let mut bytes = Vec::new();
        file.take(MAX_RATES_BYTES + 1)
            .read_to_end(&mut bytes)
            .map_err(|e| ExportError::new(path, None, e))?;
        let rates = Rates::parse(&bytes).map_err(|e| ExportError::new(path, None, e))?;
        for &(table, key) in rates.experience.keys() {
            let present = self.tables.get(table.name()).is_some_and(|rows| {
                rows.rows
                    .iter()
                    .any(|row| rows.cell(row, "sSid") == Some(&Cell::Integer(key)))
            });
            if !present {
                return Err(ExportError::new(
                    path,
                    None,
                    format!("{} key {key} is not in its table", table.name()),
                ));
            }
        }
        Ok(rates)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn svd_117_parses_entries_of_both_tables() {
        let rates = Rates::parse(
            b"format = 1\nexperience = [\n  { table = 'K_MONSTER', key = 100, value = 725 },\n  { table = 'K_NPC', key = 100, value = 0 },\n  { table = 'K_NPC', key = 7, value = 2147483647 },\n]\n",
        )
        .unwrap();
        assert_eq!(rates.experience(RateTable::Monster, 100), Some(725));
        assert_eq!(rates.experience(RateTable::Npc, 100), Some(0));
        assert_eq!(rates.experience(RateTable::Npc, 7), Some(2_147_483_647));
        assert_eq!(rates.experience(RateTable::Monster, 7), None);
        assert_eq!(Rates::parse(b"format = 1\n").unwrap(), Rates::default());
    }

    #[test]
    fn svd_117_refuses_invalid_files() {
        for (source, reason) in [
            ("", "format must be the integer 1"),
            ("format = 2", "format must be the integer 1"),
            ("format = 1\nrates = []", "unknown key rates"),
            (
                "format = 1\nexperience = 3",
                "experience must be an array of tables",
            ),
            (
                "format = 1\nexperience = [3]",
                "each experience entry must be a table",
            ),
            (
                "format = 1\nexperience = [{ key = 1, value = 1 }]",
                "experience entry requires table",
            ),
            (
                "format = 1\nexperience = [{ table = 'ITEM', key = 1, value = 1 }]",
                "table must be \"K_MONSTER\" or \"K_NPC\"",
            ),
            (
                "format = 1\nexperience = [{ table = 'k_monster', key = 1, value = 1 }]",
                "table must be \"K_MONSTER\" or \"K_NPC\"",
            ),
            (
                "format = 1\nexperience = [{ table = 'K_NPC', key = '1', value = 1 }]",
                "experience entry requires an integer key",
            ),
            (
                "format = 1\nexperience = [{ table = 'K_NPC', key = 2147483648, value = 1 }]",
                "key outside int32",
            ),
            (
                "format = 1\nexperience = [{ table = 'K_NPC', key = 1, value = -1 }]",
                "experience entry requires an integer value from 0 to 2147483647",
            ),
            (
                "format = 1\nexperience = [{ table = 'K_NPC', key = 1, value = 2147483648 }]",
                "experience entry requires an integer value from 0 to 2147483647",
            ),
            (
                "format = 1\nexperience = [{ table = 'K_NPC', key = 1, value = 1.5 }]",
                "experience entry requires an integer value from 0 to 2147483647",
            ),
            (
                "format = 1\nexperience = [{ table = 'K_NPC', key = 1, value = 1, line = 2 }]",
                "unknown key line",
            ),
            (
                "format = 1\nexperience = [{ table = 'K_NPC', key = 1, value = 1 }, { table = 'K_NPC', key = 1, value = 2 }]",
                "K_NPC key 1: a second entry for the same table and key",
            ),
        ] {
            assert_eq!(Rates::parse(source.as_bytes()).unwrap_err(), reason, "{source}");
        }
        // The same key in the other table is a separate template.
        assert!(
            Rates::parse(
                b"format = 1\nexperience = [{ table = 'K_NPC', key = 1, value = 1 }, { table = 'K_MONSTER', key = 1, value = 2 }]"
            )
            .is_ok()
        );
    }

    #[test]
    fn svd_117_bounds_entries_and_size_and_refuses_truncated_input() {
        let entry = "{ table = 'K_NPC', key = 1, value = 1 },\n";
        let mut source = String::from("format = 1\nexperience = [\n");
        for key in 0..=MAX_RATE_ENTRIES {
            source.push_str(&entry.replace("key = 1", &format!("key = {key}")));
        }
        source.push(']');
        assert_eq!(
            Rates::parse(source.as_bytes()).unwrap_err(),
            "experience has 65537 entries; at most 65536 are allowed"
        );
        let oversized = vec![b' '; MAX_RATES_BYTES as usize + 1];
        assert_eq!(Rates::parse(&oversized).unwrap_err(), "rates file exceeds 16 MiB");
        let valid = b"format = 1\nexperience = [{ table = 'K_NPC', key = 1, value = 1 }]\n";
        for end in 0..valid.len() - 1 {
            let truncated = Rates::parse(&valid[..end]);
            assert!(
                truncated.is_err() || truncated == Ok(Rates::default()),
                "{}",
                String::from_utf8_lossy(&valid[..end])
            );
        }
        assert!(Rates::parse(b"format = 1\n\xff").is_err());
    }
}
