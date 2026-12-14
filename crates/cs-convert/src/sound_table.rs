//! MAP-171 and KOP-011 sound rows for the folder package.

use std::collections::{BTreeMap, BTreeSet};

use crate::index::DataFile;

use cs_formats::table::{self, NoResolver, SourceOptions};
use cs_pack_core::{AssetId, AssetKind, Role, folder::AudioSource};
use ko_formats::audio::SoundTable;
use serde::{Deserialize, Serialize};
use serde_json::{Value, json};

use crate::{
    asset::ValidatedAsset,
    index::{ClientIndex, extension},
    plugin::{ConversionContext, Converted, Format, FormatResult, Parsed},
    report::{ErrorStage, MissingReason, MissingReference, Report, SoundCounts},
    writer::Package,
};

use super::sound::{MappedSound, SoundFileFormat};

pub(crate) const STOCK: &str = "data/sound.tbl";
const SOURCE: &str = "tables/sound.toml";
/// MAP-171 (Q-1033): sounds the stock client plays by path (51g §7.3) that the profile binds, in mapping order.
pub(crate) const PATH_SOUNDS: &[&str] = &["snd/ui_button1.wav"];

pub(crate) struct SoundTableFormat;

impl Format for SoundTableFormat {
    type Data = SoundTable;

    const KIND: &'static str = "sound-table";
    const EXTENSIONS: &'static [&'static str] = &[];
    const PATHS: &'static [&'static str] = &[STOCK];

    fn roots(&self, index: &ClientIndex) -> Vec<String> {
        index
            .lookup(STOCK)
            .map(|file| file.key().to_owned())
            .into_iter()
            .collect()
    }

    fn read(&self, file: DataFile) -> FormatResult<Parsed<Self::Data>> {
        let data = SoundTable::read(file)?;
        let references = data
            .rows
            .values()
            .filter(|row| !row.path.is_empty())
            .map(|row| row.path.clone())
            .collect();
        let mut known_defects = Vec::new();
        if data.duplicate_rows != 0 {
            known_defects.push(format!("discarded {} duplicate sound IDs", data.duplicate_rows));
        }
        if data.trailing_bytes != 0 {
            known_defects.push(format!("ignored {} trailing table bytes", data.trailing_bytes));
        }
        Ok(Parsed {
            data,
            references,
            known_defects,
        })
    }

    fn inspect(&self, data: &Self::Data) -> FormatResult<Value> {
        Ok(json!({
            "format": "sound-table",
            "duplicate_rows": data.duplicate_rows,
            "trailing_bytes": data.trailing_bytes,
            "rows": data.rows.iter().map(|(id, row)| json!({
                "id": id,
                "path": row.path,
                "kind": row.kind,
                "instance_count": row.instance_count,
            })).collect::<Vec<_>>(),
        }))
    }

    fn convert(&self, _: &str, _: &Self::Data, _: &ConversionContext<'_>) -> FormatResult<Converted> {
        Ok(Converted::default())
    }
}

#[derive(Serialize)]
struct Rows {
    row: Vec<Row>,
}

#[derive(Serialize)]
struct Row {
    id: u32,
    asset: Option<AssetId>,
    kind: &'static str,
    max_instances: u8,
}

/// Find the MAP-171 row for an encoded audio asset. Silent rows have no asset.
pub(crate) fn converted_id(package: &Package, asset: &AssetId) -> FormatResult<Option<u32>> {
    #[derive(Deserialize)]
    struct SoundRows {
        row: Vec<SoundRow>,
    }
    #[derive(Deserialize)]
    struct SoundRow {
        id: u32,
        asset: Option<AssetId>,
    }

    let Some(table) = package.asset(&SOURCE.parse()?) else {
        return Ok(None);
    };
    let source: SoundRows = toml::from_slice(&table.bytes)?;
    let encoded = AudioSource::resolve(asset, false)?.map(|(_, encoded)| encoded);
    Ok(source
        .row
        .into_iter()
        .find(|row| {
            row.asset
                .as_ref()
                .is_some_and(|row| row == asset || Some(row) == encoded.as_ref())
        })
        .map(|row| row.id))
}

