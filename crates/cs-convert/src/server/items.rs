//! MAP-412, MAP-413 and MAP-421–422 item server data.

use std::{
    collections::{BTreeMap, BTreeSet},
    path::Path,
};

use cs_formats::table::{Table as CompiledTable, Value as CompiledValue};
use cs_pack_core::Role;
use cs_profile::{EngineTables, engine::items::resolve_rows};
use ko_formats::{
    server_export::Severity,
    tables::items::{ItemBase, ItemBaseTable, ItemExtensionTable, VARIANT_DIVISOR},
    tbl::Cell,
};
use toml::{Table, Value};

use super::{ServerData, ServerReport, integer, tables::write_source};
use crate::{
    asset::compiled_table_id,
    plugin::FormatResult,
    raw_table::{self, Sources},
    writer::Package,
};

const POINT_SHOP: u32 = 249_000;
const CATEGORY_SHOP: u32 = 900_000;
const PAGE_SIZE: u32 = 24;
const PAGES: u32 = 12;
/// MAP-413: (shop, item) the stock shop leaves out.
const UNLISTED: (u32, u32) = (232_000, 700_013_000);
/// 51g §2.6: the base table's fixed shop slot, column 39 (from 0).
const SLOT_COLUMN: usize = 38;

pub(crate) fn item_table(package: &Package, name: &str) -> FormatResult<Option<CompiledTable>> {
    let Some(asset) = package.asset(&compiled_table_id(name)?) else {
        return Ok(None);
    };
    Ok(Some(CompiledTable::from_bytes(&asset.bytes)?))
}

pub(super) fn report_waiting(engine: &EngineTables, report: &mut ServerReport) {
    if engine
        .get("shops")
        .is_some_and(|schema| schema.column("key").is_none())
    {
        report.tables_waiting.insert("shops.key", "MAP-413");
    }
}

pub(super) fn write_companion_tables(
    engine: &EngineTables,
    clan_creation_available: bool,
    package: &mut Package,
    report: &mut ServerReport,
) -> FormatResult<()> {
    let item_schema = cs_profile::schema_file_id("items").parse()?;
    if package.asset(&item_schema).is_none() {
        package.add(vec![crate::items::item_schema(engine, "items")?])?;
    }
    #[derive(serde::Deserialize)]
    struct Rows {
        row: Vec<Table>,
    }
    for (name, source) in [
        ("npc_menus", include_str!("npc_menus.toml")),
        ("item_services", include_str!("item_services.toml")),
    ] {
        let mut rows = toml::from_str::<Rows>(source)?.row;
        if name == "item_services" {
            upgrade_npc_effects(&mut rows, package, report)?;
            if report.familiars_enabled {
                let recipes = crate::profile::skill_tables::package_rows(package, "service_recipes")?;
                let familiar = rows
                    .iter_mut()
                    .find(|row| row["key"].as_str() == Some("familiar"))
                    .expect("familiar service");
                extend_familiar_outcomes(familiar, &recipes);
            } else {
                rows.retain(|row| row["key"].as_str() != Some("familiar"));
            }
        }
        if name == "npc_menus" && !clan_creation_available {
            for row in &mut rows {
                if let Some(choices) = row.get_mut("choices").and_then(Value::as_array_mut) {
                    choices
                        .retain(|choice| choice.get("action").and_then(Value::as_str) != Some("clan_create"));
                }
            }
        }
        write_source(name, Role::Both, rows, package, report)?;
    }
    Ok(())
}

/// MAP-422 (ISV-080, ISV-083; Q-1615): `ko_upgrade`'s outcomes 1 and 2 play the stock anvil's success and failure
/// effects 10101 and 10100 on the service NPC. An effect the package's effects table lacks is left out and reported,
/// as MAP-324 does for weapon effects.
const UPGRADE_NPC_EFFECTS: [(i64, i64); 2] = [(1, 10101), (2, 10100)];

fn upgrade_npc_effects(rows: &mut [Table], package: &Package, report: &mut ServerReport) -> FormatResult<()> {
    let effects: BTreeSet<i64> = crate::profile::skill_tables::package_rows(package, "effects")?
        .iter()
        .filter_map(|row| row.get("id").and_then(Value::as_integer))
        .collect();
    let Some(outcomes) = rows
        .iter_mut()
        .find(|row| row["key"].as_str() == Some("ko_upgrade"))
        .and_then(|row| row.get_mut("outcomes"))
        .and_then(Value::as_array_mut)
    else {
        return Ok(());
    };
    for (outcome, effect) in UPGRADE_NPC_EFFECTS {
        let Some(row) = outcomes
            .iter_mut()
            .filter_map(Value::as_table_mut)
            .find(|row| row["id"].as_integer() == Some(outcome))
        else {
            continue;
        };
        if effects.contains(&effect) {
            row.insert("npc_effect".into(), effect.into());
        } else {
            report.find(
                Severity::Warning,
                Path::new(crate::effects_table::STOCK),
                0,
                None,
                format!("MAP-422: ko_upgrade outcome {outcome} npc_effect {effect} is not a converted effect; omitted"),
            );
        }
    }
    Ok(())
}

fn extend_familiar_outcomes(service: &mut Table, recipes: &[Table]) {
    let outcomes = service["outcomes"].as_array_mut().expect("familiar outcomes");
    for recipe in recipes
        .iter()
        .filter(|recipe| recipe["service"].as_integer() == Some(5))
    {
        let id = recipe["id"].as_integer().expect("recipe ID");
        if id > 3 {
            outcomes.insert(
                outcomes.len() - 1,
                Value::Table(Table::from_iter([
                    ("id".into(), id.into()),
                    ("key".into(), format!("transformed_{id}").into()),
                    ("animation".into(), "success".into()),
                ])),
            );
        }
    }
}

pub(super) fn has_item(items: Option<&CompiledTable>, number: u32) -> bool {
    items.is_some_and(|items| items.get(number).is_some())
}

/// Full numbers in MAP-413, MAP-419 and MAP-421 use the profile's base fallback (MAP-321); so do the item numbers of
/// quest steps and events, variants included (ITM-002A, Q-2198).
pub(crate) fn resolves_item_number(items: Option<&CompiledTable>, number: u32) -> bool {
    resolve_rows(items, None, VARIANT_DIVISOR, true, number).is_ok()
}

pub(super) fn source_row<const N: usize>(fields: [(&str, Value); N]) -> Table {
    fields
        .into_iter()
        .map(|(name, value)| (name.into(), value))
        .collect()
}

fn category(item: &ItemBase) -> Option<u32> {
    match (item.item_id / 100_000_000, item.item_kind) {
        (1, 21 | 22 | 31 | 32 | 51 | 52 | 60) => Some(1),
        (2, 210) => Some(2),
        (1, 11 | 70 | 71 | 80) => Some(3),
        (2, 220) => Some(4),
        (1, 110) => Some(5),
        (2, 230) => Some(6),
        (1, 41..=43) => Some(7),
        (2, 240) => Some(8),
        _ => None,
    }
}

fn position(slot: i16) -> Option<(u32, u32)> {
    let (page, place) = (i32::from(slot) / 100 - 1, i32::from(slot) % 100 - 1);
    ((0..PAGES as i32).contains(&page) && (0..PAGE_SIZE as i32).contains(&place))
        .then_some((page as u32, place as u32))
}

