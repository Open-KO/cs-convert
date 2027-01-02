//! CONV-052: a file's kind, by content signature first and then by name, and its parse status from its kind's own
//! reader. Classification follows the converter's own rules: the client index's file classes (CONV-011), the format
//! registry's extensions and paths, and the readers `convert` and `inspect` use.

use ko_formats::{
    camera::Camera,
    light::Light,
    server_export::{Manifest, TableStatus, is_game_table, table_status},
    server_maps::{read_evt, read_smd},
    tbl::{self, Container, Table},
    textures::dxt,
    zones::{
        AreaSounds, Bird, BirdList, EventAreas, EventCells, ExtraCollision, Flags, MonsterList,
        ObjectEffects, ObjectPlacement, ZoneLights, ZonesTable,
    },
};

use super::record::{EntryKind, Status, TableRecord};
use crate::{
    index::{DataFile, extension},
    plugin::Registry,
};

/// The zone table (51g §2.5), read by the zone conversion.
const ZONE_TABLE: &str = "data/zones.tbl";
pub(crate) const ITEM_TABLES: (&str, &str) = ("data/item_org_", "data/item_ext_");

/// The kind, status and table facts of one file.
pub(crate) struct Checked {
    pub format: String,
    pub kind: EntryKind,
    pub status: Status,
    pub layout: Option<Vec<u32>>,
    pub rows: Option<Vec<i64>>,
}

/// A client data file, from its bytes (and the same open file, for the registry's readers).
pub(crate) fn client_data(key: &str, bytes: &[u8], file: &mut DataFile, registry: &Registry) -> Checked {
    let format = signature(bytes).or_else(|| format_by_name(key, registry));
    let Some(format) = format else {
        return Checked {
            format: "unknown".into(),
            kind: EntryKind::Unknown,
            status: Status::Unknown,
            layout: None,
            rows: None,
        };
    };
    // Every stock table also gives its layout and row keys (51g §1), whichever reader converts it.
    let table = (extension(key) == Some("tbl"))
        .then(|| Table::from_slice(bytes).ok())
        .flatten();
    // CONV-061: a table in another version's layout is read as `convert` reads it, rewritten into the 1534 layout.
    let adapted = crate::version::adapt_any(key, bytes);
    let read = match &adapted {
        Some(adapted) => {
            let mut memory = DataFile::memory(adapted.clone().into());
            read_data(format, key, adapted, &mut memory, registry)
        }
        None => read(format, key, bytes, file, registry),
    };
    let status = match read {
        Ok(true) => unused_by_rule(key).map_or(Status::Understood, |why| Status::Unused { why: why.into() }),
        // MAP-118: the terrain reader leaves an old-layout terrain unavailable, on purpose.
        Ok(false) if format == "gtd" => Status::Unused {
            why:
                "an old terrain layout, which the stock client can't load either, is not converted (MAP-118)"
                    .into(),
        },
        // CONV-032: a tolerated stock defect that leaves the file unavailable to its references.
        Ok(false) => Status::Unused {
            why: "a known stock defect leaves it unavailable (CONV-032)".into(),
        },
        // CONV-015, CONV-065: a version 7 texture is found, and not decoded, when the client's programs do not
        // yield its key.
        Err(why) if why.contains(dxt::ENCRYPTED) => Status::Unused { why },
        // CONV-065, 51g §1.5: a table in neither the later container nor a 1.2 container that parses (the later
        // stream alone, as in the 1705 client) fails on its own: its container is not decoded.
        Err(why) if crate::formats::table_container(key, bytes) == Some(Container::NotDecoded) => {
            Status::Damaged {
                why: format!("{} (CONV-065): {why}", tbl::CONTAINER_NOT_DECODED),
            }
        }
        Err(why) => Status::Damaged { why },
    };
    Checked {
        format: format.into(),
        kind: client_kind(format, key),
        status,
        layout: table
            .as_ref()
            .map(|table| table.columns.iter().map(|column| *column as u32).collect()),
        rows: table.map(|table| table.rows.keys().map(|key| i64::from(*key)).collect()),
    }
}

/// A content signature the specs give, or a public container's.
fn signature(bytes: &[u8]) -> Option<&'static str> {
    // 51a §0.1, §1.2, §1.11: a texture is a name of under 256 bytes, then `NTF` and version 3, 4 or 7.
    if let Some(length) = bytes
        .get(..4)
        .map(|b| u32::from_le_bytes([b[0], b[1], b[2], b[3]]) as usize)
        && length < 256
        && let Some(magic) = bytes.get(4 + length..8 + length)
        && magic[..3] == *b"NTF"
        && matches!(magic[3], 3 | 4 | dxt::ENCRYPTED_VERSION)
    {
        return Some(<crate::texture::TextureFormat as crate::plugin::Format>::KIND);
    }
    // 51g §7.1: the sounds are RIFF WAVE files and MP3 files.
    if bytes.starts_with(b"RIFF") && bytes.get(8..12) == Some(&b"WAVE"[..]) || bytes.starts_with(b"ID3") {
        return Some(<crate::cli::sound::SoundFileFormat as crate::plugin::Format>::KIND);
    }
    None
}

