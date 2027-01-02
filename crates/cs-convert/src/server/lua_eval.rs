//! MAP-909 (Q-2695): the evaluation of a Lua quest script, read by `ko_formats::lua_quest` and never run. For each
//! event number the file tests, the file is followed from the top with `EVENT` set to it: values the file knows are
//! computed, a call that asks the server something gives an unknown value, and a test of an unknown value against a
//! known one splits the evaluation in two. The result is a tree of actions and tests in their written order.

use std::collections::{BTreeMap, BTreeSet};

use ko_formats::lua_quest::{BinOp, Block, Call, Expr, Script, Stmt, UnOp};

/// MAP-909: the most leaves an event's tree may have.
pub(crate) const MAX_LEAVES: usize = 2048;

/// MAP-909: the most outcomes a `RollDice` splits into.
pub(crate) const MAX_DICE: i64 = 1000;

/// MAP-910's functions that ask the server something: each returns an unknown value a test may split on.
pub(crate) const QUERIES: [&str; 26] = [
    "HowmuchItem",
    "CheckNation",
    "CheckClass",
    "CheckLevel",
    "CheckSkillPoint",
    "CheckStatPoint",
    "CheckLoyalty",
    "CheckClanGrade",
    "CheckChief",
    "CheckKnight",
    "CheckGiveSlot",
    "CheckGiveWeight",
    "ExistMonsterQuestSub",
    "CountMonsterQuestSub",
    "CheckEventStatus",
    "SearchQuest",
    "CheckExchange",
    "GetMaxExchange",
    "PartyCountMembers",
    "GetQuestStatus",
    "GetLevel",
    "GetNation",
    "GetZoneID",
    "isRoomForItem",
    "isClanLeader",
    "GetPremium",
];

/// MAP-910's functions that act, whose value (if any) the file doesn't test, or tests as their result.
pub(crate) const ACTIONS: [&str; 36] = [
    "SelectMsg",
    "SaveEvent",
    "RunExchange",
    "RunCountExchange",
    "RunSelectExchange",
    "GiveItem",
    "RobItem",
    "NpcMsg",
    "ShowMap",
    "ShowEffect",
    "ShowNpcEffect",
    "ZoneChange",
    "ZoneChangeParty",
    "ZoneClanChange",
    "PromoteUser",
    "PromoteKnight",
    "PromoteUserNovice",
    "SkillPointFree",
    "StatPointFree",
    "StatPointDistribute",
    "ChangeName",
    "OpenEditBox",
    "RobAllItemParty",
    "RequestReward",
    "RequestPersonalRankReward",
    "print",
    "SetClearType",
    "RunQuestExchange",
    "UpdateEvent",
    "GoldGain",
    "GoldLose",
    "ExpChange",
    "GiveLoyalty",
    "GivePremium",
    "ChangePosition",
    "CycleSpawn",
];

/// A value during the evaluation.
#[derive(Clone, Debug, PartialEq)]
pub(crate) enum Value {
    Nil,
    Bool(bool),
    Number(f64),
    Str(String),
    /// What a query returned: unknown until a test splits on it. `epoch` counts the actions before it was read.
    Unknown {
        call: Call,
        epoch: usize,
    },
}

impl Value {
    /// Lua's truth: everything but `nil` and `false`.
    fn truthy(&self) -> Option<bool> {
        match self {
            Self::Nil | Self::Bool(false) => Some(false),
            Self::Unknown { .. } => None,
            _ => Some(true),
        }
    }
}

/// A test the tree splits on: a query's value against a known one.
#[derive(Clone, Debug, PartialEq)]
pub(crate) struct Test {
    pub query: Call,
    pub op: BinOp,
    pub value: Value,
}

/// An action: a call with its arguments computed.
#[derive(Clone, Debug, PartialEq)]
pub(crate) struct Action {
    pub name: String,
    pub args: Vec<Value>,
    pub line: u32,
}

/// An event's tree: its actions in order, then a split or its end.
#[derive(Clone, Debug, PartialEq)]
pub(crate) struct Tree {
    pub actions: Vec<Action>,
    pub split: Option<Split>,
}

#[derive(Clone, Debug, PartialEq)]
pub(crate) enum Split {
    /// A test: its tree when it holds, and when not.
    Test(Test, Box<Tree>, Box<Tree>),
    /// `RollDice(n)`: one tree per outcome, 1 to n.
    Dice(Vec<Tree>),
    /// A reset whose result the file tests (Q-2716): the reset, its tree when done, and when refused.
    Outcome(Action, Box<Tree>, Box<Tree>),
    /// A ranking pay whose result the file tests (Q-2718): the pay, and its trees for no paid place (0), already paid
    /// (2) and paid (anything else).
    Pay(Action, Box<Tree>, Box<Tree>, Box<Tree>),
}

/// MAP-910 (Q-2716): the actions whose result a file may read and test: an exchange's (0 when it ran, the fan servers'
/// `true`) and a reset's (1 when done).
const OUTCOMES: [&str; 7] = [
    "RequestReward",
    "RequestPersonalRankReward",
    "RunExchange",
    "RunCountExchange",
    "RunQuestExchange",
    "StatPointFree",
    "SkillPointFree",
];

