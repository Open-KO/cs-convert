//! Settings profile and layout conversion (MAP-450–459, KOP-140–148).

use std::collections::{BTreeMap, BTreeSet};

use cs_formats::layout::{self, ButtonMode, Layout, LayoutNode, NodeKind, TextValue, registry};
use cs_pack_core::{AssetKind, Role};
use cs_profile::{Profile, engine, engine::front::SCREENS_FILE};
use toml::{Table, Value};

use crate::{
    asset::{Asset, ValidatedAsset},
    plugin::FormatResult,
    report::{Report, Warning, WarningClass},
    writer::Package,
};

pub(crate) const JOURNAL_FILE: &str = "profile/ui/quests_party.toml";

const DEFAULTS: &str = include_str!("settings/defaults.toml");
const HELPER: &str = "helper";
const SETUP: &str = "ui/ko_setup.cslayout";
const OPTIONS: &str = "group_option";
const HELP_MENU: &str = "group_help_menu";
const HELPER_LAYOUTS: [&str; 2] = ["ui/ko_helper_karus.cslayout", "ui/ko_helper_elmorad.cslayout"];

pub(crate) fn defaults() -> FormatResult<BTreeMap<String, Value>> {
    let profile = Profile::defaults(&engine::profile_schema()?, &engine::engine_tables()?);
    let settings = engine::settings::parse(DEFAULTS.as_bytes(), &profile, &BTreeMap::new())?;
    let mut defaults: BTreeMap<_, _> = settings
        .schema
        .into_iter()
        .filter(|(_, setting)| !setting.remembered && setting.key != "input.bindings")
        .filter_map(|(key, setting)| setting.default.map(|value| (key, value)))
        .collect();
    defaults.extend(settings.locked);
    Ok(defaults)
}

/// What [`write`] wrote: the settings file with its defaults (KOP-141, KOP-142, KOP-145, MAP-458, MAP-473), the
/// in-world options page (KOP-143) and the setup window (KOP-144).
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub(crate) struct Written {
    pub(crate) defaults: bool,
    pub(crate) helper: bool,
    pub(crate) setup: bool,
}

/// KOP-140: the settings file, written whenever the client's windows are converted. The in-world options page and the
/// setup window also need the converted helper layout; a client without it (CONV-062) gets the defaults alone.
pub(crate) fn write(package: &mut Package, report: &mut Report) -> FormatResult<Written> {
    let registry_id = registry::ASSET_ID.parse()?;
    let Some(asset) = package.asset(&registry_id) else {
        return Ok(Written::default());
    };
    let windows = registry::read(&asset.bytes)?;
    // MAP-458: the exit menu's options button.
    if let Some(exit) = windows.get("exit_menu").and_then(|window| window.layout.as_ref()) {
        for nation in [1, 2] {
            if let Some(path) = exit.for_nation(nation)
                && let Some(asset) = package.asset(&path.parse()?)
                && layout::read(&asset.bytes)?
                    .root
                    .find_child("btn_option")
                    .is_none()
            {
                report.settings_unresolved.insert(format!("{path}: btn_option"));
            }
        }
    }
    let helper = match windows
        .get(HELPER)
        .and_then(|window| window.layout.as_ref())
        .and_then(|layout| layout.for_nation(1).or_else(|| layout.for_nation(2)))
    {
        Some(source) => package
            .asset(&source.parse()?)
            .map(|asset| layout::read(&asset.bytes))
            .transpose()?,
        None => None,
    };
    let setup = setup_window(helper.as_ref().map(|helper| &helper.root), report)?;
    let mut generated = Vec::new();
    let mut window_rows = Vec::new();
    let written = Written {
        defaults: true,
        helper: helper.is_some(),
        setup: setup.is_some(),
    };
    match helper {
        Some(helper) => window_rows.push(write_helper(helper, &mut generated, report)?),
        None => {
            report.warnings.insert(Warning {
                file: HELPER.into(),
                class: WarningClass::Absent,
                reason: "KOP-143: the client has no helper window layout; the in-world options page, its layouts, \
                         its window entry and its journal and screen entries are left out (CONV-062)"
                    .into(),
            });
        }
    }
    if let Some((layout, settings)) = setup {
        generated.push(layout_asset(SETUP, &layout)?);
        window_rows.push(settings);
    }
    let mut doc: Table = toml::from_str(DEFAULTS)?;
    if !window_rows.is_empty() {
        doc.insert("window".into(), Value::try_from(window_rows)?);
    }
    generated.push(ValidatedAsset::toml(
        engine::settings::FILE,
        AssetKind::Profile,
        Role::Client,
        &doc,
    )?);
    // Q-2300: a base detected as a later version already holds the look's copies of these layouts.
    package.put_all(generated)?;
    if !written.helper && !written.setup {
        return Ok(written);
    }
    let asset = package.asset(&registry_id).ok_or("window registry missing")?;
    let mut doc: Table = toml::from_slice(&asset.bytes)?;
    if written.helper {
        write_helper_screen(package)?;
        let row = doc
            .get_mut(HELPER)
            .and_then(Value::as_table_mut)
            .ok_or("helper window missing")?;
        row.insert(
            "layout".into(),
            Value::try_from(BTreeMap::from([
                ("1", HELPER_LAYOUTS[0]),
                ("2", HELPER_LAYOUTS[1]),
            ]))?,
        );
        row.insert("place".into(), "centre".into());
        row.insert("centre_on".into(), "area_default".into());
    }
    if written.setup {
        doc.insert(
            "settings".into(),
            Value::try_from(BTreeMap::from([("layout", SETUP), ("place", "centre_on_show")]))?,
        );
    }
    package.replace(ValidatedAsset::new(Asset {
        id: registry_id,
        kind: AssetKind::Profile,
        role: Role::Client,
        bytes: toml::to_string(&doc)?.into_bytes(),
    })?)?;
    Ok(written)
}

/// KOP-143: the in-world options page from the converted helper layout. Adds its two nation layouts and the journal
/// to `generated` and returns its settings window entry.
fn write_helper(
    mut helper: Layout,
    generated: &mut Vec<ValidatedAsset>,
    report: &mut Report,
) -> FormatResult<Table> {
    let mut helper_settings: Table = toml::from_str(include_str!("settings/helper.toml"))?;
    let mut journal: Table = toml::from_str(include_str!("settings/journal.toml"))?;
    let journal_helper = journal["nqp"]
        .get_mut(HELPER)
        .and_then(Value::as_table_mut)
        .ok_or("journal helper missing")?;
    let options_groups = entries(journal_helper, "tabs")
        .find(|tab| tab.get("tab").and_then(Value::as_str) == Some("options"))
        .and_then(|tab| tab.get("groups").and_then(Value::as_array))
        .ok_or("journal options groups missing")?;
    report.helper_hidden_groups = helper
        .root
        .children
        .iter()
        .filter(|child| {
            child.id.starts_with("group_")
                && is_group(child)
                && !options_groups
                    .iter()
                    .filter_map(Value::as_str)
                    .any(|group| child.id.eq_ignore_ascii_case(group))
        })
        .map(|child| child.id.clone())
        .collect();
    helper_settings.insert("hide".into(), Value::try_from(&report.helper_hidden_groups)?);

    expose_helper_close(&mut helper.root)?;
    // CONV-062 (Q-2155): an older client's options layout may lack controls the rows bind.
    if report
        .versions
        .as_ref()
        .is_some_and(|versions| versions.client != crate::version::ClientVersion::Ko1534)
    {
        turn_off_absent(&mut helper_settings, &helper.root, report);
    }
    let help_menu = position_page_selectors(&mut helper_settings, &helper.root)?;
    journal_helper.insert("help_menu".into(), Value::Table(help_menu));
    report
        .settings_unresolved
        .extend(unresolved_paths(&helper_settings, &helper.root));
    if helper
        .root
        .find_path([OPTIONS, "group_option_sound", "btn_state_talk"])
        .is_some()
    {
        report.warnings.insert(Warning {
            file: HELPER.into(),
            class: WarningClass::KnownDefect,
            reason: "MAP-463: unexpected btn_state_talk".into(),
        });
    }
    if report.helper_hidden_groups.is_empty() {
        report.settings_unresolved.insert("helper hide groups".into());
    }

    for (path, (text, portrait)) in HELPER_LAYOUTS
        .into_iter()
        .zip([("ko.text.7437", "img_seed"), ("ko.text.7438", "img_misel")])
    {
        let mut helper = helper.clone();
        for id in ["str_seed", "str_seed_back"] {
            if !set_text(&mut helper.root, id, text) {
                report.settings_unresolved.insert(format!("helper: {id}"));
            }
        }
        for id in ["img_seed", "img_misel"] {
            let image = helper
                .root
                .children
                .iter_mut()
                .rev()
                .find(|node| node.id.eq_ignore_ascii_case(id));
            match image {
                Some(image) if matches!(image.kind, NodeKind::Image { .. }) => image.hidden = id != portrait,
                _ => {
                    report.settings_unresolved.insert(format!("helper: {id} (image)"));
                }
            }
        }
        generated.push(layout_asset(path, &helper)?);
    }
    generated.push(ValidatedAsset::toml(
        JOURNAL_FILE,
        AssetKind::Profile,
        Role::Client,
        &journal,
    )?);
    Ok(helper_settings)
}

