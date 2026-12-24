//! MAP-740 and MAP-743–746 companion data.

use std::collections::{BTreeMap, BTreeSet};

use cs_pack_core::{AssetKind, Role};
use ko_formats::{
    server_export::{Cell, Row, Severity, Table},
    tables::items::ItemBase,
};
use toml::{Table as SourceRow, Value};

use super::{ServerData, ServerReport, integer, items, tables::write_source};
use crate::{asset::ValidatedAsset, plugin::FormatResult, raw_table::Sources, writer::Package};

pub(crate) fn familiar_id(item: u32) -> Option<u16> {
    let step = |base| u16::try_from((item - base) / 1000).ok();
    match item {
        610001000..=610019000 if item.is_multiple_of(1000) => step(610000000),
        620001000 | 620002000 | 620003000 => step(620000000).map(|id| 100 + id),
        630001000 | 630002000 | 630003000 => step(630000000).map(|id| 110 + id),
        508088000 => Some(201),
        508098000 => Some(202),
        508089000 => Some(203),
        508099000 => Some(204),
        _ => None,
    }
}

pub(crate) fn guard_id(monster: i64) -> Option<u16> {
    match monster {
        5101 => Some(1001),
        5102 => Some(1002),
        5151 => Some(1003),
        5152 => Some(1004),
        _ => None,
    }
}

pub(super) fn name<'a>(table: &'a Table, row: &'a Row) -> &'a str {
    match table.cell(row, "strName") {
        Some(Cell::Text(name)) => name.trim(),
        _ => "",
    }
}

/// The export's `ITEM.strName` of each item in `ids` that has a row (the first, SVD-115), trimmed (SVD-102).
pub(crate) fn item_names<'a>(data: &'a ServerData, ids: &BTreeSet<u32>) -> BTreeMap<u32, &'a str> {
    let table = &data.export.tables["ITEM"];
    let mut names = BTreeMap::new();
    for row in &table.rows {
        if let Ok(id) = u32::try_from(integer(table, row, "Num"))
            && ids.contains(&id)
        {
            names.entry(id).or_insert_with(|| name(table, row));
        }
    }
    names
}

/// MAP-322 (Q-2009): the export's `ITEM.Weight` of each item (the first row, SVD-115).
pub(crate) fn item_weights(data: &ServerData) -> BTreeMap<u32, i32> {
    item_column(data, "Weight")
}

/// MAP-322 (Q-2024): each server item's `ITEM.Duration`, the durability the stock server gives a new copy.
pub(crate) fn item_durations(data: &ServerData) -> BTreeMap<u32, i32> {
    item_column(data, "Duration")
}

fn item_column(data: &ServerData, column: &str) -> BTreeMap<u32, i32> {
    let Some(table) = data.export.tables.get("ITEM") else {
        return BTreeMap::new();
    };
    let mut values = BTreeMap::new();
    for row in &table.rows {
        if let Ok(id) = u32::try_from(integer(table, row, "Num")) {
            values.entry(id).or_insert_with(|| integer(table, row, column));
        }
    }
    values
}

fn familiar_items(data: &ServerData) -> impl Iterator<Item = (&Table, &Row, u32, u16)> {
    let table = &data.export.tables["ITEM"];
    table.rows.iter().filter_map(move |row| {
        let number = u32::try_from(integer(table, row, "Num")).ok()?;
        let kind = familiar_id(number)?;
        matches!(integer(table, row, "Kind"), 151 | 152).then_some((table, row, number, kind))
    })
}

pub(crate) fn server_items(data: &ServerData) -> impl Iterator<Item = ItemBase> {
    let table = &data.export.tables["ITEM"];
    table.rows.iter().filter_map(move |row| {
        let n = |key| integer(table, row, key);
        let item_id = u32::try_from(n("Num")).ok()?;
        let familiar = matches!(n("Kind"), 151 | 152) && familiar_id(item_id).is_some();
        let scroll = item_id.is_multiple_of(1000)
            && matches!(n("Kind"), 171 | 255)
            && transformation_name(name(table, row)).is_some();
        if !familiar && !scroll {
            return None;
        }
        Some(ItemBase {
            item_id,
            extension_table: u8::MAX,
            name: name(table, row).to_owned(),
            description: String::new(),
            unused: 0,
            shop_filter: 0,
            model_resource: 0,
            icon_resource: 0,
            attack_sound: 0,
            struck_sound: 0,
            item_kind: n("Kind") as u8,
            robe: 0,
            wear_position: n("Slot") as u8,
            race: n("Race") as u8,
            class: n("Class") as u8,
            damage: n("Damage") as i16,
            attack_interval: n("Delay") as i16,
            reach: n("Range") as i16,
            weight: n("Weight") as i16,
            durability: n("Duration") as i16,
            price: n("BuyPrice"),
            sale_kind: 0,
            armour_class: n("Ac") as i16,
            stacking: n("Countable") as u8,
            use_skill: n("Effect1").max(0) as u32,
            element_effect: n("Effect2").max(0) as u32,
            level_min: n("ReqLevel").min(127) as i8,
            level_max: n("ReqLevelMax").min(127) as i8,
            rank: n("ReqRank") as u8,
            title: n("ReqTitle") as u8,
            required_stats: ["ReqStr", "ReqSta", "ReqDex", "ReqIntel", "ReqCha"].map(|key| n(key) as u8),
            shop_group: n("SellingGroup") as u8,
            grade: n("ItemType") as u8,
            national_point_price: 0,
            fixed_shop_slot: 0,
        })
    })
}

