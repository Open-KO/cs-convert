//! MAP-198F (Q-2432): the later ranking board, CSC-090A's `rankings.board`. It is a window the look has none of: the
//! step adds it centred with the later window table's column 337, and the task bar's rank button opens it.

use cs_formats::layout::LayoutNode;
use toml::{Table, Value};

use super::added::{program_text, record};
use super::windows::{program_text as program_text_value, set_text};

/// The window, as `rankings.board` names it.
pub(super) const RANKING_BOARD: &str = "ranking_board";
/// Its column in the later window table.
pub(super) const COLUMN: usize = 337;

/// The profile key the step writes, which the engine must declare.
const KEY: &str = "rankings.board";

pub(super) fn declared() -> bool {
    cs_profile::engine::profile_schema().is_ok_and(|schema| schema.entry(KEY).is_some())
}

/// The rankings it shows, each with its title and information strings; the first is chosen at first.
const TITLES: [(i64, u32, &[u32]); 2] = [(2, 15951, &[43592]), (1, 43596, &[43592])];
/// The names of places 1 to 3.
const TOP: [&str; 3] = ["rank_top_1", "rank_top_2", "rank_top_3"];
/// The scrolled rows: their names and their places.
const ROWS: usize = 8;
const NAME: &str = "rank_";
const PLACE: &str = "str_userid_";
/// The own place, its text with `{place}` and, without one, the control's own text.
const OWN: &str = "myrank";
const OWN_TEXT: u32 = 43593;
const CHANGE: &str = "str_fluctuation";
/// The up, same and down images.
const ARROWS: &str = "base_fluctuation";
const SCROLL: &str = "main_scroll";
const CHOOSER: [(&str, &str); 4] = [
    ("button", "btn_open_title"),
    ("group", "base_title_list"),
    ("list", "base_title_list/list_title_list"),
    ("current", "cur_title"),
];
/// The board's fixed labels; the third is empty.
const LABELS: [(&str, Option<u32>); 3] = [
    ("default_0", Some(43590)),
    ("default_1", Some(43591)),
    ("default_2", None),
];

/// The task bar's rank button, which opens the board.
pub(super) const RANK_BUTTON: (&str, &str) = ("base_menu", "btn_rank");

/// `rankings.board` (CSC-090A) for the later layout; `prefix` is the string ID prefix of its literals (KOP-022), which
/// gives `own_none` the own-place control's text.
pub(super) fn board_value(prefix: &str) -> Value {
    let titles = TITLES
        .iter()
        .map(|(ranking, title, info)| {
            Value::Table(Table::from_iter([
                ("ranking".to_owned(), Value::Integer(*ranking)),
                ("title".to_owned(), program_text(*title)),
                (
                    "info".to_owned(),
                    Value::Array(info.iter().map(|id| program_text(*id)).collect()),
                ),
            ]))
        })
        .collect();
    let numbered = |stem: &str| -> Value {
        Value::Array(
            (0..ROWS)
                .map(|row| Value::String(format!("{stem}{row}")))
                .collect(),
        )
    };
    let strings = |items: &[&str]| -> Value {
        Value::Array(
            items
                .iter()
                .map(|item| Value::String((*item).to_owned()))
                .collect(),
        )
    };
    let mut own = Table::new();
    own.insert("control".into(), Value::String(OWN.into()));
    own.insert("text".into(), program_text(OWN_TEXT));
    Value::Table(Table::from_iter([
        ("window".to_owned(), Value::String(RANKING_BOARD.into())),
        ("titles".to_owned(), Value::Array(titles)),
        ("top".to_owned(), strings(&TOP)),
        ("places".to_owned(), numbered(PLACE)),
        ("rows".to_owned(), numbered(NAME)),
        ("own".to_owned(), Value::Table(own)),
        ("own_none".to_owned(), Value::String(format!("{prefix}.{OWN}"))),
        ("change".to_owned(), Value::String(CHANGE.into())),
        (
            "arrows".to_owned(),
            Value::Array((0..3).map(|at| Value::String(format!("{ARROWS}/{at}"))).collect()),
        ),
        ("scroll".to_owned(), Value::String(SCROLL.into())),
        ("chooser".to_owned(), Value::Table(record(&CHOOSER))),
    ]))
}

