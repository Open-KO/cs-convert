//! MAP-198F (Q-2403): the entries of the later client's other redesigned windows. Each rewrites the later layout so that
//! every binding finds its control by name, as the look's does; "" leaves a binding out.

use cs_formats::layout::{self, LayoutNode};
use toml::{Table, Value};

use super::chat::shift;
use super::child_at;
use crate::profile::npc::party_row_ids;

/// The rows of the party window.
const PARTY_ROWS: usize = 8;
/// The party window's voice column, left of the rows, which moves out.
const VOICE_COLUMN: i32 = 171;

/// `party`: the HP layers (NQP-062), which 2613 has none of.
pub(super) const PARTY_BLANK: [&str; 24] = [
    "progress_hp_0_slow",
    "progress_hp_0_drop",
    "progress_hp_0_lasting",
    "progress_hp_1_slow",
    "progress_hp_1_drop",
    "progress_hp_1_lasting",
    "progress_hp_2_slow",
    "progress_hp_2_drop",
    "progress_hp_2_lasting",
    "progress_hp_3_slow",
    "progress_hp_3_drop",
    "progress_hp_3_lasting",
    "progress_hp_4_slow",
    "progress_hp_4_drop",
    "progress_hp_4_lasting",
    "progress_hp_5_slow",
    "progress_hp_5_drop",
    "progress_hp_5_lasting",
    "progress_hp_6_slow",
    "progress_hp_6_drop",
    "progress_hp_6_lasting",
    "progress_hp_7_slow",
    "progress_hp_7_drop",
    "progress_hp_7_lasting",
];
/// `quest_complete`: the ready picture of each row; 2613's rows are text only.
pub(super) const QUEST_COMPLETE_BLANK: [&str; 10] = [
    "group_0/img_msg_0",
    "group_1/img_msg_1",
    "group_2/img_msg_2",
    "group_3/img_msg_3",
    "group_4/img_msg_4",
    "group_5/img_msg_5",
    "group_6/img_msg_6",
    "group_7/img_msg_7",
    "group_8/img_msg_8",
    "group_9/img_msg_9",
];

/// `party`: the root's controls with no counterpart: voice chat, the meter, the commander's zoom, the ranks, the
/// leader's menu and the rejoin button.
const PARTY_OUT: [&str; 12] = [
    "img_voice",
    "btn_voice",
    "base_option",
    "btn_metertoggle",
    "btn_metertotal",
    "btn_commander_zoom",
    "Base_Rank",
    "Base_menu",
    "auto_rejoin",
    "base_Voice",
    "img_soundrev",
    "meterbar",
];
/// `party`: a row's controls with no counterpart: the small background (the second state of `bg_normal`), the selection
/// frame and the teleport check.
const PARTY_ROW_OUT: [&str; 4] = ["bg_small", "base_choice", "BtnCheckTP", "meterbar"];

/// `shop` (Q-2413): the buy and the sell tab, each a mode of the basket (IWN-063A), and the button in each that leads
/// into the other mode with its commit button.
const SHOP_TABS: [(&str, &str, &str); 2] = [
    ("base_tab_itembuy", "btn_tab_item_sell", "btn_buy"),
    ("base_tab_itemsell", "btn_tab_item_buy", "btn_sell"),
];
/// `shop`: the second currency's picture, in each tab.
const SHOP_OUT: [&str; 1] = ["img_realmpoint"];
/// `shop`: the stem of the basket's cells, the areas between the tabs and the bag, which share their numbers with the
/// shop's and the bag's.
const BASKET_CELL: &str = "basket_";
/// The stem of the basket's count texts: each has a name of its own, apart from its cell's, since a path finds the
/// last control of a name (Q-2583).
const BASKET_COUNT: &str = "basket_count_";
const BASKET_CELLS: usize = 14;
/// The first of the basket's count texts in the later file, one for each cell in its order (Q-2413).
const BASKET_COUNTS: usize = 200;

fn ids(stem: &str, count: usize) -> Vec<String> {
    (0..count).map(|n| format!("{stem}{n}")).collect()
}

/// The child `id` of `parent`, removed.
fn take(parent: &mut LayoutNode, id: &str) -> Result<LayoutNode, String> {
    let at = child_at(parent, id)?;
    Ok(parent.children.remove(at))
}

/// Puts the children of the root's group `id` in its place, at their places in the root.
pub(super) fn lift(root: &mut LayoutNode, id: &str) -> Result<(), String> {
    let at = child_at(root, id)?;
    let group = root.children.remove(at);
    let [dx, dy, ..] = group.rect;
    for (n, mut child) in group.children.into_iter().enumerate() {
        shift(&mut child, dx, dy);
        root.children.insert(at + n, child);
    }
    Ok(())
}

/// Moves `parent`'s child `id` out of it into `parent`'s own parent, at the same place, after `parent`.
fn move_out(root: &mut LayoutNode, parent: &str, id: &str) -> Result<(), String> {
    let at = child_at(root, parent)?;
    let [dx, dy, ..] = root.children[at].rect;
    let mut child = take(&mut root.children[at], id)?;
    shift(&mut child, dx, dy);
    root.children.insert(at + 1, child);
    Ok(())
}

pub(super) fn rename(parent: &mut LayoutNode, from: &str, to: &str) -> Result<(), String> {
    let at = child_at(parent, from)?;
    parent.children[at].id = to.to_owned();
    Ok(())
}

/// Removes the root's children whose IDs are in `out` or, for an ID ending in a letter, start with it and go on with
/// a digit.
pub(super) fn remove_ids(parent: &mut LayoutNode, out: &[&str]) {
    parent.children.retain(|child| {
        let id = child.id.to_ascii_lowercase();
        !out.iter().any(|out| {
            let out = out.to_ascii_lowercase();
            id == out
                || id
                    .strip_prefix(&out)
                    .is_some_and(|rest| !rest.is_empty() && rest.bytes().all(|b| b.is_ascii_digit()))
        })
    });
}

/// A button `id` on the first part's place, whose pictures are the parts, each with its role (LAY: 0 normal, 1
/// pressed, 2 hover, 3 disabled).
fn button_of(id: &str, parts: Vec<(LayoutNode, u32)>) -> LayoutNode {
    let mut button = parts[0].0.clone();
    let [x, y, ..] = button.rect;
    button.kind = layout::NodeKind::Button {
        mode: layout::ButtonMode::Push,
        hit: None,
    };
    button.id = id.to_owned();
    button.role = 0;
    button.children = parts
        .into_iter()
        .map(|(mut part, role)| {
            shift(&mut part, -x, -y);
            part.id = String::new();
            part.role = role;
            part
        })
        .collect();
    button
}

/// Removes the root's children `ids`; returns the first one's place, their joint rectangle and the nodes in order.
fn take_rows(root: &mut LayoutNode, ids: &[String]) -> Result<(usize, [i32; 4], Vec<LayoutNode>), String> {
    let mut at = usize::MAX;
    let mut rect = [i32::MAX, i32::MAX, i32::MIN, i32::MIN];
    let mut nodes = Vec::new();
    for id in ids {
        let here = child_at(root, id)?;
        at = at.min(here);
        let node = root.children.remove(here);
        for side in 0..2 {
            rect[side] = rect[side].min(node.rect[side]);
            rect[side + 2] = rect[side + 2].max(node.rect[side + 2]);
        }
        nodes.push(node);
    }
    Ok((at, rect, nodes))
}

/// A list `id` on `rect`, with the text `sample`'s font and colour.
fn list_like(id: &str, sample: &LayoutNode, rect: [i32; 4]) -> Result<LayoutNode, String> {
    let layout::NodeKind::Text(text) = &sample.kind else {
        return Err(format!("`{}` is not a text", sample.id));
    };
    let mut list = sample.clone();
    list.kind = layout::NodeKind::List {
        font: text.font.clone(),
        row_colour: text.colour,
    };
    list.id = id.to_owned();
    list.rect = rect;
    list.children.clear();
    Ok(list)
}

/// The root's rectangle shrunk or grown to its children, from its own top left corner.
fn fit_root(root: &mut LayoutNode) {
    let right = root.children.iter().map(|child| child.rect[2]).max().unwrap_or(0);
    let bottom = root.children.iter().map(|child| child.rect[3]).max().unwrap_or(0);
    root.rect[2] = root.rect[0] + right;
    root.rect[3] = root.rect[1] + bottom;
}

pub(super) fn party_names() -> Vec<String> {
    let mut names = vec!["btn_party".to_owned()];
    for n in 0..PARTY_ROWS {
        names.push(format!("Base_Party{n}"));
        for id in [
            "progress_hp",
            "progress_mp",
            "btn_up",
            "btn_down",
            "area",
            "str_name",
        ] {
            names.push(format!("Base_Party{n}/{id}"));
        }
    }
    names
}

/// `party`: each row's controls on the root with the row's number, the row's art in `area_N` (hidden with the row),
/// the controls without a counterpart left out, and the rows' column moved to the left edge.
pub(super) fn rewrite_party(root: &mut LayoutNode) -> Result<(), String> {
    remove_ids(root, &PARTY_OUT);
    for n in 0..PARTY_ROWS {
        let at = child_at(root, &format!("Base_Party{n}"))?;
        let mut row = root.children.remove(at);
        let [dx, dy, right, bottom] = row.rect;
        remove_ids(&mut row, &PARTY_ROW_OUT);
        // The class area, the MP bar and the row's area are named as the profile's IDs map them.
        let [(_, class), (_, mp), (_, row_area)] = party_row_ids(n);
        for (from, to) in [
            ("progress_hp", format!("progress_hp_{n}")),
            ("progress_mp", mp),
            ("btn_up", format!("btn_up_{n}")),
            ("btn_down", format!("btn_down_{n}")),
            ("area", class.clone()),
        ] {
            rename(&mut row, from, &to)?;
        }
        let name_at = child_at(&row, "str_name")?;
        let mut name = row.children.remove(name_at);
        let mut label = name.clone();
        shift(&mut label, -name.rect[0], -name.rect[1]);
        label.id = String::new();
        name.kind = layout::NodeKind::Static;
        name.id = format!("static_name_{n}");
        name.children = vec![label];
        row.children.insert(name_at, name);
        // The art: the unnamed images and the named groups of images (`bg_normal`), flattened into the area.
        let mut area = row.children[child_at(&row, &class)?].clone();
        area.id = row_area;
        area.rect = [0, 0, right - dx, bottom - dy];
        area.children.clear();
        let mut kept = Vec::new();
        for child in std::mem::take(&mut row.children) {
            if matches!(child.kind, layout::NodeKind::Image { .. }) && child.id.is_empty() {
                area.children.push(child);
            } else if matches!(child.kind, layout::NodeKind::Window { .. })
                && !child.children.is_empty()
                && super::only_images(&child)
            {
                let [x, y, ..] = child.rect;
                for mut image in child.children {
                    shift(&mut image, x, y);
                    area.children.push(image);
                }
            } else {
                kept.push(child);
            }
        }
        row.children = std::iter::once(area).chain(kept).collect();
        for (k, mut child) in row.children.into_iter().enumerate() {
            shift(&mut child, dx, dy);
            root.children.insert(at + k, child);
        }
    }
    for child in &mut root.children {
        shift(child, -VOICE_COLUMN, 0);
    }
    root.children.retain(|child| child.rect[2] > 0);
    fit_root(root);
    Ok(())
}

