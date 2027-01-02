//! MAP-909, MAP-910 (Q-2695): a Lua quest script's evaluated trees written as events. File number k, in name order,
//! event E becomes id 1,073,741,824 + 65,536 × k + E; each test becomes a generated event with `when` and `else`
//! (ids after the file's own, from the top down), equal subtrees are written once, and each action converts as the
//! MAP-552 verb of its name does.

use std::collections::{BTreeMap, BTreeSet};

use ko_formats::{lua_quest::BinOp, server_maps::evt::EvtStatement};
use toml::{Table, Value as Toml};

use super::{
    events::{self, Dialogue, MissingText},
    exchanges::Exchange,
    lua_eval::{Action, NotConverted, Split, Test, Tree, Value},
};

/// MAP-909: the first id of the Lua scripts' events.
pub(crate) const FIRST_ID: i64 = 1_073_741_824;

/// MAP-909: the id of file `file`'s event `event`.
pub(crate) fn id(file: usize, event: i64) -> i64 {
    FIRST_ID + 65_536 * file as i64 + event
}

/// MAP-910: the functions that convert as the MAP-552 verb of the same meaning, with the arguments after `UID`.
const PLAIN_VERBS: [(&str, &str); 16] = [
    ("ZoneChange", "ZONE_CHANGE"),
    ("ZoneChangeParty", "ZONE_CHANGE_PARTY"),
    ("ZoneClanChange", "ZONE_CHANGE_CLAN"),
    ("PromoteUserNovice", "PROMOTE_USER_NOVICE"),
    ("PromoteUser", "PROMOTE_USER"),
    ("PromoteKnight", "PROMOTE_KNIGHT"),
    ("SkillPointFree", "SKILL_POINT_FREE"),
    ("StatPointFree", "STAT_POINT_FREE"),
    ("StatPointDistribute", "STAT_POINT_DISTRIBUTE"),
    ("ChangeName", "CHANGE_NAME"),
    ("OpenEditBox", "OPEN_EDITBOX"),
    ("RobAllItemParty", "ROB_ALLITEM_PARTY"),
    ("GoldGain", "GIVE_NOAH"),
    ("GoldLose", "ROB_NOAH"),
    ("ExpChange", "EXP_CHANGE"),
    ("GiveLoyalty", "CHANGE_LOYALTY"),
];

/// MAP-910: the money item, whose count is money.
const MONEY: f64 = 900_000_000.0;

/// One file's events as they are written: each tree's events, the ids generated so far, and the subtrees already
/// written.
pub(crate) struct Writer<'a> {
    file: usize,
    /// The events the file tests, for the choices that lead to them.
    tested: BTreeSet<i64>,
    dialogue: &'a Dialogue,
    /// MAP-911: each helper row by number: its quest, state and exchange, for `SaveEvent` and `RunSelectExchange`.
    helpers: &'a BTreeMap<i64, (i64, i64, i64)>,
    /// The export's exchange rows, for `CheckExchange` and `GetMaxExchange`.
    exchanges: &'a BTreeMap<i32, Exchange>,
    next: i64,
    written: BTreeMap<String, i64>,
    pub events: Vec<Table>,
    /// Q-2716: the menu choices written that close the dialogue, their event not in the file.
    pub closing: usize,
    /// Q-2720: the `effects.events` entries the written `effect` actions start: each name's effect and joint.
    pub effect_events: BTreeMap<String, (i64, i64)>,
    /// Q-2720: the `ShowEffect` and `ShowNpcEffect` calls written as nothing, their skill, item or effect missing.
    pub effects_skipped: usize,
}

impl<'a> Writer<'a> {
    pub(crate) fn new(
        file: usize,
        tested: BTreeSet<i64>,
        dialogue: &'a Dialogue,
        helpers: &'a BTreeMap<i64, (i64, i64, i64)>,
        exchanges: &'a BTreeMap<i32, Exchange>,
    ) -> Self {
        let next = tested.last().map_or(0, |last| last + 1);
        Self {
            file,
            tested,
            dialogue,
            helpers,
            exchanges,
            next,
            written: BTreeMap::new(),
            events: Vec::new(),
            closing: 0,
            effect_events: BTreeMap::new(),
            effects_skipped: 0,
        }
    }

    /// Writes event `event`'s tree under its own id; nothing is written when any part of it isn't converted.
    pub(crate) fn write(&mut self, event: i64, tree: &Tree) -> Result<(), NotConverted> {
        let mark = (
            self.events.len(),
            self.next,
            self.written.clone(),
            self.closing,
            self.effect_events.clone(),
            self.effects_skipped,
        );
        let result = self.tree(tree, Some(id(self.file, event)));
        if result.is_err() {
            self.events.truncate(mark.0);
            self.next = mark.1;
            self.written = mark.2;
            self.closing = mark.3;
            self.effect_events = mark.4;
            self.effects_skipped = mark.5;
        }
        result.map(|_| ())
    }

    /// A generated event's id.
    fn generated(&mut self) -> Result<i64, NotConverted> {
        if self.next > 65_535 {
            return Err(NotConverted::TooManyLeaves);
        }
        self.next += 1;
        Ok(id(self.file, self.next - 1))
    }

    /// The event of `tree`: its actions, then the run of its split's first event; the event's id.
    fn tree(&mut self, tree: &Tree, own: Option<i64>) -> Result<i64, NotConverted> {
        let key = format!("{tree:?}");
        if own.is_none()
            && let Some(&id) = self.written.get(&key)
        {
            return Ok(id);
        }
        let id = match own {
            Some(id) => id,
            None => self.generated()?,
        };
        if own.is_none() {
            self.written.insert(key, id);
        }
        let (completes, saves) = self.select_exchanges(&tree.actions)?;
        let mut actions = Vec::new();
        for (index, action) in tree.actions.iter().enumerate() {
            if saves.contains(&index) {
                continue;
            }
            match completes.get(&index) {
                Some(&quest) => actions.push(op("quest_complete", [("quest", quest.into())])),
                None => actions.extend(self.action(action)?),
            }
        }
        match &tree.split {
            None => {}
            Some(split @ Split::Test(test, yes, no)) => {
                let key = format!("{split:?}");
                let test_id = match self.written.get(&key) {
                    Some(&id) => id,
                    None => {
                        let (conditions, swapped) = condition(test, self.exchanges, &self.dialogue.weights)?;
                        let (yes, no) = if swapped { (no, yes) } else { (yes, no) };
                        let test_id = self.generated()?;
                        self.written.insert(key, test_id);
                        let then = self.tree(yes, None)?;
                        let otherwise = self.tree(no, None)?;
                        self.events
                            .push(event(test_id, conditions, vec![run(then)], Some(otherwise)));
                        test_id
                    }
                };
                actions.push(run(test_id));
            }
            Some(Split::Dice(outcomes)) => {
                // MAP-552: each outcome k is `CHECK_DICE k`, tested in turn.
                let tests: Vec<i64> = (0..outcomes.len())
                    .map(|_| self.generated())
                    .collect::<Result<_, _>>()?;
                for (index, outcome) in outcomes.iter().enumerate() {
                    let body = self.tree(outcome, None)?;
                    let check = events::condition(&statement("CHECK_DICE", &[index as i64 + 1]))
                        .ok_or(NotConverted::Function("RollDice".into()))?;
                    self.events.push(event(
                        tests[index],
                        vec![check],
                        vec![run(body)],
                        tests.get(index + 1).copied(),
                    ));
                }
                actions.push(run(tests[0]));
            }
            Some(Split::Pay(pay, none, already, paid)) => {
                // Q-2718: `ranking_pay` with each branch that does something as its event.
                let mut converted = self.action(pay)?;
                for (key, branch) in [("none", none), ("already", already), ("paid", paid)] {
                    if branch.actions.is_empty() && branch.split.is_none() {
                        continue;
                    }
                    let event = self.tree(branch, None)?;
                    for fields in &mut converted {
                        fields.insert(key.into(), event.into());
                    }
                }
                actions.extend(converted);
            }
            Some(Split::Outcome(reset, done, refused)) => {
                // MAP-910 (Q-2716): the reset, its `on_fail` the refused branch (the default stop when that does
                // nothing), then the branch where it was done.
                let mut converted = self.action(reset)?;
                if !refused.actions.is_empty() || refused.split.is_some() {
                    let otherwise = self.tree(refused, None)?;
                    for fields in &mut converted {
                        fields.insert("on_fail".into(), otherwise.into());
                    }
                }
                actions.extend(converted);
                let then = self.tree(done, None)?;
                actions.push(run(then));
            }
        }
        self.events.push(event(id, Vec::new(), actions, None));
        Ok(id)
    }

