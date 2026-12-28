//! MAP-198F `task_bar` (Q-2400): the later task bar, made of parts that HUD-031A places one by one for the screen's
//! width, shown by state and folded into an experience strip. With an engine that does not declare HUD-031A's keys the
//! bar keeps the look's layout.

use cs_formats::layout::LayoutNode;
use toml::{Table, Value};

use super::remove_all;

pub(super) const TASK_BAR: &str = "task_bar";

/// The engine keys the bar needs (HUD-031A).
const KEYS: [&str; 6] = [
    "hud.taskbar.rules",
    "hud.taskbar.states",
    "hud.taskbar.exp_bars",
    "hud.taskbar.exp_texts",
    "hud.taskbar.hit",
    "hud.taskbar.notices",
];

/// Whether the pinned engine declares HUD-031A's keys.
pub(super) fn declared() -> bool {
    cs_profile::engine::profile_schema()
        .is_ok_and(|schema| KEYS.iter().all(|key| schema.entry(key).is_some()))
}

/// The ticker's region in each state (HUD-035).
const NOTICE: &str = "str_usernotice";
/// The two states' groups, S in MAP-198F's rules: the short one, then the long one.
const STATES: [&str; 2] = ["base_state00", "base_state01"];
/// What each state's group holds.
const STATE_PARTS: [&str; 9] = [
    "img_left",
    "img_left_sub",
    "img_right",
    "img_right_sub",
    "img_center",
    "str_usernotice",
    "progress_exp",
    "progress_Rexp",
    "progress_Sexp",
];
/// Two other kinds of experience drawn on the bar's place, and the panel's opacity slider, left out.
const LEFT_OUT: [&str; 3] = ["progress_Rexp", "progress_Sexp", "ui_alpha"];
/// The bindings left out with "": HUD-030's variants and frame, which the states replace.
pub(super) const BLANK: [&str; 4] = ["base_task00", "base_task01", "base_right", "img_bg"];
/// `hud.windows.task_bar.search`.
const SEARCH: [&str; 6] = [
    "root",
    "base_TaskBar",
    "base_menu",
    "base_uimenu",
    "base_state00",
    "base_state01",
];

/// MAP-198F (Q-2429): with the later bar, the experience texts' string, HUD-199's `hud.exp.value`, is CS's own label
/// of them; the look keeps KOP-081's.
pub(super) const EXP_STRING: (&str, &str, &str) =
    ("strings/en/hud.toml", "hud.exp.value", "EXP:{percent:float:2}%");

/// The controls the entry names, as paths in the later layout.
pub(super) fn taskbar_names() -> Vec<String> {
    let mut names: Vec<String> = [
        "img_backboard",
        "str_exp",
        "btn_option2",
        "base_Exp",
        "base_Exp/str_exp",
        "base_TaskBar",
        "base_TaskBar/btn_option",
        "base_menu",
        "base_menu/btn_menu",
        "base_menu/btn_powerup",
        "base_menu/btn_seed_karu",
        "base_menu/btn_seed_elmo",
        "base_menu/btn_question",
        "base_menu/btn_clanadvence",
        "base_menu/btn_event",
        "base_uimenu",
        "base_uimenu/btn_close",
        "base_uimenu/btn_change",
        "base_uimenu/btn_uishow",
        "base_uimenu/ui_alpha",
        "base_state01/btn_option1",
    ]
    .map(str::to_owned)
    .into();
    names.extend((0..8).map(|n| format!("base_TaskBar/btn_0{n}")));
    for state in STATES {
        names.push(state.to_owned());
        names.extend(STATE_PARTS.iter().map(|part| format!("{state}/{part}")));
    }
    names
}

/// MAP-198F `task_bar`: the other experience bars and the opacity slider left out.
pub(super) fn rewrite_taskbar(root: &mut LayoutNode) -> Result<(), String> {
    for id in LEFT_OUT {
        remove_all(root, id);
    }
    Ok(())
}

/// An edge of a HUD-031A rule: `to`'s `edge` plus `offset`.
fn edge(to: &str, edge: &str, offset: i64) -> Value {
    let mut table = Table::from_iter([
        ("to".to_owned(), Value::String(to.to_owned())),
        ("edge".to_owned(), Value::String(edge.to_owned())),
    ]);
    if offset != 0 {
        table.insert("offset".into(), Value::Integer(offset));
    }
    Value::Table(table)
}