pub(super) fn shop_names() -> Vec<String> {
    let mut names: Vec<String> = [
        "base_tab_itembuy",
        "base_tab_itemsell",
        "string_page",
        "string_max_page",
    ]
    .map(str::to_owned)
    .to_vec();
    for id in ["text_weight", "text_mypoint", "img_noah"] {
        names.push(format!("base_tab_itembuy/{id}"));
    }
    names
}

/// `shop` (Q-2413): both tabs with the basket. In each tab the carried money is `string_item_name` and the money
/// picture the money button, and the second currency's picture is left out; the basket's cells and their counts take
/// unique names, each count apart from its cell's (Q-2583). The page texts stay as the file has them (Q-2461) and the
/// heading is empty.
pub(super) fn rewrite_shop(root: &mut LayoutNode) -> Result<(), String> {
    for (tab, _, _) in SHOP_TABS {
        let at = child_at(root, tab)?;
        let group = &mut root.children[at];
        remove_ids(group, &SHOP_OUT);
        rename(group, "text_mypoint", "string_item_name")?;
        let at = child_at(group, "img_noah")?;
        let picture = group.children.remove(at);
        group
            .children
            .insert(at, button_of("btn_gold", vec![(picture, 0)]));
    }
    let [_, top, _, bottom] = root.children[child_at(root, SHOP_TABS[0].0)?].rect;
    let (mut cells, mut counts) = (0, 0);
    for child in &mut root.children {
        let Ok(number) = child.id.parse::<usize>() else {
            continue;
        };
        if child.rect[1] < top || child.rect[3] > bottom {
            continue;
        }
        // Q-2583: a cell and its count text have names of their own.
        match child.kind {
            layout::NodeKind::Area { .. } if number < BASKET_CELLS => {
                child.id = format!("{BASKET_CELL}{number}");
                cells += 1;
            }
            layout::NodeKind::Text(_) if (BASKET_COUNTS..BASKET_COUNTS + BASKET_CELLS).contains(&number) => {
                child.id = format!("{BASKET_COUNT}{}", number - BASKET_COUNTS);
                counts += 1;
            }
            _ => {}
        }
    }
    if (cells, counts) != (BASKET_CELLS, BASKET_CELLS) {
        return Err(format!(
            "the shop's basket has {cells} cells and {counts} counts, not {BASKET_CELLS} of each"
        ));
    }
    // Q-2413: the heading is a points shop's, and empty in an ordinary one.
    let at = child_at(root, SHOP_HEADING)?;
    let layout::NodeKind::Text(text) = &mut root.children[at].kind else {
        return Err(format!("`{SHOP_HEADING}` is not a text"));
    };
    text.text = None;
    Ok(())
}

/// `mall` (Q-2458): the shop's own column, whose file the mall takes a second copy of (MAP-198's 12).
pub(super) const SHOP_COLUMN: usize = 13;
/// `mall` (Q-2458): the purchase tab it keeps, what goes from it, the title's program text, and the balance's string,
/// its picture standing for the words.
const MALL_TAB: &str = "base_tab_itembuy";
const MALL_TAB_OUT: [&str; 6] = [
    "btn_tab_item_sell",
    "btn_buy",
    "btn_refresh",
    "text_totalpoint",
    "text_totalmsg",
    "text_information",
];
const MALL_HIDDEN: &str = "img_noah";
const MALL_TITLE: u32 = 18304;
pub(super) const MALL_BALANCE: (&str, &str) = ("items.mall.balance", "{balance:int:grouped}");

pub(super) fn mall_names() -> Vec<String> {
    let mut names: Vec<String> = [
        MALL_TAB,
        SHOP_TABS[1].0,
        "string_page",
        "string_max_page",
        SHOP_HEADING,
    ]
    .map(str::to_owned)
    .to_vec();
    for id in ["text_mypoint", "img_realmpoint", "text_weight", MALL_HIDDEN] {
        names.push(format!("{MALL_TAB}/{id}"));
    }
    names
}

/// `mall` (Q-2458): the shop's file as a points shop. Only the purchase tab stays, without the basket's controls
/// and with the money picture hidden; the basket's cells and their counts go, the mall selling one offer at a time.
/// The page number is one text, without the "/" and the page count (Q-2461), and the title is the mall's.
pub(super) fn rewrite_mall(root: &mut LayoutNode) -> Result<(), String> {
    let [_, top, _, bottom] = root.children[child_at(root, MALL_TAB)?].rect;
    remove_ids(root, &[SHOP_TABS[1].0]);
    let at = child_at(root, MALL_TAB)?;
    let tab = &mut root.children[at];
    remove_ids(tab, &MALL_TAB_OUT);
    let at = child_at(tab, MALL_HIDDEN)?;
    tab.children[at].hidden = true;
    let before = root.children.len();
    root.children.retain(|child| {
        !(matches!(
            child.kind,
            layout::NodeKind::Area { .. } | layout::NodeKind::Text(_)
        ) && child.rect[1] >= top
            && child.rect[3] <= bottom
            && child.id.parse::<usize>().is_ok())
    });
    let gone = before - root.children.len();
    if gone != 2 * BASKET_CELLS {
        return Err(format!(
            "the shop's basket has {gone} cells and counts, not {}",
            2 * BASKET_CELLS
        ));
    }
    // Q-2461: the mall's pages aren't the file's twelve, so the "/" and the page count go and the page text takes
    // their place.
    let pages = take(root, "string_max_page")?;
    let page = child_at(root, "string_page")?;
    let [left, top, _, bottom] = root.children[page].rect;
    root.children.retain(|child| {
        !(child.id.is_empty()
            && matches!(child.kind, layout::NodeKind::Text(_))
            && child.rect[0] >= left
            && child.rect[2] <= pages.rect[2]
            && child.rect[1] < bottom
            && child.rect[3] > top)
    });
    let page = child_at(root, "string_page")?;
    root.children[page].rect[2] = pages.rect[2];
    set_text(root, SHOP_HEADING, Some(program_text(MALL_TITLE)))
}

/// `mall` (Q-2458): `mch.windows.mall`: the balance is the tab's points, the carried money and its button are "",
/// and the bindings search the root, then the tab, which holds the weight.
pub(super) fn mall_window() -> Table {
    let ids = Table::from_iter([
        (
            "text_balance".to_owned(),
            Value::String(format!("{MALL_TAB}/text_mypoint")),
        ),
        ("string_item_name".to_owned(), Value::String(String::new())),
        ("btn_gold".to_owned(), Value::String(String::new())),
    ]);
    let search = ["root", MALL_TAB].map(|group| Value::String(group.to_owned()));
    Table::from_iter([
        ("ids".to_owned(), Value::Table(ids)),
        ("search".to_owned(), Value::Array(search.to_vec())),
    ])
}

/// `shop` (IWN-063A, Q-2413): `iwn.shop.basket`, its cells in their own order and each mode's controls in its tab.
/// IWN-063A: the basket's binding; with `counts` (Q-2583), the count texts in the cells' order too.
pub(super) fn shop_basket(counts: bool) -> Value {
    let cells = (0..BASKET_CELLS)
        .map(|cell| Value::String(format!("{BASKET_CELL}{cell}")))
        .collect();
    let count_texts = (0..BASKET_CELLS)
        .map(|cell| Value::String(format!("{BASKET_COUNT}{cell}")))
        .collect();
    let mode = |(group, _, commit): (&str, &str, &str), (other, tab, _): (&str, &str, &str)| {
        let at = |id: &str| Value::String(format!("{group}/{id}"));
        Value::Table(Table::from_iter([
            ("group".to_owned(), Value::String(group.to_owned())),
            ("tab".to_owned(), Value::String(format!("{other}/{tab}"))),
            ("commit".to_owned(), at(commit)),
            ("clear".to_owned(), at("btn_refresh")),
            ("total".to_owned(), at("text_totalpoint")),
            ("label".to_owned(), at("text_totalmsg")),
            ("info".to_owned(), at("text_information")),
        ]))
    };
    let [buy, sell] = SHOP_TABS;
    let mut basket = Table::from_iter([
        ("cells".to_owned(), Value::Array(cells)),
        ("buy".to_owned(), mode(buy, sell)),
        ("sell".to_owned(), mode(sell, buy)),
    ]);
    if counts {
        basket.insert("counts".to_owned(), Value::Array(count_texts));
    }
    Value::Table(basket)
}

/// Whether the pinned engine takes the basket's `counts` (IWN-063A, Q-2583): the binding with them parses against
/// `iwn.shop.basket`.
pub(super) fn basket_counts_declared() -> bool {
    cs_profile::engine::profile_schema().is_ok_and(|schema| {
        schema
            .entry("iwn.shop.basket")
            .is_some_and(|entry| entry.ty.from_toml(&shop_basket(true)).is_ok())
    })
}

/// `shop` (Q-2413): `iwn.windows.shop.search`, the root and then the tabs, which hold the money and the weight.
pub(super) fn shop_search() -> Value {
    let groups = std::iter::once("root").chain(SHOP_TABS.iter().map(|(tab, _, _)| *tab));
    Value::Array(groups.map(|group| Value::String(group.to_owned())).collect())
}

