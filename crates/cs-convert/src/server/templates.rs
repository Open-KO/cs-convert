//! MAP-250 to MAP-254 NPC template, combat and name mappings.

use std::collections::{BTreeMap, BTreeSet};

use cs_formats::table::{ColumnDef, IntType, Schema};
use cs_pack_core::Role;
use cs_profile::EngineTables;
use ko_formats::{
    characters::n3chr::Character,
    n3joint::{Layout, Skeleton as StockSkeleton},
    server_export::{RateTable, Row, Severity, Table},
    tbl::{self, Cell},
    text::decode_cp949,
};
use toml::{Table as SourceRow, Value};

use super::{
    NpcHostility, ServerData, ServerReport, integer,
    tables::{self, Columns},
};
use crate::{
    index::{ClientIndex, extension},
    plugin::FormatResult,
    raw_table,
    verify::joints::stock_box,
    writer::Package,
};

/// MAP-250 distinguishes NPC template keys from monster template keys.
pub(super) const NPC_TEMPLATE_OFFSET: u32 = 100_000;
const EXTRA: Columns = &[
    ("ko_act_type", "byActType", IntType::U8),
    ("res_fire", "sFireR", IntType::I16),
    ("res_cold", "sColdR", IntType::I16),
    ("res_lightning", "sLightningR", IntType::I16),
    ("res_magic", "sMagicR", IntType::I16),
    ("res_curse", "sDiseaseR", IntType::I16),
    ("res_poison", "sPoisonR", IntType::I16),
    ("res_light", "sLightR", IntType::I16),
    ("special_attack", "byMagicAttack", IntType::U8),
    ("spell1", "iMagic1", IntType::U32),
    ("spell2", "iMagic2", IntType::U32),
    ("spell3", "iMagic3", IntType::U32),
    ("drop_row", "sItem", IntType::I16),
    ("money", "iMoney", IntType::I32),
    ("loyalty", "iLoyalty", IntType::I32),
    ("rank", "byRank", IntType::U8),
    // MAP-252 (Q-898): not `title`, which `npc_templates` already has in WLD-110's merged template view.
    ("ko_title", "byTitle", IntType::U8),
    ("shop_group", "iSellingGroup", IntType::I32),
];

const COMBAT: Columns = &[
    ("hp_max", "iHpPoint", IntType::U32),
    ("attack", "sDamage", IntType::I32),
    ("defence", "sAc", IntType::I32),
    ("accuracy", "sHitRate", IntType::I32),
    ("evasion", "sEvadeRate", IntType::I32),
    ("attack_range", "byAttackRange", IntType::U8),
    ("search_range", "bySearchRange", IntType::U8),
    ("chase_range", "byTracingRange", IntType::U8),
    ("family", "byFamily", IntType::U16),
    ("experience", "iExp", IntType::U64),
];

fn combat(table: &Table, row: &Row, id: u32, peaceful_mode: bool, npc: bool) -> SourceRow {
    let num = |column| integer(table, row, column);
    let kind = num("byType");
    let act = num("byActType");
    let direct = num("byDirectAttack");
    let mut flags = Vec::new();
    match kind {
        3 => flags.push("boss"),
        4 => flags.push("grid_chase"),
        11..=13 => flags.push("guard"),
        40 => flags.push("healer"),
        50 | 51 | 52 | 55 | 60 | 61 | 99 => flags.push("object"),
        _ => {}
    }
    if matches!(kind, 51 | 52 | 55 | 60) {
        flags.push("invulnerable");
    }
    match direct {
        0 => {
            flags.push("reserve_slot");
            if kind != 40 {
                flags.push("strike_while_tracing");
            }
        }
        2 => flags.extend(["fight_in_range", "ranged_in_outer_range"]),
        _ => {}
    }
    let aggression = if flags.contains(&"object") {
        "peaceful"
    } else if peaceful_mode && flags.contains(&"guard") {
        flags.push("ignore_players");
        "aggressive"
    } else if peaceful_mode && npc {
        "peaceful"
    } else {
        match act {
            1 | 2 => "passive",
            3 | 4 => "passive_family",
            _ => "aggressive",
        }
    };
    let mut source = tables::mapped_row(table, row, COMBAT);
    source.extend(tables::mapped_row(table, row, EXTRA));
    source.extend([
        ("id".into(), id.into()),
        ("mp_max".into(), num("sMpPoint").max(0).into()),
        (
            "attack_interval".into(),
            (f64::from(num("sAttackDelay")) / 1000.0).into(),
        ),
        ("idle_time".into(), (f64::from(num("sStandtime")) / 1000.0).into()),
        (
            "attack_style".into(),
            if direct == 1 { "ranged" } else { "melee" }.into(),
        ),
        ("aggression".into(), aggression.into()),
        (
            "flags".into(),
            Value::Array(flags.into_iter().map(Value::from).collect()),
        ),
    ]);
    for name in ["attack_range", "search_range", "chase_range"] {
        source.insert(
            name.into(),
            f64::from(source[name].as_integer().expect("stock integer") as i32).into(),
        );
    }
    source
}

/// MAP-252 (Q-1792): the converted `npc_combat` schema restates `attack_range` without a default. Every converted
/// template carries its `byAttackRange`, so no converted row needs one, and the package doesn't put 2 m in place of
/// the engine's rule for an unset range (Q-1781). The other engine columns are restated as they are.
fn restated_combat_column(mut column: ColumnDef) -> ColumnDef {
    if column.name == "attack_range" {
        column.default = None;
    }
    column
}

/// MAP-252 (Q-1332): every row's `iExp` by `sSid`, kept and dropped duplicates alike, in file order.
fn row_experience(table: &Table) -> BTreeMap<i32, Vec<i32>> {
    let mut rows: Vec<_> = table.rows.iter().chain(&table.dropped_rows).collect();
    rows.sort_by_key(|row| row.line);
    let mut values = BTreeMap::<_, Vec<_>>::new();
    for row in rows {
        values
            .entry(integer(table, row, "sSid"))
            .or_default()
            .push(integer(table, row, "iExp"));
    }
    values
}

/// MAP-252: the factor between a template's largest and smallest `iExp`, for its warning.
fn factor(smallest: i32, largest: i32) -> String {
    if smallest <= 0 {
        return "factor undefined (smallest 0)".into();
    }
    let ratio = f64::from(largest) / f64::from(smallest);
    if largest % smallest == 0 {
        format!("factor {}", largest / smallest)
    } else {
        format!("factor {ratio:.2}")
    }
}

type Names = BTreeMap<u32, String>;

fn names(index: &ClientIndex, source: &str, report: &mut ServerReport) -> Names {
    let result = index.open(source).and_then(tbl::Table::read);
    let table = match result {
        Ok(table) => table,
        Err(error) => {
            if index.lookup(source).is_some() {
                report.find(Severity::Warning, source.as_ref(), 1, None, format!("client name table could not be read: {error}; using names from the other table where available"));
            }
            return Names::new();
        }
    };
    table
        .rows
        .into_iter()
        .filter_map(|(id, row)| {
            let bytes = row.get(1)?.string_bytes()?;
            // 51g §1: the `_us` name tables hold Windows-1252 text (MAP-251 "the client table's code page").
            Some((id, ko_formats::text::decode_western(bytes).into_owned()))
        })
        .collect()
}

fn stock_looks(index: &ClientIndex) -> Option<tbl::Table> {
    index.open("data/npc_looks.tbl").and_then(tbl::Table::read).ok()
}

fn client_has_weapon(raw: &raw_table::Sources, id: u32) -> bool {
    let Some(base) = raw.table(raw_table::BASE) else {
        return false;
    };
    let base_id = id - id % 1000;
    let Some(row) = base.rows.get(&base_id) else {
        return false;
    };
    let variant = id % 1000;
    if variant == 0 {
        return true;
    }
    let Some(tbl::Cell::U8(extension)) = row.get(1) else {
        return false;
    };
    raw.extensions()
        .iter()
        .any(|(set, table)| *set == *extension && table.rows.contains_key(&variant))
}

/// MAP-251: `body_radius` = `sBulk` / 100 × `sSize` / 100, with `scale` = `sSize` / 100.
pub(super) fn body_radius(bulk: i32, scale: f64) -> f64 {
    f64::from(bulk) / 100.0 * scale
}

/// MAP-251 (Q-1561): the stock model of an NPC looks row (51g §2.10, the rows MAP-327 converts): column 16's whole
/// character's skeleton, else column 3's joint file.
fn looks_skeleton(index: &ClientIndex, cells: &[Cell]) -> Result<StockSkeleton, &'static str> {
    let text = |column: usize| {
        cells
            .get(column - 1)
            .and_then(Cell::string_bytes)
            .and_then(|bytes| decode_cp949(bytes).ok())
            .map(|text| text.into_owned())
            .unwrap_or_default()
    };
    let whole = text(16);
    let skeleton = if whole.is_empty() {
        text(3)
    } else {
        let file = index.open(&whole).map_err(|_| "character file missing")?;
        Character::read(file)
            .map_err(|_| "character file invalid")?
            .skeleton
    };
    let key = index
        .lookup(&skeleton)
        .map(|file| file.key())
        .filter(|key| extension(key) == Some("n3joint"))
        .ok_or("no joint file")?;
    StockSkeleton::read(index.open(key).map_err(|_| "joint file unreadable")?)
        .map_err(|_| "joint file invalid")
}

/// MAP-251 (Q-1561): the stock client's unscaled model radius for looks number `pid` (`sPid`), half its joint box
/// diagonal (51b §2, `verify::joints::stock_box`), or why the template has no stock model.
pub(super) fn model_radius(index: &ClientIndex, looks: &tbl::Table, pid: u32) -> Result<f32, &'static str> {
    let cells = looks.rows.get(&pid).ok_or("no looks row")?;
    let skeleton = looks_skeleton(index, cells)?;
    if skeleton.layout == Layout::Legacy {
        // MAP-102: the stock client cannot load the legacy layout.
        return Err("legacy joint file");
    }
    let radius = stock_box(&skeleton).ok_or("no joints")?.1;
    if !radius.is_finite() {
        return Err("joint box not finite");
    }
    Ok(radius)
}

/// MAP-251 (Q-1561): `reach_radius` = the stock client's model radius × `sSize` / 100, with `scale` = `sSize` / 100;
/// 1 m for a template without a model (51b §2, 51i §4.9).
pub(super) fn reach_radius(model: Option<f32>, scale: f64) -> f64 {
    model.map_or(1.0, |radius| f64::from(radius) * scale)
}

/// 4G: `reach_radius` is 0–100 m.
const MAX_REACH: f64 = 100.0;

/// MAP-251 (Q-1561): the written `reach_radius`, clamped to 4G's 0–100 m and counted in the report rather than
/// dropping the template; the second value is the computed one when it was clamped.
fn clamp_reach(reach: f64) -> (f64, Option<f64>) {
    let clamped = reach.clamp(0.0, MAX_REACH);
    (clamped, (clamped != reach).then_some(reach))
}

// MAP-643: these template types open their feature directly on talk.
pub(super) fn npc_feature(kind: i32) -> Option<&'static str> {
    Some(match kind {
        167 => "board",
        79 => "election",
        80 => "treasury",
        44 => "castle_guard",
        27 => "castle_admin",
        42 => "arenas",
        25 => "cloaks",
        _ => return None,
    })
}

