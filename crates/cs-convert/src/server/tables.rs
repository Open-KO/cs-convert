//! MAP-258 to MAP-263 table sources and profile schemas.

use std::{
    collections::{BTreeMap, BTreeSet},
    path::Path,
};

use cs_formats::table::{
    ColumnDef, ColumnType, FloatType, IntType, KeyType, RowInput, ScalarType, Schema, TableBuilder,
};
use cs_pack_core::{AssetKind, Role};
use cs_profile::EngineTables;
use ko_formats::{
    server_export::{LEVEL_TABLE_EDITED, Row, Severity, Table},
    tbl,
};
use serde::Serialize;
use toml::{Table as SourceRow, Value};

use super::{ServerData, ServerReport, integer, map_cell};
use crate::{asset::ValidatedAsset, plugin::FormatResult, raw_table, writer::Package};

pub(super) type Columns = &'static [(&'static str, &'static str, IntType)];

const ITEM: Columns = &[
    ("num", "Num", IntType::U32),
    ("kind", "Kind", IntType::U8),
    ("slot", "Slot", IntType::U8),
    ("damage", "Damage", IntType::I16),
    ("delay", "Delay", IntType::I16),
    ("range", "Range", IntType::I16),
    ("duration", "Duration", IntType::I16),
    ("ac", "Ac", IntType::I16),
    ("hit_rate", "Hitrate", IntType::I16),
    ("evasion_rate", "Evasionrate", IntType::I16),
    ("fire_damage", "FireDamage", IntType::U8),
    ("ice_damage", "IceDamage", IntType::U8),
    ("lightning_damage", "LightningDamage", IntType::U8),
    ("poison_damage", "PoisonDamage", IntType::U8),
    ("hp_drain", "HPDrain", IntType::U8),
    ("mp_damage", "MPDamage", IntType::U8),
    ("mp_drain", "MPDrain", IntType::U8),
    ("mirror_damage", "MirrorDamage", IntType::U8),
    ("str_b", "StrB", IntType::I16),
    ("sta_b", "StaB", IntType::I16),
    ("dex_b", "DexB", IntType::I16),
    ("int_b", "IntelB", IntType::I16),
    ("cha_b", "ChaB", IntType::I16),
    ("max_hp_b", "MaxHpB", IntType::I16),
    ("max_mp_b", "MaxMpB", IntType::I16),
    ("dagger_ac", "DaggerAc", IntType::I16),
    ("sword_ac", "SwordAc", IntType::I16),
    ("mace_ac", "MaceAc", IntType::I16),
    ("axe_ac", "AxeAc", IntType::I16),
    ("spear_ac", "SpearAc", IntType::I16),
    ("bow_ac", "BowAc", IntType::I16),
    ("fire_r", "FireR", IntType::I16),
    ("cold_r", "ColdR", IntType::I16),
    ("lightning_r", "LightningR", IntType::I16),
    ("magic_r", "MagicR", IntType::I16),
    ("poison_r", "PoisonR", IntType::I16),
    ("curse_r", "CurseR", IntType::I16),
    ("race", "Race", IntType::U8),
    ("class", "Class", IntType::U8),
    ("req_level", "ReqLevel", IntType::U8),
    ("buy_price", "BuyPrice", IntType::I32),
    ("sell_flag", "SellPrice", IntType::I32),
    ("weight", "Weight", IntType::I16),
];

const COEFFICIENT: &[(&str, &str)] = &[
    ("short_sword", "ShortSword"),
    ("sword", "Sword"),
    ("axe", "Axe"),
    ("club", "Club"),
    ("spear", "Spear"),
    ("pole", "Pole"),
    ("staff", "Staff"),
    ("bow", "Bow"),
    ("hp", "Hp"),
    ("mp", "Mp"),
    ("sp", "Sp"),
    ("ac", "Ac"),
    ("hitrate", "Hitrate"),
    ("evasionrate", "Evasionrate"),
];

const MONSTER_ITEM: Columns = &[
    ("index", "sIndex", IntType::I32),
    ("item_1", "iItem01", IntType::I32),
    ("item_2", "iItem02", IntType::I32),
    ("item_3", "iItem03", IntType::I32),
    ("item_4", "iItem04", IntType::I32),
    ("item_5", "iItem05", IntType::I32),
    ("chance_1", "sPersent01", IntType::I16),
    ("chance_2", "sPersent02", IntType::I16),
    ("chance_3", "sPersent03", IntType::I16),
    ("chance_4", "sPersent04", IntType::I16),
    ("chance_5", "sPersent05", IntType::I16),
];

/// MAP-261: the shared price projection of `ITEM`.
pub(crate) const ITEM_PRICES_TABLE: &str = "ko/item_prices";
const ITEM_PRICES: Columns = &[
    ("num", "Num", IntType::U32),
    ("buy_price", "BuyPrice", IntType::I32),
    ("sell_flag", "SellPrice", IntType::I32),
];

pub(crate) fn item_prices_schema() -> FormatResult<Schema> {
    let mut columns: Vec<_> = int_columns(ITEM_PRICES).collect();
    columns[0].key = true;
    Ok(Schema::new(columns)?)
}