/// MAP-910 (Q-2716): the yes-or-no functions, which a file may compare with `true` or `false` or test bare.
pub(crate) const YES_NO: [&str; 8] = [
    "CheckExchange",
    "CheckGiveSlot",
    "CheckGiveWeight",
    "CheckKnight",
    "CheckChief",
    "ExistMonsterQuestSub",
    "isRoomForItem",
    "isClanLeader",
];

/// A yes-or-no function's yes (`holds`) or no as a test of its number: a place number or -1 for `isRoomForItem`, else 1
/// or 0.
fn yes_no(call: &Call, holds: bool) -> (BinOp, Value) {
    let zero = Value::Number(0.0);
    match (call.name == "isRoomForItem", holds) {
        (true, true) => (BinOp::Ge, zero),
        (true, false) => (BinOp::Lt, zero),
        (false, true) => (BinOp::Ne, zero),
        (false, false) => (BinOp::Eq, zero),
    }
}

/// Why an event is not converted (MAP-909).
#[derive(Clone, Debug, PartialEq, Eq, PartialOrd, Ord)]
pub(crate) enum NotConverted {
    /// A function outside MAP-910, by name.
    Function(String),
    /// An unknown value used for anything but a test against a known one.
    UnknownUse(u32),
    /// An action between a value's reading and its test.
    ChangedBeforeTest(u32),
    /// More than [`MAX_LEAVES`] leaves.
    TooManyLeaves,
    /// A block of the file the reader couldn't read.
    Unreadable(u32),
    /// `SaveEvent(n)` (or `UpdateEvent(n)`) with no helper row n: the scripts and the database don't belong together.
    NoHelperRow(i64),
    /// `RunExchange(n)` with no exchange row n.
    NoExchangeRow(i64),
    /// A talk or menu with neither a text nor a choice the client can show (Q-2720), at its line.
    Unshowable(u32),
}

/// The event numbers a script tests: each `EVENT == n` (or `n == EVENT`) it holds.
pub(crate) fn events(script: &Script) -> BTreeSet<i64> {
    let mut found = BTreeSet::new();
    fn expr(value: &Expr, found: &mut BTreeSet<i64>) {
        match value {
            Expr::Binary(BinOp::Eq, a, b) => match (a.as_ref(), b.as_ref()) {
                (Expr::Name(name), Expr::Number(n)) | (Expr::Number(n), Expr::Name(name))
                    if name == "EVENT" && n.fract() == 0.0 =>
                {
                    found.insert(*n as i64);
                }
                (a, b) => {
                    expr(a, found);
                    expr(b, found);
                }
            },
            Expr::Binary(_, a, b) => {
                expr(a, found);
                expr(b, found);
            }
            Expr::Unary(_, a) => expr(a, found),
            _ => {}
        }
    }
    fn block(statements: &Block, found: &mut BTreeSet<i64>) {
        for statement in statements {
            match statement {
                Stmt::If { branches, otherwise } => {
                    for (condition, body) in branches {
                        expr(condition, found);
                        block(body, found);
                    }
                    if let Some(body) = otherwise {
                        block(body, found);
                    }
                }
                Stmt::Do(body) => block(body, found),
                _ => {}
            }
        }
    }
    block(&script.block, &mut found);
    found
}

/// The evaluation's state: the variables, and the actions taken so far on this path.
#[derive(Clone)]
struct State {
    vars: BTreeMap<String, Value>,
    epoch: usize,
    /// The actions taken on this path, in order: a value read at `epoch` is spoiled by those after it that may change
    /// it (Q-2705).
    history: Vec<String>,
    /// The leaves made so far, shared by every path, so that a tree past [`MAX_LEAVES`] stops at once.
    leaves: std::rc::Rc<std::cell::Cell<usize>>,
    /// The tests decided on this path, each query's (name and arguments), with its outcome; an action that may change
    /// what the query reads forgets them (MAP-909: tests of one value beside each other).
    facts: Vec<Fact>,
    /// Whether the event asked `SearchQuest` (MAP-911: its greeting).
    searched: std::rc::Rc<std::cell::Cell<bool>>,
}

/// A leaf: the path's actions and its end; counted against [`MAX_LEAVES`].
fn leaf(actions: Vec<Action>, state: &State) -> Result<Tree, NotConverted> {
    state.leaves.set(state.leaves.get() + 1);
    if state.leaves.get() > MAX_LEAVES {
        return Err(NotConverted::TooManyLeaves);
    }
    Ok(Tree { actions, split: None })
}

/// The rest of the file to follow: the statements of each enclosing block still to run, innermost last.
type Rest<'a> = Vec<&'a [Stmt]>;

/// Evaluates the script for event `event`.
#[cfg(test)]
pub(crate) fn evaluate(script: &Script, event: i64) -> Result<Tree, NotConverted> {
    evaluate_searching(script, event).map(|(tree, _)| tree)
}

/// The event's tree, and whether it asked `SearchQuest` on the way (MAP-911).
pub(crate) fn evaluate_searching(script: &Script, event: i64) -> Result<(Tree, bool), NotConverted> {
    let searched = std::rc::Rc::new(std::cell::Cell::new(false));
    let state = State {
        vars: BTreeMap::from([
            ("EVENT".to_owned(), Value::Number(event as f64)),
            ("UID".to_owned(), Value::Number(0.0)),
        ]),
        epoch: 0,
        history: Vec::new(),
        leaves: Default::default(),
        facts: Vec::new(),
        searched: searched.clone(),
    };
    let tree = run(vec![&script.block[..]], state)?;
    Ok((tree, searched.get()))
}

