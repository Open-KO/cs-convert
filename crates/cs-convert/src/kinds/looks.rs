//! MAP-327 looks table sources and generated character descriptors.

use std::collections::{BTreeMap, BTreeSet};

use crate::index::DataFile;

use cs_formats::character::descriptor::{self, Character};
use cs_pack_core::{AssetId, AssetKind, Role};
use ko_formats::{
    characters::{n3cpart::Part, n3cskin::Skin},
    n3anim::AnimationTable,
    n3joint::Skeleton,
    tbl::{Cell, Column, Table},
    text::decode_cp949,
};
use serde::Serialize;
use serde_json::{Value, json};

use crate::{
    asset::{Target, ValidatedAsset},
    character::{available, descriptor_asset, rigid_clips},
    index::{ClientIndex, FileClass, extension},
    plugin::{ConversionContext, Converted, ErasedParsed, Format, FormatResult, Parsed},
    profile::PART_SLOTS,
    report::{ErrorStage, LooksCounts, MissingReason, MissingReference, Report, Warning, WarningClass},
    writer::Package,
};

const PLAYER_TABLE: &str = "data/upc_defaultlooks.tbl";
const NPC_TABLE: &str = "data/npc_looks.tbl";
const SOURCE: &str = "tables/looks.toml";
const COLUMNS: [Column; 38] = {
    let mut columns = [Column::U32; 38];
    let mut i = 1;
    while i < columns.len() {
        columns[i] = match i {
            1..=16 => Column::String,
            17..=34 => Column::I32,
            _ => Column::U8,
        };
        i += 1;
    }
    columns
};
pub struct LooksFormat;

pub struct LooksTable {
    rows: BTreeMap<u32, LooksSource>,
}

struct LooksSource {
    character: CharacterSource,
    values: RowValues,
    effect_plug: String,
    death_effect: i32,
    sounds: [i32; 6],
}

const SOUND_COLUMNS: [(&str, usize); 6] = [
    ("sound_move", 23),
    ("sound_attack", 24),
    ("sound_struck", 26),
    ("sound_death_a", 28),
    ("sound_death_b", 29),
    ("sound_breathe", 30),
];

#[derive(Serialize)]
struct RowValues {
    id: u32,
    label: String,
    body: u16,
    #[serde(skip_serializing_if = "Option::is_none")]
    face_pattern: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    hair_pattern: Option<String>,
    joint_right: i32,
    joint_left: i32,
    joint_right_shield: i32,
    joint_left_shield: i32,
    joint_back: i32,
    joint_flag: i32,
    plug_scale: &'static str,
    opacity: f64,
    remove_on_death: bool,
    selectable: bool,
    name_always: bool,
    turns: bool,
}

// TOML expresses nullable cells by omission. Radius and height come from the model.
#[derive(Serialize)]
struct ReadyRow<'a> {
    #[serde(flatten)]
    values: &'a RowValues,
    character: AssetId,
    walk_on: bool,
    effect_plug: Option<AssetId>,
    death_effect: Option<u32>,
    #[serde(flatten)]
    sounds: BTreeMap<&'static str, u32>,
}

#[derive(Serialize)]
struct TableSource<'a> {
    row: Vec<ReadyRow<'a>>,
}

fn cell_text(cells: &[Cell], column: usize) -> FormatResult<std::borrow::Cow<'_, str>> {
    let bytes = cells
        .get(column - 1)
        .and_then(Cell::string_bytes)
        .ok_or("invalid looks string column")?;
    Ok(decode_cp949(bytes)?)
}

/// MAP-196: the player faces 00 to 03 and hair 00 to 02 a looks row's `{nn}` patterns can select.
const FACE_AND_HAIR: [(usize, u8); 2] = [(7, 4), (10, 3)];

