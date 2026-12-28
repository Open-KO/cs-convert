//! MAP-198F (Q-2425): the later clan window, CSC-025's `clan_window`. Like the alliance window it is one the look has
//! none of: the step adds it at `status`'s place with the later window table's column 273, and `clans.window` names
//! its rows, pictures, texts and editors. `clan` and `clan_alt` keep the look's while it is drawn.

use cs_formats::layout::{LayoutNode, NodeKind};
use toml::{Table, Value};

use super::added::{GROUP, controls_before, program_text, record};
use super::windows::{
    lift, pressed_states, program_text as program_text_value, remove_ids, rename, set_text,
};

/// The window, as the engine binds it with `clans.window`.
pub(super) const CLAN: &str = "clan_window";
/// Its column in the later window table.
pub(super) const COLUMN: usize = 273;

/// The profile keys the step writes, which the engine must declare.
const KEYS: [&str; 3] = ["clans.window", "clans.notice_max", "clans.note_max"];

pub(super) fn declared() -> bool {
    cs_profile::engine::profile_schema()
        .is_ok_and(|schema| KEYS.iter().all(|key| schema.entry(key).is_some()))
}

/// The page's fields (CSC-021) from the later layout's names, and `btn_union` (`btn_clan_union`).
const RENAMES: [(&str, &str); 6] = [
    ("text_clan_name", "Text_ClansName"),
    ("text_clan_duty", "Text_clan_Duty"),
    ("text_clan_grade", "Text_ClansGrade"),
    ("text_clan_member_count", "Text_clan_MemberCount"),
    ("text_current_member_count", "Text_clan_online"),
    ("btn_clan_union", "btn_union"),
];
/// The page's fields and buttons with the same name in both, and the close button.
const FIELDS: [&str; 13] = [
    "img_symbol",
    "scrollbar_list",
    "text_notice",
    "btn_clan_refresh",
    "btn_clan_admit",
    "btn_clan_appoint",
    "btn_clan_remove",
    "btn_clan_whisper",
    "btn_clan_party",
    "btn_clan_transfer",
    "btn_clan_save",
    "btn_clan_point",
    "btn_close",
];
/// What MAP-198F leaves out on the root.
const OUT: [&str; 7] = [
    "Base_ClanSkillState",
    "text_siege_point",
    "btn_clan_ladder_point",
    "btn_force",
    "btn_title",
    "btn_sendmail",
    "group_purge",
];
/// What it leaves out in each editor (Q-2452): the hint over the empty entry, which would be drawn over the typed text.
const EDITOR_OUT: [(&str, &str); 2] = [("group_notice", "text_warning"), ("group_memo", "text_warning")];
/// What it leaves out in each row: the title entry. Its unnamed texts go too.
const ROW_OUT: [&str; 1] = ["edit_title"];
/// The rows' class pictures that no `class_pictures` row names: 2613's Kurian pictures (Q-2426).
const ROW_PICTURES_OUT: [&str; 2] = ["img_class_4", "img_class_9"];

/// The labels the later layout leaves empty, and the program texts they take, by the editor (or the root) they are in.
const LABELS: [(Option<&str>, &str, u32); 11] = [
    (None, "rank", 200005),
    (None, "title_notice", 200007),
    (None, "class", 200008),
    (None, "duty", 200009),
    (None, "name", 200010),
    (None, "lv", 200011),
    (None, "memo", 200012),
    (None, "last", 200013),
    (Some("group_notice"), "title_notice", 200003),
    (Some("group_memo"), "title_memo", 200000),
    (Some("group_memo"), "subtitle_memo", 200001),
];

