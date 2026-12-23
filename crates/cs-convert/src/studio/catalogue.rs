//! CONV-053: one catalogue of every source's files and tables. Identical files (same SHA-256) are one entry with
//! every place they were found.

use std::collections::BTreeMap;

use serde::Serialize;

use super::{
    check,
    record::{EntryKind, Status, StatusKind},
    scan::SourceScan,
    source::Version,
};

/// Where an entry was found.
#[derive(Clone, Debug, PartialEq, Eq, Serialize)]
pub struct Location {
    pub source: String,
    /// The file's path in the source; for a backup's table, `<backup path>#<table>`.
    pub path: String,
    /// The source's version (CONV-052).
    pub era: Version,
}

/// One catalogue entry.
#[derive(Clone, Debug, PartialEq, Serialize)]
pub struct Entry {
    /// The file's path, or a server table's name.
    pub name: String,
    pub kind: EntryKind,
    /// The stock format, as the converter names it.
    pub format: String,
    /// The CS asset ID it converts to, where it converts to one asset of its own (MAP-001, CONV-020).
    pub cs_id: Option<String>,
    pub status: Status,
    pub sha256: Option<String>,
    pub size: u64,
    pub locations: Vec<Location>,
}

impl Entry {
    pub fn in_source(&self, source: &str) -> bool {
        self.locations.iter().any(|location| location.source == source)
    }
}

/// A filter of the index view; every field given must match.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Filter {
    pub kind: Option<EntryKind>,
    pub source: Option<String>,
    pub status: Option<StatusKind>,
    /// Part of the name, a path or the CS ID, in any letter case.
    pub text: Option<String>,
}

/// The catalogue of all scanned sources.
#[derive(Clone, Debug, Default, PartialEq, Serialize)]
pub struct Index {
    entries: Vec<Entry>,
}

impl Index {
    /// Builds the catalogue in source order, then path order.
    pub fn build<'a>(scans: impl IntoIterator<Item = &'a SourceScan>) -> Self {
        let mut entries: Vec<Entry> = Vec::new();
        let mut by_hash: BTreeMap<String, usize> = BTreeMap::new();
        for scan in scans {
            let location = |path: String| Location {
                source: scan.source.id.clone(),
                path,
                era: scan.version,
            };
            for file in &scan.files {
                if let Some(hash) = &file.sha256
                    && let Some(&index) = by_hash.get(hash)
                {
                    let entry = &mut entries[index];
                    entry.locations.push(location(file.path.clone()));
                    // A copy something refers to makes the entry referenced (CONV-052).
                    if entry.status.is_not_referenced() && file.status == Status::Understood {
                        entry.status = Status::Understood;
                    }
                } else {
                    if let Some(hash) = &file.sha256 {
                        by_hash.insert(hash.clone(), entries.len());
                    }
                    entries.push(Entry {
                        name: file
                            .csv_table()
                            .map_or_else(|| file.path.clone(), str::to_uppercase),
                        kind: file.kind,
                        format: file.format.clone(),
                        cs_id: check::cs_id(&file.format, &file.path),
                        status: file.status.clone(),
                        sha256: file.sha256.clone(),
                        size: file.size,
                        locations: vec![location(file.path.clone())],
                    });
                }
                // SVD-142: a backup's tables, by name from its catalog; none of their records is read here.
                for table in &file.tables {
                    entries.push(Entry {
                        name: table.name.clone(),
                        kind: EntryKind::ServerTable,
                        format: "backup table".into(),
                        cs_id: None,
                        status: table.status.clone(),
                        sha256: None,
                        size: 0,
                        locations: vec![location(format!("{}#{}", file.path, table.name))],
                    });
                }
            }
        }
        Self { entries }
    }

    pub fn entries(&self) -> &[Entry] {
        &self.entries
    }

    pub fn filter(&self, filter: &Filter) -> Vec<&Entry> {
        self.positions(filter)
            .into_iter()
            .map(|position| &self.entries[position])
            .collect()
    }

    /// The positions in [`Self::entries`] of the entries `filter` keeps.
    pub fn positions(&self, filter: &Filter) -> Vec<usize> {
        let text = filter.text.as_deref().map(str::to_lowercase);
        self.entries
            .iter()
            .enumerate()
            .filter(|(_, entry)| filter.kind.is_none_or(|kind| entry.kind == kind))
            .filter(|(_, entry)| filter.status.is_none_or(|status| entry.status.kind() == status))
            .filter(|(_, entry)| {
                filter
                    .source
                    .as_deref()
                    .is_none_or(|source| entry.in_source(source))
            })
            .filter(|(_, entry)| text.as_deref().is_none_or(|text| matches_text(entry, text)))
            .map(|(position, _)| position)
            .collect()
    }

    /// Entries whose name, a path or CS ID holds `text`, in any letter case.
    pub fn search(&self, text: &str) -> Vec<&Entry> {
        self.filter(&Filter {
            text: Some(text.to_owned()),
            ..Filter::default()
        })
    }
}

fn matches_text(entry: &Entry, text: &str) -> bool {
    entry.name.to_lowercase().contains(text)
        || entry.cs_id.as_deref().is_some_and(|id| id.contains(text))
        || entry
            .locations
            .iter()
            .any(|location| location.path.to_lowercase().contains(text))
}
