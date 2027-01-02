//! KOP-355, KOP-356, MAP-904 (Q-2680): the contest for the way into a zone (WAR-150): its definition and schedule, its
//! monument's spawn, the gate's and the keeper's dialogues, and the monument and gate a source lacks.
//!
//! The contest is written when the server data has zones 71 and 31 and the client converts zone 31's map. The pinned
//! engine declares none of its keys yet, so each waits with its value in the report's waiting profile keys
//! (`profile.keys_waiting`), as the event rooms do.

use std::{
    collections::{BTreeMap, BTreeSet},
    path::Path,
};

use ko_formats::server_export::{Cell, Row, ServerExport, Severity, Storage};
use toml::{Table, Value};

use super::{
    ServerReport,
    exchanges::{self, Exchange},
    room_events::{event_value, menu, table},
    templates::NPC_TEMPLATE_OFFSET,
    zones::{HeadingDoc, SpawnAreaDoc, SpawnDoc, ZoneNumbering, ZoneWarning, ZonesOutput, ZonesReport},
};
use crate::{plugin::FormatResult, profile::skill_tables::package_rows, writer::Package};

/// The file the contest's keys belong in (WAR-150).
const FILE: &str = "profile/war.toml";

/// KOP-355: the stock zone of the monument's field, and of the prize zone it opens.
pub(super) const FIELD: u16 = 71;
pub(super) const PRIZE: u16 = 31;

/// MAP-904: the stock NPCs of the monument and the gate; KOP-356: the keeper in the prize zone.
pub(super) const MONUMENT_NPC: u32 = 601;
const GATE_NPC: u32 = 602;
const KEEPER_NPC: u32 = 16095;

/// MAP-904: what a source without the monument is given: the NPC, its stock place and its respawn seconds.
const SUPPLIED: [(u32, [i32; 2], f32); 2] =
    [(MONUMENT_NPC, [1013, 993], 600.0), (GATE_NPC, [1027, 1019], 60.0)];

/// KOP-355: where each nation arrives in the prize zone, in stock metres.
pub(super) const ARRIVALS: [(i64, [i32; 2]); 2] = [(1, [78, 730]), (2, [245, 950])];

/// KOP-356: where the keeper moves a party, in stock metres.
pub(super) const CHAMBER: [i32; 2] = [940, 186];

/// KOP-355: the contest's number, and the keys of WAR-150 that don't depend on the zones.
const ID: i64 = 1;
const KEYS: &str = r#"name = "ko.text.12300"
assault_seconds = 1800
open_seconds = 7200
exclusive_seconds = 3600
back = []
timer = { slot = 0, waiting = 2, assault = 4, open = 3, inside = 1 }"#;

/// KOP-355: the scheduled starts, every day, and the minutes before each that it is announced.
const HOURS: [u8; 6] = [1, 5, 9, 13, 17, 21];
const WARN_MINUTES: i64 = 10;

/// KOP-355: the notices (WAR-155), in the converter's own words around `{contest}` and `{nation}`.
pub(crate) const NOTICES: [(&str, &str); 6] = [
    ("upcoming", "{contest} begins in {minutes} minutes."),
    ("assault", "{contest} has begun: the monument can be broken."),
    (
        "won",
        "{contest}: {nation} broke the monument and may pass the gate.",
    ),
    ("shared", "{contest}: the gate is now open to both nations."),
    ("no_winner", "{contest} is over: the monument still stands."),
    ("ended", "{contest} is over: the gate is closed."),
];

/// The string ID of a notice.
pub(crate) fn notice_id(kind: &str) -> String {
    format!("ko.contest.{ID}.{kind}")
}

/// KOP-356: the items the keeper's crystal is made of, each with the text shown when it is missing.
const FRAGMENTS: [(i64, u32); 4] = [
    (389_160_000, 4433),
    (389_161_000, 4434),
    (389_162_000, 4435),
    (389_163_000, 4436),
];
/// KOP-356: the crystal.
const CRYSTAL: i64 = 389_190_000;
/// KOP-356: the items the chamber takes, the crystal first, each with the text shown when it is missing.
const KEYS_TAKEN: [(i64, u32); 4] = [
    (CRYSTAL, 4437),
    (389_164_000, 4438),
    (389_165_000, 4439),
    (389_166_000, 4440),
];
/// KOP-356: the exchange that makes the crystal.
pub(super) const CRYSTAL_EXCHANGE: i32 = 478;