/// Follows the file from `rest` on, building the tree.
fn run(mut rest: Rest<'_>, mut state: State) -> Result<Tree, NotConverted> {
    let mut actions = Vec::new();
    loop {
        let Some(statements) = rest.last_mut() else {
            return leaf(actions, &state);
        };
        let Some((statement, tail)) = statements.split_first() else {
            rest.pop();
            continue;
        };
        *statements = tail;
        match statement {
            Stmt::Local { names, values } | Stmt::Assign { names, values } if matches!(values.first(), Some(Expr::Call(call)) if call.name == "RollDice") =>
            {
                let Some(Expr::Call(call)) = values.first() else {
                    unreachable!()
                };
                return dice(call, Some(&names[0]), actions, rest, state);
            }
            Stmt::Local { names, values } | Stmt::Assign { names, values } if matches!(values.first(), Some(Expr::Call(call)) if OUTCOMES.contains(&call.name.as_str())) =>
            {
                let Some(Expr::Call(call)) = values.first() else {
                    unreachable!()
                };
                return outcome(call, &names[0], actions, rest, state);
            }
            Stmt::Local { names, values } | Stmt::Assign { names, values } => {
                for (index, name) in names.iter().enumerate() {
                    let value = match values.get(index) {
                        Some(value) => value_of(value, &state)?,
                        None => Value::Nil,
                    };
                    state.vars.insert(name.clone(), value);
                }
            }
            Stmt::Call(call) if call.name == "RollDice" => return dice(call, None, actions, rest, state),
            Stmt::Call(call) => {
                if QUERIES.contains(&call.name.as_str()) {
                    // A query whose value nothing reads asks for nothing.
                    continue;
                }
                actions.push(action(call, &state)?);
                state.epoch += 1;
                state.history.push(call.name.clone());
                forget(&mut state, &call.name);
            }
            Stmt::Return(_) => return leaf(actions, &state),
            Stmt::Do(body) => rest.push(&body[..]),
            Stmt::Unreadable { line, .. } => return Err(NotConverted::Unreadable(*line)),
            Stmt::If { branches, otherwise } => {
                return branch(branches, otherwise.as_ref(), rest, state).map(|tree| prepend(actions, tree));
            }
        }
    }
}

/// `RollDice(n)` (its value into `name`, when assigned): the action, then one path per outcome, 1 to n.
fn dice(
    call: &Call,
    name: Option<&String>,
    mut actions: Vec<Action>,
    rest: Rest<'_>,
    mut state: State,
) -> Result<Tree, NotConverted> {
    let n = match call.args.last().map(|arg| value_of(arg, &state)).transpose()? {
        Some(Value::Number(n)) if n.fract() == 0.0 && (1.0..=MAX_DICE as f64).contains(&n) => n as i64,
        _ => return Err(NotConverted::UnknownUse(call.line)),
    };
    actions.push(action(call, &state)?);
    state.epoch += 1;
    state.history.push(call.name.clone());
    forget(&mut state, &call.name);
    let outcomes = (1..=n)
        .map(|outcome| {
            let mut state = state.clone();
            if let Some(name) = name {
                state.vars.insert(name.clone(), Value::Number(outcome as f64));
            }
            run(rest.clone(), state)
        })
        .collect::<Result<_, _>>()?;
    Ok(Tree {
        actions,
        split: Some(Split::Dice(outcomes)),
    })
}

/// MAP-910 (Q-2716): an exchange or a reset whose result goes into `name`. The exchange runs when its conditions hold
/// (a test of `CheckExchange(n)`), its result then saying it ran; a reset is tried, and the file goes on by its result.
fn outcome(
    call: &Call,
    name: &str,
    actions: Vec<Action>,
    rest: Rest<'_>,
    state: State,
) -> Result<Tree, NotConverted> {
    let taken = action(call, &state)?;
    let mut done = state.clone();
    done.epoch += 1;
    done.history.push(call.name.clone());
    forget(&mut done, &call.name);
    if call.name.starts_with("Request") {
        // Q-2718: 0 no paid place, 2 already paid, anything else paid.
        done.vars.insert(name.to_owned(), Value::Number(1.0));
        let mut none = state.clone();
        none.vars.insert(name.to_owned(), Value::Number(0.0));
        let mut already = state;
        already.vars.insert(name.to_owned(), Value::Number(2.0));
        let none = run(rest.clone(), none)?;
        let already = run(rest.clone(), already)?;
        let paid = run(rest, done)?;
        let split = Split::Pay(taken, Box::new(none), Box::new(already), Box::new(paid));
        return Ok(Tree {
            actions,
            split: Some(split),
        });
    }
    let (ran, refused) = match call.name.as_str() {
        "RunQuestExchange" => (Value::Bool(true), Value::Bool(false)),
        "RunExchange" | "RunCountExchange" => (Value::Number(0.0), Value::Number(1.0)),
        _ => (Value::Number(1.0), Value::Number(0.0)),
    };
    done.vars.insert(name.to_owned(), ran);
    let mut not_done = state;
    not_done.vars.insert(name.to_owned(), refused);
    let yes = run(rest.clone(), done)?;
    let no = run(rest, not_done)?;
    let split = if call.name.ends_with("Exchange") {
        let Some(Value::Number(n)) = taken.args.get(1) else {
            return Err(NotConverted::UnknownUse(call.line));
        };
        let query = Call {
            name: "CheckExchange".into(),
            args: vec![Expr::Number(0.0), Expr::Number(*n)],
            line: call.line,
        };
        let test = Test {
            query,
            op: BinOp::Ne,
            value: Value::Number(0.0),
        };
        Split::Test(test, Box::new(prepend(vec![taken], yes)), Box::new(no))
    } else {
        Split::Outcome(taken, Box::new(yes), Box::new(no))
    };
    Ok(Tree {
        actions,
        split: Some(split),
    })
}