pub(super) fn write_shops(
    data: &ServerData,
    raw: &Sources,
    report: &mut ServerReport,
    package: &mut Package,
    items: Option<&CompiledTable>,
) -> FormatResult<()> {
    let mut groups = BTreeSet::from([POINT_SHOP]);
    for name in ["K_MONSTER", "K_NPC"] {
        let table = &data.export.tables[name];
        let offset = if name == "K_NPC" {
            super::templates::NPC_TEMPLATE_OFFSET
        } else {
            0
        };
        groups.extend(table.rows.iter().filter_map(|row| {
            let id = u32::try_from(integer(table, row, "sSid")).ok()? + offset;
            let group = u32::try_from(integer(table, row, "iSellingGroup")).ok()?;
            (group != 0 && data.template_keys.contains(&id)).then_some(group)
        }));
    }
    let shop_ids: BTreeSet<_> = groups
        .iter()
        .copied()
        .chain(CATEGORY_SHOP + 1..=CATEGORY_SHOP + 8)
        .collect();
    let shops = shop_ids
        .into_iter()
        .map(|id| {
            let rental = (CATEGORY_SHOP + 1..=CATEGORY_SHOP + 8).contains(&id);
            source_row([
                ("id", id.into()),
                ("currency", u32::from(id == POINT_SHOP).into()),
                ("buys", (!rental).into()),
                ("pages", PAGES.into()),
                ("page_size", PAGE_SIZE.into()),
                ("grant_state", if rental { 2 } else { 0 }.into()),
                (
                    "grant_lifetime",
                    if rental {
                        i64::from(data.rental_beginner_hours) * 3600
                    } else {
                        0
                    }
                    .into(),
                ),
            ])
        })
        .collect();

    let mut entries = BTreeMap::new();
    if let Some(source) = raw.table(raw_table::BASE) {
        let base = ItemBaseTable::from_table(source)?;
        // Q-2090: without slot codes (1.298) the shops are filled in the table's row order instead.
        let row_order = raw.lacks(raw_table::BASE, SLOT_COLUMN);
        let extensions = raw
            .extensions()
            .iter()
            .map(|(set, table)| Ok((*set, ItemExtensionTable::from_table(table)?)))
            .collect::<FormatResult<BTreeMap<_, _>>>()?;
        let mut category_counts = [0; 8];
        for item in base.kept_rows() {
            if !matches!(item.shop_filter, 0 | 6) {
                continue;
            }
            let Some(extension) = extensions.get(&item.extension_table) else {
                continue;
            };
            let prefix = u32::from(item.shop_group) * VARIANT_DIVISOR;
            for &shop in groups
                .range(prefix..prefix + VARIANT_DIVISOR)
                .filter(|_| !row_order)
            {
                let suffix = shop % VARIANT_DIVISOR;
                let Some(ext) = extension
                    .rows
                    .binary_search_by_key(&suffix, |row| row.extension_id)
                    .ok()
                    .map(|index| &extension.rows[index])
                else {
                    continue;
                };
                let Some((page, place)) = position(item.fixed_shop_slot) else {
                    continue;
                };
                // MAP-413: group 232's 700013000 is not listed, as stock.
                if shop == UNLISTED.0 && item.item_id + suffix == UNLISTED.1 {
                    continue;
                }
                let price = (shop == POINT_SHOP)
                    .then(|| i64::from(ext.price_multiplier) * i64::from(item.national_point_price));
                // Item_Org is in key order. Even a refused winner still replaces the earlier slot.
                entries.insert((shop, page, place), (item.item_id + suffix, price));
            }
            if let Some(category) = category(item)
                && extension.rows.first().is_some_and(|row| row.extension_id == 0)
            {
                let count = &mut category_counts[category as usize - 1];
                if *count < PAGES * PAGE_SIZE {
                    entries.insert(
                        (CATEGORY_SHOP + category, *count / PAGE_SIZE, *count % PAGE_SIZE),
                        (item.item_id, None),
                    );
                    *count += 1;
                }
            }
        }
        if row_order {
            let order: Vec<u32> = if source.row_order.is_empty() {
                source.rows.keys().copied().collect()
            } else {
                source.row_order.clone()
            };
            let mut filled = BTreeMap::<u32, u32>::new();
            let mut dropped = BTreeMap::<u32, u32>::new();
            for key in order {
                let Ok(index) = base.rows.binary_search_by_key(&key, |row| row.item_id) else {
                    continue;
                };
                let item = &base.rows[index];
                let Some(extension) = extensions
                    .get(&item.extension_table)
                    .filter(|_| item.has_reachable_key())
                else {
                    continue;
                };
                let prefix = u32::from(item.shop_group) * VARIANT_DIVISOR;
                for &shop in groups.range(prefix..prefix + VARIANT_DIVISOR) {
                    let suffix = shop % VARIANT_DIVISOR;
                    let Ok(ext) = extension
                        .rows
                        .binary_search_by_key(&suffix, |row| row.extension_id)
                        .map(|index| &extension.rows[index])
                    else {
                        continue;
                    };
                    let count = filled.entry(shop).or_default();
                    if *count >= PAGES * PAGE_SIZE {
                        *dropped.entry(shop).or_default() += 1;
                        continue;
                    }
                    let price = (shop == POINT_SHOP)
                        .then(|| i64::from(ext.price_multiplier) * i64::from(item.national_point_price));
                    entries.insert(
                        (shop, *count / PAGE_SIZE, *count % PAGE_SIZE),
                        (item.item_id + suffix, price),
                    );
                    *count += 1;
                }
            }
            for (shop, count) in dropped {
                report.find(
                    Severity::Warning,
                    Path::new("data/item_org_us.tbl"),
                    0,
                    None,
                    format!("MAP-413 shop {shop}: {count} row(s) past its 12 pages are not listed (Q-2090)"),
                );
            }
        }
    }

    let mut rows = Vec::new();
    for ((shop, page, place), (number, price)) in entries {
        let reason = if !resolves_item_number(items, number) {
            Some("item number does not resolve under the item profile")
        } else if price.is_some_and(|price| price < 0) {
            Some("national-point price is negative")
        } else {
            None
        };
        if let Some(reason) = reason {
            report.find(
                Severity::Warning,
                Path::new("data/item_org_us.tbl"),
                0,
                None,
                format!(
                    "MAP-413 key {} (shop {shop}, item {number}): {reason}",
                    number / VARIANT_DIVISOR * VARIANT_DIVISOR
                ),
            );
            continue;
        }
        let mut row = source_row([
            ("shop", shop.into()),
            ("item", number.into()),
            ("page", page.into()),
            ("place", place.into()),
        ]);
        if let Some(price) = price {
            row.insert("price".into(), price.into());
        }
        rows.push(row);
    }
    write_source("shops", Role::Server, shops, package, report)?;
    write_source("shop_items", Role::Server, rows, package, report)
}

