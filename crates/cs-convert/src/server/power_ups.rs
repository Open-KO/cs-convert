//! MAP-899A (Q-2301): the other power-up items of NPC 16085 (MAP-899's). Its quests 427 (redistribution), 451 (mid-grade
//! redistribution) and 450 (clan name) get an `offer_event` the way MAP-899 writes 426's, built from the client's own
//! lines: each condition in order, with its refusal talk, then a question (427, 451) or the rename (450).
//!
//! A refusal is MAP-899's talk: a `menu` in the talk window (style `talk`) with the talk row's text and portrait and
//! one choice, menu row 27, that only closes. A question is a `menu` with the talk's text and portrait whose two
//! choices each run an event that tests the conditions again, then `reset` (`stats` or `skills`) and `take_item` of
//! one, in that order, so a refused reset costs nothing (NQS-022). A quest or talk absent from the input is reported
//! and gets no event.

use std::{collections::BTreeMap, path::Path};

use cs_formats::events::Event;
use ko_formats::server_export::Severity;
use serde::Serialize;
use toml::{Table as Fields, Value};

use super::{ServerReport, events::Dialogue, quests::fields};

/// The menu row whose label closes a refusal (MAP-899, Q-1936).
const CLOSE: u32 = super::id_change::CLOSE;
/// The menu rows that label a redistribution question's choices: stats, then skills.
const CHOICES: [(u32, &str); 2] = [(4190, "stats"), (4189, "skills")];

/// One of a power-up quest's conditions, in order, with the talk that refuses it.
#[derive(Clone, Copy, Debug)]
enum Condition {
    /// The character holds at least one of the item.
    Holds(u32),
    /// The character's level is at most this.
    LevelAtMost(u16),
    /// The character is their clan's chief (`ko_clan_chief`, as `CHECK_CHIEF` converts).
    ClanChief,
}

/// What a power-up quest does once every condition holds.
#[derive(Clone, Copy, Debug)]
enum Then {
    /// A question (its talk) with the two redistribution choices, each using up one of the item.
    Question { talk: u32, item: u32 },
    /// The clan rename, using up the item (`name_change { kind = "clan" }`).
    ClanRename { item: u32 },
}

/// One of NPC 16085's power-up quests (MAP-899A's table).
struct PowerUp {
    quest: u32,
    conditions: &'static [(Condition, u32)],
    then: Then,
}

/// MAP-899A's table: quest, its conditions in order each with its refusal talk, then what it does.
const POWER_UPS: [PowerUp; 3] = [
    PowerUp {
        quest: 427,
        conditions: &[(Condition::Holds(700_001_000), 4455)],
        then: Then::Question {
            talk: 4456,
            item: 700_001_000,
        },
    },
    PowerUp {
        quest: 451,
        conditions: &[
            (Condition::Holds(700_008_000), 4672),
            (Condition::LevelAtMost(59), 4674),
        ],
        then: Then::Question {
            talk: 4673,
            item: 700_008_000,
        },
    },
    PowerUp {
        quest: 450,
        conditions: &[
            (Condition::ClanChief, 4671),
            (Condition::Holds(800_086_000), 4670),
        ],
        then: Then::ClanRename { item: 800_086_000 },
    },
];

/// The first of MAP-899A's authored events, the next id after the quest givers' own talk events (MAP-840).
pub(crate) const FIRST_EVENT: u32 = super::quests::FAMILIAR_SERVICE_EVENT + 1;

/// MAP-899A: what the conversion did with one of NPC 16085's power-up quests, for the report.
#[derive(Debug, PartialEq, Eq, Serialize)]
#[serde(tag = "status", rename_all = "snake_case")]
pub(crate) enum PowerUpQuest {
    /// The quest has `offer_event`, the first of `events`.
    Bound {
        quest: u32,
        offer_event: u32,
        events: u32,
    },
    /// The input has no such quest: nothing is written.
    NoQuest { quest: u32 },
    /// The input lacks one of the quest's talk rows: nothing is written.
    NoTalk { quest: u32, talk: u32 },
}