/// `actions` before `tree`'s own.
fn prepend(mut actions: Vec<Action>, tree: Tree) -> Tree {
    actions.extend(tree.actions);
    Tree {
        actions,
        split: tree.split,
    }
}

/// An `if` chain: the first branch whose condition holds runs, then the rest of the file.
fn branch<'a>(
    branches: &'a [(Expr, Block)],
    otherwise: Option<&'a Block>,
    rest: Rest<'a>,
    state: State,
) -> Result<Tree, NotConverted> {
    let Some(((condition, body), later)) = branches.split_first() else {
        let mut rest = rest;
        if let Some(body) = otherwise {
            rest.push(&body[..]);
        }
        return run(rest, state);
    };
    let then = |state: State| {
        let mut rest = rest.clone();
        rest.push(&body[..]);
        run(rest, state)
    };
    let or_else = |state: State| branch(later, otherwise, rest.clone(), state);
    decide(condition, &state, &then, &or_else)
}

/// Follows `then` where `condition` holds and `or_else` where it doesn't, splitting on each test of an unknown value.
fn decide(
    condition: &Expr,
    state: &State,
    then: &dyn Fn(State) -> Result<Tree, NotConverted>,
    or_else: &dyn Fn(State) -> Result<Tree, NotConverted>,
) -> Result<Tree, NotConverted> {
    match condition {
        Expr::Binary(BinOp::And, a, b) => {
            decide(a, state, &|state| decide(b, &state, then, or_else), or_else)
        }
        Expr::Binary(BinOp::Or, a, b) => decide(a, state, then, &|state| decide(b, &state, then, or_else)),
        Expr::Unary(UnOp::Not, a) => decide(a, state, or_else, then),
        Expr::Binary(op @ (BinOp::Eq | BinOp::Ne | BinOp::Lt | BinOp::Gt | BinOp::Le | BinOp::Ge), a, b) => {
            let (a, b) = (value_of(a, state)?, value_of(b, state)?);
            match (&a, &b) {
                (Value::Unknown { call, epoch }, known) | (known, Value::Unknown { call, epoch })
                    if !matches!(known, Value::Unknown { .. }) =>
                {
                    // A known value on the left turns the test round.
                    let op = if matches!(a, Value::Unknown { .. }) {
                        *op
                    } else {
                        flip(*op)
                    };
                    // Q-2716: a yes-or-no function against `true` or `false` is its yes or no; a number never equals a
                    // boolean, and Lua fails on ordering them.
                    let (op, known) = match known {
                        Value::Bool(yes) if YES_NO.contains(&call.name.as_str()) => match op {
                            BinOp::Eq | BinOp::Ne => yes_no(call, (op == BinOp::Eq) == *yes),
                            _ => return leaf(Vec::new(), state),
                        },
                        Value::Bool(_) => {
                            return match op {
                                BinOp::Eq => or_else(state.clone()),
                                BinOp::Ne => then(state.clone()),
                                _ => leaf(Vec::new(), state),
                            };
                        }
                        known => (op, known.clone()),
                    };
                    let known = &known;
                    // Q-2720: a value a test has split on stays split, whatever ran since.
                    match settled(&state.facts, &read_key(call, *epoch), op, known) {
                        Some(true) => return then(state.clone()),
                        Some(false) => return or_else(state.clone()),
                        None => {}
                    }
                    if spoiled(call, *epoch, state) {
                        return Err(NotConverted::ChangedBeforeTest(call.line));
                    }
                    let key = fact_key(call);
                    match settled(&state.facts, &key, op, known) {
                        Some(true) => return then(state.clone()),
                        Some(false) => return or_else(state.clone()),
                        None => {}
                    }
                    let test = Test {
                        query: call.clone(),
                        op,
                        value: known.clone(),
                    };
                    let yes = then(learned(state, &key, call, *epoch, op, known, true))?;
                    let no = or_else(learned(state, &key, call, *epoch, op, known, false))?;
                    Ok(Tree {
                        actions: Vec::new(),
                        split: Some(Split::Test(test, Box::new(yes), Box::new(no))),
                    })
                }
                (Value::Unknown { call, .. }, _) => Err(NotConverted::UnknownUse(call.line)),
                _ => match compare(*op, &a, &b) {
                    Some(true) => then(state.clone()),
                    Some(false) => or_else(state.clone()),
                    // Lua fails on such a test, and the script ends there, as on the server.
                    None => leaf(Vec::new(), state),
                },
            }
        }
        other => match value_of(other, state)? {
            // Q-2716: a number is true, as in Lua; a yes-or-no function tested bare is its yes.
            Value::Unknown { call, .. } if !YES_NO.contains(&call.name.as_str()) => then(state.clone()),
            Value::Unknown { call, epoch } => {
                let (op, value) = yes_no(&call, true);
                // Q-2720: a value a test has split on stays split, whatever ran since.
                match settled(&state.facts, &read_key(&call, epoch), op, &value) {
                    Some(true) => return then(state.clone()),
                    Some(false) => return or_else(state.clone()),
                    None => {}
                }
                if spoiled(&call, epoch, state) {
                    return Err(NotConverted::ChangedBeforeTest(call.line));
                }
                let key = fact_key(&call);
                match settled(&state.facts, &key, op, &value) {
                    Some(true) => return then(state.clone()),
                    Some(false) => return or_else(state.clone()),
                    None => {}
                }
                let yes = then(learned(state, &key, &call, epoch, op, &value, true))?;
                let no = or_else(learned(state, &key, &call, epoch, op, &value, false))?;
                let test = Test {
                    query: call,
                    op,
                    value,
                };
                Ok(Tree {
                    actions: Vec::new(),
                    split: Some(Split::Test(test, Box::new(yes), Box::new(no))),
                })
            }
            known => match known.truthy() {
                Some(true) => then(state.clone()),
                _ => or_else(state.clone()),
            },
        },
    }
}