/// `shop` (Q-2413): the basket's strings, by the program texts that give them.
pub(super) const BASKET_STRINGS: [(&str, u32); 9] = [
    ("items.shop.total_sell", 30863),
    ("items.shop.total_buy", 30864),
    ("items.shop.basket_buy", 30866),
    ("items.shop.basket_sell", 30867),
    ("items.shop.commit_buy", 30868),
    ("items.shop.commit_sell", 30869),
    ("items.shop.no_sell_mode", 30872),
    ("items.shop.mode_sell", 30873),
    ("items.shop.mode_buy", 30874),
];

/// `shop`: the points shop's heading (Q-2413).
const SHOP_HEADING: &str = "text_title";
/// `shop`: the points shop's title picture, which `iwn.shop.titles` hides in every other shop (Q-2413).
pub(super) const POINTS_TITLE: &str = "img_title_realmpoint";

/// `report_check` (Q-2421, WKC-081A): the rows' vote counts after the first, which show nothing with the selected
/// report's votes, and the agreement line 2613's file has none of.
const REPORT_ROWS: [&str; 4] = ["text_agree1", "text_agree2", "text_opposite1", "text_opposite2"];
pub(super) const REPORT_CHECK_BLANK: [&str; 1] = ["text_agreement"];
/// `report_check` (Q-2555): the reporter's line, which 2613's client fills and hides for every row; it lies over the
/// subject's line.
const REPORT_REPORTER: &str = "text_reporting";
/// `report_check` (Q-2519): the selected report's votes line, which 2613's client writes; blank until the engine does,
/// so that no sample shows.
const REPORT_VOTES: &str = "text_yesno";
/// `report_check` (Q-2519): with the votes line written (`wkc.report.votes = "text"`), every row's counts are hidden.
const REPORT_FIRST_ROWS: [&str; 2] = ["text_agree0", "text_opposite0"];

/// Whether the pinned engine writes the report window's votes line (WKC-081A's `"text"`).
pub(super) fn report_votes_text_declared() -> bool {
    cs_profile::engine::profile_schema().is_ok_and(|schema| schema.entry("wkc.report.votes_text").is_some())
}

pub(super) fn report_check_names() -> Vec<String> {
    let first = REPORT_FIRST_ROWS.iter().filter(|_| report_votes_text_declared());
    REPORT_ROWS
        .iter()
        .chain(first)
        .chain([&REPORT_REPORTER])
        .map(|id| (*id).to_owned())
        .collect()
}

/// `report_check`: the other rows' vote counts are hidden, and the votes line is blank; with the line written, every
/// row's counts are hidden and the line is the engine's.
pub(super) fn rewrite_report_check(root: &mut LayoutNode) -> Result<(), String> {
    rewrite_report_check_with(root, report_votes_text_declared())
}

pub(super) fn rewrite_report_check_with(root: &mut LayoutNode, votes_text: bool) -> Result<(), String> {
    let first = REPORT_FIRST_ROWS.iter().filter(|_| votes_text);
    for id in REPORT_ROWS.iter().chain(first).chain([&REPORT_REPORTER]) {
        let at = child_at(root, id)?;
        root.children[at].hidden = true;
    }
    let at = child_at(root, REPORT_VOTES)?;
    let layout::NodeKind::Text(text) = &mut root.children[at].kind else {
        return Err(format!("`{REPORT_VOTES}` is not a text"));
    };
    if !votes_text {
        text.text = None;
    }
    Ok(())
}

/// `target_bar` (Q-2433): the name, and the three bars HUD-052A chooses among, each a group of the bar's layers of which
/// the first is kept.
pub(super) const TARGET_BARS: [(&str, &str); 3] = [
    ("base_mon_hp_level_long", "grpg_level_0"),
    ("base_mon_hp_level", "grpg_level_0"),
    ("base_player_hp_state", "state_0"),
];
/// `target_bar`: the 1534 bar and its slower layers, which 2613's frames have none of; with frames `pro_target` is
/// optional (HUD-052A).
pub(super) const TARGET_BAR_BLANK: [&str; 4] = [
    "pro_target",
    "Progress_HP_slow",
    "Progress_HP_drop",
    "Progress_HP_lasting",
];
/// `target_bar`: the name text, which HUD-054 binds as `text_target`.
const TARGET_NAME: (&str, &str) = ("name", "text_target");

pub(super) fn target_bar_names() -> Vec<String> {
    std::iter::once(TARGET_NAME.0.to_owned())
        .chain(TARGET_BARS.iter().map(|(group, bar)| format!("{group}/{bar}")))
        .collect()
}

/// `target_bar` (Q-2433): the name becomes `text_target`; in each bar group the first layer becomes a progress bar of
/// its back (picture role 0) and its fill (role 1), without the trailing fill drawn under it (role 2), and the other
/// layers go.
/// Whether the pinned engine draws a target bar's trail (HUD-056, Q-2514).
pub(super) fn target_trail_declared() -> bool {
    cs_profile::engine::profile_schema().is_ok_and(|schema| schema.entry("hud.target.trail_rate").is_some())
}

pub(super) fn rewrite_target_bar(root: &mut LayoutNode) -> Result<(), String> {
    rewrite_target_bar_with(root, target_trail_declared())
}

/// The bars keep their back and fill, and with the engine's trail (UIS-036 role 2) the trail too (Q-2514).
pub(super) fn rewrite_target_bar_with(root: &mut LayoutNode, trail: bool) -> Result<(), String> {
    let layers: u32 = if trail { 3 } else { 2 };
    rename(root, TARGET_NAME.0, TARGET_NAME.1)?;
    for (group, bar) in TARGET_BARS {
        let at = child_at(root, group)?;
        let group = &mut root.children[at];
        let mut kept = take(group, bar)?;
        kept.kind = layout::NodeKind::Progress {
            direction: layout::FillDirection::Right,
        };
        kept.children
            .retain(|part| matches!(part.kind, layout::NodeKind::Image { .. }) && part.role < layers);
        if kept.children.len() != layers as usize {
            return Err(format!("`{}/{bar}` has not its {layers} layers", group.id));
        }
        group.children = vec![kept];
    }
    Ok(())
}

pub(super) fn trade_names() -> Vec<String> {
    vec!["img_trade_other_normal".into(), "img_trade_other_down".into()]
}

/// `trade`: the other player's decision button made of its two pictures, the second shown while it is disabled
/// (IWN-084: while the partner has decided).
pub(super) fn rewrite_trade(root: &mut LayoutNode) -> Result<(), String> {
    let at = child_at(root, "img_trade_other_normal")?.min(child_at(root, "img_trade_other_down")?);
    let normal = take(root, "img_trade_other_normal")?;
    let down = take(root, "img_trade_other_down")?;
    root.children
        .insert(at, button_of("btn_trade_other", vec![(normal, 0), (down, 3)]));
    // IWN-083A (MAP-416, Q-2597): the list of what the partner put in writes its lines in full white.
    if super::trade_log_declared() {
        let (list, _) = super::TRADE_LOG;
        if let Ok(at) = child_at(root, list)
            && let layout::NodeKind::List { row_colour, .. } = &mut root.children[at].kind
        {
            *row_colour = TRADE_LOG_COLOUR;
        }
    }
    Ok(())
}

/// The colour of the trade window's lines of what the partner put in (MAP-416).
pub(super) const TRADE_LOG_COLOUR: u32 = 0xFFFF_FFFF;

pub(super) fn exit_menu_names() -> Vec<String> {
    let mut names = vec!["UI_0".to_owned(), "UI_1".to_owned()];
    for (id, _) in EXIT_LABELS {
        names.push(format!("UI_1/{id}"));
        names.push(format!("UI_1/{id}/{LABEL}"));
    }
    names
}

/// `exit_menu`: the window is the small panel `UI_1`; the large one with the item rows goes.
pub(super) fn rewrite_exit_menu(root: &mut LayoutNode) -> Result<(), String> {
    take(root, "UI_0")?;
    let panel = take(root, "UI_1")?;
    let [x, y, right, bottom] = panel.rect;
    for child in &mut root.children {
        shift(child, -x, -y);
    }
    root.children.extend(panel.children);
    root.rect = [
        root.rect[0] + x,
        root.rect[1] + y,
        root.rect[0] + right,
        root.rect[1] + bottom,
    ];
    for (button, string) in EXIT_LABELS {
        let at = child_at(root, button)?;
        let button = &mut root.children[at];
        let at = child_at(button, LABEL)?;
        let layout::NodeKind::Text(text) = &mut button.children[at].kind else {
            return Err(format!("`{}/{LABEL}` is not a text", button.id));
        };
        text.text = Some(program_text(string));
    }
    Ok(())
}

/// `exit_menu` (Q-2413): the buttons' empty label texts, which the stock client fills, and the program texts they get.
const EXIT_LABELS: [(&str, u32); 3] = [("btn_chr", 44641), ("btn_exit", 44642), ("btn_cancel", 44430)];
/// The label text under each of the exit menu's buttons.
const LABEL: &str = "text";

/// A text naming the client's program text `id`.
pub(super) fn program_text(id: u32) -> layout::TextValue {
    layout::TextValue::Id(cs_formats::strings::StringId(format!("ko.text.{id}")))
}

pub(super) fn resurrection_names() -> Vec<String> {
    let mut names: Vec<String> = ids("group_", 4);
    for row in resurrection_rows() {
        names.push(row.label);
        names.extend(row.button);
    }
    names.extend(["group_bottom".into(), "group_bottom/btn_ok".into()]);
    names
}

/// `resurrection`'s rows (UIS-035A, Q-2408): each group, its text and its button.
const RESURRECTION_ROWS: usize = 4;

/// `resurrection`'s list rows: `group_<i>`'s `text_msg`, pressed by its `btn`, hidden with the group.
pub(super) fn resurrection_rows() -> Vec<ListRow> {
    (0..RESURRECTION_ROWS)
        .map(|row| ListRow {
            label: format!("group_{row}/text_msg"),
            button: Some(format!("group_{row}/btn")),
            group: Some(format!("group_{row}")),
            marks: Vec::new(),
        })
        .collect()
}

