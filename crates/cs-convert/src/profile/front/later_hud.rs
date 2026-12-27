//! MAP-198E (Q-2344): a later client's in-game windows, drawn with the client's own layouts where those serve.
//!
//! - Each in-game window of the registry whose `UIs` column (51g §2.4.1) names a layout the package holds is checked
//!   against the bindings the engine looks up (HUD-007), for each nation and every class the window depends on.
//! - A layout serves when every bound path resolves in it with a kind the binding takes. When a few paths are missing
//!   (at most [`MOST_LEFT_OUT`], with at least half of the window's bindings resolving), they are left out with an
//!   empty `ids` value (HUD-007 rule 1), and a second load of the profile confirms that the engine then binds nothing
//!   the layout lacks. Only the pictures and handles a window can do without may be missing ([`PICTURES_AND_HANDLES`],
//!   Q-2350).
//! - The named controls of the later layout that CS can't drive are left out, and its unbound sample texts take the
//!   strings their entries name; a window with a sample text no entry names keeps the look's (items 5 and 6, Q-2351).
//! - A window made of parts changes as a whole ([`PARTS`]).
//! - Every other window keeps the look's layout, and the report's `look.later_windows` says why.
//!
//! The registry entry keeps its place and styles (MAP-198); only its layout changes.

use std::collections::{BTreeMap, BTreeSet};

use cs_formats::layout::{self, LayoutNode, registry};
use cs_profile::engine::ui_bindings::{Requirement, WindowTable};
use ko_formats::tables::uis::UiTable;
use toml::{Table, Value};

use super::warn;
use crate::{
    asset::{Target, ValidatedAsset},
    index::ClientIndex,
    look::{LaterWindow, Source},
    plugin::FormatResult,
    report::Report,
    writer::Package,
};

/// MAP-198E rule 2, bounded as the window-fit report's `nearly` (`docs/versions/ko2613-windows.md`): at most this
/// many bound paths may be left out, and at least half of the window's bindings must resolve.
const MOST_LEFT_OUT: usize = 6;

/// MAP-198E rule 4: windows whose layouts change only together. `status` with the pages shown as its tabs (MAP-402,
/// placed against its frame), and the world map with its width variants (MAP-198's columns 147 to 149).
const PARTS: &[&[&str]] = &[
    &[
        "status",
        "status_page",
        "friends",
        "clan",
        "clan_alt",
        "alliance_leader",
        "alliance_member",
    ],
    &["world_map", "world_map_1280", "world_map_1600"],
];

/// A width variant draws the bindings of the window it is a variant of.
const VARIANTS: &[(&str, &str)] = &[("world_map_1280", "world_map"), ("world_map_1600", "world_map")];

/// MAP-198E rule 3 (Q-2345): the inventory, whose destroy panel the later layout holds in a group of its own beside the
/// drop area, where the inventory's lookup does not reach it.
const INVENTORY: &str = "inventory";
const DROP_AREA: &str = "area_samma";
const PANEL: &str = "base_samma";
/// The panel's controls that move into the drop area as they are.
const PANEL_CONTROLS: [&str; 5] = [
    "img_Destroy_top",
    "img_Destroy_middle",
    "img_Destroy_bottom",
    "btn_Destroy_ok",
    "btn_Destroy_cancel",
];
/// The panel's three text lines, joined into the one text the engine writes its question into.
const PANEL_LINES: [&str; 3] = ["string_Destroy1", "string_Destroy2", "string_Destroy3"];
const PANEL_TEXT: &str = "string_Destroy";

/// Q-2344: the windows a player sees all the time, and shop and storage, follow as mapping entries of their own; until
/// then they keep the look's layouts, whatever the check finds. `hp_bar` and `hotkeys` have theirs ([`ENTRIES`]).
const OWN_ENTRIES: [&str; 5] = ["task_bar", "chat", "shop", "storage", "party"];

/// MAP-198F (Q-2354): a window that draws the later layout by an entry of its own, though rules 1 and 2 would keep the
/// look's. Items 5 and 6 apply after it.
struct Entry {
    window: &'static str,
    /// The controls it names, as paths; without any of them the window keeps the look's.
    names: fn() -> Vec<String>,
    /// The bindings it leaves out with "".
    blank: &'static [&'static str],
    /// The changes to its layout.
    rewrite: fn(&mut LayoutNode) -> Result<(), String>,
}

const ENTRIES: [Entry; 2] = [
    Entry {
        window: "hp_bar",
        names: hp_bar_names,
        blank: &["group_minimap", "btn_maximize", "text_zoneid", "text_position"],
        rewrite: rewrite_hp_bar,
    },
    Entry {
        window: HOTKEYS,
        names: hotkey_names,
        blank: &[],
        rewrite: rewrite_hotkeys,
    },
];

/// The hot-key bar, whose entry also sets the profile's slots and layouts ([`hotkeys_profile`]).
const HOTKEYS: &str = "hotkeys";
const HOTKEYS_FILE: &str = "profile/hotkeys.toml";
const BINDINGS_FILE: &str = "profile/controls/bindings.toml";
/// The cell rows: the horizontal group's slots count by the entry's counts, ten on, not a text of their own ID.
const CELLS_FILE: &str = "profile/iwn.toml";
/// Ten slots, the ninth and tenth on the number keys 9 and 0 where the base's bindings leave those free.
const HOTKEY_SLOTS: usize = 10;
const HOTKEY_KEYS: [(usize, &str); 2] = [(9, "Digit9"), (10, "Digit0")];
/// The bar's two groups: the group, its first slot and count, and its page text.
const HOTKEY_GROUPS: [(&str, usize, usize, &str); 2] = [
    ("Hotkey_vertical", 0, 0, "strpage0"),
    ("Hotkey_Horizontal", 10, 20, "strpage1"),
];
/// The controls of each group the bar keeps as 1534's do, and those it leaves out.
const HOTKEY_BUTTONS: [&str; 3] = ["btn_up", "btn_down", "btn_change"];
const HOTKEY_LEFT_OUT: [&str; 3] = ["btn_lock", "btn_open", "btn_close"];

/// `hp_bar`'s level and name text, split into the two texts CS writes: the name from its left edge to this far before its
/// right edge, the level in this many pixels at its right, aligned right.
const HP_LEVEL_TEXT: &str = "text_level_id";
const HP_NAME_GAP: i32 = 30;
const HP_LEVEL_WIDTH: i32 = 28;
/// `hp_bar`'s third row, for a value CS doesn't have: left out, the bottom picture moved up by the row's height.
const HP_THIRD_ROW: [&str; 3] = ["progress_VP", "Text_VP", "img_mid_bg"];
const HP_ROW_PICTURE: &str = "img_mid_bg";
const HP_BOTTOM: &str = "img_bot_bg";
const HP_LEFT_OUT: [&str; 2] = ["progress_HP_undead", "img_Reporter"];
const HP_AREA: &str = "area_HPBar";
const HP_BY_NAME: [&str; 9] = [
    "Progress_HP",
    "Progress_MSP",
    "Progress_HP_slow",
    "Progress_HP_drop",
    "Progress_HP_lasting",
    "Text_HP",
    "Text_MSP",
    "img_mail_normal",
    "img_mail_on",
];

fn hp_bar_names() -> Vec<String> {
    HP_BY_NAME
        .iter()
        .chain(&HP_THIRD_ROW)
        .chain(&HP_LEFT_OUT)
        .chain(&[HP_LEVEL_TEXT, HP_AREA, HP_BOTTOM])
        .map(|id| (*id).to_owned())
        .collect()
}

fn hotkey_names() -> Vec<String> {
    let mut names = Vec::new();
    for (group, slot, count, page) in HOTKEY_GROUPS {
        names.push(group.to_owned());
        let mut add = |id: String| names.push(format!("{group}/{id}"));
        for n in 0..HOTKEY_SLOTS {
            add((slot + n).to_string());
            add((count + n).to_string());
            add(format!("imb_bg_{n}"));
        }
        for id in HOTKEY_BUTTONS.iter().chain(&HOTKEY_LEFT_OUT).chain(&[page]) {
            add((*id).to_owned());
        }
    }
    names
}

/// The index of `root`'s child `id`, without case.
fn child_at(root: &LayoutNode, id: &str) -> Result<usize, String> {
    root.children
        .iter()
        .position(|child| child.id.eq_ignore_ascii_case(id))
        .ok_or(format!("it has no `{id}`"))
}

/// Removes every child of `node` whose ID is `id`, without case, at any depth.
fn remove_all(node: &mut LayoutNode, id: &str) {
    node.children.retain(|child| !child.id.eq_ignore_ascii_case(id));
    for child in &mut node.children {
        remove_all(child, id);
    }
}

/// MAP-198F `hp_bar`: the level and name text made two, the area an empty group, and the third row and the other
/// controls CS has no value for left out, the bar shorter by the row.
fn rewrite_hp_bar(root: &mut LayoutNode) -> Result<(), String> {
    let row = root.children[child_at(root, HP_ROW_PICTURE)?].rect;
    let height = row[3] - row[1];
    for id in HP_THIRD_ROW.iter().chain(&HP_LEFT_OUT) {
        root.children.remove(child_at(root, id)?);
    }
    let bottom = child_at(root, HP_BOTTOM)?;
    root.children[bottom].rect[1] -= height;
    root.children[bottom].rect[3] -= height;
    root.rect[3] -= height;
    let at = child_at(root, HP_LEVEL_TEXT)?;
    let joined = root.children.remove(at);
    if !matches!(joined.kind, layout::NodeKind::Text(_)) {
        return Err(format!("`{HP_LEVEL_TEXT}` is not a text"));
    }
    let [left, top, right, bottom] = joined.rect;
    let mut name = joined.clone();
    name.id = "text_id".into();
    name.rect = [left, top, right - HP_NAME_GAP, bottom];
    let mut level = joined;
    level.id = "text_level".into();
    level.rect = [right - HP_LEVEL_WIDTH, top, right, bottom];
    if let layout::NodeKind::Text(text) = &mut level.kind {
        text.align = layout::HorizontalAlign::Right;
    }
    root.children.insert(at, level);
    root.children.insert(at, name);
    let area = child_at(root, HP_AREA)?;
    root.children[area].kind = layout::NodeKind::Window { styles: Vec::new() };
    root.children[area].children.clear();
    Ok(())
}

/// MAP-198F `hotkeys`: the lock, open and close buttons left out of both groups.
fn rewrite_hotkeys(root: &mut LayoutNode) -> Result<(), String> {
    for (group, ..) in HOTKEY_GROUPS {
        let at = child_at(root, group)?;
        for id in HOTKEY_LEFT_OUT {
            remove_all(&mut root.children[at], id);
        }
    }
    Ok(())
}

/// MAP-198F: the profile's hot-key bar for the later layout, ten slots in its two groups, from the package's own.
fn hotkeys_profile(current: &Table) -> Table {
    let mut profile = current.clone();
    profile.insert("slots".into(), Value::Integer(HOTKEY_SLOTS as i64));
    let strings = |items: Vec<String>| Value::Array(items.into_iter().map(Value::String).collect());
    let rows = HOTKEY_GROUPS
        .iter()
        .map(|(group, slot, count, page)| {
            let numbered =
                |from: usize| strings((from..from + HOTKEY_SLOTS).map(|n| n.to_string()).collect());
            Value::Table(Table::from_iter([
                ("group".to_owned(), Value::String((*group).to_owned())),
                ("slots".to_owned(), numbered(*slot)),
                ("counts".to_owned(), numbered(*count)),
                (
                    "icons".to_owned(),
                    strings((0..HOTKEY_SLOTS).map(|n| format!("imb_bg_{n}")).collect()),
                ),
                ("names".to_owned(), Value::Array(Vec::new())),
                ("page".to_owned(), Value::String((*page).to_owned())),
            ]))
        })
        .collect();
    let window = profile
        .entry("window")
        .or_insert_with(|| Value::Table(Table::new()));
    if let Some(window) = window.as_table_mut() {
        window.insert("layouts".into(), Value::Array(rows));
    }
    profile
}

