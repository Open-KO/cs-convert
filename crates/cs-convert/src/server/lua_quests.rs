//! MAP-909 to MAP-911 (Q-2695): the Lua quest scripts given with `--quest-scripts`, read and evaluated, never run. Each
//! file's events are written as MAP-910 says; the report counts the files, the events written and not, with why, and
//! names every function outside MAP-910 with its number of calls and files.

use std::collections::{BTreeMap, BTreeSet};

use ko_formats::lua_quest::{self, Block, Call, Expr, Stmt};
use serde::Serialize;

use super::{
    events::Dialogue,
    lua_eval::{self, NotConverted},
    lua_write::{self, Writer},
};

/// MAP-909: the most files read.
pub(crate) const MAX_FILES: usize = 4096;

/// What the scripts gave.
#[derive(Debug, Default, Serialize)]
pub(crate) struct LuaReport {
    pub files: usize,
    /// The files not read at all, with why.
    pub files_unreadable: BTreeMap<String, String>,
    /// The events the files test.
    pub events: usize,
    pub events_written: usize,
    /// The events not written, by why.
    pub events_not_converted: BTreeMap<String, usize>,
    /// Each function outside MAP-910, with its number of calls and of files.
    pub other_functions: BTreeMap<String, FunctionCount>,
    /// `SaveEvent` and `UpdateEvent` calls with a number, and those whose number has no helper row: many of these say
    /// the scripts and the database don't belong together.
    pub save_event_calls: usize,
    /// MAP-911: where the helper rows came from: `server` (its `QUEST_HELPER`) or `client`.
    pub helper_rows_from: &'static str,
    pub save_event_without_row: usize,
    /// The events over MAP-909's bound of leaves, by file and event.
    pub events_too_large: Vec<String>,
    /// MAP-911: the quests whose triggers all lead only to converted events; they run them by `choose_event`.
    pub quests_scripted: BTreeSet<i64>,
    /// MAP-911: the quests with a trigger that stay as MAP-545 to MAP-548 make them, with why.
    pub quests_kept: BTreeMap<i64, String>,
    pub quests_kept_by_reason: BTreeMap<String, usize>,
    /// NPCs whose talk the event files had bound, given a script's greeting instead (MAP-911).
    pub greetings_over_event: usize,
    /// Menu choices to an event their file doesn't test, which close the dialogue (Q-2716).
    pub menu_choices_closing: usize,
    /// Q-2720: `ShowEffect` and `ShowNpcEffect` calls written as nothing: their skill, item or effect is missing.
    pub effects_skipped: usize,
    /// MAP-911: the NPCs whose file asks `SearchQuest` in a converted event, which becomes their greeting.
    pub greetings: usize,
    /// MAP-911: the converted events no scripted quest leads to; they aren't written.
    pub events_unused: usize,
    /// MAP-911: whether the events and `choose_event` are in the package; they wait for the engine to declare
    /// `quest_scripts.choose_event`.
    pub in_package: bool,
}

impl LuaReport {
    /// MAP-911: scripted quests the package has no quest for stay out, with why.
    pub(crate) fn keep_unconverted(&mut self, quests: Vec<i64>) {
        for quest in quests {
            if self.quests_scripted.remove(&quest) {
                let why = "the quest isn't converted";
                self.quests_kept.insert(quest, why.into());
                *self.quests_kept_by_reason.entry(why.into()).or_default() += 1;
            }
        }
    }
}

/// Whether the engine declares `quest_scripts.choose_event` (NQS-041, Q-2695).
pub(crate) fn declared(engine: &cs_profile::EngineTables) -> bool {
    engine
        .get("quest_scripts")
        .is_some_and(|schema| schema.column("choose_event").is_some())
}

/// The written events as the event format reads them; the first that doesn't load is the error.
pub(crate) fn loaded(events: &[toml::Table]) -> Result<Vec<cs_formats::events::Event>, String> {
    events
        .iter()
        .map(|event| {
            toml::Value::Table(event.clone()).try_into().map_err(|error| {
                format!(
                    "event {}: {error}",
                    event.get("id").map_or_else(String::new, ToString::to_string)
                )
            })
        })
        .collect()
}

/// MAP-911: each chosen quest's `choose_event`, on its `quest_scripts` row (a new row when it has none); returns the
/// chosen quests the quest table doesn't have.
pub(super) fn bind_choose(
    quests: &[toml::Table],
    choose: &BTreeMap<i64, i64>,
    scripts: &mut Vec<toml::Table>,
) -> Vec<i64> {
    let ids: BTreeSet<i64> = quests
        .iter()
        .filter_map(|quest| quest.get("id").and_then(toml::Value::as_integer))
        .collect();
    let mut unknown = Vec::new();
    for (&quest, &event) in choose {
        if !ids.contains(&quest) {
            unknown.push(quest);
            continue;
        }
        match scripts
            .iter_mut()
            .find(|row| row.get("quest").and_then(toml::Value::as_integer) == Some(quest))
        {
            Some(row) => {
                row.insert("choose_event".into(), event.into());
            }
            None => scripts.push(script_row(quest, event)),
        }
    }
    unknown
}