/// The first event id of the contest's dialogues, apart from the converter's other authored events.
const FIRST_EVENT: i64 = 4_000_002_000;

/// MAP-904 (Q-2691): the name of a supplied template of the monument or the gate: the contest's.
pub(super) fn supplied_name(npc: u32) -> Option<&'static str> {
    SUPPLIED_TEMPLATES
        .iter()
        .any(|&(supplied, _)| supplied == npc)
        .then_some("ko.text.12300")
}

/// MAP-904: the templates a source with zones 71 and 31 may lack, as `K_NPC` columns: look (`sPid`), type, level, hp
/// and defence (`sAc`). The monument's are MAP-904's; the types, and the gate's level and hp, are those of the stock
/// rows that have them.
const SUPPLIED_TEMPLATES: [(u32, [(&str, i32); 5]); 2] = [
    (
        MONUMENT_NPC,
        [
            ("sPid", 30020),
            ("byType", 155),
            ("sLevel", 100),
            ("iHpPoint", 700_000),
            ("sAc", 15_000),
        ],
    ),
    (
        GATE_NPC,
        [
            ("sPid", 30100),
            ("byType", 150),
            ("sLevel", 80),
            ("iHpPoint", 10_000),
            ("sAc", 0),
        ],
    ),
];

/// MAP-904: a `K_NPC` row for each of the monument and the gate that a source with zones 71 and 31 lacks, every other
/// column zero or empty, so the templates convert as any other; each is reported.
pub(crate) fn supply_templates(export: &mut ServerExport, report: &mut ServerReport) {
    let zones: BTreeSet<i32> = export
        .tables
        .get("ZONE_INFO")
        .map(|table| {
            table
                .rows
                .iter()
                .filter_map(|row| match table.cell(row, "ZoneNo") {
                    Some(Cell::Integer(zone)) => Some(*zone),
                    _ => None,
                })
                .collect()
        })
        .unwrap_or_default();
    if !zones.contains(&i32::from(FIELD)) || !zones.contains(&i32::from(PRIZE)) {
        return;
    }
    let Some(table) = export.tables.get_mut("K_NPC") else {
        return;
    };
    for (npc, values) in SUPPLIED_TEMPLATES {
        let npc = i32::try_from(npc).expect("a small number");
        if table
            .rows
            .iter()
            .any(|row| table.cell(row, "sSid") == Some(&Cell::Integer(npc)))
        {
            continue;
        }
        let cells = table
            .columns
            .iter()
            .map(|column| {
                let value = match column.name.as_ref() {
                    "sSid" => Some(npc),
                    "sSize" | "sBulk" => Some(100),
                    // Whole seconds, as the stock rows have them: 0 is refused.
                    "sAttackDelay" | "sStandtime" => Some(1000),
                    name => values
                        .iter()
                        .find(|(key, _)| *key == name)
                        .map(|&(_, value)| value),
                };
                match column.storage {
                    Storage::Text => Cell::Text(String::new()),
                    Storage::Float64 => Cell::Real(f64::from(value.unwrap_or(0))),
                    _ => Cell::Integer(value.unwrap_or(0)),
                }
            })
            .collect();
        table.rows.push(Row { line: 0, cells });
        report.find(
            Severity::Warning,
            &table.file.clone(),
            0,
            Some("sSid"),
            format!("MAP-904: template of NPC {npc} supplied: the source has zones {FIELD} and {PRIZE} but no such row"),
        );
    }
}