/// MAP-198F: the cell rows with one for the horizontal group's slots ahead of the hot-key bar's own, its counts the
/// entry's; `None` if the file has no row for the bar.
fn hotkey_cells(current: &Table) -> Option<Table> {
    let mut cells = current.clone();
    let rows = cells.get_mut("area_kinds")?.as_array_mut()?;
    let at = rows.iter().position(|row| {
        row.get("role").and_then(Value::as_str) == Some("hotkey")
            && row.get("window").and_then(Value::as_str) == Some(HOTKEYS)
    })?;
    let mut row = rows[at].as_table()?.clone();
    let (_, slot, count, _) = HOTKEY_GROUPS[1];
    row.insert(
        "cells".into(),
        Value::Array(
            (slot..slot + HOTKEY_SLOTS)
                .map(|n| Value::Integer(n as i64))
                .collect(),
        ),
    );
    row.insert("count_offset".into(), Value::Integer((count - slot) as i64));
    rows.insert(at, Value::Table(row));
    Some(cells)
}

/// MAP-198F: the ninth and tenth slots' keys, each bound where no binding of the base's holds it; the actions that
/// hold the others.
fn hotkey_binds(bindings: &mut Table) -> Vec<(usize, &'static str, String)> {
    let mut taken = Vec::new();
    let mut free = Vec::new();
    let binds = bindings
        .get("bind")
        .and_then(Value::as_array)
        .cloned()
        .unwrap_or_default();
    for (slot, key) in HOTKEY_KEYS {
        let holder = binds.iter().find(|bind| {
            bind.get("keys")
                .and_then(Value::as_array)
                .is_some_and(|keys| keys.iter().any(|k| k.as_str() == Some(key)))
        });
        match holder {
            Some(bind) => taken.push((
                slot,
                key,
                bind.get("action")
                    .and_then(Value::as_str)
                    .unwrap_or("an action")
                    .to_owned(),
            )),
            None => free.push(Value::Table(Table::from_iter([
                ("action".to_owned(), Value::String(format!("hotkey:{slot}"))),
                (
                    "keys".to_owned(),
                    Value::Array(vec![Value::String(key.to_owned())]),
                ),
            ]))),
        }
    }
    if !free.is_empty() {
        let list = bindings.entry("bind").or_insert_with(|| Value::Array(Vec::new()));
        if let Some(list) = list.as_array_mut() {
            list.extend(free);
        }
    }
    taken
}

/// MAP-198E rule 2 (Q-2350): the pictures and handles a window can do without, by the window whose bindings they are.
/// Any other missing path keeps the window with the look's layout until an entry names the later layout's control.
const PICTURES_AND_HANDLES: &[(&str, &[&str])] = &[
    ("info_box", &["base_option"]),
    ("minimap", &["Img_MiniMapBackground", "btn_minimize"]),
    ("quest_tracker", &["btn_line_title", "img_bottom", "img_middle"]),
    (
        "task_bar_sub",
        &["btn_minihome", "img_head_strip", "img_powerup_back"],
    ),
    ("whisper_folded", &["btn_bar"]),
    ("whisper_open", &["btn_bar", "btn_chat"]),
];

/// MAP-198E item 5 (Q-2351, Q-2353): the named images, groups of images and texts CS can't drive that are left out, by
/// window. Other such images and groups stay and are listed in the report.
const DROPPED: &[(&str, &[&str])] = &[
    (INVENTORY, &["base_LockImg", "img_TrashLock"]),
    ("whisper_folded", &["base_on"]),
    ("whisper_open", &["top_bar_on"]),
    ("minimap", &["Group_Battle"]),
    ("info_box", &["img_background2", "text_version"]),
];

/// MAP-198E item 6 (Q-2353): the dialogue, prompt and story windows, whose buttons get their labels from the game, so
/// that every text under a bound button is written by the engine.
const LABELLED: [&str; 5] = [
    "npc_dialogue",
    "npc_prompt",
    "story_top",
    "story_middle",
    "story_bottom",
];

/// MAP-198E item 6 (Q-2351): the English strings for a window's unbound sample texts, by the text's ID or that of a
/// control holding it, written as the package's `ko.ui.<window>.<control>`.
const TEXTS: &[(&str, &[(&str, &str)])] = &[(
    INVENTORY,
    &[
        ("text_id_title", "Inventory"),
        ("text_id_weight", "Weight"),
        ("btn_bag1", "Bag 1"),
        ("btn_bag2", "Bag 2"),
        ("btn_bag3", "Bag 3"),
    ],
)];

/// The package's strings file the item 6 strings are added to.
const STRINGS: &str = "strings/en/ko.toml";

/// The entries of `table` for `window`.
fn entries_of<T>(table: &'static [(&'static str, &'static [T])], window: &str) -> &'static [T] {
    table
        .iter()
        .find(|(name, _)| *name == window)
        .map_or(&[], |(_, entries)| entries)
}

/// The profile tables a window's `ids` may live in (HUD-008): a window's existing table first, then these in order.
const ID_TABLES: [(&str, &[&str]); 6] = [
    ("profile/hud.toml", &["windows"]),
    ("profile/iwn.toml", &["windows"]),
    ("profile/social.toml", &["social", "windows"]),
    ("profile/wkc.toml", &["wkc", "windows"]),
    ("profile/ui/quests_party.toml", &["nqp", "windows"]),
    ("profile/ui/companions.toml", &["fam", "windows"]),
];

/// The profile and tables as the engine loads them from the package.
struct Engine {
    profile: cs_profile::Profile,
    tables: BTreeMap<String, cs_formats::table::Table>,
}

impl Engine {
    /// The package's profile, with `files` in place of the package's own, and its tables compiled from their sources.
    /// The rules are left out: they need a Luau sandbox and bind no controls.
    fn load(package: &Package, files: &BTreeMap<String, Table>) -> FormatResult<Self> {
        let mut source = cs_profile::MemorySource::new().with_deferred_references();
        for id in package.ids() {
            let id = id.as_str();
            if !id.starts_with(cs_profile::PROFILE_PREFIX) || id.starts_with("profile/rules/") {
                continue;
            }
            let bytes = match files.get(id) {
                Some(table) => toml::to_string(table)?.into_bytes(),
                None => package.peek(id).ok_or("listed")?.bytes.clone(),
            };
            source.insert(id, bytes);
        }
        let profile = cs_profile::engine::items::ItemProfile::load(
            &source,
            &cs_profile::engine::profile_schema()?,
            &cs_profile::engine::engine_tables()?,
        )?
        .profile()
        .clone();
        let mut tables = BTreeMap::new();
        for id in package.ids() {
            let id = id.as_str();
            let Some(name) = id
                .strip_prefix("tables/")
                .and_then(|rest| rest.strip_suffix(".toml"))
            else {
                continue;
            };
            let Some(schema) = profile.tables().schema(name) else {
                continue;
            };
            // A table that does not compile binds nothing here; the package's own check reports it.
            let Ok(compiled) = cs_formats::table::compile_with_schema(
                schema,
                id,
                &package.peek(id).ok_or("listed")?.bytes,
                &cs_formats::table::NoResolver,
                &cs_formats::table::SourceOptions::default(),
            ) else {
                continue;
            };
            let options = cs_formats::table::ReadOptions {
                max_bytes: usize::MAX,
                expected_schema: Some(schema.hash()),
            };
            tables.insert(
                name.to_owned(),
                cs_formats::table::Table::from_vec(compiled.bytes, &options)?,
            );
        }
        Ok(Self { profile, tables })
    }

    fn bindings(&self) -> WindowTable<'_> {
        WindowTable::new(&self.profile, &self.tables)
    }

    /// The classes `window`'s bindings are expanded for: each playable class when they depend on it.
    fn classes(&self, bindings: &WindowTable<'_>, window: &str) -> Vec<Option<u16>> {
        if !bindings.depends_on_class(window) {
            return vec![None];
        }
        self.profile
            .front_data()
            .creation
            .class_ids()
            .into_iter()
            .filter_map(|class| u16::try_from(class).ok())
            .map(Some)
            .collect()
    }
}

/// How one layout does for a window's bindings, over every class the window depends on.
#[derive(Debug, Default, PartialEq, Eq)]
struct Fit {
    /// Bound paths that resolve in every class that binds them.
    resolved: BTreeSet<String>,
    /// Bound paths that resolve in no class, with whether every class binds them as optional.
    missing: BTreeMap<String, bool>,
    /// Bound paths found with a kind the binding refuses, or that resolve for some of their bindings or classes only
    /// (a slot's ID names its cell and its count, and an empty `ids` value would leave out both).
    refused: BTreeSet<String>,
}

#[derive(Default)]
struct Tally {
    found: usize,
    missed: usize,
    wrong_kind: bool,
    optional: bool,
}

fn fit(
    bindings: &WindowTable<'_>,
    classes: &[Option<u16>],
    window: &str,
    nation: u32,
    root: &LayoutNode,
) -> Fit {
    let mut tallies: BTreeMap<String, Tally> = BTreeMap::new();
    for &class in classes {
        for binding in bindings.expand_for_class(window, nation, class, root).bindings {
            if binding.requirement == Requirement::HideOnly {
                continue;
            }
            let optional = matches!(binding.requirement, Requirement::Optional { .. });
            let tally = tallies.entry(binding.path).or_insert(Tally {
                optional: true,
                ..Tally::default()
            });
            if binding.node.is_some() {
                tally.found += 1;
            } else {
                tally.missed += 1;
            }
            tally.wrong_kind |= binding.wrong_kind;
            tally.optional &= optional;
        }
    }
    let mut result = Fit::default();
    for (path, tally) in tallies {
        if tally.missed == 0 {
            result.resolved.insert(path);
        } else if tally.found > 0 || tally.wrong_kind {
            result.refused.insert(path);
        } else {
            result.missing.insert(path, tally.optional);
        }
    }
    result
}

/// One window's layouts, by nation: the look's, which the registry names, and the base's.
struct Candidate {
    /// The window whose bindings it draws: itself, or the window it is a width variant of.
    bound_as: String,
    look: BTreeMap<u32, (String, LayoutNode)>,
    base: BTreeMap<u32, (String, LayoutNode)>,
    /// The base layouts as the window draws them, by id, when they differ from the package's files.
    rewritten: BTreeMap<String, layout::Layout>,
    /// What MAP-198E items 5 and 6 found in the base's layouts.
    driven: Driven,
    /// The window's MAP-198F entry, which says what it may leave out in place of rule 2.
    entry: Option<&'static Entry>,
}

/// MAP-198E items 5 and 6 (Q-2351) in a window's base layouts.
#[derive(Debug, Default)]
struct Driven {
    /// The paths of the named groups, buttons, entries and progress bars CS can't drive, and the images dropped by
    /// name, left out with what is in them.
    removed: BTreeSet<String>,
    /// The paths of the named images CS can't drive, which stay.
    images: BTreeSet<String>,
    /// The strings the unbound sample texts now name, by string ID.
    strings: BTreeMap<String, String>,
    /// The first unbound text with Hangul that no entry names: the window keeps the look's.
    korean: Option<String>,
}

