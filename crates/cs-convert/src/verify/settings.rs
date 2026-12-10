//! MAP-463 checks against the emitted settings layouts, strings and translation.

use cs_formats::{
    layout::{self, NodeKind, registry},
    strings,
};
use cs_profile::engine;
use ko_formats::{option_ini::Options, tables::texts::TextTable};
use toml::{Table, Value};

use super::{ConversionReport, Package, Verification};
use crate::{
    cli::settings, index::ClientIndex, plugin::FormatResult, profile::settings::unresolved_paths,
    strings::printf_placeholders,
};

pub(super) fn check(
    index: &ClientIndex,
    package: &Package,
    report: &ConversionReport,
    result: &mut Verification,
) {
    result.record("MAP-463 settings layouts", layouts(package, report));
    result.record("MAP-463 settings texts", texts(index, package));
    let key = if index.lookup("option.ini").is_some() {
        "MAP-463 stock Option.ini settings"
    } else {
        "MAP-463 51l settings values (stock Option.ini absent)"
    };
    result.record(key, translation(index));
}

fn layouts(package: &Package, report: &ConversionReport) -> FormatResult<usize> {
    let windows = registry::read(&package.read_id(registry::ASSET_ID)?)?;
    let layout_id = |window, nation| {
        windows
            .get(window)
            .and_then(|window| window.layout.as_ref())
            .and_then(|layout| layout.for_nation(nation))
            .ok_or_else(|| format!("layout for {window} is missing"))
    };
    let document: Table = toml::from_slice(&package.read_id(engine::settings::FILE)?)?;
    let windows_doc = document
        .get("window")
        .and_then(Value::as_array)
        .ok_or("settings window definitions missing")?;
    let definition = |name| {
        windows_doc
            .iter()
            .filter_map(Value::as_table)
            .find(|window| window.get("name").and_then(Value::as_str) == Some(name))
            .ok_or_else(|| format!("settings window {name} missing"))
    };
    let helper = definition("helper")?;
    if helper.get("root").and_then(Value::as_str) != Some("group_option") {
        return Err("helper options root differs".into());
    }
    let hide = helper
        .get("hide")
        .and_then(Value::as_array)
        .ok_or("helper hide list missing")?;
    let journal: Table = toml::from_slice(&package.read_id(crate::profile::settings::JOURNAL_FILE)?)?;
    let journal = journal["nqp"].get("helper").ok_or("journal helper missing")?;
    let help_menu = journal
        .get("help_menu")
        .and_then(Value::as_table)
        .ok_or("journal help menu missing")?;
    let options = journal
        .get("tabs")
        .and_then(Value::as_array)
        .into_iter()
        .flatten()
        .find(|tab| tab.get("tab").and_then(Value::as_str) == Some("options"))
        .ok_or("journal options tab missing")?;
    let groups = options
        .get("groups")
        .and_then(Value::as_array)
        .ok_or("journal options groups missing")?;
    if !groups
        .iter()
        .map(Value::as_str)
        .eq([Some("group_help_menu"), Some("group_option")])
    {
        return Err("journal options groups differ".into());
    }
    if hide.is_empty()
        || hide.iter().filter_map(Value::as_str).any(|name| {
            groups
                .iter()
                .filter_map(Value::as_str)
                .any(|group| name.eq_ignore_ascii_case(group))
        })
        || !hide
            .iter()
            .map(Value::as_str)
            .eq(report.helper_hidden_groups.iter().map(|id| Some(id.as_str())))
    {
        return Err("helper hide list is empty, hides an options group, or differs from report".into());
    }
    let pages = helper
        .get("pages")
        .and_then(Value::as_array)
        .ok_or("helper pages missing")?;
    if help_menu.get("template").and_then(Value::as_str) != Some("group_help_menu/btn_help_menu_default")
        || pages.len() != 4
        || pages.iter().any(|page| {
            let selector = page.get("selector").and_then(Value::as_table);
            ["template", "origin", "step"].into_iter().any(|field| {
                help_menu.get(field).is_none()
                    || selector.and_then(|page| page.get(field)) != help_menu.get(field)
            })
        })
    {
        return Err("journal help menu and options selectors differ".into());
    }
    let screens: Table = toml::from_slice(&package.read_id(engine::front::SCREENS_FILE)?)?;
    let help_tree = screens
        .get("helper")
        .and_then(|helper| helper.get("tree_help"))
        .and_then(Value::as_str)
        .filter(|path| path.eq_ignore_ascii_case("group_help_sub_menu/tree_help_menu"))
        .ok_or("MAP-542: expected the helper's submenu tree path")?;
    let toggles = helper
        .get("controls")
        .and_then(Value::as_array)
        .into_iter()
        .flatten()
        .filter(|control| control.get("kind").and_then(Value::as_str) == Some("toggle"))
        .count();
    if toggles != 18 {
        return Err("expected 18 helper toggles".into());
    }
    for nation in [1, 2] {
        let id = layout_id("helper", nation)?;
        let helper_layout = layout::read(&package.read_id(id)?)?;
        if helper_layout.root.find_child("area_default").is_none() {
            return Err(format!("{id}: root centring area is missing").into());
        }
        check_paths(helper, &helper_layout.root)?;
        let options = helper_layout
            .root
            .find_child("group_option")
            .ok_or("helper options group missing")?;
        if options.find_child("group_help_menu").is_some() {
            return Err(format!("{id}: options group contains a copy of the help menu").into());
        }
        let menu = helper_layout
            .root
            .find_child("group_help_menu")
            .ok_or("helper options menu missing")?;
        if !matches!(
            menu.find_child("tree_help_menu").map(|node| &node.kind),
            Some(NodeKind::Tree)
        ) {
            return Err(format!("{id}: options menu tree missing or wrong kind").into());
        }
        if !matches!(
            helper_layout
                .root
                .find_path(help_tree.split('/'))
                .map(|node| &node.kind),
            Some(NodeKind::Tree)
        ) {
            return Err(format!("{id}: helper submenu tree missing or wrong kind").into());
        }
        if options
            .find_path(["group_option_sound", "btn_state_talk"])
            .is_some()
        {
            return Err(format!("{id}: unexpected talk button").into());
        }
        let image = options
            .find_path(["group_option_grapic", "img_back_resolution"])
            .ok_or("helper resolution image missing")?;
        let label = image
            .find_child("str_output_resolution")
            .ok_or("helper resolution text missing")?;
        let [x, y, right, bottom] = label.rect.map(i64::from);
        let [image_x, image_y, image_right, image_bottom] = image.rect.map(i64::from);
        if !matches!(label.kind, NodeKind::Text(_))
            || x < 0
            || y < 0
            || right > image_right - image_x
            || bottom > image_bottom - image_y
        {
            return Err(format!("{id}: resolution text lies outside its image").into());
        }
        let exit = layout_id("exit_menu", nation)?;
        if layout::read(&package.read_id(exit)?)?
            .root
            .find_child("btn_option")
            .is_none()
        {
            return Err(format!("{exit}: options button missing").into());
        }
    }
    let setup = "ui/ko_setup.cslayout";
    if [1, 2]
        .into_iter()
        .any(|nation| layout_id("settings", nation).ok() != Some(setup))
    {
        return Err("settings layout does not resolve to the generated setup layout".into());
    }
    let setup_definition = definition("settings")?;
    check_paths(setup_definition, &layout::read(&package.read_id(setup)?)?.root)?;
    let cursor = setup_definition
        .get("controls")
        .and_then(Value::as_array)
        .into_iter()
        .flatten()
        .find(|control| {
            control.get("control").and_then(Value::as_str) == Some("page_setup/chk_window_cursor")
        });
    if !cursor.is_some_and(|binding| {
        [
            ("kind", "toggle"),
            ("setting", "interface.cursor"),
            ("on", "system"),
            ("off", "image"),
        ]
        .into_iter()
        .all(|(key, expected)| binding.get(key).and_then(Value::as_str) == Some(expected))
    }) || windows.contains_key("cursor")
    {
        return Err(
            "MAP-459: expected `page_setup/chk_window_cursor` to bind a system-only cursor setting".into(),
        );
    }
    if !report.settings_unresolved.is_empty() {
        return Err(format!(
            "unresolved settings paths or strings: {:?}",
            report.settings_unresolved
        )
        .into());
    }
    Ok(5)
}