fn script_row(quest: i64, event: i64) -> toml::Table {
    toml::Table::from_iter([
        ("quest".to_owned(), toml::Value::from(quest)),
        ("choose_event".to_owned(), toml::Value::from(event)),
    ])
}

/// MAP-911: each greeted NPC template talks `quests` with its greeting as `talk_arg`, in place of any talk the event
/// files bound (counted).
pub(super) fn write_greetings(
    greetings: &BTreeMap<u32, i64>,
    package: &mut crate::writer::Package,
    report: &mut super::ServerReport,
) -> crate::plugin::FormatResult<()> {
    if greetings.is_empty() {
        return Ok(());
    }
    let mut rows = crate::profile::skill_tables::package_rows(package, "npc_combat")?;
    let mut over_event = 0;
    for row in &mut rows {
        let Some(&event) = row
            .get("id")
            .and_then(toml::Value::as_integer)
            .and_then(|id| u32::try_from(id).ok())
            .and_then(|id| greetings.get(&id))
        else {
            continue;
        };
        if row.get("talk").and_then(toml::Value::as_str) == Some("event") {
            over_event += 1;
        }
        row.insert("talk".into(), "quests".into());
        row.insert("talk_arg".into(), event.into());
    }
    if let Some(lua) = report.lua_scripts.as_mut() {
        lua.greetings_over_event = over_event;
    }
    package.replace(crate::asset::ValidatedAsset::toml(
        "tables/npc_combat.toml",
        cs_pack_core::AssetKind::Table,
        cs_pack_core::Role::Server,
        &toml::Table::from_iter([("row".to_owned(), toml::Value::from(rows))]),
    )?)
}

#[derive(Debug, Default, Serialize)]
pub(crate) struct FunctionCount {
    pub calls: usize,
    pub files: usize,
}

/// Why an event isn't written, as the report groups it.
fn kind(reason: &NotConverted) -> String {
    match reason {
        NotConverted::Function(name) => format!("function {name}"),
        NotConverted::UnknownUse(_) => "an unknown value used other than in a test".into(),
        NotConverted::ChangedBeforeTest(_) => "an action between a value's reading and its test".into(),
        NotConverted::TooManyLeaves => format!("more than {} leaves", lua_eval::MAX_LEAVES),
        NotConverted::Unreadable(_) => "an unreadable block".into(),
        NotConverted::NoHelperRow(_) => "SaveEvent with no helper row".into(),
        NotConverted::NoExchangeRow(_) => "RunExchange with no exchange row".into(),
        NotConverted::Unshowable(_) => "a talk or menu with nothing the client can show".into(),
    }
}

/// `kind`, with the row a missing row names.
fn detail(reason: &NotConverted) -> String {
    match reason {
        NotConverted::NoHelperRow(row) => format!("SaveEvent with no helper row {row}"),
        NotConverted::NoExchangeRow(row) => format!("RunExchange with no exchange row {row}"),
        other => kind(other),
    }
}

/// Every call a block makes, in statements and expressions.
fn calls<'a>(block: &'a Block, found: &mut Vec<&'a Call>) {
    fn expr<'a>(value: &'a Expr, found: &mut Vec<&'a Call>) {
        match value {
            Expr::Call(call) => {
                found.push(call);
                call.args.iter().for_each(|arg| expr(arg, found));
            }
            Expr::Unary(_, a) => expr(a, found),
            Expr::Binary(_, a, b) => {
                expr(a, found);
                expr(b, found);
            }
            _ => {}
        }
    }
    for statement in block {
        match statement {
            Stmt::Local { values, .. } | Stmt::Assign { values, .. } | Stmt::Return(values) => {
                values.iter().for_each(|value| expr(value, found));
            }
            Stmt::Call(call) => {
                found.push(call);
                call.args.iter().for_each(|arg| expr(arg, found));
            }
            Stmt::If { branches, otherwise } => {
                for (condition, body) in branches {
                    expr(condition, found);
                    calls(body, found);
                }
                if let Some(body) = otherwise {
                    calls(body, found);
                }
            }
            Stmt::Do(body) => calls(body, found),
            Stmt::Unreadable { .. } => {}
        }
    }
}

/// MAP-910's functions, by name.
fn known(name: &str) -> bool {
    lua_eval::QUERIES.contains(&name) || lua_eval::ACTIONS.contains(&name) || name == "RollDice"
}

/// MAP-911: a helper row as the scripts use it: the row's key, class group, nation, NPC, quest, state, trigger event
/// and script file.
#[derive(Debug, Clone, Default, PartialEq)]
pub(crate) struct HelperRow {
    pub key: i64,
    pub class: i64,
    pub nation: i64,
    pub npc: i64,
    pub quest: i64,
    pub state: i64,
    pub trigger: i64,
    pub file: String,
    /// The exchange that completes the quest (Q-2720: `RunSelectExchange`); 0 for none.
    pub exchange: i64,
}