fn format_by_name(key: &str, registry: &Registry) -> Option<&'static str> {
    if let Some(format) = registry.for_file(key) {
        return Some(format.kind());
    }
    // 51d: the files a zone reads, through the zone table; the scene lights and cameras (51a §6, §7).
    const NAMED: &[&str] = &[
        "opd", "opdext", "opdsub", "gev", "evtsub", "ens", "glo", "mob", "flag", "gfo", "lst", "brd",
        "n3light", "n3camera",
    ];
    Some(match extension(key)? {
        "tbl" if key == ZONE_TABLE => crate::zone::KIND,
        "tbl" => "tbl",
        "ttf" => "font",
        ext => NAMED.iter().copied().find(|named| *named == ext)?,
    })
}

/// Reads the file with its format's reader: `Ok(available)`, or the reader's reason.
fn read(
    format: &str,
    key: &str,
    bytes: &[u8],
    file: &mut DataFile,
    registry: &Registry,
) -> Result<bool, String> {
    let mut file = file.reopen().map_err(|error| error.to_string())?;
    read_data(format, key, bytes, &mut file, registry)
}

fn read_data(
    format: &str,
    key: &str,
    bytes: &[u8],
    file: &mut DataFile,
    registry: &Registry,
) -> Result<bool, String> {
    fn ok<T, E: ToString>(result: Result<T, E>) -> Result<bool, String> {
        result.map(|_| true).map_err(|error| error.to_string())
    }
    if let Some(reader) = registry.format(format) {
        return reader
            .read(key, file.reopen().map_err(|error| error.to_string())?)
            .map(|parsed| parsed.available)
            .map_err(|error| error.to_string());
    }
    match format {
        "tbl" => ok(Table::from_slice(bytes)),
        crate::zone::KIND => ok(ZonesTable::from_slice(bytes)),
        "opd" => ok(ObjectPlacement::from_slice(bytes)),
        "opdext" => ok(ExtraCollision::from_slice(bytes)),
        "opdsub" => ok(ObjectEffects::from_slice(bytes)),
        "gev" => ok(EventCells::from_slice(bytes)),
        "evtsub" => ok(EventAreas::from_slice(bytes)),
        "ens" => ok(AreaSounds::from_slice(bytes)),
        "glo" => ok(ZoneLights::from_slice(bytes)),
        "mob" => ok(MonsterList::from_slice(bytes)),
        "flag" | "gfo" => ok(Flags::from_slice(bytes)),
        "lst" => ok(BirdList::from_slice(bytes)),
        "brd" => ok(Bird::from_slice(bytes)),
        "n3light" => ok(Light::from_slice(bytes)),
        "n3camera" => ok(Camera::from_slice(bytes)),
        // The fonts are TrueType files (51f §2.2): their sfnt version tag.
        "font"
            if [&[0, 1, 0, 0][..], b"true", b"OTTO", b"ttcf"]
                .contains(&bytes.get(..4).unwrap_or_default()) =>
        {
            Ok(true)
        }
        "font" => Err("no TrueType header".into()),
        other => Err(format!("no reader for {other}")),
    }
}

/// Files the converter reads but never converts, by rule.
fn unused_by_rule(key: &str) -> Option<&'static str> {
    if crate::layout::unconverted_file(key) {
        Some("not converted (MAP-819, MAP-445, Q-1553)")
    } else if crate::profile::helper::omit_asset(key) {
        Some("not converted (MAP-700)")
    } else {
        None
    }
}

/// CONV-053's kind of a client file of `format`.
fn client_kind(format: &str, key: &str) -> EntryKind {
    match format {
        "uif" => EntryKind::LayoutWindow,
        "ui_table" => EntryKind::LayoutSet,
        "n3mesh" | "n3pmesh" | "n3shape" | "n3vmesh" | "n3cpart" | "n3cplug" | "n3cskin" | "n3cskins" => {
            EntryKind::Model
        }
        "n3chr" | "looks" => EntryKind::CharacterLook,
        "n3anim" | "n3joint" => EntryKind::Animation,
        "opd" | "opdext" | "opdsub" | "gev" | "evtsub" | "ens" | "glo" | "mob" | "flag" | "gfo" | "lst"
        | "brd" | "n3sky" => EntryKind::Zone,
        format if format == crate::zone::KIND => EntryKind::Zone,
        "gtd" | "tct" | "tlt" => EntryKind::Terrain,
        "fxb" | "n3fxplug" | "effects" => EntryKind::Effect,
        "texture" => EntryKind::Texture,
        "audio" | "sound-table" => EntryKind::Sound,
        "strings" => EntryKind::StringSet,
        "tbl" if key.starts_with(ITEM_TABLES.0) || key.starts_with(ITEM_TABLES.1) => {
            EntryKind::ItemTableRowGroup
        }
        "tbl" => EntryKind::ClientTable,
        "n3light" | "n3camera" | "font" => EntryKind::Other,
        _ => EntryKind::Unknown,
    }
}

