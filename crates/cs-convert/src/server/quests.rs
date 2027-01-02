//! MAP-540 and MAP-545–549 quest journal sources.

use std::collections::{BTreeMap, BTreeSet};

use cs_pack_core::Role;
use ko_formats::{
    server_export::Severity,
    tbl::{Cell, Table},
};
use toml::{Table as Fields, Value};

use super::{ServerReport, events, tables};
use crate::{index::ClientIndex, plugin::FormatResult, writer::Package};

#[derive(Clone, Copy, Debug, clap::ValueEnum, serde::Serialize)]
#[serde(rename_all = "snake_case")]
pub(crate) enum RandomRewards {
    Pick,
    None,
}

pub(crate) const HEADINGS: &[i64] = &[
    1, 2, 3, 4, 11, 12, 21, 30, 31, 32, 33, 34, 48, 51, 52, 53, 54, 55, 61, 62, 63, 64, 71, 72, 85, 86,
];

/// The client's quest helper table (MAP-560: without it, talk starts from the server's `EVENT_TRIGGER`).
pub(crate) const QUEST_HELPER: &str = "data/Quest_Helper_us.tbl";

pub(crate) fn read(index: &ClientIndex, name: &str) -> FormatResult<BTreeMap<u32, Vec<Cell>>> {
    Ok(read_table(index, name)?
        .map(|table| table.rows)
        .unwrap_or_default())
}

/// The whole table, with its rows' order in the file; none when the client lacks it.
fn read_table(index: &ClientIndex, name: &str) -> FormatResult<Option<Table>> {
    // CONV-076 (Q-2357): a later base's quest tables are the quest source's, or none (`ClientIndex::set_quests`).
    let path = format!("data/{name}_us.tbl");
    match index.open(&path) {
        Ok(input) => Ok(Some(Table::read(input)?)),
        Err(error) if error.kind() == std::io::ErrorKind::NotFound => Ok(None),
        Err(error) => Err(error.into()),
    }
}

/// CONV-076 (Q-2621): each item number the quest set's exchanges name, with the quests whose helper rows name the
/// exchange: the needs and kill items (columns 3 to 11) and the rewards (13 to 21) of each `Item_Exchange` row a
/// `Quest_Helper` row's column 14 names.
pub(crate) fn quest_set_items(index: &ClientIndex) -> FormatResult<BTreeMap<u32, BTreeSet<u32>>> {
    let helper = read_table(index, "Quest_Helper")?
        .map(|table| table.rows)
        .unwrap_or_default();
    let exchanges = read(index, "Item_Exchange")?;
    let mut items: BTreeMap<u32, BTreeSet<u32>> = BTreeMap::new();
    for row in helper.values() {
        let (Some(quest), Some(exchange)) = (key(number(row, 10)), key(number(row, 14))) else {
            continue;
        };
        let Some(exchange) = exchanges.get(&exchange) else {
            continue;
        };
        for column in (3..=21).step_by(2) {
            if let Some(item) = key(number(exchange, column)) {
                items.entry(item).or_default().insert(quest);
            }
        }
    }
    Ok(items)
}

pub(crate) fn number(row: &[Cell], column: usize) -> i64 {
    match row.get(column - 1) {
        Some(Cell::U8(value)) => (*value).into(),
        Some(Cell::I16(value)) => (*value).into(),
        Some(Cell::I32(value)) => (*value).into(),
        Some(Cell::U32(value)) => (*value).into(),
        _ => 0,
    }
}

pub(crate) fn stock_text(row: &[Cell], column: usize) -> String {
    row.get(column - 1)
        .and_then(Cell::string_bytes)
        .map(ko_formats::text::decode_western)
        .map_or_else(String::new, |text| events::rewrite(&text))
}

pub(crate) fn fields<const N: usize>(pairs: [(&str, Value); N]) -> Fields {
    Fields::from_iter(pairs.map(|(key, value)| (key.into(), value)))
}

fn classes(group: i64) -> Vec<i64> {
    if (1..=4).contains(&group) {
        vec![100 + group, 200 + group]
    } else {
        vec![]
    }
}

fn nations(nation: i64) -> Vec<i64> {
    if (1..=2).contains(&nation) {
        vec![nation]
    } else {
        vec![]
    }
}

fn union(a: &[i64], b: &[i64]) -> Vec<i64> {
    if a.is_empty() || b.is_empty() {
        return vec![];
    }
    a.iter()
        .chain(b)
        .copied()
        .collect::<BTreeSet<_>>()
        .into_iter()
        .collect()
}