fn rule(control: &str, edges: Vec<(&str, Value)>) -> Value {
    let mut table = Table::from_iter([("control".to_owned(), Value::String(control.to_owned()))]);
    for (side, value) in edges {
        table.insert(side.to_owned(), value);
    }
    Value::Table(table)
}

/// MAP-198F's placement rules, in order; an S row once for each state's group.
fn rules() -> Vec<Value> {
    const VIEW: &str = "viewport";
    let mut rules = vec![
        rule("base_TaskBar", vec![("right", edge(VIEW, "right", 0))]),
        rule(
            "img_backboard",
            vec![("left", edge(VIEW, "left", 0)), ("right", edge(VIEW, "right", 0))],
        ),
        rule("str_exp", vec![("left", edge("base_menu", "right", 0))]),
    ];
    let each = |rules: &mut Vec<Value>, make: &dyn Fn(&str) -> Value| {
        for state in STATES {
            rules.push(make(state));
        }
    };
    each(&mut rules, &|s| {
        rule(
            &format!("{s}/img_left"),
            vec![("left", edge("str_exp", "right", 0))],
        )
    });
    each(&mut rules, &|s| {
        rule(
            &format!("{s}/img_left_sub"),
            vec![("left", edge(&format!("{s}/img_left"), "left", 17))],
        )
    });
    each(&mut rules, &|s| {
        // The short state's right picture ends at the buttons, the long one's at the screen's edge.
        let to = if s == STATES[0] {
            edge("base_TaskBar", "left", 0)
        } else {
            edge(VIEW, "right", 0)
        };
        rule(&format!("{s}/img_right"), vec![("right", to)])
    });
    each(&mut rules, &|s| {
        rule(
            &format!("{s}/img_right_sub"),
            vec![("right", edge(&format!("{s}/img_right"), "right", -17))],
        )
    });
    each(&mut rules, &|s| {
        rule(
            &format!("{s}/img_center"),
            vec![
                ("left", edge(&format!("{s}/img_left"), "right", 0)),
                ("right", edge(&format!("{s}/img_right"), "left", 0)),
            ],
        )
    });
    each(&mut rules, &|s| {
        rule(
            &format!("{s}/{NOTICE}"),
            vec![
                ("left", edge(&format!("{s}/img_left"), "right", -115)),
                ("right", edge(&format!("{s}/img_right"), "left", 115)),
            ],
        )
    });
    each(&mut rules, &|s| {
        rule(
            &format!("{s}/progress_exp"),
            vec![
                ("left", edge(&format!("{s}/img_left_sub"), "left", 31)),
                ("right", edge(&format!("{s}/img_right_sub"), "right", -22)),
            ],
        )
    });
    each(&mut rules, &|s| {
        rule(
            s,
            vec![
                ("left", edge(&format!("{s}/img_left"), "left", 0)),
                ("right", edge(&format!("{s}/img_right"), "right", 0)),
            ],
        )
    });
    for control in ["base_state01/btn_option1", "btn_option2"] {
        rules.push(rule(control, vec![("right", edge(VIEW, "right", -5))]));
    }
    rules.push(rule("base_Exp", vec![("centre", edge(VIEW, "centre", 0))]));
    rules.push(rule(
        "base_uimenu",
        vec![
            ("right", edge("base_TaskBar", "right", 0)),
            ("bottom", edge("base_TaskBar", "top", 0)),
        ],
    ));
    rules
}

fn strings<'a>(items: impl IntoIterator<Item = &'a str>) -> Value {
    Value::Array(
        items
            .into_iter()
            .map(|item| Value::String(item.to_owned()))
            .collect(),
    )
}

/// The bar's states: short, long and folded.
fn states() -> Vec<Value> {
    let short = [
        "base_menu",
        "img_backboard",
        "str_exp",
        "base_state00",
        "base_TaskBar",
    ];
    let long = ["base_menu", "img_backboard", "str_exp", "base_state01"];
    [
        ("short", strings(short), strings([])),
        ("long", strings(long), strings([])),
        (
            "folded",
            strings(["base_Exp", "btn_option2"]),
            strings(["btn_change"]),
        ),
    ]
    .into_iter()
    .map(|(name, show, inert)| {
        Value::Table(Table::from_iter([
            ("name".to_owned(), Value::String(name.to_owned())),
            ("show".to_owned(), show),
            ("inert".to_owned(), inert),
        ]))
    })
    .collect()
}