    /// MAP-910: each `RunSelectExchange(n)` of `actions` is `quest_complete` of the quest whose exchange is n, together
    /// with the `SaveEvent` among them that sets that quest, which it replaces; without one it isn't converted. The
    /// completions by the index of their call, and the indices of the `SaveEvent`s they take.
    fn select_exchanges(
        &self,
        actions: &[Action],
    ) -> Result<(BTreeMap<usize, i64>, BTreeSet<usize>), NotConverted> {
        let mut completes = BTreeMap::new();
        let mut saves = BTreeSet::new();
        for (index, action) in actions.iter().enumerate() {
            if action.name != "RunSelectExchange" {
                continue;
            }
            let Some(Value::Number(n)) = action.args.get(1) else {
                return Err(NotConverted::UnknownUse(action.line));
            };
            let found = actions.iter().enumerate().find_map(|(other, save)| {
                let Some(Value::Number(row)) = save.args.get(1) else {
                    return None;
                };
                let &(quest, _, exchange) = self.helpers.get(&(*row as i64))?;
                (matches!(save.name.as_str(), "SaveEvent" | "UpdateEvent")
                    && !saves.contains(&other)
                    && exchange == *n as i64)
                    .then_some((other, quest))
            });
            let Some((other, quest)) = found else {
                return Err(NotConverted::Function(action.name.clone()));
            };
            saves.insert(other);
            completes.insert(index, quest);
        }
        Ok((completes, saves))
    }

    /// MAP-910: an action's events; an action of no effect gives none.
    fn action(&mut self, action: &Action) -> Result<Vec<Table>, NotConverted> {
        let converted = self.action_fields(action)?;
        // Q-2720: a talk or menu with neither a text nor a choice label the client has isn't converted.
        let shown = |key: Option<&Toml>| {
            key.and_then(Toml::as_str)
                .and_then(|key| self.dialogue.strings.get(key))
                .is_some_and(|text| !text.trim().is_empty())
        };
        for fields in &converted {
            if !matches!(fields.get("op").and_then(Toml::as_str), Some("menu" | "say")) {
                continue;
            }
            let labelled = fields
                .get("choices")
                .and_then(Toml::as_array)
                .into_iter()
                .flatten()
                .any(|choice| shown(choice.get("label")));
            if !shown(fields.get("text")) && !labelled {
                return Err(NotConverted::Unshowable(action.line));
            }
        }
        Ok(converted)
    }

    /// `action`'s events before the check of what the client can show.
    fn action_fields(&mut self, action: &Action) -> Result<Vec<Table>, NotConverted> {
        let number = |index: usize| match action.args.get(index) {
            Some(Value::Number(n)) if n.fract() == 0.0 => Ok(*n as i64),
            _ => Err(NotConverted::UnknownUse(action.line)),
        };
        let not_converted = || NotConverted::Function(action.name.clone());
        let verb = |name: &str, args: &[i64], writer: &mut Self| -> Result<Vec<Table>, NotConverted> {
            let ids: BTreeSet<i32> = writer
                .tested
                .iter()
                .filter_map(|&id| i32::try_from(id).ok())
                .collect();
            let mut missing = MissingText::default();
            let mut warn = |_: String| {};
            let converted = events::action(
                &statement(name, args),
                &ids,
                writer.dialogue,
                &mut warn,
                &mut missing,
            );
            Ok(converted
                .map(|fields| writer.mapped(fields))
                .into_iter()
                .collect())
        };
        match action.name.as_str() {
            // Q-2708: moving an NPC on to its next place, where the engine has `npc_move`; else nothing (Q-2706).
            "ChangePosition" | "CycleSpawn" if npc_move_declared() => Ok(vec![npc_move()]),
            "print" | "SetClearType" | "ChangePosition" | "CycleSpawn" => Ok(Vec::new()),
            // MAP-910 (Q-2718): `RequestReward` pays ranking 3 and `RequestPersonalRankReward` ranking 2.
            "RequestReward" | "RequestPersonalRankReward" => Ok(vec![op(
                "ranking_pay",
                [(
                    "ranking",
                    if action.name == "RequestReward" { 3 } else { 2 }.into(),
                )],
            )]),
            // Q-2720: `ShowEffect(e)`: e is a skill, whose target effect plays on the player at the skill's first self
            // joint; 1 and 2 are effects 20100 and 10106 at the player's place; e of 1,000,000 or more is an item,
            // shown with its icon. A missing skill, effect or item gives nothing, counted.
            "ShowEffect" => {
                let e = number(1)?;
                let found = match e {
                    1 => Some((20_100, -1)),
                    2 => Some((10_106, -1)),
                    1_000_000.. => {
                        if self.dialogue.weights.contains_key(&e) {
                            return Ok(vec![op("showcase", [("item", e.into())])]);
                        }
                        None
                    }
                    _ => self.dialogue.skill_effects.get(&e).copied(),
                };
                let Some((effect, joint)) = found else {
                    self.effects_skipped += 1;
                    return Ok(Vec::new());
                };
                let name = format!("{}{e}", super::lua_quests::EFFECT_PREFIX);
                self.effect_events.insert(name.clone(), (effect, joint));
                Ok(vec![op("effect", [("event", name.into())])])
            }
            // Q-2720: `ShowNpcEffect(e)`: effect e on the NPC (low confidence); one the client lacks gives nothing,
            // counted.
            "ShowNpcEffect" => {
                let e = number(1)?;
                if !self.dialogue.effects.contains(&e) {
                    self.effects_skipped += 1;
                    return Ok(Vec::new());
                }
                let name = format!("{}npc_{e}", super::lua_quests::EFFECT_PREFIX);
                self.effect_events.insert(name.clone(), (e, -1));
                Ok(vec![op("effect", [("event", name.into()), ("on", "npc".into())])])
            }
            // MAP-910 (PRM-011): the fan servers' `GivePremium(k, d)`, kind k for d days.
            "GivePremium" => {
                let (kind, days) = (number(1)?, number(2)?);
                if !(0..=255).contains(&kind) || !(0..=65_535).contains(&days) {
                    return Err(not_converted());
                }
                Ok(vec![op(
                    "premium_give",
                    [("kind", kind.into()), ("days", days.into())],
                )])
            }
            "SelectMsg" => {
                // SelectMsg(UID, k, q, t, npc, m1, e1, ...) is SELECT_MSG k t m1 e1 ...
                let mut args = vec![number(1)?, number(3)?];
                for index in 5..action.args.len() {
                    args.push(number(index)?);
                }
                // Q-2716: a choice to an event the file doesn't test closes the dialogue; counted.
                self.closing += args[2..]
                    .chunks(2)
                    .filter(|pair| pair.len() == 2 && pair[0] >= 0 && !self.tested.contains(&pair[1]))
                    .count();
                verb("SELECT_MSG", &args, self)
            }
            "NpcMsg" => Ok(vec![op(
                "say",
                [
                    ("style", "talk".into()),
                    ("text", format!("ko.quest_talk.{}", number(1)?).into()),
                ],
            )]),
            "GiveItem" | "RobItem" => {
                let (item, count) = (number(1)?, number(2).unwrap_or(1));
                let name = if action.name == "GiveItem" {
                    "GIVE_ITEM"
                } else {
                    "ROB_ITEM"
                };
                let mut converted = verb(name, &[item, count], self)?;
                // MAP-910: an action that fails doesn't end the script.
                for fields in &mut converted {
                    fields.insert("on_fail".into(), "continue".into());
                }
                Ok(converted)
            }
            "RunCountExchange" => {
                // MAP-910: `run` of X(n) with `repeat` 1,000 when the count is `GetMaxExchange(n)` or an input's
                // `HowmuchItem`, or the known count; none does nothing.
                let n = number(1)?;
                let row = i32::try_from(n)
                    .ok()
                    .and_then(|n| self.exchanges.get(&n))
                    .ok_or(NotConverted::NoExchangeRow(n))?;
                let repeat = match action.args.get(2) {
                    Some(Value::Number(count)) if count.fract() == 0.0 => *count as i64,
                    Some(Value::Unknown { call, .. }) if counts_exchange(call, n, row) => 1_000,
                    _ => return Err(NotConverted::UnknownUse(action.line)),
                };
                if repeat <= 0 {
                    return Ok(Vec::new());
                }
                if repeat > 1_000 {
                    return Err(not_converted());
                }
                let mut converted = verb("RUN_EXCHANGE", &[n], self)?;
                if repeat > 1 {
                    for fields in &mut converted {
                        fields.insert("repeat".into(), repeat.into());
                    }
                }
                Ok(converted)
            }
            "RunExchange" | "RunQuestExchange" => {
                let n = number(1)?;
                if !i32::try_from(n).is_ok_and(|n| self.exchanges.contains_key(&n)) {
                    return Err(NotConverted::NoExchangeRow(n));
                }
                verb("RUN_EXCHANGE", &[n], self)
            }
            "ShowMap" => Ok(vec![op(
                "open",
                [("window", "quest_map".into()), ("arg", number(1)?.into())],
            )]),
            "RollDice" => verb("ROLL_DICE", &[number(1)?], self),
            "SaveEvent" | "UpdateEvent" => {
                // MAP-910: row n of the helper table, its quest set to its state; without the row, not converted.
                let row = number(1)?;
                let &(quest, state, _) = self.helpers.get(&row).ok_or(NotConverted::NoHelperRow(row))?;
                let status = usize::try_from(state)
                    .ok()
                    .and_then(|state| events::QUEST_SET_STATES.get(state))
                    .ok_or_else(not_converted)?;
                Ok(vec![op(
                    "quest_set",
                    [
                        ("quest", quest.into()),
                        ("status", (*status).into()),
                        ("step", 1.into()),
                    ],
                )])
            }
            name => match PLAIN_VERBS.iter().find(|&&(function, _)| function == name) {
                // The verb of the same meaning, with the arguments after `UID`.
                Some(&(_, verb_name)) => {
                    let args: Vec<i64> = (1..action.args.len()).map(number).collect::<Result<_, _>>()?;
                    let converted = verb(verb_name, &args, self)?;
                    if converted.is_empty() {
                        return Err(not_converted());
                    }
                    Ok(converted)
                }
                None => Err(not_converted()),
            },
        }
    }