/// KOP-144: the setup window, skinned with the converted helper layout's images (its toggle, slider, arrow and frame
/// images). A client without the helper layout gets none: the window is left out, with a report line. The 1.298
/// client, the one without it, has no in-game setup window either (CONV-062, Q-1951).
fn setup_window(helper: Option<&LayoutNode>, report: &mut Report) -> FormatResult<Option<(Layout, Table)>> {
    let Some(helper) = helper else {
        report.warnings.insert(Warning {
            file: SETUP.into(),
            class: WarningClass::Absent,
            reason: "KOP-144: the client has no in-game setup window, and the setup window is built from the helper \
                     layout's images, which the client lacks; it is left out with its window entry (CONV-062)"
                .into(),
        });
        return Ok(None);
    };
    let mut setup = layout::read(include_bytes!("settings/ko_setup.cslayout"))?;
    skin_setup(&mut setup.root, helper);
    let settings: Table = toml::from_str(include_str!("settings/setup.toml"))?;
    report
        .settings_unresolved
        .extend(unresolved_paths(&settings, &setup.root));
    Ok(Some((setup, settings)))
}

/// MAP-457: the `ko.settings.*` strings, with the setup window's labels when it is written (KOP-144).
pub(crate) fn ko_strings(setup: bool) -> FormatResult<BTreeMap<String, String>> {
    let mut entries = toml::from_str::<BTreeMap<String, String>>(include_str!("settings/messages.toml"))?;
    if setup {
        entries.extend(toml::from_str::<BTreeMap<String, String>>(include_str!(
            "settings/setup-labels.toml"
        ))?);
    }
    Ok(entries)
}

pub(crate) fn labels() -> FormatResult<BTreeMap<String, String>> {
    Ok(toml::from_str(include_str!("settings/labels.toml"))?)
}

fn is_group(node: &LayoutNode) -> bool {
    matches!(node.kind, NodeKind::Window { .. })
}

fn layout_asset(id: &str, data: &Layout) -> FormatResult<ValidatedAsset> {
    ValidatedAsset::new(Asset {
        id: id.parse()?,
        kind: AssetKind::Layout,
        role: Role::Client,
        bytes: layout::write(data)?.into_bytes(),
    })
}

fn set_text(node: &mut LayoutNode, id: &str, text: &str) -> bool {
    let mut found = false;
    if node.id == id
        && let NodeKind::Text(node) = &mut node.kind
    {
        node.text = Some(TextValue::Id(cs_formats::strings::StringId(text.to_owned())));
        found = true;
    }
    for child in &mut node.children {
        found |= set_text(child, id, text);
    }
    found
}

fn write_helper_screen(package: &mut Package) -> FormatResult<()> {
    // This engine pin reads the helper's control paths through GST-012.
    let id = SCREENS_FILE.parse()?;
    let previous = package.asset(&id);
    let mut screens: Table = previous
        .map(|asset| toml::from_slice(&asset.bytes))
        .transpose()?
        .unwrap_or_default();
    let already_exists = previous.is_some();
    screens.insert(
        HELPER.into(),
        Value::try_from(BTreeMap::from([(
            "tree_help",
            "group_help_sub_menu/tree_help_menu",
        )]))?,
    );
    let asset = ValidatedAsset::toml(SCREENS_FILE, AssetKind::Profile, Role::Client, &screens)?;
    if already_exists {
        package.replace(asset)
    } else {
        package.add(vec![asset])
    }
}

// The stock close button is shared by all tabs. Options commands resolve under group_option.
fn expose_helper_close(root: &mut LayoutNode) -> FormatResult<()> {
    let Some(mut close) = root.find_child("btn_close").cloned() else {
        return Ok(());
    };
    let Some(options) = root
        .children
        .iter_mut()
        .rev()
        .find(|child| child.id.eq_ignore_ascii_case(OPTIONS))
    else {
        return Ok(());
    };
    if options.find_child(&close.id).is_none() {
        for (edge, origin) in close
            .rect
            .iter_mut()
            .zip(options.rect.into_iter().take(2).cycle())
        {
            *edge = edge
                .checked_sub(origin)
                .ok_or("helper control coordinate overflow")?;
        }
        close.hidden = false;
        options.children.push(close);
    }
    Ok(())
}

fn position_page_selectors(doc: &mut Table, root: &LayoutNode) -> FormatResult<Table> {
    let menu = root
        .find_child(HELP_MENU)
        .ok_or("MAP-451: helper options menu missing")?;
    let tree = menu
        .find_child("tree_help_menu")
        .ok_or("MAP-451: helper menu tree missing")?;
    let template = menu
        .find_child("btn_help_menu_default")
        .ok_or("MAP-451: helper page template missing")?;
    // Layout coordinates are already local to the menu. The tree adds an item gap
    // on the left, and the helper adds a line gap after each template button.
    let origin = [
        tree.rect[0]
            .checked_add(3)
            .ok_or("MAP-451: helper page origin overflow")?,
        tree.rect[1],
    ];
    let step = [
        0,
        template.rect[3]
            .checked_sub(template.rect[1])
            .and_then(|height| height.checked_add(15))
            .ok_or("MAP-451: helper page step overflow")?,
    ];
    let position = Table::from_iter([
        ("origin".into(), Value::try_from(origin)?),
        ("step".into(), Value::try_from(step)?),
    ]);
    let mut menu = None;
    for page in doc
        .get_mut("pages")
        .and_then(Value::as_array_mut)
        .ok_or("helper pages missing")?
    {
        let selector = page
            .get_mut("selector")
            .and_then(Value::as_table_mut)
            .ok_or("helper page selector missing")?;
        let path = selector
            .get("template")
            .ok_or("helper page template path missing")?;
        if menu.is_none() {
            let mut shared = position.clone();
            shared.insert("template".into(), path.clone());
            menu = Some(shared);
        }
        selector.extend(position.clone());
    }
    menu.ok_or_else(|| "helper pages missing".into())
}

fn skin_setup(setup: &mut LayoutNode, helper: &LayoutNode) {
    let find = |path: &str| helper.find_path(path.split('/'));
    let graphic = "group_option/group_option_grapic";
    let skin = |id: &str| find(&format!("{graphic}/{id}"));
    let frame = helper
        .children
        .iter()
        .filter(|child| is_image(child))
        .max_by_key(|child| {
            let [left, top, right, bottom] = child.rect.map(i64::from);
            (right - left) * (bottom - top)
        });
    let scroll = skin("scroll_sight");
    let slider = scroll.and_then(|scroll| {
        scroll
            .children
            .iter()
            .find(|node| matches!(node.kind, NodeKind::Slider { .. }))
    });
    let skins = Skins {
        frame,
        toggle: skin("btn_state_shadow"),
        push: find("group_option/btn_save").or_else(|| helper.find_child("btn_close")),
        left: skin("btn_left_resolution"),
        right: skin("btn_right_resolution"),
        slider,
        scroll,
    };
    apply_skin(setup, &skins);
}

struct Skins<'a> {
    frame: Option<&'a LayoutNode>,
    toggle: Option<&'a LayoutNode>,
    push: Option<&'a LayoutNode>,
    left: Option<&'a LayoutNode>,
    right: Option<&'a LayoutNode>,
    slider: Option<&'a LayoutNode>,
    scroll: Option<&'a LayoutNode>,
}

fn is_image(node: &LayoutNode) -> bool {
    matches!(node.kind, NodeKind::Image { texture: Some(_), .. })
}

fn apply_skin(node: &mut LayoutNode, skins: &Skins<'_>) {
    for child in &mut node.children {
        apply_skin(child, skins);
    }
    if matches!(node.kind, NodeKind::Scrollbar { vertical: true }) {
        if let Some(scroll) = skins.scroll {
            let width = node.rect[2] - node.rect[0];
            let height = node.rect[3] - node.rect[1];
            node.children = scroll
                .children
                .iter()
                .filter_map(|child| {
                    let mut part = child.clone();
                    match &mut part.kind {
                        NodeKind::Button { hit, .. } => {
                            *hit = None;
                            let y = if part.role == 0 { 0 } else { height - width };
                            part.rect = [0, y, width, y + width];
                            resize_images(&mut part, width, width, false);
                        }
                        NodeKind::Slider { vertical } => {
                            *vertical = true;
                            part.rect = [0, width, width, height - width];
                            resize_images(&mut part, width, height - 2 * width, true);
                        }
                        _ => return None,
                    }
                    Some(part)
                })
                .collect();
        }
        return;
    }
    let source = match &node.kind {
        NodeKind::Window { .. } if node.id == "setup" => skins.frame,
        NodeKind::Button { .. } if node.id == "prev" => skins.left,
        NodeKind::Button { .. } if node.id == "next" => skins.right,
        NodeKind::Button {
            mode: ButtonMode::Toggle,
            ..
        } if node.rect[2] - node.rect[0] <= 24 => skins.toggle,
        NodeKind::Button { .. } => skins.push,
        NodeKind::Slider { .. } => skins.slider,
        _ => None,
    };
    let Some(source) = source else {
        return;
    };
    let width = node.rect[2] - node.rect[0];
    let height = node.rect[3] - node.rect[1];
    let images: Vec<_> = if is_image(source) {
        vec![source]
    } else {
        source.children.iter().filter(|child| is_image(child)).collect()
    };
    node.children.splice(..0, images.into_iter().cloned());
    resize_images(node, width, height, false);
}