fn button(control: &str, action: &str, arg: &str) -> Value {
    Value::Table(Table::from_iter([
        ("control".to_owned(), Value::String(control.to_owned())),
        ("action".to_owned(), Value::String(action.to_owned())),
        ("arg".to_owned(), Value::String(arg.to_owned())),
    ]))
}

/// Q-2469: the later bar's party button, which opens the party board as the sub task bar's button does, and that
/// button in the helper's file.
const PARTY_BUTTON: &str = "btn_02";
const BOARD_BUTTON: &str = "btn_partywanted";

/// The sub task bar's party board row, with `control` made `control`.
fn board_row(control: &str) -> Option<Value> {
    let helper: Table = toml::from_str(include_str!("../../helper/helper.toml")).ok()?;
    let mut row = ["hlp", "subbar", "buttons"]
        .iter()
        .try_fold(&Value::Table(helper.clone()), |value, key| value.get(*key))?
        .as_array()?
        .iter()
        .find(|row| row.get("control").and_then(Value::as_str) == Some(BOARD_BUTTON))?
        .as_table()?
        .clone();
    row.insert("control".into(), Value::String(control.to_owned()));
    Some(Value::Table(row))
}

/// The look's buttons, with its two question buttons made the later one and its party button opening the party board,
/// and the later bar's own.
fn buttons(current: &[Value]) -> Vec<Value> {
    let mut rows = Vec::new();
    let mut question = false;
    for row in current {
        let control = row.get("control").and_then(Value::as_str).unwrap_or_default();
        if control == PARTY_BUTTON
            && let Some(board) = board_row(control)
        {
            rows.push(board);
            continue;
        }
        if control.starts_with("btn_question_") {
            if !question {
                question = true;
                let mut one = row.as_table().cloned().unwrap_or_default();
                one.insert("control".into(), Value::String("btn_question".into()));
                one.insert("show_when".into(), strings(["helper_locked"]));
                rows.push(Value::Table(one));
            }
            continue;
        }
        rows.push(row.clone());
    }
    for control in [
        "btn_option",
        "btn_option1",
        "btn_option2",
        "base_uimenu/btn_close",
    ] {
        rows.push(button(control, "taskbar_control", "base_uimenu"));
    }
    rows.push(button("btn_change", "taskbar_state", "long"));
    rows.push(button("btn_uishow", "taskbar_state", "folded"));
    rows.push(button("btn_clanadvence", "window", "clan"));
    // Q-2432: `btn_rank` opens `ranking_board` (CSC-090A) when the step adds it (`with_rank_button`); without it the
    // button is left out (item 5), not bound to the arena's ladder.
    rows.push(button("btn_event", "window", "notice"));
    rows
}

/// The rank button's control.
const RANK: &str = "btn_rank";

/// The task bar's button rows in `hud`.
fn button_rows(hud: &mut Table) -> Option<&mut Vec<Value>> {
    hud.get_mut("taskbar")?.get_mut("buttons")?.as_array_mut()
}

/// Q-2432: `hud` with the rank button opening `board`.
pub(super) fn with_rank_button(hud: &Table, board: &str) -> Table {
    let mut hud = hud.clone();
    if let Some(buttons) = button_rows(&mut hud) {
        buttons.push(button(RANK, "window", board));
    }
    hud
}

/// Q-2432: `hud` without the rank button, the board not being drawn.
pub(super) fn without_rank_button(hud: &Table) -> Table {
    let mut hud = hud.clone();
    if let Some(buttons) = button_rows(&mut hud) {
        buttons.retain(|row| row.get("control").and_then(Value::as_str) != Some(RANK));
    }
    hud
}