fn condition(condition: Condition) -> Fields {
    match condition {
        Condition::Holds(item) => fields([("op", "item".into()), ("item", item.into()), ("min", 1.into())]),
        Condition::LevelAtMost(level) => fields([("op", "level".into()), ("max", i64::from(level).into())]),
        Condition::ClanChief => fields([
            ("op", "rule".into()),
            ("name", super::events::CLAN_CHIEF_RULE.into()),
            ("args", Value::Array(vec![])),
        ]),
    }
}

/// A `menu` with `talk`'s text and, when its row names one, its column-3 portrait (MAP-544).
fn menu(dialogue: &Dialogue, talk: u32, style: Option<&str>, choices: Vec<Value>) -> Fields {
    let mut menu = fields([
        ("op", "menu".into()),
        ("text", format!("ko.quest_talk.{talk}").into()),
        ("choices", choices.into()),
    ]);
    if let Some(style) = style {
        menu.insert("style".into(), style.into());
    }
    if let Some(portrait) = dialogue.portrait(talk.into()).filter(|&id| id > 0) {
        menu.insert("portrait".into(), portrait.into());
    }
    menu
}

fn choice(label: u32, event: Option<u32>) -> Value {
    let mut choice = fields([("label", format!("ko.quest_menu.{label}").into())]);
    if let Some(event) = event {
        choice.insert("event".into(), event.into());
    }
    Value::Table(choice)
}

/// MAP-899A: the events of one power-up quest from `first`: one per condition (its test, the next step, and its
/// refusal as `else`), then one refusal per condition, then, for a question, one per choice.
fn events(power_up: &PowerUp, first: u32, dialogue: &Dialogue) -> Vec<Event> {
    let count = u32::try_from(power_up.conditions.len()).unwrap_or(u32::MAX);
    let refusal = |index: u32| first + count + index;
    let choice_event = |index: u32| first + 2 * count + index;
    let conditions: Vec<Fields> = power_up
        .conditions
        .iter()
        .map(|&(test, _)| condition(test))
        .collect();
    let mut events = Vec::new();
    for (index, &(test, _)) in power_up.conditions.iter().enumerate() {
        let index = index as u32;
        let next = if index + 1 < count {
            fields([("op", "run".into()), ("event", (first + index + 1).into())])
        } else {
            match power_up.then {
                Then::Question { talk, .. } => menu(
                    dialogue,
                    talk,
                    None,
                    CHOICES
                        .iter()
                        .zip(0..)
                        .map(|(&(label, _), choice_index)| choice(label, Some(choice_event(choice_index))))
                        .collect(),
                ),
                Then::ClanRename { item } => fields([
                    ("op", "name_change".into()),
                    ("kind", "clan".into()),
                    ("item", item.into()),
                ]),
            }
        };
        events.push(Event {
            id: first + index,
            conditions: vec![condition(test)],
            actions: vec![next],
            otherwise: Some(refusal(index)),
        });
    }
    for (index, &(_, talk)) in power_up.conditions.iter().enumerate() {
        events.push(Event {
            id: refusal(index as u32),
            conditions: vec![],
            actions: vec![menu(dialogue, talk, Some("talk"), vec![choice(CLOSE, None)])],
            otherwise: None,
        });
    }
    if let Then::Question { item, .. } = power_up.then {
        for (index, &(_, kind)) in CHOICES.iter().enumerate() {
            events.push(Event {
                id: choice_event(index as u32),
                conditions: conditions.clone(),
                actions: vec![
                    fields([("op", "reset".into()), ("kind", kind.into())]),
                    fields([
                        ("op", "take_item".into()),
                        ("item", item.into()),
                        ("count", 1.into()),
                    ]),
                ],
                otherwise: None,
            });
        }
    }
    events
}