/// MAP-911: the scripted quests' `choose_event`s and the events to write for them: the chains and the events they
/// lead to.
#[derive(Debug, Default)]
pub(crate) struct Chosen {
    pub choose_event: BTreeMap<i64, i64>,
    /// Each NPC's greeting event: `talk = quests` with this `talk_arg`.
    pub greetings: BTreeMap<u32, i64>,
    pub events: Vec<toml::Table>,
    /// Q-2720: the `effects.events` entries the written events' `effect` actions start: each name's effect and joint.
    pub effect_events: BTreeMap<String, (i64, i64)>,
}

/// Q-2720: the start of the names of the `effects.events` entries the scripts' effects bind.
pub(crate) const EFFECT_PREFIX: &str = "ko_script_";

/// Q-2720: the `effects.events` entries of `chosen`, merged into the effect profile.
pub(crate) fn write_effect_events(
    package: &mut crate::writer::Package,
    chosen: &Chosen,
) -> crate::plugin::FormatResult<()> {
    if chosen.effect_events.is_empty() {
        return Ok(());
    }
    let mut events = toml::Table::new();
    for (name, &(effect, joint)) in &chosen.effect_events {
        let mut entry = toml::Table::new();
        entry.insert("ids".into(), vec![toml::Value::from(effect)].into());
        entry.insert("joint".into(), joint.into());
        events.insert(name.clone(), entry.into());
    }
    let document = toml::Table::from_iter([("events".to_owned(), toml::Value::from(events))]);
    package.merge_toml(
        "profile/effects.toml",
        cs_pack_core::AssetKind::Profile,
        cs_pack_core::Role::Client,
        &document,
    )
}

/// MAP-911: a script file's name as a helper row names it: without case, and without spaces or NULs around it.
fn file_key(name: &str) -> String {
    name.trim_matches(|c: char| c.is_whitespace() || c == '\0')
        .to_lowercase()
}

/// A stock NPC number's template key, as the NPCs are converted (MAP-545).
fn template(npc: i64) -> Option<u32> {
    u32::try_from(npc.checked_add(100_000)?).ok()
}

/// MAP-911: the chains' events take the ids of the file after the last one read.
fn chain_id(n: usize) -> i64 {
    lua_write::id(MAX_FILES, n as i64)
}

/// The events an event leads to: every `event` and `else` it names.
fn leads_to(value: &toml::Value, found: &mut Vec<i64>) {
    match value {
        toml::Value::Table(table) => {
            for (key, value) in table {
                match (key.as_str(), value) {
                    ("event" | "else" | "on_fail", toml::Value::Integer(id)) => found.push(*id),
                    _ => leads_to(value, found),
                }
            }
        }
        toml::Value::Array(values) => values.iter().for_each(|value| leads_to(value, found)),
        _ => {}
    }
}

/// Every event reachable from `start`; the first one named that isn't written is the error.
/// `outside` are events written from elsewhere, such as the exchange events (MAP-552): reached, not followed.
fn reach(
    start: i64,
    events: &BTreeMap<i64, &toml::Table>,
    outside: &BTreeSet<i64>,
) -> Result<BTreeSet<i64>, i64> {
    let mut seen = BTreeSet::new();
    let mut open = vec![start];
    while let Some(id) = open.pop() {
        if outside.contains(&id) || !seen.insert(id) {
            continue;
        }
        let event = events.get(&id).ok_or(id)?;
        let mut found = Vec::new();
        leads_to(&toml::Value::Table((*event).clone()), &mut found);
        open.extend(found);
    }
    Ok(seen)
}

/// The file number and event of a written id, for the report.
fn named(id: i64, files: &[(String, Vec<u8>)]) -> String {
    let offset = id - lua_write::FIRST_ID;
    let (file, event) = ((offset / 65_536) as usize, offset % 65_536);
    match files.get(file) {
        Some((name, _)) => format!("event {event} of {name}"),
        None => format!("event {id}"),
    }
}

/// What writing the files gave, for MAP-911.
#[derive(Default)]
struct Written {
    /// Every event written, generated ones included.
    events: Vec<toml::Table>,
    /// The ids of the files' own events written.
    roots: BTreeSet<i64>,
    /// Each file event not written, by its id: its reason's kind and detail.
    failed: BTreeMap<i64, (String, String)>,
    /// Events written from elsewhere that the events may run: the exchange events (MAP-552).
    outside: BTreeSet<i64>,
    /// Each file's lowest converted event that asks `SearchQuest`.
    searching: BTreeMap<usize, i64>,
    /// Q-2720: the `effects.events` entries the written events start.
    effect_events: BTreeMap<String, (i64, i64)>,
}