/// MAP-545 (Q-2546): `list` for a quest the guide does not show.
fn out_of_guide(list: &'static str) -> &'static str {
    match list {
        "shown" => "no_guide",
        "no_journal" => "hidden",
        other => other,
    }
}

/// MAP-911: the client's helper rows in key order, as the Lua scripts use them (51g §2.20: columns 1, 5, 6, 9, 10,
/// 11, 12 and 16).
pub(super) fn helper_rows(index: &ClientIndex) -> FormatResult<Vec<super::lua_quests::HelperRow>> {
    Ok(read_table(index, "Quest_Helper")?
        .map(|table| {
            table
                .rows
                .values()
                .map(|row| super::lua_quests::HelperRow {
                    key: number(row, 1),
                    class: number(row, 5),
                    nation: number(row, 6),
                    npc: number(row, 9),
                    quest: number(row, 10),
                    state: number(row, 11),
                    trigger: number(row, 12),
                    exchange: number(row, 14),
                    file: row
                        .get(15)
                        .and_then(Cell::string_bytes)
                        .map(|bytes| ko_formats::text::decode_western(bytes).into_owned())
                        .unwrap_or_default(),
                })
                .collect()
        })
        .unwrap_or_default())
}

/// MAP-911: the server's `QUEST_HELPER` rows in key order, as the Lua scripts use them (54).
pub(super) fn server_helper_rows(
    table: &ko_formats::server_export::Table,
) -> Vec<super::lua_quests::HelperRow> {
    use ko_formats::server_export::Cell as ExportCell;
    let integer = |row, column| match table.cell(row, column) {
        Some(ExportCell::Integer(value)) => i64::from(*value),
        _ => 0,
    };
    let mut rows: Vec<_> = table
        .rows
        .iter()
        .map(|row| super::lua_quests::HelperRow {
            key: integer(row, "nIndex"),
            class: integer(row, "bClass"),
            nation: integer(row, "bNation"),
            npc: integer(row, "sNpcId"),
            quest: integer(row, "sEventDataIndex"),
            state: integer(row, "bEventStatus"),
            trigger: integer(row, "nEventTriggerIndex"),
            exchange: integer(row, "nExchangeIndex"),
            file: match table.cell(row, "strLuaFilename") {
                Some(ExportCell::Text(name)) => name.trim().to_owned(),
                _ => String::new(),
            },
        })
        .collect();
    rows.sort_by_key(|row| row.key);
    rows
}

fn key(id: i64) -> Option<u32> {
    u32::try_from(id).ok().filter(|&value| value > 0)
}

fn talk(id: i64, strings: &mut BTreeMap<String, String>, warn: &mut impl FnMut(String)) -> Option<Value> {
    key(id)?;
    let id = format!("ko.quest_talk.{id}");
    strings.entry(id.clone()).or_insert_with(|| {
        warn(format!("MAP-499A missing text {id}"));
        String::new()
    });
    Some(id.into())
}

type Rows = BTreeMap<u32, Vec<Cell>>;

struct Sources {
    /// MAP-545 (Q-2200, Q-2201): the `giver` record fields the engine declares (`list_order`, `text`); until
    /// `list_order` is, a quest's state-4 rows naming one template merge into one giver entry.
    giver_fields: GiverFields,
    /// MAP-545 (Q-2617): each helper row's place in the file, from 0, by key.
    helper_places: BTreeMap<u32, u32>,
    random_rewards: RandomRewards,
    exchanges: Rows,
    kills: Rows,
    guides: Rows,
    locations: Rows,
    item_sources: Rows,
}

/// Writes the quest tables and returns the authored events their scripts name (KOP-183, MAP-547), which the caller
/// adds to the global event set once the zones have added it.
pub(super) fn write(
    index: &ClientIndex,
    data: &super::ServerData,
    dialogue: &events::Dialogue,
    strings: &mut BTreeMap<String, String>,
    package: &mut Package,
    report: &mut ServerReport,
    choose_events: &BTreeMap<i64, i64>,
) -> FormatResult<Vec<cs_formats::events::Event>> {
    let helper = read_table(index, "Quest_Helper")?;
    let helper_places = helper
        .as_ref()
        .map_or_else(BTreeMap::new, |table| places(&table.row_order));
    let helper = helper.map(|table| table.rows).unwrap_or_default();
    let sources = Sources {
        giver_fields: GiverFields::declared(&cs_profile::engine::engine_tables()?),
        helper_places,
        random_rewards: data.quest_random_rewards,
        exchanges: read(index, "Item_Exchange")?,
        kills: read(index, "Quest_Monster_Exchange")?,
        guides: read(index, "Quest_Guide")?,
        locations: read(index, "Quest_Npc_Desc")?,
        item_sources: read(index, "Quest_Item_Desc")?,
    };
    let mut grouped: BTreeMap<u32, Vec<&[Cell]>> = BTreeMap::new();
    let path = std::path::Path::new(QUEST_HELPER);
    for row in helper.values() {
        if let Some(id) = key(number(row, 10)).filter(|_| matches!(number(row, 11), 0..=4 | 255)) {
            grouped.entry(id).or_default().push(row);
        } else {
            report.find(
                Severity::Warning,
                path,
                0,
                None,
                format!("MAP-545 helper {} has invalid quest or state", number(row, 1)),
            );
        }
    }
    let mut quests = Vec::new();
    let mut steps = Vec::new();
    let mut job_change = Vec::new();
    let mut converted = BTreeMap::new();
    for (id, rows) in grouped {
        if id == JOB_CHANGE_COPY {
            report.find(
                Severity::Warning,
                path,
                0,
                None,
                format!(
                    "MAP-547 (Q-1509): quest {id} reuses quest 406's job-change exchange and is not converted"
                ),
            );
            continue;
        }
        let mut warnings = Vec::new();
        let mut warn = |reason| warnings.push(reason);
        if let Some((quest, variants)) =
            sources.convert(id, &rows, &data.template_keys, dialogue, strings, &mut warn)
        {
            report
                .quest_helper_rows
                .insert(id, rows.iter().map(|row| number(row, 1)).collect());
            report.quest_variants.insert(id, variants.len());
            if sources.changes_job(&rows) {
                job_change.push(id);
            }
            quests.push(quest);
            steps.extend(variants);
            converted.insert(id, rows.clone());
        }
        for warning in warnings {
            report.find(Severity::Warning, path, 0, None, format!("quest {id}: {warning}"));
        }
    }
    report
        .not_convertible
        .extend(sources.not_convertible(&helper, &converted));
    // KOP-216 (Q-1720): quest 50 always exists, the converted one or the converter's own hidden quest.
    if !quests
        .iter()
        .any(|quest| quest.get("id").and_then(Value::as_integer) == Some(BEGINNER_QUEST.into()))
    {
        quests.push(hidden_beginner_quest(strings));
        quests.sort_by_key(|quest| quest.get("id").and_then(Value::as_integer));
    }
    let mut scripts = intro_script(&quests);
    let mut events = Vec::new();
    if !scripts.is_empty() {
        events.push(intro_event());
    }
    events.extend([graduation_event(), beginner_login_event()]);
    if !job_change.is_empty() {
        scripts.extend(job_change.iter().map(|&quest| {
            fields([
                ("quest", quest.into()),
                ("complete_event", JOB_CHANGE_EVENT.into()),
            ])
        }));
        events.extend(job_change_events());
    }
    // MAP-899 (KOP point 6, Q-1933, Q-1935, Q-1936): the ID change at NPC 16085, held until the engine declares
    // `name_change`.
    let id_change = super::id_change::bind(
        &quests,
        super::id_change::declared(),
        dialogue,
        strings,
        report,
        &mut scripts,
        &mut events,
    )?;
    report.id_change = Some(id_change);
    // MAP-899A (Q-2301): NPC 16085's other power-up quests, after MAP-899's.
    let power_ups = super::power_ups::bind(&quests, dialogue, strings, report, &mut scripts, &mut events);
    report.power_ups = power_ups;
    // MAP-911: the quests the Lua scripts handle run their chain when chosen at an NPC.
    let unknown = super::lua_quests::bind_choose(&quests, choose_events, &mut scripts);
    if let Some(lua) = report.lua_scripts.as_mut() {
        lua.keep_unconverted(unknown);
    }
    scripts.sort_by_key(|row| row.get("quest").and_then(Value::as_integer));
    for (name, role, rows) in [
        ("quests", Role::Both, quests),
        ("quest_steps", Role::Both, steps),
        ("quest_scripts", Role::Server, scripts),
        ("schedules", Role::Server, vec![]),
    ] {
        tables::write_source(name, role, rows, package, report)?;
    }
    Ok(events)
}

/// The introduction quest of KOP-183.
const INTRO_QUEST: u32 = 500;
/// KOP-183's authored start event, after MAP-840's 4,000,000,000 (authored events count up from there).
pub(crate) const INTRO_START_EVENT: u32 = 4_000_000_001;

/// KOP-183 (Q-1140): quest 500's only step has no needs, kills or NPC, so its `start_event` sets it `done` in the
/// run that starts it (the stock completion lived in an unshipped server script; assumed).
fn intro_script(quests: &[Fields]) -> Vec<Fields> {
    if !quests
        .iter()
        .any(|quest| quest.get("id").and_then(Value::as_integer) == Some(INTRO_QUEST.into()))
    {
        return vec![];
    }
    vec![fields([
        ("quest", INTRO_QUEST.into()),
        ("start_event", INTRO_START_EVENT.into()),
    ])]
}

fn intro_event() -> cs_formats::events::Event {
    cs_formats::events::Event {
        id: INTRO_START_EVENT,
        conditions: vec![],
        actions: vec![fields([
            ("op", "quest_set".into()),
            ("quest", INTRO_QUEST.into()),
            ("status", "done".into()),
            ("step", 1.into()),
        ])],
        otherwise: None,
    }
}

/// MAP-547 (Q-1509): quest 407 reuses quest 406's job-change exchange; under Q-1498 it would take money for nothing.
const JOB_CHANGE_COPY: u32 = 407;
/// MAP-547 (Q-1498): the job-change display item; its pair is no reward, the quest's completion changes the class.
const JOB_CHANGE_ITEM: i64 = 900_006_000;
/// MAP-547 (Q-1498): the display-only items of kind 22 other than national points (ladder point, job change, skill,
/// transport, level up), whose reward pairs are dropped.
const DISPLAY_ONLY_REWARDS: [i64; 5] = [
    900_003_000,
    JOB_CHANGE_ITEM,
    900_007_000,
    900_009_000,
    900_010_000,
];
/// The first of the job-change events, after KOP-183's intro event.
pub(crate) const JOB_CHANGE_EVENT: u32 = INTRO_START_EVENT + 1;
/// SKS-024, KOP-172: the base classes, whose job change opens the class window (the first specialty).
const BASE_CLASSES: [u16; 8] = [101, 102, 103, 104, 201, 202, 203, 204];
/// Q-671: the first specialties s, whose job change gives the master class s + 1.
const FIRST_SPECIALTIES: [u16; 8] = [105, 107, 109, 111, 205, 207, 209, 211];

/// MAP-547 (Q-1498): one event per class with a `class` condition, chained by `else`: a base class opens the class
/// window, a first specialty becomes its master class; any other class changes nothing.
fn job_change_events() -> Vec<cs_formats::events::Event> {
    let classes: Vec<_> = BASE_CLASSES.iter().chain(&FIRST_SPECIALTIES).copied().collect();
    let last = classes.len() - 1;
    classes
        .into_iter()
        .enumerate()
        .map(|(index, class)| {
            let action = if BASE_CLASSES.contains(&class) {
                fields([
                    ("op", "open".into()),
                    ("window", "class_change".into()),
                    ("arg", 0.into()),
                ])
            } else {
                fields([("op", "class_change".into()), ("to", i64::from(class + 1).into())])
            };
            let id = JOB_CHANGE_EVENT + u32::try_from(index).expect("16 classes");
            cs_formats::events::Event {
                id,
                conditions: vec![fields([
                    ("op", "class".into()),
                    ("in", vec![i64::from(class)].into()),
                ])],
                actions: vec![action],
                otherwise: (index < last).then_some(id + 1),
            }
        })
        .collect()
}

/// KOP-216 (51k §3.11, Q-1602, Q-1667): the stock beginner-helper record, quest 50 in state 1 (`active`).
pub(crate) const BEGINNER_QUEST: u32 = 50;
/// KOP-216 (NQS-070, MSG-010): the entity state bit that `entities.quest_state_bits` holds while quest 50 is
/// `active`; `clans.title_symbols` draws the beginner-helper mark on it and `party_level_award` reads it.
pub(crate) const BEGINNER_STATE_BIT: u8 = 16;
/// KOP-216's graduation event, the next authored id after the 16 job-change events (MAP-840).
pub(crate) const GRADUATION_EVENT: u32 = JOB_CHANGE_EVENT + 16;
/// KOP-216's login event (Q-1720), the next authored id after the graduation event (MAP-840).
pub(crate) const BEGINNER_LOGIN_EVENT: u32 = GRADUATION_EVENT + 1;
/// MAP-545: the title of a quest without a guide row, written as the empty string (no authored wording).
const UNTITLED: &str = "ko.quest.untitled";
/// KOP-216 (51k §3.11 (2)): the graduation level. The stock server graduates at 40 instead when its own mode byte
/// is 3; that byte is a setting of the stock server program, which neither the client, the server data export nor
/// a converter option carries, so the converter writes the ordinary level.
const GRADUATION_LEVEL: u16 = 30;
/// KOP-216: the graduation's coins (51k §3.11 (2)).
const GRADUATION_COINS: u32 = 500_000;
/// KOP-216: the notice kind whose `show` is `box` (HUD-130), for the graduation's OK box.
pub(crate) const BOX_NOTICE: &str = "box";

/// KOP-216 (Q-1720): the converter's own quest 50, written when the converted quests have none. The stock server
/// never sets record 50 to 1 itself (a new character starts with it), so the login event sets it `active`.
///
/// It has only what the quest format (NQS-040) requires, an `id` and a `title`, plus `list = "hidden"`, which keeps
/// it out of the client's journal (`shown` and `no_guide` only) and guide (`shown` and `no_journal` only) and the
/// server's NPC quest lists (NQS-005); it has no `giver`, step or script either. The title is MAP-545's route for a
/// quest without a guide row, `ko.quest.untitled`, written as the empty string.
fn hidden_beginner_quest(strings: &mut BTreeMap<String, String>) -> Fields {
    strings.entry(UNTITLED.into()).or_default();
    own_beginner_quest()
}

fn own_beginner_quest() -> Fields {
    fields([
        ("id", BEGINNER_QUEST.into()),
        ("title", UNTITLED.into()),
        ("list", "hidden".into()),
    ])
}

/// CONV-076 (Q-2357): why the package has no quests when the server's events name some (`named`) and the client's
/// `Quest_Helper` has rows (a later base's own copy when it was set apart), or `None` when it has some or either holds
/// none.
pub(crate) fn none_converted(
    index: &ClientIndex,
    package: &Package,
    named: &BTreeSet<i64>,
) -> FormatResult<Option<String>> {
    let count = named
        .iter()
        .filter(|&&quest| quest != i64::from(BEGINNER_QUEST))
        .count();
    if count == 0 {
        return Ok(None);
    }
    let own = match index.own_quest_table(QUEST_HELPER) {
        Some(opened) => !Table::read(opened?)?.rows.is_empty(),
        None => !read(index, "Quest_Helper")?.is_empty(),
    };
    let converted = crate::profile::skill_tables::package_rows(package, "quests")?
        .iter()
        .any(|row| !is_own_beginner_quest(row));
    if !own || converted {
        return Ok(None);
    }
    let why = match index.quest_source() {
        Some(false) => {
            "the client is a later version and no ko1534 quest source gives the quest tables \
                        (--quest-client, CONV-076)"
        }
        Some(true) => "no quest of the quest source's helper table could be converted (MAP-540 lists each)",
        None => "no quest of the client's helper table could be converted (MAP-540 lists each)",
    };
    Ok(Some(format!(
        "the server's events name {count} quests and the client's helper table has rows, but {why}"
    )))
}

/// Whether a `quests` row is the converter's own hidden quest 50 (Q-1720), which has no steps by design: MAP-547's
/// omission of quests without a representable step does not apply to it.
pub(crate) fn is_own_beginner_quest(row: &Fields) -> bool {
    *row == own_beginner_quest()
}

/// KOP-216 (NQS-026, Q-1720): the `events.on_login` event. For a character below the graduation level with no
/// record 50 (the `quest` condition's status `none`), it sets quest 50 `active` at step 1, the stock record state 1
/// a new character starts with.
pub(crate) fn beginner_login_event() -> cs_formats::events::Event {
    cs_formats::events::Event {
        id: BEGINNER_LOGIN_EVENT,
        conditions: vec![
            fields([
                ("op", "level".into()),
                ("max", i64::from(GRADUATION_LEVEL - 1).into()),
            ]),
            fields([
                ("op", "quest".into()),
                ("quest", BEGINNER_QUEST.into()),
                ("status", vec!["none"].into()),
            ]),
        ],
        actions: vec![fields([
            ("op", "quest_set".into()),
            ("quest", BEGINNER_QUEST.into()),
            ("status", "active".into()),
            ("step", 1.into()),
        ])],
        otherwise: None,
    }
}

/// KOP-216 (51k §3.11 (2), NQS-026, Q-1714): the level-30 graduation, the `events.on_level` event. With quest 50
/// `active` and level 30 or higher it sets quest 50 `done`, gives 500,000 coins, plays the profile event
/// `graduation` (effect 20047, FXR-098) on the player for everyone in view and shows text 6102 in an OK box.
///
/// The `effect` action is written with the profile's binding, as the pinned engine loads profile events
/// (`PROFILE_EVENTS_LOADED`); an engine that did not would have the event leave the effect out. Every conversion with
/// server data writes it, as quest 50 always exists (Q-1720).
pub(crate) fn graduation_event() -> cs_formats::events::Event {
    graduation_event_with(crate::profile::effects::PROFILE_EVENTS_LOADED)
}

/// The graduation event, with its `effect` action when `effect` is set.
fn graduation_event_with(effect: bool) -> cs_formats::events::Event {
    let effect = effect.then(|| {
        fields([
            ("op", "effect".into()),
            ("event", crate::profile::effects::GRADUATION.into()),
            ("on", "self".into()),
        ])
    });
    cs_formats::events::Event {
        id: GRADUATION_EVENT,
        conditions: vec![
            fields([
                ("op", "quest".into()),
                ("quest", BEGINNER_QUEST.into()),
                ("status", vec!["active"].into()),
            ]),
            fields([
                ("op", "level".into()),
                ("min", i64::from(GRADUATION_LEVEL).into()),
            ]),
        ],
        actions: [
            fields([
                ("op", "quest_set".into()),
                ("quest", BEGINNER_QUEST.into()),
                ("status", "done".into()),
                ("step", 1.into()),
            ]),
            fields([("op", "give_money".into()), ("amount", GRADUATION_COINS.into())]),
        ]
        .into_iter()
        .chain(effect)
        .chain([fields([
            ("op", "notice".into()),
            ("kind", BOX_NOTICE.into()),
            ("text", "ko.text.6102".into()),
            ("to", "self".into()),
        ])])
        .collect(),
        otherwise: None,
    }
}

/// KOP-216 (NQS-070, NQS-026, Q-1667, Q-1720): the beginner-helper profile values: `entities.quest_state_bits` holds
/// bit 16 while quest 50 is `active`, and `events.on_level` and `events.on_login` name the graduation and login
/// events when the global event set holds them.
/// The state-bit row joins the entity profile file the client conversion writes (its schema file), when there is one.
pub(super) fn beginner_values(values: &mut Fields, package: &Package) -> FormatResult<()> {
    if package
        .asset(&cs_profile::engine::entities::FILE.parse()?)
        .is_some()
    {
        let row = fields([
            ("bit", BEGINNER_STATE_BIT.into()),
            ("quest", BEGINNER_QUEST.into()),
            ("status", "active".into()),
        ]);
        values.insert(
            "entities".into(),
            Value::Table(fields([("quest_state_bits", vec![Value::Table(row)].into())])),
        );
    }
    let global: BTreeSet<u32> = match package.asset(&cs_formats::events::GLOBAL_ID.parse()?) {
        Some(global) => cs_formats::events::EventSet::from_slice(&global.bytes)?
            .events
            .iter()
            .map(|event| event.id)
            .collect(),
        None => BTreeSet::new(),
    };
    for (key, event) in [("on_level", GRADUATION_EVENT), ("on_login", BEGINNER_LOGIN_EVENT)] {
        if global.contains(&event) {
            values["events"][key] = event.into();
        }
    }
    Ok(())
}

/// Adds the authored events to the global event set (NQS-020). It runs after the zone conversion has added that
/// set, as the other global events do; a second run keeps one copy of each.
pub(super) fn add_events(
    package: &mut Package,
    authored: Vec<cs_formats::events::Event>,
) -> FormatResult<()> {
    if authored.is_empty() {
        return Ok(());
    }
    let global = cs_formats::events::GLOBAL_ID;
    let id = global.parse()?;
    let mut events = match package.asset(&id) {
        Some(source) => cs_formats::events::EventSet::from_slice(&source.bytes)?.events,
        None => vec![],
    };
    events.retain(|existing| !authored.iter().any(|event| event.id == existing.id));
    events.extend(authored);
    let asset = crate::asset::ValidatedAsset::new(events::asset(global, events)?)?;
    if package.asset(&id).is_some() {
        package.replace(asset)?;
    } else {
        package.add(vec![asset])?;
    }
    Ok(())
}

/// 51o §3.1: the skill quests, whose state 2 unlocks skill-tree entries in the stock client (warrior, rogue, mage,
/// priest).
const SKILL_QUESTS: [u32; 18] = [
    51, 510, 511, 52, 512, 513, 514, 53, 515, 516, 517, 54, 518, 519, 520, 521, 522, 523,
];
/// MAP-547: the experience display item, taken as experience (an assumption MAP-579 lists).
const EXPERIENCE_ITEM: i64 = 900_001_000;

impl Sources {
    /// MAP-579: the quest data that is not convertible, by count. `helper` is every `Quest_Helper` row; `converted`
    /// holds the rows of each converted quest, whose exchanges (column 14) are counted once each.
    /// - Exchange types 30 and 32's premium rewards: the non-zero rewards 4 and 5, which the stock viewer shows again
    ///   as premium rewards (51g §2.21, 51o §3.10).
    /// - Reward item 900001000 written as experience: the pairs whose item decides the kind (count above 0; −1 and
    ///   −2 are formula codes) and that are written (not the fifth pair, not a random reward left out by
    ///   `--ko-quest-random-rewards none`).
    /// - `Quest_Helper` columns 12 and 13 (server indexes) and 16 (server script names): the rows that fill them.
    /// - The skill quests' tree unlocks: the converted quests of 51o §3.1's list (specs/47's `skills.quest` carries
    ///   the unlock when filled).
    fn not_convertible(
        &self,
        helper: &Rows,
        converted: &BTreeMap<u32, Vec<&[Cell]>>,
    ) -> [(&'static str, usize); 6] {
        let exchanges: BTreeSet<u32> = converted
            .values()
            .flatten()
            .filter_map(|row| key(number(row, 14)))
            .collect();
        let exchanges: Vec<&Vec<Cell>> = exchanges.iter().filter_map(|id| self.exchanges.get(id)).collect();
        let premium = exchanges
            .iter()
            .filter(|row| matches!(number(row, 2), 30 | 32))
            .map(|row| [19, 21].iter().filter(|&&col| number(row, col) != 0).count())
            .sum();
        let experience = exchanges
            .iter()
            .filter(|row| {
                !(matches!(number(row, 2), 1..=5 | 11 | 101)
                    && matches!(self.random_rewards, RandomRewards::None))
            })
            .map(|row| {
                [13, 15, 17, 19]
                    .iter()
                    .filter(|&&col| number(row, col) == EXPERIENCE_ITEM && number(row, col + 1) > 0)
                    .count()
            })
            .sum();
        let filled = |column| {
            helper
                .values()
                .filter(|row| {
                    if column == 16 {
                        !stock_text(row, column).is_empty()
                    } else {
                        number(row, column) != 0
                    }
                })
                .count()
        };
        let skill_quests = SKILL_QUESTS
            .iter()
            .filter(|id| converted.contains_key(id))
            .count();
        [
            ("exchange types 30 and 32 premium rewards", premium),
            ("reward item 900001000 written as experience", experience),
            ("Quest_Helper column 12 values", filled(12)),
            ("Quest_Helper column 13 values", filled(13)),
            ("Quest_Helper column 16 script names", filled(16)),
            ("skill quest tree unlocks", skill_quests),
        ]
    }

    /// MAP-547 (Q-1498): a quest with a state-1 or state-255 row whose step (from its state-1 rows, else its
    /// state-4 rows, as `convert` builds the steps) rewards the job-change item.
    fn changes_job(&self, rows: &[&[Cell]]) -> bool {
        let has = |state: i64| rows.iter().any(|row| number(row, 11) == state);
        if !has(1) && !has(255) {
            return false;
        }
        let step_state = if has(1) { 1 } else { 4 };
        rows.iter()
            .filter(|row| number(row, 11) == step_state)
            .filter_map(|row| key(number(row, 14)).and_then(|id| self.exchanges.get(&id)))
            .any(|exchange| {
                [13, 15, 17, 19, 21]
                    .iter()
                    .any(|&col| number(exchange, col) == JOB_CHANGE_ITEM)
            })
    }

    fn location(&self, id: i64) -> Option<Value> {
        key(id)
            .filter(|id| self.locations.contains_key(id))
            .map(Value::from)
    }

    /// MAP-545 (Q-2618): a state-4 row's own `location` (column 18) and `title`, `summary` and `description` (the
    /// guide row column 17 names), made as the quest's own are, each none where it equals the quest's, which come from
    /// `offered` (the first state-4 row) and `guide` (the quest's guide row). Only the fields the engine declares are
    /// made, so no string is written that no entry names.
    fn giver_own(
        &self,
        row: &[Cell],
        offered: Option<&[Cell]>,
        guide: Option<(u32, &Vec<Cell>)>,
        strings: &mut BTreeMap<String, String>,
    ) -> Own {
        let declared = self.giver_fields;
        let mut own = Own::default();
        if declared.location {
            let quest = offered.and_then(|row| self.location(number(row, 18)));
            own.location = self
                .location(number(row, 18))
                .filter(|place| Some(place) != quest.as_ref());
        }
        let Some((id, entry)) = key(number(row, 17)).and_then(|id| self.guides.get(&id).map(|row| (id, row)))
        else {
            return own;
        };
        for (wanted, suffix, column, slot) in [
            (declared.title, "title", 4, &mut own.title),
            (declared.summary, "summary", 5, &mut own.summary),
            (declared.description, "text", 6, &mut own.description),
        ] {
            let text = stock_text(entry, column);
            if !wanted || guide.is_some_and(|(_, quest)| stock_text(quest, column) == text) {
                continue;
            }
            let name = format!("ko.quest_guide.{id}.{suffix}");
            strings.insert(name.clone(), text);
            *slot = Some(name.into());
        }
        own
    }

    fn convert(
        &self,
        id: u32,
        rows: &[&[Cell]],
        templates: &BTreeSet<u32>,
        dialogue: &events::Dialogue,
        strings: &mut BTreeMap<String, String>,
        warn: &mut impl FnMut(String),
    ) -> Option<(Fields, Vec<Fields>)> {
        let first = |state| rows.iter().copied().find(|row| number(row, 11) == state);
        let (offered, active, automatic) = (first(4), first(1), first(255));
        let Some(base) = offered.or(active) else {
            warn("MAP-545 no state 1 or 4".into());
            return None;
        };
        let read = |col| number(base, col);
        let minimum = |col| {
            number(
                if offered.is_none() {
                    automatic.unwrap_or(base)
                } else {
                    base
                },
                col,
            )
        };
        if automatic.is_some_and(|row| (number(row, 3), number(row, 4)) != (read(3), read(4))) {
            warn("MAP-545 automatic offer has different level or experience".into());
        }
        let filter = |column, expand: fn(i64) -> Vec<i64>| {
            rows.iter()
                .map(|row| expand(number(row, column)))
                .reduce(|a, b| union(&a, &b))
                .unwrap_or_default()
        };
        let guide = key(read(17)).and_then(|id| self.guides.get(&id).map(|row| (id, row)));
        let list = match (read(7), read(3)) {
            (2, 100) => "hidden",
            (2, _) => "no_journal",
            (3, _) | (_, 100) => "no_guide",
            _ => "shown",
        };
        // MAP-545 (Q-2546): a quest without a guide row is never in the guide. Q-2616: nor one whose state-4 rows all
        // name no exchange row (column 14 is 0), which the stock guide passes over.
        let offers = || rows.iter().filter(|row| number(row, 11) == 4);
        let no_exchange = offers().next().is_some() && offers().all(|row| number(row, 14) == 0);
        let list = if guide.is_some() && !no_exchange {
            list
        } else {
            out_of_guide(list)
        };
        let npc = |row: &[Cell]| {
            key(number(row, 9))
                .and_then(|id| id.checked_add(100_000))
                .filter(|id| templates.contains(id))
        };
        // MAP-545 (Q-1142, Q-2200): one giver per state-4 row in key order, filtered by that row's class group and
        // nation, with that row's key as its `list_order`.
        let mut entries: Vec<Giver> = Vec::new();
        for row in rows.iter().filter(|row| number(row, 11) == 4) {
            let Some(template) = npc(row) else {
                continue;
            };
            // MAP-545 (Q-2201): the row's talk (column 15), null for 0; only written when `text` is declared.
            let text = if self.giver_fields.text {
                talk(number(row, 15), strings, warn)
            } else {
                None
            };
            let key = number(row, 1);
            let place = u32::try_from(key)
                .ok()
                .and_then(|key| self.helper_places.get(&key).copied());
            let mut own = self.giver_own(row, offered, guide, strings);
            // Q-2620: the portrait of the row's talk (column 15), where it differs from the quest's.
            if self.giver_fields.portrait {
                let quest = offered.and_then(|row| dialogue.portrait(number(row, 15)));
                own.portrait = dialogue
                    .portrait(number(row, 15))
                    .filter(|&portrait| Some(portrait) != quest)
                    .map(Value::from);
            }
            entries.push(Giver {
                template,
                key,
                classes: classes(number(row, 5)),
                nations: nations(number(row, 6)),
                text,
                place,
                own,
            });
        }
        // Q-2620: the quest's own guide order, the place in the file of its first state-4 row, whether its NPC has a
        // template or not; none without one.
        let guide_order = rows
            .iter()
            .filter(|row| number(row, 11) == 4)
            .filter_map(|row| u32::try_from(number(row, 1)).ok())
            .filter_map(|key| self.helper_places.get(&key).copied())
            .min();
        let givers = givers(entries, self.giver_fields);
        let mut quest = fields([
            ("id", id.into()),
            ("list", list.into()),
            ("level_min", minimum(3).into()),
            ("experience_min", minimum(4).max(0).into()),
            ("classes", filter(5, classes).into()),
            ("nations", filter(6, nations).into()),
            ("giver", givers.into()),
            (
                "start_anywhere",
                (automatic.is_some() || offered.is_none()).into(),
            ),
            (
                "repeat",
                if active.is_none() && automatic.is_none() {
                    "unlimited"
                } else {
                    "once"
                }
                .into(),
            ),
            ("notice", rows.iter().any(|row| number(row, 2) == 1).into()),
        ]);
        // MAP-545 (Q-1142): the stock NPC quest list follows the helper rows' key order.
        if let Some(order) = rows
            .iter()
            .filter(|row| number(row, 11) == 4)
            .map(|row| number(row, 1))
            .min()
        {
            quest.insert("list_order".into(), order.into());
        }
        if HEADINGS.contains(&read(8)) {
            quest.insert("heading".into(), read(8).into());
        }
        if let Some(location) = offered.and_then(|row| self.location(number(row, 18))) {
            quest.insert("location".into(), location);
        }
        if let Some(guide) = guide {
            for (field, suffix, column) in [
                ("title", "title", 4),
                ("summary", "summary", 5),
                ("description", "text", 6),
            ] {
                let name = format!("ko.quest_guide.{}.{suffix}", guide.0);
                strings.insert(name.clone(), stock_text(guide.1, column));
                quest.insert(field.into(), name.into());
            }
            quest.insert("guide_min".into(), number(guide.1, 2).into());
            quest.insert("guide_max".into(), number(guide.1, 3).into());
        } else {
            warn(format!("MAP-545 missing guide {}", read(17)));
            strings.entry(UNTITLED.into()).or_default();
            quest.insert("title".into(), UNTITLED.into());
        }
        if let Some(offer) = automatic {
            let message_type = number(offer, 2);
            if matches!(number(offer, 5), 1..=5) && matches!(number(offer, 6), 1..=3) {
                quest.insert("auto_offer".into(), "popup".into());
            }
            quest.insert("offer_priority".into(), message_type.into());
            quest.insert("offer_order".into(), number(offer, 1).into());
            quest.insert(
                "offer_close".into(),
                if message_type == 2 { 15 } else { 0 }.into(),
            );
            if let Some(text) = talk(number(offer, 15), strings, warn) {
                quest.insert("offer_text".into(), text);
                // MAP-545 (Q-1154): the stock pop-up plays the talk row's sound when it opens.
                quest.insert("offer_sound".into(), dialogue.sound(number(offer, 15)).into());
            }
        }
        if id == 500 {
            quest.insert("auto_offer".into(), "start".into());
            quest.insert("offer_priority".into(), 255.into());
        }
        if let Some(portrait) = offered.and_then(|row| dialogue.portrait(number(row, 15))) {
            quest.insert("portrait".into(), portrait.into());
        }
        if self.giver_fields.quest_guide_order
            && let Some(place) = guide_order
        {
            quest.insert("guide_order".into(), place.into());
        }
        let mut variants: Vec<Fields> = Vec::new();
        let mut filters = BTreeSet::new();
        let mut previous = None;
        for &row in rows
            .iter()
            .filter(|row| number(row, 11) == if active.is_some() { 1 } else { 4 })
        {
            let group = number(row, 5);
            let nation = number(row, 6);
            if !filters.insert((group, nation)) {
                warn(format!("MAP-546 duplicate variant helper {}", number(row, 1)));
                continue;
            }
            let exchange = key(number(row, 14)).and_then(|id| self.exchanges.get(&id));
            if exchange.is_none() && number(row, 14) != 0 {
                warn(format!("MAP-547 missing exchange {}", number(row, 14)));
            }
            let split = nation == 3
                && exchange.is_some_and(|row| {
                    (23..=26).any(|column| {
                        self.item_source(number(row, column), 1) != self.item_source(number(row, column), 2)
                    })
                });
            let variant_nations: &[i64] = if split {
                &[1, 2]
            } else {
                std::slice::from_ref(&nation)
            };
            let merge_key = (number(row, 14), number(row, 15));
            if !split
                && previous == Some(merge_key)
                && let Some(last) = variants.last_mut()
            {
                for (name, filter) in [("classes", classes(group)), ("nations", nations(nation))] {
                    let values: Vec<_> = last[name]
                        .as_array()
                        .into_iter()
                        .flatten()
                        .filter_map(Value::as_integer)
                        .collect();
                    last.insert(name.into(), union(&values, &filter).into());
                }
                continue;
            }
            previous = (!split).then_some(merge_key);
            for &variant_nation in variant_nations {
                let matching = |state| {
                    rows.iter().copied().find(|r| {
                        number(r, 11) == state
                            && (number(r, 5) == 5 || number(r, 5) == group)
                            && (number(r, 6) == 3 || number(r, 6) == variant_nation)
                    })
                };
                if variants.len() >= 16 {
                    warn(format!("MAP-546 variant limit dropped helper {}", number(row, 1)));
                    break;
                }
                let mut variant = fields([
                    ("quest", id.into()),
                    ("step", 1.into()),
                    (
                        "variant",
                        Value::Integer(i64::try_from(variants.len()).expect("variant <= 15")),
                    ),
                    ("classes", classes(group).into()),
                    ("nations", nations(variant_nation).into()),
                ]);
                if let Some(npc) = npc(row) {
                    variant.insert("npc".into(), npc.into());
                } else if number(row, 9) != 0 {
                    warn(format!("MAP-546 missing NPC {}", number(row, 9)));
                }
                if let Some(location) = self.location(number(row, 18)) {
                    variant.insert("location".into(), location);
                }
                for (name, source) in [
                    ("text_active", Some(row)),
                    (
                        "text_offer",
                        if active.is_none() {
                            Some(row)
                        } else {
                            matching(4).or_else(|| matching(0))
                        },
                    ),
                    (
                        "text_ready",
                        if active.is_none() { Some(row) } else { matching(3) },
                    ),
                    ("text_done", matching(2)),
                ] {
                    if let Some(value) = source.and_then(|r| talk(number(r, 15), strings, warn)) {
                        variant.insert(name.into(), value);
                    }
                }
                if let Some(exchange) = exchange {
                    self.exchange(&mut variant, exchange, variant_nation, templates, warn);
                }
                variants.push(variant);
            }
        }
        Some((quest, variants))
    }

    fn item_source(&self, id: i64, nation: i64) -> Option<Value> {
        let row = self.item_sources.get(&key(id)?)?;
        self.location(number(row, if nation == 2 { 4 } else { 3 }))
    }

    fn exchange(
        &self,
        step: &mut Fields,
        row: &[Cell],
        nation: i64,
        templates: &BTreeSet<u32>,
        warn: &mut impl FnMut(String),
    ) {
        let kind = number(row, 2);
        let mut needs = Vec::new();
        let mut kills = Vec::new();
        let mut rewards = Vec::new();
        if matches!(kind, 10 | 12 | 30 | 32) {
            if let Some(group) = key(number(row, 4)).and_then(|id| self.kills.get(&id)) {
                // MAP-548 (Q-1146): the stock viewer draws the item of the pair whose count names the group first on
                // each kill row.
                let item = (0..5)
                    .map(|pair| 3 + pair * 2)
                    .find(|&column| number(row, column + 1) == number(row, 4))
                    .map(|column| number(row, column))
                    .unwrap_or_default();
                for col in [2, 7, 12, 17] {
                    let first = number(group, col);
                    let count = number(group, col + 4);
                    if first == 0 || count <= 0 {
                        continue;
                    }
                    let ids: Vec<_> = (col..col + 4)
                        .filter_map(|c| key(number(group, c)))
                        .filter(|id| templates.contains(id))
                        .collect();
                    if ids.is_empty() {
                        warn(format!("MAP-548 no templates in kill group {}", number(group, 1)));
                        continue;
                    }
                    let mut kill = fields([("templates", ids.into()), ("count", count.into())]);
                    if item != 0 {
                        kill.insert("item".into(), item.into());
                    }
                    if let Some((&label, _)) = self.locations.iter().find(|(_, row)| number(row, 2) == first)
                    {
                        kill.insert("label".into(), label.into());
                    }
                    kills.push(Value::Table(kill));
                }
            } else {
                warn(format!("MAP-547 missing kill group {}", number(row, 4)));
            }
        } else if number(row, 3) != 900_005_000 {
            for pair in 0..5 {
                let column = 3 + pair * 2;
                let item = number(row, column);
                if item == 0 {
                    continue;
                }
                let count = number(row, column + 1);
                if count <= 0 {
                    warn(format!(
                        "MAP-547 exchange {} need {} count raised to 1",
                        number(row, 1),
                        pair + 1
                    ));
                }
                let mut need = fields([
                    ("kind", if item == 900_000_000 { "money" } else { "item" }.into()),
                    ("count", count.max(1).into()),
                ]);
                if item != 900_000_000 {
                    need.insert("item".into(), item.into());
                }
                if pair < 4
                    && let Some(source) = self.item_source(number(row, 23 + pair), nation)
                {
                    need.insert("source".into(), source);
                }
                needs.push(Value::Table(need));
            }
        }
        // MAP-571 (Q-1499): type 11 is drawn at random like types 1 – 5.
        let random = matches!(kind, 1..=5 | 11 | 101);
        if random {
            warn(format!(
                "MAP-571 exchange {} random rewards mapped using {:?}",
                number(row, 1),
                self.random_rewards
            ));
        }
        let omit_random = random && matches!(self.random_rewards, RandomRewards::None);
        for col in [13, 15, 17, 19, 21] {
            let item = number(row, col);
            if item == 0 {
                continue;
            }
            let count = number(row, col + 1);
            if kind == 101 {
                warn(format!(
                    "MAP-571 exchange {} reward column {col} has chance {count}",
                    number(row, 1)
                ));
            }
            if omit_random {
                continue;
            }
            if DISPLAY_ONLY_REWARDS.contains(&item) {
                warn(format!(
                    "MAP-547 exchange {} reward column {col} item {item} is no reward and is dropped",
                    number(row, 1)
                ));
                continue;
            }
            if col == 21 || count < -2 || count == 0 {
                warn(format!(
                    "MAP-547 exchange {} reward column {col} dropped",
                    number(row, 1)
                ));
                continue;
            }
            let kind = match (count, item) {
                (-1, _) | (_, EXPERIENCE_ITEM) => "experience",
                (-2, _) | (_, 900_000_000) => "money",
                // MAP-547 (Q-1498): item 900002000 is a national-points reward (WAR-042).
                (_, 900_002_000) => "national_points",
                _ => "item",
            };
            let mut reward = fields([
                ("kind", kind.into()),
                ("count", if number(row, 2) == 101 { 1 } else { count }.into()),
                ("pick", i32::from(random).into()),
            ]);
            if kind == "item" {
                reward.insert("item".into(), item.into());
            }
            rewards.push(Value::Table(reward));
        }
        for (name, entries) in [("needs", needs), ("kills", kills), ("rewards", rewards)] {
            step.insert(name.into(), entries.into());
        }
    }
}

/// MAP-545: one `giver` entry of a quest, from one state-4 helper row: its template, its row's key and its filters.
#[derive(Debug, Clone)]
struct Giver {
    template: u32,
    key: i64,
    classes: Vec<i64>,
    nations: Vec<i64>,
    /// MAP-545 (Q-2201): the row's talk, `ko.quest_talk.<n>`; none for 0.
    text: Option<Value>,
    /// MAP-545 (Q-2617): the row's place in the helper file, from 0.
    place: Option<u32>,
    /// MAP-545 (Q-2618): the row's own place and texts, each only where it differs from the quest's.
    own: Own,
}

/// MAP-545 (Q-2618): a giver entry's `location`, `title`, `summary` and `description`, each none where it equals the
/// quest's own.
#[derive(Debug, Clone, Default)]
struct Own {
    location: Option<Value>,
    title: Option<Value>,
    summary: Option<Value>,
    description: Option<Value>,
    /// Q-2620: column 3 of the row's talk, none where it equals the quest's portrait.
    portrait: Option<Value>,
}

/// MAP-545 (Q-2617): each key's place in the file, from 0, from a table's keys in file order.
fn places(order: &[u32]) -> BTreeMap<u32, u32> {
    order.iter().zip(0..).map(|(&key, place)| (key, place)).collect()
}

/// MAP-545 (Q-2200, Q-2201, Q-2617, Q-2618): which `giver` record fields the engine declares.
#[derive(Debug, Clone, Copy, Default)]
struct GiverFields {
    list_order: bool,
    text: bool,
    guide_order: bool,
    location: bool,
    title: bool,
    summary: bool,
    description: bool,
    /// Q-2620: the entry's portrait.
    portrait: bool,
    /// Q-2620: the quest's own `guide_order`, a `quests` column beside `giver`.
    quest_guide_order: bool,
}

impl GiverFields {
    fn declared(engine: &cs_profile::EngineTables) -> Self {
        let declared = |field| giver_field_declared(engine, field);
        Self {
            list_order: declared("list_order"),
            text: declared("text"),
            guide_order: declared("guide_order"),
            location: declared("location"),
            title: declared("title"),
            summary: declared("summary"),
            description: declared("description"),
            portrait: declared("portrait"),
            quest_guide_order: engine
                .get("quests")
                .is_some_and(|schema| schema.column("guide_order").is_some()),
        }
    }
}

/// The engine `quests` table's `giver` record holds at most this many entries (NQS-005).
const MAX_GIVERS: usize = 8;

/// MAP-545 (Q-1142, Q-2200, Q-2201): a quest's `giver` entries from its state-4 rows (`entries`, in key order).
///
/// With `list_order` declared, each row stays its own entry with its key as `list_order`, the stock client's list
/// order. A quest that would pass eight merges its same-template entries, a template at a time in order, into the first
/// of them (the union of their filters, the lowest key, the first's `text`), until it fits. Without it, every
/// template's rows merge into one entry, as before. Entries past eight are left out either way. With `text` declared,
/// each entry carries its row's talk.
fn givers(entries: Vec<Giver>, declared: GiverFields) -> Vec<Value> {
    let per_row = declared.list_order;
    fn merge_template(entries: &mut Vec<Giver>, template: u32) {
        let mut merged: Option<usize> = None;
        let mut index = 0;
        while index < entries.len() {
            if entries[index].template != template {
                index += 1;
                continue;
            }
            match merged {
                None => {
                    merged = Some(index);
                    index += 1;
                }
                Some(first) => {
                    let entry = entries.remove(index);
                    let into = &mut entries[first];
                    into.classes = union(&into.classes, &entry.classes);
                    into.nations = union(&into.nations, &entry.nations);
                    into.key = into.key.min(entry.key);
                }
            }
        }
    }
    let mut entries = entries;
    let mut templates: Vec<u32> = Vec::new();
    for entry in &entries {
        if !templates.contains(&entry.template) {
            templates.push(entry.template);
        }
    }
    for template in templates {
        if per_row && entries.len() <= MAX_GIVERS {
            break;
        }
        merge_template(&mut entries, template);
    }
    entries
        .into_iter()
        .take(MAX_GIVERS)
        .map(|entry| {
            let mut giver = fields([
                ("template", entry.template.into()),
                ("classes", entry.classes.into()),
                ("nations", entry.nations.into()),
            ]);
            if per_row {
                giver.insert("list_order".into(), entry.key.into());
            }
            if declared.text
                && let Some(text) = entry.text
            {
                giver.insert("text".into(), text);
            }
            if declared.guide_order
                && let Some(place) = entry.place
            {
                giver.insert("guide_order".into(), place.into());
            }
            for (field, wanted, value) in [
                ("location", declared.location, entry.own.location),
                ("title", declared.title, entry.own.title),
                ("summary", declared.summary, entry.own.summary),
                ("description", declared.description, entry.own.description),
                ("portrait", declared.portrait, entry.own.portrait),
            ] {
                if wanted && let Some(value) = value {
                    giver.insert(field.into(), value);
                }
            }
            Value::Table(giver)
        })
        .collect()
}

/// MAP-545 (Q-2200, Q-2201): whether the engine's `quests` table's `giver` record declares `field` (NQS-005).
fn giver_field_declared(engine: &cs_profile::EngineTables, field: &str) -> bool {
    use cs_formats::table::{ColumnType, ScalarType};
    engine
        .get("quests")
        .and_then(|schema| schema.column("giver"))
        .is_some_and(|column| {
            matches!(&column.ty, ColumnType::List { item: ScalarType::Record(fields), .. }
                if fields.iter().any(|declared| declared.name == field))
        })
}

/// MAP-551 (Q-1938): the `npc_combat` column of the portrait beside an NPC's quest list.
pub(crate) const QUEST_PORTRAIT: &str = "quest_portrait";

/// Whether the engine's `npc_combat` declares MAP-551's `quest_portrait` (NQS-001); until it does, the column waits.
pub(super) fn quest_portrait_declared(engine: &cs_profile::EngineTables) -> bool {
    engine
        .get("npc_combat")
        .is_some_and(|schema| schema.column(QUEST_PORTRAIT).is_some())
}

/// Binds the NPC templates' talk (MAP-551): `talk`, `talk_arg`, `quest_text`, `dialogue_title`, and, when
/// `portrait_declared`, the five quest-list templates' `quest_portrait` (Q-1938), column 3 of their talk row as
/// MAP-544 reads it (absent or 0: none, the column's default). When not declared, the column is reported as
/// waiting in place of any portrait it would hold. Returns the events that open a giver's own talk after its quest
/// list (Q-2268), for the global event set.
#[allow(clippy::too_many_arguments)] // The talk sources, the portrait gate and the outputs.
pub(super) fn bind_npcs(
    data: &super::ServerData,
    index: &ClientIndex,
    zones: &super::zones::ZonesOutput,
    dialogue: &events::Dialogue,
    portrait_declared: bool,
    strings: &mut BTreeMap<String, String>,
    report: &mut ServerReport,
    package: &mut Package,
) -> FormatResult<Vec<cs_formats::events::Event>> {
    use crate::asset::ValidatedAsset;
    use cs_pack_core::AssetKind;

    let load = |name| crate::profile::skill_tables::package_rows(package, name);
    let quests = load("quests")?;
    let steps = load("quest_steps")?;
    let quest_npcs: BTreeSet<_> = quests
        .iter()
        .filter_map(|row| row.get("giver")?.as_array())
        .flatten()
        .filter_map(|giver| giver.get("template")?.as_integer())
        .chain(steps.iter().filter_map(|row| row.get("npc")?.as_integer()))
        .collect();
    let mut titles = BTreeMap::new();
    for (id, row) in read(index, "Quest_Npc_Desc")? {
        titles.insert(number(&row, 2) + 100_000, id);
    }
    let event_ids: BTreeMap<_, BTreeSet<_>> = zones
        .assets
        .iter()
        .filter(|asset| asset.kind == AssetKind::Events)
        .map(|asset| {
            Ok((
                asset.id.as_str(),
                cs_formats::events::EventSet::from_slice(&asset.bytes)?
                    .events
                    .into_iter()
                    .map(|event| event.id)
                    .collect(),
            ))
        })
        .collect::<FormatResult<_>>()?;
    let mut npc_events: BTreeMap<i64, BTreeSet<u32>> = BTreeMap::new();
    let mut councillors = BTreeSet::new();
    let war_zones: BTreeSet<u16> = [101, 102, 103]
        .into_iter()
        .filter_map(|stock| zones.war_zone(stock))
        .collect();
    for (&zone_id, zone) in &zones.zone_servers {
        if let Some(ids) = zone.events.as_deref().and_then(|id| event_ids.get(id)) {
            for spawn in &zone.spawns {
                if data.councillor_entry && war_zones.contains(&zone_id) && ids.contains(&1100) {
                    councillors.insert(i64::from(spawn.template));
                }
                npc_events
                    .entry(i64::from(spawn.template))
                    .or_default()
                    .extend(ids.iter().copied());
            }
        }
    }
    let stock = &data.export.tables["K_NPC"];
    let types: BTreeMap<_, _> = stock
        .rows
        .iter()
        .map(|row| {
            (
                i64::from(super::integer(stock, row, "sSid")) + 100_000,
                super::integer(stock, row, "byType"),
            )
        })
        .collect();
    let mut rows = load("npc_combat")?;
    let mut talk_events = BTreeMap::new();
    for row in &mut rows {
        let Some(id) = row.get("id").and_then(Value::as_integer) else {
            continue;
        };
        let Some(&kind) = types.get(&id) else { continue };
        let entry = (kind == 37 && councillors.contains(&id))
            .then_some(1100)
            .or_else(|| {
                talk_entry(zones.talk_triggers.as_ref(), kind, id, |entry| {
                    npc_events.get(&id).is_some_and(|ids| ids.contains(&entry))
                })
            });
        let guide = match id - 100_000 {
            16085 => Some(4131),
            16047 => Some(4031),
            14301 => Some(242),
            13013 => Some(167),
            16079 => Some(193),
            _ => None,
        };
        // CONV-076 (Q-2357): over a later base, a template given a guide by number keeps it only when one of its
        // quests was converted.
        let guide = guide.filter(|_| index.quest_source().is_none() || quest_npcs.contains(&id));
        let quest_talk = guide.is_some() || quest_npcs.contains(&id);
        let mode = talk_mode(id, kind, entry, quest_talk, data.familiars_enabled);
        if mode == "event"
            && let Some(event) = entry
        {
            row.insert("talk_arg".into(), event.into());
        }
        if let Some((talk_arg, events)) = own_talk(id, kind, mode, row) {
            row.insert("talk_arg".into(), talk_arg.into());
            for event in events {
                talk_events.entry(event.id).or_insert(event);
            }
        }
        // Q-2268: any other giver whose talk opens a menu, shop or service marks its unstarted quests and never
        // offers them.
        if hides_quests(mode, quest_npcs.contains(&id), row) {
            report.find(
                super::Severity::Warning,
                std::path::Path::new("tables/npc_combat.toml"),
                0,
                None,
                format!(
                    "MAP-551 (Q-2268): quest giver {id} (type {kind}) talks `auto` with a menu, shop or service; its \
                     unstarted quests are marked but not offered"
                ),
            );
        }
        row.insert("talk".into(), mode.into());
        if let Some(guide) = guide {
            let text = format!("ko.quest_talk.{guide}");
            strings.entry(text.clone()).or_default();
            row.insert("quest_text".into(), text.into());
            // MAP-551 (Q-1938): the 1534 client draws the list's portrait from the talk row.
            if let Some(portrait) = dialogue.portrait(guide).filter(|&id| id > 0) {
                if portrait_declared {
                    row.insert(QUEST_PORTRAIT.into(), portrait.into());
                } else {
                    report
                        .tables_waiting
                        .insert("npc_combat.quest_portrait", "MAP-551 (Q-1938)");
                }
            }
        }
        if let Some(id) = titles.get(&id) {
            row.insert(
                "dialogue_title".into(),
                format!("ko.quest_place.{id}.name").into(),
            );
        }
    }
    package.replace(ValidatedAsset::toml(
        "tables/npc_combat.toml",
        AssetKind::Table,
        Role::Server,
        &fields([(
            "row",
            rows.into_iter().map(Value::Table).collect::<Vec<_>>().into(),
        )]),
    )?)?;
    Ok(talk_events.into_values().collect())
}

/// The NPC's talk mode (NQS-002). Q-2268: a quest giver whose own talk is a menu or service lists its quests
/// first, with an event that opens that talk ([`own_talk`]): type 34 (the grand merchant, MAP-551) and NPC 113016
/// while its familiar service is converted (MAP-755, MAP-760). Without a quest they keep opening it directly.
fn talk_mode(id: i64, kind: i32, entry: Option<u32>, quest_talk: bool, familiars: bool) -> &'static str {
    match (kind, entry) {
        (_, Some(_)) => "event",
        _ if id == 113_016 && familiars => {
            if quest_talk {
                "quests"
            } else {
                "auto"
            }
        }
        (34, _) if quest_talk => "quests",
        // MAP-643 (Q-1030): a template given a feature and no menu opens it on talk.
        _ if super::templates::npc_feature(kind).is_some() => "auto",
        (21 | 22 | 24 | 31 | 34 | 53 | 162, _) => "auto",
        (15 | 36 | 41 | 78, _) => "none",
        _ if quest_talk => "quests",
        _ => "none",
    }
}

/// Q-2268 and Q-2269: the authored events (MAP-840) of a quest giver's own talk after its quest list, the next ids
/// after MAP-899's: the grand merchant's talk, its menu, and the Familiar Tamer's service.
const CHANGE_TALK_EVENT: u32 = super::id_change::ELSE_EVENT + 1;
const CHANGE_MENU_EVENT: u32 = CHANGE_TALK_EVENT + 1;
pub(super) const FAMILIAR_SERVICE_EVENT: u32 = CHANGE_MENU_EVENT + 1;
/// The first job change's quest (51o §3.1).
const FIRST_JOB_QUEST: u32 = 406;

/// Q-2268: for a giver that talks `quests` in place of its own menu or service, its `talk_arg` and the events that
/// open that talk, with the row's own `menu` or `service`; the column stays on the row. Q-2269: the grand merchant's
/// talk first offers the class window again to a base class whose first job change is done (an NPC-less offer, at
/// no cost), and otherwise opens his menu.
fn own_talk(id: i64, kind: i32, mode: &str, row: &Fields) -> Option<(u32, Vec<cs_formats::events::Event>)> {
    if mode != "quests" {
        return None;
    }
    if id == 113_016 {
        let service = row.get("service")?.as_integer()?;
        return Some((
            FAMILIAR_SERVICE_EVENT,
            vec![open_talk_event(FAMILIAR_SERVICE_EVENT, "service", service)],
        ));
    }
    if kind != 34 {
        return None;
    }
    let menu = row.get("menu")?.as_integer()?;
    let mut offer = open_talk_event(CHANGE_TALK_EVENT, "class_change", 0);
    offer.conditions = vec![
        fields([
            ("op", "class".into()),
            (
                "in",
                BASE_CLASSES
                    .map(|class| Value::from(i64::from(class)))
                    .to_vec()
                    .into(),
            ),
        ]),
        fields([
            ("op", "quest".into()),
            ("quest", FIRST_JOB_QUEST.into()),
            ("status", vec![Value::from("done")].into()),
        ]),
    ];
    offer.otherwise = Some(CHANGE_MENU_EVENT);
    Some((
        CHANGE_TALK_EVENT,
        vec![offer, open_talk_event(CHANGE_MENU_EVENT, "menu", menu)],
    ))
}

/// Q-2268: whether a quest giver's talk opens its menu, shop or service and so never offers its unstarted quests
/// (`quests.npc_first` `pending` lists them first only when one is ready to hand in).
fn hides_quests(mode: &str, giver: bool, row: &Fields) -> bool {
    mode == "auto"
        && giver
        && ["menu", "shop", "service"]
            .iter()
            .any(|key| row.contains_key(*key))
}

/// An event whose one action opens `window` with `arg` at the talking NPC.
fn open_talk_event(id: u32, window: &str, arg: i64) -> cs_formats::events::Event {
    cs_formats::events::Event {
        id,
        conditions: vec![],
        actions: vec![Fields::from_iter([
            ("op".into(), "open".into()),
            ("window".into(), window.into()),
            ("arg".into(), arg.into()),
        ])],
        otherwise: None,
    }
}

/// MAP-560 (Q-2192, Q-2197): template `id`'s entry event. With `EVENT_TRIGGER`, an NPC type its rows name starts talk
/// from that table (none: talk runs nothing); every other type keeps its type's entry event, when its zones' events
/// hold it (`held`).
fn talk_entry(
    triggers: Option<&super::zones::TalkTriggers>,
    kind: i32,
    id: i64,
    held: impl Fn(u32) -> bool,
) -> Option<u32> {
    match triggers {
        Some(triggers) if triggers.types.contains(&kind) => u32::try_from(id)
            .ok()
            .and_then(|id| triggers.entries.get(&id).copied()),
        _ => entry_event(kind).filter(|&entry| held(entry)),
    }
}

fn entry_event(kind: i32) -> Option<u32> {
    Some(match kind {
        23 => 30001,
        24 => 8030,
        26 => 31001,
        29 => 35201,
        33 => 35001,
        34 | 105 => 21001,
        35 => 15001,
        36 | 71 => 1001,
        37 | 134 | 163 => 1,
        38 | 49 => 20501,
        39 | 137 => 22001,
        43 => 15951,
        45 | 102 => 20701,
        46 | 104 => 20901,
        47 | 103 => 20801,
        48 | 101 => 20601,
        72 => 2001,
        73..=76 => [11001, 12001, 13001, 14001][usize::try_from(kind - 73).ok()?],
        77 => 7001,
        100 => 4001,
        106 | 109 => 31101,
        107 => 31131,
        108 => 31161,
        110 => 31171,
        111..=117 => 15801 + u32::try_from(kind - 111).ok()? * 20,
        118 => 35480,
        123 => 35541,
        124 => 35560,
        125 => 35553,
        126 => 35563,
        127 => 35594,
        128 => 35615,
        129 => 20,
        130 => 50,
        131 => 36,
        132 => 35550,
        133 => 35624,
        135 => 32000,
        136 => 35640,
        138 => 35650,
        140 => 35662,
        141 => 1100,
        142 => 17000,
        143 => 17550,
        144 => 17590,
        145 => 17600,
        146 => 17630,
        147 => 17100,
        148 => 17570,
        149 => 17520,
        150 => 17681,
        151 => 15310,
        152 => 2901,
        153 => 35212,
        155 => 14000,
        156 => 14130,
        157 => 14064,
        158 => 14070,
        159 => 14200,
        160 => 14220,
        161 => 14240,
        _ => return None,
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    fn row(size: usize, cells: &[(usize, i32)]) -> Vec<Cell> {
        let mut row: Vec<_> = (0..size).map(|_| Cell::I32(0)).collect();
        for &(column, value) in cells {
            row[column - 1] = Cell::I32(value);
        }
        row
    }

    /// MAP-540: every dropped `Quest_Helper` row is reported with its reason (an invalid state; quest 407, which
    /// reuses quest 406's job-change exchange), and the report counts the converted quests, their steps
    /// (variants) and the helper rows each came from. The run order (after MAP-250 and MAP-136, before cs-pack's
    /// reference check) is the pipeline's. A synthetic `Quest_Helper` table through the stock reader and the quest
    /// writer.
    #[test]
    fn map_540_dropped_rows_reported_and_quests_counted() {
        use crate::test_support::{Client, tbl};

        // Helper rows (51o §2, 18 columns): 1 helper id, 10 quest, 11 state.
        let helper = |id: u32, quest: i32, state: i32| {
            let mut row = row(18, &[(10, quest), (11, state)]);
            row[0] = Cell::U32(id);
            row
        };
        let columns: Vec<_> = std::iter::once(ko_formats::tbl::Column::U32)
            .chain([ko_formats::tbl::Column::I32; 17])
            .collect();
        let client = Client::new();
        client.file(
            "data/Quest_Helper_us.tbl",
            tbl(
                &columns,
                &[
                    helper(30, 300, 4),
                    helper(31, 300, 1),
                    helper(32, 301, 7),
                    helper(33, 407, 4),
                ],
            ),
        );
        let data = super::super::ServerData::new(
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
            super::super::NpcHostility::Literal,
        );
        let mut report = data.report();
        let mut package = Package::default();
        write(
            &client.index(),
            &data,
            &events::Dialogue::default(),
            &mut BTreeMap::new(),
            &mut package,
            &mut report,
            &BTreeMap::new(),
        )
        .unwrap();
        assert_eq!(report.quest_helper_rows, BTreeMap::from([(300, vec![30, 31])]));
        assert_eq!(report.quest_variants.keys().copied().collect::<Vec<_>>(), [300]);
        let quests = crate::profile::skill_tables::package_rows(&package, "quests").unwrap();
        // Quest 300 and the converter's own hidden quest 50 (KOP-216, Q-1720).
        assert_eq!(
            quests
                .iter()
                .filter_map(|quest| quest["id"].as_integer())
                .collect::<Vec<_>>(),
            [50, 300]
        );
        assert_eq!(
            crate::profile::skill_tables::package_rows(&package, "quest_steps")
                .unwrap()
                .len(),
            report.quest_variants[&300]
        );
        let reasons: Vec<_> = serde_json::to_value(&report).unwrap()["findings"]
            .as_array()
            .unwrap()
            .iter()
            .map(|finding| finding["reason"].as_str().unwrap().to_owned())
            .collect();
        for reason in [
            "MAP-545 helper 32 has invalid quest or state",
            "MAP-547 (Q-1509): quest 407 reuses quest 406's job-change exchange and is not converted",
        ] {
            assert!(
                reasons.iter().any(|found| found == reason),
                "{reason}: {reasons:?}"
            );
        }
    }

    fn sources() -> Sources {
        Sources {
            giver_fields: GiverFields::default(),
            helper_places: BTreeMap::new(),
            random_rewards: RandomRewards::Pick,
            exchanges: Rows::new(),
            kills: Rows::new(),
            guides: Rows::new(),
            locations: Rows::new(),
            item_sources: Rows::new(),
        }
    }

    /// NQS-001's column name (Q-1938), spelled out so the tests check the writer's constant.
    const COLUMN: &str = "quest_portrait";

    /// MAP-551's five quest-list templates (stock ids) and their talk rows.
    const LIST_TALKS: [(i32, i64); 5] = [
        (16085, 4131),
        (16047, 4031),
        (14301, 242),
        (13013, 167),
        (16079, 193),
    ];

    /// `bind_npcs` over the five quest-list templates, NPC 42 (a quest giver) and NPC 43 (neither), all of stock type
    /// 0, with the client files `client` holds: the written `npc_combat` rows, the strings and the report.
    fn bind_list_npcs(
        client: &crate::test_support::Client,
        portrait_declared: bool,
    ) -> (Vec<Fields>, BTreeMap<String, String>, ServerReport) {
        let givers = LIST_TALKS
            .iter()
            .map(|&(id, _)| id)
            .chain([42])
            .collect::<Vec<_>>();
        bind_with_givers(client, portrait_declared, &givers, false)
    }

    /// As [`bind_list_npcs`], with quest 7 given by the templates of `givers`; with `quest_set`, the client's index has
    /// its quest set settled, the client itself its quest source, as a later base's has (CONV-076).
    fn bind_with_givers(
        client: &crate::test_support::Client,
        portrait_declared: bool,
        givers: &[i32],
        quest_set: bool,
    ) -> (Vec<Fields>, BTreeMap<String, String>, ServerReport) {
        use crate::asset::ValidatedAsset;
        use cs_pack_core::AssetKind;
        use ko_formats::server_export::{self, Column, ServerExport, Storage};

        let stock: Vec<i32> = LIST_TALKS.iter().map(|&(id, _)| id).chain([42, 43]).collect();
        let column = |name: &'static str| Column {
            name: name.into(),
            storage: Storage::Int32,
            default: None,
        };
        let npcs = server_export::Table {
            file: "K_NPC.csv".into(),
            columns: vec![column("sSid"), column("byType")],
            rows: stock
                .iter()
                .enumerate()
                .map(|(index, &id)| server_export::Row {
                    line: index + 2,
                    cells: vec![server_export::Cell::Integer(id), server_export::Cell::Integer(0)],
                })
                .collect(),
            input_rows: stock.len(),
            identical_duplicates: 0,
            distinct_keys: stock.len(),
            magic_type3_shifted: false,
            dropped_rows: Vec::new(),
            rejected_rows: Vec::new(),
        };
        let data = super::super::ServerData::new(
            Default::default(),
            ServerExport {
                manifest: Default::default(),
                tables: BTreeMap::from([("K_NPC", npcs)]),
                maps: Vec::new(),
                quests: Vec::new(),
                unknown_files: Vec::new(),
                accepted_not_read: Default::default(),
                backup: None,
                findings: Vec::new(),
            },
            super::super::NpcHostility::Literal,
        );
        let zones = super::super::zones::ZonesOutput {
            global_events: Vec::new(),
            assets: Vec::new(),
            strings: BTreeMap::new(),
            warp_texts: Vec::new(),
            zone_servers: BTreeMap::new(),
            frontier_zone: None,
            home_areas: BTreeMap::new(),
            keeper_objectives: Vec::new(),
            double_point_tiles: Vec::new(),
            object_npc_templates: Default::default(),
            talk_triggers: None,
            stage_heights: Vec::new(),
            island: Default::default(),
            siege: Default::default(),
            contest_heights: Vec::new(),
            report: Default::default(),
        };
        let table = |name: &str, rows: Vec<Fields>| {
            ValidatedAsset::toml(
                &format!("tables/{name}.toml"),
                AssetKind::Table,
                Role::Server,
                &fields([(
                    "row",
                    rows.into_iter().map(Value::Table).collect::<Vec<_>>().into(),
                )]),
            )
            .unwrap()
        };
        let mut package = Package::default();
        package
            .add(vec![
                table(
                    "npc_combat",
                    stock
                        .iter()
                        .map(|&id| fields([("id", (i64::from(id) + 100_000).into())]))
                        .collect(),
                ),
                table(
                    "quests",
                    vec![fields([
                        ("id", 7.into()),
                        (
                            "giver",
                            givers
                                .iter()
                                .map(|&id| {
                                    Value::Table(fields([("template", (i64::from(id) + 100_000).into())]))
                                })
                                .collect::<Vec<_>>()
                                .into(),
                        ),
                    ])],
                ),
            ])
            .unwrap();
        let mut index = client.index();
        if quest_set {
            index.set_quests(Some(&client.index()));
        }
        let dialogue = events::Dialogue::load(&index).unwrap();
        let mut strings = BTreeMap::new();
        let mut report = data.report();
        bind_npcs(
            &data,
            &index,
            &zones,
            &dialogue,
            portrait_declared,
            &mut strings,
            &mut report,
            &mut package,
        )
        .unwrap();
        let rows = crate::profile::skill_tables::package_rows(&package, "npc_combat").unwrap();
        (rows, strings, report)
    }

    fn combat_row(rows: &[Fields], stock: i64) -> &Fields {
        rows.iter()
            .find(|row| row["id"].as_integer() == Some(stock + 100_000))
            .unwrap()
    }

    /// Synthetic `Quest_Talk` rows `(id, portrait, sound)` (51g §2.23: u32, text, u32, u32) in the stock table
    /// format.
    fn quest_talk(client: &crate::test_support::Client, talks: &[(i64, u32, u32)]) {
        use ko_formats::tbl::Column;

        let rows: Vec<_> = talks
            .iter()
            .map(|&(id, portrait, sound)| {
                vec![
                    Cell::U32(u32::try_from(id).unwrap()),
                    Cell::String(format!("Synthetic talk {id}").into_bytes()),
                    Cell::U32(portrait),
                    Cell::U32(sound),
                ]
            })
            .collect();
        client.file(
            "data/Quest_Talk_us.tbl",
            crate::test_support::tbl(&[Column::U32, Column::String, Column::U32, Column::U32], &rows),
        );
    }

    /// The five list talks with portraits 901 to 905 and sounds 951 to 955, and talk row 42 (NPC 42's id, not a
    /// talk of the list) with portrait 942.
    fn list_talks(client: &crate::test_support::Client) -> BTreeMap<i64, i64> {
        let mut talks: Vec<_> = LIST_TALKS
            .iter()
            .zip(1_u32..)
            .map(|(&(_, talk), n)| (talk, 900 + n, 950 + n))
            .collect();
        talks.push((42, 942, 0));
        quest_talk(client, &talks);
        LIST_TALKS
            .iter()
            .zip(1_i64..)
            .map(|(&(npc, _), n)| (i64::from(npc), 900 + n))
            .collect()
    }

    /// CONV-076 (Q-2357): a package with no quests, from a client whose helper table has rows and a server whose events
    /// name quests other than the converter's own quest 50, says so and why; one with a quest, or a client or server
    /// with none, does not.
    #[test]
    fn conv_076_a_package_without_quests_says_so() {
        use crate::asset::ValidatedAsset;
        use cs_pack_core::AssetKind;
        let client = crate::test_support::Client::new();
        client.file(
            QUEST_HELPER,
            crate::test_support::tbl(
                &[ko_formats::tbl::Column::U32, ko_formats::tbl::Column::U32],
                &[vec![Cell::U32(1), Cell::U32(408)]],
            ),
        );
        let index = client.index();
        let package = |rows: Vec<Fields>| {
            let mut package = Package::default();
            package
                .add(vec![
                    ValidatedAsset::toml(
                        "tables/quests.toml",
                        AssetKind::Table,
                        Role::Server,
                        &fields([(
                            "row",
                            rows.into_iter().map(Value::Table).collect::<Vec<_>>().into(),
                        )]),
                    )
                    .unwrap(),
                ])
                .unwrap();
            package
        };
        let named = BTreeSet::from([50, 408]);
        let none = package(vec![own_beginner_quest()]);
        let why = none_converted(&index, &none, &named).unwrap().unwrap();
        assert!(why.starts_with("the server's events name 1 quests"), "{why}");
        assert!(why.contains("MAP-540"), "{why}");
        assert_eq!(
            none_converted(&index, &none, &BTreeSet::from([50])).unwrap(),
            None
        );
        let some = package(vec![own_beginner_quest(), fields([("id", 408.into())])]);
        assert_eq!(none_converted(&index, &some, &named).unwrap(), None);
        let empty = crate::test_support::Client::new().index();
        assert_eq!(none_converted(&empty, &none, &named).unwrap(), None);
    }

    /// CONV-076 (Q-2357): over a later base, a template given a quest guide by number gets it, and `talk = "quests"`,
    /// only when one of its quests was converted; without one it talks as any other template of its type. An earlier
    /// client's templates keep their guides.
    #[test]
    fn conv_076_a_fixed_guide_needs_a_converted_quest() {
        let client = crate::test_support::Client::new();
        list_talks(&client);
        let (rows, _, _) = bind_with_givers(&client, false, &[42], false);
        for (id, talk) in LIST_TALKS {
            let text = format!("ko.quest_talk.{talk}");
            assert_eq!(
                combat_row(&rows, id.into())["quest_text"].as_str(),
                Some(text.as_str()),
                "{id}"
            );
        }
        let (rows, strings, _) = bind_with_givers(&client, false, &[42], true);
        for (id, talk) in LIST_TALKS {
            let row = combat_row(&rows, id.into());
            assert_eq!(row["talk"].as_str(), Some("none"), "{id}");
            assert!(row.get("quest_text").is_none(), "{id}");
            assert!(!strings.contains_key(&format!("ko.quest_talk.{talk}")), "{talk}");
        }
        assert_eq!(combat_row(&rows, 42)["talk"].as_str(), Some("quests"));
    }

    /// KOP-183 and MAP-551 (Q-1549): each of the five templates with a talk text gets it as its `quest_text`
    /// (NQS-005); another quest NPC lists its quests with no `quest_text`, so the engine falls back to
    /// `quests.npc_text`, which the converter leaves at the built-in default.
    #[test]
    fn kop_183_map_551_talk_text_is_the_templates_quest_text_q_1549() {
        let client = crate::test_support::Client::new();
        let (rows, strings, _) = bind_list_npcs(&client, false);
        let row = |id: i64| combat_row(&rows, id);
        for (id, talk) in LIST_TALKS {
            let text = format!("ko.quest_talk.{talk}");
            assert_eq!(row(id.into())["talk"].as_str(), Some("quests"), "{id}");
            assert_eq!(row(id.into())["quest_text"].as_str(), Some(text.as_str()), "{id}");
            assert!(strings.contains_key(&text), "{text}");
        }
        assert_eq!(row(42)["talk"].as_str(), Some("quests"));
        assert!(row(42).get("quest_text").is_none());
        assert_eq!(row(43)["talk"].as_str(), Some("none"));
        assert!(row(43).get("quest_text").is_none());
        assert_eq!(strings.len(), LIST_TALKS.len());
        // `quests.npc_text` stays the built-in default: the profile does not write it.
        let values: Fields = toml::from_str(include_str!("quests_party.toml")).unwrap();
        assert!(values["quests"].get("npc_text").is_none());
    }

    /// MAP-551 (Q-1938, MAP-544): with the column declared, each of the five quest-list templates gets
    /// `quest_portrait` = column 3 of its talk row, read from a synthetic `Quest_Talk` table through the stock reader;
    /// no other template gets one, and nothing waits. A talk row whose column 3 is 0, or a missing talk row, gives
    /// none (the column's default 0). Not declared (the pinned engine), no row gets the column and the report lists
    /// `npc_combat.quest_portrait` as waiting, while the rest of the binding is unchanged; without any portrait to
    /// hold, nothing waits.
    /// MAP-560 (Q-2197): with `EVENT_TRIGGER`, only the NPC types its rows name start talk from it (a template of
    /// such a type with no row runs nothing); every other type keeps its type's entry event, as with no table.
    #[test]
    fn map_560_q_2197_the_trigger_table_starts_only_the_types_it_names() {
        let triggers = super::super::zones::TalkTriggers {
            types: BTreeSet::from([28]),
            entries: BTreeMap::from([(107_001, 40_001)]),
        };
        let held = |_| true;
        assert_eq!(talk_entry(Some(&triggers), 28, 107_001, held), Some(40_001));
        assert_eq!(talk_entry(Some(&triggers), 28, 107_002, held), None);
        assert_eq!(talk_entry(Some(&triggers), 141, 107_003, held), Some(1100));
        assert_eq!(talk_entry(None, 141, 107_003, held), Some(1100));
        assert_eq!(talk_entry(Some(&triggers), 141, 107_003, |_| false), None);
    }

    /// MAP-545 (Q-2200): with `list_order` declared, each state-4 row is its own giver entry with its key; a quest
    /// past eight entries merges same-template entries, a template at a time, into the first (the union of filters,
    /// the lowest key). Without it, a template's rows merge as before.
    #[test]
    fn map_545_q_2200_giver_entries_keep_their_row_keys() {
        let entry = |template: u32, key: i64, classes: Vec<i64>, nations: Vec<i64>| Giver {
            template,
            key,
            classes,
            nations,
            text: (key % 2 == 0).then(|| Value::from(format!("ko.quest_talk.{key}"))),
            place: None,
            own: Own::default(),
        };
        let both = GiverFields {
            list_order: true,
            text: true,
            ..GiverFields::default()
        };
        let none = GiverFields::default();
        let rows = vec![
            entry(114_301, 10_248, vec![101, 201], vec![]),
            entry(114_301, 10_265, vec![102, 202], vec![]),
            entry(114_302, 10_266, vec![], vec![1]),
        ];
        let field = |giver: &Value, key: &str| giver.get(key).cloned();
        let per_row = givers(rows.clone(), both);
        assert_eq!(per_row.len(), 3);
        assert_eq!(
            per_row
                .iter()
                .map(|giver| field(giver, "list_order"))
                .collect::<Vec<_>>(),
            [Some(10_248.into()), Some(10_265.into()), Some(10_266.into())]
        );
        let merged = givers(rows, none);
        assert_eq!(merged.len(), 2);
        assert_eq!(
            field(&merged[0], "classes"),
            Some(vec![101, 102, 201, 202].into())
        );
        assert_eq!(field(&merged[0], "list_order"), None);
        // MAP-545 (Q-2201): each entry's row talk; none where the row's talk is 0.
        assert_eq!(
            per_row
                .iter()
                .map(|giver| field(giver, "text"))
                .collect::<Vec<_>>(),
            [
                Some("ko.quest_talk.10248".into()),
                None,
                Some("ko.quest_talk.10266".into())
            ]
        );
        assert_eq!(field(&merged[0], "text"), None);
        // Ten entries, eight of one template: that template merges, the other two stay apart.
        let mut many: Vec<Giver> = (0..8)
            .map(|n| entry(114_301, 100 + n, vec![101 + n], vec![]))
            .collect();
        many.push(entry(114_302, 50, vec![], vec![1]));
        many.push(entry(114_303, 60, vec![], vec![2]));
        let fitted = givers(many, both);
        assert_eq!(fitted.len(), 3);
        assert_eq!(field(&fitted[0], "list_order"), Some(100.into()));
        assert_eq!(field(&fitted[0], "text"), Some("ko.quest_talk.100".into()));
        assert_eq!(
            field(&fitted[0], "classes"),
            Some(vec![101, 102, 103, 104, 105, 106, 107, 108].into())
        );
        assert_eq!(field(&fitted[1], "list_order"), Some(50.into()));
    }

    #[test]
    fn map_551_quest_list_portraits_q_1938() {
        let client = crate::test_support::Client::new();
        let portraits = list_talks(&client);
        let (rows, _, report) = bind_list_npcs(&client, true);
        for (&npc, &portrait) in &portraits {
            assert_eq!(
                combat_row(&rows, npc)[COLUMN].as_integer(),
                Some(portrait),
                "{npc}"
            );
        }
        for npc in [42, 43] {
            assert!(combat_row(&rows, npc).get(COLUMN).is_none(), "{npc}");
        }
        assert!(report.tables_waiting.is_empty(), "{:?}", report.tables_waiting);

        // Held: the same rows without the column, and the column waiting.
        let (held, _, report) = bind_list_npcs(&client, false);
        assert!(held.iter().all(|row| row.get(COLUMN).is_none()));
        assert_eq!(
            report.tables_waiting,
            BTreeMap::from([("npc_combat.quest_portrait", "MAP-551 (Q-1938)")])
        );
        let mut without = rows.clone();
        for row in &mut without {
            row.remove(COLUMN);
        }
        assert_eq!(held, without);

        // Talk 4131 without a portrait, talk 4031 missing: no portrait for NPCs 16085 and 16047.
        let client = crate::test_support::Client::new();
        quest_talk(
            &client,
            &[(4131, 0, 951), (242, 903, 0), (167, 904, 0), (193, 905, 0)],
        );
        let (rows, _, _) = bind_list_npcs(&client, true);
        for (npc, portrait) in [
            (16085, None),
            (16047, None),
            (14301, Some(903)),
            (13013, Some(904)),
        ] {
            assert_eq!(
                combat_row(&rows, npc).get(COLUMN).and_then(Value::as_integer),
                portrait,
                "{npc}"
            );
        }

        // No talk table: nothing to hold, so nothing waits.
        let (rows, _, report) = bind_list_npcs(&crate::test_support::Client::new(), false);
        assert!(rows.iter().all(|row| row.get(COLUMN).is_none()));
        assert!(report.tables_waiting.is_empty(), "{:?}", report.tables_waiting);
    }

    /// MAP-551 (Q-1938): the gate says what the pinned table compiler says: a `npc_combat` row with `quest_portrait`
    /// compiles through the pinned engine's schema exactly when the gate reports the column declared, while the same
    /// row without it compiles either way.
    #[test]
    fn map_551_gate_agrees_with_the_pinned_compiler_q_1938() {
        use cs_formats::table::{self, NoResolver, SourceOptions};

        let tables = cs_profile::engine::engine_tables().unwrap();
        let schema = tables.get("npc_combat").unwrap();
        let compiles = |source: &str| {
            table::compile_with_schema(
                schema,
                "tables/npc_combat.toml",
                source.as_bytes(),
                &NoResolver,
                &SourceOptions::default(),
            )
            .is_ok()
        };
        // The same row without the column compiles, so only the column decides.
        assert!(compiles("[[row]]\nid = 116085\n"));
        assert_eq!(
            compiles(&format!("[[row]]\nid = 116085\n{COLUMN} = 901\n")),
            quest_portrait_declared(&tables)
        );
    }

    /// MAP-551 (Q-1938, NQS-001): the pinned engine's `npc_combat` declares `quest_portrait` as a u32 defaulting to 0,
    /// the gate says so, and the bound rows compile through that schema with each list template's portrait and 0 for
    /// the others. Expected to fail at the pinned engine, which declares no such column, until the engine release that
    /// declares it.
    #[test]
    fn map_551_quest_portrait_compiles_through_the_pinned_schema_q_1938() {
        use cs_formats::table::{self, NoResolver, SourceOptions};

        let tables = cs_profile::engine::engine_tables().unwrap();
        assert!(quest_portrait_declared(&tables));
        let schema = tables.get("npc_combat").unwrap();
        let client = crate::test_support::Client::new();
        let portraits = list_talks(&client);
        let (rows, _, _) = bind_list_npcs(&client, quest_portrait_declared(&tables));
        let source = toml::to_string(&fields([(
            "row",
            rows.into_iter().map(Value::Table).collect::<Vec<_>>().into(),
        )]))
        .unwrap();
        let compiled = table::compile_with_schema(
            schema,
            "tables/npc_combat.toml",
            source.as_bytes(),
            &NoResolver,
            &SourceOptions::default(),
        )
        .unwrap();
        let table = table::Table::from_bytes_expecting(&compiled.bytes, schema).unwrap();
        for npc in portraits.keys().copied().chain([42, 43]) {
            let row = table.get(u32::try_from(npc + 100_000).unwrap()).unwrap();
            let expected = portraits.get(&npc).copied().unwrap_or(0);
            assert_eq!(
                row.get(COLUMN),
                Some(table::Value::UInt(u64::try_from(expected).unwrap())),
                "{npc}"
            );
        }
    }

    // TST-044 (Q-1140): KOP-183's quest 500 is set `done` by its start event in the global event set.
    #[test]
    fn kop_183_intro_quest_completes_at_its_start() {
        let mut package = Package::default();
        assert!(intro_script(&[fields([("id", 7.into())])]).is_empty());
        let scripts = intro_script(&[fields([("id", 500.into())])]);
        add_events(&mut package, vec![intro_event()]).unwrap();
        assert_eq!(scripts.len(), 1);
        assert_eq!(scripts[0]["quest"].as_integer(), Some(500));
        assert_eq!(scripts[0]["start_event"].as_integer(), Some(4_000_000_001));
        let global = package
            .asset(&cs_formats::events::GLOBAL_ID.parse().unwrap())
            .unwrap();
        let set = cs_formats::events::EventSet::from_slice(&global.bytes).unwrap();
        let event = set
            .events
            .iter()
            .find(|event| event.id == INTRO_START_EVENT)
            .unwrap();
        assert_eq!(event.actions[0]["op"].as_str(), Some("quest_set"));
        assert_eq!(event.actions[0]["status"].as_str(), Some("done"));
        assert_eq!(event.actions[0]["step"].as_integer(), Some(1));
        // A second run keeps one copy of the event.
        add_events(&mut package, vec![intro_event()]).unwrap();
        let global = package
            .asset(&cs_formats::events::GLOBAL_ID.parse().unwrap())
            .unwrap();
        let set = cs_formats::events::EventSet::from_slice(&global.bytes).unwrap();
        assert_eq!(set.events.len(), 1);
    }

    /// KOP-216 (51k §3.11 (2), NQS-026, Q-1667, Q-1714): the graduation event through the real event format: with
    /// quest 50 `active` and level 30 or higher, quest 50 becomes `done`, the player gets 500,000 coins, the profile
    /// event `graduation` plays on the player and the text-6102 OK box shows, in that order. It follows the
    /// job-change events' ids and passes the event-set validation.
    #[test]
    fn kop_216_graduation_event_q_1667() {
        assert_eq!(GRADUATION_EVENT, 4_000_000_018);
        assert!(
            job_change_events()
                .iter()
                .all(|event| event.id < GRADUATION_EVENT)
        );
        let written = |effect: bool| {
            let mut package = Package::default();
            add_events(&mut package, vec![graduation_event_with(effect)]).unwrap();
            let global = package
                .asset(&cs_formats::events::GLOBAL_ID.parse().unwrap())
                .unwrap();
            cs_formats::events::validate(&global.bytes).unwrap();
            let set = cs_formats::events::EventSet::from_slice(&global.bytes).unwrap();
            let [event] = set.events.as_slice() else {
                panic!("one event: {:?}", set.events)
            };
            assert_eq!(event.id, GRADUATION_EVENT);
            assert_eq!(event.otherwise, None);
            event.clone()
        };
        let expected: Fields = toml::from_str(
            r#"
            when = [{ op = "quest", quest = 50, status = ["active"] }, { op = "level", min = 30 }]
            do = [
                { op = "quest_set", quest = 50, status = "done", step = 1 },
                { op = "give_money", amount = 500000 },
                { op = "effect", event = "graduation", on = "self" },
                { op = "notice", kind = "box", text = "ko.text.6102", to = "self" },
            ]
            "#,
        )
        .unwrap();
        // Q-1714: with the effect, the actions are KOP-216's: set done, coins, effect, box.
        let event = written(true);
        assert_eq!(Value::from(event.conditions.clone()), expected["when"]);
        assert_eq!(Value::from(event.actions.clone()), expected["do"]);
        // Without it (an engine that does not load profile events), the same actions less the effect.
        let mut without = expected["do"].as_array().unwrap().clone();
        without.remove(2);
        let event = written(false);
        assert_eq!(Value::from(event.conditions.clone()), expected["when"]);
        assert_eq!(Value::from(event.actions.clone()), Value::Array(without));
        // A conversion writes the effect, with the profile's `graduation` binding (Q-1718).
        assert_eq!(Value::from(graduation_event().actions), expected["do"]);
    }

    /// KOP-216 (NQS-070, NQS-026, Q-1667, Q-1720): the beginner-helper values loaded through the pinned engine's
    /// profile loader, whose build check refuses a state bit used twice: `entities.quest_state_bits` holds bit 16
    /// while quest 50 is `active`, and `events.on_level` and `events.on_login` name the graduation and login events
    /// only when the global set has them.
    #[test]
    fn kop_216_quest_state_bit_on_level_and_on_login_q_1667_q_1720() {
        let schema = cs_profile::engine::profile_schema().unwrap();
        let load = |package: &Package, extra: Option<Fields>| {
            let mut values: Fields = toml::from_str(include_str!("quests_party.toml")).unwrap();
            beginner_values(&mut values, package).unwrap();
            let mut keys = vec!["entities.quest_state_bits", "events.on_level", "events.on_login"];
            if let Some(extra) = extra {
                values["entities"]["quest_state_bits"]
                    .as_array_mut()
                    .unwrap()
                    .push(Value::Table(extra));
            }
            let mut files = BTreeMap::new();
            let mut groups = BTreeSet::new();
            for (name, value) in crate::server::values::leaves(&schema, values) {
                if keys.contains(&name.as_str()) {
                    keys.retain(|key| *key != name);
                    groups.insert(crate::server::values::place(&schema, &mut files, &name, value).unwrap());
                }
            }
            assert!(keys.is_empty(), "{keys:?} not written");
            let manifest = format!(
                "name = 'fixture'\nversion = '1.0.0'\nprofile_api = '{}'\n[parts]\nvalues = [{}]",
                cs_profile::PROFILE_API,
                groups
                    .iter()
                    .map(|group| format!("'{group}'"))
                    .collect::<Vec<_>>()
                    .join(", ")
            );
            let mut source = cs_profile::MemorySource::new()
                .with_deferred_references()
                .with(cs_profile::MANIFEST_ID, manifest.into_bytes());
            for (file, table) in files {
                source.insert(&file, toml::to_string(&table).unwrap().into_bytes());
            }
            cs_profile::Profile::load(&source, &schema, &cs_profile::engine::engine_tables().unwrap())
        };
        assert_eq!(
            schema.entry("entities.quest_state_bits").unwrap().file(),
            cs_profile::engine::entities::FILE
        );
        let mut package = Package::default();
        package
            .add(vec![
                crate::asset::ValidatedAsset::toml(
                    cs_profile::engine::entities::FILE,
                    cs_pack_core::AssetKind::Profile,
                    Role::Client,
                    &Fields::new(),
                )
                .unwrap(),
            ])
            .unwrap();
        let profile = load(&package, None).unwrap();
        crate::profile::assert_values(
            &profile,
            r#"
            "entities.quest_state_bits" = [{ bit = 16, quest = 50, status = "active" }]
            "events.on_level" = 0
            "events.on_login" = 0
            "#,
        );
        add_events(&mut package, vec![graduation_event()]).unwrap();
        let profile = load(&package, None).unwrap();
        crate::profile::assert_values(
            &profile,
            r#"
            "entities.quest_state_bits" = [{ bit = 16, quest = 50, status = "active" }]
            "events.on_level" = 4000000018
            "events.on_login" = 0
            "#,
        );
        add_events(&mut package, vec![beginner_login_event()]).unwrap();
        let profile = load(&package, None).unwrap();
        crate::profile::assert_values(
            &profile,
            r#"
            "entities.quest_state_bits" = [{ bit = 16, quest = 50, status = "active" }]
            "events.on_level" = 4000000018
            "events.on_login" = 4000000019
            "#,
        );
        // The same loader refuses a second row on bit 16, so the check is live for the written row.
        let twice = fields([
            ("bit", 16.into()),
            ("quest", 51.into()),
            ("status", "done".into()),
        ]);
        let error = load(&package, Some(twice)).unwrap_err();
        assert!(format!("{error:?}").contains("bit 16 twice"), "{error:?}");
    }

    /// KOP-216 (NQS-021, NQS-022, NQS-026, Q-1720): the login event through the real event format: for a character
    /// below level 30 whose record 50 is `none` (no record), quest 50 becomes `active` at step 1. It takes the
    /// authored id after the graduation event and passes the event-set validation beside it.
    #[test]
    fn kop_216_login_event_sets_quest_50_active_q_1720() {
        assert_eq!(BEGINNER_LOGIN_EVENT, 4_000_000_019);
        let mut package = Package::default();
        add_events(&mut package, vec![graduation_event(), beginner_login_event()]).unwrap();
        let global = package
            .asset(&cs_formats::events::GLOBAL_ID.parse().unwrap())
            .unwrap();
        cs_formats::events::validate(&global.bytes).unwrap();
        let set = cs_formats::events::EventSet::from_slice(&global.bytes).unwrap();
        assert_eq!(
            set.events.iter().map(|event| event.id).collect::<Vec<_>>(),
            [GRADUATION_EVENT, BEGINNER_LOGIN_EVENT]
        );
        let event = &set.events[1];
        let expected: Fields = toml::from_str(
            r#"
            when = [{ op = "level", max = 29 }, { op = "quest", quest = 50, status = ["none"] }]
            do = [{ op = "quest_set", quest = 50, status = "active", step = 1 }]
            "#,
        )
        .unwrap();
        assert_eq!(Value::from(event.conditions.clone()), expected["when"]);
        assert_eq!(Value::from(event.actions.clone()), expected["do"]);
        assert_eq!(event.otherwise, None);
    }

    /// KOP-216 (NQS-040, Q-1720): without a quest 50 among the converted quests, the quest writer adds its own hidden
    /// quest 50 (id, the empty `ko.quest.untitled` title and `list = "hidden"`, nothing else), which the pinned
    /// engine's `quests` schema compiles; with one, it keeps the converted quest 50 and adds no second row. Either
    /// way it returns the graduation and login events. A synthetic `Quest_Helper` table through the stock reader.
    #[test]
    fn kop_216_hidden_quest_50_only_without_a_converted_one_q_1720() {
        use crate::test_support::{Client, tbl};
        use cs_formats::table::{self, NoResolver, SourceOptions};

        // Helper rows (51o §2, 18 columns): 1 helper id, 3 level, 10 quest, 11 state.
        let helper = |id: u32, quest: i32, state: i32| {
            let mut row = row(18, &[(3, 1), (10, quest), (11, state)]);
            row[0] = Cell::U32(id);
            row
        };
        let columns: Vec<_> = std::iter::once(ko_formats::tbl::Column::U32)
            .chain([ko_formats::tbl::Column::I32; 17])
            .collect();
        let written = |quests: &[i32]| {
            let client = Client::new();
            let rows: Vec<_> = quests
                .iter()
                .zip(0_u32..)
                .flat_map(|(&quest, index)| [helper(10 * index, quest, 4), helper(10 * index + 1, quest, 1)])
                .collect();
            client.file("data/Quest_Helper_us.tbl", tbl(&columns, &rows));
            let data = super::super::ServerData::new(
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
                super::super::NpcHostility::Literal,
            );
            let mut report = data.report();
            let mut package = Package::default();
            let mut strings = BTreeMap::new();
            let events = write(
                &client.index(),
                &data,
                &events::Dialogue::default(),
                &mut strings,
                &mut package,
                &mut report,
                &BTreeMap::new(),
            )
            .unwrap();
            let source = package.asset(&"tables/quests.toml".parse().unwrap()).unwrap();
            let tables = cs_profile::engine::engine_tables().unwrap();
            let schema = tables.get("quests").unwrap();
            let compiled = table::compile_with_schema(
                schema,
                source.id.as_str(),
                &source.bytes,
                &NoResolver,
                &SourceOptions::default(),
            )
            .unwrap();
            let table = table::Table::from_bytes_expecting(&compiled.bytes, schema).unwrap();
            let quest = table.get(BEGINNER_QUEST).unwrap();
            let list = match quest.get("list") {
                Some(table::Value::Enum { name, .. }) => Some(name.to_owned()),
                _ => None,
            };
            let rows = crate::profile::skill_tables::package_rows(&package, "quests").unwrap();
            let ids: Vec<_> = events.iter().map(|event| event.id).collect();
            (rows, list, strings, ids)
        };

        let (rows, list, strings, events) = written(&[300]);
        assert_eq!(
            rows.iter()
                .filter_map(|row| row["id"].as_integer())
                .collect::<Vec<_>>(),
            [50, 300]
        );
        let expected: Fields = toml::from_str(
            r#"id = 50
title = "ko.quest.untitled"
list = "hidden""#,
        )
        .unwrap();
        assert_eq!(rows[0], expected);
        assert_eq!(list.as_deref(), Some("hidden"));
        assert_eq!(strings.get(UNTITLED).map(String::as_str), Some(""));
        assert_eq!(events, [GRADUATION_EVENT, BEGINNER_LOGIN_EVENT]);

        let (rows, list, _, events) = written(&[50, 300]);
        assert_eq!(
            rows.iter()
                .filter_map(|row| row["id"].as_integer())
                .collect::<Vec<_>>(),
            [50, 300]
        );
        // The fixture's quest 50 has no guide row, so it is out of the guide (Q-2546).
        assert_eq!(list.as_deref(), Some("no_guide"));
        assert!(rows[0].get("level_min").is_some(), "{:?}", rows[0]);
        assert_eq!(events, [GRADUATION_EVENT, BEGINNER_LOGIN_EVENT]);
    }

    // TST-044 (Q-1498): MAP-547's job change: one event per class chained by `else`, base classes opening the class
    // window and first specialties becoming their master class; the events pass the event-set validation.
    #[test]
    fn map_547_job_change_events_q_1498() {
        let events = job_change_events();
        assert_eq!(events.len(), 16);
        assert_eq!(events[0].id, JOB_CHANGE_EVENT);
        assert_eq!(events[0].conditions[0]["op"].as_str(), Some("class"));
        assert_eq!(events[0].conditions[0]["in"], vec![101].into());
        assert_eq!(events[0].actions[0]["op"].as_str(), Some("open"));
        assert_eq!(events[0].actions[0]["window"].as_str(), Some("class_change"));
        assert_eq!(events[0].otherwise, Some(JOB_CHANGE_EVENT + 1));
        let specialty = events
            .iter()
            .find(|event| event.conditions[0]["in"] == vec![209].into())
            .unwrap();
        assert_eq!(specialty.actions[0]["op"].as_str(), Some("class_change"));
        assert_eq!(specialty.actions[0]["to"].as_integer(), Some(210));
        assert_eq!(events.last().unwrap().otherwise, None);
        for pair in events.windows(2) {
            assert_eq!(pair[0].otherwise, Some(pair[1].id));
        }
        let mut package = Package::default();
        add_events(&mut package, events).unwrap();
        let global = package
            .asset(&cs_formats::events::GLOBAL_ID.parse().unwrap())
            .unwrap();
        assert_eq!(
            cs_formats::events::EventSet::from_slice(&global.bytes)
                .unwrap()
                .events
                .len(),
            16
        );
    }

    // TST-044 (Q-1498, Q-1499): MAP-547 drops the display-only reward items and finds the job-change quests; MAP-571
    // offers exchange type 11's rewards as a choice.
    #[test]
    fn map_547_571_display_rewards_and_type_11_q_1498_q_1499() {
        let mut source = sources();
        let exchange = row(
            26,
            &[
                (1, 5),
                (2, 11),
                (13, 900_006_000),
                (14, 1),
                (15, 900_003_000),
                (16, 1),
                (17, 120_050_000),
                (18, 1),
                (19, 120_060_000),
                (20, 1),
            ],
        );
        let mut result = Fields::new();
        let mut warnings = Vec::new();
        source.exchange(&mut result, &exchange, 1, &BTreeSet::new(), &mut |warning| {
            warnings.push(warning)
        });
        let rewards = result["rewards"].as_array().unwrap();
        assert_eq!(rewards.len(), 2);
        assert!(
            rewards
                .iter()
                .all(|reward| reward["pick"].as_integer() == Some(1))
        );
        assert_eq!(rewards[0]["item"].as_integer(), Some(120_050_000));
        assert_eq!(
            warnings
                .iter()
                .filter(|warning| warning.contains("is no reward"))
                .count(),
            2
        );
        source.exchanges.insert(5, exchange);
        let active = row(18, &[(11, 1), (14, 5)]);
        let offered = row(18, &[(11, 4), (14, 5)]);
        assert!(source.changes_job(&[&offered, &active]));
        assert!(!source.changes_job(&[&offered]));
        // A quest offered automatically (state 255) whose state-4 step rewards the job change.
        assert!(source.changes_job(&[&offered, &row(18, &[(11, 255)])]));
        let plain = row(26, &[(1, 6), (2, 1), (13, 120_050_000), (14, 1)]);
        source.exchanges.insert(6, plain);
        assert!(!source.changes_job(&[&row(18, &[(11, 255), (14, 6)])]));
    }

    #[test]
    fn map_755_familiar_tamer_lists_its_quest_before_its_service_q_2268() {
        // Q-2268: with its quest it lists the quest, and its service follows.
        assert_eq!(talk_mode(113_016, 0, None, true, true), "quests");
        assert_eq!(talk_mode(113_016, 0, None, false, true), "auto");
        assert_eq!(talk_mode(113_016, 0, None, true, false), "quests");
        assert_eq!(talk_mode(113_016, 0, Some(7), true, true), "event");
        assert_eq!(talk_mode(113_017, 0, None, true, true), "quests");
        assert_eq!(talk_mode(113_017, 22, None, true, true), "auto");
        assert_eq!(talk_mode(113_017, 15, None, true, true), "none");
        assert_eq!(talk_mode(113_017, 0, None, false, true), "none");
        // MAP-643 (Q-1030): feature types talk `auto`, over the quest and default mappings.
        for kind in [25, 27, 42, 44, 79, 80, 167] {
            assert_eq!(talk_mode(113_017, kind, None, false, true), "auto", "type {kind}");
            assert_eq!(talk_mode(113_017, kind, None, true, true), "auto", "type {kind}");
        }
    }

    #[test]
    fn t_map_545_546_547_549_journal_and_national_sources() {
        let mut source = sources();
        source.locations.insert(10, vec![]);
        source.locations.insert(11, vec![]);
        source.item_sources.insert(6, row(4, &[(3, 10), (4, 11)]));
        source.exchanges.insert(
            2,
            row(
                26,
                &[
                    (1, 2),
                    (2, 101),
                    (3, 50),
                    (4, -9),
                    (13, 51),
                    (14, 8000),
                    (15, 52),
                    (16, 2000),
                    (23, 6),
                ],
            ),
        );
        let offer = row(
            18,
            &[
                (1, 10),
                (3, 20),
                (5, 5),
                (6, 3),
                (7, 1),
                (8, 21),
                (9, 15),
                (11, 4),
                (15, 123),
                (18, 10),
            ],
        );
        let active = row(
            18,
            &[
                (1, 11),
                (3, 20),
                (5, 1),
                (6, 3),
                (9, 15),
                (11, 1),
                (14, 2),
                (15, 124),
            ],
        );
        let mut text = BTreeMap::new();
        let mut warnings = Vec::new();
        let (quest, steps) = source
            .convert(
                100,
                &[&offer, &active],
                &BTreeSet::from([100_015]),
                &events::Dialogue::default(),
                &mut text,
                &mut |warning| warnings.push(warning),
            )
            .unwrap();
        assert_eq!(
            quest["giver"],
            Value::Array(vec![Value::Table(fields([
                ("template", 100_015.into()),
                ("classes", Vec::<i64>::new().into()),
                ("nations", Vec::<i64>::new().into()),
            ]))])
        );
        // MAP-545 (Q-1142): state-4 rows naming one template merge their filters; another template keeps its own.
        let giver_row =
            |key, group, nation, npc| row(18, &[(1, key), (5, group), (6, nation), (9, npc), (11, 4)]);
        let (karus, elmorad, other) = (
            giver_row(12, 1, 1, 15),
            giver_row(13, 1, 2, 15),
            giver_row(14, 2, 1, 16),
        );
        let (split, _) = source
            .convert(
                101,
                &[&karus, &elmorad, &other],
                &BTreeSet::from([100_015, 100_016]),
                &events::Dialogue::default(),
                &mut text,
                &mut |warning| warnings.push(warning),
            )
            .unwrap();
        let giver = |template: i64, classes: Vec<i64>, nations: Vec<i64>| {
            Value::Table(fields([
                ("template", template.into()),
                ("classes", classes.into()),
                ("nations", nations.into()),
            ]))
        };
        assert_eq!(
            split["giver"],
            Value::Array(vec![
                giver(100_015, vec![101, 201], vec![1, 2]),
                giver(100_016, vec![102, 202], vec![1]),
            ])
        );
        assert_eq!(quest["heading"].as_integer(), Some(21));
        assert_eq!(quest["repeat"].as_str(), Some("once"));
        assert_eq!(steps.len(), 2);
        assert_eq!(steps[0]["text_offer"].as_str(), Some("ko.quest_talk.123"));
        assert_eq!(steps[1]["classes"], vec![101, 201].into());
        let need = |index: usize| &steps[index]["needs"].as_array().unwrap()[0];
        assert_eq!(need(0)["count"].as_integer(), Some(1));
        assert_eq!(need(0)["source"].as_integer(), Some(10));
        assert_eq!(need(1)["source"].as_integer(), Some(11));
        let reward = &steps[0]["rewards"].as_array().unwrap()[0];
        assert_eq!(reward["count"].as_integer(), Some(1));
        assert_eq!(reward["pick"].as_integer(), Some(1));
        assert!(warnings.iter().any(|warn| warn.contains("MAP-571")));
    }

    #[test]
    fn t_map_551_560_571_entry_defaults_and_random_omission() {
        assert_eq!(entry_event(141), Some(1100));
        assert_eq!(entry_event(37), Some(1));
        assert_eq!(entry_event(15), None);
        let mut source = sources();
        source.random_rewards = RandomRewards::None;
        let exchange = row(26, &[(1, 3), (2, 101), (13, 51), (14, 10_000)]);
        let mut result = Fields::new();
        let mut warnings = Vec::new();
        source.exchange(&mut result, &exchange, 1, &BTreeSet::new(), &mut |warning| {
            warnings.push(warning)
        });
        assert_eq!(result["rewards"], Value::Array(vec![]));
        assert!(warnings.iter().any(|warning| warning.contains("chance 10000")));
    }

    #[test]
    fn t_map_548_kill_groups_and_formula_rewards() {
        let mut source = sources();
        source.locations.insert(100, row(2, &[(2, 44)]));
        source.kills.insert(9, row(21, &[(2, 44), (3, 45), (6, 13)]));
        let exchange = row(
            26,
            &[
                (2, 10),
                (3, 900_005_000),
                (4, 9),
                (13, 51),
                (14, -1),
                (15, 52),
                (16, -2),
            ],
        );
        let mut result = Fields::new();
        source.exchange(
            &mut result,
            &exchange,
            1,
            &BTreeSet::from([44, 45]),
            &mut |warning| panic!("{warning}"),
        );
        assert_eq!(result["needs"], Value::Array(vec![]));
        let kill = &result["kills"].as_array().unwrap()[0];
        assert_eq!(kill["count"].as_integer(), Some(13));
        assert_eq!(kill["templates"], vec![44, 45].into());
        assert_eq!(kill["label"].as_integer(), Some(100));
        // TST-044 (Q-1146): the item of the pair whose count names the group.
        assert_eq!(kill["item"].as_integer(), Some(900_005_000));
        let rewards = result["rewards"].as_array().unwrap();
        assert_eq!(rewards[0]["kind"].as_str(), Some("experience"));
        assert_eq!(rewards[1]["kind"].as_str(), Some("money"));
    }

    // TST-044 (Q-1498): MAP-547 converts the pseudo-item 900002000 into a `national_points` reward with the
    // stored count; the −1 and −2 formula codes keep their kinds.
    #[test]
    fn map_547_national_points_reward_q_1498() {
        let source = sources();
        let exchange = row(
            26,
            &[
                (1, 4),
                (2, 0),
                (13, 900_002_000),
                (14, 300),
                (15, 900_002_000),
                (16, -1),
            ],
        );
        let mut result = Fields::new();
        source.exchange(&mut result, &exchange, 1, &BTreeSet::new(), &mut |warning| {
            panic!("{warning}")
        });
        let rewards = result["rewards"].as_array().unwrap();
        assert_eq!(rewards[0]["kind"].as_str(), Some("national_points"));
        assert_eq!(rewards[0]["count"].as_integer(), Some(300));
        assert!(rewards[0].get("item").is_none());
        assert_eq!(rewards[1]["kind"].as_str(), Some("experience"));
    }

    // TST-044 (Q-1142, Q-1154): MAP-545's `list_order` is the key of the first state-4 row; `offer_sound` is column 4
    // of the offer's talk row, 0 without a sound.
    /// MAP-545 (Q-2546): a quest without a guide row (-1, or one the guide table lacks) is out of the guide, so no
    /// quest the guide lists is untitled.
    #[test]
    fn q2546_a_quest_without_a_guide_row_is_out_of_the_guide() {
        let mut source = sources();
        source.guides.insert(5, row(6, &[(2, 1), (3, 10)]));
        let mut text = BTreeMap::new();
        let mut listed = |state: i32, guide: i32| {
            let offer = row(18, &[(1, 30), (7, state), (11, 4), (14, 1), (17, guide)]);
            let (quest, _) = source
                .convert(
                    300,
                    &[&offer],
                    &BTreeSet::new(),
                    &events::Dialogue::default(),
                    &mut text,
                    &mut |_| {},
                )
                .unwrap();
            (
                quest["list"].as_str().unwrap().to_owned(),
                quest["title"].as_str().unwrap().to_owned(),
            )
        };
        assert_eq!(listed(1, 5), ("shown".into(), "ko.quest_guide.5.title".into()));
        assert_eq!(listed(2, 5).0, "no_journal");
        for guide in [-1, 0, 6] {
            assert_eq!(listed(1, guide), ("no_guide".into(), UNTITLED.into()));
            assert_eq!(listed(2, guide).0, "hidden");
            assert_eq!(listed(3, guide).0, "no_guide");
        }
    }

    /// MAP-545 (Q-2616): a quest whose state-4 rows all name no exchange row (column 14 is 0) is out of the guide,
    /// `shown` becoming `no_guide` and `no_journal` `hidden`; one such row beside one with an exchange keeps it listed,
    /// and a quest without state-4 rows is left to the other rules.
    #[test]
    fn map_545_q_2616_a_quest_without_an_exchange_row_is_out_of_the_guide() {
        let mut source = sources();
        source.guides.insert(5, row(6, &[(2, 1), (3, 10)]));
        let mut text = BTreeMap::new();
        let mut listed = |rows: &[Vec<Cell>]| {
            let rows: Vec<&[Cell]> = rows.iter().map(Vec::as_slice).collect();
            let (quest, _) = source
                .convert(
                    300,
                    &rows,
                    &BTreeSet::new(),
                    &events::Dialogue::default(),
                    &mut text,
                    &mut |_| {},
                )
                .unwrap();
            quest["list"].as_str().unwrap().to_owned()
        };
        let offer = |key: i32, state: i32, exchange: i32| {
            row(18, &[(1, key), (7, state), (11, 4), (14, exchange), (17, 5)])
        };
        assert_eq!(listed(&[offer(30, 1, 0)]), "no_guide");
        assert_eq!(listed(&[offer(30, 2, 0)]), "hidden");
        assert_eq!(listed(&[offer(30, 1, 0), offer(31, 1, 0)]), "no_guide");
        assert_eq!(listed(&[offer(30, 1, 0), offer(31, 1, 7)]), "shown");
        assert_eq!(listed(&[offer(30, 2, 7)]), "no_journal");
        let active = row(18, &[(1, 40), (7, 1), (11, 1), (17, 5)]);
        assert_eq!(listed(&[active]), "shown");
    }

    /// MAP-545 (Q-2617, Q-2618): with the fields declared, each giver entry carries its row's place in the helper file
    /// (`guide_order`, from 0) and its own `location`, `title`, `summary` and `description` where they differ from the
    /// quest's, which are the first state-4 row's; texts equal to the quest's, a guide row the table lacks and a place
    /// 0 leave the field out. Undeclared, none is written and no string is added.
    #[test]
    fn map_545_q_2617_q_2618_q_2620_each_giver_has_its_own_place_order_texts_and_portrait() {
        let guide = |title: &str, summary: &str, text: &str| {
            let mut cells = row(6, &[(2, 1), (3, 90)]);
            for (column, value) in [(4, title), (5, summary), (6, text)] {
                cells[column - 1] = Cell::String(value.as_bytes().to_vec());
            }
            cells
        };
        let mut source = sources();
        source.guides = Rows::from([
            (5, guide("Synthetic task", "Bring it", "Long text")),
            (6, guide("Synthetic task", "Bring it", "Other long text")),
            (7, guide("Synthetic task for class", "Bring that", "Long text")),
        ]);
        source.locations = Rows::from([(20, row(9, &[])), (21, row(9, &[]))]);
        source.helper_places = BTreeMap::from([(30, 4), (31, 0), (32, 2), (33, 1)]);
        let templates = BTreeSet::from([100_011, 100_012, 100_013, 100_014]);
        // Key order 30..33; their places in the file 4, 0, 2, 1.
        let offers = [
            row(
                18,
                &[
                    (1, 30),
                    (5, 5),
                    (6, 1),
                    (9, 11),
                    (11, 4),
                    (14, 1),
                    (15, 70),
                    (17, 5),
                    (18, 20),
                ],
            ),
            row(
                18,
                &[
                    (1, 31),
                    (5, 5),
                    (6, 2),
                    (9, 12),
                    (11, 4),
                    (14, 1),
                    (15, 71),
                    (17, 6),
                    (18, 21),
                ],
            ),
            row(
                18,
                &[
                    (1, 32),
                    (5, 1),
                    (6, 1),
                    (9, 13),
                    (11, 4),
                    (14, 1),
                    (17, 7),
                    (18, 20),
                ],
            ),
            row(
                18,
                &[
                    (1, 33),
                    (5, 5),
                    (6, 3),
                    (9, 14),
                    (11, 4),
                    (14, 1),
                    (17, 9),
                    (18, 0),
                ],
            ),
        ];
        let offers: Vec<&[Cell]> = offers.iter().map(Vec::as_slice).collect();
        let field = |giver: &Value, name: &str| giver.get(name).cloned();
        // Q-2620: the nation-1 row's talk shows portrait 40, the nation-2 row's 41.
        let mut dialogue = events::Dialogue::default();
        dialogue.set_portrait(70, 40);
        dialogue.set_portrait(71, 41);
        let run = |source: &Sources| {
            let mut text = BTreeMap::new();
            let (quest, _) = source
                .convert(300, &offers, &templates, &dialogue, &mut text, &mut |_| {})
                .unwrap();
            (quest, text)
        };
        let (quest, text) = run(&source);
        let givers = quest["giver"].as_array().unwrap();
        assert_eq!(quest.get("guide_order"), None);
        assert!(givers.iter().all(|giver| {
            [
                "guide_order",
                "location",
                "title",
                "summary",
                "description",
                "portrait",
            ]
            .iter()
            .all(|name| field(giver, name).is_none())
        }));
        assert!(!text.contains_key("ko.quest_guide.6.text") && !text.contains_key("ko.quest_guide.7.title"));
        source.giver_fields = GiverFields {
            list_order: true,
            text: true,
            guide_order: true,
            location: true,
            title: true,
            summary: true,
            description: true,
            portrait: true,
            quest_guide_order: true,
        };
        let (quest, text) = run(&source);
        // Q-2620: the quest's own guide order is its first state-4 row's place in the file, 0 (key 31).
        assert_eq!(quest["guide_order"].as_integer(), Some(0));
        // Q-2620: the quest's portrait is the first offer's; only the nation-2 row's differs.
        assert_eq!(quest["portrait"].as_integer(), Some(40));
        let portraits: Vec<_> = quest["giver"]
            .as_array()
            .unwrap()
            .iter()
            .map(|giver| giver.get("portrait").and_then(Value::as_integer))
            .collect();
        assert_eq!(portraits, [None, Some(41), None, None]);
        assert_eq!(quest["location"].as_integer(), Some(20));
        assert_eq!(quest["title"].as_str(), Some("ko.quest_guide.5.title"));
        let givers = quest["giver"].as_array().unwrap();
        let orders: Vec<_> = givers
            .iter()
            .map(|giver| giver["guide_order"].as_integer().unwrap())
            .collect();
        assert_eq!(orders, [4, 0, 2, 1]);
        let own =
            |at: usize| ["location", "title", "summary", "description"].map(|name| field(&givers[at], name));
        let string = |id: &str| Some(Value::from(id));
        // The first row is the quest's own; the nation-2 row has its own place and description only.
        assert_eq!(own(0), [None, None, None, None]);
        assert_eq!(
            own(1),
            [Some(Value::from(21)), None, None, string("ko.quest_guide.6.text")]
        );
        // The class row: the quest's place, its own title and summary, the quest's description.
        assert_eq!(
            own(2),
            [
                None,
                string("ko.quest_guide.7.title"),
                string("ko.quest_guide.7.summary"),
                None
            ]
        );
        // A guide row the table lacks and place 0: the quest's.
        assert_eq!(own(3), [None, None, None, None]);
        assert_eq!(text["ko.quest_guide.6.text"], "Other long text");
        assert_eq!(text["ko.quest_guide.7.title"], "Synthetic task for class");
        assert!(!text.contains_key("ko.quest_guide.6.title"));
    }

    #[test]
    fn map_545_list_order_and_offer_sound() {
        let source = sources();
        let rows = [
            row(18, &[(1, 31), (11, 4)]),
            row(18, &[(1, 30), (11, 4)]),
            row(18, &[(1, 40), (2, 2), (11, 255), (15, 77)]),
        ];
        let rows: Vec<&[Cell]> = rows.iter().map(Vec::as_slice).collect();
        let mut dialogue = events::Dialogue::default();
        dialogue.set_sound(77, 5100);
        let mut text = BTreeMap::new();
        let (quest, _) = source
            .convert(300, &rows, &BTreeSet::new(), &dialogue, &mut text, &mut |_| {})
            .unwrap();
        assert_eq!(quest["list_order"].as_integer(), Some(30));
        assert_eq!(quest["offer_sound"].as_integer(), Some(5100));
        let (quest, _) = source
            .convert(
                301,
                &rows,
                &BTreeSet::new(),
                &events::Dialogue::default(),
                &mut text,
                &mut |_| {},
            )
            .unwrap();
        assert_eq!(quest["offer_sound"].as_integer(), Some(0));
        let active = row(18, &[(1, 50), (11, 1)]);
        let (quest, _) = source
            .convert(
                302,
                &[&active],
                &BTreeSet::new(),
                &dialogue,
                &mut text,
                &mut |_| {},
            )
            .unwrap();
        assert!(quest.get("list_order").is_none());
    }

    // MAP-579: the quest data that is not convertible, by count: the premium rewards (rewards 4 and 5) of the type-30
    // and type-32 exchanges the converted quests name, each exchange once; the 900001000 rewards written as
    // experience; the `Quest_Helper` rows that fill columns 12, 13 and 16; the converted skill quests (51o §3.1).
    #[test]
    fn map_579_quest_data_not_convertible_by_count() {
        let mut source = sources();
        source.exchanges = Rows::from([
            // Type 30: rewards 4 and 5 are premium; reward 1 is experience by its item.
            (
                10,
                row(
                    26,
                    &[
                        (1, 10),
                        (2, 30),
                        (13, 900_001_000),
                        (14, 500),
                        (19, 1),
                        (20, 1),
                        (21, 2),
                        (22, 1),
                    ],
                ),
            ),
            // Type 32 with reward 4 only; its −1 code and its −2 code are not the item's doing.
            (
                11,
                row(
                    26,
                    &[
                        (1, 11),
                        (2, 32),
                        (13, 900_001_000),
                        (14, -1),
                        (15, 900_001_000),
                        (16, -2),
                        (19, 3),
                        (20, 1),
                    ],
                ),
            ),
            // Type 10 has no premium rewards; its fifth pair is dropped.
            (
                12,
                row(
                    26,
                    &[
                        (1, 12),
                        (2, 10),
                        (19, 900_001_000),
                        (20, 7),
                        (21, 900_001_000),
                        (22, 9),
                    ],
                ),
            ),
            // Not named by a converted quest.
            (
                13,
                row(
                    26,
                    &[(1, 13), (2, 30), (13, 900_001_000), (14, 1), (19, 4), (21, 5)],
                ),
            ),
        ]);
        let mut helper = Rows::new();
        for (key, quest, exchange, server_event, completion, script) in [
            (1, 51, 10, 9547, 0, "11001_sample.lua"),
            (2, 51, 10, 0, 3, ""),
            (3, 600, 11, 12, 0, ""),
            (4, 601, 12, 0, 0, ""),
            (5, 602, 13, 0, 0, "x.lua"),
        ] {
            let mut cells = row(
                18,
                &[
                    (1, key),
                    (10, quest),
                    (11, 1),
                    (12, server_event),
                    (13, completion),
                    (14, exchange),
                ],
            );
            cells[15] = Cell::String(script.as_bytes().to_vec());
            helper.insert(key as u32, cells);
        }
        let converted: BTreeMap<u32, Vec<&[Cell]>> = [(51, [1, 2]), (600, [3, 3]), (601, [4, 4])]
            .into_iter()
            .map(|(quest, keys)| (quest, keys.iter().map(|key| helper[key].as_slice()).collect()))
            .collect();
        assert_eq!(
            source.not_convertible(&helper, &converted),
            [
                ("exchange types 30 and 32 premium rewards", 3),
                ("reward item 900001000 written as experience", 2),
                ("Quest_Helper column 12 values", 2),
                ("Quest_Helper column 13 values", 1),
                ("Quest_Helper column 16 script names", 2),
                ("skill quest tree unlocks", 1),
            ]
        );
        // `--ko-quest-random-rewards none` leaves out a random exchange's rewards, so none is counted.
        source.random_rewards = RandomRewards::None;
        source.exchanges.get_mut(&12).unwrap()[1] = Cell::I32(3);
        assert_eq!(source.not_convertible(&helper, &converted)[1].1, 1);
    }

    /// Q-2268 (MAP-551, MAP-755): the grand merchant (type 34) and the Familiar Tamer, as quest givers, list their
    /// quests with `talk_arg` = the event that opens their own menu or service, the column kept; without a quest they
    /// open it directly. Q-2269: the grand merchant's event offers the class window to a base class with quest 406
    /// done, and otherwise opens the menu. Any other giver that talks `auto` with a menu, shop or service is reported.
    #[test]
    fn map_551_q_2268_givers_list_their_quests_before_their_own_talk() {
        let menu = fields([("menu", 5.into())]);
        let service = fields([("service", 5.into())]);
        assert_eq!(talk_mode(118_004, 34, None, true, true), "quests");
        assert_eq!(talk_mode(118_004, 34, None, false, true), "auto");
        // A held entry event keeps its priority.
        assert_eq!(talk_mode(118_004, 34, Some(21001), true, true), "event");
        assert!(own_talk(118_004, 34, "auto", &menu).is_none());
        // Without the column (familiars off), nothing to open.
        assert!(own_talk(113_016, 0, "quests", &Fields::new()).is_none());
        assert!(own_talk(113_017, 0, "quests", &menu).is_none());

        // The ids follow MAP-899's and take none of the other authored events'.
        let ids = [CHANGE_TALK_EVENT, CHANGE_MENU_EVENT, FAMILIAR_SERVICE_EVENT];
        assert_eq!(ids, [4_000_000_022, 4_000_000_023, 4_000_000_024]);
        let taken = [
            INTRO_START_EVENT,
            GRADUATION_EVENT,
            BEGINNER_LOGIN_EVENT,
            super::super::id_change::ELSE_EVENT,
        ];
        assert!(
            ids.iter()
                .all(|id| !taken.contains(id) && !(JOB_CHANGE_EVENT..GRADUATION_EVENT).contains(id))
        );

        // Through the event file format: the grand merchant's talk and menu, the Familiar Tamer's service.
        let read = |events| {
            let set = events::asset(cs_formats::events::GLOBAL_ID, events).unwrap();
            cs_formats::events::EventSet::from_slice(&set.bytes)
                .unwrap()
                .events
        };
        let (talk_arg, change) = own_talk(118_004, 34, "quests", &menu).unwrap();
        assert_eq!(talk_arg, CHANGE_TALK_EVENT);
        let change = read(change);
        let [offer, menu_event] = &change[..] else {
            panic!("{change:?}")
        };
        assert_eq!(offer.id, CHANGE_TALK_EVENT);
        assert_eq!(offer.otherwise, Some(CHANGE_MENU_EVENT));
        assert_eq!(offer.conditions[0]["op"].as_str(), Some("class"));
        assert_eq!(
            offer.conditions[0]["in"]
                .as_array()
                .unwrap()
                .iter()
                .filter_map(Value::as_integer)
                .collect::<Vec<_>>(),
            [101, 102, 103, 104, 201, 202, 203, 204]
        );
        // Q-2299: only a base class gets the class window; its promotions and masters get the reset menu.
        for class in crate::items::class_ids().map(i64::from) {
            let base = class % 100 <= 4;
            assert_eq!(
                events::class_conditions_hold(&offer.conditions, class),
                base,
                "{class}"
            );
        }
        assert_eq!(offer.conditions[2]["quest"].as_integer(), Some(406));
        assert_eq!(
            offer.conditions[2]["status"].as_array().unwrap(),
            &[Value::from("done")]
        );
        assert_eq!(offer.actions[0]["window"].as_str(), Some("class_change"));
        assert_eq!(offer.actions[0]["arg"].as_integer(), Some(0));
        assert_eq!(menu_event.id, CHANGE_MENU_EVENT);
        assert!(menu_event.conditions.is_empty());
        assert_eq!(menu_event.actions[0]["window"].as_str(), Some("menu"));
        assert_eq!(menu_event.actions[0]["arg"].as_integer(), Some(5));
        let (talk_arg, familiar) = own_talk(113_016, 0, "quests", &service).unwrap();
        assert_eq!(talk_arg, FAMILIAR_SERVICE_EVENT);
        let familiar = read(familiar);
        assert_eq!(familiar[0].actions[0]["window"].as_str(), Some("service"));
        assert_eq!(familiar[0].actions[0]["arg"].as_integer(), Some(5));

        let shop = fields([("shop", 1.into())]);
        assert!(hides_quests("auto", true, &shop));
        assert!(hides_quests("auto", true, &menu));
        assert!(!hides_quests("auto", false, &shop));
        assert!(!hides_quests("quests", true, &menu));
        assert!(!hides_quests("auto", true, &Fields::new()));
    }
}