/// The talk rows a power-up quest shows.
fn talks(power_up: &PowerUp) -> Vec<u32> {
    let mut talks: Vec<u32> = power_up.conditions.iter().map(|&(_, talk)| talk).collect();
    if let Then::Question { talk, .. } = power_up.then {
        talks.push(talk);
    }
    talks
}

/// The menu rows a power-up quest shows.
fn menus(power_up: &PowerUp) -> Vec<u32> {
    let mut menus = vec![CLOSE];
    if matches!(power_up.then, Then::Question { .. }) {
        menus.extend(CHOICES.iter().map(|&(label, _)| label));
    }
    menus
}

/// MAP-899A: binds each power-up quest the input has: its row in `scripts` gets the `offer_event` (a new row when the
/// quest has none), and its events are added to `authored`. A quest the input lacks, or one missing a talk row, is
/// reported and gets nothing; a menu label the client's tables lack is written as the empty string and reported
/// (MAP-499A). Returns what was done, for the report.
pub(super) fn bind(
    quests: &[Fields],
    dialogue: &Dialogue,
    strings: &mut BTreeMap<String, String>,
    report: &mut ServerReport,
    scripts: &mut Vec<Fields>,
    authored: &mut Vec<Event>,
) -> Vec<PowerUpQuest> {
    let mut next = FIRST_EVENT;
    let mut results = Vec::new();
    for power_up in &POWER_UPS {
        let quest = power_up.quest;
        let has_quest = quests
            .iter()
            .any(|row| row.get("id").and_then(Value::as_integer) == Some(quest.into()));
        let result = if !has_quest {
            report.find(
                Severity::Warning,
                Path::new("data/Quest_Helper_us.tbl"),
                0,
                None,
                format!("MAP-899A: no quest {quest}; it keeps the built-in offer"),
            );
            PowerUpQuest::NoQuest { quest }
        } else if let Some(talk) = talks(power_up)
            .into_iter()
            .find(|talk| !dialogue.strings.contains_key(&format!("ko.quest_talk.{talk}")))
        {
            report.find(
                Severity::Warning,
                Path::new("data/Quest_Talk_us.tbl"),
                0,
                None,
                format!("MAP-899A: no talk {talk}; quest {quest} keeps the built-in offer"),
            );
            PowerUpQuest::NoTalk { quest, talk }
        } else {
            for label in menus(power_up) {
                let key = format!("ko.quest_menu.{label}");
                if !dialogue.strings.contains_key(&key) && !strings.contains_key(&key) {
                    report.find(
                        Severity::Warning,
                        Path::new("data/Quest_Menu_us.tbl"),
                        0,
                        None,
                        format!("MAP-499A missing text {key}"),
                    );
                    strings.insert(key, String::new());
                }
            }
            let written = events(power_up, next, dialogue);
            let count = u32::try_from(written.len()).unwrap_or(u32::MAX);
            authored.extend(written);
            match scripts
                .iter_mut()
                .find(|row| row.get("quest").and_then(Value::as_integer) == Some(quest.into()))
            {
                Some(row) => {
                    row.insert("offer_event".into(), next.into());
                }
                None => scripts.push(fields([("quest", quest.into()), ("offer_event", next.into())])),
            }
            let bound = PowerUpQuest::Bound {
                quest,
                offer_event: next,
                events: count,
            };
            next += count;
            bound
        };
        results.push(result);
    }
    results
}

#[cfg(test)]
mod tests {
    use std::collections::BTreeMap;

    use cs_formats::events::{EventSet, FORMAT_VERSION};
    use ko_formats::tbl::{Cell, Column};

    use super::*;
    use crate::{
        server::{NpcHostility, ServerData, quests},
        test_support::{Client, tbl},
        writer::Package,
    };

    /// Every talk row MAP-899A names.
    const TALKS: [u32; 7] = [4455, 4456, 4670, 4671, 4672, 4673, 4674];

