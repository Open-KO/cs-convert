//! MAP-198F (Q-2447): the later alliance window, CSC-052's `alliance_window`. The look has no such window: the step
//! adds it to the registry at `status`'s place with the later window table's column 274, and `alliances.window` names
//! its controls. It is drawn only with `status`, whose later tab controls its `tabs` name; otherwise both go again.

use cs_formats::layout::LayoutNode;
use toml::{Table, Value};

use super::added::{CLOSE, GROUP, controls_before, program_text, record};
use super::windows::{lift, remove_ids, rename};

/// The window, as the engine binds it with `alliances.window`.
pub(super) const ALLIANCE: &str = "alliance_window";
/// Its column in the later window table (MAP-198F).
pub(super) const COLUMN: usize = 274;

/// The profile keys the step writes, which the engine must declare.
const KEYS: [&str; 4] = [
    "alliances.window",
    "alliances.officer_duties",
    "alliances.officers",
    "alliances.notice_max",
];
/// CSS-072A (MAP-198F): the duties whose members `AllianceList` lists as officers, how many of them per clan (the
/// later layout's rows) and the notice's most bytes.
const OFFICER_DUTIES: [i64; 2] = [1, 2];
const NOTICE_MAX: i64 = 200;

/// Whether the engine declares CSC-052's keys.
pub(super) fn declared() -> bool {
    cs_profile::engine::profile_schema()
        .is_ok_and(|schema| KEYS.iter().all(|key| schema.entry(key).is_some()))
}

/// The fields the window shares with `alliance_leader` (CSC-052), from the later layout's names.
const RENAMES: [(&str, &str); 4] = [
    ("text_knights_name", "text_knightsname"),
    ("text_knights_grade", "text_knightsgrade"),
    ("btn_knights_refresh", "btn_refresh"),
    ("btn_knights_remove", "btn_remove"),
];
/// The shared fields with the same name in both, and the close button.
const FIELDS: [&str; 6] = [
    "text_knights_duty",
    "img_symbol",
    "btn_knights",
    "btn_knights_leave",
    "scrollbar_notice",
    CLOSE,
];
/// What MAP-198F leaves out: the force tab, the clan list's scroll bar (four clans always fit) and the removal area;
/// and the notice editor's warning.
const OUT: [&str; 3] = ["btn_force", "scrollbar_list", "area_remove"];
const WARNING: (&str, &str) = ("group_notice", "text_warning");

/// `status`'s tab controls that the window's tabs of the same name show (MAP-402: on `status`'s root once rewritten).
const TABS: [&str; 2] = ["btn_state", "btn_friends"];
const CLAN_TAB: &str = "btn_clan";
const CLANS: usize = 4;
const OFFICERS: usize = 4;
const COUNT: &str = "text_union_count";
/// The clan count's program text, its printf code named `{count}`.
const COUNT_TEXT: u32 = 30033;
const NOTICE_TEXT: &str = "text_notice";
const NOTICE: [(&str, &str); 6] = [
    ("button", "btn_knights_notice"),
    ("group", "group_notice"),
    ("entry", "group_notice/edit_notice"),
    ("count", "group_notice/text_byte"),
    ("ok", "group_notice/btn_notice_ok"),
    ("cancel", "group_notice/btn_notice_cancel"),
];
const REMOVE_CONFIRM: [(&str, &str); 4] = [
    ("group", "group_purge"),
    ("text", "group_purge/str_purge"),
    ("ok", "group_purge/btn_purge_ok"),
    ("cancel", "group_purge/btn_purge_cancle"),
];
/// The removal question's program text, its printf code named `{clan}`.
const REMOVE_MESSAGE: u32 = 8710;
/// CSS-072A: the refused notice's result row, every code with one program text.
pub(super) const NOTICE_RESULT: (&str, u32) = ("alliance_notice", 30029);
/// The clan notice's row, whose colour and showing the alliance notice's takes.
const CLAN_NOTICE: &str = "clan_notice";