    /// A converted action with each choice's event, a number of this file, as its id.
    fn mapped(&self, mut fields: Table) -> Table {
        if let Some(Toml::Array(choices)) = fields.get_mut("choices") {
            for choice in choices.iter_mut().filter_map(Toml::as_table_mut) {
                if let Some(event) = choice.get("event").and_then(Toml::as_integer) {
                    choice.insert("event".into(), id(self.file, event).into());
                }
            }
        }
        fields
    }
}

/// Q-2708: the action that sends an NPC on to its next place; a spawn without places makes it do nothing.
fn npc_move() -> Table {
    op("npc_move", [("on_fail", "continue".into())])
}

/// Whether the pinned event format has `npc_move` (ZON-101, Q-2708); the same engine release has spawns' `places`.
pub(super) fn npc_move_declared() -> bool {
    static DECLARED: std::sync::LazyLock<bool> = std::sync::LazyLock::new(|| {
        let mut event = Table::from_iter([("id".to_owned(), Toml::Integer(1))]);
        event.insert("do".into(), Toml::Array(vec![Toml::Table(npc_move())]));
        let set = Table::from_iter([
            (
                "format".to_owned(),
                Toml::Integer(i64::from(cs_formats::events::FORMAT_VERSION)),
            ),
            ("event".to_owned(), Toml::Array(vec![Toml::Table(event)])),
        ]);
        toml::to_string(&set).is_ok_and(|text| cs_formats::events::validate(text.as_bytes()).is_ok())
    });
    *DECLARED
}

/// MAP-910: whether `call` is a count `RunCountExchange(n, ...)` runs up to: `GetMaxExchange(n)`, or `HowmuchItem` of
/// one of the exchange's inputs.
fn counts_exchange(call: &ko_formats::lua_quest::Call, n: i64, row: &Exchange) -> bool {
    let arg = |index: usize| match call.args.get(index) {
        Some(ko_formats::lua_quest::Expr::Number(value)) if value.fract() == 0.0 => Some(*value as i64),
        _ => None,
    };
    match call.name.as_str() {
        "GetMaxExchange" => arg(1) == Some(n),
        "HowmuchItem" => arg(1).is_some_and(|item| {
            row.inputs
                .iter()
                .any(|&(input, count)| count > 0 && i64::from(input) == item)
        }),
        _ => false,
    }
}

/// An `EvtStatement` of `verb` with the numbers `args`.
fn statement(verb: &str, args: &[i64]) -> EvtStatement {
    EvtStatement {
        line: 0,
        verb: verb.into(),
        args: args.iter().map(i64::to_string).collect(),
        unreadable: false,
    }
}

fn op<const N: usize>(name: &str, fields: [(&str, Toml); N]) -> Table {
    let mut table = Table::from_iter([("op".to_owned(), Toml::String(name.into()))]);
    table.extend(fields.into_iter().map(|(key, value)| (key.to_owned(), value)));
    table
}

fn run(event: i64) -> Table {
    op("run", [("event", event.into())])
}

fn event(id: i64, when: Vec<Table>, actions: Vec<Table>, otherwise: Option<i64>) -> Table {
    let mut event = Table::from_iter([("id".to_owned(), Toml::Integer(id))]);
    if !when.is_empty() {
        event.insert(
            "when".into(),
            Toml::Array(when.into_iter().map(Toml::Table).collect()),
        );
    }
    event.insert(
        "do".into(),
        Toml::Array(actions.into_iter().map(Toml::Table).collect()),
    );
    if let Some(otherwise) = otherwise {
        event.insert("else".into(), otherwise.into());
    }
    event
}

/// Q-2720: whether a test of a 1-or-0 value holds for 1 and for 0; `None` for an operator that compares nothing.
fn one_or_zero(op: BinOp, value: i64) -> Option<(bool, bool)> {
    let holds = |x: i64| match op {
        BinOp::Eq => Some(x == value),
        BinOp::Ne => Some(x != value),
        BinOp::Lt => Some(x < value),
        BinOp::Le => Some(x <= value),
        BinOp::Gt => Some(x > value),
        BinOp::Ge => Some(x >= value),
        _ => None,
    };
    Some((holds(1)?, holds(0)?))
}

/// The range a test of a count gives: `min`, `max`, and whether it holds outside it instead (`~=`).
fn range(op: BinOp, value: i64, max: i64) -> Option<(i64, i64, bool)> {
    Some(match op {
        BinOp::Ge => (value, max, false),
        BinOp::Gt => (value + 1, max, false),
        BinOp::Le => (0, value, false),
        BinOp::Lt => (0, value - 1, false),
        BinOp::Eq => (value, value, false),
        BinOp::Ne => (value, value, true),
        _ => return None,
    })
}