    /// A talk row's synthetic portrait (column 3).
    fn portrait(talk: u32) -> u32 {
        talk - 4000
    }

    /// A `Quest_Helper` row (51o §2, 18 columns) offering `quest` (state 4) at stock NPC 16085 with guide row 500.
    fn helper(id: u32, quest: i32) -> Vec<Cell> {
        let mut row: Vec<_> = (0..18).map(|_| Cell::I32(0)).collect();
        row[0] = Cell::U32(id);
        for (column, value) in [(9, 16_085), (10, quest), (11, 4), (17, 500)] {
            row[column - 1] = Cell::I32(value);
        }
        row
    }

    fn data() -> ServerData {
        ServerData::new(
            Default::default(),
            ko_formats::server_export::ServerExport {
                manifest: Default::default(),
                tables: BTreeMap::new(),
                maps: Vec::new(),
                quests: Vec::new(),
                unknown_files: Vec::new(),
                accepted_not_read: Default::default(),
                backup: None,
                findings: Vec::new(),
            },
            NpcHostility::Literal,
        )
    }

    /// The quest writer over synthetic `Quest_Helper`, `Quest_Guide`, `Quest_Talk` and `Quest_Menu` tables read
    /// through the stock reader: `quests` offered at NPC 16085, the `talks` rows and menu rows 27, 4189 and 4190.
    fn convert(quests: &[i32], talks: &[u32]) -> (Package, Vec<Event>, ServerReport) {
        let client = Client::new();
        let helper_columns: Vec<_> = std::iter::once(Column::U32).chain([Column::I32; 17]).collect();
        let rows: Vec<_> = quests
            .iter()
            .zip(1..)
            .map(|(&quest, id)| helper(id, quest))
            .collect();
        client.file("data/Quest_Helper_us.tbl", tbl(&helper_columns, &rows));
        let text = |kind: &str, id: u32| Cell::String(format!("Synthetic {kind} {id}").into_bytes());
        client.file(
            "data/Quest_Guide_us.tbl",
            tbl(
                &[
                    Column::U32,
                    Column::I32,
                    Column::I32,
                    Column::String,
                    Column::String,
                    Column::String,
                ],
                &[vec![
                    Cell::U32(500),
                    Cell::I32(1),
                    Cell::I32(80),
                    text("title", 500),
                    text("summary", 500),
                    text("text", 500),
                ]],
            ),
        );
        let talk_rows: Vec<_> = talks
            .iter()
            .map(|&id| {
                vec![
                    Cell::U32(id),
                    text("talk", id),
                    Cell::U32(portrait(id)),
                    Cell::U32(0),
                ]
            })
            .collect();
        client.file(
            "data/Quest_Talk_us.tbl",
            tbl(
                &[Column::U32, Column::String, Column::U32, Column::U32],
                &talk_rows,
            ),
        );
        let menu_rows: Vec<_> = [CLOSE, 4189, 4190]
            .iter()
            .map(|&id| vec![Cell::U32(id), text("menu", id)])
            .collect();
        client.file(
            "data/Quest_Menu_us.tbl",
            tbl(&[Column::U32, Column::String], &menu_rows),
        );
        let index = client.index();
        let dialogue = Dialogue::load(&index).unwrap();
        let mut data = data();
        data.template_keys.extend([super::super::id_change::NPC_TEMPLATE]);
        let mut report = data.report();
        let mut package = Package::default();
        let mut strings = dialogue.strings.clone();
        let events = quests::write(
            &index,
            &data,
            &dialogue,
            &mut strings,
            &mut package,
            &mut report,
            &BTreeMap::new(),
        )
        .unwrap();
        (package, events, report)
    }

    fn scripts(package: &Package) -> Vec<Fields> {
        crate::profile::skill_tables::package_rows(package, "quest_scripts").unwrap()
    }