pub(super) fn write(
    data: &mut ServerData,
    index: &ClientIndex,
    raw: &raw_table::Sources,
    report: &mut ServerReport,
    package: &mut Package,
    engine: &EngineTables,
    drop_ids: &BTreeSet<i32>,
) -> FormatResult<BTreeMap<String, String>> {
    const NAME_TABLES: [(&str, &str); 2] = [("mob", "data/mob_us.tbl"), ("npc", "data/npc_us.tbl")];
    let names = NAME_TABLES.map(|(prefix, source)| (prefix, names(index, source, report)));
    // MAP-254 (Q-1962): a client with neither name table takes each template's name from its own server row.
    let server_names = NAME_TABLES
        .iter()
        .all(|(_, source)| index.lookup(source).is_none());
    let looks = tables::client_keys(package, "looks")?;
    let stock_looks_table = stock_looks(index);
    let stock_looks: BTreeSet<u32> = stock_looks_table
        .as_ref()
        .map(|table| table.rows.keys().copied().collect())
        .unwrap_or_default();
    let mut model_radii = BTreeMap::new();
    let template_schema = engine.get("npc_templates").expect("engine schema");
    let combat_base = Schema::new(
        engine
            .get("npc_combat")
            .expect("engine schema")
            .columns()
            .iter()
            .cloned()
            .map(restated_combat_column)
            .collect(),
    )?;
    let combat_schema = Schema::new(
        combat_base
            .columns()
            .iter()
            .cloned()
            .chain(tables::int_columns(EXTRA))
            .collect(),
    )?;
    let skill_ids = tables::client_keys(package, "skills")?;
    let effect_skills: BTreeSet<_> = crate::profile::skill_tables::package_rows(package, "skill_effects")?
        .into_iter()
        .filter_map(|row| u32::try_from(row.get("skill")?.as_integer()?).ok())
        .collect();
    let mut templates = BTreeMap::new();
    let mut combats = BTreeMap::new();
    let mut strings = BTreeMap::new();
    let mut zero_speed = BTreeSet::new();
    let peaceful_mode = matches!(data.hostility, NpcHostility::Peaceful);
    let mut edited_experience = BTreeMap::new();
    let mut rates_set = 0;
    for (name, npc) in [("K_MONSTER", false), ("K_NPC", true)] {
        let table = &data.export.tables[name];
        let rate_table = if npc { RateTable::Npc } else { RateTable::Monster };
        let row_experience = row_experience(table);
        let mut kept = 0;
        for row in &table.rows {
            let num = |column| integer(table, row, column);
            let sid = num("sSid") as u32;
            let id = sid + if npc { NPC_TEMPLATE_OFFSET } else { 0 };
            let peaceful = npc && peaceful_mode;
            let kind = num("byType");
            let pid = num("sPid") as u32;
            let scale = f64::from(num("sSize")) / 100.0;
            let marker = u8::from(pid == 6200);
            let mut template = SourceRow::from_iter([
                ("id".into(), id.into()),
                ("kind".into(), if npc { "npc" } else { "monster" }.into()),
                ("type".into(), kind.into()),
                ("scale".into(), scale.into()),
                ("marker_class".into(), marker.into()),
                // MAP-904: the contest's monument belongs to no nation.
                (
                    "nation".into(),
                    if npc && sid == super::contest::MONUMENT_NPC {
                        0
                    } else {
                        num("byGroup")
                    }
                    .into(),
                ),
                ("level".into(), num("sLevel").into()),
                ("walk_speed".into(), f64::from(num("bySpeed1")).into()),
                ("run_speed".into(), f64::from(num("bySpeed2")).into()),
                ("body_radius".into(), body_radius(num("sBulk"), scale).into()),
                ("attackable".into(), (!peaceful).into()),
            ]);
            // MAP-251 (Q-1561): the stock client's model radius for the template's own looks row × size.
            let model = *model_radii.entry(pid).or_insert_with(|| {
                stock_looks_table
                    .as_ref()
                    .ok_or("no looks table")
                    .and_then(|looks| model_radius(index, looks, pid))
            });
            let (reach, clamped_reach) = clamp_reach(reach_radius(model.ok(), scale));
            template.insert("reach_radius".into(), reach.into());
            if let Some(computed) = clamped_reach {
                report.row_warning(
                    table,
                    row,
                    "sSize",
                    format!("MAP-251 template {id}: reach_radius {computed} m clamped to {reach} m (Q-1561)"),
                );
            }
            // MAP-904 (Q-2691): a supplied row (line 0) of the contest's monument or gate is named after the contest.
            let supplied_name = (npc && row.line == 0)
                .then(|| super::contest::supplied_name(sid))
                .flatten();
            let title = if supplied_name.is_some() {
                None
            } else if server_names {
                // MAP-254 (Q-1962): the row's `strName`, trimmed, as the server source's encoding decoded it
                // (SVD-102, SVD-143); `K_MONSTER` gives `ko.mob.<sSid>`, `K_NPC` gives `ko.npc.<sSid>`.
                let text = super::companions::name(table, row);
                let prefix = NAME_TABLES[usize::from(npc)].0;
                (!text.is_empty()).then(|| (format!("ko.{prefix}.{sid}"), text))
            } else {
                let first = usize::from(kind >= 10);
                [first, 1 - first].into_iter().find_map(|i| {
                    let text = names[i].1.get(&sid)?;
                    let key = format!("ko.{}.{sid}", names[i].0);
                    if !crate::items::untranslated(text) {
                        return Some((key, text.as_str()));
                    }
                    // MAP-673 (Q-2164): an untranslated cp949 client name is mapped empty and reported; it takes
                    // the server row's `strName` when that is plain text.
                    let server = super::companions::name(table, row);
                    let (text, written) = if crate::items::plain_text(server) {
                        (server, "written with the server's strName")
                    } else {
                        ("", "written empty")
                    };
                    report.row_warning(
                        table,
                        row,
                        "sSid",
                        format!("MAP-673: template {id}: untranslated cp949 client name; {written} (Q-2164)"),
                    );
                    Some((key, text))
                })
            };
            if let Some(name) = supplied_name {
                template.insert("name".into(), name.into());
            } else if let Some((key, _)) = &title {
                template.insert("name".into(), key.clone().into());
            } else if server_names {
                report.row_warning(
                    table,
                    row,
                    "strName",
                    format!(
                        "template {id} has no server name and the client has no name tables; output name is null (MAP-254, Q-1962)"
                    ),
                );
            } else {
                report.row_warning(
                    table,
                    row,
                    "sSid",
                    format!("template {id} has no client name; output name is null"),
                );
            }
            let requested_look = if stock_looks.contains(&pid) {
                Some(pid)
            } else {
                stock_looks.first().copied()
            };
            let rendered_look = requested_look.filter(|id| looks.contains(id));
            if rendered_look != Some(pid) {
                // MAP-251 (Q-1235): the key exists but its looks row has no usable character, so the template is
                // kept without a look and its spawns are not converted.
                let undrawable = requested_look == Some(pid) && rendered_look.is_none();
                if undrawable {
                    data.undrawable_templates.insert(id);
                }
                let fallback = rendered_look.map_or_else(
                    || {
                        if undrawable {
                            "output look is null and its spawns are not converted".into()
                        } else {
                            "output look is null".into()
                        }
                    },
                    |id| format!("output uses the first client look {id}"),
                );
                report.row_warning(
                    table,
                    row,
                    "sPid",
                    format!("template {id} look {pid} is unavailable; {fallback}"),
                );
            }
            if let Some(look) = rendered_look {
                template.insert("look".into(), look.into());
            }
            for (target, stock) in [("weapon_right", "iWeapon1"), ("weapon_left", "iWeapon2")] {
                let weapon = num(stock);
                if weapon != 0 {
                    if !client_has_weapon(raw, weapon as u32) {
                        report.row_warning(table, row, stock, format!("weapon {weapon} is absent from client item tables; output keeps its id, with client item fallback"));
                    }
                    template.insert(target.into(), weapon.into());
                }
            }
            let mut combat = combat(table, row, id, peaceful_mode, npc);
            // MAP-252 (Q-1332): the rates file's value, else the smallest `iExp` of the template's rows (SVD-115
            // keeps a row for the other columns only).
            let values = &row_experience[&num("sSid")];
            let smallest = *values.iter().min().expect("the kept row has a value");
            let rate = data
                .rates
                .as_ref()
                .and_then(|rates| rates.experience(rate_table, num("sSid")));
            let experience = rate.map_or(i64::from(smallest), i64::from);
            combat.insert("experience".into(), experience.into());
            let direct = num("byDirectAttack");
            let special = num("byMagicAttack");
            let mut spell = |column: &str, stock: &str| {
                let id = integer(table, row, stock);
                if u32::try_from(id)
                    .is_ok_and(|id| id != 0 && skill_ids.contains(&id) && effect_skills.contains(&id))
                {
                    combat.insert(column.into(), id.into());
                    true
                } else {
                    report.row_warning(
                        table,
                        row,
                        stock,
                        format!("MAP-505: {column} left null; spell {id} has no usable effect"),
                    );
                    false
                }
            };
            if matches!(direct, 1 | 2) {
                spell("cast_skill", "iMagic1");
            }
            let has_special = if direct != 1 {
                match special {
                    2 => spell("special_skill", "iMagic1"),
                    4 | 5 => spell("special_skill", "iMagic2"),
                    _ => false,
                }
            } else {
                false
            };
            if kind == 40 {
                spell("heal_skill", "iMagic3");
            }
            if has_special {
                combat.insert("special_chance".into(), 999.into());
                combat.insert("special_area".into(), (special != 2).into());
                combat.insert(
                    "special_delay".into(),
                    (if special == 2 { 0.0 } else { 1.0 }).into(),
                );
            }
            // MAP-419: all templates carry their stock money, with or without a drop table.
            let money = num("iMoney");
            let shop = num("iSellingGroup");
            if shop != 0 {
                combat.insert("shop".into(), shop.into());
            }
            combat.insert("repair_percent".into(), 100.into());
            let menu = match (id, kind) {
                (_, 21) => Some(1),
                (_, 22) => Some(2),
                (_, 31) => Some(3),
                (_, 24) => Some(4),
                (_, 34) => Some(5),
                (_, 78) => Some(7),
                _ => None,
            };
            if let Some(menu) = menu {
                combat.insert("menu".into(), menu.into());
            }
            if npc && let Some(feature) = npc_feature(kind) {
                combat.insert("feature".into(), feature.into());
            }
            // MAP-755 and MAP-760: NPC 113016 offers service 5 when enabled.
            if id == 113_016 {
                if data.familiars_enabled {
                    combat.insert("service".into(), 5.into());
                }
            } else if kind == 162 {
                combat.insert("service".into(), 4.into());
            }
            combat.insert("money_min".into(), money.into());
            combat.insert("money_max".into(), money.into());
            let drop = num("sItem");
            if drop_ids.contains(&drop) {
                combat.insert("drop_table".into(), drop.into());
            }
            let valid_template = tables::valid_row(template_schema, &template, table, row, report)?;
            let valid_combat = tables::valid_row(&combat_schema, &combat, table, row, report)?;
            let healer_without_range = kind == 40 && num("bySearchRange") == 0 && num("byAttackRange") == 0;
            if healer_without_range {
                report.find(
                    Severity::Error,
                    &table.file,
                    row.line,
                    Some("bySearchRange"),
                    "healer needs a positive search or attack range",
                );
            }
            if !(valid_template && valid_combat) || healer_without_range {
                continue;
            }
            kept += 1;
            rates_set += usize::from(rate.is_some());
            if values.iter().any(|value| *value != smallest) {
                let largest = *values.iter().max().expect("non-empty");
                let listed: Vec<_> = values.iter().map(i32::to_string).collect();
                report.row_warning(
                    table,
                    row,
                    "iExp",
                    format!(
                        "MAP-252 template {id}: its rows differ in iExp ({}; {}); experience {experience} (Q-1332)",
                        listed.join(", "),
                        factor(smallest, largest),
                    ),
                );
                *edited_experience.entry(name).or_insert(0_usize) += 1;
            }
            if let Some((key, text)) = title {
                strings.insert(key, crate::strings::escape_braces(text));
            }
            if num("bySpeed1") == 0 || num("bySpeed2") == 0 {
                zero_speed.insert(id);
            }
            if npc && templates.contains_key(&sid) {
                report.overlapping_ids.insert(sid);
            }
            report.small_marker_templates += usize::from(marker);
            if clamped_reach.is_some() {
                report.clamped_reach_templates.insert(id);
            }
            templates.insert(id, template);
            combats.insert(id, combat);
            data.template_keys.insert(id);
        }
        report
            .counts
            .get_mut(name)
            .expect("report table counts")
            .kept_rows = kept;
    }

    if let Some((&first, _)) = edited_experience.first_key_value() {
        let counts: Vec<_> = edited_experience
            .iter()
            .map(|(name, count)| format!("{count} {name}"))
            .collect();
        report.find(
            Severity::Warning,
            &data.export.tables[first].file,
            1,
            Some("iExp"),
            format!(
                "MAP-252: the export's experience was edited: {} template(s) have rows that differ in iExp; each takes the smallest (51k §1.2, Q-1332)",
                counts.join(", ")
            ),
        );
    }
    if data.rates.is_some() {
        report.rates_templates = Some(rates_set);
    }

    let mut used = BTreeSet::new();
    let spawns = &data.export.tables["K_NPCPOS"];
    for row in &spawns.rows {
        let act = integer(spawns, row, "ActType");
        let template =
            integer(spawns, row, "NpcID") as u32 + if act >= 100 { NPC_TEMPLATE_OFFSET } else { 0 };
        used.insert(template);
        // SVD-112 (Q-1836): ActType 4 and 104 (ko1298) stand, as move type 0 does.
        if !matches!(act % 100, 0 | 4) && zero_speed.contains(&template) {
            report.immobile_templates.insert(template);
        }
        if !data.template_keys.contains(&template) {
            report.find(
                Severity::Error,
                &spawns.file,
                row.line,
                Some("NpcID"),
                format!("template {template} could not be converted; spawn skipped"),
            );
        }
    }
    report.unused_templates = data.template_keys.difference(&used).copied().collect();
    package.add(vec![raw_table::extended_schema(
        "npc_combat",
        &combat_base,
        tables::int_columns(EXTRA),
    )?])?;
    tables::write_source(
        "npc_templates",
        Role::Both,
        templates.into_values().collect(),
        package,
        report,
    )?;
    tables::write_source(
        "npc_combat",
        Role::Server,
        combats.into_values().collect(),
        package,
        report,
    )?;
    Ok(strings)
}