/// `resurrection`: the rows stay as drawn, and `btn_ok` is on the root; where the engine takes UIS-035A's `below`
/// (Q-2578), the lower group stays a group, as `below` moves it under the last shown row, and `btn_ok` is bound in it.
pub(super) fn rewrite_resurrection(root: &mut LayoutNode) -> Result<(), String> {
    if super::rows_below_declared() {
        return child_at(root, RESURRECTION_BOTTOM).map(|_| ());
    }
    lift(root, RESURRECTION_BOTTOM)
}

/// `resurrection` (Q-2578): the group below the rows, and its OK button's path in it.
pub(super) const RESURRECTION_BOTTOM: &str = "group_bottom";
pub(super) const RESURRECTION_OK: (&str, &str) = ("btn_ok", "group_bottom/btn_ok");

pub(super) const WARP_LIST: &str = "warp_list";

pub(super) fn warp_list_names() -> Vec<String> {
    let mut names = ids("str_warp", WARP_ROWS);
    names.push(WARP_SELECT.into());
    if warp_looks_declared() {
        names.extend(WARP_LOOKS.iter().map(|(id, _)| (*id).to_owned()));
    }
    names
}

/// `warp_list`: the zone picture and the level text, which nothing fills without NQP-032A (Q-2408).
const WARP_OUT: [&str; 2] = ["img_zone", "str_level"];
/// NQP-032A (Q-2488): the zone picture and the level text, as the engine binds them.
const WARP_LOOKS: [(&str, &str); 2] = [("img_zone", "img_picture"), ("str_level", "txt_levels")];

/// Whether the pinned engine has NQP-032A's warp pictures and levels.
pub(super) fn warp_looks_declared() -> bool {
    cs_profile::engine::profile_schema().is_ok_and(|schema| schema.entry("nqp.warp.row_colours").is_some())
}

/// `warp_list`'s rows (UIS-035A, Q-2408): the nine name texts, the selection bar on the chosen one.
const WARP_ROWS: usize = 9;
pub(super) const WARP_SELECT: &str = "img_select";

/// `warp_list`'s list rows: the name texts, each pressed itself.
pub(super) fn warp_list_rows() -> Vec<ListRow> {
    (0..WARP_ROWS)
        .map(|row| ListRow {
            label: format!("str_warp{row}"),
            button: None,
            group: None,
            marks: Vec::new(),
        })
        .collect()
}

/// `warp_list`: the rows stay as drawn. With NQP-032A the zone picture and the level text are the engine's, the
/// text's sample gone (Q-2488); without it they are left out.
pub(super) fn rewrite_warp_list(root: &mut LayoutNode) -> Result<(), String> {
    rewrite_warp_list_with(root, warp_looks_declared())
}

pub(super) fn rewrite_warp_list_with(root: &mut LayoutNode, looks: bool) -> Result<(), String> {
    for id in ids("str_warp", WARP_ROWS) {
        let at = child_at(root, &id)?;
        if !matches!(root.children[at].kind, layout::NodeKind::Text(_)) {
            return Err(format!("`{id}` is not a text"));
        }
    }
    if !looks {
        remove_ids(root, &WARP_OUT);
        return Ok(());
    }
    for (id, engine) in WARP_LOOKS {
        let at = child_at(root, id)?;
        let child = &mut root.children[at];
        child.id = engine.to_owned();
        if let layout::NodeKind::Text(text) = &mut child.kind {
            text.text = None;
        }
    }
    Ok(())
}

