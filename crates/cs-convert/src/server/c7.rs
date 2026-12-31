//! Familiar, stall, item-extra and fortune profile values from KOP-268–269, KOP-281–286 and KOP-310–318.

use super::{ServerReport, events, tables::write_source, zones::ZoneNumbering};
use crate::{
    asset::ValidatedAsset, plugin::FormatResult, profile::skill_tables::package_rows, writer::Package,
};
use cs_pack_core::{AssetKind, Role};
use std::collections::BTreeSet;
use toml::{Table, Value};

const STALLS: &str = r#"
[stall]
enabled = true
places = 12
title_max = 48
price_max = 999999999
range = 10
[mall]
enabled = false
"#;

const STALLS_WORLD: &str = r#"
[stall]
browsers_max = 1
close_when_empty = true
move_tolerance = 0.5
setup_timeout = 0
spacing = 0
advert_scope = "interest"
styles = [{ style = 0, board = 4 }, { style = 1, board = 8 }]
[mall]
deliver = "bag"
balance_max = 1000000000000
play_points = 0
play_minutes = 60
play_daily_max = 0
log_days = 0
"#;

const ITEM_EXTRAS: &str = r#"
[showcase]
delay = 4
[char_seal]
enabled = false
seal_items = [800111000]
sealed_items = [800112000]
result = 800112000
[fortune]
enabled = true
cards = 14
"#;

const ITEM_EXTRAS_WORLD: &str = r#"
[form_choice]
timeout = 300
[char_seal]
result_state = 0
cost = 0
min_level = 1
code_service = 3
[fortune]
per_day = 1
timeout = 600
cast_on_end = true
"#;

fn write_values(
    group: &str,
    role: Role,
    values: &Table,
    package: &mut Package,
    report: &mut ServerReport,
) -> FormatResult<()> {
    package.add(vec![ValidatedAsset::toml(
        &cs_profile::value_file(group),
        AssetKind::Profile,
        role,
        values,
    )?])?;
    report.value_groups.insert(group.into());
    Ok(())
}

fn forbidden_zones(numbering: &ZoneNumbering, national: Option<u16>) -> Value {
    (40..=45)
        .filter_map(|stock| numbering.resolve_converted(stock))
        // Q-2099: stock 111's zone is 640, or 1110 on a client without the 610–640 rows.
        .chain([480, numbering.resolve_converted(111).unwrap_or(640)])
        .chain(national)
        .collect::<BTreeSet<_>>()
        .into_iter()
        .map(|zone| Value::from(i64::from(zone)))
        .collect::<Vec<_>>()
        .into()
}

fn companions(show_values: bool, has_aim_skill: bool) -> Result<Table, toml::de::Error> {
    let mut values: Table = toml::from_str(include_str!("c7/companions_ui.toml"))?;
    values["fam"]["commands"]
        .as_table_mut()
        .expect("commands table")
        .insert("show_values".into(), show_values.into());
    if !has_aim_skill {
        values["fam"]["skills"]
            .as_table_mut()
            .expect("skills table")
            .remove("aim_at_target");
    }
    Ok(values)
}

fn stall_ui(package: &Package) -> FormatResult<Table> {
    let mut values: Table = toml::from_str(include_str!("c7/stalls_ui.toml"))?;
    let mut styles = Vec::new();
    for (style, (model, board, gap, cells)) in [
        ("misc/obj_counter.shape.glb", "stall_board", 20, 4),
        ("misc/obj_counter_g.shape.glb", "stall_board_wide", 15, 8),
    ]
    .into_iter()
    .enumerate()
    {
        let mut row = Table::from_iter([
            ("style".into(), (style as i64).into()),
            ("offset".into(), 0.8.into()),
            ("board".into(), board.into()),
            ("board_gap".into(), gap.into()),
            ("board_cells".into(), cells.into()),
        ]);
        if package.asset(&model.parse()?).is_some() {
            row.insert("model".into(), model.into());
        }
        styles.push(row);
    }
    values["mch"]["stall"]
        .as_table_mut()
        .expect("stall table")
        .insert("styles".into(), styles.into());
    Ok(values)
}

fn fortune_frames(package: &Package, stem: &str, count: u8) -> FormatResult<Vec<Value>> {
    let mut frames = Vec::new();
    for frame in 0..count {
        let id = format!("ui/cardimg/fx_taro_{stem}_{frame:04}.ktx2");
        if package.asset(&id.parse()?).is_some() {
            frames.push(id.into());
        }
    }
    Ok(frames)
}

fn extras_ui(package: &Package) -> FormatResult<Table> {
    let mut values: Table = toml::from_str(include_str!("c7/item_extras_ui.toml"))?;
    let mut loops = Vec::new();
    for (control, stem, count, start, repeat) in [
        ("img_spin", "center_spin", 19, 1.0, true),
        ("img_outline1", "outline01", 16, 1.0, false),
        ("img_outline2", "outline02", 17, 1.8, false),
    ] {
        let frames = fortune_frames(package, stem, count)?;
        if !frames.is_empty() {
            loops.push(Table::from_iter([
                ("control".into(), control.into()),
                ("frames".into(), frames.into()),
                ("start".into(), start.into()),
                ("rate".into(), 20.into()),
                ("repeat".into(), repeat.into()),
            ]));
        }
    }
    let fortune = values["ixc"]["fortune"].as_table_mut().expect("fortune table");
    fortune.insert("loops".into(), loops.into());
    let frames = fortune_frames(package, "final", 40)?;
    if !frames.is_empty() {
        fortune.insert(
            "final".into(),
            Table::from_iter([
                ("control".into(), "img_final".into()),
                ("frames".into(), frames.into()),
            ])
            .into(),
        );
    }
    let position = |control: usize, area: i64, index: usize| {
        Table::from_iter([
            ("control".into(), control.to_string().into()),
            (
                "pos".into(),
                Table::from_iter([
                    ("area".into(), area.into()),
                    ("index".into(), (index as i64).into()),
                ])
                .into(),
            ),
        ])
    };
    let worn = [0, 1, 2, 3, 4, 13, 5, 6, 7, 8, 9, 10, 11, 12];
    let places = worn
        .into_iter()
        .enumerate()
        .map(|(control, slot)| position(control, 0, slot))
        .chain((0..28).map(|slot| position(slot + 14, 1, slot)))
        .collect::<Vec<_>>();
    let counts = (0..28).map(|slot| position(slot, 1, slot)).collect::<Vec<_>>();
    values["ixc"]["cells"]
        .as_table_mut()
        .expect("cells table")
        .insert(
            "char_seal_info".into(),
            Table::from_iter([
                ("places".into(), places.into()),
                ("place_counts".into(), counts.into()),
            ])
            .into(),
        );
    if cs_profile::engine::profile_schema()?.entry(SINGLE_CELL).is_some() {
        add_single_cell(&mut values);
    }
    if let Ok(sound) = seal_sound(package)? {
        values["ixc"]["seal"]
            .as_table_mut()
            .expect("seal table")
            .insert("sound".into(), sound);
    }
    for tabs in PREVIEW_TABS {
        if package.asset(&tabs.parse()?).is_some() {
            values["ixc"]["preview"]
                .as_table_mut()
                .expect("preview table")
                .insert("tab_layout".into(), tabs.into());
            break;
        }
    }
    Ok(values)
}

/// MAP-831: the preview window's tab strip, the first of these the package holds: the later clients name
/// `ui/co_cos_p`, which wins where both are converted, and 1534 names `ui_us/co_cos_p_us`. The two have the same
/// control names.
const PREVIEW_TABS: [&str; 2] = ["ui/co_cos_p.cslayout", "ui_us/co_cos_p_us.cslayout"];

/// IXC-050 (Q-2010): the one control the seal information window draws a record's items into.
const SINGLE_CELL: &str = "ixc.seal.info.single_cell";

/// IXC-050 (Q-2010): the stock 1534 client draws every item of a sealed record into its ninth item slot, area `9`,
/// each replacing the one before, so only the record's last item shows there.
fn add_single_cell(values: &mut Table) {
    values["ixc"]["seal"]["info"]
        .as_table_mut()
        .expect("seal info table")
        .insert("single_cell".into(), "9".into());
}