#[cfg(test)]
mod feature_tests {
    use super::*;

    #[test]
    fn map_643_features_by_template_type() {
        let expected = BTreeMap::from([
            (167, "board"),
            (79, "election"),
            (80, "treasury"),
            (44, "castle_guard"),
            (27, "castle_admin"),
            (42, "arenas"),
            (25, "cloaks"),
        ]);
        for kind in 0..=i32::from(u8::MAX) {
            assert_eq!(npc_feature(kind), expected.get(&kind).copied(), "type {kind}");
        }
    }
}

#[cfg(test)]
mod reach_tests {
    use std::fs;

    use super::*;

    /// A stock-layout `npc_looks.tbl` (51g §2.10: key, 16 strings, 18 i32, 3 u8), encrypted as the client stores it.
    fn looks_table(rows: &[(u32, &str)]) -> Vec<u8> {
        let mut bytes = 38_u32.to_le_bytes().to_vec();
        for code in [6_u32].into_iter().chain([7; 16]).chain([5; 18]).chain([2; 3]) {
            bytes.extend(code.to_le_bytes());
        }
        bytes.extend((rows.len() as u32).to_le_bytes());
        for &(id, joint) in rows {
            bytes.extend(id.to_le_bytes());
            for column in 2..=17 {
                // Column 3 names the joint file; column 16 (no whole character) stays empty.
                let text = if column == 3 { joint } else { "" };
                bytes.extend((text.len() as u32).to_le_bytes());
                bytes.extend(text.as_bytes());
            }
            bytes.extend([0_u8; 18 * 4]);
            bytes.extend([0, 100, 100]);
        }
        let mut key = 0x0816_u16;
        for byte in &mut bytes {
            *byte ^= (key >> 8) as u8;
            key = key
                .wrapping_add(u16::from(*byte))
                .wrapping_mul(0x6081)
                .wrapping_add(0x1608);
        }
        bytes
    }

    /// A current-layout `.n3joint` chain: each joint the only child of the previous one, without keys.
    fn joint_file(positions: &[[f32; 3]]) -> Vec<u8> {
        let mut bytes = Vec::new();
        for (i, position) in positions.iter().enumerate() {
            let name = format!("joint{i}");
            bytes.extend((name.len() as i32).to_le_bytes());
            bytes.extend(name.as_bytes());
            for value in position.iter().chain(&[0.0, 0.0, 0.0, 1.0]).chain(&[1.0; 3]) {
                bytes.extend(value.to_le_bytes());
            }
            // Position, rotation, scale and orientation tracks: no keys.
            bytes.extend([0_u8; 16]);
            bytes.extend(i32::from(i + 1 < positions.len()).to_le_bytes());
        }
        bytes
    }

    /// A client with looks 301 (a three-joint chain) and looks 302 (its joint file absent), read back through the
    /// converter's index and the stock table reader.
    fn client() -> (tempfile::TempDir, ClientIndex, tbl::Table) {
        let directory = tempfile::tempdir().unwrap();
        let root = directory.path();
        fs::create_dir_all(root.join("data")).unwrap();
        fs::create_dir_all(root.join("chr")).unwrap();
        fs::write(
            root.join("data/npc_looks.tbl"),
            looks_table(&[(301, "Chr\\Rig.N3Joint"), (302, "Chr\\Absent.N3Joint")]),
        )
        .unwrap();
        fs::write(
            root.join("chr/rig.n3joint"),
            joint_file(&[[0.0, 0.0, 0.0], [0.1, 1.0, 0.0], [0.0, 0.8, 0.0]]),
        )
        .unwrap();
        let index = ClientIndex::build(root).unwrap();
        let looks = tbl::Table::read(index.open("data/npc_looks.tbl").unwrap()).unwrap();
        (directory, index, looks)
    }

    #[test]
    fn map_251_q_1561_reach_radius_is_the_stock_model_radius_times_size() {
        let (_directory, index, looks) = client();
        // A template with `sPid` 301 and `sSize` 150. Its box: x [0, 0.1] and z [0, 0] are widened by 0.25 on each
        // side, y [0, 1.8] is not (51b §2).
        let scale = f64::from(150) / 100.0;
        let model = model_radius(&index, &looks, 301).unwrap();
        let stock = (0.6_f64.powi(2) + 1.8_f64.powi(2) + 0.5_f64.powi(2)).sqrt() / 2.0;
        assert!((f64::from(model) - stock).abs() < 1e-6, "{model}");
        assert!((reach_radius(Some(model), scale) - stock * 1.5).abs() < 1e-6);
    }

    #[test]
    fn map_251_q_1561_reach_radius_without_a_model_is_1_m() {
        let (_directory, index, looks) = client();
        // No looks row, or a looks row whose joint file is absent: the stock client counts 1 m, whatever the size
        // (51i §4.9).
        assert_eq!(model_radius(&index, &looks, 999), Err("no looks row"));
        assert_eq!(model_radius(&index, &looks, 302), Err("no joint file"));
        for pid in [999, 302] {
            let model = model_radius(&index, &looks, pid).ok();
            assert_eq!(reach_radius(model, 1.5), 1.0);
        }
    }
}

#[cfg(test)]
pub(super) mod menu_tests {
    use std::{fs, path::Path};

    use ko_formats::server_export::ServerExport;

    use super::*;
    use crate::profile::skill_tables::package_rows;

    /// A synthetic export with the required tables (headers of the stock export), these `K_NPC` rows (`sSid`,
    /// `byType`) and these `EVENT` rows (`ZoneNum,EventNum,Type,Exec1,Exec2,Exec3`), opened through the real export
    /// reader.
    pub(crate) fn export(root: &Path, npcs: &[(u32, u8)], events: &[&str]) -> ServerExport {
        const TEMPLATE: &str = "sSid,sPid,sSize,byGroup,byActType,byType,byFamily,sLevel,iExp,iHpPoint,sAc,sHitRate,\
            sEvadeRate,sDamage,sAttackDelay,bySpeed1,bySpeed2,sStandtime,sFireR,sColdR,sLightningR,sPoisonR,sBulk,\
            byAttackRange,bySearchRange,byTracingRange,byDirectAttack";
        let npc_rows: Vec<String> = npcs
            .iter()
            .map(|(sid, kind)| {
                format!("{sid},7,100,3,0,{kind},0,1,0,20,1,4,4,4,1000,2,5,1000,0,0,0,0,100,2,3,4,0")
            })
            .collect();
        let tables: [(&str, &str, Vec<String>); 9] = [
            ("K_MONSTER", TEMPLATE, vec![]),
            ("K_NPC", TEMPLATE, npc_rows),
            (
                "K_NPCPOS",
                "ZoneID,NpcID,ActType,RegenType,DungeonFamily,LeftX,TopZ,RightX,BottomZ,LimitMinZ,LimitMinX,\
                 LimitMaxX,LimitMaxZ,NumNPC,RegTime,DotCnt,path",
                vec![],
            ),
            ("ZONE_INFO", "ZoneNo,strZoneName,InitX,InitZ", vec![]),
            (
                "HOME",
                "Nation,ElmoZoneX,ElmoZoneZ,ElmoZoneLX,ElmoZoneLZ,KarusZoneX,KarusZoneZ,KarusZoneLX,KarusZoneLZ,\
                 FreeZoneX,FreeZoneZ,FreeZoneLX,FreeZoneLZ,BattleZoneX,BattleZoneZ,BattleZoneLX,BattleZoneLZ",
                vec![],
            ),
            (
                "EVENT",
                "ZoneNum,EventNum,Type,Exec1,Exec2,Exec3",
                events.iter().map(|row| (*row).to_owned()).collect(),
            ),
            ("LEVEL_UP", "level,Exp", vec!["1,123".into()]),
            (
                "COEFFICIENT",
                "sClass,ShortSword,Sword,Axe,Club,Spear,Staff,Bow,Hp,Mp,Sp,Ac,Hitrate,Evasionrate",
                vec![],
            ),
            (
                "ITEM",
                "Num,Kind,Slot,Damage,Delay,Range,Duration,Ac,Hitrate,Evasionrate,FireDamage,IceDamage,\
                 LightningDamage,PoisonDamage,HPDrain,MPDamage,MPDrain,MirrorDamage,StrB,StaB,DexB,IntelB,MaxHpB,MaxMpB",
                vec![],
            ),
        ];
        fs::write(root.join("export.toml"), "format = 1\nencoding = 'utf-8'\n").unwrap();
        for (name, header, rows) in tables {
            let mut csv = header.replace(' ', "");
            for row in rows {
                csv.push('\n');
                csv.push_str(&row);
            }
            csv.push('\n');
            fs::write(root.join(format!("{name}.csv")), csv).unwrap();
        }
        ServerExport::open(root, None).unwrap()
    }

    // MAP-449 (MAP-412, Q-594) and MAP-793: templates of type 24 (magic anvil) get `menu` 4, the anvil menu
    // (`ko_anvil`), and templates of type 78 get `menu` 7, the first rental menu (`ko_rental`); other types keep their
    // MAP-412 menus or none. The menus are the converter's `npc_menus` rows as written.
    #[test]
    fn map_449_map_793_anvil_and_rental_templates_get_their_menus() {
        let server = tempfile::tempdir().unwrap();
        let client = tempfile::tempdir().unwrap();
        let npcs = [(1, 24), (2, 78), (3, 21), (4, 0)];
        let mut data = ServerData::new(
            server.path().into(),
            export(server.path(), &npcs, &[]),
            NpcHostility::Literal,
        );
        let mut report = data.report();
        let mut package = Package::default();
        let engine = cs_profile::engine::engine_tables().unwrap();
        let index = ClientIndex::build(client.path()).unwrap();
        write(
            &mut data,
            &index,
            &raw_table::Sources::default(),
            &mut report,
            &mut package,
            &engine,
            &BTreeSet::new(),
        )
        .unwrap();
        super::super::items::write_companion_tables(&engine, true, &mut package, &mut report).unwrap();

        let combat = package_rows(&package, "npc_combat").unwrap();
        let menu = |sid: u32| {
            let row = combat
                .iter()
                .find(|row| row["id"].as_integer() == Some(i64::from(NPC_TEMPLATE_OFFSET + sid)))
                .unwrap_or_else(|| panic!("template {sid}"));
            row.get("menu").and_then(Value::as_integer)
        };
        assert_eq!(npcs.map(|(sid, _)| menu(sid)), [Some(4), Some(7), Some(1), None]);

        let menus = package_rows(&package, "npc_menus").unwrap();
        let row = |id: i64| {
            menus
                .iter()
                .find(|row| row["id"].as_integer() == Some(id))
                .unwrap_or_else(|| panic!("menu {id}"))
        };
        let choices = |id: i64| -> Vec<(String, String, Option<i64>)> {
            row(id)["choices"]
                .as_array()
                .unwrap()
                .iter()
                .filter(|choice| choice.get("shown").and_then(Value::as_bool) != Some(false))
                .map(|choice| {
                    (
                        choice["control"].as_str().unwrap().to_owned(),
                        choice["action"].as_str().unwrap().to_owned(),
                        choice.get("arg").and_then(Value::as_integer),
                    )
                })
                .collect()
        };
        let owned = |list: &[(&str, &str, Option<i64>)]| -> Vec<(String, String, Option<i64>)> {
            list.iter()
                .map(|(control, action, arg)| ((*control).to_owned(), (*action).to_owned(), *arg))
                .collect()
        };
        // MAP-412: `upgrade_1` service `ko_upgrade` (1), `upgrade_2` service `ko_compound` (2), `btn_close` close.
        assert_eq!(row(4)["window"].as_str(), Some("npc_menu_anvil"));
        assert_eq!(
            choices(4),
            owned(&[
                ("upgrade_1", "service", Some(1)),
                ("upgrade_2", "service", Some(2)),
                ("btn_close", "close", None),
            ])
        );
        // MAP-793: `btn_01` opens `ko_rental_class` (8), `btn_02` closes; `btn_00` (MAP-821) and the unused buttons
        // are hidden.
        assert_eq!(row(7)["window"].as_str(), Some("npc_menu_rental"));
        assert_eq!(
            choices(7),
            owned(&[("btn_01", "menu", Some(8)), ("btn_02", "close", None)])
        );
    }
}

