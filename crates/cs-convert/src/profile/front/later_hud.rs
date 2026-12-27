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
use chat::{CHAT, CHAT_FILE, chat_names, chat_profile, rewrite_chat};
use taskbar::{TASK_BAR, rewrite_taskbar, taskbar_names};

mod chat;
mod info;
mod taskbar;
mod windows;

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

/// Q-2344: the windows that keep the look's layouts until they have a mapping entry, whatever the check finds. The
/// others named there have theirs ([`ENTRIES`]), or, `storage`, need none; `task_bar` has its own with an engine that
/// declares HUD-031A's keys.
const OWN_ENTRIES: [&str; 1] = [TASK_BAR];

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

const ENTRIES: [Entry; 39] = [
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
    // Q-2402: the information box's options group has no counterpart.
    Entry {
        window: CHAT,
        names: chat_names,
        blank: &["base_option"],
        rewrite: rewrite_chat,
    },
    // Q-2400: HUD-030's variants and frame, which the states replace.
    Entry {
        window: TASK_BAR,
        names: taskbar_names,
        blank: &taskbar::BLANK,
        rewrite: rewrite_taskbar,
    },
    // Q-2403: the windows of the later client's first batch.
    Entry {
        window: "party",
        names: windows::party_names,
        blank: &windows::PARTY_BLANK,
        rewrite: windows::rewrite_party,
    },
    Entry {
        window: "shop",
        names: windows::shop_names,
        blank: &[],
        rewrite: windows::rewrite_shop,
    },
    Entry {
        window: "trade",
        names: windows::trade_names,
        blank: &[],
        rewrite: windows::rewrite_trade,
    },
    Entry {
        window: "exit_menu",
        names: windows::exit_menu_names,
        // The settings button (SET-050), which the small panel has no counterpart for.
        blank: &["btn_option"],
        rewrite: windows::rewrite_exit_menu,
    },
    Entry {
        window: "resurrection",
        names: windows::resurrection_names,
        blank: &[],
        rewrite: windows::rewrite_resurrection,
    },
    Entry {
        window: "warp_list",
        names: windows::warp_list_names,
        blank: &[],
        rewrite: windows::rewrite_warp_list,
    },
    Entry {
        window: "quest_complete",
        names: windows::quest_complete_names,
        blank: &windows::QUEST_COMPLETE_BLANK,
        rewrite: windows::rewrite_nothing,
    },
    Entry {
        window: "helper",
        names: windows::helper_names,
        blank: &[],
        rewrite: windows::rewrite_helper,
    },
    // Q-2403: the second batch.
    Entry {
        window: "status",
        names: windows::status_names,
        blank: &[],
        rewrite: windows::rewrite_status,
    },
    Entry {
        window: "status_page",
        names: windows::no_names,
        blank: &[],
        rewrite: windows::rewrite_status_page,
    },
    Entry {
        window: "friends",
        names: windows::friends_names,
        blank: &[],
        rewrite: windows::rewrite_friends,
    },
    // Q-2403: the third batch.
    Entry {
        window: "mail",
        names: windows::mail_names,
        blank: &windows::MAIL_BLANK,
        rewrite: windows::rewrite_mail,
    },
    Entry {
        window: "mail_alarm",
        names: windows::mail_alarm_names,
        blank: &[],
        rewrite: windows::rewrite_mail_alarm,
    },
    Entry {
        window: "party_board",
        names: windows::party_board_names,
        blank: &["btn_exit"],
        rewrite: windows::rewrite_party_board,
    },
    Entry {
        window: "item_upgrade",
        names: windows::no_names,
        blank: &windows::SERVICE_BLANK,
        rewrite: windows::rewrite_service,
    },
    Entry {
        window: "item_compound",
        names: windows::no_names,
        blank: &windows::SERVICE_BLANK,
        rewrite: windows::rewrite_service,
    },
    Entry {
        window: "item_exchange",
        names: windows::no_names,
        blank: &windows::EXCHANGE_BLANK,
        rewrite: windows::rewrite_service,
    },
    Entry {
        window: "item_seal",
        names: windows::seal_names,
        blank: &windows::SEAL_BLANK,
        rewrite: windows::rewrite_seal,
    },
    Entry {
        window: "familiar_service",
        names: windows::no_names,
        blank: &windows::FAMILIAR_SERVICE_BLANK,
        rewrite: windows::rewrite_service,
    },
    Entry {
        window: "familiar_items",
        names: windows::familiar_items_names,
        blank: &windows::FAMILIAR_ITEMS_BLANK,
        rewrite: windows::rewrite_familiar_items,
    },
    Entry {
        window: "familiar_skills",
        names: windows::no_names,
        blank: &[],
        rewrite: windows::rewrite_familiar_skills,
    },
    Entry {
        window: "familiar_state",
        names: windows::familiar_state_names,
        blank: &[],
        rewrite: windows::rewrite_familiar_state,
    },
    Entry {
        window: "familiar_vitals",
        names: windows::no_names,
        blank: &["area_statuses"],
        rewrite: windows::rewrite_nothing,
    },
    // Q-2434: the later skill window draws pages 5 to 8 (the class pages) only.
    Entry {
        window: SKILLS,
        names: windows::no_names,
        blank: &windows::SKILLS_BLANK,
        rewrite: windows::rewrite_nothing,
    },
    // Q-2403: the fourth batch.
    Entry {
        window: "election",
        names: windows::no_names,
        blank: &windows::ELECTION_BLANK,
        rewrite: windows::rewrite_nothing,
    },
    Entry {
        window: "ranking_ladder",
        names: windows::ranking_ladder_names,
        blank: &[],
        rewrite: windows::rewrite_ranking_ladder,
    },
    Entry {
        window: "event_strip_notice",
        names: windows::notice_strip_names,
        blank: &[],
        rewrite: windows::rewrite_notice_strip,
    },
    Entry {
        window: "event_strip_premium",
        names: windows::premium_strip_names,
        blank: &[],
        rewrite: windows::rewrite_premium_strip,
    },
    Entry {
        window: "event_strip_quest",
        names: windows::quest_strip_names,
        blank: &[],
        rewrite: windows::rewrite_quest_strip,
    },
    Entry {
        window: "treasury",
        names: windows::no_names,
        blank: &["str_close"],
        rewrite: windows::rewrite_nothing,
    },
    Entry {
        window: "clan_donations",
        names: windows::clan_donations_names,
        blank: &[],
        rewrite: windows::rewrite_clan_donations,
    },
    Entry {
        window: "cloak_palette",
        names: windows::cloak_palette_names,
        blank: &[],
        rewrite: windows::rewrite_cloak_palette,
    },
    Entry {
        window: "room",
        names: windows::no_names,
        blank: &windows::ROOM_BLANK,
        rewrite: windows::rewrite_nothing,
    },
    Entry {
        window: "help",
        names: windows::help_names,
        blank: &[],
        rewrite: windows::rewrite_help,
    },
    Entry {
        window: "stall_setup",
        names: windows::stall_setup_names,
        blank: &[],
        rewrite: windows::rewrite_stall_setup,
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
/// MAP-198F (Q-2360): the settings window's labels of the two new actions, CS's own as `profile/controls/labels.toml`.
const HOTKEY_LABELS: [(&str, &str); 2] = [
    ("settings.action.hotkey.9", "Hotkey 9"),
    ("settings.action.hotkey.10", "Hotkey 10"),
];
const SETTINGS_STRINGS: &str = "strings/en/settings.toml";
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

/// MAP-198F (Q-2360): the number keys 9 and 0 go to hot-key slots 9 and 10. An action holding one of them keeps its
/// entry without that key (`keys = []` when it had no other, INP-031), so the player can set one. The new actions copy
/// `hotkey:8`'s other fields. Returns each key moved, with its slot and the action it came from.
fn hotkey_binds(bindings: &mut Table) -> Vec<(usize, &'static str, String)> {
    let mut moved = Vec::new();
    let Some(list) = bindings
        .entry("bind")
        .or_insert_with(|| Value::Array(Vec::new()))
        .as_array_mut()
    else {
        return moved;
    };
    let template = list
        .iter()
        .filter_map(Value::as_table)
        .find(|bind| bind.get("action").and_then(Value::as_str) == Some("hotkey:8"))
        .cloned()
        .unwrap_or_default();
    for (slot, key) in HOTKEY_KEYS {
        let action = format!("hotkey:{slot}");
        for bind in list.iter_mut().filter_map(Value::as_table_mut) {
            let holder = bind
                .get("action")
                .and_then(Value::as_str)
                .unwrap_or("an action")
                .to_owned();
            if holder == action {
                continue;
            }
            if let Some(keys) = bind.get_mut("keys").and_then(Value::as_array_mut) {
                let before = keys.len();
                keys.retain(|k| k.as_str() != Some(key));
                if keys.len() < before {
                    moved.push((slot, key, holder));
                }
            }
        }
        if !list
            .iter()
            .any(|bind| bind.get("action").and_then(Value::as_str) == Some(action.as_str()))
        {
            let mut bind = template.clone();
            bind.insert("action".to_owned(), Value::String(action));
            bind.insert(
                "keys".to_owned(),
                Value::Array(vec![Value::String(key.to_owned())]),
            );
            list.push(Value::Table(bind));
        }
    }
    moved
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
    // Q-2419: voice chat, which CS lacks, and a result picture no binding shows.
    ("party", &["img_voice_play"]),
    ("item_compound", &["img_result_Effect"]),
    // Q-2361: texts no binding names, which would always show their sample.
    ("cloak_shop", &["text_patternpage"]),
    ("election_plan", &["str_textsize"]),
    ("quest_map", &["txt_title"]),
    ("char_seal_info", &["str_15", "str_16"]),
    ("info_box", &["img_background2", "text_version"]),
    // Q-2420: the NPC's name as a heading, until the engine writes it (NQP-020A).
    ("treasury", &["str_npcname"]),
    // Q-2420: the election's impeachment list, which no page shows.
    ("election", &["str_npcname", "ImperachmentList"]),
    ("election_nominate", &["str_npcname"]),
    ("map_vote", &["str_npcname"]),
    // Q-2422: the palette's colour entries and their notes, until the engine takes them (WKC-108A).
    (
        "cloak_palette",
        &["edit_r", "edit_g", "edit_b", "apply", "notice", "notice2"],
    ),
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

/// MAP-198F (Q-2403): the buttons of other windows whose labels the engine writes, by window: the helper's quest guide
/// titles (NQP's `btn_title<i>`), whose texts its entry moves into them.
const LABELLED_BUTTONS: &[(&str, &[&str])] = &[
    ("helper", &["btn_title0", "btn_title1", "btn_title2"]),
    // The seal window's slots: the engine writes each slot's caption, its character's name, level and class.
    ("char_seal", &["btn_1", "btn_2", "btn_3", "btn_4"]),
];

/// MAP-198E item 6 (Q-2351): the English strings for a window's unbound sample texts, by the text's ID or that of a
/// control holding it, written as the package's `ko.ui.<window>.<control>`.
const TEXTS: &[(&str, &[(&str, &str)])] = &[
    (
        INVENTORY,
        &[
            ("text_id_title", "Inventory"),
            ("text_id_weight", "Weight"),
            ("btn_bag1", "Bag 1"),
            ("btn_bag2", "Bag 2"),
            ("btn_bag3", "Bag 3"),
        ],
    ),
    (INFO_BOX, &info::LABELS),
];

/// The shop window.
const SHOP: &str = "shop";

/// MAP-402 (Q-2424): with the later status frame, each tab page drawn from the later layouts is placed against it as
/// MAP-402 places the look's: the page root's origin less the frame's, with the frame's height taken off y for the
/// `bottom-left` anchor, from the first nation's layouts. The pages' other nations are aligned afterwards (Q-2082).
fn place_status_pages(registry: &mut Table, candidates: &BTreeMap<String, Candidate>) {
    let first = |window: &str| {
        let base = &candidates.get(window)?.base;
        base.get(&1)
            .or_else(|| base.values().next())
            .map(|(_, root)| root.rect)
    };
    let Some([frame_x, frame_y, _, frame_bottom]) = first(PARTS[0][0]) else {
        return;
    };
    for page in &PARTS[0][1..] {
        let Some([page_x, page_y, ..]) = first(page) else {
            continue;
        };
        let Some(anchor) = registry
            .get_mut(*page)
            .and_then(|entry| entry.get_mut("place"))
            .and_then(|place| place.get_mut("anchor"))
            .and_then(Value::as_table_mut)
            .filter(|anchor| anchor.get("after").and_then(Value::as_str) == Some(PARTS[0][0]))
        else {
            continue;
        };
        let offset = [page_x - frame_x, page_y - frame_y - (frame_bottom - frame_y)];
        anchor.insert(
            "offset".into(),
            Value::Array(offset.into_iter().map(|n| Value::Integer(n.into())).collect()),
        );
    }
}

/// MAP-198F: what a window drawn by its entry can't do, for its report line.
const NOTES: &[(&str, &str)] = &[(
    "mail",
    "money can't be sent from this window: the later layout has no place for it",
)];

/// MAP-198F (Q-2413): the shop's profile file, where `iwn.shop.titles` is, and the row that hides the points shop's
/// title picture in every shop.
const SHOP_FILE: &str = "profile/iwn.toml";

/// MAP-198F (Q-2413): with the later shop, `iwn.shop.titles` also hides its points shop's title picture (an empty
/// `shops` never matches).
fn hide_points_title(package: &mut Package) -> FormatResult<()> {
    let Some(asset) = package.peek(SHOP_FILE) else {
        return Ok(());
    };
    let (kind, role) = (asset.kind, asset.role);
    let mut doc: Table = toml::from_slice(&asset.bytes)?;
    let titles = doc
        .entry("shop")
        .or_insert_with(|| Value::Table(Table::new()))
        .as_table_mut()
        .ok_or("`shop` is not a table")?
        .entry("titles")
        .or_insert_with(|| Value::Array(Vec::new()))
        .as_array_mut()
        .ok_or("`shop.titles` is not an array")?;
    titles.push(Value::Table(Table::from_iter([
        (
            "control".to_owned(),
            Value::String(windows::POINTS_TITLE.to_owned()),
        ),
        ("shops".to_owned(), Value::Array(Vec::new())),
    ])));
    package.replace(ValidatedAsset::toml(SHOP_FILE, kind, role, &doc)?)
}

/// MAP-198F (Q-2419): the controls whose sample texts take the look's words, read from the look's layout, by window.
const LOOK_WORDS: &[(&str, &[&str])] = &[
    ("clan_alt", &["Btn_clan_Appoint"]),
    ("ranking_ladder", &["st_notice"]),
];

/// The words of the look's control `id` in `root`: its first text with a literal, if that is not a Korean sample.
fn look_words<'a>(root: &'a LayoutNode, id: &str) -> Option<&'a str> {
    fn literal(node: &LayoutNode) -> Option<&str> {
        match &node.kind {
            layout::NodeKind::Text(layout::Text {
                text: Some(layout::TextValue::Literal(words)),
                ..
            }) if !words.trim().is_empty() => Some(words.as_str()),
            _ => None,
        }
    }
    fn first_literal(node: &LayoutNode) -> Option<&str> {
        node.children
            .iter()
            .find_map(|child| literal(child).or_else(|| first_literal(child)))
    }
    root.children
        .iter()
        .find_map(|child| {
            if child.id.eq_ignore_ascii_case(id) {
                // The control is the text itself, or holds it.
                literal(child).or_else(|| first_literal(child))
            } else {
                look_words(child, id)
            }
        })
        .filter(|words| !has_hangul(words))
}

/// MAP-198F (Q-2423): windows whose unnamed Korean sample texts take the look's words for the text on the same place;
/// one that is a sample in the look too is emptied.
const PLACED_WORDS: [&str; 1] = ["castle_guard"];

/// The literal texts under `node`, with their places relative to the root.
fn placed_texts<'a>(node: &'a LayoutNode, origin: [i32; 2], out: &mut Vec<([i32; 4], &'a str)>) {
    for child in &node.children {
        let [x, y, right, bottom] = child.rect;
        let place = [
            origin[0] + x,
            origin[1] + y,
            origin[0] + right,
            origin[1] + bottom,
        ];
        if let layout::NodeKind::Text(layout::Text {
            text: Some(layout::TextValue::Literal(words)),
            ..
        }) = &child.kind
        {
            out.push((place, words.as_str()));
        }
        placed_texts(child, [place[0], place[1]], out);
    }
}

/// Gives each unnamed Korean sample text under `node` the look's words on its place, or empties it when the look's
/// are a sample too; one on a place the look has no text keeps its sample.
fn take_placed_words(node: &mut LayoutNode, origin: [i32; 2], look: &[([i32; 4], &str)]) {
    for child in &mut node.children {
        let [x, y, right, bottom] = child.rect;
        let place = [
            origin[0] + x,
            origin[1] + y,
            origin[0] + right,
            origin[1] + bottom,
        ];
        if let layout::NodeKind::Text(text) = &mut child.kind
            && child.id.is_empty()
            && let Some(layout::TextValue::Literal(words)) = &text.text
            && has_hangul(words)
            && let Some((_, theirs)) = look.iter().find(|(at, _)| *at == place)
        {
            text.text = (!has_hangul(theirs)).then(|| layout::TextValue::Literal((*theirs).to_owned()));
        }
        take_placed_words(child, [place[0], place[1]], look);
    }
}

/// The information box, whose tabs MAP-198F (Q-2401) binds when the engine declares their keys.
const INFO_BOX: &str = "info_box";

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
    /// The classes a class-dependent window is expanded for, as TST-041 expands it: every row of the creation `classes`
    /// table whose nation is `nation` or none (every row for `None`), or the creation classes without that table.
    fn classes(&self, bindings: &WindowTable<'_>, window: &str, nation: Option<u32>) -> Vec<Option<u16>> {
        use cs_formats::table::{KeyRef, Value as Cell};
        if !bindings.depends_on_class(window) {
            return vec![None];
        }
        let creation = &self.profile.front_data().creation;
        let Some(table) = creation.table("classes") else {
            return creation
                .class_ids()
                .into_iter()
                .filter_map(|class| u16::try_from(class).ok())
                .map(Some)
                .collect();
        };
        table
            .rows()
            .filter_map(|row| {
                let KeyRef::U32(id) = row.key() else {
                    return None;
                };
                let only = match row.get("nation") {
                    Some(Cell::UInt(only)) => u32::try_from(only).ok(),
                    _ => None,
                };
                let wanted = match (nation, only) {
                    (Some(nation), Some(only)) => nation == only,
                    _ => true,
                };
                wanted.then(|| u16::try_from(id).ok().map(Some)).flatten()
            })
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
    /// The other unbound texts with Hangul that no entry names, so that the report names them all.
    korean_rest: Vec<String>,
    /// The wrapped texts lower than one line, made single-line (MAP-198E item 7).
    single_line: BTreeSet<String>,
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
    /// in it; a named image or group of images of that kind stays and is listed, unless it is dropped by name. A scroll
    /// bar's arrows and slider are its parts and stay with it.
    fn leave_out(
        &self,
        node: &mut LayoutNode,
        at: &mut Vec<usize>,
        names: &mut Vec<String>,
        driven: &mut Driven,
    ) {
        let mut gone = Vec::new();
        let parts = matches!(node.kind, layout::NodeKind::Scrollbar { .. });
        for (index, child) in node.children.iter_mut().enumerate() {
            at.push(index);
            names.push(child.id.clone());
            let path: Vec<&str> = names.iter().map(String::as_str).collect();
            let driven_here = parts
                || child.id.is_empty()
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
    /// The bound buttons whose labels the engine writes in a window that is not [`LABELLED`].
    buttons: &'a [&'a str],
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
                        let path = names.join("/");
                        if driven.korean.is_some() {
                            driven.korean_rest.push(path);
                        } else {
                            driven.korean = Some(path);
                        }
                    }
                }
            }
            match child.kind {
                layout::NodeKind::Entry(_) => held.in_entry |= bound,
                // As the engine's labels, which stop at a nested button.
                layout::NodeKind::Button { .. } => {
                    held.labelled = bound
                        && (self.labelled || self.buttons.iter().any(|id| child.id.eq_ignore_ascii_case(id)));
                }
                _ => {}
            }
            self.name(child, at, names, held, driven);
            at.pop();
            names.pop();
        }
    }
}