/// MAP-421–422: upgrade, compound, seal and exchange recipes.
pub(super) fn write_recipes(
    data: &ServerData,
    report: &mut ServerReport,
    package: &mut Package,
    items: Option<&CompiledTable>,
    mut recipes: Vec<Table>,
    raw: &Sources,
) -> FormatResult<()> {
    if let Some(table) = data.export.tables.get("ITEM_UPGRADE") {
        let mut has_compound = false;
        // Q-2629: each missing material number, with how many rows name it.
        let mut missing: BTreeMap<u32, usize> = BTreeMap::new();
        for row in &table.rows {
            let id = integer(table, row, "nIndex");
            let origin = integer(table, row, "nOriginType");
            let mut condition = format!("variant = {}", integer(table, row, "nOriginItem"));
            if (0..300_000).contains(&id) {
                condition.push_str(&format!(" & ko_family = {}", id / 100_000));
            }
            let kind = match (id, origin) {
                (100_000..=199_999, 0..=12) => Some(
                    [
                        "kind = 11",
                        "kind = 21",
                        "kind = 22",
                        "kind = 31",
                        "kind = 32",
                        "kind = 41",
                        "kind = 42",
                        "kind = 51",
                        "kind = 52",
                        "kind in [70, 71]",
                        "kind = 110",
                        "number >= 190000000 & number <= 199999999",
                        "kind = 60",
                    ][origin as usize]
                        .to_owned(),
                ),
                (300_000..=399_999, 18..=21) => Some(format!("kind = {}", origin + 73)),
                (i32::MIN..=-1 | 400_000.., _) => {
                    report.row_warning(
                        table,
                        row,
                        "nIndex",
                        format!("MAP-421 key {id}: nIndex is outside the supported recipe bands"),
                    );
                    continue;
                }
                (100_000..=199_999 | 300_000..=399_999, value) if value != -1 => {
                    report.row_warning(
                        table,
                        row,
                        "nOriginType",
                        format!("MAP-421 key {id}: unsupported nOriginType"),
                    );
                    continue;
                }
                _ => None,
            };
            if let Some(kind) = kind {
                condition.push_str(" & ");
                condition.push_str(&kind);
            }
            let mut service = 1;
            let mut materials = Vec::new();
            let mut invalid_material = false;
            let mut unheld = Vec::new();
            for material in 1..=8 {
                let column = format!("nReqItem{material}");
                let number = integer(table, row, &column);
                if number == 0 {
                    continue;
                }
                let base = u32::try_from(number)
                    .ok()
                    .and_then(|number| items?.get(number / VARIANT_DIVISOR * VARIANT_DIVISOR));
                if base.as_ref().and_then(|item| item.get("ko_marker")) == Some(CompiledValue::Int(253)) {
                    service = 2;
                }
                let Ok(number) = u32::try_from(number) else {
                    report.row_warning(
                        table,
                        row,
                        &column,
                        format!("MAP-421 key {id}: material {number} is outside u32"),
                    );
                    invalid_material = true;
                    break;
                };
                // Q-2629: a material no item has makes no recipe, since nobody can hold it.
                if !resolves_item_number(items, number) {
                    unheld.push(number);
                }
                materials.push(Value::Table(source_row([
                    ("item", number.into()),
                    ("count", 1.into()),
                ])));
            }
            if invalid_material {
                continue;
            }
            if !unheld.is_empty() {
                unheld.sort_unstable();
                unheld.dedup();
                for number in unheld {
                    *missing.entry(number).or_default() += 1;
                }
                continue;
            }
            let cost = integer(table, row, "nReqNoah");
            let rate = integer(table, row, "nGenRate");
            if cost < 0 {
                report.row_warning(
                    table,
                    row,
                    "nReqNoah",
                    format!("MAP-421 key {id}: cost is negative"),
                );
                continue;
            }
            if !(0..=10_000).contains(&rate) {
                report.row_warning(
                    table,
                    row,
                    "nGenRate",
                    format!("MAP-421 key {id}: chance is outside 0–1,000,000 after scaling"),
                );
                continue;
            }
            let mut consume = vec![1.into()];
            if service == 2 {
                consume.push(2.into());
                has_compound = true;
            }
            let mut success = outcome(1, "change", consume.clone());
            success.insert("change_delta".into(), integer(table, row, "nGiveItem").into());
            recipes.push(recipe(
                service,
                id as u32,
                condition,
                materials,
                cost,
                rate * 100,
                success,
                outcome(2, "remove", consume),
            ));
        }
        for (number, rows) in missing {
            report.find(
                Severity::Warning,
                &table.file,
                0,
                None,
                format!("MAP-421 (Q-2629): material {number} is no item, so the rows naming it make no recipe: {rows}"),
            );
        }
        if !has_compound {
            report.find(
                Severity::Warning,
                &table.file,
                0,
                None,
                "KOP-128: no compound recipe has a marker-253 material and valid references",
            );
        }
    }
    for (id, condition, state, cost) in [(1, "state != 4", 4, 1_000_000), (2, "state = 4", 0, 0)] {
        let mut success = outcome(id, "keep", vec![]);
        success.insert("set_state".into(), state.into());
        recipes.push(recipe(
            3,
            id,
            condition.into(),
            vec![],
            cost,
            1_000_000,
            success,
            // ISV-082: outcome 0 is never used, so the unreachable failure branch (chance 1,000,000) names the
            // success outcome and changes nothing.
            outcome(id, "keep", vec![]),
        ));
    }
    if data.familiars_enabled
        && let Some(items) = items
    {
        recipes.extend(familiar_recipes(data, items, raw, report)?);
    }
    for (offset, name) in ["ko_upgrade", "ko_compound", "ko_seal", "ko_exchange", "familiar"]
        .into_iter()
        .enumerate()
    {
        let service = offset as i64 + 1;
        let count = recipes
            .iter()
            .filter(|row| row["service"].as_integer() == Some(service))
            .count();
        report.service_recipe_counts.insert(name, count);
    }
    recipes.sort_by_key(|row| (row["service"].as_integer(), row["id"].as_integer()));
    let services: toml::Table = toml::from_str(include_str!("item_services.toml"))?;
    let services: Vec<Table> = services["row"]
        .as_array()
        .into_iter()
        .flatten()
        .filter_map(|row| row.as_table().cloned())
        .collect();
    for (service, unmet, of) in unmet_recipes(&services, &recipes) {
        report.find(
            Severity::Warning,
            Path::new("tables/service_recipes.toml"),
            0,
            None,
            format!(
                "ISV-082: {unmet} of service {service}'s {of} recipes can't be met by what the service stages"
            ),
        );
    }
    write_source("service_recipes", Role::Server, recipes, package, report)
}

/// ISV-080, ISV-082 (Q-2608): the services some of whose recipes no staged list can meet, with how many of how many.
/// A recipe's materials are the inputs of the roles whose `material` holds (unset: every role but 0), summed by item
/// and equal to the recipe's; so a recipe is met only if its materials' count reaches those roles' `required` and its
/// materials' items fit their slots. The roles' `accept` conditions are the engine's to judge.
fn unmet_recipes(services: &[Table], recipes: &[Table]) -> Vec<(i64, usize, usize)> {
    let number = |table: &Table, key: &str, default: i64| {
        table.get(key).and_then(Value::as_integer).unwrap_or(default)
    };
    let mut found = Vec::new();
    for service in services {
        let id = number(service, "id", 0);
        let (mut required, mut slots) = (0, 0);
        for input in service
            .get("inputs")
            .and_then(Value::as_array)
            .into_iter()
            .flatten()
        {
            let Some(input) = input.as_table() else { continue };
            let role = number(input, "role", 0);
            let material = input
                .get("material")
                .and_then(Value::as_bool)
                .unwrap_or(role != 0);
            if material {
                required += number(input, "required", 0);
                slots += number(input, "slots", 0);
            }
        }
        let own: Vec<_> = recipes
            .iter()
            .filter(|recipe| recipe.get("service").and_then(Value::as_integer) == Some(id))
            .collect();
        let unmet = own
            .iter()
            .filter(|recipe| {
                let materials: Vec<&Table> = recipe
                    .get("materials")
                    .and_then(Value::as_array)
                    .into_iter()
                    .flatten()
                    .filter_map(Value::as_table)
                    .collect();
                let count: i64 = materials
                    .iter()
                    .map(|material| number(material, "count", 1))
                    .sum();
                count < required || materials.len() as i64 > slots
            })
            .count();
        if unmet > 0 {
            found.push((id, unmet, own.len()));
        }
    }
    found
}