fn resize_images(node: &mut LayoutNode, width: i32, height: i32, vertical: bool) {
    let slider = matches!(node.kind, NodeKind::Slider { .. });
    for image in node.children.iter_mut().filter(|image| is_image(image)) {
        image.rect = match (slider && image.role == 1, vertical) {
            (true, false) => [0, 0, 12, height],
            (true, true) => [0, 0, width, 18],
            _ => [0, 0, width, height],
        };
    }
}

/// CONV-062 (Q-2155): in an older client's options layout, each page, control and command row naming a control the
/// layout lacks is turned off (left out), with one warning per row, so the engine binds nothing it cannot find.
fn turn_off_absent(doc: &mut Table, layout: &LayoutNode, report: &mut Report) {
    let name = doc
        .get("name")
        .and_then(Value::as_str)
        .unwrap_or_default()
        .to_owned();
    let root = match doc.get("root").and_then(Value::as_str) {
        Some(path) => match layout.find_path(path.split('/')) {
            Some(root) => root,
            None => return,
        },
        None => layout,
    };
    let lists: [(&str, &[&str]); 3] = [
        ("pages", &["group"]),
        ("controls", &["control", "commit", "prev", "next", "label"]),
        ("commands", &["control"]),
    ];
    for (list, fields) in lists {
        let Some(Value::Array(rows)) = doc.get_mut(list) else {
            continue;
        };
        rows.retain(|row| {
            let absent: Vec<&str> = fields
                .iter()
                .filter_map(|field| row.get(*field).and_then(Value::as_str))
                .filter(|path| root.find_path(path.split('/')).is_none())
                .collect();
            if absent.is_empty() {
                return true;
            }
            let what = ["id", "setting", "command"]
                .iter()
                .find_map(|key| row.get(*key).and_then(Value::as_str))
                .unwrap_or_default();
            report.warnings.insert(Warning {
                file: HELPER.into(),
                class: WarningClass::Absent,
                reason: format!(
                    "{name}: the options layout has no {}: the {list} row {what} is turned off (CONV-062)",
                    absent.join(", ")
                ),
            });
            false
        });
    }
}

pub(crate) fn unresolved_paths(doc: &Table, layout: &LayoutNode) -> BTreeSet<String> {
    let name = doc.get("name").and_then(Value::as_str).unwrap_or_default();
    let mut unresolved = BTreeSet::new();
    let mut check = |root: &LayoutNode, path: &str, kind: &str| {
        let resolved = root.find_path(path.split('/'));
        if !resolved.is_some_and(|node| match kind {
            "toggle" => matches!(
                node.kind,
                NodeKind::Button {
                    mode: ButtonMode::Toggle,
                    ..
                }
            ),
            "push" => matches!(
                node.kind,
                NodeKind::Button {
                    mode: ButtonMode::Push,
                    ..
                }
            ),
            "tree" => matches!(node.kind, NodeKind::Tree),
            "group" => is_group(node),
            _ => true,
        }) {
            unresolved.insert(format!("{name}: {path} ({kind})"));
        }
    };
    let root = doc
        .get("root")
        .and_then(Value::as_str)
        .and_then(|path| {
            check(layout, path, "path");
            layout.find_path(path.split('/'))
        })
        .unwrap_or(layout);
    if let Some(tab) = doc.get("tab").and_then(Value::as_str) {
        check(layout, tab, "toggle");
    }
    if let Some(hide) = doc.get("hide").and_then(Value::as_array) {
        for path in hide.iter().filter_map(Value::as_str) {
            check(layout, path, "group");
        }
    }
    for page in entries(doc, "pages") {
        if let Some(group) = page.get("group").and_then(Value::as_str) {
            check(root, group, "group");
        }
        if let Some(selector) = page.get("selector").and_then(Value::as_table) {
            check_fields(selector, &["button", "tree"], layout, &mut check);
            if let Some(path) = selector.get("template").and_then(Value::as_str) {
                check(layout, path, "toggle");
            }
        }
        if let Some(generate) = page.get("generate").and_then(Value::as_table) {
            check_fields(generate, &["area", "scroll", "template"], root, &mut check);
        }
    }
    for control in entries(doc, "controls") {
        if let Some(path) = control.get("control").and_then(Value::as_str) {
            let kind = match control.get("kind").and_then(Value::as_str) {
                Some("toggle") => "toggle",
                _ => "path",
            };
            check(root, path, kind);
        }
        check_fields(control, &["commit", "prev", "next", "label"], root, &mut check);
    }
    for command in entries(doc, "commands") {
        if let Some(path) = command.get("control").and_then(Value::as_str) {
            check(root, path, "push");
        }
    }
    if let Some(stats) = doc.get("stats_line").and_then(Value::as_table) {
        check_fields(stats, &["control"], root, &mut check);
    }
    unresolved
}

fn entries<'a>(doc: &'a Table, key: &str) -> impl Iterator<Item = &'a Table> {
    doc.get(key)
        .and_then(Value::as_array)
        .into_iter()
        .flatten()
        .filter_map(Value::as_table)
}

fn check_fields(
    doc: &Table,
    fields: &[&str],
    root: &LayoutNode,
    check: &mut impl FnMut(&LayoutNode, &str, &str),
) {
    for field in fields {
        if let Some(path) = doc.get(*field).and_then(Value::as_str) {
            let kind = match *field {
                "tree" => "tree",
                "commit" | "prev" | "next" => "push",
                _ => "path",
            };
            check(root, path, kind);
        }
    }
}

#[cfg(test)]
mod tests {
    use cs_profile::settings_schema::{Scope, SettingType};

    use super::*;

    /// One layout node in the `.cslayout` form (LAY §2), with the fields its kind needs.
    fn node(kind: &str, id: &str, rect: [i32; 4], children: Vec<Table>) -> Table {
        let mut node = Table::from_iter([
            ("id".into(), id.into()),
            ("rect".into(), Value::try_from(rect).unwrap()),
        ]);
        let kind = match kind {
            "toggle" | "push" => {
                node.insert("mode".into(), kind.into());
                "button"
            }
            "text" => {
                node.insert(
                    "font".into(),
                    toml::toml! { role = "ui"
                    size = 11 }
                    .into(),
                );
                "text"
            }
            other => other,
        };
        node.insert("kind".into(), kind.into());
        if !children.is_empty() {
            node.insert("children".into(), Value::try_from(children).unwrap());
        }
        node
    }

    fn leaves(kind: &str, ids: &[&str]) -> Vec<Table> {
        ids.iter()
            .map(|id| node(kind, id, [0, 0, 20, 20], Vec::new()))
            .collect()
    }

    fn layout_bytes(root: Table) -> Vec<u8> {
        let doc = Table::from_iter([
            ("format".into(), 1.into()),
            ("design_size".into(), Value::try_from([1024, 768]).unwrap()),
            ("root".into(), root.into()),
        ]);
        toml::to_string(&doc).unwrap().into_bytes()
    }

    /// MAP-542 (Q-2271): the helper's `btn_up` and `btn_down` are the guide's pair, named by path. In a layout with
    /// both pairs, as the stock one has, `group_help_menu`'s comes after the guide's, so a search by name finds the
    /// help menu's; the paths name the guide's, and no helper id names the help menu's, which keep their own scroll.
    #[test]
    fn map_542_q_2271_the_guide_arrows_are_named_by_path() {
        let values = crate::profile::npc::values(true).unwrap();
        let ids = values["nqp"]["windows"]["helper"]["ids"].as_table().unwrap();
        assert_eq!(ids["btn_up"].as_str(), Some("group_questguide/btn_up"));
        assert_eq!(ids["btn_down"].as_str(), Some("group_questguide/btn_down"));
        assert!(!ids.values().any(|path| {
            path.as_str()
                .is_some_and(|path| path.starts_with("group_help_menu/"))
        }));

        let pair = |up: [i32; 4], down: [i32; 4]| {
            vec![
                node("push", "btn_up", up, Vec::new()),
                node("push", "btn_down", down, Vec::new()),
            ]
        };
        let root = vec![
            node(
                "window",
                "group_questguide",
                [10, 40, 390, 480],
                pair([369, 163, 385, 179], [369, 186, 385, 202]),
            ),
            node(
                "window",
                "group_help_menu",
                [10, 40, 110, 400],
                pair([90, 40, 106, 56], [90, 380, 106, 396]),
            ),
        ];
        let layout = layout::read(&layout_bytes(node("window", "helper", [0, 0, 400, 500], root))).unwrap();
        for (role, rect) in [
            ("btn_up", [369, 163, 385, 179]),
            ("btn_down", [369, 186, 385, 202]),
        ] {
            let path = ids[role].as_str().unwrap();
            let found = layout.root.find_path(path.split('/')).unwrap();
            assert_eq!(found.id, role);
            assert_eq!(found.rect, rect, "{role} names the guide's");
        }
    }