/// MAP-911: which quests use the scripts, their chains, and the events they lead to.
fn choose(
    rows: &[HelperRow],
    files: &[(String, Vec<u8>)],
    written: &Written,
    template_keys: &BTreeSet<u32>,
    report: &mut LuaReport,
) -> Chosen {
    let Written {
        events: written,
        roots: written_roots,
        failed,
        outside,
        searching,
        effect_events,
    } = written;
    let by_id: BTreeMap<i64, &toml::Table> = written
        .iter()
        .filter_map(|event| {
            event
                .get("id")
                .and_then(toml::Value::as_integer)
                .map(|id| (id, event))
        })
        .collect();
    let numbers: BTreeMap<String, usize> = files
        .iter()
        .take(MAX_FILES)
        .enumerate()
        .map(|(number, (name, _))| (file_key(name), number))
        .collect();
    let mut grouped: BTreeMap<i64, Vec<&HelperRow>> = BTreeMap::new();
    for row in rows {
        // Automatic offers (255) stay the engine's.
        if (0..=4).contains(&row.state) && row.trigger > 0 && !row.file.is_empty() {
            grouped.entry(row.quest).or_default().push(row);
        }
    }
    let mut chosen = Chosen {
        effect_events: effect_events.clone(),
        ..Chosen::default()
    };
    let mut used = BTreeSet::new();
    let mut chain = Vec::new();
    for (quest, mut rows) in grouped {
        rows.sort_by_key(|row| row.key);
        let mut reached = BTreeSet::new();
        let mut roots = Vec::new();
        let kept = rows.iter().find_map(|row| {
            let Some(&number) = numbers.get(&file_key(&row.file)) else {
                let why = "its script isn't among those read";
                return Some((why.to_owned(), format!("row {}: {why}", row.key)));
            };
            if row.npc > 0 && template(row.npc).is_none_or(|key| !template_keys.contains(&key)) {
                return Some((
                    "its NPC isn't converted".to_owned(),
                    format!("row {}: NPC {} isn't converted", row.key, row.npc),
                ));
            }
            let root = lua_write::id(number, row.trigger);
            match reach(root, &by_id, outside) {
                Ok(found) => {
                    reached.extend(found);
                    roots.push(root);
                    None
                }
                Err(missing) => {
                    // The root reason: why the event the quest stops at wasn't written.
                    let (why, detail) = failed.get(&missing).cloned().unwrap_or_else(|| {
                        let why = "an event the script doesn't have".to_owned();
                        (why.clone(), why)
                    });
                    let text = if missing == root {
                        format!("{} isn't converted: {detail}", named(root, files))
                    } else {
                        format!(
                            "{} leads to {}, which isn't converted: {detail}",
                            named(root, files),
                            named(missing, files)
                        )
                    };
                    Some((why, text))
                }
            }
        });
        if let Some((why, text)) = kept {
            *report.quests_kept_by_reason.entry(why).or_default() += 1;
            report.quests_kept.insert(quest, text);
            continue;
        }
        report.quests_scripted.insert(quest);
        used.extend(reached);
        chosen.choose_event.insert(quest, chain_id(chain.len()));
        let first = chain.len();
        for (row, root) in rows.iter().zip(roots) {
            chain.push((row.quest, row.state, row.class, row.nation, row.npc, root));
        }
        // Each link runs its row's event when the row fits, else tries the next; the last has no `else`, so the
        // built-in dialogue opens (NQS-041).
        let last = chain.len() - 1;
        for (offset, link) in chain[first..].iter().enumerate() {
            let n = first + offset;
            chosen
                .events
                .push(link_event(n, *link, (n < last).then(|| chain_id(n + 1))));
        }
    }
    // The greetings: each file's event for the NPCs its rows name, or the number its name starts with (51g §2.20).
    for (&number, &event) in searching {
        let name = file_key(&files[number].0);
        let mut npcs: BTreeSet<u32> = rows
            .iter()
            .filter(|row| row.npc > 0 && file_key(&row.file) == name)
            .filter_map(|row| template(row.npc))
            .collect();
        if let Some(npc) = name
            .split('_')
            .next()
            .and_then(|digits| digits.parse::<i64>().ok())
        {
            npcs.extend(template(npc));
        }
        let root = lua_write::id(number, event);
        let Ok(found) = reach(root, &by_id, outside) else {
            continue;
        };
        let mut greeted = false;
        for npc in npcs.into_iter().filter(|npc| template_keys.contains(npc)) {
            chosen.greetings.insert(npc, root);
            greeted = true;
        }
        if greeted {
            used.extend(found);
        }
    }
    report.greetings = chosen.greetings.len();
    report.events_unused = written_roots.difference(&used).count();
    chosen.events.extend(
        written
            .iter()
            .filter(|event| {
                event
                    .get("id")
                    .and_then(toml::Value::as_integer)
                    .is_some_and(|id| used.contains(&id))
            })
            .cloned(),
    );
    chosen
}