fn check_paths(definition: &Table, root: &layout::LayoutNode) -> FormatResult<()> {
    let unresolved = unresolved_paths(definition, root);
    if !unresolved.is_empty() {
        return Err(format!("unresolved settings controls: {unresolved:?}").into());
    }
    Ok(())
}

fn texts(index: &ClientIndex, package: &Package) -> FormatResult<usize> {
    let stock = TextTable::read(index.open("data/texts_us.tbl")?)?;
    let stats = stock
        .rows
        .iter()
        .find(|row| row.id == 7441)
        .ok_or("stock text 7441 missing")?;
    if printf_placeholders(&stats.text) != [".1f", ".3f"] {
        return Err("stock text 7441 has unexpected placeholders".into());
    }
    let ko = strings::parse_source("en", "ko", &package.read_id("strings/en/ko.toml")?)?;
    let ids = [7351, 7352, 7353, 7354, 7437, 7438, 7441];
    for id in ids {
        let key = format!("ko.text.{id}");
        let text = ko
            .entries
            .get(key.as_str())
            .ok_or_else(|| format!("{key} missing"))?;
        if id == 7441 && (!text.contains("{fps:float:1}") || !text.contains("{version}")) {
            return Err("converted text 7441 is missing a bound placeholder".into());
        }
    }
    Ok(ids.len())
}

