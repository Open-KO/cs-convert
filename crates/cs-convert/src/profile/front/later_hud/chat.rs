//! MAP-198F `chat` (Q-2402): the later chat box, whose controls are all in one more group with a chat room's member
//! list beside them.
//!
//! - The group's children move to the root and the group goes; the member list, the user rows and the buttons and
//!   filter rows without a channel of ours are left out, and the filter's rows below them move up into the gap.
//! - The chat moves left by the list's width onto its place, and the root becomes that much narrower.
//! - The profile's chat values keep the look's meaning with the later controls: the search path, the follow rules
//!   (offsets from the later layout, so nothing moves at the layout's size), the hidden pictures of the second view,
//!   the mouse rectangles and the drag handles; the shop row's button becomes the `stall` channel's filter toggle.
//! - The room button opens a new room and the colour button is drawn and does nothing (`hud.chat.buttons`, Q-2405); the
//!   output's text keeps its right edge's distance from the handle (`right_offset`, Q-2406).

use std::collections::BTreeSet;

use cs_formats::layout::{self, LayoutNode};
use toml::{Table, Value};

use super::child_at;

pub(super) const CHAT: &str = "chat";
/// The profile file of the chat's values.
pub(super) const CHAT_FILE: &str = "profile/hud.toml";

/// The group that holds every control of the later chat box.
const GROUP: &str = "base_main";
/// The chat room's member list, which CS draws in a window of its own.
const LIST: &str = "base_mapuserlist";
/// The list's width: the chat moves left by this much onto its place, and the root becomes this much narrower.
const SHIFT: i32 = 163;
/// The groups the list pushed aside.
const MOVED: [&str; 3] = ["base_chat", "base_chat_top", "base_area"];
/// Controls without a channel or a binding of ours, left out wherever they are.
const LEFT_OUT: [&str; 3] = ["base_button_area", "btn_noah_knights", "btn_force"];
/// The user check buttons beside the output, one for each line.
const USER_ROWS: &str = "btn_check_user_";
/// Second states of a picture on the first's rectangle: the first stays.
const SECOND_STATES: [&str; 3] = ["img_background2", "img_scr_bg2", "img_edit2"];
const FILTER: &str = "base_filter";
/// The filter rows without a channel of ours, each a toggle and the unnamed text beside it.
const FILTER_ROWS_OUT: [&str; 4] = [
    "btn_check_block",
    "btn_check_noah_knights",
    "btn_check_chatroom",
    "btn_check_userinfo",
];
/// The shop row's toggle, the `stall` channel's.
const STALL: (&str, &str) = ("stall", "btn_check_shop");
/// `hud.windows.chat.search`: every binding then resolves by its name.
const SEARCH: [&str; 7] = [
    "root",
    "base_chat",
    "edit0",
    "base_scroll",
    "base_chat_top",
    "base_filter",
    "base_area",
];
/// The size handle the follow rules place from.
/// The colour button at the top of the scroll column.
const COLOUR: &str = "btn_Color";
/// The chat's further buttons (HUD-108A, Q-2405): control, action and argument.
const BUTTONS: [(&str, &str, Option<&str>); 2] = [
    ("btn_chatroom", "social", Some("room_create")),
    (COLOUR, "none", None),
];
/// The follow rule whose right edge keeps its distance from the handle's (Q-2406).
const RIGHT_OFFSET: &str = "text0";
const HANDLE: &str = "img_sizechange";

#[derive(Clone, Copy)]
enum Edge {
    Top,
    Bottom,
    None,
}