/// KOP-123: without a server export the shared price table is empty.
pub(crate) fn write_empty_item_prices(package: &mut Package) -> FormatResult<()> {
    package.add(vec![
        raw_table::extended_schema(ITEM_PRICES_TABLE, &item_prices_schema()?, [])?,
        ValidatedAsset::toml(
            &format!("tables/{ITEM_PRICES_TABLE}.toml"),
            AssetKind::Table,
            Role::Both,
            &SourceRow::from_iter([("row".into(), Value::Array(Vec::new()))]),
        )?,
    ])
}

const SKILL_HOME: Columns = &[
    // The engine table format supports u32 keys. HOME validates Nation as u8.
    ("nation", "Nation", IntType::U32),
    ("battle_x", "BattleZoneX", IntType::I32),
    ("battle_z", "BattleZoneZ", IntType::I32),
    ("free_x", "FreeZoneX", IntType::I32),
    ("free_z", "FreeZoneZ", IntType::I32),
];

pub(super) fn int_columns(columns: Columns) -> impl Iterator<Item = ColumnDef> {
    columns
        .iter()
        .map(|&(name, _, ty)| ColumnDef::scalar(name, ScalarType::int(ty)))
}

pub(super) fn mapped_row(table: &Table, row: &Row, columns: Columns) -> SourceRow {
    columns
        .iter()
        .map(|&(name, stock, _)| (name.into(), cell(table, row, stock)))
        .collect()
}

pub(super) fn cell(table: &Table, row: &Row, column: &str) -> Value {
    map_cell(table.cell(row, column).expect("export schema column"))
}

pub(crate) fn write_source(
    name: &str,
    role: Role,
    rows: Vec<SourceRow>,
    package: &mut Package,
    report: &mut ServerReport,
) -> FormatResult<()> {
    let document = SourceRow::from_iter([(
        "row".into(),
        Value::Array(rows.into_iter().map(Value::Table).collect()),
    )]);
    package.add(vec![ValidatedAsset::toml(
        &format!("tables/{name}.toml"),
        AssetKind::Table,
        role,
        &document,
    )?])?;
    report.tables.insert(name.to_owned());
    Ok(())
}

pub(super) fn valid_row(
    schema: &Schema,
    source: &SourceRow,
    table: &Table,
    row: &Row,
    report: &mut ServerReport,
) -> FormatResult<bool> {
    let key = row
        .cells
        .first()
        .map_or_else(|| "<missing>".into(), |cell| map_cell(cell).to_string());
    valid_at(schema, source, &table.file, row.line, &key, report)
}

fn valid_at(
    schema: &Schema,
    source: &SourceRow,
    file: &Path,
    line: usize,
    key: &str,
    report: &mut ServerReport,
) -> FormatResult<bool> {
    let mut input = RowInput::new(line);
    for (name, value) in source {
        input.push(name, raw_table::source_value(value.clone())?, None);
    }
    let mut builder = TableBuilder::new(schema);
    builder.push_row(input);
    for error in builder.errors() {
        report.find(
            Severity::Error,
            file,
            line,
            error.column.as_deref(),
            format!("source key {key}: mapped value: {}", error.kind),
        );
    }
    Ok(builder.errors().is_empty())
}

pub(super) fn write_profile(
    name: &str,
    schema: &Schema,
    table: &Table,
    map: impl Fn(&Row) -> SourceRow,
    report: &mut ServerReport,
    package: &mut Package,
) -> FormatResult<()> {
    let mut rows = Vec::new();
    for row in &table.rows {
        let mapped = map(row);
        if valid_row(schema, &mapped, table, row, report)? {
            rows.push(mapped);
        }
    }
    let key = &schema.columns()[0].name;
    rows.sort_by_key(|row| row[key].as_integer());
    write_schema(name, schema, package)?;
    write_source(name, Role::Server, rows, package, report)
}

pub(super) fn write_schema(name: &str, schema: &Schema, package: &mut Package) -> FormatResult<()> {
    package.add(vec![raw_table::extended_schema(name, schema, [])?])
}

/// Read keys from a table already emitted by the client converter.
pub(super) fn client_keys(package: &Package, name: &str) -> FormatResult<BTreeSet<u32>> {
    let id = format!("tables/{name}.toml").parse()?;
    let Some(asset) = package.asset(&id) else {
        return Ok(BTreeSet::new());
    };
    #[derive(serde::Deserialize)]
    struct Key {
        id: u32,
    }
    #[derive(serde::Deserialize)]
    struct Rows {
        row: Vec<Key>,
    }
    let rows: Rows = toml::from_str(std::str::from_utf8(&asset.bytes)?)?;
    Ok(rows.row.into_iter().map(|row| row.id).collect())
}

/// Q-2091: a drop group's table id.
const GROUP_TABLE: i64 = 1_000_000;
const GROUP_SLOTS: i32 = 30;

fn group_id(number: i32) -> Option<u32> {
    u32::try_from(GROUP_TABLE + i64::from(number)).ok()
}