// MAP-749. The engine uses a numeric service reference and a single outcome record.
fn familiar_recipe(
    id: u32,
    target: &str,
    helper: Option<u32>,
    action: &str,
    change_to: Option<u32>,
) -> Table {
    let mut result = outcome(
        id,
        if change_to.is_some() { "change" } else { "keep" },
        helper.map_or_else(Vec::new, |_| vec![1.into()]),
    );
    result.insert("familiar".into(), action.into());
    if let Some(number) = change_to {
        result.insert("change_to".into(), number.into());
    }
    let mut row = recipe(
        5,
        id,
        target.into(),
        Vec::new(),
        0,
        1_000_000,
        result,
        familiar_failure(),
    );
    let mut matches = vec![role_match(0, target)];
    if let Some(number) = helper {
        matches.push(role_match(1, format!("base = {number}")));
    }
    row.insert("match".into(), matches.into());
    if matches!(action, "hatch" | "rename") {
        row.insert("text".into(), "required".into());
    }
    row
}

/// Q-982: every familiar recipe's failure is the service's shared outcome 255, which changes nothing.
fn familiar_failure() -> Table {
    let mut failure = outcome(FAMILIAR_FAILED, "keep", Vec::new());
    failure.insert("familiar".into(), "none".into());
    failure
}

const FAMILIAR_FAILED: u32 = 255;

fn familiar_recipes(
    data: &ServerData,
    items: &CompiledTable,
    raw: &Sources,
    report: &mut ServerReport,
) -> FormatResult<Vec<Table>> {
    let mut rows = Vec::new();
    if [600001000, 600002000, 600003000].into_iter().any(|id| {
        items.get(id).is_some_and(|row| {
            row.get("familiar_kind")
                .is_some_and(|value| matches!(value, CompiledValue::UInt(_)))
        })
    }) {
        rows.push(familiar_recipe(1, "familiar = egg", None, "hatch", None));
    }
    if has_item(Some(items), 800090000) {
        rows.push(familiar_recipe(
            2,
            "familiar = familiar",
            Some(800090000),
            "rename",
            None,
        ));
    }
    let exported = &data.export.tables["ITEM"];
    let client = raw
        .table(raw_table::BASE)
        .map(ItemBaseTable::from_table)
        .transpose()?;
    let mut names = BTreeMap::new();
    let mut helpers = BTreeMap::new();
    for row in &exported.rows {
        let Ok(id) = u32::try_from(integer(exported, row, "Num")) else {
            continue;
        };
        let base = id / VARIANT_DIVISOR * VARIANT_DIVISOR;
        let name = super::companions::name(exported, row);
        match integer(exported, row, "Kind") {
            151 | 152 if crate::server::companions::familiar_id(id).is_some() => {
                names
                    .entry(name)
                    .and_modify(|old: &mut u32| *old = (*old).min(id))
                    .or_insert(id);
            }
            171 | 255 => {
                // A base row takes precedence over any variants of the same scroll.
                if id == base || !helpers.contains_key(&base) {
                    helpers.insert(base, name);
                }
            }
            _ => {}
        }
    }
    let mut client_levels = BTreeMap::new();
    for item in client.iter().flat_map(ItemBaseTable::kept_rows) {
        client_levels.insert(item.item_id, item.level_min.max(0));
        if matches!(item.item_kind, 171 | 255) && matches!(item.element_effect, 252 | 253) {
            helpers.insert(item.item_id, item.name.trim());
        }
    }
    let scrolls = transformation_scrolls(
        helpers,
        &names,
        &client_levels,
        |id| has_item(Some(items), id),
        report,
    );
    // item_services.outcomes has 16 slots, including the hatch, rename and shared failure outcomes.
    const MAX_TRANSFORMATIONS: usize = 13;
    if scrolls.len() > MAX_TRANSFORMATIONS {
        report.find(
            Severity::Warning,
            &exported.file,
            0,
            None,
            format!(
                "MAP-749: omitted {} transformations beyond the item_services.outcomes limit",
                scrolls.len() - MAX_TRANSFORMATIONS
            ),
        );
    }
    for (index, (helper, (target, level))) in scrolls.into_iter().take(MAX_TRANSFORMATIONS).enumerate() {
        rows.push(familiar_recipe(
            index as u32 + 3,
            &format!("familiar = familiar & familiar.level >= {level}"),
            Some(helper),
            "transform",
            Some(target),
        ));
    }
    Ok(rows)
}

fn transformation_scrolls(
    helpers: BTreeMap<u32, &str>,
    names: &BTreeMap<&str, u32>,
    client_levels: &BTreeMap<u32, i8>,
    has_item: impl Fn(u32) -> bool,
    report: &mut ServerReport,
) -> BTreeMap<u32, (u32, i8)> {
    let mut scrolls = BTreeMap::new();
    for (id, name) in helpers {
        if matches!(id, 700013000 | 700017000 | 700018000 | 900187000) {
            continue;
        }
        // MAP-749's three named scrolls, by the item numbers the 1534 client's item table gives those names; any
        // other scroll by the familiar its name names.
        let target = match id {
            508090000 => Some(508088000),
            508180000 => Some(508089000),
            700036000 => Some(610019000),
            _ => super::companions::transformation_name(name).and_then(|name| names.get(name).copied()),
        };
        let Some(&level) = client_levels.get(&id) else {
            if super::companions::transformation_name(name).is_some() {
                report.find(
                    Severity::Warning,
                    Path::new("data/item_org_us.tbl"),
                    0,
                    None,
                    format!("MAP-749: transformation helper {id} has no client item row"),
                );
            }
            continue;
        };
        if let Some(target) = target {
            if has_item(id) && has_item(target) {
                scrolls.insert(id, (target, level));
            } else {
                report.find(
                    Severity::Warning,
                    Path::new("data/item_org_us.tbl"),
                    0,
                    None,
                    format!("MAP-749: transformation helper {id} or its target is absent from items"),
                );
            }
        }
    }
    scrolls
}

#[allow(clippy::too_many_arguments)] // One argument per source column.
fn recipe(
    service: u32,
    id: u32,
    condition: String,
    materials: Vec<Value>,
    cost: i32,
    chance: i32,
    success: Table,
    failure: Table,
) -> Table {
    let mut matches = vec![role_match(0, condition)];
    if matches!(service, 1 | 2) {
        matches.push(role_match(1, "true"));
    }
    if service == 2 {
        matches.push(role_match(2, "true"));
    }
    source_row([
        ("service", service.into()),
        ("id", id.into()),
        ("match", Value::Array(matches)),
        ("materials", Value::Array(materials)),
        ("cost", cost.into()),
        ("chance", chance.into()),
        ("success", Value::Table(success)),
        ("failure", Value::Table(failure)),
    ])
}

fn role_match(role: u32, condition: impl Into<Value>) -> Value {
    Value::Table(source_row([
        ("role", role.into()),
        ("condition", condition.into()),
    ]))
}

fn outcome(id: u32, target: &str, consume: Vec<Value>) -> Table {
    source_row([
        ("outcome", id.into()),
        ("target", target.into()),
        ("consume", Value::Array(consume)),
    ])
}

