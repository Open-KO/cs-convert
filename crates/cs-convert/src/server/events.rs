//! MAP-552 stock event sets.

use std::{
    collections::{BTreeMap, BTreeSet},
    path::Path,
};

use cs_formats::events::{Event, EventSet, FORMAT_VERSION};
use cs_pack_core::{AssetKind, Role};
use ko_formats::{
    server_maps::evt::{Evt, EvtStatement},
    tbl::{Cell, Table},
};
use serde::Serialize;
use toml::{Table as Fields, Value};

use crate::{asset::Asset, plugin::FormatResult};

pub(super) fn asset(id: &str, events: Vec<Event>) -> FormatResult<Asset> {
    Ok(Asset {
        id: id.parse()?,
        kind: AssetKind::Events,
        role: Role::Server,
        bytes: EventSet {
            format: FORMAT_VERSION,
            events,
        }
        .to_toml()?
        .into_bytes(),
    })
}

#[derive(Default)]
pub(crate) struct Dialogue {
    pub(super) strings: BTreeMap<String, String>,
    portraits: BTreeMap<i32, i32>,
    sounds: BTreeMap<i64, i64>,
}

impl Dialogue {
    pub(super) fn portrait(&self, talk: i64) -> Option<i32> {
        self.portraits.get(&i32::try_from(talk).ok()?).copied()
    }

    /// MAP-545 (Q-1154): column 4 of a `Quest_Talk` row, the sound its pop-up plays; 0 for none.
    pub(super) fn sound(&self, talk: i64) -> i64 {
        self.sounds.get(&talk).copied().unwrap_or_default()
    }

    #[cfg(test)]
    pub(super) fn set_sound(&mut self, talk: i64, sound: i64) {
        self.sounds.insert(talk, sound);
    }

    pub(super) fn load(index: &crate::index::ClientIndex) -> FormatResult<Self> {
        let mut dialogue = Self::default();
        for (name, prefix) in [("Quest_Talk", "talk"), ("Quest_Menu", "menu")] {
            let file = format!("data/{name}_us.tbl");
            let input = match index.open(&file) {
                Ok(input) => input,
                Err(error) if error.kind() == std::io::ErrorKind::NotFound => continue,
                Err(error) => return Err(error.into()),
            };
            for row in Table::read(input)?.rows.into_values() {
                let [Cell::U32(id), text, rest @ ..] = row.as_slice() else {
                    continue;
                };
                let Some(bytes) = text.string_bytes() else {
                    continue;
                };
                let text = ko_formats::text::decode_windows1252(bytes);
                dialogue
                    .strings
                    .insert(format!("ko.quest_{prefix}.{id}"), rewrite(&text));
                if prefix == "talk"
                    && let Some(Cell::U32(portrait)) = rest.first()
                    && let (Ok(id), Ok(portrait)) = (i32::try_from(*id), i32::try_from(*portrait))
                {
                    dialogue.portraits.insert(id, portrait);
                }
                if prefix == "talk" {
                    let sound = super::quests::number(&row, 4);
                    if sound > 0 {
                        dialogue.sounds.insert(i64::from(*id), sound);
                    }
                }
            }
        }
        Ok(dialogue)
    }
}

/// KOP-020 (Q-1219): literal braces are doubled before the placeholders are added, so a stray brace shows as text.
pub(super) fn rewrite(text: &str) -> String {
    crate::strings::escape_braces(&crate::strings::rewrite_markup(
        &text.replace(['|', '\n'], "<br>"),
    ))
    .replace("<selfname>", "{self}")
    .replace("<topclanname>", "{top_clan}")
}

fn op<const N: usize>(name: &str, fields: [(&str, Value); N]) -> Fields {
    let mut output = Fields::from_iter(fields.map(|(key, value)| (key.into(), value)));
    output.insert("op".into(), name.into());
    output
}