/// The follow rules of 1534's meaning with the later controls, in order: the scroll column's top follows the size
/// handle, with the filter and colour buttons, its arrows and slider below the filter button; the output's pictures, groups, text and entry follow it at
/// the top and right. Each is (control, to, edge, keep_height, right).
const FOLLOW: [(&str, &str, Edge, bool, bool); 13] = [
    ("base_scroll", HANDLE, Edge::Top, false, false),
    ("img_scr_bg", HANDLE, Edge::Top, false, false),
    ("btn_filter", HANDLE, Edge::Top, true, false),
    (COLOUR, HANDLE, Edge::Top, true, false),
    ("scroll/btn_scroll_Up", "btn_filter", Edge::Bottom, true, false),
    ("scroll", "btn_filter", Edge::Bottom, false, false),
    (
        "scroll/scroll_bar",
        "scroll/btn_scroll_Up",
        Edge::Bottom,
        false,
        false,
    ),
    ("img_background", HANDLE, Edge::Top, false, true),
    ("base_chat", HANDLE, Edge::Top, false, true),
    ("base_area", HANDLE, Edge::Top, false, true),
    ("text0", HANDLE, Edge::Bottom, false, true),
    ("img_edit_bg", HANDLE, Edge::None, false, true),
    ("edit0", HANDLE, Edge::None, false, true),
];

/// The look's pictures of the second view and the later control in their place; `None`: no counterpart.
const VIEW_PICTURES: [(&str, Option<&str>); 4] = [
    ("img_scroll1", Some("img_scr_bg")),
    ("img_scroll2", Some("img_scr_bg")),
    ("img_scroll3", Some("img_scr_bg")),
    ("img_sizeline", None),
];

/// The controls the entry names, as paths in the later layout before it is rewritten.
pub(super) fn chat_names() -> Vec<String> {
    let mut names = vec![GROUP.to_owned()];
    let mut under = |parent: &str, ids: &[&str]| {
        for id in ids {
            names.push(format!("{GROUP}/{parent}{id}"));
        }
    };
    under("", &[LIST, FILTER, "base_scroll"]);
    under("", &MOVED);
    under(
        "base_chat/",
        &[HANDLE, "img_background", "img_edit_bg", "edit0", "text0"],
    );
    under(
        "base_scroll/",
        &[
            "img_scr_bg",
            COLOUR,
            "btn_filter",
            "scroll",
            "scroll/btn_scroll_Up",
            "scroll/scroll_bar",
        ],
    );
    let mut rows: Vec<&str> = FILTER_ROWS_OUT.to_vec();
    rows.push(STALL.1);
    under("base_filter/", &rows);
    names
}

/// Removes every descendant of `node` for which `out` holds.
pub(super) fn remove_where(node: &mut LayoutNode, out: &dyn Fn(&LayoutNode) -> bool) {
    node.children.retain(|child| !out(child));
    for child in &mut node.children {
        remove_where(child, out);
    }
}

pub(super) fn shift(node: &mut LayoutNode, dx: i32, dy: i32) {
    for (at, by) in [(0, dx), (1, dy), (2, dx), (3, dy)] {
        node.rect[at] += by;
        if let Some(drag) = &mut node.drag {
            drag[at] += by;
        }
    }
}

fn middle(rect: [i32; 4]) -> i32 {
    (rect[1] + rect[3]) / 2
}