/// CONV-012: the face and hair parts the player looks rows name through their `{nn}` patterns (MAP-196, ITM-073:
/// columns 7 and 10 with the choice number inserted before the extension), followed as references from the player
/// looks table. A choice the client lacks is MAP-196's reported gap, not a reference; the looks reader reports an
/// unreadable table.
pub(crate) fn face_and_hair_references(index: &ClientIndex) -> Vec<String> {
    let Some(table) = index
        .open(PLAYER_TABLE)
        .ok()
        .and_then(|file| Table::read(file).ok())
        .filter(|table| table.columns == COLUMNS)
    else {
        return Vec::new();
    };
    let mut paths = Vec::new();
    for cells in table.rows.values() {
        for (column, count) in FACE_AND_HAIR {
            let Ok(path) = cell_text(cells, column) else {
                continue;
            };
            let Some((stem, suffix)) = path.rsplit_once('.') else {
                continue;
            };
            paths.extend(
                (0..count)
                    .map(|n| format!("{stem}{n:02}.{suffix}"))
                    .filter(|choice| index.lookup(choice).is_some()),
            );
        }
    }
    paths
}

/// CONV-012 (Q-1567): the whole character files the looks tables name (column 16, MAP-327), the roots of the
/// `n3chr` kind. Only indexed files: the looks reader reports a missing one, and an unreadable table.
pub(crate) fn whole_character_references(index: &ClientIndex) -> Vec<String> {
    named_files(index, |row| match &row.character {
        CharacterSource::Whole(path) => Some(path),
        CharacterSource::Parts { .. } => None,
    })
}

/// CONV-012 (Q-1567): the effect plugs the looks tables name (column 17, MAP-327 `effect_plug`), roots of the
/// `n3fxplug` kind beside the costume items' plugs (`items::references`, MAP-344).
pub(crate) fn effect_plug_references(index: &ClientIndex) -> Vec<String> {
    named_files(index, |row| Some(&row.effect_plug))
}

fn named_files(index: &ClientIndex, column: impl Fn(&LooksSource) -> Option<&String>) -> Vec<String> {
    let mut paths = BTreeSet::new();
    for source in LooksFormat::PATHS {
        let Some(table) = index
            .open(source)
            .ok()
            .and_then(|file| LooksFormat.read_named(source, file).ok())
        else {
            continue;
        };
        paths.extend(
            table
                .data
                .rows
                .values()
                .filter_map(&column)
                .filter_map(|path| index.lookup(path))
                .filter(|file| file.class() == FileClass::Data)
                .map(|file| file.key().to_owned()),
        );
    }
    paths.into_iter().collect()
}

fn cell_i32(cells: &[Cell], column: usize) -> Result<i32, &'static str> {
    match cells.get(column - 1) {
        Some(Cell::I32(value)) => Ok(*value),
        _ => Err("invalid looks i32 column"),
    }
}

fn pattern(cells: &[Cell], column: usize) -> FormatResult<Option<String>> {
    let path = cell_text(cells, column)?;
    if path.is_empty() {
        return Ok(None);
    }
    let part = Target::Part.asset_id(&path)?;
    let stem = part
        .as_str()
        .strip_suffix(".part.glb")
        .ok_or("invalid looks part suffix")?;
    Ok(Some(format!("{stem}{{nn}}.part.glb")))
}

impl RowValues {
    fn read(id: u32, cells: &[Cell], player: bool, warnings: &mut Vec<String>) -> FormatResult<Self> {
        let signed = |column| cell_i32(cells, column);
        let unsigned = |column: usize| match cells.get(column - 1) {
            Some(Cell::U8(value)) => Ok(*value),
            _ => Err("invalid looks u8 column"),
        };
        let mut opacity_percent = |column| -> FormatResult<f64> {
            let value = unsigned(column)?;
            if !(1..=100).contains(&value) {
                warnings.push(format!(
                    "looks row {id} has invalid opacity in column {column}; using 100 percent"
                ));
                return Ok(100.0);
            }
            Ok(f64::from(value))
        };
        let label = cell_text(cells, 2)?;
        let right = signed(19)?;
        let behavior = signed(33)?;
        let (face_pattern, hair_pattern) = if player {
            (pattern(cells, 7)?, pattern(cells, 10)?)
        } else {
            (None, None)
        };
        Ok(Self {
            id,
            label: label[..label.floor_char_boundary(64)].to_owned(),
            body: if player {
                u16::try_from(if id == 5 { 4 } else { id })?
            } else {
                0
            },
            face_pattern,
            hair_pattern,
            joint_right: right.max(-1),
            joint_left: signed(20)?.max(-1),
            // MAP-327 (Q-1114): every right-hand item, a shield included, plugs on column 19's joint.
            joint_right_shield: -1,
            joint_left_shield: signed(21)?.max(-1),
            joint_back: -1,
            joint_flag: signed(18)?.max(-1),
            plug_scale: "by_height",
            opacity: opacity_percent(37)? * opacity_percent(38)? / 10_000.0,
            remove_on_death: behavior == 1,
            selectable: behavior != 2,
            name_always: !player && unsigned(36)? == 1,
            turns: signed(35)? != 0,
        })
    }
}