    /// A synthetic helper layout with the groups and controls 51l §4 and 51t §1 name, as the layout converter
    /// writes them; the sound page also has the `btn_state_talk` that MAP-463 says is absent.
    /// CONV-062 (Q-2155): an older client's options layout that lacks controls turns off the page, control and
    /// command rows that bind them, one warning each; what remains resolves. A layout with every control turns off
    /// nothing.
    #[test]
    fn conv_062_an_older_options_layout_turns_off_the_rows_it_lacks() {
        fn remove(node: &mut LayoutNode, id: &str) {
            node.children.retain(|child| child.id != id);
            for child in &mut node.children {
                remove(child, id);
            }
        }
        let doc: Table = toml::from_str(include_str!("settings/helper.toml")).unwrap();
        // As `write_helper` does before it turns anything off.
        let mut full = helper_layout();
        expose_helper_close(&mut full.root).unwrap();
        let mut report = Report::new(Default::default(), Default::default(), Default::default());
        let mut unchanged = doc.clone();
        turn_off_absent(&mut unchanged, &full.root, &mut report);
        assert_eq!(unchanged, doc);
        assert!(report.warnings.is_empty());

        let mut older = full.clone();
        for id in ["btn_font_clean", "btn_state_movie", "group_option_pet"] {
            remove(&mut older.root, id);
        }
        let mut turned = doc.clone();
        turn_off_absent(&mut turned, &older.root, &mut report);
        assert!(
            unresolved_paths(&turned, &older.root).is_empty(),
            "{:?}",
            unresolved_paths(&turned, &older.root)
        );
        let column = |list: &str, key: &str| -> Vec<String> {
            entries(&turned, list)
                .filter_map(|row| row.get(key).and_then(Value::as_str).map(str::to_owned))
                .collect()
        };
        assert_eq!(column("pages", "id"), ["game", "graphic", "sound"]);
        assert_eq!(column("commands", "command"), ["apply", "close"]);
        let settings = column("controls", "setting");
        assert!(
            !settings
                .iter()
                .any(|setting| setting == "custom.play_movies" || setting.starts_with("familiar."))
        );
        assert_eq!(settings.len(), entries(&doc, "controls").count() - 5);
        // One warning per row: the pet page, the movie toggle, the four pet controls and the font button.
        assert_eq!(report.warnings.len(), 7, "{:?}", report.warnings);
        assert!(report.warnings.iter().any(|warning| warning.reason
            == "helper: the options layout has no group_option_grapic/btn_font_clean: the commands row clear_glyphs is \
                turned off (CONV-062)"));
    }

    fn helper_layout() -> Layout {
        let group = |id: &str, rect, children| node("window", id, rect, children);
        let mut game = leaves(
            "toggle",
            &[
                "btn_state_seed",
                "btn_state_quest",
                "btn_state_trade",
                "btn_state_party",
                "btn_state_whisper",
                "btn_state_chat",
                "btn_state_infomation",
                "btn_state_minimenu",
                "btn_state_input",
            ],
        );
        game.extend(leaves("static", &["scroll_buff_line"]));
        game.extend(leaves("text", &["txt_BuffLine"]));
        let mut graphic = leaves(
            "toggle",
            &[
                "btn_state_weaponeffect",
                "btn_state_shadow",
                "btn_state_movie",
                "btn_state_windowmode",
            ],
        );
        graphic.extend(leaves("static", &["scroll_sight"]));
        graphic.extend(leaves(
            "push",
            &["btn_left_resolution", "btn_right_resolution", "btn_font_clean"],
        ));
        graphic.push(node(
            "image",
            "img_back_resolution",
            [0, 0, 60, 20],
            leaves("text", &["str_output_resolution"]),
        ));
        let sound = leaves(
            "toggle",
            &[
                "btn_state_bgm",
                "btn_state_effectsound",
                "btn_state_duplication",
                "btn_state_talk",
            ],
        );
        let mut pet = leaves("toggle", &["btn_pet_balloon", "btn_pet_count_loot"]);
        pet.extend(leaves("static", &["edit_pet_loot_money", "scroll_pet_alpha"]));
        pet.extend(leaves("push", &["btn_pet_loot_money"]));
        let mut option = vec![
            group("group_option_game", [0, 0, 200, 300], game),
            group("group_option_grapic", [0, 0, 200, 300], graphic),
            group("group_option_sound", [0, 0, 200, 300], sound),
            group("group_option_pet", [0, 0, 200, 300], pet),
        ];
        option.extend(leaves("text", &["txt_frame_ver"]));
        option.extend(leaves("push", &["btn_save"]));
        let menu = vec![
            node("tree", "tree_help_menu", [9, 33, 100, 300], Vec::new()),
            node("toggle", "btn_help_menu_default", [0, 0, 90, 25], Vec::new()),
        ];
        let mut root = leaves("area", &[]);
        root.extend(leaves(
            "toggle",
            &[
                "btn_questlist",
                "btn_help",
                "btn_story",
                "btn_questguide",
                "btn_option",
            ],
        ));
        root.extend([
            group("group_questlist", [10, 40, 390, 480], Vec::new()),
            group("group_help_menu", [10, 40, 110, 400], menu),
            group(
                "group_help_sub_menu",
                [120, 40, 390, 480],
                vec![node("tree", "tree_help", [0, 0, 100, 100], Vec::new())],
            ),
            group("group_questguide", [10, 40, 390, 480], Vec::new()),
            group("group_option", [120, 40, 390, 480], option),
            // Not a window: never hidden.
            node("static", "group_note", [0, 0, 10, 10], Vec::new()),
            node("push", "btn_close", [370, 45, 390, 65], Vec::new()),
            node("image", "img_seed", [0, 0, 40, 40], Vec::new()),
            node("image", "img_misel", [0, 0, 40, 40], Vec::new()),
        ]);
        root.extend(leaves("text", &["str_seed", "str_seed_back"]));
        layout::read(&layout_bytes(node("window", "helper", [0, 0, 400, 500], root))).unwrap()
    }

    fn controls(window: &Value) -> BTreeMap<String, Table> {
        window["controls"]
            .as_array()
            .unwrap()
            .iter()
            .map(|control| {
                let control = control.as_table().unwrap().clone();
                let key = control
                    .get("control")
                    .or_else(|| control.get("prev"))
                    .and_then(Value::as_str)
                    .unwrap()
                    .to_owned();
                (key, control)
            })
            .collect()
    }

    const ALL_WRITTEN: Written = Written {
        defaults: true,
        helper: true,
        setup: true,
    };

    /// The window registry asset of `registry` (TOML), as the layout converter writes it.
    fn registry_asset(registry: &str) -> ValidatedAsset {
        ValidatedAsset::new(Asset {
            id: registry::ASSET_ID.parse().unwrap(),
            kind: AssetKind::Profile,
            role: Role::Client,
            bytes: registry.as_bytes().to_vec(),
        })
        .unwrap()
    }

    // KOP-140 (CONV-062): a client whose windows have no helper layout still gets the settings file with the KOP-141
    // defaults, ranges and scopes, the KOP-142 custom settings, the KOP-145 messages, MAP-458's exit-menu button and
    // MAP-473's resolution filter, read by the pinned settings parser. The helper window, its layouts, the setup
    // window, their registry rows and the helper's journal and screen entries are left out, each reported once.
    #[test]
    fn kop_140_settings_defaults_without_the_helper_window() {
        let registry = "[exit_menu]\nlayout = \"ui/exit.cslayout\"\n";
        let exit = layout::read(&layout_bytes(node(
            "window",
            "exit",
            [0, 0, 100, 100],
            leaves("push", &["btn_option"]),
        )))
        .unwrap();
        let mut package = Package::default();
        package
            .add(vec![
                registry_asset(registry),
                layout_asset("ui/exit.cslayout", &exit).unwrap(),
            ])
            .unwrap();
        let mut report = Report::new(Default::default(), Default::default(), Default::default());
        assert_eq!(
            write(&mut package, &mut report).unwrap(),
            Written {
                defaults: true,
                helper: false,
                setup: false,
            }
        );

        let read = |id: &str| package.asset(&id.parse().unwrap()).unwrap().bytes.clone();
        let profile = Profile::defaults(
            &engine::profile_schema().unwrap(),
            &engine::engine_tables().unwrap(),
        );
        let windows = registry::read(&read(registry::ASSET_ID)).unwrap();
        let settings = engine::settings::parse(&read(engine::settings::FILE), &profile, &windows).unwrap();
        let default = |key: &str| settings.schema[key].default.clone();
        assert_eq!(
            default("video.resolution"),
            Some(Value::Array(vec![1024.into(), 768.into()]))
        );
        assert_eq!(default("video.window_mode"), Some(Value::from("windowed")));
        assert_eq!(default("effects.primitive_limit"), Some(Value::from(2000)));
        assert_eq!(default("custom.pet_alpha"), Some(Value::from(80)));
        assert_eq!(settings.locked["interface.damage_numbers"], Value::Boolean(false));
        let document: Table = toml::from_slice(&read(engine::settings::FILE)).unwrap();
        let expected: Table = toml::from_str(DEFAULTS).unwrap();
        assert_eq!(document, expected);
        assert_eq!(
            document["resolution_filter"]["width"],
            Value::try_from([1024, 16384]).unwrap()
        );
        assert_eq!(document["exit_menu_options"].as_str(), Some("btn_option"));
        assert!(!document.contains_key("window"));

        // Nothing of the helper or the setup window: the registry is as converted.
        assert_eq!(read(registry::ASSET_ID), registry.as_bytes());
        for id in [
            SETUP,
            HELPER_LAYOUTS[0],
            HELPER_LAYOUTS[1],
            JOURNAL_FILE,
            SCREENS_FILE,
        ] {
            assert!(package.asset(&id.parse().unwrap()).is_none(), "{id}");
        }
        assert!(report.helper_hidden_groups.is_empty());
        assert_eq!(report.settings_unresolved, BTreeSet::new());
        let absent: Vec<_> = report
            .warnings
            .iter()
            .filter(|warning| warning.class == WarningClass::Absent)
            .map(|warning| (warning.file.as_str(), warning.reason.split(':').next().unwrap()))
            .collect();
        assert_eq!(absent, [(HELPER, "KOP-143"), (SETUP, "KOP-144")]);
        for file in [HELPER, SETUP] {
            assert!(
                report
                    .warnings
                    .iter()
                    .any(|warning| warning.file == file && warning.reason.ends_with("(CONV-062)")),
                "{file}"
            );
        }
    }