/// The filter's rows without a channel of ours left out, each a toggle with the unnamed text nearest it; the rows below
/// move up by the rows left out above them, each as high as the step to the next row's text, and the group and its frame
/// shrink by all of them.
fn close_filter_rows(filter: &mut LayoutNode) -> Result<(), String> {
    let texts: Vec<usize> = (0..filter.children.len())
        .filter(|&at| {
            filter.children[at].id.is_empty() && matches!(filter.children[at].kind, layout::NodeKind::Text(_))
        })
        .collect();
    // Each toggle with its text: the text whose middle is nearest the toggle's.
    let mut rows: Vec<(usize, usize)> = Vec::new();
    for (at, child) in filter.children.iter().enumerate() {
        if child.id.is_empty() || !matches!(child.kind, layout::NodeKind::Button { .. }) {
            continue;
        }
        let text = texts
            .iter()
            .copied()
            .min_by_key(|&text| (middle(filter.children[text].rect) - middle(child.rect)).abs())
            .ok_or("its filter has no row texts")?;
        rows.push((at, text));
    }
    rows.sort_by_key(|&(_, text)| filter.children[text].rect[1]);
    let tops: Vec<i32> = rows
        .iter()
        .map(|&(_, text)| filter.children[text].rect[1])
        .collect();
    let mut gone = BTreeSet::new();
    let mut up = 0;
    let mut moves = Vec::new();
    for (n, &(button, text)) in rows.iter().enumerate() {
        if FILTER_ROWS_OUT.contains(&filter.children[button].id.as_str()) {
            let next = tops
                .get(n + 1)
                .copied()
                .unwrap_or(filter.rect[3] - filter.rect[1]);
            up += next - tops[n];
            gone.extend([button, text]);
        } else if up > 0 {
            moves.push((button, text, up));
        }
    }
    if let Some(row) = FILTER_ROWS_OUT.iter().find(|row| {
        !rows
            .iter()
            .any(|&(button, _)| filter.children[button].id == **row)
    }) {
        return Err(format!("its filter has no `{row}`"));
    }
    for (button, text, up) in moves {
        for at in [button, text] {
            shift(&mut filter.children[at], 0, -up);
        }
    }
    let mut at = 0;
    filter.children.retain(|_| {
        at += 1;
        !gone.contains(&(at - 1))
    });
    // The frame's pictures: those in the foot move up with it, those reaching into it end higher.
    let height = filter.rect[3] - filter.rect[1];
    for child in &mut filter.children {
        if !child.id.is_empty() || !matches!(child.kind, layout::NodeKind::Image { .. }) {
            continue;
        }
        if child.rect[1] >= height - up {
            shift(child, 0, -up);
        } else if child.rect[3] > height - up {
            child.rect[3] -= up;
        }
    }
    filter.rect[3] -= up;
    Ok(())
}

/// MAP-198F `chat`: the group lifted, the list and the controls without a counterpart left out, the chat moved onto the
/// list's place, and the filter's rows closed up.
pub(super) fn rewrite_chat(root: &mut LayoutNode) -> Result<(), String> {
    let at = child_at(root, GROUP)?;
    let group = root.children.remove(at);
    let [dx, dy, ..] = group.rect;
    for (n, mut child) in group.children.into_iter().enumerate() {
        shift(&mut child, dx, dy);
        root.children.insert(at + n, child);
    }
    root.children.remove(child_at(root, LIST)?);
    let out: BTreeSet<String> = LEFT_OUT
        .iter()
        .chain(&SECOND_STATES)
        .map(|id| id.to_ascii_lowercase())
        .collect();
    remove_where(root, &|node: &LayoutNode| {
        let id = node.id.to_ascii_lowercase();
        out.contains(&id) || id.starts_with(USER_ROWS)
    });
    for id in MOVED {
        let at = child_at(root, id)?;
        shift(&mut root.children[at], -SHIFT, 0);
    }
    root.rect[2] -= SHIFT;
    let filter = child_at(root, FILTER)?;
    close_filter_rows(&mut root.children[filter])
}

/// The rectangle of the control at `path`, in the root's coordinates: its first segment found at any depth, the rest
/// as children.
fn rect_of(root: &LayoutNode, path: &str) -> Option<[i32; 4]> {
    fn find<'a>(node: &'a LayoutNode, id: &str, origin: [i32; 2]) -> Option<(&'a LayoutNode, [i32; 2])> {
        for child in &node.children {
            if child.id.eq_ignore_ascii_case(id) {
                return Some((child, origin));
            }
        }
        for child in &node.children {
            let inner = [origin[0] + child.rect[0], origin[1] + child.rect[1]];
            if let Some(found) = find(child, id, inner) {
                return Some(found);
            }
        }
        None
    }
    let mut steps = path.split('/');
    let (mut node, mut origin) = find(root, steps.next()?, [0, 0])?;
    for step in steps {
        origin = [origin[0] + node.rect[0], origin[1] + node.rect[1]];
        node = node
            .children
            .iter()
            .find(|child| child.id.eq_ignore_ascii_case(step))?;
    }
    let [l, t, r, b] = node.rect;
    Some([origin[0] + l, origin[1] + t, origin[0] + r, origin[1] + b])
}

fn strings<'a>(items: impl IntoIterator<Item = &'a str>) -> Value {
    Value::Array(
        items
            .into_iter()
            .map(|item| Value::String(item.to_owned()))
            .collect(),
    )
}