/// A rewrite of a later layout before its window is chosen, or why it can't be made.
type Rewrite = fn(&mut LayoutNode) -> Result<(), String>;

/// MAP-198F (Q-2359): the later quest pop-up's answers are labelled by texts beside their buttons.
const POPUP: &str = "quest_popup";
const POPUP_LABELS: [(&str, &str); 2] = [("str_0", "btn_0"), ("str_1", "btn_1")];

/// MAP-198F (Q-2359): each of the quest pop-up's label texts moved into its button, where CS writes a label (NQP-025):
/// a copy under each of the button's state images, with the text's font, colour and alignment, at its rectangle less
/// the button's top left corner (and the image's, 0 in 2613). The texts beside the buttons are left out, so a hidden
/// button hides its label.
fn move_popup_labels(root: &mut LayoutNode) -> Result<(), String> {
    for (text_id, button_id) in POPUP_LABELS {
        let text = root.children.remove(child_at(root, text_id)?);
        if !matches!(text.kind, layout::NodeKind::Text(_)) {
            return Err(format!("`{text_id}` is not a text"));
        }
        let at = child_at(root, button_id)?;
        let button = &mut root.children[at];
        if !matches!(button.kind, layout::NodeKind::Button { .. }) {
            return Err(format!("`{button_id}` is not a button"));
        }
        let [button_x, button_y, ..] = button.rect;
        let mut states = 0;
        for state in button
            .children
            .iter_mut()
            .filter(|child| matches!(child.kind, layout::NodeKind::Image { .. }))
        {
            let [image_x, image_y, ..] = state.rect;
            let (dx, dy) = (button_x + image_x, button_y + image_y);
            let [left, top, right, bottom] = text.rect;
            let mut label = text.clone();
            // Unnamed, as 1534's labels: the engine finds them under the button.
            label.id = String::new();
            label.rect = [left - dx, top - dy, right - dx, bottom - dy];
            state.children.push(label);
            states += 1;
        }
        if states == 0 {
            return Err(format!("`{button_id}` has no state images"));
        }
    }
    Ok(())
}