/// MAP-419: make one drop table per monster-item row once the pin supports both schemas.
pub(super) fn write_drops(
    data: &ServerData,
    raw: &raw_table::Sources,
    report: &mut ServerReport,
    package: &mut Package,
    engine: &EngineTables,
    items: Option<&cs_formats::table::Table>,
) -> FormatResult<(BTreeSet<i32>, Vec<SourceRow>)> {
    if engine.get("drop_tables").is_none() || engine.get("drop_entries").is_none() {
        return Ok((BTreeSet::new(), Vec::new()));
    }
    let mut ids = BTreeSet::new();
    let mut tables = Vec::new();
    let mut entries = Vec::new();
    // Q-2091: with `MAKE_ITEM_GROUP` (the 1.298-era data), pair 1 values of 100 or more and every pair 2 value are
    // group numbers, each group a `one_of` table of its own.
    let group_source = data.export.tables.get("MAKE_ITEM_GROUP");
    let groups: Option<BTreeMap<i32, &Row>> = group_source.map(|source| {
        source
            .rows
            .iter()
            .map(|row| (integer(source, row, "iItemGroupNum"), row))
            .collect()
    });
    let mut referenced = BTreeSet::new();
    let mut missing = BTreeSet::new();
    if let Some(table) = data.export.tables.get("K_MONSTER_ITEM") {
        ids.extend(
            table
                .rows
                .iter()
                .map(|row| integer(table, row, "sIndex"))
                .filter(|id| *id >= 0),
        );
        let mut seen = BTreeSet::new();
        for row in &table.rows {
            let id = integer(table, row, "sIndex");
            if id < 0 {
                report.row_warning(
                    table,
                    row,
                    "sIndex",
                    format!("MAP-419 key {id}: drop table ID is negative"),
                );
                continue;
            }
            if !seen.insert(id) {
                continue;
            }
            tables.push(SourceRow::from_iter([
                ("id".into(), id.into()),
                ("mode".into(), "each".into()),
                ("rolls".into(), 1.into()),
            ]));
            let mut index = 0;
            for (pair, (_, item_column, _)) in MONSTER_ITEM[1..6].iter().enumerate() {
                let number = integer(table, row, item_column);
                if number == 0 {
                    continue;
                }
                let chance = integer(table, row, MONSTER_ITEM[6 + pair].1).clamp(0, 10_000) * 100;
                if let Some(groups) = &groups
                    && (pair == 1 || (pair == 0 && number >= 100))
                {
                    let group = group_id(number).filter(|group| {
                        groups.contains_key(&number) && !ids.contains(&i32::try_from(*group).unwrap_or(-1))
                    });
                    let Some(group) = group else {
                        if missing.insert(number) {
                            report.row_warning(
                                table,
                                row,
                                item_column,
                                format!(
                                    "MAP-419 key {id}: group {number}: no usable MAKE_ITEM_GROUP row (Q-2091)"
                                ),
                            );
                        }
                        continue;
                    };
                    referenced.insert(number);
                    entries.push(SourceRow::from_iter([
                        ("table".into(), id.into()),
                        ("index".into(), index.into()),
                        ("kind".into(), "table".into()),
                        ("value".into(), group.into()),
                        ("chance".into(), chance.into()),
                        ("count_min".into(), 1.into()),
                        ("count_max".into(), 1.into()),
                    ]));
                    index += 1;
                    continue;
                }
                let refused = if pair == 0 && u16::try_from(number).is_err() {
                    Some("production code is outside u16")
                } else if pair != 0
                    && !u32::try_from(number).is_ok_and(|key| super::items::resolves_item_number(items, key))
                {
                    Some("item number does not resolve under the item profile")
                } else {
                    None
                };
                if let Some(reason) = refused {
                    report.row_warning(
                        table,
                        row,
                        item_column,
                        format!("MAP-419 key {id}: {number}: {reason}"),
                    );
                    continue;
                }
                let count = if pair != 0 && (391_010_000..=392_009_999).contains(&number) {
                    20
                } else {
                    1
                };
                entries.push(SourceRow::from_iter([
                    ("table".into(), id.into()),
                    ("index".into(), index.into()),
                    ("kind".into(), if pair == 0 { "produce" } else { "item" }.into()),
                    ("value".into(), number.into()),
                    ("chance".into(), chance.into()),
                    ("count_min".into(), count.into()),
                    ("count_max".into(), count.into()),
                ]));
                index += 1;
            }
        }
    }
    // Q-2091: each referenced group, slot k of 30 at weight 33,400 (slots 1–10) or 33,300 (stock's u mod 30 over
    // 0–9999); an empty slot, or a number that is not an item, gives nothing.
    if let (Some(source), Some(groups)) = (group_source, &groups) {
        for number in referenced {
            let (Some(id), Some(row)) = (group_id(number), groups.get(&number)) else {
                continue;
            };
            tables.push(SourceRow::from_iter([
                ("id".into(), id.into()),
                ("mode".into(), "one_of".into()),
                ("rolls".into(), 1.into()),
            ]));
            for slot in 1..=GROUP_SLOTS {
                let column = format!("iItem_{slot}");
                let mut item = integer(source, row, &column);
                if item != 0
                    && !u32::try_from(item).is_ok_and(|key| super::items::resolves_item_number(items, key))
                {
                    report.row_warning(
                        source,
                        row,
                        &column,
                        format!(
                            "MAP-419 group {number} slot {slot}: {item}: item number does not resolve under the \
                             item profile; the slot gives nothing"
                        ),
                    );
                    item = 0;
                }
                let count = if (391_010_000..=392_009_999).contains(&item) {
                    20
                } else {
                    1
                };
                entries.push(SourceRow::from_iter([
                    ("table".into(), id.into()),
                    ("index".into(), (slot - 1).into()),
                    ("kind".into(), "item".into()),
                    ("value".into(), item.into()),
                    ("chance".into(), if slot <= 10 { 33_400 } else { 33_300 }.into()),
                    ("count_min".into(), count.into()),
                    ("count_max".into(), count.into()),
                ]));
            }
        }
    }
    let variants = super::items::item_table(package, "item_variants")?;
    let recipes =
        super::items::write_exchange_drops(raw, items, variants.as_ref(), report, &mut tables, &mut entries);
    write_source("drop_tables", Role::Server, tables, package, report)?;
    write_source("drop_entries", Role::Server, entries, package, report)?;
    Ok((ids, recipes))
}