/// MAP-198F `task_bar`: `hud` (the package's `hud.toml`) with the later bar's placement, states, experience, mouse and
/// buttons, and its search path.
pub(super) fn taskbar_values(hud: &Table) -> Table {
    let mut hud = hud.clone();
    let table = |hud: &Table, key: &str| -> Table {
        hud.get(key)
            .and_then(Value::as_table)
            .cloned()
            .unwrap_or_default()
    };
    let mut taskbar = table(&hud, "taskbar");
    let current = taskbar
        .get("buttons")
        .and_then(Value::as_array)
        .cloned()
        .unwrap_or_default();
    taskbar.insert("buttons".into(), Value::Array(buttons(&current)));
    taskbar.insert("rules".into(), Value::Array(rules()));
    taskbar.insert("states".into(), Value::Array(states()));
    let bars: Vec<String> = STATES.iter().map(|s| format!("{s}/progress_exp")).collect();
    taskbar.insert("exp_bars".into(), strings(bars.iter().map(String::as_str)));
    taskbar.insert("exp_texts".into(), strings(["str_exp", "base_Exp/str_exp"]));
    // HUD-035 (Q-2407): the ticker runs in the shown state's notice text.
    let notices: Vec<String> = STATES.iter().map(|s| format!("{s}/{NOTICE}")).collect();
    taskbar.insert("notices".into(), strings(notices.iter().map(String::as_str)));
    let mut hit = vec!["base_menu", "base_TaskBar"];
    hit.extend(STATES);
    hit.extend(["base_uimenu", "base_Exp", "btn_option2"]);
    taskbar.insert("hit".into(), strings(hit));
    hud.insert("taskbar".into(), Value::Table(taskbar));
    let mut windows = table(&hud, "windows");
    let mut window = windows
        .get(TASK_BAR)
        .and_then(Value::as_table)
        .cloned()
        .unwrap_or_default();
    window.insert("search".into(), strings(SEARCH));
    windows.insert(TASK_BAR.into(), Value::Table(window));
    hud.insert("windows".into(), Value::Table(windows));
    hud
}

/// `hud` with the bar's values as they are in `before`, for a bar that keeps the look's layout.
pub(super) fn without_taskbar_values(hud: &Table, before: &Table) -> Table {
    let mut hud = hud.clone();
    for key in ["taskbar", "exp"] {
        match before.get(key) {
            Some(value) => hud.insert(key.to_owned(), value.clone()),
            None => hud.remove(key),
        };
    }
    let window = before
        .get("windows")
        .and_then(|windows| windows.get(TASK_BAR))
        .cloned();
    if let Some(windows) = hud.get_mut("windows").and_then(Value::as_table_mut) {
        match window {
            Some(window) => windows.insert(TASK_BAR.to_owned(), window),
            None => windows.remove(TASK_BAR),
        };
    }
    hud
}

/// The windows placed after the bar and the control of it each is placed against (LAY-040); the offsets stay the look's.
const NEIGHBOURS: [(&str, &str); 4] = [
    ("chat", "base_menu"),
    ("task_bar_sub", "base_menu"),
    ("info_box", "base_TaskBar"),
    ("hotkeys", "base_state00"),
];