/// The index paths of the nodes `window`'s bindings find in `root`, hide-only ones included, for each of `nations`
/// and every class.
fn bound_nodes(
    bindings: &WindowTable<'_>,
    classes: &[Option<u16>],
    window: &str,
    nations: &[u32],
    root: &LayoutNode,
) -> BTreeSet<Vec<usize>> {
    let mut nodes = BTreeSet::new();
    for &nation in nations {
        for &class in classes {
            nodes.extend(
                bindings
                    .expand_for_class(window, nation, class, root)
                    .bindings
                    .into_iter()
                    .filter_map(|binding| binding.node),
            );
        }
    }
    nodes
}

/// Whether `root` has a control at `path`, its IDs compared without case (LAY-030).
fn has_path(root: &LayoutNode, path: &[&str]) -> bool {
    let Some((first, rest)) = path.split_first() else {
        return true;
    };
    !first.is_empty()
        && root
            .children
            .iter()
            .filter(|child| child.id.eq_ignore_ascii_case(first))
            .any(|child| has_path(child, rest))
}

/// What item 5 looks at in one layout.
struct Undriven<'a> {
    bound: &'a BTreeSet<Vec<usize>>,
    looks: &'a [&'a LayoutNode],
    dropped: &'a [&'a str],
}

impl Undriven<'_> {
    /// Item 5 below `node`, at index path `at` and ID path `names`: each named group, button, entry and progress bar
    /// that no binding finds, that holds no bound control and whose path no look layout has, is left out with what is
    /// in it; a named image or group of images of that kind stays and is listed, unless it is dropped by name.
    fn leave_out(
        &self,
        node: &mut LayoutNode,
        at: &mut Vec<usize>,
        names: &mut Vec<String>,
        driven: &mut Driven,
    ) {
        let mut gone = Vec::new();
        for (index, child) in node.children.iter_mut().enumerate() {
            at.push(index);
            names.push(child.id.clone());
            let path: Vec<&str> = names.iter().map(String::as_str).collect();
            let driven_here = child.id.is_empty()
                || self.bound.iter().any(|node| node.starts_with(at))
                || self.looks.iter().any(|look| has_path(look, &path));
            let joined = path.join("/");
            let pictures = match child.kind {
                layout::NodeKind::Image { .. } => true,
                layout::NodeKind::Window { .. } => only_images(child),
                _ => false,
            };
            if driven_here {
                self.leave_out(child, at, names, driven);
            } else if self.dropped.iter().any(|id| child.id.eq_ignore_ascii_case(id)) {
                gone.push(index);
                driven.removed.insert(joined);
            } else if pictures {
                driven.images.insert(joined);
            } else {
                match child.kind {
                    layout::NodeKind::Window { .. }
                    | layout::NodeKind::Button { .. }
                    | layout::NodeKind::Entry(_)
                    | layout::NodeKind::Progress { .. } => {
                        gone.push(index);
                        driven.removed.insert(joined);
                    }
                    _ => self.leave_out(child, at, names, driven),
                }
            }
            at.pop();
            names.pop();
        }
        for index in gone.into_iter().rev() {
            node.children.remove(index);
        }
    }
}

/// Whether everything below `node` is an image (Q-2353: such a group is art).
fn only_images(node: &LayoutNode) -> bool {
    node.children
        .iter()
        .all(|child| matches!(child.kind, layout::NodeKind::Image { .. }) && only_images(child))
}

/// Whether `text` has Hangul in it: syllables, jamo or compatibility jamo.
fn has_hangul(text: &str) -> bool {
    text.chars()
        .any(|c| matches!(c, '\u{1100}'..='\u{11FF}' | '\u{3130}'..='\u{318F}' | '\u{AC00}'..='\u{D7A3}'))
}

/// What item 6 looks at in one layout.
struct Texts<'a> {
    bound: &'a BTreeSet<Vec<usize>>,
    window: &'a str,
    entries: &'a [(&'a str, &'a str)],
    /// Whether the engine writes the labels of the window's bound buttons into the texts under them (Q-2353).
    labelled: bool,
}

/// What a control's ancestors give the texts below it.
#[derive(Clone, Copy, Default)]
struct Held<'a> {
    /// The entry of the nearest control an entry names.
    entry: Option<(&'a str, &'a str)>,
    /// Inside a bound entry, whose text the engine writes.
    in_entry: bool,
    /// Under a bound button whose label the engine writes.
    labelled: bool,
}

impl<'a> Texts<'a> {
    /// Item 6 below `node`: each text the engine does not write whose literal has Hangul gets the string its entry
    /// names (that of the text or of a control holding it); the first without one is noted.
    fn name(
        &self,
        node: &mut LayoutNode,
        at: &mut Vec<usize>,
        names: &mut Vec<String>,
        held: Held<'a>,
        driven: &mut Driven,
    ) {
        for (index, child) in node.children.iter_mut().enumerate() {
            at.push(index);
            names.push(child.id.clone());
            let bound = self.bound.contains(at);
            let mut held = Held {
                entry: self
                    .entries
                    .iter()
                    .find(|(id, _)| child.id.eq_ignore_ascii_case(id))
                    .copied()
                    .or(held.entry),
                ..held
            };
            let written = bound || held.in_entry || held.labelled;
            if let layout::NodeKind::Text(text) = &mut child.kind
                && let Some(layout::TextValue::Literal(literal)) = &text.text
                && has_hangul(literal)
                && !written
            {
                match held.entry {
                    Some((id, english)) => {
                        let string = format!("ko.ui.{}.{}", self.window, id.to_ascii_lowercase());
                        text.text = Some(layout::TextValue::Id(cs_formats::strings::StringId(
                            string.clone(),
                        )));
                        driven.strings.insert(string, english.to_owned());
                    }
                    None => {
                        driven.korean.get_or_insert_with(|| names.join("/"));
                    }
                }
            }
            match child.kind {
                layout::NodeKind::Entry(_) => held.in_entry |= bound,
                // As the engine's labels, which stop at a nested button.
                layout::NodeKind::Button { .. } => held.labelled = self.labelled && bound,
                _ => {}
            }
            self.name(child, at, names, held, driven);
            at.pop();
            names.pop();
        }
    }
}

/// MAP-198E rule 3 (Q-2345): the later inventory's destroy panel moved into its drop area. The five controls keep their
/// place on the window and their order; the three lines become one text with the first line's font, colour and
/// alignment, the rectangle that holds all three and more than one line allowed. The emptied group is left out.
fn move_destroy_panel(root: &mut LayoutNode) -> Result<(), String> {
    let find = |root: &LayoutNode, id: &str| {
        root.children
            .iter()
            .position(|child| child.id.eq_ignore_ascii_case(id))
            .ok_or(format!("it has no `{id}`"))
    };
    let panel = root.children.remove(find(root, PANEL)?);
    let area = find(root, DROP_AREA)?;
    let named = |child: &LayoutNode, ids: &[&str]| ids.iter().any(|id| child.id.eq_ignore_ascii_case(id));
    if let Some(other) = panel
        .children
        .iter()
        .find(|child| !named(child, &PANEL_CONTROLS) && !named(child, &PANEL_LINES))
    {
        return Err(format!("`{PANEL}` also holds `{}`", other.id));
    }
    for id in PANEL_CONTROLS.iter().chain(&PANEL_LINES) {
        if !panel
            .children
            .iter()
            .any(|child| child.id.eq_ignore_ascii_case(id))
        {
            return Err(format!("`{PANEL}` has no `{id}`"));
        }
    }
    // From the panel's coordinates to the drop area's, the same place on the window.
    let [panel_x, panel_y, ..] = panel.rect;
    let [area_x, area_y, ..] = root.children[area].rect;
    let moved = |rect: [i32; 4]| {
        let [left, top, right, bottom] = rect;
        let (dx, dy) = (panel_x - area_x, panel_y - area_y);
        [left + dx, top + dy, right + dx, bottom + dy]
    };
    let lines: Vec<&LayoutNode> = PANEL_LINES
        .iter()
        .filter_map(|id| {
            panel
                .children
                .iter()
                .find(|child| child.id.eq_ignore_ascii_case(id))
        })
        .collect();
    let span = lines
        .iter()
        .fold(lines[0].rect, |[left, top, right, bottom], line| {
            [
                left.min(line.rect[0]),
                top.min(line.rect[1]),
                right.max(line.rect[2]),
                bottom.max(line.rect[3]),
            ]
        });
    let mut text = lines[0].clone();
    text.id = PANEL_TEXT.to_owned();
    text.rect = moved(span);
    match &mut text.kind {
        layout::NodeKind::Text(text) => text.single_line = false,
        _ => return Err(format!("`{}` is not a text", PANEL_LINES[0])),
    }
    let mut joined = false;
    let mut controls = Vec::new();
    for mut child in panel.children {
        if named(&child, &PANEL_LINES) {
            if !joined {
                controls.push(text.clone());
                joined = true;
            }
            continue;
        }
        child.rect = moved(child.rect);
        controls.push(child);
    }
    root.children[area].children.extend(controls);
    Ok(())
}

/// A window's choice before the engine confirms what it leaves out.
#[derive(Debug, PartialEq, Eq)]
enum Choice {
    Base { left_out: BTreeSet<String> },
    Look(String),
}

/// Whether the base's layouts serve the window: every bound path the look's layout resolves (and every required one)
/// resolves in the base's too, or a few missing ones in `without`, the pictures and handles it can do without, may be
/// left out.
fn choose(engine: &Engine, bindings: &WindowTable<'_>, candidate: &Candidate, without: &[&str]) -> Choice {
    let classes = engine.classes(bindings, &candidate.bound_as);
    let mut left_out = BTreeSet::new();
    let (mut bound, mut resolved) = (0, 0);
    for (nation, (_, base)) in &candidate.base {
        let Some((_, look)) = candidate.look.get(nation) else {
            return Choice::Look("the look has no layout for this nation".into());
        };
        let look = fit(bindings, &classes, &candidate.bound_as, *nation, look);
        let base = fit(bindings, &classes, &candidate.bound_as, *nation, base);
        if let Some(path) = base.refused.first() {
            return Choice::Look(format!(
                "`{path}` resolves for only some of its bindings or classes, or is of a kind its binding does not take"
            ));
        }
        // An optional path the look's layout lacks too is no loss.
        left_out.extend(
            base.missing
                .iter()
                .filter(|(path, optional)| !**optional || look.resolved.contains(*path))
                .map(|(path, _)| path.clone()),
        );
        bound = bound.max(look.resolved.len());
        resolved = resolved.max(base.resolved.len());
    }
    if let Some(entry) = candidate.entry {
        if let Some(path) = left_out.iter().find(|path| !entry.blank.contains(&path.as_str())) {
            return Choice::Look(format!("with its entry it still lacks `{path}` (MAP-198F)"));
        }
    } else {
        if left_out.len() > MOST_LEFT_OUT || resolved * 2 < bound {
            return Choice::Look(format!(
                "{} of its {bound} bound controls are missing",
                left_out.len()
            ));
        }
        if let Some(path) = left_out.iter().find(|path| !without.contains(&path.as_str())) {
            return Choice::Look(format!(
                "it lacks `{path}`, which is not a picture or handle it can do without (Q-2350)"
            ));
        }
    }
    if let Some(path) = &candidate.driven.korean {
        return Choice::Look(format!(
            "its text `{path}` is a Korean sample that no binding writes and no entry names (Q-2351)"
        ));
    }
    Choice::Base { left_out }
}