pub(crate) fn write(
    data: &SoundTable,
    index: &ClientIndex,
    needs_silent_battle_slot: bool,
    report: &mut Report,
    package: &mut Package,
) -> FormatResult<BTreeSet<u32>> {
    let failed: BTreeMap<_, _> = report
        .errors
        .iter()
        .map(|error| (error.file.as_str(), error.stage))
        .collect();
    let mut counts = SoundCounts {
        rows: data.rows.len(),
        ..SoundCounts::default()
    };
    let mut missing = BTreeSet::new();
    let mut rows = Vec::with_capacity(data.rows.len());
    let resolve = |path: &str,
                   missing: &mut BTreeSet<MissingReference>,
                   counts: &mut SoundCounts|
     -> FormatResult<Option<AssetId>> {
        let Some(file) = index.lookup(path) else {
            counts.missing_files += 1;
            return Ok(None);
        };
        let key = file.key();
        if extension(key).is_some_and(|suffix| SoundFileFormat::EXTENSIONS.contains(&suffix))
            && !failed.contains_key(key)
            && let Ok(source) = MappedSound::new(index, key)
            && package.asset(&source.id).is_some()
            && let Some((_, encoded)) = AudioSource::resolve(&source.id, false)?
        {
            return Ok(Some(encoded));
        }
        if failed.get(key).is_some_and(|stage| *stage != ErrorStage::Read) {
            missing.insert(MissingReference {
                file: Some(STOCK.into()),
                reference: path.into(),
                reason: MissingReason::FailedToConvert,
            });
        }
        Ok(None)
    };
    for (&id, row) in &data.rows {
        let kind = match row.kind {
            0 => "ui",
            1 => "positional",
            2 => "music",
            kind => return Err(format!("sound row {id} has unknown kind {kind}").into()),
        };
        let asset = if row.path.is_empty() {
            None
        } else {
            resolve(&row.path, &mut missing, &mut counts)?
        };
        if asset.is_none() {
            counts.null_assets += 1;
        }
        rows.push(Row {
            id,
            asset,
            kind,
            max_instances: 0,
        });
    }
    let mut ids: BTreeSet<_> = data.rows.keys().copied().collect();
    // MAP-171 (Q-1033): sounds the stock client plays by path and the profile binds get `ui` rows after the largest
    // stock id, in mapping order.
    let mut next = ids.last().map_or(1, |last| last + 1);
    for path in PATH_SOUNDS {
        // Not stock rows: their lookups leave the MAP-171 table counts alone.
        if let Some(asset) = resolve(path, &mut missing, &mut SoundCounts::default())? {
            rows.push(Row {
                id: next,
                asset: Some(asset),
                kind: "ui",
                max_instances: 0,
            });
            ids.insert(next);
            next += 1;
        }
    }
    if needs_silent_battle_slot && ids.insert(0) {
        // Zone battle music is a positional list of non-null sound row refs.
        // The music player treats ID zero as silence.
        rows.insert(
            0,
            Row {
                id: 0,
                asset: None,
                kind: "music",
                max_instances: 0,
            },
        );
    }
    let source = ValidatedAsset::toml(SOURCE, AssetKind::Table, Role::Client, &Rows { row: rows })?;
    let tables = cs_profile::engine::engine_tables()?;
    let schema = tables.get("sound").ok_or("engine schema for sound is missing")?;
    table::compile_with_schema(
        schema,
        SOURCE,
        &source.asset().bytes,
        &NoResolver,
        &SourceOptions::default(),
    )
    .map_err(|errors| {
        errors
            .iter()
            .map(ToString::to_string)
            .collect::<Vec<_>>()
            .join("\n")
    })?;
    package.add(vec![source])?;
    report.missing_references.extend(missing);
    report.sound = Some(counts);
    report.kinds.entry(SoundTableFormat::KIND).or_default().converted += 1;
    if let Some(counts) = report.source_formats.get_mut("tbl") {
        counts.converted += 1;
    }
    Ok(ids)
}