/// MAP-910: a test as a condition, and whether its branches swap (the condition is the test's opposite).
fn condition(
    test: &Test,
    exchanges: &BTreeMap<i32, Exchange>,
    weights: &BTreeMap<i64, i64>,
) -> Result<(Vec<Table>, bool), NotConverted> {
    let unsupported = || NotConverted::Function(test.query.name.clone());
    let Value::Number(value) = test.value else {
        return Err(NotConverted::UnknownUse(test.query.line));
    };
    if value.fract() != 0.0 {
        return Err(NotConverted::UnknownUse(test.query.line));
    }
    let value = value as i64;
    let arg = |index: usize| match test.query.args.get(index) {
        Some(ko_formats::lua_quest::Expr::Number(n)) => Some(*n),
        _ => None,
    };
    let (verb, args, swapped): (&str, Vec<i64>, bool) = match test.query.name.as_str() {
        "HowmuchItem" => {
            let item = arg(1).ok_or_else(unsupported)?;
            let (min, max, swapped) = range(test.op, value, i64::from(i32::MAX)).ok_or_else(unsupported)?;
            if item == MONEY {
                ("CHECK_NOAH", vec![min.max(0), max], swapped)
            } else {
                ("HOWMUCH_ITEM", vec![item as i64, min.max(0), max], swapped)
            }
        }
        "CheckLevel" | "GetLevel" => {
            let (min, max, swapped) = range(test.op, value, 65_535).ok_or_else(unsupported)?;
            ("CHECK_LV", vec![min.max(0), max], swapped)
        }
        "CheckNation" | "GetNation" => match test.op {
            BinOp::Eq => ("CHECK_NATION", vec![value], false),
            BinOp::Ne => ("CHECK_NATION", vec![value], true),
            _ => return Err(unsupported()),
        },
        "isRoomForItem" => {
            // MAP-910: a place number, or a negative one when there's none; each form that tells room from no room.
            let room = match (test.op, value) {
                (BinOp::Ne, -1) | (BinOp::Ge, 0) | (BinOp::Gt, -1) => true,
                (BinOp::Eq, -1) | (BinOp::Lt, 0) | (BinOp::Le, -1) => false,
                _ => return Err(unsupported()),
            };
            let item = arg(1).ok_or_else(unsupported)? as i64;
            return Ok((vec![op("fits", [("item", item.into())])], !room));
        }
        "CheckGiveSlot" if arg(1).is_none() => {
            // Q-2720: without a number, the number of free places itself.
            let (min, max, swapped) = range(test.op, value, 65_535).ok_or_else(unsupported)?;
            return Ok((
                vec![op(
                    "free_places",
                    [("min", min.max(0).into()), ("max", max.into())],
                )],
                swapped,
            ));
        }
        "CheckGiveSlot" | "CheckGiveWeight" | "CheckChief" | "isClanLeader" | "CheckKnight" => {
            // MAP-910: yes or no, 1 or 0 (Q-2716).
            let holds = match one_or_zero(test.op, value) {
                Some((true, false)) => true,
                Some((false, true)) => false,
                // Q-2720: true or false for both is no test.
                Some((both, _)) => return Ok((Vec::new(), !both)),
                None => return Err(unsupported()),
            };
            let condition = match test.query.name.as_str() {
                // "Has room for n": at least n free places.
                "CheckGiveSlot" => op("free_places", [("min", (arg(1).unwrap_or(1.0) as i64).into())]),
                // Q-2720: `(i, c)` is room for c of item i.
                "CheckGiveWeight" => {
                    let free_min = match (arg(1), arg(2)) {
                        (Some(item), Some(count)) => {
                            let weight = weights.get(&(item as i64)).ok_or_else(unsupported)?;
                            weight.checked_mul(count as i64).ok_or_else(unsupported)?
                        }
                        (Some(weight), None) => weight as i64,
                        _ => return Err(unsupported()),
                    };
                    op("weight", [("free_min", free_min.max(0).into())])
                }
                "CheckKnight" => {
                    events::condition(&statement("CHECK_KNIGHT", &[])).ok_or_else(unsupported)?
                }
                _ => events::condition(&statement("CHECK_CHIEF", &[])).ok_or_else(unsupported)?,
            };
            return Ok((vec![condition], !holds));
        }
        "CheckSkillPoint" => {
            // MAP-910: the points of a skill page, 5 to 8.
            let page = arg(1).ok_or_else(unsupported)? as i64;
            if !(5..=8).contains(&page) {
                return Err(unsupported());
            }
            let (min, max, swapped) = range(test.op, value, 65_535).ok_or_else(unsupported)?;
            ("CHECK_SKILL_POINT", vec![page, min.max(0), max], swapped)
        }
        "CheckLoyalty" | "CheckClanGrade" => {
            let (min, max, swapped) = range(test.op, value, i64::from(i32::MAX)).ok_or_else(unsupported)?;
            let verb = if test.query.name == "CheckLoyalty" {
                "CHECK_LOYALTY"
            } else {
                "CHECK_CLAN_GRADE"
            };
            (verb, vec![min.max(0), max], swapped)
        }
        "PartyCountMembers" => {
            let (min, max, swapped) = range(test.op, value, 8).ok_or_else(unsupported)?;
            return Ok((
                vec![op(
                    "party",
                    [("size_min", min.max(0).into()), ("size_max", max.max(0).into())],
                )],
                swapped,
            ));
        }
        "CheckClass" => match test.op {
            // 51r §3.3's codes: a group below 100, a class at 100 or more.
            BinOp::Eq => ("CHECK_CLASS", vec![value], false),
            BinOp::Ne => ("CHECK_CLASS", vec![value], true),
            _ => return Err(unsupported()),
        },
        "GetPremium" => {
            // MAP-910 (PRM-020): the account's premium kind, 0 without, through the script rule.
            let (min, max, swapped) = range(test.op, value, 255).ok_or_else(unsupported)?;
            let rule = op(
                "rule",
                [
                    ("name", events::PREMIUM_RULE.into()),
                    ("args", vec![min.max(0), max].into()),
                ],
            );
            return Ok((vec![rule], swapped));
        }
        "ExistMonsterQuestSub" => {
            // MAP-910: 1 while a quest with kill needs is active or ready, else 0.
            let holds = match one_or_zero(test.op, value) {
                Some((true, false)) => true,
                Some((false, true)) => false,
                // Q-2720: true or false for both is no test.
                Some((both, _)) => return Ok((Vec::new(), !both)),
                None => return Err(unsupported()),
            };
            // Q-2720: of quest q when given.
            let mut counter = op("quest_counter", []);
            if let Some(quest) = arg(1) {
                counter.insert("quest".into(), (quest as i64).into());
            }
            return Ok((vec![counter], !holds));
        }
        "CountMonsterQuestSub" => {
            // MAP-910: kill counter i - 1 of that quest, in the tested range; Q-2720: `(q, i)` names quest q first.
            let (quest, counter) = match (arg(1), arg(2)) {
                (Some(quest), Some(counter)) => (Some(quest as i64), counter),
                (Some(counter), None) => (None, counter),
                _ => return Err(unsupported()),
            };
            let index = counter as i64 - 1;
            if !(0..=3).contains(&index) {
                return Err(unsupported());
            }
            let (min, max, swapped) = range(test.op, value, i64::from(u32::MAX)).ok_or_else(unsupported)?;
            if max < 0 {
                return Err(unsupported());
            }
            let mut counter = op(
                "quest_counter",
                [
                    ("index", index.into()),
                    ("min", min.max(0).into()),
                    ("max", max.into()),
                ],
            );
            if let Some(quest) = quest {
                counter.insert("quest".into(), quest.into());
            }
            return Ok((vec![counter], swapped));
        }
        "CheckExchange" | "GetMaxExchange" => {
            // MAP-910: 1 or 0 by the exchange's own conditions; tested against 0 only.
            let holds = match one_or_zero(test.op, value) {
                Some((true, false)) => true,
                Some((false, true)) => false,
                // Q-2720: true or false for both is no test.
                Some((both, _)) => return Ok((Vec::new(), !both)),
                None => return Err(unsupported()),
            };
            let n = arg(1).ok_or_else(unsupported)? as i32;
            let row = exchanges.get(&n).ok_or_else(unsupported)?;
            let (events, _) = super::exchanges::events(n, row);
            // An exchange asking for nothing can always run.
            let conditions = events
                .first()
                .map(|event| event.conditions.clone())
                .unwrap_or_default();
            return Ok((conditions, !holds));
        }
        "CheckEventStatus" | "GetQuestStatus" => {
            let quest = arg(1).ok_or_else(unsupported)? as i64;
            match test.op {
                BinOp::Eq => ("CHECK_EXIST_EVENT", vec![quest, value], false),
                BinOp::Ne => ("CHECK_EXIST_EVENT", vec![quest, value], true),
                _ => return Err(unsupported()),
            }
        }
        _ => return Err(unsupported()),
    };
    let condition = events::condition(&statement(verb, &args)).ok_or_else(unsupported)?;
    Ok((vec![condition], swapped))
}

#[cfg(test)]
mod tests {
    use ko_formats::lua_quest::read;

    use super::*;
    use crate::server::lua_eval::{evaluate, events as tested_events};

    fn written(source: &str, event: i64) -> (Result<(), NotConverted>, Vec<Table>) {
        let script = read(source.as_bytes()).unwrap();
        let tested = tested_events(&script);
        let mut dialogue = Dialogue::with_strings(BTreeMap::from([
            ("ko.quest_talk.1".to_owned(), "a".to_owned()),
            ("ko.quest_talk.2".to_owned(), "a".to_owned()),
            ("ko.quest_talk.4001".to_owned(), "a".to_owned()),
            ("ko.quest_talk.4002".to_owned(), "a".to_owned()),
            ("ko.quest_menu.10".to_owned(), "b".to_owned()),
            ("ko.quest_menu.11".to_owned(), "c".to_owned()),
        ]));
        dialogue.weights = BTreeMap::from([(910_001_000, 25)]);
        let helpers = BTreeMap::from([(41, (1203, 1, 0)), (42, (1204, 2, 86))]);
        let exchanges = crate::server::room_events::exchange_rows_from(&[(
            86,
            [(910_117_000, 2), (0, 0), (0, 0), (0, 0), (0, 0)],
            [(900_000_001, 1), (0, 0), (0, 0), (0, 0), (0, 0)],
        )]);
        let mut writer = Writer::new(3, tested, &dialogue, &helpers, &exchanges);
        let result = evaluate(&script, event).and_then(|tree| writer.write(event, &tree));
        (result, writer.events)
    }