/// The CS asset ID a client file converts to, by MAP-001's naming (CONV-020), where it converts to one asset of
/// its own.
pub(crate) fn cs_id(format: &str, key: &str) -> Option<String> {
    use crate::asset::Target;
    let target = match format {
        "texture" => Target::Texture,
        "n3mesh" | "n3pmesh" | "n3vmesh" => Target::Mesh,
        "n3shape" => Target::Shape,
        "n3joint" => Target::Skeleton,
        "n3anim" => Target::Clips,
        "n3cpart" | "n3cskin" => Target::Part,
        "n3cplug" => Target::Plug,
        "n3chr" => Target::Character,
        "uif" => Target::Layout,
        "audio" => Target::Audio,
        "fxb" => Target::Effect,
        "n3fxplug" => Target::EffectPlug,
        "n3sky" => Target::Environment,
        _ => return None,
    };
    target.asset_id(key).ok().map(|id| id.to_string())
}

/// A server source's file, by the export reader's names (SVD-100, SVD-140): its format, kind and status from its own
/// bytes. A table's status is settled with the whole export (`detect`).
pub(crate) fn server_file(key: &str, bytes: Option<&[u8]>) -> Checked {
    let (format, kind, status) = if key == "export.toml" {
        let status = match bytes.map(Manifest::parse) {
            Some(Ok(_)) => Status::Understood,
            Some(Err(why)) => Status::Damaged { why },
            None => Status::Damaged {
                why: "not read".into(),
            },
        };
        ("manifest", EntryKind::Other, status)
    } else if let Some(name) = key
        .strip_prefix("maps/")
        // SVD-140 (Q-1832): the stock server's `Map/` folder, as copied.
        .or_else(|| key.strip_prefix("map/"))
        .filter(|name| !name.contains('/'))
    {
        let read = match (extension(name), bytes) {
            (Some("smd"), Some(bytes)) => {
                Some(read_smd(bytes).map(|_| ()).map_err(|error| error.to_string()))
            }
            (Some("evt"), Some(bytes)) => {
                Some(read_evt(bytes).map(|_| ()).map_err(|error| error.to_string()))
            }
            _ => None,
        };
        match read {
            Some(Ok(())) => (
                extension(name).unwrap_or_default(),
                EntryKind::Zone,
                Status::Understood,
            ),
            Some(Err(why)) => (
                extension(name).unwrap_or_default(),
                EntryKind::Zone,
                Status::Damaged { why },
            ),
            None => ("unknown", EntryKind::Unknown, Status::Unknown),
        }
    } else if let Some(table) = key.strip_suffix(".csv").filter(|name| !name.contains('/'))
        && is_game_table(table)
    {
        ("csv", EntryKind::ServerTable, Status::Understood)
    } else if !key.contains('/') && extension(key) == Some("bak") {
        ("backup", EntryKind::Other, Status::Understood)
    } else {
        ("unknown", EntryKind::Unknown, Status::Unknown)
    };
    Checked {
        format: format.into(),
        kind,
        status,
        layout: None,
        rows: None,
    }
}

/// A backup's tables from its container and catalog alone (SVD-142, SVD-144): no record is decoded.
pub(crate) fn backup_tables(path: &std::path::Path) -> Result<Vec<TableRecord>, String> {
    let backup = mssql_bak::Backup::open(path).map_err(|error| error.to_string())?;
    let database = backup.database().map_err(|error| error.to_string())?;
    Ok(database
        .tables()
        .iter()
        .map(|table| TableRecord {
            name: table.name.clone(),
            status: match table_status(
                &table.name,
                table.columns.iter().map(|column| column.name.as_str()),
            ) {
                TableStatus::Read => Status::Understood,
                TableStatus::Personal => Status::Unused {
                    why: "player, account, clan or log data: never read (SVD-105, SVD-144)".into(),
                },
                TableStatus::Unknown => Status::Unknown,
            },
            catalog_rows: table.catalog_row_count,
            rows: None,
            looks: None,
            columns: table.columns.iter().map(|column| column.name.clone()).collect(),
        })
        .collect())
}

#[cfg(test)]
mod tests {
    use std::sync::Arc;

    use super::*;

    /// MAP-118: a terrain in the old layout (51c §2.6) is unused for that rule, not for a stock defect (CONV-032).
    #[test]
    fn map_118_an_old_layout_terrain_is_unused_by_its_own_rule() {
        let name = b"Synthetic";
        let mut legacy = Vec::new();
        for value in [2, name.len() as i32] {
            legacy.extend(value.to_le_bytes());
        }
        legacy.extend(name);
        legacy.extend(9_i32.to_le_bytes());
        legacy.resize(legacy.len() + 9 * 9 * 9 + 8 + 260 + 16, 0);
        let mut file = DataFile::memory(Arc::from(legacy.clone()));
        let checked = client_data(
            "zones/old.gtd",
            &legacy,
            &mut file,
            &crate::test_support::registry(),
        );
        assert_eq!(checked.format, "gtd");
        assert_eq!(
            checked.status,
            Status::Unused {
                why: "an old terrain layout, which the stock client can't load either, is not converted (MAP-118)"
                    .into()
            }
        );
    }
}