/// The registry's layout ids for a window, by nation.
fn registry_layouts(entry: &Value) -> BTreeMap<u32, String> {
    match entry.get("layout") {
        Some(Value::String(id)) => [1, 2].map(|nation| (nation, id.clone())).into(),
        Some(Value::Table(nations)) => nations
            .iter()
            .filter_map(|(nation, id)| Some((nation.parse().ok()?, id.as_str()?.to_owned())))
            .collect(),
        _ => BTreeMap::new(),
    }
}

/// The layout the later window table names in `column` for `nation`, as a package id, when the package holds it.
fn base_layout(
    index: &ClientIndex,
    package: &Package,
    table: &UiTable,
    nation: u32,
    column: usize,
) -> Option<String> {
    let path = table
        .rows
        .iter()
        .find(|row| row.nation == nation)?
        .path(column)
        .filter(|path| !path.is_empty())?;
    let key = index.lookup(path)?.key().to_owned();
    if !key.to_ascii_lowercase().ends_with(".uif") {
        return None;
    }
    let id = Target::Layout.asset_id(&key).ok()?;
    package.asset(&id).is_some().then(|| id.to_string())
}

fn root_of(package: &Package, id: &str) -> FormatResult<LayoutNode> {
    Ok(layout::read(
        &package
            .peek(id)
            .ok_or("MAP-198E: a registry layout is missing")?
            .bytes,
    )?
    .root)
}

fn table_at<'a>(doc: &'a Table, path: &[&str]) -> Option<&'a Table> {
    path.iter()
        .try_fold(doc, |table, key| table.get(*key)?.as_table())
}

fn table_at_mut<'a>(doc: &'a mut Table, path: &[&str]) -> &'a mut Table {
    path.iter().fold(doc, |table, key| {
        table
            .entry((*key).to_owned())
            .or_insert_with(|| Value::Table(Table::new()))
            .as_table_mut()
            .expect("an ids table")
    })
}

/// The profile files with `blanks` written: each window's paths as empty `ids` values in the table at `at`.
fn with_blanks(
    package: &Package,
    blanks: &BTreeMap<String, (usize, BTreeSet<String>)>,
) -> FormatResult<BTreeMap<String, Table>> {
    let mut files: BTreeMap<String, Table> = BTreeMap::new();
    for (window, (at, paths)) in blanks {
        let (file, path) = ID_TABLES[*at];
        if !files.contains_key(file) {
            let Some(asset) = package.peek(file) else {
                continue;
            };
            files.insert(file.to_owned(), toml::from_slice(&asset.bytes)?);
        }
        let doc = files.get_mut(file).ok_or("inserted")?;
        let mut keys = path.to_vec();
        keys.extend([window.as_str(), "ids"]);
        let ids = table_at_mut(doc, &keys);
        for control in paths {
            ids.insert(control.clone(), Value::String(String::new()));
        }
    }
    Ok(files)
}

/// The order a window's `ids` tables are tried in: those the profile already has for it, then the rest.
fn table_order(package: &Package, window: &str) -> FormatResult<Vec<usize>> {
    let mut have = Vec::new();
    let mut rest = Vec::new();
    for (at, (file, path)) in ID_TABLES.iter().enumerate() {
        let doc: Option<Table> = package
            .peek(file)
            .map(|asset| toml::from_slice(&asset.bytes))
            .transpose()?;
        let mut keys = path.to_vec();
        keys.push(window);
        if doc.as_ref().is_some_and(|doc| table_at(doc, &keys).is_some()) {
            have.push(at);
        } else if doc.is_some() {
            rest.push(at);
        }
    }
    have.extend(rest);
    Ok(have)
}

/// MAP-198E rule 4: every window of a group keeps the look's layout when one of them does, or when the registry has
/// one the converter could not check.
fn parts(choices: &mut BTreeMap<String, Choice>, registry: &Table) {
    for group in PARTS {
        let keeper = group.iter().find(|window| {
            !matches!(choices.get(**window), Some(Choice::Base { .. }))
                && (choices.contains_key(**window) || registry.contains_key(**window))
        });
        if let Some(keeper) = keeper {
            for window in group.iter().filter(|window| *window != keeper) {
                if let Some(choice) = choices.get_mut(*window) {
                    *choice = Choice::Look(format!(
                        "it changes with `{keeper}`, which keeps the look's layout"
                    ));
                }
            }
        }
    }
}

/// The world map's width variants (MAP-198, `place.by_width`) take the layouts their windows were given.
fn follow_variants(entry: &mut Value, renamed: &BTreeMap<String, String>) {
    let Some(variants) = entry
        .get_mut("place")
        .and_then(|place| place.get_mut("by_width"))
        .and_then(Value::as_array_mut)
    else {
        return;
    };
    for variant in variants {
        if let Some(Value::String(id)) = variant.get_mut("layout")
            && let Some(base) = renamed.get(id.as_str())
        {
            *id = base.clone();
        }
    }
}

/// Whether, with the profile `engine` loaded, every window bound as `window` serves on its base layouts.
fn confirmed(engine: &Engine, candidates: &BTreeMap<String, Candidate>, window: &str) -> bool {
    let bindings = engine.bindings();
    candidates
        .values()
        .filter(|candidate| candidate.bound_as == window)
        .all(|candidate| {
            let classes = engine.classes(&bindings, window);
            candidate.base.iter().all(|(nation, (_, root))| {
                let base = fit(&bindings, &classes, window, *nation, root);
                base.refused.is_empty() && base.missing.values().all(|optional| *optional)
            })
        })
}

/// MAP-198F: whether every control `entry` names is in the window's base layouts; if so, each is rewritten by it.
fn entry_applied(
    package: &Package,
    entry: &Entry,
    base: &mut BTreeMap<u32, (String, LayoutNode)>,
    rewritten: &mut BTreeMap<String, layout::Layout>,
) -> FormatResult<Result<(), String>> {
    let names = (entry.names)();
    for (_, root) in base.values() {
        if let Some(name) = names
            .iter()
            .find(|name| !has_path(root, &name.split('/').collect::<Vec<_>>()))
        {
            return Ok(Err(format!("its entry names `{name}`, which its layout lacks")));
        }
    }
    let ids: BTreeSet<String> = base.values().map(|(id, _)| id.clone()).collect();
    for id in ids {
        let mut parsed = match rewritten.remove(&id) {
            Some(parsed) => parsed,
            None => layout::read(&package.peek(&id).ok_or("listed")?.bytes)?,
        };
        if let Err(reason) = (entry.rewrite)(&mut parsed.root) {
            return Ok(Err(format!("its entry does not apply: {reason}")));
        }
        for (other, root) in base.values_mut() {
            if *other == id {
                *root = parsed.root.clone();
            }
        }
        rewritten.insert(id, parsed);
    }
    Ok(Ok(()))
}

/// MAP-198F: puts the hot-key bar's entry into the profile when its later layouts have every control it names;
/// returns the files as they were, to be put back.
fn prepare_hotkeys(
    index: &ClientIndex,
    package: &mut Package,
    table: &UiTable,
    entry: &Value,
) -> FormatResult<Option<Vec<Saved>>> {
    let Some(column) = crate::layout::window_column(HOTKEYS) else {
        return Ok(None);
    };
    let look = registry_layouts(entry);
    let names = hotkey_names();
    for &nation in look.keys() {
        let Some(id) = base_layout(index, package, table, nation, column) else {
            return Ok(None);
        };
        let root = root_of(package, &id)?;
        if names
            .iter()
            .any(|name| !has_path(&root, &name.split('/').collect::<Vec<_>>()))
        {
            return Ok(None);
        }
    }
    let (Some(profile), Some(cells)) = (package.peek(HOTKEYS_FILE), package.peek(CELLS_FILE)) else {
        return Ok(None);
    };
    let saved = |id: &'static str, asset: &crate::asset::Asset| Saved {
        id,
        kind: asset.kind,
        role: asset.role,
        bytes: asset.bytes.clone(),
    };
    let before = vec![saved(HOTKEYS_FILE, profile), saved(CELLS_FILE, cells)];
    let Some(cells) = hotkey_cells(&toml::from_slice(&before[1].bytes)?) else {
        return Ok(None);
    };
    let profile = hotkeys_profile(&toml::from_slice(&before[0].bytes)?);
    for (file, document) in [(HOTKEYS_FILE, &profile), (CELLS_FILE, &cells)] {
        let was = before.iter().find(|saved| saved.id == file).ok_or("saved")?;
        package.replace(ValidatedAsset::toml(file, was.kind, was.role, document)?)?;
    }
    Ok(Some(before))
}

/// A profile file as it was before the hot-key bar's entry.
struct Saved {
    id: &'static str,
    kind: cs_pack_core::AssetKind,
    role: cs_pack_core::Role,
    bytes: Vec<u8>,
}

/// Puts the hot-key bar's profile files back as they were.
fn restore(package: &mut Package, before: Option<&Vec<Saved>>) -> FormatResult<()> {
    for before in before.into_iter().flatten() {
        package.replace(ValidatedAsset::source(
            before.id,
            before.kind,
            before.role,
            String::from_utf8(before.bytes.clone())?,
        )?)?;
    }
    Ok(())
}

/// MAP-198F: keys 9 and 0 for the ninth and tenth slots where they are free, each other one reported.
fn bind_hotkeys(package: &mut Package, report: &mut Report) -> FormatResult<()> {
    let Some(asset) = package.peek(BINDINGS_FILE) else {
        return Ok(());
    };
    let (kind, role) = (asset.kind, asset.role);
    let mut bindings: Table = toml::from_slice(&asset.bytes)?;
    let taken = hotkey_binds(&mut bindings);
    if taken.len() < HOTKEY_KEYS.len() {
        package.replace(ValidatedAsset::toml(BINDINGS_FILE, kind, role, &bindings)?)?;
    }
    for (slot, key, action) in taken {
        warn(
            report,
            BINDINGS_FILE,
            format!(
                "MAP-198F (Q-2354): `{key}` is bound to `{action}`, so hot-key slot {slot} has no key of its own"
            ),
        );
    }
    Ok(())
}

/// The window a candidate's base layouts are driven for, and the look's layouts it is compared with.
struct DriveWindow<'a> {
    window: &'a str,
    bound_as: &'a str,
    look: &'a BTreeMap<u32, (String, LayoutNode)>,
}