#[cfg(test)]
mod map_tests {
    use std::{fs, path::Path};

    use ko_formats::{
        server_export::ServerExport,
        tbl::{Cell, Column},
    };
    use toml::Value;

    use crate::{
        profile::skill_tables::package_rows,
        report::{Report, RunOptions},
        server::{NpcHostility, ServerData},
        test_support::{Client, registry, tbl, text},
        writer::Package,
    };

    const TEMPLATE: &str = "sSid,sPid,sSize,byGroup,byActType,byType,byFamily,sLevel,iExp,iHpPoint,sMpPoint,sAc,\
        sHitRate,sEvadeRate,sDamage,sAttackDelay,bySpeed1,bySpeed2,sStandtime,sFireR,sColdR,sLightningR,sPoisonR,\
        sMagicR,sDiseaseR,sLightR,sBulk,byAttackRange,bySearchRange,byTracingRange,byDirectAttack,byMagicAttack,\
        iLoyalty,byRank,byTitle,iSellingGroup,iMoney,sItem";

    fn csv(dir: &Path, name: &str, header: &str, rows: &[&str]) {
        let mut text = format!("{header}\n");
        for row in rows {
            text.push_str(row);
            text.push('\n');
        }
        fs::write(dir.join(format!("{name}.csv")), text).unwrap();
    }

    /// A synthetic server export (SVD-010) read through the stock export reader: monsters 500 (a boss, two
    /// rows differing in `iHpPoint` and `iExp`), 501 (speed 0, with a wander spawn) and 7; NPCs 7 (a merchant, so 7 is
    /// in both tables), 12 (a guard with looks 6200) and 13 (an object).
    fn export(dir: &Path) -> ServerExport {
        fs::write(
            dir.join("export.toml"),
            "format = 1\nencoding = \"utf-8\"\nnull = \"\"\nrow_order = \"database\"\n",
        )
        .unwrap();
        csv(
            dir,
            "K_MONSTER",
            TEMPLATE,
            &[
                "500,100,150,0,3,3,7,30,900,4000,-5,40,50,60,70,1500,4,8,2500,1,2,3,4,5,6,7,100,2,20,30,0,0,11,1,2,0,300,4",
                "500,100,150,0,3,3,7,30,450,4100,-5,40,50,60,70,1500,4,8,2500,1,2,3,4,5,6,7,100,2,20,30,0,0,11,1,2,0,300,4",
                "501,100,100,0,1,0,0,1,10,100,0,0,0,0,0,1000,0,6,1000,0,0,0,0,0,0,0,50,1,10,10,1,0,0,0,0,0,0,0",
                "7,100,100,0,5,0,0,1,10,100,0,0,0,0,0,1000,4,6,1000,0,0,0,0,0,0,0,50,1,10,10,2,0,0,0,0,0,0,0",
            ],
        );
        csv(
            dir,
            "K_NPC",
            TEMPLATE,
            &[
                "7,100,100,0,1,21,0,1,0,100,0,0,0,0,0,1000,4,6,1000,0,0,0,0,0,0,0,50,1,10,10,0,0,0,0,0,8,0,0",
                "12,6200,100,0,1,11,0,1,0,100,0,0,0,0,0,1000,4,6,1000,0,0,0,0,0,0,0,50,1,10,10,0,0,0,0,0,0,0,0",
                "13,100,100,0,1,51,0,1,0,100,0,0,0,0,0,1000,0,0,1000,0,0,0,0,0,0,0,50,1,10,10,0,0,0,0,0,0,0,0",
            ],
        );
        csv(
            dir,
            "K_NPCPOS",
            "ZoneID,NpcID,ActType,RegenType,DungeonFamily,LeftX,TopZ,RightX,BottomZ,LimitMinZ,LimitMinX,LimitMaxX,\
             LimitMaxZ,NumNPC,RegTime,DotCnt,path",
            &["1,501,1,0,0,0,0,10,10,0,0,0,0,1,30,0,"],
        );
        // Zone 1 names a map file the export holds; the client has no zone, so it is not converted.
        fs::create_dir_all(dir.join("maps")).unwrap();
        fs::write(dir.join("maps/synthetic.smd"), []).unwrap();
        csv(
            dir,
            "ZONE_INFO",
            "ZoneNo,strZoneName,InitX,InitZ",
            &["1,synthetic.smd,0,0"],
        );
        csv(
            dir,
            "HOME",
            "Nation,ElmoZoneX,ElmoZoneZ,ElmoZoneLX,ElmoZoneLZ,KarusZoneX,KarusZoneZ,KarusZoneLX,KarusZoneLZ,FreeZoneX,\
             FreeZoneZ,FreeZoneLX,FreeZoneLZ,BattleZoneX,BattleZoneZ,BattleZoneLX,BattleZoneLZ",
            &[],
        );
        csv(dir, "EVENT", "ZoneNum,EventNum,Type,Exec1,Exec2,Exec3", &[]);
        csv(dir, "LEVEL_UP", "level,Exp", &["1,50", "2,200", "3,900"]);
        csv(
            dir,
            "COEFFICIENT",
            "sClass,ShortSword,Sword,Axe,Club,Spear,Pole,Staff,Bow,Hp,Mp,Sp,Ac,Hitrate,Evasionrate",
            &["101,0.1,0.2,0.3,0.4,0.5,0.6,0.7,0.8,0.9,1.0,1.1,1.2,1.3,1.4"],
        );
        csv(
            dir,
            "ITEM",
            "Num,Kind,Slot,Damage,Delay,Range,Duration,Ac,Hitrate,Evasionrate,FireDamage,IceDamage,LightningDamage,\
             PoisonDamage,HPDrain,MPDamage,MPDrain,MirrorDamage,StrB,StaB,DexB,IntelB,MaxHpB,MaxMpB",
            &["110000000,11,0,10,100,10,100,0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,0"],
        );
        csv(
            dir,
            "K_MONSTER_ITEM",
            "sIndex,iItem01,sPersent01,iItem02,sPersent02,iItem03,sPersent03,iItem04,sPersent04,iItem05,sPersent05",
            &["4,110000000,2500,0,0,0,0,0,0,0,0"],
        );
        ServerExport::open(dir, None).unwrap()
    }

    /// A stock name table (51g §2.9): key and name.
    fn names(rows: &[(u32, &str)]) -> Vec<u8> {
        let rows: Vec<Vec<Cell>> = rows
            .iter()
            .map(|&(id, name)| vec![Cell::U32(id), text(name)])
            .collect();
        tbl(&[Column::U32, Column::String], &rows)
    }

    fn run(hostility: NpcHostility) -> (Package, Report) {
        run_with(hostility, |_, _| {})
    }

    /// `run` with `edit` changing the server export folder and the client before the run.
    fn run_with(hostility: NpcHostility, edit: impl FnOnce(&Path, &Client)) -> (Package, Report) {
        run_with_name_tables(hostility, [true, true], edit)
    }

    /// `run_with`, the client holding the monster and the NPC name tables only as `name_tables` says.
    fn run_with_name_tables(
        hostility: NpcHostility,
        name_tables: [bool; 2],
        edit: impl FnOnce(&Path, &Client),
    ) -> (Package, Report) {
        run_as(
            crate::version::ClientVersion::Ko1534,
            hostility,
            name_tables,
            edit,
        )
    }

    /// `run_with_name_tables`, the client read as `version` (CONV-061).
    fn run_as(
        version: crate::version::ClientVersion,
        hostility: NpcHostility,
        name_tables: [bool; 2],
        edit: impl FnOnce(&Path, &Client),
    ) -> (Package, Report) {
        let server = tempfile::tempdir().unwrap();
        export(server.path());
        let client = Client::new();
        edit(server.path(), &client);
        let data = ServerData::new(
            server.path().to_owned(),
            ServerExport::open(server.path(), None).unwrap(),
            hostility,
        );
        if name_tables[0] {
            client.file(
                "Data/Mob_us.tbl",
                names(&[
                    (500, "Synthetic mob"),
                    (501, "Synthetic idle"),
                    (7, "Synthetic seven"),
                ]),
            );
        }
        if name_tables[1] {
            client.file(
                "Data/Npc_us.tbl",
                names(&[
                    (7, "Synthetic trader"),
                    (12, "Synthetic guard"),
                    (13, "Synthetic gate"),
                ]),
            );
        }
        client.file(
            "Data/Player_experience.tbl",
            tbl(
                &[Column::U32, Column::U32],
                &[
                    vec![Cell::U32(1), Cell::U32(60)],
                    vec![Cell::U32(2), Cell::U32(200)],
                ],
            ),
        );
        let mut index = client.index();
        if version != crate::version::ClientVersion::Ko1534 {
            index.set_version(version);
        }
        crate::pipeline::run(
            &index,
            &registry(),
            std::num::NonZeroUsize::new(1),
            RunOptions::default(),
            Some(data),
        )
        .unwrap()
    }

    /// MAP-904 (Q-2691): a source with zones 71 and 31 but neither the monument's nor the gate's row gets both
    /// templates, each named after the contest and with no "no name" line.
    #[test]
    fn map_904_supplied_templates_are_named_after_the_contest() {
        let (package, report) = run_with(NpcHostility::Literal, |dir, _| {
            csv(
                dir,
                "ZONE_INFO",
                "ZoneNo,strZoneName,InitX,InitZ",
                &["1,synthetic.smd,0,0", "71,gone71.smd,0,0", "31,gone31.smd,0,0"],
            );
        });
        let templates = rows(&package, "npc_templates");
        for id in [100_601, 100_602] {
            assert_eq!(
                row(&templates, id)["name"].as_str(),
                Some("ko.text.12300"),
                "{id}"
            );
        }
        assert_eq!(row(&templates, 100_601)["body_radius"].as_float(), Some(1.0));
        let reasons: Vec<&str> = report
            .server
            .as_ref()
            .unwrap()
            .findings
            .iter()
            .map(|finding| finding.reason.as_str())
            .collect();
        assert!(
            !reasons
                .iter()
                .any(|reason| reason.contains("template 10060") && reason.contains("name")),
            "{reasons:?}"
        );
        assert_eq!(
            reasons
                .iter()
                .filter(|reason| reason.starts_with("MAP-904: template of NPC"))
                .count(),
            2
        );
    }

    fn rows(package: &Package, table: &str) -> Vec<toml::Table> {
        package_rows(package, table).unwrap()
    }

    fn row(rows: &[toml::Table], id: i64) -> &toml::Table {
        rows.iter()
            .find(|row| row["id"].as_integer() == Some(id))
            .unwrap()
    }

    fn strings(values: &Value) -> Vec<&str> {
        values
            .as_array()
            .unwrap()
            .iter()
            .map(|value| value.as_str().unwrap())
            .collect()
    }