/// MAP-904: in the field converted from zone 71, the monument and the gate at their stock places when the source
/// places no monument there and zone 31 converts too; each supplied row is reported.
pub(super) fn supply_spawns(
    stock_to_converted: &BTreeMap<u16, u16>,
    kept_templates: &BTreeSet<u32>,
    spawns_by_zone: &mut BTreeMap<u16, Vec<SpawnDoc>>,
    report: &mut ZonesReport,
) {
    let (Some(&field), Some(_)) = (stock_to_converted.get(&FIELD), stock_to_converted.get(&PRIZE)) else {
        return;
    };
    let spawns = spawns_by_zone.entry(field).or_default();
    if spawns
        .iter()
        .any(|spawn| spawn.template == MONUMENT_NPC + NPC_TEMPLATE_OFFSET)
    {
        return;
    }
    for (npc, [x, z], respawn) in SUPPLIED {
        let template = npc + NPC_TEMPLATE_OFFSET;
        let placed = spawns.iter().any(|spawn| spawn.template == template);
        if placed || !kept_templates.contains(&template) {
            if !placed {
                report.warnings.push(ZoneWarning {
                    cs_zone: Some(field),
                    file: format!("zones/{field}.cszsrv"),
                    reason: format!("MAP-904: NPC {npc} is not supplied: the source has no such template"),
                });
            }
            continue;
        }
        let (x, z) = (x as f32, z as f32);
        spawns.push(SpawnDoc {
            template,
            id_index: None,
            position: None,
            count: 1,
            heading: HeadingDoc::Radians(std::f32::consts::PI),
            respawn: Some(respawn),
            movement: "stand",
            path: Vec::new(),
            respawn_mode: "always",
            placement: Some("first"),
            confine: None,
            zone_object: None,
            room: 0,
            area: Some(SpawnAreaDoc {
                rect: [x, -z, x + 1.0, -z + 1.0],
            }),
            marks: BTreeMap::new(),
            war: None,
            objective: None,
            talk_arg: None,
            surface: None,
            places: Vec::new(),
            line: None,
        });
        report.warnings.push(ZoneWarning {
            cs_zone: Some(field),
            file: format!("zones/{field}.cszsrv"),
            reason: format!(
                "MAP-904: NPC {npc} supplied at stock ({}, {}): the source places no monument in zone {FIELD}",
                x as i32, z as i32
            ),
        });
    }
}

/// KOP-355, KOP-356: the contest, its schedule, its monument's spawn and the dialogues, as waiting profile keys, and
/// its notices into `strings`; left out, with a warning, when zone 71 or 31 doesn't convert or the field has no
/// single monument. `crystal_exchange` is the export's row of exchange 478, if it has one.
pub(crate) fn write(
    numbering: &ZoneNumbering,
    zones: &ZonesOutput,
    crystal_exchange: Option<&Exchange>,
    strings: &mut BTreeMap<String, String>,
    package: &Package,
    report: &mut ServerReport,
) -> FormatResult<()> {
    let converted = |stock: u16| {
        numbering
            .resolve_converted(stock)
            .filter(|zone| zones.zone_servers.contains_key(zone))
    };
    let warn = |report: &mut ServerReport, reason: String| {
        report.find(Severity::Warning, Path::new(FILE), 0, None, reason);
    };
    let (Some(field), Some(prize)) = (converted(FIELD), converted(PRIZE)) else {
        // A source with neither zone has no contest to miss.
        if converted(FIELD).is_some() || converted(PRIZE).is_some() {
            warn(
                report,
                format!("KOP-355: contest {ID} is left out: zones {FIELD} and {PRIZE} don't both convert"),
            );
        }
        return Ok(());
    };
    let monument = MONUMENT_NPC + NPC_TEMPLATE_OFFSET;
    let monuments: Vec<u16> = zones.zone_servers[&field]
        .spawns
        .iter()
        .filter(|spawn| spawn.template == monument)
        .map(|spawn| spawn.count)
        .collect();
    if monuments != [1] {
        warn(
            report,
            format!(
                "WAR-150: contest {ID} is left out: zone {FIELD} has {} spawns of NPC {MONUMENT_NPC}, not one of count 1",
                monuments.len()
            ),
        );
        return Ok(());
    }
    let mut contest = Table::from_iter([("id".to_owned(), Value::Integer(ID))]);
    contest.extend(toml::from_str::<Table>(KEYS)?);
    contest.insert("field".into(), i64::from(field).into());
    contest.insert("prize".into(), i64::from(prize).into());
    let arrivals = ARRIVALS
        .iter()
        .enumerate()
        .map(|(index, &(nation, [x, z]))| {
            let y = zones.contest_heights.get(index).copied().unwrap_or(0.0);
            Value::Table(table([
                ("nation", nation.into()),
                ("position", position(x, y, z)),
            ]))
        })
        .collect();
    contest.insert("arrivals".into(), Value::Array(arrivals));
    let mut notices = Table::new();
    for (kind, text) in NOTICES {
        let id = notice_id(kind);
        strings.insert(id.clone(), text.into());
        notices.insert(kind.into(), id.into());
    }
    contest.insert("notices".into(), Value::Table(notices));
    let schedule = HOURS
        .iter()
        .map(|hour| {
            Value::Table(table([
                ("weekdays", Value::Array((1..=7).map(Value::Integer).collect())),
                ("start", format!("{hour:02}:00").into()),
                ("warn", Value::Array(vec![WARN_MINUTES.into()])),
            ]))
        })
        .collect();
    report
        .values_waiting
        .insert("contest".into(), Value::Array(vec![Value::Table(contest)]));
    report
        .values_waiting
        .insert(format!("war.contest.{ID}"), Value::Array(schedule));
    report.values_waiting.insert(
        "spawn.contest".into(),
        Value::Array(vec![Value::Table(table([
            ("zone", i64::from(field).into()),
            ("template", i64::from(monument).into()),
            ("contest", ID.into()),
        ]))]),
    );
    let chamber_y = zones.contest_heights.get(ARRIVALS.len()).copied().unwrap_or(0.0);
    let dialogues = dialogues(zones, field, prize, crystal_exchange, chamber_y, package, report)?;
    if !dialogues.is_empty() {
        report
            .values_waiting
            .insert("contest_dialogue".into(), Value::Array(dialogues));
    }
    Ok(())
}

