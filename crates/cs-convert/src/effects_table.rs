//! MAP-161 and MAP-162 effect-table source and glow rows.

use std::collections::{BTreeMap, BTreeSet};

use crate::index::DataFile;

use cs_formats::table::{self, NoResolver, SourceOptions};
use cs_pack_core::{AssetId, AssetKind, Role};
use ko_formats::{
    effects::{FxRow, FxTable, ItemBaseEffects, ItemExtensionEffects},
    tbl::{Cell, Column, Table},
};
use serde::Serialize;
use serde_json::Value;

use crate::{
    asset::{Target, ValidatedAsset},
    glow,
    index::ClientIndex,
    plugin::{ConversionContext, Converted, Format, FormatResult, Parsed},
    profile::effects::EVENTS,
    report::{EffectCounts, ErrorStage, FileError, Report, Warning, WarningClass},
    writer::Package,
};

pub(crate) const KIND: &str = "effects";
pub(crate) const STOCK: &str = "data/fx.tbl";
const SOURCE: &str = "tables/effects.toml";
const SOUND_TABLE_CONVERTED: bool = true;
const ITEMS: &str = "data/item_org_us.tbl";
const SKILLS: &str = "data/skill_magic_main_us.tbl";
const LOOKS: [&str; 2] = ["data/npc_looks.tbl", "data/upc_defaultlooks.tbl"];
/// MAP-161 (Q-1256): the rows that draw the 51e §5.4 line trail.
const LINE_TRAILS: [u32; 2] = [10064, 10201];
/// MAP-162 (Q-1254): the clan-rank glow (51e §5.7, `clans.rank_effect`), written as a glow with no tail.
pub(crate) const CLAN_RANK_GLOW: u32 = 10041;

pub(crate) struct TableFormat;

impl Format for TableFormat {
    type Data = FxTable;
    const KIND: &'static str = KIND;
    const EXTENSIONS: &'static [&'static str] = &[];
    const PATHS: &'static [&'static str] = &[STOCK];

    fn roots(&self, index: &ClientIndex) -> Vec<String> {
        index
            .lookup(STOCK)
            .map(|file| file.key().to_owned())
            .into_iter()
            .collect()
    }

    fn read(&self, file: DataFile) -> FormatResult<Parsed<FxTable>> {
        let data = FxTable::read(file)?;
        let references = data
            .rows
            .iter()
            .filter_map(|row| row.bundle_reference().map(str::to_owned))
            .collect();
        let mut known_defects = Vec::new();
        if data.duplicate_rows != 0 {
            known_defects.push(format!("ignored {} duplicate effect rows", data.duplicate_rows));
        }
        if data.trailing_bytes != 0 {
            known_defects.push(format!(
                "ignored {} trailing effect table bytes",
                data.trailing_bytes
            ));
        }
        Ok(Parsed {
            data,
            references,
            known_defects,
        })
    }

    fn convert(&self, _: &str, _: &FxTable, _: &ConversionContext<'_>) -> FormatResult<Converted> {
        // The table writer runs after the output status of every referenced bundle is known.
        Ok(Converted::default())
    }

    fn inspect(&self, data: &FxTable) -> FormatResult<Value> {
        Ok(crate::cli::effects::table_value(data))
    }
}

#[derive(Serialize)]
struct Rows {
    row: Vec<Row>,
}

#[derive(Serialize)]
struct Row {
    id: u32,
    label: String,
    effect: Option<AssetId>,
    sound: Option<u32>,
    preload: bool,
    #[serde(flatten)]
    trail: Option<Trail>,
}

#[derive(Serialize)]
struct Trail {
    line_length: f32,
    line_head: [u8; 4],
    line_tail: [u8; 4],
}

