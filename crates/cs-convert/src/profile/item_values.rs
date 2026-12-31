//! KOP-120 and KOP-129 values gated by the pinned profile schema.

use std::collections::BTreeMap;

use cs_pack_core::{AssetKind, Role};
use toml::{Table, Value};

use crate::{asset::ValidatedAsset, plugin::FormatResult, writer::Package};

pub const ITEM_RULE_DEFAULTS: &[&str] = &[
    "use_item",
    "party_loot_receiver",
    "shop_entries",
    "service_text_check",
];

fn values() -> FormatResult<Table> {
    Ok(toml::from_str(super::rules::ITEM_VALUES_SOURCE)?)
}

pub(crate) fn waiting() -> FormatResult<BTreeMap<String, Value>> {
    let schema = cs_profile::engine::profile_schema()?;
    let mut waiting: BTreeMap<String, Value> = values()?
        .into_iter()
        .filter(|(key, _)| schema.entry(key).is_none())
        .collect();
    if !crate::profile::signed_repair_declared()? {
        waiting.insert(
            "repair_price.signed".into(),
            "KOP-123 (Q-2025): a durability above the maximum quotes a negative price".into(),
        );
    }
    if !seal_confirm_declared()? {
        waiting.insert(
            "iwn.services.ko_seal.confirm_at".into(),
            format!("{}, confirm_layout_nation {}", SEAL_CONFIRM.0, SEAL_CONFIRM.1).into(),
        );
    }
    if !text_needed_declared()? {
        waiting.insert("iwn.services.ko_seal.text_needed".into(), SEAL_TEXT_NEEDED.into());
    }
    if !tooltip_extras_declared()? {
        waiting.insert(
            "tooltip.lines.extras".into(),
            format!("before body {EXTRAS_BEFORE}").into(),
        );
    }
    if !worn_counts_declared()? {
        waiting.insert(
            "iwn.area_kinds.count_offset".into(),
            "\"none\" on the inventory's worn rows (areas 0 and 2)".into(),
        );
    }
    Ok(waiting)
}

/// IWN-002 (Q-2059): the inventory's worn areas, whose cells draw no count; stock draws counts on bag cells only.
const WORN_AREAS: [i64; 2] = [0, 2];

/// `area_kinds` with `count_offset = "none"` on the inventory's worn rows (MAP-403, Q-2059).
fn without_worn_counts(rows: &Value) -> FormatResult<Value> {
    let mut rows = rows.clone();
    let mut worn = 0;
    for row in rows.as_array_mut().ok_or("iwn.area_kinds is not a list")? {
        if row.get("window").and_then(Value::as_str) == Some("inventory")
            && row
                .get("area")
                .and_then(Value::as_integer)
                .is_some_and(|area| WORN_AREAS.contains(&area))
            && let Some(row) = row.as_table_mut()
        {
            row.insert("count_offset".into(), "none".into());
            worn += 1;
        }
    }
    if worn == 0 {
        return Err("iwn.area_kinds has no worn inventory row".into());
    }
    Ok(rows)
}

/// Q-2059: whether the pinned engine's `area_kinds` take `count_offset = "none"`.
fn worn_counts_declared() -> FormatResult<bool> {
    let schema = cs_profile::engine::profile_schema()?;
    let Some(entry) = schema.entry("iwn.area_kinds") else {
        return Ok(false);
    };
    let rows = values()?.remove("iwn.area_kinds").ok_or("no iwn.area_kinds")?;
    Ok(entry.ty.from_toml(&without_worn_counts(&rows)?).is_ok())
}

/// IWN-088 (Q-2021): the stock seal window confirms in a box of its own, over the window, drawn from nation 2's
/// message-box layout (MAP `ko_seal` row).
const SEAL_CONFIRM: (&str, i64) = ("window", 2);

/// IWN-088 (Q-2167): the stock upgrade window's confirm box is centred on the window (MAP `ko_upgrade` row).
const UPGRADE_CONFIRM: &str = "window";

/// `services` with the seal service's own confirm box (Q-2021) and the upgrade's box on its window (Q-2167).
fn with_seal_confirm(services: &Value) -> FormatResult<Value> {
    let mut services = services.clone();
    let seal = services
        .get_mut("ko_seal")
        .and_then(Value::as_table_mut)
        .ok_or("iwn.services has no ko_seal")?;
    seal.insert("confirm_at".into(), SEAL_CONFIRM.0.into());
    seal.insert("confirm_layout_nation".into(), SEAL_CONFIRM.1.into());
    let upgrade = services
        .get_mut("ko_upgrade")
        .and_then(Value::as_table_mut)
        .ok_or("iwn.services has no ko_upgrade")?;
    upgrade.insert("confirm_at".into(), UPGRADE_CONFIRM.into());
    Ok(services)
}

/// Q-2021: whether the pinned engine's services take `confirm_at` and `confirm_layout_nation`.
fn seal_confirm_declared() -> FormatResult<bool> {
    let schema = cs_profile::engine::profile_schema()?;
    let Some(entry) = schema.entry("iwn.services") else {
        return Ok(false);
    };
    let services = values()?.remove("iwn.services").ok_or("no iwn.services")?;
    Ok(entry.ty.from_toml(&with_seal_confirm(&services)?).is_ok())
}

/// IWN-088 (Q-2506, MAP-422): the stock seal window's line for an empty secret, printed in `iwn.fail_colour`.
const SEAL_TEXT_NEEDED: &str = "ko.text.15112";

/// `services` with the seal service's line for an empty secret (Q-2506).
fn with_text_needed(services: &Value) -> FormatResult<Value> {
    let mut services = services.clone();
    services
        .get_mut("ko_seal")
        .and_then(Value::as_table_mut)
        .ok_or("iwn.services has no ko_seal")?
        .insert("text_needed".into(), SEAL_TEXT_NEEDED.into());
    Ok(services)
}

/// Q-2506: whether the pinned engine's services take `text_needed`.
fn text_needed_declared() -> FormatResult<bool> {
    let schema = cs_profile::engine::profile_schema()?;
    let Some(entry) = schema.entry("iwn.services") else {
        return Ok(false);
    };
    let services = values()?.remove("iwn.services").ok_or("no iwn.services")?;
    Ok(entry.ty.from_toml(&with_text_needed(&services)?).is_ok())
}

/// IWN-051 (Q-2019): the `extras` row marks where the seal and familiar rows go. The ko1534 tooltip puts it after
/// body line 4 and before body line 6, where the stock client writes them (51m lines 5′ and 5).
const EXTRAS_BEFORE: &str = "line6";

/// Q-2019: whether the pinned engine's tooltip rows take `{ extras = true }`.
pub(crate) fn tooltip_extras_declared() -> FormatResult<bool> {
    let schema = cs_profile::engine::profile_schema()?;
    let Some(entry) = schema.entry("tooltip.lines") else {
        return Ok(false);
    };
    let probe: Value = toml::from_str::<Table>("rows = [{ extras = true }]")?["rows"].clone();
    Ok(entry.ty.from_toml(&probe).is_ok())
}

fn add_tooltip_extras(lines: &mut Vec<Value>) -> FormatResult<()> {
    let at = lines
        .iter()
        .position(|line| line.get("part").and_then(Value::as_str) == Some(EXTRAS_BEFORE))
        .ok_or("tooltip.lines has no body line 6")?;
    lines.insert(
        at,
        Value::Table(Table::from_iter([("extras".to_owned(), Value::Boolean(true))])),
    );
    Ok(())
}