enum CharacterSource {
    Whole(String),
    Parts {
        skeleton: String,
        animation: String,
        parts: Vec<(&'static str, String)>,
        collision: String,
    },
}

impl CharacterSource {
    fn read(cells: &[Cell], player: bool) -> FormatResult<Self> {
        let path = |column| -> FormatResult<String> { Ok(cell_text(cells, column)?.into_owned()) };
        let whole = path(16)?;
        if !whole.is_empty() {
            return Ok(Self::Whole(whole));
        }
        let mut parts = Vec::new();
        for (i, slot) in PART_SLOTS.into_iter().enumerate() {
            if player && matches!(slot, "face" | "hair") {
                continue;
            }
            let part = path(5 + i)?;
            if !part.is_empty() {
                parts.push((slot, part));
            }
        }
        Ok(Self::Parts {
            skeleton: path(3)?,
            animation: path(4)?,
            parts,
            collision: path(15)?,
        })
    }

    fn references(&self, references: &mut Vec<String>) {
        match self {
            Self::Whole(path) => references.push(path.clone()),
            Self::Parts {
                skeleton,
                animation,
                parts,
                collision,
            } => {
                references.extend(
                    [skeleton, animation, collision]
                        .into_iter()
                        .chain(parts.iter().map(|(_, path)| path))
                        .filter(|path| !path.is_empty())
                        .cloned(),
                );
            }
        }
    }