/// A decided test: the query's key, what it reads, the test and its outcome.
#[derive(Clone, Debug)]
struct Fact {
    key: String,
    reads: &'static [&'static str],
    op: BinOp,
    value: Value,
    holds: bool,
}

/// A query's name and arguments: two reads of it with no change between give the same value.
fn fact_key(call: &Call) -> String {
    format!("{}{:?}", call.name, call.args)
}

/// The key of one reading of a query, at the epoch it was read: what a test of it learnt no action forgets (Q-2720).
fn read_key(call: &Call, epoch: usize) -> String {
    format!("{}@{epoch}", fact_key(call))
}

/// `state` having learnt that the test holds or not, of the query and of its reading at `epoch`.
fn learned(
    state: &State,
    key: &str,
    call: &Call,
    epoch: usize,
    op: BinOp,
    value: &Value,
    holds: bool,
) -> State {
    let mut state = state.clone();
    state.facts.push(Fact {
        key: key.to_owned(),
        reads: reads(call),
        op,
        value: value.clone(),
        holds,
    });
    state.facts.push(Fact {
        key: read_key(call, epoch),
        reads: &[],
        op,
        value: value.clone(),
        holds,
    });
    state
}

/// Whether the facts already decide the test.
fn settled(facts: &[Fact], key: &str, op: BinOp, value: &Value) -> Option<bool> {
    for fact in facts.iter().filter(|fact| fact.key == key) {
        if fact.op == op && fact.value == *value {
            return Some(fact.holds);
        }
        // The query's value itself, where a fact says it.
        let equal = matches!((fact.op, fact.holds), (BinOp::Eq, true) | (BinOp::Ne, false));
        if equal && let Some(outcome) = compare(op, &fact.value, value) {
            return Some(outcome);
        }
        // What it isn't.
        let unequal = matches!((fact.op, fact.holds), (BinOp::Eq, false) | (BinOp::Ne, true));
        if unequal && fact.value == *value {
            match op {
                BinOp::Eq => return Some(false),
                BinOp::Ne => return Some(true),
                _ => {}
            }
        }
    }
    None
}

/// Forgets the facts an action may have changed (Q-2705).
fn forget(state: &mut State, action: &str) {
    let changed: Vec<&str> = CHANGES
        .iter()
        .filter(|(name, _)| *name == action)
        .flat_map(|(_, values)| values.iter().copied())
        .collect();
    state
        .facts
        .retain(|fact| !fact.reads.iter().any(|value| changed.contains(value)));
}

/// MAP-909 (Q-2705): what each action may change.
const CHANGES: [(&str, &[&str]); 20] = [
    ("PromoteUser", &["class", "clan"]),
    ("PromoteUserNovice", &["class", "clan"]),
    ("PromoteKnight", &["class", "clan"]),
    ("ExpChange", EXCHANGE),
    ("RunExchange", EXCHANGE),
    ("RunCountExchange", EXCHANGE),
    (
        "RunSelectExchange",
        &[
            "level", "items", "money", "loyalty", "places", "weight", "points", "quest",
        ],
    ),
    ("RunQuestExchange", EXCHANGE),
    ("GiveItem", GOODS),
    ("RobItem", GOODS),
    ("RobAllItemParty", GOODS),
    ("GoldGain", GOODS),
    ("GoldLose", GOODS),
    ("GiveLoyalty", &["loyalty"]),
    ("SaveEvent", &["quest"]),
    ("UpdateEvent", &["quest"]),
    ("SkillPointFree", &["points"]),
    ("StatPointFree", &["points"]),
    ("StatPointDistribute", &["points"]),
    ("GivePremium", &["premium"]),
];
const EXCHANGE: &[&str] = &["level", "items", "money", "loyalty", "places", "weight", "points"];
const GOODS: &[&str] = &["items", "money", "places", "weight"];