pub(super) fn write(
    package: &mut Package,
    has_items: bool,
    server: Option<&crate::server::ServerReport>,
    version: crate::version::ClientVersion,
) -> FormatResult<Vec<String>> {
    if !has_items {
        return Ok(Vec::new());
    }
    let schema = cs_profile::engine::profile_schema()?;
    let mut groups: BTreeMap<String, Vec<(String, Value)>> = BTreeMap::new();
    let mut values = values()?;
    // CONV-062: the 1.298 hot-key bar's own controls (`docs/versions/ko1298.md`).
    if let Some(layouts) = crate::version::hotkey_layouts(version) {
        values.insert("hotkeys.window.layouts".into(), layouts);
    }
    if let Some(server) = server
        && !server.exchange_roulette.is_empty()
        && let Some(Value::Table(services)) = values.get_mut("iwn.services")
        && let Some(Value::Table(exchange)) = services.get_mut("ko_exchange")
    {
        exchange.insert("roulette".into(), Value::try_from(&server.exchange_roulette)?);
    }
    if server.is_some()
        && let Some(lines) = values.get_mut("tooltip.lines").and_then(Value::as_array_mut)
    {
        write_merchant_tooltip(lines)?;
    }
    if seal_confirm_declared()?
        && let Some(services) = values.get_mut("iwn.services")
    {
        *services = with_seal_confirm(services)?;
    }
    if text_needed_declared()?
        && let Some(services) = values.get_mut("iwn.services")
    {
        *services = with_text_needed(services)?;
    }
    if tooltip_extras_declared()?
        && let Some(lines) = values.get_mut("tooltip.lines").and_then(Value::as_array_mut)
    {
        add_tooltip_extras(lines)?;
    }
    if worn_counts_declared()?
        && let Some(rows) = values.get_mut("iwn.area_kinds")
    {
        *rows = without_worn_counts(rows)?;
    }
    if let Some(titles) = shop_titles(package)? {
        values.insert("iwn.shop.titles".into(), titles);
    }
    for (key, value) in values {
        if let Some(entry) = schema.entry(&key) {
            groups
                .entry(entry.group().to_owned())
                .or_default()
                .push((key, value));
        }
    }
    for (group, values) in &groups {
        let file = cs_profile::value_file(group);
        let id = file.parse()?;
        let existing = package.asset(&id);
        let mut doc: Table = existing
            .map(|asset| toml::from_slice(&asset.bytes))
            .transpose()?
            .unwrap_or_default();
        for (key, value) in values {
            if key == "ground.model"
                && package
                    .asset(
                        &value
                            .as_str()
                            .ok_or("ground.model expects an asset ID")?
                            .parse()?,
                    )
                    .is_none()
            {
                continue;
            }
            let relative = key
                .strip_prefix(group)
                .and_then(|suffix| suffix.strip_prefix('.'))
                .unwrap_or(key);
            let mut path = relative.split('.').peekable();
            let mut target = &mut doc;
            while let Some(part) = path.next() {
                if path.peek().is_none() {
                    target.insert(part.to_owned(), value.clone());
                    break;
                }
                target = target
                    .entry(part.to_owned())
                    .or_insert_with(|| Value::Table(Table::new()))
                    .as_table_mut()
                    .ok_or("item value collides with a scalar key")?;
            }
        }
        let asset = ValidatedAsset::toml(
            &file,
            AssetKind::Profile,
            existing.map_or_else(
                || match group.as_str() {
                    "iwn" | "tooltip" | "hotkeys" => Role::Client,
                    _ => Role::Both,
                },
                |asset| asset.role,
            ),
            &doc,
        )?;
        if existing.is_some() {
            package.replace(asset)?;
        } else {
            package.add(vec![asset])?;
        }
    }
    Ok(groups.into_keys().collect())
}

/// MAP-411 (IWN-062, Q-2284): the shop's title pictures, the blacksmith's, the inn's and the store's.
const SHOP_TITLES: [&str; 3] = ["img_blacksmith", "img_inn", "img_store"];

/// MAP-411 (IWN-062, Q-2284): when a layout the shop window shows has the three title pictures, `iwn.shop.titles`: the
/// stock client shows the blacksmith's for shop IDs 122000–122999 and 222000–222999, never the inn's, and the store's
/// for every other shop. `None` when no shop layout has them (the key is left out).
fn shop_titles(package: &Package) -> FormatResult<Option<Value>> {
    use cs_formats::layout::{self, registry};
    let Some(asset) = package.asset(&registry::ASSET_ID.parse()?) else {
        return Ok(None);
    };
    let windows = registry::read(&asset.bytes)?;
    let Some(shop) = windows.get("shop").and_then(|window| window.layout.as_ref()) else {
        return Ok(None);
    };
    fn holds(node: &layout::LayoutNode, id: &str) -> bool {
        node.id == id || node.children.iter().any(|child| holds(child, id))
    }
    for id in [1, 2].into_iter().filter_map(|nation| shop.for_nation(nation)) {
        let Some(asset) = package.asset(&id.parse()?) else {
            continue;
        };
        let root = layout::read(&asset.bytes)?.root;
        if SHOP_TITLES.iter().all(|control| holds(&root, control)) {
            return Ok(Some(
                toml::from_str::<Table>(
                    "titles = [\n\
                 { control = \"img_blacksmith\", shops = [[122000, 122999], [222000, 222999]] },\n\
                 { control = \"img_inn\", shops = [] },\n\
                 { control = \"img_store\" },\n]",
                )?
                .remove("titles")
                .ok_or("shop titles")?,
            ));
        }
    }
    Ok(None)
}

// MAP-795: the shared name row is also used for mall entries.
fn write_merchant_tooltip(lines: &mut Vec<Value>) -> FormatResult<()> {
    for line in lines.iter_mut().skip(1) {
        let row = line.as_table_mut().ok_or("expected tooltip line record")?;
        let condition = row.get("when").and_then(Value::as_str).unwrap_or("true");
        let outside_mall = condition
            .split('|')
            .map(|clause| format!("ctx != mall & {}", clause.trim()))
            .collect::<Vec<_>>()
            .join(" | ");
        row.insert("when".into(), outside_mall.into());
    }
    let extra: Table = toml::from_str(
        r#"
row = [
  { when = 'ctx = mall & state != 0', text = "{state}" },
  { when = 'ctx = mall & mall_price != null', text = "items.mall.price", tail = true },
  { when = 'ctx in [stall, stall_board] & stall_price != null', text = "ko.stall.price", tail = true },
]
"#,
    )?;
    // Q-2600: a stall's price takes the shop's price colours, red above the money and then by size.
    let shop_colours = lines
        .iter()
        .find(|line| line.get("text").and_then(Value::as_str) == Some(SHOP_PRICE))
        .and_then(|line| line.get("colours"))
        .and_then(Value::as_array)
        .ok_or("the shop's price row has no colours")?
        .iter()
        .map(|colour| {
            let mut colour = colour.clone();
            if let Some(Value::String(when)) = colour.get_mut("when") {
                *when = when.replace("buy_price", "stall_price");
            }
            colour
        })
        .collect::<Vec<_>>();
    lines.extend(
        extra["row"]
            .as_array()
            .ok_or("merchant tooltip rows missing")?
            .iter()
            .cloned()
            .map(|mut line| {
                if line.get("text").and_then(Value::as_str) == Some(STALL_PRICE)
                    && let Some(row) = line.as_table_mut()
                {
                    row.insert("colours".into(), Value::Array(shop_colours.clone()));
                }
                line
            }),
    );
    Ok(())
}

/// The shop's price row and the stall's (Q-2600).
const SHOP_PRICE: &str = "ko.tooltip.4523";
const STALL_PRICE: &str = "ko.stall.price";

#[cfg(test)]
mod tests {
    use super::*;

    /// MAP-411 (IWN-062, Q-2284): a package whose shop window shows `controls`' layout, through the stock layout and
    /// registry formats.
    fn shop_package(controls: &[&str]) -> Package {
        use cs_formats::layout::registry;
        let children: String = controls
            .iter()
            .map(|id| format!("[[root.children]]\nid = \"{id}\"\nkind = \"image\"\nrect = [0, 0, 10, 10]\n"))
            .collect();
        let layout = cs_formats::layout::read(
            format!("format = 1\ndesign_size = [1024, 768]\n[root]\nkind = \"window\"\nrect = [0, 0, 300, 400]\n{children}")
                .as_bytes(),
        )
        .unwrap();
        let windows = toml::from_str::<Table>(
            "[shop.layout]\n1 = \"ui_us/fixture_shop.cslayout\"\n2 = \"ui_us/fixture_shop.cslayout\"\n",
        )
        .unwrap();
        let mut package = Package::default();
        package
            .add(vec![
                ValidatedAsset::new(crate::asset::Asset {
                    id: "ui_us/fixture_shop.cslayout".parse().unwrap(),
                    kind: AssetKind::Layout,
                    role: Role::Client,
                    bytes: cs_formats::layout::write(&layout).unwrap().into_bytes(),
                })
                .unwrap(),
                ValidatedAsset::toml(registry::ASSET_ID, AssetKind::Profile, Role::Both, &windows).unwrap(),
            ])
            .unwrap();
        package
    }

    /// MAP-411 (IWN-062, Q-2284): a shop layout with the three title pictures gets one title by the shop's ID: the
    /// blacksmith's for 122000–122999 and 222000–222999, never the inn's, the store's otherwise. A layout without them
    /// (1534's) gets no key.
    #[test]
    fn map_411_q_2284_one_shop_title_when_the_layout_has_the_pictures() {
        let titles = shop_titles(&shop_package(&SHOP_TITLES)).unwrap().unwrap();
        let rows = titles.as_array().unwrap();
        let controls: Vec<_> = rows.iter().map(|row| row["control"].as_str().unwrap()).collect();
        assert_eq!(controls, SHOP_TITLES);
        assert_eq!(
            rows[0]["shops"],
            toml::from_str::<Table>("v = [[122000, 122999], [222000, 222999]]").unwrap()["v"]
        );
        assert_eq!(rows[1]["shops"].as_array().map(Vec::len), Some(0));
        assert!(rows[2].get("shops").is_none());
        assert_eq!(
            shop_titles(&shop_package(&["img_blacksmith", "img_store"])).unwrap(),
            None
        );
        assert_eq!(shop_titles(&Package::default()).unwrap(), None);
    }