    fn convert(&self, id: u32, context: &ConversionContext<'_>, output: &mut Converted) -> FormatResult<()> {
        let Self::Parts {
            skeleton,
            animation,
            parts,
            collision,
        } = self
        else {
            return Ok(());
        };
        let Some(skeleton) = resolve_skeleton(skeleton, context) else {
            return Ok(());
        };
        let id = character_id(id)?;
        let clips = if let Some(animation) = available::<AnimationTable>(animation, context) {
            Target::Clips.asset_id(animation)?.to_string()
        } else {
            // MAP-068 (Q-1561): no animation table: an empty clip table, a rigid character (ENT-056).
            let asset = rigid_clips(&id)?;
            let clips = asset.id.to_string();
            output.assets.push(asset);
            clips
        };
        let mut character = Character::new(
            Target::Skeleton.asset_id(skeleton)?.to_string(),
            Target::Timeline.asset_id(skeleton)?.to_string(),
            clips,
        );
        for (slot, path) in parts {
            if let Some(key) = available::<Part>(path, context) {
                character
                    .parts
                    .insert((*slot).into(), Target::Part.asset_id(key)?.to_string());
            }
        }
        if let Some(key) = available::<Skin>(collision, context) {
            character.collision = Some(Target::Part.asset_id(key)?.to_string());
        }
        output.assets.push(descriptor_asset(id, &character));
        Ok(())
    }
}

fn resolve_skeleton<'a>(path: &str, context: &'a ConversionContext<'_>) -> Option<&'a str> {
    // Column 3 must name a joint file (MAP-327). A row whose column names anything else
    // gets no descriptor and is reported.
    available::<Skeleton>(path, context)
}
fn character_id(id: u32) -> FormatResult<AssetId> {
    Ok(format!("looks/{id}.cschr").parse()?)
}

impl LooksTable {
    fn whole_characters(&self) -> usize {
        self.rows
            .values()
            .filter(|row| matches!(row.character, CharacterSource::Whole(_)))
            .count()
    }
}

impl Format for LooksFormat {
    type Data = LooksTable;
    const KIND: &'static str = "looks";
    const EXTENSIONS: &'static [&'static str] = &[];
    const PATHS: &'static [&'static str] = &[PLAYER_TABLE, NPC_TABLE];

    fn roots(&self, index: &ClientIndex) -> Vec<String> {
        Self::PATHS
            .iter()
            .filter(|path| index.lookup(path).is_some())
            .map(|path| (*path).into())
            .collect()
    }

    fn read(&self, _: DataFile) -> FormatResult<Parsed<LooksTable>> {
        Err("looks tables require a source name".into())
    }

    fn read_named(&self, source: &str, file: DataFile) -> FormatResult<Parsed<LooksTable>> {
        let player = match source.rsplit('/').next() {
            Some("upc_defaultlooks.tbl") => true,
            Some("npc_looks.tbl") => false,
            _ => return Err("unrecognized looks table".into()),
        };
        let table = Table::read(file)?;
        if table.columns != COLUMNS {
            return Err("unexpected looks table columns".into());
        }
        let mut known_defects = Vec::new();
        if table.trailing_bytes != 0 {
            known_defects.push(format!("ignored {} trailing table bytes", table.trailing_bytes));
        }
        if table.duplicate_rows != 0 {
            known_defects.push(format!("ignored {} duplicate table rows", table.duplicate_rows));
        }
        let mut references = Vec::new();
        let mut rows = BTreeMap::new();
        for (id, cells) in table.rows {
            let character = CharacterSource::read(&cells, player)?;
            character.references(&mut references);
            let values = RowValues::read(id, &cells, player, &mut known_defects)?;
            let effect_plug = cell_text(&cells, 17)?.into_owned();
            if !effect_plug.is_empty() {
                references.push(effect_plug.clone());
            }
            let mut sounds = [0; 6];
            for (slot, (_, column)) in sounds.iter_mut().zip(SOUND_COLUMNS) {
                *slot = cell_i32(&cells, column)?;
            }
            rows.insert(
                id,
                LooksSource {
                    character,
                    values,
                    effect_plug,
                    death_effect: cell_i32(&cells, 34)?,
                    sounds,
                },
            );
        }
        Ok(Parsed {
            data: LooksTable { rows },
            references,
            known_defects,
        })
    }

    fn convert(
        &self,
        _: &str,
        data: &LooksTable,
        context: &ConversionContext<'_>,
    ) -> FormatResult<Converted> {
        let mut output = Converted::default();
        for (&id, row) in &data.rows {
            row.character.convert(id, context, &mut output)?;
        }
        Ok(output)
    }

    fn conversion_warnings(
        &self,
        _: &str,
        data: &LooksTable,
        context: &ConversionContext<'_>,
    ) -> Vec<String> {
        let mut warnings = Vec::new();
        for (id, row) in &data.rows {
            let CharacterSource::Parts {
                skeleton, animation, ..
            } = &row.character
            else {
                continue;
            };
            if resolve_skeleton(skeleton, context).is_none() {
                warnings.push(format!(
                    "looks row {id} has no available skeleton and will not be emitted"
                ));
                continue;
            }
            if available::<AnimationTable>(animation, context).is_none() {
                warnings.push(format!(
                    "looks row {id} has no available animation table. Using an empty clip table (rigid)"
                ));
            }
        }
        warnings
    }

    fn inspect(&self, data: &LooksTable) -> FormatResult<Value> {
        Ok(json!({ "rows": data.rows.len(), "whole_character": data.whole_characters() }))
    }
}

/// Check the combined looks ID space before publishing any assets.
pub(crate) fn check_tables(parsed: &BTreeMap<String, ErasedParsed>, report: &mut Report) {
    let (player, npc) = (table(parsed, PLAYER_TABLE), table(parsed, NPC_TABLE));
    let tables = player.into_iter().chain(npc);
    if player.is_some() || npc.is_some() {
        report.looks = Some(LooksCounts {
            rows: tables.clone().map(|table| table.rows.len()).sum(),
            whole_character: tables.map(LooksTable::whole_characters).sum(),
            ..LooksCounts::default()
        });
    }
    if let (Some(player), Some(npc)) = (player, npc)
        && let Some(id) = player.rows.keys().find(|id| npc.rows.contains_key(id))
    {
        report.fail(
            LooksFormat::KIND,
            NPC_TABLE,
            ErrorStage::Convert,
            format!("looks ID {id} occurs in both looks tables"),
        );
        report.stopped_early = true;
    }
}