/// Exchange drop IDs occupy a separate range from signed stock sIndex keys.
pub(super) fn write_exchange_drops(
    raw: &Sources,
    items: Option<&CompiledTable>,
    variants: Option<&CompiledTable>,
    report: &mut ServerReport,
    tables: &mut Vec<Table>,
    entries: &mut Vec<Table>,
) -> Vec<Table> {
    let Some(source) = raw.table("piece_exchange") else {
        return Vec::new();
    };
    let mut recipes = Vec::new();
    let file = Path::new("data/piece_exchange_us.tbl");
    let value = |key| match source.rows.get(&key)?.get(1) {
        Some(Cell::U32(value)) => Some(*value),
        _ => None,
    };
    let piece_count = value(0).unwrap_or(50).min(99);
    for piece in 1..=piece_count {
        let Some(number) = value(piece) else { continue };
        let end = value(100 + piece).unwrap_or(0).min(9999);
        let start = piece * 10_000;
        let mut results = Vec::new();
        for (&key, _) in source.rows.range(start + 1..start + 1 + end) {
            let Some(result) = value(key) else { continue };
            let Ok(item) = resolve_rows(items, variants, VARIANT_DIVISOR, true, result) else {
                report.find(
                    Severity::Warning,
                    file,
                    0,
                    Some("count_or_item"),
                    format!("MAP-422 key {key}: missing item {result}"),
                );
                continue;
            };
            if results.len() == 256 {
                report.find(
                    Severity::Warning,
                    file,
                    0,
                    Some("index"),
                    format!("MAP-422 key {key}: drop entry index exceeds 255"),
                );
                continue;
            }
            let price = match item.base.get("price") {
                Some(CompiledValue::UInt(price)) => price,
                _ => 0,
            };
            let factor = match item.variant.and_then(|(_, row)| row.get("price_factor")) {
                Some(CompiledValue::F32(value)) => value as u64,
                _ => 1,
            };
            results.push((price * factor, key, result));
        }
        if results.is_empty() {
            continue;
        }
        let table = 0x8000_0000 + piece;
        tables.push(source_row([
            ("id", table.into()),
            ("mode", "one_of".into()),
            ("rolls", 1.into()),
        ]));
        if has_item(items, number) {
            report
                .exchange_roulette
                .entry(number.to_string())
                .or_insert_with(|| results.iter().map(|&(_, _, item)| item).collect());
        }
        results.sort_unstable();
        let count = results.len();
        for (rank, (_, _, result)) in results.into_iter().enumerate() {
            entries.push(source_row([
                ("table", table.into()),
                ("index", (rank as u32).into()),
                ("kind", "item".into()),
                ("value", result.into()),
                ("count_min", 1.into()),
                ("count_max", 1.into()),
                ("chance", 1.into()),
                ("tier", (1 + (rank * 3 / count) as u32).into()),
            ]));
        }
        if !has_item(items, number) {
            report.find(
                Severity::Warning,
                file,
                0,
                Some("count_or_item"),
                format!("MAP-422 key {piece}: missing exchange piece {number}"),
            );
            continue;
        }
        let mut success = outcome(1, "keep", vec![0.into()]);
        success.insert("grant_table".into(), table.into());
        recipes.push(recipe(
            4,
            piece,
            format!("number = {number}"),
            vec![],
            0,
            1_000_000,
            success,
            // ISV-082: the exchange never fails (chance 1,000,000); its failure branch names a defined outcome and
            // changes nothing.
            outcome(1, "keep", vec![]),
        ));
    }
    recipes
}

#[cfg(test)]
mod companion_tests {
    use super::*;

    /// ISV-082 (Q-2608): every recipe of every service can be met by what the service stages. A compound recipe lists
    /// only the scroll, so its two further accessories (role 2) are no materials; an upgrade recipe without materials
    /// can't be met, as role 1 needs one.
    #[test]
    fn q_2608_every_recipe_can_be_met_by_its_service_s_inputs() {
        let services: toml::Table = toml::from_str(include_str!("item_services.toml")).unwrap();
        let services: Vec<Table> = services["row"]
            .as_array()
            .unwrap()
            .iter()
            .map(|row| row.as_table().unwrap().clone())
            .collect();
        let material = |item: u32, count: u32| {
            Value::Table(source_row([("item", item.into()), ("count", count.into())]))
        };
        let scroll = |service| {
            recipe(
                service,
                1,
                "true".into(),
                vec![material(379_159_000, 1)],
                0,
                1,
                outcome(1, "keep", vec![]),
                outcome(2, "keep", vec![]),
            )
        };
        let met = vec![
            scroll(1),
            scroll(2),
            recipe(
                3,
                1,
                "true".into(),
                vec![],
                0,
                1,
                outcome(1, "keep", vec![]),
                outcome(1, "keep", vec![]),
            ),
        ];
        assert_eq!(unmet_recipes(&services, &met), []);
        let compound = services
            .iter()
            .find(|row| row["key"].as_str() == Some("ko_compound"))
            .unwrap();
        let role_2 = compound["inputs"]
            .as_array()
            .unwrap()
            .iter()
            .find(|input| input["role"].as_integer() == Some(2))
            .unwrap();
        assert_eq!(role_2["material"].as_bool(), Some(false));
        // Unset, role 2's two accessories count as materials the recipe doesn't list.
        let mut unset = services.clone();
        for input in unset
            .iter_mut()
            .find(|row| row["key"].as_str() == Some("ko_compound"))
            .unwrap()["inputs"]
            .as_array_mut()
            .unwrap()
        {
            input.as_table_mut().unwrap().remove("material");
        }
        assert_eq!(unmet_recipes(&unset, &met), [(2, 1, 1)]);
        let bare = recipe(
            1,
            2,
            "true".into(),
            vec![],
            0,
            1,
            outcome(1, "keep", vec![]),
            outcome(2, "keep", vec![]),
        );
        assert_eq!(unmet_recipes(&services, &[scroll(1), bare]), [(1, 1, 2)]);
        // More kinds of material than the material roles have slots.
        let many = recipe(
            2,
            3,
            "true".into(),
            (0..3).map(|index| material(379_159_000 + index, 1)).collect(),
            0,
            1,
            outcome(1, "keep", vec![]),
            outcome(2, "keep", vec![]),
        );
        assert_eq!(unmet_recipes(&services, &[many]), [(2, 1, 1)]);
    }

    /// ITM-002A (Q-2198): a quest step's item number resolves by ITM-001 with the profile's divisor: a
    /// variant of a base row with a variant set (its variant row missing: the base, `items.missing_variant` =
    /// `base`), the base itself; not a variant of a base row without one, nor a number with no base row.
    #[test]
    fn itm_002a_q_2198_item_numbers_resolve_with_their_variants() {
        use cs_formats::table::{ColumnDef, IntType, ScalarType, Schema};
        let schema = Schema::new(vec![
            ColumnDef::scalar("id", ScalarType::int(IntType::U32)).key(),
            ColumnDef::scalar("variant_set", ScalarType::int(IntType::U16)).nullable(),
        ])
        .unwrap();
        let row = |id: i64, set: Option<i64>| {
            let mut row = Table::from_iter([("id".into(), id.into())]);
            if let Some(set) = set {
                row.insert("variant_set".into(), set.into());
            }
            row
        };
        let asset = crate::items::compile_items(
            "items",
            Role::Both,
            &schema,
            vec![row(120_510_000, Some(3)), row(379_076_000, None)],
        )
        .unwrap();
        let items = CompiledTable::from_bytes(&asset.asset().bytes).unwrap();
        let resolves = |number| resolves_item_number(Some(&items), number);
        assert!(resolves(120_510_000));
        assert!(resolves(120_510_167));
        assert!(resolves(379_076_000));
        assert!(!resolves(379_076_001));
        assert!(!resolves(203_011_337));
        assert!(!resolves_item_number(None, 120_510_000));
    }