/// MAP-198F `chat`: the chat values of `current` (the package's `hud.toml`) for the rewritten later layout `root`.
pub(super) fn chat_profile(current: &Table, root: &LayoutNode) -> Result<Table, String> {
    let mut hud = current.clone();
    let has = |path: &str| rect_of(root, path).is_some();
    let chat = hud
        .entry("chat")
        .or_insert_with(|| Value::Table(Table::new()))
        .as_table_mut()
        .ok_or("`chat` is not a table")?;

    let mut follow = Vec::new();
    for (control, to, edge, keep_height, right) in FOLLOW {
        let at = rect_of(root, control).ok_or(format!("it has no `{control}`"))?;
        let from = rect_of(root, to).ok_or(format!("it has no `{to}`"))?;
        let mut rule = Table::from_iter([
            ("control".to_owned(), Value::String(control.to_owned())),
            ("to".to_owned(), Value::String(to.to_owned())),
        ]);
        let (name, offset) = match edge {
            Edge::Top => ("top", Some(at[1] - from[1])),
            Edge::Bottom => ("bottom", Some(at[1] - from[3])),
            Edge::None => ("none", None),
        };
        rule.insert("edge".into(), Value::String(name.into()));
        if let Some(offset) = offset {
            rule.insert("offset".into(), Value::Integer(i64::from(offset)));
            rule.insert("keep_height".into(), Value::Boolean(keep_height));
        }
        if right {
            rule.insert("right".into(), Value::Boolean(true));
            // Q-2406: the output's text keeps its distance from the handle's right edge, as in the file.
            if control == RIGHT_OFFSET {
                rule.insert("right_offset".into(), Value::Integer(i64::from(at[2] - from[2])));
            }
        }
        follow.push(Value::Table(rule));
    }
    chat.insert("follow".into(), Value::Array(follow));
    // Q-2405 (HUD-108A): the room button opens a new room; the colour button, a palette CS doesn't have, is drawn and
    // does nothing.
    let buttons = BUTTONS.iter().map(|(control, action, arg)| {
        let mut row = Table::from_iter([
            ("control".to_owned(), Value::String((*control).to_owned())),
            ("action".to_owned(), Value::String((*action).to_owned())),
        ]);
        if let Some(arg) = arg {
            row.insert("arg".into(), Value::String((*arg).to_owned()));
        }
        Value::Table(row)
    });
    chat.insert("buttons".into(), Value::Array(buttons.collect()));

    // The second view hides the later pictures in the look's place; what the later layout lacks goes.
    if let Some(views) = chat.get_mut("views").and_then(Value::as_array_mut) {
        for view in views.iter_mut().filter_map(Value::as_table_mut) {
            let Some(hide) = view.get("hide").and_then(Value::as_array) else {
                continue;
            };
            let mut names: Vec<String> = Vec::new();
            for name in hide.iter().filter_map(Value::as_str) {
                let name = match VIEW_PICTURES.iter().find(|(look, _)| *look == name) {
                    Some((_, Some(later))) => *later,
                    Some((_, None)) => continue,
                    None => name,
                };
                if has(name) && !names.iter().any(|seen| seen == name) {
                    names.push(name.to_owned());
                }
            }
            view.insert("hide".into(), strings(names.iter().map(String::as_str)));
        }
    }
    // The look's `base_chat` covers the whole window; the later one is the output only, so those views take the
    // window's own rectangle.
    if let Some(hit) = chat.get_mut("hit").and_then(Value::as_array_mut) {
        for entry in hit.iter_mut() {
            if entry.as_str() == Some("base_chat") {
                *entry = Value::String(String::new());
            } else if entry.as_str().is_some_and(|name| !name.is_empty() && !has(name)) {
                return Err(format!("its view rectangle `{entry}` has no control"));
            }
        }
    }
    if let Some(handles) = chat.get_mut("drag_handles").and_then(Value::as_array_mut) {
        handles.retain(|handle| handle.get("control").and_then(Value::as_str).is_some_and(has));
    }
    for key in ["entry_controls", "pass_through"] {
        if let Some(list) = chat.get_mut(key).and_then(Value::as_array_mut) {
            list.retain(|name| name.as_str().is_some_and(has));
        }
    }
    let (channel, toggle) = STALL;
    if !has(toggle) {
        return Err(format!("it has no `{toggle}`"));
    }
    let row = chat
        .get_mut("channels")
        .and_then(Value::as_array_mut)
        .and_then(|channels| {
            channels
                .iter_mut()
                .filter_map(Value::as_table_mut)
                .find(|row| row.get("name").and_then(Value::as_str) == Some(channel))
        })
        .ok_or(format!("the profile has no `{channel}` channel"))?;
    row.insert("filter_toggle".into(), Value::String(toggle.to_owned()));

    let window = hud
        .entry("windows")
        .or_insert_with(|| Value::Table(Table::new()))
        .as_table_mut()
        .ok_or("`windows` is not a table")?
        .entry(CHAT)
        .or_insert_with(|| Value::Table(Table::new()))
        .as_table_mut()
        .ok_or("`windows.chat` is not a table")?;
    window.insert("search".into(), strings(SEARCH));
    Ok(hud)
}