    // KOP-140: without the window registry (no layouts converted) nothing is written.
    #[test]
    fn kop_140_nothing_without_the_window_registry() {
        let mut package = Package::default();
        let mut report = Report::new(Default::default(), Default::default(), Default::default());
        assert_eq!(write(&mut package, &mut report).unwrap(), Written::default());
        assert!(package.asset(&engine::settings::FILE.parse().unwrap()).is_none());
        assert!(report.warnings.is_empty());
    }

    // MAP-450 to MAP-459, MAP-463 and MAP-471, MAP-473 to MAP-477: a synthetic converted helper layout and exit
    // menus through the settings writer; the written settings file passes the engine's settings parser.
    #[test]
    fn map_450_to_477_settings_windows_from_a_synthetic_helper() {
        let mut package = Package::default();
        let registry = "[helper]\nlayout = \"ui/co_seed_helper_us.cslayout\"\n\n[exit_menu]\nlayout = { 1 = \"ui/exit_karus.cslayout\", 2 = \"ui/exit_elmorad.cslayout\" }\n";
        let exit = |option: bool| {
            let children = if option {
                leaves("push", &["btn_option"])
            } else {
                Vec::new()
            };
            layout::read(&layout_bytes(node("window", "exit", [0, 0, 100, 100], children))).unwrap()
        };
        package
            .add(vec![
                ValidatedAsset::new(Asset {
                    id: registry::ASSET_ID.parse().unwrap(),
                    kind: AssetKind::Profile,
                    role: Role::Client,
                    bytes: registry.as_bytes().to_vec(),
                })
                .unwrap(),
                layout_asset("ui/co_seed_helper_us.cslayout", &helper_layout()).unwrap(),
                layout_asset("ui/exit_karus.cslayout", &exit(true)).unwrap(),
                layout_asset("ui/exit_elmorad.cslayout", &exit(false)).unwrap(),
            ])
            .unwrap();
        let mut report = Report::new(Default::default(), Default::default(), Default::default());
        assert_eq!(write(&mut package, &mut report).unwrap(), ALL_WRITTEN);

        // MAP-463: every path resolves but the exit menu without `btn_option`; `btn_state_talk` is reported.
        assert_eq!(
            report.settings_unresolved,
            BTreeSet::from(["ui/exit_elmorad.cslayout: btn_option".to_owned()])
        );
        assert!(
            report
                .warnings
                .iter()
                .any(|warning| warning.reason == "MAP-463: unexpected btn_state_talk")
        );
        // With the helper layout nothing is left out (KOP-140).
        assert!(
            report
                .warnings
                .iter()
                .all(|warning| warning.class != WarningClass::Absent)
        );
        // MAP-451: the root's other `group_` windows, in layout order.
        assert_eq!(
            report.helper_hidden_groups,
            ["group_questlist", "group_help_sub_menu", "group_questguide"]
        );

        // MAP-450 and MAP-459: the helper has one layout per nation; the setup window is registered.
        let read = |id: &str| package.asset(&id.parse().unwrap()).unwrap().bytes.clone();
        let windows: Table = toml::from_slice(&read(registry::ASSET_ID)).unwrap();
        assert_eq!(windows["helper"]["layout"]["1"].as_str(), Some(HELPER_LAYOUTS[0]));
        assert_eq!(windows["helper"]["layout"]["2"].as_str(), Some(HELPER_LAYOUTS[1]));
        assert_eq!(
            windows["settings"]["layout"].as_str(),
            Some("ui/ko_setup.cslayout")
        );
        for (path, text, shown) in [
            (HELPER_LAYOUTS[0], "ko.text.7437", "img_seed"),
            (HELPER_LAYOUTS[1], "ko.text.7438", "img_misel"),
        ] {
            let helper = layout::read(&read(path)).unwrap();
            let NodeKind::Text(title) = &helper.root.find_child("str_seed").unwrap().kind else {
                panic!("str_seed");
            };
            assert_eq!(title.text, Some(TextValue::Id(strings_id(text))));
            for image in ["img_seed", "img_misel"] {
                assert_eq!(helper.root.find_child(image).unwrap().hidden, image != shown);
            }
            // The shared close button also lies in the options group, in its space.
            let close = helper.root.find_path(["group_option", "btn_close"]).unwrap();
            assert_eq!(close.rect, [250, 5, 270, 25]);
        }
        assert!(package.asset(&SETUP.parse().unwrap()).is_some());

        let bytes = read(engine::settings::FILE);
        let doc: Table = toml::from_slice(&bytes).unwrap();
        let helper = &doc["window"][0];
        // MAP-451.
        for (key, value) in [
            ("name", Value::from("helper")),
            ("root", "group_option".into()),
            ("tab", "btn_option".into()),
            ("open_on", Value::Array(Vec::new())),
            ("on_close", "apply".into()),
            ("on_page_change", "keep".into()),
            ("reopen", "first".into()),
            ("on_close_by", toml::toml! { toggle = "discard" }.into()),
            (
                "hide",
                Value::try_from(["group_questlist", "group_help_sub_menu", "group_questguide"]).unwrap(),
            ),
        ] {
            assert_eq!(helper[key], value, "{key}");
        }
        let pages = helper["pages"].as_array().unwrap();
        for (entry, (page, (id, group, title))) in pages
            .iter()
            .zip([
                ("game", "group_option_game", "ko.text.7351"),
                ("graphic", "group_option_grapic", "ko.text.7352"),
                ("sound", "group_option_sound", "ko.text.7353"),
                ("pet", "group_option_pet", "ko.text.7354"),
            ])
            .enumerate()
        {
            assert_eq!(page["id"].as_str(), Some(id));
            assert_eq!(page["group"].as_str(), Some(group));
            assert_eq!(page["title"].as_str(), Some(title));
            let selector = &page["selector"];
            assert_eq!(
                selector["template"].as_str(),
                Some("group_help_menu/btn_help_menu_default")
            );
            assert_eq!(selector["origin"], Value::try_from([12, 33]).unwrap());
            assert_eq!(selector["step"], Value::try_from([0, 40]).unwrap());
            assert_eq!(selector["entry"].as_integer(), Some(entry as i64));
            assert_eq!(selector["mark"].as_str(), Some("chosen"));
        }
        let commands: Vec<_> = helper["commands"]
            .as_array()
            .unwrap()
            .iter()
            .map(|row| (row["control"].as_str().unwrap(), row["command"].as_str().unwrap()))
            .collect();
        assert_eq!(
            commands,
            [
                ("btn_save", "apply"),
                ("btn_close", "close"),
                ("group_option_grapic/btn_font_clean", "clear_glyphs")
            ]
        );
        // MAP-456.
        assert_eq!(
            helper["stats_line"],
            toml::toml! { control = "txt_frame_ver"
            text = "ko.text.7441"
            interval = 1 }
            .into()
        );
        // MAP-452 to MAP-455: each control's kind and setting.
        let helper_controls = controls(helper);
        let expected = [
            (
                "group_option_game/btn_state_seed",
                "toggle",
                "helper.mute_messages",
            ),
            (
                "group_option_game/btn_state_quest",
                "toggle",
                "helper.mute_quest_talks",
            ),
            (
                "group_option_game/btn_state_trade",
                "toggle",
                "social.refuse_trade",
            ),
            (
                "group_option_game/btn_state_party",
                "toggle",
                "social.refuse_party",
            ),
            (
                "group_option_game/btn_state_whisper",
                "toggle",
                "social.block_whispers",
            ),
            (
                "group_option_game/btn_state_chat",
                "toggle",
                "interface.chat_enabled",
            ),
            (
                "group_option_game/btn_state_infomation",
                "toggle",
                "interface.info_enabled",
            ),
            (
                "group_option_game/btn_state_minimenu",
                "toggle",
                "interface.mini_menu",
            ),
            (
                "group_option_game/btn_state_input",
                "toggle",
                "custom.buff_line_unlocked",
            ),
            (
                "group_option_game/scroll_buff_line",
                "slider",
                "interface.buffs_per_row",
            ),
            (
                "group_option_game/txt_BuffLine",
                "value",
                "interface.buffs_per_row",
            ),
            (
                "group_option_grapic/btn_state_weaponeffect",
                "toggle",
                "effects.weapon_effects",
            ),
            ("group_option_grapic/btn_state_shadow", "toggle", "video.shadows"),
            (
                "group_option_grapic/btn_state_movie",
                "toggle",
                "custom.play_movies",
            ),
            (
                "group_option_grapic/scroll_sight",
                "slider",
                "video.view_distance",
            ),
            (
                "group_option_grapic/btn_state_windowmode",
                "toggle",
                "video.window_mode",
            ),
            (
                "group_option_grapic/btn_left_resolution",
                "stepper",
                "video.resolution",
            ),
            ("group_option_sound/btn_state_bgm", "toggle", "audio.music"),
            (
                "group_option_sound/btn_state_effectsound",
                "toggle",
                "audio.effects",
            ),
            (
                "group_option_sound/btn_state_duplication",
                "toggle",
                "custom.sound_duplicate",
            ),
            (
                "group_option_pet/btn_pet_balloon",
                "toggle",
                "familiar.hide_balloons",
            ),
            (
                "group_option_pet/btn_pet_count_loot",
                "toggle",
                "familiar.loot_stackable",
            ),
            (
                "group_option_pet/edit_pet_loot_money",
                "number",
                "familiar.loot_min_value",
            ),
            ("group_option_pet/scroll_pet_alpha", "slider", "custom.pet_alpha"),
        ];
        assert_eq!(helper_controls.len(), expected.len());
        for (control, kind, setting) in expected {
            let row = &helper_controls[control];
            assert_eq!(row["kind"].as_str(), Some(kind), "{control}");
            assert_eq!(row["setting"].as_str(), Some(setting), "{control}");
        }
        let control = |name: &str| &helper_controls[&format!("group_option_{name}")];
        for name in [
            "game/btn_state_chat",
            "game/btn_state_infomation",
            "game/btn_state_minimenu",
        ] {
            assert_eq!(control(name)["on"].as_bool(), Some(false), "{name}");
            assert_eq!(control(name)["off"].as_bool(), Some(true), "{name}");
        }
        let input = control("game/btn_state_input");
        assert_eq!(input["immediate"].as_bool(), Some(true));
        assert_eq!(
            input["click_sets"],
            Value::try_from([toml::toml! { setting = "interface.buffs_per_row"
            value = 20 }])
            .unwrap()
        );
        let buffs = control("game/scroll_buff_line");
        assert_eq!(buffs["positions"], Value::try_from([0, 20]).unwrap());
        assert_eq!(
            buffs["enable_if"],
            toml::toml! { setting = "custom.buff_line_unlocked"
            equals = true }
            .into()
        );
        assert_eq!(
            control("game/txt_BuffLine")["format"].as_str(),
            Some("ko.settings.number")
        );
        let sight = control("grapic/scroll_sight");
        assert_eq!(sight["positions"], Value::try_from([0, 384]).unwrap());
        assert_eq!(sight["offset"].as_integer(), Some(128));
        assert_eq!(sight["scale"].as_integer(), Some(1));
        let window_mode = control("grapic/btn_state_windowmode");
        assert_eq!(window_mode["on"].as_str(), Some("windowed"));
        assert_eq!(window_mode["off"].as_str(), Some("fullscreen"));
        let stepper = control("grapic/btn_left_resolution");
        assert_eq!(
            stepper["next"].as_str(),
            Some("group_option_grapic/btn_right_resolution")
        );
        assert_eq!(
            stepper["label"].as_str(),
            Some("group_option_grapic/img_back_resolution/str_output_resolution")
        );
        assert_eq!(stepper["format"].as_str(), Some("ko.settings.resolution"));
        assert_eq!(stepper["wrap"].as_bool(), Some(false));
        assert_eq!(
            control("pet/edit_pet_loot_money")["commit"].as_str(),
            Some("group_option_pet/btn_pet_loot_money")
        );
        let alpha = control("pet/scroll_pet_alpha");
        assert_eq!(alpha["positions"], Value::try_from([0, 10]).unwrap());
        assert_eq!(alpha["offset"].as_integer(), Some(0));
        // The help menu shares the selector's template and position (MAP-702, checked by MAP-463).
        let journal: Table = toml::from_slice(&read(JOURNAL_FILE)).unwrap();
        let menu = &journal["nqp"]["helper"]["help_menu"];
        assert_eq!(menu["origin"], Value::try_from([12, 33]).unwrap());
        assert_eq!(menu["step"], Value::try_from([0, 40]).unwrap());

        // MAP-459, MAP-471 and MAP-476: the setup window.
        let setup = &doc["window"][1];
        assert_eq!(setup["name"].as_str(), Some("settings"));
        assert_eq!(
            setup["open_on"],
            Value::try_from(["options", "exit_menu"]).unwrap()
        );
        assert_eq!(setup["on_close"].as_str(), Some("discard"));
        let setup_controls = controls(setup);
        for (quality, values) in [("chr", "characters"), ("obj", "objects"), ("ter", "terrain")] {
            for (choice, value) in [("high", "high"), ("low", "medium")] {
                let row = &setup_controls[&format!("page_setup/rad_tex_{quality}_{choice}")];
                assert_eq!(row["kind"].as_str(), Some("radio"));
                let setting = format!("video.texture_quality_{values}");
                assert_eq!(row["setting"].as_str(), Some(setting.as_str()));
                assert_eq!(row["value"].as_str(), Some(value));
            }
        }
        for (control, setting, positions) in [
            ("sld_view", "video.view_distance", [128, 512]),
            ("sld_sound_distance", "audio.effect_distance", [20, 48]),
            ("sld_effect_count", "effects.primitive_limit", [1000, 2000]),
        ] {
            let row = &setup_controls[&format!("page_setup/{control}")];
            assert_eq!(row["setting"].as_str(), Some(setting));
            assert_eq!(row["positions"], Value::try_from(positions).unwrap());
        }
        for (control, setting) in [
            ("chk_shadow", "video.shadows"),
            ("chk_bgm", "audio.music"),
            ("chk_effect_sound", "audio.effects"),
            ("chk_duplicate", "custom.sound_duplicate"),
            ("chk_window_cursor", "interface.cursor"),
            ("chk_window_mode", "video.window_mode"),
            ("chk_weapon_effect", "effects.weapon_effects"),
        ] {
            let row = &setup_controls[&format!("page_setup/{control}")];
            assert_eq!(row["kind"].as_str(), Some("toggle"), "{control}");
            assert_eq!(row["setting"].as_str(), Some(setting), "{control}");
        }
        let cursor = &setup_controls["page_setup/chk_window_cursor"];
        assert_eq!(cursor["on"].as_str(), Some("system"));
        assert_eq!(cursor["off"].as_str(), Some("image"));
        let commands: BTreeMap<_, _> = setup["commands"]
            .as_array()
            .unwrap()
            .iter()
            .map(|row| (row["control"].as_str().unwrap(), row["command"].as_str().unwrap()))
            .collect();
        assert_eq!(commands["btn_ok"], "ok");
        assert_eq!(commands["btn_cancel"], "cancel");
        assert_eq!(commands["btn_save_start"], "ok");

        // MAP-458, MAP-473, MAP-474, MAP-475 and MAP-477.
        assert_eq!(doc["exit_menu_options"].as_str(), Some("btn_option"));
        assert_eq!(doc["display_confirm_time"].as_integer(), Some(15));
        assert_eq!(
            doc["messages"]["settings.display_confirm"].as_str(),
            Some("ko.settings.display_confirm")
        );
        assert_eq!(
            doc["resolution_filter"],
            toml::toml! { width = [1024, 16384]
            height = [768, 16384] }
            .into()
        );
        let defaults = defaults().unwrap();
        assert_eq!(defaults["video.window_mode"].as_str(), Some("windowed"));
        assert_eq!(
            defaults["video.resolution"],
            Value::try_from([1024, 768]).unwrap()
        );
        assert_eq!(
            defaults["video.texture_quality_characters"].as_str(),
            Some("medium")
        );

        // The written file and registry pass the engine's settings parser.
        let profile = Profile::defaults(
            &engine::profile_schema().unwrap(),
            &engine::engine_tables().unwrap(),
        );
        let registry = registry::read(&read(registry::ASSET_ID)).unwrap();
        let parsed = engine::settings::parse(&bytes, &profile, &registry).unwrap();
        assert_eq!(
            parsed.schema["video.window_mode"].default,
            Some("windowed".into())
        );
    }