    #[test]
    fn q_982_familiar_recipes_share_a_failure_that_changes_nothing() {
        for row in [
            familiar_recipe(1, "familiar = familiar", None, "hatch", None),
            familiar_recipe(3, "familiar = familiar", Some(7), "transform", Some(9)),
        ] {
            let failure = row["failure"].as_table().unwrap();
            assert_eq!(failure["outcome"].as_integer(), Some(255));
            assert_eq!(failure["target"].as_str(), Some("keep"));
            assert_eq!(failure["consume"].as_array().map(Vec::len), Some(0));
            assert_eq!(failure["familiar"].as_str(), Some("none"));
            assert!(!failure.contains_key("change_to"));
            assert_ne!(row["success"]["outcome"].as_integer(), Some(255));
        }
        let services: toml::Table = toml::from_str(include_str!("item_services.toml")).unwrap();
        let familiar = services["row"]
            .as_array()
            .unwrap()
            .iter()
            .find(|row| row["key"].as_str() == Some("familiar"))
            .unwrap();
        let failed = familiar["outcomes"]
            .as_array()
            .unwrap()
            .iter()
            .find(|outcome| outcome["id"].as_integer() == Some(255))
            .unwrap();
        assert_eq!(failed["key"].as_str(), Some("failed"));
        assert_eq!(failed["animation"].as_str(), Some("failure"));
        assert!(failed.get("text").is_none());

        let mut familiar = familiar.as_table().unwrap().clone();
        let extra = familiar_recipe(4, "familiar = familiar", Some(123), "transform", Some(456));
        extend_familiar_outcomes(&mut familiar, &[extra]);
        let outcomes = familiar["outcomes"].as_array().unwrap();
        assert_eq!(outcomes[3]["id"].as_integer(), Some(4));
        assert_eq!(outcomes[3]["animation"].as_str(), Some("success"));
        assert_eq!(outcomes[4]["id"].as_integer(), Some(255));
    }

    #[test]
    fn q_978_server_only_transformation_scroll_has_no_recipe() {
        use ko_formats::server_export::ServerExport;

        let data = ServerData::new(
            Path::new("").into(),
            ServerExport {
                manifest: Default::default(),
                tables: BTreeMap::new(),
                maps: Vec::new(),
                quests: Vec::new(),
                unknown_files: Vec::new(),
                accepted_not_read: BTreeMap::new(),
                backup: None,
                findings: Vec::new(),
            },
            super::super::NpcHostility::Literal,
        );
        let mut report = data.report();
        let scrolls = transformation_scrolls(
            BTreeMap::from([
                (1000, "Synthetic Transformation Scroll"),
                (2000, "Synthetic Transformation Scroll"),
            ]),
            &BTreeMap::from([("Synthetic", 3000)]),
            &BTreeMap::from([(2000, 12)]),
            |_| true,
            &mut report,
        );
        assert_eq!(scrolls, BTreeMap::from([(2000, (3000, 12))]));
        assert_eq!(report.findings.len(), 1);
        // MAP-749's named scrolls go by item number, whatever their name.
        let named = transformation_scrolls(
            BTreeMap::from([
                (508090000, "Synthetic"),
                (508180000, "Synthetic"),
                (700036000, "Synthetic"),
            ]),
            &BTreeMap::new(),
            &BTreeMap::from([(508090000, 1), (508180000, 2), (700036000, 3)]),
            |_| true,
            &mut report,
        );
        assert_eq!(
            named,
            BTreeMap::from([
                (508090000, (508088000, 1)),
                (508180000, (508089000, 2)),
                (700036000, (610019000, 3)),
            ])
        );
        assert!(report.findings[0].reason.contains("1000 has no client item row"));
    }

    #[test]
    fn map_749_recipes_distinguish_hatch_rename_and_transform() {
        let hatch = familiar_recipe(1, "familiar = egg", None, "hatch", None);
        assert_eq!(hatch["text"].as_str(), Some("required"));
        assert_eq!(hatch["match"].as_array().unwrap().len(), 1);
        assert_eq!(hatch["success"]["target"].as_str(), Some("keep"));
        let rename = familiar_recipe(2, "familiar = familiar", Some(1000), "rename", None);
        assert_eq!(rename["success"]["familiar"].as_str(), Some("rename"));
        assert_eq!(rename["match"][1]["condition"].as_str(), Some("base = 1000"));
        let change = familiar_recipe(
            4,
            "familiar = familiar & familiar.level >= 10",
            Some(2000),
            "transform",
            Some(3000),
        );
        for (row, id) in [(&hatch, 1), (&rename, 2), (&change, 4)] {
            assert_eq!(row["id"].as_integer(), Some(id));
            assert_eq!(row["success"]["outcome"].as_integer(), Some(id));
        }
        assert_eq!(change["success"]["change_to"].as_integer(), Some(3000));
        assert_eq!(change["success"]["consume"][0].as_integer(), Some(1));
        assert_eq!(change["chance"].as_integer(), Some(1_000_000));
    }
    // MAP-618 (KOP-203): without an eligible converted zone the inn's `clan_create` choice is left out of every NPC
    // menu; with one it stays. The other menus are kept either way (menu 4 is the anvil's, MAP-412).
    #[test]
    fn map_618_npc_menus_and_clan_creation() {
        let engine = cs_profile::engine::engine_tables().unwrap();
        let creates = |available: bool| {
            let data = ServerData::new(
                Path::new("").into(),
                ko_formats::server_export::ServerExport {
                    manifest: Default::default(),
                    tables: BTreeMap::new(),
                    maps: Vec::new(),
                    quests: Vec::new(),
                    unknown_files: Vec::new(),
                    accepted_not_read: BTreeMap::new(),
                    backup: None,
                    findings: Vec::new(),
                },
                super::super::NpcHostility::Literal,
            );
            let mut report = data.report();
            let mut package = Package::default();
            write_companion_tables(&engine, available, &mut package, &mut report).unwrap();
            let menus = crate::profile::skill_tables::package_rows(&package, "npc_menus").unwrap();
            let anvil = menus
                .iter()
                .find(|row| row["id"].as_integer() == Some(4))
                .unwrap();
            assert_eq!(anvil["window"].as_str(), Some("npc_menu_anvil"));
            menus
                .iter()
                .flat_map(|row| row.get("choices").and_then(Value::as_array).into_iter().flatten())
                .filter(|choice| choice["action"].as_str() == Some("clan_create"))
                .count()
        };
        assert_eq!(creates(true), 1);
        assert_eq!(creates(false), 0);
    }

    // MAP-412 (Q-1638): the inn's menu (row 3) pairs each button with its label control, read back from the written
    // `npc_menus` rows, so the item-mall button's text hides with its button while `mall.enabled` is off.
    #[test]
    fn map_412_inn_buttons_name_their_label_controls_q_1638() {
        let engine = cs_profile::engine::engine_tables().unwrap();
        let data = ServerData::new(
            Path::new("").into(),
            ko_formats::server_export::ServerExport {
                manifest: Default::default(),
                tables: BTreeMap::new(),
                maps: Vec::new(),
                quests: Vec::new(),
                unknown_files: Vec::new(),
                accepted_not_read: BTreeMap::new(),
                backup: None,
                findings: Vec::new(),
            },
            super::super::NpcHostility::Literal,
        );
        let mut report = data.report();
        let mut package = Package::default();
        write_companion_tables(&engine, true, &mut package, &mut report).unwrap();
        let menus = crate::profile::skill_tables::package_rows(&package, "npc_menus").unwrap();
        let inn = menus
            .iter()
            .find(|row| row["id"].as_integer() == Some(3))
            .unwrap();
        assert_eq!(inn["window"].as_str(), Some("npc_menu_inn"));
        let labels: Vec<(&str, &str)> = inn["choices"]
            .as_array()
            .unwrap()
            .iter()
            .map(|choice| {
                (
                    choice["control"].as_str().unwrap(),
                    choice
                        .get("label_control")
                        .and_then(Value::as_str)
                        .unwrap_or_default(),
                )
            })
            .collect();
        assert_eq!(
            labels,
            [
                ("btn_warehouse", "Text_Trade"),
                ("btn_seal", "Text_seal"),
                ("btn_makeclan", "Text_MakeClan"),
                ("btn_sale", "Text_sale"),
            ]
        );
    }

