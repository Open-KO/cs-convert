//! KOP-346 to KOP-353: the event rooms' definitions (ROM-010), their schedule (KOP-348) and the zones the damage check
//! skips (KOP-350).
//!
//! An event is written when the server data places spawns in its zone; else it is left out, with a warning. The pinned
//! engine declares the events with their stages, their schedule, the damage check's zones and the captains' dialogues,
//! which are written; the panel's texts and the result pictures wait with their values in the report's waiting profile keys
//! (`profile.keys_waiting`) until an engine release declares them.

use std::{collections::BTreeMap, path::Path};

use ko_formats::server_export::Severity;
use toml::{Table, Value};

use super::{
    ServerReport,
    exchanges::{self, Exchange},
    templates::NPC_TEMPLATE_OFFSET,
    zones::{ZoneNumbering, ZonesOutput},
};
use crate::{plugin::FormatResult, profile::skill_tables::package_rows, writer::Package};

/// ROM-010: the profile key of the events.
pub(crate) const ROOM_EVENTS: &str = "room_events.room_event";

/// The file the event rooms' keys belong in.
const FILE: &str = "profile/room_events.toml";

/// KOP-346, KOP-351 and KOP-353 (Q-2658, Q-2659): each event's number, stock zone and keys, but for `zone` and
/// `stages`; KOP-354 (Q-2665): its name.
const EVENTS: [(i64, u16, &str); 5] = [
    (
        1,
        84,
        r#"name = "ko.text.7450"
style = "teams"
nations = [1, 2]
brackets = [[35, 45], [46, 59], [60, 69]]
team_min = 3
team_max = 8
minutes = 30
sign_up_seconds = 300
decide = ["score"]
kill_score = 1
npc_score = [{ template = 4061, score = 10 }]"#,
    ),
    (
        2,
        87,
        r#"name = "ko.quest_guide.989.title"
style = "teams"
nations = [1, 2]
brackets = [[70, 83]]
min_points = 1
team_min = 8
team_max = 8
minutes = 50
decide = ["boss", "more_kills"]
boss = [8106]
kill_score = 1
cost_percent = { won = 1, lost = 0 }"#,
    ),
    (
        3,
        81,
        r#"brackets = [[5, 9]]
minutes = 20
team_min = 4
boss = [7003]
party_only = false"#,
    ),
    (
        4,
        82,
        r#"brackets = [[46, 63]]
minutes = 20
team_min = 2
boss = [7008]
party_only = true"#,
    ),
    (
        5,
        83,
        r#"brackets = [[64, 80]]
minutes = 30
team_min = 2
boss = [7013]
party_only = true"#,
    ),
];

/// KOP-353: the keys every suppression squad shares.
const SQUAD: &str = r#"name = "ko.text.7448"
style = "squad"
nations = [1, 2]
decide = ["boss"]
always_open = true
sign_up_ends_when_full = true
team_max = 8"#;

/// KOP-351 (Q-2659): the zone whose bridges come by stages.
pub(super) const STAGE_ZONE: u16 = 87;

/// KOP-351 (Q-2659, Q-2672): each bridge's stage: the team, its kill count, the stage mark of the bridge it lowers
/// (`opens`), the seconds of play after which it is lowered anyway (`after`), and the team's respawn point from then on
/// (stock metres).
pub(super) const STAGES: [(i64, i64, i64, i64, [i32; 2]); 6] = [
    (1, 4, 1, 1200, [224, 671]),
    (1, 8, 2, 1800, [336, 848]),
    (1, 12, 3, 2400, [511, 738]),
    (2, 4, 4, 1200, [800, 349]),
    (2, 8, 5, 1800, [695, 171]),
    (2, 12, 6, 2400, [511, 281]),
];

/// KOP-351: the spread of a stage's respawn point, in metres.
const STAGE_SPREAD: f64 = 3.0;

/// KOP-350 (Q-2652): the stock zones whose monsters the damage check skips.
const DAMAGE_SKIP_ZONES: [u16; 5] = [81, 82, 83, 84, 87];

/// KOP-349: the monument of event 1, and the seconds after its fall before it stands again (KOP-346).
pub(super) const MONUMENT: (u16, u32, f32) = (84, 4061, 60.0);

