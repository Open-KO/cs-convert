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
use cs_pack_core::AssetId;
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
use added::{ADDED, Place, SOCIAL_FILE, STATUS};
use alliance::ALLIANCE;
use chat::{CHAT, CHAT_FILE, chat_names, chat_profile, rewrite_chat};
use clan::CLAN;
use ranking::RANKING_BOARD;
use taskbar::{TASK_BAR, rewrite_taskbar, taskbar_names};

mod added;
mod alliance;
mod chat;
mod clan;
mod info;
mod ranking;
mod taskbar;
mod tooltip;
mod warps;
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

/// MAP-198F (Q-2425, Q-2447): the window drawn in `page`'s stead, if any: an added window shown in the stead of pages.
/// With it drawn they keep the look's and are not opened, and they don't hold back the windows they change with (rule
/// 4).
fn replaced_by(choices: &BTreeMap<String, Choice>, page: &str) -> Option<&'static str> {
    ADDED
        .iter()
        .find(|added| {
            added.replaces.contains(&page) && matches!(choices.get(added.window), Some(Choice::Base { .. }))
        })
        .map(|added| added.window)
}

/// The pages a drawn later window replaces keep the look's.
fn keep_replaced(choices: &mut BTreeMap<String, Choice>) {
    for added in &ADDED {
        for page in added.replaces {
            if let Some(by) = replaced_by(choices, page)
                && let Some(choice) = choices.get_mut(*page)
            {
                *choice = Choice::Look(format!("`{by}` is shown in its stead (MAP-198F)"));
            }
        }
    }
}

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