fn condition(statement: &EvtStatement) -> Option<Fields> {
    let arg = |i| statement.arg_i32(i);
    let value = |i| Value::from(arg(i));
    let in_range = |i, max| (0..=max).contains(&arg(i));
    Some(match statement.verb.as_str() {
        "CHECK_UNDER_WEIGHT" if arg(0) >= 0 => op("weight", [("free_max", value(0))]),
        "CHECK_OVER_WEIGHT" if arg(0) >= -1 => op("weight", [("free_min", (i64::from(arg(0)) + 1).into())]),
        "CHECK_SKILL_POINT" if (5..=8).contains(&arg(0)) && in_range(1, arg(2)) && in_range(2, 65535) => op(
            "skill_points",
            [("page", value(0)), ("min", value(1)), ("max", value(2))],
        ),
        "CHECK_EXIST_ITEM" if arg(0) > 0 => op("item", [("item", value(0)), ("min", arg(1).max(1).into())]),
        "CHECK_CLASS" => {
            let classes: BTreeSet<_> = (0..6).flat_map(|i| class_codes(arg(i))).collect();
            if classes.is_empty() {
                op("never", [])
            } else {
                op("class", [("in", classes.into_iter().collect::<Vec<_>>().into())])
            }
        }
        "CHECK_WEIGHT" if arg(0) > 0 && arg(1) > 0 => op(
            "fits",
            [("item", value(0)), ("count", value(1)), ("not", true.into())],
        ),
        "CHECK_EDITBOX" => op(
            "rule",
            [
                ("name", "ko_coupon_unlisted".into()),
                ("args", Value::Array(vec![])),
            ],
        ),
        "RAND" if in_range(0, 1000) => op(
            "random",
            [("from", 0.into()), ("to", 1000.into()), ("lt", value(0))],
        ),
        "CHECK_NATION" if in_range(0, 255) => op("nation", [("in", vec![arg(0)].into())]),
        "CHECK_EXIST_EVENT" if in_range(0, 100) && in_range(1, 4) => op(
            "quest",
            [
                ("quest", value(0)),
                (
                    "status",
                    vec![
                        ["available", "active", "done", "ready", "none"]
                            [usize::try_from(arg(1)).expect("state checked")],
                    ]
                    .into(),
                ),
            ],
        ),
        "CHECK_UNDER_WEIGHT" | "CHECK_OVER_WEIGHT" | "CHECK_SKILL_POINT" | "CHECK_EXIST_ITEM"
        | "CHECK_WEIGHT" | "RAND" | "CHECK_NATION" | "CHECK_EXIST_EVENT" => op("never", []),
        _ => return None,
    })
}

fn class_codes(code: i32) -> Vec<i32> {
    match code {
        1..=4 => {
            let first = 103 + 2 * code;
            vec![100 + code, first, first + 1, 200 + code, first + 100, first + 101]
        }
        5..=12 => vec![100 + code, 200 + code],
        100..=65535 => vec![code],
        _ => vec![],
    }
}