pub(crate) fn write(
    data: &FxTable,
    index: &ClientIndex,
    sounds: Option<&BTreeSet<u32>>,
    report: &mut Report,
    package: &mut Package,
) -> FormatResult<BTreeSet<u32>> {
    let base = read_table(index, report, ITEMS, |table| {
        Ok(ItemBaseEffects::from_table(table)?)
    });
    let mut glows = BTreeSet::new();
    let mut hits = BTreeSet::new();
    if let Some(base) = base {
        let extensions: BTreeMap<_, _> = base
            .iter()
            .map(|row| row.extension_table)
            .collect::<BTreeSet<_>>()
            .into_iter()
            .filter_map(|number| {
                let file = format!("data/item_ext_{number}_us.tbl");
                read_table(index, report, &file, |table| {
                    Ok(ItemExtensionEffects::from_table(table)?)
                })
                .map(|rows| (number, rows))
            })
            .collect();
        (glows, hits) = glow::item_effects(&base, &extensions);
    }
    let mut ordinary = hits;
    if !glows.is_empty() {
        ordinary.extend(glows.iter().filter_map(|id| id.checked_add(1)));
        ordinary.extend(EVENTS.iter().flat_map(|(_, ids, _)| ids.iter().copied()));
        // Additional fixed-number effects from 51e §5.7 and the line trails from §5.4.
        ordinary.extend([10002, 10100]);
        ordinary.extend(LINE_TRAILS);
        ordinary.extend(10035..=10040);
        for (file, columns) in [
            (SKILLS, &[8, 10, 12, 13][..]),
            (LOOKS[0], &[34][..]),
            (LOOKS[1], &[34][..]),
        ] {
            if let Some(ids) = read_table(index, report, file, |table| effect_ids(table, columns)) {
                ordinary.extend(ids);
            }
        }
    }
    if report.stopped_early {
        return Ok(BTreeSet::new());
    }

    let bundles: BTreeMap<_, _> = data
        .rows
        .iter()
        .filter_map(|row| {
            let key = index.lookup(row.bundle_reference()?)?.key();
            let id = Target::Effect.asset_id(key).ok()?;
            package.asset(&id)?;
            Some((row.id, id))
        })
        .collect();
    let mut counts = EffectCounts {
        rows: data.rows.len(),
        ..EffectCounts::default()
    };
    let mut glow_ids = BTreeMap::new();
    let mut assets = Vec::new();
    if data.rows.iter().any(|row| row.id == CLAN_RANK_GLOW) {
        glows.insert(CLAN_RANK_GLOW);
    }
    for id in glows {
        if ordinary.contains(&id) {
            counts.glow_conflicts += 1;
            warn(
                report,
                format!("MAP-162: row {id} is used as both a glow and an ordinary effect"),
            );
        }
        let Some(skin) = bundles.get(&id) else {
            counts.skipped_glows += 1;
            warn(report, format!("MAP-162: glow {id} has no available skin bundle"));
            continue;
        };
        let bytes = &package.asset(skin).ok_or("glow skin asset is unavailable")?.bytes;
        if !glow::has_billboard(bytes)? {
            counts.skipped_glows += 1;
            warn(report, format!("MAP-162: glow {id} part 0 is not a billboard"));
            continue;
        }
        let tail = if id == CLAN_RANK_GLOW {
            None
        } else {
            id.checked_add(1).and_then(|next| bundles.get(&next))
        };
        if tail.is_none() && id != CLAN_RANK_GLOW {
            warn(report, format!("MAP-162: glow {id} has no available tail bundle"));
        }
        let tail_count = if id == CLAN_RANK_GLOW { 0 } else { 2 };
        let asset = glow::asset(id, skin, tail, tail_count, package)?;
        glow_ids.insert(id, asset.asset().id.clone());
        assets.push(asset);
    }
    counts.glows = glow_ids.len();

    let row = data
        .rows
        .iter()
        .map(|row| {
            let effect = glow_ids.remove(&row.id).or_else(|| bundles.get(&row.id).cloned());
            if effect.is_none() {
                counts.null_effects += 1;
                let reason = if row.bundle_reference().is_some() {
                    "unavailable bundle"
                } else {
                    "invalid bundle reference"
                };
                warn(
                    report,
                    format!("MAP-161: row {} has {reason} {:?}", row.id, row.bundle),
                );
            }
            let sound = u32::try_from(row.sound_id)
                .ok()
                .filter(|id| *id != 0 && sounds.is_some_and(|rows| rows.contains(id)))
                .filter(|_| SOUND_TABLE_CONVERTED);
            if sound.is_none() {
                counts.null_sounds += 1;
                let reason = if row.sound_id == 0 {
                    "no sound"
                } else if !SOUND_TABLE_CONVERTED || sounds.is_none() {
                    "a sound, but the sound table is not converted yet for this package"
                } else {
                    "no matching sound row"
                };
                warn(
                    report,
                    format!("MAP-161: row {} has {reason} ({})", row.id, row.sound_id),
                );
            }
            Row {
                id: row.id,
                label: label(row),
                effect,
                sound,
                preload: true,
                trail: LINE_TRAILS.contains(&row.id).then_some(Trail {
                    line_length: 6.0,
                    line_head: [250, 141, 16, 255],
                    line_tail: [250, 70, 20, 255],
                }),
            }
        })
        .collect();
    let source = ValidatedAsset::toml(SOURCE, AssetKind::Table, Role::Client, &Rows { row })?;
    let tables = cs_profile::engine::engine_tables()?;
    let schema = tables.get(KIND).ok_or("engine schema for effects is missing")?;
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
    assets.push(source);
    package.add(assets)?;
    report.effects = Some(counts);
    report.kinds.entry(KIND).or_default().converted += 1;
    Ok(data.rows.iter().map(|row| row.id).collect())
}

fn label(row: &FxRow) -> String {
    let file = row
        .bundle
        .trim_end_matches(' ')
        .rsplit(['/', '\\'])
        .next()
        .unwrap_or_default();
    file.rsplit_once('.').map_or(file, |(stem, _)| stem).to_owned()
}

fn effect_ids(table: &Table, columns: &[usize]) -> FormatResult<BTreeSet<u32>> {
    if columns
        .iter()
        .any(|&n| table.columns.get(n - 1) != Some(&Column::I32))
    {
        return Err("invalid effect ID columns".into());
    }
    let mut ids = BTreeSet::new();
    for row in table.rows.values() {
        for &n in columns {
            if let Some(Cell::I32(id)) = row.get(n - 1)
                && *id > 0
            {
                ids.insert(*id as u32);
            }
        }
    }
    Ok(ids)
}

fn read_table<T>(
    index: &ClientIndex,
    report: &mut Report,
    file: &str,
    parse: impl FnOnce(&Table) -> FormatResult<T>,
) -> Option<T> {
    if report.stopped_early || index.lookup(file).is_none() {
        return None;
    }
    report.unused_files.remove(file);
    match index
        .open(file)
        .map_err(Into::into)
        .and_then(|input| Ok(Table::read(input)?))
        .and_then(|table| parse(&table))
    {
        Ok(data) => Some(data),
        Err(error) => {
            report.errors.insert(FileError {
                file: file.into(),
                stage: ErrorStage::Read,
                reason: error.to_string(),
            });
            report.stopped_early = report.options.strict;
            None
        }
    }
}

fn warn(report: &mut Report, reason: String) {
    report.warnings.insert(Warning {
        file: STOCK.into(),
        class: WarningClass::KnownDefect,
        reason,
    });
}