/// MAP-198E items 5 and 6 (Q-2351) in a candidate's base layouts, each layout once for all the nations that draw it;
/// a layout they change goes into `rewritten`.
fn drive(
    package: &Package,
    engine: &Engine,
    bindings: &WindowTable<'_>,
    of: DriveWindow<'_>,
    base: &mut BTreeMap<u32, (String, LayoutNode)>,
    rewritten: &mut BTreeMap<String, layout::Layout>,
) -> FormatResult<Driven> {
    let classes = engine.classes(bindings, of.bound_as);
    let mut driven = Driven::default();
    let ids: BTreeSet<String> = base.values().map(|(id, _)| id.clone()).collect();
    for id in ids {
        let nations: Vec<u32> = base
            .iter()
            .filter(|(_, (other, _))| *other == id)
            .map(|(nation, _)| *nation)
            .collect();
        // A layout already rewritten (rule 3, an entry) stays rewritten whatever items 5 and 6 do.
        let earlier = rewritten.remove(&id);
        let already = earlier.is_some();
        let mut parsed = match earlier {
            Some(parsed) => parsed,
            None => layout::read(&package.peek(&id).ok_or("listed")?.bytes)?,
        };
        let before = parsed.root.clone();
        let looks: Vec<&LayoutNode> = nations
            .iter()
            .filter_map(|nation| of.look.get(nation).map(|(_, root)| root))
            .collect();
        let bound = bound_nodes(bindings, &classes, of.bound_as, &nations, &parsed.root);
        Undriven {
            bound: &bound,
            looks: &looks,
            dropped: entries_of(DROPPED, of.window),
        }
        .leave_out(&mut parsed.root, &mut Vec::new(), &mut Vec::new(), &mut driven);
        // The texts once the undriven controls are gone, so the index paths are those the engine finds.
        let bound = bound_nodes(bindings, &classes, of.bound_as, &nations, &parsed.root);
        Texts {
            bound: &bound,
            window: of.window,
            entries: entries_of(TEXTS, of.window),
            labelled: LABELLED.contains(&of.window),
        }
        .name(
            &mut parsed.root,
            &mut Vec::new(),
            &mut Vec::new(),
            Held::default(),
            &mut driven,
        );
        for nation in &nations {
            base.insert(*nation, (id.clone(), parsed.root.clone()));
        }
        if already || parsed.root != before {
            rewritten.insert(id, parsed);
        }
    }
    Ok(driven)
}

/// A layout two windows draw serves only one way: when the windows would rewrite it differently, the later keeps the
/// look's.
fn shared_layouts(choices: &mut BTreeMap<String, Choice>, candidates: &BTreeMap<String, Candidate>) {
    let mut drawn: BTreeMap<&str, (&str, &LayoutNode)> = BTreeMap::new();
    for (window, candidate) in candidates {
        if !matches!(choices.get(window), Some(Choice::Base { .. })) {
            continue;
        }
        let mut clash = None;
        for (id, root) in candidate.base.values() {
            match drawn.get(id.as_str()) {
                Some((other, drawn_root)) if *drawn_root != root => clash = Some(*other),
                Some(_) => {}
                None => {
                    drawn.insert(id, (window, root));
                }
            }
        }
        if let Some(other) = clash {
            choices.insert(
                window.clone(),
                Choice::Look(format!(
                    "its layout is also `{other}`'s, which draws it otherwise"
                )),
            );
        }
    }
}

/// MAP-198E item 6: the strings the sample texts now name, added to the package's strings unless it has them.
fn add_strings(package: &mut Package, strings: &BTreeMap<String, String>) -> FormatResult<()> {
    if strings.is_empty() {
        return Ok(());
    }
    let asset = package
        .peek(STRINGS)
        .ok_or("MAP-198E: the package has no strings/en/ko.toml")?;
    let (kind, role) = (asset.kind, asset.role);
    let held: Table = toml::from_slice(&asset.bytes)?;
    let mut text = String::from_utf8(asset.bytes.clone())?;
    if !text.is_empty() && !text.ends_with('\n') {
        text.push('\n');
    }
    for (id, english) in strings {
        if !held.contains_key(id) {
            text += &format!(
                "{} = {}\n",
                Value::String(id.clone()),
                Value::String(english.clone())
            );
        }
    }
    package.replace(ValidatedAsset::source(STRINGS, kind, role, text)?)
}