    /// MAP-909: the ids: file 3's event E is 1,073,741,824 + 3 × 65,536 + E, and a menu's choices lead to the file's
    /// own events by theirs.
    #[test]
    fn map_909_ids_and_a_menu() {
        let (result, events) = written(
            "if EVENT == 100 then\n  SelectMsg(UID, 2, -1, 4001, 7, 10, 101, 11, 102)\nelseif EVENT == 101 then\n  NpcMsg(UID, 4001, 7)\nend\n",
            100,
        );
        result.unwrap();
        assert_eq!(events.len(), 1);
        assert_eq!(events[0]["id"].as_integer(), Some(id(3, 100)));
        assert_eq!(id(3, 100), 1_073_741_824 + 3 * 65_536 + 100);
        let menu = &events[0]["do"][0];
        assert_eq!(menu["op"].as_str(), Some("menu"));
        assert_eq!(menu["choices"][0]["event"].as_integer(), Some(id(3, 101)));
        assert!(
            menu["choices"][1].get("event").is_none(),
            "102 isn't an event of the file: the choice closes"
        );
    }

    /// MAP-909, MAP-910: a test becomes a generated event with `when` and `else`, ids after the file's own; equal
    /// subtrees are written once; `~=` swaps the branches; items and money tests read as ranges.
    #[test]
    fn map_910_tests_become_generated_events() {
        let (result, events) = written(
            "if EVENT == 1 then\n  if HowmuchItem(UID, 910001000) >= 3 then GiveItem(UID, 5, 1) end\n  if CheckNation(UID) ~= 2 then print(1) end\nend\n",
            1,
        );
        result.unwrap();
        let by_id: BTreeMap<i64, &Table> = events
            .iter()
            .map(|event| (event["id"].as_integer().unwrap(), event))
            .collect();
        let root = by_id[&id(3, 1)];
        let first_test = by_id[&root["do"][0]["event"].as_integer().unwrap()];
        assert_eq!(
            first_test["id"].as_integer(),
            Some(id(3, 2)),
            "generated ids follow the file's own"
        );
        let item = &first_test["when"][0];
        assert_eq!(item["op"].as_str(), Some("item"));
        assert_eq!(item["min"].as_integer(), Some(3));
        let then = by_id[&first_test["do"][0]["event"].as_integer().unwrap()];
        assert_eq!(then["do"][0]["op"].as_str(), Some("give_item"));
        assert_eq!(then["do"][0]["on_fail"].as_str(), Some("continue"));
        // Both branches continue with the same nation test: written once.
        let nation_tests = events
            .iter()
            .filter(|event| {
                event
                    .get("when")
                    .is_some_and(|when| when[0]["op"].as_str() == Some("nation"))
            })
            .count();
        assert_eq!(nation_tests, 1);
        let nation = events
            .iter()
            .find(|event| {
                event
                    .get("when")
                    .is_some_and(|when| when[0]["op"].as_str() == Some("nation"))
            })
            .unwrap();
        // `~= 2` is `nation in [2]` with the branches swapped: holding it leads to the path without the print.
        let holds = by_id[&nation["do"][0]["event"].as_integer().unwrap()];
        assert!(holds["do"].as_array().unwrap().is_empty());
    }

    /// MAP-910: `SaveEvent(n)` sets row n's quest to its state; the plain verbs convert as theirs do; a free place
    /// test reads as `free_places`; a helper row the table lacks leaves the event out.
    #[test]
    fn map_910_save_event_and_plain_verbs() {
        let (result, events) = written(
            "if EVENT == 1 then\n  if CheckGiveSlot(UID, 2) then SaveEvent(UID, 41) end\n  GoldGain(UID, 500)\nend\n",
            1,
        );
        result.unwrap();
        let actions: Vec<&Table> = events
            .iter()
            .flat_map(|event| event["do"].as_array().unwrap())
            .filter_map(Toml::as_table)
            .collect();
        let set = actions
            .iter()
            .find(|action| action["op"].as_str() == Some("quest_set"))
            .unwrap();
        assert_eq!(
            (set["quest"].as_integer(), set["status"].as_str()),
            (Some(1203), Some("active"))
        );
        assert!(
            actions
                .iter()
                .any(|action| action["op"].as_str() == Some("give_money"))
        );
        let slot = events
            .iter()
            .find_map(|event| event.get("when").map(|when| &when[0]))
            .unwrap();
        assert_eq!(
            (slot["op"].as_str(), slot["min"].as_integer()),
            (Some("free_places"), Some(2))
        );
        let (missing, _) = written("if EVENT == 1 then SaveEvent(UID, 43) end\n", 1);
        assert_eq!(missing, Err(NotConverted::NoHelperRow(43)));
    }

    /// MAP-910: `CheckExchange(n)` is exchange n's own conditions; tested as 0 it swaps the branches.
    #[test]
    fn map_910_check_exchange() {
        let (result, events) = written(
            "if EVENT == 1 then\n  if CheckExchange(UID, 86) == 0 then NpcMsg(UID, 4001, 7) else RunExchange(UID, 86) end\nend\n",
            1,
        );
        result.unwrap();
        let test = events.iter().find(|event| event.get("when").is_some()).unwrap();
        let when = test["when"].as_array().unwrap();
        assert!(
            when.iter()
                .any(|c| c["op"].as_str() == Some("item") && c["min"].as_integer() == Some(2))
        );
        let holds: &Table = events
            .iter()
            .find(|event| event["id"].as_integer() == test["do"][0]["event"].as_integer())
            .unwrap();
        assert_eq!(
            holds["do"][0]["op"].as_str(),
            Some("run"),
            "the exchange runs where its conditions hold"
        );
        let (missing, _) = written(
            "if EVENT == 1 then if CheckExchange(UID, 99) == 1 then print(1) end end\n",
            1,
        );
        assert_eq!(missing, Err(NotConverted::Function("CheckExchange".into())));
        let (no_row, _) = written("if EVENT == 1 then RunExchange(UID, 99) end\n", 1);
        assert_eq!(
            no_row,
            Err(NotConverted::NoExchangeRow(99)),
            "a run of an exchange that isn't written"
        );
    }

    /// MAP-910, Q-2706: `CheckClass` tests a class code; the community names map to theirs; moving an NPC on is
    /// counted and not written; a function whose engine part isn't pinned waits for it.
    #[test]
    fn map_910_class_community_names_and_waiting() {
        let (result, events) = written(
            "if EVENT == 1 then\n  if CheckClass(UID) == 1 then UpdateEvent(UID, 41) end\n  ChangePosition()\n  RunQuestExchange(UID, 86)\nend\n",
            1,
        );
        result.unwrap();
        let class = events
            .iter()
            .find_map(|event| event.get("when").map(|when| &when[0]))
            .unwrap();
        assert_eq!(class["op"].as_str(), Some("class"));
        assert!(class["in"].as_array().unwrap().contains(&Toml::Integer(101)));
        let ops: Vec<&str> = events
            .iter()
            .flat_map(|event| event["do"].as_array().unwrap())
            .filter_map(|action| action["op"].as_str())
            .collect();
        assert!(ops.contains(&"quest_set") && ops.contains(&"run"), "{ops:?}");
        // Q-2720: `RunSelectExchange(n)` without the `SaveEvent` of the quest whose exchange is n isn't converted.
        let (alone, _) = written("if EVENT == 1 then RunSelectExchange(UID, 86) end\n", 1);
        assert_eq!(alone, Err(NotConverted::Function("RunSelectExchange".into())));
        let (result, events) = written(
            "if EVENT == 1 then RunSelectExchange(UID, 86) SaveEvent(UID, 42) NpcMsg(UID, 4001, 7) end\n",
            1,
        );
        assert_eq!(result, Ok(()));
        let ops: Vec<(Option<&str>, Option<i64>)> = events[0]["do"]
            .as_array()
            .unwrap()
            .iter()
            .map(|action| {
                (
                    action["op"].as_str(),
                    action.get("quest").and_then(Toml::as_integer),
                )
            })
            .collect();
        assert_eq!(ops, [(Some("quest_complete"), Some(1204)), (Some("say"), None)]);
    }

