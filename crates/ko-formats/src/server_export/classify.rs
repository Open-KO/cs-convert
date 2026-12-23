use std::collections::BTreeMap;
use std::fs;
use std::path::{Path, PathBuf};

use super::{ExportError, MAX_FILE_BYTES, schema::TABLES};

const ACCEPTED: &[&str] = &[
    "K_WARPINFO",
    "K_OBJECTEVENT",
    "ITEMUP_PROBABILITY",
    "MAKE_ITEM",
    "ITEM_GROUP",
    "K_NPC_ITEM",
    "KNIGHTS_CAPE",
    "EVENT_TRIGGER",
    "SERVER_RESOURCE",
    "MAGIC_TYPE6",
    "MAGIC_TYPE7",
    "MAGIC_TYPE9",
];

#[derive(Default)]
pub(super) struct Files {
    pub manifest: Option<PathBuf>,
    pub tables: BTreeMap<&'static str, PathBuf>,
    pub maps: Vec<PathBuf>,
    /// SVD-146: the zone event scripts kept apart from the maps (`quests/<zone number>.evt`).
    pub quests: Vec<PathBuf>,
    pub unread: BTreeMap<&'static str, PathBuf>,
    /// SVD-140: database backups (`.bak` files at the top of the folder), sorted.
    pub backups: Vec<PathBuf>,
    /// SVD-105(2) (Q-2163): the files on none of the lists (symbolic links among them), sorted; never opened.
    pub unknown: Vec<PathBuf>,
    /// SVD-103 (Q-2192): whether `EVENT_TRIGGER` is read as a table rather than left unread.
    pub event_trigger: bool,
}

/// SVD-140 (Q-2163): the folder a server source's files are read from, and the backup it names when the source is a
/// `.bak` file itself rather than a folder.
pub(super) fn source_folder(source: &Path) -> (PathBuf, Option<PathBuf>) {
    let named = source.is_file()
        && source
            .extension()
            .is_some_and(|extension| extension.eq_ignore_ascii_case("bak"));
    match (named, source.parent(), source.file_name()) {
        (true, Some(parent), Some(name)) => (parent.to_owned(), Some(PathBuf::from(name))),
        _ => (source.to_owned(), None),
    }
}

/// SVD-105 (Q-2217): whether `path` names a checksum list (`SHA256SUMS`, `MD5SUMS`, `*.sha256`, `*.md5`, `*.sfv`),
/// which is not part of the export: listed unused and never opened.
pub fn is_checksum_list(path: &Path) -> bool {
    let Some(name) = path.file_name().and_then(|name| name.to_str()) else {
        return false;
    };
    let name = name.to_ascii_uppercase();
    matches!(name.as_str(), "SHA256SUMS" | "MD5SUMS")
        || [".SHA256", ".MD5", ".SFV"]
            .iter()
            .any(|extension| name.ends_with(extension))
}

/// The SVD-104 tables: accepted, never read from CSV.
pub(super) fn is_accepted(name: &str) -> bool {
    ACCEPTED.iter().any(|table| table.eq_ignore_ascii_case(name))
}

/// The SVD-104 table name as the list spells it.
pub(super) fn accepted_name(name: &str) -> Option<&'static str> {
    ACCEPTED
        .iter()
        .copied()
        .find(|table| table.eq_ignore_ascii_case(name))
}