#[cfg(test)]
mod tests {
    use super::*;

    /// A later chat box as the client has it: everything in `base_main`, the member list between the scroll column and
    /// the output, and ten filter rows.
    fn later() -> LayoutNode {
        let mut text = String::from(
            "format = 1\ndesign_size = [1024, 768]\n[root]\nkind = \"window\"\nrect = [1, 1, 572, 196]\n\
             [[root.children]]\nid = \"base_main\"\nkind = \"window\"\nrect = [0, -1, 572, 195]\n",
        );
        let group = |text: &mut String, id: &str, rect: &str| {
            *text +=
                &format!("[[root.children.children]]\nid = \"{id}\"\nkind = \"window\"\nrect = {rect}\n");
        };
        let child = |text: &mut String, id: &str, kind: &str, rect: &str| {
            let extra = match kind {
                "text" => "font = { role = \"ui\", size = 9.0 }\n",
                "entry" => "font = { role = \"ui\", size = 9.0 }\n",
                _ => "",
            };
            *text += &format!(
                "[[root.children.children.children]]\nid = \"{id}\"\nkind = \"{kind}\"\nrect = {rect}\n{extra}"
            );
        };
        group(&mut text, "base_button_area", "[31, 5, 559, 136]");
        group(&mut text, "base_chat", "[187, 4, 571, 166]");
        child(&mut text, "img_background2", "image", "[1, 1, 384, 162]");
        child(&mut text, "img_background", "image", "[2, 1, 384, 162]");
        child(&mut text, "img_edit_bg", "image", "[1, 134, 383, 155]");
        child(&mut text, "img_edit2", "image", "[6, 132, 30, 156]");
        child(&mut text, "img_edit1", "image", "[6, 132, 30, 156]");
        child(&mut text, "edit0", "entry", "[30, 136, 383, 154]");
        text += "[[root.children.children.children.children]]\nid = \"str_Ch\"\nkind = \"text\"\n\
                 rect = [0, 0, 353, 18]\nfont = { role = \"ui\", size = 9.0 }\n";
        child(&mut text, "img_sizechange", "image", "[372, 2, 384, 14]");
        child(&mut text, "text0", "text", "[17, 16, 359, 127]");
        for n in 1..=3 {
            child(
                &mut text,
                &format!("btn_check_user_{n}"),
                "button",
                "[3, 17, 15, 29]",
            );
        }
        group(&mut text, "base_chat_top", "[185, 165, 572, 190]");
        for (id, left) in [
            ("btn_chatroom", 319),
            ("btn_normal", 2),
            ("btn_private", 55),
            ("btn_shout", 108),
            ("btn_knights", 214),
            ("btn_union", 266),
            ("btn_party_force", 161),
            ("btn_clan", 214),
            ("btn_force", 266),
            ("btn_noah_knights", 215),
        ] {
            child(
                &mut text,
                id,
                "button",
                &format!("[{left}, 1, {}, 25]", left + 55),
            );
        }
        group(&mut text, "base_area", "[215, 3, 571, 162]");
        group(&mut text, "base_scroll", "[0, 3, 26, 194]");
        child(&mut text, "img_scr_bg2", "image", "[0, 3, 25, 163]");
        child(&mut text, "img_scr_bg", "image", "[0, 3, 25, 163]");
        child(&mut text, "btn_filter", "button", "[2, 17, 26, 41]");
        child(&mut text, "scroll", "scrollbar", "[2, 34, 26, 134]");
        text += "[[root.children.children.children.children]]\nid = \"scroll_bar\"\nkind = \"slider\"\n\
                 rect = [7, 23, 17, 77]\n\
                 [[root.children.children.children.children]]\nid = \"btn_scroll_Up\"\nkind = \"button\"\n\
                 rect = [0, 0, 24, 24]\n";
        child(&mut text, "btn_Color", "button", "[2, 0, 26, 24]");
        for role in [1, 0, 2] {
            text += &format!(
                "[[root.children.children.children.children]]\nid = \"\"\nkind = \"image\"\nrect = [0, 0, 24, 24]\n\
                 role = {role}\n"
            );
        }
        child(&mut text, "btn_chat_lock", "button", "[2, 164, 26, 188]");
        child(&mut text, "btn_option", "button", "[2, 134, 26, 158]");
        group(&mut text, "base_mapuserlist", "[24, 4, 192, 194]");
        child(&mut text, "img_background", "image", "[1, 1, 165, 162]");
        group(&mut text, "base_filter", "[25, 0, 151, 182]");
        // Three of the frame's pictures: a top corner, a side and a bottom corner.
        for rect in ["[0, 0, 9, 9]", "[0, 4, 10, 173]", "[0, 173, 9, 182]"] {
            child(&mut text, "", "image", rect);
        }
        // Ten rows: a toggle and an unnamed text, the shop row last and one pixel lower.
        let rows = [
            ("btn_check_normal", 4),
            ("btn_check_private", 18),
            ("btn_check_shout", 34),
            ("btn_check_party_force", 50),
            ("btn_check_clan", 66),
            ("btn_check_union", 82),
            ("btn_check_block", 98),
            ("btn_check_noah_knights", 114),
            ("btn_check_chatroom", 130),
            ("btn_check_userinfo", 146),
            ("btn_check_shop", 163),
        ];
        for (id, top) in rows {
            child(&mut text, "", "text", &format!("[4, {top}, 107, {}]", top + 15));
            child(
                &mut text,
                id,
                "button",
                &format!("[106, {}, 118, {}]", top + 3, top + 15),
            );
        }
        layout::read(text.as_bytes()).unwrap().root
    }