    /// KOP-143: the in-world options page is the `helper` window: one layout per nation, the two copies of the
    /// converted helper differing only in `str_seed` and `str_seed_back` (`ko.text.7437` for nation 1, 7438 for
    /// nation 2) and in which portrait is hidden (`img_misel` in nation 1's, `img_seed` in nation 2's), placed
    /// `centre` on `area_default`; its tabs are the quest list (first), help, story, guide and options, the options
    /// page reached by `btn_option`; `btn_state_seed` and `btn_state_quest` set the two helper mute settings. The
    /// synthetic helper layout goes through the layout writer and reader and the settings writer.
    #[test]
    fn kop_143_helper_window_per_nation_centred_with_its_tabs() {
        let mut package = Package::default();
        let registry = "[helper]\nlayout = \"ui/co_seed_helper_us.cslayout\"\n";
        package
            .add(vec![
                ValidatedAsset::new(Asset {
                    id: registry::ASSET_ID.parse().unwrap(),
                    kind: AssetKind::Profile,
                    role: Role::Client,
                    bytes: registry.as_bytes().to_vec(),
                })
                .unwrap(),
                layout_asset("ui/co_seed_helper_us.cslayout", &helper_layout()).unwrap(),
            ])
            .unwrap();
        let mut report = Report::new(Default::default(), Default::default(), Default::default());
        assert_eq!(write(&mut package, &mut report).unwrap(), ALL_WRITTEN);
        let read = |id: &str| package.asset(&id.parse().unwrap()).unwrap().bytes.clone();

        let windows: Table = toml::from_slice(&read(registry::ASSET_ID)).unwrap();
        let helper = &windows["helper"];
        assert_eq!(helper["layout"]["1"].as_str(), Some(HELPER_LAYOUTS[0]));
        assert_eq!(helper["layout"]["2"].as_str(), Some(HELPER_LAYOUTS[1]));
        assert_eq!(helper["place"].as_str(), Some("centre"));
        assert_eq!(helper["centre_on"].as_str(), Some("area_default"));
        registry::read(&read(registry::ASSET_ID)).unwrap();

        let mut copies = Vec::new();
        for (path, text, shown, hidden) in [
            (HELPER_LAYOUTS[0], "ko.text.7437", "img_seed", "img_misel"),
            (HELPER_LAYOUTS[1], "ko.text.7438", "img_misel", "img_seed"),
        ] {
            let mut helper = layout::read(&read(path)).unwrap();
            for id in ["str_seed", "str_seed_back"] {
                let NodeKind::Text(title) = &helper.root.find_child(id).unwrap().kind else {
                    panic!("{id}");
                };
                assert_eq!(title.text, Some(TextValue::Id(strings_id(text))), "{path} {id}");
                assert!(set_text(&mut helper.root, id, "ko.text.0"));
            }
            assert!(!helper.root.find_child(shown).unwrap().hidden, "{path} {shown}");
            assert!(helper.root.find_child(hidden).unwrap().hidden, "{path} {hidden}");
            for child in &mut helper.root.children {
                if child.id == "img_seed" || child.id == "img_misel" {
                    child.hidden = false;
                }
            }
            copies.push(layout::write(&helper).unwrap());
        }
        assert_eq!(
            copies[0], copies[1],
            "the copies differ only in the titles and the portrait"
        );

        let settings: Table = toml::from_slice(&read(engine::settings::FILE)).unwrap();
        let window = &settings["window"][0];
        assert_eq!(window["name"].as_str(), Some("helper"));
        assert_eq!(window["tab"].as_str(), Some("btn_option"));
        let window_controls = controls(window);
        assert_eq!(
            window_controls["group_option_game/btn_state_seed"]["setting"].as_str(),
            Some("helper.mute_messages")
        );
        assert_eq!(
            window_controls["group_option_game/btn_state_quest"]["setting"].as_str(),
            Some("helper.mute_quest_talks")
        );
        let journal: Table = toml::from_slice(&read(JOURNAL_FILE)).unwrap();
        let tabs: Vec<_> = journal["nqp"]["helper"]["tabs"]
            .as_array()
            .unwrap()
            .iter()
            .map(|tab| (tab["tab"].as_str().unwrap(), tab["button"].as_str().unwrap()))
            .collect();
        assert_eq!(
            tabs,
            [
                ("quests", "btn_questlist"),
                ("help", "btn_help"),
                ("story", "btn_story"),
                ("guide", "btn_questguide"),
                ("options", "btn_option"),
            ]
        );
    }