    /// MAP-250 template keys (`K_NPC` + 100,000; ids in both tables reported), MAP-214 `type` and `marker_class`,
    /// MAP-252 `npc_combat` columns (with the smallest `iExp` of a template's rows and its warning), MAP-253 checks
    /// (immobile templates with wander spawns, unused templates, differing duplicates), MAP-254 names, MAP-311
    /// `--npc-hostility peaceful` and MAP-412 menus, shops and repair, from a synthetic export through the stock
    /// export reader and a conversion run in process.
    #[test]
    fn map_214_250_252_253_254_311_412_templates_and_combat() {
        let (package, report) = run(NpcHostility::Peaceful);
        let templates = rows(&package, "npc_templates");
        assert_eq!(
            templates
                .iter()
                .map(|row| row["id"].as_integer().unwrap())
                .collect::<Vec<_>>(),
            [7, 500, 501, 100_007, 100_012, 100_013]
        );
        let template = |id| row(&templates, id);
        assert_eq!(template(500)["kind"].as_str(), Some("monster"));
        assert_eq!(template(500)["type"].as_integer(), Some(3));
        assert_eq!(template(500)["scale"].as_float(), Some(1.5));
        assert_eq!(template(100_007)["kind"].as_str(), Some("npc"));
        assert_eq!(template(100_007)["type"].as_integer(), Some(21));
        // MAP-214: `marker_class` 1 for looks 6200 only.
        assert_eq!(template(100_012)["marker_class"].as_integer(), Some(1));
        assert_eq!(template(100_007)["marker_class"].as_integer(), Some(0));
        // MAP-254: the name tables by type (10 and over: the NPC table first).
        assert_eq!(template(500)["name"].as_str(), Some("ko.mob.500"));
        assert_eq!(template(7)["name"].as_str(), Some("ko.mob.7"));
        assert_eq!(template(100_007)["name"].as_str(), Some("ko.npc.7"));
        let names = cs_formats::strings::parse_source(
            "en",
            "ko",
            &package
                .asset(&"strings/en/ko.toml".parse().unwrap())
                .unwrap()
                .bytes,
        )
        .unwrap();
        let name = |key: &str| names.get(key);
        assert_eq!(name("ko.mob.500"), Some("Synthetic mob"));
        assert_eq!(name("ko.npc.7"), Some("Synthetic trader"));
        // MAP-311: under `peaceful`, NPC templates are not attackable.
        assert_eq!(template(100_007)["attackable"].as_bool(), Some(false));
        assert_eq!(template(7)["attackable"].as_bool(), Some(true));

        let combats = rows(&package, "npc_combat");
        let combat = |id| row(&combats, id);
        // MAP-252 (Q-1792): the written schema restates `attack_range` without a default; the other engine
        // columns keep theirs, and every converted row carries its range.
        let schema: toml::Table = toml::from_slice(
            &package
                .asset(&"profile/tables/npc_combat.schema.toml".parse().unwrap())
                .unwrap()
                .bytes,
        )
        .unwrap();
        let column = |name: &str| {
            schema["column"]
                .as_array()
                .unwrap()
                .iter()
                .find(|column| column["name"].as_str() == Some(name))
                .unwrap()
                .clone()
        };
        assert!(column("attack_range").get("default").is_none());
        assert!(column("search_range").get("default").is_some());
        assert!(combats.iter().all(|row| row.get("attack_range").is_some()));
        let boss = combat(500);
        for (key, value) in [
            ("hp_max", 4000),
            ("mp_max", 0),
            ("attack", 70),
            ("defence", 40),
            ("accuracy", 50),
            ("evasion", 60),
            ("family", 7),
            ("experience", 450),
            ("res_fire", 1),
            ("res_magic", 5),
            ("res_light", 7),
            ("loyalty", 11),
            ("rank", 1),
            ("ko_title", 2),
            ("money", 300),
            ("drop_row", 4),
            ("repair_percent", 100),
        ] {
            assert_eq!(boss[key].as_integer(), Some(value), "{key}");
        }
        for (key, value) in [
            ("attack_interval", 1.5),
            ("idle_time", 2.5),
            ("attack_range", 2.0),
            ("search_range", 20.0),
            ("chase_range", 30.0),
        ] {
            assert_eq!(boss[key].as_float(), Some(value), "{key}");
        }
        assert_eq!(boss["aggression"].as_str(), Some("passive_family"));
        assert_eq!(boss["attack_style"].as_str(), Some("melee"));
        assert_eq!(
            strings(&boss["flags"]),
            ["boss", "reserve_slot", "strike_while_tracing"]
        );
        assert!(boss.get("shop").is_none());
        assert_eq!(combat(501)["aggression"].as_str(), Some("passive"));
        assert_eq!(combat(501)["attack_style"].as_str(), Some("ranged"));
        assert_eq!(combat(7)["aggression"].as_str(), Some("aggressive"));
        assert_eq!(
            strings(&combat(7)["flags"]),
            ["fight_in_range", "ranged_in_outer_range"]
        );
        // MAP-311 and MAP-252: peaceful NPCs, guards that ignore players, invulnerable objects.
        assert_eq!(combat(100_007)["aggression"].as_str(), Some("peaceful"));
        assert_eq!(combat(100_012)["aggression"].as_str(), Some("aggressive"));
        assert!(strings(&combat(100_012)["flags"]).contains(&"ignore_players"));
        assert!(strings(&combat(100_012)["flags"]).contains(&"guard"));
        assert_eq!(combat(100_013)["aggression"].as_str(), Some("peaceful"));
        assert_eq!(
            strings(&combat(100_013)["flags"])[..2],
            ["object", "invulnerable"]
        );
        // MAP-412: the merchant's menu 1 and shop from its `shop_group`.
        assert_eq!(combat(100_007)["menu"].as_integer(), Some(1));
        assert_eq!(combat(100_007)["shop"].as_integer(), Some(8));
        let menus = rows(&package, "npc_menus");
        let controls = |id| {
            row(&menus, id)["choices"]
                .as_array()
                .unwrap()
                .iter()
                .map(|choice| {
                    let choice = choice.as_table().unwrap();
                    (
                        choice["control"].as_str().unwrap(),
                        choice["action"].as_str().unwrap(),
                        choice.get("arg").and_then(Value::as_integer),
                        choice.get("shown").and_then(Value::as_bool).unwrap_or(true),
                        choice.get("enabled").and_then(Value::as_bool).unwrap_or(true),
                    )
                })
                .collect::<Vec<_>>()
        };
        assert_eq!(row(&menus, 1)["title"].as_str(), Some("ko.text.3302"));
        assert_eq!(
            controls(1),
            [
                ("Btn_Sale", "shop", None, true, true),
                ("Btn_Repair", "repair", None, false, true),
                ("Btn_change", "none", None, true, false),
                ("btn_close", "close", None, true, true),
            ]
        );
        assert_eq!(row(&menus, 2)["title"].as_str(), Some("ko.text.3301"));
        assert_eq!(controls(2)[1], ("Btn_Repair", "repair", None, true, true));
        // Without a converted zone below 100 there is no clan creation (MAP-580).
        assert_eq!(row(&menus, 3)["window"].as_str(), Some("npc_menu_inn"));
        assert_eq!(
            controls(3),
            [
                ("btn_warehouse", "storage", None, true, true),
                ("btn_seal", "service", Some(3), true, true),
                ("btn_sale", "mall", None, true, true),
            ]
        );
        assert_eq!(row(&menus, 4)["window"].as_str(), Some("npc_menu_anvil"));
        assert_eq!(
            controls(4)[..2],
            [
                ("upgrade_1", "service", Some(1), true, true),
                ("upgrade_2", "service", Some(2), true, true)
            ]
        );

        let server = serde_json::to_value(report.server.as_ref().unwrap()).unwrap();
        let ids = |key: &str| {
            server[key]
                .as_array()
                .unwrap()
                .iter()
                .map(|id| id.as_u64().unwrap())
                .collect::<Vec<_>>()
        };
        // MAP-250: 7 is in both tables.
        assert_eq!(ids("overlapping_ids"), [7]);
        // MAP-253: 501 has speed 0 and a wander spawn; every other template has no spawn.
        assert_eq!(ids("immobile_templates"), [501]);
        assert_eq!(ids("unused_templates"), [7, 500, 100_007, 100_012, 100_013]);
        let reasons: Vec<_> = server["findings"]
            .as_array()
            .unwrap()
            .iter()
            .map(|finding| finding["reason"].as_str().unwrap())
            .collect();
        assert!(reasons.contains(
            &"duplicate key [500]: kept line 2, dropped line 3; differing columns: iExp, iHpPoint"
        ));
        assert!(reasons.contains(
            &"MAP-252 template 500: its rows differ in iExp (900, 450; factor 2); experience 450 (Q-1332)"
        ));

        // MAP-311: `--npc-hostility literal` keeps the stock reading.
        let (package, _) = run(NpcHostility::Literal);
        let combats = rows(&package, "npc_combat");
        assert_eq!(row(&combats, 100_007)["aggression"].as_str(), Some("passive"));
        assert!(!strings(&row(&combats, 100_012)["flags"]).contains(&"ignore_players"));
        let templates = rows(&package, "npc_templates");
        assert_eq!(row(&templates, 100_007)["attackable"].as_bool(), Some(true));
    }

    /// Rewrites the export's `K_MONSTER` and `K_NPC` with a leading `strName` column holding `monsters` and `npcs`
    /// (raw bytes, in row order) and declares its text `encoding`.
    fn server_names(dir: &Path, encoding: &str, monsters: &[&[u8]], npcs: &[&[u8]]) {
        let manifest = fs::read_to_string(dir.join("export.toml")).unwrap();
        fs::write(
            dir.join("export.toml"),
            manifest.replace("encoding = \"utf-8\"", &format!("encoding = \"{encoding}\"")),
        )
        .unwrap();
        for (table, names) in [("K_MONSTER", monsters), ("K_NPC", npcs)] {
            let path = dir.join(format!("{table}.csv"));
            let text = fs::read_to_string(&path).unwrap();
            let mut lines = text.lines();
            let mut bytes = format!("strName,{}\n", lines.next().unwrap()).into_bytes();
            let rows: Vec<_> = lines.collect();
            assert_eq!(rows.len(), names.len(), "{table}");
            for (row, name) in rows.into_iter().zip(names) {
                bytes.extend_from_slice(name);
                bytes.push(b',');
                bytes.extend_from_slice(row.as_bytes());
                bytes.push(b'\n');
            }
            fs::write(path, bytes).unwrap();
        }
    }

    fn reasons(report: &Report) -> Vec<String> {
        let server = serde_json::to_value(report.server.as_ref().unwrap()).unwrap();
        server["findings"]
            .as_array()
            .unwrap()
            .iter()
            .map(|finding| finding["reason"].as_str().unwrap().to_owned())
            .collect()
    }

    fn name_strings(package: &Package) -> Vec<(String, String)> {
        let source = &package
            .asset(&"strings/en/ko.toml".parse().unwrap())
            .unwrap()
            .bytes;
        let table: toml::Table = toml::from_slice(source).unwrap();
        table
            .iter()
            .filter(|(key, _)| key.starts_with("ko.mob.") || key.starts_with("ko.npc."))
            .map(|(key, value)| (key.clone(), value.as_str().unwrap().to_owned()))
            .collect()
    }

    /// MAP-673 (Q-2164): a client monster or NPC name in cp949 double-byte text is mapped empty and reported, and
    /// takes the server row's `strName` when that is plain text; a name in Latin text is kept.
    #[test]
    fn map_673_q_2164_untranslated_client_names_take_the_server_name() {
        let (package, report) = run_with_name_tables(NpcHostility::Peaceful, [false, true], |dir, client| {
            server_names(
                dir,
                "utf-8",
                &[b"Server beast", b"Dropped duplicate", b"", b"Server seven"],
                &[b"Server seller", b"Server guard", b"Server gate"],
            );
            let korean = || Cell::String(b"\xb0\xa1\xb3\xaa".to_vec());
            client.file(
                "Data/Mob_us.tbl",
                tbl(
                    &[Column::U32, Column::String],
                    &[
                        vec![Cell::U32(500), korean()],
                        vec![Cell::U32(501), korean()],
                        vec![Cell::U32(7), text("Synthetic seven")],
                    ],
                ),
            );
        });
        let strings = name_strings(&package);
        let mob = |id: &str| {
            strings
                .iter()
                .find(|(key, _)| key == id)
                .map(|(_, text)| text.as_str())
        };
        assert_eq!(mob("ko.mob.500"), Some("Server beast"));
        assert_eq!(mob("ko.mob.501"), Some(""));
        assert_eq!(mob("ko.mob.7"), Some("Synthetic seven"));
        let reasons = reasons(&report);
        let untranslated: Vec<_> = reasons
            .iter()
            .filter(|reason| reason.starts_with("MAP-673"))
            .collect();
        assert_eq!(
            untranslated,
            [
                "MAP-673: template 500: untranslated cp949 client name; written with the server's strName (Q-2164)",
                "MAP-673: template 501: untranslated cp949 client name; written empty (Q-2164)",
            ]
        );
    }