    fn ids(node: &LayoutNode) -> Vec<&str> {
        node.children.iter().map(|child| child.id.as_str()).collect()
    }

    /// MAP-198F `chat` (Q-2402): the group's children move to the root, the list and what has no counterpart go, the
    /// chat moves 163 px left onto the list's place, and the filter's rows close up.
    #[test]
    fn map_198f_the_later_chat_lifts_its_group_and_closes_the_list() {
        let mut root = later();
        assert!(
            chat_names()
                .iter()
                .all(|name| super::super::has_path(&root, &name.split('/').collect::<Vec<_>>()))
        );
        rewrite_chat(&mut root).unwrap();
        assert_eq!(root.rect, [1, 1, 409, 196]);
        assert_eq!(
            ids(&root),
            [
                "base_chat",
                "base_chat_top",
                "base_area",
                "base_scroll",
                "base_filter"
            ]
        );
        // Lifted by the group's place (0, -1), then 163 px left.
        assert_eq!(root.children[0].rect, [24, 3, 408, 165]);
        assert_eq!(root.children[1].rect, [22, 164, 409, 189]);
        assert_eq!(root.children[2].rect, [52, 2, 408, 161]);
        assert_eq!(root.children[3].rect, [0, 2, 26, 193]);
        assert_eq!(
            ids(&root.children[0]),
            [
                "img_background",
                "img_edit_bg",
                "img_edit1",
                "edit0",
                "img_sizechange",
                "text0"
            ]
        );
        assert!(!ids(&root.children[1]).contains(&"btn_force"));
        assert!(!ids(&root.children[1]).contains(&"btn_noah_knights"));
        assert_eq!(ids(&root.children[3])[0], "img_scr_bg");
        let colour = root.children[3].find_child("btn_Color").unwrap();
        assert!(matches!(colour.kind, layout::NodeKind::Button { .. }));
        assert_eq!(colour.children.len(), 3);
        // Four rows (16, 16, 16 and 17 px) go; the shop row takes the first one's place.
        let filter = &root.children[4];
        assert_eq!(filter.rect, [25, -1, 151, 116]);
        assert_eq!(filter.children.len(), 17);
        let frame: Vec<[i32; 4]> = filter.children[..3].iter().map(|child| child.rect).collect();
        assert_eq!(frame, [[0, 0, 9, 9], [0, 4, 10, 108], [0, 108, 9, 117]]);
        let shop = filter.children.iter().find(|child| child.id == STALL.1).unwrap();
        assert_eq!(shop.rect, [106, 101, 118, 113]);
        assert_eq!(
            filter.children.iter().filter(|child| child.rect[1] == 98).count(),
            1
        );
        // Without the group, the entry does not apply.
        let mut flat = later();
        flat.children[0].id = "other".into();
        assert_eq!(rewrite_chat(&mut flat), Err("it has no `base_main`".into()));
    }