/// Each event whose zone has spawns, with its schedule and the damage check's zones, as waiting profile keys.
pub(crate) fn write(
    numbering: &ZoneNumbering,
    zones: &ZonesOutput,
    exchange_rows: &ExchangeRows,
    package: &Package,
    report: &mut ServerReport,
) -> FormatResult<()> {
    let spawned = |stock: u16| {
        numbering.resolve_converted(stock).filter(|zone| {
            zones
                .zone_servers
                .get(zone)
                .is_some_and(|server| !server.spawns.is_empty())
        })
    };
    let mut events = Vec::new();
    for (id, stock, keys) in EVENTS {
        let Some(zone) = spawned(stock) else {
            report.find(
                Severity::Warning,
                Path::new(FILE),
                0,
                None,
                format!(
                    "KOP-346: event room {id} is left out: the server data places no spawns in zone {stock}"
                ),
            );
            continue;
        };
        let mut event = Table::from_iter([("id".to_owned(), Value::Integer(id))]);
        event.insert("zone".into(), i64::from(zone).into());
        if id > 2 {
            event.extend(toml::from_str::<Table>(SQUAD)?);
        }
        event.extend(toml::from_str::<Table>(keys)?);
        if stock == STAGE_ZONE {
            event.insert("stages".into(), stages(&zones.stage_heights));
        }
        let templates: Vec<u32> = zones.zone_servers[&zone]
            .spawns
            .iter()
            .map(|spawn| spawn.template)
            .collect();
        let named = event
            .get("boss")
            .and_then(Value::as_array)
            .into_iter()
            .flatten()
            .filter_map(Value::as_integer)
            .chain(
                event
                    .get("npc_score")
                    .and_then(Value::as_array)
                    .into_iter()
                    .flatten()
                    .filter_map(|score| score.get("template")?.as_integer()),
            );
        for template in named {
            if !templates.iter().any(|&spawned| i64::from(spawned) == template) {
                report.find(
                    Severity::Warning,
                    Path::new(FILE),
                    0,
                    None,
                    format!("KOP-346: event room {id} names template {template}, which zone {stock} does not spawn"),
                );
            }
        }
        events.push(Value::Table(event));
    }
    let written: Vec<i64> = events
        .iter()
        .filter_map(|event| event.get("id")?.as_integer())
        .collect();
    let dialogues = dialogues(&written, zones, exchange_rows, package, report)?;
    // KOP-354: written by `write_dialogues`, which needs the package to change.
    report.room_dialogues = dialogues;
    let panels = panel_texts(&events);
    if !panels.is_empty() {
        report
            .values_waiting
            .insert("wkc.room_event".into(), Value::Table(panels));
    }
    let variants = loading_variants(&events, |id| {
        id.parse().ok().is_some_and(|id| package.asset(&id).is_some())
    })?;
    if !variants.is_empty() {
        report
            .values_waiting
            .insert("loading.variants".into(), Value::Array(variants));
    }
    if !events.is_empty() {
        report
            .values_declared
            .insert(ROOM_EVENTS.into(), Value::Array(events));
        // KOP-348: the owner sets the times, as `{ event = 1, weekdays = [1, 2, 3, 4, 5, 6, 7], start = "20:00" }`.
        report
            .values_declared
            .insert("room_events.schedule".into(), Value::Array(Vec::new()));
    }
    let skipped: Vec<Value> = DAMAGE_SKIP_ZONES
        .into_iter()
        .filter_map(|stock| numbering.resolve_converted(stock))
        .filter(|zone| zones.zone_servers.contains_key(zone))
        .map(|zone| i64::from(zone).into())
        .collect();
    if !skipped.is_empty() {
        report
            .values_declared
            .insert("check.damage_skip_zones".into(), Value::Array(skipped));
    }
    Ok(())
}

/// MAP-901 (Q-2679): the panel lines the converter composes from client texts, and the program's own lines (the
/// squad's completion line and each nation's victory line), read by `program_text` over a neutral fallback.
const PANEL: &str = "ko.room_event";
const PANEL_FALLBACKS: [(&str, &str); 3] = [
    ("completed", "Mission complete."),
    ("victory.1", "Nation 1 wins."),
    ("victory.2", "Nation 2 wins."),
];

/// MAP-901 (Q-2679): the strings `wkc.room_event` names, written only with the event rooms. A composed line is empty
/// when a text it is made of is, so the panel leaves that row out (WKC-150).
pub(crate) fn panel_strings(entries: &mut BTreeMap<String, String>) {
    let text = |id: u32| entries.get(&format!("ko.text.{id}")).cloned().unwrap_or_default();
    let joined = |parts: &[String], line: String| {
        if parts.iter().any(String::is_empty) {
            String::new()
        } else {
            line
        }
    };
    let (recruiting, people, seconds, ended) = (text(7443), text(7445), text(7446), text(7449));
    let sign_up = joined(
        &[recruiting.clone(), people.clone(), seconds.clone()],
        format!("{recruiting}.. {{joined}}{people} / {{seconds}}{seconds}"),
    );
    let result_time = joined(
        &[ended.clone(), seconds.clone()],
        format!("{ended}   {{seconds}}{seconds}"),
    );
    let scores = text(7452);
    let playing = if crate::strings::printf_placeholders(&scores) == ["d", "d"] {
        crate::strings::rewrite_placeholders(&scores, Some(&["first", "second"])).0
    } else {
        String::new()
    };
    let mut lines = vec![
        ("sign_up", sign_up),
        ("result_time", result_time),
        ("playing", playing),
        ("clock", "{hh}:{mm}:{ss}".into()),
        ("winner", "{winner}".into()),
    ];
    lines.extend(PANEL_FALLBACKS.map(|(key, text)| (key, text.to_owned())));
    for (key, line) in lines {
        entries.insert(format!("{PANEL}.{key}"), line);
    }
}