/// MAP-909 (Q-2705): what a query reads; the exchange tests read everything but premium.
fn reads(call: &Call) -> &'static [&'static str] {
    match call.name.as_str() {
        "HowmuchItem" => match call.args.get(1) {
            Some(Expr::Number(item)) if *item == 900_000_000.0 => &["money"],
            _ => &["items"],
        },
        "CheckClass" => &["class"],
        "CheckLevel" | "GetLevel" => &["level"],
        "CheckLoyalty" => &["loyalty"],
        "CheckClanGrade" | "CheckKnight" | "CheckChief" | "isClanLeader" => &["clan"],
        "CheckSkillPoint" | "CheckStatPoint" => &["points"],
        "CheckGiveSlot" | "isRoomForItem" => &["places"],
        "CheckGiveWeight" => &["weight"],
        "ExistMonsterQuestSub" | "CountMonsterQuestSub" | "CheckEventStatus" | "GetQuestStatus" => &["quest"],
        "CheckExchange" | "GetMaxExchange" => &[
            "class", "clan", "level", "items", "money", "loyalty", "places", "weight", "points", "quest",
        ],
        "GetPremium" => &["premium"],
        // The nation, the zone, the party and the NPC's quests no action changes.
        _ => &[],
    }
}

/// Whether an action after the value's reading may have changed it (Q-2705).
fn spoiled(call: &Call, epoch: usize, state: &State) -> bool {
    let read = reads(call);
    state.history.get(epoch..).into_iter().flatten().any(|action| {
        CHANGES
            .iter()
            .filter(|(name, _)| name == action)
            .any(|(_, changed)| changed.iter().any(|value| read.contains(value)))
    })
}

/// The same test with its sides swapped.
fn flip(op: BinOp) -> BinOp {
    match op {
        BinOp::Lt => BinOp::Gt,
        BinOp::Gt => BinOp::Lt,
        BinOp::Le => BinOp::Ge,
        BinOp::Ge => BinOp::Le,
        other => other,
    }
}

/// A comparison of two known values; `None` where Lua would fail.
fn compare(op: BinOp, a: &Value, b: &Value) -> Option<bool> {
    Some(match op {
        BinOp::Eq => a == b,
        BinOp::Ne => a != b,
        _ => {
            let ordering = match (a, b) {
                (Value::Number(x), Value::Number(y)) => x.partial_cmp(y)?,
                (Value::Str(x), Value::Str(y)) => x.cmp(y),
                _ => return None,
            };
            match op {
                BinOp::Lt => ordering.is_lt(),
                BinOp::Gt => ordering.is_gt(),
                BinOp::Le => ordering.is_le(),
                _ => ordering.is_ge(),
            }
        }
    })
}

/// An action's arguments computed; an unknown argument is a use MAP-909 doesn't allow.
fn action(call: &Call, state: &State) -> Result<Action, NotConverted> {
    if !ACTIONS.contains(&call.name.as_str()) && call.name != "RollDice" {
        return Err(NotConverted::Function(call.name.clone()));
    }
    let mut args = Vec::new();
    for arg in &call.args {
        match value_of(arg, state)? {
            Value::Unknown { .. } if !counts_unknown(call) => {
                return Err(NotConverted::UnknownUse(call.line));
            }
            value => args.push(value),
        }
    }
    Ok(Action {
        name: call.name.clone(),
        args,
        line: call.line,
    })
}

/// MAP-910: `RunCountExchange(n, c)` may take an unknown count (`GetMaxExchange` or `HowmuchItem`).
fn counts_unknown(call: &Call) -> bool {
    call.name == "RunCountExchange"
}

/// An expression's value: known, or a query's unknown.
fn value_of(value: &Expr, state: &State) -> Result<Value, NotConverted> {
    Ok(match value {
        Expr::Nil => Value::Nil,
        Expr::Bool(value) => Value::Bool(*value),
        Expr::Number(value) => Value::Number(*value),
        Expr::Str(value) => Value::Str(value.clone()),
        Expr::Name(name) => state.vars.get(name).cloned().unwrap_or(Value::Nil),
        // MAP-910: 0, as NQS-005 lists the NPC's quests itself.
        Expr::Call(call) if call.name == "SearchQuest" => {
            state.searched.set(true);
            Value::Number(0.0)
        }
        Expr::Call(call) if QUERIES.contains(&call.name.as_str()) => {
            let mut args = Vec::new();
            for arg in &call.args {
                match value_of(arg, state)? {
                    Value::Unknown { .. } => return Err(NotConverted::UnknownUse(call.line)),
                    known => args.push(known),
                }
            }
            let mut call = call.clone();
            call.args = args
                .into_iter()
                .map(|value| match value {
                    Value::Number(n) => Expr::Number(n),
                    Value::Str(text) => Expr::Str(text),
                    Value::Bool(value) => Expr::Bool(value),
                    _ => Expr::Nil,
                })
                .collect();
            Value::Unknown {
                call,
                epoch: state.epoch,
            }
        }
        Expr::Call(call) if ACTIONS.contains(&call.name.as_str()) => {
            // An action's value (as `RequestReward`'s result) is known only by testing it.
            Value::Unknown {
                call: call.clone(),
                epoch: state.epoch,
            }
        }
        Expr::Call(call) => return Err(NotConverted::Function(call.name.clone())),
        Expr::Unary(op, operand) => match (op, value_of(operand, state)?) {
            (UnOp::Neg, Value::Number(n)) => Value::Number(-n),
            (UnOp::Not, value) => match value.truthy() {
                Some(truth) => Value::Bool(!truth),
                None => return Err(NotConverted::UnknownUse(0)),
            },
            (_, Value::Unknown { call, .. }) => return Err(NotConverted::UnknownUse(call.line)),
            _ => Value::Nil,
        },
        Expr::Binary(op, a, b) => {
            let (a, b) = (value_of(a, state)?, value_of(b, state)?);
            if let Value::Unknown { call, .. } = a.clone().or_unknown(&b) {
                return Err(NotConverted::UnknownUse(call.line));
            }
            arithmetic(*op, &a, &b)
        }
    })
}