    /// MAP-910: `isRoomForItem(i)` is `fits` of item i, in each form that tells room from no room; `~= 0` doesn't.
    #[test]
    fn map_910_room_for_an_item() {
        for (test, swapped) in [
            ("~= -1", false),
            (">= 0", false),
            ("> -1", false),
            ("== -1", true),
            ("< 0", true),
        ] {
            let source = format!(
                "if EVENT == 1 then if isRoomForItem(UID, 910001000) {test} then NpcMsg(UID, 1, 7) else NpcMsg(UID, 2, 7) end end\n"
            );
            let (result, events) = written(&source, 1);
            result.unwrap();
            let check = events.iter().find(|event| event.get("when").is_some()).unwrap();
            assert_eq!(check["when"][0]["op"].as_str(), Some("fits"), "{test}");
            assert_eq!(check["when"][0]["item"].as_integer(), Some(910_001_000));
            let room: &Table = events
                .iter()
                .find(|event| event["id"].as_integer() == check["do"][0]["event"].as_integer())
                .unwrap();
            let text = room["do"][0]["text"].as_str().unwrap();
            assert_eq!(
                text.ends_with(".2"),
                swapped,
                "{test}: the room branch runs where it fits"
            );
        }
        let (zero, _) = written(
            "if EVENT == 1 then if isRoomForItem(UID, 7) ~= 0 then print(1) end end\n",
            1,
        );
        assert_eq!(zero, Err(NotConverted::Function("isRoomForItem".into())));
    }

    /// MAP-910: a function not yet written leaves the event out, and nothing of it is written.
    #[test]
    fn map_910_an_unwritten_function_writes_nothing() {
        let (result, events) = written(
            "if EVENT == 1 then\n  GiveItem(UID, 5, 1)\n  RunSelectExchange(UID, 99)\nend\n",
            1,
        );
        assert_eq!(result, Err(NotConverted::Function("RunSelectExchange".into())));
        assert!(events.is_empty());
    }

    /// Q-2720: `ShowEffect(e)` plays skill e's target effect at its first self joint through an `effects.events` entry
    /// of its own, 1 and 2 their two effects, an item its showcase; `ShowNpcEffect(e)` effect e on the NPC; what the
    /// client lacks gives nothing, counted, and the event still converts.
    #[test]
    fn q_2720_effects() {
        let script = read(
            b"if EVENT == 1 then\n  ShowEffect(UID, 490001)\n  ShowEffect(UID, 2)\n  ShowEffect(UID, 910001000)\n  \
              ShowNpcEffect(UID, 30001)\n  ShowEffect(UID, 490002)\n  ShowNpcEffect(UID, 30002)\n  \
              ShowEffect(UID, 910002000)\n  NpcMsg(UID, 4001, 7)\nend\n",
        )
        .unwrap();
        let tested = tested_events(&script);
        let mut dialogue = Dialogue::with_strings(BTreeMap::from([(
            "ko.quest_talk.4001".to_owned(),
            "a".to_owned(),
        )]));
        dialogue.weights = BTreeMap::from([(910_001_000, 25)]);
        dialogue.skill_effects = BTreeMap::from([(490_001, (30_005, 3))]);
        dialogue.effects = BTreeSet::from([30_001, 30_005]);
        let (helpers, exchanges) = (BTreeMap::new(), BTreeMap::new());
        let mut writer = Writer::new(3, tested, &dialogue, &helpers, &exchanges);
        let result = evaluate(&script, 1).and_then(|tree| writer.write(1, &tree));
        assert_eq!(result, Ok(()));
        let ops: Vec<String> = writer.events[0]["do"]
            .as_array()
            .unwrap()
            .iter()
            .map(|action| {
                let field = |key: &str| action.get(key).map(|value| value.to_string()).unwrap_or_default();
                format!(
                    "{} {}{}{}",
                    field("op"),
                    field("event"),
                    field("on"),
                    field("item")
                )
            })
            .collect();
        assert_eq!(
            ops,
            [
                r#""effect" "ko_script_490001""#,
                r#""effect" "ko_script_2""#,
                r#""showcase" 910001000"#,
                r#""effect" "ko_script_npc_30001""npc""#,
                r#""say" "#,
            ]
        );
        assert_eq!(
            writer.effect_events,
            BTreeMap::from([
                ("ko_script_2".to_owned(), (10_106, -1)),
                ("ko_script_490001".to_owned(), (30_005, 3)),
                ("ko_script_npc_30001".to_owned(), (30_001, -1)),
            ])
        );
        assert_eq!(writer.effects_skipped, 3);
    }

    /// Q-2720: `CountMonsterQuestSub(q, i)` and `ExistMonsterQuestSub(q)` name quest q; `CheckGiveSlot()` is the number
    /// of free places; a 1-or-0 value compared with another number is decided for 1 and 0 (`>= 0` always holds).
    #[test]
    fn q_2720_counters_free_places_and_one_or_zero() {
        let first_condition = |source: &str| {
            let (result, events) = written(source, 1);
            assert_eq!(result, Ok(()), "{source}");
            events.iter().find_map(|event| {
                event
                    .get("when")
                    .and_then(|when| when.as_array()?.first().cloned())
            })
        };
        let counter = first_condition(
            "if EVENT == 1 then if CountMonsterQuestSub(UID, 512, 2) >= 10 then NpcMsg(UID, 4001, 7) end end\n",
        )
        .unwrap();
        assert_eq!(
            [&counter["quest"], &counter["index"], &counter["min"]].map(Toml::as_integer),
            [Some(512), Some(1), Some(10)]
        );
        let exists = first_condition(
            "if EVENT == 1 then if ExistMonsterQuestSub(UID, 512) == 1 then NpcMsg(UID, 4001, 7) end end\n",
        )
        .unwrap();
        assert_eq!(
            (exists["op"].as_str(), exists["quest"].as_integer()),
            (Some("quest_counter"), Some(512))
        );
        let places = first_condition(
            "if EVENT == 1 then if CheckGiveSlot(UID) >= 3 then NpcMsg(UID, 4001, 7) end end\n",
        )
        .unwrap();
        assert_eq!(
            (
                places["op"].as_str(),
                places["min"].as_integer(),
                places["max"].as_integer()
            ),
            (Some("free_places"), Some(3), Some(65_535))
        );
        for source in [
            "if EVENT == 1 then if ExistMonsterQuestSub(UID) >= 0 then NpcMsg(UID, 4001, 7) end end\n",
            "if EVENT == 1 then if ExistMonsterQuestSub(UID) < 5 then NpcMsg(UID, 4001, 7) end end\n",
        ] {
            assert_eq!(first_condition(source), None, "no test: {source}");
        }
        assert_eq!(
            written(
                "if EVENT == 1 then if CountMonsterQuestSub(UID, 512, 5) > 0 then NpcMsg(UID, 4001, 7) end end\n",
                1
            )
            .0,
            Err(NotConverted::Function("CountMonsterQuestSub".into()))
        );
    }

    /// Q-2720: a variable a test has split on stays split: tested again after an action that changes what it read, the
    /// second test follows from the first; a test the first doesn't decide is still refused.
    #[test]
    fn q_2720_a_value_already_decided() {
        let (result, events) = written(
            "if EVENT == 1 then\n  local n = HowmuchItem(UID, 910001000)\n  if n >= 1 then\n    RobItem(UID, 910001000, 1)\n    \
             if n >= 1 then NpcMsg(UID, 4001, 7) end\n  end\nend\n",
            1,
        );
        assert_eq!(result, Ok(()));
        assert_eq!(
            events.iter().filter(|event| event.get("when").is_some()).count(),
            1,
            "one test"
        );
        let (result, _) = written(
            "if EVENT == 1 then\n  local n = HowmuchItem(UID, 910001000)\n  if n >= 1 then\n    RobItem(UID, 910001000, 1)\n    \
             if n >= 2 then NpcMsg(UID, 4001, 7) end\n  end\nend\n",
            1,
        );
        assert_eq!(result, Err(NotConverted::ChangedBeforeTest(2)));
    }