/// A stock point `(x, z)` at height `y`, mirrored as spawns are.
fn position(x: i32, y: f32, z: i32) -> Value {
    Value::Array(
        [f64::from(x), f64::from(y), -f64::from(z)]
            .map(|axis| Value::Float(axis + 0.0))
            .to_vec(),
    )
}

/// An event that says `text` and closes.
fn say(id: i64, text: u32) -> Value {
    event_value(
        id,
        Vec::new(),
        vec![table([
            ("op", "say".into()),
            ("text", format!("ko.quest_talk.{text}").into()),
        ])],
        None,
    )
}

/// A chain of item checks, each with the text shown when its item is missing, the last running `then`; its first
/// event is `first`, and `next_id` moves past every other id it takes.
fn item_checks(first: i64, items: &[(i64, u32)], then: Vec<Table>, next_id: &mut i64) -> Vec<Value> {
    let mut events = Vec::new();
    let mut id = first;
    for (index, &(item, missing)) in items.iter().enumerate() {
        let refused = *next_id;
        *next_id += 1;
        let (actions, next) = if index + 1 == items.len() {
            (then.clone(), None)
        } else {
            let next = *next_id;
            *next_id += 1;
            (
                vec![table([("op", "run".into()), ("event", next.into())])],
                Some(next),
            )
        };
        let holds = table([("op", "item".into()), ("item", item.into()), ("min", 1.into())]);
        events.push(event_value(id, vec![holds], actions, Some(refused)));
        events.push(say(refused, missing));
        if let Some(next) = next {
            id = next;
        }
    }
    events
}

/// One `take_item` of each of `items`.
fn takes(items: &[(i64, u32)]) -> Vec<Table> {
    items
        .iter()
        .map(|&(item, _)| table([("op", "take_item".into()), ("item", item.into())]))
        .collect()
}