impl Value {
    /// The first of two values that is unknown, or this one.
    fn or_unknown(self, other: &Value) -> Value {
        match (&self, other) {
            (Value::Unknown { .. }, _) => self,
            (_, Value::Unknown { .. }) => other.clone(),
            _ => self,
        }
    }
}

/// An operator on two known values, as Lua computes it; a failure gives `nil`.
fn arithmetic(op: BinOp, a: &Value, b: &Value) -> Value {
    let number = |value: &Value| match value {
        Value::Number(n) => Some(*n),
        Value::Str(text) => text.trim().parse().ok(),
        _ => None,
    };
    match op {
        BinOp::And => match a.truthy() {
            Some(false) => a.clone(),
            _ => b.clone(),
        },
        BinOp::Or => match a.truthy() {
            Some(true) => a.clone(),
            _ => b.clone(),
        },
        BinOp::Concat => match (a, b) {
            (Value::Str(_) | Value::Number(_), Value::Str(_) | Value::Number(_)) => {
                let text = |value: &Value| match value {
                    Value::Str(text) => text.clone(),
                    Value::Number(n) if n.fract() == 0.0 => format!("{}", *n as i64),
                    Value::Number(n) => format!("{n}"),
                    _ => String::new(),
                };
                Value::Str(format!("{}{}", text(a), text(b)))
            }
            _ => Value::Nil,
        },
        BinOp::Eq | BinOp::Ne | BinOp::Lt | BinOp::Gt | BinOp::Le | BinOp::Ge => {
            compare(op, a, b).map_or(Value::Nil, Value::Bool)
        }
        _ => match (number(a), number(b)) {
            (Some(x), Some(y)) => Value::Number(match op {
                BinOp::Add => x + y,
                BinOp::Sub => x - y,
                BinOp::Mul => x * y,
                BinOp::Div => x / y,
                BinOp::Mod => x - (x / y).floor() * y,
                _ => x.powf(y),
            }),
            _ => Value::Nil,
        },
    }
}

#[cfg(test)]
mod tests {
    use ko_formats::lua_quest::read;

    use super::*;

    fn tree(source: &str, event: i64) -> Result<Tree, NotConverted> {
        evaluate(&read(source.as_bytes()).unwrap(), event)
    }

    fn leaves(tree: &Tree) -> usize {
        match &tree.split {
            None => 1,
            Some(Split::Test(_, yes, no)) => leaves(yes) + leaves(no),
            Some(Split::Dice(outcomes)) => outcomes.iter().map(leaves).sum(),
            Some(Split::Outcome(_, yes, no)) => leaves(yes) + leaves(no),
            Some(Split::Pay(_, none, already, paid)) => leaves(none) + leaves(already) + leaves(paid),
        }
    }

    /// MAP-909: tests of one value beside each other: a test an earlier one decided isn't split again, so twelve class
    /// tests in a row give thirteen leaves, not 4,096; an action that may change the value forgets what was decided.
    #[test]
    fn map_909_tests_of_one_value_beside_each_other() {
        let mut source = String::from("if EVENT == 1 then local c = CheckClass(UID)\n");
        for class in 1..=12 {
            source.push_str(&format!("if c == {class} then NpcMsg(UID, {class}, 7) end\n"));
        }
        source.push_str("end\n");
        assert_eq!(leaves(&tree(&source, 1).unwrap()), 13);
        let twice = "if EVENT == 1 then\n  if CheckLevel(UID) > 10 then print(1) end\n  if CheckLevel(UID) > 10 then print(2) end\nend\n";
        assert_eq!(
            leaves(&tree(twice, 1).unwrap()),
            2,
            "the same query read again is the same value"
        );
        let changed = "if EVENT == 1 then\n  if HowmuchItem(UID, 7) > 0 then RobItem(UID, 7, 1) end\n  if HowmuchItem(UID, 7) > 0 then print(2) end\nend\n";
        assert_eq!(
            leaves(&tree(changed, 1).unwrap()),
            3,
            "taking the item forgets its count on that path"
        );
    }

    /// MAP-909: an event's own block runs; another event's doesn't.
    #[test]
    fn map_909_each_event_follows_its_own_block() {
        let source = "local NPC = 7\nif EVENT == 100 then\n  NpcMsg(UID, 4001, NPC)\nelseif EVENT == 101 then\n  NpcMsg(UID, 4002, NPC)\nend\n";
        let script = read(source.as_bytes()).unwrap();
        assert_eq!(events(&script), [100, 101].into());
        let first = evaluate(&script, 100).unwrap();
        assert_eq!(first.actions.len(), 1);
        assert_eq!(
            first.actions[0].args,
            [Value::Number(0.0), Value::Number(4001.0), Value::Number(7.0)]
        );
        assert_eq!(first.split, None);
        assert_eq!(
            evaluate(&script, 101).unwrap().actions[0].args[1],
            Value::Number(4002.0)
        );
    }