pub(super) fn transformation_name(name: &str) -> Option<&str> {
    name.strip_suffix(" Transformation Scroll")
        .or_else(|| name.strip_suffix(" Transformation scroll"))
}

pub(crate) fn food(kind: u8, id: u32) -> u16 {
    if !matches!(kind, 175 | 176) {
        return 0;
    }
    match id {
        389570000 => 1000,
        389580000 => 3000,
        389590000 => 5000,
        389600000 | 389610000 | 389620000 | 389630000 => 2000,
        _ => 0,
    }
}

/// The looks and characters of converted NPC templates, for MAP-750's clip-20 report.
struct PetClipCheck {
    template_looks: BTreeMap<i64, i64>,
    characters: BTreeMap<i64, String>,
}

impl PetClipCheck {
    fn new(package: &Package) -> FormatResult<Self> {
        use crate::profile::skill_tables::package_rows;
        let pairs = |table: &str, value: &str| -> FormatResult<Vec<(i64, Value)>> {
            Ok(package_rows(package, table)?
                .into_iter()
                .filter_map(|row| Some((row.get("id")?.as_integer()?, row.get(value)?.clone())))
                .collect())
        };
        Ok(Self {
            template_looks: pairs("npc_templates", "look")?
                .into_iter()
                .filter_map(|(id, look)| Some((id, look.as_integer()?)))
                .collect(),
            characters: pairs("looks", "character")?
                .into_iter()
                .filter_map(|(id, character)| Some((id, character.as_str()?.to_owned())))
                .collect(),
        })
    }

    /// True when the template's converted clip table is known and has no clip 20. Missing looks, characters or
    /// clip tables are reported by their own mappings.
    fn lacks_clip(&self, package: &Package, template: u32) -> FormatResult<bool> {
        use cs_formats::character::{clips, descriptor};
        let Some(character) = self
            .template_looks
            .get(&i64::from(template))
            .and_then(|look| self.characters.get(look))
        else {
            return Ok(false);
        };
        let Some(asset) = package.asset(&character.parse()?) else {
            return Ok(false);
        };
        let character = descriptor::parse(&asset.bytes)?;
        let Some(asset) = package.asset(&character.clips.parse()?) else {
            return Ok(false);
        };
        Ok(clips::parse(&asset.bytes)?.get(20).is_none())
    }
}

fn familiar_row(id: u16, item: u32, template: u32) -> SourceRow {
    let (hp, mp, attack, defence, hp_level, mp_level, attack_level, defence_level, resists_level) = if matches!(id, 101..=103 | 111..=113)
    {
        (150, 75, 15, 15, 30.0, 15.0, 4.5, 3.0, 1.5)
    } else {
        (100, 50, 10, 10, 20.0, 10.0, 3.0, 2.0, 1.0)
    };
    items::source_row([
        ("id", i64::from(id).into()),
        ("key", format!("ko_familiar_{id}").into()),
        ("role", "familiar".into()),
        ("template", template.into()),
        ("item", item.into()),
        ("stances", stances(&["assist", "protect", "loot"])),
        ("stance", "assist".into()),
        ("level_max", 99.into()),
        ("hp", hp.into()),
        ("mp", mp.into()),
        ("attack", attack.into()),
        ("defence", defence.into()),
        ("hp_level", hp_level.into()),
        ("mp_level", mp_level.into()),
        ("attack_level", attack_level.into()),
        ("defence_level", defence_level.into()),
        ("resists", Value::Array(vec![0.into(); 6])),
        ("resists_level", resists_level.into()),
        ("follow_distance", 3.0.into()),
        ("attack_range", 2.0.into()),
        ("attack_interval", 1.5.into()),
        ("search_range", 15.0.into()),
        ("regen", 1.0.into()),
    ])
}