/// MAP-198E item 7 (Q-2359): a wrapped text whose rectangle is lower than one line of its font becomes single-line, as
/// a wrapped text shows only the lines that fit its height. One line is taken as the font's size in pixels at scale 1
/// (STR-025: points × 96 / 72) plus one pixel, so that a box no taller than one line counts as well.
/// The paths of the texts changed go to `changed`.
fn single_line_low_texts(node: &mut LayoutNode, path: &mut Vec<String>, changed: &mut Vec<String>) {
    for child in &mut node.children {
        path.push(child.id.clone());
        let height = child.rect[3] - child.rect[1];
        if let layout::NodeKind::Text(text) = &mut child.kind
            && !text.single_line
            && f64::from(height) < f64::from(text.font.size) * 96.0 / 72.0 + 1.0
        {
            text.single_line = true;
            changed.push(path.join("/"));
        }
        single_line_low_texts(child, path, changed);
        path.pop();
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
    let mut left_out = BTreeSet::new();
    let (mut bound, mut resolved) = (0, 0);
    for (nation, (_, base)) in &candidate.base {
        let classes = engine.classes(bindings, &candidate.bound_as, Some(*nation));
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
        let rest = &candidate.driven.korean_rest;
        let more = if rest.is_empty() {
            String::new()
        } else {
            format!(" (so are `{}`)", rest.join("`, `"))
        };
        return Choice::Look(format!(
            "its text `{path}` is a Korean sample that no binding writes and no entry names (Q-2351){more}"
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
    layout_id(index, package, path)
}

/// MAP-198F (Q-2433, Q-2434): windows whose later layout is in another column of the later window table than their
/// own, by MAP-198's numbers: the later client kept the old file in the old column and put the redesign in a new one.
/// The skill window's column 267 (Q-2434) waits for its tabs' mapping: its file has one nation's tab buttons and the
/// other's labels, so the classes' tabs and pictures miss there, and the window keeps its own column until then.
const LATER_COLUMNS: [(&str, usize); 1] = [("confirm_box", 100)];

fn later_column(window: &str) -> Option<usize> {
    LATER_COLUMNS
        .iter()
        .find(|(name, _)| *name == window)
        .map(|(_, column)| *column)
}

/// The base layout at `column`: one of 1534's columns from the read table, a later one from the client's own (`raw`),
/// whose cells hold the nation and then the columns from 2 on.
fn base_layout_at(
    index: &ClientIndex,
    package: &Package,
    (table, raw): (&UiTable, Option<&ko_formats::tbl::Table>),
    nation: u32,
    column: usize,
) -> Option<String> {
    if column <= ko_formats::tables::uis::COLUMN_COUNT {
        return base_layout(index, package, table, nation, column);
    }
    let cell = raw?.rows.get(&nation)?.get(column - 1)?.string_bytes()?;
    let path = ko_formats::text::decode_cp949(cell).ok()?;
    layout_id(index, package, path.as_ref()).filter(|_| !path.is_empty())
}

/// A layout path of the later client as the package's layout id, when the package holds it.
fn layout_id(index: &ClientIndex, package: &Package, path: &str) -> Option<String> {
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
                // A window that keeps the look's for a reason of its own keeps that reason.
                if let Some(choice @ Choice::Base { .. }) = choices.get_mut(*window) {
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
            candidate.base.iter().all(|(nation, (_, root))| {
                let classes = engine.classes(&bindings, window, Some(*nation));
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

/// MAP-198F `chat` (Q-2402): puts the chat's values for its later layout into the profile when that layout has every
/// control the entry names and the entry applies; returns the file as it was, to be put back.
fn prepare_chat(
    index: &ClientIndex,
    package: &mut Package,
    table: &UiTable,
    entry: &Value,
) -> FormatResult<Option<Vec<Saved>>> {
    let Some(column) = crate::layout::window_column(CHAT) else {
        return Ok(None);
    };
    let names = chat_names();
    let mut profiles = BTreeSet::new();
    let Some(asset) = package.peek(CHAT_FILE) else {
        return Ok(None);
    };
    let current: Table = toml::from_slice(&asset.bytes)?;
    for &nation in registry_layouts(entry).keys() {
        let Some(id) = base_layout(index, package, table, nation, column) else {
            return Ok(None);
        };
        let mut root = root_of(package, &id)?;
        if names
            .iter()
            .any(|name| !has_path(&root, &name.split('/').collect::<Vec<_>>()))
            || rewrite_chat(&mut root).is_err()
        {
            return Ok(None);
        }
        match chat_profile(&current, &root) {
            Ok(profile) => {
                profiles.insert(toml::to_string(&profile)?);
            }
            Err(_) => return Ok(None),
        }
    }
    // The nations' layouts must give one set of values.
    if profiles.len() != 1 {
        return Ok(None);
    }
    let profile = profiles.pop_first().ok_or("one set of values")?;
    let before = Saved {
        id: CHAT_FILE,
        kind: asset.kind,
        role: asset.role,
        bytes: asset.bytes.clone(),
    };
    package.replace(ValidatedAsset::source(
        CHAT_FILE,
        before.kind,
        before.role,
        profile,
    )?)?;
    Ok(Some(vec![before]))
}

/// MAP-198F (Q-2434): the skill window, its profile file, and the slots a page holds in its later layout; the slots
/// past the look's six are named as the first six are.
const SKILLS: &str = "skills";
const SKILLS_FILE: &str = "profile/skills.toml";
const SKILLS_SLOTS: i64 = 8;

/// The skill window's values for the later layout: `slots`, the ids of the slots past those the file names, as the
/// file names its first (`slot_<i>` the area `<i>`, `slot_name_<i>` the text `string_list_<i>`), and its entry's
/// blanks. Returns the file as it was, to be put back.
fn prepare_skills(package: &mut Package) -> FormatResult<Option<Vec<Saved>>> {
    let Some(asset) = package.peek(SKILLS_FILE) else {
        return Ok(None);
    };
    let before = Saved {
        id: SKILLS_FILE,
        kind: asset.kind,
        role: asset.role,
        bytes: asset.bytes.clone(),
    };
    let mut file: Table = toml::from_slice(&asset.bytes)?;
    let Some(window) = file.get_mut("window").and_then(Value::as_table_mut) else {
        return Ok(None);
    };
    window.insert("slots".into(), Value::Integer(SKILLS_SLOTS));
    let ids = window
        .entry("ids")
        .or_insert_with(|| Value::Table(Table::new()))
        .as_table_mut()
        .ok_or("the skill window's ids")?;
    for slot in 0..SKILLS_SLOTS {
        ids.entry(format!("slot_{slot}"))
            .or_insert_with(|| Value::String(slot.to_string()));
        ids.entry(format!("slot_name_{slot}"))
            .or_insert_with(|| Value::String(format!("string_list_{slot}")));
    }
    // The general pages' controls, which the later layout has not, "": the skill window's ids are its own file's, not
    // one of `ID_TABLES`, so its entry's blanks are written here.
    for id in windows::SKILLS_BLANK {
        ids.insert(id.to_owned(), Value::String(String::new()));
    }
    package.replace(ValidatedAsset::toml(
        SKILLS_FILE,
        before.kind,
        before.role,
        &file,
    )?)?;
    Ok(Some(vec![before]))
}

/// Replaces the package's `hud.toml` with `edit` of it.
fn edit_hud(package: &mut Package, edit: impl FnOnce(&Table) -> Table) -> FormatResult<()> {
    let Some(asset) = package.peek(CHAT_FILE) else {
        return Ok(());
    };
    let (kind, role) = (asset.kind, asset.role);
    let edited = edit(&toml::from_slice(&asset.bytes)?);
    package.replace(ValidatedAsset::toml(CHAT_FILE, kind, role, &edited)?)
}

/// A profile file as it was before the hot-key bar's or the chat's entry.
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
    let moved = hotkey_binds(&mut bindings);
    package.replace(ValidatedAsset::toml(BINDINGS_FILE, kind, role, &bindings)?)?;
    add_strings(
        package,
        SETTINGS_STRINGS,
        &HOTKEY_LABELS
            .iter()
            .map(|(id, label)| ((*id).to_owned(), (*label).to_owned()))
            .collect(),
    )?;
    for (slot, key, action) in moved {
        warn(
            report,
            BINDINGS_FILE,
            format!(
                "MAP-198F (Q-2360): `{key}` moves from `{action}` to hot-key slot {slot}; `{action}` keeps no default \
                 key of it"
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
    // Every nation's classes: a control any of them binds is bound.
    let classes = engine.classes(bindings, of.bound_as, None);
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
        if PLACED_WORDS.contains(&of.window)
            && let Some(look) = looks.first()
        {
            let mut texts = Vec::new();
            placed_texts(look, [0, 0], &mut texts);
            take_placed_words(&mut parsed.root, [0, 0], &texts);
        }
        // The texts once the undriven controls are gone, so the index paths are those the engine finds.
        let bound = bound_nodes(bindings, &classes, of.bound_as, &nations, &parsed.root);
        let mut entries = entries_of(TEXTS, of.window).to_vec();
        entries.extend(entries_of(LOOK_WORDS, of.window).iter().filter_map(|id| {
            looks
                .iter()
                .find_map(|look| look_words(look, id))
                .map(|words| (*id, words))
        }));
        Texts {
            bound: &bound,
            window: of.window,
            entries: &entries,
            labelled: LABELLED.contains(&of.window),
            buttons: entries_of(LABELLED_BUTTONS, of.window),
        }
        .name(
            &mut parsed.root,
            &mut Vec::new(),
            &mut Vec::new(),
            Held::default(),
            &mut driven,
        );
        let mut low = Vec::new();
        single_line_low_texts(&mut parsed.root, &mut Vec::new(), &mut low);
        driven.single_line.extend(low);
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
fn add_strings(package: &mut Package, file: &str, strings: &BTreeMap<String, String>) -> FormatResult<()> {
    if strings.is_empty() {
        return Ok(());
    }
    let asset = package
        .peek(file)
        .ok_or_else(|| format!("MAP-198E: the package has no {file}"))?;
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
    package.replace(ValidatedAsset::source(file, kind, role, text)?)
}

/// Sets the string `id` of the package's strings file `file` to `text`, whatever it held.
fn set_string(package: &mut Package, file: &str, id: &str, text: &str) -> FormatResult<()> {
    let asset = package
        .peek(file)
        .ok_or_else(|| format!("MAP-198F: the package has no {file}"))?;
    let (kind, role) = (asset.kind, asset.role);
    let mut strings: Table = toml::from_slice(&asset.bytes)?;
    strings.insert(id.to_owned(), Value::String(text.to_owned()));
    package.replace(ValidatedAsset::source(
        file,
        kind,
        role,
        toml::to_string(&strings)?,
    )?)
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
    // MAP-198F (Q-2401): the information box's tabs, with an engine that declares their keys; taken out again if the box
    // keeps the look's.
    let info_tabs = info::declared() && registry.contains_key(INFO_BOX);
    if info_tabs {
        edit_hud(package, info::info_values)?;
    }
    // MAP-198F (Q-2400): the task bar's placement, states and buttons, with an engine that declares HUD-031A's keys; put
    // back if the bar keeps the look's.
    let taskbar_before: Option<Table> = match package.peek(CHAT_FILE) {
        Some(asset) if taskbar::declared() && registry.contains_key(TASK_BAR) => {
            Some(toml::from_slice(&asset.bytes)?)
        }
        _ => None,
    };
    if taskbar_before.is_some() {
        edit_hud(package, taskbar::taskbar_values)?;
    }
    // MAP-198F (Q-2402): the chat's entry sets its search path, follow rules, views and filter toggle, put back if the
    // chat keeps the look's.
    let chat_before = match registry.get(CHAT) {
        Some(entry) => prepare_chat(index, package, table, entry)?,
        None => None,
    };
    if chat_before.is_some() && Engine::load(package, &BTreeMap::new()).is_err() {
        restore(package, chat_before.as_ref())?;
        lines.insert(
            CHAT.into(),
            kept("the profile does not load with its entry's chat values (MAP-198F)"),
        );
    }
    let chat_before = chat_before.filter(|_| !lines.contains_key(CHAT));
    // MAP-198F (Q-2434): the later skill window's eight slots, put back if it keeps the look's.
    let raw = super::later_login::later_raw_table(index)?;
    let skills_before = if registry.contains_key(SKILLS)
        && later_column(SKILLS).is_some_and(|column| {
            [1, 2].iter().all(|&nation| {
                base_layout_at(index, package, (table, raw.as_ref()), nation, column).is_some()
            })
        }) {
        prepare_skills(package)?
    } else {
        None
    };
    if skills_before.is_some() && Engine::load(package, &BTreeMap::new()).is_err() {
        restore(package, skills_before.as_ref())?;
        lines.insert(
            SKILLS.into(),
            kept("the profile does not load with its entry's skill window values (MAP-198F)"),
        );
    }
    let skills_before = skills_before.filter(|_| !lines.contains_key(SKILLS));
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
        let Some(column) = later_column(window).or_else(|| crate::layout::window_column(window)) else {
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
            if let Some(id) = base_layout_at(index, package, (table, raw.as_ref()), nation, column) {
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
        if OWN_ENTRIES.contains(&window.as_str()) && !(window == TASK_BAR && taskbar_before.is_some()) {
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
        let moved: Option<(Rewrite, &str)> = match window.as_str() {
            INVENTORY => Some((
                move_destroy_panel,
                "its destroy panel cannot be moved (MAP-198E rule 3)",
            )),
            POPUP => Some((
                move_popup_labels,
                "its answers' labels cannot be moved (MAP-198F)",
            )),
            _ => None,
        };
        if let Some((rewrite, what)) = moved {
            let mut failed = None;
            for (id, root) in base.values_mut() {
                let mut parsed = layout::read(&package.peek(id).ok_or("listed")?.bytes)?;
                if let Err(reason) = rewrite(&mut parsed.root) {
                    failed = Some(reason);
                    break;
                }
                *root = parsed.root.clone();
                rewritten.insert(id.clone(), parsed);
            }
            if let Some(reason) = failed {
                lines.insert(window.clone(), kept(&format!("{what}: {reason}")));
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
                        single_line: candidate.driven.single_line.iter().cloned().collect(),
                        entry: candidate.entry.is_some(),
                        note: NOTES
                            .iter()
                            .find(|(name, _)| name == window)
                            .map(|(_, note)| (*note).to_owned()),
                    },
                );
                strings.extend(candidate.driven.strings.clone());
            }
        }
    }
    let taskbar_drawn = matches!(choices.get(TASK_BAR), Some(Choice::Base { .. }));
    if taskbar_before.is_some() && taskbar_drawn {
        taskbar::neighbours(&mut registry, true);
        let (file, id, text) = taskbar::EXP_STRING;
        set_string(package, file, id, text)?;
    }
    if matches!(choices.get("world_map"), Some(Choice::Base { .. }))
        && let Some(entry) = registry.get_mut("world_map")
    {
        follow_variants(entry, &renamed);
    }
    let status_drawn = matches!(choices.get(PARTS[0][0]), Some(Choice::Base { .. }));
    if status_drawn {
        place_status_pages(&mut registry, &candidates);
    }
    package.replace(ValidatedAsset::toml(registry::ASSET_ID, kind, role, &registry)?)?;
    if status_drawn {
        crate::layout::align_status_pages(package, report)?;
    }
    add_strings(package, STRINGS, &strings)?;
    if matches!(choices.get(SHOP), Some(Choice::Base { .. })) {
        hide_points_title(package)?;
    }
    if hotkeys_before.is_some() {
        if matches!(choices.get(HOTKEYS), Some(Choice::Base { .. })) {
            bind_hotkeys(package, report)?;
        } else {
            restore(package, hotkeys_before.as_ref())?;
        }
    }
    if chat_before.is_some() && !matches!(choices.get(CHAT), Some(Choice::Base { .. })) {
        restore(package, chat_before.as_ref())?;
    }
    if skills_before.is_some() && !matches!(choices.get(SKILLS), Some(Choice::Base { .. })) {
        restore(package, skills_before.as_ref())?;
    }
    if let Some(before) = taskbar_before.as_ref().filter(|_| !taskbar_drawn) {
        edit_hud(package, |hud| taskbar::without_taskbar_values(hud, before))?;
    }
    if info_tabs && !matches!(choices.get(INFO_BOX), Some(Choice::Base { .. })) {
        edit_hud(package, |hud| {
            let mut hud = hud.clone();
            info::without_info_values(&mut hud);
            hud
        })?;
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

    /// MAP-198F (Q-2419): a control's words come from the look's layout, its first text with a literal, unless that
    /// is a Korean sample.
    #[test]
    fn map_198f_the_look_s_words_for_a_later_sample() {
        let root = |words: &str| {
            layout::read(
                format!(
                    "format = 1\ndesign_size = [1024, 768]\n[root]\nkind = \"window\"\nrect = [0, 0, 100, 100]\n\
                     [[root.children]]\nid = \"Btn_clan_Appoint\"\nkind = \"button\"\nrect = [0, 0, 60, 20]\n\
                     [[root.children.children]]\nid = \"\"\nkind = \"image\"\nrect = [0, 0, 60, 20]\n\
                     [[root.children.children.children]]\nid = \"\"\nkind = \"text\"\nrect = [0, 0, 60, 20]\n\
                     font = {{ role = \"ui\", size = 9.0 }}\ntext = {{ literal = \"{words}\" }}\n"
                )
                .as_bytes(),
            )
            .unwrap()
            .root
        };
        let english = root("Words");
        assert_eq!(look_words(&english, "btn_clan_appoint"), Some("Words"));
        assert_eq!(look_words(&english, "btn_other"), None);
        assert_eq!(look_words(&root("\\uAC00"), "Btn_clan_Appoint"), None);
        // A control that is the text itself (the ladder's `st_notice`, Q-2423).
        let text = layout::read(
            "format = 1\ndesign_size = [1024, 768]\n[root]\nkind = \"window\"\nrect = [0, 0, 100, 100]\n\
             [[root.children]]\nid = \"st_notice\"\nkind = \"text\"\nrect = [0, 0, 60, 20]\n\
             font = { role = \"ui\", size = 9.0 }\ntext = { literal = \"Notice\" }\n"
                .as_bytes(),
        )
        .unwrap()
        .root;
        assert_eq!(look_words(&text, "st_notice"), Some("Notice"));
    }

    /// MAP-198F (Q-2413): the later shop's points title is hidden in every shop, after the look's title rows.
    #[test]
    fn map_198f_the_later_shop_hides_its_points_title() {
        let mut package = Package::default();
        add(
            &mut package,
            SHOP_FILE,
            "[shop]\ntitles = [{ control = 'img_store' }]\nright_click_buy = false\n",
        );
        hide_points_title(&mut package).unwrap();
        let doc: Table = toml::from_slice(&package.peek(SHOP_FILE).unwrap().bytes).unwrap();
        let titles = doc["shop"]["titles"].as_array().unwrap();
        assert_eq!(titles.len(), 2);
        assert_eq!(titles[1]["control"].as_str(), Some(windows::POINTS_TITLE));
        assert_eq!(titles[1]["shops"].as_array().map(Vec::len), Some(0));
        assert_eq!(doc["shop"]["right_click_buy"].as_bool(), Some(false));
    }

    /// MAP-198F (Q-2429): with the later bar, `hud.exp.value` is CS's own label; the file's other strings stay.
    #[test]
    fn map_198f_the_later_bar_labels_its_experience() {
        let mut package = Package::default();
        let (file, id, text) = taskbar::EXP_STRING;
        package
            .add(vec![
                ValidatedAsset::source(
                    file,
                    AssetKind::Strings,
                    Role::Client,
                    "'hud.exp.value' = '{percent:float:2}%'\n'hud.vitals.value' = '{cur}/{max}'\n".to_owned(),
                )
                .unwrap(),
            ])
            .unwrap();
        set_string(&mut package, file, id, text).unwrap();
        let strings: Table = toml::from_slice(&package.peek(file).unwrap().bytes).unwrap();
        assert_eq!(strings[id].as_str(), Some("EXP:{percent:float:2}%"));
        assert_eq!(strings["hud.vitals.value"].as_str(), Some("{cur}/{max}"));
    }

    /// MAP-198F (Q-2433, Q-2434): the confirmation box and the skill window take the later client's newer columns, and
    /// the skill window's values give a page eight slots named as its first six; the other values stay.
    #[test]
    fn map_198f_newer_columns_and_the_later_skill_window_s_slots() {
        assert_eq!(later_column("confirm_box"), Some(100));
        assert_eq!(later_column(SKILLS), None);
        assert_eq!(later_column("inventory"), None);
        let mut package = Package::default();
        add(
            &mut package,
            SKILLS_FILE,
            "[window]\npages = 7\nids = { slot_0 = '0', slot_name_0 = 'string_list_0', spend_1 = 'btn_0' }\n",
        );
        let before = prepare_skills(&mut package).unwrap().unwrap();
        let file: Table = toml::from_slice(&package.peek(SKILLS_FILE).unwrap().bytes).unwrap();
        let window = &file["window"];
        assert_eq!(window["slots"].as_integer(), Some(8));
        assert_eq!(window["pages"].as_integer(), Some(7));
        assert_eq!(window["ids"]["slot_7"].as_str(), Some("7"));
        assert_eq!(window["ids"]["slot_name_6"].as_str(), Some("string_list_6"));
        assert_eq!(window["ids"]["spend_1"].as_str(), Some(""));
        assert_eq!(window["ids"]["page_points_4"].as_str(), Some(""));
        restore(&mut package, Some(&before)).unwrap();
        let file: Table = toml::from_slice(&package.peek(SKILLS_FILE).unwrap().bytes).unwrap();
        assert!(file["window"].get("slots").is_none());
    }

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

    /// MAP-402 (Q-2424): the later status pages are placed against the later frame, from their own roots.
    #[test]
    fn map_402_the_later_status_pages_take_the_later_frame_s_height() {
        let root = |rect: [i32; 4]| node(&format!("id = \"\"\nkind = \"window\"\nrect = {rect:?}\n"));
        let mut candidates = BTreeMap::new();
        for (window, rect) in [
            ("status", [0, 0, 386, 517]),
            ("status_page", [0, 0, 386, 517]),
            ("friends", [-2, 0, 386, 517]),
        ] {
            let mut candidate = candidate(root(rect), root(rect));
            candidate.bound_as = window.into();
            candidates.insert(window.to_owned(), candidate);
        }
        let mut registry: Table = toml::from_str(
            "[status]\nplace = { anchor = { edge = \"top-left\", offset = [0, 90] } }\n\
             [status_page]\nplace = { anchor = { edge = \"bottom-left\", offset = [0, -414], after = \"status\" } }\n\
             [friends]\nplace = { anchor = { edge = \"bottom-left\", offset = [0, -414], after = \"status\" } }\n",
        )
        .unwrap();
        place_status_pages(&mut registry, &candidates);
        let offset = |window: &str| registry[window]["place"]["anchor"]["offset"].clone();
        assert_eq!(offset("status_page"), Value::Array(vec![0.into(), (-517).into()]));
        assert_eq!(offset("friends"), Value::Array(vec![(-2).into(), (-517).into()]));
        assert_eq!(offset("status"), Value::Array(vec![0.into(), 90.into()]));
    }

    /// MAP-198F (Q-2423): an unnamed Korean sample takes the look's words on its place, or is emptied when the look's
    /// are a sample too; named texts and places the look lacks stay as they are.
    #[test]
    fn map_198f_unnamed_samples_take_the_look_s_words_by_place() {
        let text = |id: &str, rect: [i32; 4], literal: &str| {
            node(&format!(
                "id = \"{id}\"\nkind = \"text\"\nrect = {rect:?}\nfont = {{ role = \"ui\", size = 9.0 }}\n\
                 text = {{ literal = \"{literal}\" }}\n"
            ))
        };
        let group = |rect: [i32; 4], children: Vec<LayoutNode>| {
            let mut group = node(&format!("id = \"g\"\nkind = \"window\"\nrect = {rect:?}\n"));
            group.children = children;
            group
        };
        let sample = "\u{AC00}\u{AC01}";
        let mut look = group([0, 0, 300, 300], vec![]);
        look.children = vec![
            text("", [10, 10, 60, 22], "Guard"),
            text("", [10, 30, 60, 42], sample),
            group([100, 100, 200, 200], vec![text("", [5, 5, 50, 17], "Tax")]),
        ];
        let mut base = group([0, 0, 300, 300], vec![]);
        base.children = vec![
            text("", [10, 10, 60, 22], sample),
            text("", [10, 30, 60, 42], sample),
            text("named", [10, 10, 60, 22], sample),
            text("", [10, 50, 60, 62], sample),
            group([90, 90, 200, 200], vec![text("", [15, 15, 60, 27], sample)]),
        ];
        let mut texts = Vec::new();
        placed_texts(&look, [0, 0], &mut texts);
        take_placed_words(&mut base, [0, 0], &texts);
        let words = |node: &LayoutNode| match &node.kind {
            layout::NodeKind::Text(text) => text.text.clone(),
            other => panic!("{other:?}"),
        };
        let literal = |words: &str| Some(layout::TextValue::Literal(words.into()));
        assert_eq!(words(&base.children[0]), literal("Guard"));
        assert_eq!(words(&base.children[1]), None);
        assert_eq!(words(&base.children[2]), literal(sample));
        assert_eq!(words(&base.children[3]), literal(sample));
        assert_eq!(words(&base.children[4].children[0]), literal("Tax"));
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
        // A scroll bar's named arrow is its part, not a button of its own.
        let mut scroll = control("scroll_extra", "scrollbar");
        scroll.children.push(control("btn_scroll_Up", "button"));
        base.children.extend([
            scroll,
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
        assert_eq!(driven.korean_rest, ["btn_bag1//"]);
        let mut kept = candidate(look.clone(), look.clone());
        kept.driven = driven;
        assert_eq!(
            choose(&engine, &bindings, &kept, &[]),
            Choice::Look(
                "its text `text_id_title` is a Korean sample that no binding writes and no entry names (Q-2351) \
                 (so are `btn_bag1//`)"
                    .into()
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
                buttons: &[],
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
        // A button named in LABELLED_BUTTONS is labelled by the engine in any window.
        let mut driven = Driven::default();
        Texts {
            bound: &bound,
            window: "helper",
            entries: &[],
            labelled: false,
            buttons: &["BTN_answer"],
        }
        .name(
            &mut root,
            &mut Vec::new(),
            &mut Vec::new(),
            Held::default(),
            &mut driven,
        );
        assert_eq!(driven.korean, None);
        // An entry nobody binds holds a sample.
        let unbound = BTreeSet::from([vec![1]]);
        let mut driven = Driven::default();
        Texts {
            bound: &unbound,
            window: "npc_dialogue",
            entries: &[],
            labelled: true,
            buttons: &[],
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

        // Q-2360: the keys 9 and 0 move to the two new slots; their holders keep their entries without them.
        let mut bindings: Table = toml::from_str(
            "[[bind]]\naction = 'hud.chat_view'\nkeys = ['Digit9']\nunless = ['AltLeft']\n\
             [[bind]]\naction = 'hud.info_view'\nkeys = ['Digit0', 'KeyI']\n\
             [[bind]]\naction = 'hotkey:8'\nkeys = ['Digit8']\nunless = ['AltLeft']\n\
             [[bind]]\naction = 'sit'\nkeys = ['KeyC']\n",
        )
        .unwrap();
        let moved = hotkey_binds(&mut bindings);
        assert_eq!(
            moved,
            [
                (9, "Digit9", "hud.chat_view".to_owned()),
                (10, "Digit0", "hud.info_view".to_owned())
            ]
        );
        let binds = bindings["bind"].as_array().unwrap();
        assert_eq!(binds.len(), 6);
        assert!(binds[0]["keys"].as_array().unwrap().is_empty());
        assert_eq!(binds[1]["keys"].as_array().unwrap().len(), 1);
        for (bind, (action, key)) in binds[4..]
            .iter()
            .zip([("hotkey:9", "Digit9"), ("hotkey:10", "Digit0")])
        {
            assert_eq!(bind["action"].as_str(), Some(action));
            assert_eq!(bind["keys"].as_array().unwrap()[0].as_str(), Some(key));
            assert_eq!(bind["unless"].as_array().unwrap()[0].as_str(), Some("AltLeft"));
        }
        // Written again, nothing more moves and nothing is added.
        assert!(hotkey_binds(&mut bindings).is_empty());
        assert_eq!(bindings["bind"].as_array().unwrap().len(), 6);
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
        // A later pass keeps each window's own reason: the page that kept the group keeps its own, not the tab's.
        let own = Choice::Look("its own reason".into());
        choices.insert("status".into(), base());
        choices.insert("status_page".into(), Choice::Look("its own reason".into()));
        parts(&mut choices, &registry);
        parts(&mut choices, &registry);
        assert_eq!(choices["status_page"], own);
        assert_eq!(
            choices["status"],
            Choice::Look("it changes with `status_page`, which keeps the look's layout".into())
        );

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

    /// MAP-198F (Q-2359): the quest pop-up's label texts beside its buttons move into the buttons, one copy under each
    /// state image at the text's place less the button's corner, font, colour and alignment kept; none is left beside
    /// the buttons to show its sample.
    #[test]
    fn q_2359_the_quest_popup_s_labels_move_into_its_buttons() {
        let button = |id: &str, rect: &str| {
            let mut button = format!("[[root.children]]\nid = \"{id}\"\nkind = \"button\"\nrect = {rect}\n");
            for state in [3, 2, 1, 0] {
                button += &format!(
                    "[[root.children.children]]\nid = \"\"\nkind = \"image\"\nrect = [0, 0, 287, 28]\nrole = {state}\n"
                );
            }
            button
        };
        let text = |id: &str, rect: &str| {
            format!(
                "[[root.children]]\nid = \"{id}\"\nkind = \"text\"\nrect = {rect}\nsingle_line = true\n\
                 colour = 4294901760\nalign = \"left\"\nvalign = \"middle\"\ntext = \"1111\"\n\
                 font = {{ role = \"ui\", size = 11.0, bold = true }}\n"
            )
        };
        let mut source = String::from(
            "format = 1\ndesign_size = [1024, 768]\n[root]\nkind = \"window\"\nrect = [0, 0, 416, 177]\n",
        );
        source += &button("btn_0", "[113, 106, 400, 134]");
        source += &button("btn_1", "[113, 133, 400, 161]");
        source += &text("str_1", "[143, 139, 398, 155]");
        source += &text("str_0", "[142, 111, 397, 127]");
        let mut parsed = layout::read(source.as_bytes()).unwrap();
        move_popup_labels(&mut parsed.root).unwrap();
        let root = layout::read(layout::write(&parsed).unwrap().as_bytes())
            .unwrap()
            .root;
        // No text is left beside the buttons.
        let ids: Vec<&str> = root.children.iter().map(|child| child.id.as_str()).collect();
        assert_eq!(ids, ["btn_0", "btn_1"]);
        for (button, rect) in root.children.iter().zip([[29, 5, 284, 21], [30, 6, 285, 22]]) {
            assert_eq!(button.children.len(), 4, "{}", button.id);
            for state in &button.children {
                let [label] = state.children.as_slice() else {
                    panic!("one label under each state of {}", button.id);
                };
                assert_eq!(label.rect, rect, "{}", button.id);
                assert!(label.id.is_empty());
                let layout::NodeKind::Text(text) = &label.kind else {
                    panic!("a text");
                };
                assert!(text.single_line);
                assert_eq!(text.colour, 4294901760);
                assert_eq!(text.font.size, 11.0);
                assert!(text.font.bold);
            }
        }

        // A pop-up without its labels keeps the look's.
        let mut parsed = layout::read(source.replace("\"str_1\"", "\"str_9\"").as_bytes()).unwrap();
        assert!(move_popup_labels(&mut parsed.root).is_err());
    }

    /// MAP-198E item 7 (Q-2359): a wrapped text lower than one line of its font (its size in pixels plus one) becomes
    /// single-line: the skill bar's page numbers in both directions and the stall boards' item lines; a text with room
    /// for a line stays wrapped.
    #[test]
    fn q_2359_a_text_lower_than_one_line_becomes_single_line() {
        let text = |id: &str, rect: &str, size: f32| {
            format!(
                "[[root.children.children]]\nid = \"{id}\"\nkind = \"text\"\nrect = {rect}\n\
                 font = {{ role = \"ui\", size = {size:.1} }}\n"
            )
        };
        let group = |id: &str| {
            format!("[[root.children]]\nid = \"{id}\"\nkind = \"window\"\nrect = [0, 0, 500, 500]\n")
        };
        let mut source = String::from(
            "format = 1\ndesign_size = [1024, 768]\n[root]\nkind = \"window\"\nrect = [0, 0, 500, 500]\n",
        );
        source += &group("Hotkey_Horizontal");
        source += &text("strpage1", "[20, 30, 32, 40]", 8.0);
        source += &text("roomy", "[0, 0, 100, 12]", 8.0);
        source += &group("Hotkey_vertical");
        source += &text("strpage0", "[20, 30, 32, 41]", 8.0);
        source += &group("stall");
        source += &text("str_ext0", "[0, 0, 100, 13]", 10.0);
        source += &text("str_ext4", "[0, 20, 100, 34]", 10.0);
        source += &text("str_more", "[0, 40, 100, 55]", 10.0);
        let mut parsed = layout::read(source.as_bytes()).unwrap();
        let mut changed = Vec::new();
        single_line_low_texts(&mut parsed.root, &mut Vec::new(), &mut changed);
        assert_eq!(
            changed,
            [
                "Hotkey_Horizontal/strpage1",
                "Hotkey_vertical/strpage0",
                "stall/str_ext0",
                "stall/str_ext4"
            ]
        );
        let root = layout::read(layout::write(&parsed).unwrap().as_bytes())
            .unwrap()
            .root;
        let single = |group: usize, at: usize| match &root.children[group].children[at].kind {
            layout::NodeKind::Text(text) => text.single_line,
            _ => panic!("a text"),
        };
        assert!(single(0, 0) && single(1, 0) && single(2, 0) && single(2, 1));
        assert!(!single(0, 1) && !single(2, 2));
    }

    /// MAP-198E item 5 (Q-2361): the unbound texts the spec names are left out by name; another unbound text stays.
    #[test]
    fn q_2361_the_named_sample_texts_are_left_out() {
        for (window, ids) in [
            ("cloak_shop", &["text_patternpage"][..]),
            ("election_plan", &["str_textsize"]),
            ("quest_map", &["txt_title"]),
            ("char_seal_info", &["str_15", "str_16"]),
        ] {
            let mut body = String::from("kind = \"window\"\nrect = [0, 0, 400, 400]\n");
            for id in ids.iter().chain(&["str_other"]) {
                body += &format!(
                    "[[root.children]]\nid = \"{id}\"\nkind = \"text\"\nrect = [0, 0, 30, 15]\ntext = \"0\"\n\
                     font = {{ role = \"ui\", size = 9.0 }}\n"
                );
            }
            let mut root = node(&body);
            let mut driven = Driven::default();
            Undriven {
                bound: &BTreeSet::new(),
                looks: &[],
                dropped: entries_of(DROPPED, window),
            }
            .leave_out(&mut root, &mut Vec::new(), &mut Vec::new(), &mut driven);
            let left: Vec<&str> = root.children.iter().map(|child| child.id.as_str()).collect();
            assert_eq!(left, ["str_other"], "{window}");
            assert_eq!(driven.removed.len(), ids.len(), "{window}");
        }
    }
}