/// One link of a quest's chain: `when` its row's state, class group, nation and NPC, it runs the row's event.
fn link_event(
    n: usize,
    (quest, state, class, nation, npc, root): (i64, i64, i64, i64, i64, i64),
    next: Option<i64>,
) -> toml::Table {
    let mut when = vec![toml::Value::Table(condition(
        "quest",
        [
            ("quest", quest.into()),
            ("status", super::events::quest_states(state as usize).into()),
        ],
    ))];
    if (1..=4).contains(&class)
        && let Some(class) = super::events::condition(&statement("CHECK_CLASS", class))
    {
        when.push(toml::Value::Table(class));
    }
    if matches!(nation, 1 | 2) {
        when.push(toml::Value::Table(condition(
            "nation",
            [("in", vec![nation].into())],
        )));
    }
    if let Some(key) = template(npc).filter(|_| npc > 0) {
        when.push(toml::Value::Table(condition(
            "npc",
            [("in", vec![i64::from(key)].into())],
        )));
    }
    let mut event = toml::Table::new();
    event.insert("id".into(), chain_id(n).into());
    event.insert("when".into(), when.into());
    event.insert(
        "do".into(),
        vec![toml::Value::Table(condition("run", [("event", root.into())]))].into(),
    );
    if let Some(next) = next {
        event.insert("else".into(), next.into());
    }
    event
}

fn condition<const N: usize>(name: &str, fields: [(&str, toml::Value); N]) -> toml::Table {
    let mut table = toml::Table::from_iter([("op".to_owned(), toml::Value::String(name.into()))]);
    table.extend(fields.into_iter().map(|(key, value)| (key.to_owned(), value)));
    table
}

fn statement(verb: &str, arg: i64) -> ko_formats::server_maps::evt::EvtStatement {
    ko_formats::server_maps::evt::EvtStatement {
        line: 0,
        verb: verb.into(),
        args: vec![arg.to_string()],
        unreadable: false,
    }
}

/// Reads, evaluates and writes every file, `files` in name order; returns the report and, by MAP-911, the scripted
/// quests' chains and events.
pub(crate) fn convert(
    files: &[(String, Vec<u8>)],
    dialogue: &Dialogue,
    rows: &[HelperRow],
    exchanges: &BTreeMap<i32, super::exchanges::Exchange>,
    template_keys: &BTreeSet<u32>,
) -> (LuaReport, Chosen) {
    let helpers: BTreeMap<i64, (i64, i64, i64)> = rows
        .iter()
        .map(|row| (row.key, (row.quest, row.state, row.exchange)))
        .collect();
    let helpers = &helpers;
    let mut report = LuaReport {
        files: files.len(),
        ..LuaReport::default()
    };
    let mut written = Written {
        outside: exchanges
            .keys()
            .filter_map(|&n| super::exchanges::exchange_event(n))
            .map(i64::from)
            .collect(),
        ..Written::default()
    };
    for (number, (name, bytes)) in files.iter().enumerate().take(MAX_FILES) {
        let script = match lua_quest::read(bytes) {
            Ok(script) => script,
            Err(error) => {
                report.files_unreadable.insert(name.clone(), error.to_string());
                continue;
            }
        };
        let mut found = Vec::new();
        calls(&script.block, &mut found);
        for call in found
            .iter()
            .filter(|call| matches!(call.name.as_str(), "SaveEvent" | "UpdateEvent"))
        {
            if let Some(Expr::Number(row)) = call.args.get(1) {
                report.save_event_calls += 1;
                if !helpers.contains_key(&(*row as i64)) {
                    report.save_event_without_row += 1;
                }
            }
        }
        let mut in_file = BTreeSet::new();
        for call in found.into_iter().filter(|call| !known(&call.name)) {
            let count = report.other_functions.entry(call.name.clone()).or_default();
            count.calls += 1;
            if in_file.insert(call.name.clone()) {
                count.files += 1;
            }
        }
        let tested = lua_eval::events(&script);
        report.events += tested.len();
        let mut writer = Writer::new(number, tested.clone(), dialogue, helpers, exchanges);
        for &event in &tested {
            match lua_eval::evaluate_searching(&script, event)
                .and_then(|(tree, searched)| writer.write(event, &tree).map(|()| searched))
            {
                Ok(searched) => {
                    report.events_written += 1;
                    written.roots.insert(lua_write::id(number, event));
                    if searched {
                        written.searching.entry(number).or_insert(event);
                    }
                }
                Err(reason) => {
                    if reason == NotConverted::TooManyLeaves {
                        report.events_too_large.push(format!("event {event} of {name}"));
                    }
                    *report.events_not_converted.entry(kind(&reason)).or_default() += 1;
                    written
                        .failed
                        .insert(lua_write::id(number, event), (kind(&reason), detail(&reason)));
                }
            }
        }
        report.menu_choices_closing += writer.closing;
        report.effects_skipped += writer.effects_skipped;
        written.effect_events.extend(writer.effect_events);
        written.events.extend(writer.events);
    }
    if files.len() > MAX_FILES {
        report.files_unreadable.insert(
            format!("{} more", files.len() - MAX_FILES),
            format!("more than {MAX_FILES} files"),
        );
    }
    let chosen = choose(rows, files, &written, template_keys, &mut report);
    (report, chosen)
}