fn guard_row(id: u16, template: u32) -> SourceRow {
    items::source_row([
        ("id", i64::from(id).into()),
        ("key", format!("ko_guard_{id}").into()),
        ("role", "guard".into()),
        ("template", template.into()),
        (
            "stances",
            stances(&["hide", "guard", "hold", "watch", "formation", "rest"]),
        ),
        ("stance", "guard".into()),
    ])
}

fn stances(values: &[&str]) -> Value {
    Value::Array(values.iter().map(|&stance| stance.into()).collect())
}

fn familiar_template(
    templates: &BTreeMap<&str, u32>,
    emitted: &BTreeSet<u32>,
    name: &str,
) -> Option<(u32, bool)> {
    const FALLBACK: u32 = super::templates::NPC_TEMPLATE_OFFSET + 19019;
    templates
        .get(name)
        .copied()
        .filter(|id| emitted.contains(id))
        .map(|id| (id, false))
        .or_else(|| emitted.contains(&FALLBACK).then_some((FALLBACK, true)))
}

pub(crate) fn write(
    data: &ServerData,
    sources: &Sources,
    package: &mut Package,
    report: &mut ServerReport,
) -> FormatResult<()> {
    let compiled = items::item_table(package, "items")?;
    let monsters = &data.export.tables["K_MONSTER"];
    let mut templates = BTreeMap::new();
    for row in &monsters.rows {
        let id = integer(monsters, row, "sSid") as u32;
        let name = name(monsters, row);
        if !name.is_empty() && data.template_keys.contains(&id) {
            let lowest = templates.entry(name).or_insert(id);
            *lowest = (*lowest).min(id);
        }
    }
    let mut rows = Vec::new();
    let exported_items = &data.export.tables["ITEM"];
    for row in &exported_items.rows {
        if matches!(integer(exported_items, row, "Kind"), 151 | 152)
            && u32::try_from(integer(exported_items, row, "Num"))
                .ok()
                .and_then(familiar_id)
                .is_none()
        {
            report.row_warning(
                exported_items,
                row,
                "Num",
                "MAP-743: familiar item has no specified kind ID",
            );
        }
    }
    let pet_clip = PetClipCheck::new(package)?;
    for (table, row, item, id) in familiar_items(data) {
        if !items::has_item(compiled.as_ref(), item) {
            report.row_warning(table, row, "Num", "MAP-743: familiar item was not converted");
            continue;
        }
        let (template, fallback) = familiar_template(&templates, &data.template_keys, name(table, row))
            .ok_or_else(|| format!("MAP-743: missing fallback template for familiar kind {id}"))?;
        if fallback {
            report.row_warning(
                table,
                row,
                "Num",
                format!("MAP-743: familiar kind {id} uses fallback template"),
            );
        }
        // MAP-750 (Q-1195): familiar speech plays the familiar model's clip 20.
        if pet_clip.lacks_clip(package, template)? {
            report.row_warning(
                table,
                row,
                "Num",
                format!("MAP-750: familiar kind {id} template {template} has no clip 20 for familiar speech"),
            );
        }
        rows.push(familiar_row(id, item, template));
    }
    let familiar_count = rows.len();
    use crate::profile::skill_tables::{guard_template, package_rows};
    if let Some(table) = sources.table("skill_magic_9") {
        use crate::profile::skill_tables::guard_monster;
        for (&id, row) in &table.rows {
            if guard_monster(row).is_some() && guard_template(row).is_none() {
                report.find(
                    Severity::Warning,
                    std::path::Path::new("data/skill_magic_9.tbl"),
                    0,
                    None,
                    format!("MAP-744: skill {id} names a monster outside the guard kind mapping"),
                );
            }
        }
    }
    let guards: BTreeSet<_> = sources
        .table("skill_magic_9")
        .into_iter()
        .flat_map(|table| table.rows.values())
        .filter_map(|row| guard_template(row))
        .collect();
    let mut effects = package_rows(package, "skill_effects")?;
    let mut missing_guards = BTreeSet::new();
    let skill_source = std::path::Path::new("data/skill_magic_9.tbl");
    for (template, id) in guards {
        if data.template_keys.contains(&template) {
            rows.push(guard_row(id, template));
        } else {
            missing_guards.insert(i64::from(id));
            report.find(
                Severity::Warning,
                skill_source,
                0,
                None,
                format!("MAP-744: guard kind {id} omitted because template {template} is missing"),
            );
        }
    }
    let removed = omit_guard_summons(&mut effects, &missing_guards);
    if !removed.is_empty() {
        for skill in removed {
            report.find(
                Severity::Warning,
                skill_source,
                0,
                None,
                format!("MAP-744: summon omitted from skill {skill} because its guard template is missing"),
            );
        }
        crate::profile::skill_tables::emit(package, "skill_effects", effects.clone())?;
    }
    report.c7_rows.extend([
        ("familiar_kinds", familiar_count),
        ("guard_kinds", rows.len() - familiar_count),
        (
            "familiar_skills",
            package_rows(package, "skills")?
                .iter()
                .filter(|row| row.get("caster").and_then(Value::as_str) == Some("familiar"))
                .count(),
        ),
        (
            "guard_summons",
            effects
                .iter()
                .filter(|row| row["kind"].as_str() == Some("summon"))
                .count(),
        ),
        (
            "familiar_recipes",
            report
                .service_recipe_counts
                .get("familiar")
                .copied()
                .unwrap_or_default(),
        ),
    ]);
    rows.sort_by_key(|row| row["id"].as_integer());
    write_source("companion_kinds", Role::Both, rows, package, report)?;

    use cs_profile::engine::companion_profile::{SHARED_FILE, WORLD_FILE};
    let shared = shared_values(data.familiars_enabled);
    let world: SourceRow = toml::from_str(include_str!("companions.toml"))?;
    package.add(vec![
        ValidatedAsset::toml(SHARED_FILE, AssetKind::Profile, Role::Both, &shared)?,
        ValidatedAsset::toml(WORLD_FILE, AssetKind::Profile, Role::Server, &world)?,
    ])?;
    report
        .value_groups
        .extend(["companions".into(), "companions_world".into()]);
    Ok(())
}

