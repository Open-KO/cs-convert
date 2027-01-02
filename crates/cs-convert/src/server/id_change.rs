//! MAP-899 (KOP point 6, Q-1933, Q-1935, Q-1936): the ID change at NPC 16085. The quest of its choice that answers
//! with quest guide 419 gets an `offer_event` that runs `name_change` for a character holding the name-change item.
//! For anyone else the event's `else` shows the stock answer without the item in the talk window (Q-1945): talk 4454
//! with that talk's portrait and one choice, menu row 27, that only closes.

use std::{collections::BTreeMap, path::Path};

use cs_formats::events::{Event, EventSet, FORMAT_VERSION};
use ko_formats::server_export::Severity;
use serde::Serialize;
use toml::{Table as Fields, Value};

use super::{
    ServerReport,
    events::Dialogue,
    quests::{BEGINNER_LOGIN_EVENT, fields},
};
use crate::plugin::FormatResult;

/// MAP-899: the NPC, stock NPC 16085, as its converted template.
pub(crate) const NPC_TEMPLATE: u32 = 116_085;
/// MAP-899: the quest guide row that titles the choice (quest guide 419).
pub(crate) const GUIDE: u32 = 419;
/// KOP point 6: the character name-change item.
pub(crate) const ITEM: u32 = 800_032_000;
/// MAP-899's offer event, the next authored id after KOP-216's login event (MAP-840).
pub(crate) const OFFER_EVENT: u32 = BEGINNER_LOGIN_EVENT + 1;
/// MAP-899 (Q-1936): the offer event's `else`, the next authored id after the offer event (MAP-840).
pub(crate) const ELSE_EVENT: u32 = OFFER_EVENT + 1;
/// MAP-899 (Q-1936): the talk row of the stock answer without the item: its text, and its column 3 the portrait
/// (MAP-544).
pub(crate) const TALK: u32 = 4454;
/// MAP-899 (Q-1936): the menu row that labels the stock answer's one choice, which only closes.
pub(crate) const CLOSE: u32 = 27;

/// MAP-899: what the conversion did with the ID change, for the report.
#[derive(Debug, PartialEq, Eq, Serialize)]
#[serde(tag = "status", rename_all = "snake_case")]
pub(crate) enum IdChange {
    /// The choice's quest has `offer_event`, which runs `name_change` for a holder of `item` and `else_event`
    /// otherwise.
    Bound {
        npc: u32,
        quest: u32,
        guide: u32,
        item: u32,
        offer_event: u32,
        else_event: u32,
    },
    /// The input has the choice, but the pinned engine's event format does not declare the `name_change` action:
    /// nothing is written, and the choice keeps the built-in offer.
    Waiting {
        npc: u32,
        quest: u32,
        guide: u32,
        item: u32,
        action: &'static str,
    },
    /// The input has no such choice: nothing is written.
    NoChoice { npc: u32, guide: u32 },
}

/// The quest that is the NPC's choice: one the NPC offers (its `giver` lists the template) whose title is guide row
/// 419's (MAP-545). The first by quest id when there are several.
pub(crate) fn choice(quests: &[Fields]) -> Option<&Fields> {
    let title = format!("ko.quest_guide.{GUIDE}.title");
    quests.iter().find(|quest| {
        quest.get("title").and_then(Value::as_str) == Some(title.as_str())
            && quest
                .get("giver")
                .and_then(Value::as_array)
                .into_iter()
                .flatten()
                .any(|giver| giver.get("template").and_then(Value::as_integer) == Some(NPC_TEMPLATE.into()))
    })
}