/// `status`'s tab controls that the window's tabs of the same name show.
const TABS: [&str; 2] = ["btn_state", "btn_friends"];
/// The clan's own tab, the current one, drawn pressed in all four states (Q-2412).
pub(super) const OWN_TAB: &str = "btn_clan";
const ROWS: usize = 5;
const ONLINE_TEXT: u32 = 30024;
/// `last_text`: online, hours, days and unknown.
const LAST_TEXT: [(&str, u32); 4] = [
    ("online", 30012),
    ("hours", 30011),
    ("days", 30010),
    ("unknown", 30013),
];
const NOTICE: [(&str, &str); 6] = [
    ("button", "btn_clan_notice"),
    ("group", "group_notice"),
    ("entry", "group_notice/edit_notice"),
    ("count", "group_notice/text_byte"),
    ("ok", "group_notice/btn_notice_ok"),
    ("cancel", "group_notice/btn_notice_cancel"),
];
const NOTE: [(&str, &str); 6] = [
    ("button", "btn_clan_memo"),
    ("group", "group_memo"),
    ("entry", "group_memo/edit_memo"),
    ("count", "group_memo/text_byte"),
    ("ok", "group_memo/btn_memo_ok"),
    ("cancel", "group_memo/btn_memo_cancel"),
];
/// The notice's and the note's most bytes in the later client: the limits its layout draws beside the counts (Q-2452).
const NOTICE_MAX: i64 = 200;
const NOTE_MAX: i64 = 20;

/// KOP-189's rows with 2613's picture numbers (Q-2426): nation 2's four are 0 to 3, the other nation's 5 to 8.
fn class_pictures() -> Value {
    Value::Array(
        crate::profile::npc::class_rows()
            .into_iter()
            .map(|(classes, nations, group)| {
                let suffix = if nations.is_empty() { group + 5 } else { group };
                let mut row = Table::new();
                row.insert("classes".into(), classes.into());
                row.insert("nations".into(), nations.into());
                row.insert("suffix".into(), Value::String(suffix.to_string()));
                Value::Table(row)
            })
            .collect(),
    )
}

/// `clans.window` (CSC-025) for the later layout, rewritten.
pub(super) fn window_value() -> Value {
    let mut window = Table::new();
    window.insert("tabs".into(), Value::Table(record(&TABS.map(|tab| (tab, tab)))));
    let rows = (0..ROWS)
        .map(|row| {
            let group = format!("grp_member_list_{row}");
            Value::Table(record(&[
                ("group", &group),
                ("select", &format!("btn_selected{row}")),
                ("duty", &format!("{group}/text_duty")),
                ("name", &format!("{group}/text_character")),
                ("level", &format!("{group}/text_level")),
                ("note", &format!("{group}/text_memo")),
                ("last", &format!("{group}/text_last_access")),
                ("picture", &format!("{group}/img_class_")),
            ]))
        })
        .collect();
    window.insert("rows".into(), Value::Array(rows));
    window.insert("class_pictures".into(), class_pictures());
    window.insert("online_text".into(), program_text(ONLINE_TEXT));
    window.insert(
        "last_text".into(),
        Value::Table(
            LAST_TEXT
                .iter()
                .map(|(key, id)| ((*key).to_owned(), program_text(*id)))
                .collect(),
        ),
    );
    window.insert("notice".into(), Value::Table(record(&NOTICE)));
    window.insert("note".into(), Value::Table(record(&NOTE)));
    Value::Table(window)
}

/// The controls the entry names, as paths in the later layout before it is rewritten.
pub(super) fn clan_names() -> Vec<String> {
    let mut names = controls_before(&window_value(), &RENAMES, &FIELDS);
    // The class pictures by their suffixes, and the labels.
    names.retain(|name| !name.ends_with("/img_class_"));
    for row in 0..ROWS {
        for suffix in ["0", "1", "2", "3", "5", "6", "7", "8"] {
            names.push(format!("{GROUP}/grp_member_list_{row}/img_class_{suffix}"));
        }
    }
    names.push(format!("{GROUP}/{OWN_TAB}"));
    for (editor, label, _) in LABELS {
        names.push(match editor {
            Some(editor) => format!("{GROUP}/{editor}/{label}"),
            None => format!("{GROUP}/{label}"),
        });
    }
    names.sort();
    names.dedup();
    names
}