fn action(
    statement: &EvtStatement,
    ids: &BTreeSet<i32>,
    dialogue: &Dialogue,
    warn: &mut impl FnMut(String),
) -> Option<Fields> {
    let arg = |i| statement.arg_i32(i);
    let value = |i| Value::from(arg(i));
    let talk = |i| Value::from(format!("ko.quest_talk.{}", arg(i)));
    Some(match statement.verb.as_str() {
        "SELECT_MSG" if arg(1) >= 0 => {
            if !matches!(arg(0), 2 | 3) {
                warn(format!("SELECT_MSG style {} mapped to menu", arg(0)));
            }
            let choices: Vec<_> = (0..10)
                .filter_map(|i| {
                    let label = arg(2 + i * 2);
                    if label < 0 {
                        return None;
                    }
                    let target = arg(3 + i * 2);
                    let mut choice =
                        Fields::from_iter([("label".into(), format!("ko.quest_menu.{label}").into())]);
                    if ids.contains(&target) {
                        choice.insert("event".into(), target.into());
                    }
                    Some(Value::Table(choice))
                })
                .collect();
            let mut operation = if choices.is_empty() {
                op("say", [("style", "talk".into()), ("text", talk(1))])
            } else {
                let style = if arg(0) == 2 { "talk" } else { "menu" };
                op(
                    "menu",
                    [
                        ("style", style.into()),
                        ("text", talk(1)),
                        ("choices", choices.into()),
                    ],
                )
            };
            if let Some(&portrait) = dialogue.portraits.get(&arg(1)).filter(|&&id| id > 0) {
                operation.insert("portrait".into(), portrait.into());
            }
            operation
        }
        "RUN_EVENT" if ids.contains(&arg(0)) => op("run", [("event", value(0))]),
        "GIVE_ITEM" | "ROB_ITEM" if arg(0) > 0 && arg(1) > 0 => {
            let name = if statement.verb == "GIVE_ITEM" {
                "give_item"
            } else {
                "take_item"
            };
            op(name, [("item", value(0)), ("count", value(1))])
        }
        "OPEN_EDITBOX" if arg(1) >= 0 && ids.contains(&arg(2)) => op(
            "prompt",
            [
                ("kind", "text".into()),
                ("max_len", 20.into()),
                ("text", talk(1)),
                ("event", value(2)),
            ],
        ),
        "GIVE_NOAH" if arg(0) >= 0 => op("give_money", [("amount", value(0))]),
        "LOG_COUPON_ITEM" => op(
            "log",
            [("tag", "coupon".into()), ("values", vec![arg(0), arg(1)].into())],
        ),
        "RETURN" => op("stop", []),
        "RUN_EXCHANGE" => {
            warn(format!("unsupported RUN_EXCHANGE {}", arg(0)));
            return None;
        }
        _ => {
            warn(format!("dropped action {}", statement.verb));
            return None;
        }
    })
}

/// SVD-146: one script's verbs MAP-552 has no row for, counted by verb: conditions (each converted to `never`) and
/// actions (each dropped).
#[derive(Clone, Debug, Default, Eq, PartialEq, Serialize)]
pub struct VerbCounts {
    pub never_conditions: BTreeMap<String, usize>,
    pub dropped_actions: BTreeMap<String, usize>,
}

impl VerbCounts {
    pub fn is_empty(&self) -> bool {
        self.never_conditions.is_empty() && self.dropped_actions.is_empty()
    }
}

pub(super) fn convert(
    script: &Evt,
    file: &Path,
    dialogue: &Dialogue,
    strings: &mut BTreeMap<String, String>,
    verbs: &mut VerbCounts,
    mut warn: impl FnMut(String),
) -> Vec<Event> {
    let ids = script
        .events
        .iter()
        .map(|event| event.id)
        .filter(|&id| id >= 0)
        .collect();
    // SVD-146 (Q-2065): each line whose text outside a comment could not be read.
    for line in &script.unreadable {
        let effect = match line.kind {
            "A" => "the condition never holds",
            "E" => "the action is dropped",
            _ => "the event is dropped to its END",
        };
        warn(format!(
            "{}:{}: unreadable text outside a comment on an {} line; {effect}",
            ko_formats::paths::slash(file),
            line.line,
            line.kind
        ));
    }
    let mut events = Vec::new();
    for event in &script.events {
        let mut warning = |line, reason| {
            warn(format!(
                "{}:{line}: event {}: {reason}",
                ko_formats::paths::slash(file),
                event.id
            ))
        };
        let Ok(id) = u32::try_from(event.id) else {
            warning(event.line, "negative event id dropped".into());
            continue;
        };
        let conditions = event
            .conditions
            .iter()
            .map(|statement| {
                // SVD-146 (Q-2065): an unreadable line never holds; it is reported below.
                if statement.unreadable {
                    return op("never", []);
                }
                condition(statement).unwrap_or_else(|| {
                    *verbs.never_conditions.entry(statement.verb.clone()).or_default() += 1;
                    warning(
                        statement.line,
                        format!("unsupported condition {}", statement.verb),
                    );
                    op("never", [])
                })
            })
            .collect();
        let actions: Vec<_> = event
            .actions
            .iter()
            .filter_map(|statement| {
                let converted = action(statement, &ids, dialogue, &mut |reason| {
                    warning(statement.line, reason)
                });
                if converted.is_none() {
                    *verbs.dropped_actions.entry(statement.verb.clone()).or_default() += 1;
                }
                converted
            })
            .collect();
        for operation in &actions {
            let text = operation.get("text").and_then(Value::as_str);
            let labels = operation
                .get("choices")
                .and_then(Value::as_array)
                .into_iter()
                .flatten()
                .filter_map(|choice| choice.get("label").and_then(Value::as_str));
            for key in text.into_iter().chain(labels) {
                if !dialogue.strings.contains_key(key) && !strings.contains_key(key) {
                    warning(event.line, format!("MAP-499A missing text {key}"));
                    strings.insert(key.into(), String::new());
                }
            }
        }
        events.push(Event {
            id,
            conditions,
            actions,
            otherwise: None,
        });
    }
    events
}