pub(super) fn write_zone_roles(
    output: &super::zones::ZonesOutput,
    report: &mut ServerReport,
    package: &mut Package,
) -> FormatResult<()> {
    let zone = ColumnDef::scalar("zone", ScalarType::int(IntType::U32));
    write_schema("ko/frontier", &Schema::new(vec![zone.clone().key()])?, package)?;
    write_source(
        "ko/frontier",
        Role::Server,
        output
            .frontier_zone
            .into_iter()
            .map(|id| SourceRow::from_iter([("zone".into(), u32::from(id).into())]))
            .collect(),
        package,
        report,
    )?;

    let u32_column = |name| ColumnDef::scalar(name, ScalarType::int(IntType::U32));
    // MAP-257: keyed by (zone, tx, tz), the key KOP-223's `kill_points` looks the death tile up by.
    let schema = Schema::with_constraints(
        vec![zone, u32_column("tx"), u32_column("tz")],
        Some(vec!["zone".into(), "tx".into(), "tz".into()]),
        Vec::new(),
        Vec::new(),
    )?;
    write_schema("ko/double_point_tiles", &schema, package)?;
    let rows = output
        .double_point_tiles
        .iter()
        .map(|&[zone, tx, tz]| {
            Ok(SourceRow::from_iter([
                ("zone".into(), zone.into()),
                ("tx".into(), tx.into()),
                ("tz".into(), tz.into()),
            ]))
        })
        .collect::<FormatResult<_>>()?;
    write_source("ko/double_point_tiles", Role::Server, rows, package, report)
}

/// MAP-259 (Q-1331): where the level curve came from, and each level whose two sources differ.
#[derive(Debug, Default, Serialize)]
pub(crate) struct LevelCurve {
    /// Whether the client's `Data\Player_experience.tbl` was read.
    client_table: bool,
    client_levels: usize,
    export_levels: usize,
    /// Levels the client table lacks, taken from `LEVEL_UP`.
    from_export: Vec<i64>,
    differing: Vec<LevelDifference>,
    /// Q-2358: with a later client, the client table's levels `LEVEL_UP` lacks, not written.
    #[serde(skip_serializing_if = "Vec::is_empty")]
    not_written: Vec<i64>,
}

#[derive(Debug, Serialize)]
struct LevelDifference {
    level: i64,
    client: i64,
    export: i64,
}

const CLIENT_LEVELS: &str = "data/player_experience.tbl";

fn tbl_integer(cell: &tbl::Cell) -> Option<i64> {
    Some(match cell {
        tbl::Cell::I8(v) => i64::from(*v),
        tbl::Cell::U8(v) => i64::from(*v),
        tbl::Cell::I16(v) => i64::from(*v),
        tbl::Cell::U16(v) => i64::from(*v),
        tbl::Cell::I32(v) => i64::from(*v),
        tbl::Cell::U32(v) => i64::from(*v),
        // Q-2358: 2613's experience table holds 64-bit values.
        tbl::Cell::I64(v) => *v,
        _ => return None,
    })
}

/// `a–b` ranges of ascending levels, for report text.
fn level_ranges(levels: &[i64]) -> String {
    let mut ranges: Vec<(i64, i64)> = Vec::new();
    for &level in levels {
        match ranges.last_mut() {
            Some((_, end)) if *end + 1 == level => *end = level,
            _ => ranges.push((level, level)),
        }
    }
    ranges
        .iter()
        .map(|&(start, end)| {
            if start == end {
                start.to_string()
            } else {
                format!("{start}–{end}")
            }
        })
        .collect::<Vec<_>>()
        .join(", ")
}