fn table<'a>(parsed: &'a BTreeMap<String, ErasedParsed>, path: &str) -> Option<&'a LooksTable> {
    parsed.get(path)?.data.downcast_ref()
}

pub(crate) fn write_table(
    index: &ClientIndex,
    parsed: &BTreeMap<String, ErasedParsed>,
    sound_ids: Option<&BTreeSet<u32>>,
    effect_ids: Option<&BTreeSet<u32>>,
    report: &mut Report,
    package: &mut Package,
) -> FormatResult<()> {
    let mut skipped = 0;
    let mut rows = Vec::new();
    for source in LooksFormat::PATHS {
        let Some(input) = table(parsed, source) else {
            continue;
        };
        for (&id, row) in &input.rows {
            let asset_id = match &row.character {
                CharacterSource::Whole(path) => index
                    .lookup(path)
                    .filter(|file| extension(file.key()) == Some("n3chr"))
                    .and_then(|file| Target::Character.asset_id(file.key()).ok()),
                CharacterSource::Parts { .. } => Some(character_id(id)?),
            };
            let Some(asset) = asset_id
                .as_ref()
                .and_then(|asset_id| package.asset(asset_id))
                .filter(|asset| asset.kind == AssetKind::Character)
            else {
                skipped += 1;
                report.warnings.insert(Warning {
                    file: (*source).to_owned(),
                    class: WarningClass::KnownDefect,
                    reason: format!(
                        "looks row {id} omitted from the table because it has no usable character descriptor"
                    ),
                });
                continue;
            };
            let walk_on = !row.values.selectable && descriptor::parse(&asset.bytes)?.collision.is_some();
            let mut resolve_row = |column, kind, key, ids: Option<&BTreeSet<u32>>| {
                let resolved = u32::try_from(key)
                    .ok()
                    .filter(|id| *id != 0 && ids.is_some_and(|ids| ids.contains(id)));
                report.count_references(
                    kind,
                    usize::from(resolved.is_some()),
                    usize::from(resolved.is_none()),
                );
                if key != 0 && resolved.is_none() {
                    report.warnings.insert(Warning {
                        file: (*source).to_owned(),
                        class: WarningClass::KnownDefect,
                        reason: format!(
                            "MAP-327: looks row {id} {column} has no converted table row for {key}"
                        ),
                    });
                }
                resolved
            };
            let death_effect =
                resolve_row("death_effect", "looks.death_effect", row.death_effect, effect_ids);
            let sounds = SOUND_COLUMNS
                .into_iter()
                .zip(row.sounds)
                .filter_map(|((column, _), key)| {
                    resolve_row(column, column, key, sound_ids).map(|id| (column, id))
                })
                .collect();
            let effect_plug = resolve_effect_plug(index, package, report, source, id, &row.effect_plug);
            report.count_references(
                "looks.effect_plug",
                usize::from(effect_plug.is_some()),
                usize::from(effect_plug.is_none()),
            );
            rows.push(ReadyRow {
                values: &row.values,
                character: asset.id.clone(),
                walk_on,
                effect_plug,
                death_effect,
                sounds,
            });
        }
    }
    rows.sort_unstable_by_key(|row| row.values.id);
    if let Some(counts) = &mut report.looks {
        counts.skipped_no_descriptor = skipped;
        counts.emitted = rows.len();
    }
    package.add(vec![ValidatedAsset::toml(
        SOURCE,
        AssetKind::Table,
        Role::Client,
        &TableSource { row: rows },
    )?])
}