const ENTRIES: [Entry; 52] = [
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
    // Q-2403: the later client's windows, first part.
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
    // Q-2458: the mall, from a second copy of the shop's file in its points shop's form.
    Entry {
        window: MALL,
        names: windows::mall_names,
        blank: &[],
        rewrite: windows::rewrite_mall,
    },
    Entry {
        window: TRADE,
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
    // NQP-044A (Q-2409): the sections stand for the shared rows, and the client shows `group_middle` only without
    // them; the premium tags have no counterpart (Q-2403: "" where the engine can do without a control).
    Entry {
        window: QUEST_VIEWER,
        names: quest_viewer_names,
        blank: &VIEWER_BLANK,
        rewrite: windows::rewrite_nothing,
    },
    // HLP-073A (Q-2411): the note editor holds the kind buttons, so the kind panel and its button are ""; the finder
    // has twelve rows. The variants take this entry, being bound as the map. MAP-701 (Q-1797) hides the unused
    // cultivation page, as in the look's maps.
    Entry {
        window: WORLD_MAP,
        names: world_map_names,
        blank: &WORLD_MAP_BLANK,
        rewrite: windows::rewrite_world_map,
    },
    // CSC-052 (Q-2447): the alliance window the step adds; the shared fields take CSC-052's names.
    Entry {
        window: ALLIANCE,
        names: alliance::alliance_names,
        blank: &[],
        rewrite: alliance::rewrite_alliance,
    },
    // CSC-025 (Q-2425): the clan window the step adds; the page's fields take their names, its labels their texts.
    Entry {
        window: CLAN,
        names: clan::clan_names,
        blank: &[],
        rewrite: clan::rewrite_clan,
    },
    // WKC-001 (Q-2427): the war board; its nations' texts stand for their pictures, and it has three rows of heroes and
    // battle kings.
    Entry {
        window: "vote_board",
        names: windows::vote_board_names,
        blank: &windows::VOTE_BLANK,
        rewrite: windows::rewrite_vote_board,
    },
    // CSC-090A (Q-2432): the ranking board the step adds; its labels take their texts.
    Entry {
        window: RANKING_BOARD,
        names: ranking::board_names,
        blank: &[],
        rewrite: ranking::rewrite_board,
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
    // Q-2403: the second part.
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
    // Q-2403: the third part.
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
    // Q-2499 (IWN-070A): the storage search, without its entry's sample.
    Entry {
        window: STORAGE,
        names: windows::storage_names,
        blank: &[],
        rewrite: windows::rewrite_storage,
    },
    // Q-2421: the report window with the selected report's votes.
    Entry {
        window: REPORT_CHECK,
        names: windows::report_check_names,
        blank: &windows::REPORT_CHECK_BLANK,
        rewrite: windows::rewrite_report_check,
    },
    // Q-2433: the target bar of frames, from its own column.
    Entry {
        window: TARGET_BAR,
        names: windows::target_bar_names,
        blank: &windows::TARGET_BAR_BLANK,
        rewrite: windows::rewrite_target_bar,
    },
    Entry {
        window: SKILLS,
        names: windows::no_names,
        blank: &windows::SKILLS_BLANK,
        rewrite: windows::rewrite_nothing,
    },
    // Q-2403: the fourth part.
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
        window: "cloak_shop",
        names: windows::cloak_shop_names,
        blank: &[],
        rewrite: windows::rewrite_cloak_shop,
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
    // MAP-410A (Q-2596): the item tooltip's sectioned file, where the engine takes `tooltip.sections`.
    Entry {
        window: tooltip::ITEM_INFO,
        names: tooltip::item_info_names,
        blank: &tooltip::BLANK,
        rewrite: tooltip::rewrite_item_info,
    },
    // Q-2595: the stall's buyer, from a second copy of `stall_setup`'s file in the buyer's form.
    Entry {
        window: STALL_BUY,
        names: windows::stall_buy_names,
        blank: &[],
        rewrite: windows::rewrite_stall_buy,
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
    // Q-2448: the message box's second line, which no binding writes; the variants are bound as the map.
    (WORLD_MAP, &["str_msg02"]),
    // Q-2419: voice chat, which CS lacks, and a result picture no binding shows. Q-2475: the party's sample count.
    ("party", &["img_voice_play", "str_Count"]),
    // Q-2467: the quest viewer's six premium labels and its page number, which CS hasn't.
    // Q-2470 keeps a group of pictures and unnamed texts; the third heading is the quest viewer's all the same.
    (QUEST_VIEWER, &["premium", "text_page", "group_middle_2"]),
    // Q-2434: the skill book's two sample texts and the second reaper tab's label, whose tab is gone.
    (SKILLS, &["string_skill_vp", "img_reaper_2"]),
    ("item_compound", &["img_result_Effect"]),
    // Q-2361: texts no binding names, which would always show their sample.
    ("election_plan", &["str_textsize"]),
    ("quest_map", &["txt_title"]),
    // Q-2511: a fifth class's captions, which no class of ours shows and nothing hides.
    (
        "char_seal_info",
        &[
            "str_15",
            "str_16",
            "str_skill_1_5",
            "str_skill_2_5",
            "str_skill_3_5",
        ],
    ),
    ("info_box", &["img_background2", "text_version"]),
    // Q-2420: the election's impeachment list, which no page shows.
    ("election", &["ImperachmentList"]),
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

/// Q-2411: named controls that stay as drawn though nothing drives them, by the window they are bound as: the note
/// editor's page buttons, all ten kinds being on its one page.
/// Q-2425: the clan window's own tab, the current one, which its `tabs` don't name.
/// Q-2459: the helper's looting page and its controls, which its settings window drives and the look has not.
/// Q-2472: the merchant's stall window.
const STALL_SETUP: &str = "stall_setup";
/// Q-2595: the buyer's stall window, drawn from a copy of `stall_setup`'s file (MAP-198F), and that file's column.
const STALL_BUY: &str = "stall_buy";
const STALL_SETUP_COLUMN: usize = 67;

const AS_DRAWN: &[(&str, &[&str])] = &[
    (
        WORLD_MAP,
        &["Group_NoteEdit/btn_left", "Group_NoteEdit/btn_right"],
    ),
    (CLAN, &[clan::OWN_TAB]),
    (STALL_SETUP, &[windows::STALL_CLOSE]),
    (STALL_BUY, &[windows::STALL_CLOSE]),
    (
        HELPER,
        &[
            "group_option/group_option_Looting",
            "group_option/group_option_Looting/btn_pet_count_loot",
            "group_option/group_option_Looting/edit_pet_loot_money",
            "group_option/group_option_Looting/btn_pet_loot_money",
        ],
    ),
];

/// MAP-198F (Q-2403): the buttons of other windows whose labels the engine writes, by window: the helper's quest guide
/// titles (NQP's `btn_title<i>`), whose texts its entry moves into them.
/// Q-2509, Q-2511: the files whose names write texts (value texts, the war windows' bindings), as item 6 counts them.
const NAMING_FILES: [&str; 2] = ["profile/ui/settings.toml", "profile/wkc.toml"];

/// Every string in the profile files of [`NAMING_FILES`], in lower case: the control names they give.
fn naming_names(package: &Package) -> FormatResult<BTreeSet<String>> {
    fn strings(value: &Value, out: &mut BTreeSet<String>) {
        match value {
            Value::String(text) => {
                out.insert(text.to_ascii_lowercase());
            }
            Value::Array(items) => items.iter().for_each(|item| strings(item, out)),
            Value::Table(table) => table.values().for_each(|item| strings(item, out)),
            _ => {}
        }
    }
    let mut names = BTreeSet::new();
    for file in NAMING_FILES {
        if let Some(asset) = package.peek(file) {
            strings(&Value::Table(toml::from_slice(&asset.bytes)?), &mut names);
        }
    }
    Ok(names)
}

/// Q-2511: each later window's texts reviewed as captions, which show their file text as drawn: their count and the
/// SHA-256 of their paths, sorted and one per line, so that the list itself stays out of the source. A window whose
/// texts differ is reported with all of them.
/// The 2613 client's, as Q-2511 rules them.
const CAPTIONS: &[(&str, usize, &str)] = &[
    (
        "alliance_window",
        6,
        "1c7ae96f54f4cd529950836f5937b9b9395cfe7d242e5f8b17265b8103aaf2e6",
    ),
    (
        "arena_count",
        1,
        "e3b0c44298fc1c149afbf4c8996fb92427ae41e4649b934ca495991b7852b855",
    ),
    (
        "arena_create",
        1,
        "e3b0c44298fc1c149afbf4c8996fb92427ae41e4649b934ca495991b7852b855",
    ),
    (
        "arena_list",
        6,
        "16d89755c8ffb0f99f8a718623b64f8e86e50d84e6576535e6930a80e91ba237",
    ),
    (
        "arena_lobby",
        2,
        "4325dc51577bbaab85437d274ec0b2223898ce41f08e4f268ce850d94af2c5b1",
    ),
    (
        "arena_message",
        1,
        "e3b0c44298fc1c149afbf4c8996fb92427ae41e4649b934ca495991b7852b855",
    ),
    (
        "arena_password",
        1,
        "e3b0c44298fc1c149afbf4c8996fb92427ae41e4649b934ca495991b7852b855",
    ),
    (
        "board_party_dialog",
        1,
        "e3b0c44298fc1c149afbf4c8996fb92427ae41e4649b934ca495991b7852b855",
    ),
    (
        "board_seeker_dialog",
        1,
        "e3b0c44298fc1c149afbf4c8996fb92427ae41e4649b934ca495991b7852b855",
    ),
    (
        "castle_admin",
        1,
        "e3b0c44298fc1c149afbf4c8996fb92427ae41e4649b934ca495991b7852b855",
    ),
    (
        "castle_collect",
        1,
        "e3b0c44298fc1c149afbf4c8996fb92427ae41e4649b934ca495991b7852b855",
    ),
    (
        "castle_guard",
        1,
        "e3b0c44298fc1c149afbf4c8996fb92427ae41e4649b934ca495991b7852b855",
    ),
    (
        "castle_rate",
        1,
        "e3b0c44298fc1c149afbf4c8996fb92427ae41e4649b934ca495991b7852b855",
    ),
    (
        "castle_rate_message",
        1,
        "e3b0c44298fc1c149afbf4c8996fb92427ae41e4649b934ca495991b7852b855",
    ),
    (
        "castle_tariff",
        1,
        "e3b0c44298fc1c149afbf4c8996fb92427ae41e4649b934ca495991b7852b855",
    ),
    (
        "catapult",
        1,
        "1f79647d49da60df266371cbe63d90df722910ba178902e442ab9e2d06374f80",
    ),
    (
        "char_seal",
        5,
        "a20c737720497473c6e382d52d10ea422d32a0bf29eb691b9f4791eab035a2e7",
    ),
    (
        "char_seal_info",
        1,
        "e3b0c44298fc1c149afbf4c8996fb92427ae41e4649b934ca495991b7852b855",
    ),
    (
        "char_seal_items",
        2,
        "cacc278991df276a530cfafdd5a16f8f75e6851c8a9bee033e62bcf1e9183931",
    ),
    (
        "chat",
        1,
        "55ddd9f062b2d9f7757977df0e44a0642ea5faf41b8b536da55f4cc30f40a1f9",
    ),
    (
        "clan_donations",
        1,
        "e3b0c44298fc1c149afbf4c8996fb92427ae41e4649b934ca495991b7852b855",
    ),
    (
        "clan_points",
        1,
        "e3b0c44298fc1c149afbf4c8996fb92427ae41e4649b934ca495991b7852b855",
    ),
    (
        "clan_points_method",
        1,
        "e3b0c44298fc1c149afbf4c8996fb92427ae41e4649b934ca495991b7852b855",
    ),
    (
        "clan_transfer",
        1,
        "e3b0c44298fc1c149afbf4c8996fb92427ae41e4649b934ca495991b7852b855",
    ),
    (
        "clan_window",
        2,
        "04e441cafcfdf833c01ee4cd87fcda2f0fd47cad2dc052d62ccc72f3995f3779",
    ),
    (
        "class_change",
        1,
        "e3b0c44298fc1c149afbf4c8996fb92427ae41e4649b934ca495991b7852b855",
    ),
    (
        "cloak_list",
        1,
        "2aa79162b979a7e1f8ee69a8158e7088e44e636e03a20987a0b980bacb12f64a",
    ),
    (
        "cloak_palette",
        1,
        "307e4fffa41c91ab383ba72b286f80a1b0ef582c90614827eeb75f2f85ed2970",
    ),
    (
        "command_list",
        1,
        "e3b0c44298fc1c149afbf4c8996fb92427ae41e4649b934ca495991b7852b855",
    ),
    (
        "command_prompt",
        1,
        "e3b0c44298fc1c149afbf4c8996fb92427ae41e4649b934ca495991b7852b855",
    ),
    (
        "companion_commands",
        1,
        "e3b0c44298fc1c149afbf4c8996fb92427ae41e4649b934ca495991b7852b855",
    ),
    (
        "election_list",
        1,
        "e3b0c44298fc1c149afbf4c8996fb92427ae41e4649b934ca495991b7852b855",
    ),
    (
        "election_nominate",
        1,
        "e3b0c44298fc1c149afbf4c8996fb92427ae41e4649b934ca495991b7852b855",
    ),
    (
        "election_plan",
        1,
        "e3b0c44298fc1c149afbf4c8996fb92427ae41e4649b934ca495991b7852b855",
    ),
    (
        "familiar_items",
        1,
        "e3b0c44298fc1c149afbf4c8996fb92427ae41e4649b934ca495991b7852b855",
    ),
    (
        "familiar_service",
        1,
        "e3b0c44298fc1c149afbf4c8996fb92427ae41e4649b934ca495991b7852b855",
    ),
    (
        "familiar_state",
        1,
        "e3b0c44298fc1c149afbf4c8996fb92427ae41e4649b934ca495991b7852b855",
    ),
    (
        "familiar_vitals",
        1,
        "e3b0c44298fc1c149afbf4c8996fb92427ae41e4649b934ca495991b7852b855",
    ),
    // Q-2501, Q-2525: with the quest guide's search mode labels; the entry's hint is bound.
    (
        "helper",
        16,
        "e8a57aa22581c1d3365014819aca710b28a21c59481b9d08a30bbef9a0567f08",
    ),
    (
        "introduction",
        1,
        "e3b0c44298fc1c149afbf4c8996fb92427ae41e4649b934ca495991b7852b855",
    ),
    (
        "item_seal",
        1,
        "e3b0c44298fc1c149afbf4c8996fb92427ae41e4649b934ca495991b7852b855",
    ),
    (
        "mail",
        1,
        "3e7d104886333fd2ff52da03f28c10dacb53f2a3ce74bbd66bad3bedcd4b92a8",
    ),
    // Q-2486: the letter alarm's own texts, which its group keeps.
    (
        "mail_alarm",
        1,
        "4202aff10ceb0bce1ae1d8b584d0b1aed755160d8af66e9071655ffe2b13c706",
    ),
    (
        "mail_read",
        1,
        "e3b0c44298fc1c149afbf4c8996fb92427ae41e4649b934ca495991b7852b855",
    ),
    (
        "mall",
        1,
        "aba0dd38bc3c55767aba4ede43f23614d3120cca5674435149aa696d3c5636cf",
    ),
    (
        "minimap",
        1,
        "d5e8e42596ed9da7d6d7fda78cf26c331b4e32f85e14cf55b92decf4ff1abb9f",
    ),
    (
        "name_change_confirm",
        1,
        "b07e0bc5339562e71b809814292904b13ab01e83edda38e059d5fccd7e5f86b7",
    ),
    (
        "notice",
        1,
        "e3b0c44298fc1c149afbf4c8996fb92427ae41e4649b934ca495991b7852b855",
    ),
    (
        "npc_menu",
        1,
        "e3b0c44298fc1c149afbf4c8996fb92427ae41e4649b934ca495991b7852b855",
    ),
    (
        "npc_menu_anvil",
        1,
        "e3b0c44298fc1c149afbf4c8996fb92427ae41e4649b934ca495991b7852b855",
    ),
    (
        "npc_menu_change",
        3,
        "715d2e10c95428347c775daf0ed471f2f41e324f6930bacefa69c031e34db982",
    ),
    (
        "npc_menu_rental",
        2,
        "1a433ed412624f96b9a4f9a691a045f9f22eefbcc2e840661eaa6f2c720d3833",
    ),
    (
        "npc_prompt",
        1,
        "7c96fca9b30e8ec7392919d721cea218822d326539020887f0392e471ce70358",
    ),
    (
        "party",
        9,
        "778e5e1b329553f9176b1e657f442e87e3d2df9b98ac6324acd05a2b233c5228",
    ),
    (
        "party_board",
        2,
        "a9a75a266694bbc1d89802f04067b776801ea6ab63202bdbad0931061a72c4d5",
    ),
    (
        "quest_tracker",
        1,
        "64e6dfd2622a9ebaf16bdeb1059988392d7fe9a82909e99814e12df89c8f156b",
    ),
    (
        "quest_viewer",
        2,
        "877e6001494f859fd9d5aaff78b5dd95b986aa6cd9e64d6c4c03be6aa0ee81fe",
    ),
    // Q-2519: the window's labels, once `text_yesno` is blank.
    (
        "report_check",
        1,
        "e3b0c44298fc1c149afbf4c8996fb92427ae41e4649b934ca495991b7852b855",
    ),
    (
        "resurrection",
        2,
        "4db562067ed7a7a6dfbd1722619aab3ea53e172b5dc4778f7480bd100305c7e0",
    ),
    (
        "room_create",
        1,
        "e3b0c44298fc1c149afbf4c8996fb92427ae41e4649b934ca495991b7852b855",
    ),
    (
        "room_enter",
        1,
        "e3b0c44298fc1c149afbf4c8996fb92427ae41e4649b934ca495991b7852b855",
    ),
    (
        "ruler_choice",
        1,
        "c88a0973103689a8237f3ec22dc19b6dd3cffde9d283d6e1726c788522505e3e",
    ),
    (
        "sale_board",
        5,
        "4fac7f5e8d162ba5c2cb801def64fbc379ce60cd4607291ee33ec868a5cf3fc3",
    ),
    (
        "sale_board_edit",
        3,
        "cdcc45ed82b1dd4ef6ebff4b79ada74e410e308faece06e15e584bb6ad286796",
    ),
    (
        "sale_board_memo",
        3,
        "159ca9e7601b042dae821fd0ef6f76cb56eaba7204fce4692453229ebe33d018",
    ),
    (
        "sale_board_select",
        3,
        "6c1956526cf804c9ac6926b342d1f061aa9a1850ad3de429701a902f234666ec",
    ),
    (
        "shop",
        4,
        "28883308061a52b3acf2a60945414c91f350346697b03ad11442a646c7e0b95b",
    ),
    (
        "siege_applicants",
        1,
        "e3b0c44298fc1c149afbf4c8996fb92427ae41e4649b934ca495991b7852b855",
    ),
    (
        "siege_defenders",
        1,
        "e3b0c44298fc1c149afbf4c8996fb92427ae41e4649b934ca495991b7852b855",
    ),
    (
        "siege_schedule",
        1,
        "e3b0c44298fc1c149afbf4c8996fb92427ae41e4649b934ca495991b7852b855",
    ),
    (
        "skills",
        1,
        "e3b0c44298fc1c149afbf4c8996fb92427ae41e4649b934ca495991b7852b855",
    ),
    (
        "stall_advert",
        1,
        "e3b0c44298fc1c149afbf4c8996fb92427ae41e4649b934ca495991b7852b855",
    ),
    (
        "stall_buy",
        1,
        "e3b0c44298fc1c149afbf4c8996fb92427ae41e4649b934ca495991b7852b855",
    ),
    (
        "stall_count",
        1,
        "edba693657d244cabe164f45d8809672f879b604f60007264c95e6bb148320e6",
    ),
    (
        "stall_price",
        1,
        "2aa79162b979a7e1f8ee69a8158e7088e44e636e03a20987a0b980bacb12f64a",
    ),
    (
        "stall_setup",
        1,
        "e3b0c44298fc1c149afbf4c8996fb92427ae41e4649b934ca495991b7852b855",
    ),
    (
        "status",
        1,
        "e3b0c44298fc1c149afbf4c8996fb92427ae41e4649b934ca495991b7852b855",
    ),
    (
        "status_page",
        1,
        "e3b0c44298fc1c149afbf4c8996fb92427ae41e4649b934ca495991b7852b855",
    ),
    (
        "storage",
        1,
        "e3b0c44298fc1c149afbf4c8996fb92427ae41e4649b934ca495991b7852b855",
    ),
    (
        "symbol_preview",
        1,
        "e3b0c44298fc1c149afbf4c8996fb92427ae41e4649b934ca495991b7852b855",
    ),
    (
        "symbol_source",
        1,
        "2aa79162b979a7e1f8ee69a8158e7088e44e636e03a20987a0b980bacb12f64a",
    ),
    (
        "tax_rate",
        1,
        "e3b0c44298fc1c149afbf4c8996fb92427ae41e4649b934ca495991b7852b855",
    ),
    (
        "trade",
        1,
        "e3b0c44298fc1c149afbf4c8996fb92427ae41e4649b934ca495991b7852b855",
    ),
    (
        "vote_board",
        31,
        "b1e94a57aa74de6792e39b416296ad2265f662bf57509621d14461c4c8024712",
    ),
    (
        "warp_list",
        1,
        "e3b0c44298fc1c149afbf4c8996fb92427ae41e4649b934ca495991b7852b855",
    ),
    (
        "world_map",
        7,
        "230e057de1fde8c34d1f3c3d7b56b3f6ca9e0eb1c7ecde5e7991a4f105202011",
    ),
    (
        "world_map_1280",
        7,
        "230e057de1fde8c34d1f3c3d7b56b3f6ca9e0eb1c7ecde5e7991a4f105202011",
    ),
    (
        "world_map_1600",
        7,
        "230e057de1fde8c34d1f3c3d7b56b3f6ca9e0eb1c7ecde5e7991a4f105202011",
    ),
];

/// The count and SHA-256 (hex) of `paths`, as [`CAPTIONS`] keeps them.
fn caption_digest(paths: &BTreeSet<String>) -> (usize, String) {
    use sha2::{Digest, Sha256};
    let joined: Vec<&str> = paths.iter().map(String::as_str).collect();
    let digest = Sha256::digest(joined.join("\n").as_bytes());
    (
        paths.len(),
        digest.iter().map(|byte| format!("{byte:02x}")).collect(),
    )
}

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
/// Q-2458: the mall, its profile file, and the suffix its copy of the shop's layout takes.
const MALL: &str = "mall";
const MALL_FILE: &str = "profile/ui/stalls.toml";
const MALL_COPY: &str = "_mall";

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
    /// Q-2509: the visible texts with file text that nothing writes or names: neither the engine nor an entry.
    samples: BTreeSet<String>,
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

/// Q-2583: the windows whose numbered cells and counts carry the engine's own names and are asked for by kind, so that
/// a cell and a text may share a number there (`ixc.cells`' window among them).
const BY_KIND: [&str; 8] = [
    "char_seal_info",
    "inventory",
    "storage",
    "shop",
    "mall",
    "trade",
    "loot",
    "hotkeys",
];

/// Q-2583: whether `path` in `window` is a numbered cell or count the engine asks for by kind.
fn meant_ambiguous(window: &str, path: &str) -> bool {
    BY_KIND.contains(&window)
        && path
            .rsplit('/')
            .next()
            .is_some_and(|last| !last.is_empty() && last.bytes().all(|byte| byte.is_ascii_digit()))
}

/// Q-2583: the ID paths of the bound nodes at `bound` whose parent holds another control of the same name (without
/// case, LAY-030) and of another kind.
fn ambiguous_paths(root: &LayoutNode, bound: &BTreeSet<Vec<usize>>) -> BTreeSet<String> {
    let mut paths = BTreeSet::new();
    for at in bound {
        let Some((last, parents)) = at.split_last() else {
            continue;
        };
        let mut parent = root;
        let mut names = Vec::new();
        let mut found = true;
        for &index in parents {
            let Some(child) = parent.children.get(index) else {
                found = false;
                break;
            };
            names.push(child.id.as_str());
            parent = child;
        }
        let Some(node) = parent
            .children
            .get(*last)
            .filter(|node| found && !node.id.is_empty())
        else {
            continue;
        };
        let kind = std::mem::discriminant(&node.kind);
        if parent.children.iter().any(|other| {
            other.id.eq_ignore_ascii_case(&node.id) && std::mem::discriminant(&other.kind) != kind
        }) {
            names.push(node.id.as_str());
            paths.insert(names.join("/"));
        }
    }
    paths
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
    as_drawn: &'a [&'a str],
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
            let bound_here =
                parts || child.id.is_empty() || self.bound.iter().any(|node| node.starts_with(at));
            let joined = path.join("/");
            // Q-2448: a control dropped by name goes though the look has one at its path; one bound stays.
            let dropped = !bound_here && self.dropped.iter().any(|id| child.id.eq_ignore_ascii_case(id));
            let driven_here = !dropped
                && (bound_here
                    || self.looks.iter().any(|look| has_path(look, &path))
                    || self.as_drawn.contains(&joined.as_str()));
            let pictures = match child.kind {
                layout::NodeKind::Image { .. } => true,
                layout::NodeKind::Window { .. } => only_pictures(child),
                _ => false,
            };
            if driven_here {
                self.leave_out(child, at, names, driven);
            } else if dropped {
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
        // Q-2504: at the root, a left-out button's caption goes with it: an unbound text whose name is the button's
        // with another prefix.
        if names.is_empty() {
            let buttons: Vec<String> = gone
                .iter()
                .filter(|&&index| matches!(node.children[index].kind, layout::NodeKind::Button { .. }))
                .map(|&index| node.children[index].id.clone())
                .collect();
            for (index, child) in node.children.iter().enumerate() {
                let caption = matches!(child.kind, layout::NodeKind::Text(_))
                    && !gone.contains(&index)
                    && !self.bound.iter().any(|node| node.first() == Some(&index))
                    && buttons.iter().any(|button| captions(button, &child.id));
                if caption {
                    gone.push(index);
                    driven.removed.insert(child.id.clone());
                }
            }
            gone.sort_unstable();
        }
        for index in gone.into_iter().rev() {
            node.children.remove(index);
        }
    }
}

/// Whether `text` is `button`'s caption (Q-2504): the same name after the first `_`, with another prefix.
fn captions(button: &str, text: &str) -> bool {
    let rest = |id: &str| {
        id.split_once('_')
            .map(|(prefix, rest)| (prefix.to_ascii_lowercase(), rest.to_ascii_lowercase()))
    };
    match (rest(button), rest(text)) {
        (Some((a, name)), Some((b, other))) => a != b && !name.is_empty() && name == other,
        _ => false,
    }
}

/// Q-2507: the paths of the buttons in `node` whose labels are all empty texts, below `names`.
fn blank_buttons(node: &LayoutNode, names: &mut Vec<String>, found: &mut Vec<String>) {
    for child in &node.children {
        names.push(child.id.clone());
        let labels: Vec<&layout::Text> = child
            .children
            .iter()
            .filter_map(|label| match &label.kind {
                layout::NodeKind::Text(text) => Some(text),
                _ => None,
            })
            .collect();
        let empty = |text: &&layout::Text| match &text.text {
            None => true,
            Some(layout::TextValue::Literal(literal)) => literal.trim().is_empty(),
            Some(layout::TextValue::Id(_)) => false,
        };
        if matches!(child.kind, layout::NodeKind::Button { .. })
            && !child.id.is_empty()
            && !labels.is_empty()
            && labels.iter().all(empty)
        {
            found.push(names.join("/"));
        }
        blank_buttons(child, names, found);
        names.pop();
    }
}

/// Whether everything below `node` is an image or an unnamed text (Q-2353, Q-2470: such a group is art, as a window's
/// background with its title).
fn only_pictures(node: &LayoutNode) -> bool {
    node.children.iter().all(|child| {
        (matches!(child.kind, layout::NodeKind::Image { .. })
            || (child.id.is_empty() && matches!(child.kind, layout::NodeKind::Text(_))))
            && only_pictures(child)
    })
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
    /// Q-2511: the control names the profile's value texts and the war windows' bindings give, in lower case.
    named: &'a BTreeSet<String>,
    /// NQP-020A (Q-2420): the root text `nqp.npc_names` names for the window, which the engine writes at each opening.
    npc_name: Option<&'a str>,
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
    /// Under a control the file hides.
    hidden: bool,
    /// Under a bound button, whose label the engine writes into every text below it (Q-2511).
    under_button: bool,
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
        let node_ids: Vec<String> = node.children.iter().map(|child| child.id.clone()).collect();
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
                hidden: held.hidden || child.hidden,
                ..held
            };
            let written = bound
                || held.in_entry
                || held.labelled
                || (names.len() == 1 && self.npc_name.is_some_and(|id| child.id.eq_ignore_ascii_case(id)));
            // Q-2511: a name the profile gives writes the last of the siblings that share it (LAY-030).
            let last = !node_ids[index + 1..]
                .iter()
                .any(|other| !child.id.is_empty() && other.eq_ignore_ascii_case(&child.id));
            let path = names.join("/").to_ascii_lowercase();
            let named = last
                && !child.id.is_empty()
                && (self.named.contains(&child.id.to_ascii_lowercase()) || self.named.contains(&path));
            // Q-2509: a visible text the engine does not write, with file text no entry names, is a sample or a
            // caption, which the report names.
            if let layout::NodeKind::Text(text) = &child.kind
                && !named
                && !held.under_button
                && let Some(layout::TextValue::Literal(literal)) = &text.text
                && !literal.trim().is_empty()
                && !written
                && !held.hidden
                && held.entry.is_none()
            {
                driven.samples.insert(names.join("/"));
            }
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
                    held.under_button |= bound;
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
/// Q-2545: the inventory's search button, whose tooltip from 2613's file is the title of the box it opens.
const SEARCH_BUTTON: &str = "Btn_search";
const SEARCH_TOOLTIP: u32 = 43200;

/// MAP-198E item 3 (Q-2605): the costume panel, whose bag slots are kind-17 areas `1` to `3` in a group of their own,
/// numbered as the panel's costume slots are, and whose own kind-17 area `5` is the emblem slot.
const COSTUME_PANEL: &str = "base_cos";
const BAG_SLOTS: &str = "base_magicbag";
const SLOT_KIND: u16 = 17;
/// The bag slots' new numbers, MAP-403's bag cells.
const BAG_NUMBERS: [(&str, &str); 2] = [("1", "5"), ("2", "6")];
/// The third bag slot, left out.
const THIRD_BAG: &str = "3";
/// The emblem slot, left out.
const EMBLEM: &str = "5";

/// MAP-198E rule 3, item 3 and Q-2545: the inventory's destroy panel moved, its bag slots renumbered and its search
/// button's tooltip named.
fn rewrite_inventory(root: &mut LayoutNode) -> Result<(), String> {
    move_destroy_panel(root)?;
    renumber_bag_slots(root)?;
    name_search_tooltip(root);
    Ok(())
}

/// MAP-198E item 3 (Q-2605): in the costume panel, the bag group's areas `1` and `2` become `5` and `6`; its area `3`
/// and the panel's own kind-17 area `5` are left out. The pictures stay. A layout without the panel is left as it is.
fn renumber_bag_slots(root: &mut LayoutNode) -> Result<(), String> {
    let Some(panel) = root
        .children
        .iter_mut()
        .find(|child| child.id.eq_ignore_ascii_case(COSTUME_PANEL))
    else {
        return Ok(());
    };
    let slot = |child: &LayoutNode, id: &str| {
        child.id == id
            && matches!(&child.kind, layout::NodeKind::Area { area_kind: layout::AreaKind::Number(kind) } if *kind == SLOT_KIND)
    };
    let emblem = panel
        .children
        .iter()
        .position(|child| slot(child, EMBLEM))
        .ok_or(format!(
            "`{COSTUME_PANEL}` has no kind-{SLOT_KIND} area `{EMBLEM}`"
        ))?;
    panel.children.remove(emblem);
    let bags = panel
        .children
        .iter_mut()
        .find(|child| child.id.eq_ignore_ascii_case(BAG_SLOTS))
        .ok_or(format!("`{COSTUME_PANEL}` has no `{BAG_SLOTS}`"))?;
    let third = bags
        .children
        .iter()
        .position(|child| slot(child, THIRD_BAG))
        .ok_or(format!(
            "`{BAG_SLOTS}` has no kind-{SLOT_KIND} area `{THIRD_BAG}`"
        ))?;
    bags.children.remove(third);
    for (from, to) in BAG_NUMBERS {
        let cell = bags
            .children
            .iter_mut()
            .find(|child| slot(child, from))
            .ok_or(format!("`{BAG_SLOTS}` has no kind-{SLOT_KIND} area `{from}`"))?;
        cell.id = to.to_owned();
    }
    Ok(())
}

/// Q-2545: the search button's tooltip is string [`SEARCH_TOOLTIP`], where the layout has the button.
fn name_search_tooltip(root: &mut LayoutNode) {
    if let Some(button) = root
        .children
        .iter_mut()
        .find(|child| child.id.eq_ignore_ascii_case(SEARCH_BUTTON))
    {
        button.tooltip = Some(windows::program_text(SEARCH_TOOLTIP));
    }
}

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

/// MAP-126 (Q-2614): the windows the client places by their layout file's x: the sealed character's information
/// window and the chat. It puts the other edge windows at their place itself, whatever x their file has.
const EDGE_FROM_FILE: [&str; 2] = ["char_seal_info", CHAT];

/// MAP-126 (Q-2613): a window anchored to a left or right screen edge keeps the x of the layout it draws, so when it
/// takes the later layout its anchor's horizontal offset changes by the later root's edge x less the look's. What the
/// profile adds on purpose stays.
fn follow_edge_offset(entry: &mut Table, look: &layout::Layout, base: &layout::Layout) {
    let Some(anchor) = entry
        .get_mut("place")
        .and_then(|place| place.get_mut("anchor"))
        .and_then(Value::as_table_mut)
    else {
        return;
    };
    let (Some(old), Some(new)) = (
        crate::layout::edge_x(anchor, look),
        crate::layout::edge_x(anchor, base),
    ) else {
        return;
    };
    if let Some(Value::Integer(x)) = anchor
        .get_mut("offset")
        .and_then(Value::as_array_mut)
        .and_then(|offset| offset.first_mut())
    {
        *x += i64::from(new - old);
    }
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
/// The skill window's column 267 (Q-2434) has one set of tabs and one of labels for both nations (Q-2444).
/// Q-2445: the world map's 1280 and 1600 files are leftovers of the old design, which the later client no longer
/// opens; every width takes the 1024 file, column 147. Q-2425, Q-2447: the clan and alliance windows, which the step
/// adds. Q-2595: the stall's buyer, from the stall's own file: 2613 no longer opens the file of the buyer's column.
const LATER_COLUMNS: [(&str, usize); 10] = [
    ("confirm_box", 100),
    (TARGET_BAR, 283),
    (MALL, windows::SHOP_COLUMN),
    (SKILLS, 267),
    ("world_map_1280", WORLD_MAP_COLUMN),
    ("world_map_1600", WORLD_MAP_COLUMN),
    (ALLIANCE, alliance::COLUMN),
    (CLAN, clan::COLUMN),
    (RANKING_BOARD, ranking::COLUMN),
    (STALL_BUY, STALL_SETUP_COLUMN),
];
const WORLD_MAP_COLUMN: usize = 147;

fn later_column(window: &str) -> Option<usize> {
    // MAP-410A (Q-2596): the item tooltip's sectioned file, where the engine draws it.
    if window == tooltip::ITEM_INFO && tooltip::sections_declared() {
        return Some(tooltip::COLUMN);
    }
    LATER_COLUMNS
        .iter()
        .find(|(name, _)| *name == window)
        .map(|(_, column)| *column)
}

/// Q-2421 (WKC-081A): the report window, whose 2613 file shows the selected report's votes.
const REPORT_CHECK: &str = "report_check";
/// Q-2519: the client's string for the votes line, with the consents and the objections.
const REPORT_VOTES_TEXT: u32 = 30840;
/// IWN-089A (Q-2414): the service windows whose 2613 files play one run of frames for both outcomes, and their
/// services' keys.
const SERVICE_RUNS: [(&str, &str); 4] = [
    ("item_upgrade", "ko_upgrade"),
    ("item_exchange", "ko_exchange"),
    ("item_seal", "ko_seal"),
    ("familiar_service", "familiar"),
];
/// IWN-089A: the group of a service window's frames, the stem of their names and its cover picture.
const RUN_GROUP: &str = "group_fx";
const RUN_FRAME: &str = "group_img_load_";
const RUN_COVER: &str = "img_cover";
/// IWN-089A (Q-2544): the steps over which a run's cover fades in and out, where the run has one.
const RUN_FADE: (&str, i64) = ("fade", 5);

/// Whether the pinned engine's service runs take `extra` beside a group, frames and a cover.
fn run_accepts(extra: Option<(&str, Value)>) -> bool {
    let Ok(schema) = cs_profile::engine::profile_schema() else {
        return false;
    };
    let Some(entry) = schema.entry("iwn.services") else {
        return false;
    };
    let mut run = Table::from_iter([
        ("group".to_owned(), Value::String(RUN_GROUP.into())),
        (
            "frames".to_owned(),
            Value::Array(vec![Value::String(format!("{RUN_GROUP}/{RUN_FRAME}0"))]),
        ),
        (
            "cover".to_owned(),
            Value::String(format!("{RUN_GROUP}/{RUN_COVER}")),
        ),
    ]);
    run.extend(extra.map(|(key, value)| (key.to_owned(), value)));
    let service = Table::from_iter([("run".to_owned(), Value::Table(run))]);
    let services = Table::from_iter([("probe".to_owned(), Value::Table(service))]);
    entry.ty.from_toml(&Value::Table(services)).is_ok()
}

/// Whether the pinned engine has Q-2544's cover fade.
fn run_fade_declared() -> bool {
    run_accepts(Some((RUN_FADE.0, Value::Integer(RUN_FADE.1))))
}
/// NQP-020A (Q-2420): the windows whose 2613 files show the NPC's name, and the text that does.
const NPC_NAMED: [&str; 4] = ["treasury", "election", "election_nominate", "map_vote"];
const NPC_NAME: &str = "str_npcname";
/// NQP-032A (Q-2488): the warp list's row colours by the player's level.
const WARP_ROW_COLOURS: [(&str, i64); 3] = [
    ("chosen", 0xffed_bf72),
    ("open", 0xff53_cc7e),
    ("too_low", 0xffb5_0008),
];
/// The profile files of the services' runs, the report window's votes and the NPC's names.
const RUNS_FILE: &str = "profile/iwn.toml";
/// Q-2499 (IWN-070A): the storage window, its search's controls under the engine's names, and the picture over the
/// icons a search marks: its frames and the part of each it shows.
const STORAGE: &str = "storage";
const STORAGE_IDS: [(&str, &str); 2] = [("edit_search", "Edt_search"), ("btn_search", "Btn_search")];
const FOUND_FRAMES: usize = 10;
/// Q-2522: the found mark's pictures, numbered from 0000.
const FOUND_PICTURES: &str = "misc/recastobject/item_search_";

/// Q-2522: the found mark's ten pictures by the ids the index gives them, when the package has them all.
fn found_frames(index: &ClientIndex, package: &Package) -> FormatResult<Option<Vec<String>>> {
    let ids = (0..FOUND_FRAMES)
        .map(|n| crate::texture::source_asset_id(index, &format!("{FOUND_PICTURES}{n:04}.dxt")))
        .collect::<FormatResult<Option<Vec<AssetId>>>>()?;
    Ok(ids
        .filter(|ids| ids.iter().all(|id| package.peek(id.as_str()).is_some()))
        .map(|ids| ids.iter().map(|id| id.as_str().to_owned()).collect()))
}
const FOUND_UV: [f64; 4] = [0.140_625, 0.140_625, 0.843_75, 0.843_75];
/// Q-2538 (IWN-021A): the inventory's search, once the engine declares it: its button under the engine's name and
/// the box's title and line, as paths in the item windows' file.
const INVENTORY_SEARCH: [(&[&str], &str); 3] = [
    (&["windows", INVENTORY, "ids", "btn_search"], "Btn_search"),
    (&["inventory", "search_title"], "ko.text.43200"),
    (&["inventory", "search_text"], "ko.text.43201"),
];

fn inventory_search_declared() -> bool {
    cs_profile::engine::profile_schema()
        .is_ok_and(|schema| schema.entry("iwn.inventory.search_title").is_some())
}

/// The window the found mark's pictures are put in for: the storage window's search, else the inventory's (Q-2538).
fn found_owner(registry: &Table, inventory_search: bool) -> Option<&'static str> {
    [(STORAGE, true), (INVENTORY, inventory_search)]
        .into_iter()
        .find(|(window, searches)| *searches && registry.contains_key(*window))
        .map(|(window, _)| window)
}
/// Q-2499 (WKC-110): the cloak shop's pattern pages, under the engine's names.
const CLOAK_SHOP: &str = "cloak_shop";
/// Q-2482: the friends page, with 2613's name colours.
const FRIENDS: &str = "friends";
const CLOAK_PATTERN_IDS: [(&str, &str); 3] = [
    ("btn_pattern_prev", "btn_patterndown"),
    ("btn_pattern_next", "btn_patternup"),
    ("text_pattern_page", "text_patternpage"),
];
/// Q-2500 (CSC-102): the player menu without gaps for its hidden entries.
const PLAYER_MENU: &str = "player_menu";
/// Q-2496 (NQP-071): the party board's class icons, the row's height less this.
const PARTY_BOARD: &str = "party_board";
const CLASS_ICON_TRIM: i64 = 10;
const REPORT_FILE: &str = "profile/wkc.toml";
const NPC_NAMES_FILE: &str = "profile/ui/quests_party.toml";

/// NQP-020A (Q-2420): the text `nqp.npc_names` names for `window`.
fn npc_name_of(package: &Package, window: &str) -> FormatResult<Option<String>> {
    let Some(asset) = package.peek(NPC_NAMES_FILE) else {
        return Ok(None);
    };
    let doc: Table = toml::from_slice(&asset.bytes)?;
    Ok(doc
        .get("nqp")
        .and_then(|nqp| nqp.get("npc_names"))
        .and_then(|names| names.get(window))
        .and_then(Value::as_str)
        .map(str::to_owned))
}

/// MAP-198F: a value a later window's entry puts into a profile file, taken out again where the window keeps the
/// look's. Only the key itself goes, since other steps edit the same files.
struct LaterKey {
    window: &'static str,
    file: &'static str,
    path: Vec<String>,
    /// The value the key replaced, put back when it is taken out.
    before: Option<Value>,
    /// The other windows that use the key: it stays while any of them is drawn with the later layout.
    with: Vec<&'static str>,
}

impl LaterKey {
    /// Whether any of the key's windows is drawn with the later layout, as `later` says of each.
    fn used(&self, later: impl Fn(&str) -> bool) -> bool {
        std::iter::once(self.window)
            .chain(self.with.iter().copied())
            .any(later)
    }
}

/// Sets `path` of the profile file `file` to `value`, replacing what is there; the value it replaced, or `None` when
/// the file is missing.
fn set_key(
    package: &mut Package,
    file: &'static str,
    path: &[&str],
    value: Value,
) -> FormatResult<Option<Option<Value>>> {
    let Some(asset) = package.peek(file) else {
        return Ok(None);
    };
    let (kind, role) = (asset.kind, asset.role);
    let mut doc: Table = toml::from_slice(&asset.bytes)?;
    let Some((last, parents)) = path.split_last() else {
        return Ok(None);
    };
    let before = table_at_mut(&mut doc, parents).insert((*last).to_owned(), value);
    package.replace(ValidatedAsset::toml(file, kind, role, &doc)?)?;
    Ok(Some(before))
}

/// NQP-049A (Q-2545): the later tracker's fold buttons, title button, pages and background under the engine's names.
const TRACKER_IDS: [(&str, &str); 9] = [
    ("btn_line_open", "btn_list_title_open"),
    ("btn_line_close", "btn_list_title_close"),
    ("btn_line_quest", "btn_seedopen"),
    ("bar_page", "MiniBar_Page"),
    ("btn_page_prev", "btn_prevpage"),
    ("btn_page_next", "btn_nextpage"),
    ("text_page", "str_pagenum"),
    ("btn_back", "btn_change"),
    ("img_back", "img_bakground"),
];
const QUEST_TRACKER: &str = "quest_tracker";

/// NQP-049A (Q-2545): the later tracker's pages of four, its limit, unfolded rows, row gap and 2613's colours.
fn tracker_values() -> [(&'static str, Value); 5] {
    let colours = [
        ("title", 0xff5c_b9fe_i64),
        ("title_ready", 0xffc4_fc03),
        ("line", 0xffff_ffff),
        ("line_ready", 0xff80_8080),
    ];
    [
        ("per_page", Value::Integer(4)),
        ("max", Value::Integer(100)),
        ("starts_folded", Value::Boolean(false)),
        ("row_gap", Value::Integer(2)),
        (
            "colours",
            Value::Table(Table::from_iter(
                colours.map(|(name, colour)| (name.to_owned(), Value::Integer(colour))),
            )),
        ),
    ]
}

/// Whether the pinned engine has NQP-049A's tracker pages.
fn tracker_pages_declared() -> bool {
    cs_profile::engine::profile_schema().is_ok_and(|schema| schema.entry("nqp.tracker.per_page").is_some())
}

/// Puts `value` at `path` of the profile file `file`, unless the file is missing or already has a value there.
fn put_key(package: &mut Package, file: &'static str, path: &[&str], value: Value) -> FormatResult<bool> {
    let Some(asset) = package.peek(file) else {
        return Ok(false);
    };
    let (kind, role) = (asset.kind, asset.role);
    let mut doc: Table = toml::from_slice(&asset.bytes)?;
    let Some((last, parents)) = path.split_last() else {
        return Ok(false);
    };
    let table = table_at_mut(&mut doc, parents);
    if table.contains_key(*last) {
        return Ok(false);
    }
    table.insert((*last).to_owned(), value);
    package.replace(ValidatedAsset::toml(file, kind, role, &doc)?)?;
    Ok(true)
}

/// Takes the value [`put_key`] put in out again; a table it leaves empty, which held only that value, goes too.
fn take_key(package: &mut Package, key: &LaterKey) -> FormatResult<()> {
    let Some(asset) = package.peek(key.file) else {
        return Ok(());
    };
    let (kind, role) = (asset.kind, asset.role);
    let mut doc: Table = toml::from_slice(&asset.bytes)?;
    if !take_at(&mut doc, &key.path, key.before.as_ref()) {
        return Ok(());
    }
    package.replace(ValidatedAsset::toml(key.file, kind, role, &doc)?)
}

/// Puts `before` back at `path` of `table`, or takes the value there out and then each table that leaves empty;
/// `false` when a table on the way is missing.
fn take_at(table: &mut Table, path: &[String], before: Option<&Value>) -> bool {
    let Some((first, rest)) = path.split_first() else {
        return false;
    };
    if rest.is_empty() {
        match before {
            Some(before) => {
                table.insert(first.clone(), before.clone());
            }
            None => {
                table.remove(first);
            }
        }
        return true;
    }
    let Some(next) = table.get_mut(first).and_then(Value::as_table_mut) else {
        return false;
    };
    let taken = take_at(next, rest, before);
    if taken && before.is_none() && next.is_empty() {
        table.remove(first);
    }
    taken
}

/// IWN-089A (Q-2414): a service window's run, from its layout: the group [`RUN_GROUP`], its frames in the order of
/// their numbers, and the cover picture in it where there is one, with its fade when `fade` (Q-2544).
fn service_run(root: &LayoutNode, fade: bool) -> Option<Table> {
    let group = root.children.iter().find(|child| child.id == RUN_GROUP)?;
    let mut frames: Vec<(u32, String)> = group
        .children
        .iter()
        .filter_map(|child| {
            let number = child.id.strip_prefix(RUN_FRAME)?.parse().ok()?;
            Some((number, format!("{RUN_GROUP}/{}", child.id)))
        })
        .collect();
    if frames.is_empty() {
        return None;
    }
    frames.sort();
    let mut run = Table::from_iter([
        ("group".to_owned(), Value::String(RUN_GROUP.into())),
        (
            "frames".to_owned(),
            Value::Array(frames.into_iter().map(|(_, path)| Value::String(path)).collect()),
        ),
    ]);
    if group.children.iter().any(|child| child.id == RUN_COVER) {
        run.insert("cover".into(), Value::String(format!("{RUN_GROUP}/{RUN_COVER}")));
        if fade {
            run.insert(RUN_FADE.0.into(), Value::Integer(RUN_FADE.1));
        }
    }
    Some(run)
}

/// MAP-198F (Q-2414, Q-2420, Q-2421): the values the later service windows, the NPC's windows and the report window
/// need with their 2613 files, put in for the windows the registry has; each is taken out again where its window keeps
/// the look's.
fn prepare_later_keys(
    index: &ClientIndex,
    package: &mut Package,
    tables: (&UiTable, Option<&ko_formats::tbl::Table>),
    registry: &Table,
) -> FormatResult<Vec<LaterKey>> {
    let mut keys = Vec::new();
    let mut put =
        |package: &mut Package, window: &'static str, file: &'static str, path: &[&str], value: Value| {
            if put_key(package, file, path, value)? {
                keys.push(LaterKey {
                    window,
                    file,
                    path: path.iter().map(|part| (*part).to_owned()).collect(),
                    before: None,
                    with: Vec::new(),
                });
            }
            FormatResult::Ok(())
        };
    let fade = run_fade_declared();
    for (window, service) in SERVICE_RUNS {
        let Some(id) = registry
            .contains_key(window)
            .then(|| later_column(window).or_else(|| crate::layout::window_column(window)))
            .flatten()
            .and_then(|column| base_layout_at(index, package, tables, 1, column))
        else {
            continue;
        };
        let Some(asset) = package.peek(&id) else {
            continue;
        };
        if let Some(run) = service_run(&layout::read(&asset.bytes)?.root, fade) {
            put(
                package,
                window,
                RUNS_FILE,
                &["services", service, "run"],
                Value::Table(run),
            )?;
        }
    }
    if registry.contains_key(windows::WARP_LIST) && windows::warp_looks_declared() {
        put(
            package,
            windows::WARP_LIST,
            NPC_NAMES_FILE,
            &["nqp", "warp", "row_colours"],
            Value::Table(Table::from_iter(
                WARP_ROW_COLOURS.map(|(name, colour)| (name.to_owned(), Value::Integer(colour))),
            )),
        )?;
    }
    if registry.contains_key(STORAGE) {
        for (engine, id) in STORAGE_IDS {
            put(
                package,
                STORAGE,
                RUNS_FILE,
                &["windows", STORAGE, "ids", engine],
                Value::String(id.into()),
            )?;
        }
    }
    let inventory_search = inventory_search_declared();
    if inventory_search && registry.contains_key(INVENTORY) {
        for (path, value) in INVENTORY_SEARCH {
            put(package, INVENTORY, RUNS_FILE, path, Value::String(value.into()))?;
        }
    }
    if let Some(owner) = found_owner(registry, inventory_search)
        && let Some(frames) = found_frames(index, package)?
    {
        put(
            package,
            owner,
            RUNS_FILE,
            &["found", "frames"],
            Value::Array(frames.into_iter().map(Value::String).collect()),
        )?;
        put(
            package,
            owner,
            RUNS_FILE,
            &["found", "uv"],
            Value::Array(FOUND_UV.iter().map(|part| Value::Float(*part)).collect()),
        )?;
    }
    if registry.contains_key(FRIENDS) {
        put(
            package,
            FRIENDS,
            SOCIAL_FILE,
            &["friends", "colours"],
            Value::Table(Table::from_iter(
                windows::FRIEND_COLOURS.map(|(state, colour)| (state.to_owned(), Value::Integer(colour))),
            )),
        )?;
    }
    if registry.contains_key(CLOAK_SHOP) {
        for (engine, id) in CLOAK_PATTERN_IDS {
            put(
                package,
                CLOAK_SHOP,
                REPORT_FILE,
                &["wkc", "windows", CLOAK_SHOP, "ids", engine],
                Value::String(id.into()),
            )?;
        }
    }
    if registry.contains_key(PLAYER_MENU) {
        put(
            package,
            PLAYER_MENU,
            SOCIAL_FILE,
            &["menu", "close_gaps"],
            Value::Boolean(true),
        )?;
    }
    if registry.contains_key(PARTY_BOARD) {
        put(
            package,
            PARTY_BOARD,
            NPC_NAMES_FILE,
            &["nqp", "board", "class_icon_trim"],
            Value::Integer(CLASS_ICON_TRIM),
        )?;
    }
    if registry.contains_key(REPORT_CHECK) {
        // Q-2519: the votes line the engine writes, where the pin has it; else only the selected report's votes.
        let text = windows::report_votes_text_declared();
        put(
            package,
            REPORT_CHECK,
            REPORT_FILE,
            &["wkc", "report", "votes"],
            Value::String(if text { "text" } else { "selected" }.into()),
        )?;
        if text {
            put(
                package,
                REPORT_CHECK,
                REPORT_FILE,
                &["wkc", "report", "votes_text"],
                Value::String(format!("ko.text.{REPORT_VOTES_TEXT}")),
            )?;
        }
    }
    for window in NPC_NAMED {
        if registry.contains_key(window) {
            put(
                package,
                window,
                NPC_NAMES_FILE,
                &["nqp", "npc_names", window],
                Value::String(NPC_NAME.into()),
            )?;
        }
    }
    if registry.contains_key(QUEST_TRACKER) && tracker_pages_declared() {
        keys.extend(prepare_tracker(package)?);
    }
    if windows::model_area_declared() {
        let present: Vec<&'static str> = FAMILIAR_PAGES
            .into_iter()
            .filter(|window| registry.contains_key(*window))
            .collect();
        keys.extend(prepare_model_area(
            package,
            &present,
            familiar_preview_declared(),
        )?);
    }
    if registry.contains_key(FRIENDS) && friend_count_declared() {
        keys.extend(prepare_friend_count(package)?);
    }
    // MAP-410A (IWN-058, Q-2596): the sectioned tooltip's table and its rows' places.
    if registry.contains_key(tooltip::ITEM_INFO) && tooltip::sections_declared() {
        keys.extend(prepare_sections(package)?);
    }
    // IWN-083A (MAP-416, Q-2597): the later trade window's list of what the partner put in, where its layout has it.
    if registry.contains_key(TRADE)
        && trade_log_declared()
        && let Some(id) = crate::layout::window_column(TRADE)
            .and_then(|column| base_layout_at(index, package, tables, 1, column))
        && let Some(asset) = package.peek(&id)
        && layout::read(&asset.bytes)?.root.find_child(TRADE_LOG.0).is_some()
    {
        keys.extend(prepare_trade_log(package)?);
    }
    // MAP-601 (Q-2586): the symbol files are named as the later preview window names them.
    if registry.contains_key(SYMBOL_PREVIEW)
        && let Some(id) = later_column(SYMBOL_PREVIEW)
            .or_else(|| crate::layout::window_column(SYMBOL_PREVIEW))
            .and_then(|column| base_layout_at(index, package, tables, 1, column))
        && let Some(asset) = package.peek(&id)
    {
        let root = layout::read(&asset.bytes)?.root;
        keys.extend(prepare_symbol_files(package, &root)?);
    }
    Ok(keys)
}

/// MAP-601 (Q-2586): the symbol preview window, whose texts name the files the player saves the symbol as.
const SYMBOL_PREVIEW: &str = "symbol_preview";
const SYMBOL_SOURCES: [&str; 3] = ["clans", "symbol", "sources"];

/// MAP-601 (Q-2586): `clans.symbol.sources` with each file the later window's text names, put back where the window
/// keeps the look's layout.
fn prepare_symbol_files(package: &mut Package, root: &LayoutNode) -> FormatResult<Vec<LaterKey>> {
    let Some(asset) = package.peek(SOCIAL_FILE) else {
        return Ok(Vec::new());
    };
    let doc: Table = toml::from_slice(&asset.bytes)?;
    let Some(sources) = doc
        .get("clans")
        .and_then(|clans| clans.get("symbol"))
        .and_then(|symbol| symbol.get("sources"))
    else {
        return Ok(Vec::new());
    };
    let Some(named) = crate::server::clans::symbol_sources_from(sources, root) else {
        return Ok(Vec::new());
    };
    let Some(before) = set_key(package, SOCIAL_FILE, &SYMBOL_SOURCES, named)? else {
        return Ok(Vec::new());
    };
    Ok(vec![LaterKey {
        window: SYMBOL_PREVIEW,
        file: SOCIAL_FILE,
        path: SYMBOL_SOURCES.iter().map(|part| (*part).to_owned()).collect(),
        before,
        with: Vec::new(),
    }])
}

/// CSC-110A (Q-2424): the later friends page's count, written by the engine into its emptied `str_num`; the key in
/// the social file and its string, `{count} / {max}`.
const FRIEND_COUNT_KEY: [&str; 2] = ["friends", "count_text"];
const FRIEND_COUNT_STRING: (&str, &str) = ("ko.social.friend_count", "{count} / {max}");

/// Whether the pinned engine writes the friends page's count (CSC-110A's `friends.count_text`).
fn friend_count_declared() -> bool {
    cs_profile::engine::profile_schema().is_ok_and(|schema| schema.entry("friends.count_text").is_some())
}

/// CSC-110A (Q-2424): `friends.count_text` names the count's string, which is added as a line of the strings file;
/// the key comes out again where the friends page keeps the look's layout, and the unnamed string is harmless. Only a
/// later base's run comes here, so the older lines have neither.
fn prepare_friend_count(package: &mut Package) -> FormatResult<Vec<LaterKey>> {
    let (id, text) = FRIEND_COUNT_STRING;
    if package.peek(SOCIAL_FILE).is_none() {
        return Ok(Vec::new());
    }
    append_string(package, STRINGS, id, text)?;
    let mut keys = Vec::new();
    if put_key(package, SOCIAL_FILE, &FRIEND_COUNT_KEY, Value::String(id.into()))? {
        keys.push(LaterKey {
            window: FRIENDS,
            file: SOCIAL_FILE,
            path: FRIEND_COUNT_KEY.iter().map(|part| (*part).to_owned()).collect(),
            before: None,
            with: Vec::new(),
        });
    }
    Ok(keys)
}

/// MAP-410A (IWN-058, Q-2596): `tooltip.sections`, and the tooltip's rows in their header controls and sections; both
/// are put back where the item tooltip keeps the look's layout.
fn prepare_sections(package: &mut Package) -> FormatResult<Vec<LaterKey>> {
    let Some(asset) = package.peek(tooltip::FILE) else {
        return Ok(Vec::new());
    };
    let doc: Table = toml::from_slice(&asset.bytes)?;
    let Some(lines) = doc.get("lines").and_then(Value::as_array) else {
        return Ok(Vec::new());
    };
    let lines = tooltip::sectioned_lines(lines)?;
    let mut keys = Vec::new();
    for (path, value) in [
        (["sections"], tooltip::sections()),
        (["lines"], Value::Array(lines)),
    ] {
        if let Some(before) = set_key(package, tooltip::FILE, &path, value)? {
            keys.push(LaterKey {
                window: tooltip::ITEM_INFO,
                file: tooltip::FILE,
                path: path.iter().map(|part| (*part).to_owned()).collect(),
                before,
                with: Vec::new(),
            });
        }
    }
    Ok(keys)
}

/// MAP-410A (Q-2598): the tooltip rule with its later part, its table by part taking the heading's colour from the
/// later file, and the durability line's string; the rule as it was, to put back. The string stays, as the strings
/// file is added to after this and isn't put back whole.
fn prepare_tooltip_rule(
    index: &ClientIndex,
    package: &mut Package,
    tables: (&UiTable, Option<&ko_formats::tbl::Table>),
) -> FormatResult<Option<Vec<Saved>>> {
    let Some(rule) = package.peek(tooltip::RULE) else {
        return Ok(None);
    };
    let before = vec![Saved {
        id: tooltip::RULE,
        kind: rule.kind,
        role: rule.role,
        bytes: rule.bytes.clone(),
    }];
    let (kind, role) = (rule.kind, rule.role);
    let chunk = String::from_utf8(rule.bytes.clone())?;
    let Some(id) = base_layout_at(index, package, tables, 1, tooltip::COLUMN) else {
        return Ok(None);
    };
    let Some(asset) = package.peek(&id) else {
        return Ok(None);
    };
    let heading = tooltip::heading_colour(&layout::read(&asset.bytes)?.root)?;
    let later = tooltip::later_rule(&chunk, heading)?;
    package.replace(ValidatedAsset::source(tooltip::RULE, kind, role, later)?)?;
    let (key, text) = tooltip::DURABILITY;
    append_string(package, STRINGS, key, text)?;
    Ok(Some(before))
}

/// IWN-083A (Q-2597): the trade window, its list of the partner's items, and the list's string.
const TRADE: &str = "trade";
const TRADE_LOG: (&str, &str) = ("list_iteminfo", "ko.trade.registered");
const TRADE_LOG_TEXT: &str = "{item} registered";
const TRADE_LOG_KEY: [&str; 2] = ["trade", "log"];

/// Whether the pinned engine writes the trade window's list of the partner's items (IWN-083A's `iwn.trade.log`).
fn trade_log_declared() -> bool {
    cs_profile::engine::profile_schema().is_ok_and(|schema| schema.entry("iwn.trade.log").is_some())
}

/// IWN-083A (MAP-416, Q-2597): `iwn.trade.log` names the list and its string, which is added as a line of the
/// strings file; the key comes out again where the trade window keeps the look's layout, which has no such list.
fn prepare_trade_log(package: &mut Package) -> FormatResult<Vec<LaterKey>> {
    let (list, id) = TRADE_LOG;
    if package.peek(CELLS_FILE).is_none() {
        return Ok(Vec::new());
    }
    append_string(package, STRINGS, id, TRADE_LOG_TEXT)?;
    let value = Value::Table(Table::from_iter([
        ("list".to_owned(), Value::String(list.into())),
        ("text".to_owned(), Value::String(id.into())),
    ]));
    let mut keys = Vec::new();
    if put_key(package, CELLS_FILE, &TRADE_LOG_KEY, value)? {
        keys.push(LaterKey {
            window: TRADE,
            file: CELLS_FILE,
            path: TRADE_LOG_KEY.iter().map(|part| (*part).to_owned()).collect(),
            before: None,
            with: Vec::new(),
        });
    }
    Ok(keys)
}

/// Adds `id` = `text` as a line at the end of the strings file `file`, unless the file is missing or has `id`: the
/// file is not written anew, so its inline declarations stay inline and lines added after this one stay top-level.
fn append_string(package: &mut Package, file: &str, id: &str, text: &str) -> FormatResult<()> {
    let Some(asset) = package.peek(file) else {
        return Ok(());
    };
    let (kind, role) = (asset.kind, asset.role);
    if toml::from_slice::<Table>(&asset.bytes)?.contains_key(id) {
        return Ok(());
    }
    let mut source = String::from_utf8(asset.bytes.clone())?;
    if !source.is_empty() && !source.ends_with('\n') {
        source.push('\n');
    }
    source.push_str(&format!(
        "{} = {}\n",
        Value::String(id.to_owned()),
        Value::String(text.to_owned())
    ));
    package.replace(ValidatedAsset::source(file, kind, role, source)?)
}

/// FAM-032A (Q-2416): the familiar pages whose model stands in their area in the later layouts, and their file.
const FAMILIAR_PAGES: [&str; 2] = ["familiar_state", "familiar_items"];
const COMPANIONS_FILE: &str = "profile/ui/companions.toml";

/// Whether the pinned engine gives the familiar pages' model a view of their own (FAM-032A's `fam.preview`).
fn familiar_preview_declared() -> bool {
    cs_profile::engine::profile_schema().is_ok_and(|schema| schema.entry("fam.preview").is_some())
}

/// FAM-032A (Q-2567): the later familiar pages' model view, with a white light at the viewer's left and the world's
/// support light kept on.
fn familiar_preview() -> Value {
    let float = |value: f64| Value::Float(value);
    let light = Table::from_iter([
        (
            "position".to_owned(),
            Value::Array(vec![float(-2.0), float(0.0), float(5.0)]),
        ),
        ("by_height".to_owned(), float(2.0)),
        ("colour".to_owned(), Value::Integer(0xFFFF_FFFF)),
        ("attenuation".to_owned(), float(0.3)),
        ("range".to_owned(), float(100.0)),
        ("support".to_owned(), Value::Boolean(true)),
    ]);
    Value::Table(Table::from_iter([
        ("fit".to_owned(), float(1.25)),
        ("fit_form".to_owned(), float(1.25)),
        ("pitch".to_owned(), float(11.31)),
        ("turn".to_owned(), float(0.0)),
        ("filter".to_owned(), Value::String("point".into())),
        ("light".to_owned(), Value::Table(light)),
    ]))
}

/// FAM-032A (Q-2416): each later familiar page's model area, and no picture for the familiar; each key comes out
/// again, with the look's value back, where the page keeps the look's layout. With `preview` (Q-2567), the pages'
/// model view too, one key for them all, taken out only where every page keeps the look's.
fn prepare_model_area(
    package: &mut Package,
    windows: &[&'static str],
    preview: bool,
) -> FormatResult<Vec<LaterKey>> {
    let mut keys = Vec::new();
    if let Some((&first, rest)) = windows.split_first()
        && preview
        && put_key(package, COMPANIONS_FILE, &["fam", "preview"], familiar_preview())?
    {
        keys.push(LaterKey {
            window: first,
            file: COMPANIONS_FILE,
            path: vec!["fam".into(), "preview".into()],
            before: None,
            with: rest.to_vec(),
        });
    }
    for &window in windows {
        let area = ["fam", "model_area", window];
        if put_key(
            package,
            COMPANIONS_FILE,
            &area,
            Value::String(windows::MODEL_AREA.into()),
        )? {
            keys.push(LaterKey {
                window,
                file: COMPANIONS_FILE,
                path: area.iter().map(|part| (*part).to_owned()).collect(),
                before: None,
                with: Vec::new(),
            });
        }
        let picture = ["fam", "windows", window, "ids", "img_familiar"];
        if let Some(before) = set_key(package, COMPANIONS_FILE, &picture, Value::String(String::new()))? {
            keys.push(LaterKey {
                window,
                file: COMPANIONS_FILE,
                path: picture.iter().map(|part| (*part).to_owned()).collect(),
                before,
                with: Vec::new(),
            });
        }
    }
    Ok(keys)
}

/// NQP-049A (Q-2545): the later tracker's controls and values, replacing the look's; each key comes out again, with
/// the look's value back, where the tracker keeps the look's layout.
fn prepare_tracker(package: &mut Package) -> FormatResult<Vec<LaterKey>> {
    let ids = TRACKER_IDS.map(|(engine, id)| {
        (
            vec!["nqp", "windows", QUEST_TRACKER, "ids", engine],
            Value::String(id.into()),
        )
    });
    let values = tracker_values().map(|(name, value)| (vec!["nqp", "tracker", name], value));
    let mut keys = Vec::new();
    for (path, value) in ids.into_iter().chain(values) {
        if let Some(before) = set_key(package, NPC_NAMES_FILE, &path, value)? {
            keys.push(LaterKey {
                window: QUEST_TRACKER,
                file: NPC_NAMES_FILE,
                path: path.iter().map(|part| (*part).to_owned()).collect(),
                before,
                with: Vec::new(),
            });
        }
    }
    Ok(keys)
}

/// Q-2433: the target bar, which draws 2613's frames from column 283 (HUD-052A).
const TARGET_BAR: &str = "target_bar";
/// The client table whose fifth column gives a monster template its frame (`version::TARGET_FRAME`), and the table it
/// becomes.
const MONSTERS: &str = "data/mob_us.tbl";
const TARGET_FRAMES_FILE: &str = "tables/target_frames.toml";
/// `hud.target.frame` for 2613's target bar (MAP-198F, Q-2433): its twelve frames, by what is selected, and its three
/// bars ([`windows::TARGET_BARS`]).
const TARGET_FRAME: &str = r#"
frames = ["frame_0", "frame_1", "frame_2", "frame_3", "frame_4", "frame_5", "frame_6", "frame_7", "frame_8", "frame_9",
    "frame_10", "frame_11"]
object = 3
npc = 3
monster = 0
unranked = 4
king = 11
players = [
    { marks = [20, 30], frame = 10 },
    { marks = [21, 31], frame = 9 },
    { marks = [22, 32], frame = 8 },
    { marks = [23, 33], frame = 7 },
    { marks = [24, 34], frame = 6 },
]
mark = "mark_pos"
bars = [
    { frames = [2], for = ["monster"], bar = "base_mon_hp_level_long/grpg_level_0" },
    { for = ["monster"], bar = "base_mon_hp_level/grpg_level_0" },
    { bar = "base_player_hp_state/state_0" },
]
cover = "base_cover"
cover_for = ["npc", "player", "object"]
"#;

/// Q-2518 (HUD-052A): the nation emblems drawn in the frame's mark square, by nation: 2613's own pictures.
const NATION_MARKS: [(i64, &str); 2] = [(1, "symbol_us/s_0_1_0.dxt"), (2, "symbol_us/s_0_2_0.dxt")];
/// Q-2514 (HUD-056): the rate at which a target bar's trail follows its value.
const TRAIL_RATE: (&str, f64) = ("trail_rate", 40.0);

/// Whether the pinned engine's `hud.target.frame` takes `nation_marks`.
fn nation_marks_declared(frame: &Table) -> FormatResult<bool> {
    let schema = cs_profile::engine::profile_schema()?;
    let Some(entry) = schema.entry("hud.target.frame") else {
        return Ok(false);
    };
    let mut probe = frame.clone();
    probe.insert(
        "nation_marks".into(),
        Value::Array(vec![Value::Table(Table::from_iter([
            ("nation".to_owned(), Value::Integer(1)),
            ("texture".to_owned(), Value::String("symbol_us/probe.ktx2".into())),
        ]))]),
    );
    Ok(entry.ty.from_toml(&Value::Table(probe)).is_ok())
}

/// The monster templates the client's table gives a frame (its fifth column, where it isn't 0), as `target_frames`
/// rows.
fn monster_frames(frames: &BTreeMap<u32, i64>) -> Vec<Value> {
    frames
        .iter()
        .filter(|(_, frame)| **frame != 0)
        .map(|(template, frame)| {
            Value::Table(Table::from_iter([
                ("template".to_owned(), Value::Integer(i64::from(*template))),
                ("frame".to_owned(), Value::Integer(*frame)),
            ]))
        })
        .collect()
}

/// Q-2433: the target bar's frames in the HUD profile and the monsters' frames as the table `target_frames`, which
/// [`restore_target_bar`] takes out again; whether they went in.
fn prepare_target_bar(
    frames: Option<&BTreeMap<u32, i64>>,
    marks: &[(i64, Option<AssetId>)],
    package: &mut Package,
) -> FormatResult<bool> {
    if package.peek(CHAT_FILE).is_none() || package.peek(TARGET_FRAMES_FILE).is_some() {
        return Ok(false);
    }
    let Some(frames) = frames else {
        return Ok(false);
    };
    let rows = monster_frames(frames);
    let mut frame: Table = toml::from_str(TARGET_FRAME)?;
    // Q-2518: the nation emblems in the mark's square, where the pin takes them and the package has both pictures.
    let marks: Vec<Value> = marks
        .iter()
        .filter_map(|(nation, id)| {
            let id = id.as_ref()?;
            package.peek(id.as_str())?;
            Some(Value::Table(Table::from_iter([
                ("nation".to_owned(), Value::Integer(*nation)),
                ("texture".to_owned(), Value::String(id.as_str().to_owned())),
            ])))
        })
        .collect();
    if marks.len() == NATION_MARKS.len() && nation_marks_declared(&frame)? {
        frame.insert("nation_marks".into(), Value::Array(marks));
    }
    let trail = windows::target_trail_declared();
    edit_hud(package, |hud| {
        let mut hud = hud.clone();
        let target = table_at_mut(&mut hud, &["target"]);
        target.insert("frame".into(), Value::Table(frame));
        // Q-2514 (HUD-056): the trail's rate, with the trail kept.
        if trail {
            target.insert(TRAIL_RATE.0.into(), Value::Float(TRAIL_RATE.1));
        }
        hud
    })?;
    let table = Table::from_iter([("row".to_owned(), Value::Array(rows))]);
    package.add(vec![ValidatedAsset::toml(
        TARGET_FRAMES_FILE,
        cs_pack_core::AssetKind::Table,
        cs_pack_core::Role::Client,
        &table,
    )?])?;
    Ok(true)
}

/// Takes out what [`prepare_target_bar`] put in: `hud.target.frame` alone, since later steps edit the same file, and
/// `target_frames`.
fn restore_target_bar(package: &mut Package) -> FormatResult<()> {
    package.remove(TARGET_FRAMES_FILE);
    edit_hud(package, |hud| {
        let mut hud = hud.clone();
        if let Some(target) = hud.get_mut("target").and_then(Value::as_table_mut) {
            target.remove("frame");
            target.remove(TRAIL_RATE.0);
        }
        hud
    })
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

/// The client's key of the layout at `column` of `nation`'s row, as [`base_layout_at`] finds it.
fn layout_key_at(
    index: &ClientIndex,
    (table, raw): (&UiTable, Option<&ko_formats::tbl::Table>),
    nation: u32,
    column: usize,
) -> Option<String> {
    let path = if column <= ko_formats::tables::uis::COLUMN_COUNT {
        table
            .rows
            .iter()
            .find(|row| row.nation == nation)?
            .path(column)?
            .to_owned()
    } else {
        let cell = raw?.rows.get(&nation)?.get(column - 1)?.string_bytes()?;
        ko_formats::text::decode_cp949(cell).ok()?.into_owned()
    };
    if path.is_empty() {
        return None;
    }
    index.lookup(&path).map(|file| file.key().to_owned())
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
            replaced_by(choices, window).is_none()
                && !matches!(choices.get(**window), Some(Choice::Base { .. }))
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

/// Q-2445: when every width takes one layout, the world map is that one window, centred as MAP-210 places it, and
/// its width variants' entries go.
fn collapse_variants(registry: &mut Table) {
    let Some(entry) = registry.get_mut(WORLD_MAP).and_then(Value::as_table_mut) else {
        return;
    };
    let layouts: BTreeSet<&str> = entry
        .get("place")
        .and_then(|place| place.get("by_width"))
        .and_then(Value::as_array)
        .into_iter()
        .flatten()
        .filter_map(|variant| variant.get("layout").and_then(Value::as_str))
        .collect();
    if layouts.len() != 1 {
        return;
    }
    entry.insert("place".into(), Value::String("centre".into()));
    for (variant, _) in VARIANTS {
        registry.remove(*variant);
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
/// The items' strings, which the basket's go in.
const ITEM_STRINGS: &str = "strings/en/items.toml";

/// Q-2459: the settings file, the helper's window in it, the familiar page the looting page follows and its title,
/// the controls 2613's page has not, and the sliders bound to settings.
const SETTINGS_FILE: &str = "profile/ui/settings.toml";
const HELPER: &str = "helper";
const PET_PAGE: &str = "group_option_pet";
const LOOTING_TITLE: u32 = 7357;
const OPTIONS_ABSENT: [&str; 2] = [
    "group_option_grapic/btn_state_shadow",
    "group_option_sound/btn_state_duplication",
];

/// Q-2459: the sliders and value of 2613's options page, each bound to a setting; the frame-rate slider where the
/// engine takes `max_none` (SET-053).
fn options_controls() -> Vec<Value> {
    options_controls_with(windows::frame_slider_declared())
}

fn options_controls_with(frame: bool) -> Vec<Value> {
    let row = |pairs: &[(&str, Value)]| {
        Value::Table(
            pairs
                .iter()
                .map(|(key, value)| ((*key).to_owned(), value.clone()))
                .collect(),
        )
    };
    let s = |text: &str| Value::String(text.to_owned());
    let range = |low: i64, high: i64| Value::Array(vec![Value::Integer(low), Value::Integer(high)]);
    let volume = |control: &str, setting: &str| {
        row(&[
            ("kind", s("slider")),
            ("control", s(control)),
            ("setting", s(setting)),
            ("positions", range(0, 100)),
            ("scale", Value::Float(0.01)),
        ])
    };
    let frame_slider = row(&[
        ("kind", s("slider")),
        (
            "control",
            s(&format!(
                "{}/{}",
                windows::FRAME_SLIDER.0,
                windows::FRAME_SLIDER.1
            )),
        ),
        ("setting", s("video.frame_cap")),
        ("positions", range(30, 120)),
        ("max_none", Value::Boolean(true)),
    ]);
    let mut controls = vec![
        volume("group_option_sound/btn_state_bgm_vol", "audio.music_volume"),
        volume(
            "group_option_sound/btn_state_effectsound_vol",
            "audio.effects_volume",
        ),
        row(&[
            ("kind", s("slider")),
            ("control", s("group_option_game/scroll_scale_rate")),
            ("setting", s("ui.scale")),
            ("positions", range(0, 8)),
            ("offset", Value::Integer(1)),
            ("scale", Value::Float(0.25)),
        ]),
        row(&[
            ("kind", s("value")),
            ("control", s("group_option_game/txt_ScaleRate")),
            ("setting", s("ui.scale")),
            ("format", s("ko.settings.number")),
        ]),
    ];
    if frame {
        controls.push(frame_slider);
    }
    controls
}

/// Q-2459: [`prepare_options`]'s change to the helper's settings window; `false` (nothing changed) without a familiar
/// page.
fn edit_options(window: &mut Table) -> FormatResult<bool> {
    let pages = window
        .get_mut("pages")
        .and_then(Value::as_array_mut)
        .ok_or("the helper's settings pages")?;
    let Some(mut looting) = pages
        .iter()
        .find(|page| page.get("group").and_then(Value::as_str) == Some(PET_PAGE))
        .cloned()
    else {
        return Ok(false);
    };
    let entry = i64::try_from(pages.len())?;
    let page = looting.as_table_mut().ok_or("a settings page")?;
    page.insert("id".into(), Value::String("looting".into()));
    page.insert("group".into(), Value::String(windows::LOOTING.into()));
    page.insert("title".into(), Value::String(format!("ko.text.{LOOTING_TITLE}")));
    if let Some(selector) = page.get_mut("selector").and_then(Value::as_table_mut) {
        selector.insert("entry".into(), Value::Integer(entry));
    }
    pages.push(looting);
    let controls = window
        .get_mut("controls")
        .and_then(Value::as_array_mut)
        .ok_or("the helper's settings controls")?;
    controls.retain(|row| {
        !row.get("control")
            .and_then(Value::as_str)
            .is_some_and(|control| OPTIONS_ABSENT.contains(&control))
    });
    for row in controls.iter_mut().filter_map(Value::as_table_mut) {
        for key in ["control", "commit"] {
            let moved = row.get(key).and_then(Value::as_str).and_then(|path| {
                let id = path.strip_prefix(PET_PAGE)?.strip_prefix('/')?;
                windows::LOOTING_CONTROLS
                    .contains(&id)
                    .then(|| format!("{}/{id}", windows::LOOTING))
            });
            if let Some(moved) = moved {
                row.insert(key.into(), Value::String(moved));
            }
        }
    }
    controls.extend(options_controls());
    Ok(true)
}

/// Q-2459: the helper's settings window for 2613's options page: a fifth page, the looting page, after the
/// familiar's, which holds its loot count and money under their own names; the controls the page has not go, and its
/// sliders are bound. The file as it was, to put back if the helper keeps the look's.
fn prepare_options(package: &mut Package) -> FormatResult<Option<Vec<Saved>>> {
    let Some(file) = package.peek(SETTINGS_FILE) else {
        return Ok(None);
    };
    let before = vec![Saved {
        id: SETTINGS_FILE,
        kind: file.kind,
        role: file.role,
        bytes: file.bytes.clone(),
    }];
    let (kind, role) = (file.kind, file.role);
    let mut doc: Table = toml::from_slice(&file.bytes)?;
    let Some(window) = doc
        .get_mut("window")
        .and_then(Value::as_array_mut)
        .into_iter()
        .flatten()
        .filter_map(Value::as_table_mut)
        .find(|window| window.get("name").and_then(Value::as_str) == Some(HELPER))
    else {
        return Ok(None);
    };
    if !edit_options(window)? {
        return Ok(None);
    }
    package.replace(ValidatedAsset::toml(SETTINGS_FILE, kind, role, &doc)?)?;
    Ok(Some(before))
}

/// Q-2458: the later mall's controls in the profile; the file as it was, to put back if the mall keeps the look's.
/// Q-2504: the inn menu, its menu row in the NPC menus table, and the seal's row there with the later layout: the
/// button, its caption and the seal's action (IXC-040), which the profile turns on (MAP-862).
const INN: &str = "npc_menu_inn";
const MENUS_FILE: &str = "tables/npc_menus.toml";
const INN_SEAL: [(&str, &str); 3] = [
    ("control", "btn_chr_seal"),
    ("label_control", "Text_chr_seal"),
    ("action", "char_seal"),
];
const SEAL_FILE: &str = "profile/item_extras.toml";

/// The inn's seal row and the seal turned on. Returns the files as they were, to be put back.
fn prepare_inn(package: &mut Package) -> FormatResult<Option<Vec<Saved>>> {
    let (Some(menus), Some(seal)) = (package.peek(MENUS_FILE), package.peek(SEAL_FILE)) else {
        return Ok(None);
    };
    let before: Vec<Saved> = [(MENUS_FILE, menus), (SEAL_FILE, seal)]
        .into_iter()
        .map(|(id, asset)| Saved {
            id,
            kind: asset.kind,
            role: asset.role,
            bytes: asset.bytes.clone(),
        })
        .collect();
    let mut doc: Table = toml::from_slice(&menus.bytes)?;
    let Some(choices) = doc
        .get_mut("row")
        .and_then(Value::as_array_mut)
        .into_iter()
        .flatten()
        .find(|row| row.get("window").and_then(Value::as_str) == Some(INN))
        .and_then(|row| row.get_mut("choices"))
        .and_then(Value::as_array_mut)
    else {
        return Ok(None);
    };
    choices.push(Value::Table(
        INN_SEAL
            .iter()
            .map(|(key, value)| ((*key).to_owned(), Value::String((*value).to_owned())))
            .collect(),
    ));
    package.replace(ValidatedAsset::toml(
        MENUS_FILE,
        before[0].kind,
        before[0].role,
        &doc,
    )?)?;
    let mut extras: Table = toml::from_slice(&before[1].bytes)?;
    table_at_mut(&mut extras, &["char_seal"]).insert("enabled".into(), Value::Boolean(true));
    package.replace(ValidatedAsset::toml(
        SEAL_FILE,
        before[1].kind,
        before[1].role,
        &extras,
    )?)?;
    Ok(Some(before))
}

/// Q-2497: the cloak palette, and the profile file of its bindings, where its picture is named inside its group.
const PALETTE_WINDOW: &str = "cloak_palette";
const PALETTE_FILE: &str = "profile/wkc.toml";
/// Q-2497: the line for an all-black colour, which the shop refuses.
const BLACK_REFUSED: (&[&str], u32) = (&["wkc", "cloak", "black_refused"], 44692);

/// The palette's `img_palette` at its path in the later layout. Returns the file as it was, to be put back.
fn prepare_palette(package: &mut Package) -> FormatResult<Option<Vec<Saved>>> {
    let Some(file) = package.peek(PALETTE_FILE) else {
        return Ok(None);
    };
    let before = vec![Saved {
        id: PALETTE_FILE,
        kind: file.kind,
        role: file.role,
        bytes: file.bytes.clone(),
    }];
    let (kind, role) = (file.kind, file.role);
    let mut doc: Table = toml::from_slice(&file.bytes)?;
    table_at_mut(&mut doc, &["wkc", "windows", PALETTE_WINDOW, "ids"]).insert(
        windows::PALETTE.into(),
        Value::String(format!("{}/{}", windows::PALETTE_GROUP, windows::PALETTE)),
    );
    let (path, string) = BLACK_REFUSED;
    table_at_mut(&mut doc, &path[..path.len() - 1]).insert(
        path[path.len() - 1].into(),
        Value::String(format!("ko.text.{string}")),
    );
    package.replace(ValidatedAsset::toml(PALETTE_FILE, kind, role, &doc)?)?;
    Ok(Some(before))
}

fn prepare_mall(package: &mut Package) -> FormatResult<Option<Vec<Saved>>> {
    let Some(file) = package.peek(MALL_FILE) else {
        return Ok(None);
    };
    let before = vec![Saved {
        id: MALL_FILE,
        kind: file.kind,
        role: file.role,
        bytes: file.bytes.clone(),
    }];
    let (kind, role) = (file.kind, file.role);
    let mut doc: Table = toml::from_slice(&file.bytes)?;
    let mall = table_at_mut(&mut doc, &["mch", "windows", MALL]);
    for (key, value) in windows::mall_window() {
        match (mall.get_mut(&key), value) {
            (Some(Value::Table(old)), Value::Table(new)) => old.extend(new),
            (_, value) => {
                mall.insert(key, value);
            }
        }
    }
    package.replace(ValidatedAsset::toml(MALL_FILE, kind, role, &doc)?)?;
    Ok(Some(before))
}

/// The windows that draw a copy of another window's layout, and the tail of their copies' ids: the mall the shop's
/// (Q-2458), the stall's buyer the stall's (Q-2595).
const COPIES: [(&str, &str); 2] = [(MALL, MALL_COPY), (STALL_BUY, "_buy")];

/// The id of `window`'s copy of the layout `id`, if it draws a copy.
fn copy_of(window: &str, id: &str) -> Option<String> {
    let (_, tail) = COPIES.iter().find(|(own, _)| *own == window)?;
    Some(match id.strip_suffix(".cslayout") {
        Some(stem) => format!("{stem}{tail}.cslayout"),
        None => format!("{id}{tail}"),
    })
}

/// IWN-063A (Q-2413): with an engine that declares `iwn.shop.basket`, the later shop's basket in the profile, the
/// groups its bindings search, and its strings, each the text of the program text that gives it; the files as they were, to put back if the shop keeps
/// the look's.
fn prepare_basket(package: &mut Package) -> FormatResult<Option<Vec<Saved>>> {
    let declared =
        cs_profile::engine::profile_schema().is_ok_and(|schema| schema.entry("iwn.shop.basket").is_some());
    let (Some(shop), Some(items), Some(texts)) = (
        package.peek(SHOP_FILE),
        package.peek(ITEM_STRINGS),
        package.peek(STRINGS),
    ) else {
        return Ok(None);
    };
    if !declared {
        return Ok(None);
    }
    let saved = |id: &'static str, asset: &crate::asset::Asset| Saved {
        id,
        kind: asset.kind,
        role: asset.role,
        bytes: asset.bytes.clone(),
    };
    let before = vec![saved(SHOP_FILE, shop), saved(ITEM_STRINGS, items)];
    let texts: Table = toml::from_slice(&texts.bytes)?;
    let strings: Option<Vec<(&str, String)>> = windows::BASKET_STRINGS
        .iter()
        .map(|(key, id)| Some((*key, texts.get(&format!("ko.text.{id}"))?.as_str()?.to_owned())))
        .collect();
    let Some(strings) = strings else {
        return Ok(None);
    };
    let (kind, role) = (shop.kind, shop.role);
    let mut doc: Table = toml::from_slice(&shop.bytes)?;
    doc.entry("shop")
        .or_insert_with(|| Value::Table(Table::new()))
        .as_table_mut()
        .ok_or("`shop` is not a table")?
        .insert(
            "basket".into(),
            windows::shop_basket(windows::basket_counts_declared()),
        );
    // The shop's own controls are in both tabs: its bindings search the root, then each tab.
    let shop = table_at_mut(&mut doc, &["windows", SHOP]);
    shop.insert("search".into(), windows::shop_search());
    package.replace(ValidatedAsset::toml(SHOP_FILE, kind, role, &doc)?)?;
    for (key, text) in strings {
        set_string(package, ITEM_STRINGS, key, &text)?;
    }
    Ok(Some(before))
}
const SKILLS_SLOTS: i64 = 8;
/// Q-2444: the later file's tabs are nation 2's, buttons 13 to 24; nation 1's family trees, on 1 to 12, take those.
const SKILL_TREES_FILE: &str = "tables/skill_trees.toml";
const SKILL_TABS_MOVED: std::ops::RangeInclusive<i64> = 1..=12;
const SKILL_TAB_SHIFT: i64 = 12;
/// Q-2444: the later file's labels are nation 1's and show for both nations' families: nation 2's label names, by
/// family, and nation 1's. Any other picture `show` names is a banner, which the file has not.
const SKILL_LABELS: [(&str, &str); 4] = [
    ("img_blade_", "img_berserker_"),
    ("img_ranger_", "img_hunter_"),
    ("img_mage_", "img_sorcerer_"),
    ("img_cleric_", "img_shaman_"),
];

/// A `show` row's control as the later file has it: a family's label under nation 1's name, a control that is no
/// picture as it is, and `None` for a banner.
fn later_show_control(control: &str) -> Option<String> {
    for (from, to) in SKILL_LABELS {
        if let Some(rest) = control.strip_prefix(from) {
            return Some(format!("{to}{rest}"));
        }
        if control.starts_with(to) {
            return Some(control.to_owned());
        }
    }
    (!control.starts_with("img_")).then(|| control.to_owned())
}
/// The skill window's values for the later layout: `slots`, the ids of the slots past those the file names, as the
/// file names its first (`slot_<i>` the area `<i>`, `slot_name_<i>` the text `string_list_<i>`), and its entry's
/// blanks; nation 1's tabs left out, its trees on nation 2's, and `show` with the file's labels only (Q-2444).
/// Returns the files as they were, to be put back.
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
    for button in SKILL_TABS_MOVED {
        ids.remove(&format!("tab_{button}"));
    }
    // Q-2498: the required level line, which the tooltip rule writes once it names the line's control.
    let (control, text) = SKILL_LEVEL_LINE;
    ids.insert(control.into(), Value::String(text.into()));
    if let Some(rows) = window.get_mut("show").and_then(Value::as_array_mut) {
        for row in rows.iter_mut() {
            if let Some(controls) = row.get_mut("controls").and_then(Value::as_array_mut) {
                let later: Vec<Value> = controls
                    .iter()
                    .filter_map(Value::as_str)
                    .filter_map(later_show_control)
                    .map(Value::String)
                    .collect();
                *controls = later;
            }
        }
        rows.retain(|row| {
            row.get("controls")
                .and_then(Value::as_array)
                .is_some_and(|controls| !controls.is_empty())
        });
    }
    let mut saved = vec![before];
    if let Some(asset) = package.peek(TOOLTIP_RULE) {
        let source = String::from_utf8(asset.bytes.clone())?;
        let (kind, role) = (asset.kind, asset.role);
        saved.push(Saved {
            id: TOOLTIP_RULE,
            kind,
            role,
            bytes: asset.bytes.clone(),
        });
        package.replace(ValidatedAsset::source(
            TOOLTIP_RULE,
            kind,
            role,
            name_level_line(&source)?,
        )?)?;
    }
    if let Some(asset) = package.peek(SKILL_TREES_FILE) {
        saved.push(Saved {
            id: SKILL_TREES_FILE,
            kind: asset.kind,
            role: asset.role,
            bytes: asset.bytes.clone(),
        });
        let mut trees: Table = toml::from_slice(&asset.bytes)?;
        for row in trees
            .get_mut("row")
            .and_then(Value::as_array_mut)
            .into_iter()
            .flatten()
        {
            if let Some(Value::Integer(button)) = row.get_mut("button")
                && SKILL_TABS_MOVED.contains(button)
            {
                *button += SKILL_TAB_SHIFT;
            }
        }
        let last = saved.last().ok_or("pushed")?;
        let (kind, role) = (last.kind, last.role);
        package.replace(ValidatedAsset::toml(SKILL_TREES_FILE, kind, role, &trees)?)?;
    }
    package.replace(ValidatedAsset::toml(
        SKILLS_FILE,
        saved[0].kind,
        saved[0].role,
        &file,
    )?)?;
    Ok(Some(saved))
}

/// Q-2498: the later skill window's required level line, its tooltip control and the text it is bound to; the rule
/// that writes it, and the rule's line that names no control until the later step names this one.
const SKILL_LEVEL_LINE: (&str, &str) = ("tip_6", "string_skill_level");
const TOOLTIP_RULE: &str = "profile/rules/skill_tooltip.luau";
const NO_LEVEL_LINE: &str = "local LEVEL_LINE = nil";

/// The tooltip rule `source` with its level line named, refused unless the rule has exactly one line to name.
fn name_level_line(source: &str) -> Result<String, String> {
    if source.matches(NO_LEVEL_LINE).count() != 1 {
        return Err(format!(
            "the skill tooltip rule has no single `{NO_LEVEL_LINE}` (Q-2498)"
        ));
    }
    Ok(source.replace(
        NO_LEVEL_LINE,
        &format!("local LEVEL_LINE = \"{}\"", SKILL_LEVEL_LINE.0),
    ))
}

/// NQP-044A (Q-2409): the quest viewer, its profile file, and its later layout's sections: the requirements and the
/// rewards, each a heading and its groups of two entries. The third heading, the second kind of rewards and the
/// premium tags have no counterpart in CS and are left out.
const QUEST_VIEWER: &str = "quest_viewer";
const QUESTS_FILE: &str = "profile/ui/quests_party.toml";
const VIEWER_SECTIONS: [(&str, &str, [&str; 3]); 2] = [
    ("needs", "group_middle_0", ["group_0", "group_1", "group_2"]),
    (
        "rewards",
        "group_middle_1",
        ["requital_0", "requital_1", "requital_2"],
    ),
];
const VIEWER_PER_GROUP: i64 = 2;
/// The premium tags, which the later layout's premium labels would take (Q-2467), and their shades (Q-2409).
const VIEWER_TAGS: [&str; 8] = [
    "img_tag_1",
    "img_tag_2",
    "img_tag_3",
    "img_tag_4",
    "img_shade_1",
    "img_shade_2",
    "img_shade_3",
    "img_shade_4",
];
/// The quest viewer's controls the later layout leaves out: the heading the sections replace, and the premium tags
/// and their shades (Q-2409).
const VIEWER_BLANK: [&str; 9] = [
    "group_middle",
    "img_tag_1",
    "img_tag_2",
    "img_tag_3",
    "img_tag_4",
    "img_shade_1",
    "img_shade_2",
    "img_shade_3",
    "img_shade_4",
];

/// HLP-073A (Q-2411): the world map, its note kinds' file, and the later layout's kinds: each kind's number, its
/// button in the note editor, and its picture.
const WORLD_MAP: &str = "world_map";
const HELPER_FILE: &str = "profile/ui/helper.toml";
const NOTE_EDITOR: (&str, &str) = ("grp_note_edit", "Group_NoteEdit");
const NOTE_KINDS: [(i64, &str, &str); 10] = [
    (0, "btn_memo", "ui/mark_memo.dxt"),
    (3, "btn_knight", "ui/mark_knight00.dxt"),
    (5, "btn_mob2", "ui/mark_mob02.dxt"),
    (6, "btn_mob3", "ui/mark_mob03.dxt"),
    (10, "btn_knight3", "ui/mark_knight03.dxt"),
    (13, "btn_flag3", "ui/mark_flag03.dxt"),
    (15, "btn_dead", "ui/mark_death.dxt"),
    (17, "btn_el", "ui/mark_elmo.dxt"),
    (18, "btn_ka", "ui/mark_karu.dxt"),
    (19, "btn_none", "ui/mark_none.dxt"),
];
const NOTE_KIND_SIZE: i64 = 32;
/// The kind panel and its button, and the finder's rows past its twelve.
const WORLD_MAP_BLANK: [&str; 22] = [
    "grp_kind",
    "grp_note_edit/btn_kind",
    "grp_finder/txt_find_12",
    "grp_finder/txt_find_13",
    "grp_finder/txt_find_14",
    "grp_finder/txt_find_15",
    "grp_finder/txt_find_16",
    "grp_finder/txt_find_17",
    "grp_finder/txt_find_18",
    "grp_finder/txt_find_19",
    "grp_finder/txt_find_20",
    "grp_finder/txt_find_21",
    "grp_finder/txt_find_22",
    "grp_finder/txt_find_23",
    "grp_finder/txt_find_24",
    "grp_finder/txt_find_25",
    "grp_finder/txt_find_26",
    "grp_finder/txt_find_27",
    "grp_finder/txt_find_28",
    "grp_finder/txt_find_29",
    "grp_finder/txt_find_30",
    "grp_finder/txt_find_31",
];

/// The note editor's kind buttons, as the later layout has them.
fn world_map_names() -> Vec<String> {
    NOTE_KINDS
        .iter()
        .map(|(_, button, _)| format!("{}/{button}", NOTE_EDITOR.1))
        .collect()
}

/// The world map's note kinds for the later layout, each its button in the editor; `None` (nothing changed) when a
/// picture is not in the package. Returns the file as it was, to be put back.
fn prepare_world_map(index: &ClientIndex, package: &mut Package) -> FormatResult<Option<Vec<Saved>>> {
    let mut kinds = Vec::new();
    for (kind, button, picture) in NOTE_KINDS {
        let Some(image) =
            crate::texture::source_asset_id(index, picture)?.filter(|id| package.asset(id).is_some())
        else {
            return Ok(None);
        };
        let mut row = Table::new();
        row.insert("kind".into(), Value::Integer(kind));
        row.insert("image".into(), Value::String(image.to_string()));
        row.insert("size".into(), Value::Integer(NOTE_KIND_SIZE));
        row.insert(
            "button".into(),
            Value::String(format!("{}/{button}", NOTE_EDITOR.0)),
        );
        kinds.push(Value::Table(row));
    }
    let Some(asset) = package.peek(HELPER_FILE) else {
        return Ok(None);
    };
    let before = Saved {
        id: HELPER_FILE,
        kind: asset.kind,
        role: asset.role,
        bytes: asset.bytes.clone(),
    };
    let mut file: Table = toml::from_slice(&asset.bytes)?;
    let Some(map) = ["hlp", WORLD_MAP]
        .iter()
        .try_fold(&mut file, |table, key| table.get_mut(*key)?.as_table_mut())
    else {
        return Ok(None);
    };
    map.insert("note_kinds".into(), Value::Array(kinds));
    package.replace(ValidatedAsset::toml(
        HELPER_FILE,
        before.kind,
        before.role,
        &file,
    )?)?;
    Ok(Some(vec![before]))
}

/// The quest viewer's sections' headings and groups.
fn quest_viewer_names() -> Vec<String> {
    VIEWER_SECTIONS
        .iter()
        .flat_map(|(_, heading, groups)| std::iter::once(*heading).chain(groups.iter().copied()))
        .map(str::to_owned)
        .collect()
}

/// The quest viewer's `nqp.viewer.sections` for the later layout. Returns the file as it was, to be put back.
fn prepare_quest_viewer(package: &mut Package) -> FormatResult<Option<Vec<Saved>>> {
    let Some(asset) = package.peek(QUESTS_FILE) else {
        return Ok(None);
    };
    let before = Saved {
        id: QUESTS_FILE,
        kind: asset.kind,
        role: asset.role,
        bytes: asset.bytes.clone(),
    };
    let mut file: Table = toml::from_slice(&asset.bytes)?;
    let Some(nqp) = file.get_mut("nqp").and_then(Value::as_table_mut) else {
        return Ok(None);
    };
    let viewer = nqp
        .entry("viewer")
        .or_insert_with(|| Value::Table(Table::new()))
        .as_table_mut()
        .ok_or("the quest viewer's values")?;
    let mut sections = Table::new();
    for (name, heading, groups) in VIEWER_SECTIONS {
        let mut section = Table::new();
        section.insert("heading".into(), Value::String(heading.into()));
        section.insert(
            "groups".into(),
            Value::Array(
                groups
                    .iter()
                    .map(|group| Value::String((*group).into()))
                    .collect(),
            ),
        );
        section.insert("per_group".into(), Value::Integer(VIEWER_PER_GROUP));
        sections.insert(name.into(), Value::Table(section));
    }
    viewer.insert("sections".into(), Value::Table(sections));
    // Q-2467: the premium tags and their shades are "", so that the tags' group, six labels CS has no use for, goes
    // with all of them.
    let ids = nqp
        .entry("windows")
        .or_insert_with(|| Value::Table(Table::new()))
        .as_table_mut()
        .and_then(|windows| {
            windows
                .entry(QUEST_VIEWER)
                .or_insert_with(|| Value::Table(Table::new()))
                .as_table_mut()
        })
        .and_then(|window| {
            window
                .entry("ids")
                .or_insert_with(|| Value::Table(Table::new()))
                .as_table_mut()
        })
        .ok_or("the quest viewer's ids")?;
    for tag in VIEWER_TAGS {
        ids.insert(tag.into(), Value::String(String::new()));
    }
    package.replace(ValidatedAsset::toml(
        QUESTS_FILE,
        before.kind,
        before.role,
        &file,
    )?)?;
    Ok(Some(vec![before]))
}

/// Q-2427: the character seal's fourth slot, which only the later layout has; an `ids` value makes the binding
/// required, so it is written for that layout only.
const CHAR_SEAL: &str = "char_seal";
const ITEM_EXTRAS_FILE: &str = "profile/ui/item_extras.toml";
const CHAR_SEAL_IDS: [(&str, &str); 1] = [("btn_slot_3", "btn_4")];

/// The character seal's `ids` for the later layout. Returns the file as it was, to be put back.
fn prepare_char_seal(package: &mut Package) -> FormatResult<Option<Vec<Saved>>> {
    let Some(asset) = package.peek(ITEM_EXTRAS_FILE) else {
        return Ok(None);
    };
    let before = Saved {
        id: ITEM_EXTRAS_FILE,
        kind: asset.kind,
        role: asset.role,
        bytes: asset.bytes.clone(),
    };
    let mut file: Table = toml::from_slice(&asset.bytes)?;
    let Some(ids) = ["ixc", "windows", CHAR_SEAL, "ids"]
        .iter()
        .try_fold(&mut file, |table, key| table.get_mut(*key)?.as_table_mut())
    else {
        return Ok(None);
    };
    for (id, path) in CHAR_SEAL_IDS {
        ids.insert(id.into(), Value::String(path.into()));
    }
    package.replace(ValidatedAsset::toml(
        ITEM_EXTRAS_FILE,
        before.kind,
        before.role,
        &file,
    )?)?;
    Ok(Some(vec![before]))
}

/// The profile file the added windows' values go in, as it was before any of them, and the windows added, each with the
/// string ID prefix of its layout's literals.
struct AddedBefore {
    social: Saved,
    windows: Vec<(&'static str, String)>,
}

impl AddedBefore {
    fn has(&self, window: &str) -> bool {
        self.windows.iter().any(|(added, _)| *added == window)
    }
}

/// MAP-198F (Q-2425, Q-2432, Q-2447): adds each window of [`ADDED`] whose keys the engine declares, when the later
/// window table has the window's column for each nation (`status`'s, for one at its place): its registry entry, in
/// `registry` and the package, and its values in the profile. One the profile doesn't load with is taken out again,
/// with a report line.
fn prepare_added(
    index: &ClientIndex,
    package: &mut Package,
    tables: (&UiTable, Option<&ko_formats::tbl::Table>),
    registry: &mut Table,
    (kind, role): (cs_pack_core::AssetKind, cs_pack_core::Role),
    lines: &mut BTreeMap<String, LaterWindow>,
) -> FormatResult<Option<AddedBefore>> {
    let Some(asset) = package.peek(SOCIAL_FILE) else {
        return Ok(None);
    };
    let social = Saved {
        id: SOCIAL_FILE,
        kind: asset.kind,
        role: asset.role,
        bytes: asset.bytes.clone(),
    };
    let status = registry.get(STATUS).cloned();
    let mut windows = Vec::new();
    for added in &ADDED {
        if !(added.declared)() || registry.contains_key(added.window) {
            continue;
        }
        let (base, nations): (Table, Vec<u32>) = match (added.place, &status) {
            (Place::Status, Some(Value::Table(entry))) => (
                entry.clone(),
                registry_layouts(&Value::Table(entry.clone()))
                    .into_keys()
                    .collect(),
            ),
            (Place::Status, _) => continue,
            (Place::Centre, _) => (added::centred(), vec![1, 2]),
        };
        let layouts: Option<BTreeMap<u32, String>> = nations
            .iter()
            .map(|&nation| {
                Some((
                    nation,
                    base_layout_at(index, package, tables, nation, added.column)?,
                ))
            })
            .collect();
        let Some(layouts) = layouts.filter(|layouts| !layouts.is_empty()) else {
            continue;
        };
        let Some(prefix) = nations
            .first()
            .and_then(|&nation| layout_key_at(index, tables, nation, added.column))
            .map(|key| crate::strings::layout_prefix(&key))
        else {
            continue;
        };
        let current: Table = toml::from_slice(&package.peek(SOCIAL_FILE).ok_or("listed")?.bytes)?;
        let Some(with) = (added.values)(&current, &prefix) else {
            continue;
        };
        let was = current;
        package.replace(ValidatedAsset::toml(
            SOCIAL_FILE,
            social.kind,
            social.role,
            &with,
        )?)?;
        registry.insert(added.window.into(), added::registry_entry(&base, layouts));
        package.replace(ValidatedAsset::toml(registry::ASSET_ID, kind, role, registry)?)?;
        if Engine::load(package, &BTreeMap::new()).is_err() {
            registry.remove(added.window);
            package.replace(ValidatedAsset::toml(registry::ASSET_ID, kind, role, registry)?)?;
            package.replace(ValidatedAsset::toml(SOCIAL_FILE, social.kind, social.role, &was)?)?;
            lines.insert(
                added.window.into(),
                LaterWindow {
                    layout: Source::Look,
                    kept: Some(
                        "it is not added: the profile does not load with its values (MAP-198F)".into(),
                    ),
                    ..LaterWindow::default()
                },
            );
            continue;
        }
        windows.push((added.window, prefix));
    }
    Ok((!windows.is_empty()).then_some(AddedBefore { social, windows }))
}

/// Keeps the added windows `drawn` names and takes the others out of `registry`, with the profile as it was before
/// any and the values of those kept.
fn settle_added(
    package: &mut Package,
    registry: &mut Table,
    before: &AddedBefore,
    drawn: impl Fn(&str) -> bool,
) -> FormatResult<()> {
    if before.windows.iter().all(|(window, _)| drawn(window)) {
        return Ok(());
    }
    let mut social: Table = toml::from_slice(&before.social.bytes)?;
    for (window, prefix) in &before.windows {
        if drawn(window) {
            let added = added::added(window).ok_or("an added window")?;
            social = (added.values)(&social, prefix).ok_or("its values applied before")?;
        } else {
            registry.remove(*window);
        }
    }
    package.replace(ValidatedAsset::toml(
        SOCIAL_FILE,
        before.social.kind,
        before.social.role,
        &social,
    )?)
}

/// Q-2425, Q-2447: the windows added at `status`'s place are drawn only with it, whose later tab controls their `tabs`
/// name.
fn with_status(choices: &mut BTreeMap<String, Choice>) {
    if matches!(choices.get(STATUS), Some(Choice::Base { .. })) {
        return;
    }
    for added in ADDED.iter().filter(|added| added.place == Place::Status) {
        if let Some(choice @ Choice::Base { .. }) = choices.get_mut(added.window) {
            *choice = Choice::Look(format!(
                "it is not added: it opens from `{STATUS}`, which keeps the look's layout"
            ));
        }
    }
}

/// A window, its list binding, the list's rows, its selection image and the control that follows the last shown row.
type RowList = (
    &'static str,
    &'static str,
    fn() -> Vec<windows::ListRow>,
    Option<&'static str>,
    Option<&'static str>,
);

/// UIS-035A (Q-2408): the later layouts' lists made of rows of controls, by window: the list binding, its rows, the
/// selection image, and the control that follows the last shown row (Q-2578).
const ROW_LISTS: [RowList; 3] = [
    // Q-2578: the revive window's lower part moves up under the last shown row.
    (
        "resurrection",
        "List_item",
        windows::resurrection_rows,
        None,
        Some("group_bottom"),
    ),
    // Q-2482: the friends page's rows with their marks.
    (
        "friends",
        "List_Friends",
        windows::friends_rows,
        Some(windows::FRIEND_CHOICE),
        None,
    ),
    (
        "warp_list",
        "list_warps",
        windows::warp_list_rows,
        Some(windows::WARP_SELECT),
        None,
    ),
];

/// Whether the pinned engine takes UIS-035A's `below` in a row binding (Q-2578): a binding with it parses against
/// the revive window's rows entry.
pub(super) fn rows_below_declared() -> bool {
    let binding: Value = toml::from_str::<Table>("[List_item]\nrows = [{ label = 'x' }]\nbelow = 'y'\n")
        .map(Value::Table)
        .expect("a row binding");
    cs_profile::engine::profile_schema().is_ok_and(|schema| {
        schema
            .entry("hud.windows.resurrection.rows")
            .is_some_and(|entry| entry.ty.from_toml(&binding).is_ok())
    })
}

/// `hud` with `windows.<window>.rows.<list>` for each window of [`ROW_LISTS`] that `drawn` names, and without it for
/// the others (with their `windows.<window>` table where that is left empty).
fn with_rows(hud: &Table, drawn: impl Fn(&str) -> bool) -> Table {
    let mut hud = hud.clone();
    let tables = hud.entry("windows").or_insert_with(|| Value::Table(Table::new()));
    let Some(tables) = tables.as_table_mut() else {
        return hud;
    };
    let below_declared = rows_below_declared();
    for (window, list, rows, select, below) in ROW_LISTS {
        if drawn(window) {
            let mut lists = Table::new();
            let mut binding = Table::new();
            let rows = rows()
                .into_iter()
                .map(|row| {
                    let mut value = Table::new();
                    value.insert("label".into(), Value::String(row.label));
                    if let Some(button) = row.button {
                        value.insert("button".into(), Value::String(button));
                    }
                    if let Some(group) = row.group {
                        value.insert("group".into(), Value::String(group));
                    }
                    if !row.marks.is_empty() {
                        let marks = row
                            .marks
                            .into_iter()
                            .map(|(state, path)| (state.to_owned(), Value::String(path)));
                        value.insert("marks".into(), Value::Table(Table::from_iter(marks)));
                    }
                    Value::Table(value)
                })
                .collect();
            binding.insert("rows".into(), Value::Array(rows));
            if let Some(select) = select {
                binding.insert("select".into(), Value::String(select.into()));
            }
            if let Some(below) = below.filter(|_| below_declared) {
                binding.insert("below".into(), Value::String(below.into()));
            }
            lists.insert(list.into(), Value::Table(binding));
            if let Some(table) = tables
                .entry(window)
                .or_insert_with(|| Value::Table(Table::new()))
                .as_table_mut()
            {
                table.insert("rows".into(), Value::Table(lists));
                // Q-2578: the group `below` moves keeps the OK button, bound by its path in it.
                if window == "resurrection" && below.is_some() && below_declared {
                    let (id, path) = windows::RESURRECTION_OK;
                    if let Some(ids) = table
                        .entry("ids")
                        .or_insert_with(|| Value::Table(Table::new()))
                        .as_table_mut()
                    {
                        ids.insert(id.into(), Value::String(path.into()));
                    }
                }
            }
        } else if let Some(table) = tables.get_mut(window).and_then(Value::as_table_mut) {
            table.remove("rows");
            // Q-2578: and the OK button's path that went with them.
            if window == "resurrection"
                && let Some(ids) = table.get_mut("ids").and_then(Value::as_table_mut)
                && ids.get(windows::RESURRECTION_OK.0).and_then(Value::as_str)
                    == Some(windows::RESURRECTION_OK.1)
            {
                ids.remove(windows::RESURRECTION_OK.0);
                if ids.is_empty() {
                    table.remove("ids");
                }
            }
            if table.is_empty() {
                tables.remove(window);
            }
        }
    }
    if tables.is_empty() {
        hud.remove("windows");
    }
    hud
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
            // A width variant's are the window's it is bound as.
            dropped: match entries_of(DROPPED, of.window) {
                [] => entries_of(DROPPED, of.bound_as),
                own => own,
            },
            as_drawn: entries_of(AS_DRAWN, of.bound_as),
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
        // Q-2583: a path finds the last control of a name, so a bound one with a namesake of another kind beside it
        // fails the conversion, unless it is one of the numbered cells the engine asks for by kind.
        let ambiguous: Vec<String> = ambiguous_paths(&parsed.root, &bound)
            .into_iter()
            .filter(|path| !meant_ambiguous(of.window, path))
            .collect();
        if !ambiguous.is_empty() {
            return Err(format!(
                "Q-2583: the later {}'s bound controls `{}` share their names with controls of another kind",
                of.window,
                ambiguous.join("`, `")
            )
            .into());
        }
        let named = naming_names(package)?;
        let npc_name = npc_name_of(package, of.window)?;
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
            named: &named,
            npc_name: npc_name.as_deref(),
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
/// look's. The mall draws a copy of its own (Q-2458).
fn shared_layouts(choices: &mut BTreeMap<String, Choice>, candidates: &BTreeMap<String, Candidate>) {
    let mut drawn: BTreeMap<String, (&str, &LayoutNode)> = BTreeMap::new();
    for (window, candidate) in candidates {
        if !matches!(choices.get(window), Some(Choice::Base { .. })) {
            continue;
        }
        let mut clash = None;
        for (id, root) in candidate.base.values() {
            let id = copy_of(window, id).unwrap_or_else(|| id.clone());
            match drawn.get(&id) {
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

/// The strings file of the quest guide's lines.
const QUEST_STRINGS: &str = "strings/en/quests.toml";

/// Q-2525: `quests.guide.hint.*` as the client's strings give them; a missing one leaves the layout's text.
fn set_guide_hints(package: &mut Package) -> FormatResult<()> {
    let (Some(texts), Some(_)) = (package.peek(STRINGS), package.peek(QUEST_STRINGS)) else {
        return Ok(());
    };
    let texts: Table = toml::from_slice(&texts.bytes)?;
    for (key, id) in windows::GUIDE_HINTS {
        if let Some(text) = texts.get(&format!("ko.text.{id}")).and_then(Value::as_str) {
            let text = text.to_owned();
            set_string(package, QUEST_STRINGS, key, &text)?;
        }
    }
    Ok(())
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
    // IWN-063A (Q-2413): the later shop's basket, put back if the shop keeps the look's.
    let basket_before = if registry.contains_key(SHOP) {
        prepare_basket(package)?
    } else {
        None
    };
    if basket_before.is_some() && Engine::load(package, &BTreeMap::new()).is_err() {
        restore(package, basket_before.as_ref())?;
        lines.insert(
            SHOP.into(),
            kept("the profile does not load with its entry's basket (MAP-198F)"),
        );
    }
    let basket_before = basket_before.filter(|_| !lines.contains_key(SHOP));
    // Q-2504: the later inn menu's seal row, put back if the menu keeps the look's.
    let inn_before = if registry.contains_key(INN) {
        prepare_inn(package)?
    } else {
        None
    };
    if inn_before.is_some() && Engine::load(package, &BTreeMap::new()).is_err() {
        restore(package, inn_before.as_ref())?;
        lines.insert(
            INN.into(),
            kept("the profile does not load with its entry's controls (MAP-198F)"),
        );
    }
    let inn_before = inn_before.filter(|_| !lines.contains_key(INN));
    // Q-2497: the later palette's picture inside its group, put back if the palette keeps the look's.
    let palette_before = if registry.contains_key(PALETTE_WINDOW) {
        prepare_palette(package)?
    } else {
        None
    };
    if palette_before.is_some() && Engine::load(package, &BTreeMap::new()).is_err() {
        restore(package, palette_before.as_ref())?;
        lines.insert(
            PALETTE_WINDOW.into(),
            kept("the profile does not load with its entry's controls (MAP-198F)"),
        );
    }
    let palette_before = palette_before.filter(|_| !lines.contains_key(PALETTE_WINDOW));
    // Q-2458: the later mall's controls, put back if the mall keeps the look's.
    let mall_before = if registry.contains_key(MALL) {
        prepare_mall(package)?
    } else {
        None
    };
    if mall_before.is_some() && Engine::load(package, &BTreeMap::new()).is_err() {
        restore(package, mall_before.as_ref())?;
        lines.insert(
            MALL.into(),
            kept("the profile does not load with its entry's controls (MAP-198F)"),
        );
    }
    let mall_before = mall_before.filter(|_| !lines.contains_key(MALL));
    // MAP-410A (Q-2598): the tooltip rule's later part, put back if the item tooltip keeps the look's.
    let tooltip_before = if registry.contains_key(tooltip::ITEM_INFO) && tooltip::sections_declared() {
        prepare_tooltip_rule(index, package, (table, raw.as_ref()))?
    } else {
        None
    };
    if tooltip_before.is_some() && Engine::load(package, &BTreeMap::new()).is_err() {
        restore(package, tooltip_before.as_ref())?;
        lines.insert(
            tooltip::ITEM_INFO.into(),
            kept("the profile does not load with its entry's tooltip rule (MAP-410A)"),
        );
    }
    let tooltip_before = tooltip_before.filter(|_| !lines.contains_key(tooltip::ITEM_INFO));
    // Q-2459: the helper's options page, put back if the helper keeps the look's.
    let options_before = if registry.contains_key(HELPER) {
        prepare_options(package)?
    } else {
        None
    };
    if options_before.is_some() && Engine::load(package, &BTreeMap::new()).is_err() {
        restore(package, options_before.as_ref())?;
        lines.insert(
            HELPER.into(),
            kept("the profile does not load with its options page (MAP-198F)"),
        );
    }
    let options_before = options_before.filter(|_| !lines.contains_key(HELPER));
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
    // MAP-198F (Q-2414, Q-2420, Q-2421): the later service, NPC and report windows' values, taken out again where the
    // window keeps the look's.
    let mut later_keys = prepare_later_keys(index, package, (table, raw.as_ref()), &registry)?;
    if !later_keys.is_empty() && Engine::load(package, &BTreeMap::new()).is_err() {
        for key in &later_keys {
            take_key(package, key)?;
            lines.insert(
                key.window.into(),
                kept("the profile does not load with its entry's values (MAP-198F)"),
            );
        }
        later_keys.clear();
    }
    // NQP-032A (Q-2488): the later warp list's pictures and levels, taken out again if it keeps the look's.
    let warps_before = if registry.contains_key(windows::WARP_LIST) && windows::warp_looks_declared() {
        warps::prepare(index, package)?
    } else {
        None
    };
    if let Some(made) = &warps_before
        && !made.unmatched.is_empty()
    {
        warn(
            report,
            warps::WARP_TABLE,
            format!(
                "Q-2488: the later warp list's warps {} have no row in warp_looks: the look's warp table does not \
                 know their names",
                made.unmatched.join(", ")
            ),
        );
    }
    // HUD-052A (Q-2433): the later target bar's frames, put back if it keeps the look's.
    let target_before = if registry.contains_key(TARGET_BAR)
        && later_column(TARGET_BAR).is_some_and(|column| {
            [1, 2].iter().all(|&nation| {
                base_layout_at(index, package, (table, raw.as_ref()), nation, column).is_some()
            })
        }) {
        let marks = NATION_MARKS
            .iter()
            .map(|(nation, picture)| Ok((*nation, crate::texture::source_asset_id(index, picture)?)))
            .collect::<FormatResult<Vec<_>>>()?;
        prepare_target_bar(
            index.later_column(MONSTERS, crate::version::TARGET_FRAME),
            &marks,
            package,
        )?
    } else {
        false
    };
    if target_before && Engine::load(package, &BTreeMap::new()).is_err() {
        restore_target_bar(package)?;
        lines.insert(
            TARGET_BAR.into(),
            kept("the profile does not load with its entry's frames (MAP-198F)"),
        );
    }
    let target_before = target_before && !lines.contains_key(TARGET_BAR);
    // NQP-044A (Q-2409): the later quest viewer's sections, put back if it keeps the look's.
    let viewer_before = if registry.contains_key(QUEST_VIEWER) {
        prepare_quest_viewer(package)?
    } else {
        None
    };
    if viewer_before.is_some() && Engine::load(package, &BTreeMap::new()).is_err() {
        restore(package, viewer_before.as_ref())?;
        lines.insert(
            QUEST_VIEWER.into(),
            kept("the profile does not load with its entry's quest viewer sections (MAP-198F)"),
        );
    }
    let viewer_before = viewer_before.filter(|_| !lines.contains_key(QUEST_VIEWER));
    // HLP-073A (Q-2411): the later world map's note kinds, put back if it keeps the look's.
    let map_before = if registry.contains_key(WORLD_MAP) {
        prepare_world_map(index, package)?
    } else {
        None
    };
    if map_before.is_some() && Engine::load(package, &BTreeMap::new()).is_err() {
        restore(package, map_before.as_ref())?;
        lines.insert(
            WORLD_MAP.into(),
            kept("the profile does not load with its entry's note kinds (MAP-198F)"),
        );
    }
    let map_before = map_before.filter(|_| !lines.contains_key(WORLD_MAP));
    // Q-2427: the later character seal's fourth slot, put back if it keeps the look's.
    let seal_before = if registry.contains_key(CHAR_SEAL) {
        prepare_char_seal(package)?
    } else {
        None
    };
    // MAP-198F (Q-2425, Q-2447): the later clan and alliance windows, which the look lacks, added at `status`'s place
    // with their values; taken out again if they aren't drawn.
    let added_before = prepare_added(
        index,
        package,
        (table, raw.as_ref()),
        &mut registry,
        (kind, role),
        &mut lines,
    )?;
    // Q-2432: the task bar's rank button opens the board, while both are drawn.
    let rank_button = taskbar_before.is_some()
        && added_before
            .as_ref()
            .is_some_and(|before| before.has(RANKING_BOARD));
    if rank_button {
        edit_hud(package, |hud| taskbar::with_rank_button(hud, RANKING_BOARD))?;
    }
    // UIS-035A (Q-2408): the later lists' rows, for the choice; set again for the windows drawn once it is made.
    edit_hud(package, |hud| {
        with_rows(hud, |window| registry.contains_key(window))
    })?;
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
                rewrite_inventory,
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
        // MAP-410A: the item tooltip's entry is the sectioned file's, only where the engine draws that.
        let own = ENTRIES
            .iter()
            .filter(|own| own.window != tooltip::ITEM_INFO || tooltip::sections_declared())
            .find(|own| own.window == window || own.window == bound_as);
        if let Some(own) = own {
            match entry_applied(package, own, &mut base, &mut rewritten)? {
                Ok(()) => {}
                Err(reason) => {
                    lines.insert(window.clone(), kept(&format!("{reason} (MAP-198F)")));
                    continue;
                }
            }
        }
        // Q-2447: the alliance window has no look's layout, so nothing it lacks is kept for one; its own layouts stand
        // in for the choice.
        let added = added::added(window).is_some();
        let look = if added { BTreeMap::new() } else { read(look)? };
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
        let look = if added { base.clone() } else { look };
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
    with_status(&mut choices);
    keep_replaced(&mut choices);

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
    with_status(&mut choices);
    keep_replaced(&mut choices);
    if rank_button && !matches!(choices.get(RANKING_BOARD), Some(Choice::Base { .. })) {
        edit_hud(package, taskbar::without_rank_button)?;
        if let Some(candidate) = candidates.get_mut(TASK_BAR) {
            let (group, button) = ranking::RANK_BUTTON;
            for parsed in candidate.rewritten.values_mut() {
                if let Ok(at) = child_at(&parsed.root, group) {
                    windows::remove_ids(&mut parsed.root.children[at], &[button]);
                }
            }
            candidate.driven.removed.insert(format!("{group}/{button}"));
        }
    }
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
                // Q-2458, Q-2595: the mall draws its own copy of the shop's file, the stall's buyer of the stall's.
                let copy = copy_of(window, "").is_some();
                let own = |id: &str| copy_of(window, id).unwrap_or_else(|| id.to_owned());
                let owned: BTreeMap<u32, String> = candidate
                    .base
                    .iter()
                    .map(|(nation, (id, _))| (*nation, own(id)))
                    .collect();
                let ids: BTreeMap<u32, &str> =
                    owned.iter().map(|(nation, id)| (*nation, id.as_str())).collect();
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
                // MAP-126 (Q-2613, Q-2614): the edge offset follows the layout in use, for the windows the client
                // places by their file's x.
                let file = |id: &str| -> FormatResult<layout::Layout> {
                    match candidate.rewritten.get(id) {
                        Some(parsed) => Ok(parsed.clone()),
                        None => Ok(layout::read(&package.peek(id).ok_or("listed")?.bytes)?),
                    }
                };
                let first = |layouts: &BTreeMap<u32, (String, LayoutNode)>| {
                    layouts
                        .get(&1)
                        .or_else(|| layouts.values().next())
                        .map(|(id, _)| id.clone())
                };
                if EDGE_FROM_FILE.contains(&window.as_str())
                    && let (Some(look), Some(base)) = (first(&candidate.look), first(&candidate.base))
                {
                    follow_edge_offset(entry, &file(&look)?, &file(&base)?);
                }
                for (id, parsed) in &candidate.rewritten {
                    let asset = package.peek(id).ok_or("listed")?;
                    let (kind, role) = (asset.kind, asset.role);
                    let written = ValidatedAsset::new(crate::asset::Asset {
                        id: own(id).parse()?,
                        kind,
                        role,
                        bytes: layout::write(parsed)?.into_bytes(),
                    })?;
                    if copy {
                        if package.peek(&own(id)).is_none() {
                            package.add(vec![written])?;
                        }
                    } else {
                        package.replace(written)?;
                    }
                }
                for (nation, (look, _)) in candidate.look.iter().filter(|_| !copy) {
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
                            .map(|(_, note)| (*note).to_owned())
                            .or_else(|| {
                                (window == tooltip::ITEM_INFO && tooltip::sections_declared())
                                    .then(|| tooltip::LEFT_OUT.to_owned())
                            }),
                    },
                );
                strings.extend(candidate.driven.strings.clone());
                // Q-2509, Q-2511: a kept text with file text that nothing writes or names, unless the window's texts
                // are those reviewed as captions.
                let samples = &candidate.driven.samples;
                let (count, digest) = caption_digest(samples);
                let reviewed = CAPTIONS
                    .iter()
                    .any(|(name, n, hash)| name == window && *n == count && *hash == digest);
                if !samples.is_empty() && !reviewed {
                    let samples: Vec<&str> = samples.iter().map(String::as_str).collect();
                    let id = candidate.base.values().next().map_or("", |(id, _)| id.as_str());
                    warn(
                        report,
                        id,
                        format!(
                            "Q-2509: the later {window}'s texts `{}` show their file text, which nothing writes \
                             ({count}, {digest})",
                            samples.join("`, `")
                        ),
                    );
                }
                // Q-2507: a kept button whose labels are all empty, which no one writes.
                if !LABELLED.contains(&window.as_str()) {
                    let written = entries_of(LABELLED_BUTTONS, window);
                    for (id, root) in candidate
                        .base
                        .values()
                        .map(|(id, root)| (id, root))
                        .collect::<BTreeMap<_, _>>()
                    {
                        let mut blank = Vec::new();
                        blank_buttons(root, &mut Vec::new(), &mut blank);
                        blank.retain(|path| !written.contains(&path.as_str()));
                        if !blank.is_empty() {
                            warn(
                                report,
                                id,
                                format!(
                                    "Q-2507: the later {window}'s buttons `{}` are drawn with empty labels",
                                    blank.join("`, `")
                                ),
                            );
                        }
                    }
                }
            }
        }
    }
    let taskbar_drawn = matches!(choices.get(TASK_BAR), Some(Choice::Base { .. }));
    if taskbar_before.is_some() && taskbar_drawn {
        taskbar::neighbours(&mut registry, true);
        let (file, id, text) = taskbar::EXP_STRING;
        set_string(package, file, id, text)?;
    }
    if matches!(choices.get(WORLD_MAP), Some(Choice::Base { .. }))
        && let Some(entry) = registry.get_mut(WORLD_MAP)
    {
        follow_variants(entry, &renamed);
        collapse_variants(&mut registry);
    }
    if let Some(before) = &added_before {
        settle_added(package, &mut registry, before, |window| {
            matches!(choices.get(window), Some(Choice::Base { .. }))
        })?;
    }
    // Q-2472 (LAY-040): the stall's close button, which does what Escape does; the buyer's as the seller's (Q-2595).
    for window in [STALL_SETUP, STALL_BUY] {
        if matches!(choices.get(window), Some(Choice::Base { .. }))
            && let Some(entry) = registry.get_mut(window).and_then(Value::as_table_mut)
        {
            entry.insert("close_button".into(), Value::String(windows::STALL_CLOSE.into()));
        }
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
    if basket_before.is_some() && !matches!(choices.get(SHOP), Some(Choice::Base { .. })) {
        restore(package, basket_before.as_ref())?;
    }
    if options_before.is_some() && !matches!(choices.get(HELPER), Some(Choice::Base { .. })) {
        restore(package, options_before.as_ref())?;
    }
    if inn_before.is_some() && !matches!(choices.get(INN), Some(Choice::Base { .. })) {
        restore(package, inn_before.as_ref())?;
    }
    if palette_before.is_some() && !matches!(choices.get(PALETTE_WINDOW), Some(Choice::Base { .. })) {
        restore(package, palette_before.as_ref())?;
    }
    // Q-2458: the mall's balance string goes in after the basket's strings are settled, which share its file.
    if mall_before.is_some() {
        if matches!(choices.get(MALL), Some(Choice::Base { .. })) {
            let (key, text) = windows::MALL_BALANCE;
            set_string(package, ITEM_STRINGS, key, text)?;
        } else {
            restore(package, mall_before.as_ref())?;
        }
    }
    if tooltip_before.is_some() && !matches!(choices.get(tooltip::ITEM_INFO), Some(Choice::Base { .. })) {
        restore(package, tooltip_before.as_ref())?;
    }
    if skills_before.is_some() && !matches!(choices.get(SKILLS), Some(Choice::Base { .. })) {
        restore(package, skills_before.as_ref())?;
    }
    if target_before && !matches!(choices.get(TARGET_BAR), Some(Choice::Base { .. })) {
        restore_target_bar(package)?;
    }
    if warps_before.is_some() {
        if matches!(choices.get(windows::WARP_LIST), Some(Choice::Base { .. })) {
            // Q-2488: the levels line in the 26xx program's own wording where it was found, else MAP-198F's (Q-2521).
            let text = report
                .options
                .program_texts
                .text(warps::LEVELS)
                .unwrap_or(warps::LEVELS_TEXT)
                .to_owned();
            set_string(package, warps::WARP_STRINGS, warps::LEVELS, &text)?;
        } else {
            package.remove(warps::WARP_LOOKS_FILE);
        }
    }
    // Q-2525: the guide entry's hint by search mode, the client's strings, where the pin binds the hint.
    if matches!(choices.get(HELPER), Some(Choice::Base { .. })) && windows::guide_hint_declared() {
        set_guide_hints(package)?;
    }
    for key in &later_keys {
        if !key.used(|window| matches!(choices.get(window), Some(Choice::Base { .. }))) {
            take_key(package, key)?;
        }
    }
    if viewer_before.is_some() && !matches!(choices.get(QUEST_VIEWER), Some(Choice::Base { .. })) {
        restore(package, viewer_before.as_ref())?;
    }
    if seal_before.is_some() && !matches!(choices.get(CHAR_SEAL), Some(Choice::Base { .. })) {
        restore(package, seal_before.as_ref())?;
    }
    if map_before.is_some() && !matches!(choices.get(WORLD_MAP), Some(Choice::Base { .. })) {
        restore(package, map_before.as_ref())?;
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
    // After every put-back above, which may restore `hud.toml` as it was before the rows.
    edit_hud(package, |hud| {
        with_rows(hud, |window| {
            matches!(choices.get(window), Some(Choice::Base { .. }))
        })
    })?;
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
        assert_eq!(later_column(SKILLS), Some(267));
        assert_eq!(later_column("inventory"), None);
        // Q-2595: the stall's buyer takes the stall's own column, under a copy of its own.
        assert_eq!(
            crate::layout::window_column(STALL_SETUP),
            Some(STALL_SETUP_COLUMN)
        );
        assert_eq!(later_column(STALL_BUY), Some(STALL_SETUP_COLUMN));
        assert_eq!(
            copy_of(STALL_BUY, "ui/stall.cslayout").as_deref(),
            Some("ui/stall_buy.cslayout")
        );
        assert_eq!(
            copy_of(MALL, "ui/shop.cslayout").as_deref(),
            Some("ui/shop_mall.cslayout")
        );
        assert_eq!(copy_of(STALL_SETUP, "ui/stall.cslayout"), None);
        let mut package = Package::default();
        add(
            &mut package,
            SKILLS_FILE,
            "[window]\npages = 7\nids = { slot_0 = '0', slot_name_0 = 'string_list_0', spend_1 = 'btn_0', \
             tab_1 = 'a', tab_12 = 'b', tab_13 = 'c' }\n\
             show = [{ classes = [101], controls = ['img_public'] }, \
             { classes = [206], controls = ['img_blade', 'img_blade_0', 'img_master', 'string_7'] }, \
             { classes = [105], controls = ['img_berserker_2'] }]\n",
        );
        let trees: Table = toml::from_str(
            "[[row]]\nbutton = 0\n[[row]]\nbutton = 3\n[[row]]\nbutton = 13\n[[row]]\nbutton = 25\n",
        )
        .unwrap();
        package
            .add(vec![
                ValidatedAsset::toml(SKILL_TREES_FILE, AssetKind::Table, Role::Client, &trees).unwrap(),
            ])
            .unwrap();
        let rule = "local LEVEL_LINE = nil\nreturn {}\n";
        package
            .add(vec![
                ValidatedAsset::source(TOOLTIP_RULE, AssetKind::Script, Role::Client, rule.into()).unwrap(),
            ])
            .unwrap();
        let before = prepare_skills(&mut package).unwrap().unwrap();
        let file: Table = toml::from_slice(&package.peek(SKILLS_FILE).unwrap().bytes).unwrap();
        let window = &file["window"];
        // Q-2498: the level line is bound, and the tooltip rule names it.
        assert_eq!(window["ids"]["tip_6"].as_str(), Some("string_skill_level"));
        assert_eq!(
            package.peek(TOOLTIP_RULE).unwrap().bytes,
            b"local LEVEL_LINE = \"tip_6\"\nreturn {}\n"
        );
        assert!(name_level_line("return {}").is_err());
        assert_eq!(window["slots"].as_integer(), Some(8));
        assert_eq!(window["pages"].as_integer(), Some(7));
        assert_eq!(window["ids"]["slot_7"].as_str(), Some("7"));
        assert_eq!(window["ids"]["slot_name_6"].as_str(), Some("string_list_6"));
        assert_eq!(window["ids"]["spend_1"].as_str(), Some(""));
        assert_eq!(window["ids"]["page_points_4"].as_str(), Some(""));
        assert!(window["ids"].get("tab_1").is_none() && window["ids"].get("tab_12").is_none());
        assert_eq!(window["ids"]["tab_13"].as_str(), Some("c"));
        let show: Vec<Vec<&str>> = window["show"]
            .as_array()
            .unwrap()
            .iter()
            .map(|row| {
                row["controls"]
                    .as_array()
                    .unwrap()
                    .iter()
                    .filter_map(Value::as_str)
                    .collect()
            })
            .collect();
        assert_eq!(
            show,
            [vec!["img_berserker_0", "string_7"], vec!["img_berserker_2"]]
        );
        let trees: Table = toml::from_slice(&package.peek(SKILL_TREES_FILE).unwrap().bytes).unwrap();
        let buttons: Vec<i64> = trees["row"]
            .as_array()
            .unwrap()
            .iter()
            .filter_map(|row| row["button"].as_integer())
            .collect();
        assert_eq!(buttons, [0, 15, 13, 25]);
        restore(&mut package, Some(&before)).unwrap();
        let file: Table = toml::from_slice(&package.peek(SKILLS_FILE).unwrap().bytes).unwrap();
        assert!(file["window"].get("slots").is_none());
        assert_eq!(package.peek(TOOLTIP_RULE).unwrap().bytes, rule.as_bytes());
        let trees: Table = toml::from_slice(&package.peek(SKILL_TREES_FILE).unwrap().bytes).unwrap();
        assert_eq!(trees["row"][1]["button"].as_integer(), Some(3));
    }

    /// NQP-044A (Q-2409) and Q-2427: the later quest viewer's sections, and the character seal's fourth slot, are
    /// written for the later layouts and put back with the file as it was.
    #[test]
    fn nqp_044a_q2409_the_quest_viewer_s_sections_and_the_seal_s_fourth_slot() {
        let mut package = Package::default();
        add(
            &mut package,
            QUESTS_FILE,
            "[nqp.viewer]\ntags = []\n[nqp.windows.quest_viewer.ids]\nimg_tag_1 = 'img_premium1'\n",
        );
        add(
            &mut package,
            ITEM_EXTRAS_FILE,
            "[ixc.windows.char_seal.ids]\nbtn_slot_0 = 'btn_1'\n",
        );
        let viewer = prepare_quest_viewer(&mut package).unwrap().unwrap();
        let seal = prepare_char_seal(&mut package).unwrap().unwrap();
        let file: Table = toml::from_slice(&package.peek(QUESTS_FILE).unwrap().bytes).unwrap();
        let sections = &file["nqp"]["viewer"]["sections"];
        assert_eq!(sections["needs"]["heading"].as_str(), Some("group_middle_0"));
        assert_eq!(sections["needs"]["groups"].as_array().map(Vec::len), Some(3));
        assert_eq!(sections["rewards"]["groups"][2].as_str(), Some("requital_2"));
        assert_eq!(sections["rewards"]["per_group"].as_integer(), Some(2));
        assert_eq!(quest_viewer_names().len(), 8);
        assert!(file["nqp"]["viewer"].get("tags").is_some());
        // Q-2467: the premium tags are "".
        let ids = &file["nqp"]["windows"]["quest_viewer"]["ids"];
        for tag in VIEWER_TAGS {
            assert_eq!(ids[tag].as_str(), Some(""), "{tag}");
        }
        let file: Table = toml::from_slice(&package.peek(ITEM_EXTRAS_FILE).unwrap().bytes).unwrap();
        let ids = &file["ixc"]["windows"]["char_seal"]["ids"];
        assert_eq!(ids["btn_slot_3"].as_str(), Some("btn_4"));
        assert_eq!(ids["btn_slot_0"].as_str(), Some("btn_1"));
        restore(&mut package, Some(&viewer)).unwrap();
        restore(&mut package, Some(&seal)).unwrap();
        let file: Table = toml::from_slice(&package.peek(QUESTS_FILE).unwrap().bytes).unwrap();
        assert!(file["nqp"]["viewer"].get("sections").is_none());
        assert_eq!(
            file["nqp"]["windows"]["quest_viewer"]["ids"]["img_tag_1"].as_str(),
            Some("img_premium1")
        );
        let file: Table = toml::from_slice(&package.peek(ITEM_EXTRAS_FILE).unwrap().bytes).unwrap();
        assert!(
            file["ixc"]["windows"]["char_seal"]["ids"]
                .get("btn_slot_3")
                .is_none()
        );
    }

    /// Q-2445, HLP-073A: the world map's widths that all take one layout make one window, centred, without its
    /// variants' entries; the kinds are the note editor's ten buttons, and the variants are bound as the map.
    #[test]
    fn q2445_one_layout_at_every_width_and_the_editor_s_kinds() {
        let registry = |second: &str| -> Table {
            toml::from_str(&format!(
                "[world_map]\nplace = {{ by_width = [{{ min_width = 0, layout = 'ui/a.cslayout' }}, \
                 {{ min_width = 1280, layout = '{second}' }}] }}\n[world_map_1280]\nplace = 'centre'\n\
                 [world_map_1600]\nplace = 'centre'\n[other]\n"
            ))
            .unwrap()
        };
        let mut one = registry("ui/a.cslayout");
        collapse_variants(&mut one);
        assert_eq!(one["world_map"]["place"].as_str(), Some("centre"));
        assert!(!one.contains_key("world_map_1280") && !one.contains_key("world_map_1600"));
        assert!(one.contains_key("other"));
        let mut two = registry("ui/b.cslayout");
        collapse_variants(&mut two);
        assert_eq!(two, registry("ui/b.cslayout"));
        assert_eq!(later_column("world_map_1600"), Some(147));
        assert_eq!(later_column(WORLD_MAP), None);
        let names = world_map_names();
        assert_eq!(names.len(), 10);
        assert!(names.contains(&"Group_NoteEdit/btn_memo".to_owned()));
        assert_eq!(entries_of(AS_DRAWN, WORLD_MAP).len(), 2);
        assert_eq!(entries_of(DROPPED, WORLD_MAP), ["str_msg02"]);
    }

    /// UIS-035A (Q-2408): the later lists' rows are written for the windows drawn and taken out for the others.
    #[test]
    fn uis_035a_q2408_the_later_lists_rows() {
        let hud: Table =
            toml::from_str("[windows.warp_list.ids]\nx = 'y'\n[windows.resurrection]\nrows = {}\n").unwrap();
        let both = with_rows(&hud, |_| true);
        let rows = &both["windows"]["resurrection"]["rows"]["List_item"]["rows"];
        assert_eq!(rows.as_array().map(Vec::len), Some(4));
        assert_eq!(rows[3]["button"].as_str(), Some("group_3/btn"));
        assert_eq!(rows[0]["group"].as_str(), Some("group_0"));
        // Q-2578: the revive window's lower part follows the last shown row, where the engine takes `below`; the
        // other lists have none.
        let revive = &both["windows"]["resurrection"]["rows"]["List_item"];
        assert_eq!(
            revive.get("below").and_then(Value::as_str),
            rows_below_declared().then_some("group_bottom")
        );
        // The OK button is bound in the group `below` moves, and goes with the rows.
        assert_eq!(
            both["windows"]["resurrection"]
                .get("ids")
                .and_then(|ids| ids.get("btn_ok"))
                .and_then(Value::as_str),
            rows_below_declared().then_some("group_bottom/btn_ok")
        );
        let none = with_rows(&both, |_| false);
        assert!(none.get("windows").and_then(|w| w.get("resurrection")).is_none());
        let entry = cs_profile::engine::profile_schema().unwrap();
        let entry = entry.entry("hud.windows.resurrection.rows").unwrap();
        // The probe tells the key apart: the binding without it parses against the same entry.
        let without: Value = toml::from_str::<Table>("[List_item]\nrows = [{ label = 'x' }]\n")
            .map(Value::Table)
            .unwrap();
        assert!(entry.ty.from_toml(&without).is_ok());
        let written = Value::Table(Table::from_iter([("List_item".to_owned(), revive.clone())]));
        assert!(entry.ty.from_toml(&written).is_ok());
        let warps = &both["windows"]["warp_list"]["rows"]["list_warps"];
        assert!(warps.get("below").is_none());
        assert_eq!(warps["rows"][8]["label"].as_str(), Some("str_warp8"));
        assert!(warps["rows"][0].get("button").is_none());
        assert_eq!(warps["select"].as_str(), Some("img_select"));
        // Q-2482: the friends rows carry their marks, and the selection bar.
        let friends = &both["windows"]["friends"]["rows"]["List_Friends"];
        assert_eq!(friends["rows"].as_array().map(Vec::len), Some(11));
        assert_eq!(
            friends["rows"][4]["marks"]["party"].as_str(),
            Some("base_friend4/icon_party")
        );
        assert_eq!(friends["rows"][4]["group"].as_str(), Some("base_friend4"));
        assert_eq!(friends["select"].as_str(), Some("img_choice"));
        assert!(rows[0].get("marks").is_none());
        let written = toml::to_string(&with_rows(&Table::new(), |_| true))
            .unwrap()
            .into_bytes();
        let profile = crate::profile::load_written(&["hud"], &[("profile/hud.toml".to_owned(), written)]);
        assert!(crate::profile::is_written(&profile, "hud.windows.friends.rows"));
        assert_eq!(both["windows"]["warp_list"]["ids"]["x"].as_str(), Some("y"));
        let none = with_rows(&both, |_| false);
        assert!(none["windows"].get("resurrection").is_none());
        assert!(none["windows"].get("friends").is_none());
        assert_eq!(none["windows"]["warp_list"].as_table().map(Table::len), Some(1));
        assert!(with_rows(&Table::new(), |_| false).is_empty());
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

    /// MAP-601 (Q-2586): the later preview window's file name replaces the source's, and taking the key out puts the
    /// look's back; a window without such a name changes nothing.
    #[test]
    fn map_601_q2586_the_later_window_names_the_symbol_files() {
        let look = "[clans.symbol]\nsources = [{ button = 'btn_bmp', label_controls = ['str_bmp1', 'str_bmp2'], \
                    file = 'Symbol.bmp' }]\n";
        let mut package = Package::default();
        add(&mut package, SOCIAL_FILE, look);
        let before: Table = toml::from_slice(&package.peek(SOCIAL_FILE).unwrap().bytes).unwrap();
        let window = |text: &str| {
            node(&format!(
                "id = \"root\"\nkind = \"window\"\nrect = [0, 0, 100, 100]\n\
                 [[root.children]]\nid = \"str_bmp1\"\nkind = \"text\"\nrect = [0, 0, 50, 10]\n\
                 font = {{ role = \"ui\", size = 9.0 }}\ntext = {{ literal = \"{text}\" }}\n"
            ))
        };
        let keys = prepare_symbol_files(&mut package, &window("Symbol_New.bmp")).unwrap();
        assert_eq!(keys.len(), 1);
        let doc: Table = toml::from_slice(&package.peek(SOCIAL_FILE).unwrap().bytes).unwrap();
        assert_eq!(
            doc["clans"]["symbol"]["sources"][0]["file"].as_str(),
            Some("Symbol_New.bmp")
        );
        take_key(&mut package, &keys[0]).unwrap();
        let after: Table = toml::from_slice(&package.peek(SOCIAL_FILE).unwrap().bytes).unwrap();
        assert_eq!(after, before);
        assert!(
            prepare_symbol_files(&mut package, &window("Name your file"))
                .unwrap()
                .is_empty()
        );
    }

    /// Q-2583: a bound control with a namesake of another kind beside it is found, without case and at any depth; one
    /// whose namesake is of its own kind, or that is alone, is not.
    #[test]
    fn q2583_a_bound_name_shared_with_another_kind() {
        let root = node(
            "id = \"root\"\nkind = \"window\"\nrect = [0, 0, 100, 100]\n\
             [[root.children]]\nid = \"cell\"\nkind = \"area\"\narea_kind = 0\nrect = [0, 0, 10, 10]\n\
             [[root.children]]\nid = \"CELL\"\nkind = \"text\"\nrect = [0, 8, 10, 10]\n\
             font = { role = \"ui\", size = 9.0 }\n\
             [[root.children]]\nid = \"twin\"\nkind = \"area\"\narea_kind = 0\nrect = [10, 0, 20, 10]\n\
             [[root.children]]\nid = \"twin\"\nkind = \"area\"\narea_kind = 0\nrect = [20, 0, 30, 10]\n\
             [[root.children]]\nid = \"group\"\nkind = \"window\"\nrect = [0, 20, 50, 50]\n\
             [[root.children.children]]\nid = \"x\"\nkind = \"button\"\nrect = [0, 20, 10, 30]\n\
             [[root.children.children]]\nid = \"x\"\nkind = \"image\"\nrect = [0, 20, 10, 30]\n\
             [[root.children.children]]\nid = \"alone\"\nkind = \"button\"\nrect = [20, 20, 30, 30]\n",
        );
        let all: BTreeSet<Vec<usize>> = [
            vec![0],
            vec![1],
            vec![2],
            vec![3],
            vec![4],
            vec![4, 0],
            vec![4, 2],
        ]
        .into_iter()
        .collect();
        assert_eq!(
            ambiguous_paths(&root, &all).into_iter().collect::<Vec<_>>(),
            ["CELL", "cell", "group/x"]
        );
        let alone: BTreeSet<Vec<usize>> = [vec![2], vec![4, 2], vec![9]].into_iter().collect();
        assert!(ambiguous_paths(&root, &alone).is_empty());
        // The numbered cells of the windows that ask for them by kind are meant; a named one, as the old basket's,
        // isn't, nor a number in another window.
        assert!(meant_ambiguous("inventory", "12"));
        assert!(meant_ambiguous("hotkeys", "Hotkey_vertical/3"));
        assert!(!meant_ambiguous("shop", "basket_3"));
        assert!(!meant_ambiguous("treasury", "3"));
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

    /// Q-2509: a visible text with file text that nothing writes or names is collected; a bound one, one an entry
    /// names, an empty one and one under a hidden control are not.
    #[test]
    fn q2509_texts_that_show_their_file_text() {
        let text = |id: &str, literal: &str, extra: &str| {
            format!(
                "[[root.children]]\nid = \"{id}\"\nkind = \"text\"\nrect = [0, 0, 10, 10]\n{extra}\
                 text = {{ literal = \"{literal}\" }}\nfont = {{ role = \"ui\", size = 9.0 }}\n"
            )
        };
        let mut body = String::from("kind = \"window\"\nrect = [0, 0, 100, 100]\n");
        body += &text("str_sample", "Name", "");
        body += &text("str_bound", "Name", "");
        body += &text("str_named", "Name", "");
        body += &text("str_empty", " ", "");
        body += &text("str_hidden", "Name", "hidden = true\n");
        body += "[[root.children]]\nid = \"Group_off\"\nkind = \"window\"\nrect = [0, 0, 10, 10]\nhidden = true\n\
                 [[root.children.children]]\nid = \"str_inner\"\nkind = \"text\"\nrect = [0, 0, 10, 10]\n\
                 text = { literal = \"Name\" }\nfont = { role = \"ui\", size = 9.0 }\n";
        // Q-2511: a name the profile gives writes a text, the last of two siblings that share it; so does a bound
        // button's label for every text below it.
        body += &text("str_value", "Name", "");
        body += &text("str_dup", "Name", "");
        body += &text("STR_DUP", "Name", "");
        body += "[[root.children]]\nid = \"btn_row\"\nkind = \"button\"\nrect = [0, 0, 10, 10]\n\
                 [[root.children.children]]\nid = \"str_label\"\nkind = \"text\"\nrect = [0, 0, 10, 10]\n\
                 text = { literal = \"Name\" }\nfont = { role = \"ui\", size = 9.0 }\n";
        let mut root = node(&body);
        let mut driven = Driven::default();
        Texts {
            bound: &BTreeSet::from([vec![1], vec![9]]),
            window: "helper",
            entries: &[("str_named", "Name")],
            labelled: false,
            buttons: &[],
            named: &BTreeSet::from(["str_value".to_owned(), "str_dup".to_owned()]),
            npc_name: None,
        }
        .name(
            &mut root,
            &mut Vec::new(),
            &mut Vec::new(),
            Held::default(),
            &mut driven,
        );
        assert_eq!(
            driven.samples,
            BTreeSet::from(["str_sample".to_owned(), "str_dup".to_owned()])
        );
        let (count, digest) = caption_digest(&driven.samples);
        assert_eq!(count, 2);
        assert_eq!(digest.len(), 64);
        assert_ne!(
            digest,
            caption_digest(&BTreeSet::from(["str_sample".to_owned()])).1
        );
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
                named: &BTreeSet::new(),
                npc_name: None,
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
            named: &BTreeSet::new(),
            npc_name: None,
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
            named: &BTreeSet::new(),
            npc_name: None,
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

        // MAP-198F (Q-2447): with the alliance window drawn its pages keep the look's, and the rest of `status`'s group
        // draws the later layouts all the same; without it they change with the group again.
        let mut choices = BTreeMap::from([
            ("status".to_owned(), base()),
            ("status_page".to_owned(), base()),
            ("friends".to_owned(), base()),
            ("alliance_leader".to_owned(), base()),
            (
                "alliance_member".to_owned(),
                Choice::Look("its own reason".into()),
            ),
            (ALLIANCE.to_owned(), base()),
        ]);
        parts(&mut choices, &registry);
        keep_replaced(&mut choices);
        for page in ["alliance_leader", "alliance_member"] {
            assert_eq!(
                choices[page],
                Choice::Look(format!("`{ALLIANCE}` is shown in its stead (MAP-198F)"))
            );
        }
        assert_eq!((&choices["status"], &choices["status_page"]), (&base(), &base()));
        choices.insert(ALLIANCE.into(), Choice::Look("it is not added".into()));
        parts(&mut choices, &registry);
        assert!(matches!(choices["status"], Choice::Look(_)));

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

        // Q-2545: the search button's tooltip is the box's title, where the layout has the button.
        let with_button = source.clone().replacen(
            "[[root.children]]\nid = \"base_samma\"",
            "[[root.children]]\nid = \"Btn_search\"\nkind = \"button\"\nrect = [0, 0, 24, 24]\n\
             [[root.children]]\nid = \"base_samma\"",
            1,
        );
        let mut parsed = layout::read(with_button.as_bytes()).unwrap();
        rewrite_inventory(&mut parsed.root).unwrap();
        let root = layout::read(layout::write(&parsed).unwrap().as_bytes())
            .unwrap()
            .root;
        let button = root
            .children
            .iter()
            .find(|child| child.id == "Btn_search")
            .unwrap();
        assert_eq!(button.tooltip, Some(windows::program_text(SEARCH_TOOLTIP)));
        let mut parsed = layout::read(source.as_bytes()).unwrap();
        rewrite_inventory(&mut parsed.root).unwrap();
        assert!(parsed.root.children.iter().all(|child| child.tooltip.is_none()));

        // A panel holding anything else is not moved.
        let other = source.clone() + &control("img_other", "image", "[0, 0, 1, 1]");
        let mut parsed = layout::read(other.as_bytes()).unwrap();
        assert_eq!(
            move_destroy_panel(&mut parsed.root),
            Err("`base_samma` also holds `img_other`".into())
        );
    }

    /// MAP-126 (Q-2613): a window against a left edge, also after another window as the chat is, takes the later
    /// root's x for the look's in its offset, keeping what the profile adds; one at the top or centre keeps its offset.
    #[test]
    fn map_126_q_2613_the_edge_offset_follows_the_later_layout() {
        // Q-2614: only the two windows the client places by their file's x.
        assert_eq!(EDGE_FROM_FILE, ["char_seal_info", "chat"]);
        let parsed = |rect: &str| {
            layout::read(
                format!("format = 1\ndesign_size = [1024, 768]\n[root]\nkind = \"window\"\nrect = {rect}\n")
                    .as_bytes(),
            )
            .unwrap()
        };
        let entry = |place: &str| -> Table { toml::from_str(&format!("place = {place}")).unwrap() };
        let offset = |entry: &Table| entry["place"]["anchor"]["offset"][0].as_integer().unwrap();
        // The seal's information window: the look's root at x -108, the later one's at 0.
        let mut seal = entry("{ anchor = { edge = 'top-left', offset = [-108, 40] } }");
        follow_edge_offset(
            &mut seal,
            &parsed("[-108, 0, 349, 537]"),
            &parsed("[0, 0, 400, 613]"),
        );
        assert_eq!(offset(&seal), 0);
        assert_eq!(seal["place"]["anchor"]["offset"][1].as_integer(), Some(40));
        // The chat after the task bar: -2 becomes 1; a profile's own 5 stays.
        let mut chat = entry("{ anchor = { edge = 'top-left', after = 'task_bar', offset = [3, 0] } }");
        follow_edge_offset(
            &mut chat,
            &parsed("[-2, 0, 414, 205]"),
            &parsed("[1, 1, 572, 196]"),
        );
        assert_eq!(offset(&chat), 6);
        // A right edge follows the overhang past the design width.
        let mut right = entry("{ anchor = { edge = 'top-right', offset = [6, 0] } }");
        follow_edge_offset(
            &mut right,
            &parsed("[700, 0, 1030, 205]"),
            &parsed("[600, 0, 1024, 205]"),
        );
        assert_eq!(offset(&right), 0);
        // Centred, or beside another window on the left, the offset stays.
        for place in [
            "{ anchor = { edge = 'top', offset = [-108, 0] } }",
            "{ anchor = { edge = 'left', after = 'task_bar', offset = [-108, 0] } }",
        ] {
            let mut other = entry(place);
            follow_edge_offset(
                &mut other,
                &parsed("[-108, 0, 349, 537]"),
                &parsed("[0, 0, 400, 613]"),
            );
            assert_eq!(offset(&other), -108, "{place}");
        }
    }

    /// MAP-198E item 3 (Q-2605): the costume panel's bag group's areas `1` and `2` become `5` and `6`, its `3` and the
    /// panel's own kind-17 `5` are left out, so the inventory has one kind-17 cell for each of `1` to `6`. Pictures and
    /// the other kinds' cells stay.
    #[test]
    fn map_198e_q_2605_the_bag_slots_take_the_bag_cells_numbers() {
        let area = |depth: &str, id: &str, kind: u16, x: i32| {
            format!(
                "[[root.children{depth}]]\nid = \"{id}\"\nkind = \"area\"\narea_kind = {kind}\nrect = [{x}, 0, {}, 40]\n",
                x + 40
            )
        };
        let mut source = String::from(
            "format = 1\ndesign_size = [1024, 768]\n[root]\nkind = \"window\"\nrect = [0, 0, 601, 617]\n\
             [[root.children]]\nid = \"area_samma\"\nkind = \"area\"\narea_kind = 0\nrect = [529, 308, 573, 352]\n\
             [[root.children]]\nid = \"base_samma\"\nkind = \"window\"\nrect = [236, 250, 521, 384]\n",
        );
        for id in PANEL_CONTROLS.iter().chain(&PANEL_LINES) {
            let kind = if id.starts_with("string_") {
                "\"text\"\nfont = { role = \"ui\", size = 9.0 }"
            } else {
                "\"image\""
            };
            source +=
                &format!("[[root.children.children]]\nid = \"{id}\"\nkind = {kind}\nrect = [0, 0, 10, 10]\n");
        }
        source += "[[root.children]]\nid = \"base_cos\"\nkind = \"window\"\nrect = [0, 0, 228, 576]\n\
                   [[root.children.children]]\nkind = \"image\"\nrect = [10, 57, 215, 182]\n";
        for (index, id) in ["0", "1", "2", "3", "4", "5", "7", "8", "9"].iter().enumerate() {
            source += &area(".children", id, 17, 50 * index as i32);
        }
        source += &area(".children", "5", 18, 500);
        source += "[[root.children.children]]\nid = \"base_magicbag\"\nkind = \"window\"\nrect = [26, 252, 202, 312]\n";
        for (index, id) in ["3", "2", "1"].iter().enumerate() {
            source += &area(".children.children", id, 17, 60 * index as i32);
        }
        let mut parsed = layout::read(source.as_bytes()).unwrap();
        rewrite_inventory(&mut parsed.root).unwrap();
        let root = layout::read(layout::write(&parsed).unwrap().as_bytes())
            .unwrap()
            .root;
        fn cells(node: &LayoutNode, kind: u16, found: &mut BTreeMap<String, usize>) {
            for child in &node.children {
                if matches!(&child.kind, layout::NodeKind::Area { area_kind: layout::AreaKind::Number(k) } if *k == kind)
                {
                    *found.entry(child.id.clone()).or_default() += 1;
                }
                cells(child, kind, found);
            }
        }
        let mut found = BTreeMap::new();
        cells(&root, SLOT_KIND, &mut found);
        for id in ["1", "2", "3", "4", "5", "6"] {
            assert_eq!(found.get(id), Some(&1), "kind-17 cell {id}: {found:?}");
        }
        assert_eq!(found.len(), 10, "{found:?}");
        let panel = root.children.iter().find(|child| child.id == "base_cos").unwrap();
        let bags = panel
            .children
            .iter()
            .find(|child| child.id == "base_magicbag")
            .unwrap();
        let ids: Vec<_> = bags.children.iter().map(|child| child.id.as_str()).collect();
        assert_eq!(ids, ["6", "5"]);
        // The bags keep their places; the picture and the other kind's `5` stay.
        assert_eq!(bags.children[1].rect, [120, 0, 160, 40]);
        assert!(
            panel
                .children
                .iter()
                .any(|child| matches!(child.kind, layout::NodeKind::Image { .. }))
        );
        let mut other = BTreeMap::new();
        cells(&root, 18, &mut other);
        assert_eq!(other.get("5"), Some(&1));

        // A panel without the bag group is not renumbered.
        let without = source
            .split("[[root.children.children]]\nid = \"base_magicbag\"")
            .next()
            .unwrap();
        let mut parsed = layout::read(without.as_bytes()).unwrap();
        assert_eq!(
            rewrite_inventory(&mut parsed.root),
            Err("`base_cos` has no `base_magicbag`".into())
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
            ("election_plan", &["str_textsize"][..]),
            ("quest_map", &["txt_title"]),
            // Q-2511: a fifth class's captions, which no class of ours shows and nothing hides.
            (
                "char_seal_info",
                &[
                    "str_15",
                    "str_16",
                    "str_skill_1_5",
                    "str_skill_2_5",
                    "str_skill_3_5",
                ],
            ),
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
                as_drawn: &[],
            }
            .leave_out(&mut root, &mut Vec::new(), &mut Vec::new(), &mut driven);
            let left: Vec<&str> = root.children.iter().map(|child| child.id.as_str()).collect();
            assert_eq!(left, ["str_other"], "{window}");
            assert_eq!(driven.removed.len(), ids.len(), "{window}");
        }
        // Q-2448: a text dropped by name goes though the look has one at its path; a bound one stays, and a page
        // button that stays as drawn is kept.
        let text = |id: &str| {
            format!(
                "[[root.children]]\nid = \"{id}\"\nkind = \"text\"\nrect = [0, 0, 30, 15]\ntext = \"0\"\n\
                 font = {{ role = \"ui\", size = 9.0 }}\n"
            )
        };
        let body = format!(
            "kind = \"window\"\nrect = [0, 0, 400, 400]\n{}{}[[root.children]]\nid = \"btn_left\"\n\
             kind = \"button\"\nrect = [0, 0, 10, 10]\n",
            text("str_msg02"),
            text("str_msg01")
        );
        let look = node(&body);
        let mut root = node(&body);
        let mut driven = Driven::default();
        Undriven {
            bound: &BTreeSet::from([vec![1]]),
            looks: &[&look],
            dropped: &["str_msg02", "str_msg01"],
            as_drawn: &[],
        }
        .leave_out(&mut root, &mut Vec::new(), &mut Vec::new(), &mut driven);
        let left: Vec<&str> = root.children.iter().map(|child| child.id.as_str()).collect();
        assert_eq!(left, ["str_msg01", "btn_left"]);
        assert_eq!(driven.removed, BTreeSet::from(["str_msg02".to_owned()]));
    }

    /// MAP-198E item 5: every name a window's entry leaves out is gone from its written layout, at the root and inside
    /// a group the look has, whatever it is; nothing else goes.
    #[test]
    fn every_name_left_out_by_name_is_gone() {
        let control = |id: &str, kind: &str, path: &str| {
            let extra = if kind == "text" {
                "text = \"0\"\nfont = { role = \"ui\", size = 9.0 }\n"
            } else {
                ""
            };
            format!("[[{path}]]\nid = \"{id}\"\nkind = \"{kind}\"\nrect = [0, 0, 30, 15]\n{extra}")
        };
        for (window, ids) in DROPPED {
            let mut body = String::from("kind = \"window\"\nrect = [0, 0, 400, 400]\n");
            for (n, id) in ids.iter().enumerate() {
                body += &control(id, ["text", "image", "window", "button"][n % 4], "root.children");
            }
            body += &control("str_other", "text", "root.children");
            body += &control("Group_kept", "window", "root.children");
            for id in *ids {
                body += &control(id, "text", "root.children.children");
            }
            let look = node(&format!(
                "kind = \"window\"\nrect = [0, 0, 400, 400]\n{}",
                control("Group_kept", "window", "root.children")
            ));
            let mut root = node(&body);
            let mut driven = Driven::default();
            Undriven {
                bound: &BTreeSet::new(),
                looks: &[&look],
                dropped: entries_of(DROPPED, window),
                as_drawn: &[],
            }
            .leave_out(&mut root, &mut Vec::new(), &mut Vec::new(), &mut driven);
            let left: Vec<&str> = root.children.iter().map(|child| child.id.as_str()).collect();
            assert_eq!(left, ["str_other", "Group_kept"], "{window}");
            assert!(root.children[1].children.is_empty(), "{window}");
            assert_eq!(driven.removed.len(), ids.len() * 2, "{window}");
        }
    }

    /// MAP-198E item 5 (Q-2470): a named group of images and unnamed texts, as a window's background with its title,
    /// stays and is listed; one with a named text in it is left out.
    #[test]
    fn q_2470_a_background_with_its_title_stays() {
        let child = |id: &str, kind: &str, path: &str| {
            let extra = match kind {
                "text" => "font = { role = \"ui\", size = 9.0 }\n",
                _ => "",
            };
            format!("[[{path}]]\nid = \"{id}\"\nkind = \"{kind}\"\nrect = [0, 0, 30, 15]\n{extra}")
        };
        let mut body = String::from("kind = \"window\"\nrect = [0, 0, 400, 400]\n");
        for group in ["Group_Background", "Group_Named"] {
            body += &child(group, "window", "root.children");
            body += &child("", "image", "root.children.children");
            body += &child(
                if group == "Group_Named" { "str_title" } else { "" },
                "text",
                "root.children.children",
            );
        }
        let mut root = node(&body);
        let mut driven = Driven::default();
        Undriven {
            bound: &BTreeSet::new(),
            looks: &[],
            dropped: &[],
            as_drawn: &[],
        }
        .leave_out(&mut root, &mut Vec::new(), &mut Vec::new(), &mut driven);
        let left: Vec<&str> = root.children.iter().map(|child| child.id.as_str()).collect();
        assert_eq!(left, ["Group_Background"]);
        assert_eq!(root.children[0].children.len(), 2);
        assert_eq!(driven.images, BTreeSet::from(["Group_Background".to_owned()]));
        assert_eq!(driven.removed, BTreeSet::from(["Group_Named".to_owned()]));
    }

    /// Q-2504: a left-out button's caption at the root goes with it; another button's, a bound one's and a nested one
    /// stay.
    #[test]
    fn q2504_a_left_out_button_takes_its_caption() {
        let child = |id: &str, kind: &str, path: &str| {
            let extra = match kind {
                "text" => "font = { role = \"ui\", size = 9.0 }\n",
                _ => "",
            };
            format!("[[{path}]]\nid = \"{id}\"\nkind = \"{kind}\"\nrect = [0, 0, 30, 15]\n{extra}")
        };
        let mut body = String::from("kind = \"window\"\nrect = [0, 0, 400, 400]\n");
        for (id, kind) in [
            ("btn_chr_seal", "button"),
            ("Text_chr_seal", "text"),
            ("btn_seal", "button"),
            ("Text_seal", "text"),
            ("Text_other", "text"),
            ("Group_row", "window"),
        ] {
            body += &child(id, kind, "root.children");
        }
        body += &child("Text_row", "text", "root.children.children");
        let mut root = node(&body);
        let mut driven = Driven::default();
        Undriven {
            bound: &BTreeSet::from([vec![2], vec![3], vec![5]]),
            looks: &[],
            dropped: &[],
            as_drawn: &[],
        }
        .leave_out(&mut root, &mut Vec::new(), &mut Vec::new(), &mut driven);
        let left: Vec<&str> = root.children.iter().map(|child| child.id.as_str()).collect();
        assert_eq!(left, ["btn_seal", "Text_seal", "Text_other", "Group_row"]);
        assert_eq!(
            driven.removed,
            BTreeSet::from(["btn_chr_seal".to_owned(), "Text_chr_seal".to_owned()])
        );
        assert!(captions("btn_chr_seal", "Text_CHR_seal"));
        assert!(
            !captions("btn_chr_seal", "btn_chr_seal")
                && !captions("btn_x", "Text_y")
                && !captions("btn", "text")
        );
    }

    /// Q-2507: a named button whose labels are all empty is found, at its path; one with a string, one without a
    /// label and an unnamed one are not.
    #[test]
    fn q2507_buttons_with_empty_labels() {
        let mut body = String::from("kind = \"window\"\nrect = [0, 0, 400, 400]\n");
        let text = "kind = \"text\"\nrect = [0, 0, 30, 15]\nfont = { role = \"ui\", size = 9.0 }\n";
        for (id, label) in [
            ("btn_blank", Some("")),
            ("btn_named", Some("ko.text.1")),
            ("btn_bare", None),
            ("", Some("")),
        ] {
            body += &format!("[[root.children]]\nid = \"{id}\"\nkind = \"button\"\nrect = [0, 0, 30, 15]\n");
            match label {
                Some("") => body += &format!("[[root.children.children]]\nid = \"text\"\n{text}"),
                Some(string) => {
                    body +=
                        &format!("[[root.children.children]]\nid = \"text\"\n{text}text = \"{string}\"\n");
                }
                None => {}
            }
        }
        let root = node(&body);
        let mut found = Vec::new();
        blank_buttons(&root, &mut Vec::new(), &mut found);
        assert_eq!(found, ["btn_blank"]);
    }

    /// NQP-020A (Q-2420): the root text `nqp.npc_names` names is the engine's, so its Korean sample is no reason to
    /// keep the look's; the same name further down is not.
    #[test]
    fn q2420_the_npc_s_name_text_is_written() {
        let korean = "text = { literal = \"\\uAC00\" }\nfont = { role = \"ui\", size = 9.0 }\n";
        let body = format!(
            "kind = \"window\"\nrect = [0, 0, 300, 300]\n[[root.children]]\nid = \"str_npcname\"\nkind = \"text\"\n\
             rect = [0, 0, 10, 10]\n{korean}[[root.children]]\nid = \"group\"\nkind = \"window\"\n\
             rect = [0, 0, 10, 10]\n[[root.children.children]]\nid = \"str_npcname\"\nkind = \"text\"\n\
             rect = [0, 0, 10, 10]\n{korean}"
        );
        let mut root = node(&body);
        let mut driven = Driven::default();
        Texts {
            bound: &BTreeSet::new(),
            window: "treasury",
            entries: &[],
            labelled: false,
            buttons: &[],
            named: &BTreeSet::new(),
            npc_name: Some(NPC_NAME),
        }
        .name(
            &mut root,
            &mut Vec::new(),
            &mut Vec::new(),
            Held::default(),
            &mut driven,
        );
        assert_eq!(driven.korean.as_deref(), Some("group/str_npcname"));
        assert!(driven.korean_rest.is_empty());
        let mut package = Package::default();
        add(
            &mut package,
            NPC_NAMES_FILE,
            "[nqp.npc_names]\ntreasury = 'str_npcname'\n",
        );
        assert_eq!(
            npc_name_of(&package, "treasury").unwrap().as_deref(),
            Some(NPC_NAME)
        );
        assert_eq!(npc_name_of(&package, "map_vote").unwrap(), None);
    }

    /// IWN-089A (Q-2414): a service window's run is its `group_fx`, the frames in their numbers' order and the cover
    /// where the group has one; a window without the group has none.
    #[test]
    fn q2414_a_later_service_window_s_run() {
        let mut body = String::from(
            "kind = \"window\"\nrect = [0, 0, 300, 300]\n[[root.children]]\nid = \"group_fx\"\nkind = \"window\"\n\
             rect = [0, 0, 100, 100]\n",
        );
        for id in [
            "group_img_load_10",
            "group_img_load_2",
            "img_cover",
            "group_img_load_0",
            "other",
        ] {
            body += &format!(
                "[[root.children.children]]\nid = \"{id}\"\nkind = \"window\"\nrect = [0, 0, 10, 10]\n"
            );
        }
        let run = service_run(&node(&body), false).unwrap();
        assert_eq!(run["group"].as_str(), Some("group_fx"));
        let frames: Vec<&str> = run["frames"]
            .as_array()
            .unwrap()
            .iter()
            .filter_map(Value::as_str)
            .collect();
        assert_eq!(
            frames,
            [
                "group_fx/group_img_load_0",
                "group_fx/group_img_load_2",
                "group_fx/group_img_load_10"
            ]
        );
        assert_eq!(run["cover"].as_str(), Some("group_fx/img_cover"));
        assert!(run.get("fade").is_none());
        let without = node("kind = \"window\"\nrect = [0, 0, 300, 300]\n");
        assert!(service_run(&without, true).is_none());
        // Q-2544: the cover's fade, with the cover only.
        let faded = service_run(&node(&body), true).unwrap();
        assert_eq!(faded["fade"].as_integer(), Some(5));
        let uncovered = node(&body.replace("img_cover", "img_other"));
        assert!(service_run(&uncovered, true).unwrap().get("fade").is_none());
    }

    /// Q-2544: the probe for the cover's fade takes a plain run and refuses a field the engine lacks, so it tells
    /// whether the pinned engine has the fade.
    #[test]
    fn q2544_the_run_fade_probe() {
        assert!(run_accepts(None));
        assert!(!run_accepts(Some(("not_a_run_field", Value::Integer(1)))));
    }

    /// CSC-110A (Q-2424): the later friends page's count names its string, which is added; taking them out leaves both
    /// files as they were, and without the files nothing is written.
    #[test]
    fn q2424_the_later_friends_count_goes_in_and_back() {
        assert!(friend_count_declared());
        let declaration = "\"ko.war.x\" = { text = \"{a}\", args = [\"a\"] }\n";
        let mut package = Package::default();
        add(&mut package, SOCIAL_FILE, "[friends]\nlimit = 1\n");
        package
            .add(vec![
                ValidatedAsset::source(STRINGS, AssetKind::Strings, Role::Client, declaration.into())
                    .unwrap(),
            ])
            .unwrap();
        let social: Table = toml::from_slice(&package.peek(SOCIAL_FILE).unwrap().bytes).unwrap();
        let keys = prepare_friend_count(&mut package).unwrap();
        assert_eq!(keys.len(), 1);
        let doc: Table = toml::from_slice(&package.peek(SOCIAL_FILE).unwrap().bytes).unwrap();
        assert_eq!(
            doc["friends"]["count_text"].as_str(),
            Some("ko.social.friend_count")
        );
        // The string is a line of its own after the file's, which stays as it was, its declaration inline.
        let strings = String::from_utf8(package.peek(STRINGS).unwrap().bytes.clone()).unwrap();
        assert_eq!(
            strings,
            format!("{declaration}\"ko.social.friend_count\" = \"{{count}} / {{max}}\"\n")
        );
        prepare_friend_count(&mut package).unwrap();
        assert_eq!(package.peek(STRINGS).unwrap().bytes, strings.as_bytes());
        for key in &keys {
            take_key(&mut package, key).unwrap();
        }
        assert_eq!(
            toml::from_slice::<Table>(&package.peek(SOCIAL_FILE).unwrap().bytes).unwrap(),
            social
        );
        assert!(prepare_friend_count(&mut Package::default()).unwrap().is_empty());
    }

    /// IWN-083A (MAP-416, Q-2597): the later trade window's list names itself and its string, which is added; taking the
    /// key out leaves the item file as it was, and without it nothing is written.
    #[test]
    fn q2597_the_later_trade_log_goes_in_and_back() {
        let mut package = Package::default();
        add(&mut package, CELLS_FILE, "[trade]\nmoney_above = 50\n");
        package
            .add(vec![
                ValidatedAsset::source(STRINGS, AssetKind::Strings, Role::Client, String::new()).unwrap(),
            ])
            .unwrap();
        let before: Table = toml::from_slice(&package.peek(CELLS_FILE).unwrap().bytes).unwrap();
        let keys = prepare_trade_log(&mut package).unwrap();
        assert_eq!(keys.len(), 1);
        let doc: Table = toml::from_slice(&package.peek(CELLS_FILE).unwrap().bytes).unwrap();
        assert_eq!(doc["trade"]["log"]["list"].as_str(), Some("list_iteminfo"));
        assert_eq!(doc["trade"]["log"]["text"].as_str(), Some("ko.trade.registered"));
        assert_eq!(doc["trade"]["money_above"].as_integer(), Some(50));
        let strings = String::from_utf8(package.peek(STRINGS).unwrap().bytes.clone()).unwrap();
        assert_eq!(strings, "\"ko.trade.registered\" = \"{item} registered\"\n");
        for key in &keys {
            take_key(&mut package, key).unwrap();
        }
        assert_eq!(
            toml::from_slice::<Table>(&package.peek(CELLS_FILE).unwrap().bytes).unwrap(),
            before
        );
        assert!(prepare_trade_log(&mut Package::default()).unwrap().is_empty());
    }

    /// FAM-032A (Q-2416): the later familiar pages' model area goes in and the familiar's picture is "", and taking them
    /// out puts the look's back as they were.
    #[test]
    fn q2416_the_later_familiar_model_s_keys_go_back() {
        let look = "[fam.windows.familiar_state.ids]\nimg_familiar = 'img_pet'\n\
                    [fam.windows.familiar_items.ids]\nimg_familiar = 'img_pet'\n";
        let mut package = Package::default();
        add(&mut package, COMPANIONS_FILE, look);
        let before: Table = toml::from_slice(&package.peek(COMPANIONS_FILE).unwrap().bytes).unwrap();
        let keys = prepare_model_area(&mut package, &FAMILIAR_PAGES, false).unwrap();
        assert_eq!(keys.len(), 4);
        let doc: Table = toml::from_slice(&package.peek(COMPANIONS_FILE).unwrap().bytes).unwrap();
        for window in FAMILIAR_PAGES {
            assert_eq!(doc["fam"]["model_area"][window].as_str(), Some("area_pet"));
            assert_eq!(
                doc["fam"]["windows"][window]["ids"]["img_familiar"].as_str(),
                Some("")
            );
        }
        // One page kept with the look's layout gets the look's values back; the other keeps the later ones.
        for key in keys.iter().filter(|key| key.window == "familiar_items") {
            take_key(&mut package, key).unwrap();
        }
        let doc: Table = toml::from_slice(&package.peek(COMPANIONS_FILE).unwrap().bytes).unwrap();
        assert!(doc["fam"]["model_area"].get("familiar_items").is_none());
        assert_eq!(
            doc["fam"]["windows"]["familiar_items"]["ids"]["img_familiar"].as_str(),
            Some("img_pet")
        );
        assert_eq!(
            doc["fam"]["model_area"]["familiar_state"].as_str(),
            Some("area_pet")
        );
        for key in keys.iter().filter(|key| key.window == "familiar_state") {
            take_key(&mut package, key).unwrap();
        }
        // The model area's table, which only these keys were in, goes with them.
        let after: Table = toml::from_slice(&package.peek(COMPANIONS_FILE).unwrap().bytes).unwrap();
        assert_eq!(after, before);
        // Without the file nothing is written.
        assert!(
            prepare_model_area(&mut Package::default(), &FAMILIAR_PAGES, false)
                .unwrap()
                .is_empty()
        );
    }

    /// FAM-032A (Q-2567): the later familiar pages' model view is one key for both pages: it stays while either page
    /// is drawn with the later layout, and goes when both keep the look's.
    #[test]
    fn q2567_the_later_familiar_model_s_view_is_shared() {
        let mut package = Package::default();
        add(
            &mut package,
            COMPANIONS_FILE,
            "[fam.windows.familiar_state.ids]\nimg_familiar = 'img_pet'\n",
        );
        let before: Table = toml::from_slice(&package.peek(COMPANIONS_FILE).unwrap().bytes).unwrap();
        let keys = prepare_model_area(&mut package, &FAMILIAR_PAGES, true).unwrap();
        assert_eq!(keys.len(), 5);
        let doc: Table = toml::from_slice(&package.peek(COMPANIONS_FILE).unwrap().bytes).unwrap();
        let preview = &doc["fam"]["preview"];
        assert_eq!(preview["fit"].as_float(), Some(1.25));
        assert_eq!(preview["pitch"].as_float(), Some(11.31));
        assert_eq!(preview["filter"].as_str(), Some("point"));
        assert_eq!(preview["light"]["colour"].as_integer(), Some(0xFFFF_FFFF));
        assert_eq!(preview["light"]["by_height"].as_float(), Some(2.0));
        assert_eq!(preview["light"]["support"].as_bool(), Some(true));
        let view = keys.iter().find(|key| key.path == ["fam", "preview"]).unwrap();
        assert!(view.used(|window| window == "familiar_items"));
        assert!(view.used(|window| window == "familiar_state"));
        assert!(!view.used(|_| false));
        // Only familiar_state drawn with the later layout: familiar_items' own keys go, the shared view stays.
        for key in keys
            .iter()
            .filter(|key| !key.used(|window| window == "familiar_state"))
        {
            take_key(&mut package, key).unwrap();
        }
        let doc: Table = toml::from_slice(&package.peek(COMPANIONS_FILE).unwrap().bytes).unwrap();
        assert!(doc["fam"].get("preview").is_some());
        assert!(doc["fam"]["model_area"].get("familiar_items").is_none());
        assert_eq!(
            doc["fam"]["model_area"]["familiar_state"].as_str(),
            Some("area_pet")
        );
        for key in &keys {
            take_key(&mut package, key).unwrap();
        }
        let after: Table = toml::from_slice(&package.peek(COMPANIONS_FILE).unwrap().bytes).unwrap();
        assert_eq!(after, before);
    }

    /// NQP-049A (Q-2545): the later tracker's names and values replace the look's, and taking them out puts the look's
    /// back as they were.
    #[test]
    fn q2545_the_later_tracker_s_keys_go_back() {
        let look = "[nqp.tracker]\nmax = 4\ncolours = { title = 1, title_ready = 2, line = 3, line_ready = 4 }\n\
                    [nqp.windows.quest_tracker.ids]\ntxt_line = 'szText'\nbtn_line_title = ''\n";
        let mut package = Package::default();
        add(&mut package, NPC_NAMES_FILE, look);
        let before: Table = toml::from_slice(&package.peek(NPC_NAMES_FILE).unwrap().bytes).unwrap();
        let keys = prepare_tracker(&mut package).unwrap();
        assert_eq!(keys.len(), 14);
        let doc: Table = toml::from_slice(&package.peek(NPC_NAMES_FILE).unwrap().bytes).unwrap();
        let tracker = &doc["nqp"]["tracker"];
        assert_eq!(tracker["max"].as_integer(), Some(100));
        assert_eq!(tracker["per_page"].as_integer(), Some(4));
        assert_eq!(tracker["starts_folded"].as_bool(), Some(false));
        assert_eq!(tracker["row_gap"].as_integer(), Some(2));
        assert_eq!(tracker["colours"]["title"].as_integer(), Some(0xff5c_b9fe));
        let ids = &doc["nqp"]["windows"]["quest_tracker"]["ids"];
        assert_eq!(ids["text_page"].as_str(), Some("str_pagenum"));
        assert_eq!(ids["img_back"].as_str(), Some("img_bakground"));
        assert_eq!(ids["txt_line"].as_str(), Some("szText"));
        for key in &keys {
            take_key(&mut package, key).unwrap();
        }
        let after: Table = toml::from_slice(&package.peek(NPC_NAMES_FILE).unwrap().bytes).unwrap();
        assert_eq!(after, before);
        // Without the file nothing is written.
        assert!(prepare_tracker(&mut Package::default()).unwrap().is_empty());
    }

    /// MAP-198F: a later key goes in once and comes out alone, keeping what other steps wrote to the file since.
    #[test]
    fn later_keys_come_out_alone() {
        let mut package = Package::default();
        add(
            &mut package,
            REPORT_FILE,
            "[wkc.report]\nfields = { target = 'ko.text.1' }\n",
        );
        let path = ["wkc", "report", "votes"];
        assert!(put_key(&mut package, REPORT_FILE, &path, Value::String("selected".into())).unwrap());
        assert!(!put_key(&mut package, REPORT_FILE, &path, Value::String("rows".into())).unwrap());
        let doc: Table = toml::from_slice(&package.peek(REPORT_FILE).unwrap().bytes).unwrap();
        assert_eq!(doc["wkc"]["report"]["votes"].as_str(), Some("selected"));
        // Another step's value in the same table, written after.
        assert!(
            put_key(
                &mut package,
                REPORT_FILE,
                &["wkc", "report", "later"],
                Value::Boolean(true)
            )
            .unwrap()
        );
        let key = LaterKey {
            window: REPORT_CHECK,
            file: REPORT_FILE,
            path: path.iter().map(|part| (*part).to_owned()).collect(),
            before: None,
            with: Vec::new(),
        };
        take_key(&mut package, &key).unwrap();
        let doc: Table = toml::from_slice(&package.peek(REPORT_FILE).unwrap().bytes).unwrap();
        assert!(doc["wkc"]["report"].get("votes").is_none());
        assert_eq!(
            doc["wkc"]["report"]["fields"]["target"].as_str(),
            Some("ko.text.1")
        );
        assert_eq!(doc["wkc"]["report"]["later"].as_bool(), Some(true));
        assert!(!put_key(&mut package, "profile/missing.toml", &path, Value::Boolean(true)).unwrap());
    }

    /// Q-2421: the report window's other rows' vote counts are hidden; the first row's stays. Q-2519: the votes line
    /// is blank and stays visible. Q-2555: the reporter's line is hidden.
    #[test]
    fn q2421_the_later_report_window_s_rows() {
        let mut body = String::from("kind = \"window\"\nrect = [0, 0, 300, 300]\n");
        for id in [
            "text_agree0",
            "text_agree1",
            "text_agree2",
            "text_opposite0",
            "text_opposite1",
            "text_opposite2",
            "text_reporting",
        ] {
            body += &format!(
                "[[root.children]]\nid = \"{id}\"\nkind = \"text\"\nrect = [0, 0, 10, 10]\n\
                 font = {{ role = \"ui\", size = 9.0 }}\n"
            );
        }
        let rows = node(&body);
        body += "[[root.children]]\nid = \"text_yesno\"\nkind = \"text\"\nrect = [0, 0, 10, 10]\n\
                 text = { literal = \"x\" }\nfont = { role = \"ui\", size = 9.0 }\n";
        assert!(windows::rewrite_report_check(&mut rows.clone()).is_err());
        // Q-2519: with the engine's votes line, every row's counts are hidden and the line keeps its text for the engine.
        let mut root = node(&body);
        windows::rewrite_report_check_with(&mut root, true).unwrap();
        assert_eq!(root.children.iter().filter(|child| child.hidden).count(), 7);
        let yesno = root
            .children
            .iter()
            .find(|child| child.id == "text_yesno")
            .unwrap();
        assert!(matches!(&yesno.kind, layout::NodeKind::Text(text) if text.text.is_some()) && !yesno.hidden);
        let mut root = node(&body);
        windows::rewrite_report_check_with(&mut root, false).unwrap();
        let yesno = root
            .children
            .iter()
            .find(|child| child.id == "text_yesno")
            .unwrap();
        assert!(matches!(&yesno.kind, layout::NodeKind::Text(text) if text.text.is_none()) && !yesno.hidden);
        let hidden: Vec<&str> = root
            .children
            .iter()
            .filter(|child| child.hidden)
            .map(|child| child.id.as_str())
            .collect();
        // Q-2555: the reporter's line, which lies over the subject's, is hidden too.
        assert_eq!(
            hidden,
            [
                "text_agree1",
                "text_agree2",
                "text_opposite1",
                "text_opposite2",
                "text_reporting"
            ]
        );
    }

    /// Q-2433: the later target bar's name is `text_target`, and each bar group keeps its first layer as a progress bar
    /// of its back and fill, without the trailing fill or the other layers.
    #[test]
    fn q2433_the_later_target_bar_s_bars() {
        let image = |role: u32| {
            format!(
                "[[root.children.children.children]]\nkind = \"image\"\nrect = [0, 0, 20, 4]\nrole = {role}\n\
                 texture = \"ui/bar.ktx2\"\nuv = [0.0, 0.0, 20.0, 4.0]\n"
            )
        };
        let mut body = String::from(
            "kind = \"window\"\nrect = [0, 0, 300, 100]\n[[root.children]]\nid = \"name\"\nkind = \"text\"\n\
             rect = [0, 0, 100, 10]\nfont = { role = \"ui\", size = 9.0 }\n",
        );
        for (group, bar) in windows::TARGET_BARS {
            body +=
                &format!("[[root.children]]\nid = \"{group}\"\nkind = \"window\"\nrect = [10, 20, 30, 24]\n");
            let other = format!("{}1", bar.trim_end_matches('0'));
            for id in [other.as_str(), bar] {
                body += &format!(
                    "[[root.children.children]]\nid = \"{id}\"\nkind = \"window\"\nrect = [0, 0, 20, 4]\n"
                );
                for role in [0, 2, 1] {
                    body += &image(role);
                }
            }
        }
        let drawn = node(&body);
        // Q-2514: with the engine's trail, each bar keeps its trail (role 2) as well.
        let mut root = drawn.clone();
        windows::rewrite_target_bar_with(&mut root, true).unwrap();
        for (group, _) in windows::TARGET_BARS {
            let group = &root.children[child_at(&root, group).unwrap()];
            let roles: Vec<u32> = group.children[0].children.iter().map(|part| part.role).collect();
            assert_eq!(roles, [0, 2, 1]);
        }
        let mut root = drawn;
        windows::rewrite_target_bar_with(&mut root, false).unwrap();
        assert_eq!(root.children[0].id, "text_target");
        for (group, bar) in windows::TARGET_BARS {
            let group = &root.children[child_at(&root, group).unwrap()];
            assert_eq!(group.children.len(), 1);
            let kept = &group.children[0];
            assert_eq!(kept.id, bar);
            assert!(matches!(
                kept.kind,
                layout::NodeKind::Progress {
                    direction: layout::FillDirection::Right
                }
            ));
            let roles: Vec<u32> = kept.children.iter().map(|part| part.role).collect();
            assert_eq!(roles, [0, 1]);
        }
        let names = windows::target_bar_names();
        assert_eq!(names[0], "name");
        assert_eq!(names.len(), 4);
    }

    /// Q-2433 (HUD-052A): the target bar's frames in the HUD profile, as the engine reads them, and `target_frames`
    /// from the monster table's fifth column where it isn't 0; both taken out again.
    #[test]
    fn q2433_the_later_target_bar_s_frames() {
        let frames = BTreeMap::from([(9001, 0), (9002, 2), (9003, 11)]);
        let mut package = Package::default();
        add(&mut package, CHAT_FILE, "[target]\nhp_poll = 2.0\n");
        // Q-2518: the emblems' ids as the index maps them; written only when the package has both.
        let marks: Vec<(i64, Option<AssetId>)> =
            [(1, "ko/symbol/nation_1.ktx2"), (2, "ko/symbol/nation_2.ktx2")]
                .map(|(nation, id)| (nation, Some(id.parse().unwrap())))
                .to_vec();
        package
            .add(vec![crate::look::tests::texture(
                marks[0].1.as_ref().unwrap().as_str(),
                9,
            )])
            .unwrap();
        assert!(prepare_target_bar(Some(&frames), &marks, &mut package).unwrap());
        let hud: Table = toml::from_slice(&package.peek(CHAT_FILE).unwrap().bytes).unwrap();
        assert!(hud["target"]["frame"].get("nation_marks").is_none());
        restore_target_bar(&mut package).unwrap();
        package
            .add(vec![crate::look::tests::texture(
                marks[1].1.as_ref().unwrap().as_str(),
                9,
            )])
            .unwrap();
        assert!(prepare_target_bar(Some(&frames), &marks, &mut package).unwrap());
        assert!(!prepare_target_bar(Some(&frames), &marks, &mut package).unwrap());
        let hud: Table = toml::from_slice(&package.peek(CHAT_FILE).unwrap().bytes).unwrap();
        let written: Vec<(i64, &str)> = hud["target"]["frame"]["nation_marks"]
            .as_array()
            .unwrap()
            .iter()
            .map(|mark| {
                (
                    mark["nation"].as_integer().unwrap(),
                    mark["texture"].as_str().unwrap(),
                )
            })
            .collect();
        assert_eq!(
            written,
            [(1, "ko/symbol/nation_1.ktx2"), (2, "ko/symbol/nation_2.ktx2")]
        );
        // Q-2514: the trail's rate, taken out with the frame.
        assert_eq!(hud["target"]["trail_rate"].as_float(), Some(40.0));
        let schema = cs_profile::engine::profile_schema().unwrap();
        schema
            .entry("hud.target.frame")
            .unwrap()
            .ty
            .from_toml(&hud["target"]["frame"])
            .unwrap();
        assert_eq!(
            hud["target"]["frame"]["frames"].as_array().map(Vec::len),
            Some(12)
        );
        assert_eq!(hud["target"]["hp_poll"].as_float(), Some(2.0));
        let frames: Table = toml::from_slice(&package.peek(TARGET_FRAMES_FILE).unwrap().bytes).unwrap();
        let frames: Vec<(i64, i64)> = frames["row"]
            .as_array()
            .unwrap()
            .iter()
            .map(|row| {
                (
                    row["template"].as_integer().unwrap(),
                    row["frame"].as_integer().unwrap(),
                )
            })
            .collect();
        assert_eq!(frames, [(9002, 2), (9003, 11)]);
        // A later edit of the same file stays when the frames go.
        edit_hud(&mut package, |hud| {
            let mut hud = hud.clone();
            hud.insert("later".into(), Value::Boolean(true));
            hud
        })
        .unwrap();
        restore_target_bar(&mut package).unwrap();
        assert!(package.peek(TARGET_FRAMES_FILE).is_none());
        let hud: Table = toml::from_slice(&package.peek(CHAT_FILE).unwrap().bytes).unwrap();
        assert!(hud["target"].get("frame").is_none() && hud["target"].get("trail_rate").is_none());
        assert_eq!(hud["target"]["hp_poll"].as_float(), Some(2.0));
        assert_eq!(hud["later"].as_bool(), Some(true));
    }

    /// Q-2522: the found mark's frames are the ten pictures the stock client names (any case), and only when the
    /// package has every one.
    #[test]
    fn q2522_the_found_mark_s_frames() {
        let client = crate::test_support::Client::new();
        for n in 0..FOUND_FRAMES {
            client.file(&format!("Misc/RecastObject/Item_Search_{n:04}.dxt"), b"x");
        }
        let index = client.index();
        let mut package = Package::default();
        let ids: Vec<String> = (0..FOUND_FRAMES)
            .map(|n| format!("misc/recastobject/item_search_{n:04}.ktx2"))
            .collect();
        for id in &ids[1..] {
            package.add(vec![crate::look::tests::texture(id, 9)]).unwrap();
        }
        assert_eq!(found_frames(&index, &package).unwrap(), None);
        package
            .add(vec![crate::look::tests::texture(&ids[0], 9)])
            .unwrap();
        assert_eq!(found_frames(&index, &package).unwrap(), Some(ids));
        assert_eq!(
            found_frames(&crate::test_support::Client::new().index(), &package).unwrap(),
            None
        );
    }

    /// Q-2538: the found mark goes with the storage window's search, else with the inventory's once it is declared.
    #[test]
    fn q2538_the_found_mark_s_owner() {
        let registry = |windows: &[&str]| {
            Table::from_iter(
                windows
                    .iter()
                    .map(|w| ((*w).to_owned(), Value::Table(Table::new()))),
            )
        };
        assert_eq!(found_owner(&registry(&[STORAGE, INVENTORY]), true), Some(STORAGE));
        assert_eq!(found_owner(&registry(&[INVENTORY]), true), Some(INVENTORY));
        assert_eq!(found_owner(&registry(&[INVENTORY]), false), None);
        assert_eq!(found_owner(&registry(&[]), true), None);
        let keys: Vec<String> = INVENTORY_SEARCH
            .iter()
            .map(|(path, _)| format!("iwn.{}", path.join(".")))
            .collect();
        assert_eq!(
            keys,
            [
                "iwn.windows.inventory.ids.btn_search",
                "iwn.inventory.search_title",
                "iwn.inventory.search_text"
            ]
        );
        // The pin either declares both texts or neither.
        let schema = cs_profile::engine::profile_schema().unwrap();
        assert_eq!(
            schema.entry("iwn.inventory.search_text").is_some(),
            inventory_search_declared()
        );
    }

    /// Q-2497: the palette's file names the line for an all-black colour, which the pinned engine takes.
    #[test]
    fn q2497_the_palette_s_black_refused_line() {
        let mut package = Package::default();
        add(&mut package, PALETTE_FILE, "[wkc.cloak]\ngrade = 'ko.text.1'\n");
        assert!(prepare_palette(&mut package).unwrap().is_some());
        let doc: Table = toml::from_slice(&package.peek(PALETTE_FILE).unwrap().bytes).unwrap();
        let line = &doc["wkc"]["cloak"]["black_refused"];
        assert_eq!(line.as_str(), Some("ko.text.44692"));
        assert_eq!(doc["wkc"]["cloak"]["grade"].as_str(), Some("ko.text.1"));
        let schema = cs_profile::engine::profile_schema().unwrap();
        schema
            .entry("wkc.cloak.black_refused")
            .unwrap()
            .ty
            .from_toml(line)
            .unwrap();
    }

    /// Q-2525: the guide's hints by mode are the client's strings; one the client lacks is not written.
    #[test]
    fn q2525_the_guide_s_hints() {
        let mut package = Package::default();
        for (id, text) in [
            (
                STRINGS,
                "\"ko.text.44582\" = 'level'\n\"ko.text.44584\" = 'name'\n",
            ),
            (
                QUEST_STRINGS,
                "\"quests.guide.page\" = '{page:int} / {pages:int}'\n",
            ),
        ] {
            let table: Table = toml::from_str(text).unwrap();
            package
                .add(vec![
                    ValidatedAsset::toml(id, AssetKind::Strings, Role::Client, &table).unwrap(),
                ])
                .unwrap();
        }
        set_guide_hints(&mut package).unwrap();
        let strings: Table = toml::from_slice(&package.peek(QUEST_STRINGS).unwrap().bytes).unwrap();
        assert_eq!(strings["quests.guide.hint.level"].as_str(), Some("level"));
        assert_eq!(strings["quests.guide.hint.name"].as_str(), Some("name"));
        assert!(strings.get("quests.guide.hint.place").is_none());
        assert_eq!(
            strings["quests.guide.page"].as_str(),
            Some("{page:int} / {pages:int}")
        );
    }

    /// Q-2504: the later inn menu's seal row and the seal turned on, both put back with the files as they were.
    #[test]
    fn q2504_the_later_inn_menu_s_seal_row() {
        let mut package = Package::default();
        let menus: Table = toml::from_str(
            "[[row]]\nid = 3\nwindow = 'npc_menu_inn'\nchoices = [{ control = 'btn_seal', action = 'none' }]\n",
        )
        .unwrap();
        package
            .add(vec![
                ValidatedAsset::toml(MENUS_FILE, AssetKind::Table, Role::Client, &menus).unwrap(),
            ])
            .unwrap();
        add(&mut package, SEAL_FILE, "[char_seal]\nenabled = false\n");
        let before = prepare_inn(&mut package).unwrap().unwrap();
        let menus: Table = toml::from_slice(&package.peek(MENUS_FILE).unwrap().bytes).unwrap();
        let seal = &menus["row"][0]["choices"][1];
        assert_eq!(seal["control"].as_str(), Some("btn_chr_seal"));
        assert_eq!(seal["label_control"].as_str(), Some("Text_chr_seal"));
        assert_eq!(seal["action"].as_str(), Some("char_seal"));
        let extras: Table = toml::from_slice(&package.peek(SEAL_FILE).unwrap().bytes).unwrap();
        assert_eq!(extras["char_seal"]["enabled"].as_bool(), Some(true));
        restore(&mut package, Some(&before)).unwrap();
        let menus: Table = toml::from_slice(&package.peek(MENUS_FILE).unwrap().bytes).unwrap();
        assert_eq!(menus["row"][0]["choices"].as_array().map(Vec::len), Some(1));
        let extras: Table = toml::from_slice(&package.peek(SEAL_FILE).unwrap().bytes).unwrap();
        assert_eq!(extras["char_seal"]["enabled"].as_bool(), Some(false));
    }

    /// Q-2459: the helper's settings window for 2613's options page: the looting page fifth, with the familiar's loot
    /// count and money under it, no shadow or duplicate-sound toggle, and the volume and scale sliders bound.
    #[test]
    fn q2459_the_later_helper_options_page() {
        let mut window: Table = toml::from_str(include_str!("../settings/helper.toml")).unwrap();
        assert!(edit_options(&mut window).unwrap());
        let pages = window["pages"].as_array().unwrap();
        let looting = &pages[4];
        assert_eq!(pages.len(), 5);
        assert_eq!(looting["group"].as_str(), Some(windows::LOOTING));
        assert_eq!(looting["title"].as_str(), Some("ko.text.7357"));
        assert_eq!(looting["selector"]["entry"].as_integer(), Some(4));
        let controls = window["controls"].as_array().unwrap();
        let control = |path: &str| {
            controls
                .iter()
                .find(|row| row.get("control").and_then(Value::as_str) == Some(path))
        };
        assert!(control("group_option_grapic/btn_state_shadow").is_none());
        assert!(control("group_option_sound/btn_state_duplication").is_none());
        assert!(control("group_option_pet/btn_pet_count_loot").is_none());
        let money = control("group_option_Looting/edit_pet_loot_money").unwrap();
        assert_eq!(
            money["commit"].as_str(),
            Some("group_option_Looting/btn_pet_loot_money")
        );
        assert!(control("group_option_Looting/btn_pet_count_loot").is_some());
        assert!(control("group_option_pet/btn_pet_balloon").is_some());
        let scale = control("group_option_game/scroll_scale_rate").unwrap();
        assert_eq!(
            (scale["setting"].as_str(), scale["offset"].as_integer()),
            (Some("ui.scale"), Some(1))
        );
        let music = control("group_option_sound/btn_state_bgm_vol").unwrap();
        assert_eq!(music["setting"].as_str(), Some("audio.music_volume"));
        // SET-053: the frame-rate slider, where the engine takes `max_none`.
        let frame = control("group_option_grapic/scroll_frame");
        assert_eq!(frame.is_some(), windows::frame_slider_declared());
        let rows = options_controls_with(true);
        let frame = rows
            .iter()
            .find(|row| {
                row.get("control").and_then(Value::as_str) == Some("group_option_grapic/scroll_frame")
            })
            .unwrap();
        assert_eq!(frame["kind"].as_str(), Some("slider"));
        assert_eq!(frame["setting"].as_str(), Some("video.frame_cap"));
        assert_eq!(frame["positions"], Value::from(vec![30, 120]));
        assert_eq!(frame["max_none"].as_bool(), Some(true));
        assert_eq!(options_controls_with(false).len(), rows.len() - 1);
        // Without a familiar page nothing changes.
        let mut other = Table::from_iter([("pages".to_owned(), Value::Array(Vec::new()))]);
        assert!(!edit_options(&mut other).unwrap());
    }
}