/// Q-2010: the single cell's value while the pinned engine does not declare the key yet (written once it does).
fn held_single_cell(schema: &cs_profile::ProfileSchema) -> Option<super::ValueSource> {
    schema.entry(SINGLE_CELL).is_none().then(|| super::ValueSource {
        value: "9".into(),
        source: "IXC-050 (Q-2010): the stock 1534 seal information window's single item cell",
    })
}

/// MAP-846: the stock sound row the seal plays after a successful seal.
const SEAL_SOUND_ROW: i64 = 2000;

/// MAP-846: `ixc.seal.sound` is an optional asset ID, so the stock sound row 2000 resolves to the asset of its
/// converted `sound` row. `Err` names why it cannot (no sound table, no row 2000, or a row without an asset).
fn seal_sound(package: &Package) -> FormatResult<Result<Value, String>> {
    let rows = package_rows(package, "sound")?;
    if rows.is_empty() {
        return Ok(Err("no sound table was converted".into()));
    }
    let Some(mut row) = rows
        .into_iter()
        .find(|row| row.get("id").and_then(Value::as_integer) == Some(SEAL_SOUND_ROW))
    else {
        return Ok(Err(format!("sound row {SEAL_SOUND_ROW} is absent")));
    };
    Ok(row
        .remove("asset")
        .ok_or_else(|| format!("sound row {SEAL_SOUND_ROW} has no converted asset")))
}

/// MAP-846: report `ixc.seal.sound` left unset, naming the stock row, rather than inventing an asset.
fn report_seal_sound(package: &Package, report: &mut ServerReport) -> FormatResult<()> {
    if let Err(reason) = seal_sound(package)? {
        report.find(
            super::Severity::Warning,
            std::path::Path::new(crate::cli::sound_table::STOCK),
            0,
            None,
            format!("MAP-846: ixc.seal.sound is not written: {reason}"),
        );
    }
    Ok(())
}

fn check_layout_ids(
    values: &Table,
    prefix: &str,
    mapping: &str,
    package: &Package,
    report: &mut ServerReport,
) -> FormatResult<()> {
    use cs_formats::layout::{read, registry};

    let Some(registry) = package.asset(&registry::ASSET_ID.parse()?) else {
        return Ok(());
    };
    let registry = registry::read(&registry.bytes)?;
    let Some(windows) = values[prefix].get("windows").and_then(Value::as_table) else {
        return Ok(());
    };
    for (name, window) in windows {
        let ids = window.get("ids").and_then(Value::as_table);
        let extra = if prefix == "ixc" {
            extra_control_paths(&values["ixc"], name, ids)
        } else {
            Vec::new()
        };
        let layouts = registry.get(name).and_then(|window| window.layout.as_ref());
        let paths: BTreeSet<_> = [1, 2]
            .into_iter()
            .filter_map(|nation| layouts.and_then(|layout| layout.for_nation(nation)))
            .chain(
                (prefix == "ixc" && name == "preview_tabs")
                    .then(|| values["ixc"]["preview"].get("tab_layout").and_then(Value::as_str))
                    .flatten(),
            )
            .collect();
        for path in paths {
            let Some(asset) = package.asset(&path.parse()?) else {
                continue;
            };
            let root = read(&asset.bytes)?.root;
            for (id, target) in ids.into_iter().flatten() {
                if let Some(target) = target.as_str()
                    && !target.is_empty()
                    && !has_control_path(&root, target)
                {
                    report.find(
                        super::Severity::Warning,
                        std::path::Path::new(path),
                        0,
                        None,
                        format!("{mapping}: control {id} unresolved"),
                    );
                }
            }
            for control in &extra {
                if !has_control_path(&root, control) {
                    report.find(
                        super::Severity::Warning,
                        std::path::Path::new(path),
                        0,
                        None,
                        format!("{mapping}: control {control} unresolved"),
                    );
                }
            }
        }
    }
    Ok(())
}

fn extra_control_paths(ixc: &Value, name: &str, ids: Option<&Table>) -> Vec<String> {
    match name {
        "preview_tabs" => vec![ixc["preview"]["tab_marker"].as_str().expect("tab marker").into()],
        "showcase" => ixc["showcase"]["name_controls"]
            .as_array()
            .expect("name controls")
            .iter()
            .filter_map(Value::as_str)
            .map(str::to_owned)
            .collect(),
        "preview" => {
            let labels = ixc["preview"]["subtab_label_controls"]
                .as_array()
                .expect("subtab labels");
            ids.into_iter()
                .flatten()
                .filter(|(key, _)| key.starts_with("btn_subtab_"))
                .flat_map(|(_, id)| {
                    labels
                        .iter()
                        .filter_map(Value::as_str)
                        .map(move |label| format!("{}/{label}", id.as_str().expect("subtab ID")))
                })
                .collect()
        }
        _ => Vec::new(),
    }
}

fn has_control_path(node: &cs_formats::layout::LayoutNode, path: &str) -> bool {
    node.find_path(path.split('/')).is_some()
        || node.children.iter().any(|child| has_control_path(child, path))
}

// Q-988 reserves this range for authored events in MAP-row order.
const FORTUNE_EVENT: u32 = 4_000_000_000;

fn open_event(id: u32, window: &str) -> cs_formats::events::Event {
    cs_formats::events::Event {
        id,
        conditions: vec![],
        actions: vec![Table::from_iter([
            ("op".into(), "open".into()),
            ("window".into(), window.into()),
            ("arg".into(), 0.into()),
        ])],
        otherwise: None,
    }
}

pub(super) fn bind_fortune_npcs(
    data: &super::ServerData,
    package: &mut Package,
    report: &mut ServerReport,
) -> FormatResult<()> {
    let mut rows = package_rows(package, "npc_combat")?;
    let mut count = 0;
    for &id in &data.fortune_npcs {
        let template_id = converted_npc_template(id);
        let Some(template) = rows
            .iter_mut()
            .find(|row| row["id"].as_integer() == Some(i64::from(template_id)))
        else {
            report.find(
                super::Severity::Warning,
                std::path::Path::new("tables/npc_combat.toml"),
                0,
                None,
                format!("MAP-840: NPC template {id} absent"),
            );
            continue;
        };
        template.insert("talk".into(), "event".into());
        template.insert("talk_arg".into(), FORTUNE_EVENT.into());
        count += 1;
    }
    report.c7_rows.insert("fortune", count);
    if count == 0 {
        return Ok(());
    }
    let global = cs_formats::events::GLOBAL_ID;
    let source = package
        .asset(&global.parse()?)
        .ok_or("global event set missing")?;
    let mut event_set = cs_formats::events::EventSet::from_slice(&source.bytes)?;
    event_set.events.push(open_event(FORTUNE_EVENT, "fortune"));
    package.replace(ValidatedAsset::new(events::asset(global, event_set.events)?)?)?;
    package.replace(ValidatedAsset::toml(
        "tables/npc_combat.toml",
        AssetKind::Table,
        Role::Server,
        &Table::from_iter([("row".into(), rows.into())]),
    )?)
}

fn converted_npc_template(id: u32) -> u32 {
    // MAP-250 gives stock NPCs a distinct converted range from monsters.
    let offset = super::templates::NPC_TEMPLATE_OFFSET;
    if id < offset { id + offset } else { id }
}

fn item_extras_world(preview_npcs: &BTreeSet<u32>) -> Result<Table, toml::de::Error> {
    let mut values: Table = toml::from_str(ITEM_EXTRAS_WORLD)?;
    if !preview_npcs.is_empty() {
        let npcs: BTreeSet<_> = preview_npcs.iter().copied().map(converted_npc_template).collect();
        values.insert(
            "preview".into(),
            Table::from_iter([(
                "npcs".into(),
                npcs.into_iter().map(Value::from).collect::<Vec<_>>().into(),
            )])
            .into(),
        );
    }
    Ok(values)
}