/// MAP-259 (Q-1331): one `levels` row per level of `LEVEL_UP` or the client's experience table; the client's value
/// wins where both hold a level. SVD-112's warning names the levels the client table supplies. Q-2358: a client value
/// of any integer width is read; a level both hold whose client value is unusable is an error, never the export's;
/// with a later client only `LEVEL_UP`'s levels are written.
fn write_levels(
    data: &ServerData,
    raw: &raw_table::Sources,
    report: &mut ServerReport,
    package: &mut Package,
    engine: &EngineTables,
) -> FormatResult<()> {
    enum Source<'a> {
        Client { line: usize, experience: i64 },
        Export(&'a Row),
    }
    let level_table = &data.export.tables["LEVEL_UP"];
    let client_file = Path::new(CLIENT_LEVELS);
    let client_table = raw.table("player_experience");
    let export: BTreeMap<i64, &Row> = level_table
        .rows
        .iter()
        .map(|row| (i64::from(integer(level_table, row, "level")), row))
        .collect();
    let mut client = BTreeMap::new();
    let mut unusable = BTreeSet::new();
    if let Some(table) = client_table {
        for (line, level) in (1..).zip(&table.row_order) {
            match table.rows[level].get(1).and_then(tbl_integer) {
                Some(experience) => {
                    client.insert(i64::from(*level), (line, experience));
                }
                // Q-2358: falling back to the export's value would give a realm in which one kill is a level.
                None if export.contains_key(&i64::from(*level)) => {
                    unusable.insert(i64::from(*level));
                    report.find(
                        Severity::Error,
                        client_file,
                        line,
                        Some("required_experience"),
                        format!("MAP-259 (Q-2358) level {level}: client experience is not an integer"),
                    );
                }
                None => report.find(
                    Severity::Warning,
                    client_file,
                    line,
                    Some("required_experience"),
                    format!("MAP-259 level {level}: client experience is not an integer; ignored"),
                ),
            }
        }
    }
    // Q-2358: with a later client, the level cap stays the server data's (WLD-094).
    let not_written: Vec<i64> = if raw.later() {
        client
            .keys()
            .copied()
            .filter(|level| !export.contains_key(level))
            .collect()
    } else {
        Vec::new()
    };
    client.retain(|level, _| !not_written.contains(level));
    let mut curve = LevelCurve {
        client_table: client_table.is_some(),
        client_levels: client.len() + not_written.len(),
        export_levels: export.len(),
        not_written,
        ..LevelCurve::default()
    };
    let mut levels = BTreeMap::new();
    for (&level, row) in &export {
        let exported = i64::from(integer(level_table, row, "Exp"));
        match client.get(&level) {
            Some(&(_, value)) if value != exported => curve.differing.push(LevelDifference {
                level,
                client: value,
                export: exported,
            }),
            Some(_) => {}
            None if unusable.contains(&level) => {}
            None => curve.from_export.push(level),
        }
        levels.insert(level, Source::Export(row));
    }
    let both: Vec<_> = client
        .keys()
        .copied()
        .filter(|level| export.contains_key(level))
        .collect();
    for (&level, &(line, experience)) in &client {
        levels.insert(level, Source::Client { line, experience });
    }

    let schema = engine.get("levels").expect("engine schema");
    let mut rows = Vec::new();
    let mut failed = false;
    for (expected, (level, source)) in (1..).zip(levels) {
        if unusable.contains(&level) {
            failed = true;
            continue;
        }
        let (file, line, experience) = match source {
            Source::Client { line, experience } => (client_file, line, experience),
            Source::Export(row) => (
                level_table.file.as_path(),
                row.line,
                i64::from(integer(level_table, row, "Exp")),
            ),
        };
        if failed || level != expected {
            report.find(
                Severity::Error,
                file,
                line,
                Some("level"),
                if failed {
                    "preceding level could not be converted".to_owned()
                } else {
                    format!("missing preceding level {expected}")
                },
            );
            failed = true;
            continue;
        }
        let row = SourceRow::from_iter([
            ("level".into(), level.into()),
            ("experience".into(), experience.into()),
        ]);
        if valid_at(schema, &row, file, line, &level.to_string(), report)? {
            rows.push(row);
        } else {
            failed = true;
        }
    }
    // SVD-112 (Q-1331): the edited-table warning also names the levels the client table supplies instead.
    if !both.is_empty()
        && let Some(finding) = report
            .findings
            .iter_mut()
            .find(|finding| finding.file == level_table.file && finding.reason.ends_with(LEVEL_TABLE_EDITED))
    {
        finding.reason.push_str(&format!(
            "; MAP-259 takes the client's experience table for levels {} (Q-1331)",
            level_ranges(&both)
        ));
    }
    report.level_curve = Some(curve);
    write_source("levels", Role::Both, rows, package, report)
}