/// One row of a list made of controls (UIS-035A): its label, and the button and group it has, as paths.
pub(super) struct ListRow {
    pub(super) label: String,
    pub(super) button: Option<String>,
    pub(super) group: Option<String>,
    /// UIS-035A (Q-2482): the controls the row shows by its entry's state, by state.
    pub(super) marks: Vec<(&'static str, String)>,
}

pub(super) fn quest_complete_names() -> Vec<String> {
    (0..10).map(|n| format!("group_{n}/txt_msg_{n}")).collect()
}

pub(super) fn rewrite_nothing(_: &mut LayoutNode) -> Result<(), String> {
    Ok(())
}

/// MAP-701 (Q-1797): the later world map's unused cultivation page is written hidden, as the look's is.
pub(super) fn rewrite_world_map(root: &mut LayoutNode) -> Result<(), String> {
    crate::profile::helper::hide_cultivation(root);
    Ok(())
}

const GUIDE: &str = "group_questguide";
/// The help sub-menu's placeholder text, which no binding names and which would always show its sample (as Q-2361).
const SUB_MENU_TEXT: (&str, &str) = ("group_help_sub_menu", "txt_default");
/// The quest list's placeholder text, which the look has on the root, where the binding `txt_default` finds it.
const LIST_TEXT: (&str, &str) = ("group_questlist", "txt_default");

/// The helper's options page (Q-2459): its group, the buttons that go with the captions in their own box, the
/// frame-rate slider, which goes with the caption over it unless the engine takes `max_none` (SET-053), the looting
/// page and its button that goes, and the sliders bound to settings.
pub(super) const OPTIONS: &str = "group_option";
const OPTIONS_OUT: [(&str, &str); 3] = [
    ("group_option_game", "btn_state_cpu"),
    ("group_option_grapic", "Btn_Dx"),
    ("group_option_grapic", "btn_state_equipmenteffect"),
];
pub(super) const FRAME_SLIDER: (&str, &str) = ("group_option_grapic", "scroll_frame");

/// Whether the pinned engine's settings take a slider whose last position means none (SET-053's `max_none`), as the
/// frame-rate slider needs.
pub(super) fn frame_slider_declared() -> bool {
    const PROBE: &str = "[[window]]\nname = 'probe'\ncontrols = [{ control = 'x', kind = 'slider', \
                         setting = 'video.frame_cap', positions = [30, 120], max_none = true }]\n";
    let (Ok(schema), Ok(tables)) = (
        cs_profile::engine::profile_schema(),
        cs_profile::engine::engine_tables(),
    ) else {
        return false;
    };
    let profile = cs_profile::Profile::defaults(&schema, &tables);
    let Ok(windows) = layout::registry::read(b"[probe]\n") else {
        return false;
    };
    cs_profile::engine::settings::parse(PROBE.as_bytes(), &profile, &windows).is_ok()
}
/// How far over a slider its caption ends, at most.
const CAPTION_GAP: i32 = 12;
pub(super) const LOOTING: &str = "group_option_Looting";
const LOOTING_OUT: &str = "btn_newlooting";
pub(super) const LOOTING_CONTROLS: [&str; 3] =
    ["btn_pet_count_loot", "edit_pet_loot_money", "btn_pet_loot_money"];
const OPTIONS_BOUND: [&str; 4] = [
    "group_option_sound/btn_state_bgm_vol",
    "group_option_sound/btn_state_effectsound_vol",
    "group_option_game/scroll_scale_rate",
    "group_option_game/txt_ScaleRate",
];

pub(super) fn helper_names() -> Vec<String> {
    let mut names = vec![
        GUIDE.to_owned(),
        format!("{}/{}", SUB_MENU_TEXT.0, SUB_MENU_TEXT.1),
        format!("{}/{}", LIST_TEXT.0, LIST_TEXT.1),
    ];
    let options = OPTIONS_OUT
        .iter()
        .chain([&FRAME_SLIDER])
        .map(|(group, id)| format!("{group}/{id}"))
        .chain(
            LOOTING_CONTROLS
                .iter()
                .chain([&LOOTING_OUT])
                .map(|id| format!("{LOOTING}/{id}")),
        )
        .chain(OPTIONS_BOUND.iter().map(|path| (*path).to_owned()));
    names.extend(options.map(|path| format!("{OPTIONS}/{path}")));
    for n in 0..3 {
        names.push(format!("{GUIDE}/btn_title{n}"));
        names.push(format!("{GUIDE}/text_title_{n}"));
    }
    names
}

/// `helper`: each quest guide title becomes the label of its title button, at the same place on the screen; the help
/// sub-menu's placeholder text goes, and the quest list's moves onto the root, at the same place on the screen.
pub(super) fn rewrite_helper(root: &mut LayoutNode) -> Result<(), String> {
    let menu = child_at(root, SUB_MENU_TEXT.0)?;
    take(&mut root.children[menu], SUB_MENU_TEXT.1)?;
    let list = child_at(root, LIST_TEXT.0)?;
    let mut text = take(&mut root.children[list], LIST_TEXT.1)?;
    let [x, y, ..] = root.children[list].rect;
    shift(&mut text, x, y);
    root.children.insert(list + 1, text);
    let guide = child_at(root, GUIDE)?;
    let guide = &mut root.children[guide];
    for n in 0..3 {
        let mut title = take(guide, &format!("text_title_{n}"))?;
        let button = child_at(guide, &format!("btn_title{n}"))?;
        let button = &mut guide.children[button];
        shift(&mut title, -button.rect[0], -button.rect[1]);
        title.id = String::new();
        button.children.push(title);
    }
    rename_guide_search(guide, guide_hint_declared())?;
    let options = child_at(root, OPTIONS)?;
    rewrite_options(&mut root.children[options], frame_slider_declared())
}

/// `helper` (NQP-048, Q-2501): the quest guide's search controls in 2613's file, under the engine's names, each with
/// the group it is in (none: the guide itself).
const GUIDE_SEARCH: [(Option<&str>, &str, &str); 9] = [
    (None, "btn_enable", "btn_modes_open"),
    (None, "btn_disable", "btn_modes_close"),
    (Some("base_searchoption"), "btn_lv", "btn_mode_level"),
    (Some("base_searchoption"), "btn_local", "btn_mode_place"),
    (Some("base_searchoption"), "btn_name", "btn_mode_name"),
    (Some("base_search"), "lst_search", "list_matches"),
    (None, "base_searchoption", "group_modes"),
    (None, "base_search", "group_matches"),
    (None, "edit_page", "edit_page"),
];

/// `helper` (NQP-048, Q-2525): the guide entry's hint in 2613's file and its engine name, bound where the pin has it,
/// and the strings of its three search modes.
const GUIDE_HINT: (&str, &str) = ("str_text", "text_hint");
pub(super) const GUIDE_HINTS: [(&str, u32); 3] = [
    ("quests.guide.hint.level", 44582),
    ("quests.guide.hint.place", 44583),
    ("quests.guide.hint.name", 44584),
];

/// Whether the pinned engine binds the guide entry's hint.
pub(super) fn guide_hint_declared() -> bool {
    cs_profile::engine::ui_bindings::foundation::GUIDE_SEARCH.contains(&GUIDE_HINT.1)
}

/// The guide's search controls under the engine's names, with its hint where `hint`; a guide without them is left as
/// it is.
pub(super) fn rename_guide_search(guide: &mut LayoutNode, hint: bool) -> Result<(), String> {
    if hint && guide.children.iter().any(|child| child.id == GUIDE_HINT.0) {
        rename(guide, GUIDE_HINT.0, GUIDE_HINT.1)?;
    }
    for (group, from, to) in GUIDE_SEARCH {
        let parent = match group {
            Some(group) => match guide.children.iter().position(|child| child.id == group) {
                Some(at) => &mut guide.children[at],
                None => continue,
            },
            None => &mut *guide,
        };
        if parent.children.iter().any(|child| child.id == from) {
            rename(parent, from, to)?;
        }
    }
    Ok(())
}

/// `helper`'s options page (Q-2459): the buttons with no setting go with the captions in their box, and the looting
/// page's own button; the frame-rate slider with the caption just over it unless `frame` (SET-053).
fn rewrite_options(options: &mut LayoutNode, frame: bool) -> Result<(), String> {
    let inside = |rect: [i32; 4], within: [i32; 4]| {
        rect[0] >= within[0] && rect[1] >= within[1] && rect[2] <= within[2] && rect[3] <= within[3]
    };
    let over = |rect: [i32; 4], slider: [i32; 4]| {
        rect[0] >= slider[0]
            && rect[2] <= slider[2]
            && rect[3] <= slider[1]
            && rect[3] >= slider[1] - CAPTION_GAP
    };
    for (group, id, caption) in OPTIONS_OUT
        .iter()
        .map(|&(group, id)| (group, id, inside as fn([i32; 4], [i32; 4]) -> bool))
        .chain(
            [(
                FRAME_SLIDER.0,
                FRAME_SLIDER.1,
                over as fn([i32; 4], [i32; 4]) -> bool,
            )]
            .into_iter()
            .filter(|_| !frame),
        )
    {
        let at = child_at(options, group)?;
        let group = &mut options.children[at];
        let control = group.children[child_at(group, id)?].rect;
        group.children.retain(|child| {
            !(child.id.eq_ignore_ascii_case(id)
                || matches!(child.kind, layout::NodeKind::Text(_)) && caption(child.rect, control))
        });
    }
    let at = child_at(options, LOOTING)?;
    remove_ids(&mut options.children[at], &[LOOTING_OUT]);
    Ok(())
}

/// `status`: its tabs, each with a copy for the current tab (`<tab>_active`).
const STATUS_TABS: [&str; 4] = ["btn_state", "btn_clan", "btn_friends", "btn_knights"];
const STATUS_GROUP: &str = "group";

pub(super) fn status_names() -> Vec<String> {
    let mut names = vec![STATUS_GROUP.to_owned()];
    names.extend(STATUS_TABS.iter().map(|tab| format!("{STATUS_GROUP}/{tab}")));
    names
}

/// `status`: the tabs on the root, and after each its current-tab copy: a push button with the tab's pressed picture
/// (role 1) in all four of its states, as 2613's toggle tabs draw the current tab, which doesn't change under the
/// cursor (Q-2412).
pub(super) fn rewrite_status(root: &mut LayoutNode) -> Result<(), String> {
    lift(root, STATUS_GROUP)?;
    for tab in STATUS_TABS {
        let at = child_at(root, tab)?;
        let mut active = root.children[at].clone();
        active.children = pressed_states(&active)?;
        active.kind = layout::NodeKind::Button {
            mode: layout::ButtonMode::Push,
            hit: None,
        };
        active.id = format!("{}_active", root.children[at].id);
        root.children.insert(at + 1, active);
    }
    Ok(())
}

/// The four states of `button`, each its pressed picture (role 1), as 2613's toggle tabs draw the current tab (Q-2412).
pub(super) fn pressed_states(button: &LayoutNode) -> Result<Vec<LayoutNode>, String> {
    let Some(picture) = button
        .children
        .iter()
        .find(|child| child.role == 1 && matches!(child.kind, layout::NodeKind::Image { .. }))
        .cloned()
    else {
        return Err(format!("`{}` has no pressed picture", button.id));
    };
    Ok((0..4)
        .map(|role| {
            let mut state = picture.clone();
            state.role = role;
            state
        })
        .collect())
}

/// `friends`: the rows of the list, and the selection bar (UIS-035A, Q-2482).
const FRIEND_ROWS: usize = 11;
pub(super) const FRIEND_CHOICE: &str = "img_choice";
/// `friends`: each row's name, and its marks by the friend's state.
const FRIEND_NAME: &str = "strname";
const FRIEND_MARKS: [(&str, &str); 3] = [
    ("online", "icon_on"),
    ("party", "icon_party"),
    ("offline", "icon_off"),
];
/// `friends.colours` with 2613's page (Q-2482).
pub(super) const FRIEND_COLOURS: [(&str, i64); 3] = [
    ("party", 0xffa1_9d87),
    ("online", 0xffa1_9d87),
    ("offline", 0xff13_4949),
];

/// `friends`' list rows: each group, its name and its three marks.
pub(super) fn friends_rows() -> Vec<ListRow> {
    ids("base_friend", FRIEND_ROWS)
        .into_iter()
        .map(|group| ListRow {
            label: format!("{group}/{FRIEND_NAME}"),
            button: None,
            marks: FRIEND_MARKS
                .iter()
                .map(|(state, id)| (*state, format!("{group}/{id}")))
                .collect(),
            group: Some(group),
        })
        .collect()
}

pub(super) fn friends_names() -> Vec<String> {
    let mut names = Vec::new();
    for row in friends_rows() {
        names.extend(row.group);
        names.push(row.label);
        names.extend(row.marks.into_iter().map(|(_, path)| path));
    }
    names.push(FRIEND_CHOICE.into());
    names.extend(FRIEND_LEGEND.iter().map(|(id, _)| (*id).to_owned()));
    names.push(FRIEND_COUNT.into());
    names
}

/// `friends`: the legend's texts, by the client's strings (Q-2424).
const FRIEND_LEGEND: [(&str, u32); 3] = [("uitext_0", 200020), ("uitext_1", 200021), ("uitext_2", 200022)];
/// `friends`: the count, empty in the layout: the engine writes it by CSC-110A's `friends.count_text` (Q-2424).
const FRIEND_COUNT: &str = "str_num";

/// Sets the text of `parent`'s text child `id`.
pub(super) fn set_text(
    parent: &mut LayoutNode,
    id: &str,
    value: Option<layout::TextValue>,
) -> Result<(), String> {
    let at = child_at(parent, id)?;
    let layout::NodeKind::Text(text) = &mut parent.children[at].kind else {
        return Err(format!("`{id}` is not a text"));
    };
    text.text = value;
    Ok(())
}

/// `friends`: the rows and the selection bar stay as drawn (UIS-035A, Q-2482); the legend takes its strings and the
/// count is emptied.
pub(super) fn rewrite_friends(root: &mut LayoutNode) -> Result<(), String> {
    for (id, string) in FRIEND_LEGEND {
        set_text(root, id, Some(program_text(string)))?;
    }
    set_text(root, FRIEND_COUNT, None)?;
    for row in friends_rows() {
        let group = row.group.as_deref().unwrap_or_default();
        let at = child_at(root, group)?;
        child_at(&root.children[at], FRIEND_NAME)?;
    }
    child_at(root, FRIEND_CHOICE).map(|_| ())
}

/// The item services' animation (IWN-089), all optional: the result shows at once without it.
pub(super) const SERVICE_BLANK: [&str; 42] = [
    "img_s_load_0",
    "img_s_load_1",
    "img_s_load_2",
    "img_s_load_3",
    "img_s_load_4",
    "img_s_load_5",
    "img_s_load_6",
    "img_s_load_7",
    "img_s_load_8",
    "img_s_load_9",
    "img_s_load_10",
    "img_s_load_11",
    "img_s_load_12",
    "img_s_load_13",
    "img_s_load_14",
    "img_s_load_15",
    "img_s_load_16",
    "img_s_load_17",
    "img_s_load_18",
    "img_f_load_0",
    "img_f_load_1",
    "img_f_load_2",
    "img_f_load_3",
    "img_f_load_4",
    "img_f_load_5",
    "img_f_load_6",
    "img_f_load_7",
    "img_f_load_8",
    "img_f_load_9",
    "img_f_load_10",
    "img_f_load_11",
    "img_f_load_12",
    "img_f_load_13",
    "img_f_load_14",
    "img_f_load_15",
    "img_f_load_16",
    "img_f_load_17",
    "img_f_load_18",
    "img_cover_01",
    "img_cover_02",
    "img_result",
    "img_upgrade",
];
/// `item_exchange`: the animation, and the prompt's shadow copy; 2613 has one prompt text.
pub(super) const EXCHANGE_BLANK: [&str; 43] = [
    "img_s_load_0",
    "img_s_load_1",
    "img_s_load_2",
    "img_s_load_3",
    "img_s_load_4",
    "img_s_load_5",
    "img_s_load_6",
    "img_s_load_7",
    "img_s_load_8",
    "img_s_load_9",
    "img_s_load_10",
    "img_s_load_11",
    "img_s_load_12",
    "img_s_load_13",
    "img_s_load_14",
    "img_s_load_15",
    "img_s_load_16",
    "img_s_load_17",
    "img_s_load_18",
    "img_f_load_0",
    "img_f_load_1",
    "img_f_load_2",
    "img_f_load_3",
    "img_f_load_4",
    "img_f_load_5",
    "img_f_load_6",
    "img_f_load_7",
    "img_f_load_8",
    "img_f_load_9",
    "img_f_load_10",
    "img_f_load_11",
    "img_f_load_12",
    "img_f_load_13",
    "img_f_load_14",
    "img_f_load_15",
    "img_f_load_16",
    "img_f_load_17",
    "img_f_load_18",
    "img_cover_01",
    "img_cover_02",
    "img_result",
    "img_upgrade",
    "text_prompt_sub",
];
/// `item_seal`: the animation, and the help button, which 2613's lacks.
pub(super) const SEAL_BLANK: [&str; 43] = [
    "img_s_load_0",
    "img_s_load_1",
    "img_s_load_2",
    "img_s_load_3",
    "img_s_load_4",
    "img_s_load_5",
    "img_s_load_6",
    "img_s_load_7",
    "img_s_load_8",
    "img_s_load_9",
    "img_s_load_10",
    "img_s_load_11",
    "img_s_load_12",
    "img_s_load_13",
    "img_s_load_14",
    "img_s_load_15",
    "img_s_load_16",
    "img_s_load_17",
    "img_s_load_18",
    "img_f_load_0",
    "img_f_load_1",
    "img_f_load_2",
    "img_f_load_3",
    "img_f_load_4",
    "img_f_load_5",
    "img_f_load_6",
    "img_f_load_7",
    "img_f_load_8",
    "img_f_load_9",
    "img_f_load_10",
    "img_f_load_11",
    "img_f_load_12",
    "img_f_load_13",
    "img_f_load_14",
    "img_f_load_15",
    "img_f_load_16",
    "img_f_load_17",
    "img_f_load_18",
    "img_cover_01",
    "img_cover_02",
    "img_result",
    "img_upgrade",
    "btn_conversation",
];
/// `familiar_service`: the animation, the help button and the final name's pictures, which 2613's lacks.
pub(super) const FAMILIAR_SERVICE_BLANK: [&str; 45] = [
    "img_s_load_0",
    "img_s_load_1",
    "img_s_load_2",
    "img_s_load_3",
    "img_s_load_4",
    "img_s_load_5",
    "img_s_load_6",
    "img_s_load_7",
    "img_s_load_8",
    "img_s_load_9",
    "img_s_load_10",
    "img_s_load_11",
    "img_s_load_12",
    "img_s_load_13",
    "img_s_load_14",
    "img_s_load_15",
    "img_s_load_16",
    "img_s_load_17",
    "img_s_load_18",
    "img_f_load_0",
    "img_f_load_1",
    "img_f_load_2",
    "img_f_load_3",
    "img_f_load_4",
    "img_f_load_5",
    "img_f_load_6",
    "img_f_load_7",
    "img_f_load_8",
    "img_f_load_9",
    "img_f_load_10",
    "img_f_load_11",
    "img_f_load_12",
    "img_f_load_13",
    "img_f_load_14",
    "img_f_load_15",
    "img_f_load_16",
    "img_f_load_17",
    "img_f_load_18",
    "img_cover_01",
    "img_cover_02",
    "img_result",
    "img_upgrade",
    "btn_conversation",
    "img_final_0",
    "img_final_1",
];
/// `mail`: the money to send; 2613's send page has none.
pub(super) const MAIL_BLANK: [&str; 3] = [
    "group_mailsend/area_sendmoney",
    "group_mailsend/str_mymoney",
    "group_mailsend/str_sendmoney",
];
/// `familiar_items`: the places 2613's familiar lacks; it has four.
pub(super) const FAMILIAR_ITEMS_BLANK: [&str; 3] = ["area_place_4", "area_place_5", "area_place_6"];

/// The item services' own animation, a group of pictures only, which item 5 would keep on the screen; IWN-089A's run
/// shows it (Q-2414).
const SERVICE_ANIMATION: &str = "group_fx";

pub(super) fn no_names() -> Vec<String> {
    Vec::new()
}

/// The item services: their own animation hidden until a run shows it (IWN-089A, Q-2414).
pub(super) fn rewrite_service(root: &mut LayoutNode) -> Result<(), String> {
    for child in &mut root.children {
        if child.id.eq_ignore_ascii_case(SERVICE_ANIMATION) {
            child.hidden = true;
        }
    }
    Ok(())
}

/// `mail` (Q-2523): the paper over the new letter's item slot, which 2613 never takes away; a letter takes an item here.
const MAIL_SEND: &str = "group_mailsend";
const MAIL_ITEM_COVER: &str = "img_hide_item";

pub(super) fn mail_names() -> Vec<String> {
    let mut names = vec![MAIL_SEND.to_owned(), format!("{MAIL_SEND}/{MAIL_ITEM_COVER}")];
    names.extend(MAIL_TEXTS.iter().map(|(path, _)| (*path).to_owned()));
    names.extend(MAIL_SEARCH.iter().map(|id| format!("{MAIL_SEARCH_GROUP}/{id}")));
    names
}

/// `mail` (Q-2419): the sample texts and the client's strings they name; the search's line of help (Q-2495).
const MAIL_TEXTS: [(&str, u32); 8] = [
    ("group_receive_item/str_title", 12439),
    ("group_remove_item/str_title", 12439),
    ("group_mailsend/str_title", 12439),
    ("group_remove_item/str_remove_pagemailcount", 12443),
    ("group_mailsend/str_to", 12440),
    ("group_mailsend/str_to_title", 12441),
    ("group_mailsend/str_warning", 12442),
    ("group_receive_item/str_notice", 12436),
];

/// `mail`: the received tab's search (CSC-132, Q-2495), which stays with its line of help and the box drawn round its
/// entry.
const MAIL_SEARCH_GROUP: &str = "group_receive_item";
const MAIL_SEARCH: [&str; 3] = ["edit_search", "btn_search", "str_notice"];

/// `mail`: its sample texts name the client's strings.
pub(super) fn rewrite_mail(root: &mut LayoutNode) -> Result<(), String> {
    for (path, string) in MAIL_TEXTS {
        let (group, id) = path.split_once('/').ok_or("a path in a group")?;
        let at = child_at(root, group)?;
        set_text(&mut root.children[at], id, Some(program_text(string)))?;
    }
    let at = child_at(root, MAIL_SEND)?;
    take(&mut root.children[at], MAIL_ITEM_COVER)?;
    Ok(())
}

/// `status_page`: the level marks in its lowest panel, samples the client fills (Q-2424).
const STATUS_LEVEL_MARKS: &str = "icon_level_";

pub(super) fn rewrite_status_page(root: &mut LayoutNode) -> Result<(), String> {
    remove_ids(root, &[STATUS_LEVEL_MARKS]);
    Ok(())
}

const MAIL_GROUP: &str = "group_Mail";

pub(super) fn mail_alarm_names() -> Vec<String> {
    vec![MAIL_GROUP.into(), format!("{MAIL_GROUP}/str_username")]
}

/// `mail_alarm` (CSC-131, Q-2486): the group the client shows for a new letter only.
const MAIL_ARRIVED: &str = "group_arrived";
const MAIL_SENDER: &str = "str_username";

/// `mail_alarm`: the sender's name on the root; the group stays, as `group_arrived` at its place with the window's
/// size, since the file gives it none.
pub(super) fn rewrite_mail_alarm(root: &mut LayoutNode) -> Result<(), String> {
    move_out(root, MAIL_GROUP, MAIL_SENDER)?;
    let [x0, y0, x1, y1] = root.rect;
    let at = child_at(root, MAIL_GROUP)?;
    let group = &mut root.children[at];
    group.id = MAIL_ARRIVED.to_owned();
    let [x, y, ..] = group.rect;
    group.rect = [x, y, x + (x1 - x0), y + (y1 - y0)];
    Ok(())
}

/// `storage` (IWN-070A, Q-2499): the search, whose entry's sample text goes.
const STORAGE_SEARCH: [&str; 2] = ["Edt_search", "Btn_search"];

pub(super) fn storage_names() -> Vec<String> {
    STORAGE_SEARCH.iter().map(|id| (*id).to_owned()).collect()
}

pub(super) fn rewrite_storage(root: &mut LayoutNode) -> Result<(), String> {
    let at = child_at(root, STORAGE_SEARCH[0])?;
    let layout::NodeKind::Entry(entry) = &mut root.children[at].kind else {
        return Err(format!("`{}` is not an entry", STORAGE_SEARCH[0]));
    };
    entry.text.text = None;
    Ok(())
}

/// `party_board`: its drop-down groups, the list each gets as the profile names it, and the number of rows.
const BOARD_LISTS: [(&str, &str, usize); 3] = [
    ("group_level", "list_level", 10),
    ("group_state", "list_state", 3),
    ("group_location", "list_location", 13),
];

pub(super) fn party_board_names() -> Vec<String> {
    let mut names = Vec::new();
    for (group, _, rows) in BOARD_LISTS {
        names.push(group.to_owned());
        for n in 0..rows {
            names.push(format!("{group}/img_Choice{n}"));
        }
        names.push(format!("{group}/img_Choice0/str_List_0"));
    }
    names
}

/// `party_board`: in each drop-down group, a list made of its rows, with the first row's text's font and colour.
pub(super) fn rewrite_party_board(root: &mut LayoutNode) -> Result<(), String> {
    for (group, list, rows) in BOARD_LISTS {
        let at = child_at(root, group)?;
        let group = &mut root.children[at];
        let (here, rect, nodes) = take_rows(group, &ids("img_Choice", rows))?;
        let sample = &nodes[0].children[child_at(&nodes[0], "str_List_0")?];
        group.children.insert(here, list_like(list, sample, rect)?);
    }
    Ok(())
}

/// The number a cell is named by, in a later familiar window.
fn numbered(node: &LayoutNode) -> Option<u32> {
    matches!(node.kind, layout::NodeKind::Area { .. })
        .then(|| node.id.parse().ok())
        .flatten()
}

/// `familiar_items`: the cells above the bag grid are the places, numbered as the later layout numbers them; the
/// confirmation panel's text is named.
pub(super) fn rewrite_familiar_items(root: &mut LayoutNode) -> Result<(), String> {
    // The bag's top: that of its cells past the places' numbers.
    let bag_top = root
        .children
        .iter()
        .filter(|child| numbered(child).is_some_and(|n| n >= 4))
        .map(|child| child.rect[1])
        .min()
        .ok_or("it has no numbered bag cells")?;
    for child in &mut root.children {
        if let Some(n) = numbered(child) {
            child.id = if child.rect[1] < bag_top {
                format!("place_{n}")
            } else {
                format!("bag_{n}")
            };
        } else if matches!(child.kind, layout::NodeKind::Text(_))
            && let Ok(n) = child.id.parse::<u32>()
        {
            // The bag cells' counts, numbered as their cells.
            child.id = format!("count_{n}");
        }
    }
    let panel = child_at(root, "feeding_message")?;
    let panel = &mut root.children[panel];
    let texts: Vec<usize> = (0..panel.children.len())
        .filter(|&at| {
            panel.children[at].id.is_empty() && matches!(panel.children[at].kind, layout::NodeKind::Text(_))
        })
        .collect();
    let [text] = texts[..] else {
        return Err(format!(
            "its confirmation panel has {} unnamed texts",
            texts.len()
        ));
    };
    panel.children[text].id = "text_msg".into();
    familiar_picture(root, FAMILIAR_ITEMS_PICTURE)
}

pub(super) fn familiar_items_names() -> Vec<String> {
    vec!["feeding_message".into(), MODEL_AREA.into()]
}

/// `familiar_skills`: the cells named by number become `skill_N`.
pub(super) fn rewrite_familiar_skills(root: &mut LayoutNode) -> Result<(), String> {
    let mut found = 0;
    for child in &mut root.children {
        if let Some(n) = numbered(child) {
            child.id = format!("skill_{n}");
            found += 1;
        }
    }
    if found == 0 {
        return Err("it has no numbered cells".into());
    }
    Ok(())
}

pub(super) fn seal_names() -> Vec<String> {
    vec![SEAL_PLACE.into(), SEAL_NAME.into()]
}

/// `item_seal`: the text whose place, font and colour the answer's entry takes (Q-2415).
const SEAL_PLACE: &str = "str_id";
/// `item_seal`: the final name's text, hidden (Q-2415).
const SEAL_NAME: &str = "str_finname";

/// `item_seal` (Q-2415): `edit_name`, a password entry as in the 1534 layout, made on `str_id`'s place with its font
/// and colour; `str_finname` is hidden. The window's own animation is left out.
pub(super) fn rewrite_seal(root: &mut LayoutNode) -> Result<(), String> {
    rewrite_service(root)?;
    let at = child_at(root, SEAL_PLACE)?;
    let place = &mut root.children[at];
    let layout::NodeKind::Text(text) = &place.kind else {
        return Err(format!("`{SEAL_PLACE}` is not a text"));
    };
    let mut text = text.clone();
    text.text = None;
    place.kind = layout::NodeKind::Entry(layout::Entry {
        text,
        password: true,
        digits: false,
        multi_line: false,
        auto_scroll: false,
        replace_on_first_key: false,
        // As the 1534 layout's: no limit of its own.
        max_bytes: u16::MAX,
    });
    place.id = "edit_name".into();
    let at = child_at(root, SEAL_NAME)?;
    let name = &mut root.children[at];
    name.hidden = true;
    // Hidden, so that its sample never shows.
    if let layout::NodeKind::Text(text) = &mut name.kind {
        text.text = None;
    }
    Ok(())
}

/// The familiar's picture in the later layouts' model area, as the look's (Q-2416): where the engine draws the model
/// there (FAM-032A), the area alone; with an engine that doesn't, an image the look's size, centred in it.
pub(super) const MODEL_AREA: &str = "area_pet";
const PICTURE: &str = "img_pet";

/// Whether the pinned engine draws the familiar's model in an area (FAM-032A's `fam.model_area`).
pub(super) fn model_area_declared() -> bool {
    cs_profile::engine::profile_schema().is_ok_and(|schema| schema.entry("fam.model_area").is_some())
}

/// The familiar's picture, unless the engine draws the model in the area.
fn familiar_picture(root: &mut LayoutNode, size: [i32; 2]) -> Result<(), String> {
    if model_area_declared() {
        child_at(root, MODEL_AREA).map(|_| ())
    } else {
        add_picture(root, size)
    }
}

pub(super) fn familiar_state_names() -> Vec<String> {
    vec![MODEL_AREA.into()]
}

fn add_picture(root: &mut LayoutNode, [width, height]: [i32; 2]) -> Result<(), String> {
    let at = child_at(root, MODEL_AREA)?;
    let [left, top, right, bottom] = root.children[at].rect;
    let (x, y) = (
        left + (right - left - width) / 2,
        top + (bottom - top - height) / 2,
    );
    let mut picture = root.children[at].clone();
    picture.kind = layout::NodeKind::Image {
        texture: None,
        uv: [0.0; 4],
        animated: false,
        fps: 0.0,
    };
    picture.id = PICTURE.into();
    picture.rect = [x, y, x + width, y + height];
    picture.children.clear();
    root.children.insert(at + 1, picture);
    Ok(())
}

/// `familiar_state`: the familiar's model area, or its picture.
pub(super) fn rewrite_familiar_state(root: &mut LayoutNode) -> Result<(), String> {
    familiar_picture(root, FAMILIAR_STATE_PICTURE)
}

/// The look's picture sizes: the familiar window's and the inventory's.
const FAMILIAR_STATE_PICTURE: [i32; 2] = [44, 44];
const FAMILIAR_ITEMS_PICTURE: [i32; 2] = [45, 45];

/// The event strips' buttons and the one label text each has in the later layouts (MAP-198F).
const STRIPS: [(&str, &str, &str); 3] = [
    ("event_strip_notice", "btn_notice", "txt"),
    ("event_strip_premium", "btn_premium", "text"),
    ("event_strip_quest", "btn_quest", "txt"),
];
/// The look's label under each state picture, by role (LAY: 0 normal, 1 pressed, 2 hover, 3 disabled).
const STATE_LABELS: [&str; 4] = ["text_normal", "text_down", "text_on", "text_disable"];

fn strip(window: &str) -> Result<(&'static str, &'static str), String> {
    STRIPS
        .iter()
        .find(|(name, ..)| *name == window)
        .map(|(_, button, text)| (*button, *text))
        .ok_or(format!("`{window}` is not an event strip"))
}

pub(super) fn strip_names(window: &str) -> Vec<String> {
    strip(window).map_or_else(
        |_| Vec::new(),
        |(button, text)| vec![button.into(), format!("{button}/{text}")],
    )
}
pub(super) fn notice_strip_names() -> Vec<String> {
    strip_names(STRIPS[0].0)
}
pub(super) fn premium_strip_names() -> Vec<String> {
    strip_names(STRIPS[1].0)
}
pub(super) fn quest_strip_names() -> Vec<String> {
    strip_names(STRIPS[2].0)
}

/// An event strip: the button's one label goes into each of its state pictures, as the look has it, named by role.
fn rewrite_strip(root: &mut LayoutNode, window: &str) -> Result<(), String> {
    let (button, text) = strip(window)?;
    let at = child_at(root, button)?;
    let button = &mut root.children[at];
    let label = take(button, text)?;
    let mut states = 0;
    for state in button
        .children
        .iter_mut()
        .filter(|child| matches!(child.kind, layout::NodeKind::Image { .. }))
    {
        let Some(id) = STATE_LABELS.get(state.role as usize) else {
            continue;
        };
        let mut label = label.clone();
        shift(&mut label, -state.rect[0], -state.rect[1]);
        label.id = (*id).to_owned();
        state.children.push(label);
        states += 1;
    }
    if states == 0 {
        return Err(format!("`{}` has no state pictures", button.id));
    }
    Ok(())
}
pub(super) fn rewrite_notice_strip(root: &mut LayoutNode) -> Result<(), String> {
    rewrite_strip(root, STRIPS[0].0)
}
pub(super) fn rewrite_premium_strip(root: &mut LayoutNode) -> Result<(), String> {
    rewrite_strip(root, STRIPS[1].0)
}
pub(super) fn rewrite_quest_strip(root: &mut LayoutNode) -> Result<(), String> {
    rewrite_strip(root, STRIPS[2].0)
}

/// `clan_donations`: the list's scroll bar, which the later layout holds inside the points list.
const DONATION_LIST: &str = "List_clan_Point";
const DONATION_SCROLL: &str = "scrollbar_list";

pub(super) fn clan_donations_names() -> Vec<String> {
    vec![DONATION_LIST.into(), format!("{DONATION_LIST}/{DONATION_SCROLL}")]
}

pub(super) fn rewrite_clan_donations(root: &mut LayoutNode) -> Result<(), String> {
    move_out(root, DONATION_LIST, DONATION_SCROLL)
}

/// `cloak_palette` (Q-2497): the palette picture, in a group of its own in the later layout, which stays its parent;
/// the button whose label is the colour's, and the two notes, with their strings.
pub(super) const PALETTE_GROUP: &str = "palette";
pub(super) const PALETTE: &str = "img_palette";
const PALETTE_APPLY: (&str, &str, u32) = ("apply", "text", 44431);
const PALETTE_NOTES: [(&str, u32); 2] = [("notice", 44690), ("notice2", 44691)];

pub(super) fn cloak_palette_names() -> Vec<String> {
    vec![PALETTE_GROUP.into(), format!("{PALETTE_GROUP}/{PALETTE}")]
}

/// The palette group keeps its picture but not the unnamed area over it, as the engine takes the click on the picture;
/// the button's label and the notes are their strings.
pub(super) fn rewrite_cloak_palette(root: &mut LayoutNode) -> Result<(), String> {
    let at = child_at(root, PALETTE_GROUP)?;
    let group = &mut root.children[at];
    child_at(group, PALETTE)?;
    group
        .children
        .retain(|child| !(child.id.is_empty() && matches!(child.kind, layout::NodeKind::Area { .. })));
    let (button, label, id) = PALETTE_APPLY;
    let at = child_at(root, button)?;
    set_text(&mut root.children[at], label, Some(program_text(id)))?;
    for (note, id) in PALETTE_NOTES {
        set_text(root, note, Some(program_text(id)))?;
    }
    Ok(())
}

/// `cloak_shop` (Q-2507): the two buttons whose labels are empty in the later layout and written by the client, and
/// their strings.
const CLOAK_SHOP_LABELS: [(&str, &str, u32); 2] =
    [("btn_purchase", "text", 43864), ("btn_cancel", "text", 44430)];

pub(super) fn cloak_shop_names() -> Vec<String> {
    CLOAK_SHOP_LABELS
        .iter()
        .map(|(button, label, _)| format!("{button}/{label}"))
        .collect()
}

pub(super) fn rewrite_cloak_shop(root: &mut LayoutNode) -> Result<(), String> {
    for (button, label, id) in CLOAK_SHOP_LABELS {
        let at = child_at(root, button)?;
        set_text(&mut root.children[at], label, Some(program_text(id)))?;
    }
    Ok(())
}

/// `help`: the menu's rows, whose texts the later layout holds inside their buttons; the look has them beside.
const HELP_LIST: &str = "help_list";
const HELP_ROWS: usize = 6;

pub(super) fn help_names() -> Vec<String> {
    let mut names = vec![HELP_LIST.to_owned()];
    for n in 0..HELP_ROWS {
        names.push(format!("{HELP_LIST}/btn_menu{n:02}"));
        names.push(format!("{HELP_LIST}/btn_menu{n:02}/text_menu{n:02}"));
    }
    names
}

pub(super) fn rewrite_help(root: &mut LayoutNode) -> Result<(), String> {
    let at = child_at(root, HELP_LIST)?;
    let list = &mut root.children[at];
    for n in 0..HELP_ROWS {
        move_out(list, &format!("btn_menu{n:02}"), &format!("text_menu{n:02}"))?;
    }
    Ok(())
}

/// `stall_setup`: everything is in three groups, whose children go to the root.
const STALL_GROUPS: [&str; 3] = ["base_top", "base_mid", "base_bot"];

pub(super) fn stall_setup_names() -> Vec<String> {
    STALL_GROUPS.iter().map(|id| (*id).to_owned()).collect()
}

pub(super) fn rewrite_stall_setup(root: &mut LayoutNode) -> Result<(), String> {
    for group in STALL_GROUPS {
        lift(root, group)?;
    }
    // Q-2472: the stall's total and the player's money, which the engine writes, without their samples; the total
    // under the engine's name.
    for id in STALL_SAMPLES {
        set_text(root, id, None)?;
    }
    // Q-2595: the button in the middle is the buyer's; the seller's form hides it.
    super::remove_all(root, STALL_MIDDLE);
    rename(root, STALL_TOTAL.0, STALL_TOTAL.1)
}

/// `stall_buy` (Q-2595): the names the buyer's form of `stall_setup`'s file needs.
pub(super) fn stall_buy_names() -> Vec<String> {
    let mut names = stall_setup_names();
    names.extend([STALL_MIDDLE, STALL_MESSAGE].map(|id| format!("{}/{id}", STALL_GROUPS[2])));
    names
}

/// `stall_buy` (MAP-198F, Q-2595): a second copy of `stall_setup`'s file in the buyer's form. The total's row
/// (`base_mid`, with the total) goes and the lower part moves up into its place, the root as much shorter; the
/// middle button is the only one, as `btn_ok`; the message box stays drawn, empty, as a text that takes no input.
pub(super) fn rewrite_stall_buy(root: &mut LayoutNode) -> Result<(), String> {
    let [mid, bottom] = [STALL_GROUPS[1], STALL_GROUPS[2]];
    let mid = take(root, mid)?;
    let at = child_at(root, bottom)?;
    let up = root.children[at].rect[1] - mid.rect[1];
    shift(&mut root.children[at], 0, -up);
    root.rect[3] -= up;
    for group in [STALL_GROUPS[0], bottom] {
        lift(root, group)?;
    }
    // The total goes with its row, wherever the file holds it.
    super::remove_all(root, STALL_TOTAL.0);
    set_text(root, STALL_SAMPLES[1], None)?;
    for id in STALL_BUTTONS {
        take(root, id)?;
    }
    rename(root, STALL_MIDDLE, STALL_BUTTONS[0])?;
    let at = child_at(root, STALL_MESSAGE)?;
    let message = &mut root.children[at];
    let layout::NodeKind::Entry(entry) = &message.kind else {
        return Err(format!("`{STALL_MESSAGE}` is not an entry"));
    };
    let mut text = entry.text.clone();
    text.text = None;
    message.kind = layout::NodeKind::Text(text);
    Ok(())
}

/// The stall's total and money texts, whose samples the engine writes over (Q-2472).
const STALL_SAMPLES: [&str; 2] = ["text_sell_money", "text_money"];
const STALL_TOTAL: (&str, &str) = ("text_sell_money", "text_total");
/// The stall's buttons: the seller's two, and the buyer's one in the middle (Q-2595).
const STALL_BUTTONS: [&str; 2] = ["btn_ok", "btn_cancel"];
const STALL_MIDDLE: &str = "btn_ok1";
/// The stall's message box, which the buyer's form shows empty (Q-2595).
const STALL_MESSAGE: &str = "edit_message";
/// `stall_setup` (Q-2472, LAY-040): its close button once its groups are lifted, which the registry names.
pub(super) const STALL_CLOSE: &str = "close";

/// `room`: what the later chat room lacks: the label before the room's name, the drag strip and the secret button's
/// label (an icon now).
pub(super) const ROOM_BLANK: [&str; 3] = ["text_name", "img_move", "btn_secret_change/text_btn_secret"];

/// `ranking_ladder`: its title and each nation's column headings, by the client's strings (Q-2423).
const LADDER_TITLE: (&str, u32) = ("title", 43730);
const LADDER_HEADINGS: [(&str, u32); 5] = [
    ("rank", 44570),
    ("mark", 43595),
    ("name", 43756),
    ("clan", 43596),
    ("point", 43757),
];
/// The nations' column groups and the stem of their headings' IDs.
const LADDER_GROUPS: [(&str, &str); 2] = [("EL_base", "el_title_"), ("KA_base", "ka_title_")];

pub(super) fn ranking_ladder_names() -> Vec<String> {
    let mut names = vec![LADDER_TITLE.0.to_owned()];
    for (group, stem) in LADDER_GROUPS {
        names.extend(
            LADDER_HEADINGS
                .iter()
                .map(|(column, _)| format!("{group}/{stem}{column}")),
        );
    }
    names
}

pub(super) fn rewrite_ranking_ladder(root: &mut LayoutNode) -> Result<(), String> {
    set_text(root, LADDER_TITLE.0, Some(program_text(LADDER_TITLE.1)))?;
    for (group, stem) in LADDER_GROUPS {
        let at = child_at(root, group)?;
        for (column, string) in LADDER_HEADINGS {
            set_text(
                &mut root.children[at],
                &format!("{stem}{column}"),
                Some(program_text(string)),
            )?;
        }
    }
    Ok(())
}

/// `vote_board` (Q-2427): the nations' texts, which stand for their pictures, as the IDs `wkc.windows.vote_board.ids`
/// gives the pictures, and their strings.
const VOTE_NATIONS: [(&str, &str, u32); 2] =
    [("str_karu", "img_karu", 11901), ("str_elmo", "img_elmo", 11902)];

pub(super) fn vote_board_names() -> Vec<String> {
    VOTE_NATIONS
        .iter()
        .map(|(from, _, _)| (*from).to_owned())
        .collect()
}

pub(super) fn rewrite_vote_board(root: &mut LayoutNode) -> Result<(), String> {
    for (from, to, string) in VOTE_NATIONS {
        rename(root, from, to)?;
        set_text(root, to, Some(program_text(string)))?;
    }
    Ok(())
}

/// `vote_board` (Q-2427): rows 3 to 8 of the war heroes and the battle kings, which the later layout has three rows
/// of.
pub(super) const VOTE_BLANK: [&str; 48] = [
    "WarHero_base/WarHero_mark_3",
    "WarHero_base/WarHero_id_3",
    "WarHero_base/WarHero_clan_3",
    "WarHero_base/WarHero_work_3",
    "WarHero_base/WarHero_mark_4",
    "WarHero_base/WarHero_id_4",
    "WarHero_base/WarHero_clan_4",
    "WarHero_base/WarHero_work_4",
    "WarHero_base/WarHero_mark_5",
    "WarHero_base/WarHero_id_5",
    "WarHero_base/WarHero_clan_5",
    "WarHero_base/WarHero_work_5",
    "WarHero_base/WarHero_mark_6",
    "WarHero_base/WarHero_id_6",
    "WarHero_base/WarHero_clan_6",
    "WarHero_base/WarHero_work_6",
    "WarHero_base/WarHero_mark_7",
    "WarHero_base/WarHero_id_7",
    "WarHero_base/WarHero_clan_7",
    "WarHero_base/WarHero_work_7",
    "WarHero_base/WarHero_mark_8",
    "WarHero_base/WarHero_id_8",
    "WarHero_base/WarHero_clan_8",
    "WarHero_base/WarHero_work_8",
    "BattleKing_base/BattleKing_mark_3",
    "BattleKing_base/BattleKing_id_3",
    "BattleKing_base/BattleKing_clan_3",
    "BattleKing_base/BattleKing_work_3",
    "BattleKing_base/BattleKing_mark_4",
    "BattleKing_base/BattleKing_id_4",
    "BattleKing_base/BattleKing_clan_4",
    "BattleKing_base/BattleKing_work_4",
    "BattleKing_base/BattleKing_mark_5",
    "BattleKing_base/BattleKing_id_5",
    "BattleKing_base/BattleKing_clan_5",
    "BattleKing_base/BattleKing_work_5",
    "BattleKing_base/BattleKing_mark_6",
    "BattleKing_base/BattleKing_id_6",
    "BattleKing_base/BattleKing_clan_6",
    "BattleKing_base/BattleKing_work_6",
    "BattleKing_base/BattleKing_mark_7",
    "BattleKing_base/BattleKing_id_7",
    "BattleKing_base/BattleKing_clan_7",
    "BattleKing_base/BattleKing_work_7",
    "BattleKing_base/BattleKing_mark_8",
    "BattleKing_base/BattleKing_id_8",
    "BattleKing_base/BattleKing_clan_8",
    "BattleKing_base/BattleKing_work_8",
];

/// `election`: the main page's sub-lines no page writes (Q-2420).
pub(super) const ELECTION_BLANK: [&str; 2] = ["textsub_half01", "textsub_half02"];

/// `skills` (Q-2434): the general pages' points and spend buttons, which the later layout has not: it shows the class
/// pages, 5 to 8, only.
pub(super) const SKILLS_BLANK: [&str; 8] = [
    "page_points_1",
    "page_points_2",
    "page_points_3",
    "page_points_4",
    "spend_1",
    "spend_2",
    "spend_3",
    "spend_4",
];

#[cfg(test)]
mod tests;