pub(super) fn write(
    numbering: &ZoneNumbering,
    national: Option<u16>,
    preview_npcs: &BTreeSet<u32>,
    report: &mut ServerReport,
    package: &mut Package,
) -> FormatResult<()> {
    let mut world: Table = toml::from_str(STALLS_WORLD)?;
    world["stall"]
        .as_table_mut()
        .expect("stall table")
        .insert("forbidden_zones".into(), forbidden_zones(numbering, national));
    write_values("stalls_world", Role::Server, &world, package, report)?;
    for (group, role, source) in [
        ("stalls", Role::Both, STALLS),
        ("item_extras", Role::Both, ITEM_EXTRAS),
    ] {
        write_values(group, role, &toml::from_str(source)?, package, report)?;
    }
    write_values(
        "item_extras_world",
        Role::Server,
        &item_extras_world(preview_npcs)?,
        package,
        report,
    )?;
    let width = crate::profile::item_values::tooltip_extras_declared()?;
    let mut extras = extras_ui(package)?;
    width_formats(&mut extras, &["ixc.seal.progress_format"], width, report);
    for (group, prefix, mapping, profile) in [
        ("stalls_ui", "mch", "MAP-780", stall_ui(package)?),
        ("item_extras_ui", "ixc", "MAP-832", extras),
    ] {
        check_layout_ids(&profile, prefix, mapping, package, report)?;
        write_values(group, Role::Client, &profile, package, report)?;
    }
    report_seal_sound(package, report)?;
    if let Some(held) = held_single_cell(&cs_profile::engine::profile_schema()?) {
        report.missing_profile_keys.insert(SINGLE_CELL.into(), held);
    }
    if report.familiars_enabled {
        let has_aim_skill = package_rows(package, "skills")?
            .iter()
            .any(|row| row["id"].as_integer() == Some(301021));
        if !has_aim_skill {
            report.tables_waiting.insert(
                "fam.skills.aim_at_target",
                "MAP-747: aim override skill was not converted",
            );
        }
        let mut profile = companions(report.stock_command_window, has_aim_skill)?;
        // KOP-268 (Q-2602): the locked skill's icon, where the package has the picture.
        if let Some(Value::Table(skills)) = profile.get_mut("fam").and_then(|fam| fam.get_mut("skills"))
            && let Some(Value::String(icon)) = skills.get("locked_icon")
            && package.asset(&icon.parse()?).is_none()
        {
            skills.remove("locked_icon");
        }
        width_formats(
            &mut profile,
            &["fam.tooltip.progress_format", "fam.tooltip.satiety_format"],
            width,
            report,
        );
        check_layout_ids(&profile, "fam", "MAP-742", package, report)?;
        write_values("companions_ui", Role::Client, &profile, package, report)?;
    }
    write_source("mall_offers", Role::Server, vec![], package, report)?;
    report.c7_rows.insert("mall_offers", 0);
    for &table in crate::profile::c7_tables::TABLES {
        report.c7_rows.insert(table, package_rows(package, table)?.len());
    }
    Ok(())
}

/// MAP-844 (Q-2019): the stock `%2.f` pads the seal and familiar progress to two characters, STR-010's `{x:W.N}`.
/// The width form comes in the same engine change as IWN-051's `extras` row, so until the pinned engine's tooltip
/// rows take `extras` the formats stay `{value:.0}` and the report lists them.
const WIDTH_FORMAT: &str = "{value:2.0}";