    // MAP-422 (ISV-080, ISV-083; Q-1615): `ko_upgrade`'s outcomes 1 and 2 carry `npc_effect` 10101 and 10100 when the
    // package converts those effects, read back from the written table compiled with the pinned `item_services`
    // schema; without them the field is left out and reported.
    #[test]
    fn map_422_upgrade_outcomes_npc_effect_q_1615() {
        let engine = cs_profile::engine::engine_tables().unwrap();
        let effects_of = |converted: &[i64]| {
            let data = ServerData::new(
                Path::new("").into(),
                ko_formats::server_export::ServerExport {
                    manifest: Default::default(),
                    tables: BTreeMap::new(),
                    maps: Vec::new(),
                    quests: Vec::new(),
                    unknown_files: Vec::new(),
                    accepted_not_read: BTreeMap::new(),
                    backup: None,
                    findings: Vec::new(),
                },
                super::super::NpcHostility::Literal,
            );
            let mut report = data.report();
            let mut package = Package::default();
            let rows: Vec<Value> = converted
                .iter()
                .map(|&id| Value::Table(Table::from_iter([("id".into(), id.into())])))
                .collect();
            package
                .add(vec![
                    crate::asset::ValidatedAsset::toml(
                        "tables/effects.toml",
                        cs_pack_core::AssetKind::Table,
                        Role::Both,
                        &Table::from_iter([("row".into(), Value::Array(rows))]),
                    )
                    .unwrap(),
                ])
                .unwrap();
            write_companion_tables(&engine, true, &mut package, &mut report).unwrap();
            let path = "tables/item_services.toml";
            let compiled = cs_formats::table::compile_with_schema(
                engine.get("item_services").unwrap(),
                path,
                &package.asset(&path.parse().unwrap()).unwrap().bytes,
                &cs_formats::table::NoResolver,
                &cs_formats::table::SourceOptions::default(),
            )
            .unwrap();
            // The compiled table read back by the format reader (its `accept` conditions name converted item
            // columns this fixture has not).
            let table = CompiledTable::from_bytes(&compiled.bytes).unwrap();
            let effects = |service: u32| -> Vec<(u64, Option<u64>)> {
                let Some(CompiledValue::List(outcomes)) = table.get(service).unwrap().get("outcomes") else {
                    panic!("service {service} outcomes")
                };
                outcomes
                    .iter()
                    .map(|outcome| {
                        let fields: BTreeMap<_, _> = outcome.record_fields().unwrap().collect();
                        let CompiledValue::UInt(id) = fields["id"] else {
                            panic!("outcome id {:?}", fields["id"])
                        };
                        let effect = match fields["npc_effect"] {
                            CompiledValue::Null => None,
                            CompiledValue::UInt(effect) => Some(*effect),
                            other => panic!("npc_effect {other:?}"),
                        };
                        (*id, effect)
                    })
                    .collect()
            };
            let warnings: Vec<_> = report
                .findings
                .iter()
                .filter(|finding| finding.reason.starts_with("MAP-422: ko_upgrade"))
                .map(|finding| finding.reason.clone())
                .collect();
            (effects(1), effects(2), warnings)
        };
        let (upgrade, compound, warnings) = effects_of(&[10100, 10101]);
        assert_eq!(upgrade, [(1, Some(10101)), (2, Some(10100))]);
        assert_eq!(compound, [(1, None), (2, None)]);
        assert!(warnings.is_empty(), "{warnings:?}");
        let (upgrade, _, warnings) = effects_of(&[10101]);
        assert_eq!(upgrade, [(1, Some(10101)), (2, None)]);
        assert_eq!(
            warnings,
            ["MAP-422: ko_upgrade outcome 2 npc_effect 10100 is not a converted effect; omitted"]
        );
    }

    // MAP-766 (51u §15.5): with familiars enabled, the familiar service keeps three helper cells holding one helper
    // (`limit_max` 1), and accepts only helper markers.
    #[test]
    fn map_766_one_familiar_helper() {
        let engine = cs_profile::engine::engine_tables().unwrap();
        let data = ServerData::new(
            Path::new("").into(),
            ko_formats::server_export::ServerExport {
                manifest: Default::default(),
                tables: BTreeMap::new(),
                maps: Vec::new(),
                quests: Vec::new(),
                unknown_files: Vec::new(),
                accepted_not_read: BTreeMap::new(),
                backup: None,
                findings: Vec::new(),
            },
            super::super::NpcHostility::Literal,
        );
        let mut report = data.report();
        report.familiars_enabled = true;
        let mut package = Package::default();
        write_companion_tables(&engine, true, &mut package, &mut report).unwrap();
        let services = crate::profile::skill_tables::package_rows(&package, "item_services").unwrap();
        let familiar = services
            .iter()
            .find(|row| row["key"].as_str() == Some("familiar"))
            .unwrap();
        let helper = familiar["inputs"]
            .as_array()
            .unwrap()
            .iter()
            .find(|input| input["key"].as_str() == Some("helper"))
            .unwrap();
        assert_eq!(helper["slots"].as_integer(), Some(3));
        assert_eq!(helper["limit_max"].as_integer(), Some(1));
        assert_eq!(helper["accept"].as_str(), Some("ko_marker in [252, 253]"));
    }