/// MAP-901 (WKC-150, Q-2679): `wkc.room_event`'s texts for each style an event written has. The squad shows its
/// sign-up and its two result rows; the teams show the squad's sign-up line, the scores and the time left, and the
/// winner's victory line over the time the event took.
fn panel_texts(events: &[Value]) -> Table {
    let id = |key: &str| Value::String(format!("{PANEL}.{key}"));
    let rows = |keys: [&str; 2]| Value::Array(keys.map(id).to_vec());
    let mut panels = Table::new();
    for event in events {
        match event.get("style").and_then(Value::as_str) {
            Some("squad") => {
                panels.entry("squad").or_insert_with(|| {
                    Value::Table(table([
                        ("title", "ko.text.7444".into()),
                        ("result_title", "ko.text.7448".into()),
                        ("sign_up", id("sign_up")),
                        ("result", rows(["completed", "result_time"])),
                    ]))
                });
            }
            Some("teams") => {
                panels.entry("teams").or_insert_with(|| {
                    Value::Table(table([
                        ("title", "ko.text.7450".into()),
                        ("sign_up", id("sign_up")),
                        ("playing", rows(["playing", "clock"])),
                        ("result", rows(["winner", "result_time"])),
                        (
                            "winners",
                            Value::Table(table([("1", id("victory.1")), ("2", id("victory.2"))])),
                        ),
                    ]))
                });
            }
            _ => {}
        }
    }
    panels
}

/// MAP-902: the event whose result pictures follow the winning nation; the squad events' follow `room_won` and
/// `room_lost`.
const NATION_PICTURES_EVENT: i64 = 1;
/// MAP-902: the event loading window's two pictures, in the order of each pair of `WAR_LOADING_TEXTURES`.
const RESULT_PICTURES: [&str; 2] = ["img_loading0", "img_loading1"];

/// MAP-902 (WKC-152): the event-result pictures MAP-640 keeps, as loading variants of the event loading window for
/// the written events; they go ahead of KOP-078's, which match without a room. Won and lost are
/// `WAR_LOADING_TEXTURES`' first two pairs, nation 2 and nation 1 the last two. A pair the package lacks is left out.
fn loading_variants(events: &[Value], held: impl Fn(&str) -> bool) -> FormatResult<Vec<Value>> {
    let textures = crate::profile::front::WAR_LOADING_TEXTURES;
    let pictures = |pair: usize| -> FormatResult<Option<Value>> {
        let mut table = Table::new();
        for (control, texture) in RESULT_PICTURES.into_iter().zip(&textures[2 * pair..2 * pair + 2]) {
            let id = texture
                .strip_suffix(".dxt")
                .map(|stem| format!("{stem}.ktx2"))
                .ok_or("MAP-902: a result picture that is no texture")?;
            if !held(&id) {
                return Ok(None);
            }
            table.insert(control.into(), id.into());
        }
        Ok(Some(Value::Table(table)))
    };
    let mut variants = Vec::new();
    for event in events {
        let Some(id) = event.get("id").and_then(Value::as_integer) else {
            continue;
        };
        let choices: Vec<(&str, Value, usize)> = if id == NATION_PICTURES_EVENT {
            vec![("winner", 1.into(), 3), ("winner", 2.into(), 2)]
        } else if event.get("style").and_then(Value::as_str) == Some("squad") {
            vec![("when", "room_won".into(), 0), ("when", "room_lost".into(), 1)]
        } else {
            continue;
        };
        for (key, value, pair) in choices {
            if let Some(pictures) = pictures(pair)? {
                variants.push(Value::Table(table([
                    ("window", "loading_event".into()),
                    (key, value),
                    ("room_event", id.into()),
                    ("pictures", pictures),
                ])));
            }
        }
    }
    Ok(variants)
}

/// KOP-354 (Q-2665, Q-2667): where a dialogue choice leads.
#[derive(Clone, Copy)]
enum Next {
    /// Another step of the same chain.
    Step(usize),
    /// An event that joins the event room (ROM-012).
    Join(i64),
    /// The proof's exchange for the event room (KOP-353): its event waits for its details.
    HandIn(i64),
    /// No event: the dialogue closes.
    Close,
}