#[cfg(test)]
mod tests {
    use super::*;

    /// The talk and menu texts the tests' scripts show (Q-2720: a talk the client can't show isn't converted).
    fn texts() -> BTreeMap<String, String> {
        let talks = [1, 2]
            .into_iter()
            .chain(4001..=4009)
            .map(|id| format!("ko.quest_talk.{id}"));
        let menus = [10, 11].into_iter().map(|id| format!("ko.quest_menu.{id}"));
        talks.chain(menus).map(|key| (key, "a".to_owned())).collect()
    }

    /// MAP-911: a quest whose triggers all lead, over every choice, to converted events gets a chain, one link per row
    /// in key order; a quest with a trigger leading to an unconverted event stays built-in, with why.
    #[test]
    fn map_911_which_quests_use_the_scripts() {
        let files = vec![(
            "a.lua".to_owned(),
            b"if EVENT == 100 then SelectMsg(UID, 2, -1, 4001, 7, 10, 101)\nelseif EVENT == 101 then NpcMsg(UID, 4002, 7)\nelseif EVENT == 200 then SelectMsg(UID, 2, -1, 4003, 7, 10, 201)\nelseif EVENT == 201 then Teleport(UID, 1)\nelseif EVENT == 300 then NpcMsg(UID, 4004, 7)\nend\n".to_vec(),
        )];
        let row = |key, quest, state, class, trigger| HelperRow {
            key,
            class,
            nation: 3,
            npc: 18005,
            quest,
            state,
            trigger,
            file: "A.LUA".into(),
            exchange: 0,
        };
        let rows = [
            row(2, 41, 1, 5, 100),
            row(1, 41, 4, 1, 100),
            row(3, 42, 4, 5, 200),
            row(4, 43, 255, 5, 300),
        ];
        let dialogue = Dialogue::with_strings(texts());
        let (report, chosen) = convert(
            &files,
            &dialogue,
            &rows,
            &BTreeMap::new(),
            &BTreeSet::from([118_005]),
        );
        assert_eq!(report.quests_scripted, BTreeSet::from([41]));
        assert!(
            report.quests_kept[&42]
                .ends_with("leads to event 201 of a.lua, which isn't converted: function Teleport"),
            "{:?}",
            report.quests_kept
        );
        assert_eq!(
            report.quests_kept_by_reason,
            BTreeMap::from([("function Teleport".to_owned(), 1)]),
            "the root reason is counted"
        );
        assert!(
            !report.quests_kept.contains_key(&43),
            "automatic offers stay the engine's"
        );
        let first = chosen.choose_event[&41];
        let link = |id: i64| {
            chosen
                .events
                .iter()
                .find(|event| event["id"].as_integer() == Some(id))
                .unwrap()
        };
        let head = link(first);
        assert_eq!(
            head["when"][0]["status"],
            toml::Value::Array(vec!["none".into()]),
            "row 1, state 4, comes first"
        );
        assert_eq!(head["when"][1]["op"].as_str(), Some("class"));
        assert_eq!(head["when"][2]["op"].as_str(), Some("npc"));
        assert_eq!(
            head["when"][2]["in"][0].as_integer(),
            Some(118_005),
            "the NPC's template, not its stock number"
        );
        assert_eq!(head["do"][0]["event"].as_integer(), Some(lua_write::id(0, 100)));
        let next = link(head["else"].as_integer().unwrap());
        assert_eq!(next["when"][0]["status"][0].as_str(), Some("active"));
        assert!(
            next.get("else").is_none(),
            "the last link opens the built-in dialogue"
        );
        assert!(
            link(lua_write::id(0, 101)).get("do").is_some(),
            "the choice's event is written"
        );
        assert_eq!(report.events_unused, 2, "events 200 and 300 lead nowhere used");
    }

    /// MAP-911: an exchange's event is written from its row (MAP-552), so a quest ending at one is scripted; an
    /// exchange without a row keeps its quest, with the row's number.
    #[test]
    fn map_911_a_quest_ending_at_an_exchange() {
        let files = vec![(
            "a.lua".to_owned(),
            b"if EVENT == 100 then RunExchange(UID, 33)\nelseif EVENT == 200 then RunExchange(UID, 34)\nend\n"
                .to_vec(),
        )];
        let row = |key, quest, trigger| HelperRow {
            key,
            class: 5,
            nation: 3,
            npc: 0,
            quest,
            state: 1,
            trigger,
            file: "a.lua".into(),
            exchange: 0,
        };
        let exchanges = BTreeMap::from([(33, super::super::exchanges::Exchange::default())]);
        let dialogue = Dialogue::with_strings(texts());
        let (report, _) = convert(
            &files,
            &dialogue,
            &[row(1, 51, 100), row(2, 52, 200)],
            &exchanges,
            &BTreeSet::new(),
        );
        assert_eq!(report.quests_scripted, BTreeSet::from([51]));
        assert_eq!(
            report.quests_kept[&52],
            "event 200 of a.lua isn't converted: RunExchange with no exchange row 34"
        );
        assert_eq!(
            report.quests_kept_by_reason["RunExchange with no exchange row"],
            1
        );
    }