/// Applies MAP-198E to a later base's package: `table` is its window table read in the later layout.
pub(super) fn apply(
    index: &ClientIndex,
    package: &mut Package,
    table: &UiTable,
    report: &mut Report,
) -> FormatResult<()> {
    let Some(asset) = package.asset(&registry::ASSET_ID.parse()?) else {
        return Ok(());
    };
    let (kind, role) = (asset.kind, asset.role);
    let mut registry: Table = toml::from_slice(&asset.bytes)?;
    let front = super::windows()?;
    let mut lines: BTreeMap<String, LaterWindow> = BTreeMap::new();
    let kept = |reason: &str| LaterWindow {
        layout: Source::Look,
        kept: Some(reason.to_owned()),
        ..LaterWindow::default()
    };
    // MAP-198F: the hot-key bar's entry sets the profile's slots and layouts, which its bindings come from; they are put
    // back if the bar keeps the look's.
    let hotkeys_before = match registry.get(HOTKEYS) {
        Some(entry) => prepare_hotkeys(index, package, table, entry)?,
        None => None,
    };
    if hotkeys_before.is_some() && Engine::load(package, &BTreeMap::new()).is_err() {
        restore(package, hotkeys_before.as_ref())?;
        lines.insert(
            HOTKEYS.into(),
            kept("the profile does not load with its entry's slots and layouts (MAP-198F)"),
        );
    }
    let hotkeys_before = hotkeys_before.filter(|_| !lines.contains_key(HOTKEYS));
    let engine = match Engine::load(package, &BTreeMap::new()) {
        Ok(engine) => engine,
        Err(error) => {
            warn(
                report,
                registry::ASSET_ID,
                format!(
                    "MAP-198E (Q-2344): the profile does not load, so every in-game window keeps the look's: {error}"
                ),
            );
            return Ok(());
        }
    };
    let bindings = engine.bindings();
    let bound: BTreeSet<&str> = bindings.names().collect();

    let mut candidates: BTreeMap<String, Candidate> = BTreeMap::new();
    for (window, entry) in &registry {
        if front.contains(window) || lines.contains_key(window) {
            continue;
        }
        let bound_as = VARIANTS
            .iter()
            .find(|(variant, _)| variant == window)
            .map_or(window.as_str(), |(_, of)| of);
        let Some(column) = crate::layout::window_column(window) else {
            lines.insert(window.clone(), kept("it has no column of its own"));
            continue;
        };
        if !bound.contains(bound_as) {
            lines.insert(window.clone(), kept("the engine binds no controls in it"));
            continue;
        }
        let look = registry_layouts(entry);
        let mut base = BTreeMap::new();
        for &nation in look.keys() {
            if let Some(id) = base_layout(index, package, table, nation, column) {
                base.insert(nation, id);
            }
        }
        if look.is_empty() || base.len() < look.len() {
            lines.insert(
                window.clone(),
                kept("the client's window table names no layout for it"),
            );
            continue;
        }
        if OWN_ENTRIES.contains(&window.as_str()) {
            lines.insert(
                window.clone(),
                kept("it waits for a mapping entry of its own (Q-2344)"),
            );
            continue;
        }
        let read = |ids: BTreeMap<u32, String>| -> FormatResult<BTreeMap<u32, (String, LayoutNode)>> {
            ids.into_iter()
                .map(|(nation, id)| Ok((nation, (id.clone(), root_of(package, &id)?))))
                .collect()
        };
        let mut base = read(base)?;
        let mut rewritten = BTreeMap::new();
        if window == INVENTORY {
            let mut failed = None;
            for (id, root) in base.values_mut() {
                let mut parsed = layout::read(&package.peek(id).ok_or("listed")?.bytes)?;
                if let Err(reason) = move_destroy_panel(&mut parsed.root) {
                    failed = Some(reason);
                    break;
                }
                *root = parsed.root.clone();
                rewritten.insert(id.clone(), parsed);
            }
            if let Some(reason) = failed {
                lines.insert(
                    window.clone(),
                    kept(&format!(
                        "its destroy panel cannot be moved (MAP-198E rule 3): {reason}"
                    )),
                );
                continue;
            }
        }
        let own = ENTRIES.iter().find(|own| own.window == window);
        if let Some(own) = own {
            match entry_applied(package, own, &mut base, &mut rewritten)? {
                Ok(()) => {}
                Err(reason) => {
                    lines.insert(window.clone(), kept(&format!("{reason} (MAP-198F)")));
                    continue;
                }
            }
        }
        let look = read(look)?;
        let driven = drive(
            package,
            &engine,
            &bindings,
            DriveWindow {
                window,
                bound_as,
                look: &look,
            },
            &mut base,
            &mut rewritten,
        )?;
        candidates.insert(
            window.clone(),
            Candidate {
                bound_as: bound_as.to_owned(),
                look,
                base,
                rewritten,
                driven,
                entry: own,
            },
        );
    }

    // Each window's choice, then the parts rule; what a window bound as another leaves out is that window's.
    let mut choices: BTreeMap<String, Choice> = candidates
        .iter()
        .map(|(window, candidate)| {
            let without = entries_of(PICTURES_AND_HANDLES, &candidate.bound_as);
            (window.clone(), choose(&engine, &bindings, candidate, without))
        })
        .collect();
    shared_layouts(&mut choices, &candidates);
    parts(&mut choices, &registry);

    // MAP-198E rule 2: the paths left out, by the window whose bindings they are, written where the engine reads them.
    let mut wanted: BTreeMap<String, BTreeSet<String>> = BTreeMap::new();
    for (window, choice) in &choices {
        if let Choice::Base { left_out } = choice
            && !left_out.is_empty()
        {
            wanted
                .entry(candidates[window].bound_as.clone())
                .or_default()
                .extend(left_out.iter().cloned());
        }
    }
    let mut orders: BTreeMap<String, Vec<usize>> = BTreeMap::new();
    for window in wanted.keys() {
        orders.insert(window.clone(), table_order(package, window)?);
    }
    let mut settled: BTreeMap<String, (usize, BTreeSet<String>)> = BTreeMap::new();
    // A window with no `ids` table to write to cannot leave anything out.
    let mut failed: BTreeSet<String> = orders
        .iter()
        .filter(|(_, order)| order.is_empty())
        .map(|(window, _)| window.clone())
        .collect();
    let mut pending: BTreeMap<String, usize> = wanted
        .keys()
        .filter(|window| !failed.contains(*window))
        .map(|window| (window.clone(), 0))
        .collect();
    while !pending.is_empty() {
        let mut trial = settled.clone();
        for (window, step) in &pending {
            trial.insert(window.clone(), (orders[window][*step], wanted[window].clone()));
        }
        let together = Engine::load(package, &with_blanks(package, &trial)?).ok();
        let mut next = BTreeMap::new();
        for (window, step) in std::mem::take(&mut pending) {
            let at = orders[&window][step];
            let works = match &together {
                Some(engine) => confirmed(engine, &candidates, &window),
                // One file the engine refuses: each window's tried alone.
                None => {
                    let mut alone = settled.clone();
                    alone.insert(window.clone(), (at, wanted[&window].clone()));
                    Engine::load(package, &with_blanks(package, &alone)?)
                        .is_ok_and(|engine| confirmed(&engine, &candidates, &window))
                }
            };
            if works {
                settled.insert(window.clone(), (at, wanted[&window].clone()));
            } else if step + 1 < orders[&window].len() {
                next.insert(window, step + 1);
            } else {
                failed.insert(window);
            }
        }
        pending = next;
    }
    for (window, choice) in &mut choices {
        if failed.contains(&candidates[window].bound_as) {
            *choice = Choice::Look("the engine still binds the controls it lacks with them left out".into());
        }
    }
    parts(&mut choices, &registry);
    settled.retain(|window, _| {
        choices.iter().any(|(other, choice)| {
            candidates[other].bound_as == *window && matches!(choice, Choice::Base { .. })
        })
    });

    // The registry: each window that serves takes the base's layouts; the world map's width variants follow theirs.
    let mut renamed: BTreeMap<String, String> = BTreeMap::new();
    let mut strings: BTreeMap<String, String> = BTreeMap::new();
    for (window, choice) in &choices {
        let candidate = &candidates[window];
        match choice {
            Choice::Look(reason) => {
                lines.insert(window.clone(), kept(reason));
            }
            Choice::Base { .. } => {
                let entry = registry
                    .get_mut(window)
                    .and_then(Value::as_table_mut)
                    .ok_or("MAP-198E: a registry entry")?;
                let ids: BTreeMap<u32, &str> = candidate
                    .base
                    .iter()
                    .map(|(nation, (id, _))| (*nation, id.as_str()))
                    .collect();
                let same = ids.values().collect::<BTreeSet<_>>().len() == 1;
                let layout = match entry.get("layout") {
                    Some(Value::String(_)) if same => {
                        Value::String(ids.values().next().ok_or("a layout")?.to_string())
                    }
                    _ => Value::Table(
                        ids.iter()
                            .map(|(nation, id)| (nation.to_string(), Value::String((*id).to_owned())))
                            .collect(),
                    ),
                };
                entry.insert("layout".into(), layout);
                for (id, parsed) in &candidate.rewritten {
                    let asset = package.peek(id).ok_or("listed")?;
                    let (kind, role) = (asset.kind, asset.role);
                    package.replace(ValidatedAsset::new(crate::asset::Asset {
                        id: id.parse()?,
                        kind,
                        role,
                        bytes: layout::write(parsed)?.into_bytes(),
                    })?)?;
                }
                for (nation, (look, _)) in &candidate.look {
                    if let Some((base, _)) = candidate.base.get(nation) {
                        renamed.insert(look.clone(), base.clone());
                    }
                }
                let left_out = settled
                    .get(&candidate.bound_as)
                    .map(|(_, paths)| paths.iter().cloned().collect())
                    .unwrap_or_default();
                lines.insert(
                    window.clone(),
                    LaterWindow {
                        layout: Source::Base,
                        kept: None,
                        left_out,
                        removed: candidate.driven.removed.iter().cloned().collect(),
                        images: candidate.driven.images.iter().cloned().collect(),
                        entry: candidate.entry.is_some(),
                    },
                );
                strings.extend(candidate.driven.strings.clone());
            }
        }
    }
    if matches!(choices.get("world_map"), Some(Choice::Base { .. }))
        && let Some(entry) = registry.get_mut("world_map")
    {
        follow_variants(entry, &renamed);
    }
    package.replace(ValidatedAsset::toml(registry::ASSET_ID, kind, role, &registry)?)?;
    add_strings(package, &strings)?;
    if hotkeys_before.is_some() {
        if matches!(choices.get(HOTKEYS), Some(Choice::Base { .. })) {
            bind_hotkeys(package, report)?;
        } else {
            restore(package, hotkeys_before.as_ref())?;
        }
    }
    for (file, doc) in with_blanks(package, &settled)? {
        let asset = package.peek(&file).ok_or("listed")?;
        let (kind, role) = (asset.kind, asset.role);
        package.replace(ValidatedAsset::toml(&file, kind, role, &doc)?)?;
    }
    for (window, (at, paths)) in &settled {
        let paths: Vec<String> = paths.iter().map(|path| format!("`{path}`")).collect();
        warn(
            report,
            ID_TABLES[*at].0,
            format!(
                "MAP-198E (Q-2344): `{window}` draws the client's own layout, which lacks {}; they are left out",
                paths.join(", ")
            ),
        );
    }
    if let Some(look) = report.look.as_mut() {
        look.later_windows = lines;
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use cs_pack_core::{AssetKind, Role};

    use super::*;

    /// A window the default profile binds with buttons, images and texts only (15 of them).
    const WINDOW: &str = "treasury";

    fn add(package: &mut Package, id: &str, text: &str) {
        let table: Table = toml::from_str(text).unwrap();
        package
            .add(vec![
                ValidatedAsset::toml(id, AssetKind::Profile, Role::Client, &table).unwrap(),
            ])
            .unwrap();
    }

    /// A package with the default profile and empty `hud.toml` and `wkc.toml`, and the engine as it loads that.
    fn engine() -> (Package, Engine) {
        engine_with("'hud', 'wkc'", &[])
    }

    /// As [`engine`], with the manifest's parts `parts` and the profile files `files` besides.
    fn engine_with(parts: &str, files: &[(&str, String)]) -> (Package, Engine) {
        let mut package = Package::default();
        add(
            &mut package,
            cs_profile::MANIFEST_ID,
            &format!(
                "name = 'later_hud'\nversion = '1.0.0'\nprofile_api = '{}'\n[parts]\nvalues = [{parts}]\n",
                cs_profile::PROFILE_API
            ),
        );
        add(&mut package, "profile/hud.toml", "");
        add(&mut package, "profile/wkc.toml", "");
        for (id, text) in files {
            add(&mut package, id, text);
        }
        let engine = Engine::load(&package, &BTreeMap::new()).unwrap();
        (package, engine)
    }

    /// Every bound path of `window`, with its kind, as the engine binds it under `engine`'s profile.
    fn bound(engine: &Engine, window: &str) -> Vec<(String, cs_profile::engine::ui_bindings::Kind)> {
        let empty = layout::read(
            b"format = 1\ndesign_size = [1024, 768]\n[root]\nkind = \"window\"\nrect = [0, 0, 1, 1]\n",
        )
        .unwrap()
        .root;
        engine
            .bindings()
            .expand(window, 1, &empty)
            .bindings
            .into_iter()
            .filter(|binding| binding.requirement != Requirement::HideOnly)
            .map(|binding| (binding.path, binding.kind))
            .collect()
    }

    /// A layout with a control of a kind the binding takes for every bound path of `window` but those in `drop`; a path
    /// in `swap` gets a control of a kind it refuses.
    fn generated(engine: &Engine, window: &str, drop: &[&str], swap: &[&str]) -> LayoutNode {
        use cs_profile::engine::ui_bindings::Kind;
        let mut root = Table::new();
        for (path, kind) in bound(engine, window) {
            if drop.contains(&path.as_str()) {
                continue;
            }
            let kind = if swap.contains(&path.as_str()) {
                match kind {
                    Kind::Text | Kind::TextOrList => Kind::Image,
                    _ => Kind::Text,
                }
            } else {
                kind
            };
            let mut node: Table = toml::from_str(match kind {
                Kind::Area | Kind::WindowOrArea => "kind = 'area'\narea_kind = 0",
                Kind::Button | Kind::ButtonOrImage | Kind::TextOrButton => "kind = 'button'",
                Kind::Image => "kind = 'image'",
                Kind::Text | Kind::TextOrList => "kind = 'text'\nfont = { role = 'ui', size = 9.0 }",
                Kind::Any | Kind::Window => "kind = 'window'",
                other => panic!("{window}: no fixture control for {other:?}"),
            })
            .unwrap();
            node.insert(
                "rect".into(),
                toml::from_str::<Table>("r = [0, 0, 10, 10]").unwrap()["r"].clone(),
            );
            let steps: Vec<&str> = path.split('/').collect();
            let mut parent = &mut root;
            for step in &steps[..steps.len() - 1] {
                let children = parent
                    .entry("children")
                    .or_insert_with(|| Value::Array(Vec::new()))
                    .as_array_mut()
                    .unwrap();
                let at = children
                    .iter()
                    .position(|child| child.get("id").and_then(Value::as_str) == Some(step))
                    .unwrap_or_else(|| {
                        children.push(Value::Table(
                            toml::from_str(&format!("id = '{step}'\nkind = 'window'\nrect = [0, 0, 10, 10]"))
                                .unwrap(),
                        ));
                        children.len() - 1
                    });
                parent = children[at].as_table_mut().unwrap();
            }
            node.insert("id".into(), Value::String(steps[steps.len() - 1].to_owned()));
            parent
                .entry("children")
                .or_insert_with(|| Value::Array(Vec::new()))
                .as_array_mut()
                .unwrap()
                .push(Value::Table(node));
        }
        root.insert("kind".into(), Value::String("window".into()));
        root.insert(
            "rect".into(),
            toml::from_str::<Table>("r = [0, 0, 100, 100]").unwrap()["r"].clone(),
        );
        let document = Table::from_iter([
            ("format".to_owned(), Value::Integer(1)),
            (
                "design_size".to_owned(),
                toml::from_str::<Table>("r = [1024, 768]").unwrap()["r"].clone(),
            ),
            ("root".to_owned(), Value::Table(root)),
        ]);
        layout::read(toml::to_string(&document).unwrap().as_bytes())
            .unwrap()
            .root
    }

    fn candidate(look: LayoutNode, base: LayoutNode) -> Candidate {
        Candidate {
            bound_as: WINDOW.into(),
            look: [1, 2]
                .map(|nation| (nation, ("ui/look.cslayout".to_owned(), look.clone())))
                .into(),
            base: [1, 2]
                .map(|nation| (nation, ("ui/base.cslayout".to_owned(), base.clone())))
                .into(),
            rewritten: BTreeMap::new(),
            driven: Driven::default(),
            entry: None,
        }
    }

    /// MAP-198E rules 1 and 2: a layout with every bound control serves as it is; one that lacks a few pictures or
    /// handles serves with those left out; one that lacks anything else, or more, keeps the look's (Q-2350).
    #[test]
    fn map_198e_the_base_layout_serves_with_at_most_a_few_left_out() {
        let (_, engine) = engine();
        let bindings = engine.bindings();
        let look = generated(&engine, WINDOW, &[], &[]);
        let choice = |base| choose(&engine, &bindings, &candidate(look.clone(), base), &["str_close"]);
        assert_eq!(
            choose(
                &engine,
                &bindings,
                &candidate(look.clone(), generated(&engine, WINDOW, &["str_close"], &[])),
                &[]
            ),
            Choice::Look(
                "it lacks `str_close`, which is not a picture or handle it can do without (Q-2350)".into()
            )
        );
        assert_eq!(
            choice(generated(&engine, WINDOW, &[], &[])),
            Choice::Base {
                left_out: BTreeSet::new()
            }
        );
        assert_eq!(
            choice(generated(&engine, WINDOW, &["str_close"], &[])),
            Choice::Base {
                left_out: BTreeSet::from(["str_close".to_owned()])
            }
        );
        let seven = [
            "str_close",
            "str_in",
            "str_notice",
            "str_notice2",
            "str_taxchange",
            "str_tribute",
            "btn_tribute",
        ];
        assert_eq!(
            choice(generated(&engine, WINDOW, &seven, &[])),
            Choice::Look("7 of its 15 bound controls are missing".into())
        );
        // The engine looks a single ID up among controls of the kinds its binding takes, so one of another kind is
        // missing to it, and left out like a missing one.
        assert_eq!(
            choice(generated(&engine, WINDOW, &[], &["str_close"])),
            Choice::Base {
                left_out: BTreeSet::from(["str_close".to_owned()])
            }
        );
    }

    /// A layout's root from the body of its `[root]` table.
    fn node(body: &str) -> LayoutNode {
        layout::read(format!("format = 1\ndesign_size = [1024, 768]\n[root]\n{body}").as_bytes())
            .unwrap()
            .root
    }

    /// MAP-198E items 5 and 6 (Q-2351): the named group, button, entry and progress bar no binding finds, that hold
    /// nothing bound and that the look lacks, go with what is in them; unnamed art, named images, and what the look
    /// has stay. An unbound Korean text gets its entry's string, or is noted.
    #[test]
    fn map_198e_what_cs_cannot_drive_is_left_out() {
        let (package, engine) = engine();
        let bindings = engine.bindings();
        let look = generated(&engine, WINDOW, &[], &[]);
        let mut base = generated(&engine, WINDOW, &[], &[]);
        let text = |id: &str, literal: &str| {
            node(&format!(
                "id = \"{id}\"\nkind = \"text\"\nrect = [0, 0, 1, 1]\nfont = {{ role = \"ui\", size = 9.0 }}\n\
                 text = {{ literal = \"{literal}\" }}\n"
            ))
        };
        let control = |id: &str, kind: &str| {
            node(&format!(
                "id = \"{id}\"\nkind = \"{kind}\"\nrect = [0, 0, 1, 1]\n"
            ))
        };
        let mut popup = control("base_popup", "window");
        popup.children.push(control("btn_popup_ok", "button"));
        popup.children.push(text("str_popup", "\\uAC00"));
        let mut bag = control("btn_bag1", "button");
        let mut face = control("", "image");
        face.children.push(text("", "\\uAC00\\uAC01"));
        bag.children.push(face);
        // A bound text keeps its sample; the engine writes it.
        let bound_text = bound(&engine, WINDOW)
            .into_iter()
            .find(|(path, kind)| !path.contains('/') && *kind == cs_profile::engine::ui_bindings::Kind::Text)
            .unwrap()
            .0;
        for child in &mut base.children {
            if child.id == bound_text
                && let layout::NodeKind::Text(text) = &mut child.kind
            {
                text.text = Some(layout::TextValue::Literal("\u{AC00}".into()));
            }
        }
        let mut art = control("base_art", "window");
        art.children.push(control("", "image"));
        art.children.push(control("img_corner", "image"));
        base.children.extend([
            art,
            popup,
            control("btn_extra", "button"),
            control("", "button"),
            control("img_extra", "image"),
            control("img_TrashLock", "image"),
            text("text_id_title", "\\uAC00"),
            bag,
        ]);
        let mut look_with = look.clone();
        look_with.children.push(control("btn_extra", "button"));
        look_with.children.push(control("btn_bag1", "button"));
        let looks = [1, 2]
            .map(|nation| (nation, ("ui/look.cslayout".to_owned(), look_with.clone())))
            .into();
        let mut bases = [1, 2]
            .map(|nation| (nation, ("ui/base.cslayout".to_owned(), base.clone())))
            .into();
        let mut parsed = layout::read(
            b"format = 1\ndesign_size = [1024, 768]\n[root]\nkind = \"window\"\nrect = [0, 0, 1, 1]\n",
        )
        .unwrap();
        parsed.root = base.clone();
        let mut rewritten = BTreeMap::from([("ui/base.cslayout".to_owned(), parsed)]);
        let of = |window| DriveWindow {
            window,
            bound_as: WINDOW,
            look: &looks,
        };
        let driven = drive(
            &package,
            &engine,
            &bindings,
            of(INVENTORY),
            &mut bases,
            &mut rewritten,
        )
        .unwrap();
        assert_eq!(
            driven.removed,
            BTreeSet::from(["base_popup".to_owned(), "img_TrashLock".to_owned()])
        );
        assert_eq!(
            driven.images,
            BTreeSet::from(["base_art".to_owned(), "img_extra".to_owned()])
        );
        assert_eq!(
            driven.strings,
            BTreeMap::from([
                ("ko.ui.inventory.btn_bag1".to_owned(), "Bag 1".to_owned()),
                ("ko.ui.inventory.text_id_title".to_owned(), "Inventory".to_owned()),
            ])
        );
        assert_eq!(driven.korean, None);
        let root = &rewritten["ui/base.cslayout"].root;
        assert_eq!(bases[&1].1, *root);
        let ids: Vec<&str> = root.children[root.children.len() - 5..]
            .iter()
            .map(|child| child.id.as_str())
            .collect();
        assert_eq!(ids, ["btn_extra", "", "img_extra", "text_id_title", "btn_bag1"]);
        let text_of = |node: &LayoutNode| match &node.kind {
            layout::NodeKind::Text(text) => text.text.clone(),
            _ => None,
        };
        let title = root
            .children
            .iter()
            .find(|child| child.id == "text_id_title")
            .unwrap();
        assert_eq!(
            text_of(title),
            Some(layout::TextValue::Id(cs_formats::strings::StringId(
                "ko.ui.inventory.text_id_title".into()
            )))
        );
        let sample = root.children.iter().find(|child| child.id == bound_text).unwrap();
        assert_eq!(
            text_of(sample),
            Some(layout::TextValue::Literal("\u{AC00}".into()))
        );

        // Another window has no entries: its first Korean text is noted, and nothing is dropped by name.
        let mut bases = [1, 2]
            .map(|nation| (nation, ("ui/base.cslayout".to_owned(), base.clone())))
            .into();
        let mut parsed = rewritten.remove("ui/base.cslayout").unwrap();
        parsed.root = base.clone();
        let mut rewritten = BTreeMap::from([("ui/base.cslayout".to_owned(), parsed)]);
        let driven = drive(
            &package,
            &engine,
            &bindings,
            of(WINDOW),
            &mut bases,
            &mut rewritten,
        )
        .unwrap();
        assert!(driven.images.contains("img_TrashLock"));
        assert_eq!(driven.korean.as_deref(), Some("text_id_title"));
        let mut kept = candidate(look.clone(), look.clone());
        kept.driven = driven;
        assert_eq!(
            choose(&engine, &bindings, &kept, &[]),
            Choice::Look(
                "its text `text_id_title` is a Korean sample that no binding writes and no entry names (Q-2351)".into()
            )
        );
        assert!(has_hangul("\u{3131}") && !has_hangul("Bag 1"));
    }

    /// MAP-198E item 6 (Q-2353): the text inside a bound entry is the engine's, and so is every text under a bound
    /// button in a window whose button labels the engine writes; elsewhere such a text is a sample.
    #[test]
    fn map_198e_texts_the_engine_writes_through_their_entry_or_button() {
        let korean = "text = { literal = \"\\uAC00\" }\nfont = { role = \"ui\", size = 9.0 }\n";
        let mut root = node(&format!(
            "kind = \"window\"\nrect = [0, 0, 100, 100]\n\
             [[root.children]]\nid = \"edit_name\"\nkind = \"entry\"\nrect = [0, 0, 10, 10]\npassword = false\n\
             digits = false\nmulti_line = false\nauto_scroll = false\nreplace_on_first_key = false\nmax_bytes = 20\n{korean}\
             [[root.children.children]]\nid = \"\"\nkind = \"text\"\nrect = [0, 0, 10, 10]\n{korean}\
             [[root.children]]\nid = \"btn_answer\"\nkind = \"button\"\nrect = [0, 0, 10, 10]\n\
             [[root.children.children]]\nid = \"\"\nkind = \"image\"\nrect = [0, 0, 10, 10]\n\
             [[root.children.children.children]]\nid = \"\"\nkind = \"text\"\nrect = [0, 0, 10, 10]\n{korean}"
        ));
        let bound = BTreeSet::from([vec![0], vec![1]]);
        let korean_in = |root: &mut LayoutNode, labelled: bool| {
            let mut driven = Driven::default();
            Texts {
                bound: &bound,
                window: "npc_dialogue",
                entries: &[],
                labelled,
            }
            .name(
                root,
                &mut Vec::new(),
                &mut Vec::new(),
                Held::default(),
                &mut driven,
            );
            driven.korean
        };
        assert_eq!(korean_in(&mut root, true), None);
        assert_eq!(korean_in(&mut root, false).as_deref(), Some("btn_answer//"));
        assert!(LABELLED.contains(&"npc_dialogue") && !LABELLED.contains(&"helper"));
        // An entry nobody binds holds a sample.
        let unbound = BTreeSet::from([vec![1]]);
        let mut driven = Driven::default();
        Texts {
            bound: &unbound,
            window: "npc_dialogue",
            entries: &[],
            labelled: true,
        }
        .name(
            &mut root,
            &mut Vec::new(),
            &mut Vec::new(),
            Held::default(),
            &mut driven,
        );
        assert_eq!(driven.korean.as_deref(), Some("edit_name/"));
    }

    /// MAP-198F (Q-2354): `hp_bar`'s level and name become two texts, its area an empty group, and its third row and the
    /// controls CS has no value for are left out, the bottom picture and the root shorter by the row.
    #[test]
    fn map_198f_the_later_hp_bar_takes_its_entry() {
        let control = |id: &str, kind: &str, rect: &str| {
            format!("[[root.children]]\nid = \"{id}\"\nkind = \"{kind}\"\nrect = {rect}\n")
        };
        let mut source = String::from("kind = \"window\"\nrect = [0, 0, 277, 100]\n");
        source += &control("img_bot_bg", "image", "[2, 81, 241, 100]");
        source += &control("img_mid_bg", "image", "[0, 65, 241, 81]");
        source += &control("img_Reporter", "image", "[244, 27, 277, 49]");
        source += &control("progress_VP", "progress", "[27, 66, 218, 80]");
        source += &control("progress_HP_undead", "progress", "[27, 35, 218, 49]");
        source += &control("Text_VP", "text", "[85, 67, 162, 79]");
        source += "font = { role = \"ui\", size = 9.0 }\n";
        source += &control("text_level_id", "text", "[32, 13, 216, 26]");
        source += "font = { role = \"ui\", size = 9.0 }\ncolour = 4294901760\n";
        source += &control("area_HPBar", "area", "[0, 5, 244, 86]");
        source += "area_kind = 0\n";
        let mut root = node(&source);
        rewrite_hp_bar(&mut root).unwrap();
        assert_eq!(root.rect, [0, 0, 277, 84]);
        let ids: Vec<&str> = root.children.iter().map(|child| child.id.as_str()).collect();
        assert_eq!(ids, ["img_bot_bg", "text_id", "text_level", "area_HPBar"]);
        assert_eq!(root.children[0].rect, [2, 65, 241, 84]);
        assert_eq!(root.children[1].rect, [32, 13, 186, 26]);
        assert_eq!(root.children[2].rect, [188, 13, 216, 26]);
        let layout::NodeKind::Text(level) = &root.children[2].kind else {
            panic!("a text");
        };
        assert_eq!(
            (level.align, level.colour),
            (layout::HorizontalAlign::Right, 4294901760)
        );
        let layout::NodeKind::Text(name) = &root.children[1].kind else {
            panic!("a text");
        };
        assert_eq!(name.align, layout::HorizontalAlign::Left);
        assert!(matches!(root.children[3].kind, layout::NodeKind::Window { .. }));
        assert_eq!(root.children[3].rect, [0, 5, 244, 86]);
        // Without a control the entry names, it does not apply.
        let mut short = node(&control("img_bot_bg", "image", "[2, 81, 241, 100]").replace(
            "[[root.children]]",
            "kind = \"window\"\nrect = [0, 0, 277, 100]\n[[root.children]]",
        ));
        assert_eq!(rewrite_hp_bar(&mut short), Err("it has no `img_mid_bg`".into()));
    }

    /// MAP-198F (Q-2354): the hot-key bar's profile has ten slots in two groups with the backgrounds as icons, which the
    /// engine takes; keys 9 and 0 go to the new slots only where no binding holds them.
    #[test]
    fn map_198f_the_later_hotkey_bar_has_ten_slots() {
        let before = "shared_slots = true\n[window]\nframe_over_slots = true\n[[window.layouts]]\ngroup = 'Hotkey_Vertical'\n\
                      slots = ['0']\ncounts = ['0']\nicons = ['img0']\nnames = ['10']\npage = 'strpage0'\n";
        let current: Table = toml::from_str(before).unwrap();
        let profile = hotkeys_profile(&current);
        assert_eq!(profile["slots"].as_integer(), Some(10));
        assert_eq!(profile["shared_slots"].as_bool(), Some(true));
        let rows = profile["window"]["layouts"].as_array().unwrap();
        assert_eq!(rows.len(), 2);
        assert_eq!(rows[1]["group"].as_str(), Some("Hotkey_Horizontal"));
        assert_eq!(rows[1]["slots"].as_array().unwrap()[9].as_str(), Some("19"));
        assert_eq!(rows[1]["counts"].as_array().unwrap()[0].as_str(), Some("20"));
        assert_eq!(rows[0]["icons"].as_array().unwrap()[9].as_str(), Some("imb_bg_9"));
        assert!(rows[0]["names"].as_array().unwrap().is_empty());
        let cells: Table =
            toml::from_str("[[area_kinds]]\nkind = 8\nrole = 'hotkey'\nwindow = 'hotkeys'\n").unwrap();
        let cells = hotkey_cells(&cells).unwrap();
        let rows = cells["area_kinds"].as_array().unwrap();
        assert_eq!(rows.len(), 2);
        assert_eq!(rows[0]["count_offset"].as_integer(), Some(10));
        assert_eq!(rows[0]["cells"].as_array().unwrap()[9].as_integer(), Some(19));
        assert!(rows[1].get("cells").is_none());
        let (_, engine) = engine_with(
            "'hud', 'wkc', 'hotkeys', 'iwn'",
            &[
                (HOTKEYS_FILE, toml::to_string(&profile).unwrap()),
                (CELLS_FILE, toml::to_string(&cells).unwrap()),
            ],
        );
        let groups = node(
            "kind = \"window\"\nrect = [0, 0, 479, 467]\n\
             [[root.children]]\nid = \"Hotkey_Horizontal\"\nkind = \"window\"\nrect = [0, 1, 474, 53]\n\
             [[root.children.children]]\nid = \"10\"\nkind = \"area\"\narea_kind = 8\nrect = [74, 11, 106, 43]\n\
             [[root.children.children]]\nid = \"20\"\nkind = \"text\"\nrect = [77, 30, 106, 43]\n\
             font = { role = \"ui\", size = 9.0 }\n\
             [[root.children]]\nid = \"Hotkey_vertical\"\nkind = \"window\"\nrect = [14, 1, 65, 467]\n",
        );
        let expanded = engine.bindings().expand(HOTKEYS, 1, &groups).bindings;
        // The horizontal group's cell counts by the entry's count text, not by a text of the cell's own ID.
        let ten: Vec<_> = expanded.iter().filter(|binding| binding.path == "10").collect();
        assert!(
            !ten.is_empty() && ten.iter().all(|binding| binding.node.is_some()),
            "{ten:?}"
        );
        let paths: Vec<String> = expanded.into_iter().map(|binding| binding.path).collect();
        assert!(
            paths.iter().any(|path| path == "Hotkey_vertical/imb_bg_9"),
            "{paths:?}"
        );
        assert!(
            paths.iter().any(|path| path == "Hotkey_Horizontal/19"),
            "{paths:?}"
        );

        let mut bindings: Table = toml::from_str(
            "[[bind]]\naction = 'hud.chat_view'\nkeys = ['Digit9']\n[[bind]]\naction = 'sit'\nkeys = ['KeyC']\n",
        )
        .unwrap();
        let taken = hotkey_binds(&mut bindings);
        assert_eq!(taken, [(9, "Digit9", "hud.chat_view".to_owned())]);
        let binds = bindings["bind"].as_array().unwrap();
        assert_eq!(binds.len(), 3);
        assert_eq!(binds[2]["action"].as_str(), Some("hotkey:10"));
        assert_eq!(binds[2]["keys"].as_array().unwrap()[0].as_str(), Some("Digit0"));
        // Per group: the group, ten slots, ten counts (the vertical's share their IDs), ten icons, six buttons, a page.
        assert_eq!(hotkey_names().len(), 2 * (1 + 30 + 6 + 1));
    }

    /// MAP-198E rule 2: the paths left out are written as empty `ids` values, and the engine binds nothing the layout
    /// lacks once they are in the table it reads them from; in another table they change nothing.
    #[test]
    fn map_198e_what_is_left_out_is_confirmed_by_the_engine() {
        let (package, engine) = engine();
        let base = generated(&engine, WINDOW, &["str_close"], &[]);
        let candidates = BTreeMap::from([(WINDOW.to_owned(), candidate(base.clone(), base))]);
        assert!(!confirmed(&engine, &candidates, WINDOW));
        let left_out = BTreeSet::from(["str_close".to_owned()]);
        let at = |file: &str| ID_TABLES.iter().position(|(table, _)| *table == file).unwrap();
        let works = |at: usize| {
            let blanks = BTreeMap::from([(WINDOW.to_owned(), (at, left_out.clone()))]);
            let files = with_blanks(&package, &blanks).unwrap();
            Engine::load(&package, &files).is_ok_and(|engine| confirmed(&engine, &candidates, WINDOW))
        };
        assert!(works(at("profile/wkc.toml")));
        assert!(!works(at("profile/hud.toml")));
        let files = with_blanks(
            &package,
            &BTreeMap::from([(WINDOW.to_owned(), (at("profile/wkc.toml"), left_out.clone()))]),
        )
        .unwrap();
        assert_eq!(
            files["profile/wkc.toml"]["wkc"]["windows"][WINDOW]["ids"]["str_close"].as_str(),
            Some("")
        );
        assert_eq!(table_order(&package, WINDOW).unwrap(), vec![0, 3]);
    }

    /// MAP-198E rule 4: `status`'s pages keep the look's layouts with it, and the world map keeps its own while a width
    /// variant the registry has could not be checked; its variants follow the layouts their windows take.
    #[test]
    fn map_198e_a_window_of_parts_changes_as_a_whole() {
        let base = || Choice::Base {
            left_out: BTreeSet::new(),
        };
        let registry: Table = toml::from_str(
            "[status]
[status_page]
[friends]
[world_map]
[world_map_1280]
",
        )
        .unwrap();
        let mut choices = BTreeMap::from([
            (
                "status".to_owned(),
                Choice::Look("8 of its 9 bound controls are missing".into()),
            ),
            ("status_page".to_owned(), base()),
            ("friends".to_owned(), base()),
            ("world_map".to_owned(), base()),
        ]);
        parts(&mut choices, &registry);
        assert_eq!(
            choices["status"],
            Choice::Look("8 of its 9 bound controls are missing".into())
        );
        for window in ["status_page", "friends"] {
            assert_eq!(
                choices[window],
                Choice::Look("it changes with `status`, which keeps the look's layout".into())
            );
        }
        assert_eq!(
            choices["world_map"],
            Choice::Look("it changes with `world_map_1280`, which keeps the look's layout".into())
        );
        choices.insert("world_map".into(), base());
        choices.insert("world_map_1280".into(), base());
        parts(&mut choices, &registry);
        assert_eq!(choices["world_map"], base());

        let mut entry: Value = toml::from_str::<Table>(
            "place = { by_width = [{ min_width = 0, layout = 'ui/a.cslayout' }, { min_width = 1280, layout = 'ui/b.cslayout' }] }",
        )
        .unwrap()
        .into();
        follow_variants(
            &mut entry,
            &BTreeMap::from([("ui/b.cslayout".to_owned(), "ui/later_b.cslayout".to_owned())]),
        );
        let variants = entry["place"]["by_width"].as_array().unwrap();
        assert_eq!(variants[0]["layout"].as_str(), Some("ui/a.cslayout"));
        assert_eq!(variants[1]["layout"].as_str(), Some("ui/later_b.cslayout"));
    }

    /// MAP-198E rule 3 (Q-2345): the panel's five controls move into the drop area at their place on the window and in
    /// their order, its three lines become one text holding all three, and the emptied group is left out.
    #[test]
    fn map_198e_the_destroy_panel_moves_into_the_drop_area() {
        let text = |id: &str, rect: &str, size: f32| {
            format!(
                "[[root.children.children]]\nid = \"{id}\"\nkind = \"text\"\nrect = {rect}\nsingle_line = true\n\
                 colour = 4294901760\nalign = \"centre\"\nfont = {{ role = \"ui\", size = {size:.1} }}\n"
            )
        };
        let control = |id: &str, kind: &str, rect: &str| {
            format!("[[root.children.children]]\nid = \"{id}\"\nkind = \"{kind}\"\nrect = {rect}\n")
        };
        let mut source = String::from(
            "format = 1\ndesign_size = [1024, 768]\n[root]\nkind = \"window\"\nrect = [0, 0, 601, 617]\n\
             [[root.children]]\nid = \"area_samma\"\nkind = \"area\"\narea_kind = 0\nrect = [529, 308, 573, 352]\n\
             [[root.children]]\nid = \"base_samma\"\nkind = \"window\"\nrect = [236, 250, 521, 384]\n",
        );
        source += &control("img_Destroy_bottom", "image", "[0, 116, 285, 134]");
        source += &control("img_Destroy_middle", "image", "[0, 18, 285, 116]");
        source += &control("img_Destroy_top", "image", "[0, 0, 285, 18]");
        source += &control("btn_Destroy_ok", "button", "[56, 88, 138, 118]");
        source += &control("btn_Destroy_cancel", "button", "[143, 88, 225, 118]");
        source += &text("string_Destroy1", "[54, 17, 237, 38]", 9.0);
        source += &text("string_Destroy3", "[26, 62, 259, 88]", 8.0);
        source += &text("string_Destroy2", "[26, 37, 259, 64]", 8.0);
        let mut parsed = layout::read(source.as_bytes()).unwrap();
        move_destroy_panel(&mut parsed.root).unwrap();
        // Written and read back in the layout format.
        let root = layout::read(layout::write(&parsed).unwrap().as_bytes())
            .unwrap()
            .root;
        assert_eq!(root.children.len(), 1);
        let area = &root.children[0];
        let ids: Vec<&str> = area.children.iter().map(|child| child.id.as_str()).collect();
        assert_eq!(
            ids,
            [
                "img_Destroy_bottom",
                "img_Destroy_middle",
                "img_Destroy_top",
                "btn_Destroy_ok",
                "btn_Destroy_cancel",
                "string_Destroy"
            ]
        );
        // The panel stood at (236, 250) on the window, the drop area stands at (529, 308).
        assert_eq!(area.children[2].rect, [-293, -58, -8, -40]);
        let joined = &area.children[5];
        assert_eq!(joined.rect, [-267, -41, -34, 30]);
        let layout::NodeKind::Text(text) = &joined.kind else {
            panic!("a text");
        };
        assert!(!text.single_line);
        assert_eq!(text.colour, 4294901760);
        assert_eq!(text.font.size, 9.0);

        // A panel holding anything else is not moved.
        let other = source.clone() + &control("img_other", "image", "[0, 0, 1, 1]");
        let mut parsed = layout::read(other.as_bytes()).unwrap();
        assert_eq!(
            move_destroy_panel(&mut parsed.root),
            Err("`base_samma` also holds `img_other`".into())
        );
    }
}