    // MAP-792: the inn's `btn_sale` is an ordinary `mall` choice; MAP-847: no choice opens `preview` or `char_seal`. MAP-793: the rental menus, each choice labelled in the
    // `text_NN` beside its `btn_NN`, with the unused buttons hidden; the category pages open shops 900001 to 900008.
    #[test]
    fn map_792_793_847_inn_mall_and_rental_menus() {
        let engine = cs_profile::engine::engine_tables().unwrap();
        let data = ServerData::new(
            Path::new("").into(),
            ko_formats::server_export::ServerExport {
                manifest: Default::default(),
                tables: BTreeMap::new(),
                maps: Vec::new(),
                quests: Vec::new(),
                unknown_files: Vec::new(),
                accepted_not_read: BTreeMap::new(),
                backup: None,
                findings: Vec::new(),
            },
            super::super::NpcHostility::Literal,
        );
        let mut report = data.report();
        let mut package = Package::default();
        write_companion_tables(&engine, true, &mut package, &mut report).unwrap();
        let menus = crate::profile::skill_tables::package_rows(&package, "npc_menus").unwrap();
        let menu = |id: i64| {
            menus
                .iter()
                .find(|row| row["id"].as_integer() == Some(id))
                .unwrap()
        };
        let sale = menu(3)["choices"]
            .as_array()
            .unwrap()
            .iter()
            .find(|choice| choice["control"].as_str() == Some("btn_sale"))
            .unwrap();
        assert_eq!(sale["action"].as_str(), Some("mall"));
        // MAP-847: no menu opens the preview or the character seal.
        for choice in menus
            .iter()
            .flat_map(|row| row.get("choices").and_then(Value::as_array).into_iter().flatten())
        {
            let target = (
                choice["action"].as_str(),
                choice.get("arg").and_then(Value::as_str),
            );
            assert!(
                !matches!(
                    target,
                    (
                        Some("open" | "window" | "window_open"),
                        Some("preview" | "char_seal")
                    )
                ),
                "{choice:?}"
            );
        }
        assert_ne!(sale.get("shown").and_then(Value::as_bool), Some(false));
        // (label, action, arg) per button; None: hidden.
        type Choice = Option<(i64, &'static str, Option<i64>)>;
        let mut expected: Vec<(i64, [Choice; 5])> = vec![
            (
                7,
                [
                    None,
                    Some((10602, "menu", Some(8))),
                    Some((10603, "close", None)),
                    None,
                    None,
                ],
            ),
            (
                8,
                [
                    Some((10607, "menu", Some(9))),
                    Some((10608, "menu", Some(10))),
                    Some((10609, "menu", Some(11))),
                    Some((10610, "menu", Some(12))),
                    Some((10613, "menu", Some(7))),
                ],
            ),
        ];
        for c in 1..=4 {
            expected.push((
                8 + c,
                [
                    Some((10611, "shop", Some(900_000 + 2 * c - 1))),
                    Some((10612, "shop", Some(900_000 + 2 * c))),
                    Some((10613, "menu", Some(8))),
                    None,
                    None,
                ],
            ));
        }
        for (id, choices) in expected {
            let row = menu(id);
            assert_eq!(row["window"].as_str(), Some("npc_menu_rental"), "{id}");
            assert!(row.get("title").is_none(), "{id}");
            let written = row["choices"].as_array().unwrap();
            assert_eq!(written.len(), 5, "{id}");
            for (n, (choice, expected)) in written.iter().zip(choices).enumerate() {
                assert_eq!(choice["control"].as_str(), Some(format!("btn_{n:02}").as_str()));
                assert_eq!(
                    choice["label_control"].as_str(),
                    Some(format!("text_{n:02}").as_str())
                );
                match expected {
                    None => assert_eq!(choice["shown"].as_bool(), Some(false), "{id} {n}"),
                    Some((label, action, arg)) => {
                        assert_ne!(
                            choice.get("shown").and_then(Value::as_bool),
                            Some(false),
                            "{id} {n}"
                        );
                        assert_eq!(
                            choice["label"].as_str(),
                            Some(format!("ko.text.{label}").as_str()),
                            "{id} {n}"
                        );
                        assert_eq!(choice["action"].as_str(), Some(action), "{id} {n}");
                        assert_eq!(choice.get("arg").and_then(Value::as_integer), arg, "{id} {n}");
                    }
                }
            }
        }
    }
}

/// MAP-330 (server half) and MAP-334: item numbers the server export names, resolved with the converted tables, and
/// the client's combined values compared with the export's. Ids and counts only.
#[derive(Debug, Default, serde::Serialize)]
pub(crate) struct ItemResolution {
    /// Numbers read per source (`ITEM.Num`, `K_MONSTER.iWeapon1` and so on).
    read: BTreeMap<&'static str, usize>,
    /// Numbers that resolve to unknown (ITM-002), per source.
    unknown: BTreeMap<&'static str, BTreeSet<u32>>,
    /// Per source, how many distinct unknown numbers have each reason: no base row, or a variant number on a base without a variant set.
    unknown_reasons: BTreeMap<&'static str, BTreeMap<&'static str, usize>>,
    /// MAP-334: per field, the export rows compared and the item numbers whose values differ (information only:
    /// combat uses the server's values, KOP-062).
    client_server: BTreeMap<&'static str, FieldComparison>,
}

#[derive(Debug, Default, serde::Serialize)]
struct FieldComparison {
    compared: usize,
    differing: BTreeSet<u32>,
}

fn number_of(value: Option<CompiledValue<'_>>) -> f64 {
    match value {
        Some(CompiledValue::Int(n)) => n as f64,
        Some(CompiledValue::UInt(n)) => n as f64,
        Some(CompiledValue::F32(n)) => f64::from(n),
        Some(CompiledValue::F64(n)) => n,
        _ => 0.0,
    }
}

pub(super) fn report_item_resolution(
    data: &ServerData,
    package: &Package,
    items: Option<&CompiledTable>,
    report: &mut ServerReport,
) -> FormatResult<()> {
    let variants = item_table(package, "item_variants")?;
    let variants = variants.as_ref();
    let resolution = &mut report.item_resolution;
    let mut sources: Vec<(&'static str, &str, &str)> = vec![("ITEM.Num", "ITEM", "Num")];
    for table in ["K_MONSTER", "K_NPC"] {
        for column in ["iWeapon1", "iWeapon2"] {
            let label: &'static str = match (table, column) {
                ("K_MONSTER", "iWeapon1") => "K_MONSTER.iWeapon1",
                ("K_MONSTER", _) => "K_MONSTER.iWeapon2",
                (_, "iWeapon1") => "K_NPC.iWeapon1",
                _ => "K_NPC.iWeapon2",
            };
            sources.push((label, table, column));
        }
    }
    for (label, table, column) in sources {
        let Some(exported) = data.export.tables.get(table) else {
            continue;
        };
        for row in &exported.rows {
            let Ok(number) = u32::try_from(integer(exported, row, column)) else {
                continue;
            };
            if number == 0 {
                continue;
            }
            *resolution.read.entry(label).or_default() += 1;
            let Ok(rows) = resolve_rows(items, variants, VARIANT_DIVISOR, true, number) else {
                if !resolution.unknown.entry(label).or_default().insert(number) {
                    continue;
                }
                let base = number / VARIANT_DIVISOR * VARIANT_DIVISOR;
                let reason = if items.and_then(|table| table.get(base)).is_none() {
                    "no_base_row"
                } else {
                    "base_has_no_variants"
                };
                *resolution
                    .unknown_reasons
                    .entry(label)
                    .or_default()
                    .entry(reason)
                    .or_default() += 1;
                continue;
            };
            if label != "ITEM.Num" {
                continue;
            }
            // MAP-334. Client values combine as ITM-020 says; the export's are in stock units (51p).
            let base = |column| number_of(rows.base.get(column));
            let variant = |column| rows.variant.map_or(0.0, |(_, row)| number_of(row.get(column)));
            let percent = rows
                .variant
                .and_then(|(_, row)| row.get("interval_percent"))
                .map_or(100.0, |value| number_of(Some(value)));
            let export = |column| f64::from(integer(exported, row, column));
            for (field, client, server, tolerance) in [
                (
                    "damage",
                    base("attack") + variant("attack"),
                    export("Damage"),
                    0.0,
                ),
                (
                    "interval",
                    base("attack_interval") * percent / 100.0,
                    export("Delay") / 100.0,
                    1e-3,
                ),
                ("reach", base("reach"), export("Range") / 10.0, 1e-3),
                ("defence", base("defence") + variant("defence"), export("Ac"), 0.0),
                (
                    "durability",
                    base("durability_max") + variant("durability_max"),
                    export("Duration"),
                    0.0,
                ),
            ] {
                let comparison = resolution.client_server.entry(field).or_default();
                comparison.compared += 1;
                if (client - server).abs() > tolerance {
                    comparison.differing.insert(number);
                }
            }
        }
    }
    Ok(())
}