    fn offer(package: &Package, quest: u32) -> Option<u32> {
        scripts(package)
            .iter()
            .find(|row| row["quest"].as_integer() == Some(quest.into()))
            .and_then(|row| row.get("offer_event"))
            .and_then(Value::as_integer)
            .map(|id| u32::try_from(id).unwrap())
    }

    /// The character a test event run acts for.
    #[derive(Clone, Debug, Default)]
    struct Character {
        items: BTreeMap<u32, u32>,
        level: u16,
        chief: bool,
        /// The reset is refused (a dead character, or stats while trading: NQS-022's refusals).
        refuse_reset: bool,
    }

    /// What a run showed or did.
    #[derive(Debug, PartialEq)]
    enum Step {
        Menu {
            text: String,
            style: Option<String>,
            portrait: Option<i64>,
            choices: Vec<(String, Option<u32>)>,
        },
        Reset(String),
        ResetRefused,
        Took(u32),
        NameChange(String, u32),
    }

    fn holds(condition: &Fields, character: &Character) -> bool {
        let int = |key: &str| condition.get(key).and_then(Value::as_integer);
        match condition["op"].as_str().unwrap() {
            "item" => {
                let held = character
                    .items
                    .get(&u32::try_from(int("item").unwrap()).unwrap())
                    .copied()
                    .unwrap_or(0);
                int("min").is_none_or(|min| i64::from(held) >= min)
            }
            "level" => {
                let level = i64::from(character.level);
                int("min").is_none_or(|min| level >= min) && int("max").is_none_or(|max| level <= max)
            }
            "rule" => {
                assert_eq!(condition["name"].as_str(), Some("ko_clan_chief"));
                character.chief
            }
            op => panic!("condition {op}"),
        }
    }

    /// Runs event `id` as NQS-021 and NQS-022 do: every condition holds and the actions run in order, else the event's
    /// `else`; a `menu` waits for a choice and a refused `reset` stops the run (NQS-022).
    fn run(events: &[Event], id: u32, character: &mut Character, steps: &mut Vec<Step>) {
        let event = events.iter().find(|event| event.id == id).unwrap();
        if !event
            .conditions
            .iter()
            .all(|condition| holds(condition, character))
        {
            if let Some(otherwise) = event.otherwise {
                run(events, otherwise, character, steps);
            }
            return;
        }
        for action in &event.actions {
            let int = |key: &str| action.get(key).and_then(Value::as_integer);
            let string = |key: &str| action.get(key).and_then(Value::as_str).map(str::to_owned);
            match action["op"].as_str().unwrap() {
                "menu" => {
                    steps.push(Step::Menu {
                        text: string("text").unwrap(),
                        style: string("style"),
                        portrait: int("portrait"),
                        choices: action["choices"]
                            .as_array()
                            .unwrap()
                            .iter()
                            .map(|choice| {
                                (
                                    choice["label"].as_str().unwrap().to_owned(),
                                    choice
                                        .get("event")
                                        .and_then(Value::as_integer)
                                        .map(|id| id as u32),
                                )
                            })
                            .collect(),
                    });
                    return;
                }
                "run" => run(events, int("event").unwrap() as u32, character, steps),
                "reset" => {
                    if character.refuse_reset {
                        steps.push(Step::ResetRefused);
                        return;
                    }
                    steps.push(Step::Reset(string("kind").unwrap()));
                }
                "take_item" => {
                    let item = int("item").unwrap() as u32;
                    let count = int("count").unwrap_or(1) as u32;
                    let held = character.items.entry(item).or_default();
                    *held = held.saturating_sub(count);
                    steps.push(Step::Took(item));
                }
                "name_change" => steps.push(Step::NameChange(
                    string("kind").unwrap(),
                    int("item").unwrap() as u32,
                )),
                op => panic!("action {op}"),
            }
        }
    }