/// `alliances.window` (CSC-052) for the later layout, rewritten.
pub(super) fn window_value() -> Value {
    let mut window = Table::new();
    window.insert("tabs".into(), Value::Table(record(&TABS.map(|tab| (tab, tab)))));
    window.insert("clan_tab".into(), Value::String(CLAN_TAB.into()));
    let clans = (0..CLANS)
        .map(|clan| {
            let group = format!("grp_knights_{clan}");
            let officers = (0..OFFICERS)
                .map(|officer| {
                    let row = format!("{group}/grp_member_list_{officer}");
                    Value::Table(record(&[
                        ("group", &row),
                        ("duty", &format!("{row}/text_duty")),
                        ("name", &format!("{row}/text_character")),
                    ]))
                })
                .collect();
            let mut entry = record(&[
                ("group", &group),
                ("select", &format!("btn_selected{clan}")),
                ("name", &format!("{group}/text_knights_name")),
            ]);
            entry.insert("officers".into(), Value::Array(officers));
            Value::Table(entry)
        })
        .collect();
    window.insert("clans".into(), Value::Array(clans));
    window.insert("count".into(), Value::String(COUNT.into()));
    window.insert("count_text".into(), program_text(COUNT_TEXT));
    window.insert("notice_text".into(), Value::String(NOTICE_TEXT.into()));
    window.insert("notice".into(), Value::Table(record(&NOTICE)));
    let mut confirm = record(&REMOVE_CONFIRM);
    confirm.insert("message".into(), program_text(REMOVE_MESSAGE));
    window.insert("remove_confirm".into(), Value::Table(confirm));
    Value::Table(window)
}

/// The window's controls as the rewritten layout has them.
#[cfg(test)]
fn controls() -> Vec<String> {
    super::added::controls_after(&window_value(), &RENAMES, &FIELDS)
}

/// The controls the entry names, as paths in the later layout before it is rewritten.
pub(super) fn alliance_names() -> Vec<String> {
    controls_before(&window_value(), &RENAMES, &FIELDS)
}

/// The later layout as the window draws it: [`GROUP`] lifted, the shared fields under CSC-052's names, and what
/// MAP-198F leaves out gone.
pub(super) fn rewrite_alliance(root: &mut LayoutNode) -> Result<(), String> {
    lift(root, GROUP)?;
    for (from, to) in RENAMES {
        rename(root, from, to)?;
    }
    remove_ids(root, &OUT);
    let (group, warning) = WARNING;
    let at = super::child_at(root, group)?;
    remove_ids(&mut root.children[at], &[warning]);
    Ok(())
}

/// `social` with `alliances.window`, the officers' and the notice's values and, with a results list, the alliance notice's result row (after the other
/// alliance rows, with the clan notice's colour and showing). None without an `alliances` table.
pub(super) fn with_window(social: &Table) -> Option<Table> {
    let mut social = social.clone();
    let alliances = social.get_mut("alliances")?.as_table_mut()?;
    alliances.insert("window".into(), window_value());
    alliances.insert(
        "officer_duties".into(),
        Value::Array(OFFICER_DUTIES.map(Value::Integer).to_vec()),
    );
    alliances.insert("officers".into(), Value::Integer(OFFICERS as i64));
    alliances.insert("notice_max".into(), Value::Integer(NOTICE_MAX));
    let Some(results) = social
        .get_mut("social")
        .and_then(|social| social.get_mut("results"))
        .and_then(Value::as_array_mut)
    else {
        return Some(social);
    };
    let (action, text) = NOTICE_RESULT;
    let action_of = |row: &Value| row.get("action").and_then(Value::as_str).map(str::to_owned);
    if !results
        .iter()
        .any(|row| action_of(row).as_deref() == Some(action))
    {
        let mut row = Table::new();
        row.insert("action".into(), Value::String(action.into()));
        row.insert("code".into(), Value::String("*".into()));
        row.insert("text".into(), program_text(text));
        if let Some(clan) = results.iter().find(|row| {
            action_of(row).as_deref() == Some(CLAN_NOTICE)
                && row.get("code").and_then(Value::as_str) == Some("*")
        }) {
            for key in ["colour", "show"] {
                if let Some(value) = clan.get(key) {
                    row.insert(key.into(), value.clone());
                }
            }
        }
        let at = results
            .iter()
            .rposition(|row| action_of(row).is_some_and(|action| action.starts_with("alliance_")))
            .map_or(results.len(), |at| at + 1);
        results.insert(at, Value::Table(row));
    }
    Some(social)
}

#[cfg(test)]
mod tests {
    use super::*;