    /// Q-2716: a menu choice to an event the file doesn't test closes the dialogue: the quest is still scripted, and
    /// the choice is counted.
    #[test]
    fn q_2716_a_choice_that_closes_the_dialogue() {
        let files = vec![(
            "a.lua".to_owned(),
            b"if EVENT == 100 then SelectMsg(UID, 2, -1, 4001, 7, 10, 101, 11, 999)\nelseif EVENT == 101 then NpcMsg(UID, 4002, 7)\nend\n".to_vec(),
        )];
        let row = HelperRow {
            key: 1,
            class: 5,
            nation: 3,
            npc: 0,
            quest: 61,
            state: 1,
            trigger: 100,
            file: "a.lua".into(),
            exchange: 0,
        };
        let dialogue = Dialogue::with_strings(texts());
        let (report, _) = convert(&files, &dialogue, &[row], &BTreeMap::new(), &BTreeSet::new());
        assert_eq!(report.quests_scripted, BTreeSet::from([61]));
        assert_eq!(report.menu_choices_closing, 1);
    }

    /// MAP-911: the pinned engine declares `quest_scripts.choose_event`, so the chosen quests are written.
    #[test]
    fn map_911_the_engine_declares_choose_event() {
        assert!(declared(&cs_profile::engine::engine_tables().unwrap()));
    }

    /// MAP-911: a chosen quest's `choose_event` joins its `quest_scripts` row, or makes one; a quest the table lacks is
    /// kept out, with why.
    #[test]
    fn map_911_choose_events_on_the_quest_rows() {
        let quest = |id: i64| toml::Table::from_iter([("id".to_owned(), toml::Value::from(id))]);
        let mut scripts = vec![toml::Table::from_iter([
            ("quest".to_owned(), toml::Value::from(1)),
            ("complete_event".to_owned(), toml::Value::from(9)),
        ])];
        let choose = BTreeMap::from([(1, 100), (2, 200), (3, 300)]);
        let unknown = bind_choose(&[quest(1), quest(2)], &choose, &mut scripts);
        assert_eq!(unknown, [3]);
        assert_eq!(scripts[0]["complete_event"].as_integer(), Some(9));
        assert_eq!(scripts[0]["choose_event"].as_integer(), Some(100));
        assert_eq!(scripts[1]["quest"].as_integer(), Some(2));
        assert_eq!(scripts[1]["choose_event"].as_integer(), Some(200));
        let mut report = LuaReport {
            quests_scripted: BTreeSet::from([1, 2, 3]),
            ..LuaReport::default()
        };
        report.keep_unconverted(unknown);
        assert_eq!(report.quests_scripted, BTreeSet::from([1, 2]));
        assert_eq!(report.quests_kept[&3], "the quest isn't converted");
        assert_eq!(report.quests_kept_by_reason["the quest isn't converted"], 1);
    }

    /// MAP-911: the written events load as the event format reads them; one over its bounds is the error.
    #[test]
    fn map_911_the_events_load() {
        let event = |id: i64, actions: usize| {
            let say = toml::Table::from_iter([("op".to_owned(), toml::Value::from("stop"))]);
            toml::Table::from_iter([
                ("id".to_owned(), toml::Value::from(id)),
                ("do".to_owned(), toml::Value::from(vec![say; actions])),
            ])
        };
        let loaded_events = loaded(&[event(7, 2)]).unwrap();
        assert_eq!((loaded_events[0].id, loaded_events[0].actions.len()), (7, 2));
        let error = loaded(&[event(7, 2), event(8, 65)]).unwrap_err();
        assert!(error.starts_with("event 8:"), "{error}");
    }