    fn steps(events: &[Event], id: u32, character: &mut Character) -> Vec<Step> {
        let mut steps = Vec::new();
        run(events, id, character, &mut steps);
        steps
    }

    fn refusal(talk: u32) -> Step {
        Step::Menu {
            text: format!("ko.quest_talk.{talk}"),
            style: Some("talk".into()),
            portrait: Some(portrait(talk).into()),
            choices: vec![("ko.quest_menu.27".into(), None)],
        }
    }

    /// The question a step shows: its text, portrait and its choices' labels; with the events its choices run.
    fn question(step: &Step) -> ((String, Option<i64>, Vec<String>), Vec<u32>) {
        let Step::Menu {
            text,
            style,
            portrait,
            choices,
        } = step
        else {
            panic!("{step:?}");
        };
        assert_eq!(*style, None);
        (
            (
                text.clone(),
                *portrait,
                choices.iter().map(|(label, _)| label.clone()).collect(),
            ),
            choices.iter().map(|(_, event)| event.unwrap()).collect(),
        )
    }

    fn holding(item: u32, level: u16, chief: bool) -> Character {
        Character {
            items: BTreeMap::from([(item, 1)]),
            level,
            chief,
            refuse_reset: false,
        }
    }

    /// MAP-899A (Q-2301): the three quests' offer events and every event they run pass the pinned event format, are
    /// numbered from the first id after the quest givers' own (MAP-840), and the report says each quest is bound.
    #[test]
    fn map_899a_the_three_quests_are_bound_q_2301() {
        let (package, authored, report) = convert(&[427, 451, 450], &TALKS);
        let ours: Vec<Event> = authored
            .into_iter()
            .filter(|event| event.id >= FIRST_EVENT)
            .collect();
        EventSet {
            format: FORMAT_VERSION,
            events: ours.clone(),
        }
        .check()
        .unwrap();
        // 427: 1 condition, 1 refusal, 2 choices; 451: 2, 2, 2; 450: 2, 2.
        assert_eq!(
            report.power_ups,
            [
                PowerUpQuest::Bound {
                    quest: 427,
                    offer_event: FIRST_EVENT,
                    events: 4
                },
                PowerUpQuest::Bound {
                    quest: 451,
                    offer_event: FIRST_EVENT + 4,
                    events: 6
                },
                PowerUpQuest::Bound {
                    quest: 450,
                    offer_event: FIRST_EVENT + 10,
                    events: 4
                },
            ]
        );
        assert_eq!(
            ours.iter().map(|event| event.id).collect::<Vec<_>>(),
            (FIRST_EVENT..FIRST_EVENT + 14).collect::<Vec<_>>()
        );
        for (quest, event) in [
            (427, FIRST_EVENT),
            (451, FIRST_EVENT + 4),
            (450, FIRST_EVENT + 10),
        ] {
            assert_eq!(offer(&package, quest), Some(event), "{quest}");
        }
    }

    /// MAP-899A: 427 without the item refuses (talk 4455, Close only); with it, the question (talk 4456) with the
    /// stats and skills choices. A choice resets and takes one item; a refused reset takes none.
    #[test]
    fn map_899a_427_refuses_without_the_item_and_asks_with_it() {
        let (package, events, _) = convert(&[427, 451, 450], &TALKS);
        let offer = offer(&package, 427).unwrap();
        assert_eq!(steps(&events, offer, &mut Character::default()), [refusal(4455)]);
        let mut character = holding(700_001_000, 70, false);
        let shown = steps(&events, offer, &mut character);
        let (shown, choices) = question(&shown[0]);
        assert_eq!(
            shown,
            (
                "ko.quest_talk.4456".into(),
                Some(456),
                vec!["ko.quest_menu.4190".into(), "ko.quest_menu.4189".into()]
            )
        );
        for (choice, kind) in choices.iter().zip(["stats", "skills"]) {
            let mut character = holding(700_001_000, 70, false);
            assert_eq!(
                steps(&events, *choice, &mut character),
                [Step::Reset(kind.into()), Step::Took(700_001_000)]
            );
            assert_eq!(character.items[&700_001_000], 0);
            let mut refused = Character {
                refuse_reset: true,
                ..holding(700_001_000, 70, false)
            };
            assert_eq!(steps(&events, *choice, &mut refused), [Step::ResetRefused]);
            assert_eq!(refused.items[&700_001_000], 1);
        }
    }