/// KOP-356: the gate's dialogue in the field and the keeper's in the prize zone, each as events in its zone, as the
/// event captains' are (KOP-354); an NPC no zone spawns is left out with a warning.
fn dialogues(
    zones: &ZonesOutput,
    field: u16,
    prize: u16,
    exchange: Option<&Exchange>,
    chamber_y: f32,
    package: &Package,
    report: &mut ServerReport,
) -> FormatResult<Vec<Value>> {
    let talks: Vec<Table> = package_rows(package, "npc_combat")?;
    let talk = |template: u32| {
        let quests = talks.iter().any(|row| {
            row.get("id").and_then(Value::as_integer) == Some(i64::from(template))
                && row.get("talk").and_then(Value::as_str) == Some("quests")
        });
        if quests { "quests" } else { "event" }
    };
    let spawned = |zone: u16, template: u32| {
        zones
            .zone_servers
            .get(&zone)
            .is_some_and(|server| server.spawns.iter().any(|spawn| spawn.template == template))
    };
    let mut next_id = FIRST_EVENT;
    let mut dialogues = Vec::new();

    // The gate: "enter" moves a character that may enter now into the prize zone, and tells any other why not.
    let gate = GATE_NPC + NPC_TEMPLATE_OFFSET;
    if spawned(field, gate) {
        let (opening, enter, refused) = (next_id, next_id + 1, next_id + 2);
        next_id += 3;
        let events = vec![
            event_value(
                opening,
                Vec::new(),
                vec![menu(4470, &[(4200, Some(enter)), (4199, None)])],
                None,
            ),
            event_value(
                enter,
                vec![table([("op", "contest_entry".into()), ("contest", ID.into())])],
                vec![table([("op", "contest_enter".into()), ("contest", ID.into())])],
                Some(refused),
            ),
            event_value(refused, Vec::new(), vec![menu(4471, &[(10, None)])], None),
        ];
        dialogues.push(dialogue(gate, field, talk(gate), opening, events, None));
    } else {
        report.find(
            Severity::Warning,
            Path::new(FILE),
            0,
            None,
            format!("KOP-356: NPC {GATE_NPC}'s dialogue is left out: zone {FIELD} doesn't spawn it"),
        );
    }

    // The keeper: the crystal from the four fragments, and the chamber for a party that brings the crystal and three keys.
    let keeper = KEEPER_NPC + NPC_TEMPLATE_OFFSET;
    if spawned(prize, keeper) {
        let (opening, crystal, chamber, make, go_in) =
            (next_id, next_id + 1, next_id + 2, next_id + 3, next_id + 4);
        next_id += 5;
        let mut events = vec![
            event_value(
                opening,
                Vec::new(),
                vec![menu(4431, &[(4004, Some(crystal)), (4188, Some(chamber))])],
                None,
            ),
            event_value(
                crystal,
                Vec::new(),
                vec![menu(4432, &[(4004, Some(make)), (4005, None)])],
                None,
            ),
            event_value(
                chamber,
                Vec::new(),
                vec![menu(4441, &[(4188, Some(go_in)), (4005, None)])],
                None,
            ),
        ];
        // The exchange when the export has its row; else an event of the converter's that does the same.
        let (made, runs) = match exchange {
            Some(_) => (
                vec![table([
                    ("op", "run".into()),
                    (
                        "event",
                        i64::from(exchanges::exchange_event(CRYSTAL_EXCHANGE).expect("a stock row")).into(),
                    ),
                ])],
                Some(i64::from(CRYSTAL_EXCHANGE)),
            ),
            None => {
                report.find(
                    Severity::Warning,
                    Path::new(FILE),
                    0,
                    None,
                    format!(
                        "KOP-356: the export has no exchange {CRYSTAL_EXCHANGE}; NPC {KEEPER_NPC} takes the four items and gives item {CRYSTAL} itself"
                    ),
                );
                let mut actions = takes(&FRAGMENTS);
                actions.push(table([("op", "give_item".into()), ("item", CRYSTAL.into())]));
                (actions, None)
            }
        };
        events.extend(item_checks(make, &FRAGMENTS, made, &mut next_id));
        let mut moved = takes(&KEYS_TAKEN);
        moved.push(table([
            ("op", "teleport".into()),
            ("zone", i64::from(prize).into()),
            ("position", position(CHAMBER[0], chamber_y, CHAMBER[1])),
            ("for", "party".into()),
            ("for_zones", Value::Array(vec![i64::from(prize).into()])),
        ]));
        events.extend(item_checks(go_in, &KEYS_TAKEN, moved, &mut next_id));
        // Q-2680: the data closes no way into the chamber; the keeper's way is the one the dialogue offers.
        report.find(
            Severity::Warning,
            Path::new(FILE),
            0,
            None,
            format!(
                "KOP-356: the chamber at stock ({}, {}) in zone {PRIZE} can also be walked into: neither the server map nor the client's walls close it",
                CHAMBER[0], CHAMBER[1]
            ),
        );
        dialogues.push(dialogue(keeper, prize, talk(keeper), opening, events, runs));
    } else {
        report.find(
            Severity::Warning,
            Path::new(FILE),
            0,
            None,
            format!("KOP-356: NPC {KEEPER_NPC}'s dialogue is left out: zone {PRIZE} doesn't spawn it"),
        );
    }
    Ok(dialogues)
}

/// One NPC's dialogue: its template, zone, talk, first event and events, and the exchange it runs.
fn dialogue(
    template: u32,
    zone: u16,
    talk: &str,
    first: i64,
    events: Vec<Value>,
    exchange: Option<i64>,
) -> Value {
    let mut dialogue = table([
        ("template", i64::from(template).into()),
        ("zone", i64::from(zone).into()),
        ("talk", talk.into()),
        ("talk_arg", first.into()),
    ]);
    if let Some(exchange) = exchange {
        dialogue.insert("exchanges".into(), Value::Array(vec![exchange.into()]));
    }
    dialogue.insert("events".into(), Value::Array(events));
    Value::Table(dialogue)
}