/// Classifies every file of the folder `root` (SVD-105). With `named`, the source is that backup file of the folder
/// (SVD-140, Q-2163): only it, `maps/` (with `quests/`, SVD-146) and `export.toml` are taken, and the folder's other
/// files are unread and unlisted.
pub(super) fn classify(root: &Path, named: Option<&Path>, event_trigger: bool) -> Result<Files, ExportError> {
    let mut pending = vec![PathBuf::new()];
    let mut entries = Vec::new();
    // Symbolic links are never followed (as the client index skips them): each is listed as unknown.
    // SVD-140: the server data is a folder (the CSV export, or a backup with its maps), or a backup file itself.
    if !root.is_dir() {
        let reason = if root.exists() {
            "not a folder or a database backup (.bak): give the folder that holds the CSV tables, or the backup"
        } else {
            "no such folder"
        };
        return Err(ExportError::new(root, None, reason));
    }
    while let Some(dir) = pending.pop() {
        for entry in fs::read_dir(root.join(&dir)).map_err(|e| ExportError::new(&root.join(&dir), None, e))? {
            let entry = entry.map_err(|e| ExportError::new(&root.join(&dir), None, e))?;
            let path = dir.join(entry.file_name());
            let kind = entry.file_type().map_err(|e| ExportError::new(&path, None, e))?;
            if kind.is_dir() {
                pending.push(path);
            } else {
                entries.push((path, kind.is_file()));
            }
        }
    }
    entries.sort_unstable();
    let mut files = Files {
        event_trigger,
        ..Files::default()
    };
    let mut unknown = Vec::new();
    let mut collisions = Vec::new();
    let mut seen = BTreeMap::new();
    for (path, regular) in entries {
        // Classify by '/'-joined components so the rules hold on every platform's separator.
        let parts: Option<Vec<&str>> = path.components().map(|part| part.as_os_str().to_str()).collect();
        let Some(name) = parts
            .filter(|_| regular)
            .map(|parts| parts.join("/").to_ascii_uppercase())
        else {
            unknown.push(path);
            continue;
        };
        if let Some(previous) = seen.insert(name.clone(), path.clone()) {
            collisions.push((previous, path.clone()));
        }
        if name == "EXPORT.TOML" {
            files.manifest = Some(path);
        } else if !name.contains('/') && name.ends_with(".BAK") {
            files.backups.push(path);
        } else if name
            .strip_prefix("MAPS/")
            // SVD-140 (Q-1832): the stock server's `Map/` folder, copied as is, holds the map files too.
            .or_else(|| name.strip_prefix("MAP/"))
            .is_some_and(|file| !file.contains('/') && (file.ends_with(".SMD") || file.ends_with(".EVT")))
        {
            files.maps.push(path);
        } else if name
            .strip_prefix("QUESTS/")
            .is_some_and(|file| !file.contains('/') && file.ends_with(".EVT"))
        {
            files.quests.push(path);
        } else if let Some(table) = name.strip_suffix(".CSV") {
            if let Some(schema) = TABLES
                .iter()
                .find(|schema| schema.name == table && !super::schema::left_out(schema.name, event_trigger))
            {
                files.tables.insert(schema.name, path);
            } else if let Some(&table) = ACCEPTED.iter().find(|&&accepted| accepted == table) {
                files.unread.insert(table, path);
            } else {
                unknown.push(path);
            }
        } else if !is_checksum_list(&path) {
            unknown.push(path);
        }
    }
    // SVD-105(2) (Q-2163): a file on none of the lists is never opened; it is listed as unknown and the run goes on.
    files.unknown = unknown;
    if let Some(named) = named {
        if !files.backups.iter().any(|backup| backup == named) {
            return Err(ExportError::new(
                &root.join(named),
                None,
                "not a database backup the folder holds",
            ));
        }
        files.backups = vec![named.to_owned()];
        files.tables.clear();
        files.unread.clear();
        files.unknown.clear();
        collisions.clear();
    }
    if !collisions.is_empty() {
        return Err(ExportError::new(
            root,
            None,
            format!("case-insensitive name collisions: {collisions:?}"),
        ));
    }
    if !files.backups.is_empty() && !(files.tables.is_empty() && files.unread.is_empty()) {
        let slash = |path: &PathBuf| path.to_string_lossy().replace('\\', "/");
        let tables: Vec<_> = files
            .tables
            .values()
            .chain(files.unread.values())
            .map(slash)
            .collect();
        let backups: Vec<_> = files.backups.iter().map(slash).collect();
        return Err(ExportError::new(
            root,
            None,
            format!(
                "the folder holds both CSV tables ({}) and a database backup ({}): give either the CSV export or \
                 the backup, not both",
                tables.join(", "),
                backups.join(", ")
            ),
        ));
    }
    for path in &files.backups {
        // A backup may exceed the CSV size limit; every read of it is bounded by the reader.
        let metadata = fs::symlink_metadata(root.join(path)).map_err(|e| ExportError::new(path, None, e))?;
        if !metadata.is_file() {
            return Err(ExportError::new(path, None, "expected a regular file"));
        }
    }
    for path in files
        .manifest
        .iter()
        .chain(files.tables.values())
        .chain(&files.maps)
        .chain(files.unread.values())
    {
        let metadata = fs::symlink_metadata(root.join(path)).map_err(|e| ExportError::new(path, None, e))?;
        if metadata.len() > MAX_FILE_BYTES || !metadata.is_file() {
            return Err(ExportError::new(
                path,
                None,
                "expected a regular file of at most 1 GiB",
            ));
        }
    }
    Ok(files)
}