    /// MAP-899A: 451 refuses without its item (4672) and at level 60 (4674); at level 59 with the item, the question
    /// (4673). A choice made at level 60 does nothing.
    #[test]
    fn map_899a_451_is_refused_at_level_60() {
        let (package, events, _) = convert(&[427, 451, 450], &TALKS);
        let offer = offer(&package, 451).unwrap();
        let mut character = Character {
            level: 59,
            ..Character::default()
        };
        assert_eq!(steps(&events, offer, &mut character), [refusal(4672)]);
        assert_eq!(
            steps(&events, offer, &mut holding(700_008_000, 60, false)),
            [refusal(4674)]
        );
        let shown = steps(&events, offer, &mut holding(700_008_000, 59, false));
        let (shown, choices) = question(&shown[0]);
        assert_eq!(shown.0, "ko.quest_talk.4673");
        let mut level_60 = holding(700_008_000, 60, false);
        assert_eq!(steps(&events, choices[0], &mut level_60), []);
        assert_eq!(level_60.items[&700_008_000], 1);
        let mut level_59 = holding(700_008_000, 59, false);
        assert_eq!(
            steps(&events, choices[1], &mut level_59),
            [Step::Reset("skills".into()), Step::Took(700_008_000)]
        );
    }

    /// MAP-899A: 450 refuses a member who isn't chief (4671) and a chief without the item (4670); a chief with it gets
    /// the clan rename, which uses up the item itself (NQS-022).
    #[test]
    fn map_899a_450_is_refused_to_a_member_who_is_not_chief() {
        let (package, events, _) = convert(&[427, 451, 450], &TALKS);
        let offer = offer(&package, 450).unwrap();
        assert_eq!(
            steps(&events, offer, &mut holding(800_086_000, 70, false)),
            [refusal(4671)]
        );
        let mut chief = Character {
            chief: true,
            ..Character::default()
        };
        assert_eq!(steps(&events, offer, &mut chief), [refusal(4670)]);
        assert_eq!(
            steps(&events, offer, &mut holding(800_086_000, 70, true)),
            [Step::NameChange("clan".into(), 800_086_000)]
        );
    }

    /// MAP-899A: a quest the input lacks, and one missing a talk row, are reported and get no event; the others are
    /// bound from the same first id.
    #[test]
    fn map_899a_a_missing_quest_or_talk_writes_nothing_for_it() {
        let talks: Vec<u32> = TALKS.into_iter().filter(|&talk| talk != 4674).collect();
        let (package, authored, report) = convert(&[451, 450], &talks);
        assert_eq!(
            report.power_ups,
            [
                PowerUpQuest::NoQuest { quest: 427 },
                PowerUpQuest::NoTalk {
                    quest: 451,
                    talk: 4674
                },
                PowerUpQuest::Bound {
                    quest: 450,
                    offer_event: FIRST_EVENT,
                    events: 4
                },
            ]
        );
        assert_eq!(offer(&package, 451), None);
        assert_eq!(offer(&package, 450), Some(FIRST_EVENT));
        assert_eq!(authored.iter().filter(|event| event.id >= FIRST_EVENT).count(), 4);
        let findings = serde_json::to_value(&report).unwrap()["findings"].to_string();
        assert!(findings.contains("MAP-899A: no quest 427"), "{findings}");
        assert!(
            findings.contains("MAP-899A: no talk 4674; quest 451"),
            "{findings}"
        );
    }
}
