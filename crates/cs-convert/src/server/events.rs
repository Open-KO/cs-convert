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

pub(super) fn asset(id: &str, mut events: Vec<Event>) -> FormatResult<Asset> {
    for event in &mut events {
        event.conditions = exact_class_lists(std::mem::take(&mut event.conditions), true);
    }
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

/// The classes of a `class` condition's `in` list.
fn class_list(condition: &Fields) -> Option<BTreeSet<i64>> {
    if condition.get("op")?.as_str()? != "class" {
        return None;
    }
    condition
        .get("in")?
        .as_array()?
        .iter()
        .map(Value::as_integer)
        .collect()
}

fn negated(condition: &Fields) -> bool {
    condition.get("not").and_then(Value::as_bool) == Some(true)
}

/// 52's exact class lists (Q-2299): the classes not in `list` that the `class` condition still takes because their
/// `line` is listed.
fn wider(list: &BTreeSet<i64>) -> Vec<i64> {
    crate::items::class_ids()
        .filter(|&class| !list.contains(&i64::from(class)))
        .filter(|&class| crate::items::class_line(class).is_some_and(|line| list.contains(&i64::from(line))))
        .map(i64::from)
        .collect()
}

fn class_condition(classes: &[i64], not: bool) -> Fields {
    let mut fields = op("class", [("in", classes.to_vec().into())]);
    if not {
        fields.insert("not".into(), true.into());
    }
    fields
}

/// Whether `condition` is the `any` that 52's rule makes of a class list: `[class { in = L, not = true }, class { in =
/// W }]` with W the classes L's lines let in.
fn is_exact_any(condition: &Fields) -> bool {
    let Some(items) = (condition.get("op").and_then(Value::as_str) == Some("any"))
        .then(|| condition.get("any").and_then(Value::as_array))
        .flatten()
    else {
        return false;
    };
    let tables: Vec<_> = items.iter().filter_map(Value::as_table).collect();
    let [first, second] = tables[..] else {
        return false;
    };
    match (class_list(first), class_list(second)) {
        (Some(list), Some(rest)) if negated(first) && !negated(second) => {
            let wider = wider(&list);
            !wider.is_empty() && rest.into_iter().eq(wider)
        }
        _ => false,
    }
}

/// 52's exact class lists (Q-2299): the stock server compares class codes exactly, but specs/48's `class` also holds
/// for a class whose `line` is listed. For each list L, with W the classes outside L whose line is in L: `class { in =
/// L }` is followed by `class { in = W, not = true }` (inside an `any`, the two are one `not any` of their negations);
/// `class { in = L, not = true }` becomes `any` of itself and `class { in = W }`. Lists that W leaves empty and forms
/// already exact stay as they are, so rewriting written events again changes nothing.
fn exact_class_lists(conditions: Vec<Fields>, top: bool) -> Vec<Fields> {
    let mut exact = Vec::with_capacity(conditions.len());
    let mut conditions = conditions.into_iter().peekable();
    while let Some(mut condition) = conditions.next() {
        if is_exact_any(&condition) {
            exact.push(condition);
            continue;
        }
        if condition.get("op").and_then(Value::as_str) == Some("any") {
            if let Some(Value::Array(items)) = condition.remove("any") {
                let (tables, others): (Vec<_>, Vec<_>) = items.into_iter().partition(Value::is_table);
                let tables = tables.into_iter().filter_map(|item| match item {
                    Value::Table(table) => Some(table),
                    _ => None,
                });
                let rewritten = exact_class_lists(tables.collect(), false)
                    .into_iter()
                    .map(Value::Table);
                condition.insert("any".into(), rewritten.chain(others).collect::<Vec<_>>().into());
            }
            exact.push(condition);
            continue;
        }
        let Some(list) = class_list(&condition) else {
            exact.push(condition);
            continue;
        };
        let wider = wider(&list);
        if wider.is_empty() {
            exact.push(condition);
        } else if negated(&condition) {
            let mut any = op("any", []);
            let parts = vec![
                Value::Table(condition),
                Value::Table(class_condition(&wider, false)),
            ];
            any.insert("any".into(), parts.into());
            exact.push(any);
        } else if top {
            let exclusion = class_condition(&wider, true);
            if conditions.peek() == Some(&exclusion) {
                conditions.next();
            }
            exact.extend([condition, exclusion]);
        } else {
            let mut negation = condition;
            negation.insert("not".into(), true.into());
            let mut any = op("any", []);
            let parts = vec![
                Value::Table(negation),
                Value::Table(class_condition(&wider, false)),
            ];
            any.insert("any".into(), parts.into());
            any.insert("not".into(), true.into());
            exact.push(any);
        }
    }
    exact
}

/// specs/48's reading of the `class`, `any` and `not` conditions for a character of `class` (a class also holds when
/// its `line` is listed); every other condition holds.
#[cfg(test)]
pub(super) fn class_conditions_hold(conditions: &[Fields], class: i64) -> bool {
    let holds = |condition: &Fields| {
        let held = match condition.get("op").and_then(Value::as_str) {
            Some("class") => class_list(condition).unwrap().iter().any(|&listed| {
                listed == class
                    || u32::try_from(class)
                        .ok()
                        .and_then(crate::items::class_line)
                        .is_some_and(|line| i64::from(line) == listed)
            }),
            Some("any") => condition["any"]
                .as_array()
                .unwrap()
                .iter()
                .any(|item| class_conditions_hold(std::slice::from_ref(item.as_table().unwrap()), class)),
            _ => return true,
        };
        held != negated(condition)
    };
    conditions.iter().all(holds)
}

#[derive(Default)]
pub(crate) struct Dialogue {
    pub(super) strings: BTreeMap<String, String>,
    portraits: BTreeMap<i32, i32>,
    sounds: BTreeMap<i64, i64>,
    /// MAP-552 (Q-2070, Q-2635): the client is 1.298's or 1.264's, whose talk window shows `SAY` and whose server
    /// ignores `SELECT_MSG`'s first field.
    older_talk: bool,
    /// Whether the pinned event format takes `pages` on `menu` (NQS, Q-2070); a paged `SAY` waits until it does.
    pages: bool,
    /// MAP-552 (Q-2189): the items of the compiled item table that stack (`stack_max` above 1), for the one-argument
    /// `GIVE_ITEM` and `ROB_ITEM`.
    stackable: BTreeSet<i64>,
    /// Q-2720: the weight each item of the compiled item table counts toward carried weight (`carry_weight`, else
    /// `weight`), for `CheckGiveWeight(i, c)`.
    pub(super) weights: BTreeMap<i64, i64>,
    /// Q-2720: each skill of the written skill table with a target effect the client has: that effect and the first
    /// joint of the skill's self effect 1, for `ShowEffect`.
    pub(super) skill_effects: BTreeMap<i64, (i64, i64)>,
    /// Q-2720: the effects of the written effect table, for `ShowNpcEffect`.
    pub(super) effects: BTreeSet<i64>,
    /// MAP-552 (Q-2193): the `CHECK_PROMOTION_ELIGIBLE` continuations generated so far, in conversion order.
    continuations: std::cell::Cell<u32>,
}

impl Dialogue {
    /// A dialogue of the 1534 client with the given texts, for tests.
    #[cfg(test)]
    pub(super) fn with_strings(strings: BTreeMap<String, String>) -> Self {
        Self {
            strings,
            portraits: BTreeMap::new(),
            sounds: BTreeMap::new(),
            older_talk: false,
            pages: false,
            stackable: BTreeSet::new(),
            weights: BTreeMap::new(),
            skill_effects: BTreeMap::new(),
            effects: BTreeSet::new(),
            continuations: std::cell::Cell::new(0),
        }
    }
}

impl Dialogue {
    /// MAP-552 (Q-2193): the next `CHECK_PROMOTION_ELIGIBLE` continuation's id, above the promotion chain.
    fn next_continuation(&self) -> u32 {
        let id = PROMOTION_CHAIN + PROMOTION_CHAIN_STEPS + 1 + self.continuations.get();
        self.continuations.set(self.continuations.get() + 1);
        id
    }
}

impl Dialogue {
    /// MAP-552 (Q-2189): reads which items stack from the package's compiled item table, once it is written.
    pub(super) fn read_stacks(&mut self, package: &crate::writer::Package) -> FormatResult<()> {
        let Some(items) = super::items::item_table(package, "items")? else {
            return Ok(());
        };
        self.stackable = items
            .rows()
            .filter(|row| match row.get("stack_max") {
                Some(cs_formats::table::Value::UInt(max)) => max > 1,
                Some(cs_formats::table::Value::Int(max)) => max > 1,
                _ => false,
            })
            .filter_map(|row| match row.key() {
                cs_formats::table::KeyRef::U32(id) => Some(i64::from(id)),
                _ => None,
            })
            .collect();
        let number = |value: Option<cs_formats::table::Value>| match value {
            Some(cs_formats::table::Value::UInt(n)) => i64::try_from(n).ok(),
            Some(cs_formats::table::Value::Int(n)) => Some(n),
            _ => None,
        };
        self.weights = items
            .rows()
            .filter_map(|row| {
                let cs_formats::table::KeyRef::U32(id) = row.key() else {
                    return None;
                };
                let weight = number(row.get("carry_weight")).or_else(|| number(row.get("weight")))?;
                Some((i64::from(id), weight))
            })
            .collect();
        Ok(())
    }

    /// Q-2720: the written skill and effect tables, for `ShowEffect` and `ShowNpcEffect`.
    pub(super) fn read_skills(&mut self, package: &crate::writer::Package) -> FormatResult<()> {
        use crate::profile::skill_tables::package_rows;
        let integer = |row: &toml::Table, key: &str| row.get(key).and_then(toml::Value::as_integer);
        self.effects = package_rows(package, "effects")?
            .iter()
            .filter_map(|row| integer(row, "id"))
            .collect();
        self.skill_effects = package_rows(package, "skills")?
            .iter()
            .filter_map(|row| {
                let effect = integer(row, "target_effect")?;
                let joint = row
                    .get("cast_joints")
                    .and_then(toml::Value::as_array)
                    .and_then(|joints| joints.first()?.as_integer())
                    .unwrap_or(-1);
                Some((integer(row, "id")?, (effect, joint)))
            })
            .collect();
        Ok(())
    }
}

/// MAP-552 (Q-2070): the converter's own labels of a 1.298 talk's two choices (MAP-457 literals).
const SAY_OK: (&str, &str) = ("ko.say.ok", "OK");
const SAY_UPPER: (&str, &str) = ("ko.say.upper", "Back");

/// Whether the event format the converter is built against takes a `menu`'s `pages` (Q-2070).
fn format_takes_pages() -> bool {
    cs_formats::events::validate(talk_probe("pages = ['b'], ").as_bytes()).is_ok()
}

/// A one-event set holding a talk `menu` with `extra` fields, for [`format_takes_pages`].
fn talk_probe(extra: &str) -> String {
    format!(
        "format = {FORMAT_VERSION}\n[[event]]\nid = 1\ndo = [{{op = 'menu', style = 'talk', text = 'a', {extra}choices = \
         [{{label = 'c'}}]}}]\n"
    )
}

/// MAP-552 (Q-2070, Q-2635): whether a version's client has the older quest menu and talk windows (UI table columns
/// 50 and 51), which show `SAY` and take `SELECT_MSG` as a menu.
fn older_talk(version: crate::version::ClientVersion) -> bool {
    use crate::version::ClientVersion;
    matches!(version, ClientVersion::Ko1298 | ClientVersion::Ko1264)
}

impl Dialogue {
    pub(super) fn portrait(&self, talk: i64) -> Option<i32> {
        self.portraits.get(&i32::try_from(talk).ok()?).copied()
    }

    /// A talk row's portrait, for the tests of the steps that read it.
    #[cfg(test)]
    pub(super) fn set_portrait(&mut self, talk: i32, portrait: i32) {
        self.portraits.insert(talk, portrait);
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
        let mut dialogue = Self {
            older_talk: older_talk(index.version()),
            pages: format_takes_pages(),
            ..Self::default()
        };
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
                let text = ko_formats::text::decode_western(bytes);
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

pub(super) fn condition(statement: &EvtStatement) -> Option<Fields> {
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
        // MAP-552 (Q-2189): the codes read as `CHECK_CLASS`'s; none (all −1 or 0) always holds.
        "CHECK_NOCLASS" => {
            let classes: BTreeSet<_> = (0..6).flat_map(|i| class_codes(arg(i))).collect();
            if classes.is_empty() {
                op("always", [])
            } else {
                op(
                    "class",
                    [
                        ("in", classes.into_iter().collect::<Vec<_>>().into()),
                        ("not", true.into()),
                    ],
                )
            }
        }
        // MAP-552 (Q-2189): an item the item table lacks always holds (`rewrite_names_lacking`).
        "CHECK_NOEXIST_ITEM" if arg(0) == 0 && arg(1) == 0 => op("never", []),
        "CHECK_NOEXIST_ITEM" if arg(0) > 0 => op(
            "item",
            [
                ("item", value(0)),
                ("min", arg(1).max(1).into()),
                ("areas", "bag".into()),
                ("not", true.into()),
            ],
        ),
        // MAP-552 (Q-2189): the script rules of `ko_script.luau`, within [lo, hi] inclusive.
        "CHECK_LOYALTY" | "CHECK_CLAN_GRADE" => op(
            "rule",
            [
                (
                    "name",
                    if statement.verb == "CHECK_LOYALTY" {
                        LOYALTY_RULE
                    } else {
                        CLAN_GRADE_RULE
                    }
                    .into(),
                ),
                ("args", vec![arg(0), arg(1)].into()),
            ],
        ),
        // MAP-552 (Q-2213): in a clan whose tier is exactly 2; the stock server ignores the argument.
        "CHECK_KNIGHT" => op(
            "rule",
            [("name", CLAN_KNIGHT_RULE.into()), ("args", Value::Array(vec![]))],
        ),
        // MAP-552 (Q-2213): the clan's ranking place within [lo, hi] inclusive.
        "CHECK_CLAN_RANKING" => op(
            "rule",
            [
                ("name", CLAN_RANKING_RULE.into()),
                ("args", vec![arg(0), arg(1)].into()),
            ],
        ),
        "CHECK_WEIGHT" if arg(0) > 0 && arg(1) > 0 => op(
            "fits",
            [("item", value(0)), ("count", value(1)), ("not", true.into())],
        ),
        "CHECK_LV" if arg(0) <= 65535 && arg(1) >= arg(0).max(0) => op(
            "level",
            [("min", arg(0).max(0).into()), ("max", arg(1).min(65535).into())],
        ),
        "CHECK_NOAH" if arg(1) >= arg(0).max(0) => {
            op("money", [("min", arg(0).max(0).into()), ("max", value(1))])
        }
        // The stock server reads the first bag place holding the item; a sum differs only for a split stack (Q-2074).
        "HOWMUCH_ITEM" if arg(0) > 0 && arg(2) >= arg(1).max(0) => op(
            "item",
            [
                ("item", value(0)),
                ("min", arg(1).max(0).into()),
                ("max", value(2)),
                ("areas", "bag".into()),
            ],
        ),
        // At most n empty bag places (51r §3.3, Q-2074).
        "CHECK_EMPTY_SLOT" if arg(0) >= 0 => op("free_places", [("max", arg(0).min(65535).into())]),
        // MAP-552 (Q-2074): the stock server keeps the dice, the exchange pick and the COM mark per session.
        "CHECK_DICE" => session_var("dice", arg(0)),
        "CHECK_ITEMCHANGE_NUM" => session_var("itemchange", arg(0)),
        "EXIST_COM_EVENT" => session_var("com_event", arg(0)),
        "NOEXIST_COM_EVENT" => {
            let mut mark = session_var("com_event", arg(0));
            mark.insert("not".into(), true.into());
            mark
        }
        // MAP-552 (Q-2074): the script rules of `ko_script.luau`.
        "CHECK_SKILL_TOTAL" | "CHECK_STAT_TOTAL" => op(
            "rule",
            [
                (
                    "name",
                    if statement.verb == "CHECK_SKILL_TOTAL" {
                        SKILL_TOTAL_RULE
                    } else {
                        STAT_TOTAL_RULE
                    }
                    .into(),
                ),
                ("args", vec![arg(0), arg(1)].into()),
            ],
        ),
        "CHECK_CHIEF" | "CHECK_NO_CHIEF" => {
            let mut chief = op(
                "rule",
                [("name", CLAN_CHIEF_RULE.into()), ("args", Value::Array(vec![]))],
            );
            if statement.verb == "CHECK_NO_CHIEF" {
                chief.insert("not".into(), true.into());
            }
            chief
        }
        "CHECK_EDITBOX" | "CHECK_PPCARD_SERIAL" => op(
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
        "CHECK_EXIST_EVENT" | "CHECK_NOEXIST_EVENT" if in_range(0, 100) && in_range(1, 4) => {
            let state = usize::try_from(arg(1)).expect("state checked");
            let mut quest = op(
                "quest",
                [
                    ("quest", value(0)),
                    ("status", QUEST_STATES[state].to_vec().into()),
                ],
            );
            if statement.verb == "CHECK_NOEXIST_EVENT" {
                quest.insert("not".into(), true.into());
            }
            quest
        }
        // No quest holds a state outside 0 – 4 or a number outside 0 – 100 (51r §3.3).
        "CHECK_NOEXIST_EVENT" => op("always", []),
        "CHECK_UNDER_WEIGHT" | "CHECK_OVER_WEIGHT" | "CHECK_SKILL_POINT" | "CHECK_EXIST_ITEM"
        | "CHECK_WEIGHT" | "RAND" | "CHECK_NATION" | "CHECK_EXIST_EVENT" | "CHECK_LV" | "CHECK_NOAH"
        | "HOWMUCH_ITEM" | "CHECK_EMPTY_SLOT" => op("never", []),
        _ => return None,
    })
}

/// MAP-552 (MAP-561, Q-2074): a client quest state as the statuses `CHECK_EXIST_EVENT` matches. State 0 also
/// matches a quest without a record, as the stock server does.
/// MAP-911: the engine statuses of a client quest state 0 – 4.
pub(super) fn quest_states(state: usize) -> Vec<&'static str> {
    QUEST_STATES
        .get(state)
        .map(|states| states.to_vec())
        .unwrap_or_default()
}

const QUEST_STATES: [&[&str]; 5] = [
    &["none", "available"],
    &["active"],
    &["done"],
    &["ready"],
    &["none"],
];

/// MAP-552 (Q-2074): a check that the session variable `session.ko.<name>` holds `value`.
fn session_var(name: &str, value: i32) -> Fields {
    op(
        "var",
        [
            ("name", format!("session.ko.{name}").into()),
            ("min", value.into()),
            ("max", value.into()),
        ],
    )
}

/// MAP-552 (Q-2074): a client quest state as the status `SAVE_EVENT` sets.
pub(super) const QUEST_SET_STATES: [&str; 5] = ["available", "active", "done", "ready", "none"];

/// MAP-552 (Q-2074): the conditions after which the stock server accepts an event without testing the rest (51r §3.3).
const EARLY_SUCCESS: [&str; 14] = [
    "CHECK_CLAN",
    "CHECK_NO_CLAN",
    "CHECK_MANNER",
    "CHECK_MONSTER_CHALLENGE_TIME",
    "CHECK_MONSTER_CHALLENGE_USERCOUNT",
    "CHECK_CASTLE",
    "CHECK_NO_CASTLE",
    "CHECK_SKILL_TOTAL",
    "CHECK_STAT_TOTAL",
    "CHECK_EMPTY_SLOT",
    "CHECK_LOYALTY_RANK",
    "CHECK_LOYALTY_RANK_MONTHLY",
    "CHECK_MIDDLE_STATUE_CAPTURE",
    "CHECK_MIDDLE_STATUE_NOCAPTURE",
];

/// The operation [`action`] writes for `ZONE_CHANGE` until [`place_zone_changes`] places it: no format has it, so a set
/// that still holds one is refused when written.
const ZONE_CHANGE: &str = "ko_zone_change";

/// The operation [`action`] writes for `CHANGE_LOYALTY` until [`place_zone_changes`] gives it stock zone 48's converted
/// id; refused when written, as [`ZONE_CHANGE`] is.
const CHANGE_LOYALTY: &str = "ko_change_loyalty_unplaced";

/// MAP-552 (Q-2189, Q-2193): the stock zone where the stock server's `CHANGE_LOYALTY` does nothing.
pub(super) const LOYALTY_FREE_ZONE: u16 = 48;

/// MAP-552 (Q-2193): what [`place_zone_changes`] needs beyond the landing: the converted zones a clan teleport reaches
/// (those whose stock number is below 30) and stock zone 48's converted id.
pub(super) struct Places {
    pub(super) clan_zones: Vec<u16>,
    pub(super) loyalty_free_zone: Option<u16>,
}

/// Where a `ZONE_CHANGE` lands, from its stock zone and position.
pub(super) enum Landing {
    /// The converted zone, and the ground height at the position (none: outside the zone's terrain).
    Zone(u16, Option<f32>),
    /// The stock zone was not converted.
    Unconverted,
}

/// MAP-552 (MAP-144, Q-2074): each `ZONE_CHANGE z x y` becomes `teleport { zone, position = [x, ground, −y] }` with
/// MAP-144's destination for z and the height as MAP-144's tile events take it (0 outside the terrain, warned). One
/// whose zone was not converted is dropped, warned and counted. `ZONE_CHANGE_PARTY` and `ZONE_CHANGE_CLAN` land the
/// same way with `for` (Q-2193); a clan one with no zone to reach is dropped, warned and counted. `CHANGE_LOYALTY` gets
/// stock zone 48's converted id, 0 when that zone was not converted. Returns the warnings, each with its event.
pub(super) fn place_zone_changes(
    events: &mut [Event],
    land: impl Fn(u16, f32, f32) -> Landing,
    places: &Places,
    verbs: &mut VerbCounts,
) -> Vec<String> {
    let mut warnings = Vec::new();
    for event in events {
        event.actions.retain_mut(|action| {
            if action.get("op").and_then(Value::as_str) == Some(CHANGE_LOYALTY) {
                let amount = action.get("amount").and_then(Value::as_integer).unwrap_or_default();
                *action = op(
                    "rule",
                    [
                        ("name", CHANGE_LOYALTY_RULE.into()),
                        (
                            "args",
                            vec![amount, places.loyalty_free_zone.map_or(0, i64::from)].into(),
                        ),
                    ],
                );
                return true;
            }
            if action.get("op").and_then(Value::as_str) != Some(ZONE_CHANGE) {
                return true;
            }
            let verb = action
                .get("verb")
                .and_then(Value::as_str)
                .unwrap_or("ZONE_CHANGE")
                .to_owned();
            let members = action.get("for").and_then(Value::as_str).map(str::to_owned);
            if members.as_deref() == Some("clan") && places.clan_zones.is_empty() {
                warnings.push(format!(
                    "event {}: {verb} has no converted zone below stock zone 30 for its clan; the action is dropped",
                    event.id
                ));
                *verbs.dropped_actions.entry(verb).or_default() += 1;
                return false;
            }
            let field = |name: &str| action.get(name).and_then(Value::as_integer).unwrap_or_default();
            let stock = u16::try_from(field("zone")).expect("zone checked");
            #[allow(clippy::cast_precision_loss)]
            let (x, z) = (
                super::zones::ground::normalize_zero(field("x") as f32),
                super::zones::ground::normalize_zero(-(field("y") as f32)),
            );
            match land(stock, x, z) {
                Landing::Zone(zone, height) => {
                    let y = height.unwrap_or_else(|| {
                        warnings.push(format!(
                            "event {}: ZONE_CHANGE destination ({x}, {z}) in zone {zone} outside client \
                             terrain/zone; height defaulted to 0",
                            event.id
                        ));
                        0.0
                    });
                    *action = op(
                        "teleport",
                        [
                            ("zone", i64::from(zone).into()),
                            (
                                "position",
                                [x, super::zones::ground::normalize_zero(y), z]
                                    .map(|value| Value::Float(value.to_string().parse().expect("a float")))
                                    .to_vec()
                                    .into(),
                            ),
                        ],
                    );
                    if let Some(members) = members {
                        if members == "clan" {
                            action.insert(
                                "for_zones".into(),
                                places
                                    .clan_zones
                                    .iter()
                                    .map(|&zone| i64::from(zone))
                                    .collect::<Vec<_>>()
                                    .into(),
                            );
                        }
                        action.insert("for".into(), members.into());
                    }
                    true
                }
                Landing::Unconverted => {
                    warnings.push(format!(
                        "event {}: {verb} to zone {stock}, which was not converted; the action is dropped",
                        event.id
                    ));
                    *verbs.dropped_actions.entry(verb).or_default() += 1;
                    false
                }
            }
        });
    }
    warnings
}

/// MAP-552 (MAP-551, Q-594): the `npc_menus` row of the reset menu, `ko_change`.
const KO_CHANGE_MENU: i64 = 5;

/// MAP-552 (Q-2074): the stock server's character rename scroll.
const RENAME_SCROLL: i64 = 800032000;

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

pub(super) fn action(
    statement: &EvtStatement,
    ids: &BTreeSet<i32>,
    dialogue: &Dialogue,
    warn: &mut impl FnMut(String),
    missing: &mut MissingText,
) -> Option<Fields> {
    let arg = |i| statement.arg_i32(i);
    let value = |i| Value::from(arg(i));
    let talk = |i| Value::from(format!("ko.quest_talk.{}", arg(i)));
    let absent = |key: &str| text_missing(dialogue, key);
    Some(match statement.verb.as_str() {
        // MAP-552 (Q-2070): the 1.298 server never sends the first field, and its files hold NPC numbers there.
        "SELECT_MSG" if arg(1) >= 0 => {
            if !dialogue.older_talk && !matches!(arg(0), 2 | 3) {
                warn(format!("SELECT_MSG style {} mapped to menu", arg(0)));
            }
            let listed = (0..10).filter(|i| arg(2 + i * 2) >= 0).count();
            let choices: Vec<_> = (0..10)
                .filter_map(|i| {
                    let label = arg(2 + i * 2);
                    if label < 0 {
                        return None;
                    }
                    let label = format!("ko.quest_menu.{label}");
                    // MAP-552 (Q-2637): a choice whose label is missing is left out.
                    if absent(&label) {
                        missing.count(CHOICES_LEFT_OUT);
                        return None;
                    }
                    let target = arg(3 + i * 2);
                    let mut choice = Fields::from_iter([("label".into(), label.into())]);
                    if ids.contains(&target) {
                        choice.insert("event".into(), target.into());
                    }
                    Some(Value::Table(choice))
                })
                .collect();
            // MAP-552 (Q-2637): with no text and no choice left the menu goes; with a text it is the plain talk.
            if choices.is_empty() && absent(&format!("ko.quest_talk.{}", arg(1))) {
                return missing.drop_for(MENUS_DROPPED);
            }
            if choices.is_empty() && listed > 0 {
                missing.count(MENUS_PLAIN);
            }
            let mut operation = if choices.is_empty() {
                op("say", [("style", "talk".into()), ("text", talk(1))])
            } else {
                let style = if arg(0) == 2 && !dialogue.older_talk {
                    "talk"
                } else {
                    "menu"
                };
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
        // MAP-552 (Q-2070): `SAY u o t1 … t8` on 1.298 is a talk of pages t1, … with OK (to o) and Back (to u).
        "SAY" if dialogue.older_talk => {
            if (2..10).map(arg).all(|text| text == -1) {
                warn("SAY without text dropped".into());
                return None;
            }
            // MAP-552 (Q-2637): a page whose text is missing is left out; the first page left becomes `text`.
            let kept: Vec<i32> = (2..10)
                .map(arg)
                .filter(|&text| text != -1)
                .filter(|&text| {
                    let kept = !absent(&format!("ko.quest_talk.{text}"));
                    if !kept {
                        missing.count(PAGES_LEFT_OUT);
                    }
                    kept
                })
                .collect();
            let mut texts = kept.into_iter();
            let Some(first) = texts.next() else {
                // MAP-552 (Q-2637): a talk with no page left runs its OK event, or goes when that is no event here.
                if !ids.contains(&arg(1)) {
                    return missing.drop_for(TALKS_DROPPED);
                }
                missing.count(TALKS_RUN);
                return Some(op("run", [("event", value(1)), (TEXTLESS_RUN, true.into())]));
            };
            let pages: Vec<Value> = texts.map(|text| format!("ko.quest_talk.{text}").into()).collect();
            if !pages.is_empty() && !dialogue.pages {
                warn(format!(
                    "SAY of {} pages waits for an event format with menu pages (Q-2070); dropped",
                    pages.len() + 1
                ));
                return None;
            }
            let choice = |(label, _): (&str, &str), target: i32| {
                let mut choice = Fields::from_iter([("label".into(), label.into())]);
                if ids.contains(&target) {
                    choice.insert("event".into(), target.into());
                }
                Value::Table(choice)
            };
            let mut operation = op(
                "menu",
                [
                    ("style", "talk".into()),
                    ("text", format!("ko.quest_talk.{first}").into()),
                    (
                        "choices",
                        vec![choice(SAY_OK, arg(1)), choice(SAY_UPPER, arg(0))].into(),
                    ),
                ],
            );
            if !pages.is_empty() {
                operation.insert("pages".into(), pages.into());
            }
            operation
        }
        // MAP-907 (Q-2688): the stipend clerk's two verbs pay rankings 3 and 2.
        "REQUEST_REWARD" | "REQUEST_PERSONAL_RANK_REWARD" => super::premium::ranking_pay(
            statement.verb == "REQUEST_REWARD",
            absent(super::premium::FIRST_REPLY_TEXT),
        ),
        "RUN_EVENT" if ids.contains(&arg(0)) => op("run", [("event", value(0))]),
        // MAP-552 (Q-2189): the stock server looks the event up in the player's zone, finds nothing and goes on.
        "RUN_EVENT" => {
            warn(format!(
                "MAP-552 (Q-2189): RUN_EVENT {}: the zone's set has no event {}; dropped",
                arg(0),
                arg(0)
            ));
            return None;
        }
        // MAP-552 (Q-2189): with no count the stock server reads 0: a non-stackable item as with count 1; a stackable
        // one changes no count, so the action is dropped.
        "GIVE_ITEM" | "ROB_ITEM" if arg(0) > 0 && statement.args.len() == 1 => {
            if dialogue.stackable.contains(&i64::from(arg(0))) {
                warn(format!(
                    "MAP-552 (Q-2189): {} {} has no count and the item stacks; the stock server changes no count, \
                     so it is dropped",
                    statement.verb,
                    arg(0)
                ));
                return None;
            }
            let name = if statement.verb == "GIVE_ITEM" {
                "give_item"
            } else {
                "take_item"
            };
            op(name, [("item", value(0)), ("count", 1.into())])
        }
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
        // The stock server takes nothing when the character is short, and goes on (Q-2074).
        "ROB_NOAH" if arg(0) >= 0 => op(
            "take_money",
            [("amount", value(0)), ("on_fail", "continue".into())],
        ),
        "EXP_CHANGE" if arg(0) > 0 => op("give_experience", [("amount", value(0))]),
        "SAVE_EVENT" if (0..=100).contains(&arg(0)) && (0..=4).contains(&arg(1)) => op(
            "quest_set",
            [
                ("quest", value(0)),
                (
                    "status",
                    QUEST_SET_STATES[usize::try_from(arg(1)).expect("state checked")].into(),
                ),
                ("step", 1.into()),
            ],
        ),
        "CHANGE_NAME" => op(
            "name_change",
            [("kind", "character".into()), ("item", RENAME_SCROLL.into())],
        ),
        // Placed by `place_zone_changes` once the zones and their grounds are known (Q-2074).
        "ZONE_CHANGE" if (0..=i32::from(u16::MAX)).contains(&arg(0)) => op(
            ZONE_CHANGE,
            [("zone", value(0)), ("x", value(1)), ("y", value(2))],
        ),
        // MAP-552 (Q-2189, Q-2193): as `ZONE_CHANGE`, for the runner's party or clan; missing arguments are 0, as the
        // stock server reads them.
        "ZONE_CHANGE_PARTY" | "ZONE_CHANGE_CLAN" if (0..=i32::from(u16::MAX)).contains(&arg(0)) => op(
            ZONE_CHANGE,
            [
                ("zone", value(0)),
                ("x", value(1)),
                ("y", value(2)),
                ("verb", statement.verb.as_str().into()),
                (
                    "for",
                    if statement.verb == "ZONE_CHANGE_PARTY" {
                        "party"
                    } else {
                        "clan"
                    }
                    .into(),
                ),
            ],
        ),
        // MAP-552 (Q-2189, Q-2193): the first place holding the item, of every party member; the bag and the
        // equipment are the carried areas.
        "ROB_ALLITEM_PARTY" if arg(0) > 0 => op(
            "take_item",
            [
                ("item", value(0)),
                ("whole_place", true.into()),
                ("areas", "carried".into()),
                ("for", "party_all".into()),
            ],
        ),
        // MAP-552 (Q-2189, Q-2193): `ko_change_loyalty`, given stock zone 48's converted id by `place_zone_changes`.
        "CHANGE_LOYALTY" => op(CHANGE_LOYALTY, [("amount", value(0))]),
        "ROLL_DICE" if arg(0) >= 1 => op(
            "rule",
            [("name", ROLL_DICE_RULE.into()), ("args", vec![arg(0)].into())],
        ),
        "PROMOTE_USER_NOVICE" => op(
            "rule",
            [
                ("name", PROMOTE_NOVICE_RULE.into()),
                ("args", Value::Array(vec![])),
            ],
        ),
        // MAP-552 (Q-2193): the promotion chain, behind the gate as stock.
        "PROMOTE_USER" => op(
            "rule",
            [
                ("name", PROMOTION_GATE_RULE.into()),
                ("args", vec![i64::from(PROMOTION_CHAIN)].into()),
            ],
        ),
        "GIVE_PROMOTION_QUEST" => op(
            "rule",
            [
                ("name", GIVE_PROMOTION_QUEST_RULE.into()),
                ("args", Value::Array(vec![])),
            ],
        ),
        // MAP-552 (Q-2213): the clan becomes knights (tier 2) whatever it was, leaves its alliance and clears its
        // cloak, with no check of its own: the script's conditions guard it.
        "PROMOTE_KNIGHT" => op(
            "clan_tier",
            [
                ("tier", 2.into()),
                ("leave_alliance", true.into()),
                ("clear_cloak", true.into()),
            ],
        ),
        "SKILL_POINT_FREE" => op("reset", [("kind", "skills".into())]),
        "STAT_POINT_FREE" => op("reset", [("kind", "stats".into())]),
        // The stock server keeps, in effect, the last mark (51r §3.4, Q-2074).
        "SAVE_COM_EVENT" => op(
            "set_var",
            [("name", "session.ko.com_event".into()), ("value", value(0))],
        ),
        // The reset menu, as NPC type 34 opens it (Q-2074).
        "SKILL_POINT_DISTRIBUTE" | "STAT_POINT_DISTRIBUTE" => op(
            "open",
            [("window", "menu".into()), ("arg", KO_CHANGE_MENU.into())],
        ),
        "LOG_COUPON_ITEM" => op(
            "log",
            [("tag", "coupon".into()), ("values", vec![arg(0), arg(1)].into())],
        ),
        "RETURN" => op("stop", []),
        // MAP-552 (Q-2074): row n's exchange event, added to `events/global.csevt` by `exchanges::write`.
        "RUN_EXCHANGE" if super::exchanges::exchange_event(arg(0)).is_some() => op(
            "run",
            [(
                "event",
                super::exchanges::exchange_event(arg(0)).expect("checked").into(),
            )],
        ),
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
    /// MAP-552 (Q-2637): the talk the client has no text for, left out or changed, by kind; reported once per client.
    #[serde(skip)]
    pub missing_text: BTreeMap<&'static str, usize>,
}

/// MAP-552 (Q-2637): the kinds of change to talk the client has no text for, each the text of its report line.
pub(super) const PAGES_LEFT_OUT: &str = "talk pages left out: the client has no text for them";
pub(super) const CHOICES_LEFT_OUT: &str = "menu choices left out: the client has no label for them";
pub(super) const TALKS_RUN: &str = "talks with no page left run their OK event";
pub(super) const TALKS_DROPPED: &str = "talks with no page left and no OK event dropped";
pub(super) const CIRCLES_DROPPED: &str =
    "runs in place of a talk dropped, as such runs alone would lead back to their event";
pub(super) const MENUS_PLAIN: &str = "menus with no choice left shown as a plain talk";
pub(super) const MENUS_DROPPED: &str = "menus with no text and no choice left dropped";
pub(super) const CHOICES_EMPTIED: &str =
    "menu choices left out: the event they open was left with nothing to do";

/// MAP-552 (Q-2637): the marker of a `run` that stands for a talk with no page left, removed once circles are broken.
const TEXTLESS_RUN: &str = "textless_run";

/// MAP-552 (Q-2637): the counts of one script's talk changes, and whether the last action was dropped for its text.
#[derive(Default)]
pub(super) struct MissingText {
    counts: BTreeMap<&'static str, usize>,
    dropped: bool,
    /// MAP-552 (Q-2639): the events something was left out of, so that an empty one is known as emptied by the rule.
    touched: BTreeSet<u32>,
}

impl MissingText {
    fn count(&mut self, kind: &'static str) {
        *self.counts.entry(kind).or_default() += 1;
    }

    fn drop_for(&mut self, kind: &'static str) -> Option<Fields> {
        self.count(kind);
        self.dropped = true;
        None
    }
}

/// MAP-552 (Q-2637, Q-2638): on the older clients a text is missing when its row is absent, as MAP-499A would write
/// it empty, or when its row holds no text.
pub(super) fn text_missing(dialogue: &Dialogue, key: &str) -> bool {
    dialogue.older_talk
        && dialogue
            .strings
            .get(key)
            .is_none_or(|text| text.trim().is_empty())
}

/// MAP-552 (Q-2639): a menu choice whose event the rule left without any operation is left out, and the menu is looked
/// at again (rule 4), until nothing changes. A choice of an event that never had an operation stays, and so do the
/// buttons of a talk.
fn leave_out_emptied_choices(events: &mut [Event], dialogue: &Dialogue, missing: &mut MissingText) {
    loop {
        let emptied: BTreeSet<u32> = events
            .iter()
            .filter(|event| event.actions.is_empty() && missing.touched.contains(&event.id))
            .map(|event| event.id)
            .collect();
        let mut changed = false;
        for event in events.iter_mut() {
            let mut emptying = false;
            event.actions.retain_mut(|operation| {
                if operation.get("op").and_then(Value::as_str) != Some("menu") {
                    return true;
                }
                let Some(Value::Array(choices)) = operation.get_mut("choices") else {
                    return true;
                };
                let listed = choices.len();
                choices.retain(|choice| {
                    let menu_choice = choice
                        .get("label")
                        .and_then(Value::as_str)
                        .is_some_and(|label| label.starts_with("ko.quest_menu."));
                    let target = choice
                        .get("event")
                        .and_then(Value::as_integer)
                        .and_then(|target| u32::try_from(target).ok());
                    !(menu_choice && target.is_some_and(|target| emptied.contains(&target)))
                });
                let left = choices.len();
                if left == listed {
                    return true;
                }
                changed = true;
                for _ in left..listed {
                    missing.count(CHOICES_EMPTIED);
                }
                if left > 0 {
                    return true;
                }
                let text = operation
                    .get("text")
                    .and_then(Value::as_str)
                    .unwrap_or_default()
                    .to_owned();
                if text_missing(dialogue, &text) {
                    missing.count(MENUS_DROPPED);
                    emptying = true;
                    return false;
                }
                missing.count(MENUS_PLAIN);
                let portrait = operation.remove("portrait");
                *operation = op("say", [("style", "talk".into()), ("text", text.into())]);
                if let Some(portrait) = portrait {
                    operation.insert("portrait".into(), portrait);
                }
                true
            });
            if emptying {
                missing.touched.insert(event.id);
            }
        }
        if !changed {
            break;
        }
    }
}

/// MAP-552 (Q-2637): a run that stands for a talk with no page, and that with such runs alone leads back to its own
/// event, is dropped; the markers are removed.
fn break_textless_circles(events: &mut [Event], missing: &mut MissingText) {
    fn reaches(edges: &BTreeMap<u32, Vec<u32>>, from: u32, to: u32) -> bool {
        let mut seen = BTreeSet::new();
        let mut pending = vec![from];
        while let Some(at) = pending.pop() {
            if at == to {
                return true;
            }
            if seen.insert(at) {
                pending.extend(edges.get(&at).into_iter().flatten());
            }
        }
        false
    }
    let mut edges = BTreeMap::<u32, Vec<u32>>::new();
    for event in events {
        let id = event.id;
        event.actions.retain_mut(|operation| {
            if operation.remove(TEXTLESS_RUN).is_none() {
                return true;
            }
            let Some(target) = operation
                .get("event")
                .and_then(Value::as_integer)
                .and_then(|target| u32::try_from(target).ok())
            else {
                return true;
            };
            if reaches(&edges, target, id) {
                missing.count(CIRCLES_DROPPED);
                missing.touched.insert(id);
                return false;
            }
            edges.entry(id).or_default().push(target);
            true
        });
    }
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
    // MAP-552 (Q-2639): the source event and line of each converted event, for the texts' warnings.
    let mut sources = Vec::new();
    let mut missing = MissingText::default();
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
        // MAP-552 (Q-2074): the stock server accepts the event once an early-success condition holds.
        let tested = event
            .conditions
            .iter()
            .position(|statement| EARLY_SUCCESS.contains(&statement.verb.as_str()))
            .map_or(event.conditions.len(), |first| first + 1);
        if let Some(next) = event.conditions.get(tested) {
            warning(
                next.line,
                format!(
                    "MAP-552 (Q-2074): {} condition(s) after {} dropped; the stock server accepts the event once it \
                     holds",
                    event.conditions.len() - tested,
                    event.conditions[tested - 1].verb
                ),
            );
        }
        // MAP-552 (Q-2193): `CHECK_PROMOTION_ELIGIBLE` leaves `when`; the gate runs the event's own actions, moved to
        // a continuation.
        let gated = event.conditions[..tested]
            .iter()
            .any(|statement| statement.verb == PROMOTION_ELIGIBLE);
        let conditions = event.conditions[..tested]
            .iter()
            .filter(|statement| statement.verb != PROMOTION_ELIGIBLE)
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
        let mut emptying = false;
        let actions: Vec<_> = event
            .actions
            .iter()
            .filter_map(|statement| {
                // MAP-552 (Q-2074): the profile's quest-50 state bit carries the beginner byte.
                if statement.verb == "STATE_CHANGE" && statement.arg_i32(0) == 8 {
                    warning(
                        statement.line,
                        "MAP-552 (Q-2074): STATE_CHANGE 8 is covered by quest 50's state; nothing is converted".into(),
                    );
                    return None;
                }
                let converted = action(
                    statement,
                    &ids,
                    dialogue,
                    &mut |reason| warning(statement.line, reason),
                    &mut missing,
                );
                // MAP-552 (Q-2637): an action dropped for its missing text is counted with the talk changes.
                if converted.is_none() {
                    if std::mem::take(&mut missing.dropped) {
                        emptying = true;
                    } else {
                        *verbs.dropped_actions.entry(statement.verb.clone()).or_default() += 1;
                    }
                }
                converted
            })
            .collect();
        let holder = if gated { dialogue.next_continuation() } else { id };
        if emptying {
            missing.touched.insert(holder);
        }
        if gated {
            events.push(Event {
                id,
                conditions,
                actions: vec![op(
                    "rule",
                    [
                        ("name", PROMOTION_GATE_RULE.into()),
                        ("args", vec![i64::from(holder)].into()),
                    ],
                )],
                otherwise: None,
            });
            sources.push((event.id, event.line));
            events.push(Event {
                id: holder,
                conditions: Vec::new(),
                actions,
                otherwise: None,
            });
        } else {
            events.push(Event {
                id,
                conditions,
                actions,
                otherwise: None,
            });
        }
        sources.push((event.id, event.line));
    }
    break_textless_circles(&mut events, &mut missing);
    leave_out_emptied_choices(&mut events, dialogue, &mut missing);
    // MAP-499A: the texts are written once the talk the client has no text for is left out (Q-2637, Q-2639).
    for (event, &(source, line)) in events.iter().zip(&sources) {
        for operation in &event.actions {
            let text = operation.get("text").and_then(Value::as_str);
            let pages = operation
                .get("pages")
                .and_then(Value::as_array)
                .into_iter()
                .flatten()
                .filter_map(Value::as_str);
            let labels = operation
                .get("choices")
                .and_then(Value::as_array)
                .into_iter()
                .flatten()
                .filter_map(|choice| choice.get("label").and_then(Value::as_str));
            for key in text.into_iter().chain(pages).chain(labels) {
                if let Some(&(_, literal)) = [SAY_OK, SAY_UPPER].iter().find(|(id, _)| *id == key) {
                    strings.insert(key.into(), literal.into());
                    continue;
                }
                if !dialogue.strings.contains_key(key) && !strings.contains_key(key) {
                    warn(format!(
                        "{}:{line}: event {source}: MAP-499A missing text {key}",
                        ko_formats::paths::slash(file)
                    ));
                    strings.insert(key.into(), String::new());
                }
            }
        }
    }
    for (kind, count) in missing.counts {
        *verbs.missing_text.entry(kind).or_default() += count;
    }
    events
}

/// MAP-552 (Q-2193): the condition the promotion gate replaces.
const PROMOTION_ELIGIBLE: &str = "CHECK_PROMOTION_ELIGIBLE";

/// MAP-552 (Q-2193): the promotion chain's first event, P, in `events/global.csevt` (the top 1,024 ids are the
/// converter's generated events).
pub(super) const PROMOTION_CHAIN: u32 = 4_294_966_272;

/// MAP-552 (Q-2193): the chain's events after P, one per novice class.
const PROMOTION_CHAIN_STEPS: u32 = 8;

/// MAP-552 (Q-2193): a promotion line, warrior, rogue, mage and priest: its talk prefix x (talk x001, x002, …), its
/// quest, its two novice classes and what its master class costs (items with counts, and money).
struct PromotionLine {
    talk: i64,
    quest: i64,
    novices: [i64; 2],
    items: &'static [(i64, i64)],
    money: i64,
}

/// MAP-552 (Q-2193): the three items every line takes ten of.
const PROMOTION_SHARED: [(i64, i64); 3] = [(389_074_000, 10), (389_075_000, 10), (389_076_000, 10)];

const PROMOTION_LINES: [PromotionLine; 4] = [
    PromotionLine {
        talk: 6,
        quest: 1,
        novices: [105, 205],
        items: &[
            (320_410_011, 1),
            (320_410_012, 1),
            (320_410_013, 1),
            PROMOTION_SHARED[0],
            PROMOTION_SHARED[1],
            PROMOTION_SHARED[2],
        ],
        money: 0,
    },
    PromotionLine {
        talk: 7,
        quest: 2,
        novices: [107, 207],
        items: &[
            (379_040_000, 1),
            (379_041_000, 1),
            (379_042_000, 1),
            (379_014_000, 10),
            PROMOTION_SHARED[0],
            PROMOTION_SHARED[1],
            PROMOTION_SHARED[2],
        ],
        money: 0,
    },
    PromotionLine {
        talk: 8,
        quest: 3,
        novices: [109, 209],
        items: &[
            (330_310_014, 1),
            (379_043_000, 50),
            (379_044_000, 50),
            (379_045_000, 1),
            (379_046_000, 1),
            (379_014_000, 10),
            PROMOTION_SHARED[0],
            PROMOTION_SHARED[1],
            PROMOTION_SHARED[2],
        ],
        money: 0,
    },
    PromotionLine {
        talk: 9,
        quest: 4,
        novices: [111, 211],
        items: &[
            (379_047_000, 1),
            PROMOTION_SHARED[0],
            PROMOTION_SHARED[1],
            PROMOTION_SHARED[2],
        ],
        money: 10_000_000,
    },
];

/// The talk `x0nn` of a promotion line (`talk` x, `n` 1 – 11).
fn line_talk(talk: i64, n: i64) -> String {
    format!("ko.quest_talk.{}", talk * 1000 + n)
}

/// A talk with no choices' events, as MAP-552's `SAY` row converts it: `text` and its `pages`.
fn say(text: String, pages: Vec<String>) -> Fields {
    let choice = |(label, _): (&str, &str)| Value::Table(Fields::from_iter([("label".into(), label.into())]));
    let mut operation = op(
        "menu",
        [
            ("style", "talk".into()),
            ("text", text.into()),
            ("choices", vec![choice(SAY_OK), choice(SAY_UPPER)].into()),
        ],
    );
    if !pages.is_empty() {
        operation.insert(
            "pages".into(),
            pages.into_iter().map(Value::from).collect::<Vec<_>>().into(),
        );
    }
    operation
}

/// Whether any of `events` calls the rule `name`.
pub(super) fn calls_rule(events: &[Event], name: &str) -> bool {
    events.iter().any(|event| {
        event.actions.iter().any(|action| {
            action.get("op").and_then(Value::as_str) == Some("rule")
                && action.get("name").and_then(Value::as_str) == Some(name)
        })
    })
}

/// MAP-552 (Q-2193): whether `events` hold a `PROMOTE_USER`, which runs the promotion chain.
pub(super) fn runs_promotion_chain(events: &[Event]) -> bool {
    events.iter().any(|event| {
        event.actions.iter().any(|action| {
            action.get("name").and_then(Value::as_str) == Some(PROMOTION_GATE_RULE)
                && action
                    .get("args")
                    .and_then(Value::as_array)
                    .and_then(|args| args.first())
                    .and_then(Value::as_integer)
                    == Some(i64::from(PROMOTION_CHAIN))
        })
    })
}

/// MAP-552 (Q-2193): the promotion chain, the stock server's `PROMOTE_USER`: P runs P + 1; P + k, for the k-th novice
/// class in line order, holds when the character is that class and the bag holds the line's items (and the money),
/// and takes them, changes the class to the next, says the talk x005 and sets the line's quest done; otherwise it
/// runs P + k + 1, and nothing follows P + 8. The texts it says are added to `strings` as `SAY` adds them.
pub(super) fn promotion_chain(dialogue: &Dialogue, strings: &mut BTreeMap<String, String>) -> Vec<Event> {
    let mut events = vec![Event {
        id: PROMOTION_CHAIN,
        conditions: Vec::new(),
        actions: vec![op("run", [("event", i64::from(PROMOTION_CHAIN + 1).into())])],
        otherwise: None,
    }];
    let mut id = PROMOTION_CHAIN;
    for line in &PROMOTION_LINES {
        for novice in line.novices {
            id += 1;
            let mut conditions = vec![op("class", [("in", vec![novice].into())])];
            let mut actions = Vec::new();
            for &(item, count) in line.items {
                conditions.push(op(
                    "item",
                    [
                        ("item", item.into()),
                        ("min", count.into()),
                        ("areas", "bag".into()),
                    ],
                ));
                actions.push(op("take_item", [("item", item.into()), ("count", count.into())]));
            }
            if line.money > 0 {
                conditions.push(op("money", [("min", line.money.into())]));
                actions.push(op("take_money", [("amount", line.money.into())]));
            }
            actions.push(op("class_change", [("to", (novice + 1).into())]));
            actions.push(say(line_talk(line.talk, 5), Vec::new()));
            actions.push(op(
                "quest_set",
                [
                    ("quest", line.quest.into()),
                    ("status", "done".into()),
                    ("step", 1.into()),
                ],
            ));
            events.push(Event {
                id,
                conditions,
                actions,
                otherwise: (id < PROMOTION_CHAIN + PROMOTION_CHAIN_STEPS).then_some(id + 1),
            });
        }
    }
    promotion_texts(dialogue, strings, &[5]);
    events
}

/// The texts `ns` (talk x0nn of every line) and the two choice labels, added to `strings` as `SAY` adds them.
fn promotion_texts(dialogue: &Dialogue, strings: &mut BTreeMap<String, String>, ns: &[i64]) {
    for (label, literal) in [SAY_OK, SAY_UPPER] {
        strings.insert(label.into(), literal.into());
    }
    for line in &PROMOTION_LINES {
        for &n in ns {
            let key = line_talk(line.talk, n);
            if !dialogue.strings.contains_key(&key) {
                strings.entry(key).or_default();
            }
        }
    }
}

/// MAP-552 (Q-2193): the texts the promotion rules say, added to `strings` when `events` call them.
pub(super) fn promotion_rule_texts(
    events: &[Event],
    dialogue: &Dialogue,
    strings: &mut BTreeMap<String, String>,
) {
    if calls_rule(events, PROMOTION_GATE_RULE) {
        promotion_texts(dialogue, strings, &[1, 6]);
    }
    if calls_rule(events, GIVE_PROMOTION_QUEST_RULE) {
        promotion_texts(dialogue, strings, &[2, 11]);
    }
}

/// CONV-076 (Q-2357): the quests the event sets name, in their `quest` conditions and `quest_set` actions.
pub(super) fn quests_named(package: &crate::writer::Package) -> FormatResult<BTreeSet<i64>> {
    let mut quests = BTreeSet::new();
    for id in package.ids().filter(|id| id.as_str().starts_with("events/")) {
        let Some(asset) = package.peek(id.as_str()) else {
            continue;
        };
        for event in EventSet::from_slice(&asset.bytes)?.events {
            let named = |operation: &Fields, kind: &str| {
                (operation.get("op").and_then(Value::as_str) == Some(kind))
                    .then(|| operation.get("quest").and_then(Value::as_integer))
                    .flatten()
            };
            quests.extend(
                event
                    .conditions
                    .iter()
                    .filter_map(|condition| named(condition, "quest")),
            );
            quests.extend(
                event
                    .actions
                    .iter()
                    .filter_map(|action| named(action, "quest_set")),
            );
        }
    }
    Ok(quests)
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
    // ITM-002A (Q-2198): an event's item number, variant included, is held unless it is unknown by ITM-002.
    let holds_item =
        |id: i64| u32::try_from(id).is_ok_and(|id| super::items::resolves_item_number(items.as_ref(), id));
    let single = |id: i64| {
        u32::try_from(id).is_ok_and(|id| {
            items.as_ref().and_then(|items| items.get(id)).is_some_and(|row| {
                matches!(
                    row.get("stack_max"),
                    Some(cs_formats::table::Value::UInt(1) | cs_formats::table::Value::Int(1))
                )
            })
        })
    };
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
        changes.extend(
            counts_of_items_that_do_not_stack(&set.events, &single)
                .into_iter()
                .map(|reason| (id.to_string(), reason)),
        );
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
/// item or quest the package does not hold converts to `never`; a `take_item`, `give_item` or `name_change` of such an
/// item converts to `stop`; nothing else in the event changes. Returns one reason per change.
///
/// Quest states aside (Q-2074): a `quest` condition on one client state ([`QUEST_STATES`]) of a quest the package
/// lacks reads the variable `ko.quest.<q>` at that state instead, and a `quest_set` of one sets it.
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
            let op_name = condition.get("op").and_then(Value::as_str);
            if op_name == Some("quest")
                && let Some(quest) = lacks(condition, "quest", holds_quest)
                && let Some(state) = client_state(condition)
            {
                let mut variable = op(
                    "var",
                    [
                        ("name", format!("ko.quest.{quest}").into()),
                        ("min", state.into()),
                        ("max", state.into()),
                    ],
                );
                if let Some(not) = condition.get("not") {
                    variable.insert("not".into(), not.clone());
                }
                reasons.push(format!(
                    "MAP-552 (Q-2074): event {}: quest {quest} is not in the package; its state is the variable \
                     ko.quest.{quest}",
                    event.id
                ));
                *condition = variable;
                continue;
            }
            // MAP-552 (Q-2189): `CHECK_NOEXIST_ITEM` of an item the item table lacks always holds.
            if op_name == Some("item")
                && condition.get("not").and_then(Value::as_bool) == Some(true)
                && let Some(missing) = lacks(condition, "item", holds_item)
            {
                reasons.push(format!(
                    "MAP-552 (Q-2189): event {}: item {missing} is not in the package; CHECK_NOEXIST_ITEM always holds",
                    event.id
                ));
                *condition = op("always", []);
                continue;
            }
            let missing = match op_name {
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
            if name == "quest_set"
                && let Some(quest) = lacks(action, "quest", holds_quest)
                && let Some(state) = action
                    .get("status")
                    .and_then(Value::as_str)
                    .and_then(|status| QUEST_SET_STATES.iter().position(|&s| s == status))
            {
                reasons.push(format!(
                    "MAP-552 (Q-2074): event {}: quest {quest} is not in the package; SAVE_EVENT sets the variable \
                     ko.quest.{quest}",
                    event.id
                ));
                *action = op(
                    "set_var",
                    [
                        ("name", format!("ko.quest.{quest}").into()),
                        ("value", i64::try_from(state).expect("five states").into()),
                    ],
                );
                continue;
            }
            // A `name_change`, which uses up its item (NQS-022), converts as a `take_item` does (MAP-899's offer event
            // where the package lacks the name-change item: its `item` condition is already `never`).
            if matches!(name.as_str(), "give_item" | "take_item" | "name_change")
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

/// MAP-552 (Q-2074): each `HOWMUCH_ITEM` (an `item` condition on the bag) of at least 2 of an item that does not
/// stack, reported: the stock server reads one bag place, which holds one, so it never holds there.
fn counts_of_items_that_do_not_stack(events: &[Event], single: &dyn Fn(i64) -> bool) -> Vec<String> {
    let mut reasons = Vec::new();
    for event in events {
        for condition in &event.conditions {
            if condition.get("op").and_then(Value::as_str) == Some("item")
                && condition.get("areas").and_then(Value::as_str) == Some("bag")
                && let Some(item) = condition.get("item").and_then(Value::as_integer)
                && let Some(min) = condition.get("min").and_then(Value::as_integer)
                && min >= 2
                && single(item)
            {
                reasons.push(format!(
                    "MAP-552 (Q-2074): event {}: HOWMUCH_ITEM of at least {min} of item {item}, which does not \
                     stack: the stock server reads one bag place and never holds; here the bag's places are summed",
                    event.id
                ));
            }
        }
    }
    reasons
}

/// The client state (0 – 4) a `quest` condition tests, when it tests one of [`QUEST_STATES`] and no step.
fn client_state(condition: &Fields) -> Option<i64> {
    if condition.contains_key("step_min") || condition.contains_key("step_max") {
        return None;
    }
    let status: Vec<&str> = condition
        .get("status")?
        .as_array()?
        .iter()
        .map(Value::as_str)
        .collect::<Option<_>>()?;
    let state = QUEST_STATES
        .iter()
        .position(|&states| states == status.as_slice())?;
    i64::try_from(state).ok()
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
    if uses_rule(package, COUPON_RULE)? {
        package.add(vec![crate::asset::ValidatedAsset::new(coupon_rule(&codes)?)?])?;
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

/// MAP-552 "The script rules" (Q-2074): the rules of `profile/rules/ko_script.luau`.
const ROLL_DICE_RULE: &str = "ko_roll_dice";
const STAT_TOTAL_RULE: &str = "ko_stat_total";
const SKILL_TOTAL_RULE: &str = "ko_skill_total";
const PROMOTE_NOVICE_RULE: &str = "ko_promote_novice";
pub(super) const CLAN_CHIEF_RULE: &str = "ko_clan_chief";
const LOYALTY_RULE: &str = "ko_loyalty";
const CLAN_GRADE_RULE: &str = "ko_clan_grade";
const PROMOTION_GATE_RULE: &str = "ko_promotion_gate";
const GIVE_PROMOTION_QUEST_RULE: &str = "ko_give_promotion_quest";
const CHANGE_LOYALTY_RULE: &str = "ko_change_loyalty";
const CLAN_KNIGHT_RULE: &str = "ko_clan_knight";
const CLAN_RANKING_RULE: &str = "ko_clan_ranking";
/// MAP-910 (PRM-020): the account's premium kind within [lo, hi], 0 without.
pub(super) const PREMIUM_RULE: &str = "ko_premium";

/// The duty number of a clan's chief, as the converted profile's `clans.chief_duty` gives it.
const CHIEF_DUTY: u8 = 1;

/// 51q §5.4: each base class and its novice class, the first of its two next classes.
const NOVICE_CLASSES: [(u16, u16); 8] = [
    (101, 105),
    (102, 107),
    (103, 109),
    (104, 111),
    (201, 205),
    (202, 207),
    (203, 209),
    (204, 211),
];

/// MAP-552 "The script rules" (Q-2074): `profile/rules/ko_script.luau`, with only the rules a written event set
/// names, or none when it names none.
pub(super) fn write_script_rules(package: &mut crate::writer::Package) -> FormatResult<()> {
    let mut used = Vec::new();
    for name in [
        ROLL_DICE_RULE,
        STAT_TOTAL_RULE,
        SKILL_TOTAL_RULE,
        PROMOTE_NOVICE_RULE,
        CLAN_CHIEF_RULE,
        LOYALTY_RULE,
        CLAN_GRADE_RULE,
        PROMOTION_GATE_RULE,
        GIVE_PROMOTION_QUEST_RULE,
        CHANGE_LOYALTY_RULE,
        CLAN_KNIGHT_RULE,
        CLAN_RANKING_RULE,
        PREMIUM_RULE,
    ] {
        if uses_rule(package, name)? {
            used.push(name);
        }
    }
    let quests: BTreeSet<i64> = crate::profile::skill_tables::package_rows(package, "quests")?
        .iter()
        .filter_map(|row| row.get("id")?.as_integer())
        .collect();
    if let Some(asset) = script_rules(&used, &quests)? {
        package.add(vec![crate::asset::ValidatedAsset::new(asset)?])?;
    }
    Ok(())
}

/// The chunk of [`write_script_rules`], holding the rules `names`; none for no names. `quests` are the quests the
/// package holds: a promotion quest it lacks is the variable `ko.quest.<q>` (Q-2074).
fn script_rules(names: &[&str], quests: &BTreeSet<i64>) -> FormatResult<Option<Asset>> {
    if names.is_empty() {
        return Ok(None);
    }
    let signature = "function(character, npc, args, answer, rng)";
    let mut script = String::new();
    if names.contains(&PROMOTE_NOVICE_RULE) {
        script.push_str("local novice = {");
        for (from, to) in NOVICE_CLASSES {
            script.push_str(&format!(" [{from}] = {to},"));
        }
        script.push_str(" }\n\n");
    }
    if names.contains(&PROMOTION_GATE_RULE) || names.contains(&GIVE_PROMOTION_QUEST_RULE) {
        // MAP-552 (Q-2193): each line's novice and master classes, by its talk prefix x; a talk as `SAY` converts it.
        for (table, classes) in [("novice_line", 0), ("master_line", 1)] {
            script.push_str(&format!("local {table} = {{"));
            for line in &PROMOTION_LINES {
                for novice in line.novices {
                    script.push_str(&format!(" [{}] = {},", novice + classes, line.talk));
                }
            }
            script.push_str(" }\n");
        }
        script.push_str(&format!(
            "local function say(talk, pages)\n    \
             local menu = {{ op = \"menu\", style = \"talk\", text = \"ko.quest_talk.\" .. talk, choices = {{ \
             {{ label = \"{}\" }}, {{ label = \"{}\" }} }} }}\n    \
             if pages ~= nil then\n        menu.pages = pages\n    end\n    return menu\nend\n\n",
            SAY_OK.0, SAY_UPPER.0
        ));
    }
    script.push_str("return {\n");
    for &name in names {
        let body = match name {
            // Actions: `session.ko.dice` from 1 to n (Q-2075's `rng:rand`, inclusive).
            ROLL_DICE_RULE => "    return { { op = \"set_var\", name = \"session.ko.dice\", value = rng:rand(1, args[1]) } }".to_owned(),
            // The five creation stats plus the free stat points, within [lo, hi].
            STAT_TOTAL_RULE => "    local s = character.base_stats\n    \
                 local total = s.str + s.sta + s.dex + s.int + s.cha + s.free_stat_points\n    \
                 return total >= args[1] and total <= args[2]"
                .to_owned(),
            // The points spent on skill pages 5 – 8 plus the free skill points, within [lo, hi].
            SKILL_TOTAL_RULE => "    local pages = character.skill_pages or {}\n    \
                 local total = character.base_stats.free_skill_points\n    \
                 for page = 5, 8 do\n        total += pages[tostring(page)] or 0\n    end\n    \
                 return total >= args[1] and total <= args[2]"
                .to_owned(),
            // Actions: a base class to its novice class; nothing for other classes.
            PROMOTE_NOVICE_RULE => "    local to = novice[character.class]\n    \
                 if to == nil then\n        return {}\n    end\n    \
                 return { { op = \"class_change\", to = to } }"
                .to_owned(),
            CLAN_CHIEF_RULE => format!(
                "    return character.clan ~= nil and character.clan.duty == {CHIEF_DUTY}"
            ),
            // MAP-552 (Q-2189): the character's national points, the total, within [lo, hi].
            LOYALTY_RULE => "    return character.points >= args[1] and character.points <= args[2]".to_owned(),
            // MAP-552 (Q-2189, Q-2193): n national points, or nothing in the zone where the stock server does nothing.
            CHANGE_LOYALTY_RULE => "    if character.zone == args[2] then\n        return {}\n    end\n    \
                 return { { op = \"national_points\", amount = args[1] } }"
                .to_owned(),
            // MAP-552 (Q-2213): in a clan whose tier is exactly 2 (knights).
            CLAN_KNIGHT_RULE => "    return character.clan ~= nil and character.clan.tier == 2".to_owned(),
            // MAP-552 (Q-2213): in a clan whose ranking place is within [lo, hi].
            CLAN_RANKING_RULE => "    return character.clan ~= nil and character.clan.ranking >= args[1] and \
                 character.clan.ranking <= args[2]"
                .to_owned(),
            // MAP-910 (PRM-020): the account's premium kind, 0 without, within [lo, hi].
            PREMIUM_RULE => "    local kind = character.premium or 0\n    \
                 return kind >= args[1] and kind <= args[2]"
                .to_owned(),
            // MAP-552 (Q-2189): in a clan whose grade is within [lo, hi].
            CLAN_GRADE_RULE => "    return character.clan ~= nil and character.clan.grade >= args[1] and \
                 character.clan.grade <= args[2]"
                .to_owned(),
            // MAP-552 (Q-2193): a master class hears its line's x006; at a line's master NPC (types 73 – 76) that
            // line's novice at level 60 or more goes on to e and anyone else hears the line's x001; at any other
            // NPC the run goes on to e.
            PROMOTION_GATE_RULE => "    local master = master_line[character.class]\n    \
                 if master ~= nil then\n        return { say(master * 1000 + 6) }\n    end\n    \
                 local kind = if npc ~= nil then npc.type else nil\n    \
                 if kind ~= nil and kind >= 73 and kind <= 76 then\n        \
                 local line = kind - 67\n        \
                 if novice_line[character.class] == line and character.level >= 60 then\n            \
                 return { { op = \"run\", event = args[1] } }\n        end\n        \
                 return { say(line * 1000 + 1) }\n    end\n    \
                 return { { op = \"run\", event = args[1] } }"
                .to_owned(),
            // MAP-552 (Q-2193): a novice hears its line's x002 and x011 and takes the line's quest when it has none.
            GIVE_PROMOTION_QUEST_RULE => {
                let paged = if format_takes_pages() {
                    "say(line * 1000 + 2, { \"ko.quest_talk.\" .. (line * 1000 + 11) })"
                } else {
                    "say(line * 1000 + 2)"
                };
                let held: Vec<String> = PROMOTION_LINES
                    .iter()
                    .filter(|line| quests.contains(&line.quest))
                    .map(|line| format!("[{}] = true", line.quest))
                    .collect();
                format!(
                    "    local line = novice_line[character.class]\n    \
                     if line == nil then\n        return {{}}\n    end\n    \
                     local actions = {{ {paged} }}\n    \
                     local quest = line - 5\n    \
                     local held = {{ {} }}\n    \
                     if held[quest] then\n        \
                     if character.quests[tostring(quest)] == nil then\n            \
                     table.insert(actions, {{ op = \"quest_set\", quest = quest, status = \"active\", step = 1 }})\n        \
                     end\n    else\n        \
                     local name = \"ko.quest.\" .. quest\n        \
                     local state = character.vars[name]\n        \
                     if state == nil or state == {NONE} then\n            \
                     table.insert(actions, {{ op = \"set_var\", name = name, value = {ACTIVE} }})\n        \
                     end\n    end\n    \
                     return actions",
                    held.join(", "),
                    NONE = QUEST_SET_STATES.iter().position(|&s| s == "none").expect("none"),
                    ACTIVE = QUEST_SET_STATES.iter().position(|&s| s == "active").expect("active"),
                )
            }
            _ => unreachable!("a script rule"),
        };
        script.push_str(&format!("    {name} = {signature}\n{body}\n    end,\n"));
    }
    script.push_str("}\n");
    Ok(Some(Asset {
        id: "profile/rules/ko_script.luau".parse()?,
        kind: AssetKind::Script,
        role: Role::Server,
        bytes: script.into_bytes(),
    }))
}

/// The condition rule MAP-552's `CHECK_EDITBOX` names.
const COUPON_RULE: &str = "ko_coupon_unlisted";

/// Whether any written event set calls the rule `name`, in a condition or an action at any depth.
fn uses_rule(package: &crate::writer::Package, name: &str) -> FormatResult<bool> {
    fn calls(value: &Value, name: &str) -> bool {
        match value {
            Value::Table(table) => {
                (table.get("op").and_then(Value::as_str) == Some("rule")
                    && table.get("name").and_then(Value::as_str) == Some(name))
                    || table.values().any(|value| calls(value, name))
            }
            Value::Array(values) => values.iter().any(|value| calls(value, name)),
            _ => false,
        }
    }
    for id in package.ids().filter(|id| id.as_str().starts_with("events/")) {
        let Some(asset) = package.asset(id) else {
            continue;
        };
        let set: Fields = toml::from_str(&String::from_utf8_lossy(&asset.bytes))?;
        if calls(&Value::Table(set), name) {
            return Ok(true);
        }
    }
    Ok(false)
}

/// MAP-552 "The coupon rule" (Q-2068): `profile/rules/ko_coupon.luau`, server only, returning
/// `{ ko_coupon_unlisted = f }`, an NQS-025 condition rule: the last text answer, cut to its first 20 bytes, is
/// unlisted when it is not exactly one of the coupon list's distinct serials, held here as a constant set (empty
/// without a list, so every answer is unlisted).
fn coupon_rule(serials: &BTreeSet<String>) -> FormatResult<Asset> {
    // Every byte that is not a letter or a digit is a decimal escape, so a serial is always one literal.
    let literal = |serial: &str| -> String {
        serial
            .bytes()
            .map(|byte| {
                if byte.is_ascii_alphanumeric() {
                    char::from(byte).to_string()
                } else {
                    format!("\\{byte:03}")
                }
            })
            .collect()
    };
    let mut script = String::from("local serials = {\n");
    for serial in serials {
        script.push_str(&format!("    [\"{}\"] = true,\n", literal(serial)));
    }
    script.push_str(
        "}\n\nreturn {ko_coupon_unlisted = function(character, npc, args, answer, rng)\n    \
         return not serials[string.sub(answer, 1, 20)]\nend}\n",
    );
    Ok(Asset {
        id: "profile/rules/ko_coupon.luau".parse()?,
        kind: AssetKind::Script,
        role: Role::Server,
        bytes: script.into_bytes(),
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    fn written(conditions: Vec<Fields>) -> Vec<Fields> {
        let event = Event {
            id: 1,
            conditions,
            actions: vec![op("run", [("event", 2.into())])],
            otherwise: None,
        };
        let bytes = asset("events/21.csevt", vec![event]).unwrap().bytes;
        EventSet::from_slice(&bytes).unwrap().events.remove(0).conditions
    }

    fn classes(list: &[i64], not: bool) -> Fields {
        class_condition(list, not)
    }

    /// 52's exact class lists (Q-2299): a written class list holds for exactly its classes, negated or inside an `any`,
    /// through the event file format; a list its lines leave nothing to add to is kept as it was; and writing the
    /// written events again changes nothing.
    #[test]
    fn q_2299_class_lists_are_exact() {
        let every: Vec<i64> = crate::items::class_ids().map(i64::from).collect();
        let lists: [&[i64]; 6] = [
            &[101, 102, 103, 104, 201, 202, 203, 204],
            &[101, 105],
            &[102, 107, 108],
            &[105, 205],
            &[106, 211],
            &[203],
        ];
        for list in lists {
            for not in [false, true] {
                let once = written(vec![classes(list, not)]);
                for &class in &every {
                    assert_eq!(
                        class_conditions_hold(&once, class),
                        list.contains(&class) != not,
                        "{list:?} {not} {class}"
                    );
                }
                assert_eq!(written(once.clone()), once, "{list:?} {not}");
                // Inside an `any`, beside a condition that never holds.
                let mut any = op("any", []);
                let parts = vec![Value::Table(op("never", [])), Value::Table(classes(list, not))];
                any.insert("any".into(), parts.into());
                let nested = written(vec![any]);
                let parts = nested[0]["any"].as_array().unwrap();
                let inner = parts
                    .iter()
                    .filter_map(Value::as_table)
                    .find(|part| part["op"].as_str() != Some("never"));
                for &class in &every {
                    assert_eq!(
                        class_conditions_hold(std::slice::from_ref(inner.unwrap()), class),
                        list.contains(&class) != not,
                        "any {list:?} {not} {class}"
                    );
                }
                assert_eq!(written(nested.clone()), nested, "any {list:?} {not}");
            }
        }
        // The forms: the base classes are followed by the exclusion of their promotions; a base and its first
        // promotion refuse the master; promotions alone stay one condition.
        let bases = written(vec![classes(lists[0], false)]);
        assert_eq!(bases.len(), 2);
        assert_eq!(
            bases[1],
            classes(
                &[
                    105, 106, 107, 108, 109, 110, 111, 112, 205, 206, 207, 208, 209, 210, 211, 212
                ],
                true
            )
        );
        assert_eq!(
            written(vec![classes(&[101, 105], false)])[1],
            classes(&[106], true)
        );
        assert_eq!(
            written(vec![classes(&[105, 205], false)]),
            [classes(&[105, 205], false)]
        );
        let negated = written(vec![classes(&[101], true)]);
        assert_eq!(negated.len(), 1);
        assert_eq!(negated[0]["op"].as_str(), Some("any"));
    }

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
        assert!(verbs.dropped_actions.is_empty());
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
        // Q-2074: row 23's exchange event, X(23) = 2^31 + 8 × 23.
        assert_eq!(
            set.events[1].actions.last().unwrap(),
            &op("run", [("event", (2_147_483_648_i64 + 184).into())])
        );
    }

    /// MAP-552 "Names the package lacks" with ITM-002A (Q-2198): a package's events keep an item number that resolves by
    /// ITM-001, a variant of a base row with a variant set included; only an unknown number is rewritten.
    #[test]
    fn itm_002a_q_2198_events_keep_variant_item_numbers() {
        use cs_formats::table::{ColumnDef, IntType, ScalarType, Schema};
        let schema = Schema::new(vec![
            ColumnDef::scalar("id", ScalarType::int(IntType::U32)).key(),
            ColumnDef::scalar("variant_set", ScalarType::int(IntType::U16)).nullable(),
        ])
        .unwrap();
        let row = |id: i64, set: Option<i64>| {
            let mut row = Fields::from_iter([("id".into(), id.into())]);
            if let Some(set) = set {
                row.insert("variant_set".into(), set.into());
            }
            row
        };
        let mut package = crate::writer::Package::default();
        package
            .add(vec![
                crate::items::compile_items(
                    "items",
                    cs_pack_core::Role::Both,
                    &schema,
                    vec![row(120_510_000, Some(3)), row(379_076_000, None)],
                )
                .unwrap(),
            ])
            .unwrap();
        let event = Event {
            id: 7021,
            conditions: vec![op("item", [("item", 120_510_167.into()), ("min", 1.into())])],
            actions: vec![
                op("give_item", [("item", 120_510_167.into()), ("count", 1.into())]),
                op("take_item", [("item", 379_076_000.into()), ("count", 1.into())]),
                op("give_item", [("item", 379_076_001.into()), ("count", 1.into())]),
            ],
            otherwise: None,
        };
        package
            .add(vec![
                crate::asset::ValidatedAsset::new(asset("events/21.csevt", vec![event]).unwrap()).unwrap(),
            ])
            .unwrap();
        let changes = drop_names_the_package_lacks(&mut package).unwrap();
        let reasons: Vec<_> = changes.iter().map(|(_, reason)| reason.as_str()).collect();
        assert_eq!(reasons.len(), 1, "{reasons:?}");
        assert!(reasons[0].contains("379076001"), "{reasons:?}");
        let id = "events/21.csevt".parse().unwrap();
        let set = EventSet::from_slice(&package.asset(&id).unwrap().bytes).unwrap();
        assert_eq!(set.events[0].conditions[0].get("op"), Some(&Value::from("item")));
        assert_eq!(
            set.events[0].actions[0].get("op"),
            Some(&Value::from("give_item"))
        );
        assert_eq!(
            set.events[0].actions[1].get("op"),
            Some(&Value::from("take_item"))
        );
        assert_eq!(set.events[0].actions[2].get("op"), Some(&Value::from("stop")));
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
                // A step is no client state, so this one never holds (Q-2074's variables aside).
                op(
                    "quest",
                    [
                        ("quest", 5.into()),
                        ("status", vec!["done"].into()),
                        ("step_min", 2.into()),
                    ],
                ),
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
                op("name_change", [("kind", "character".into()), ("item", 99.into())]),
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
        assert_eq!(ops(&event.actions), ["give_item", "stop", "stop", "give_money"]);
        assert_eq!(reasons.len(), 5);
        assert_eq!(
            reasons[0],
            "MAP-552 (Q-2067): event 7020: quest 5 is not in the package; the condition never holds"
        );
        assert_eq!(
            reasons[3],
            "MAP-552 (Q-2067): event 7020: item 99 of take_item is not in the package; the action stops the run"
        );
        assert_eq!(
            reasons[4],
            "MAP-552 (Q-2067): event 7020: item 99 of name_change is not in the package; the action stops the run"
        );
    }

    /// MAP-552 (Q-2074): a quest the package lacks keeps its client state in `ko.quest.<q>`: `CHECK_EXIST_EVENT` and
    /// `CHECK_NOEXIST_EVENT` read it at that state (0 too, for `none` or `available`), and `SAVE_EVENT` sets it.
    #[test]
    fn q_2074_quest_states_of_quests_the_package_lacks_are_variables() {
        let (events, _, _, verbs) = convert_older(
            b"EVENT 30\nA CHECK_EXIST_EVENT 64 0\nA CHECK_NOEXIST_EVENT 64 2\nA CHECK_EXIST_EVENT 50 3\n\
             E SAVE_EVENT 64 1\nE SAVE_EVENT 50 2\nE SAVE_EVENT 64 9\nEND\n",
            false,
        );
        assert_eq!(
            verbs.dropped_actions,
            BTreeMap::from([("SAVE_EVENT".to_owned(), 1)])
        );
        let mut events = events;
        let reasons = rewrite_names_lacking(&mut events, &|_| true, &|id| id == 50);
        let event = &events[0];
        let var = |name: &str, state: i64, not: Option<bool>| {
            let mut variable = op(
                "var",
                [
                    ("name", name.into()),
                    ("min", state.into()),
                    ("max", state.into()),
                ],
            );
            if let Some(not) = not {
                variable.insert("not".into(), not.into());
            }
            variable
        };
        assert_eq!(
            event.conditions,
            [
                var("ko.quest.64", 0, None),
                var("ko.quest.64", 2, Some(true)),
                op("quest", [("quest", 50.into()), ("status", vec!["ready"].into())]),
            ]
        );
        assert_eq!(
            event.actions,
            [
                op("set_var", [("name", "ko.quest.64".into()), ("value", 1.into())]),
                op(
                    "quest_set",
                    [
                        ("quest", 50.into()),
                        ("status", "done".into()),
                        ("step", 1.into())
                    ],
                ),
            ]
        );
        assert_eq!(reasons.len(), 3);
        assert_eq!(
            reasons[2],
            "MAP-552 (Q-2074): event 30: quest 64 is not in the package; SAVE_EVENT sets the variable ko.quest.64"
        );
    }

    /// MAP-552 (Q-2074): a bag count of at least 2 of an item that does not stack is reported; one of 1, one of a
    /// stacking item and an `item` condition on other places are not.
    #[test]
    fn q_2074_bag_counts_of_items_that_do_not_stack_are_reported() {
        let (events, _, _, _) = convert_older(
            b"EVENT 33\nA HOWMUCH_ITEM 5 2 9\nA HOWMUCH_ITEM 5 1 9\nA HOWMUCH_ITEM 6 3 9\nA CHECK_EXIST_ITEM 5 4\nEND\n",
            false,
        );
        let reasons = counts_of_items_that_do_not_stack(&events, &|id| id == 5);
        assert_eq!(
            reasons,
            [
                "MAP-552 (Q-2074): event 33: HOWMUCH_ITEM of at least 2 of item 5, which does not stack: the stock server \
              reads one bag place and never holds; here the bag's places are summed"
            ]
        );
    }

    /// MAP-552 (Q-2189, Q-2193): `ZONE_CHANGE_PARTY` and `ZONE_CHANGE_CLAN` land as `ZONE_CHANGE` does, for the party
    /// or for the clan in the converted zones below stock zone 30; a clan one with no such zone is dropped, warned and
    /// counted. `ROB_ALLITEM_PARTY i` empties the first carried place holding i of every party member, and
    /// `CHANGE_LOYALTY n` is `ko_change_loyalty` with n and stock zone 48's converted zone (0 when not converted). The
    /// set is written by the pinned format.
    #[test]
    fn q_2193_party_clan_and_loyalty_verbs() {
        let source = b"EVENT 35\nE ZONE_CHANGE_PARTY 21 812 433\nE ZONE_CHANGE_CLAN 21 1 2\nE ZONE_CHANGE_CLAN 99 1 1\n\
              E ROB_ALLITEM_PARTY 379\nE CHANGE_LOYALTY 50\nE CHANGE_LOYALTY -20\nE RETURN\nEND\n";
        let land = |stock: u16, x: f32, z: f32| match stock {
            21 => Landing::Zone(210, Some(x - z + 0.25)),
            _ => Landing::Unconverted,
        };
        let (mut events, _, _, mut verbs) = convert_older(source, false);
        let places = Places {
            clan_zones: vec![10, 210],
            loyalty_free_zone: Some(480),
        };
        let warnings = place_zone_changes(&mut events, land, &places, &mut verbs);
        assert_eq!(
            warnings,
            ["event 35: ZONE_CHANGE_CLAN to zone 99, which was not converted; the action is dropped"]
        );
        assert_eq!(
            verbs.dropped_actions,
            BTreeMap::from([("ZONE_CHANGE_CLAN".to_owned(), 1)])
        );
        let set = EventSet::from_slice(&asset("events/21.csevt", events).unwrap().bytes).unwrap();
        let teleport = |position: [f64; 3], extra: Vec<(&str, Value)>| {
            let mut action = op(
                "teleport",
                [("zone", 210.into()), ("position", position.to_vec().into())],
            );
            for (key, value) in extra {
                action.insert(key.into(), value);
            }
            action
        };
        let loyalty = |amount: i64| {
            op(
                "rule",
                [
                    ("name", CHANGE_LOYALTY_RULE.into()),
                    ("args", vec![amount, 480].into()),
                ],
            )
        };
        assert_eq!(
            set.events[0].actions,
            [
                teleport([812.0, 1245.25, -433.0], vec![("for", "party".into())]),
                teleport(
                    [1.0, 3.25, -2.0],
                    vec![("for", "clan".into()), ("for_zones", vec![10, 210].into())]
                ),
                op(
                    "take_item",
                    [
                        ("item", 379.into()),
                        ("whole_place", true.into()),
                        ("areas", "carried".into()),
                        ("for", "party_all".into()),
                    ]
                ),
                loyalty(50),
                loyalty(-20),
                op("stop", []),
            ]
        );
        // No converted zone below stock zone 30: the clan teleport is dropped; no zone 48: 0.
        let (mut events, _, _, mut verbs) = convert_older(source, false);
        let places = Places {
            clan_zones: Vec::new(),
            loyalty_free_zone: None,
        };
        let warnings = place_zone_changes(&mut events, land, &places, &mut verbs);
        assert_eq!(
            warnings[0],
            "event 35: ZONE_CHANGE_CLAN has no converted zone below stock zone 30 for its clan; the action is dropped"
        );
        assert_eq!(
            verbs.dropped_actions,
            BTreeMap::from([("ZONE_CHANGE_CLAN".to_owned(), 2)])
        );
        assert_eq!(events[0].actions[2].get("args"), Some(&Value::from(vec![50, 0])));
    }

    /// MAP-552 (Q-2193): `ko_change_loyalty` runs in the script host with the server's signature for an event's action
    /// rule: n national points, or nothing in the given zone.
    #[test]
    fn q_2193_the_loyalty_change_rule_runs_in_the_script_host() {
        use cs_script::{
            DefaultRule, HostOptions, Rng, RuleSignature, ScriptHost, Value as V, ValueType as T, View,
        };
        fn data(depth: u8) -> T {
            let mut types = vec![T::Bool, T::int(), T::real(), T::String { max_len: 128 }];
            if depth != 0 {
                let element = data(depth - 1);
                types.push(T::list_max(element.clone(), 64));
                types.push(T::Map {
                    value: Box::new(element),
                    max_items: 32,
                });
            }
            T::OneOf(types)
        }
        let names = [CHANGE_LOYALTY_RULE];
        let source =
            String::from_utf8(script_rules(&names, &BTreeSet::new()).unwrap().unwrap().bytes).unwrap();
        let signatures = vec![RuleSignature::new(
            CHANGE_LOYALTY_RULE,
            &[
                ("character", T::OpenView(Vec::new())),
                ("npc", T::Optional(Box::new(T::OpenView(Vec::new())))),
                ("args", T::list_max(T::int(), 8)),
                ("answer", T::String { max_len: 64 }),
                ("rng", T::Rng),
            ],
            T::list_max(data(6), 64),
            DefaultRule::constant(V::List(Vec::new())),
        )];
        let mut host = ScriptHost::load(
            &[("profile/rules/ko_script.luau", source.as_str())],
            signatures,
            HostOptions::default(),
        )
        .unwrap();
        let mut call = |zone: i64, args: [i64; 2]| {
            let character = V::View(View::new(BTreeMap::from([("zone".to_owned(), V::Int(zone))])));
            let result = host
                .call(
                    CHANGE_LOYALTY_RULE,
                    &[
                        character,
                        V::Nil,
                        V::List(args.into_iter().map(V::Int).collect()),
                        V::str(""),
                        V::Rng(Rng::seeded(7)),
                    ],
                )
                .unwrap();
            assert_eq!(host.consecutive_failures(CHANGE_LOYALTY_RULE), 0);
            let V::List(actions) = result else {
                panic!("{result:?}")
            };
            actions
                .iter()
                .map(|action| {
                    format!(
                        "{:?} {:?}",
                        action.field("op").map(|op| format!("{op:?}")).unwrap_or_default(),
                        action.field("amount")
                    )
                })
                .collect::<Vec<_>>()
        };
        let points = |amount: i64| {
            format!(
                "{:?} {:?}",
                format!("{:?}", V::str("national_points")),
                Some(V::Int(amount))
            )
        };
        assert_eq!(call(210, [50, 480]), [points(50)]);
        assert_eq!(call(210, [-20, 0]), [points(-20)]);
        assert!(call(480, [50, 480]).is_empty());
    }

    /// MAP-552 (MAP-144, Q-2074): `ZONE_CHANGE z x y` lands at MAP-144's destination for z, at [x, ground, −y]; outside
    /// the terrain at height 0, warned; to a zone not converted, dropped, warned and counted.
    #[test]
    fn q_2074_zone_change_lands_as_tile_events_do() {
        let (mut events, _, _, mut verbs) = convert_older(
            b"EVENT 34\nE ZONE_CHANGE 21 812 433\nE ZONE_CHANGE 1 10 20\nE ZONE_CHANGE 99 1 1\nE ZONE_CHANGE -1 1 1\n\
              E RETURN\nEND\n",
            false,
        );
        assert_eq!(
            verbs.dropped_actions,
            BTreeMap::from([("ZONE_CHANGE".to_owned(), 1)])
        );
        let land = |stock: u16, x: f32, z: f32| match stock {
            21 => Landing::Zone(210, Some(x - z + 0.25)),
            1 => Landing::Zone(10, None),
            _ => Landing::Unconverted,
        };
        let places = Places {
            clan_zones: vec![10],
            loyalty_free_zone: None,
        };
        let warnings = place_zone_changes(&mut events, land, &places, &mut verbs);
        assert_eq!(
            verbs.dropped_actions,
            BTreeMap::from([("ZONE_CHANGE".to_owned(), 2)])
        );
        let set = EventSet::from_slice(&asset("events/21.csevt", events).unwrap().bytes).unwrap();
        let teleport = |zone: i64, position: [f64; 3]| {
            op(
                "teleport",
                [("zone", zone.into()), ("position", position.to_vec().into())],
            )
        };
        assert_eq!(
            set.events[0].actions,
            [
                teleport(210, [812.0, 1245.25, -433.0]),
                teleport(10, [10.0, 0.0, -20.0]),
                op("stop", []),
            ]
        );
        assert_eq!(
            warnings,
            [
                "event 34: ZONE_CHANGE destination (10, -20) in zone 10 outside client terrain/zone; height defaulted \
                 to 0",
                "event 34: ZONE_CHANGE to zone 99, which was not converted; the action is dropped",
            ]
        );
    }

    /// MAP-552 (Q-2074): the rows on NQS-021's and NQS-022's operations (`free_places`, `reset`) and the session
    /// variables, each written and validated by the pinned format.
    #[test]
    fn q_2074_free_places_reset_and_session_variables() {
        let script = b"EVENT 36\nA CHECK_DICE 3\nA CHECK_ITEMCHANGE_NUM 2\nA EXIST_COM_EVENT 5\nA NOEXIST_COM_EVENT 6\n\
                       A CHECK_EMPTY_SLOT 70000\nE SKILL_POINT_FREE\nE STAT_POINT_FREE\nE SAVE_COM_EVENT 7\nEND\n\
                       EVENT 37\nA CHECK_EMPTY_SLOT -1\nEND\n";
        let (events, _, _, verbs) = convert_older(script, false);
        let set = EventSet::from_slice(&asset("events/21.csevt", events).unwrap().bytes).unwrap();
        let var = |name: &str, value: i64| {
            op(
                "var",
                [
                    ("name", name.into()),
                    ("min", value.into()),
                    ("max", value.into()),
                ],
            )
        };
        let mut not_six = var("session.ko.com_event", 6);
        not_six.insert("not".into(), true.into());
        assert_eq!(
            set.events[0].conditions,
            [
                var("session.ko.dice", 3),
                var("session.ko.itemchange", 2),
                var("session.ko.com_event", 5),
                not_six,
                op("free_places", [("max", 65535.into())]),
            ]
        );
        assert_eq!(
            set.events[0].actions,
            [
                op("reset", [("kind", "skills".into())]),
                op("reset", [("kind", "stats".into())]),
                op(
                    "set_var",
                    [("name", "session.ko.com_event".into()), ("value", 7.into())]
                ),
            ]
        );
        assert_eq!(set.events[1].conditions, [op("never", [])]);
        assert!(verbs.is_empty(), "{verbs:?}");
    }

    /// MAP-552 (Q-2074): an unplaced `ZONE_CHANGE` is no operation of the format, so its set is refused.
    #[test]
    fn q_2074_an_unplaced_zone_change_is_refused() {
        let (events, _, _, _) = convert_older(b"EVENT 35\nE ZONE_CHANGE 21 1 1\nEND\n", false);
        assert!(asset("events/21.csevt", events).is_err());
    }

    /// MAP-552 (Q-2074): the rows on operations the pinned format has, each written and validated, and the conditions
    /// after an early-success verb dropped and reported.
    #[test]
    fn q_2074_verb_rows_and_early_success() {
        let script = b"EVENT 31\nA CHECK_LV 10 70000\nA CHECK_NOAH -5 900\nA HOWMUCH_ITEM 389010000 2 5\n\
                      A CHECK_EXIST_EVENT 7 0\nA CHECK_NOEXIST_EVENT 101 1\nA CHECK_LV 30 20\nA CHECK_PPCARD_SERIAL\n\
                      E ROB_NOAH 500\nE EXP_CHANGE 1000\nE EXP_CHANGE 0\nE CHANGE_NAME\nE SKILL_POINT_DISTRIBUTE\n\
                      E STATE_CHANGE 8 1\nE STATE_CHANGE 3 1\nEND\n\
                      EVENT 32\nA CHECK_NOAH 1 2\nA CHECK_EMPTY_SLOT 3\nA CHECK_LV 1 2\nA CHECK_NOAH 3 4\nEND\n";
        let (events, _, warnings, verbs) = convert_older(script, false);
        let set = EventSet::from_slice(&asset("events/21.csevt", events).unwrap().bytes).unwrap();
        let level = op("level", [("min", 10.into()), ("max", 65535.into())]);
        assert_eq!(
            set.events[0].conditions,
            [
                level,
                op("money", [("min", 0.into()), ("max", 900.into())]),
                op(
                    "item",
                    [
                        ("item", 389010000.into()),
                        ("min", 2.into()),
                        ("max", 5.into()),
                        ("areas", "bag".into()),
                    ],
                ),
                op(
                    "quest",
                    [("quest", 7.into()), ("status", vec!["none", "available"].into())]
                ),
                op("always", []),
                op("never", []),
                op(
                    "rule",
                    [("name", COUPON_RULE.into()), ("args", Value::Array(vec![]))]
                ),
            ]
        );
        assert_eq!(
            set.events[0].actions,
            [
                op(
                    "take_money",
                    [("amount", 500.into()), ("on_fail", "continue".into())]
                ),
                op("give_experience", [("amount", 1000.into())]),
                op(
                    "name_change",
                    [("kind", "character".into()), ("item", RENAME_SCROLL.into())]
                ),
                op(
                    "open",
                    [("window", "menu".into()), ("arg", KO_CHANGE_MENU.into())]
                ),
            ]
        );
        assert_eq!(
            verbs.dropped_actions,
            BTreeMap::from([("EXP_CHANGE".to_owned(), 1), ("STATE_CHANGE".to_owned(), 1)])
        );
        assert!(
            warnings
                .iter()
                .any(|w| w.contains("STATE_CHANGE 8 is covered by quest 50's state"))
        );
        // Event 32: CHECK_EMPTY_SLOT accepts early, so the two conditions after it are dropped.
        assert_eq!(set.events[1].conditions.len(), 2);
        assert!(warnings.iter().any(|w| {
            w.contains("event 32: MAP-552 (Q-2074): 2 condition(s) after CHECK_EMPTY_SLOT dropped")
        }));
        assert_eq!(
            set.events[1].conditions[1],
            op("free_places", [("max", 3.into())])
        );
        assert!(verbs.never_conditions.is_empty());
    }

    /// MAP-552 "The script rules" (Q-2074, Q-2075): `ko_script.luau` holds only the rules named, and each runs in the
    /// script host with the signature the server gives an event rule: the stat and skill totals within [lo, hi], the
    /// clan chief by duty, a base class's novice promotion, and the dice as `session.ko.dice` from 1 to n.
    #[test]
    fn q_2074_the_script_rules_run_in_the_script_host() {
        use cs_script::{
            DefaultRule, HostOptions, Rng, RuleSignature, ScriptHost, Value as V, ValueType as T, View,
        };
        assert!(script_rules(&[], &BTreeSet::new()).unwrap().is_none());
        let only = script_rules(&[CLAN_CHIEF_RULE], &BTreeSet::new())
            .unwrap()
            .unwrap();
        let only = String::from_utf8(only.bytes).unwrap();
        assert!(only.contains(CLAN_CHIEF_RULE) && !only.contains(ROLL_DICE_RULE) && !only.contains("novice"));

        let names = [
            ROLL_DICE_RULE,
            STAT_TOTAL_RULE,
            SKILL_TOTAL_RULE,
            PROMOTE_NOVICE_RULE,
            CLAN_CHIEF_RULE,
        ];
        let asset = script_rules(&names, &BTreeSet::new()).unwrap().unwrap();
        assert_eq!(asset.id.as_str(), "profile/rules/ko_script.luau");
        assert_eq!(asset.role, Role::Server);
        let source = String::from_utf8(asset.bytes).unwrap();
        let scalar = T::OneOf(vec![T::Bool, T::int(), T::real(), T::String { max_len: 128 }]);
        let actions = T::list_max(T::map(scalar, 32), 64);
        let signatures = names
            .iter()
            .map(|&name| {
                let (output, fallback) = if [ROLL_DICE_RULE, PROMOTE_NOVICE_RULE].contains(&name) {
                    (actions.clone(), V::List(Vec::new()))
                } else {
                    (T::Bool, V::Bool(false))
                };
                RuleSignature::new(
                    name,
                    &[
                        ("character", T::OpenView(Vec::new())),
                        ("npc", T::Optional(Box::new(T::OpenView(Vec::new())))),
                        ("args", T::list_max(T::int(), 8)),
                        ("answer", T::String { max_len: 64 }),
                        ("rng", T::Rng),
                    ],
                    output,
                    DefaultRule::constant(fallback),
                )
            })
            .collect();
        let mut host = ScriptHost::load(
            &[("profile/rules/ko_script.luau", source.as_str())],
            signatures,
            HostOptions::default(),
        )
        .unwrap();
        let view = |fields: Vec<(&str, V)>| {
            V::View(View::new(
                fields
                    .into_iter()
                    .map(|(key, value)| (key.to_owned(), value))
                    .collect::<BTreeMap<_, _>>(),
            ))
        };
        let character = |class: i64, clan: V| {
            view(vec![
                ("class", V::Int(class)),
                (
                    "base_stats",
                    view(vec![
                        ("str", V::Int(60)),
                        ("sta", V::Int(50)),
                        ("dex", V::Int(40)),
                        ("int", V::Int(30)),
                        ("cha", V::Int(20)),
                        ("free_stat_points", V::Int(10)),
                        ("free_skill_points", V::Int(4)),
                    ]),
                ),
                ("skill_pages", V::map([("5", V::Int(3)), ("8", V::Int(2))])),
                ("clan", clan),
            ])
        };
        let mut call = |name: &str, character: V, args: Vec<i64>| {
            let result = host
                .call(
                    name,
                    &[
                        character,
                        V::Nil,
                        V::List(args.into_iter().map(V::Int).collect()),
                        V::str(""),
                        V::Rng(Rng::seeded(7)),
                    ],
                )
                .unwrap();
            assert_eq!(host.consecutive_failures(name), 0, "{name}");
            result
        };
        let chief = view(vec![("duty", V::Int(i64::from(CHIEF_DUTY)))]);
        let member = view(vec![("duty", V::Int(4))]);
        // 60 + 50 + 40 + 30 + 20 + 10 = 210; 3 + 2 + 4 = 9.
        assert_eq!(
            call(STAT_TOTAL_RULE, character(101, V::Nil), vec![210, 210]),
            V::Bool(true)
        );
        assert_eq!(
            call(STAT_TOTAL_RULE, character(101, V::Nil), vec![211, 300]),
            V::Bool(false)
        );
        assert_eq!(
            call(SKILL_TOTAL_RULE, character(101, V::Nil), vec![0, 9]),
            V::Bool(true)
        );
        assert_eq!(
            call(SKILL_TOTAL_RULE, character(101, V::Nil), vec![0, 8]),
            V::Bool(false)
        );
        assert_eq!(
            call(CLAN_CHIEF_RULE, character(101, chief), vec![]),
            V::Bool(true)
        );
        assert_eq!(
            call(CLAN_CHIEF_RULE, character(101, member), vec![]),
            V::Bool(false)
        );
        assert_eq!(
            call(CLAN_CHIEF_RULE, character(101, V::Nil), vec![]),
            V::Bool(false)
        );
        let change = |to: i64| V::List(vec![V::map([("op", V::str("class_change")), ("to", V::Int(to))])]);
        assert_eq!(
            call(PROMOTE_NOVICE_RULE, character(203, V::Nil), vec![]),
            change(209)
        );
        assert_eq!(
            call(PROMOTE_NOVICE_RULE, character(105, V::Nil), vec![]),
            V::List(Vec::new())
        );
        let V::List(dice) = call(ROLL_DICE_RULE, character(101, V::Nil), vec![6]) else {
            panic!("a list")
        };
        let V::Map(roll) = &dice[0] else {
            panic!("an action")
        };
        assert_eq!(roll["op"], V::str("set_var"));
        assert_eq!(roll["name"], V::str("session.ko.dice"));
        assert!(matches!(roll["value"], V::Int(1..=6)));
    }

    /// MAP-552 (Q-2189): the ~1298-era verbs with the stock server's meanings: `CHECK_NOCLASS` (none: always),
    /// `CHECK_NOEXIST_ITEM` (both 0: never), the loyalty and clan-grade rules, the one-argument `GIVE_ITEM` and
    /// `ROB_ITEM` (a non-stackable item as with count 1, a stackable one dropped) and an absent `RUN_EVENT` (dropped,
    /// reported); written and validated by the pinned format.
    /// MAP-552 (Q-2193): `CHECK_PROMOTION_ELIGIBLE` leaves `when` and the event runs the gate on a continuation that
    /// holds its actions, the continuations taking the ids above the chain in conversion order; `PROMOTE_USER` is the
    /// gate on the chain and `GIVE_PROMOTION_QUEST` its rule.
    #[test]
    fn q_2193_promotion_verbs_convert_to_the_gate_and_its_continuations() {
        let script = b"EVENT 50\nA CHECK_PROMOTION_ELIGIBLE\nE PROMOTE_USER\nEND\n\
                       EVENT 51\nA CHECK_PROMOTION_ELIGIBLE\nE GIVE_PROMOTION_QUEST\nEND\n";
        let (events, _, warnings, verbs) = convert_older(script, false);
        let set = EventSet::from_slice(&asset("events/21.csevt", events).unwrap().bytes).unwrap();
        let rule = |name: &str, args: Vec<i64>| op("rule", [("name", name.into()), ("args", args.into())]);
        let first = PROMOTION_CHAIN + PROMOTION_CHAIN_STEPS + 1;
        let shape: Vec<_> = set
            .events
            .iter()
            .map(|event| (event.id, event.conditions.clone(), event.actions.clone()))
            .collect();
        assert_eq!(
            shape,
            [
                (
                    50,
                    vec![],
                    vec![rule(PROMOTION_GATE_RULE, vec![i64::from(first)])]
                ),
                (
                    first,
                    vec![],
                    vec![rule(PROMOTION_GATE_RULE, vec![i64::from(PROMOTION_CHAIN)])]
                ),
                (
                    51,
                    vec![],
                    vec![rule(PROMOTION_GATE_RULE, vec![i64::from(first + 1)])]
                ),
                (first + 1, vec![], vec![rule(GIVE_PROMOTION_QUEST_RULE, vec![])]),
            ]
        );
        assert!(warnings.is_empty(), "{warnings:?}");
        assert!(verbs.never_conditions.is_empty() && verbs.dropped_actions.is_empty());
        assert!(runs_promotion_chain(&set.events));
    }

    /// MAP-552 (Q-2193): the promotion chain: P runs P + 1; P + 1 … P + 8 test one novice class each, in line order,
    /// and the line's items (and the priest's money), take them, change the class to the next, say x005 and set the
    /// line's quest done, else run the next; P + 8 has no next. Written and validated by the pinned format.
    #[test]
    fn q_2193_the_promotion_chain() {
        let mut strings = BTreeMap::new();
        let events = promotion_chain(&Dialogue::default(), &mut strings);
        let set = EventSet::from_slice(&asset(cs_formats::events::GLOBAL_ID, events).unwrap().bytes).unwrap();
        let ids: Vec<_> = set.events.iter().map(|event| event.id).collect();
        assert_eq!(ids, (0..=8).map(|k| PROMOTION_CHAIN + k).collect::<Vec<_>>());
        assert_eq!(
            set.events[0].actions,
            [op("run", [("event", i64::from(PROMOTION_CHAIN + 1).into())])]
        );
        let classes: Vec<_> = set.events[1..]
            .iter()
            .map(|event| {
                let class = &event.conditions[0];
                let to = event
                    .actions
                    .iter()
                    .find(|action| action["op"].as_str() == Some("class_change"));
                (
                    class["in"].clone(),
                    to.map(|to| to["to"].clone()),
                    event.otherwise,
                )
            })
            .collect();
        let expected: Vec<_> = [105, 205, 107, 207, 109, 209, 111, 211]
            .into_iter()
            .enumerate()
            .map(|(k, class)| {
                let id = PROMOTION_CHAIN + u32::try_from(k).unwrap() + 1;
                (
                    Value::from(vec![class]),
                    Some(Value::from(class + 1)),
                    (k < 7).then_some(id + 1),
                )
            })
            .collect();
        assert_eq!(classes, expected);
        let warrior = &set.events[1];
        assert_eq!(warrior.conditions.len(), 7);
        assert_eq!(
            warrior.conditions[1],
            op(
                "item",
                [
                    ("item", 320_410_011.into()),
                    ("min", 1.into()),
                    ("areas", "bag".into())
                ]
            )
        );
        assert_eq!(
            warrior.actions[0],
            op("take_item", [("item", 320_410_011.into()), ("count", 1.into())])
        );
        let tail: Vec<_> = warrior.actions[6..]
            .iter()
            .map(|action| action["op"].clone())
            .collect();
        assert_eq!(tail, ["class_change", "menu", "quest_set"].map(Value::from));
        assert_eq!(warrior.actions[7]["text"].as_str(), Some("ko.quest_talk.6005"));
        assert_eq!(
            warrior.actions[8],
            op(
                "quest_set",
                [("quest", 1.into()), ("status", "done".into()), ("step", 1.into())]
            )
        );
        let mage = &set.events[5];
        assert!(mage.conditions.contains(&op(
            "item",
            [
                ("item", 379_043_000.into()),
                ("min", 50.into()),
                ("areas", "bag".into())
            ]
        )));
        let priest = &set.events[8];
        assert!(
            priest
                .conditions
                .contains(&op("money", [("min", 10_000_000.into())]))
        );
        assert!(
            priest
                .actions
                .contains(&op("take_money", [("amount", 10_000_000.into())]))
        );
        assert_eq!(priest.actions.last().unwrap()["quest"].as_integer(), Some(4));
        assert_eq!(strings["ko.say.ok"], "OK");
        assert!(strings.contains_key("ko.quest_talk.9005"));
    }

    /// MAP-552 (Q-2193): the gate and the promotion quest rule run in the script host: a master class hears its x006;
    /// at a line's master NPC that line's novice at level 60 goes on and others hear x001; elsewhere the run goes on;
    /// a novice hears x002 and x011 and takes the line's quest, a quest the package lacks as its variable.
    #[test]
    fn q_2193_the_promotion_rules_run_in_the_script_host() {
        use cs_script::{
            DefaultRule, HostOptions, Rng, RuleSignature, ScriptHost, Value as V, ValueType as T, View,
        };
        let names = [PROMOTION_GATE_RULE, GIVE_PROMOTION_QUEST_RULE];
        let source =
            String::from_utf8(script_rules(&names, &BTreeSet::from([3])).unwrap().unwrap().bytes).unwrap();
        // The pinned server's signature for an event's action rule (its `install_rules`): nested data, six deep.
        fn data(depth: u8) -> T {
            let mut types = vec![T::Bool, T::int(), T::real(), T::String { max_len: 128 }];
            if depth != 0 {
                let element = data(depth - 1);
                types.push(T::list_max(element.clone(), 64));
                types.push(T::Map {
                    value: Box::new(element),
                    max_items: 32,
                });
            }
            T::OneOf(types)
        }
        let signatures = names
            .iter()
            .map(|&name| {
                RuleSignature::new(
                    name,
                    &[
                        ("character", T::OpenView(Vec::new())),
                        ("npc", T::Optional(Box::new(T::OpenView(Vec::new())))),
                        ("args", T::list_max(T::int(), 8)),
                        ("answer", T::String { max_len: 64 }),
                        ("rng", T::Rng),
                    ],
                    T::list_max(data(6), 64),
                    DefaultRule::constant(V::List(Vec::new())),
                )
            })
            .collect();
        let mut host = ScriptHost::load(
            &[("profile/rules/ko_script.luau", source.as_str())],
            signatures,
            HostOptions::default(),
        )
        .unwrap();
        let view = |fields: Vec<(&str, V)>| {
            V::View(View::new(
                fields
                    .into_iter()
                    .map(|(key, value)| (key.to_owned(), value))
                    .collect::<BTreeMap<_, _>>(),
            ))
        };
        let character = |class: i64, level: i64, quests: V, vars: V| {
            view(vec![
                ("class", V::Int(class)),
                ("level", V::Int(level)),
                ("quests", quests),
                ("vars", vars),
            ])
        };
        let none = || V::map(Vec::<(String, V)>::new());
        let mut call = |name: &str, character: V, npc: Option<i64>| {
            let npc = npc.map_or(V::Nil, |kind| view(vec![("type", V::Int(kind))]));
            let result = host
                .call(
                    name,
                    &[
                        character,
                        npc,
                        V::List(vec![V::Int(77)]),
                        V::str(""),
                        V::Rng(Rng::seeded(7)),
                    ],
                )
                .unwrap();
            assert_eq!(host.consecutive_failures(name), 0, "{name}");
            let V::List(actions) = result else {
                panic!("{result:?}")
            };
            actions
                .iter()
                .map(|action| {
                    let field = |key| {
                        action
                            .field(key)
                            .map(|value| format!("{value:?}"))
                            .unwrap_or_default()
                    };
                    match action.field("op") {
                        Some(op) if format!("{op:?}").contains("menu") => format!("menu {}", field("text")),
                        Some(op) if format!("{op:?}").contains("run") => format!("run {}", field("event")),
                        Some(op) if format!("{op:?}").contains("quest_set") => {
                            format!("quest_set {} {}", field("quest"), field("status"))
                        }
                        Some(op) if format!("{op:?}").contains("set_var") => {
                            format!("set_var {} {}", field("name"), field("value"))
                        }
                        other => format!("{other:?}"),
                    }
                })
                .collect::<Vec<_>>()
        };
        let gate = PROMOTION_GATE_RULE;
        let talk = |id: i64| format!("menu {:?}", V::str(&format!("ko.quest_talk.{id}")));
        let run = format!("run {:?}", V::Int(77));
        assert_eq!(
            call(gate, character(106, 70, none(), none()), Some(73)),
            [talk(6006)]
        );
        assert_eq!(
            call(gate, character(105, 60, none(), none()), Some(73)),
            std::slice::from_ref(&run)
        );
        assert_eq!(
            call(gate, character(205, 59, none(), none()), Some(73)),
            [talk(6001)]
        );
        assert_eq!(
            call(gate, character(107, 70, none(), none()), Some(73)),
            [talk(6001)]
        );
        assert_eq!(
            call(gate, character(111, 70, none(), none()), Some(76)),
            std::slice::from_ref(&run)
        );
        assert_eq!(
            call(gate, character(105, 10, none(), none()), Some(5)),
            std::slice::from_ref(&run)
        );
        assert_eq!(call(gate, character(105, 10, none(), none()), None), [run]);
        let give = GIVE_PROMOTION_QUEST_RULE;
        assert_eq!(
            call(give, character(109, 10, none(), none()), None),
            [
                talk(8002),
                format!("quest_set {:?} {:?}", V::Int(3), V::str("active"))
            ]
        );
        let taken = V::map([("3".to_owned(), view(vec![("status", V::str("active"))]))]);
        assert_eq!(call(give, character(209, 10, taken, none()), None), [talk(8002)]);
        assert_eq!(
            call(give, character(111, 10, none(), none()), None),
            [
                talk(9002),
                format!("set_var {:?} {:?}", V::str("ko.quest.4"), V::Int(1))
            ]
        );
        let set = V::map([("ko.quest.4".to_owned(), V::Int(2))]);
        assert_eq!(call(give, character(211, 10, none(), set), None), [talk(9002)]);
        assert!(call(give, character(101, 10, none(), none()), None).is_empty());
    }

    #[test]
    fn q_2189_older_verb_rows() {
        let script = b"EVENT 41\nA CHECK_NOCLASS 1 -1 -1 -1 -1 -1\nA CHECK_NOEXIST_ITEM 389010000 0\n\
                       A CHECK_LOYALTY 100 200\nA CHECK_CLAN_GRADE 1 3\nE GIVE_ITEM 910001000\nE ROB_ITEM 389010000\n\
                       E ROB_ITEM 910001000\nE RUN_EVENT 99999\nE RUN_EVENT 42\nEND\n\
                       EVENT 42\nA CHECK_NOCLASS 0 -1 -1 -1 -1 -1\nA CHECK_NOEXIST_ITEM 0 0\nEND\n";
        let (events, _, warnings, verbs) = convert_older_with(script, false, BTreeSet::from([389010000]));
        let set = EventSet::from_slice(&asset("events/21.csevt", events).unwrap().bytes).unwrap();
        let rule = |name: &str, args: Vec<i32>| op("rule", [("name", name.into()), ("args", args.into())]);
        assert_eq!(
            set.events[0].conditions,
            [
                op(
                    "class",
                    [
                        ("in", vec![101, 105, 106, 201, 205, 206].into()),
                        ("not", true.into()),
                    ],
                ),
                op(
                    "item",
                    [
                        ("item", 389010000.into()),
                        ("min", 1.into()),
                        ("areas", "bag".into()),
                        ("not", true.into()),
                    ],
                ),
                rule(LOYALTY_RULE, vec![100, 200]),
                rule(CLAN_GRADE_RULE, vec![1, 3]),
            ]
        );
        assert_eq!(
            set.events[0].actions,
            [
                op("give_item", [("item", 910001000.into()), ("count", 1.into())]),
                op("take_item", [("item", 910001000.into()), ("count", 1.into())]),
                op("run", [("event", 42.into())]),
            ]
        );
        assert_eq!(set.events[1].conditions, [op("always", []), op("never", [])]);
        assert_eq!(
            verbs.dropped_actions,
            BTreeMap::from([("ROB_ITEM".to_owned(), 1), ("RUN_EVENT".to_owned(), 1)])
        );
        assert!(
            warnings
                .iter()
                .any(|w| w.contains("ROB_ITEM 389010000 has no count and the item stacks"))
        );
        assert!(
            warnings
                .iter()
                .any(|w| w.contains("RUN_EVENT 99999: the zone's set has no event 99999"))
        );
        assert!(verbs.never_conditions.is_empty());

        // An item the package lacks: `CHECK_NOEXIST_ITEM` always holds; `CHECK_EXIST_ITEM` still never does.
        let mut events = set.events;
        events[1].conditions = vec![
            op(
                "item",
                [
                    ("item", 389010000.into()),
                    ("min", 1.into()),
                    ("not", true.into()),
                ],
            ),
            op("item", [("item", 389010000.into()), ("min", 1.into())]),
        ];
        let reasons = rewrite_names_lacking(&mut events[1..], &|_| false, &|_| true);
        assert_eq!(events[1].conditions, [op("always", []), op("never", [])]);
        assert!(
            reasons[0].contains("CHECK_NOEXIST_ITEM always holds"),
            "{reasons:?}"
        );
    }

    /// MAP-552 (Q-2189): `ko_loyalty` and `ko_clan_grade` run in the script host with an event rule's signature:
    /// the national points (the total) and the clan's grade within [lo, hi], inclusive; no clan never holds.
    #[test]
    fn q_2189_loyalty_and_clan_grade_rules_run_in_the_script_host() {
        use cs_script::{
            DefaultRule, HostOptions, Rng, RuleSignature, ScriptHost, Value as V, ValueType as T, View,
        };
        let names = [LOYALTY_RULE, CLAN_GRADE_RULE, CLAN_KNIGHT_RULE, CLAN_RANKING_RULE];
        let source =
            String::from_utf8(script_rules(&names, &BTreeSet::new()).unwrap().unwrap().bytes).unwrap();
        let signatures = names
            .iter()
            .map(|&name| {
                RuleSignature::new(
                    name,
                    &[
                        ("character", T::OpenView(Vec::new())),
                        ("npc", T::Optional(Box::new(T::OpenView(Vec::new())))),
                        ("args", T::list_max(T::int(), 8)),
                        ("answer", T::String { max_len: 64 }),
                        ("rng", T::Rng),
                    ],
                    T::Bool,
                    DefaultRule::constant(V::Bool(false)),
                )
            })
            .collect();
        let mut host = ScriptHost::load(
            &[("profile/rules/ko_script.luau", source.as_str())],
            signatures,
            HostOptions::default(),
        )
        .unwrap();
        let view = |fields: Vec<(&str, V)>| {
            V::View(View::new(
                fields
                    .into_iter()
                    .map(|(key, value)| (key.to_owned(), value))
                    .collect::<BTreeMap<_, _>>(),
            ))
        };
        let character = |points: i64, clan: V| view(vec![("points", V::Int(points)), ("clan", clan)]);
        let mut call = |name: &str, character: V, args: [i64; 2]| {
            let result = host
                .call(
                    name,
                    &[
                        character,
                        V::Nil,
                        V::List(args.into_iter().map(V::Int).collect()),
                        V::str(""),
                        V::Rng(Rng::seeded(7)),
                    ],
                )
                .unwrap();
            assert_eq!(host.consecutive_failures(name), 0, "{name}");
            result
        };
        let grade = |grade: i64| view(vec![("grade", V::Int(grade))]);
        assert_eq!(
            call(LOYALTY_RULE, character(100, V::Nil), [100, 200]),
            V::Bool(true)
        );
        assert_eq!(
            call(LOYALTY_RULE, character(200, V::Nil), [100, 200]),
            V::Bool(true)
        );
        assert_eq!(
            call(LOYALTY_RULE, character(201, V::Nil), [100, 200]),
            V::Bool(false)
        );
        assert_eq!(
            call(CLAN_GRADE_RULE, character(0, grade(3)), [1, 3]),
            V::Bool(true)
        );
        assert_eq!(
            call(CLAN_GRADE_RULE, character(0, grade(4)), [1, 3]),
            V::Bool(false)
        );
        assert_eq!(
            call(CLAN_GRADE_RULE, character(0, V::Nil), [1, 3]),
            V::Bool(false)
        );
        // MAP-552 (Q-2213): knights are tier 2 exactly; the ranking place within [lo, hi].
        let clan = |tier: i64, ranking: i64| view(vec![("tier", V::Int(tier)), ("ranking", V::Int(ranking))]);
        assert_eq!(
            call(CLAN_KNIGHT_RULE, character(0, clan(2, 0)), [1, 0]),
            V::Bool(true)
        );
        assert_eq!(
            call(CLAN_KNIGHT_RULE, character(0, clan(3, 0)), [1, 0]),
            V::Bool(false)
        );
        assert_eq!(
            call(CLAN_KNIGHT_RULE, character(0, V::Nil), [1, 0]),
            V::Bool(false)
        );
        assert_eq!(
            call(CLAN_RANKING_RULE, character(0, clan(2, 3)), [1, 5]),
            V::Bool(true)
        );
        assert_eq!(
            call(CLAN_RANKING_RULE, character(0, clan(2, 0)), [1, 5]),
            V::Bool(false)
        );
        assert_eq!(
            call(CLAN_RANKING_RULE, character(0, V::Nil), [1, 5]),
            V::Bool(false)
        );
    }

    /// MAP-552 (Q-2213): `CHECK_KNIGHT n` is `ko_clan_knight` (n ignored), `CHECK_CLAN_RANKING lo hi` is
    /// `ko_clan_ranking [lo, hi]`, and `PROMOTE_KNIGHT` is `clan_tier { tier = 2, leave_alliance, clear_cloak }`.
    #[test]
    fn q_2213_the_clan_verbs_convert() {
        let (events, _, _, verbs) = convert_older(
            b"EVENT 36\nA CHECK_KNIGHT 1\nA CHECK_CLAN_RANKING 1 5\nE PROMOTE_KNIGHT\nE RETURN\nEND\n",
            false,
        );
        assert!(verbs.dropped_actions.is_empty(), "{:?}", verbs.dropped_actions);
        assert_eq!(
            events[0].conditions,
            [
                op(
                    "rule",
                    [("name", CLAN_KNIGHT_RULE.into()), ("args", Value::Array(vec![]))]
                ),
                op(
                    "rule",
                    [("name", CLAN_RANKING_RULE.into()), ("args", vec![1, 5].into())]
                ),
            ]
        );
        assert_eq!(
            events[0].actions[0],
            op(
                "clan_tier",
                [
                    ("tier", 2.into()),
                    ("leave_alliance", true.into()),
                    ("clear_cloak", true.into()),
                ]
            )
        );
        // The pinned format takes the set, `clan_tier` included.
        let set = EventSet::from_slice(&asset("events/21.csevt", events).unwrap().bytes).unwrap();
        assert_eq!(
            set.events[0].actions[0].get("op"),
            Some(&Value::from("clan_tier"))
        );
    }

    /// MAP-552 (Q-2074): the rows naming the script rules, written and validated by the pinned format.
    #[test]
    fn q_2074_rows_naming_the_script_rules() {
        let script =
            b"EVENT 38\nA CHECK_NO_CHIEF\nA CHECK_STAT_TOTAL 100 200\nE ROLL_DICE 6\nE ROLL_DICE 0\n\
                       E PROMOTE_USER_NOVICE\nEND\nEVENT 39\nA CHECK_CHIEF\nA CHECK_SKILL_TOTAL 1 2\nEND\n";
        let (events, _, _, verbs) = convert_older(script, false);
        let set = EventSet::from_slice(&asset("events/21.csevt", events).unwrap().bytes).unwrap();
        let rule = |name: &str, args: Vec<i32>| op("rule", [("name", name.into()), ("args", args.into())]);
        let mut no_chief = rule(CLAN_CHIEF_RULE, vec![]);
        no_chief.insert("not".into(), true.into());
        assert_eq!(
            set.events[0].conditions,
            [no_chief, rule(STAT_TOTAL_RULE, vec![100, 200])]
        );
        assert_eq!(
            set.events[0].actions,
            [rule(ROLL_DICE_RULE, vec![6]), rule(PROMOTE_NOVICE_RULE, vec![])]
        );
        assert_eq!(
            set.events[1].conditions,
            [rule(CLAN_CHIEF_RULE, vec![]), rule(SKILL_TOTAL_RULE, vec![1, 2])]
        );
        assert_eq!(
            verbs.dropped_actions,
            BTreeMap::from([("ROLL_DICE".to_owned(), 1)])
        );
        assert!(verbs.never_conditions.is_empty());
    }

    /// MAP-552 "The coupon rule" (Q-2068): the chunk loads in the script host with the signature the server gives an
    /// event condition rule, and is true for an answer whose first 20 bytes are not exactly a listed serial.
    #[test]
    fn q_2068_the_coupon_rule_lists_serials_and_cuts_answers_to_20_bytes() {
        use cs_script::{
            DefaultRule, HostOptions, Rng, RuleSignature, ScriptHost, Value as V, ValueType as T,
        };
        let host = |serials: &[&str]| {
            let asset = coupon_rule(&serials.iter().map(|&serial| serial.to_owned()).collect()).unwrap();
            assert_eq!(asset.id.as_str(), "profile/rules/ko_coupon.luau");
            assert_eq!(asset.role, Role::Server);
            let source = String::from_utf8(asset.bytes).unwrap();
            let signature = RuleSignature::new(
                COUPON_RULE,
                &[
                    ("character", T::OpenView(Vec::new())),
                    ("npc", T::Optional(Box::new(T::OpenView(Vec::new())))),
                    ("args", T::list_max(T::int(), 8)),
                    ("answer", T::String { max_len: 64 }),
                    ("rng", T::Rng),
                ],
                T::Bool,
                DefaultRule::constant(V::Bool(false)),
            );
            ScriptHost::load(
                &[("profile/rules/ko_coupon.luau", source.as_str())],
                vec![signature],
                HostOptions::default(),
            )
            .unwrap()
        };
        let unlisted = |host: &mut ScriptHost, answer: &str| {
            let character = V::View(cs_script::View::new(
                std::collections::BTreeMap::<String, V>::new(),
            ));
            let result = host
                .call(
                    COUPON_RULE,
                    &[
                        character,
                        V::Nil,
                        V::List(Vec::new()),
                        V::str(answer),
                        V::Rng(Rng::seeded(1)),
                    ],
                )
                .unwrap();
            assert_eq!(host.consecutive_failures(COUPON_RULE), 0, "{answer:?}");
            result == V::Bool(true)
        };

        let mut listed = host(&["ABCD1234", "Q-7 \"x\"\\", "TWENTYBYTESEXACTLY20"]);
        assert!(!unlisted(&mut listed, "ABCD1234"));
        assert!(!unlisted(&mut listed, "Q-7 \"x\"\\"));
        assert!(unlisted(&mut listed, "abcd1234"));
        assert!(unlisted(&mut listed, "ABCD123"));
        assert!(unlisted(&mut listed, ""));
        // Only the first 20 bytes of the answer count.
        assert!(!unlisted(&mut listed, "TWENTYBYTESEXACTLY20 and more"));
        assert!(unlisted(&mut listed, "ABCD1234 and more"));

        let mut empty = host(&[]);
        assert!(unlisted(&mut empty, "ABCD1234"));
        assert!(unlisted(&mut empty, ""));
    }

    /// Converts `input` as a 1.298 script (`older_talk`), under an event format that takes `pages` or not.
    fn convert_older(
        input: &[u8],
        pages: bool,
    ) -> (Vec<Event>, BTreeMap<String, String>, Vec<String>, VerbCounts) {
        convert_older_with(input, pages, BTreeSet::new())
    }

    /// [`convert_older`] with the items of `stackable` stacking (MAP-552, Q-2189).
    fn convert_older_with(
        input: &[u8],
        pages: bool,
        stackable: BTreeSet<i64>,
    ) -> (Vec<Event>, BTreeMap<String, String>, Vec<String>, VerbCounts) {
        let script = Evt::from_slice(input).unwrap();
        let mut dialogue = Dialogue {
            older_talk: true,
            pages,
            stackable,
            ..Dialogue::default()
        };
        for id in [10, 11, 12, 7] {
            dialogue.strings.insert(format!("ko.quest_talk.{id}"), "t".into());
        }
        dialogue.strings.insert("ko.quest_menu.8".into(), "m".into());
        let mut strings = BTreeMap::new();
        let mut warnings = Vec::new();
        let mut verbs = VerbCounts::default();
        let events = convert(
            &script,
            Path::new("21.evt"),
            &dialogue,
            &mut strings,
            &mut verbs,
            |warning| warnings.push(warning),
        );
        (events, strings, warnings, verbs)
    }

    const SAY_SCRIPT: &[u8] = b"EVENT 100
E SAY 101 102 10 -1 11 -1 -1 -1 -1 12
END
EVENT 101
E SAY -1 102 10 -1 -1 -1 -1 -1 -1 -1
E SAY -1 -1 -1 -1 -1 -1 -1 -1 -1 -1
E SELECT_MSG 1102 7 8 102 -1 -1 -1 -1 -1 -1 -1 -1 -1 -1 -1 -1 -1 -1 -1 -1 -1 -1
END
EVENT 102
";

    /// MAP-552 (Q-2635): the older talk holds for 1.264 as for 1.298, and for no other client.
    #[test]
    fn map_552_q_2635_the_1264_client_has_the_older_talk() {
        use crate::version::ClientVersion;
        assert!(super::older_talk(ClientVersion::Ko1298) && super::older_talk(ClientVersion::Ko1264));
        assert!(!super::older_talk(ClientVersion::Ko1534) && !super::older_talk(ClientVersion::Ko1097));
    }

    /// MAP-552 (Q-2637): on an older client, pages and labels whose rows the client lacks are left out; a talk with no
    /// page left runs its OK event (or goes), a run closing a circle of such runs goes, and a menu with no choice left is
    /// the plain talk, or goes without a text. Nothing is written for a row nothing names any more.
    #[test]
    fn map_552_q_2637_talk_the_client_has_no_text_for() {
        let pad = |args: &str, count: usize| {
            let given = args.split_whitespace().count();
            format!("{args}{}", " -1".repeat(count - given))
        };
        let say = |args: &str| format!("E SAY {}", pad(args, 10));
        let menu = |args: &str| format!("E SELECT_MSG {}", pad(args, 22));
        let script = [
            "EVENT 200".to_owned(),
            say("201 202 10 30"),
            "END".into(),
            "EVENT 201".into(),
            say("-1 202 31 32"),
            "END".into(),
            "EVENT 202".into(),
            say("-1 201 33"),
            "END".into(),
            "EVENT 203".into(),
            say("-1 999 34"),
            menu("3 7 8 201 40 202"),
            menu("3 7 41 201"),
            menu("3 50 42 201"),
            menu("3 51 8 202"),
            "END".into(),
        ]
        .join("\n");
        let (events, strings, _, verbs) = convert_older(script.as_bytes(), true);
        let set = EventSet::from_slice(&asset("events/21.csevt", events).unwrap().bytes).unwrap();
        let talk = &set.events[0].actions[0];
        assert_eq!(talk["text"], "ko.quest_talk.10".into());
        assert!(talk.get("pages").is_none());
        assert_eq!(set.events[1].actions, [op("run", [("event", 202.into())])]);
        assert!(set.events[2].actions.is_empty(), "{:?}", set.events[2].actions);
        let last = &set.events[3].actions;
        let ops: Vec<_> = last
            .iter()
            .map(|operation| operation["op"].as_str().unwrap())
            .collect();
        // MAP-552 (Q-2639): the last menu's only choice opens 202, emptied above, so it goes with its menu.
        assert_eq!(ops, ["menu", "say"]);
        assert_eq!(last[0]["choices"].as_array().unwrap().len(), 1);
        assert_eq!(last[1]["text"], "ko.quest_talk.7".into());
        assert_eq!(
            verbs.missing_text,
            BTreeMap::from([
                (PAGES_LEFT_OUT, 5),
                (TALKS_RUN, 2),
                (CIRCLES_DROPPED, 1),
                (TALKS_DROPPED, 1),
                (CHOICES_LEFT_OUT, 3),
                (CHOICES_EMPTIED, 1),
                (MENUS_PLAIN, 1),
                (MENUS_DROPPED, 2),
            ])
        );
        assert!(verbs.dropped_actions.is_empty(), "{:?}", verbs.dropped_actions);
        for gone in [30, 31, 32, 33, 34, 50, 51] {
            assert!(!strings.contains_key(&format!("ko.quest_talk.{gone}")), "{gone}");
        }
        assert!(strings.keys().all(|key| !key.starts_with("ko.quest_menu.4")));
    }

    /// MAP-552 (Q-2639): a menu choice whose event the rule emptied goes, and the menu is looked at again until nothing
    /// changes. A choice of an event that never had an operation stays, and so does a talk's button to an emptied event.
    #[test]
    fn map_552_q_2639_a_choice_of_an_emptied_event_goes() {
        let pad = |args: &str, count: usize| {
            let given = args.split_whitespace().count();
            format!("{args}{}", " -1".repeat(count - given))
        };
        let say = |args: &str| format!("E SAY {}", pad(args, 10));
        let menu = |args: &str| format!("E SELECT_MSG {}", pad(args, 22));
        let script = [
            "EVENT 400".to_owned(),
            say("-1 999 30"),
            "END".into(),
            "EVENT 401".into(),
            menu("3 60 8 400"),
            "END".into(),
            "EVENT 402".into(),
            menu("3 7 8 401 8 403"),
            "END".into(),
            "EVENT 403".into(),
            "END".into(),
            "EVENT 404".into(),
            menu("3 7 8 401"),
            "END".into(),
            "EVENT 405".into(),
            say("400 -1 10"),
            "END".into(),
        ]
        .join("\n");
        let (events, strings, warnings, verbs) = convert_older(script.as_bytes(), true);
        let ids: Vec<_> = events.iter().map(|event| event.id).collect();
        assert_eq!(ids, [400, 401, 402, 403, 404, 405]);
        assert!(events[0].actions.is_empty(), "{:?}", events[0].actions);
        assert!(events[1].actions.is_empty(), "{:?}", events[1].actions);
        let choices = events[2].actions[0]["choices"].as_array().unwrap();
        assert_eq!(choices.len(), 1);
        assert_eq!(choices[0]["event"], 403.into());
        assert_eq!(events[4].actions[0]["op"], "say".into());
        assert_eq!(events[4].actions[0]["text"], "ko.quest_talk.7".into());
        let buttons = events[5].actions[0]["choices"].as_array().unwrap();
        assert!(
            buttons
                .iter()
                .any(|button| button.get("event") == Some(&400.into())),
            "{buttons:?}"
        );
        assert_eq!(
            verbs.missing_text,
            BTreeMap::from([
                (PAGES_LEFT_OUT, 1),
                (TALKS_DROPPED, 1),
                (CHOICES_EMPTIED, 3),
                (MENUS_DROPPED, 1),
                (MENUS_PLAIN, 1),
            ])
        );
        assert!(!strings.contains_key("ko.quest_talk.60"));
        assert!(
            warnings
                .iter()
                .all(|warning| !warning.contains("ko.quest_talk.60")),
            "{warnings:?}"
        );
    }

    /// MAP-552 (Q-2638): a row that holds no text counts as missing, like an absent one: its choice goes, and a menu
    /// left with neither text nor choice goes.
    #[test]
    fn map_552_q_2638_a_row_without_text_is_missing_too() {
        let pad = |args: &str| {
            let given = args.split_whitespace().count();
            format!("E SELECT_MSG {args}{}", " -1".repeat(22 - given))
        };
        let script = format!(
            "EVENT 300\n{}\nEND\nEVENT 301\n{}\nEND\n",
            pad("3 7 8 301 9 300"),
            pad("3 60 8 300")
        );
        let mut dialogue = Dialogue {
            older_talk: true,
            pages: true,
            ..Dialogue::default()
        };
        dialogue.strings.insert("ko.quest_talk.7".into(), "t".into());
        dialogue.strings.insert("ko.quest_menu.8".into(), " ".into());
        dialogue.strings.insert("ko.quest_menu.9".into(), "m".into());
        let mut verbs = VerbCounts::default();
        let events = convert(
            &Evt::from_slice(script.as_bytes()).unwrap(),
            Path::new("21.evt"),
            &dialogue,
            &mut BTreeMap::new(),
            &mut verbs,
            |_| {},
        );
        let choices = events[0].actions[0]["choices"].as_array().unwrap();
        assert_eq!(choices.len(), 1);
        assert_eq!(choices[0]["label"], "ko.quest_menu.9".into());
        assert!(events[1].actions.is_empty(), "{:?}", events[1].actions);
        assert_eq!(
            verbs.missing_text,
            BTreeMap::from([(CHOICES_LEFT_OUT, 2), (MENUS_DROPPED, 1)])
        );
    }

    /// MAP-552 (Q-2070): a 1.298 `SAY u o t1 … t8` is a talk `menu` of t1 with the later texts as `pages`, OK to o
    /// and Back to u (a value naming no event of the file only closes), and the converter's labels; one without text
    /// is dropped. `SELECT_MSG`'s first field is ignored: the style is `menu`, unreported.
    #[test]
    fn map_552_the_1298_say_is_a_paged_talk_and_select_msg_ignores_its_first_field_q_2070() {
        let (events, strings, warnings, verbs) = convert_older(SAY_SCRIPT, true);
        // The pinned format takes `pages` (Q-2070), so the set is written and validated.
        let set = EventSet::from_slice(&asset("events/21.csevt", events).unwrap().bytes).unwrap();
        let expected: Fields = toml::from_str(
            "op = 'menu'\nstyle = 'talk'\ntext = 'ko.quest_talk.10'\npages = ['ko.quest_talk.11', 'ko.quest_talk.12']\n\
             choices = [{label = 'ko.say.ok', event = 102}, {label = 'ko.say.upper', event = 101}]\n",
        )
        .unwrap();
        assert_eq!(set.events[0].actions, [expected]);
        let one_page: Fields = toml::from_str(
            "op = 'menu'\nstyle = 'talk'\ntext = 'ko.quest_talk.10'\n\
             choices = [{label = 'ko.say.ok', event = 102}, {label = 'ko.say.upper'}]\n",
        )
        .unwrap();
        assert_eq!(set.events[1].actions[0], one_page);
        assert_eq!(set.events[1].actions.len(), 2);
        assert_eq!(set.events[1].actions[1]["op"].as_str(), Some("menu"));
        assert_eq!(set.events[1].actions[1]["style"].as_str(), Some("menu"));
        assert_eq!(strings["ko.say.ok"], "OK");
        assert_eq!(strings["ko.say.upper"], "Back");
        assert_eq!(strings.len(), 2, "{strings:?}");
        assert_eq!(verbs.dropped_actions, BTreeMap::from([("SAY".to_owned(), 1)]));
        assert_eq!(warnings, ["21.evt:6: event 101: SAY without text dropped"]);
    }

    /// MAP-552 (Q-2070): the pinned event format takes `pages`. Under one without them, a one-page `SAY` converts and
    /// a paged one is dropped, counted and reported as waiting; a 1534 script's `SAY` stays dropped.
    #[test]
    fn map_552_a_paged_say_waits_for_an_event_format_with_pages_q_2070() {
        assert!(format_takes_pages());
        assert!(!cs_formats::events::validate(talk_probe("no_such_field = 1, ").as_bytes()).is_ok());

        let (events, _, warnings, verbs) = convert_older(SAY_SCRIPT, false);
        assert!(events[0].actions.is_empty());
        assert_eq!(events[1].actions[0]["text"].as_str(), Some("ko.quest_talk.10"));
        assert_eq!(verbs.dropped_actions, BTreeMap::from([("SAY".to_owned(), 2)]));
        assert_eq!(
            warnings[0],
            "21.evt:2: event 100: SAY of 3 pages waits for an event format with menu pages (Q-2070); dropped"
        );

        let script = Evt::from_slice(SAY_SCRIPT).unwrap();
        let mut verbs = VerbCounts::default();
        let events = convert(
            &script,
            Path::new("21.evt"),
            &Dialogue::default(),
            &mut BTreeMap::new(),
            &mut verbs,
            |_| {},
        );
        assert!(events[0].actions.is_empty());
        assert_eq!(verbs.dropped_actions["SAY"], 3);
    }
}