fn omit_guard_summons(effects: &mut Vec<SourceRow>, missing: &BTreeSet<i64>) -> Vec<i64> {
    let mut removed = BTreeMap::<i64, i64>::new();
    effects.retain_mut(|row| {
        let skill = row["skill"].as_integer().expect("skill effect key");
        if row["kind"].as_str() == Some("summon")
            && row
                .get("companion")
                .and_then(Value::as_integer)
                .is_some_and(|id| missing.contains(&id))
        {
            *removed.entry(skill).or_default() += 1;
            return false;
        }
        if let Some(count) = removed.get(&skill) {
            let order = row["order"].as_integer().expect("skill effect order");
            row.insert("order".into(), (order - count).into());
        }
        true
    });
    removed.into_keys().collect()
}

fn shared_values(enabled: bool) -> SourceRow {
    let mut familiar = items::source_row([("loot_supply", "kind = 170".into())]);
    if enabled {
        familiar.insert("slot".into(), 13.into());
    }
    items::source_row([("familiars", familiar.into())])
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn q_978_partial_templates_use_the_npc_fallback_and_drop_guard_summons() {
        let named = BTreeMap::from([("Synthetic kind", 300)]);
        assert_eq!(
            familiar_template(&named, &BTreeSet::from([300]), "Synthetic kind"),
            Some((300, false))
        );
        assert_eq!(
            familiar_template(&named, &BTreeSet::from([119019]), "Synthetic kind"),
            Some((119019, true))
        );
        assert_eq!(
            familiar_template(&named, &BTreeSet::from([19019]), "Synthetic kind"),
            None
        );

        let mut effects = vec![
            items::source_row([
                ("skill", 42.into()),
                ("order", 0.into()),
                ("kind", "summon".into()),
                ("companion", 1001.into()),
            ]),
            items::source_row([
                ("skill", 42.into()),
                ("order", 1.into()),
                ("kind", "status".into()),
            ]),
            items::source_row([
                ("skill", 43.into()),
                ("order", 0.into()),
                ("kind", "summon".into()),
                ("companion", 1002.into()),
            ]),
        ];
        assert_eq!(omit_guard_summons(&mut effects, &BTreeSet::from([1001])), [42]);
        assert_eq!(effects.len(), 2);
        assert_eq!(effects[0]["order"].as_integer(), Some(0));
        assert_eq!(effects[1]["companion"].as_integer(), Some(1002));
    }

    #[test]
    fn q_978_guard_keys_use_kind_ids() {
        for (template, id) in [(5101, 1001), (5102, 1002), (5151, 1003), (5152, 1004)] {
            assert_eq!(guard_id(template.into()), Some(id));
            let row = guard_row(id, template);
            assert_eq!(row["id"], Value::Integer(id.into()));
            assert_eq!(row["key"], Value::String(format!("ko_guard_{id}")));
            assert_eq!(row["template"], Value::Integer(template.into()));
        }
    }

    #[test]
    fn map_746_map_760_shared_values_follow_enabled_switch() {
        assert_eq!(shared_values(true)["familiars"]["slot"].as_integer(), Some(13));
        let disabled = shared_values(false);
        assert!(!disabled["familiars"].as_table().unwrap().contains_key("slot"));
        assert_eq!(disabled["familiars"]["loot_supply"].as_str(), Some("kind = 170"));
    }

    #[test]
    fn map_743_familiar_number_bands_and_fractional_growth() {
        for (item, id) in [
            (610001000, 1),
            (610019000, 19),
            (620003000, 103),
            (630001000, 111),
            (508099000, 204),
        ] {
            assert_eq!(familiar_id(item), Some(id));
            let row = familiar_row(id, item, 300);
            assert_eq!(row["item"].as_integer(), Some(i64::from(item)));
            assert_eq!(row["template"].as_integer(), Some(300));
            assert_eq!(row["level_max"].as_integer(), Some(99));
            assert_eq!(
                row["attack_level"].as_float(),
                Some(if !(100..=200).contains(&id) { 3.0 } else { 4.5 })
            );
        }
        assert_eq!(familiar_id(610020000), None);
        assert_eq!(familiar_id(620003001), None);
    }

    #[test]
    fn map_745_only_the_declared_food_kinds_and_numbers_feed() {
        assert_eq!(food(175, 389570000), 1000);
        assert_eq!(food(176, 389630000), 2000);
        assert_eq!(food(175, 389590000), 5000);
        assert_eq!(food(170, 389590000), 0);
        assert_eq!(food(175, 389590001), 0);
    }

    // MAP-767 (51u §15.6): familiar names are bounded by `familiars.name_max`, written to the world values.
    #[test]
    fn map_767_familiar_names_are_bounded() {
        let world: SourceRow = toml::from_str(include_str!("companions.toml")).unwrap();
        let name_max = &world["familiars"]["name_max"];
        assert_eq!(name_max.as_integer(), Some(16));
        let schema = cs_profile::engine::profile_schema().unwrap();
        schema
            .entry("familiars.name_max")
            .unwrap()
            .ty
            .from_toml(name_max)
            .unwrap();
    }

    // FMS-030 (Q-2243): a familiar's entity carries its kind's name, as the stock client labels it.
    #[test]
    fn q_2243_a_familiar_carries_its_kind_s_name() {
        let world: SourceRow = toml::from_str(include_str!("companions.toml")).unwrap();
        let entity_name = &world["familiars"]["entity_name"];
        assert_eq!(entity_name.as_str(), Some("template"));
        let schema = cs_profile::engine::profile_schema().unwrap();
        schema
            .entry("familiars.entity_name")
            .unwrap()
            .ty
            .from_toml(entity_name)
            .unwrap();
    }

    // MAP-742 (Q-2244): the items page's top-left image is the worn familiar item's icon, `img_pet`, as on the state
    // page.
    #[test]
    fn q_2244_the_items_page_shows_the_familiar_s_icon() {
        let ui: toml::Table = toml::from_str(include_str!("c7/companions_ui.toml")).unwrap();
        let ids = |window: &str| ui["fam"]["windows"][window]["ids"]["img_familiar"].as_str();
        assert_eq!(ids("familiar_items"), Some("img_pet"));
        assert_eq!(ids("familiar_items"), ids("familiar_state"));
    }

    // FAM-051 (Q-2246): the familiar bar starts horizontal and docked above the hotkey bar, docks only on its layout's
    // sides, and turns with the hotkey bar; each value passes the pinned schema.
    #[test]
    fn q_2246_the_familiar_bar_starts_docked_above_the_hotkeys() {
        let ui: toml::Table = toml::from_str(include_str!("c7/companions_ui.toml")).unwrap();
        let bar = ui["fam"]["bar"].as_table().unwrap();
        let expected: toml::Table = toml::from_str(
            r#"
            start_layout = 1
            start_dock = "above"
            layout_sides = [["left", "right"], ["above", "below"]]
            turn_with_hotkeys = true
            "#,
        )
        .unwrap();
        let schema = cs_profile::engine::profile_schema().unwrap();
        for (key, value) in &expected {
            assert_eq!(bar.get(key), Some(value), "{key}");
            schema
                .entry(&format!("fam.bar.{key}"))
                .unwrap()
                .ty
                .from_toml(value)
                .unwrap();
        }
    }
}