    /// MAP-198F `chat`: the look's values with the later controls. The follow rules' offsets keep every control in
    /// place at the layout's size, the second view hides the later pictures, the full views take the window's
    /// rectangle, and the shop row toggles `stall`.
    #[test]
    fn map_198f_the_later_chat_values_keep_the_look_s_meaning() {
        let mut root = later();
        rewrite_chat(&mut root).unwrap();
        let current: Table = toml::from_str(
            "[chat]\nhit = ['base_chat', 'base_chat', 'btn_option', 'btn_option']\n\
             entry_controls = ['edit0', 'img_edit1']\npass_through = ['base_area']\n\
             views = [{ hide = [] }, { hide = ['img_background', 'img_scroll1', 'img_scroll2', 'img_scroll3', \
             'img_scrollback', 'img_sizeline', 'img_sizechange'] }, { fade = true }]\n\
             drag_handles = [{ control = 'btn_normal', views = [0, 1] }, { control = 'btn_option' }, \
             { control = 'img_sizeline' }]\n\
             [[chat.channels]]\nname = 'say'\nfilter_toggle = 'btn_check_normal'\n[[chat.channels]]\nname = 'stall'\n",
        )
        .unwrap();
        let hud = chat_profile(&current, &root).unwrap();
        let chat = hud["chat"].as_table().unwrap();
        let rule = |control: &str| {
            chat["follow"]
                .as_array()
                .unwrap()
                .iter()
                .find(|rule| rule["control"].as_str() == Some(control))
                .unwrap()
                .clone()
        };
        // The handle's top is 3 + 2; the output's text starts 2 px below its bottom (17).
        assert_eq!(rule("base_chat")["offset"].as_integer(), Some(-2));
        assert_eq!(rule("text0")["offset"].as_integer(), Some(2));
        assert_eq!(rule("text0")["edge"].as_str(), Some("bottom"));
        assert_eq!(rule("text0")["right_offset"].as_integer(), Some(-25));
        assert!(rule("edit0").get("right_offset").is_none());
        let buttons: Vec<(&str, &str, Option<&str>)> = chat["buttons"]
            .as_array()
            .unwrap()
            .iter()
            .map(|row| {
                (
                    row["control"].as_str().unwrap(),
                    row["action"].as_str().unwrap(),
                    row.get("arg").and_then(Value::as_str),
                )
            })
            .collect();
        assert_eq!(buttons, BUTTONS);
        assert_eq!(rule("btn_filter")["offset"].as_integer(), Some(14));
        assert_eq!(rule("btn_filter")["keep_height"].as_bool(), Some(true));
        assert_eq!(rule("btn_Color")["offset"].as_integer(), Some(-3));
        assert_eq!(rule("btn_Color")["keep_height"].as_bool(), Some(true));
        assert_eq!(rule("scroll")["offset"].as_integer(), Some(-7));
        assert!(rule("edit0").get("offset").is_none());
        assert_eq!(rule("edit0")["right"].as_bool(), Some(true));
        assert!(rule("base_scroll").get("right").is_none());
        let hide = chat["views"].as_array().unwrap()[1]["hide"].clone();
        assert_eq!(hide, strings(["img_background", "img_scr_bg", "img_sizechange"]));
        assert_eq!(chat["hit"], strings(["", "", "btn_option", "btn_option"]));
        assert_eq!(chat["drag_handles"].as_array().unwrap().len(), 2);
        assert_eq!(chat["entry_controls"], strings(["edit0", "img_edit1"]));
        assert_eq!(
            chat["channels"].as_array().unwrap()[1]["filter_toggle"].as_str(),
            Some(STALL.1)
        );
        assert_eq!(hud["windows"]["chat"]["search"], strings(SEARCH));
        // The engine binds every control of the chat in the rewritten layout with its search path; only `base_option`,
        // which the entry leaves out, is missing.
        let mut package = crate::writer::Package::default();
        let add = |package: &mut crate::writer::Package, id: &str, table: &Table| {
            package
                .add(vec![
                    crate::asset::ValidatedAsset::toml(
                        id,
                        cs_pack_core::AssetKind::Profile,
                        cs_pack_core::Role::Client,
                        table,
                    )
                    .unwrap(),
                ])
                .unwrap();
        };
        let manifest: Table = toml::from_str(&format!(
            "name = 'later_chat'\nversion = '1.0.0'\nprofile_api = '{}'\n[parts]\nvalues = ['hud']\n",
            cs_profile::PROFILE_API
        ))
        .unwrap();
        add(&mut package, cs_profile::MANIFEST_ID, &manifest);
        let window: Table = toml::from_str(&format!(
            "[windows.chat]\nsearch = {}\n[windows.chat.ids]\nbase_option = ''\n\
             [[chat.channels]]\nname = 'say'\nbutton = 'btn_normal'\nfilter_toggle = 'btn_check_normal'\n\
             send = 'say'\nreceive = ['say']\nroute = 'chat'\n\
             [[chat.channels]]\nname = 'alliance'\nbutton = 'btn_union'\nfilter_toggle = 'btn_check_union'\n\
             send = 'alliance'\nreceive = ['alliance']\nroute = 'chat'\n\
             [[chat.channels]]\nname = 'stall'\nfilter_toggle = {}\nreceive = ['stall']\nroute = 'chat'\n",
            hud["windows"]["chat"]["search"],
            chat["channels"].as_array().unwrap()[1]["filter_toggle"]
        ))
        .unwrap();
        add(&mut package, CHAT_FILE, &window);
        let engine = super::super::Engine::load(&package, &std::collections::BTreeMap::new()).unwrap();
        let bindings = engine.bindings();
        let expanded = bindings.expand(CHAT, 1, &root).bindings;
        let paths: Vec<&str> = expanded.iter().map(|binding| binding.path.as_str()).collect();
        for path in [
            "btn_normal",
            "btn_check_union",
            "scroll",
            "str_Ch",
            "img_sizechange",
            "base_filter",
        ] {
            assert!(paths.contains(&path), "{path} in {paths:?}");
        }
        let missing: Vec<String> = expanded
            .into_iter()
            .filter(|binding| binding.node.is_none())
            .map(|binding| binding.path)
            .collect();
        assert!(missing.is_empty(), "{missing:?}");
        // Without the stall channel the values do not apply.
        let mut bare = current.clone();
        bare["chat"]["channels"].as_array_mut().unwrap().pop();
        assert_eq!(
            chat_profile(&bare, &root),
            Err("the profile has no `stall` channel".into())
        );
    }
}