/// A dialogue step: its `ko.quest_talk` text and its choices, each a `ko.quest_menu` label and where it leads.
type Step = (u32, &'static [(u32, Next)]);

/// KOP-354 (Q-2665): each event captain's stock NPC and the steps of its dialogue, the first step its opening.
const DIALOGUES: [(u32, &[Step]); 7] = [
    (19001, &[(1231, &[(6003, Next::Join(1)), (6004, Next::Close)])]),
    (29001, &[(1231, &[(6003, Next::Join(1)), (6004, Next::Close)])]),
    (
        24438,
        &[
            (803, &[(10, Next::Step(1)), (68, Next::Close)]),
            (804, &[(10, Next::Step(2))]),
            (805, &[(67, Next::Join(2)), (68, Next::Close)]),
        ],
    ),
    (
        14438,
        &[
            (807, &[(10, Next::Step(1)), (68, Next::Close)]),
            (808, &[(10, Next::Step(2))]),
            (809, &[(67, Next::Join(2)), (68, Next::Close)]),
        ],
    ),
    (
        13009,
        &[
            (6002, &[(6005, Next::Step(1)), (6006, Next::HandIn(3))]),
            (6003, &[(10, Next::Step(2))]),
            (6005, &[(6003, Next::Join(3)), (6004, Next::Close)]),
        ],
    ),
    (
        11510,
        &[
            (6041, &[(6007, Next::Step(1)), (6009, Next::Step(3))]),
            (6041, &[(6007, Next::Step(2)), (6008, Next::HandIn(4))]),
            (6043, &[(22, Next::Join(4)), (23, Next::Close)]),
            (6051, &[(6009, Next::Step(4)), (6008, Next::HandIn(5))]),
            (6053, &[(22, Next::Join(5)), (23, Next::Close)]),
        ],
    ),
    (
        21510,
        &[
            (6065, &[(6007, Next::Step(1)), (6009, Next::Step(3))]),
            (6065, &[(6007, Next::Step(2)), (6008, Next::HandIn(4))]),
            (6067, &[(22, Next::Join(4)), (23, Next::Close)]),
            (6072, &[(6009, Next::Step(4)), (6008, Next::HandIn(5))]),
            (6074, &[(22, Next::Join(5)), (23, Next::Close)]),
        ],
    ),
];

/// KOP-354 (Q-2668): what each squad event's "hand in" takes: (item, count).
const HAND_IN_TAKES: [(i64, &[(i64, i64)]); 3] = [
    (3, &[(910_117_000, 1)]),
    (4, &[(910_135_000, 1), (910_138_000, 3)]),
    (5, &[(910_136_000, 1), (910_137_000, 3)]),
];

/// KOP-354 (Q-2668): each captain's answers to "hand in": (NPC, event, text with everything taken, text without).
const HAND_IN_TEXTS: [(u32, i64, u32, u32); 5] = [
    (13009, 3, 6012, 6011),
    (11510, 4, 6049, 6048),
    (21510, 4, 6070, 6069),
    (11510, 5, 6057, 6056),
    (21510, 5, 6078, 6077),
];

/// KOP-354 (Q-2668): the exchange (51p) each squad event's "hand in" runs: one for any class, or one per base class
/// (1 warrior, 2 rogue, 3 mage, 4 priest), each with its two advanced classes.
/// An exchange branch: the base class it is for (any when `None`) and the exchange row.
type Branch = (Option<u8>, i32);

const HAND_IN_EXCHANGES: [(i64, &[Branch]); 3] = [
    (3, &[(None, 86)]),
    (4, &[(Some(1), 94), (Some(2), 95), (Some(3), 96), (Some(4), 97)]),
    (5, &[(None, 98)]),
];

/// The `ITEM_EXCHANGE` rows the hand-ins run, by number.
pub(crate) type ExchangeRows = BTreeMap<i32, Exchange>;

/// The rows of `table` that the hand-ins run.
pub(crate) fn exchange_rows(table: Option<&ko_formats::server_export::Table>) -> ExchangeRows {
    let Some(table) = table else {
        return ExchangeRows::new();
    };
    HAND_IN_EXCHANGES
        .iter()
        .flat_map(|(_, branches)| branches.iter())
        .filter_map(|&(_, row)| Some((row, Exchange::row(table, row)?)))
        .collect()
}

/// An exchange row's five places, each (item, count).
pub type Places = [(i32, i32); 5];

/// Exchange rows from (number, inputs, outputs), for tests.
pub(crate) fn exchange_rows_from(rows: &[(i32, Places, Places)]) -> ExchangeRows {
    rows.iter()
        .map(|&(row, inputs, outputs)| {
            (
                row,
                Exchange {
                    flag: 0,
                    inputs,
                    outputs,
                },
            )
        })
        .collect()
}

/// KOP-354 (Q-2668): the exchanges whose rewards the player picks from: one menu choice per reward, labelled with the
/// item's name, each the exchange with that reward alone.
const PICKED_EXCHANGES: [i32; 2] = [94, 95];

/// The "hand in" labels (Q-2668): exchange, close after the offer, close after the refusal.
const HAND_IN_LABELS: (u32, u32, u32) = (4006, 27, 10);

/// The first event id of the dialogues, apart from the converter's other authored events.
const FIRST_DIALOGUE_EVENT: i64 = 4_000_001_000;

/// The id for `event` in `ids`, numbering it next when it has none yet.
fn numbered(ids: &mut Vec<(i64, i64)>, event: i64, next_id: &mut i64) -> i64 {
    if let Some(&(_, id)) = ids.iter().find(|&&(listed, _)| listed == event) {
        return id;
    }
    ids.push((event, *next_id));
    *next_id += 1;
    *next_id - 1
}

/// A table of the given keys and values.
pub(super) fn table<const N: usize>(fields: [(&str, Value); N]) -> Table {
    fields
        .into_iter()
        .map(|(key, value)| (key.to_owned(), value))
        .collect()
}

/// KOP-354 (Q-2665, Q-2667): each captain's dialogue, as events in the zone it is spawned in, each step one `menu`
/// of style `menu`, each join one `room_event_join`; the captain keeps `talk = quests` with the first event as
/// `talk_arg`, or else gets `talk = event`. Its "hand in" offers the exchange to a character with everything it takes
/// and refuses anyone else (Q-2668); the exchange rows it runs are listed (`exchanges`), for their events (MAP-552),
/// and a row the export lacks is left out with a warning. A captain is left out when an event it joins is (that event's warning
/// says so), and with a warning of its own when no zone spawns it.
fn dialogues(
    written: &[i64],
    zones: &ZonesOutput,
    exchange_rows: &ExchangeRows,
    package: &Package,
    report: &mut ServerReport,
) -> FormatResult<Vec<Value>> {
    let talks: Vec<Table> = package_rows(package, "npc_combat")?;
    let mut next_id = FIRST_DIALOGUE_EVENT;
    let mut dialogues = Vec::new();
    for (npc, steps) in DIALOGUES {
        let template = npc + NPC_TEMPLATE_OFFSET;
        let joined =
            steps
                .iter()
                .flat_map(|(_, choices)| choices.iter())
                .filter_map(|&(_, next)| match next {
                    Next::Join(event) => Some(event),
                    _ => None,
                });
        // The event's own warning already says it is left out.
        if joined.clone().any(|event| !written.contains(&event)) {
            continue;
        }
        let Some(zone) = zones
            .zone_servers
            .iter()
            .find(|(_, server)| server.spawns.iter().any(|spawn| spawn.template == template))
            .map(|(&zone, _)| zone)
        else {
            report.find(
                Severity::Warning,
                Path::new(FILE),
                0,
                None,
                format!("KOP-354: NPC {npc}'s dialogue is left out: no zone spawns it"),
            );
            continue;
        };
        // A hand-in none of whose exchange rows the export has only closes the dialogue.
        let usable = |event: i64| {
            HAND_IN_EXCHANGES
                .iter()
                .filter(|&&(handed, _)| handed == event)
                .flat_map(|(_, branches)| branches.iter())
                .any(|(_, row)| exchange_rows.contains_key(row))
        };
        for &(event, branches) in &HAND_IN_EXCHANGES {
            let offered = steps
                .iter()
                .flat_map(|(_, choices)| choices.iter())
                .any(|&(_, next)| matches!(next, Next::HandIn(handed) if handed == event));
            if offered && !usable(event) {
                let rows: Vec<String> = branches.iter().map(|(_, row)| row.to_string()).collect();
                report.find(
                    Severity::Warning,
                    Path::new(FILE),
                    0,
                    None,
                    format!(
                        "KOP-354: NPC {npc}'s hand-in for event room {event} only closes: the export has none of exchanges {}",
                        rows.join(", ")
                    ),
                );
            }
        }
        let first = next_id;
        next_id += steps.len() as i64;
        let (mut joins, mut hand_ins) = (Vec::new(), Vec::new());
        let mut events = Vec::new();
        for (index, &(text, choices)) in steps.iter().enumerate() {
            let listed = choices
                .iter()
                .map(|&(label, next)| {
                    let mut choice = table([("label", Value::String(format!("ko.quest_menu.{label}")))]);
                    let target = match next {
                        Next::Step(step) => Some(first + step as i64),
                        Next::Join(event) => Some(numbered(&mut joins, event, &mut next_id)),
                        Next::HandIn(event) if usable(event) => {
                            Some(numbered(&mut hand_ins, event, &mut next_id))
                        }
                        Next::HandIn(_) => None,
                        Next::Close => None,
                    };
                    if let Some(target) = target {
                        choice.insert("event".into(), Value::Integer(target));
                    }
                    Value::Table(choice)
                })
                .collect();
            let menu = table([
                ("op", Value::String("menu".into())),
                ("style", Value::String("menu".into())),
                ("text", Value::String(format!("ko.quest_talk.{text}"))),
                ("choices", Value::Array(listed)),
            ]);
            events.push(Value::Table(table([
                ("id", Value::Integer(first + index as i64)),
                ("do", Value::Array(vec![Value::Table(menu)])),
            ])));
        }
        for &(event, id) in &joins {
            let join = table([
                ("op", Value::String("room_event_join".into())),
                ("room_event", Value::Integer(event)),
            ]);
            events.push(Value::Table(table([
                ("id", Value::Integer(id)),
                ("do", Value::Array(vec![Value::Table(join)])),
            ])));
        }
        let quests = talks.iter().any(|row| {
            row.get("id").and_then(Value::as_integer) == Some(i64::from(template))
                && row.get("talk").and_then(Value::as_str) == Some("quests")
        });
        let mut dialogue = table([
            ("template", Value::Integer(i64::from(template))),
            ("zone", Value::Integer(i64::from(zone))),
            (
                "talk",
                Value::String(if quests { "quests" } else { "event" }.into()),
            ),
            ("talk_arg", Value::Integer(first)),
        ]);
        let mut runs = Vec::new();
        for &(event, id) in &hand_ins {
            let (offer, refusal) = HAND_IN_TEXTS
                .iter()
                .find(|&&(listed, handed, ..)| listed == npc && handed == event)
                .map(|&(.., offer, refusal)| (offer, refusal))
                .expect("every hand-in has its texts");
            let refused = next_id;
            let exchange = next_id + 1;
            next_id += 2;
            let takes = HAND_IN_TAKES
                .iter()
                .find(|&&(handed, _)| handed == event)
                .map(|&(_, takes)| takes)
                .expect("every hand-in takes something");
            let (exchange_label, close, refusal_close) = HAND_IN_LABELS;
            events.push(event_value(
                id,
                takes
                    .iter()
                    .map(|&(item, count)| {
                        table([
                            ("op", "item".into()),
                            ("item", item.into()),
                            ("min", count.into()),
                        ])
                    })
                    .collect(),
                vec![menu(offer, &[(exchange_label, Some(exchange)), (close, None)])],
                Some(refused),
            ));
            events.push(event_value(
                refused,
                Vec::new(),
                vec![menu(refusal, &[(refusal_close, None)])],
                None,
            ));
            let branches = HAND_IN_EXCHANGES
                .iter()
                .find(|&&(handed, _)| handed == event)
                .map(|&(_, branches)| branches)
                .expect("every hand-in runs an exchange");
            let mut chain = Vec::new();
            for &(class, row) in branches {
                let target = if PICKED_EXCHANGES.contains(&row) {
                    let Some(exchange_row) = exchange_rows.get(&row).cloned() else {
                        report.find(
                            Severity::Warning,
                            Path::new(FILE),
                            0,
                            None,
                            format!(
                                "KOP-354: NPC {npc}'s hand-in for event room {event} leaves out exchange {row}: the export has no such row"
                            ),
                        );
                        continue;
                    };
                    let rewards: Vec<(i32, i32)> = exchange_row
                        .outputs
                        .iter()
                        .copied()
                        .filter(|&(item, count)| item > 0 && count > 0)
                        .collect();
                    let pick = next_id;
                    next_id += 1;
                    let mut choices = Vec::new();
                    for reward in rewards {
                        let mut outputs = [(0, 0); 5];
                        outputs[0] = reward;
                        let single = Exchange {
                            flag: 0,
                            inputs: exchange_row.inputs,
                            outputs,
                        };
                        let mut given = exchanges::events(row, &single).0.remove(0);
                        given.id = u32::try_from(next_id).expect("authored ids fit");
                        choices.push((format!("ko.item.{}.name", reward.0), next_id));
                        next_id += 1;
                        events.push(Value::try_from(given)?);
                    }
                    let listed = choices
                        .into_iter()
                        .map(|(label, event)| {
                            Value::Table(table([("label", label.into()), ("event", event.into())]))
                        })
                        .collect();
                    let menu = table([
                        ("op", "menu".into()),
                        ("style", "menu".into()),
                        ("text", format!("ko.quest_talk.{offer}").into()),
                        ("choices", Value::Array(listed)),
                    ]);
                    events.push(event_value(pick, Vec::new(), vec![menu], None));
                    pick
                } else {
                    if exchange_rows.get(&row).cloned().is_none() {
                        report.find(
                            Severity::Warning,
                            Path::new(FILE),
                            0,
                            None,
                            format!(
                                "KOP-354: NPC {npc}'s hand-in for event room {event} leaves out exchange {row}: the export has no such row"
                            ),
                        );
                        continue;
                    }
                    runs.push(i64::from(row));
                    i64::from(exchanges::exchange_event(row).expect("a stock row"))
                };
                chain.push((class, target));
            }
            // The exchange: a class's branch in turn, each running its exchange or pick, the next its `else`.
            let mut branch_id = exchange;
            for (index, &(class, target)) in chain.iter().enumerate() {
                let last = index + 1 == chain.len();
                let otherwise = (!last).then_some(next_id);
                let when = class
                    .map(|class| {
                        let ids: Vec<Value> = crate::profile::items::class_ids(class)
                            .into_iter()
                            .map(|id| Value::Integer(i64::from(id)))
                            .collect();
                        vec![table([("op", "class".into()), ("in", Value::Array(ids))])]
                    })
                    .unwrap_or_default();
                events.push(event_value(
                    branch_id,
                    when,
                    vec![table([("op", "run".into()), ("event", target.into())])],
                    otherwise,
                ));
                if let Some(next) = otherwise {
                    branch_id = next;
                    next_id += 1;
                }
            }
        }
        if !runs.is_empty() {
            dialogue.insert(
                "exchanges".into(),
                Value::Array(runs.into_iter().map(Value::Integer).collect()),
            );
        }
        dialogue.insert("events".into(), Value::Array(events));
        dialogues.push(Value::Table(dialogue));
    }
    Ok(dialogues)
}

/// KOP-354 (Q-2665, Q-2667): each captain's dialogue: its events into the global event set, and its template's talk
/// (`talk`, `talk_arg`) on its `npc_combat` row. A captain whose template has no row is left out with a warning.
pub(crate) fn write_dialogues(
    dialogues: Vec<Value>,
    package: &mut Package,
    report: &mut ServerReport,
) -> FormatResult<()> {
    if dialogues.is_empty() {
        return Ok(());
    }
    let mut rows = package_rows(package, "npc_combat")?;
    let mut events = Vec::new();
    for dialogue in dialogues {
        let template = dialogue["template"].as_integer().unwrap_or_default();
        let Some(row) = rows
            .iter_mut()
            .find(|row| row.get("id").and_then(Value::as_integer) == Some(template))
        else {
            report.find(
                Severity::Warning,
                Path::new(FILE),
                0,
                None,
                format!("KOP-354: template {template}'s dialogue is left out: it has no npc_combat row"),
            );
            continue;
        };
        row.insert("talk".into(), dialogue["talk"].clone());
        row.insert("talk_arg".into(), dialogue["talk_arg"].clone());
        for event in dialogue["events"].as_array().into_iter().flatten() {
            events.push(event.clone().try_into::<cs_formats::events::Event>()?);
        }
    }
    super::quests::add_events(package, events)?;
    package.replace(crate::asset::ValidatedAsset::toml(
        "tables/npc_combat.toml",
        cs_pack_core::AssetKind::Table,
        cs_pack_core::Role::Server,
        &Table::from_iter([("row".into(), rows.into())]),
    )?)
}

/// A waiting event as a table: its id, conditions (`when`), actions and `else`.
pub(super) fn event_value(id: i64, when: Vec<Table>, actions: Vec<Table>, otherwise: Option<i64>) -> Value {
    let mut event = table([("id", id.into())]);
    if !when.is_empty() {
        event.insert(
            "when".into(),
            Value::Array(when.into_iter().map(Value::Table).collect()),
        );
    }
    event.insert(
        "do".into(),
        Value::Array(actions.into_iter().map(Value::Table).collect()),
    );
    if let Some(otherwise) = otherwise {
        event.insert("else".into(), otherwise.into());
    }
    Value::Table(event)
}

/// A `menu` of style `menu`: a `ko.quest_talk` text and its choices, each a `ko.quest_menu` label and the event it runs.
pub(super) fn menu(text: u32, choices: &[(u32, Option<i64>)]) -> Table {
    let listed = choices
        .iter()
        .map(|&(label, event)| {
            let mut choice = table([("label", format!("ko.quest_menu.{label}").into())]);
            if let Some(event) = event {
                choice.insert("event".into(), event.into());
            }
            Value::Table(choice)
        })
        .collect();
    table([
        ("op", "menu".into()),
        ("style", "menu".into()),
        ("text", format!("ko.quest_talk.{text}").into()),
        ("choices", Value::Array(listed)),
    ])
}

/// KOP-351 (Q-2659): the bridges' stages, each respawn point mirrored as spawns are, at the ground's height.
fn stages(heights: &[f32]) -> Value {
    Value::Array(
        STAGES
            .iter()
            .enumerate()
            .map(|(index, &(nation, count, opens, after, [x, z]))| {
                let y = heights.get(index).copied().unwrap_or(0.0);
                let position =
                    [f64::from(x), f64::from(y), -f64::from(z)].map(|axis| Value::Float(axis + 0.0));
                let team_kills = Table::from_iter([
                    ("nation".to_owned(), Value::Integer(nation)),
                    ("count".to_owned(), Value::Integer(count)),
                ]);
                let respawn = Table::from_iter([
                    ("nation".to_owned(), Value::Integer(nation)),
                    ("position".to_owned(), Value::Array(position.to_vec())),
                    ("spread".to_owned(), Value::Float(STAGE_SPREAD)),
                ]);
                Value::Table(Table::from_iter([
                    ("team_kills".to_owned(), Value::Table(team_kills)),
                    ("after".to_owned(), Value::Integer(after)),
                    ("opens".to_owned(), Value::Integer(opens)),
                    ("respawn".to_owned(), Value::Table(respawn)),
                ]))
            })
            .collect(),
    )
}

#[cfg(test)]
mod tests {
    /// The pinned engine declares the events with their stages (`opens` included), their schedule and the damage
    /// check's zones, which are written.
    #[test]
    fn kop_346_the_pinned_schema_declares_what_is_written() {
        let schema = cs_profile::engine::profile_schema().unwrap();
        for key in [
            super::ROOM_EVENTS,
            "room_events.schedule",
            "check.damage_skip_zones",
        ] {
            assert!(
                schema.entry(key).is_some(),
                "{key} is not declared: hold it instead of writing it"
            );
        }
        let event = toml::from_str::<toml::Table>(
            r#"id = 2
name = "ko.text.1"
zone = 870
style = "teams"
nations = [1, 2]
brackets = [[70, 83]]
decide = ["boss"]
stages = [{ after = 1200, opens = 1 }]"#,
        )
        .unwrap();
        let events = schema.entry(super::ROOM_EVENTS).unwrap();
        assert!(
            events
                .ty
                .from_toml(&toml::Value::Array(vec![toml::Value::Table(event)]))
                .is_ok()
        );
    }

    /// MAP-901 (Q-2679): the panel's composed lines from synthetic client texts; a line one of whose texts is missing
    /// is empty, and the program's lines start as their fallbacks.
    #[test]
    fn map_901_the_panel_lines_are_composed_from_client_texts() {
        let mut entries: std::collections::BTreeMap<String, String> = [
            (7443, "Wanted"),
            (7445, " people"),
            (7446, " s"),
            (7452, "A %d - B %d"),
        ]
        .into_iter()
        .map(|(id, text)| (format!("ko.text.{id}"), text.to_owned()))
        .collect();
        super::panel_strings(&mut entries);
        fn line(entries: &std::collections::BTreeMap<String, String>, key: &str) -> String {
            entries[&format!("ko.room_event.{key}")].clone()
        }
        assert_eq!(
            line(&entries, "sign_up"),
            "Wanted.. {joined} people / {seconds} s"
        );
        assert_eq!(line(&entries, "playing"), "A {first} - B {second}");
        assert_eq!(line(&entries, "clock"), "{hh}:{mm}:{ss}");
        assert_eq!(line(&entries, "winner"), "{winner}");
        assert_eq!(line(&entries, "result_time"), "", "text 7449 is missing");
        assert_eq!(line(&entries, "victory.2"), "Nation 2 wins.");
        entries.insert("ko.text.7449".into(), "Ended".into());
        entries.insert("ko.text.7452".into(), "A %d".into());
        super::panel_strings(&mut entries);
        assert_eq!(line(&entries, "result_time"), "Ended   {seconds} s");
        assert_eq!(line(&entries, "playing"), "", "text 7452 needs two counts");
    }

    /// MAP-901 (WKC-150, Q-2679): one panel per style written, with the squad's two titles and each result's two rows.
    #[test]
    fn map_901_each_written_style_gets_its_panel() {
        let event = |style: &str| toml::Value::Table(super::table([("style", style.into())]));
        let panels = super::panel_texts(&[event("squad"), event("squad")]);
        assert_eq!(
            toml::Value::Table(panels).to_string(),
            r#"{ squad = { result = ["ko.room_event.completed", "ko.room_event.result_time"], result_title = "ko.text.7448", sign_up = "ko.room_event.sign_up", title = "ko.text.7444" } }"#
        );
        let panels = super::panel_texts(&[event("teams")]);
        assert_eq!(
            panels["teams"]["winners"].to_string(),
            r#"{ 1 = "ko.room_event.victory.1", 2 = "ko.room_event.victory.2" }"#
        );
        assert_eq!(
            panels["teams"]["playing"].to_string(),
            r#"["ko.room_event.playing", "ko.room_event.clock"]"#
        );
        assert!(super::panel_texts(&[]).is_empty());
    }

    /// MAP-902 (WKC-152): the written events' result pictures wait as loading variants of the event loading window:
    /// event 1's by the winning nation, a squad event's by won and lost. A pair the package lacks is left out, and
    /// event 2 gets none.
    #[test]
    fn map_902_the_result_pictures_wait_as_loading_variants() {
        let events: Vec<toml::Value> = [(1, "teams"), (2, "teams"), (3, "squad"), (4, "squad")]
            .into_iter()
            .map(|(id, style)| toml::Value::Table(super::table([("id", id.into()), ("style", style.into())])))
            .collect();
        let textures = crate::profile::front::WAR_LOADING_TEXTURES;
        let lost = textures[2].replace(".dxt", ".ktx2");
        let variants = super::loading_variants(&events, |id| id != lost).unwrap();
        let shown: Vec<String> = variants
            .iter()
            .map(|variant| {
                let mut variant = variant.as_table().unwrap().clone();
                let pictures = variant.remove("pictures").unwrap();
                let pictures = pictures.as_table().unwrap();
                assert_eq!(pictures.len(), 2);
                let first = pictures["img_loading0"].as_str().unwrap().to_owned();
                let index = textures
                    .iter()
                    .position(|texture| texture.replace(".dxt", ".ktx2") == first)
                    .unwrap();
                assert_eq!(
                    pictures["img_loading1"].as_str(),
                    Some(textures[index + 1].replace(".dxt", ".ktx2").as_str())
                );
                format!("{} {index}", toml::Value::Table(variant))
            })
            .collect();
        assert_eq!(
            shown,
            [
                r#"{ room_event = 1, window = "loading_event", winner = 1 } 6"#,
                r#"{ room_event = 1, window = "loading_event", winner = 2 } 4"#,
                r#"{ room_event = 3, when = "room_won", window = "loading_event" } 0"#,
                r#"{ room_event = 4, when = "room_won", window = "loading_event" } 0"#,
            ]
        );
    }

    /// KOP-347: the pinned engine has no event room reward rule, so it waits among the report's waiting rules and is
    /// not written. A pin that registers it runs the rule's tests.
    #[test]
    fn kop_347_the_reward_rule_is_written() {
        assert!(cs_profile::rules::engine_rule("room_event_reward").is_some());
        let rule = crate::profile::rules::all()
            .find(|rule| rule.name == "room_event_reward")
            .unwrap();
        assert!(
            rule.registered(),
            "the pinned engine registers it, so it is written"
        );
    }
}
