//! CONV-012: the stock files that converted tables, profile values and rules name by asset ID, followed as
//! references from their roots, and the check that every asset ID they name exists in the package.

use std::{
    collections::{BTreeMap, BTreeSet},
    sync::Mutex,
};

use cs_pack_core::{
    AssetId,
    folder::{AudioSource, TextureSource},
};
use serde::Serialize;

use crate::{
    asset::{Target, escape_path, with_extension},
    index::{ClientIndex, FileClass, extension},
    plugin::FormatResult,
    raw_table,
    report::Report,
    writer::Package,
};

/// Stock files a profile value or table names whatever the client's tables hold.
const PROFILE_FILES: [&str; 4] = [
    // KOP-040, MAP-347: `looks.wear_overlays`.
    "misc/dust_hard.dxt",
    "misc/dust_soft.dxt",
    // MAP-424: `ground.model`.
    "misc/itembox.n3shape",
    // SKC-013: `skills.window.unknown_icon`.
    "ui/skillicon_enigma.dxt",
];
/// MAP-784: the stall counter models of `mch.stall.styles`.
const STALL_COUNTERS: [&str; 2] = ["misc/obj_counter.n3shape", "misc/obj_counter_g.n3shape"];
/// MAP-639: the flag atlas of the `wkc.war_map` pictures.
const WAR_MAP_FLAGS: &str = "ui/co_pat_ui.dxt";
/// MAP-838 and MAP-839: `UI\CardImg\*.dxt`, the card pictures and the fortune's frame lists.
const CARD_FOLDER: &str = "ui/cardimg/";

/// CONV-012: the references a full-client run follows from the converted tables and profile values: the item
/// tables (MAP-322, MAP-326, MAP-723, and MAP-344's costume effect plugs; Q-1567), the skills table (MAP-219), the
/// player looks' face and hair choices (MAP-196), the card pictures (MAP-838, MAP-839) and fixed profile values;
/// with a server export also the clan values (MAP-584, MAP-585, MAP-593, MAP-722), the stall counters (MAP-784),
/// the war map flags (MAP-639) and the client NPC and quest tables (MAP-543, MAP-544, MAP-549, MAP-750, KOP-183,
/// KOP-189).
pub(crate) fn table_roots(
    index: &ClientIndex,
    raw: &raw_table::Sources,
    server: Option<&crate::server::ServerData>,
) -> FormatResult<BTreeSet<String>> {
    let mut paths = crate::items::references(raw, server)?;
    paths.extend(crate::profile::skill_tables::icon_references(raw));
    paths.extend(crate::looks::face_and_hair_references(index));
    paths.extend(PROFILE_FILES.map(str::to_owned));
    paths.extend(
        index
            .files()
            .map(|file| file.key())
            .filter(|key| key.starts_with(CARD_FOLDER) && extension(key) == Some("dxt"))
            .map(str::to_owned),
    );
    if server.is_some() {
        paths.extend(crate::server::clans::texture_references(index, raw));
        paths.extend(STALL_COUNTERS.map(str::to_owned));
        paths.insert(WAR_MAP_FLAGS.to_owned());
        paths.extend(crate::profile::npc::texture_references(index)?);
    }
    paths.retain(|path| index.lookup(path).is_some());
    Ok(paths)
}

/// CONV-012 (Q-1567): the stock files of the table-rooted kinds that the converter opens only by a fixed name, with
/// the mapping that names them: the sound the stock client plays by path, given a `ui` row of `tables/sound`
/// (MAP-171), and, with the front end, the splash sound and `front.music` (MAP-172). A full-client run roots and
/// converts them, and reports those no table root reaches as opened by fixed name.
pub(crate) fn fixed_names(index: &ClientIndex, front: bool) -> BTreeMap<String, &'static str> {
    let front_sounds = crate::profile::front::SOUNDS.into_iter().filter(|_| front);
    crate::cli::sound_table::PATH_SOUNDS
        .iter()
        .map(|path| (*path, "MAP-171"))
        .chain(front_sounds.map(|path| (path, "MAP-172")))
        .filter_map(|(path, requirement)| {
            let file = index.lookup(path)?;
            (file.class() == FileClass::Data).then(|| (file.key().to_owned(), requirement))
        })
        .collect()
}

/// Stock references that were asked for by asset ID or by name and found nothing converted.
#[derive(Default)]
pub(crate) struct Lookups(Mutex<BTreeSet<String>>);

impl Lookups {
    pub(crate) fn record(&self, name: &str) {
        self.0
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner)
            .insert(name.to_owned());
    }

    pub(crate) fn names(&self) -> BTreeSet<String> {
        self.0
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner)
            .clone()
    }
}

/// CONV-012: an asset ID a converted file names, or a converter step looked up, that the package lacks.
#[derive(Debug, Eq, Ord, PartialEq, PartialOrd, Serialize)]
pub(crate) struct DanglingReference {
    pub(crate) asset: String,
    /// The converted table, layout, profile or rule file naming it; `null` for a lookup by asset ID.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub(crate) named_by: Option<String>,
    /// The stock file of that ID, which the run left out as unused.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub(crate) source: Option<String>,
    /// The mapping that documents the gap, when it is a known one.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub(crate) known_gap: Option<&'static str>,
}

/// Asset IDs a converted file may name that the stock client is known to leave unprovided, with their mapping.
const KNOWN_GAPS: &[(&str, &str)] = &[];