    /// MAP-254 (Q-1962): a client with neither name table takes each template's name from its own server row's
    /// `strName`, trimmed at both ends and decoded in the export's encoding (here cp949): `K_MONSTER` rows give
    /// `ko.mob.<sSid>`, `K_NPC` rows `ko.npc.<sSid>`, whatever the template type. An empty `strName` writes no
    /// string, leaves `name` unset and is reported per id. Of duplicate rows, the kept row's name counts (SVD-115).
    #[test]
    fn map_254_q_1962_names_from_the_server_rows_without_client_name_tables() {
        let (package, report) = run_with_name_tables(NpcHostility::Peaceful, [false, false], |dir, _| {
            server_names(
                dir,
                "cp949",
                &[
                    b"Synthetic {x} beast   ",
                    b"Dropped duplicate",
                    b"",
                    b"\xb0\xa1\xb3\xaa seven",
                ],
                &[b"  Synthetic seller", b"   ", b"Synthetic gate post"],
            );
        });
        let templates = rows(&package, "npc_templates");
        let name = |id| row(&templates, id).get("name").and_then(Value::as_str);
        assert_eq!(name(500), Some("ko.mob.500"));
        assert_eq!(name(7), Some("ko.mob.7"));
        assert_eq!(name(100_007), Some("ko.npc.7"));
        assert_eq!(name(100_013), Some("ko.npc.13"));
        assert_eq!(name(501), None);
        assert_eq!(name(100_012), None);
        assert_eq!(
            name_strings(&package),
            [
                ("ko.mob.500".into(), "Synthetic {{x}} beast".into()),
                ("ko.mob.7".into(), "가나 seven".into()),
                ("ko.npc.13".into(), "Synthetic gate post".into()),
                ("ko.npc.7".into(), "Synthetic seller".into()),
            ]
        );
        let reasons = reasons(&report);
        let missing: Vec<_> = reasons
            .iter()
            .filter(|reason| reason.contains("no server name") || reason.contains("no client name"))
            .collect();
        assert_eq!(
            missing,
            [
                "template 501 has no server name and the client has no name tables; output name is null (MAP-254, Q-1962)",
                "template 100012 has no server name and the client has no name tables; output name is null (MAP-254, Q-1962)",
            ]
        );
    }

    /// MAP-254 (Q-1962): a client that has a name table keeps the client lookup (MAP-251), even with only one of the
    /// two, and the server rows' `strName` stays unread (MAP-252).
    #[test]
    fn map_254_q_1962_a_client_with_a_name_table_keeps_it() {
        let (package, report) = run_with_name_tables(NpcHostility::Peaceful, [true, false], |dir, _| {
            server_names(
                dir,
                "utf-8",
                &[b"Server beast", b"Server beast", b"Server idle", b"Server seven"],
                &[b"Server seller", b"Server guard", b"Server gate"],
            );
        });
        let templates = rows(&package, "npc_templates");
        let name = |id| row(&templates, id).get("name").and_then(Value::as_str);
        assert_eq!(name(500), Some("ko.mob.500"));
        // Type 21 looks in the NPC table first, which the client lacks, then in the monster table (MAP-251).
        assert_eq!(name(100_007), Some("ko.mob.7"));
        assert_eq!(name(100_012), None);
        assert_eq!(name(100_013), None);
        assert_eq!(
            name_strings(&package),
            [
                ("ko.mob.500".into(), "Synthetic mob".into()),
                ("ko.mob.501".into(), "Synthetic idle".into()),
                ("ko.mob.7".into(), "Synthetic seven".into()),
            ]
        );
        let reasons = reasons(&report);
        assert!(!reasons.iter().any(|reason| reason.contains("no server name")));
        assert!(reasons.contains(&"template 100012 has no client name; output name is null".to_owned()));
        assert!(reasons.contains(&"template 100013 has no client name; output name is null".to_owned()));
    }

    /// MAP-419 (Q-2091): with `MAKE_ITEM_GROUP`, a pair 1 value of 100 or more and every pair 2 value name a group:
    /// an entry of kind `table` to the group's own `one_of` table (id 1,000,000 + group; 30 slots in order, weights
    /// 33,400 for slots 1–10 and 33,300 after, 0 for nothing, 20 arrows); a group with no row gives no entry and one
    /// warning; a slot item that is not an item gives nothing, with a warning. Synthetic files through the stock
    /// readers and a run in process.
    #[test]
    fn map_419_drop_codes_name_make_item_group_tables_q_2091() {
        use crate::test_support::{ITEM_BASE, ITEM_EXTENSION, sparse_tbl};

        let (package, report) = run_with(NpcHostility::Peaceful, |server, client| {
            let base = |id: i64| vec![(1, id), (11, 1), (13, 25), (20, 100), (21, 500)];
            let rows = [base(100_101_000), base(391_010_000)];
            let rows: Vec<&[(usize, i64)]> = rows.iter().map(Vec::as_slice).collect();
            client.file("data/item_org_us.tbl", sparse_tbl(&ITEM_BASE, &rows));
            client.file(
                "data/item_ext_0_us.tbl",
                sparse_tbl(&ITEM_EXTENSION, &[&[(10, 100), (14, 2)]]),
            );
            csv(
                server,
                "K_MONSTER_ITEM",
                "sIndex,iItem01,iItem02,iItem03,iItem04,iItem05,sPersent01,sPersent02,sPersent03,sPersent04,\
                 sPersent05",
                &["4,150,7,100101000,0,0,1000,1500,200,0,0"],
            );
            let header: Vec<String> = std::iter::once("iItemGroupNum".to_owned())
                .chain((1..=30).map(|slot| format!("iItem_{slot}")))
                .collect();
            let mut slots = vec!["0"; 30];
            slots[0] = "100101000";
            slots[2] = "391010000";
            slots[11] = "999999000";
            let group = format!("150,{}", slots.join(","));
            csv(server, "MAKE_ITEM_GROUP", &header.join(","), &[group.as_str()]);
        });

        let tables = rows(&package, "drop_tables");
        let modes: Vec<_> = tables
            .iter()
            .map(|row| {
                (
                    row["id"].as_integer().unwrap(),
                    row["mode"].as_str().unwrap().to_owned(),
                )
            })
            .collect();
        assert_eq!(modes, [(4, "each".to_owned()), (1_000_150, "one_of".to_owned())]);
        let entries = rows(&package, "drop_entries");
        let of = |table: i64| -> Vec<(String, [i64; 4])> {
            entries
                .iter()
                .filter(|row| row["table"].as_integer() == Some(table))
                .map(|row| {
                    (
                        row["kind"].as_str().unwrap().to_owned(),
                        ["index", "value", "chance", "count_min"].map(|key| row[key].as_integer().unwrap()),
                    )
                })
                .collect()
        };
        assert_eq!(
            of(4),
            [
                ("table".to_owned(), [0, 1_000_150, 100_000, 1]),
                ("item".to_owned(), [1, 100_101_000, 20_000, 1]),
            ]
        );
        let group = of(1_000_150);
        assert_eq!(group.len(), 30);
        assert!(group.iter().all(|(kind, _)| kind == "item"));
        assert_eq!(group[0].1, [0, 100_101_000, 33_400, 1]);
        assert_eq!(group[2].1, [2, 391_010_000, 33_400, 20]);
        assert_eq!(group[9].1, [9, 0, 33_400, 1]);
        assert_eq!(group[10].1, [10, 0, 33_300, 1]);
        assert_eq!(group[11].1, [11, 0, 33_300, 1]);
        assert_eq!(
            group.iter().map(|(_, [_, _, weight, _])| weight).sum::<i64>(),
            1_000_000
        );
        let reasons = reasons(&report);
        let warned = |text: &str| reasons.iter().filter(|reason| reason.contains(text)).count();
        assert_eq!(warned("group 7: no usable MAKE_ITEM_GROUP row"), 1, "{reasons:?}");
        assert_eq!(warned("group 150 slot 12: 999999000"), 1, "{reasons:?}");
    }

    /// MAP-413 (Q-2090): an `Item_Org` without column 39 (1.298) lists each selling group's base rows in the table's
    /// row order, whatever their shop filter, 24 per page from (0, 0), at most 12 pages; later rows are dropped. A
    /// 1.298-layout table (no columns 38 and 39) through the stock reader and a run in process.
    #[test]
    fn map_413_a_table_without_slot_codes_fills_shops_in_row_order_q_2090() {
        use crate::test_support::{ITEM_BASE, ITEM_EXTENSION, sparse_tbl};

        // 290 rows of group 101: two out of key order (the first with shop filter 1), then 288 in key order.
        let mut numbers = vec![(100_300_000, 1), (100_200_000, 0)];
        numbers.extend((0..288).map(|k| (110_000_000 + k * 1000, 0)));
        let (package, report) = run_as(
            crate::version::ClientVersion::Ko1298,
            NpcHostility::Peaceful,
            [false, false],
            |server, client| {
                // Base rows (51g §2.6): 1 number, 2 set, 6 shop filter, 11 kind, 13 wear, 20 durability, 21 price,
                // 36 shop group.
                let rows: Vec<Vec<(usize, i64)>> = numbers
                    .iter()
                    .map(|&(id, filter)| {
                        vec![
                            (1, id),
                            (6, filter),
                            (11, 1),
                            (13, 25),
                            (20, 100),
                            (21, 500),
                            (36, 101),
                        ]
                    })
                    .collect();
                let rows: Vec<&[(usize, i64)]> = rows.iter().map(Vec::as_slice).collect();
                client.file("data/item_org_us.tbl", sparse_tbl(&ITEM_BASE[..37], &rows));
                client.file(
                    "data/item_ext_0_us.tbl",
                    sparse_tbl(&ITEM_EXTENSION, &[&[(10, 100), (14, 2)]]),
                );
                // NPC 7 sells group 101000.
                let npcs = fs::read_to_string(server.join("K_NPC.csv")).unwrap();
                fs::write(
                    server.join("K_NPC.csv"),
                    npcs.replace(",0,0,0,0,0,8,0,0\n", ",0,0,0,0,0,101000,0,0\n"),
                )
                .unwrap();
            },
        );
        assert!(report.errors.is_empty(), "{:?}", report.errors);

        let placed: Vec<[i64; 3]> = rows(&package, "shop_items")
            .iter()
            .filter(|row| row["shop"].as_integer() == Some(101000))
            .map(|row| ["page", "place", "item"].map(|key| row[key].as_integer().unwrap()))
            .collect();
        assert_eq!(placed.len(), 288);
        assert_eq!(
            placed[..3],
            [[0, 0, 100_300_000], [0, 1, 100_200_000], [0, 2, 110_000_000]]
        );
        assert_eq!(placed[287], [11, 23, 110_285_000]);
        assert!(!placed.iter().any(|[_, _, item]| *item >= 110_286_000));
    }