/// MAP-198F: each window placed after the bar takes its control's rectangle (`to`); with `set` false the `to`s go.
pub(super) fn neighbours(registry: &mut Table, set: bool) {
    for (window, control) in NEIGHBOURS {
        let Some(anchor) = registry
            .get_mut(window)
            .and_then(|entry| entry.get_mut("place"))
            .and_then(|place| place.get_mut("anchor"))
            .and_then(Value::as_table_mut)
        else {
            continue;
        };
        if anchor.get("after").and_then(Value::as_str) != Some(TASK_BAR) {
            continue;
        }
        if set {
            anchor.insert("to".into(), Value::String(control.to_owned()));
        } else {
            anchor.remove("to");
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// MAP-198F `task_bar` (Q-2400): the rules in the table's order, each S row for both states; three states; the
    /// question buttons made one; the experience bars and texts; the neighbours placed against the bar's controls.
    #[test]
    fn map_198f_the_later_task_bar_is_placed_by_parts() {
        let hud: Table = toml::from_str(
            "[taskbar]\nbuttons = [{ action = 'window', arg = 'skills', control = 'btn_04' }, \
             { action = 'server', arg = 'party_invite_quiet', control = 'btn_02' }, \
             { action = 'none', control = 'btn_question_karu', show_when = ['helper_locked', 'nation:1'] }, \
             { action = 'none', control = 'btn_question_elmo', show_when = ['helper_locked', 'nation:2'] }]\n\
             [exp]\nbonus = 'x'\n[windows.task_bar]\nsearch = ['root']\n",
        )
        .unwrap();
        let values = taskbar_values(&hud);
        let taskbar = values["taskbar"].as_table().unwrap();
        let rules = taskbar["rules"].as_array().unwrap();
        // 3 + 8 rows for both states + 2 option buttons + the strip + the panel.
        assert_eq!(rules.len(), 3 + 16 + 4);
        assert_eq!(rules[3]["control"].as_str(), Some("base_state00/img_left"));
        assert_eq!(rules[4]["control"].as_str(), Some("base_state01/img_left"));
        let right = |at: usize| rules[at]["right"].clone();
        assert_eq!(right(7)["to"].as_str(), Some("base_TaskBar"));
        assert_eq!(right(8)["to"].as_str(), Some("viewport"));
        assert_eq!(rules[13]["left"]["offset"].as_integer(), Some(-115));
        assert_eq!(rules[21]["centre"]["edge"].as_str(), Some("centre"));
        assert_eq!(rules[22]["bottom"]["edge"].as_str(), Some("top"));
        let states = taskbar["states"].as_array().unwrap();
        assert_eq!(states[0]["name"].as_str(), Some("short"));
        assert_eq!(
            states[2]["inert"].as_array().unwrap()[0].as_str(),
            Some("btn_change")
        );
        let buttons = taskbar["buttons"].as_array().unwrap();
        let controls: Vec<&str> = buttons
            .iter()
            .map(|row| row["control"].as_str().unwrap())
            .collect();
        assert_eq!(controls[..3], ["btn_04", "btn_02", "btn_question"]);
        assert_eq!(buttons[2]["show_when"], strings(["helper_locked"]));
        assert_eq!(controls.len(), 3 + 8);
        // Q-2469: the party button opens the party board, outside the board's zones.
        assert_eq!(buttons[1]["action"].as_str(), Some("server"));
        assert_eq!(buttons[1]["arg"].as_str(), Some("board"));
        let zones: Vec<i64> = buttons[1]["off_zones"]
            .as_array()
            .unwrap()
            .iter()
            .map(|zone| zone.as_integer().unwrap())
            .collect();
        assert_eq!(zones, [810, 820, 830, 840, 870]);
        // Q-2432: the rank button waits for `ranking_board`, which binds it.
        assert!(!controls.contains(&"btn_rank"));
        let with = with_rank_button(&values, "ranking_board");
        let rank = with["taskbar"]["buttons"]
            .as_array()
            .unwrap()
            .last()
            .unwrap()
            .clone();
        assert_eq!(rank, button("btn_rank", "window", "ranking_board"));
        assert_eq!(without_rank_button(&with), values);
        assert_eq!(taskbar["exp_bars"].as_array().unwrap().len(), 2);
        assert_eq!(taskbar["hit"].as_array().unwrap().len(), 7);
        let notices: Vec<&str> = taskbar["notices"]
            .as_array()
            .unwrap()
            .iter()
            .filter_map(Value::as_str)
            .collect();
        assert_eq!(
            notices,
            ["base_state00/str_usernotice", "base_state01/str_usernotice"]
        );
        // `hud.exp.value` is the engine's string ID, not a profile value: the texts show that string.
        assert!(values["exp"].get("value").is_none());
        assert_eq!(values["exp"]["bonus"].as_str(), Some("x"));
        assert_eq!(values["windows"]["task_bar"]["search"], strings(SEARCH));
        assert_eq!(taskbar_names().len(), 21 + 8 + 2 * 10);
        assert_eq!(without_taskbar_values(&values, &hud), hud);

        let mut registry: Table = toml::from_str(
            "[chat.place.anchor]\nafter = 'task_bar'\nedge = 'top-left'\n\
             [hotkeys.place.anchor]\nafter = 'task_bar'\nedge = 'top'\n\
             [minimap.place.anchor]\nedge = 'top-right'\n",
        )
        .unwrap();
        let before = registry.clone();
        neighbours(&mut registry, true);
        assert_eq!(
            registry["chat"]["place"]["anchor"]["to"].as_str(),
            Some("base_menu")
        );
        assert_eq!(
            registry["hotkeys"]["place"]["anchor"]["to"].as_str(),
            Some("base_state00")
        );
        assert!(registry["minimap"]["place"]["anchor"].get("to").is_none());
        neighbours(&mut registry, false);
        assert_eq!(registry, before);
    }
}