    /// Q-2720: `CheckGiveWeight(i, c)` is room for c of item i by the weight it counts; an item with no weight isn't
    /// converted; `CheckGiveWeight(w)` stays a weight.
    #[test]
    fn q_2720_room_for_an_items_weight() {
        let free_min = |source: &str| {
            let (result, events) = written(source, 1);
            assert_eq!(result, Ok(()), "{source}");
            events.iter().find_map(|event| {
                let when = event.get("when")?.as_array()?.first()?.clone();
                when.get("free_min")?.as_integer()
            })
        };
        assert_eq!(
            free_min(
                "if EVENT == 1 then if CheckGiveWeight(UID, 910001000, 4) == 1 then NpcMsg(UID, 4001, 7) end end\n"
            ),
            Some(100)
        );
        assert_eq!(
            free_min(
                "if EVENT == 1 then if CheckGiveWeight(UID, 70) == 1 then NpcMsg(UID, 4001, 7) end end\n"
            ),
            Some(70)
        );
        assert_eq!(
            written(
                "if EVENT == 1 then if CheckGiveWeight(UID, 910002000, 4) == 1 then NpcMsg(UID, 4001, 7) end end\n",
                1
            )
            .0,
            Err(NotConverted::Function("CheckGiveWeight".into()))
        );
    }

    /// Q-2720: a talk the client has no text for, or a menu with neither a text nor a label it has, isn't
    /// converted; it never ends the conversion.
    #[test]
    fn q_2720_a_talk_the_client_cannot_show() {
        for source in [
            "if EVENT == 1 then NpcMsg(UID, 8973, 7) end\n",
            "if EVENT == 1 then SelectMsg(UID, 14, -1, 13016, 7, 99, 2) end\nif EVENT == 2 then NpcMsg(UID, 4001, 7) end\n",
        ] {
            assert_eq!(written(source, 1).0, Err(NotConverted::Unshowable(1)), "{source}");
        }
        let (result, _) = written(
            "if EVENT == 1 then SelectMsg(UID, 2, -1, 8973, 7, 10, 2) end\nif EVENT == 2 then NpcMsg(UID, 4001, 7) end\n",
            1,
        );
        assert_eq!(result, Ok(()), "a labelled choice is enough");
    }

    /// Q-2718: `R = RequestReward()` tested for 0, 2 and else is `ranking_pay` 3 whose `none`, `already` and `paid` run
    /// each branch; a branch that does nothing has no event; `RequestPersonalRankReward` pays 2;
    /// `MonthPersonalRankRequestReward` is an unknown function.
    #[test]
    fn q_2718_ranking_pay() {
        let (result, events) = written(
            "if EVENT == 1 then\n  local R = RequestReward(UID)\n  if R == 0 then NpcMsg(UID, 4001, 7)\n  \
             elseif R == 2 then local Ret = 1\n  else NpcMsg(UID, 4002, 7) end\nend\n",
            1,
        );
        assert_eq!(result, Ok(()));
        let by_id = |id: Option<i64>| {
            events
                .iter()
                .find(|event| event["id"].as_integer() == id)
                .unwrap()
        };
        let pay = &by_id(Some(id(3, 1)))["do"][0];
        assert_eq!(
            (pay["op"].as_str(), pay["ranking"].as_integer()),
            (Some("ranking_pay"), Some(3))
        );
        assert!(pay.get("already").is_none(), "a branch that only sets a value");
        assert_eq!(
            by_id(pay["none"].as_integer())["do"][0]["text"].as_str(),
            Some("ko.quest_talk.4001")
        );
        assert_eq!(
            by_id(pay["paid"].as_integer())["do"][0]["text"].as_str(),
            Some("ko.quest_talk.4002")
        );
        let (result, events) = written("if EVENT == 1 then RequestPersonalRankReward(UID) end\n", 1);
        assert_eq!(result, Ok(()));
        assert_eq!(events[0]["do"][0]["ranking"].as_integer(), Some(2));
        assert!(!crate::server::lua_eval::ACTIONS.contains(&"MonthPersonalRankRequestReward"));
    }

    /// MAP-910 (PRM-011, PRM-020): `GivePremium(k, d)` is `premium_give`; a test of `GetPremium()` is the premium
    /// script rule over the tested range; a kind over 255 or days over 65,535 don't convert.
    #[test]
    fn map_910_premium() {
        let (result, events) = written(
            "if EVENT == 1 then\n  if GetPremium(UID) == 0 then GivePremium(UID, 2, 30) end\nend\n",
            1,
        );
        assert_eq!(result, Ok(()));
        let test = events.iter().find(|event| event.get("when").is_some()).unwrap();
        let rule = &test["when"][0];
        assert_eq!(rule["op"].as_str(), Some("rule"));
        assert_eq!(rule["name"].as_str(), Some(events::PREMIUM_RULE));
        assert_eq!(
            rule["args"].as_array().unwrap(),
            &[Toml::Integer(0), Toml::Integer(0)]
        );
        let then = events
            .iter()
            .find(|event| event["id"].as_integer() == test["do"][0]["event"].as_integer())
            .unwrap();
        let give = &then["do"][0];
        assert_eq!(
            (
                give["op"].as_str(),
                give["kind"].as_integer(),
                give["days"].as_integer()
            ),
            (Some("premium_give"), Some(2), Some(30))
        );
        let (result, events) = written(
            "if EVENT == 1 then if GetPremium(UID) > 0 then print(1) end end\n",
            1,
        );
        assert_eq!(result, Ok(()));
        let test = events.iter().find(|event| event.get("when").is_some()).unwrap();
        assert_eq!(
            test["when"][0]["args"].as_array().unwrap(),
            &[Toml::Integer(1), Toml::Integer(255)]
        );
        for source in [
            "if EVENT == 1 then GivePremium(UID, 256, 30) end\n",
            "if EVENT == 1 then GivePremium(UID, 2, 65536) end\n",
        ] {
            assert_eq!(
                written(source, 1).0,
                Err(NotConverted::Function("GivePremium".into())),
                "{source}"
            );
        }
    }

    /// Q-2716: `E = RunExchange(n)` then `if E == 0` runs the exchange where its conditions hold, then the branch of 0;
    /// elsewhere the other branch.
    #[test]
    fn q_2716_an_exchange_whose_result_is_tested() {
        let (result, events) = written(
            "if EVENT == 1 then\n  local E = RunExchange(UID, 86)\n  if E == 0 then NpcMsg(UID, 4001, 7) else NpcMsg(UID, 4002, 7) end\nend\n",
            1,
        );
        assert_eq!(result, Ok(()));
        let by_id = |id: Option<i64>| {
            events
                .iter()
                .find(|event| event["id"].as_integer() == id)
                .unwrap()
        };
        let test = events.iter().find(|event| event.get("when").is_some()).unwrap();
        assert!(
            !test["when"].as_array().unwrap().is_empty(),
            "the exchange's own conditions"
        );
        let ran = by_id(test["do"][0]["event"].as_integer());
        let exchange = i64::from(crate::server::exchanges::exchange_event(86).unwrap());
        assert_eq!(ran["do"][0]["op"].as_str(), Some("run"));
        assert_eq!(ran["do"][0]["event"].as_integer(), Some(exchange));
        assert_eq!(ran["do"][1]["text"].as_str(), Some("ko.quest_talk.4001"));
        let not_ran = by_id(test["else"].as_integer());
        assert_eq!(not_ran["do"][0]["text"].as_str(), Some("ko.quest_talk.4002"));
    }

    /// Q-2716: a tested reset is `reset` with `on_fail` the refused branch, then the done one; with nothing to do when
    /// refused, the default stop.
    #[test]
    fn q_2716_a_reset_whose_result_is_tested() {
        let (result, events) = written(
            "if EVENT == 1 then\n  local R = StatPointFree(UID)\n  if R == 1 then NpcMsg(UID, 4001, 7) else NpcMsg(UID, 4002, 7) end\nend\n",
            1,
        );
        assert_eq!(result, Ok(()));
        let by_id = |id: Option<i64>| {
            events
                .iter()
                .find(|event| event["id"].as_integer() == id)
                .unwrap()
        };
        let root = by_id(Some(id(3, 1)));
        let reset = &root["do"][0];
        assert_eq!(
            (reset["op"].as_str(), reset["kind"].as_str()),
            (Some("reset"), Some("stats"))
        );
        let refused = by_id(reset["on_fail"].as_integer());
        assert_eq!(refused["do"][0]["text"].as_str(), Some("ko.quest_talk.4002"));
        let done = by_id(root["do"][1]["event"].as_integer());
        assert_eq!(done["do"][0]["text"].as_str(), Some("ko.quest_talk.4001"));
        let (result, events) = written(
            "if EVENT == 1 then local R = SkillPointFree(UID) if R == 1 then NpcMsg(UID, 4001, 7) end end\n",
            1,
        );
        assert_eq!(result, Ok(()));
        let root = events
            .iter()
            .find(|event| event["id"].as_integer() == Some(id(3, 1)))
            .unwrap();
        assert!(root["do"][0].get("on_fail").is_none(), "the default stop");
    }