/// MAP-552 "Names the package lacks" (Q-2067): every event set's operations that name an item or a quest the package
/// does not hold (a source whose tables are smaller than its scripts), rewritten by [`rewrite_names_lacking`]. Returns
/// each change as (set, reason), for the report.
pub(super) fn drop_names_the_package_lacks(
    package: &mut crate::writer::Package,
) -> FormatResult<Vec<(String, String)>> {
    // The keys the package checks against: the compiled `items` table's and the `quests` table's.
    let items = super::items::item_table(package, "items")?;
    let quests: BTreeSet<i64> = crate::profile::skill_tables::package_rows(package, "quests")?
        .iter()
        .filter_map(|row| row.get("id")?.as_integer())
        .collect();
    let holds_item = |id: i64| u32::try_from(id).is_ok_and(|id| super::items::has_item(items.as_ref(), id));
    let holds_quest = |id: i64| quests.contains(&id);
    let sets: Vec<_> = package
        .ids()
        .filter(|id| id.as_str().starts_with("events/"))
        .cloned()
        .collect();
    let mut changes = Vec::new();
    let mut rewritten = Vec::new();
    for id in sets {
        let Some(source) = package.asset(&id) else {
            continue;
        };
        let mut set = EventSet::from_slice(&source.bytes)?;
        let reasons = rewrite_names_lacking(&mut set.events, &holds_item, &holds_quest);
        if !reasons.is_empty() {
            changes.extend(reasons.into_iter().map(|reason| (id.to_string(), reason)));
            rewritten.push(crate::asset::ValidatedAsset::new(asset(
                id.as_str(),
                set.events,
            )?)?);
        }
    }
    for asset in rewritten {
        package.replace(asset)?;
    }
    Ok(changes)
}