    /// MAP-411 (IWN-062, Q-2284): the pinned engine declares `iwn.shop.titles`, so the shop's titles are written to the
    /// item windows' profile file, and read back as the engine's own value.
    #[test]
    fn map_411_q_2284_shop_titles_are_written_and_read_back() {
        let mut package = shop_package(&SHOP_TITLES);
        write(&mut package, true, None, crate::version::ClientVersion::Ko1534).unwrap();
        let file = cs_profile::value_file("iwn");
        let asset = package.asset(&file.parse().unwrap()).unwrap();
        let doc: Table = toml::from_slice(&asset.bytes).unwrap();
        assert_eq!(
            doc["shop"]["titles"],
            shop_titles(&shop_package(&SHOP_TITLES)).unwrap().unwrap()
        );
        let schema = cs_profile::engine::profile_schema().unwrap();
        assert!(schema.entry("iwn.shop.titles").is_some());
        let mut plain = shop_package(&[]);
        write(&mut plain, true, None, crate::version::ClientVersion::Ko1534).unwrap();
        let asset = plain.asset(&file.parse().unwrap()).unwrap();
        let doc: Table = toml::from_slice(&asset.bytes).unwrap();
        assert!(doc["shop"].get("titles").is_none());
    }

    #[test]
    fn map_422_and_map_749_service_presentation_passes_the_engine_schema() {
        let values = values().unwrap();
        let schema = cs_profile::engine::profile_schema().unwrap();
        for key in [
            "iwn.services",
            "iwn.windows",
            "iwn.trade.money_icon_item",
            "iwn.loot.money_icon_item",
        ] {
            schema.entry(key).unwrap().ty.from_toml(&values[key]).unwrap();
        }
        let services = &values["iwn.services"];
        assert_eq!(services["ko_seal"]["result_cells"], vec!["area_result"].into());
        let seal = &services["ko_seal"];
        let money_failures = &seal["failures"].as_array().unwrap()[1..3];
        assert_eq!(money_failures[0]["when"].as_str(), Some("state != 4"));
        assert_eq!(money_failures[1]["text"].as_str(), Some("ko.text.15116"));
        let exchange = &services["ko_exchange"];
        assert_eq!(exchange["refusals"][0]["colour"].as_integer(), Some(0xff9b9bff));
        assert_eq!(exchange["result_cells"], vec!["a_m_1", "a_m_0", "a_m_2"].into());
        assert_eq!(exchange["prompts"]["rolling"].as_str(), Some("ko.text.6712"));
        assert_eq!(services["familiar"]["result_cells"], vec!["area_result"].into());
        assert_eq!(
            services["familiar"]["level_from"]["column"].as_str(),
            Some("ko_familiar_level")
        );
    }

    /// KOP-267: the familiar service shows text 14026 for the `requirements` refusal of a scroll without a
    /// recipe, and nothing else; the binding loads through the pinned engine's schema.
    #[test]
    fn kop_267_familiar_service_requirements_failure_is_text_14026() {
        let values = values().unwrap();
        let schema = cs_profile::engine::profile_schema().unwrap();
        schema
            .entry("iwn.services")
            .unwrap()
            .ty
            .from_toml(&values["iwn.services"])
            .unwrap();
        let failures = values["iwn.services"]["familiar"]["failures"].as_array().unwrap();
        assert_eq!(failures.len(), 1);
        assert_eq!(failures[0]["code"].as_str(), Some("requirements"));
        assert_eq!(failures[0]["text"].as_str(), Some("ko.text.14026"));
        assert!(failures[0].get("when").is_none());
    }

    #[test]
    fn map_403_keeps_area_kinds_scoped_and_maps_stock_cell_numbers() {
        let values = values().unwrap();
        let rows = values["iwn.area_kinds"].as_array().unwrap();
        let matching = |window: &str, kind| {
            rows.iter()
                .filter(|row| {
                    row["window"].as_str() == Some(window) && row["kind"].as_integer() == Some(kind)
                })
                .collect::<Vec<_>>()
        };
        let worn = matching("inventory", 1)[0];
        assert_eq!(worn["slots"]["5"].as_integer(), Some(13));
        assert_eq!(worn["cells"].as_array().unwrap().last(), Some(&13.into()));
        let costume = matching("inventory", 17);
        assert_eq!(costume[0]["slots"]["4"].as_integer(), Some(18));
        assert_eq!(costume[1]["area"].as_integer(), Some(2));
        assert_eq!(costume[1]["offset"].as_integer(), Some(-5));
        assert_eq!(matching("trade", 12)[0]["count_offset"].as_integer(), Some(200));
        assert_eq!(matching("shop", 3)[0]["role"].as_str(), Some("shop"));
        assert_eq!(matching("storage", 3)[0]["role"].as_str(), Some("storage"));
        let loot = matching("loot", 6)[0];
        assert_eq!(loot["role"].as_str(), Some("loot"));
        assert_eq!(loot["cells"], vec![0, 1, 2, 3, 4, 5].into());
    }

    #[test]
    fn map_409_and_map_411_bind_durability_and_count_dialogs() {
        let values = values().unwrap();
        let schema = cs_profile::engine::profile_schema().unwrap();
        for key in [
            "iwn.durability.parts",
            "iwn.durability.warn_below",
            "iwn.count_dialog.above",
            "iwn.shop.buy_count_start",
            "iwn.trade.money_start",
            "iwn.trade.money_above",
        ] {
            schema.entry(key).unwrap().ty.from_toml(&values[key]).unwrap();
        }
        let parts = values["iwn.durability.parts"].as_array().unwrap();
        assert_eq!(parts.len(), 8);
        assert_eq!(parts[0]["when"].as_str(), Some("category != shield"));
        assert_eq!(parts[1]["when"].as_str(), Some("category = shield"));
        assert_eq!(values["iwn.shop.buy_count_start"].as_integer(), Some(0));
        assert_eq!(values["iwn.trade.money_above"].as_integer(), Some(50));
    }

    // KOP-092 (INP-034, SKC-032, Q-1538): one slot set for both layouts, the frame drawn over the slots.
    #[test]
    fn kop_092_shared_slots_and_frame_over_slots() {
        let values = values().unwrap();
        let schema = cs_profile::engine::profile_schema().unwrap();
        for key in ["hotkeys.shared_slots", "hotkeys.window.frame_over_slots"] {
            schema.entry(key).unwrap().ty.from_toml(&values[key]).unwrap();
            assert_eq!(values[key].as_bool(), Some(true), "{key}");
        }
    }

    // MAP-415 (MAP-411; Q-1416, Q-1417): the written item UI profile reads back with the page keys, the wheel and
    // the storage switches, the key names pass the engine's key-name check, and none of them is left waiting.
    #[test]
    fn map_415_page_keys_and_storage_switches_q_1416_q_1417() {
        let mut package = Package::default();
        let groups = write(&mut package, true, None, Default::default()).unwrap();
        assert!(groups.iter().any(|group| group == "iwn"));
        let id = cs_profile::value_file("iwn").parse().unwrap();
        let written: Table = toml::from_slice(&package.asset(&id).unwrap().bytes).unwrap();
        assert_eq!(written["page_keys"]["prev"], vec!["PageUp"].into());
        assert_eq!(written["page_keys"]["next"], vec!["PageDown"].into());
        assert_eq!(written["page_wheel"].as_bool(), Some(true));
        assert_eq!(written["storage"]["swap"].as_bool(), Some(false));
        assert_eq!(written["storage"]["right_click_move"].as_bool(), Some(true));
        let schema = cs_profile::engine::profile_schema().unwrap();
        let waiting = waiting().unwrap();
        for (key, value) in [
            ("iwn.page_keys.prev", &written["page_keys"]["prev"]),
            ("iwn.page_keys.next", &written["page_keys"]["next"]),
            ("iwn.page_wheel", &written["page_wheel"]),
            ("iwn.storage.swap", &written["storage"]["swap"]),
            (
                "iwn.storage.right_click_move",
                &written["storage"]["right_click_move"],
            ),
        ] {
            schema.entry(key).unwrap().ty.from_toml(value).unwrap();
            assert!(!waiting.contains_key(key), "{key}");
        }
        for name in ["PageUp", "PageDown"] {
            assert!(cs_profile::engine::controls::is_key_code(name), "{name}");
        }
    }

    // MAP-407 (IWN-020, Q-1583): opening the inventory closes the skill window; KOP-128 (IWN-095, Q-1608): the
    // client opens loot within the stock 10 m. Read back through the pinned loader and its item window options.
    #[test]
    fn map_407_kop_128_inventory_closes_skills_and_loot_client_range_q_1583_q_1608() {
        let mut package = Package::default();
        write(&mut package, true, None, Default::default()).unwrap();
        let file = cs_profile::value_file("iwn");
        let written: Table = toml::from_slice(&package.asset(&file.parse().unwrap()).unwrap().bytes).unwrap();
        // The other written rows use item conditions over the converted item columns, which this fixture has not.
        let kept = Table::from_iter([
            (
                "inventory".to_owned(),
                Value::Table(Table::from_iter([(
                    "closes".to_owned(),
                    written["inventory"]["closes"].clone(),
                )])),
            ),
            (
                "loot".to_owned(),
                Value::Table(Table::from_iter([(
                    "client_range".to_owned(),
                    written["loot"]["client_range"].clone(),
                )])),
            ),
        ]);
        let profile =
            crate::profile::load_written(&["iwn"], &[(file, toml::to_string(&kept).unwrap().into_bytes())]);
        crate::profile::assert_values(
            &profile,
            r#"
            "iwn.inventory.closes" = ["skills"]
            "iwn.loot.client_range" = 10.0
            "#,
        );
        for key in ["iwn.inventory.closes", "iwn.loot.client_range"] {
            assert!(crate::profile::is_written(&profile, key), "{key}");
            assert!(!waiting().unwrap().contains_key(key), "{key}");
        }
        assert_eq!(profile.float("iwn.loot.client_range"), Some(10.0));
        assert_eq!(
            cs_profile::engine::items_ui::Options::from_profile(&profile).inventory_closes,
            ["skills"]
        );
    }

