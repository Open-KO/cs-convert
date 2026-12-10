use std::collections::BTreeMap;
use std::fs;
use std::path::{Path, PathBuf};

use super::{ExportError, MAX_FILE_BYTES, schema::TABLES};

const ACCEPTED: &[&str] = &[
    "K_WARPINFO",
    "K_OBJECTEVENT",
    "ITEMUP_PROBABILITY",
    "MAKE_ITEM",
    "MAKE_ITEM_GROUP",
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
    pub unread: BTreeMap<&'static str, PathBuf>,
}

pub(super) fn classify(root: &Path) -> Result<Files, ExportError> {
    let mut pending = vec![PathBuf::new()];
    let mut entries = Vec::new();
    while let Some(dir) = pending.pop() {
        for entry in fs::read_dir(root.join(&dir)).map_err(|e| ExportError::new(&dir, None, e))? {
            let entry = entry.map_err(|e| ExportError::new(&dir, None, e))?;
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
    let mut files = Files::default();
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
        } else if name
            .strip_prefix("MAPS/")
            .is_some_and(|file| !file.contains('/') && (file.ends_with(".SMD") || file.ends_with(".EVT")))
        {
            files.maps.push(path);
        } else if let Some(table) = name.strip_suffix(".CSV") {
            if let Some(schema) = TABLES.iter().find(|schema| schema.name == table) {
                files.tables.insert(schema.name, path);
            } else if let Some(&table) = ACCEPTED.iter().find(|&&accepted| accepted == table) {
                files.unread.insert(table, path);
            } else {
                unknown.push(path);
            }
        } else {
            unknown.push(path);
        }
    }
    if !unknown.is_empty() {
        return Err(ExportError::new(
            root,
            None,
            format!(
                "unrecognized export files: {:?}",
                unknown
                    .iter()
                    .map(|path| path.to_string_lossy().replace('\\', "/"))
                    .collect::<Vec<_>>()
            ),
        ));
    }
    if !collisions.is_empty() {
        return Err(ExportError::new(
            root,
            None,
            format!("case-insensitive name collisions: {collisions:?}"),
        ));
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