fn width_formats(profile: &mut Table, keys: &[&str], declared: bool, report: &mut ServerReport) {
    for &key in keys {
        if declared {
            let (path, name) = key.rsplit_once('.').expect("dotted key");
            let mut table = &mut *profile;
            for part in path.split('.') {
                table = table[part].as_table_mut().expect("format table");
            }
            table.insert(name.into(), WIDTH_FORMAT.into());
        } else {
            report.missing_profile_keys.insert(
                key.into(),
                super::ValueSource {
                    value: WIDTH_FORMAT.into(),
                    source: "MAP-844 (Q-2019): the stock %2.f, two characters wide",
                },
            );
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn c7_profiles_match_the_pinned_schema() {
        fn check(schema: &cs_profile::ProfileSchema, group: &str, prefix: &str, values: &Table) {
            for (key, value) in values {
                let name = if prefix.is_empty() {
                    key.clone()
                } else {
                    format!("{prefix}.{key}")
                };
                if let Some(entry) = schema.entry(&name) {
                    assert_eq!(entry.group(), group, "{name}");
                    entry
                        .ty
                        .from_toml(value)
                        .unwrap_or_else(|error| panic!("{name}: {error}"));
                } else {
                    check(
                        schema,
                        group,
                        &name,
                        value
                            .as_table()
                            .unwrap_or_else(|| panic!("unknown profile key {name}")),
                    );
                }
            }
        }

        let schema = cs_profile::engine::profile_schema().unwrap();
        let package = Package::default();
        for (group, profile) in [
            ("stalls", toml::from_str(STALLS).unwrap()),
            ("stalls_world", toml::from_str(STALLS_WORLD).unwrap()),
            ("item_extras", toml::from_str(ITEM_EXTRAS).unwrap()),
            (
                "item_extras_world",
                item_extras_world(&BTreeSet::from([42])).unwrap(),
            ),
            ("stalls_ui", stall_ui(&package).unwrap()),
            ("item_extras_ui", extras_ui(&package).unwrap()),
            ("companions_ui", companions(false, true).unwrap()),
        ] {
            check(&schema, group, "", &profile);
        }
    }

    // IXC-050 (Q-2010): the seal information window's single cell is area 9, written only once the engine declares it.
    #[test]
    fn q_2010_seal_information_single_cell_is_area_9() {
        let schema = cs_profile::engine::profile_schema().unwrap();
        let declared = schema.entry(SINGLE_CELL).is_some();
        let profile = extras_ui(&Package::default()).unwrap();
        let written = profile["ixc"]["seal"]["info"].get("single_cell");
        assert_eq!(written.and_then(Value::as_str), declared.then_some("9"));
        let mut values = profile.clone();
        add_single_cell(&mut values);
        assert_eq!(values["ixc"]["seal"]["info"]["single_cell"].as_str(), Some("9"));
        assert_eq!(
            held_single_cell(&schema).map(|held| held.value),
            (!declared).then(|| Value::from("9"))
        );
    }

    // TST-044 (Q-1276): MAP-832's char_seal keys are unqualified canonical ids.
    #[test]
    fn map_832_char_seal_keys_are_unqualified_canonical_ids() {
        let profile = extras_ui(&Package::default()).unwrap();
        let ids = profile["ixc"]["windows"]["char_seal"]["ids"].as_table().unwrap();
        // Q-1276: HUD-008 applies unqualified keys inside both `base_pick` and `base_release`.
        for key in [
            "btn_slot_0",
            "btn_slot_1",
            "btn_slot_2",
            "btn_cancel",
            "base_pick",
        ] {
            assert!(ids.contains_key(key), "{key}");
        }
        assert!(
            ids.keys()
                .all(|key| !key.starts_with("base_chr_select") && !key.starts_with("base_release"))
        );
        assert_eq!(ids["btn_slot_0"].as_str(), Some("btn_1"));
        // Q-2427: the fourth slot is the later layout's only, which names it (MAP-198F); naming it here would make
        // it required in a layout without it.
        assert!(!ids.contains_key("btn_slot_3"));
        assert_eq!(ids["btn_cancel"].as_str(), Some("btn_cancle"));
        assert_eq!(ids["base_pick"].as_str(), Some("base_chr_select"));
    }

    #[test]
    fn map_751_familiar_colours_only_override_when_needed() {
        let profile = companions(false, true).unwrap();
        let lines = &profile["fam"]["lines"];
        assert_eq!(lines["hp_lost"].as_str(), Some("ko.text.14002"));
        assert_eq!(lines["mp_spent"]["colour"].as_integer(), Some(0xffff0000));
        assert_eq!(lines["healed"]["colour"].as_integer(), Some(0xffffffff));
        assert_eq!(lines["fed"].as_str(), Some("ko.text.14019"));
    }

    // TST-044 (Q-1373): the familiar state page's four texts and the bar's counts use the `drop` effect.
    #[test]
    fn kop_268_familiar_text_effects_q_1373() {
        let profile = companions(false, true).unwrap();
        assert_eq!(profile["fam"]["bar"]["count_effect"].as_str(), Some("drop"));
        let effects = profile["fam"]["state"]["text_effects"].as_array().unwrap();
        assert_eq!(effects.len(), 1);
        assert_eq!(effects[0]["effect"].as_str(), Some("drop"));
        let controls: Vec<_> = effects[0]["controls"]
            .as_array()
            .unwrap()
            .iter()
            .filter_map(Value::as_str)
            .collect();
        assert_eq!(controls, ["txt_progress", "txt_hp", "txt_mp", "txt_satiety"]);
        let schema = cs_profile::engine::profile_schema().unwrap();
        for (key, value) in [
            ("fam.bar.count_effect", &profile["fam"]["bar"]["count_effect"]),
            ("fam.state.text_effects", &profile["fam"]["state"]["text_effects"]),
        ] {
            schema.entry(key).unwrap().ty.from_toml(value).unwrap();
        }
    }

    #[test]
    fn map_753_commands_keep_order_and_dismiss() {
        let profile = companions(true, true).unwrap();
        let commands = &profile["fam"]["commands"];
        let list = commands["list"].as_array().unwrap();
        assert_eq!(list.len(), 7);
        assert_eq!(list[0]["stance"].as_str(), Some("hide"));
        assert_eq!(list[6]["command"].as_str(), Some("dismiss"));
        assert_eq!(list[6]["label"].as_str(), Some("ko.text.9206"));
        assert_eq!(commands["show_values"].as_bool(), Some(true));
    }

    #[test]
    fn map_784_stall_styles_and_converted_zones() {
        let world: Table = toml::from_str(STALLS_WORLD).unwrap();
        assert_eq!(world["stall"]["styles"][1]["board"].as_integer(), Some(8));
        let numbering = ZoneNumbering::new([400, 430, 460]);
        assert_eq!(
            forbidden_zones(&numbering, Some(620)),
            Value::Array([400, 430, 480, 620, 640].map(Value::from).to_vec())
        );
    }

    #[test]
    fn map_742_qualified_bar_slots_are_distinct() {
        let profile = companions(false, true).unwrap();
        let ids = &profile["fam"]["windows"]["familiar_bar"]["ids"];
        assert_eq!(
            ids["group_layout_0/area_slot_0"].as_str(),
            Some("Hotkey_Vertical/0")
        );
        assert_eq!(
            ids["group_layout_1/area_slot_0"].as_str(),
            Some("HotKey_Horizontal/10")
        );
    }

    #[test]
    fn map_747_client_aim_override_requires_a_converted_skill() {
        let with_skill = companions(false, true).unwrap();
        let without_skill = companions(false, false).unwrap();
        assert_eq!(
            with_skill["fam"]["skills"]["aim_at_target"][0].as_integer(),
            Some(301021)
        );
        assert!(without_skill["fam"]["skills"].get("aim_at_target").is_none());
    }

    #[test]
    fn map_750_six_familiar_events_are_enabled() {
        let profile = companions(false, true).unwrap();
        let events = profile["fam"]["helper"]["events"].as_array().unwrap();
        assert_eq!(events.len(), 6);
        assert_eq!(events[5].as_str(), Some("familiar_idle"));
    }

    // MAP-787 (Q-1620): the written browse failures, with the silent `text = ""` row, read back through the pinned
    // loader, which since 9d022b39 takes `""` there as it does in `refusals` and `add_failures` (2J).
    #[test]
    fn map_787_silent_browse_failure_reads_back_q_1620() {
        let written = stall_ui(&Package::default()).unwrap();
        // The refusal and add-failure rows use item conditions over the converted item columns, which this
        // fixture has not.
        let mut stall = Table::new();
        for key in ["browse_failures", "silent_codes"] {
            stall.insert(key.into(), written["mch"]["stall"][key].clone());
        }
        let kept = Table::from_iter([(
            "mch".into(),
            Value::Table(Table::from_iter([("stall".into(), Value::Table(stall))])),
        )]);
        let file = cs_profile::value_file("stalls_ui");
        let profile = crate::profile::load_written(
            &["stalls_ui"],
            &[(file, toml::to_string(&kept).unwrap().into_bytes())],
        );
        assert!(crate::profile::is_written(&profile, "mch.stall.browse_failures"));
        let Some(cs_profile::ProfileValue::List(rows)) = profile.get("mch.stall.browse_failures") else {
            panic!("mch.stall.browse_failures should be a list");
        };
        let text = |index: usize| match &rows[index] {
            cs_profile::ProfileValue::Record(row) => row.get("text").cloned(),
            other => panic!("row {index} should be a record: {other:?}"),
        };
        assert_eq!(rows.len(), 2);
        assert_eq!(
            text(0),
            Some(cs_profile::ProfileValue::Str("items.stall.busy_browse".into()))
        );
        assert_eq!(text(1), Some(cs_profile::ProfileValue::Str(String::new())));
    }

    #[test]
    fn map_782_and_783_stall_control_remaps_and_cells() {
        let profile = stall_ui(&Package::default()).unwrap();
        assert_eq!(
            profile["mch"]["windows"]["mall"]["ids"]["text_balance"].as_str(),
            Some("")
        );
        assert_eq!(
            profile["mch"]["cells"]["stall_setup"]["stall"][11].as_str(),
            Some("at11")
        );
        assert_eq!(
            profile["mch"]["cells"]["stall_board_wide"]["board"][7].as_str(),
            Some("7")
        );
    }

    // KOP-040 keys, MAP-785 (Q-1194): the stall board's visibility sphere, read back through
    // the pinned loader.
    #[test]
    fn map_785_stall_board_view_sphere_reads_back_q_1194() {
        let written = stall_ui(&Package::default()).unwrap();
        // The other written rows use item conditions over the converted item columns, which this fixture has not.
        let mut stall = Table::new();
        for key in ["view_height", "view_radius", "view_margin"] {
            stall.insert(key.into(), written["mch"]["stall"][key].clone());
        }
        let kept = Table::from_iter([(
            "mch".into(),
            Value::Table(Table::from_iter([("stall".into(), Value::Table(stall))])),
        )]);
        let file = cs_profile::value_file("stalls_ui");
        let profile = crate::profile::load_written(
            &["stalls_ui"],
            &[(file, toml::to_string(&kept).unwrap().into_bytes())],
        );
        assert_eq!(profile.float("mch.stall.view_height"), Some(1.8));
        assert_eq!(profile.float("mch.stall.view_radius"), Some(3.0));
        assert_eq!(profile.float("mch.stall.view_margin"), Some(2.0));
    }

    #[test]
    fn map_785_787_788_791_stall_and_mall_policies() {
        let profile = stall_ui(&Package::default()).unwrap();
        let merchant = &profile["mch"];
        assert_eq!(merchant["stall"]["board_when"].as_str(), Some("!gm"));
        assert_eq!(merchant["stall"]["add_failures"][1]["box"].as_bool(), Some(true));
        assert_eq!(merchant["stall"]["add_failures"][2]["text"].as_str(), Some(""));
        assert_eq!(merchant["stall"]["browse_failures"][1]["text"].as_str(), Some(""));
        assert_eq!(
            merchant["stall"]["refused_windows"][1]["window"].as_str(),
            Some("mail")
        );
        assert_eq!(
            merchant["mall"]["box_codes"]["no_space"].as_str(),
            Some("ko.mall.no_space")
        );
    }

    /// MAP-831: the tab strip's layout is the later clients' `ui/co_cos_p` where the package holds it, else 1534's
    /// `ui_us/co_cos_p_us`, and neither without its file.
    #[test]
    fn map_831_the_preview_tab_strip_s_layout() {
        let with = |files: &[&str]| {
            let mut package = Package::default();
            let layout = "format = 1\ndesign_size = [1024, 768]\n\n[root]\nkind = \"window\"\nid = \"root\"\n\
                          rect = [0, 0, 744, 48]\n";
            package
                .add(
                    files
                        .iter()
                        .map(|id| {
                            crate::asset::ValidatedAsset::new(crate::asset::Asset {
                                id: id.parse().unwrap(),
                                kind: cs_pack_core::AssetKind::Layout,
                                role: cs_pack_core::Role::Client,
                                bytes: layout.as_bytes().to_vec(),
                            })
                            .unwrap()
                        })
                        .collect(),
                )
                .unwrap();
            let values = extras_ui(&package).unwrap();
            values["ixc"]["preview"]
                .get("tab_layout")
                .and_then(Value::as_str)
                .map(str::to_owned)
        };
        let [later, stock] = PREVIEW_TABS;
        assert_eq!(with(&[later]).as_deref(), Some(later));
        assert_eq!(with(&[stock]).as_deref(), Some(stock));
        assert_eq!(with(&[stock, later]).as_deref(), Some(later));
        assert_eq!(with(&[]), None);
    }

    #[test]
    fn map_832_auxiliary_preview_and_showcase_paths_are_checked() {
        let values = extras_ui(&Package::default()).unwrap();
        let ixc = &values["ixc"];
        let ids = ixc["windows"]["preview"]["ids"].as_table();
        let paths = extra_control_paths(ixc, "preview", ids);
        assert_eq!(paths.len(), 32);
        assert!(paths.contains(&"btn_subtab7/img_3/string".into()));
        assert_eq!(extra_control_paths(ixc, "preview_tabs", None), ["img_temp"]);
        assert_eq!(
            extra_control_paths(ixc, "showcase", None),
            ["str_text_background", "str_text"]
        );
    }

    #[test]
    fn map_832_833_837_839_845_846_item_extras_bindings() {
        let profile = extras_ui(&Package::default()).unwrap();
        let extras = &profile["ixc"];
        assert_eq!(
            extras["windows"]["form_choice"]["ids"]["list_form"].as_str(),
            Some("list_monster")
        );
        assert_eq!(extras["cells"]["preview"]["entries"][5].as_str(), Some("5"));
        assert_eq!(extras["preview"]["store_action"]["arg"].as_str(), Some("mall"));
        assert_eq!(extras["fortune"]["cycle"].as_integer(), Some(10));
        assert_eq!(extras["form"]["confirm"].as_str(), Some("ko.text.10352"));
        assert_eq!(extras["seal"]["info_interval"].as_integer(), Some(3));
    }

    #[test]
    fn map_854_omits_preview_when_no_npcs_are_configured() {
        assert!(
            !item_extras_world(&BTreeSet::new())
                .unwrap()
                .contains_key("preview")
        );
    }

    #[test]
    fn map_854_writes_converted_preview_templates() {
        let profile = item_extras_world(&BTreeSet::from([42, 100_042, 100_043])).unwrap();
        assert_eq!(profile["preview"]["npcs"], Value::from(vec![100_042, 100_043]));
    }

    // Q-2019 (MAP-844): the seal and familiar progress formats take the stock two-character width once the pinned
    // engine's tooltip rows take IWN-051's extras row; until then they stay `{value:.0}` and are reported.
    #[test]
    fn q_2019_progress_formats_are_two_characters_wide() {
        use crate::server::{NpcHostility, ServerData};
        use ko_formats::server_export::ServerExport;

        let data = ServerData::new(
            Default::default(),
            ServerExport {
                manifest: Default::default(),
                tables: Default::default(),
                maps: Vec::new(),
                quests: Vec::new(),
                unknown_files: Vec::new(),
                accepted_not_read: Default::default(),
                backup: None,
                findings: Vec::new(),
            },
            NpcHostility::Literal,
        );
        let keys = ["fam.tooltip.progress_format", "fam.tooltip.satiety_format"];
        for declared in [true, false] {
            let mut report = data.report();
            let mut seal = extras_ui(&Package::default()).unwrap();
            let mut familiar = companions(false, true).unwrap();
            width_formats(&mut seal, &["ixc.seal.progress_format"], declared, &mut report);
            width_formats(&mut familiar, &keys, declared, &mut report);
            let expected = if declared { "{value:2.0}" } else { "{value:.0}" };
            assert_eq!(seal["ixc"]["seal"]["progress_format"].as_str(), Some(expected));
            for key in ["progress_format", "satiety_format"] {
                assert_eq!(familiar["fam"]["tooltip"][key].as_str(), Some(expected));
            }
            let held: Vec<_> = report.missing_profile_keys.keys().map(String::as_str).collect();
            if declared {
                assert!(held.is_empty());
            } else {
                assert_eq!(
                    held,
                    [
                        "fam.tooltip.progress_format",
                        "fam.tooltip.satiety_format",
                        "ixc.seal.progress_format"
                    ]
                );
                assert!(
                    report
                        .missing_profile_keys
                        .values()
                        .all(|held| held.value.as_str() == Some("{value:2.0}"))
                );
            }
        }
    }

    #[test]
    fn map_840_only_fortune_binds_npc_talk() {
        use crate::server::{NpcHostility, ServerData};
        use ko_formats::server_export::ServerExport;

        let mut data = ServerData::new(
            Default::default(),
            ServerExport {
                manifest: Default::default(),
                tables: Default::default(),
                maps: Vec::new(),
                quests: Vec::new(),
                unknown_files: Vec::new(),
                accepted_not_read: Default::default(),
                backup: None,
                findings: Vec::new(),
            },
            NpcHostility::Literal,
        );
        data.fortune_npcs = BTreeSet::from([42]);
        let offset = super::super::templates::NPC_TEMPLATE_OFFSET;
        let templates = [42, 43].map(|id| {
            Table::from_iter([
                ("id".into(), (offset + id).into()),
                ("talk".into(), "none".into()),
            ])
        });
        let global = cs_formats::events::GLOBAL_ID;
        let mut package = Package::default();
        package
            .add(vec![
                ValidatedAsset::new(events::asset(global, vec![open_event(123, "fortune")]).unwrap())
                    .unwrap(),
                ValidatedAsset::toml(
                    "tables/npc_combat.toml",
                    AssetKind::Table,
                    Role::Server,
                    &Table::from_iter([("row".into(), Vec::from(templates).into())]),
                )
                .unwrap(),
            ])
            .unwrap();

        let mut report = data.report();
        bind_fortune_npcs(&data, &mut package, &mut report).unwrap();
        let rows = package_rows(&package, "npc_combat").unwrap();
        assert_eq!(rows[0]["talk"].as_str(), Some("event"));
        assert_eq!(rows[0]["talk_arg"].as_integer(), Some(4_000_000_000));
        assert_eq!(rows[1]["talk"].as_str(), Some("none"));
        assert!(rows[1].get("talk_arg").is_none());
        let global = package.asset(&global.parse().unwrap()).unwrap();
        let set = cs_formats::events::EventSet::from_slice(&global.bytes).unwrap();
        assert_eq!(
            set.events.iter().map(|event| event.id).collect::<Vec<_>>(),
            [123, 4_000_000_000]
        );
        let event = &set.events[1];
        assert_eq!(event.actions.len(), 1);
        assert_eq!(event.actions[0]["op"].as_str(), Some("open"));
        assert_eq!(event.actions[0]["window"].as_str(), Some("fortune"));
        assert_eq!(event.actions[0]["arg"].as_integer(), Some(0));
    }

    #[test]
    fn map_841_showcase_timing() {
        let shared: Table = toml::from_str(ITEM_EXTRAS).unwrap();
        let ui: Table = toml::from_str(include_str!("c7/item_extras_ui.toml")).unwrap();
        assert_eq!(shared["showcase"]["delay"].as_integer(), Some(4));
        assert_eq!(ui["ixc"]["showcase"]["hold"].as_float(), Some(3.04));
    }

    // TST-044 (Q-1190): MAP-837's preview starts at the stock 40 degrees, mirrored, and passes the schema.
    #[test]
    fn map_837_preview_start_angle_is_mirrored() {
        let ui: Table = toml::from_str(include_str!("c7/item_extras_ui.toml")).unwrap();
        let angle = &ui["ixc"]["preview"]["start_angle"];
        assert_eq!(angle.as_integer(), Some(-40));
        let schema = cs_profile::engine::profile_schema().unwrap();
        schema
            .entry("ixc.preview.start_angle")
            .unwrap()
            .ty
            .from_toml(angle)
            .unwrap();
    }

    /// `values` with every key flattened to its dotted name.
    fn flat(prefix: &str, values: &Table, out: &mut std::collections::BTreeMap<String, Value>) {
        for (key, value) in values {
            let name = if prefix.is_empty() {
                key.clone()
            } else {
                format!("{prefix}.{key}")
            };
            match value {
                Value::Table(table) => flat(&name, table, out),
                other => {
                    out.insert(name, other.clone());
                }
            }
        }
    }

    // MAP-787, MAP-788, MAP-791 (51v §2.2, §2.3, §3.1) and MAP-805: the stall refusals, failures, blocking windows,
    // colours and timings, the mall's blocking windows and boxes, and the stall switch, as written.
    #[test]
    fn map_787_788_791_805_stall_and_mall_values() {
        let ui = stall_ui(&Package::default()).unwrap();
        let mut values = std::collections::BTreeMap::new();
        flat("", &ui, &mut values);
        let value = |key: &str| values.get(key).unwrap_or_else(|| panic!("{key}")).clone();
        let rows = |key: &str| -> Vec<Table> {
            value(key)
                .as_array()
                .unwrap()
                .iter()
                .map(|row| row.as_table().unwrap().clone())
                .collect()
        };
        let row = |source: &str| -> Table { toml::from_str(source).unwrap() };
        // MAP-787.
        assert_eq!(
            rows("mch.stall.refusals"),
            [row("when = 'ko_race = 20'\ntext = ''")]
        );
        assert_eq!(
            rows("mch.stall.add_failures"),
            [
                row(
                    "code = 'not_allowed'\nwhen = 'state = 4'\ntext = 'items.stall.sealed'\ncolour = 0xff9b9bff"
                ),
                row("code = 'not_allowed'\ntext = 'items.stall.cannot'\nbox = true"),
                row("text = ''"),
            ]
        );
        let browse = rows("mch.stall.browse_failures");
        assert_eq!(
            browse[0],
            row("code = 'busy'\ntext = 'items.stall.busy_browse'\nbox = true")
        );
        // Q-1620: the silent row is `text = ""`, which the pinned schema accepts since 9d022b39.
        assert_eq!(browse[1], row("text = ''"));
        assert_eq!(
            value("mch.stall.silent_codes"),
            vec!["requirements", "not_allowed", "unavailable"].into()
        );
        // MAP-788.
        assert_eq!(
            rows("mch.stall.blocked_by"),
            [row(
                "window = 'room'\ntext = 'ko.stall.room'\ncolour = 0xffffff00"
            )]
        );
        assert_eq!(
            rows("mch.stall.refused_windows"),
            [
                row("window = 'room_create'\ntext = 'ko.stall.room'\ncolour = 0xffffff00"),
                row("window = 'mail'\ntext = ''"),
            ]
        );
        for (key, expected) in [
            ("mch.notice_colour", 0xFFFF_3B3B),
            ("mch.stall.notice_colour", 0xFFFF_6600),
            ("mch.stall.price_digits", 9),
            ("mch.stall.advert_interval", 180),
            ("mch.stall.browse_idle", 60),
        ] {
            assert_eq!(value(key).as_integer(), Some(expected), "{key}");
        }
        // MAP-791: no confirm in menus (the task-bar rows carry it).
        assert!(!values.contains_key("mch.mall.confirm"));
        assert_eq!(
            rows("mch.mall.blocked_by"),
            [
                row("window = 'shop'\ntext = 'ko.mall.in_shop'"),
                row("window = 'storage'\ntext = 'ko.mall.in_trade'"),
                row("window = 'trade'\ntext = 'ko.mall.in_trade'"),
                row("window = 'stall_buy'\ntext = 'ko.mall.in_shop'"),
            ]
        );
        assert_eq!(
            value("mch.mall.box_codes.unavailable").as_str(),
            Some("ko.mall.unavailable")
        );
        assert_eq!(
            value("mch.mall.box_codes.no_space").as_str(),
            Some("ko.mall.no_space")
        );
        assert_eq!(value("mch.mall.deliver_bag").as_bool(), Some(true));
        // MAP-805: stalls are on by default in the shared profile.
        let shared: Table = toml::from_str(STALLS).unwrap();
        assert_eq!(shared["stall"]["enabled"].as_bool(), Some(true));
        let schema = cs_profile::engine::profile_schema().unwrap();
        for key in [
            "mch.stall.refusals",
            "mch.stall.add_failures",
            "mch.stall.browse_failures",
            "mch.stall.silent_codes",
            "mch.stall.blocked_by",
            "mch.stall.refused_windows",
            "mch.mall.blocked_by",
        ] {
            schema.entry(key).unwrap().ty.from_toml(&value(key)).unwrap();
        }
    }

    // MAP-837 (Q-1190), MAP-843, MAP-844 and MAP-846 (51w): the preview values, the seal information strings and
    // page labels, the seal tooltip rows and the form, seal and fortune colours and timings, as written.
    #[test]
    fn map_837_843_844_846_item_extras_values() {
        let ui = extras_ui(&Package::default()).unwrap();
        let mut values = std::collections::BTreeMap::new();
        flat("", &ui, &mut values);
        let value = |key: &str| values.get(key).unwrap_or_else(|| panic!("{key}")).clone();
        // MAP-837.
        assert_eq!(value("ixc.preview.start_angle").as_integer(), Some(-40));
        assert_eq!(value("ixc.preview.turn_speed").as_integer(), Some(40));
        assert_eq!(value("ixc.preview.height").as_float(), Some(2.1));
        assert_eq!(value("ixc.preview.light.position"), vec![0, 2, 10].into());
        assert_eq!(value("ixc.preview.light.colour").as_integer(), Some(0xFFDC_FFDC));
        assert_eq!(value("ixc.preview.light.attenuation").as_float(), Some(0.5));
        assert_eq!(value("ixc.preview.light.range").as_integer(), Some(100));
        assert_eq!(value("ixc.preview.page_format").as_str(), Some("ko.preview.page"));
        assert_eq!(value("ixc.preview.store_action.action").as_str(), Some("server"));
        assert_eq!(value("ixc.preview.store_action.arg").as_str(), Some("mall"));
        assert_eq!(
            value("ixc.preview.store_action.confirm").as_str(),
            Some("ko.mall.confirm_open")
        );
        // MAP-843.
        let strings: Vec<_> = value("ixc.seal.info.strings")
            .as_array()
            .unwrap()
            .iter()
            .map(|row| {
                (
                    row["control"].as_str().unwrap().to_owned(),
                    row["text"]["literal"].as_str().unwrap().to_owned(),
                )
            })
            .collect();
        let expected: Vec<(String, String)> = [
            ("str_1", "{level}"),
            ("str_2", "{name}"),
            ("str_3", "{race}"),
            ("str_4", "{class}"),
            ("str_5", "{stat:str}"),
            ("str_6", "{stat:dex}"),
            ("str_7", "{stat:sta}"),
            ("str_8", "{stat:int}"),
            ("str_9", "{stat:cha}"),
            ("str_10", "{free_skill_points}"),
            ("str_11", "{page:5}"),
            ("str_12", "{page:6}"),
            ("str_13", "{page:7}"),
            ("str_14", "{page:8}"),
            ("text_gold", "{money}"),
        ]
        .map(|(control, text)| (control.to_owned(), text.to_owned()))
        .into();
        assert_eq!(strings, expected);
        let labels: Vec<_> = value("ixc.seal.info.page_labels")
            .as_array()
            .unwrap()
            .iter()
            .map(|row| (row["classes"].clone(), row["controls"].clone()))
            .collect();
        assert_eq!(labels.len(), 4);
        for (index, (classes, controls)) in labels.iter().enumerate() {
            let family = 105 + 2 * index as i64;
            assert_eq!(
                *classes,
                vec![family, family + 1, family + 100, family + 101].into()
            );
            let n = index + 1;
            assert_eq!(
                *controls,
                vec![
                    format!("str_skill_1_{n}"),
                    format!("str_skill_2_{n}"),
                    format!("str_skill_3_{n}")
                ]
                .into()
            );
        }
        // MAP-844: five left-aligned rows replacing the tooltip (strings: `map_844_845_846_865_item_extras_strings`).
        assert_eq!(value("ixc.seal.tooltip.replace").as_bool(), Some(true));
        let rows: Vec<_> = value("ixc.seal.tooltip.rows")
            .as_array()
            .unwrap()
            .iter()
            .map(|row| {
                (
                    row["text"].as_str().unwrap().to_owned(),
                    row["align"].as_str().unwrap().to_owned(),
                )
            })
            .collect();
        assert_eq!(
            rows,
            [4586, 4587, 4588, 14028, 14029].map(|id| (format!("ko.seal.tooltip.{id}"), "left".to_owned()))
        );
        assert_eq!(value("ixc.seal.progress_format").as_str(), Some("{value:.0}"));
        // MAP-846.
        for (key, expected) in [
            ("ixc.form.group_colour", 0xFF80_80FF),
            ("ixc.form.group_colour_low", 0xFFFF_00FF),
            ("ixc.form.row_colour", 0xEFFF_FFFF),
            ("ixc.form.focus_colour", 0xFFFF_FF00),
            ("ixc.form.focus_margin", 2),
            ("ixc.seal.ok_colour", 0xFF00_00FF),
            ("ixc.seal.error_colour", 0xFFFF_0000),
            ("ixc.seal.info_interval", 3),
            ("ixc.fortune.pick_offset", 20),
        ] {
            assert_eq!(value(key).as_integer(), Some(expected), "{key}");
        }
        assert_eq!(value("ixc.form.empty_groups").as_bool(), Some(true));
        assert_eq!(value("ixc.seal.code_cancellable").as_bool(), Some(false));
        assert_eq!(value("ixc.fortune.escape").as_bool(), Some(false));
        assert_eq!(value("ixc.fortune.light.base").as_float(), Some(0.05));
        assert_eq!(value("ixc.fortune.light.amplitude").as_float(), Some(0.05));
        assert_eq!(value("ixc.fortune.light.speed").as_float(), Some(0.1667));
        assert_eq!(value("ixc.fortune.final_hold").as_float(), Some(0.4));
        assert_eq!(
            value("ixc.fortune.greeting").as_str(),
            Some("ko.fortune.greeting")
        );
    }

    #[test]
    fn map_842_seal_uses_the_sealed_item_for_the_result() {
        let shared: Table = toml::from_str(ITEM_EXTRAS).unwrap();
        let seal = &shared["char_seal"];
        assert_eq!(seal["result"], seal["sealed_items"][0]);
        assert_eq!(seal["enabled"].as_bool(), Some(false));
    }

    // MAP-762 (51u §15.1) and MAP-768 (51u §15.8): the familiar bar keeps all 8 slots and the skills page shows the
    // consumed item in `str_item`.
    #[test]
    fn map_762_768_familiar_bar_and_skills_page() {
        let ui = companions(false, true).unwrap();
        let mut values = std::collections::BTreeMap::new();
        flat("", &ui, &mut values);
        assert_eq!(values["fam.bar.slots"].as_integer(), Some(8));
        assert_eq!(
            values["fam.windows.familiar_skills.ids.txt_item"].as_str(),
            Some("str_item")
        );
        let schema = cs_profile::engine::profile_schema().unwrap();
        schema
            .entry("fam.bar.slots")
            .unwrap()
            .ty
            .from_toml(&values["fam.bar.slots"])
            .unwrap();
    }

    /// A registry naming `layouts` (window, layout ID) and each layout: a root holding the given buttons.
    fn registry_and_layouts(layouts: &[(&str, &str, &[&str])]) -> Vec<crate::asset::ValidatedAsset> {
        let mut registry = String::new();
        let mut assets = Vec::new();
        for (window, id, controls) in layouts {
            registry.push_str(&format!("[{window}]\nlayout = \"{id}\"\n\n"));
            let mut layout =
                "format = 1\ndesign_size = [1024, 768]\n\n[root]\nkind = \"window\"\nid = \"root\"\nrect = [0, 0, 100, 100]\n"
                    .to_owned();
            for control in *controls {
                layout.push_str(&format!(
                    "\n[[root.children]]\nkind = \"button\"\nid = \"{control}\"\nrect = [0, 0, 10, 10]\n"
                ));
            }
            assets.push(
                crate::asset::ValidatedAsset::new(crate::asset::Asset {
                    id: id.parse().unwrap(),
                    kind: cs_pack_core::AssetKind::Layout,
                    role: cs_pack_core::Role::Client,
                    bytes: layout.into_bytes(),
                })
                .unwrap(),
            );
        }
        assets.push(
            crate::asset::ValidatedAsset::new(crate::asset::Asset {
                id: cs_formats::layout::registry::ASSET_ID.parse().unwrap(),
                kind: cs_pack_core::AssetKind::Profile,
                role: cs_pack_core::Role::Client,
                bytes: registry.into_bytes(),
            })
            .unwrap(),
        );
        assets
    }

    // MAP-780 (LAY-060): each registered stall layout is checked against the control IDs MCH-001 expects; a missing
    // one is reported, a present one is not.
    #[test]
    fn map_780_stall_layouts_are_checked_against_their_ids() {
        use crate::server::{NpcHostility, ServerData};
        use ko_formats::server_export::ServerExport;

        let data = ServerData::new(
            Default::default(),
            ServerExport {
                manifest: Default::default(),
                tables: Default::default(),
                maps: Vec::new(),
                quests: Vec::new(),
                unknown_files: Vec::new(),
                accepted_not_read: Default::default(),
                backup: None,
                findings: Vec::new(),
            },
            NpcHostility::Literal,
        );
        let mut report = data.report();
        let mut package = Package::default();
        package
            .add(registry_and_layouts(&[
                ("stall_setup", "ui/stall_setup.cslayout", &["btn_other"]),
                ("stall_price", "ui/stall_price.cslayout", &["edit_money"]),
            ]))
            .unwrap();
        check_layout_ids(
            &stall_ui(&package).unwrap(),
            "mch",
            "MAP-780",
            &package,
            &mut report,
        )
        .unwrap();
        let reasons: Vec<_> = report
            .findings
            .iter()
            .map(|finding| finding.reason.as_str())
            .collect();
        assert!(
            reasons.contains(&"MAP-780: control edit_title unresolved"),
            "{reasons:?}"
        );
        assert!(
            !reasons.contains(&"MAP-780: control edit_price unresolved"),
            "{reasons:?}"
        );
    }

    /// KOP-281 (51v §2.1, §2.4): the stall values, read back through the pinned loader, and the forbidden zones:
    /// the converted stock zones 40 to 45, 480, 640 and the national battlefield.
    #[test]
    fn kop_281_stall_values() {
        let mut world: Table = toml::from_str(STALLS_WORLD).unwrap();
        let numbering = ZoneNumbering::new([400, 410, 450, 460]);
        world["stall"]
            .as_table_mut()
            .unwrap()
            .insert("forbidden_zones".into(), forbidden_zones(&numbering, Some(620)));
        let files = [
            ("stalls", toml::from_str::<Table>(STALLS).unwrap()),
            ("stalls_world", world),
        ]
        .map(|(group, values)| {
            (
                cs_profile::value_file(group),
                toml::to_string(&values).unwrap().into_bytes(),
            )
        });
        let profile = crate::profile::load_written(&["stalls", "stalls_world"], &files);
        crate::profile::assert_values(
            &profile,
            r#"
            "stall.enabled" = true
            "stall.places" = 12
            "stall.title_max" = 48
            "stall.price_max" = 999999999
            "stall.range" = 10
            "stall.browsers_max" = 1
            "stall.close_when_empty" = true
            "stall.move_tolerance" = 0.5
            "stall.setup_timeout" = 0
            "stall.spacing" = 0
            "stall.forbidden_zones" = [400, 410, 450, 480, 620, 640]
            "stall.advert_scope" = "interest"
            "#,
        );
    }

    /// KOP-286 (51v §2; MAP-781 to MAP-788): the merchant client values.
    #[test]
    fn kop_286_merchant_client_values() {
        crate::profile::assert_written(
            &stall_ui(&Package::default()).unwrap(),
            r#"
            mch.stall.advert_interval = 180
            mch.stall.browse_idle = 60
            mch.stall.price_digits = 9
            mch.stall.board_range = 10
            mch.stall.board_raise = 0.1
            mch.stall.notice_colour = 0xffff6600
            mch.notice_colour = 0xffff3b3b
            mch.stall.plate = { show = false }
            mch.mall.deliver_bag = true
            "#,
        );
    }

    /// KOP-311 (MAP-831, MAP-832, MAP-846): the disguise chooser's lines, colours, focus frame and empty groups.
    #[test]
    fn kop_311_disguise_chooser_values() {
        crate::profile::assert_written(
            &extras_ui(&Package::default()).unwrap(),
            r#"
            ixc.form.group_text = "ko.text.10350"
            ixc.form.group_colour = 0xff8080ff
            ixc.form.group_colour_low = 0xffff00ff
            ixc.form.row_colour = 0xefffffff
            ixc.form.focus_colour = 0xffffff00
            ixc.form.focus_margin = 2
            ixc.form.empty_groups = true
            ixc.form.confirm = "ko.text.10352"
            "#,
        );
    }

    /// KOP-312 (51w §2; Q-223, Q-1190): the preview view values, and `ko.preview.npcs` as converted templates.
    #[test]
    fn kop_312_preview_values() {
        crate::profile::assert_written(
            &extras_ui(&Package::default()).unwrap(),
            r#"
            ixc.preview.start_angle = -40
            ixc.preview.turn_speed = 40
            ixc.preview.height = 2.1
            ixc.preview.page_format = "ko.preview.page"
            ixc.preview.store_action = { action = "server", arg = "mall", confirm = "ko.mall.confirm_open" }
            "#,
        );
        assert!(
            !item_extras_world(&BTreeSet::new())
                .unwrap()
                .contains_key("preview")
        );
        let offset = super::super::templates::NPC_TEMPLATE_OFFSET;
        let world = item_extras_world(&BTreeSet::from([42])).unwrap();
        assert_eq!(
            world["preview"]["npcs"],
            Value::Array(vec![i64::from(42 + offset).into()])
        );
    }

    /// KOP-315 (Q-225, ISV-085): both seals check the `ko_seal` service's code, and the client's own failure texts
    /// show in red.
    #[test]
    fn kop_315_seal_code_service_and_failure_texts() {
        crate::profile::assert_written(
            &toml::from_str(ITEM_EXTRAS_WORLD).unwrap(),
            "char_seal.code_service = 3",
        );
        crate::profile::assert_written(
            &extras_ui(&Package::default()).unwrap(),
            r#"
            ixc.seal.seal_failed = "ko.text.14032"
            ixc.seal.release_failed = "ko.text.14034"
            ixc.seal.error_colour = 0xffff0000
            "#,
        );
    }

    /// KOP-317 (51w §5; Q-220, Q-229): the fortune server values.
    #[test]
    fn kop_317_fortune_values() {
        let files = [
            ("item_extras", toml::from_str::<Table>(ITEM_EXTRAS).unwrap()),
            ("item_extras_world", item_extras_world(&BTreeSet::new()).unwrap()),
        ]
        .map(|(group, values)| {
            (
                cs_profile::value_file(group),
                toml::to_string(&values).unwrap().into_bytes(),
            )
        });
        let profile = crate::profile::load_written(&["item_extras", "item_extras_world"], &files);
        crate::profile::assert_values(
            &profile,
            r#"
            "fortune.enabled" = true
            "fortune.cards" = 14
            "fortune.per_day" = 1
            "fortune.timeout" = 600
            "fortune.cast_on_end" = true
            "#,
        );
    }

    /// KOP-269 (51u §4.1, §4.2, §12; Q-1373): the familiar window, vitals, timing, command and state values.
    #[test]
    fn kop_269_familiar_window_values() {
        let written = companions(false, true).unwrap();
        crate::profile::assert_written(
            &written,
            r#"
            fam.window.blocked_by = ["npc_menu", "npc_menu_inn", "clan_name", "trade"]
            fam.window.close_only_by = ["storage", "shop"]
            fam.window.closes = ["skills", "inventory"]
            fam.vitals.anchor = { window = "hp_bar", control = "area_HPBar" }
            fam.vitals.delay = 0.3
            fam.vitals.rate = 100
            fam.vitals.satiety = "{cur}/{max}"
            fam.hp_low = 30
            fam.idle_time = 300
            fam.speech.timeout = 60
            fam.balloon = { offset = 65, time = 7, fade = 1 }
            fam.commands.roles = ["guard"]
            fam.commands.only_without_familiar = true
            fam.commands.show_values = false
            fam.state.text_effects = [{ controls = ["txt_progress", "txt_hp", "txt_mp", "txt_satiety"], effect = "drop" }]
            fam.stance_names.unknown = "ko.text.7674"
            "#,
        );
        let list = written["fam"]["commands"]["list"].as_array().unwrap();
        let dismiss = list
            .iter()
            .find(|row| row["command"].as_str() == Some("dismiss"))
            .unwrap();
        assert_eq!(dismiss["label"].as_str(), Some("ko.text.9206"));
        assert!(
            written["fam"]
                .get("entity")
                .and_then(|entity| entity.get("owner_line"))
                .is_none()
        );
    }

    // MAP-846: `ixc.seal.sound` (an optional asset ID) is the asset of the converted sound row 2000, built here through
    // the real sound-table reader and writer. Without that row, without its file or without a sound table nothing is
    // written and the report names the row.
    #[test]
    fn map_846_seal_sound_is_the_asset_of_sound_row_2000() {
        use crate::plugin::Format as _;

        let convert = |rows: &[(u32, &str, i32)]| {
            let directory = tempfile::tempdir().unwrap();
            let root = directory.path();
            std::fs::create_dir_all(root.join("data")).unwrap();
            std::fs::create_dir_all(root.join("snd")).unwrap();
            std::fs::write(
                root.join(crate::cli::sound_table::STOCK),
                crate::cli::audio::tests::table_bytes(rows),
            )
            .unwrap();
            std::fs::write(root.join("snd/seal.wav"), crate::cli::audio::tests::PCM8).unwrap();
            let index = crate::index::ClientIndex::build(root).unwrap();
            let mut registry = crate::plugin::Registry::default();
            crate::cli::audio::register_audio(&mut registry).unwrap();
            let options = crate::report::RunOptions {
                only: BTreeSet::from([crate::cli::sound_table::SoundTableFormat::KIND.to_owned()]),
                ..Default::default()
            };
            crate::pipeline::run(&index, &registry, None, options, None)
                .unwrap()
                .0
        };
        let warnings = |package: &Package| {
            let data = super::super::ServerData::new(
                std::path::Path::new("").into(),
                ko_formats::server_export::ServerExport {
                    manifest: Default::default(),
                    tables: std::collections::BTreeMap::new(),
                    maps: Vec::new(),
                    quests: Vec::new(),
                    unknown_files: Vec::new(),
                    accepted_not_read: std::collections::BTreeMap::new(),
                    backup: None,
                    findings: Vec::new(),
                },
                super::super::NpcHostility::Literal,
            );
            let mut report = data.report();
            report_seal_sound(package, &mut report).unwrap();
            report
                .findings
                .iter()
                .map(|finding| {
                    assert_eq!(finding.severity, "warning");
                    assert_eq!(finding.file, std::path::Path::new("data/sound.tbl"));
                    finding.reason.clone()
                })
                .collect::<Vec<_>>()
        };

        let package = convert(&[(1999, "snd/absent.wav", 0), (2000, "snd/seal.wav", 0)]);
        let sound = extras_ui(&package).unwrap()["ixc"]["seal"]["sound"].clone();
        assert_eq!(sound.as_str(), Some("snd/seal.opus"));
        let schema = cs_profile::engine::profile_schema().unwrap();
        schema
            .entry("ixc.seal.sound")
            .unwrap()
            .ty
            .from_toml(&sound)
            .unwrap();
        assert!(warnings(&package).is_empty());

        for (package, reason) in [
            (convert(&[(1999, "snd/seal.wav", 0)]), "sound row 2000 is absent"),
            (
                convert(&[(2000, "snd/absent.wav", 0)]),
                "sound row 2000 has no converted asset",
            ),
            (Package::default(), "no sound table was converted"),
        ] {
            assert!(extras_ui(&package).unwrap()["ixc"]["seal"].get("sound").is_none());
            assert_eq!(
                warnings(&package),
                [format!("MAP-846: ixc.seal.sound is not written: {reason}")]
            );
        }
    }
}