    /// MAP-909: a test of a query against a known value splits the tree; the rest of the file follows in both.
    #[test]
    fn map_909_a_query_test_splits() {
        let t = tree(
            "if EVENT == 1 then\n  local n = HowmuchItem(UID, 910001000)\n  if n >= 3 then GiveItem(UID, 1, 1) else NpcMsg(UID, 5, 7) end\n  print(\"done\")\nend\n",
            1,
        )
        .unwrap();
        let Some(Split::Test(test, yes, no)) = &t.split else {
            panic!("{t:?}")
        };
        assert_eq!(test.query.name, "HowmuchItem");
        assert_eq!(test.op, BinOp::Ge);
        assert_eq!(test.value, Value::Number(3.0));
        let names = |tree: &Tree| {
            tree.actions
                .iter()
                .map(|action| action.name.clone())
                .collect::<Vec<_>>()
        };
        assert_eq!(names(yes), ["GiveItem", "print"]);
        assert_eq!(names(no), ["NpcMsg", "print"]);
    }

    /// MAP-909: `and`, `or` and `not` split in turn; a known value on the left turns the test round.
    #[test]
    fn map_909_and_or_not() {
        let t = tree(
            "if EVENT == 1 then\n  if CheckLevel(UID) >= 10 and not (2 == CheckNation(UID)) then GiveItem(UID, 1, 1) end\nend\n",
            1,
        )
        .unwrap();
        let Some(Split::Test(level, yes, no)) = &t.split else {
            panic!()
        };
        assert_eq!(level.query.name, "CheckLevel");
        assert!(no.actions.is_empty() && no.split.is_none());
        let Some(Split::Test(nation, nation_yes, nation_no)) = &yes.split else {
            panic!()
        };
        assert_eq!(
            (nation.query.name.as_str(), nation.op),
            ("CheckNation", BinOp::Eq)
        );
        assert!(
            nation_yes.actions.is_empty(),
            "not: the nation being 2 gives nothing"
        );
        assert_eq!(nation_no.actions[0].name, "GiveItem");
    }

    /// MAP-909: what isn't converted: a function outside MAP-910, an unknown used in arithmetic, an action between
    /// a value's reading and its test, an unreadable block.
    #[test]
    fn map_909_what_is_not_converted() {
        assert_eq!(
            tree("if EVENT == 1 then Teleport(UID, 1) end\n", 1),
            Err(NotConverted::Function("Teleport".into()))
        );
        assert!(matches!(
            tree(
                "if EVENT == 1 then local n = HowmuchItem(UID, 1) + 1\nif n > 2 then print(1) end end\n",
                1
            ),
            Err(NotConverted::UnknownUse(_))
        ));
        assert!(matches!(
            tree(
                "if EVENT == 1 then local n = HowmuchItem(UID, 1)\nRobItem(UID, 1, 1)\nif n > 2 then print(1) end end\n",
                1
            ),
            Err(NotConverted::ChangedBeforeTest(_))
        ));
        assert!(matches!(
            tree("if EVENT == 1 then for i = 1, 2 do print(i) end end\n", 1),
            Err(NotConverted::Unreadable(_))
        ));
    }

    /// MAP-909 (Q-2705): a class read before `SaveEvent` and tested after it is fine; items read before `RobItem`
    /// aren't.
    #[test]
    fn map_909_what_an_action_may_change() {
        assert!(tree(
            "if EVENT == 1 then local c = CheckClass(UID)\nSaveEvent(UID, 1)\nif c == 1 then print(1) end end\n",
            1
        )
        .is_ok());
        assert!(matches!(
            tree(
                "if EVENT == 1 then local n = HowmuchItem(UID, 7)\nGiveItem(UID, 7, 1)\nif n > 2 then print(1) end end\n",
                1
            ),
            Err(NotConverted::ChangedBeforeTest(_))
        ));
    }

    /// MAP-909: `RollDice(n)` splits into its n outcomes, 1 to n, so sums with it are known; too many leaves is not
    /// converted.
    #[test]
    fn map_909_dice_and_the_leaf_bound() {
        let t = tree(
            "if EVENT == 1 then\n  local r = RollDice(UID, 3)\n  if r + 1 == 3 then GiveItem(UID, 7, 1) end\nend\n",
            1,
        )
        .unwrap();
        let Some(Split::Dice(outcomes)) = &t.split else {
            panic!()
        };
        assert_eq!(outcomes.len(), 3);
        let gives: Vec<usize> = outcomes.iter().map(|tree| tree.actions.len()).collect();
        assert_eq!(gives, [0, 1, 0], "only the outcome 2 gives");
        let many = format!(
            "if EVENT == 1 then\n{}\nend\n",
            (0..40)
                .map(|i| format!("if CheckLevel(UID) > {i} then print({i}) end"))
                .collect::<Vec<_>>()
                .join("\n")
        );
        assert_eq!(tree(&many, 1), Err(NotConverted::TooManyLeaves));
    }
}