    // KOP-040 keys, MAP-404 (IWN-008 to IWN-010): the hand cells, the weight scale and text and
    // the money colour bands of the written item UI profile, read back through the pinned loader. Since profile API
    // 1.26 (Q-1556) `iwn.weight_text` is a string ID, `ko.text.2603`, and `iwn.money_text` is not
    // written, so the built-in `items.money_text` applies.
    #[test]
    fn map_404_hand_cell_weight_and_money_colours_read_back() {
        use cs_profile::ProfileValue;

        let mut package = Package::default();
        write(&mut package, true, None, Default::default()).unwrap();
        let file = cs_profile::value_file("iwn");
        let written: Table = toml::from_slice(&package.asset(&file.parse().unwrap()).unwrap().bytes).unwrap();
        // The other written rows use item conditions over the converted item columns, which this fixture has not.
        let mut kept = Table::new();
        for key in [
            "hand_cell",
            "weight_text",
            "weight_divisor",
            "weight_decimals",
            "money_colours",
        ] {
            kept.insert(key.into(), written[key].clone());
        }
        kept.insert(
            "trade".into(),
            Value::Table(Table::from_iter([(
                "money_colours".into(),
                written["trade"]["money_colours"].clone(),
            )])),
        );
        let profile =
            crate::profile::load_written(&["iwn"], &[(file, toml::to_string(&kept).unwrap().into_bytes())]);
        let Some(ProfileValue::Record(hand)) = profile.get("iwn.hand_cell") else {
            panic!("iwn.hand_cell is a map")
        };
        let hand: Vec<_> = hand
            .iter()
            .map(|(window, role)| match role {
                ProfileValue::Str(role) => (window.as_str(), role.as_str()),
                other => panic!("{window}: {other:?}"),
            })
            .collect();
        assert_eq!(
            hand,
            [
                ("hotkeys", "hotkey"),
                ("inventory", "inv"),
                ("item_exchange", "copy"),
                ("shop", "shop"),
                ("storage", "storage"),
                ("trade", "trade_own"),
            ]
        );
        assert_eq!(profile.int("iwn.weight_divisor"), Some(10));
        assert_eq!(profile.int("iwn.weight_decimals"), Some(1));
        assert_eq!(profile.str("iwn.weight_text"), Some("ko.text.2603"));
        assert!(crate::profile::is_written(&profile, "iwn.weight_text"));
        assert!(!written.contains_key("money_text"));
        assert!(!crate::profile::is_written(&profile, "iwn.money_text"));
        assert_eq!(
            profile.str("iwn.money_text"),
            Some(cs_profile::engine::items_ui::MONEY_TEXT)
        );
        let bands = |key: &str| -> Vec<(i64, i64)> {
            profile
                .list(key)
                .unwrap_or_else(|| panic!("{key}"))
                .iter()
                .map(|row| match row {
                    ProfileValue::Record(row) => match (&row["at_least"], &row["colour"]) {
                        (ProfileValue::Int(at_least), ProfileValue::Int(colour)) => (*at_least, *colour),
                        other => panic!("{key}: {other:?}"),
                    },
                    other => panic!("{key}: {other:?}"),
                })
                .collect()
        };
        let expected = |white: i64| {
            [
                (1_000_000_000, 0xFF00_FFF6),
                (100_000_000, 0xFFFF_00EA),
                (10_000_000, 0xFFFC_9601),
                (1_000_000, 0xFF00_D939),
                (100_000, white),
                (10_000, 0xFF00_FFF6),
                (1_000, 0xFFFF_00EA),
                (100, 0xFFFC_9601),
                (10, 0xFF00_D939),
                (0, white),
            ]
        };
        assert_eq!(bands("iwn.money_colours"), expected(0xFFFF_FFFF));
        assert_eq!(bands("iwn.trade.money_colours"), expected(0xFFFF_FF00));
    }

    // MAP-423 (51m §4.5, §4.7): the shop and loot notice colours and the refused-repair colour of the written item
    // UI profile, read back through the pinned loader.
    #[test]
    fn map_423_notice_and_repair_colours_read_back() {
        let mut package = Package::default();
        write(&mut package, true, None, Default::default()).unwrap();
        let file = cs_profile::value_file("iwn");
        let written: Table = toml::from_slice(&package.asset(&file.parse().unwrap()).unwrap().bytes).unwrap();
        // The other written rows use item conditions over the converted item columns, which this fixture has not.
        let mut kept = Table::new();
        for (group, key) in [
            ("shop", "notice_colour"),
            ("loot", "notice_colour"),
            ("repair", "no_money_colour"),
        ] {
            kept.insert(
                group.into(),
                Value::Table(Table::from_iter([(key.into(), written[group][key].clone())])),
            );
        }
        let profile =
            crate::profile::load_written(&["iwn"], &[(file, toml::to_string(&kept).unwrap().into_bytes())]);
        for (key, colour) in [
            ("iwn.shop.notice_colour", 0xFFFF_6600),
            ("iwn.loot.notice_colour", 0xFF9B_9BFF),
            ("iwn.repair.no_money_colour", 0xFFFF_00FF),
        ] {
            assert_eq!(profile.int(key), Some(colour), "{key}");
            assert!(crate::profile::is_written(&profile, key), "{key}");
        }
    }

    /// MAP-423 (IWN-097, Q-1932): the money lines' keys, their field under the written `money_lines` group, and the
    /// ko1534 values.
    fn money_lines() -> [(&'static str, &'static str, Value); 3] {
        [
            (
                "iwn.money_lines.reasons",
                "reasons",
                Value::Array(
                    ["seal", "fee", "service", "script", "quest", "war"]
                        .map(Value::from)
                        .into(),
                ),
            ),
            (
                "iwn.money_lines.gain_colour",
                "gain_colour",
                Value::Integer(0xFF65_65FF),
            ),
            (
                "iwn.money_lines.loss_colour",
                "loss_colour",
                Value::Integer(0xFFFF_3B3B),
            ),
        ]
    }

    // MAP-423 (IWN-097, Q-1932, Q-2249): the item values list the money lines' reasons (seal, fee, service, script and
    // quest) and the
    // 1534 client's gain and loss colours. The writer puts them in the item UI profile's `money_lines` group when the
    // pinned schema declares them, each passing its declared type, and otherwise leaves each waiting with its value
    // (reported), writing none of them.
    #[test]
    fn map_423_money_lines_values_iwn_097_q_1932() {
        let values = values().unwrap();
        let schema = cs_profile::engine::profile_schema().unwrap();
        let waiting = waiting().unwrap();
        let mut package = Package::default();
        write(&mut package, true, None, Default::default()).unwrap();
        let written = written_group(&package, "iwn");
        for (key, field, expected) in money_lines() {
            assert_eq!(values.get(key), Some(&expected), "{key}");
            if let Some(entry) = schema.entry(key) {
                entry.ty.from_toml(&expected).unwrap();
                assert!(!waiting.contains_key(key), "{key}");
                assert_eq!(written["money_lines"].get(field), Some(&expected), "{key}");
            } else {
                assert_eq!(waiting.get(key), Some(&expected), "{key}");
                assert!(written.get("money_lines").is_none(), "{key}");
            }
        }
    }

    // MAP-423 (IWN-097, Q-1932): the money lines read back through the pinned loader with the item values' reasons
    // and colours, and the writer writes them. Held: the pinned engine declares no `iwn.money_lines`, so its loader
    // refuses the group and this fails until the engine release that declares it.
    #[test]
    fn map_423_money_lines_read_back_iwn_097_q_1932() {
        let values = values().unwrap();
        let lines =
            Table::from_iter(money_lines().map(|(key, field, _)| (field.to_owned(), values[key].clone())));
        let kept = Table::from_iter([("money_lines".to_owned(), Value::Table(lines.clone()))]);
        let file = cs_profile::value_file("iwn");
        let profile =
            crate::profile::load_written(&["iwn"], &[(file, toml::to_string(&kept).unwrap().into_bytes())]);
        crate::profile::assert_values(
            &profile,
            r#"
            "iwn.money_lines.reasons" = ["seal", "fee", "service", "script", "quest", "war"]
            "iwn.money_lines.gain_colour" = 0xFF6565FF
            "iwn.money_lines.loss_colour" = 0xFFFF3B3B
            "#,
        );
        for (key, _, _) in money_lines() {
            assert!(crate::profile::is_written(&profile, key), "{key}");
        }
        let mut package = Package::default();
        write(&mut package, true, None, Default::default()).unwrap();
        assert_eq!(
            written_group(&package, "iwn").get("money_lines"),
            Some(&Value::Table(lines))
        );
    }