pub(super) fn write(
    data: &ServerData,
    raw: &raw_table::Sources,
    numbering: &super::zones::ZoneNumbering,
    zones_output: &super::zones::ZonesOutput,
    report: &mut ServerReport,
    package: &mut Package,
    engine: &EngineTables,
) -> FormatResult<()> {
    let tables = &data.export.tables;
    let zone_servers = &zones_output.zone_servers;
    // MAP-262: each zone's `cell_size` is the cell size of its MAP-257 walk grid (null without one).
    let mut cell_sizes = BTreeMap::new();
    for (&id, server) in zone_servers {
        let Some(grid) = &server.walk_grid else { continue };
        if let Some(asset) = zones_output
            .assets
            .iter()
            .find(|asset| asset.id.to_string() == *grid)
        {
            let grid = cs_formats::walk::WalkGrid::from_slice(&asset.bytes)?;
            cell_sizes.insert(id, grid.header.cell_size);
        }
    }
    write_levels(data, raw, report, package, engine)?;

    let home = &tables["HOME"];
    let mut columns: Vec<_> = int_columns(SKILL_HOME).collect();
    columns[0].key = true;
    write_profile(
        "ko/skill_home",
        &Schema::new(columns)?,
        home,
        |row| mapped_row(home, row, SKILL_HOME),
        report,
        package,
    )?;

    let coefficient = &tables["COEFFICIENT"];
    let schema = Schema::new(
        std::iter::once(
            ColumnDef::scalar(
                "class",
                ScalarType::Int {
                    ty: IntType::U32,
                    min: Some(0),
                    max: Some(i128::from(u16::MAX)),
                },
            )
            .key(),
        )
        .chain(
            COEFFICIENT
                .iter()
                .map(|(name, _)| ColumnDef::scalar(name, ScalarType::float(FloatType::F64))),
        )
        .collect(),
    )?;
    write_profile(
        "ko/coefficient",
        &schema,
        coefficient,
        |row| {
            std::iter::once(("class".into(), cell(coefficient, row, "sClass")))
                .chain(
                    COEFFICIENT
                        .iter()
                        .map(|&(name, stock)| (name.into(), cell(coefficient, row, stock))),
                )
                .collect()
        },
        report,
        package,
    )?;
    let classes: BTreeSet<_> = coefficient
        .rows
        .iter()
        .map(|row| integer(coefficient, row, "sClass"))
        .collect();
    for class in (101..=112)
        .chain(201..=212)
        .filter(|class| !classes.contains(class))
    {
        report.find(
            Severity::Warning,
            &coefficient.file,
            1,
            Some("sClass"),
            format!("client class {class} has no coefficient row; output leaves its factors unspecified"),
        );
    }

    let item = &tables["ITEM"];
    let mut columns: Vec<_> = int_columns(ITEM).collect();
    columns[0].key = true;
    write_profile(
        "ko/item_combat",
        &Schema::new(columns)?,
        item,
        |row| mapped_row(item, row, ITEM),
        report,
        package,
    )?;
    // MAP-261: project `num`, `buy_price` and `sell_flag` into `ko/item_prices` (role both) for KOP-123.
    let price_schema = item_prices_schema()?;
    let mut prices = Vec::new();
    for row in &item.rows {
        let mapped = mapped_row(item, row, ITEM_PRICES);
        if valid_row(&price_schema, &mapped, item, row, report)? {
            prices.push(mapped);
        }
    }
    prices.sort_by_key(|row| row["num"].as_integer());
    write_schema(ITEM_PRICES_TABLE, &price_schema, package)?;
    write_source(ITEM_PRICES_TABLE, Role::Both, prices, package, report)?;
    if let Some(drops) = tables.get("K_MONSTER_ITEM") {
        let mut columns: Vec<_> = int_columns(MONSTER_ITEM).collect();
        columns[0].key = true;
        write_profile(
            "ko/monster_item",
            &Schema::new(columns)?,
            drops,
            |row| mapped_row(drops, row, MONSTER_ITEM),
            report,
            package,
        )?;
    }

    let zone_table = &tables["ZONE_INFO"];
    let mut zones = BTreeMap::new();
    let mut respawns = BTreeMap::new();
    let respawn_sources = RespawnSources::new(tables);
    let mut zone_rows: Vec<_> = zone_table.rows.iter().collect();
    zone_rows.sort_by_key(|row| integer(zone_table, row, "ZoneNo"));
    for row in zone_rows {
        let number = integer(zone_table, row, "ZoneNo");
        let stock_id = u16::try_from(number).ok();
        let Some(id) = stock_id.and_then(|stock_id| numbering.resolve_converted(stock_id)) else {
            let mapped = stock_id.and_then(super::zones::ZoneNumbering::map_stock_zone);
            let reason = match mapped {
                Some(id) if numbering.is_converted(id) => {
                    format!("CS zone {id} already maps to another server zone")
                }
                Some(id) => format!("client zone {id} was not converted"),
                None => format!("stock zone {number} has no representable CS zone ID"),
            };
            report.row_warning(
                zone_table,
                row,
                "ZoneNo",
                format!("{reason}; server zone, spawns, events and respawns are skipped"),
            );
            continue;
        };
        if !zone_servers.contains_key(&id) {
            continue;
        }
        let cell_size = cell_sizes.get(&id).copied();
        let id = u32::from(id);
        let mut zone = SourceRow::from_iter([("zone".into(), id.into())]);
        if let Some(cell_size) = cell_size {
            zone.insert("cell_size".into(), f64::from(cell_size).into());
        }
        zones.insert(
            id,
            zone.into_iter()
                .chain([
                    ("server_zone".into(), number.into()),
                    ("map".into(), cell(zone_table, row, "strZoneName")),
                    (
                        "entry".into(),
                        Value::Array(vec![
                            (f64::from(integer(zone_table, row, "InitX")) / 100.0).into(),
                            (-f64::from(integer(zone_table, row, "InitZ")) / 100.0).into(),
                        ]),
                    ),
                ])
                .collect(),
        );
        for nation in [1, 2] {
            if let Some([x, z, lx, lz]) = respawn_sources.rect(number, nation) {
                let [x, z, lx, lz] = [x, z, lx, lz].map(f64::from);
                let area = [x, -z, x + lx, -(z + lz)];
                let key = id * 10 + nation as u32;
                respawns.insert(
                    key,
                    SourceRow::from_iter([
                        ("id".into(), key.into()),
                        ("zone".into(), id.into()),
                        ("nation".into(), nation.into()),
                        (
                            "area".into(),
                            Value::Array(area.into_iter().map(Value::from).collect()),
                        ),
                        ("whole_metres".into(), true.into()),
                    ]),
                );
            }
        }
    }
    let server_zones = Schema::new(vec![
        ColumnDef::scalar("zone", ScalarType::reference("zones", KeyType::U32)).key(),
        ColumnDef::scalar("server_zone", ScalarType::int(IntType::U16)),
        ColumnDef::scalar("map", ScalarType::String { max_len: 4096 }),
        ColumnDef::new(
            "entry",
            ColumnType::Array {
                item: ScalarType::float(FloatType::F32),
                len: 2,
            },
        ),
        ColumnDef::scalar(
            "cell_size",
            ScalarType::Float {
                ty: FloatType::F32,
                min: Some(0.25),
                max: Some(64.0),
            },
        )
        .nullable(),
    ])?;
    write_schema("ko/server_zone", &server_zones, package)?;
    write_source(
        "ko/server_zone",
        Role::Server,
        zones.into_values().collect(),
        package,
        report,
    )?;
    write_source(
        "respawn_points",
        Role::Server,
        respawns.into_values().collect(),
        package,
        report,
    )
}