/// The converted file kinds whose text names assets, and the target suffixes that make a string an asset ID.
const NAMING_SUFFIXES: [&str; 3] = [".toml", ".cslayout", ".luau"];
const ASSET_SUFFIXES: [&str; 14] = [
    ".ktx2",
    ".cstexseq",
    ".glb",
    ".csplug",
    ".cschr",
    ".csclips",
    ".cseffect",
    ".csfxplug",
    ".csglow",
    ".csenv",
    ".csterrain",
    ".cslayout",
    ".cszone",
    ".opus",
];
const IMAGE_TAG: &str = "<image=";

/// The asset IDs of a stock file of a kind a default run converts only when something refers to it: the converted
/// asset, and for a sound both its staged WAV and the Opus ID converted files name (CONV-020, MAP-170).
fn asset_ids(key: &str) -> Vec<String> {
    let target = match extension(key) {
        Some("dxt" | "tga" | "bmp") => Target::Texture,
        Some("n3cpart") => Target::Part,
        Some("n3cplug") => Target::Plug,
        Some("n3shape") => Target::Shape,
        // Q-1567: the kinds rooted at their tables.
        Some("n3chr") => Target::Character,
        Some("gtd") => Target::Terrain,
        Some("uif") => Target::Layout,
        Some("n3fxplug") => Target::EffectPlug,
        Some("wav" | "mp3" | "ogg") => {
            let Ok(staged) = with_extension(&escape_path(key), "wav") else {
                return Vec::new();
            };
            let encoded = AudioSource::resolve(&staged, false).ok().flatten();
            return std::iter::once(staged.to_string())
                .chain(encoded.map(|(_, id)| id.to_string()))
                .collect();
        }
        _ => return Vec::new(),
    };
    target
        .asset_id(key)
        .map(|id| id.to_string())
        .into_iter()
        .collect()
}

fn is_asset_id(text: &str) -> bool {
    !text.contains('{')
        && ASSET_SUFFIXES.iter().any(|suffix| text.ends_with(suffix))
        && text.parse::<AssetId>().is_ok()
}

fn named_ids(text: &str, found: &mut BTreeSet<String>) {
    if is_asset_id(text) {
        found.insert(text.to_owned());
    }
    let mut remainder = text;
    while let Some((_, after)) = remainder.split_once(IMAGE_TAG) {
        let Some((id, tail)) = after.split_once('>') else {
            break;
        };
        if is_asset_id(id) {
            found.insert(id.to_owned());
        }
        remainder = tail;
    }
}

fn walk(value: &toml::Value, found: &mut BTreeSet<String>) {
    match value {
        toml::Value::String(text) => named_ids(text, found),
        toml::Value::Array(values) => values.iter().for_each(|value| walk(value, found)),
        toml::Value::Table(table) => table.values().for_each(|value| walk(value, found)),
        _ => {}
    }
}

/// The asset IDs a converted text file names: TOML string values and Luau string literals, with the `<image=ID>`
/// tags of string text.
fn names(id: &str, bytes: &[u8]) -> BTreeSet<String> {
    let mut found = BTreeSet::new();
    let Ok(text) = std::str::from_utf8(bytes) else {
        return found;
    };
    if id.ends_with(".luau") {
        for (i, literal) in text.split('"').enumerate() {
            if i % 2 == 1 {
                named_ids(literal, &mut found);
            }
        }
    } else if let Ok(table) = toml::from_str::<toml::Table>(text) {
        table.values().for_each(|value| walk(value, &mut found));
    }
    found
}

/// CONV-012: after a full-client run, every asset ID that a converted table, layout, profile value or rule names,
/// and every stock file a converter step looked up and found unconverted, must exist in the package. The others are
/// reported as dangling references, with the stock file the run left out as unused when there is one, and with the
/// mapping of a known gap.
pub(crate) fn check(package: &Package, unresolved: &Lookups, report: &mut Report) {
    let deliberate = |key: &str| {
        report.front_omitted.contains(key)
            || report.helper_omitted.contains(key)
            || crate::layout::unconverted_file(key)
    };
    let unused: BTreeMap<String, &str> = report
        .unused_files
        .iter()
        .filter(|key| !deliberate(key))
        .flat_map(|key| asset_ids(key).into_iter().map(move |id| (id, key.as_str())))
        .collect();
    let mut provided = BTreeSet::new();
    for id in package.ids() {
        provided.insert(id.to_string());
        if let Ok(Some((_, encoded))) = TextureSource::resolve(id) {
            provided.insert(encoded.to_string());
        }
        if let Ok(Some((_, encoded))) = AudioSource::resolve(id, false) {
            provided.insert(encoded.to_string());
        }
    }
    let mut dangling = BTreeSet::new();
    let entry = |asset: String, named_by: Option<String>| {
        let known_gap = KNOWN_GAPS
            .iter()
            .find(|(gap, _)| *gap == asset)
            .map(|&(_, requirement)| requirement);
        DanglingReference {
            source: unused.get(&asset).map(|&key| key.to_owned()),
            asset,
            named_by,
            known_gap,
        }
    };
    for id in package.ids() {
        if !NAMING_SUFFIXES.iter().any(|suffix| id.as_str().ends_with(suffix)) {
            continue;
        }
        let bytes = &package.asset(id).expect("listed asset").bytes;
        for name in names(id.as_str(), bytes) {
            if !provided.contains(&name) {
                dangling.insert(entry(name, Some(id.to_string())));
            }
        }
    }
    let looked_up = package
        .misses()
        .into_iter()
        .chain(unresolved.names().into_iter().flat_map(|key| asset_ids(&key)));
    for id in looked_up {
        if unused.contains_key(&id) && !provided.contains(&id) {
            dangling.insert(entry(id, None));
        }
    }
    report.dangling_references = dangling;
}

#[cfg(test)]
mod tests;