    /// MAP-413, MAP-794 and MAP-828: shops from the client item tables and the templates' selling groups (the
    /// national-point shop 249000 priced by extension column 14 × base column 38; of two rows on one place the
    /// higher key; set 43 and above and shop filters other than 0 and 6 left out) and the eight category shops
    /// (`buys` false, `grant_state` 2 `timed`, `grant_lifetime` = `ko.rental.beginner_hours` × 3,600, entries at
    /// the item's own price). MAP-419: a drop table per kept `K_MONSTER_ITEM` row (pair 1 `produce`, pairs 2 – 5
    /// `item`, item 0 skipped whatever its chance, chances clamped to 0 – 10,000 × 100, 20 of 391010000), the
    /// template's `drop_table` and money. MAP-421: `ITEM_UPGRADE` rows become upgrade and compound recipes; rows of
    /// 400000 and above make none. Synthetic client and export files through the stock readers and a run in
    /// process.
    #[test]
    fn map_413_419_421_794_828_shops_drops_and_recipes() {
        use crate::test_support::{ITEM_BASE, ITEM_EXTENSION, sparse_tbl};

        let (package, _) = run_with(NpcHostility::Peaceful, |server, client| {
            // Base rows (51g §2.6): 1 number, 2 set, 6 shop filter, 11 kind, 13 wear, 20 durability, 21 price,
            // 26 marker, 36 shop group, 38 national price, 39 shop slot.
            let base = |id: i64, group: i64, slot: i64, national: i64, kind: i64, filter: i64, set: i64| {
                vec![
                    (1, id),
                    (2, set),
                    (6, filter),
                    (11, kind),
                    (13, 25),
                    (20, 100),
                    (21, 500),
                    (26, if id == 100_100_000 { 253 } else { 0 }),
                    (36, group),
                    (38, national),
                    (39, slot),
                ]
            };
            let rows = [
                base(100_100_000, 249, 101, 100, 11, 0, 0),
                base(100_101_000, 249, 101, 200, 21, 6, 0),
                base(100_104_000, 249, 103, 200, 1, 1, 0),
                base(100_105_000, 249, 104, 200, 1, 0, 43),
                base(100_106_000, 101, 101, 200, 1, 0, 0),
                base(391_010_000, 101, 1224, 0, 1, 0, 0),
                base(200_100_000, 249, 0, 0, 210, 0, 0),
            ];
            let rows: Vec<&[(usize, i64)]> = rows.iter().map(Vec::as_slice).collect();
            client.file("data/item_org_us.tbl", sparse_tbl(&ITEM_BASE, &rows));
            // Extensions 0 and 1 of set 0: attack interval 100 % (column 10), price multiplier 2 (column 14).
            client.file(
                "data/item_ext_0_us.tbl",
                sparse_tbl(
                    &ITEM_EXTENSION,
                    &[&[(10, 100), (14, 2)], &[(1, 1), (10, 100), (14, 2)]],
                ),
            );
            // NPC 7 sells group 101000.
            let npcs = fs::read_to_string(server.join("K_NPC.csv")).unwrap();
            fs::write(
                server.join("K_NPC.csv"),
                npcs.replace(",0,0,0,0,0,8,0,0\n", ",0,0,0,0,0,101000,0,0\n"),
            )
            .unwrap();
            csv(
                server,
                "K_MONSTER_ITEM",
                "sIndex,iItem01,iItem02,iItem03,iItem04,iItem05,sPersent01,sPersent02,sPersent03,sPersent04,\
                 sPersent05",
                &["4,6,0,391010000,100101000,0,10001,500,-2,175,1"],
            );
            csv(
                server,
                "ITEM_UPGRADE",
                "nIndex,nOriginType,nOriginItem,nReqItem1,nReqItem2,nReqItem3,nReqItem4,nReqItem5,nReqItem6,\
                 nReqItem7,nReqItem8,nReqNoah,nGenRate,nGiveItem",
                &[
                    "100000,0,0,100101000,0,0,0,0,0,0,0,10,75,1",
                    "300000,21,3,100100000,0,0,0,0,0,0,0,25,80,2",
                    "400000,0,0,100101000,0,0,0,0,0,0,0,10,75,1",
                ],
            );
        });

        let shops = rows(&package, "shops");
        let shop = |id| row(&shops, id);
        assert_eq!(shop(249000)["currency"].as_integer(), Some(1));
        for id in [249000, 101000] {
            assert_eq!(shop(id)["buys"].as_bool(), Some(true));
            assert_eq!(shop(id)["pages"].as_integer(), Some(12));
            assert_eq!(shop(id)["page_size"].as_integer(), Some(24));
        }
        for id in 900001..=900008 {
            assert_eq!(shop(id)["buys"].as_bool(), Some(false), "{id}");
            assert_eq!(shop(id)["grant_state"].as_integer(), Some(2), "{id}");
            assert_eq!(shop(id)["grant_lifetime"].as_integer(), Some(24 * 3600), "{id}");
        }
        let entries = rows(&package, "shop_items");
        let coordinates =
            |row: &toml::Table| ["shop", "page", "place", "item"].map(|key| row[key].as_integer().unwrap());
        assert_eq!(
            entries.iter().map(coordinates).collect::<Vec<_>>(),
            [
                [101000, 0, 0, 100_106_000],
                [101000, 11, 23, 391_010_000],
                [249000, 0, 0, 100_101_000],
                [900001, 0, 0, 100_101_000],
                [900002, 0, 0, 200_100_000],
                [900003, 0, 0, 100_100_000],
            ]
        );
        assert_eq!(entries[2]["price"].as_integer(), Some(400));
        assert!(
            entries
                .iter()
                .filter(|row| row["shop"].as_integer() != Some(249000))
                .all(|row| !row.contains_key("price"))
        );

        let combat = rows(&package, "npc_combat");
        let template = |id| row(&combat, id);
        assert_eq!(template(100_007)["shop"].as_integer(), Some(101000));
        assert_eq!(template(500)["drop_table"].as_integer(), Some(4));
        assert_eq!(template(500)["money_min"].as_integer(), Some(300));
        assert_eq!(template(500)["money_max"].as_integer(), Some(300));
        assert!(!template(501).contains_key("drop_table"));
        assert_eq!(template(501)["money_max"].as_integer(), Some(0));
        let drops = rows(&package, "drop_tables");
        assert_eq!(drops.len(), 1);
        assert_eq!(
            (
                drops[0]["id"].as_integer(),
                drops[0]["mode"].as_str(),
                drops[0]["rolls"].as_integer()
            ),
            (Some(4), Some("each"), Some(1))
        );
        let details = |row: &toml::Table| {
            (
                row["kind"].as_str().unwrap().to_owned(),
                ["table", "index", "value", "count_min", "count_max", "chance"]
                    .map(|key| row[key].as_integer().unwrap()),
            )
        };
        assert_eq!(
            rows(&package, "drop_entries")
                .iter()
                .map(details)
                .collect::<Vec<_>>(),
            [
                ("produce".to_owned(), [4, 0, 6, 1, 1, 1_000_000]),
                ("item".to_owned(), [4, 1, 391_010_000, 20, 20, 0]),
                ("item".to_owned(), [4, 2, 100_101_000, 1, 1, 17_500]),
            ]
        );

        let recipes = rows(&package, "service_recipes");
        let recipe = |service: i64, id: i64| {
            recipes
                .iter()
                .find(|row| {
                    row["service"].as_integer() == Some(service) && row["id"].as_integer() == Some(id)
                })
                .unwrap_or_else(|| panic!("recipe {service} {id}"))
        };
        let upgrade = recipe(1, 100000);
        assert_eq!(
            upgrade["match"][0]["condition"].as_str(),
            Some("variant = 0 & ko_family = 1 & kind = 11")
        );
        assert_eq!(upgrade["materials"][0]["item"].as_integer(), Some(100_101_000));
        assert_eq!(upgrade["cost"].as_integer(), Some(10));
        assert_eq!(upgrade["chance"].as_integer(), Some(7500));
        assert_eq!(upgrade["success"]["outcome"].as_integer(), Some(1));
        assert_eq!(upgrade["success"]["change_delta"].as_integer(), Some(1));
        assert_eq!(upgrade["failure"]["outcome"].as_integer(), Some(2));
        assert_eq!(upgrade["failure"]["target"].as_str(), Some("remove"));
        let compound = recipe(2, 300000);
        assert_eq!(
            compound["match"][0]["condition"].as_str(),
            Some("variant = 3 & kind = 94")
        );
        assert_eq!(
            compound["success"]["consume"].as_array().unwrap(),
            &[Value::Integer(1), Value::Integer(2)]
        );
        assert!(recipes.iter().all(|row| row["id"].as_integer() != Some(400000)));
    }

    /// MAP-334: for every export `ITEM` row whose number resolves, the client's combined damage, interval, reach,
    /// defence and durability are compared with `Damage`, `Delay`, `Range`, `Ac` and `Duration` and the differing
    /// numbers reported (information only); a number without a base row is reported unknown. Synthetic client item
    /// table and export through the stock readers and a run in process.
    #[test]
    fn map_334_client_and_server_item_values_compared() {
        use crate::test_support::{ITEM_BASE, sparse_tbl};

        let (_, report) = run_with(NpcHostility::Peaceful, |server, client| {
            // Base rows (51g §2.6): 16 damage, 17 interval (1/100 s), 18 reach (1/10 m), 20 durability, 23 defence.
            let base = |id: i64| {
                [
                    (1, id),
                    (11, 11),
                    (13, 1),
                    (16, 10),
                    (17, 100),
                    (18, 10),
                    (20, 100),
                    (23, 3),
                ]
            };
            client.file(
                "data/item_org_us.tbl",
                sparse_tbl(&ITEM_BASE, &[&base(110_000_000), &base(120_000_000)]),
            );
            let zeros = ",0".repeat(16);
            csv(
                server,
                "ITEM",
                "Num,Kind,Slot,Damage,Delay,Range,Duration,Ac,Hitrate,Evasionrate,FireDamage,IceDamage,\
                 LightningDamage,PoisonDamage,HPDrain,MPDamage,MPDrain,MirrorDamage,StrB,StaB,DexB,IntelB,MaxHpB,MaxMpB",
                &[
                    &format!("110000000,11,0,10,100,10,100,3{zeros}"),
                    &format!("120000000,11,0,12,100,10,90,3{zeros}"),
                    &format!("999000000,11,0,10,100,10,100,3{zeros}"),
                ],
            );
        });
        let server = serde_json::to_value(report.server.as_ref().unwrap()).unwrap();
        let resolution = &server["item_resolution"];
        for (field, differing) in [
            ("damage", serde_json::json!([120_000_000])),
            ("interval", serde_json::json!([])),
            ("reach", serde_json::json!([])),
            ("defence", serde_json::json!([])),
            ("durability", serde_json::json!([120_000_000])),
        ] {
            assert_eq!(resolution["client_server"][field]["compared"], 2, "{field}");
            assert_eq!(
                resolution["client_server"][field]["differing"], differing,
                "{field}"
            );
        }
        assert_eq!(
            resolution["unknown"]["ITEM.Num"],
            serde_json::json!([999_000_000])
        );
        assert_eq!(resolution["unknown_reasons"]["ITEM.Num"]["no_base_row"], 1);
    }

    /// MAP-505: `byDirectAttack` 1 or 2 gives `cast_skill` = `iMagic1`; a melee template's `byMagicAttack` 2 gives
    /// `special_skill` = `iMagic1` (chance 999, not an area, no delay) and 4 or 5 `iMagic2` (an area, delay 1); a
    /// ranged template's special is never used; type 40 gives `heal_skill` = `iMagic3`; a spell of 0 or without a
    /// skill or effect row leaves the column null and is reported. Synthetic client skill tables and export through
    /// the stock readers and a run in process.
    #[test]
    fn map_505_npc_spells() {
        let (package, report) = run_with(NpcHostility::Peaceful, |server, client| {
            // Client skills 101001 and 101002 (51g §2.12: 15 moral, 17 class and page, 20 weapon family, 27 type 4)
            // with their type-4 details; 101003 has no detail row, so no effect.
            let main_columns: Vec<_> = (1..=33)
                .map(|column| match column {
                    1 => Column::U32,
                    2..=4 => Column::String,
                    _ => Column::I32,
                })
                .collect();
            let main = |id: u32| {
                main_columns
                    .iter()
                    .enumerate()
                    .map(|(index, column)| match (index + 1, column) {
                        (1, _) => Cell::U32(id),
                        (_, Column::String) => text("Synthetic skill"),
                        (15, _) => Cell::I32(7),
                        (17, _) => Cell::I32(1010),
                        (20, _) => Cell::I32(9),
                        (27, _) => Cell::I32(4),
                        _ => Cell::I32(0),
                    })
                    .collect::<Vec<_>>()
            };
            client.file(
                "data/skill_magic_main_us.tbl",
                tbl(&main_columns, &[main(101001), main(101002), main(101003)]),
            );
            // Type-4 details (51g §2.12, 26 columns): 2 buff type, 4 duration.
            let detail_columns: Vec<_> = std::iter::once(Column::U32).chain([Column::I32; 25]).collect();
            let detail = |id: u32| {
                let mut row = vec![Cell::U32(id)];
                row.extend((2..=26).map(|column| {
                    Cell::I32(match column {
                        2 => 1,
                        4 => 10,
                        _ => 0,
                    })
                }));
                row
            };
            client.file(
                "data/skill_magic_4.tbl",
                tbl(&detail_columns, &[detail(101001), detail(101002)]),
            );
            // Monster 500 ranged (byDirectAttack 1) with special 2; 501 melee with special 4; 7 a melee healer
            // (type 40) with special 2 and `iMagic1` 0.
            let monsters = fs::read_to_string(server.join("K_MONSTER.csv")).unwrap();
            let mut lines = monsters.lines();
            let mut text = format!("{},iMagic1,iMagic2,iMagic3\n", lines.next().unwrap());
            for line in lines {
                let mut fields: Vec<String> = line.split(',').map(str::to_owned).collect();
                let (kind, direct, special, spells) = match fields[0].as_str() {
                    "500" => (None, "1", "2", "101001,101002,0"),
                    "501" => (None, "0", "4", "101001,101002,0"),
                    _ => (Some("40"), "0", "2", "0,101003,101001"),
                };
                if let Some(kind) = kind {
                    fields[5] = kind.to_owned();
                }
                fields[30] = direct.to_owned();
                fields[31] = special.to_owned();
                text.push_str(&format!("{},{spells}\n", fields.join(",")));
            }
            fs::write(server.join("K_MONSTER.csv"), text).unwrap();
            // KOP-062: with converted skills, every class has a coefficient row.
            let classes: Vec<String> = (101..=112)
                .chain(201..=212)
                .map(|class| format!("{class},0.1,0.2,0.3,0.4,0.5,0.6,0.7,0.8,0.9,1.0,1.1,1.2,1.3,1.4"))
                .collect();
            csv(
                server,
                "COEFFICIENT",
                "sClass,ShortSword,Sword,Axe,Club,Spear,Pole,Staff,Bow,Hp,Mp,Sp,Ac,Hitrate,Evasionrate",
                &classes.iter().map(String::as_str).collect::<Vec<_>>(),
            );
        });
        let combat = rows(&package, "npc_combat");
        let spells = |id| {
            let row = row(&combat, id);
            ["cast_skill", "special_skill", "special_chance", "heal_skill"]
                .map(|key| row.get(key).and_then(Value::as_integer))
        };
        let special = |id| {
            let row = row(&combat, id);
            (
                row.get("special_area").and_then(Value::as_bool),
                row.get("special_delay").and_then(Value::as_float),
            )
        };
        assert_eq!(spells(500), [Some(101001), None, None, None]);
        assert_eq!(special(500), (None, None));
        assert_eq!(spells(501), [None, Some(101002), Some(999), None]);
        assert_eq!(special(501), (Some(true), Some(1.0)));
        assert_eq!(spells(7), [None, None, None, Some(101001)]);
        let server = serde_json::to_value(report.server.as_ref().unwrap()).unwrap();
        let findings = server["findings"].as_array().unwrap();
        assert!(
            findings
                .iter()
                .any(|finding| finding["reason"].as_str().is_some_and(
                    |reason| reason == "MAP-505: special_skill left null; spell 0 has no usable effect"
                )),
            "{findings:?}"
        );
    }