/// MAP-552 "Names the package lacks" (Q-2067): a condition (`quest`, `item`, `fits`, and `not` of these) naming an
/// item or quest the package does not hold converts to `never`; a `take_item` or `give_item` of such an item converts
/// to `stop`; nothing else in the event changes. Returns one reason per change.
fn rewrite_names_lacking(
    events: &mut [Event],
    holds_item: &dyn Fn(i64) -> bool,
    holds_quest: &dyn Fn(i64) -> bool,
) -> Vec<String> {
    let lacks = |operation: &Fields, field: &str, holds: &dyn Fn(i64) -> bool| {
        operation
            .get(field)
            .and_then(Value::as_integer)
            .filter(|&id| !holds(id))
    };
    let mut reasons = Vec::new();
    for event in events {
        for condition in &mut event.conditions {
            let missing = match condition.get("op").and_then(Value::as_str) {
                Some("quest") => lacks(condition, "quest", holds_quest).map(|id| ("quest", id)),
                Some("item" | "fits") => lacks(condition, "item", holds_item).map(|id| ("item", id)),
                _ => None,
            };
            if let Some((kind, missing)) = missing {
                reasons.push(format!(
                    "MAP-552 (Q-2067): event {}: {kind} {missing} is not in the package; the condition never holds",
                    event.id
                ));
                *condition = op("never", []);
            }
        }
        for action in &mut event.actions {
            let name = action
                .get("op")
                .and_then(Value::as_str)
                .unwrap_or_default()
                .to_owned();
            if matches!(name.as_str(), "give_item" | "take_item")
                && let Some(missing) = lacks(action, "item", holds_item)
            {
                reasons.push(format!(
                    "MAP-552 (Q-2067): event {}: item {missing} of {name} is not in the package; the action stops \
                     the run",
                    event.id
                ));
                *action = op("stop", []);
            }
        }
    }
    reasons
}

pub(super) fn write_coupons(
    data: &super::ServerData,
    package: &mut crate::writer::Package,
    report: &mut super::ServerReport,
) -> FormatResult<()> {
    use cs_formats::table::{ColumnDef, ScalarType, Schema};
    use ko_formats::server_export::{Cell, Severity};

    let name = "ko/coupon_serials";
    let schema = Schema::new(vec![
        ColumnDef::scalar("serial", ScalarType::String { max_len: 60 }).key(),
    ])?;
    let mut codes = BTreeSet::new();
    if let Some(table) = data.export.tables.get("COUPON_SERIAL_LIST") {
        for row in &table.rows {
            if let Some(Cell::Text(serial)) = table.cell(row, "strSerialNum") {
                if ko_formats::text::cp949_len(serial).is_ok_and(|len| (1..=20).contains(&len)) {
                    codes.insert(serial.clone());
                } else {
                    report.find(
                        Severity::Warning,
                        &table.file,
                        row.line,
                        Some("strSerialNum"),
                        "MAP-552 invalid serial length",
                    );
                }
            }
        }
    }
    super::tables::write_schema(name, &schema, package)?;
    super::tables::write_source(
        name,
        Role::Server,
        codes
            .into_iter()
            .map(|serial| super::quests::fields([("serial", serial.into())]))
            .collect(),
        package,
        report,
    )
}

#[cfg(test)]
mod tests {
    use super::*;

    // KOP-020 (Q-1219): a stray stock brace stays text; the name markers become placeholders after escaping.
    #[test]
    fn kop_020_quest_text_doubles_literal_braces_before_placeholders() {
        assert_eq!(
            rewrite("Go {now}, <selfname>|of <topclanname>"),
            "Go {{now}}, {self}<br>of {top_clan}"
        );
    }