    /// MAP-198F (Q-2447): the later layout's group is lifted, the shared fields take CSC-052's names and what the
    /// entry leaves out goes; every control `alliances.window` names is then on its path.
    #[test]
    fn q2447_the_later_alliance_window_as_drawn() {
        let mut paths = alliance_names();
        assert!(
            paths
                .iter()
                .all(|path| path == CLOSE || path.starts_with("group/"))
        );
        assert!(paths.contains(&"group/text_knights_name".to_owned()));
        assert!(paths.contains(&"group/grp_knights_3/grp_member_list_3/text_character".to_owned()));
        paths.extend(
            [
                "group/btn_force",
                "group/scrollbar_list",
                "group/area_remove",
                "group/group_notice/text_warning",
            ]
            .map(str::to_owned),
        );
        let mut root = super::super::added::layout_with(&paths, &[]);
        rewrite_alliance(&mut root).unwrap();
        for path in controls() {
            assert!(
                super::super::has_path(&root, &path.split('/').collect::<Vec<_>>()),
                "{path}"
            );
        }
        for gone in [
            "group",
            "btn_force",
            "scrollbar_list",
            "area_remove",
            "group_notice/text_warning",
            "text_knights_name",
        ] {
            assert!(
                !super::super::has_path(&root, &gone.split('/').collect::<Vec<_>>()),
                "{gone}"
            );
        }
        // The clans' own name texts keep theirs.
        assert!(super::super::has_path(
            &root,
            &["grp_knights_0", "text_knights_name"]
        ));
        // Without the group the entry does not apply.
        assert!(rewrite_alliance(&mut super::super::added::layout_with(&[CLOSE.to_owned()], &[])).is_err());
    }

    /// CSC-052 (Q-2447): `alliances.window` has four clans of four officers and the numbered texts; the notice's
    /// result row follows the alliance rows with the clan notice's colour and showing.
    #[test]
    fn csc_052_q2447_the_alliance_window_s_values() {
        let value = window_value();
        let clans = value["clans"].as_array().unwrap();
        assert_eq!(clans.len(), CLANS);
        assert!(
            clans
                .iter()
                .all(|clan| clan["officers"].as_array().unwrap().len() == OFFICERS)
        );
        assert_eq!(clans[1]["select"].as_str(), Some("btn_selected1"));
        assert_eq!(value["count_text"].as_str(), Some("ko.text.30033"));
        assert_eq!(value["remove_confirm"]["message"].as_str(), Some("ko.text.8710"));
        assert_eq!(value["tabs"]["btn_friends"].as_str(), Some("btn_friends"));
        let social: Table = toml::from_str(
            "[alliances]\nmax_clans = 4\n[social]\nresults = [\
             {action = \"clan_notice\", code = \"*\", colour = 7, show = \"line\", text = \"ko.text.1\"},\
             {action = \"alliance_leave\", code = \"*\", show = \"none\"},\
             {action = \"friend_add\", code = \"*\", show = \"none\"}]\n",
        )
        .unwrap();
        let with = with_window(&social).unwrap();
        assert_eq!(with["alliances"]["window"], value);
        assert_eq!(with["alliances"]["max_clans"].as_integer(), Some(4));
        assert_eq!(
            with["alliances"]["officer_duties"],
            Value::Array(vec![Value::Integer(1), Value::Integer(2)])
        );
        assert_eq!(with["alliances"]["officers"].as_integer(), Some(4));
        assert_eq!(with["alliances"]["notice_max"].as_integer(), Some(200));
        let results = with["social"]["results"].as_array().unwrap();
        assert_eq!(results.len(), 4);
        let row = results[2].as_table().unwrap();
        assert_eq!(row["action"].as_str(), Some("alliance_notice"));
        assert_eq!(row["text"].as_str(), Some("ko.text.30029"));
        assert_eq!(
            (row["colour"].as_integer(), row["show"].as_str()),
            (Some(7), Some("line"))
        );
        // Once is enough.
        assert_eq!(
            with_window(&with).unwrap()["social"]["results"]
                .as_array()
                .unwrap()
                .len(),
            4
        );
        // No alliances table: nothing to write.
        assert!(with_window(&toml::from_str("[social]\nresults = []\n").unwrap()).is_none());
    }

    #[test]
    fn q2447_the_registry_entry_is_status_s_with_the_later_layouts() {
        let status: Table =
            toml::from_str("styles = [\"dock_left\"]\nlayout = \"ui/a.cslayout\"\nplace = { anchor = { edge = \"top-left\" } }\n")
                .unwrap();
        let entry = super::super::added::registry_entry(
            &status,
            [(1, "ui/b.cslayout".into()), (2, "ui/c.cslayout".into())],
        );
        assert_eq!(entry["styles"], status["styles"]);
        assert_eq!(entry["place"], status["place"]);
        assert_eq!(entry["layout"]["2"].as_str(), Some("ui/c.cslayout"));
    }
}