    fn strings_id(text: &str) -> cs_formats::strings::StringId {
        cs_formats::strings::StringId(text.to_owned())
    }

    // MAP-457: the converter's English settings strings; every message role converted content posts is defined, and
    // the three silent roles of 51l §7.5 are not mapped.
    #[test]
    fn map_457_settings_strings() {
        let strings = ko_strings(true).unwrap();
        assert_eq!(strings["ko.settings.resolution"], "{width} x {height}");
        assert_eq!(strings["ko.settings.number"], "{value}");
        assert!(strings.contains_key("ko.setup.title"));
        let doc: Table = toml::from_str(DEFAULTS).unwrap();
        let messages = doc["messages"].as_table().unwrap();
        for (role, string) in messages {
            assert_eq!(string.as_str(), Some(format!("ko.{role}").as_str()));
            assert!(strings.contains_key(string.as_str().unwrap()), "{role}");
        }
        for role in [
            "settings.save_failed",
            "settings.screenshot_saved",
            "settings.screenshot_failed",
        ] {
            assert!(!messages.contains_key(role), "{role}");
        }
        // The generated pages' labels are in the `settings` namespace (STR-003).
        let labels = labels().unwrap();
        assert!(labels.keys().all(|key| key.starts_with("settings.")));
        assert!(labels.contains_key("settings.label.video.window_mode"));

        // Every setting row of the written generated pages has its `settings.label.<key>`, and every value of an enum
        // row, as the pinned engine's settings schema declares them, its `settings.value.<key>.<value>` (Q-1622),
        // `input.confine_cursor`'s included since KOP-144 gives them (Q-1633).
        let settings = written_settings();
        let mut rows = 0;
        let mut unlabelled_values = BTreeSet::new();
        for window in settings.document["window"].as_array().unwrap() {
            for page in entries(window.as_table().unwrap(), "pages") {
                let Some(generate) = page.get("generate") else {
                    continue;
                };
                for key in generate["rows"]
                    .as_array()
                    .unwrap()
                    .iter()
                    .filter_map(Value::as_str)
                {
                    if key == "bindings" {
                        continue;
                    }
                    rows += 1;
                    assert!(labels.contains_key(&format!("settings.label.{key}")), "{key}");
                    if let SettingType::Enum(values) = &settings.schema[key].ty {
                        for value in values {
                            if !labels.contains_key(&format!("settings.value.{key}.{value}")) {
                                unlabelled_values.insert(key);
                            }
                        }
                    }
                }
            }
        }
        assert_eq!(rows, 31);
        assert_eq!(unlabelled_values, BTreeSet::new());
    }

    /// The settings file the writer writes from the synthetic helper, read by the pinned settings parser.
    fn written_settings() -> engine::settings::SettingsProfile {
        let mut package = Package::default();
        let registry = "[helper]\nlayout = \"ui/co_seed_helper_us.cslayout\"\n";
        package
            .add(vec![
                ValidatedAsset::new(Asset {
                    id: registry::ASSET_ID.parse().unwrap(),
                    kind: AssetKind::Profile,
                    role: Role::Client,
                    bytes: registry.as_bytes().to_vec(),
                })
                .unwrap(),
                layout_asset("ui/co_seed_helper_us.cslayout", &helper_layout()).unwrap(),
            ])
            .unwrap();
        let mut report = Report::new(Default::default(), Default::default(), Default::default());
        assert_eq!(write(&mut package, &mut report).unwrap(), ALL_WRITTEN);
        let read = |id: &str| package.asset(&id.parse().unwrap()).unwrap().bytes.clone();
        let profile = Profile::defaults(
            &engine::profile_schema().unwrap(),
            &engine::engine_tables().unwrap(),
        );
        let windows = registry::read(&read(registry::ASSET_ID)).unwrap();
        engine::settings::parse(&read(engine::settings::FILE), &profile, &windows).unwrap()
    }

    /// KOP-144 (Q-1622): the setup window's `controls` page generates the bindings, then the mouse, drag, edge-turn,
    /// cursor and screenshot rows in the spec's order; the two drag settings' labels and the value labels of
    /// `input.drag_motion` and (Q-1633) `input.confine_cursor` are the spec's texts. The written settings file goes through the pinned settings parser.
    #[test]
    fn kop_144_controls_page_rows_and_drag_labels() {
        let settings = written_settings();
        let setup = settings.document["window"]
            .as_array()
            .unwrap()
            .iter()
            .find(|window| window["name"].as_str() == Some("settings"))
            .unwrap();
        let controls = entries(setup.as_table().unwrap(), "pages")
            .find(|page| page["id"].as_str() == Some("controls"))
            .unwrap();
        let rows: Vec<_> = controls["generate"]["rows"]
            .as_array()
            .unwrap()
            .iter()
            .map(|row| row.as_str().unwrap())
            .collect();
        assert_eq!(
            rows,
            [
                "bindings",
                "input.mouse_scale",
                "input.wheel_scale",
                "input.invert_pitch",
                "input.hold_cursor_on_drag",
                "input.drag_motion",
                "input.edge_turn",
                "input.confine_cursor",
                "screenshot.hide_ui",
            ]
        );
        assert_eq!(
            settings.schema["input.drag_motion"].ty,
            SettingType::Enum(vec!["cursor".into(), "raw".into()])
        );
        let labels = labels().unwrap();
        for (id, text) in [
            (
                "settings.label.input.hold_cursor_on_drag",
                "Hold cursor while turning",
            ),
            ("settings.label.input.drag_motion", "Mouse turning input"),
            (
                "settings.value.input.drag_motion.cursor",
                "Pointer (with acceleration)",
            ),
            ("settings.value.input.drag_motion.raw", "Raw mouse"),
            // Q-1633: `input.confine_cursor`'s values.
            ("settings.value.input.confine_cursor.never", "Never"),
            ("settings.value.input.confine_cursor.fullscreen", "In full screen"),
            ("settings.value.input.confine_cursor.always", "Always"),
        ] {
            assert_eq!(labels[id], text, "{id}");
        }
    }