    /// Q-2716: a yes-or-no function against `true` or `false`, or bare, is its yes or no; a number is always true, and
    /// never equals a boolean.
    #[test]
    fn q_2716_booleans_and_bare_tests() {
        let test_of = |source: &str| {
            let (result, events) = written(source, 1);
            assert_eq!(result, Ok(()), "{source}");
            events
        };
        for (source, swapped) in [
            (
                "if CheckGiveSlot(UID, 2) == true then NpcMsg(UID, 4001, 7) end",
                false,
            ),
            (
                "if CheckGiveSlot(UID, 2) == false then NpcMsg(UID, 4001, 7) end",
                true,
            ),
            ("if CheckGiveSlot(UID, 2) then NpcMsg(UID, 4001, 7) end", false),
        ] {
            let events = test_of(&format!("if EVENT == 1 then {source} end\n"));
            let test = events.iter().find(|event| event.get("when").is_some()).unwrap();
            assert_eq!(test["when"][0]["op"].as_str(), Some("free_places"), "{source}");
            assert_eq!(test["when"][0]["min"].as_integer(), Some(2), "{source}");
            let then = events
                .iter()
                .find(|event| event["id"].as_integer() == test["do"][0]["event"].as_integer())
                .unwrap();
            assert_eq!(then["do"].as_array().unwrap().is_empty(), swapped, "{source}");
        }
        let events = test_of("if EVENT == 1 then if HowmuchItem(UID, 5) then NpcMsg(UID, 4001, 7) end end\n");
        assert!(
            events.iter().all(|event| event.get("when").is_none()),
            "a number is true"
        );
        assert_eq!(events[0]["do"][0]["op"].as_str(), Some("say"));
        let events =
            test_of("if EVENT == 1 then if HowmuchItem(UID, 5) == true then NpcMsg(UID, 4001, 7) end end\n");
        assert!(events[0]["do"].as_array().unwrap().is_empty(), "never equal");
        let events =
            test_of("if EVENT == 1 then if CheckSkillPoint(UID, 5) > 59 then NpcMsg(UID, 4001, 7) end end\n");
        let test = events.iter().find(|event| event.get("when").is_some()).unwrap();
        let points = &test["when"][0];
        assert_eq!(points["op"].as_str(), Some("skill_points"));
        assert_eq!(
            [&points["page"], &points["min"], &points["max"]].map(Toml::as_integer),
            [Some(5), Some(60), Some(65_535)]
        );
    }

    /// MAP-910 (Q-2708): `ChangePosition` and `CycleSpawn` send the NPC on (`npc_move`, continuing on failure) where
    /// the engine has it, and write nothing where it hasn't (Q-2706).
    #[test]
    fn map_910_moving_an_npc_on() {
        for call in ["ChangePosition(UID)", "CycleSpawn(UID)"] {
            let (result, events) = written(
                &format!("if EVENT == 1 then {call} NpcMsg(UID, 4001, 7) end\n"),
                1,
            );
            assert_eq!(result, Ok(()), "{call}");
            let actions = events[0]["do"].as_array().unwrap();
            if npc_move_declared() {
                assert_eq!(actions[0]["op"].as_str(), Some("npc_move"), "{call}");
                assert_eq!(actions[0]["on_fail"].as_str(), Some("continue"), "{call}");
                assert_eq!(actions.len(), 2, "{call}");
            } else {
                assert_eq!(actions.len(), 1, "{call}");
            }
        }
    }

    /// MAP-910: `CountMonsterQuestSub(i)` is `quest_counter` with index i - 1 and the tested range;
    /// `ExistMonsterQuestSub()` is `quest_counter` without an index, `== 0` being its opposite.
    #[test]
    fn map_910_kill_counters() {
        let (result, events) = written(
            "if EVENT == 1 then if CountMonsterQuestSub(UID, 2) >= 5 then NpcMsg(UID, 4001, 7) end end\n",
            1,
        );
        assert_eq!(result, Ok(()));
        let test = events.iter().find(|event| event.get("when").is_some()).unwrap();
        let counter = &test["when"][0];
        assert_eq!(counter["op"].as_str(), Some("quest_counter"));
        assert_eq!(
            [&counter["index"], &counter["min"], &counter["max"]].map(Toml::as_integer),
            [Some(1), Some(5), Some(i64::from(u32::MAX))]
        );
        let (result, events) = written(
            "if EVENT == 1 then if ExistMonsterQuestSub(UID) == 0 then NpcMsg(UID, 4001, 7) end end\n",
            1,
        );
        assert_eq!(result, Ok(()));
        let test = events.iter().find(|event| event.get("when").is_some()).unwrap();
        assert_eq!(test["when"][0]["op"].as_str(), Some("quest_counter"));
        assert!(test["when"][0].get("index").is_none());
        let by_id = |id: Option<i64>| {
            events
                .iter()
                .find(|event| event["id"].as_integer() == id)
                .unwrap()
        };
        let holds = by_id(test["do"][0]["event"].as_integer());
        let otherwise = by_id(test["else"].as_integer());
        assert!(
            holds["do"].as_array().unwrap().is_empty(),
            "the talk is where none is active"
        );
        assert_eq!(otherwise["do"][0]["op"].as_str(), Some("say"));
        let (result, _) = written(
            "if EVENT == 1 then if CountMonsterQuestSub(UID, 5) > 0 then NpcMsg(UID, 4001, 7) end end\n",
            1,
        );
        assert_eq!(
            result,
            Err(NotConverted::Function("CountMonsterQuestSub".into())),
            "four counters"
        );
    }

    /// MAP-910: `RunCountExchange(n, c)` runs X(n) 1,000 times at most for `GetMaxExchange(n)` or an input's
    /// `HowmuchItem`, c times for a known c, and not for another unknown; without the row, not converted.
    #[test]
    fn map_910_counted_exchanges() {
        let exchange_event = i64::from(crate::server::exchanges::exchange_event(86).unwrap());
        for (count, repeat) in [
            ("GetMaxExchange(UID, 86)", Some(1_000)),
            ("HowmuchItem(UID, 910117000)", Some(1_000)),
            ("3", Some(3)),
            ("1", None),
        ] {
            let (result, events) = written(
                &format!("if EVENT == 1 then RunCountExchange(UID, 86, {count}) end\n"),
                1,
            );
            assert_eq!(result, Ok(()), "{count}");
            let run = &events[0]["do"][0];
            assert_eq!(run["op"].as_str(), Some("run"), "{count}");
            assert_eq!(run["event"].as_integer(), Some(exchange_event), "{count}");
            assert_eq!(run.get("repeat").and_then(Toml::as_integer), repeat, "{count}");
        }
        let (result, events) = written("if EVENT == 1 then RunCountExchange(UID, 86, 0) end\n", 1);
        assert_eq!(result, Ok(()));
        assert!(
            events[0]["do"].as_array().unwrap().is_empty(),
            "a count of 0 exchanges nothing"
        );
        let (result, _) = written(
            "if EVENT == 1 then RunCountExchange(UID, 86, HowmuchItem(UID, 5)) end\n",
            1,
        );
        assert!(matches!(result, Err(NotConverted::UnknownUse(_))), "not an input");
        let (result, _) = written("if EVENT == 1 then RunCountExchange(UID, 87, 3) end\n", 1);
        assert_eq!(result, Err(NotConverted::NoExchangeRow(87)));
    }

    /// MAP-910: the zone changes are their verbs, with the arguments after `UID`; the zones are placed later, as the
    /// verbs' are (MAP-552).
    #[test]
    fn map_910_zone_changes() {
        for (call, verb, members) in [
            ("ZoneChange", None, None),
            ("ZoneChangeParty", Some("ZONE_CHANGE_PARTY"), Some("party")),
            ("ZoneClanChange", Some("ZONE_CHANGE_CLAN"), Some("clan")),
        ] {
            let (result, events) = written(&format!("if EVENT == 1 then {call}(UID, 21, 100, 120) end\n"), 1);
            assert_eq!(result, Ok(()), "{call}");
            let action = &events[0]["do"][0];
            assert_eq!(action["op"].as_str(), Some("ko_zone_change"), "{call}");
            assert_eq!(
                [&action["zone"], &action["x"], &action["y"]].map(Toml::as_integer),
                [Some(21), Some(100), Some(120)],
                "{call}"
            );
            assert_eq!(action.get("verb").and_then(Toml::as_str), verb, "{call}");
            assert_eq!(action.get("for").and_then(Toml::as_str), members, "{call}");
        }
    }
}