    /// MAP-544: each `Connect_Image` row becomes a `portraits` row with `first` the texture of its column-2
    /// `Quest_Image` row and `second` that of column 3 when it differs, else null; a missing picture leaves the
    /// column null and is reported; a location's column 9 adds the still portrait 100,000 + key. The pictures
    /// convert as UI textures. Synthetic client tables and textures through the stock readers and a run in
    /// process.
    #[test]
    fn map_544_portraits() {
        use crate::zone::zone_fixture;

        let (package, report) = run_with(NpcHostility::Peaceful, |_, client| {
            client
                .file(
                    "data/Quest_Image_us.tbl",
                    tbl(
                        &[Column::U32, Column::String],
                        &[
                            vec![Cell::U32(1), text("UI\\portrait_a.dxt")],
                            vec![Cell::U32(2), text("UI\\portrait_b.dxt")],
                            vec![Cell::U32(3), text("UI\\absent.dxt")],
                        ],
                    ),
                )
                .file(
                    "data/Connect_Image_us.tbl",
                    tbl(
                        &[Column::U32, Column::I32, Column::I32],
                        &[
                            vec![Cell::U32(10), Cell::I32(1), Cell::I32(2)],
                            vec![Cell::U32(11), Cell::I32(1), Cell::I32(1)],
                            vec![Cell::U32(12), Cell::I32(3), Cell::I32(2)],
                        ],
                    ),
                )
                .file("ui/portrait_a.dxt", zone_fixture::dxt())
                .file("ui/portrait_b.dxt", zone_fixture::dxt());
            // One location (51g §2.20) whose column 9 names picture 2.
            let mut location: Vec<_> = (0..14).map(|_| Cell::I32(0)).collect();
            location[0] = Cell::U32(5);
            location[8] = Cell::I32(2);
            let columns: Vec<_> = std::iter::once(Column::U32).chain([Column::I32; 13]).collect();
            client.file("data/Quest_Npc_Desc_us.tbl", tbl(&columns, &[location]));
        });
        let portraits = rows(&package, "portraits");
        let pictures = |id| {
            let row = row(&portraits, id);
            ["first", "second"].map(|key| row.get(key).and_then(Value::as_str).map(str::to_owned))
        };
        let (a, b) = (
            Some("ui/portrait_a.ktx2".to_owned()),
            Some("ui/portrait_b.ktx2".to_owned()),
        );
        assert_eq!(pictures(10), [a.clone(), b.clone()]);
        assert_eq!(pictures(11), [a, None]);
        assert_eq!(pictures(12), [None, b.clone()]);
        assert_eq!(pictures(100_002), [b, None]);
        for id in ["ui/portrait_a.ktx2", "ui/portrait_b.ktx2"] {
            assert!(package.asset(&id.parse().unwrap()).is_some(), "{id}");
        }
        let server = serde_json::to_value(report.server.as_ref().unwrap()).unwrap();
        let reported = server.to_string();
        assert!(
            reported.contains("MAP-544 portrait 12 has no first picture"),
            "{reported}"
        );
    }

    /// MAP-262: `ko/server_zone` rows for the converted `ZONE_INFO` rows: `server_zone`, `map`, `entry` (InitX / 100,
    /// −InitZ / 100) and `cell_size` from the zone's MAP-257 walk grid, null for a zone without a grid. The walk grid
    /// is a real `.cswalk` asset and the zone server files go through the zone-server parser.
    #[test]
    fn map_262_server_zones_with_the_walk_grid_cell_size() {
        use cs_formats::walk::{CELL_WALKABLE, Flags, WalkGrid};
        use cs_pack_core::{AssetKind, Role};

        use crate::server::zones::{
            ZoneNumbering, ZonesOutput,
            toml_doc::{StartDoc, ZoneServerDoc},
        };

        let server = tempfile::tempdir().unwrap();
        export(server.path());
        csv(
            server.path(),
            "ZONE_INFO",
            "ZoneNo,strZoneName,InitX,InitZ",
            &[
                "1,synthetic.smd,12345,6789",
                "2,second.smd,100,-200",
                "3,third.smd,0,0",
            ],
        );
        for map in ["second", "third"] {
            fs::write(server.path().join(format!("maps/{map}.smd")), []).unwrap();
        }
        let data = ServerData::new(
            server.path().to_owned(),
            ServerExport::open(server.path(), None).unwrap(),
            NpcHostility::Peaceful,
        );
        let grid = WalkGrid::new(
            [0.0, -8.0],
            4.0,
            2,
            2,
            Flags { z_high_closed: true },
            vec![CELL_WALKABLE; 4],
        )
        .unwrap();
        let walk = crate::asset::Asset {
            id: "zones/synthetic.cswalk".parse().unwrap(),
            kind: AssetKind::Zone,
            role: Role::Server,
            bytes: grid.to_bytes().unwrap(),
        };
        let zone_servers = [(10, Some("zones/synthetic.cswalk")), (20, None)]
            .into_iter()
            .map(|(id, walk_grid)| {
                let doc = ZoneServerDoc {
                    format: cs_formats::zone_server::FORMAT_VERSION,
                    events: None,
                    walk_grid: walk_grid.map(str::to_owned),
                    start: StartDoc {
                        position: [1.0, 0.0, -1.0],
                        heading: 0.0,
                    },
                    weather: None,
                    binds: Vec::new(),
                    warps: Vec::new(),
                    spawns: Vec::new(),
                    objects: Vec::new(),
                    switches: Vec::new(),
                    areas: Vec::new(),
                    surfaces: Vec::new(),
                };
                (id, doc.into_validated_asset(id).unwrap().1)
            })
            .collect();
        let output = ZonesOutput {
            global_events: Vec::new(),
            assets: vec![walk],
            strings: Default::default(),
            warp_texts: Vec::new(),
            zone_servers,
            frontier_zone: None,
            home_areas: Default::default(),
            keeper_objectives: Vec::new(),
            double_point_tiles: Vec::new(),
            object_npc_templates: Default::default(),
            talk_triggers: None,
            stage_heights: Vec::new(),
            island: Default::default(),
            siege: Default::default(),
            contest_heights: Vec::new(),
            report: Default::default(),
        };
        let mut report = data.report();
        let mut package = Package::default();
        super::super::tables::write(
            &data,
            &Default::default(),
            &ZoneNumbering::new([10, 20]),
            &output,
            &mut report,
            &mut package,
            &cs_profile::engine::engine_tables().unwrap(),
        )
        .unwrap();
        let zones = rows(&package, "ko/server_zone");
        assert_eq!(zones.len(), 2);
        let entry = |row: &toml::Table| -> Vec<f64> {
            row["entry"]
                .as_array()
                .unwrap()
                .iter()
                .map(|value| value.as_float().unwrap())
                .collect()
        };
        assert_eq!(zones[0]["zone"].as_integer(), Some(10));
        assert_eq!(zones[0]["server_zone"].as_integer(), Some(1));
        assert_eq!(zones[0]["map"].as_str(), Some("synthetic.smd"));
        assert_eq!(entry(&zones[0]), [123.45, -67.89]);
        assert_eq!(zones[0]["cell_size"].as_float(), Some(4.0));
        assert_eq!(zones[1]["zone"].as_integer(), Some(20));
        assert_eq!(zones[1]["server_zone"].as_integer(), Some(2));
        assert_eq!(entry(&zones[1]), [1.0, 2.0]);
        assert!(!zones[1].contains_key("cell_size"));
        // The table's schema declares the nullable `cell_size` column with MAP-262's bounds.
        let schema: toml::Table = toml::from_slice(
            &package
                .asset(&cs_profile::schema_file_id("ko/server_zone").parse().unwrap())
                .unwrap()
                .bytes,
        )
        .unwrap();
        let column = schema["column"]
            .as_array()
            .unwrap()
            .iter()
            .find(|column| column["name"].as_str() == Some("cell_size"))
            .unwrap();
        assert_eq!(column["nullable"].as_bool(), Some(true));
        assert_eq!(column["type"].as_str(), Some("f32"));
        assert_eq!(column["min"].as_float(), Some(0.25));
        assert_eq!(column["max"].as_float(), Some(64.0));
    }

    /// MAP-259 (Q-1331): `tables/levels` holds every level of either source, the client table winning where both
    /// hold a level, the difference reported; MAP-260 `ko/coefficient`; MAP-263 `ko/monster_item`.
    #[test]
    fn map_259_260_263_levels_coefficients_and_drops() {
        let (package, report) = run(NpcHostility::Peaceful);
        let levels: Vec<_> = rows(&package, "levels")
            .iter()
            .map(|row| {
                (
                    row["level"].as_integer().unwrap(),
                    row["experience"].as_integer().unwrap(),
                )
            })
            .collect();
        assert_eq!(levels, [(1, 60), (2, 200), (3, 900)]);
        let server = serde_json::to_value(report.server.as_ref().unwrap()).unwrap();
        assert_eq!(server["level_curve"]["from_export"], serde_json::json!([3]));
        assert_eq!(
            server["level_curve"]["differing"],
            serde_json::json!([{"level": 1, "client": 60, "export": 50}])
        );
        let coefficient = rows(&package, "ko/coefficient");
        assert_eq!(coefficient.len(), 1);
        assert_eq!(coefficient[0]["class"].as_integer(), Some(101));
        for (key, value) in [
            ("short_sword", 0.1),
            ("sword", 0.2),
            ("axe", 0.3),
            ("club", 0.4),
            ("spear", 0.5),
            ("pole", 0.6),
            ("staff", 0.7),
            ("bow", 0.8),
            ("hp", 0.9),
            ("mp", 1.0),
            ("sp", 1.1),
            ("ac", 1.2),
            ("hitrate", 1.3),
            ("evasionrate", 1.4),
        ] {
            assert_eq!(coefficient[0][key].as_float(), Some(value), "{key}");
        }
        let drops = rows(&package, "ko/monster_item");
        assert_eq!(drops.len(), 1);
        assert_eq!(
            ["index", "item_1", "chance_1", "item_2", "chance_2"]
                .map(|key| drops[0][key].as_integer().unwrap()),
            [4, 110_000_000, 2500, 0, 0]
        );
        for name in ["ko/coefficient", "ko/monster_item"] {
            let asset = package
                .asset(&format!("tables/{name}.toml").parse().unwrap())
                .unwrap();
            assert_eq!(asset.role, cs_pack_core::Role::Server, "{name}");
        }
    }
}