fn resolve_effect_plug(
    index: &ClientIndex,
    package: &Package,
    report: &mut Report,
    source: &str,
    row: u32,
    path: &str,
) -> Option<AssetId> {
    let file = index
        .lookup(path)
        .filter(|file| file.class() == FileClass::Data)?;
    if extension(file.key()) != Some("n3fxplug") {
        // MAP-327 (Q-2633): a stock client reads such a file as an effect plug, finds no usable entry and attaches
        // nothing; so does the converted look.
        report.warnings.insert(Warning {
            file: source.to_owned(),
            class: WarningClass::KnownDefect,
            reason: format!(
                "MAP-327 (Q-2633): looks row {row}: the effect column names a file that isn't an effect plug ({path}); \
                 nothing is attached"
            ),
        });
        return None;
    }
    if let Ok(id) = Target::EffectPlug.asset_id(file.key())
        && package
            .asset(&id)
            .is_some_and(|asset| asset.kind == AssetKind::Effect)
    {
        return Some(id);
    }
    report.missing_references.insert(MissingReference {
        file: Some(source.to_owned()),
        reference: path.to_owned(),
        reason: MissingReason::FailedToConvert,
    });
    None
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::test_support::{Client, tbl, text};

    /// A looks row (51g §2.10): `label` and joint path, with (1-based column, value) integer cells; the rest 0 or
    /// empty, opacity 100 percent.
    fn row(id: u32, label: &str, values: &[(usize, i32)]) -> Vec<Cell> {
        COLUMNS
            .iter()
            .enumerate()
            .map(|(index, column)| {
                let column_number = index + 1;
                let value = values
                    .iter()
                    .find(|(named, _)| *named == column_number)
                    .map(|(_, value)| *value);
                match (column_number, column) {
                    (1, _) => Cell::U32(id),
                    (2, _) => text(label),
                    (3, _) => text("Chr\\Synthetic.N3Joint"),
                    (_, Column::String) => text(""),
                    (_, Column::I32) => Cell::I32(value.unwrap_or(0)),
                    _ => Cell::U8(u8::try_from(value.unwrap_or(100)).unwrap()),
                }
            })
            .collect()
    }

    fn values(table: &Parsed<LooksTable>, id: u32) -> &RowValues {
        &table.data.rows[&id].values
    }

    /// MAP-214 and MAP-231 (with MAP-327's `label`): `selectable` = column 33 ≠ 2, `remove_on_death` = column 33 =
    /// 1, `turns` = column 35 ≠ 0, `name_always` = column 36 = 1 on NPC rows only, `opacity` = columns 37 × 38 in
    /// percent, `label` cut to 64 bytes. Synthetic tables through the stock table reader and the looks reader.
    #[test]
    fn map_214_231_327_looks_columns() {
        let long = "L".repeat(70);
        let client = Client::new();
        client
            .file(
                "Data/npc_looks.tbl",
                tbl(
                    &COLUMNS,
                    &[
                        row(
                            6700,
                            "Synthetic bridge",
                            &[(33, 2), (35, 0), (36, 1), (37, 50), (38, 50)],
                        ),
                        row(300, &long, &[(33, 1), (35, 1), (36, 0)]),
                    ],
                ),
            )
            .file(
                "Data/upc_defaultlooks.tbl",
                tbl(
                    &COLUMNS,
                    &[row(1, "Synthetic player", &[(33, 0), (35, 1), (36, 1)])],
                ),
            );
        let index = client.index();
        let read = |path: &str| LooksFormat.read_named(path, index.open(path).unwrap()).unwrap();
        let npcs = read(NPC_TABLE);
        let bridge = values(&npcs, 6700);
        assert!(!bridge.selectable && !bridge.remove_on_death && !bridge.turns && bridge.name_always);
        assert_eq!(bridge.opacity, 0.25);
        let other = values(&npcs, 300);
        assert!(other.selectable && other.remove_on_death && other.turns && !other.name_always);
        assert_eq!(other.label, "L".repeat(64));
        let players = read(PLAYER_TABLE);
        let player = values(&players, 1);
        assert!(player.selectable && player.turns && !player.name_always);
        assert_eq!((player.body, player.label.as_str()), (1, "Synthetic player"));
    }
}