    #[test]
    fn t_map_552_nqs_020_menu_targets_conditions_and_open_last_event() {
        let input = b"EVENT 1100
A CHECK_OVER_WEIGHT 5
A CHECK_CLASS 1 208 0 0 0 0
A CHECK_EXIST_EVENT 64 1
A CHECK_WEIGHT 4 2
A CHECK_EDITBOX
A CHECK_SKILL_POINT 4 1 2
A UNKNOWN
E SELECT_MSG 2 7 8 1101 9 -1 -1 -1 -1 -1 -1 -1 -1 -1 -1 -1 -1 -1 -1 -1 -1 -1
E RETURN
END
EVENT 1101
E GIVE_ITEM 17 2
E RUN_EXCHANGE 23";
        let script = Evt::from_slice(input).unwrap();
        let mut dialogue = Dialogue::default();
        dialogue.portraits.insert(7, 42);
        let mut strings = BTreeMap::new();
        let mut warnings = Vec::new();
        let mut verbs = VerbCounts::default();
        let events = convert(
            &script,
            Path::new("101.evt"),
            &dialogue,
            &mut strings,
            &mut verbs,
            |warning| warnings.push(warning),
        );
        // SVD-146: the verbs without a row, counted; a known verb with arguments out of range is not among them.
        assert_eq!(
            verbs.never_conditions,
            BTreeMap::from([("UNKNOWN".to_owned(), 1)])
        );
        assert_eq!(
            verbs.dropped_actions,
            BTreeMap::from([("RUN_EXCHANGE".to_owned(), 1)])
        );
        let asset = asset("events/1010.csevt", events).unwrap();
        let set = EventSet::from_slice(&asset.bytes).unwrap();
        let root = &set.events[0];
        assert_eq!(root.conditions[0]["free_min"].as_integer(), Some(6));
        assert_eq!(
            root.conditions[1]["in"],
            vec![101, 105, 106, 201, 205, 206, 208].into()
        );
        assert_eq!(root.conditions[2]["status"], vec!["active"].into());
        assert_eq!(root.conditions[3]["not"], true.into());
        assert_eq!(root.conditions[4]["name"], "ko_coupon_unlisted".into());
        assert_eq!(root.conditions[5]["op"], "never".into());
        assert_eq!(root.conditions[6]["op"], "never".into());
        let choices = root.actions[0]["choices"].as_array().unwrap();
        assert_eq!(choices[0]["event"].as_integer(), Some(1101));
        assert!(choices[1].get("event").is_none());
        assert_eq!(root.actions[0]["portrait"].as_integer(), Some(42));
        assert_eq!(root.actions[1]["op"], "stop".into());
        assert_eq!(set.events[1].actions[0]["count"].as_integer(), Some(2));
        assert_eq!(strings.len(), 3);
        assert!(strings.values().all(String::is_empty));
        assert!(
            warnings
                .iter()
                .any(|warning| warning.contains("event 1101: unsupported RUN_EXCHANGE 23"))
        );
    }

    /// MAP-552 "Names the package lacks" (Q-2067): conditions naming an absent quest or item (`not` included) become
    /// `never`, a `give_item` or `take_item` of an absent item becomes `stop`, and everything held, or naming nothing,
    /// stays; each change is reported with its set and event.
    #[test]
    fn q_2067_names_the_package_lacks_never_hold_and_stop() {
        let event = Event {
            id: 7020,
            conditions: vec![
                op("quest", [("quest", 1.into()), ("status", vec!["done"].into())]),
                op("quest", [("quest", 5.into()), ("status", vec!["done"].into())]),
                op("item", [("item", 99.into()), ("min", 1.into())]),
                op(
                    "fits",
                    [("item", 99.into()), ("count", 1.into()), ("not", true.into())],
                ),
                op("nation", [("in", vec![1].into())]),
            ],
            actions: vec![
                op("give_item", [("item", 17.into()), ("count", 1.into())]),
                op("take_item", [("item", 99.into()), ("count", 1.into())]),
                op("give_money", [("amount", 5.into())]),
            ],
            otherwise: None,
        };
        let mut events = vec![event];
        let reasons = rewrite_names_lacking(&mut events, &|id| id == 17, &|id| id == 1);
        let ops = |list: &Vec<Fields>| -> Vec<String> {
            list.iter()
                .map(|operation| operation["op"].as_str().unwrap().to_owned())
                .collect()
        };
        let event = &events[0];
        assert_eq!(
            ops(&event.conditions),
            ["quest", "never", "never", "never", "nation"]
        );
        assert_eq!(event.conditions[0]["quest"].as_integer(), Some(1));
        assert_eq!(ops(&event.actions), ["give_item", "stop", "give_money"]);
        assert_eq!(reasons.len(), 4);
        assert_eq!(
            reasons[0],
            "MAP-552 (Q-2067): event 7020: quest 5 is not in the package; the condition never holds"
        );
        assert_eq!(
            reasons[3],
            "MAP-552 (Q-2067): event 7020: item 99 of take_item is not in the package; the action stops the run"
        );
    }
}