    /// The written settings document without its window entries, read by the pinned settings parser.
    fn settings() -> engine::settings::SettingsProfile {
        let profile = Profile::defaults(
            &engine::profile_schema().unwrap(),
            &engine::engine_tables().unwrap(),
        );
        engine::settings::parse(DEFAULTS.as_bytes(), &profile, &BTreeMap::new()).unwrap()
    }

    /// KOP-141 (51l): the ko1534 defaults, the effect limit's range, the locked damage numbers, the resolution filter,
    /// the display confirmation time and the session settings the stock client resets each start.
    #[test]
    fn kop_141_defaults_ranges_and_scopes() {
        let settings = settings();
        let default = |key: &str| settings.schema[key].default.clone();
        for (key, value) in [
            ("video.window_mode", Value::from("windowed")),
            ("video.resolution", Value::Array(vec![1024.into(), 768.into()])),
            ("video.vsync", true.into()),
            ("video.msaa", "off".into()),
            ("video.texture_quality_characters", "medium".into()),
            ("video.texture_quality_objects", "same".into()),
            ("video.texture_quality_terrain", "same".into()),
            ("effects.primitive_limit", 2000.into()),
            ("audio.music", true.into()),
            ("audio.effects", true.into()),
            ("interface.buffs_per_row", 0.into()),
            ("interface.cursor", "system".into()),
        ] {
            assert_eq!(default(key), Some(value), "{key}");
        }
        assert!(matches!(
            settings.schema["effects.primitive_limit"].ty,
            SettingType::Int {
                min: 1000,
                max: 2000,
                ..
            }
        ));
        assert_eq!(settings.locked["interface.damage_numbers"], Value::from(false));
        for key in [
            "interface.names",
            "interface.chat_enabled",
            "interface.info_enabled",
            "interface.mini_menu",
            "interface.buffs_per_row",
            "social.block_whispers",
            "social.refuse_trade",
            "social.refuse_party",
            "custom.play_movies",
            "custom.buff_line_unlocked",
            "custom.pet_alpha",
        ] {
            assert_eq!(settings.schema[key].scope, Scope::Session, "{key}");
        }
        let filter = &settings.document["resolution_filter"];
        assert_eq!(filter["width"], Value::Array(vec![1024.into(), 16384.into()]));
        assert_eq!(filter["height"], Value::Array(vec![768.into(), 16384.into()]));
        assert_eq!(settings.document["display_confirm_time"].as_integer(), Some(15));
    }

    /// KOP-142: the custom settings, their types, ranges, defaults and scopes.
    #[test]
    fn kop_142_custom_settings() {
        let settings = settings();
        for (key, default, scope) in [
            ("custom.play_movies", Value::from(true), Scope::Session),
            ("custom.buff_line_unlocked", false.into(), Scope::Session),
            ("custom.sound_duplicate", false.into(), Scope::Realm),
            ("custom.pet_alpha", 80.into(), Scope::Session),
        ] {
            let setting = &settings.schema[key];
            assert_eq!(setting.default, Some(default), "{key}");
            assert_eq!(setting.scope, scope, "{key}");
        }
        assert_eq!(settings.schema["custom.play_movies"].ty, SettingType::Bool);
        assert!(matches!(
            settings.schema["custom.pet_alpha"].ty,
            SettingType::Int { min: 0, max: 100, .. }
        ));
    }

    /// KOP-145 (MAP-457): the message roles name the `ko.settings.*` strings, whose English texts the profile
    /// sources give; the save and screenshot roles stay undefined.
    #[test]
    fn kop_145_messages() {
        let settings = settings();
        let messages = settings.document["messages"].as_table().unwrap();
        let strings = ko_strings(true).unwrap();
        for (role, text) in [
            (
                "display_confirm",
                "Keep this display setting? It is reverted in {seconds} seconds.",
            ),
            (
                "display_failed",
                "This display setting could not be used. The previous one is restored.",
            ),
            (
                "display_recovered",
                "The last display setting did not work, so the previous one is used.",
            ),
            (
                "restart_needed",
                "This change takes effect when the game is started again.",
            ),
            ("unsaved", "Apply the changed settings?"),
            ("binding_conflict", "{key} is already used for {action}."),
            ("binding_reserved", "{key} cannot be assigned."),
            (
                "file_reset",
                "The settings file {file} could not be read. Default settings are used.",
            ),
            (
                "crash_found",
                "The game closed unexpectedly last time. Open the folder with the report {file}?",
            ),
        ] {
            let id = format!("ko.settings.{role}");
            assert_eq!(
                messages[&format!("settings.{role}")].as_str(),
                Some(id.as_str()),
                "{role}"
            );
            assert_eq!(strings[&id], text, "{role}");
        }
        for role in ["save_failed", "screenshot_saved", "screenshot_failed"] {
            assert!(!messages.contains_key(&format!("settings.{role}")), "{role}");
        }
    }

    /// The written window rows of `list` (`controls`, `commands`) whose `control` names `control`.
    fn row<'a>(window: &'a Table, list: &str, control: &str) -> &'a Table {
        entries(window, list)
            .find(|row| row.get("control").and_then(Value::as_str) == Some(control))
            .unwrap_or_else(|| panic!("{list}: {control}"))
    }

    /// Every setting a window's generated pages and controls name.
    fn settings_named(window: &Table) -> BTreeSet<String> {
        let mut named: BTreeSet<String> = entries(window, "controls")
            .filter_map(|row| row.get("setting").and_then(Value::as_str))
            .map(str::to_owned)
            .collect();
        for page in entries(window, "pages") {
            if let Some(rows) = page.get("generate").and_then(|generate| generate.get("rows")) {
                named.extend(
                    rows.as_array()
                        .unwrap()
                        .iter()
                        .map(|row| row.as_str().unwrap().to_owned()),
                );
            }
        }
        named
    }

    /// MAP-377, MAP-378, MAP-380 and MAP-383 (KOP-141): the in-world options page's movie toggle, buff-row slider,
    /// glyph-cache button and the extra settings, which only the setup window's added pages show. The defaults go
    /// through the pinned settings parser.
    #[test]
    fn map_377_378_380_383_options_page_and_setup_extras() {
        let profile = Profile::defaults(
            &engine::profile_schema().unwrap(),
            &engine::engine_tables().unwrap(),
        );
        let settings = engine::settings::parse(DEFAULTS.as_bytes(), &profile, &BTreeMap::new()).unwrap();
        let helper: Table = toml::from_str(include_str!("settings/helper.toml")).unwrap();
        let setup: Table = toml::from_str(include_str!("settings/setup.toml")).unwrap();

        // MAP-377: the movie button toggles a session setting nothing reads.
        let movie = &settings.schema["custom.play_movies"];
        assert_eq!(movie.default, Some(Value::Boolean(true)));
        assert_eq!(movie.scope, cs_profile::settings_schema::Scope::Session);
        let toggle = row(&helper, "controls", "group_option_grapic/btn_state_movie");
        assert_eq!(toggle["kind"].as_str(), Some("toggle"));
        assert_eq!(toggle["setting"].as_str(), Some("custom.play_movies"));

        // MAP-378: 0 (the full row) at each session's start; the unlock toggle sets 20 on each press.
        let buffs = &settings.schema["interface.buffs_per_row"];
        assert_eq!(buffs.default, Some(Value::Integer(0)));
        assert_eq!(buffs.scope, cs_profile::settings_schema::Scope::Session);
        let unlock = row(&helper, "controls", "group_option_game/btn_state_input");
        assert_eq!(unlock["setting"].as_str(), Some("custom.buff_line_unlocked"));
        assert_eq!(
            unlock["click_sets"][0]["setting"].as_str(),
            Some("interface.buffs_per_row")
        );
        assert_eq!(unlock["click_sets"][0]["value"].as_integer(), Some(20));
        let slider = row(&helper, "controls", "group_option_game/scroll_buff_line");
        assert_eq!(slider["setting"].as_str(), Some("interface.buffs_per_row"));
        assert_eq!(slider["positions"], Value::from(vec![0, 20]));
        let label = row(&helper, "controls", "group_option_game/txt_BuffLine");
        assert_eq!(label["kind"].as_str(), Some("value"));
        assert_eq!(label["setting"].as_str(), Some("interface.buffs_per_row"));

        // MAP-383: the glyph-cache button empties the glyph atlases.
        let clean = row(&helper, "commands", "group_option_grapic/btn_font_clean");
        assert_eq!(clean["command"].as_str(), Some("clear_glyphs"));

        // MAP-380: the extra settings appear on the setup window's added pages only.
        let in_world = settings_named(&helper);
        let added = settings_named(&setup);
        for key in [
            "audio.master_volume",
            "audio.music_volume",
            "audio.effects_volume",
            "video.vsync",
            "video.frame_cap",
            "video.brightness",
            "video.msaa",
            "bindings",
            "input.mouse_scale",
            "ui.scale",
            "interface.language",
            "interface.stats_overlay",
        ] {
            assert!(added.contains(key), "{key} on the setup pages");
            assert!(!in_world.contains(key), "{key} not on the in-world page");
            if key != "bindings" {
                assert!(settings.schema.contains_key(key), "{key}");
            }
        }
    }
}