    // MAP-416 (IWN-081, Q-1621): the colour of the line printed on asking to trade, read back through the pinned
    // loader.
    #[test]
    fn map_416_trade_asking_colour_reads_back_q_1621() {
        let mut package = Package::default();
        write(&mut package, true, None, Default::default()).unwrap();
        let file = cs_profile::value_file("iwn");
        let written: Table = toml::from_slice(&package.asset(&file.parse().unwrap()).unwrap().bytes).unwrap();
        // The other written rows use item conditions over the converted item columns, which this fixture has not.
        let kept = Table::from_iter([(
            "trade".into(),
            Value::Table(Table::from_iter([(
                "asking_colour".into(),
                written["trade"]["asking_colour"].clone(),
            )])),
        )]);
        let profile =
            crate::profile::load_written(&["iwn"], &[(file, toml::to_string(&kept).unwrap().into_bytes())]);
        assert_eq!(profile.int("iwn.trade.asking_colour"), Some(0xFFFF_FF00));
        assert!(crate::profile::is_written(&profile, "iwn.trade.asking_colour"));
    }

    // MAP-406 (Q-1579): the equip checks end with the catch-all `requirement_failed` row, text 3028 in red, so no
    // refused equip is silent.
    #[test]
    fn map_406_equip_checks_end_with_the_requirement_failed_catch_all_q_1579() {
        let mut package = Package::default();
        write(&mut package, true, None, Default::default()).unwrap();
        let file = cs_profile::value_file("iwn");
        let written: Table = toml::from_slice(&package.asset(&file.parse().unwrap()).unwrap().bytes).unwrap();
        let checks = written["equip_checks"].as_array().unwrap();
        let last = checks.last().unwrap().as_table().unwrap();
        assert_eq!(last["fail_when"].as_str(), Some("requirement_failed"));
        assert_eq!(last["text"].as_str(), Some("ko.text.3028"));
        assert_eq!(last["colour"].as_integer(), Some(0xFFFF_3B3B));
        let catch_alls = checks
            .iter()
            .filter(|row| row["fail_when"].as_str() == Some("requirement_failed"))
            .count();
        assert_eq!(catch_alls, 1);
    }