pub(super) struct RespawnSources<'a> {
    starts: BTreeMap<i32, (&'a Table, &'a Row)>,
    homes: BTreeMap<i32, (&'a Table, &'a Row)>,
}

impl<'a> RespawnSources<'a> {
    pub(super) fn new(tables: &'a BTreeMap<&'static str, Table>) -> Self {
        let home = &tables["HOME"];
        Self {
            starts: tables
                .get("START_POSITION")
                .into_iter()
                .flat_map(|table| {
                    table
                        .rows
                        .iter()
                        .map(move |row| (integer(table, row, "ZoneID"), (table, row)))
                })
                .collect(),
            homes: home
                .rows
                .iter()
                .map(|row| (integer(home, row, "Nation"), (home, row)))
                .collect(),
        }
    }

    pub(super) fn rect(&self, zone: i32, nation: i32) -> Option<[i32; 4]> {
        if zone == 30 {
            return None;
        }
        if let Some(&(table, row)) = self.starts.get(&zone) {
            let [x, z] = if nation == 1 {
                ["sKarusX", "sKarusZ"]
            } else {
                ["sElmoradX", "sElmoradZ"]
            };
            return Some([x, z, "bRangeX", "bRangeZ"].map(|name| integer(table, row, name)));
        }

        let &(table, row) = self.homes.get(&nation)?;
        let castle = |zone| if zone == 1 { "KarusZone" } else { "ElmoZone" };
        let prefix = match zone {
            zone if zone == nation => castle(zone),
            201.. | 102 => "FreeZone",
            101..=199 => "BattleZone",
            11..=19 => return Some([527, 543, 10, 10]),
            1 | 2 => castle(zone),
            _ => return None,
        };
        Some(["X", "Z", "LX", "LZ"].map(|suffix| integer(table, row, &format!("{prefix}{suffix}"))))
    }
}

#[cfg(test)]
mod tests {
    use std::fs;

    use std::path::Path;

    use ko_formats::server_export::ServerExport;

    use super::RespawnSources;