/// MAP-899 (Q-1935, Q-1936): the offer event. For a character carrying at least one of the item, the rename with that
/// item as its source (NQS-022, Q-1933); for anyone else its `else`, the stock answer without the item.
pub(crate) fn offer_event() -> Event {
    Event {
        id: OFFER_EVENT,
        conditions: vec![fields([
            ("op", "item".into()),
            ("item", ITEM.into()),
            ("min", 1.into()),
        ])],
        actions: vec![fields([
            ("op", "name_change".into()),
            ("kind", "character".into()),
            ("item", ITEM.into()),
        ])],
        otherwise: Some(ELSE_EVENT),
    }
}

/// The stock answer's text and its one choice's label (MAP-543).
fn texts() -> [(String, &'static str); 2] {
    [
        (format!("ko.quest_talk.{TALK}"), "data/Quest_Talk_us.tbl"),
        (format!("ko.quest_menu.{CLOSE}"), "data/Quest_Menu_us.tbl"),
    ]
}

/// MAP-899 (Q-1936): the offer event's `else`: a `menu` with talk 4454's text and, when that talk row names one,
/// its column-3 portrait (MAP-544, read as MAP-552's dialogues read it); one choice, menu row 27, with no event, so it
/// only closes the dialogue (NQS-022). Without a portrait the layout's own image shows (NQP-024). Style `talk`
/// (Q-1945): the stock client shows this answer in the talk window, not the menu window.
pub(crate) fn else_event(dialogue: &Dialogue) -> Event {
    let [(text, _), (label, _)] = texts();
    let mut menu = fields([
        ("op", "menu".into()),
        ("style", "talk".into()),
        ("text", text.into()),
        (
            "choices",
            vec![Value::Table(fields([("label", label.into())]))].into(),
        ),
    ]);
    if let Some(portrait) = dialogue.portrait(TALK.into()).filter(|&id| id > 0) {
        menu.insert("portrait".into(), portrait.into());
    }
    Event {
        id: ELSE_EVENT,
        conditions: vec![],
        actions: vec![menu],
        otherwise: None,
    }
}

/// Whether the pinned event format accepts the offer event, that is, declares the `name_change` action (NQS-022).
pub(crate) fn declared() -> bool {
    probe().is_ok()
}

/// The pinned event format's check of the offer event alone.
fn probe() -> Result<(), cs_formats::events::Error> {
    EventSet {
        format: FORMAT_VERSION,
        events: vec![offer_event()],
    }
    .check()
}

/// MAP-899: binds the NPC's choice when the input has it and the engine declares `name_change`: its quest's row in
/// `scripts` gets the `offer_event` (a new row when the quest has none), and the offer event and its `else` are added
/// to `authored`. A text of the `else` that the client's tables lack is written as the empty string and reported
/// (MAP-499A). Returns what was done, for the report.
pub(super) fn bind(
    quests: &[Fields],
    declared: bool,
    dialogue: &Dialogue,
    strings: &mut BTreeMap<String, String>,
    report: &mut ServerReport,
    scripts: &mut Vec<Fields>,
    authored: &mut Vec<Event>,
) -> FormatResult<IdChange> {
    let Some(quest) = choice(quests) else {
        return Ok(IdChange::NoChoice {
            npc: NPC_TEMPLATE,
            guide: GUIDE,
        });
    };
    let id = quest
        .get("id")
        .and_then(Value::as_integer)
        .and_then(|id| u32::try_from(id).ok())
        .ok_or("quest without an id")?;
    if !declared {
        return Ok(IdChange::Waiting {
            npc: NPC_TEMPLATE,
            quest: id,
            guide: GUIDE,
            item: ITEM,
            action: "name_change",
        });
    }
    for (key, file) in texts() {
        if !dialogue.strings.contains_key(&key) && !strings.contains_key(&key) {
            report.find(
                Severity::Warning,
                Path::new(file),
                0,
                None,
                format!("MAP-499A missing text {key}"),
            );
            strings.insert(key, String::new());
        }
    }
    authored.extend([offer_event(), else_event(dialogue)]);
    match scripts
        .iter_mut()
        .find(|row| row.get("quest").and_then(Value::as_integer) == Some(id.into()))
    {
        Some(row) => {
            row.insert("offer_event".into(), OFFER_EVENT.into());
        }
        None => scripts.push(fields([
            ("quest", id.into()),
            ("offer_event", OFFER_EVENT.into()),
        ])),
    }
    Ok(IdChange::Bound {
        npc: NPC_TEMPLATE,
        quest: id,
        guide: GUIDE,
        item: ITEM,
        offer_event: OFFER_EVENT,
        else_event: ELSE_EVENT,
    })
}

#[cfg(test)]
mod tests {
    use std::collections::BTreeMap;

    use cs_formats::events::Reference;
    use ko_formats::tbl::{Cell, Column};

    use super::*;
    use crate::{
        server::{NpcHostility, ServerData, quests},
        test_support::{Client, tbl},
        writer::Package,
    };

    /// A `Quest_Helper` row (51o §2, 18 columns) offering `quest` (state 4) at stock NPC `npc` with guide row `guide`.
    fn helper(id: u32, quest: i32, npc: i32, guide: i32) -> Vec<Cell> {
        let mut row: Vec<_> = (0..18).map(|_| Cell::I32(0)).collect();
        row[0] = Cell::U32(id);
        for (column, value) in [(9, npc), (10, quest), (11, 4), (17, guide)] {
            row[column - 1] = Cell::I32(value);
        }
        row
    }

    /// The portrait (column 3) of the stock-like talk 4454; its sound (column 4) and the next row's portrait differ.
    const PORTRAIT: u32 = 61;

    /// Synthetic `Quest_Talk` rows `(id, portrait, sound)` (51g §2.23: u32, text, u32, u32) and `Quest_Menu` rows
    /// (u32, text) in the client, written in the stock table format.
    fn dialogue_tables(client: &Client, talks: &[(u32, u32, u32)], menus: &[u32]) {
        let text = |kind: &str, id: u32| Cell::String(format!("Synthetic {kind} {id}").into_bytes());
        let talks: Vec<_> = talks
            .iter()
            .map(|&(id, portrait, sound)| {
                vec![
                    Cell::U32(id),
                    text("talk", id),
                    Cell::U32(portrait),
                    Cell::U32(sound),
                ]
            })
            .collect();
        client.file(
            "data/Quest_Talk_us.tbl",
            tbl(&[Column::U32, Column::String, Column::U32, Column::U32], &talks),
        );
        let menus: Vec<_> = menus
            .iter()
            .map(|&id| vec![Cell::U32(id), text("menu", id)])
            .collect();
        client.file(
            "data/Quest_Menu_us.tbl",
            tbl(&[Column::U32, Column::String], &menus),
        );
    }

    /// Talk 4454 with its portrait, its neighbours with others, and menu rows 26 to 28.
    fn stock_like_dialogue(client: &Client) {
        dialogue_tables(
            client,
            &[(4453, 51, 0), (TALK, PORTRAIT, 62), (4455, 71, 0)],
            &[26, CLOSE, 28],
        );
    }

    /// The dialogue texts and portraits read through the stock reader from the given rows.
    fn dialogue(talks: &[(u32, u32, u32)], menus: &[u32]) -> Dialogue {
        let client = Client::new();
        dialogue_tables(&client, talks, menus);
        Dialogue::load(&client.index()).unwrap()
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

    /// The quest writer over synthetic `Quest_Helper`, `Quest_Guide`, `Quest_Talk` and `Quest_Menu` tables, read
    /// through the stock reader, with NPC 16085 and a second NPC, 16086, among the templates: the written package,
    /// the authored events and the report.
    fn convert(rows: &[Vec<Cell>]) -> (Package, Vec<Event>, ServerReport) {
        let client = Client::new();
        let helper_columns: Vec<_> = std::iter::once(Column::U32).chain([Column::I32; 17]).collect();
        client.file("data/Quest_Helper_us.tbl", tbl(&helper_columns, rows));
        let guide = |id: u32| {
            let text = |kind: &str| Cell::String(format!("Synthetic {kind} {id}").into_bytes());
            vec![
                Cell::U32(id),
                Cell::I32(1),
                Cell::I32(80),
                text("title"),
                text("summary"),
                text("text"),
            ]
        };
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
                &[guide(GUIDE), guide(GUIDE + 1)],
            ),
        );
        stock_like_dialogue(&client);
        let index = client.index();
        let dialogue = Dialogue::load(&index).unwrap();
        let mut data = data();
        data.template_keys.extend([NPC_TEMPLATE, NPC_TEMPLATE + 1]);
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

    /// Quest 7 is the choice (NPC 16085, guide 419); quest 8 has guide 419 at another NPC and quest 9 another guide at
    /// NPC 16085.
    fn stock_like() -> [Vec<Cell>; 3] {
        [
            helper(70, 7, 16_085, GUIDE as i32),
            helper(80, 8, 16_086, GUIDE as i32),
            helper(90, 9, 16_085, GUIDE as i32 + 1),
        ]
    }

    fn rows(package: &Package, name: &str) -> Vec<Fields> {
        crate::profile::skill_tables::package_rows(package, name).unwrap()
    }

    fn table(text: &str) -> Fields {
        toml::from_str(text).unwrap()
    }

    /// The settled offer event (Q-1935, Q-1936), written out field by field.
    fn settled() -> Event {
        Event {
            id: 4_000_000_020,
            conditions: vec![table("op = 'item'\nitem = 800032000\nmin = 1")],
            actions: vec![table("op = 'name_change'\nkind = 'character'\nitem = 800032000")],
            otherwise: Some(4_000_000_021),
        }
    }

    /// The settled `else` (Q-1936, Q-1945), written out field by field: the talk window, talk 4454's text, its
    /// portrait when it has one, and one choice labelled by menu row 27 with no event.
    fn settled_else(portrait: Option<u32>) -> Event {
        let portrait = portrait.map_or(String::new(), |id| format!("portrait = {id}\n"));
        Event {
            id: 4_000_000_021,
            conditions: vec![],
            actions: vec![table(&format!(
                "op = 'menu'\nstyle = 'talk'\ntext = 'ko.quest_talk.4454'\n{portrait}choices = [{{ label = 'ko.quest_menu.27' }}]"
            ))],
            otherwise: None,
        }
    }

    /// The reasons of the report's findings about `file`.
    fn reasons(report: &ServerReport, file: &str) -> Vec<String> {
        serde_json::to_value(report).unwrap()["findings"]
            .as_array()
            .unwrap()
            .iter()
            .filter(|finding| finding["file"] == file)
            .map(|finding| finding["reason"].as_str().unwrap().to_owned())
            .collect()
    }

    // MAP-899 (Q-1935, Q-1936): the offer event is the scroll check and `name_change { kind = "character", item =
    // 800032000 }`, with the stock answer without the scroll as its `else`; it is the next authored id after
    // KOP-216's, and its `else` the next after it.
    #[test]
    fn map_899_offer_event_is_the_settled_one_q_1935_q_1936() {
        assert_eq!(OFFER_EVENT, quests::BEGINNER_LOGIN_EVENT + 1);
        assert_eq!(ELSE_EVENT, OFFER_EVENT + 1);
        let event = offer_event();
        assert_eq!(event, settled());
        assert_eq!(event.otherwise, Some(ELSE_EVENT));
        assert_eq!(event.conditions.len(), 1);
        assert_eq!(event.actions.len(), 1);
    }

    // MAP-899 (Q-1936, Q-1945): the `else` is a `menu` in the talk window (style `talk`) of talk 4454's text with
    // that talk's column-3 portrait (MAP-544), read from synthetic `Quest_Talk` and `Quest_Menu` tables through the
    // stock reader, and one choice labelled by menu row 27 with no event; no conditions, no `else` of its own, and no
    // fields beyond the settled ones. Written as an event set, it passes the pinned event format (which declares
    // `menu` and its `talk` style), reads back unchanged, and names exactly the portrait and the two texts.
    #[test]
    fn map_899_else_is_the_stock_answer_without_the_scroll_q_1936() {
        let client = Client::new();
        stock_like_dialogue(&client);
        let dialogue = Dialogue::load(&client.index()).unwrap();
        let event = else_event(&dialogue);
        assert_eq!(event, settled_else(Some(PORTRAIT)));
        let menu = &event.actions[0];
        let keys: Vec<_> = menu.keys().map(String::as_str).collect();
        assert_eq!(keys, ["choices", "op", "portrait", "style", "text"]);
        assert_eq!(menu["style"].as_str(), Some("talk"));
        let choices = menu["choices"].as_array().unwrap();
        assert_eq!(choices.len(), 1);
        assert!(choices[0].get("event").is_none(), "{choices:?}");

        let asset = crate::server::events::asset(cs_formats::events::GLOBAL_ID, vec![event]).unwrap();
        let set = EventSet::from_slice(&asset.bytes).unwrap();
        assert_eq!(set.events, [settled_else(Some(PORTRAIT))]);
        let mut named = Vec::new();
        set.check_references(|reference| {
            named.push(format!("{reference:?}"));
            true
        })
        .unwrap();
        named.sort();
        assert_eq!(
            named,
            [
                "Portrait(61)",
                "String(\"ko.quest_menu.27\")",
                "String(\"ko.quest_talk.4454\")"
            ]
        );
        // The portrait is a reference the package must resolve: refused, the set is refused.
        let refused = set.check_references(|reference| !matches!(reference, Reference::Portrait(_)));
        assert!(refused.is_err());
    }

    // MAP-899 (Q-1936, MAP-499A, NQP-024): without talk row 4454 the `else` keeps its text key, written as the empty
    // string and reported, and has no portrait (the layout's own image); without menu row 27 the same for the label.
    // A talk 4454 whose column 3 is 0 gives no portrait and no finding. With both rows, nothing is reported and no
    // string is added.
    #[test]
    fn map_899_else_without_talk_or_menu_row_q_1936() {
        let quests = rows(&convert(&stock_like()).0, "quests");
        let bound = |dialogue: &Dialogue| {
            let mut strings = dialogue.strings.clone();
            let mut report = data().report();
            let (mut scripts, mut authored) = (vec![], vec![]);
            let result = bind(
                &quests,
                true,
                dialogue,
                &mut strings,
                &mut report,
                &mut scripts,
                &mut authored,
            )
            .unwrap();
            assert!(matches!(result, IdChange::Bound { quest: 7, .. }));
            assert_eq!(authored[0], settled());
            (authored.pop().unwrap(), strings, report)
        };

        let (event, strings, report) = bound(&dialogue(&[(4453, 51, 0), (4455, 71, 0)], &[26, 28]));
        assert_eq!(event, settled_else(None));
        assert_eq!(strings.get("ko.quest_talk.4454").map(String::as_str), Some(""));
        assert_eq!(strings.get("ko.quest_menu.27").map(String::as_str), Some(""));
        assert_eq!(
            reasons(&report, "data/Quest_Talk_us.tbl"),
            ["MAP-499A missing text ko.quest_talk.4454"]
        );
        assert_eq!(
            reasons(&report, "data/Quest_Menu_us.tbl"),
            ["MAP-499A missing text ko.quest_menu.27"]
        );

        // Only the menu row is missing: the portrait stays, and only the label is reported.
        let (event, strings, report) = bound(&dialogue(&[(TALK, PORTRAIT, 62)], &[26]));
        assert_eq!(event, settled_else(Some(PORTRAIT)));
        assert_eq!(
            strings.get("ko.quest_talk.4454").map(String::as_str),
            Some("Synthetic talk 4454")
        );
        assert_eq!(strings.get("ko.quest_menu.27").map(String::as_str), Some(""));
        assert!(reasons(&report, "data/Quest_Talk_us.tbl").is_empty());
        assert_eq!(
            reasons(&report, "data/Quest_Menu_us.tbl"),
            ["MAP-499A missing text ko.quest_menu.27"]
        );

        // Talk 4454 without a portrait.
        let (event, _, report) = bound(&dialogue(&[(TALK, 0, 62)], &[CLOSE]));
        assert_eq!(event, settled_else(None));
        assert!(reasons(&report, "data/Quest_Talk_us.tbl").is_empty());

        // Both rows: no finding, no string added.
        let full = dialogue(&[(TALK, PORTRAIT, 62)], &[CLOSE]);
        let (event, strings, report) = bound(&full);
        assert_eq!(event, settled_else(Some(PORTRAIT)));
        assert_eq!(strings, full.strings);
        assert!(reasons(&report, "data/Quest_Talk_us.tbl").is_empty());
        assert!(reasons(&report, "data/Quest_Menu_us.tbl").is_empty());
    }

    // MAP-899: the gate's probe checks only the `name_change` action: the same event with a declared action in its
    // place passes the pinned check, the gate says what the event writer's own check says, and when the probe fails,
    // it fails on `name_change` alone.
    #[test]
    fn map_899_probe_tests_the_name_change_action_q_1933() {
        let mut stand_in = offer_event();
        stand_in.actions = vec![fields([
            ("op", "quest_set".into()),
            ("quest", 7.into()),
            ("status", "done".into()),
            ("step", 1.into()),
        ])];
        let set = EventSet {
            format: FORMAT_VERSION,
            events: vec![stand_in],
        };
        set.check().unwrap();
        // The gate agrees with the event writer's own check of the event.
        let writable =
            crate::server::events::asset(cs_formats::events::GLOBAL_ID, vec![offer_event()]).is_ok();
        assert_eq!(declared(), writable);
        match probe() {
            Ok(()) => assert!(declared()),
            Err(error) => {
                assert!(!declared());
                let error = error.to_string();
                assert!(error.contains("unknown operation `name_change`"), "{error}");
                assert!(error.contains(&format!("event {OFFER_EVENT} do[0]")), "{error}");
            }
        }
    }

    // MAP-899 (Q-1933, Q-1935): through the quest writer, the choice is the quest NPC 16085 offers with guide row
    // 419's title, not the same guide at another NPC nor another guide at that NPC. At the pinned engine, which
    // declares no `name_change`, the report says `waiting` with the NPC and choice, and nothing is written: no
    // `quest_scripts` row for it, no authored event beyond the existing ones (neither the offer event nor its `else`)
    // and no finding about the `else`'s texts.
    #[test]
    fn map_899_waits_and_writes_nothing_at_the_pin_q_1933() {
        let (package, authored, report) = convert(&stock_like());
        let quests = rows(&package, "quests");
        assert_eq!(choice(&quests).unwrap()["id"].as_integer(), Some(7));
        if declared() {
            // From the engine release that declares the action, the bound test covers this conversion.
            return;
        }
        assert_eq!(
            report.id_change,
            Some(IdChange::Waiting {
                npc: 116_085,
                quest: 7,
                guide: 419,
                item: 800_032_000,
                action: "name_change"
            })
        );
        assert_eq!(
            serde_json::to_value(&report.id_change).unwrap(),
            serde_json::json!({
                "status": "waiting", "npc": 116_085, "quest": 7, "guide": 419, "item": 800_032_000,
                "action": "name_change"
            })
        );
        let scripts = rows(&package, "quest_scripts");
        assert!(
            scripts.iter().all(|row| row.get("offer_event").is_none()),
            "{scripts:?}"
        );
        assert!(
            scripts.iter().all(|row| row["quest"].as_integer() != Some(7)),
            "{scripts:?}"
        );
        assert!(
            authored
                .iter()
                .all(|event| ![OFFER_EVENT, ELSE_EVENT].contains(&event.id))
        );
        // The same input without the choice writes the same package and events: the choice adds nothing.
        let [_, other_npc, other_guide] = stock_like();
        let (without, without_authored, without_report) = convert(&[other_npc, other_guide]);
        assert_eq!(authored, without_authored);
        for name in ["quest_scripts", "schedules"] {
            assert_eq!(rows(&package, name), rows(&without, name), "{name}");
        }
        for file in ["data/Quest_Talk_us.tbl", "data/Quest_Menu_us.tbl"] {
            assert_eq!(reasons(&report, file), reasons(&without_report, file), "{file}");
        }
    }

    // MAP-899: bound (the engine declares `name_change`), the choice's quest gets a new `quest_scripts` row with only
    // `offer_event`, or `offer_event` joins its existing row; the offer event and its `else` are the authored events
    // added, and nothing else changes. The report names the NPC, the choice and both events.
    #[test]
    fn map_899_bound_adds_only_the_offer_event_q_1935() {
        let (package, _, _) = convert(&stock_like());
        let quests = rows(&package, "quests");
        let client = Client::new();
        stock_like_dialogue(&client);
        let dialogue = Dialogue::load(&client.index()).unwrap();
        let run = |scripts: &mut Vec<Fields>, authored: &mut Vec<Event>, declared: bool| {
            let mut strings = dialogue.strings.clone();
            let result = bind(
                &quests,
                declared,
                &dialogue,
                &mut strings,
                &mut data().report(),
                scripts,
                authored,
            )
            .unwrap();
            assert_eq!(strings, dialogue.strings);
            result
        };
        let before = vec![fields([
            ("quest", 500.into()),
            ("start_event", quests::INTRO_START_EVENT.into()),
        ])];
        let existing = Event {
            id: quests::INTRO_START_EVENT,
            conditions: vec![],
            actions: vec![],
            otherwise: None,
        };

        let (mut scripts, mut authored) = (before.clone(), vec![existing.clone()]);
        let bound = run(&mut scripts, &mut authored, true);
        assert_eq!(
            bound,
            IdChange::Bound {
                npc: 116_085,
                quest: 7,
                guide: 419,
                item: 800_032_000,
                offer_event: 4_000_000_020,
                else_event: 4_000_000_021,
            }
        );
        assert_eq!(
            serde_json::to_value(&bound).unwrap(),
            serde_json::json!({
                "status": "bound", "npc": 116_085, "quest": 7, "guide": 419, "item": 800_032_000,
                "offer_event": 4_000_000_020_u32, "else_event": 4_000_000_021_u32
            })
        );
        assert_eq!(
            authored,
            [existing.clone(), settled(), settled_else(Some(PORTRAIT))]
        );
        let mut expected = before.clone();
        expected.push(fields([
            ("quest", 7.into()),
            ("offer_event", 4_000_000_020_u32.into()),
        ]));
        assert_eq!(scripts, expected);

        // The quest already has a row: `offer_event` joins it, its other events stay.
        let with_row = vec![fields([("quest", 7.into()), ("complete_event", 12.into())])];
        let (mut scripts, mut authored) = (with_row, vec![]);
        run(&mut scripts, &mut authored, true);
        assert_eq!(
            scripts,
            [fields([
                ("quest", 7.into()),
                ("complete_event", 12.into()),
                ("offer_event", 4_000_000_020_u32.into()),
            ])]
        );
        assert_eq!(authored, [settled(), settled_else(Some(PORTRAIT))]);

        // Not declared: nothing changes.
        let (mut scripts, mut authored) = (before.clone(), vec![existing.clone()]);
        let waiting = run(&mut scripts, &mut authored, false);
        assert!(matches!(waiting, IdChange::Waiting { quest: 7, .. }));
        assert_eq!((scripts, authored), (before, vec![existing]));
    }

    // MAP-899: guide 419 at another NPC, or another guide at NPC 16085, is no choice: nothing is written, whether or
    // not the engine declares the action, and the report says `no_choice`.
    #[test]
    fn map_899_wrong_npc_or_guide_is_no_choice_q_1933() {
        let [_, other_npc, other_guide] = stock_like();
        for input in [vec![other_npc], vec![other_guide]] {
            let (package, authored, report) = convert(&input);
            let quests = rows(&package, "quests");
            assert_eq!(
                quests
                    .iter()
                    .filter(|quest| quest["id"].as_integer() != Some(50))
                    .count(),
                1
            );
            assert!(choice(&quests).is_none());
            assert_eq!(
                report.id_change,
                Some(IdChange::NoChoice {
                    npc: 116_085,
                    guide: 419
                })
            );
            assert_eq!(
                serde_json::to_value(&report.id_change).unwrap(),
                serde_json::json!({ "status": "no_choice", "npc": 116_085, "guide": 419 })
            );
            assert!(
                rows(&package, "quest_scripts")
                    .iter()
                    .all(|row| row.get("offer_event").is_none())
            );
            assert!(
                authored
                    .iter()
                    .all(|event| ![OFFER_EVENT, ELSE_EVENT].contains(&event.id))
            );
            let (mut scripts, mut events, mut strings) = (vec![], vec![], BTreeMap::new());
            assert!(matches!(
                bind(
                    &quests,
                    true,
                    &Dialogue::default(),
                    &mut strings,
                    &mut data().report(),
                    &mut scripts,
                    &mut events
                )
                .unwrap(),
                IdChange::NoChoice { .. }
            ));
            assert!(scripts.is_empty() && events.is_empty() && strings.is_empty());
        }
    }

    // MAP-899 (NQS-022, Q-1933, Q-1936): the bound choice through the real event format and the quest writer: the
    // offer event and its `else` pass the pinned event-set check and read back unchanged, the `else` resolves in the
    // set, the quest's script row names the offer event, and the report says `bound`. Expected to fail at the pinned
    // engine, which declares no `name_change` event action ("unknown operation `name_change`"), until the engine
    // release that declares it.
    #[test]
    fn map_899_bound_event_passes_the_pinned_event_format_q_1933() {
        let client = Client::new();
        stock_like_dialogue(&client);
        let dialogue = Dialogue::load(&client.index()).unwrap();
        let asset = crate::server::events::asset(
            cs_formats::events::GLOBAL_ID,
            vec![offer_event(), else_event(&dialogue)],
        )
        .unwrap();
        let set = EventSet::from_slice(&asset.bytes).unwrap();
        assert_eq!(set.events, [settled(), settled_else(Some(PORTRAIT))]);
        set.check_references(|reference| !matches!(reference, Reference::Event(_)))
            .unwrap();
        assert!(declared());
        let (mut package, authored, report) = convert(&stock_like());
        assert!(matches!(report.id_change, Some(IdChange::Bound { quest: 7, .. })));
        quests::add_events(&mut package, authored).unwrap();
        let global = package
            .asset(&cs_formats::events::GLOBAL_ID.parse().unwrap())
            .unwrap();
        let written = EventSet::from_slice(&global.bytes).unwrap().events;
        assert!(written.contains(&settled()));
        assert!(written.contains(&settled_else(Some(PORTRAIT))));
        let scripts = rows(&package, "quest_scripts");
        let script = scripts
            .iter()
            .find(|row| row["quest"].as_integer() == Some(7))
            .unwrap();
        assert_eq!(script["offer_event"].as_integer(), Some(OFFER_EVENT.into()));
    }
}