    // MAP-404, MAP-407, MAP-411 and MAP-417 (Q-1414, Q-1415, Q-1418, Q-1419): the written item UI profile reads
    // back with the shop's right-click switches, the tint's windows and roles, the loot window's offset and the
    // right-click rows; each passes the engine's declared type and none is left waiting.
    #[test]
    fn map_404_407_411_417_audit_keys_q_1414_q_1415_q_1418_q_1419() {
        let mut package = Package::default();
        write(&mut package, true, None, Default::default()).unwrap();
        let id = cs_profile::value_file("iwn").parse().unwrap();
        let written: Table = toml::from_slice(&package.asset(&id).unwrap().bytes).unwrap();
        assert_eq!(written["shop"]["right_click_buy"].as_bool(), Some(false));
        assert_eq!(written["shop"]["right_click_sell"].as_bool(), Some(true));
        assert_eq!(written["loot"]["offset"], vec![0, -150].into());
        let tints = written["tints"].as_array().unwrap();
        assert_eq!(tints.len(), 1);
        assert_eq!(
            tints[0]["windows"],
            vec!["inventory", "shop", "storage", "trade"].into()
        );
        assert_eq!(
            tints[0]["roles"],
            vec!["inv", "trade_own", "trade_partner"].into()
        );
        let schema = cs_profile::engine::profile_schema().unwrap();
        let waiting = waiting().unwrap();
        for (key, value) in [
            ("iwn.shop.right_click_buy", &written["shop"]["right_click_buy"]),
            ("iwn.shop.right_click_sell", &written["shop"]["right_click_sell"]),
            ("iwn.loot.offset", &written["loot"]["offset"]),
            ("iwn.tints", &written["tints"]),
            ("iwn.inventory.right_click", &written["inventory"]["right_click"]),
        ] {
            schema.entry(key).unwrap().ty.from_toml(value).unwrap();
            assert!(!waiting.contains_key(key), "{key}");
        }
        let rows: Vec<_> = written["inventory"]["right_click"]
            .as_array()
            .unwrap()
            .iter()
            .map(|row| (row["when"].as_str().unwrap(), row["action"].as_str().unwrap()))
            .collect();
        assert_eq!(
            rows.iter().map(|row| row.1).collect::<Vec<_>>(),
            ["seal_info", "hotkey", "unequip", "equip"]
        );
        assert_eq!(rows[0].0, "holds_character");
        assert_eq!(rows[2].0, "worn");
        assert_eq!(rows[3].0, "slots != []");

        // Q-1414: a hotkey item goes on the bar only from area 1, by its use skill or its hotkey type.
        use cs_profile::items::condition::{Condition, Context, FieldKind, Value as Field};
        struct Click(i128, Option<i128>, bool);
        impl Context for Click {
            fn value(&self, field: &str) -> Option<Field<'_>> {
                match field {
                    "area" => Some(Field::Int(self.0)),
                    "use_skill" => Some(self.1.map_or(Field::Null, Field::Int)),
                    "ko_hotkey_type" => Some(Field::Bool(self.2)),
                    _ => None,
                }
            }
        }
        // The kinds the engine gives these names in the right-click scope (IWN-024).
        let kind = |field: &str| match field {
            "area" => Some(FieldKind::Number),
            "holds_character" | "worn" | "ko_hotkey_type" => Some(FieldKind::Bool),
            "use_skill" => Some(FieldKind::Value),
            "slots" => Some(FieldKind::List),
            _ => None,
        };
        for (when, _) in &rows {
            Condition::parse(when, kind).unwrap();
        }
        let hotkey = Condition::parse(rows[1].0, kind).unwrap();
        assert!(hotkey.evaluate(&Click(1, Some(490_000), false)));
        assert!(hotkey.evaluate(&Click(1, Some(1), true)));
        assert!(!hotkey.evaluate(&Click(1, Some(489_999), false)));
        assert!(!hotkey.evaluate(&Click(1, None, false)));
        assert!(!hotkey.evaluate(&Click(2, Some(490_000), true)));
        assert!(!hotkey.evaluate(&Click(3, Some(490_000), false)));
    }

    // MAP-408 and MAP-416 (Q-1031): the character page's lines and raise buttons and the trade name colours pass
    // the engine's declarations.
    #[test]
    fn map_408_status_rows_and_map_416_trade_name_colours() {
        let values = values().unwrap();
        let schema = cs_profile::engine::profile_schema().unwrap();
        for key in ["iwn.status.lines", "iwn.status.raise", "iwn.trade.name_colours"] {
            schema.entry(key).unwrap().ty.from_toml(&values[key]).unwrap();
        }
        let lines = values["iwn.status.lines"].as_array().unwrap();
        assert_eq!(lines.len(), 21);
        assert_eq!(lines[0]["control"].as_str(), Some("Text_ID"));
        let raise: Vec<_> = values["iwn.status.raise"]
            .as_array()
            .unwrap()
            .iter()
            .map(|row| (row["control"].as_str().unwrap(), row["stat"].as_str().unwrap()))
            .collect();
        assert_eq!(
            raise,
            [
                ("Btn_Strength", "str"),
                ("Btn_Stamina", "sta"),
                ("Btn_Dexterity", "dex"),
                ("Btn_Intelligence", "int"),
                ("Btn_MagicAttack", "cha"),
            ]
        );
        let colours: Vec<_> = values["iwn.trade.name_colours"]
            .as_array()
            .unwrap()
            .iter()
            .map(|row| (row["when"].as_str().unwrap(), row["colour"].as_integer().unwrap()))
            .collect();
        assert_eq!(
            colours,
            [
                ("true", 0xFFFF_FF00),
                ("own_nation:2", 0xFFC0_C0C0),
                ("friend", 0xFF80_FF80),
            ]
        );
    }

    // MAP-551 (HUD-007): the reset menu's hidden `Btn_change` is an empty remap, so the binding check skips it.
    #[test]
    fn map_551_change_menu_hides_btn_change_with_an_empty_remap() {
        let values = values().unwrap();
        let schema = cs_profile::engine::profile_schema().unwrap();
        schema
            .entry("iwn.windows")
            .unwrap()
            .ty
            .from_toml(&values["iwn.windows"])
            .unwrap();
        assert_eq!(
            values["iwn.windows"]["npc_menu_change"]["ids"]["Btn_change"].as_str(),
            Some("")
        );
    }

    // TST-044 (Q-1412): MAP-411's sale question covers non-stackable variants of kinds 4, 5, 6, 8, 11 and 12 and
    // non-stackable items of kind 255.
    #[test]
    fn map_411_sell_confirm_q_1412() {
        use cs_profile::items::condition::{Condition, Context, FieldKind, Value as Field};
        struct Item(i128, Option<i128>, i128);
        impl Context for Item {
            fn value(&self, field: &str) -> Option<Field<'_>> {
                match field {
                    "ko_stack" => Some(Field::Int(self.0)),
                    "rarity" => self.1.map(Field::Int),
                    "kind" => Some(Field::Int(self.2)),
                    _ => None,
                }
            }
        }
        let values = values().unwrap();
        let schema = cs_profile::engine::profile_schema().unwrap();
        let key = "iwn.shop.sell_confirm";
        schema.entry(key).unwrap().ty.from_toml(&values[key]).unwrap();
        let condition = Condition::parse(values[key].as_str().unwrap(), |field| {
            matches!(field, "ko_stack" | "rarity" | "kind").then_some(FieldKind::Value)
        })
        .unwrap();
        let asks = |item: Item| condition.evaluate(&item);
        assert!(asks(Item(0, Some(4), 11)));
        assert!(asks(Item(0, Some(12), 11)));
        assert!(asks(Item(0, None, 255)));
        assert!(asks(Item(2, None, 255)));
        assert!(!asks(Item(1, Some(4), 255)));
        assert!(!asks(Item(3, None, 255)));
        assert!(!asks(Item(0, Some(1), 11)));
        assert!(!asks(Item(0, None, 11)));
    }

    #[test]
    fn map_783_writes_the_complete_mall_area_list() {
        let values = values().unwrap();
        let rows = values["iwn.area_kinds"].as_array().unwrap();
        let mall: Vec<_> = rows
            .iter()
            .filter(|row| row["window"].as_str() == Some("mall"))
            .collect();
        assert_eq!(mall.len(), 2);
        let rows = mall;
        assert_eq!(rows[0]["kind"].as_integer(), Some(3));
        assert_eq!(rows[0]["role"].as_str(), Some("mall"));
        assert_eq!(rows[0]["count_offset"].as_integer(), Some(100));
        assert_eq!(rows[1]["kind"].as_integer(), Some(11));
        assert_eq!(rows[1]["role"].as_str(), Some("inv"));
        assert_eq!(rows[1]["area"].as_integer(), Some(1));
        assert_eq!(rows[1]["count_offset"].as_integer(), Some(0));
        let schema = cs_profile::engine::profile_schema().unwrap();
        schema
            .entry("iwn.area_kinds")
            .unwrap()
            .ty
            .from_toml(&values["iwn.area_kinds"])
            .unwrap();
    }

    // TST-044 (gear-cell icons were drawn too small): MAP-404's icon UVs and tints pass the schema.
    #[test]
    fn map_404_icon_uv_crops_the_stock_icon_texture() {
        let values = values().unwrap();
        let schema = cs_profile::engine::profile_schema().unwrap();
        for key in ["iwn.icon_uv", "iwn.tints", "iwn.tint_disabled"] {
            schema.entry(key).unwrap().ty.from_toml(&values[key]).unwrap();
        }
        let uv: Vec<f64> = values["iwn.icon_uv"]
            .as_array()
            .unwrap()
            .iter()
            .map(|v| v.as_float().unwrap())
            .collect();
        assert_eq!(uv, [0.0, 0.0, 45.0 / 64.0, 45.0 / 64.0]);
    }

    // Q-1048: the stock box sits at the corpse's model +x, which MAP-010's model frames make CS -x.
    #[test]
    fn map_424_loot_box_offset_follows_the_model_frame_mirror() {
        let values = values().unwrap();
        let schema = cs_profile::engine::profile_schema().unwrap();
        for key in ["ground.model", "ground.model_scale", "ground.model_offset"] {
            schema.entry(key).unwrap().ty.from_toml(&values[key]).unwrap();
        }
        assert_eq!(values["ground.model_scale"].as_float(), Some(1.5));
        assert_eq!(values["ground.model_offset"].as_float(), Some(-1.0));
    }

    // TST-044 (Q-1216): AUD-043's one-shots are in MAP-404's item-window keys and pass the schema.
    #[test]
    fn map_404_item_window_sounds() {
        let values = values().unwrap();
        let schema = cs_profile::engine::profile_schema().unwrap();
        for key in ["iwn.sounds", "iwn.sound_money", "iwn.sound_repair"] {
            schema.entry(key).unwrap().ty.from_toml(&values[key]).unwrap();
        }
        let sounds = values["iwn.sounds"].as_array().unwrap();
        assert_eq!(sounds[0]["sound"].as_integer(), Some(2002));
        assert_eq!(sounds[2]["when"].as_str(), Some(""));
        assert_eq!(values["iwn.sound_repair"].as_integer(), Some(2001));
        assert_eq!(values["iwn.sound_money"].as_integer(), Some(3000));
    }

    #[test]
    fn map_795_merchant_price_uses_the_window_context() {
        let mut values = values().unwrap();
        let lines = values.get_mut("tooltip.lines").unwrap().as_array_mut().unwrap();
        write_merchant_tooltip(lines).unwrap();
        use cs_profile::items::condition::{Condition, FieldKind};
        for line in lines.iter().skip(1) {
            let condition = line["when"].as_str().unwrap();
            Condition::parse(condition, |_| Some(FieldKind::Value)).unwrap();
        }
        assert_eq!(lines.last().unwrap()["text"].as_str(), Some("ko.stall.price"));
        // Q-2600: the stall's price has the shop's price colours over `stall_price`, red above the money first.
        let shop = lines
            .iter()
            .find(|line| line["text"].as_str() == Some(SHOP_PRICE))
            .unwrap();
        let stall = lines.last().unwrap()["colours"].as_array().unwrap();
        let shop = shop["colours"].as_array().unwrap();
        assert_eq!(stall.len(), shop.len());
        assert_eq!(stall[0]["when"].as_str(), Some("stall_price > player.money"));
        assert_eq!(stall[0]["colour"].as_integer(), Some(0xFFFF_3C3C));
        for (stall, shop) in stall.iter().zip(shop) {
            assert_eq!(stall["colour"], shop["colour"]);
            assert_eq!(
                stall["when"].as_str().unwrap(),
                shop["when"].as_str().unwrap().replace("buy_price", "stall_price")
            );
            Condition::parse(stall["when"].as_str().unwrap(), |_| Some(FieldKind::Value)).unwrap();
        }
        assert!(
            lines.last().unwrap()["when"]
                .as_str()
                .unwrap()
                .contains("stall_board")
        );
        assert!(
            lines
                .iter()
                .any(|line| line["text"].as_str() == Some("items.mall.price"))
        );
    }

    /// The written value group `group` of `package`, as TOML.
    fn written_group(package: &Package, group: &str) -> Table {
        let id = cs_profile::value_file(group).parse().unwrap();
        toml::from_slice(&package.asset(&id).unwrap().bytes).unwrap()
    }

    /// CONV-062: a 1.298 client's hot-key bar is one layout of its own controls (the mapping of
    /// `docs/versions/ko1298.md`); a 1534 client keeps the two 1534 layouts.
    #[test]
    fn conv_062_the_ko1298_hotkey_bar_maps_onto_the_bindings() {
        let mut package = Package::default();
        write(&mut package, true, None, crate::version::ClientVersion::Ko1298).unwrap();
        let hotkeys = written_group(&package, "hotkeys");
        let layouts = hotkeys["window"]["layouts"].as_array().unwrap();
        assert_eq!(layouts.len(), 1);
        let ids = |key: &str| -> Vec<&str> {
            layouts[0][key]
                .as_array()
                .unwrap()
                .iter()
                .map(|id| id.as_str().unwrap())
                .collect()
        };
        assert_eq!(ids("slots"), ["0", "1", "2", "3", "4", "5", "6", "7"]);
        assert_eq!(ids("counts"), ids("slots"));
        assert_eq!(ids("names"), ["10", "11", "12", "13", "14", "15", "16", "17"]);
        assert!(ids("icons").is_empty());
        assert!(layouts[0].get("group").is_none());

        let mut package = Package::default();
        write(&mut package, true, None, Default::default()).unwrap();
        let hotkeys = written_group(&package, "hotkeys");
        assert_eq!(hotkeys["window"]["layouts"].as_array().unwrap().len(), 2);
    }

    // MAP-414 (51m §4.7), MAP-416 (51m §6) and MAP-418 (51m §8; Q-979): the repair tooltip's right edge and price
    // colours, the nine trade cells and the hotkey item keys of the written item UI profile, each passing the
    // engine's declared type.
    #[test]
    fn map_414_416_418_repair_trade_and_hotkey_values() {
        let mut package = Package::default();
        write(&mut package, true, None, Default::default()).unwrap();
        let iwn = written_group(&package, "iwn");
        assert_eq!(iwn["repair"]["right_edge"].as_integer(), Some(1024));
        assert_eq!(iwn["repair"]["price_colour"].as_integer(), Some(0xFFFF_FF00));
        assert_eq!(iwn["repair"]["short_colour"].as_integer(), Some(0xFFDD_0000));
        assert_eq!(iwn["repair"]["no_money_colour"].as_integer(), Some(0xFFFF_00FF));
        // The item server keys live in the `items` value file (cs-profile's `value_in_items_file`).
        assert_eq!(
            written_group(&package, "items")["trade"]["max_items"].as_integer(),
            Some(9)
        );
        let hotkeys = written_group(&package, "hotkeys");
        assert_eq!(hotkeys["item_mode"].as_str(), Some("use_skill"));
        assert_eq!(hotkeys["count_mode"].as_str(), Some("first"));
        assert_eq!(hotkeys["recheck"].as_str(), Some("move_reply"));
        assert_eq!(hotkeys["mirror_layouts"].as_bool(), Some(true));
        let zones: Vec<_> = hotkeys["zone_rules"]
            .as_array()
            .unwrap()
            .iter()
            .map(|row| (row["when"].as_str().unwrap(), row["zones"].clone()))
            .collect();
        assert_eq!(
            zones,
            [
                (
                    "base >= 389182000 & base <= 389189000",
                    vec![610, 620, 630].into()
                ),
                ("ko_shop_group = 251", vec![300].into()),
            ]
        );
        assert_eq!(
            iwn["hotkey"]["accept"].as_str(),
            Some("ko_stack != 0 | use_skill >= 490000")
        );
        let first = &iwn["count_rules"][0];
        assert_eq!(first["show"].as_str(), Some("none"));
        assert_eq!(first["windows"], vec!["hotkeys"].into());
        // IWN-006 (Q-2247): the piece exchange's opening row comes before the four service windows' rows, so it wins
        // there while the opening fills the cell.
        let rules = iwn["count_rules"].as_array().unwrap();
        assert_eq!(rules.len(), 7);
        let opening = &rules[2];
        assert_eq!(opening["when"].as_str(), Some("ko_stack in [1, 3]"));
        assert_eq!(opening["show"].as_str(), Some("count"));
        assert_eq!(opening["windows"], vec!["item_exchange"].into());
        assert_eq!(opening["hide_at_most"].as_integer(), Some(0));
        assert_eq!(opening["opening"].as_bool(), Some(true));
        assert_eq!(rules[3]["when"].as_str(), Some("kind = 255"));
        assert!(
            rules
                .iter()
                .filter(|rule| rule != &opening)
                .all(|rule| rule.get("opening").is_none())
        );
        // The no-count cases of 51m §8.2: owner digit 2 or 3 with rarity 4, 6 or 12, and item 379006000.
        use cs_profile::items::condition::{Condition, Context, FieldKind, Value as Field};
        struct Item(i128, i128, i128);
        impl Context for Item {
            fn value(&self, field: &str) -> Option<Field<'_>> {
                match field {
                    "ko_owner" => Some(Field::Int(self.0)),
                    "rarity" => Some(Field::Int(self.1)),
                    "number" => Some(Field::Int(self.2)),
                    _ => None,
                }
            }
        }
        let hidden = Condition::parse(first["when"].as_str().unwrap(), |_| Some(FieldKind::Value)).unwrap();
        assert!(hidden.evaluate(&Item(210_000_000, 4, 1)));
        assert!(hidden.evaluate(&Item(399_999_999, 12, 1)));
        assert!(hidden.evaluate(&Item(0, 0, 379_006_000)));
        assert!(!hidden.evaluate(&Item(110_000_000, 4, 1)));
        assert!(!hidden.evaluate(&Item(210_000_000, 5, 1)));
        let schema = cs_profile::engine::profile_schema().unwrap();
        for (key, value) in [
            ("iwn.repair.right_edge", &iwn["repair"]["right_edge"]),
            ("iwn.repair.price_colour", &iwn["repair"]["price_colour"]),
            ("iwn.repair.short_colour", &iwn["repair"]["short_colour"]),
            ("iwn.hotkey.accept", &iwn["hotkey"]["accept"]),
            ("iwn.count_rules", &iwn["count_rules"]),
            ("hotkeys.item_mode", &hotkeys["item_mode"]),
            ("hotkeys.count_mode", &hotkeys["count_mode"]),
            ("hotkeys.recheck", &hotkeys["recheck"]),
            ("hotkeys.mirror_layouts", &hotkeys["mirror_layouts"]),
            ("hotkeys.zone_rules", &hotkeys["zone_rules"]),
        ] {
            schema.entry(key).unwrap().ty.from_toml(value).unwrap();
        }
    }

    // MAP-435, MAP-440, MAP-441, MAP-447, MAP-567 and MAP-796 (51p §2, 51r §3.4, 51v §1.2; Q-974): the bundle
    // lifetime and open range, the money cap, the NPC window and trade ranges, the decision reset and the trade
    // nation test of the written profile, read back through the pinned loader.
    #[test]
    fn map_435_440_441_447_567_796_profile_checks_read_back() {
        let mut package = Package::default();
        write(&mut package, true, None, Default::default()).unwrap();
        // The item server keys live in the `items` value file (cs-profile's `value_in_items_file`).
        let file = cs_profile::value_file("items");
        let written = written_group(&package, "items");
        // The other written rows use item conditions over the converted item columns, which this fixture has not.
        let mut kept = Table::new();
        for (group, key) in [
            ("ground", "lifetime"),
            ("ground", "open_range"),
            ("inventory", "money_max"),
            ("npc", "window_range"),
            ("trade", "range"),
            ("trade", "cross_nation"),
            ("trade", "change_clears_decision"),
        ] {
            kept.entry(group)
                .or_insert_with(|| Value::Table(Table::new()))
                .as_table_mut()
                .unwrap()
                .insert(key.into(), written[group][key].clone());
        }
        let profile = crate::profile::load_written(
            &["items"],
            &[(file, toml::to_string(&kept).unwrap().into_bytes())],
        );
        assert_eq!(profile.int("ground.lifetime"), Some(600));
        assert_eq!(profile.float("ground.open_range"), Some(10.0));
        assert_eq!(profile.int("inventory.money_max"), Some(2_100_000_000));
        assert_eq!(profile.float("npc.window_range"), Some(12.0));
        assert_eq!(profile.float("trade.range"), Some(6.8));
        assert_eq!(profile.bool("trade.cross_nation"), Some(false));
        assert_eq!(profile.bool("trade.change_clears_decision"), Some(true));
        for key in [
            "ground.lifetime",
            "ground.open_range",
            "inventory.money_max",
            "npc.window_range",
            "trade.range",
            "trade.cross_nation",
            "trade.change_clears_decision",
        ] {
            assert!(crate::profile::is_written(&profile, key), "{key}");
        }
    }

    /// The checked-in item profile values.
    fn item_values() -> toml::Table {
        toml::from_str(crate::profile::rules::ITEM_VALUES_SOURCE).unwrap()
    }

    /// KOP-129: the item switches' defaults, and the switches the rules read as `ko/constants` rows (`ko.premium`
    /// `all` is 1; `client` is 0 for `ko.sale_rule` and `ko.repair_rule`; `redraw` is 0; `ko.reset_discount` its mode).
    #[test]
    fn kop_129_switch_defaults_and_price_constants() {
        crate::profile::assert_written(
            &item_values(),
            r#"
            "ko.sale_rule" = "client"
            "ko.premium" = "all"
            "ko.repair_rule" = "client"
            "ko.production.unknown" = "redraw"
            "ko.equip.server_race" = false
            "ko.services.enabled" = true
            "#,
        );
        // The numeric script inputs are `ko/constants` rows too: `redraw` 0, server race false 0, reset discount mode 0.
        for (name, value) in [
            ("ko.sale_rule", 0.0),
            ("ko.premium", 1.0),
            ("ko.repair_rule", 0.0),
            ("ko.production.unknown", 0.0),
            ("ko.equip.server_race", 0.0),
            ("ko.reset_discount", 0.0),
        ] {
            let &(_, _, default) = crate::profile::rules::CONSTANTS
                .iter()
                .find(|(_, key, _)| *key == name)
                .unwrap();
            assert_eq!(
                crate::profile::rules::constant_value(name, default),
                value,
                "{name}"
            );
        }
        // No rule bakes these switches in: each reads its row when it runs.
        use crate::profile::rules::{C6_RULES, C7_RULES, ITEM_RULES, RULES, SKILL_RULES};
        let all = || {
            [RULES, ITEM_RULES, SKILL_RULES, C6_RULES, C7_RULES]
                .into_iter()
                .flatten()
        };
        for rule in all() {
            let script = rule.render();
            for name in [
                "ko.production.unknown",
                "ko.equip.server_race",
                "ko.reset_discount",
            ] {
                assert!(
                    !script.contains(&format!("-- {name}")),
                    "{} bakes {name}",
                    rule.name
                );
            }
        }
        let render = |name: &str| all().find(|rule| rule.name == name).unwrap().render();
        assert!(render("produce_item").contains("constant(\"ko.production.unknown\") == 1"));
        assert!(render("can_equip").contains("constant(\"ko.equip.server_race\") == 1"));
        assert!(render("skill_reset_price").contains("local discount = constant(\"ko.reset_discount\")"));
    }

    /// KOP-128: the client's money cells, the service result cells (MAP-422, MAP-749) and the exchange prompts, which
    /// only `ko_exchange` has; the seal service alone sets `unseal_state` (4), and the exchange tiers print 6713 to
    /// 6715.
    #[test]
    fn kop_128_item_service_defaults() {
        crate::profile::assert_written(
            &item_values(),
            r#"
            "iwn.trade.money_icon_item" = 900000000
            "iwn.loot.money_icon_item" = 900000000
            "iwn.services".familiar.result_cells = ["area_result"]
            "iwn.services".ko_exchange.prompts = { idle = "ko.text.6710", staged = "ko.text.6711", rolling = "ko.text.6712" }
            "#,
        );
        let values = item_values();
        let services = values["iwn.services"].as_table().unwrap();
        for (name, service) in services {
            assert_eq!(service.get("prompts").is_some(), name == "ko_exchange", "{name}");
        }
        let rows: toml::Table = toml::from_str(include_str!("../server/item_services.toml")).unwrap();
        for row in rows["row"].as_array().unwrap() {
            let key = row["key"].as_str().unwrap();
            let unseal = row.get("unseal_state").and_then(toml::Value::as_integer);
            assert_eq!(unseal, (key == "ko_seal").then_some(4), "{key}");
            if key == "ko_exchange" {
                let texts: Vec<_> = row["outcomes"]
                    .as_array()
                    .unwrap()
                    .iter()
                    .map(|outcome| {
                        (
                            outcome["id"].as_integer().unwrap(),
                            outcome["text"].as_str().unwrap(),
                        )
                    })
                    .collect();
                assert_eq!(
                    texts,
                    [(1, "ko.text.6715"), (2, "ko.text.6714"), (3, "ko.text.6713")]
                );
            }
        }
    }

    /// KOP-120 (ARCH-054): every rule the pinned engine marks client-side ships for client execution; since pin
    /// c64ad56d that includes the shared `can_equip` (ITM-040, IWN-012; Q-1580).
    #[test]
    fn kop_120_client_side_rules_ship_to_the_client_q_1580() {
        use crate::profile::rules::{C6_RULES, C7_RULES, ITEM_RULES, RULES, SKILL_RULES};
        for rule in [RULES, ITEM_RULES, SKILL_RULES, C6_RULES, C7_RULES]
            .into_iter()
            .flatten()
        {
            if let Some(signature) = cs_profile::rules::engine_rule(rule.name)
                && signature.client_side
            {
                assert_ne!(rule.role(), Role::Server, "{}", rule.name);
            }
        }
        let can_equip = ITEM_RULES.iter().find(|rule| rule.name == "can_equip").unwrap();
        assert!(cs_profile::rules::engine_rule("can_equip").unwrap().client_side);
        assert_eq!(can_equip.role(), Role::Both);
    }

    /// KOP-246 (51t §9): no `recommend` rule, so a recommendation does nothing; `recommend.cooldown` keeps the
    /// engine's 10 s.
    #[test]
    fn kop_246_no_recommend_rule() {
        assert!(
            crate::profile::rules::RULES
                .iter()
                .chain(crate::profile::rules::ITEM_RULES)
                .chain(crate::profile::rules::SKILL_RULES)
                .all(|rule| rule.name != "recommend")
        );
        let schema = cs_profile::engine::profile_schema().unwrap();
        let entry = schema.entry("recommend.cooldown").unwrap();
        assert_eq!(entry.default, cs_profile::ProfileValue::Float(10.0));
    }

    // Q-2021 (IWN-088): the seal service gets its own confirm box from nation 2's layout, and only it; the pinned
    // engine takes the keys exactly when the report does not hold them.
    #[test]
    fn q_2021_seal_confirms_in_its_own_box() {
        let mut values = values().unwrap();
        let services = values.remove("iwn.services").unwrap();
        let with = with_seal_confirm(&services).unwrap();
        assert_eq!(with["ko_seal"]["confirm_at"].as_str(), Some("window"));
        assert_eq!(with["ko_seal"]["confirm_layout_nation"].as_integer(), Some(2));
        let mut seal = with["ko_seal"].as_table().unwrap().clone();
        seal.remove("confirm_at");
        seal.remove("confirm_layout_nation");
        assert_eq!(Value::Table(seal), services["ko_seal"]);
        // Q-2167: the upgrade's box is on its window, from the window's own nation.
        assert_eq!(with["ko_upgrade"]["confirm_at"].as_str(), Some("window"));
        assert!(with["ko_upgrade"].get("confirm_layout_nation").is_none());
        let mut upgrade = with["ko_upgrade"].as_table().unwrap().clone();
        upgrade.remove("confirm_at");
        assert_eq!(Value::Table(upgrade), services["ko_upgrade"]);
        for (key, service) in with.as_table().unwrap() {
            if key != "ko_seal" && key != "ko_upgrade" {
                assert_eq!(service, &services[key.as_str()], "{key}");
            }
        }
        let declared = seal_confirm_declared().unwrap();
        assert_eq!(
            waiting().unwrap().contains_key("iwn.services.ko_seal.confirm_at"),
            !declared
        );
    }

    // Q-2506 (IWN-088, MAP-422): the seal service prints string 15112 for an empty secret, and only it; the pinned
    // engine takes the key exactly when the report does not hold it. A client without the string gets it empty
    // (MAP-499A).
    #[test]
    fn q_2506_seal_names_its_line_for_an_empty_secret() {
        let services = values().unwrap().remove("iwn.services").unwrap();
        let with = with_text_needed(&services).unwrap();
        assert_eq!(with["ko_seal"]["text_needed"].as_str(), Some("ko.text.15112"));
        let mut seal = with["ko_seal"].as_table().unwrap().clone();
        seal.remove("text_needed");
        assert_eq!(Value::Table(seal), services["ko_seal"]);
        for (key, service) in with.as_table().unwrap() {
            if key != "ko_seal" {
                assert!(service.get("text_needed").is_none(), "{key}");
                assert_eq!(service, &services[key.as_str()], "{key}");
            }
        }
        let declared = text_needed_declared().unwrap();
        assert_eq!(
            waiting()
                .unwrap()
                .contains_key("iwn.services.ko_seal.text_needed"),
            !declared
        );
    }

    // Q-2059 (IWN-002, MAP-403): the inventory's worn rows (areas 0 and 2) get `count_offset = "none"` and the bag
    // rows keep their counts; the pinned engine takes it exactly when the report does not hold it.
    #[test]
    fn q_2059_worn_cells_draw_no_count() {
        let rows = values().unwrap().remove("iwn.area_kinds").unwrap();
        let without = without_worn_counts(&rows).unwrap();
        let offsets: Vec<_> = without
            .as_array()
            .unwrap()
            .iter()
            .filter(|row| row["window"].as_str() == Some("inventory"))
            .map(|row| {
                (
                    row["kind"].as_integer().unwrap(),
                    row.get("area").and_then(Value::as_integer),
                    row.get("count_offset").cloned(),
                )
            })
            .collect();
        assert_eq!(
            offsets,
            [
                (1, Some(0), Some(Value::from("none"))),
                (2, Some(1), None),
                (17, Some(0), Some(Value::from("none"))),
                (17, Some(2), Some(Value::from("none"))),
                (18, Some(3), Some(Value::from(28))),
            ]
        );
        for (before, after) in rows.as_array().unwrap().iter().zip(without.as_array().unwrap()) {
            if before["window"].as_str() != Some("inventory") {
                assert_eq!(before, after);
            }
        }
        let declared = worn_counts_declared().unwrap();
        assert_eq!(
            waiting().unwrap().contains_key("iwn.area_kinds.count_offset"),
            !declared
        );
    }

    // Q-2022 (SKC-032): ko1534 sets the hot-key slot tooltip, held by the schema filter until the engine declares it.
    #[test]
    fn q_2022_hotkey_slots_carry_their_tooltip() {
        assert_eq!(
            values().unwrap()["hotkeys.slot_tooltip"].as_str(),
            Some("name_description")
        );
        let declared = cs_profile::engine::profile_schema()
            .unwrap()
            .entry("hotkeys.slot_tooltip")
            .is_some();
        assert_eq!(waiting().unwrap().contains_key("hotkeys.slot_tooltip"), !declared);
    }

    // Q-2019 (IWN-051): the extras row sits after the class rows (body line 4) and before body line 6, and is held
    // until the pinned engine's tooltip rows take it.
    #[test]
    fn q_2019_tooltip_extras_row_sits_before_body_line_6() {
        let mut values = values().unwrap();
        let lines = values.get_mut("tooltip.lines").unwrap().as_array_mut().unwrap();
        let count = lines.len();
        add_tooltip_extras(lines).unwrap();
        assert_eq!(lines.len(), count + 1);
        let at = lines
            .iter()
            .position(|line| line.get("extras").is_some())
            .unwrap();
        assert_eq!(lines[at]["extras"].as_bool(), Some(true));
        assert_eq!(lines[at].as_table().unwrap().len(), 1);
        assert_eq!(lines[at + 1]["part"].as_str(), Some("line6"));
        assert!(lines[at - 1]["when"].as_str().unwrap().starts_with("ko_class "));
        assert!(lines[..at].iter().all(|line| line.get("part").is_none()));
        let held = waiting().unwrap().contains_key("tooltip.lines.extras");
        assert_eq!(held, !tooltip_extras_declared().unwrap());
        if !held {
            let schema = cs_profile::engine::profile_schema().unwrap();
            schema
                .entry("tooltip.lines")
                .unwrap()
                .ty
                .from_toml(&lines.clone().into())
                .unwrap();
        }
    }
}