    /// MAP-911: a greeted NPC template talks `quests` with its greeting; one the event files had bound is counted.
    #[test]
    fn map_911_greetings_replace_the_talk() {
        use cs_pack_core::{AssetKind, Role};
        let template = |id: i64, talk: &str| {
            toml::Table::from_iter([
                ("id".to_owned(), toml::Value::from(id)),
                ("talk".to_owned(), toml::Value::from(talk)),
            ])
        };
        let mut package = crate::writer::Package::default();
        package
            .add(vec![
                crate::asset::ValidatedAsset::toml(
                    "tables/npc_combat.toml",
                    AssetKind::Table,
                    Role::Server,
                    &toml::Table::from_iter([(
                        "row".to_owned(),
                        toml::Value::from(vec![
                            template(118_005, "event"),
                            template(118_006, "none"),
                            template(118_007, "none"),
                        ]),
                    )]),
                )
                .unwrap(),
            ])
            .unwrap();
        let mut report = crate::server::ServerData::new(
            Default::default(),
            ko_formats::server_export::ServerExport {
                manifest: Default::default(),
                tables: Default::default(),
                maps: Vec::new(),
                quests: Vec::new(),
                unknown_files: Vec::new(),
                accepted_not_read: Default::default(),
                backup: None,
                findings: Vec::new(),
            },
            crate::server::NpcHostility::Literal,
        )
        .report();
        report.lua_scripts = Some(LuaReport::default());
        let greetings = BTreeMap::from([(118_005, 50), (118_006, 60)]);
        write_greetings(&greetings, &mut package, &mut report).unwrap();
        let rows = crate::profile::skill_tables::package_rows(&package, "npc_combat").unwrap();
        let talk = |row: &toml::Table| {
            (
                row["talk"].as_str().map(str::to_owned),
                row.get("talk_arg").and_then(toml::Value::as_integer),
            )
        };
        assert_eq!(talk(&rows[0]), (Some("quests".into()), Some(50)));
        assert_eq!(talk(&rows[1]), (Some("quests".into()), Some(60)));
        assert_eq!(talk(&rows[2]), (Some("none".into()), None));
        assert_eq!(report.lua_scripts.unwrap().greetings_over_event, 1);
    }

    /// MAP-910, MAP-911: `SearchQuest` is 0, and a file's lowest converted event that asks it is the greeting of the NPC
    /// its name starts with; the event and what it leads to are used.
    #[test]
    fn map_911_the_greeting() {
        let files = vec![(
            "18005_greeter.lua".to_owned(),
            b"if EVENT == 40 then Teleport(UID, 1) if SearchQuest(UID, 7) == 0 then print(1) end\nelseif EVENT == 50 then\n  if SearchQuest(UID, 7) == 0 then SelectMsg(UID, 2, -1, 4001, 7, 10, 51) else NpcMsg(UID, 4009, 7) end\nelseif EVENT == 51 then NpcMsg(UID, 4002, 7)\nelseif EVENT == 60 then if SearchQuest(UID, 7) == 0 then NpcMsg(UID, 4003, 7) end\nend\n".to_vec(),
        )];
        let dialogue = Dialogue::with_strings(texts());
        let (report, chosen) = convert(
            &files,
            &dialogue,
            &[],
            &BTreeMap::new(),
            &BTreeSet::from([118_005]),
        );
        assert_eq!(
            chosen.greetings,
            BTreeMap::from([(118_005, lua_write::id(0, 50))]),
            "40 isn't converted; 50 is lower than 60"
        );
        assert_eq!(report.greetings, 1);
        let greeting = chosen
            .events
            .iter()
            .find(|event| event["id"].as_integer() == Some(lua_write::id(0, 50)))
            .unwrap();
        let text = toml::to_string(greeting).unwrap();
        assert!(
            !text.contains("4009"),
            "the branch of a quest to offer isn't taken"
        );
        assert!(
            chosen
                .events
                .iter()
                .any(|event| event["id"].as_integer() == Some(lua_write::id(0, 51)))
        );
        assert_eq!(report.events_unused, 1, "event 60");
    }

    /// MAP-909, MAP-910: the report counts files, events written and not (by why), and names each function outside
    /// MAP-910 with its calls and files; an unreadable file is listed with why.
    #[test]
    fn map_909_the_report_counts() {
        let files = vec![
            (
                "a.lua".to_owned(),
                b"if EVENT == 1 then NpcMsg(UID, 1, 2) elseif EVENT == 2 then Teleport(UID, 1) Teleport(UID, 2) end\n".to_vec(),
            ),
            (
                "b.lua".to_owned(),
                b"if EVENT == 3 then Teleport(UID, 3) end\nif EVENT == 4 then SaveEvent(UID, 9) end\n".to_vec(),
            ),
            ("c.lua".to_owned(), b"while true do end\n".to_vec()),
        ];
        let dialogue = Dialogue::with_strings(texts());
        let (report, chosen) = convert(&files, &dialogue, &[], &BTreeMap::new(), &BTreeSet::new());
        assert_eq!(report.files, 3);
        assert_eq!(report.files_unreadable.keys().collect::<Vec<_>>(), ["c.lua"]);
        assert_eq!((report.events, report.events_written), (4, 1));
        assert_eq!(report.events_not_converted["SaveEvent with no helper row"], 1);
        assert_eq!((report.save_event_calls, report.save_event_without_row), (1, 1));
        assert_eq!(report.events_not_converted["function Teleport"], 2);
        let teleport = &report.other_functions["Teleport"];
        assert_eq!((teleport.calls, teleport.files), (3, 2));
        assert!(
            chosen.events.is_empty(),
            "no helper row: no quest uses the scripts"
        );
        assert_eq!(report.events_unused, 1);
        assert!(!report.in_package);
    }
}