    /// MAP-259 (Q-2358): the client's experience values are read at any integer width; with a later client only the
    /// export's levels are written, the client's others listed; a level both hold whose client value is unusable is an
    /// error, and neither it nor any level after it is written from the export.
    #[test]
    fn q_2358_the_level_curve_reads_64_bit_values_and_keeps_the_export_s_cap() {
        use ko_formats::tbl::{Cell, Column, Table};
        let root = tempfile::tempdir().unwrap();
        crate::server::templates::menu_tests::export(root.path(), &[], &[]);
        fs::write(root.path().join("LEVEL_UP.csv"), "level,Exp\n1,1\n2,1\n3,1\n").unwrap();
        let export = ServerExport::open(root.path(), None).unwrap();
        let data = crate::server::ServerData::new(
            root.path().to_owned(),
            export,
            crate::server::NpcHostility::Literal,
        );
        let engine = cs_profile::engine::engine_tables().unwrap();
        let big = 12_345_678_901_i64;
        let levels = |column: Column, experience: Vec<Cell>, later: bool| {
            let rows: Vec<Vec<Cell>> = (1_u32..)
                .zip(experience)
                .map(|(level, value)| vec![Cell::U32(level), value])
                .collect();
            let bytes = crate::test_support::tbl(&[Column::U32, column], &rows);
            let mut raw = crate::raw_table::Sources::default();
            raw.insert_fixture("player_experience", Table::from_slice(&bytes).unwrap());
            raw.set_later(later);
            let mut report = data.report();
            let mut package = crate::writer::Package::default();
            super::write_levels(&data, &raw, &mut report, &mut package, &engine).unwrap();
            let written: Vec<(i64, i64)> = crate::profile::skill_tables::package_rows(&package, "levels")
                .unwrap()
                .iter()
                .map(|row| {
                    (
                        row["level"].as_integer().unwrap(),
                        row["experience"].as_integer().unwrap(),
                    )
                })
                .collect();
            let curve = serde_json::to_value(report.level_curve.as_ref().unwrap()).unwrap();
            let errors: Vec<String> = report
                .findings
                .iter()
                .filter(|finding| {
                    finding.severity == "error" && finding.file == Path::new(super::CLIENT_LEVELS)
                })
                .map(|finding| finding.reason.clone())
                .collect();
            (written, curve, errors)
        };
        let curve = || vec![Cell::I64(50), Cell::I64(100), Cell::I64(big), Cell::I64(big * 2)];
        let (written, curve_1534, errors) = levels(Column::I64, curve(), false);
        assert_eq!(written, [(1, 50), (2, 100), (3, big), (4, big * 2)]);
        assert!(errors.is_empty(), "{errors:?}");
        assert!(curve_1534.get("not_written").is_none());

        let (written, later, errors) = levels(Column::I64, curve(), true);
        assert_eq!(written, [(1, 50), (2, 100), (3, big)]);
        assert!(errors.is_empty(), "{errors:?}");
        assert_eq!(later["not_written"], serde_json::json!([4]));
        assert_eq!(later["client_levels"], serde_json::json!(4));

        // A value that is not an integer, for levels the export holds.
        let (written, _, errors) = levels(Column::F32, vec![Cell::F32(50.0), Cell::F32(100.0)], true);
        assert!(written.is_empty(), "{written:?}");
        assert!(
            errors
                .iter()
                .any(|error| error.contains("MAP-259 (Q-2358) level 1")),
            "{errors:?}"
        );
    }

    /// KOP-226 (MAP-258): the respawn point of each zone. With a `START_POSITION` row for the zone, that row (the
    /// nation's point and the spread); without one, from the nation's `HOME` row: zone 620 (stock 102) the frontier
    /// point, 610 and 640 (stock 101 and 111) the war point, the home zone the castle point. Zone 300 (stock 30) has
    /// no respawn row even with a `START_POSITION` row: it respawns at its start (Q-1481). The export goes through the
    /// stock export reader.
    #[test]
    fn kop_226_respawn_points_by_zone_q_1481() {
        let root = tempfile::tempdir().unwrap();
        crate::server::templates::menu_tests::export(root.path(), &[], &[]);
        fs::write(
            root.path().join("HOME.csv"),
            "Nation,ElmoZoneX,ElmoZoneZ,ElmoZoneLX,ElmoZoneLZ,KarusZoneX,KarusZoneZ,KarusZoneLX,KarusZoneLZ,\
             FreeZoneX,FreeZoneZ,FreeZoneLX,FreeZoneLZ,BattleZoneX,BattleZoneZ,BattleZoneLX,BattleZoneLZ\n\
             1,11,12,13,14,15,16,17,18,19,20,21,22,23,24,25,26\n\
             2,31,32,33,34,35,36,37,38,39,40,41,42,43,44,45,46\n",
        )
        .unwrap();
        let rects = |start: &str| {
            fs::write(
                root.path().join("START_POSITION.csv"),
                format!("ZoneID,sKarusX,sKarusZ,sElmoradX,sElmoradZ,bRangeX,bRangeZ\n{start}"),
            )
            .unwrap();
            let export = ServerExport::open(root.path(), None).unwrap();
            let sources = RespawnSources::new(&export.tables);
            [1, 2, 30, 101, 102, 111, 15].map(|zone| [1, 2].map(|nation| sources.rect(zone, nation)))
        };
        let [home, el_morad, siege, war, frontier, snow, fixed] = rects("30,1,2,3,4,5,6\n");
        assert_eq!(home, [Some([15, 16, 17, 18]), Some([35, 36, 37, 38])]);
        assert_eq!(el_morad, [Some([11, 12, 13, 14]), Some([31, 32, 33, 34])]);
        assert_eq!(siege, [None, None]);
        assert_eq!(war, [Some([23, 24, 25, 26]), Some([43, 44, 45, 46])]);
        assert_eq!(snow, war);
        assert_eq!(frontier, [Some([19, 20, 21, 22]), Some([39, 40, 41, 42])]);
        assert_eq!(fixed, [Some([527, 543, 10, 10]); 2]);
        // A `START_POSITION` row for the zone wins over the `HOME` rules.
        let [_, _, _, _, frontier, ..] = rects("102,1,2,3,4,5,6\n");
        assert_eq!(frontier, [Some([1, 2, 5, 6]), Some([3, 4, 5, 6])]);
    }
}