/// The later layout as the window draws it: the group lifted, the page's fields under their names, its labels given
/// their texts, and what MAP-198F leaves out gone.
pub(super) fn rewrite_clan(root: &mut LayoutNode) -> Result<(), String> {
    lift(root, GROUP)?;
    for (from, to) in RENAMES {
        rename(root, from, to)?;
    }
    remove_ids(root, &OUT);
    let at = super::child_at(root, OWN_TAB)?;
    let tab = &mut root.children[at];
    let states = pressed_states(tab)?;
    tab.children
        .retain(|child| !matches!(child.kind, NodeKind::Image { .. }));
    tab.children.extend(states);
    for row in 0..ROWS {
        let at = super::child_at(root, &format!("grp_member_list_{row}"))?;
        let row = &mut root.children[at];
        remove_ids(row, &ROW_OUT);
        remove_ids(row, &ROW_PICTURES_OUT);
        row.children
            .retain(|child| !(child.id.is_empty() && matches!(child.kind, NodeKind::Text(_))));
    }
    for (editor, id) in EDITOR_OUT {
        let at = super::child_at(root, editor)?;
        remove_ids(&mut root.children[at], &[id]);
    }
    for (editor, label, id) in LABELS {
        let parent = match editor {
            Some(editor) => {
                let at = super::child_at(root, editor)?;
                &mut root.children[at]
            }
            None => &mut *root,
        };
        set_text(parent, label, Some(program_text_value(id)))?;
    }
    Ok(())
}

/// `social` with `clans.window` and the notice's and note's sizes. None without a `clans` table.
pub(super) fn with_window(social: &Table) -> Option<Table> {
    let mut social = social.clone();
    let clans = social.get_mut("clans")?.as_table_mut()?;
    clans.insert("window".into(), window_value());
    clans.insert("notice_max".into(), Value::Integer(NOTICE_MAX));
    clans.insert("note_max".into(), Value::Integer(NOTE_MAX));
    Some(social)
}

#[cfg(test)]
mod tests {
    use cs_formats::layout::TextValue;

    use super::super::added::{CLOSE, controls_after, layout_with};
    use super::*;