fn translation(index: &ClientIndex) -> FormatResult<usize> {
    // Values specified by 51l §1.1 for installations without a shipped Option.ini.
    let ini = if index.lookup("option.ini").is_some() {
        Options::read(&settings::read(index.open_stock_options()?)?)?
    } else {
        Options::read(
            b"[Texture]\nLOD_Chr=1\nLOD_Shape=0\nLOD_Terrain=0\n\
            [Shadow]\nUse=1\n[ViewPort]\nWidth=1024\nHeight=768\nDistance=512\n\
            [Sound]\nDistance=48\nBgm=0\nEffect=0\n[Effect]\nCount=2000\n\
            [Cursor]\nWindowCursor=1\n[Screen]\nWindowMode=0\n[WeaponEffect]\nEffectVisible=1\n",
        )?
    };
    let mut fragment = Vec::new();
    settings::translate(&ini, &Table::new(), false, &mut fragment)?;
    let document: Table = toml::from_slice(&fragment)?;
    let translated = document
        .get("settings")
        .and_then(Value::as_table)
        .ok_or("translated settings missing")?;
    let expected: [(&str, Value); 13] = [
        ("video.texture_quality_characters", "medium".into()),
        ("video.texture_quality_objects", "high".into()),
        ("video.texture_quality_terrain", "high".into()),
        ("video.shadows", true.into()),
        ("video.resolution", Value::Array(vec![1024.into(), 768.into()])),
        ("video.view_distance", 512.into()),
        ("audio.effect_distance", 48.into()),
        ("audio.music", false.into()),
        ("audio.effects", false.into()),
        ("effects.primitive_limit", 2000.into()),
        ("interface.cursor", "system".into()),
        ("video.window_mode", "fullscreen".into()),
        ("effects.weapon_effects", true.into()),
    ];
    let count = expected.len();
    for (key, value) in expected {
        if translated.get(key) != Some(&value) {
            return Err(format!("translated setting {key} differs").into());
        }
    }
    Ok(count)
}