/// The controls `rankings.board` names, which the layout must have.
pub(super) fn board_names() -> Vec<String> {
    let mut names: Vec<String> = TOP.iter().map(|id| (*id).to_owned()).collect();
    names.extend((0..ROWS).flat_map(|row| [format!("{NAME}{row}"), format!("{PLACE}{row}")]));
    names.extend([OWN, CHANGE, SCROLL].map(str::to_owned));
    names.extend((0..3).map(|at| format!("{ARROWS}/{at}")));
    names.extend(CHOOSER.iter().map(|(_, path)| (*path).to_owned()));
    names
}

/// The later layout as the board draws it: its labels take their program texts.
pub(super) fn rewrite_board(root: &mut LayoutNode) -> Result<(), String> {
    for (label, id) in LABELS {
        let text = match id {
            Some(id) => Some(program_text_value(id)),
            None => Some(cs_formats::layout::TextValue::Literal(String::new())),
        };
        set_text(root, label, text)?;
    }
    Ok(())
}

/// `social` with `rankings.board`, or none without a `rankings` table to put it in.
pub(super) fn with_window(social: &Table, prefix: &str) -> Option<Table> {
    let mut social = social.clone();
    let rankings = social.get_mut("rankings")?.as_table_mut()?;
    rankings.insert("board".into(), board_value(prefix));
    Some(social)
}

#[cfg(test)]
mod tests {
    use cs_formats::layout::{NodeKind, TextValue};
    use cs_profile::engine::ui_bindings::social::RankingBoard;

    use super::super::added::layout_with;
    use super::*;

    const PREFIX: &str = "ko.ui.ui.board";

    /// CSC-090A (Q-2432): `rankings.board` is the engine's shape, with the two rankings, eight rows, the own place's
    /// string and, without a place, the control's own text.
    #[test]
    fn csc_090a_q2432_the_board_s_value() {
        let board: RankingBoard = board_value(PREFIX).try_into().unwrap();
        assert_eq!(board.window, RANKING_BOARD);
        let rankings: Vec<u8> = board.titles.iter().map(|title| title.ranking).collect();
        assert_eq!(rankings, [2, 1]);
        assert_eq!(board.titles[0].title, "ko.text.15951");
        assert_eq!(board.titles[1].info, ["ko.text.43592"]);
        assert_eq!((board.rows.len(), board.places.len()), (ROWS, ROWS));
        assert_eq!(
            (board.rows[7].as_str(), board.places[0].as_str()),
            ("rank_7", "str_userid_0")
        );
        assert_eq!(board.own.text, "ko.text.43593");
        assert_eq!(board.own_none, "ko.ui.ui.board.myrank");
        assert_eq!(board.arrows[2], "base_fluctuation/2");
        assert_eq!(board.chooser.list, "base_title_list/list_title_list");
        let social: Table = toml::from_str("[rankings]\npage_size = 10\n").unwrap();
        let with = with_window(&social, PREFIX).unwrap();
        assert_eq!(with["rankings"]["board"], board_value(PREFIX));
        assert_eq!(with["rankings"]["page_size"].as_integer(), Some(10));
        assert!(with_window(&Table::new(), PREFIX).is_none());
    }

    /// MAP-198F (Q-2432): the board names only controls of the later layout, whose labels take their texts.
    #[test]
    fn q2432_the_later_board_as_drawn() {
        let names = board_names();
        let labels: Vec<&str> = LABELS.iter().map(|(label, _)| *label).collect();
        let mut paths = names.clone();
        paths.extend(labels.iter().map(|label| (*label).to_owned()));
        let mut root = layout_with(&paths, &labels);
        rewrite_board(&mut root).unwrap();
        let has = |path: &str| {
            crate::profile::front::later_hud::has_path(&root, &path.split('/').collect::<Vec<_>>())
        };
        for (path, _, optional) in RankingBoard::controls(&board_value(PREFIX).try_into().unwrap()) {
            assert!(optional || has(&path), "{path}");
        }
        let text = |id: &str| {
            root.children
                .iter()
                .find(|child| child.id == id)
                .and_then(|child| match &child.kind {
                    NodeKind::Text(text) => text.text.clone(),
                    _ => None,
                })
        };
        let id = |id: u32| {
            Some(TextValue::Id(cs_formats::strings::StringId(format!(
                "ko.text.{id}"
            ))))
        };
        assert_eq!(text("default_0"), id(43590));
        assert_eq!(text("default_1"), id(43591));
        assert_eq!(text("default_2"), Some(TextValue::Literal(String::new())));
    }
}