    fn text_at<'a>(root: &'a LayoutNode, path: &[&str]) -> Option<&'a TextValue> {
        let (first, rest) = path.split_first()?;
        let child = root.children.iter().find(|child| child.id == *first)?;
        if rest.is_empty() {
            match &child.kind {
                NodeKind::Text(text) => text.text.as_ref(),
                _ => None,
            }
        } else {
            text_at(child, rest)
        }
    }

    /// MAP-198F (Q-2425): the later layout's group is lifted, the page's fields take their names, the labels their
    /// program texts, and what the entry leaves out goes; every control `clans.window` names is then on its path.
    #[test]
    fn q2425_the_later_clan_window_as_drawn() {
        let mut paths = clan_names();
        assert!(
            paths
                .iter()
                .all(|path| path == CLOSE || path.starts_with("group/"))
        );
        for path in [
            "group/text_clan_name",
            "group/btn_clan_union",
            "group/btn_clan",
            "group/grp_member_list_4/img_class_8",
            "group/group_memo/title_memo",
        ] {
            assert!(paths.contains(&path.to_owned()), "{path}");
        }
        assert!(
            !paths
                .iter()
                .any(|path| path.ends_with("img_class_4") || path.ends_with("/img_class_"))
        );
        paths.extend(OUT.iter().map(|id| format!("group/{id}")));
        paths.extend((0..ROWS).flat_map(|row| {
            ["edit_title", "img_class_4", "img_class_9"].map(|id| format!("group/grp_member_list_{row}/{id}"))
        }));
        paths.extend(EDITOR_OUT.map(|(editor, id)| format!("group/{editor}/{id}")));
        let labels: Vec<&str> = LABELS.iter().map(|(_, label, _)| *label).collect();
        let mut root = layout_with(&paths, &labels);
        // The own tab's four state pictures, each its own.
        let group = root
            .children
            .iter_mut()
            .find(|child| child.id == "group")
            .unwrap();
        let tab = group
            .children
            .iter_mut()
            .find(|child| child.id == OWN_TAB)
            .unwrap();
        let picture = |role: u32| {
            let mut state = tab.clone();
            state.id = String::new();
            state.role = role;
            state.children = Vec::new();
            state.kind = NodeKind::Image {
                texture: Some(format!("state_{role}")),
                uv: [0.0; 4],
                animated: false,
                fps: 0.0,
            };
            state
        };
        let states: Vec<LayoutNode> = (0..4).map(picture).collect();
        tab.children = states;
        rewrite_clan(&mut root).unwrap();
        // Q-2412: the own tab is drawn pressed in all four states.
        let tab = root.children.iter().find(|child| child.id == OWN_TAB).unwrap();
        let drawn: Vec<(u32, Option<&str>)> = tab
            .children
            .iter()
            .filter_map(|child| match &child.kind {
                NodeKind::Image { texture, .. } => Some((child.role, texture.as_deref())),
                _ => None,
            })
            .collect();
        assert_eq!(
            drawn,
            (0..4).map(|role| (role, Some("state_1"))).collect::<Vec<_>>()
        );
        let has = |path: &str| {
            crate::profile::front::later_hud::has_path(&root, &path.split('/').collect::<Vec<_>>())
        };
        // A row's `picture` is a prefix, not a control.
        for path in controls_after(&window_value(), &RENAMES, &FIELDS)
            .into_iter()
            .filter(|path| !path.ends_with("/img_class_"))
        {
            assert!(has(&path), "{path}");
        }
        for gone in OUT
            .iter()
            .map(|id| (*id).to_owned())
            .chain([
                "group".into(),
                "text_clan_name".into(),
                "grp_member_list_2/img_class_9".into(),
            ])
            .chain(["grp_member_list_0/edit_title".into()])
        {
            assert!(!has(&gone), "{gone}");
        }
        assert!(has("grp_member_list_2/img_class_5"));
        let id = |id: u32| {
            Some(TextValue::Id(cs_formats::strings::StringId(format!(
                "ko.text.{id}"
            ))))
        };
        assert_eq!(text_at(&root, &["rank"]).cloned(), id(200005));
        assert_eq!(text_at(&root, &["title_notice"]).cloned(), id(200007));
        assert_eq!(
            text_at(&root, &["group_notice", "title_notice"]).cloned(),
            id(200003)
        );
        assert_eq!(
            text_at(&root, &["group_memo", "subtitle_memo"]).cloned(),
            id(200001)
        );
        assert!(!has("group_memo/text_warning") && !has("group_notice/text_warning"));
    }

    /// CSC-025 (Q-2425, Q-2426): `clans.window` has five rows and KOP-189's class rows with 2613's picture numbers; the
    /// notice and the note take the later sizes.
    #[test]
    fn csc_025_q2425_the_clan_window_s_values() {
        let value = window_value();
        assert_eq!(value["rows"].as_array().unwrap().len(), ROWS);
        assert_eq!(
            value["rows"][4]["picture"].as_str(),
            Some("grp_member_list_4/img_class_")
        );
        let pictures = value["class_pictures"].as_array().unwrap();
        let suffixes: Vec<&str> = pictures
            .iter()
            .map(|row| row["suffix"].as_str().unwrap())
            .collect();
        assert_eq!(suffixes, ["0", "1", "2", "3", "5", "6", "7", "8"]);
        assert_eq!(pictures[0]["nations"], Value::Array(vec![Value::Integer(2)]));
        assert_eq!(pictures[4]["nations"], Value::Array(vec![]));
        assert_eq!(pictures[3]["classes"], Value::Array(vec![]));
        assert_eq!(value["last_text"]["days"].as_str(), Some("ko.text.30010"));
        assert_eq!(value["online_text"].as_str(), Some("ko.text.30024"));
        let social: Table = toml::from_str("[clans]\nnotice_max = 128\n").unwrap();
        let with = with_window(&social).unwrap();
        assert_eq!(with["clans"]["window"], value);
        assert_eq!(with["clans"]["notice_max"].as_integer(), Some(200));
        assert_eq!(with["clans"]["note_max"].as_integer(), Some(20));
        assert!(with_window(&Table::new()).is_none());
    }
}
