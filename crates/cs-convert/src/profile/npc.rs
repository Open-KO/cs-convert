//! Client NPC and quest tables (MAP-544, MAP-549, MAP-550, MAP-554).

use std::{
    collections::{BTreeMap, BTreeSet},
    path::Path,
};

use cs_pack_core::Role;
use ko_formats::{server_export::Severity, tbl::Cell};
use toml::{Table, Value};

use crate::{
    plugin::{ConversionContext, FormatResult},
    server::{
        ServerReport,
        quests::{HEADINGS, fields, number, read, stock_text},
        tables::write_source,
    },
    texture,
    writer::Package,
};

pub(crate) fn write(
    context: &ConversionContext<'_>,
    templates: &BTreeSet<u32>,
    report: &mut ServerReport,
    strings: &mut BTreeMap<String, String>,
    package: &mut Package,
) -> FormatResult<()> {
    let pictures = read(context.index, "Quest_Image")?;
    let connections = read(context.index, "Connect_Image")?;
    let locations = read(context.index, "Quest_Npc_Desc")?;
    let picture_ids: BTreeMap<_, _> = pictures
        .iter()
        .map(|(&id, row)| Ok((i64::from(id), image(context, &stock_text(row, 2), report)?)))
        .collect::<FormatResult<_>>()?;
    let mut portraits = Vec::new();
    for (&id, row) in &connections {
        let first = number(row, 2);
        let second = number(row, 3);
        let mut row = fields([("id", id.into())]);
        if let Some(image) = picture_ids.get(&first).and_then(Option::as_ref) {
            row.insert("first".into(), image.clone().into());
        } else {
            warn(
                report,
                "Connect_Image",
                format!("MAP-544 portrait {id} has no first picture"),
            );
        }
        if second != first
            && let Some(image) = picture_ids.get(&second).and_then(Option::as_ref)
        {
            row.insert("second".into(), image.clone().into());
        }
        portraits.push(row);
    }
    let stills: BTreeSet<_> = locations
        .values()
        .map(|row| number(row, 9))
        .filter(|&id| id > 0)
        .collect();
    for &id in &stills {
        let mut row = fields([("id", (100_000 + id).into())]);
        if let Some(image) = picture_ids.get(&id).and_then(Option::as_ref) {
            row.insert("first".into(), image.clone().into());
        } else {
            warn(
                report,
                "Quest_Image",
                format!("MAP-544 still portrait {id} has no picture"),
            );
        }
        portraits.push(row);
    }
    let portrait_ids = portraits
        .iter()
        .filter_map(|row| row["id"].as_integer())
        .collect();
    sanitize_quest_references(package, report, &portrait_ids)?;
    let places = locations
        .iter()
        .map(|(&id, row)| location(id, row, templates, &stills, strings))
        .collect();
    let headings = headings();
    let zones: BTreeSet<_> = locations.values().map(|row| number(row, 5)).collect();
    let mut maps = Vec::new();
    for zone in zones {
        let Some(picture) = map_picture(zone) else {
            warn(
                report,
                "Quest_Npc_Desc",
                format!("MAP-549 no map picture specified for zone {zone}"),
            );
            continue;
        };
        let Some(image) = image(context, &picture, report)? else {
            continue;
        };
        let size = if matches!(zone, 1 | 2 | 71) { 2048 } else { 1024 };
        let mut zones = vec![zone * 10];
        zones.extend(match zone {
            22 => Some(300),
            35 => Some(210),
            _ => None,
        });
        maps.push(fields([
            ("id", (zone * 10).into()),
            ("image", image.into()),
            ("area", vec![0, -size, size, 0].into()),
            ("zones", zones.into()),
        ]));
    }
    let mut messages = Vec::new();
    for (id, source) in read(context.index, "Seed_Msg")? {
        let (min, max) = (number(&source, 7), number(&source, 8));
        let reversed_levels = min != 0 && max != 0 && min > max;
        if number(&source, 5) > number(&source, 6) || (reversed_levels && number(&source, 26) != 0) {
            warn(
                report,
                "Seed_Msg",
                format!("MAP-550 helper row {id} has reversed filter bounds; omitted"),
            );
            continue;
        }
        if let Some(mut row) = helper(id, &source, &portrait_ids, strings) {
            if reversed_levels {
                // Answers are selected by ID, outside the event-bucket level filter.
                row.insert("levels".into(), vec![0, 0].into());
                warn(
                    report,
                    "Seed_Msg",
                    format!("MAP-550 helper answer {id} has reversed level bounds; cleared"),
                );
            }
            if let Some(image) = image(context, &emoticon(&source), report)? {
                row.insert("emoticon".into(), image.into());
            }
            messages.push(row);
        } else {
            warn(
                report,
                "Seed_Msg",
                format!("MAP-550 helper row {id} has an unsupported event"),
            );
        }
    }
    let message_ids: BTreeSet<_> = messages.iter().filter_map(|row| row["id"].as_integer()).collect();
    for row in &mut messages {
        let id = row["id"].as_integer().unwrap_or_default();
        for answer in row
            .get_mut("answers")
            .and_then(Value::as_array_mut)
            .into_iter()
            .flatten()
        {
            if let Some(answer) = answer.as_table_mut() {
                let next = answer["next"].as_integer().unwrap_or_default();
                if next != 0 && !message_ids.contains(&next) {
                    warn(
                        report,
                        "Seed_Msg",
                        format!("MAP-550 helper {id} ends at missing message {next}"),
                    );
                    answer.insert("next".into(), 0.into());
                }
            }
        }
    }
    let keywords = read(context.index, "Chat_Seedmsg")?
        .into_iter()
        .map(|(id, row)| {
            fields([
                ("id", id.into()),
                ("word", stock_text(&row, 2).into()),
                ("key", number(&row, 3).into()),
                ("chance", number(&row, 4).into()),
            ])
        })
        .collect();
    let topics = help_topics(context, report, strings)?;
    strings.insert("ko.object.invalid".into(), "You can't use that here.".into());
    for (name, rows) in [
        ("portraits", portraits),
        ("help_topics", topics),
        ("helper_messages", messages),
        ("helper_keywords", keywords),
        ("quest_locations", places),
        ("quest_headings", headings),
        ("quest_maps", maps),
        ("object_motions", motions()),
    ] {
        report.c6_client_rows.insert(name, rows.len());
        write_source(name, Role::Client, rows, package, report)?;
    }
    bind_client_assets(context, report, strings, package)?;
    for text in strings.values_mut() {
        rewrite_images(text, context, report)?;
    }
    Ok(())
}

/// MAP-549: one quest heading per zone of 51g §2.20 column 8's list, in list order.
pub(crate) fn headings() -> Vec<Table> {
    HEADINGS
        .iter()
        .enumerate()
        .map(|(order, &zone)| {
            fields([
                ("id", zone.into()),
                ("title", heading_title(zone).into()),
                ("order", i64::try_from(order).expect("heading order").into()),
            ])
        })
        .collect()
}

/// MAP-549 (Q-1567): a heading's title is its zone's `ko.zone.<full id>` alias (the strings writer's `zone_names`).
fn heading_title(zone: i64) -> String {
    format!("ko.zone.{}", zone * 10)
}

/// MAP-549 (Q-1567): a quest heading whose zone has no name text (no zone row MAP-213 writes, or an empty text) is
/// reported as an error.
pub(crate) fn check_heading_titles(ko: &Strings, report: &mut ServerReport) {
    for &zone in HEADINGS {
        let title = heading_title(zone);
        if ko.get(&title).is_none_or(String::is_empty) {
            report.c6_error(
                "quest_headings",
                format!("MAP-549 (Q-1567): quest heading {zone} names {title}, which has no name text"),
            );
        }
    }
}

fn warn(report: &mut ServerReport, table: &str, reason: String) {
    report.find(Severity::Warning, Path::new(table), 0, None, reason);
}

fn image(
    context: &ConversionContext<'_>,
    path: &str,
    report: &mut ServerReport,
) -> FormatResult<Option<String>> {
    if path.is_empty() {
        return Ok(None);
    }
    let id = texture::referenced_asset_id(context, path, None)?;
    if id.is_none() {
        warn(report, "npc images", "missing picture".into());
    }
    Ok(id.map(|id| id.to_string()))
}

fn location(
    id: u32,
    row: &[Cell],
    templates: &BTreeSet<u32>,
    stills: &BTreeSet<i64>,
    strings: &mut BTreeMap<String, String>,
) -> Table {
    let num = |col| number(row, col);
    let kind = match num(6) {
        1 => "monster",
        2 => "npc",
        _ => "place",
    };
    let points: Vec<_> = [(1, 11), (2, 13)]
        .into_iter()
        .filter_map(|(nation, col)| {
            let (x, z) = (num(col), -num(col + 1));
            (x != 0 || z != 0).then(|| {
                Value::Table(fields([
                    ("nation", nation.into()),
                    ("x", x.into()),
                    ("z", z.into()),
                ]))
            })
        })
        .collect();
    let mut place = fields([
        ("id", id.into()),
        ("kind", kind.into()),
        ("zone", (num(5) * 10).into()),
        ("points", points.into()),
        ("show_point", (num(3) == 1).into()),
        // MAP-549, MAP-711 (Q-1348): the world map marks every row whose column 3 is not 0.
        ("map_mark", (num(3) != 0).into()),
    ]);
    let template = num(2) + if kind == "npc" { 100_000 } else { 0 };
    if u32::try_from(template).is_ok_and(|id| templates.contains(&id)) {
        place.insert("template".into(), template.into());
    }
    if stills.contains(&num(9)) {
        place.insert("portrait".into(), (100_000 + num(9)).into());
    }
    for (name, column) in [("name", 7), ("description", 8), ("caption", 10)] {
        let key = format!("ko.quest_place.{id}.{name}");
        strings.insert(key.clone(), stock_text(row, column));
        place.insert(name.into(), key.into());
    }
    place
}

fn helper(
    id: u32,
    row: &[Cell],
    portraits: &BTreeSet<i64>,
    strings: &mut BTreeMap<String, String>,
) -> Option<Table> {
    let num = |col| number(row, col);
    let event = match num(26) {
        0 => "answer",
        11 => "zone_hint",
        12 => "greeting",
        14 => "lunar_notice",
        15 => "level_up",
        17 => "hp_low",
        18 => "respawn",
        19 => "war_zone_enter",
        20 => "enemy_home_enter",
        21 => "war_result",
        22 => "zone_enter",
        23 => "item_service",
        24 => "gold_event",
        25 => "rare_item",
        26 => "mail",
        27 => "chat_keyword",
        28 => "milestone",
        29 => "experience_event",
        101 => "familiar_unused",
        102 => "familiar_hp_low",
        103 => "familiar_replaced",
        104 => "familiar_summoned",
        105 => "familiar_fed",
        106 => "familiar_idle",
        _ => return None,
    };
    let key = match num(26) {
        22 => num(4) * 10,
        23 | 24 | 27 | 29 => num(25),
        _ => 0,
    };
    let speaker = match num(2) {
        1 => "popup",
        2 => "pet",
        _ => "pet_or_popup",
    };
    let nation = num(3);
    let nations = if matches!(nation, 1 | 2) {
        vec![nation]
    } else {
        vec![]
    };
    let mut text = |name, column| {
        let key = format!("ko.helper.{id}.{name}");
        strings.insert(key.clone(), stock_text(row, column));
        Value::from(key)
    };
    let answers: Vec<_> = [("answer1", 18), ("answer2", 20)]
        .into_iter()
        .filter(|&(_, col)| !stock_text(row, col).is_empty())
        .map(|(name, col)| {
            Value::Table(fields([
                ("label", text(name, col)),
                ("next", num(col + 1).into()),
            ]))
        })
        .collect();
    let portraits: Vec<_> = [(1, 14, 2), (2, 15, 1)]
        .into_iter()
        .filter_map(|(nation, col, fallback)| {
            let id = if num(col) == 0 { fallback } else { num(col) };
            portraits
                .contains(&id)
                .then(|| Value::Table(fields([("nation", nation.into()), ("portrait", id.into())])))
        })
        .collect();
    Some(fields([
        ("id", id.into()),
        ("event", event.into()),
        ("key", key.into()),
        ("speaker", speaker.into()),
        ("nations", nations.into()),
        ("zone", if num(26) == 11 { num(4) * 10 } else { 0 }.into()),
        (
            "levels",
            if num(7) != 0 && num(8) != 0 {
                vec![num(7), num(8)]
            } else {
                vec![0, 0]
            }
            .into(),
        ),
        ("experience", num(9).max(0).into()),
        ("hours", vec![num(10), num(11)].into()),
        ("weekday", num(12).into()),
        ("portraits", portraits.into()),
        ("text", text("text", 16)),
        ("answers", answers.into()),
        ("time", num(22).max(0).into()),
        ("sound", num(23).into()),
        ("priority", num(24).into()),
        ("pet_levels", vec![num(5), num(6)].into()),
        // MAP-750 (Q-1195): an `entities.actions` number, 1000 + the stock clip index (MAP-356's row 1020); 0 none.
        ("pet_action", pet_action(num(27)).into()),
        // MAP-550 (Q-1156): the stock client remembers a milestone with column 25 = 1 as passed and shows nothing.
        ("suppressed", (num(26) == 28 && num(25) == 1).into()),
    ]))
}

fn pet_action(stock: i64) -> i64 {
    match stock & 255 {
        0 => 0,
        clip => 1000 + clip,
    }
}

/// MAP-554 part angles (part 0; part 1 turns the other way). The parts turn in the shape's model-local frame,
/// which MAP-010 converts by the X mirror, so the stock angles about y and z are negated (Q-1049).
fn motions() -> Vec<Table> {
    [
        (1, true, "y", -80, "ko.text.1802", false),
        (1, false, "y", 0, "ko.text.1801", true),
        (2, true, "z", -90, "ko.text.1802", false),
        (2, false, "z", -90, "ko.text.1801", true),
        // MAP-554 (Q-1612): stock replaces only state 0's line outdoors, so the open lever row has no `text_outdoor`.
        (3, true, "x", -45, "ko.text.2801", false),
        (3, false, "x", 45, "ko.text.2802", true),
        (4, true, "", 0, "ko.object.invalid", false),
        (4, false, "", 0, "ko.object.invalid", true),
    ]
    .into_iter()
    .map(|(kind, open, axis, angle, text, outdoor)| {
        let parts = if axis.is_empty() {
            vec![]
        } else {
            [angle, -angle]
                .into_iter()
                .zip(0..)
                .map(|(angle, part)| {
                    Value::Table(fields([
                        ("part", part.into()),
                        ("axis", axis.into()),
                        ("angle", f64::from(angle).to_radians().into()),
                    ]))
                })
                .collect()
        };
        let mut row = fields([
            ("kind", kind.into()),
            ("open", open.into()),
            ("visible", (kind != 4 || open).into()),
            ("parts", parts.into()),
            ("rate", 1.into()),
            ("text", text.into()),
            ("colour", 0xff00_ff00_u32.into()),
        ]);
        if outdoor {
            row.insert("text_outdoor".into(), "ko.text.1801".into());
        }
        row
    })
    .collect()
}

/// KOP-190 (Q-1976, Q-1982): values a pinned engine may not declare yet. Each is written when the pinned schema declares
/// it; the loader refuses an undeclared key, so until an engine release declares it, it waits with its value (`waiting`).
const HELD: [(&str, bool); 2] = [
    ("nqp.party.join_recruit", true),
    ("nqp.party.join_self_first", true),
];

/// The held values the pinned schema does not declare, each with its value (the report's waiting profile keys).
pub(crate) fn waiting() -> FormatResult<BTreeMap<String, Value>> {
    let schema = cs_profile::engine::profile_schema()?;
    Ok(HELD
        .iter()
        .filter(|(key, _)| schema.entry(key).is_none())
        .map(|&(key, value)| (key.to_owned(), Value::Boolean(value)))
        .collect())
}

/// A party row's controls that the look names otherwise, as `nqp.windows.party.ids` maps them: the class area, the MP
/// bar and the row's area. A later layout's entry names them so too (MAP-198F).
pub(crate) fn party_row_ids(index: usize) -> [(String, String); 3] {
    [
        (format!("class_{index}"), format!("a0{index}")),
        (
            format!("progress_mp_{index}"),
            format!("progress_mp_{index}_curse"),
        ),
        (format!("area_{index}"), format!("Area_{index}")),
    ]
}

pub(crate) fn values(has_nations: bool) -> FormatResult<Table> {
    let mut values: Table = toml::from_str(include_str!("npc_values.toml"))?;
    let schema = cs_profile::engine::profile_schema()?;
    for (key, value) in HELD {
        if schema.entry(key).is_none() {
            continue;
        }
        let (path, field) = key
            .rsplit_once('.')
            .ok_or_else(|| format!("{key} has no group"))?;
        let mut table = &mut values;
        for part in path.split('.') {
            table = table
                .entry(part)
                .or_insert_with(|| Value::Table(Table::new()))
                .as_table_mut()
                .ok_or_else(|| format!("{key}: {part} is not a table"))?;
        }
        table.insert(field.into(), Value::Boolean(value));
    }
    if !has_nations {
        // MAP-542: without the generated creation table, only the engine's default nation exists.
        let default_nation = cs_profile::engine::front::DEFAULT_NATION.to_string();
        values["nqp"]["windows"]["helper"]["ids"]["img_portrait"]
            .as_table_mut()
            .expect("helper portrait controls")
            .retain(|nation, _| nation == default_nation.as_str());
    }
    let board = values["nqp"]["board"].as_table_mut().expect("board values");
    board.insert(
        "kinds".into(),
        vec!["ko.text.15200", "ko.text.15201", "ko.text.15202"].into(),
    );
    let zones: Vec<_> = [0, 10, 20, 210, 110, 120, 710, 720, 610, 620, 630, 640, 300]
        .into_iter()
        .enumerate()
        .map(|(index, zone)| {
            Value::Table(fields([
                ("zone", zone.into()),
                ("text", format!("ko.text.{}", 15300 + index).into()),
            ]))
        })
        .collect();
    board.insert("zones".into(), zones.into());
    let names: Vec<_> = [
        (10, 11613),
        (20, 11614),
        (30, 11624),
        (40, 11625),
        (210, 11622),
        (110, 11600),
        (120, 11600),
        (300, 11616),
        (310, 11601),
        (320, 11603),
        (330, 11602),
        (340, 11626),
        (480, 11612),
        (510, 11604),
        (520, 11605),
        (530, 11606),
        (540, 11607),
        (550, 11608),
        (610, 11609),
        (620, 11610),
        (630, 11611),
        (640, 11627),
        (710, 11623),
        (720, 11620),
        (810, 12901),
        (840, 11630),
        (850, 11628),
        (860, 11628),
    ]
    .into_iter()
    .map(|(zone, id)| {
        Value::Table(fields([
            ("zone", zone.into()),
            ("text", format!("ko.text.{id}").into()),
        ]))
    })
    .collect();
    board.insert("zone_names".into(), names.into());

    let windows = values["nqp"]["windows"].as_table_mut().expect("window values");
    let mut viewer = Table::new();
    let mut reward = Table::new();
    let mut party = Table::new();
    for index in 1..=4 {
        viewer.insert(format!("img_tag_{index}"), format!("img_premium{index}").into());
        viewer.insert(format!("img_shade_{index}"), format!("img_shadow{index}").into());
    }
    for index in 0..4 {
        for control in ["area", "txt_first", "txt_second"] {
            reward.insert(
                format!("{control}_{index}"),
                format!("group_{index}/{control}").into(),
            );
        }
    }
    for index in 0..8 {
        for (id, stock) in party_row_ids(index) {
            party.insert(id, stock.into());
        }
    }
    for (window, ids) in [
        ("quest_viewer", viewer),
        ("quest_reward", reward),
        ("party", party),
    ] {
        windows.insert(window.into(), Value::Table(fields([("ids", Value::Table(ids))])));
    }
    Ok(values)
}

fn help_topics(
    context: &ConversionContext<'_>,
    report: &mut ServerReport,
    strings: &mut BTreeMap<String, String>,
) -> FormatResult<Vec<Table>> {
    let mut topics = Vec::new();
    let mut menu = BTreeSet::new();
    let mut medium = BTreeSet::new();
    let mut faq = None;
    // MAP-550's id ranges: large 1 – 999, medium 1001 – 9999, small 10001 – 19999, FAQ from 20001.
    for (table, offset, title, body, limit) in [
        ("Help_Large_Class", 0, 2, None, 999),
        ("Help_Medium_Class", 1000, 3, None, 8999),
        ("Help_Small_Class", 10_000, 3, Some(4), 9999),
        ("Faq", 20_000, 2, Some(3), 45_535),
    ] {
        for (key, row) in read(context.index, table)? {
            if key > limit {
                warn(
                    report,
                    table,
                    format!("MAP-550 dropped topic {key}: outside its id range"),
                );
                continue;
            }
            let id = i64::from(key) + offset;
            let parent = match offset {
                1000 => Some(number(&row, 2)).filter(|id| menu.contains(id)),
                10_000 => Some(1000 + number(&row, 2)).filter(|id| medium.contains(id)),
                20_000 => faq,
                _ => None,
            };
            if offset != 0 && parent.is_none() {
                warn(
                    report,
                    table,
                    format!("MAP-550 dropped topic {key}: missing parent"),
                );
                continue;
            }
            if offset == 0 && number(&row, 3) == 0 {
                menu.insert(id);
            }
            if offset == 1000 {
                medium.insert(id);
            }
            let kind = if offset == 0 && number(&row, 3) == 2 {
                faq = Some(id);
                "faq"
            } else if body.is_some() {
                "page"
            } else {
                "menu"
            };
            let prefix = format!("ko.help.{}.{key}", table.to_ascii_lowercase());
            let title_key = format!("{prefix}.title");
            strings.insert(title_key.clone(), stock_text(&row, title));
            let mut topic = fields([
                ("id", id.into()),
                ("kind", kind.into()),
                ("title", title_key.into()),
                ("order", key.into()),
            ]);
            if let Some(parent) = parent {
                topic.insert("parent".into(), parent.into());
            }
            if let Some(column) = body {
                let key = format!("{prefix}.body");
                strings.insert(key.clone(), stock_text(&row, column));
                topic.insert("body".into(), key.into());
            }
            topics.push(topic);
        }
    }
    Ok(topics)
}

/// MAP-585 (Q-1162): the party leader's symbol.
const LEADER_SYMBOL: &str = "symbol_us/s_0_3_0.dxt";
/// KOP-183: the two pictures of `nqp.intro`.
const INTRO_PICTURES: [&str; 2] = ["ui/co_startmission_01.dxt", "ui/co_startmission_02.dxt"];
/// MAP-543: the tables whose texts `rewrite_images` reads `<imagechange=PATH>` tags in.
const TEXT_TABLES: [&str; 9] = [
    "Quest_Talk",
    "Quest_Menu",
    "Quest_Guide",
    "Quest_Npc_Desc",
    "Seed_Msg",
    "Help_Large_Class",
    "Help_Medium_Class",
    "Help_Small_Class",
    "Faq",
];
const IMAGE_TAG: &str = "<imagechange=";

/// MAP-549: the quest map picture of a `Quest_Npc_Desc` zone (column 5).
fn map_picture(zone: i64) -> Option<String> {
    let picture = match zone {
        0 => "base",
        1 => "base_karus",
        2 => "base_elmorad",
        11 => "islant_karu",
        12 => "islant_elmo",
        21 => "moradon",
        22 => "dellos_ex",
        30 => "dellos",
        35 => "moradon_ex",
        61 => "warzone_a",
        62 => "warzone_b",
        63 => "warzone_c",
        71 => "cultivation_old",
        72 => "cultivation_new",
        _ => return None,
    };
    Some(format!("ui/quest_mini_map_{picture}.dxt"))
}

/// MAP-750 and MAP-761: a `Seed_Msg` row's emoticon (column 13), `emoticon_warsrart` read as `emoticon_warsrart1`.
fn emoticon(row: &[Cell]) -> String {
    let path = stock_text(row, 13);
    if path.eq_ignore_ascii_case("npcimg\\emoticon_warsrart.dxt") {
        "npcimg/emoticon_warsrart1.dxt".into()
    } else {
        path
    }
}

/// KOP-189: `UI\class_N.dxt`, the party and board class icons.
/// KOP-189 (Q-2426): the class pictures of the party and board rows, nation 2's four and then the other nation's. A
/// client with ten (2613's) numbers each nation's five, its Kurian last, so the other nation's start at 5; with eight
/// they start at 4.
fn class_pictures(ten: bool) -> impl Iterator<Item = i64> {
    let other = if ten { 5 } else { 4 };
    (0..4).chain(other..other + 4)
}

fn class_icon(number: i64) -> String {
    format!("ui/class_{number}.dxt")
}

/// The pictures the quest tables name: the `Quest_Image` pictures, the quest maps of the `Quest_Npc_Desc` zones, and
/// the `<imagechange=PATH>` pictures of the texts of `tables`.
fn quest_pictures(index: &crate::index::ClientIndex, tables: &[&str]) -> FormatResult<BTreeSet<String>> {
    let mut paths = BTreeSet::new();
    paths.extend(read(index, "Quest_Image")?.values().map(|row| stock_text(row, 2)));
    paths.extend(
        read(index, "Quest_Npc_Desc")?
            .values()
            .filter_map(|row| map_picture(number(row, 5))),
    );
    for table in tables {
        for row in read(index, table)?.values() {
            for column in 1..=row.len() {
                let text = stock_text(row, column);
                let mut remainder = text.as_str();
                while let Some((_, after)) = remainder.split_once(IMAGE_TAG) {
                    let Some((path, tail)) = after.split_once('>') else {
                        break;
                    };
                    paths.insert(path.to_owned());
                    remainder = tail;
                }
            }
        }
    }
    paths.retain(|path| !path.is_empty());
    Ok(paths)
}

/// CONV-076 (Q-2357): the pictures the quest set names, read from the quest source first (`ClientIndex::set_quests`).
pub(crate) fn quest_set_pictures(index: &crate::index::ClientIndex) -> FormatResult<BTreeSet<String>> {
    let set: Vec<&str> = TEXT_TABLES
        .into_iter()
        .filter(|table| {
            crate::index::QUEST_SET
                .iter()
                .any(|stock| stock.eq_ignore_ascii_case(&format!("data/{table}_us.tbl")))
        })
        .collect();
    quest_pictures(index, &set)
}

/// CONV-012: the pictures `write` looks up by asset ID, followed as references from the client NPC and quest tables:
/// the `Quest_Image` pictures (column 2, MAP-544), the quest maps of the `Quest_Npc_Desc` zones (MAP-549), the
/// `Seed_Msg` emoticons (MAP-750, MAP-761), the `<imagechange=PATH>` pictures of the MAP-543 texts, the class icons
/// (KOP-189), the party leader's symbol (MAP-585) and the introduction pictures (KOP-183).
pub(crate) fn texture_references(index: &crate::index::ClientIndex) -> FormatResult<BTreeSet<String>> {
    let mut paths = quest_pictures(index, &TEXT_TABLES)?;
    paths.extend(read(index, "Seed_Msg")?.values().map(|row| emoticon(row)));
    paths.extend((0..8).map(class_icon));
    paths.extend(
        [LEADER_SYMBOL]
            .into_iter()
            .chain(INTRO_PICTURES)
            .map(str::to_owned),
    );
    paths.retain(|path| !path.is_empty());
    Ok(paths)
}

fn rewrite_images(
    text: &mut String,
    context: &ConversionContext<'_>,
    report: &mut ServerReport,
) -> FormatResult<()> {
    const TAG: &str = IMAGE_TAG;
    if !text.contains(TAG) {
        return Ok(());
    }
    let mut remainder = text.as_str();
    let mut output = String::new();
    while let Some((before, after)) = remainder.split_once(TAG) {
        output.push_str(before);
        let Some((path, tail)) = after.split_once('>') else {
            output.push_str(TAG);
            remainder = after;
            break;
        };
        if let Some(id) = image(context, path, report)? {
            output.push_str("<image=");
            output.push_str(&id);
            output.push('>');
        }
        remainder = tail;
    }
    output.push_str(remainder);
    *text = output;
    Ok(())
}

type Strings = BTreeMap<String, String>;

/// The party result codes the engine prints as `party.result.<code>` (NQP-066).
/// Q-2588: `party.board.result.<action>`, written empty: the stock client prints none of them.
const BOARD_RESULTS: [&str; 4] = ["register", "update", "remove", "removed"];

const PARTY_RESULTS: [&str; 16] = [
    "ok",
    "declined",
    "blocked",
    "timeout",
    "self",
    "not_found",
    "busy",
    "pending",
    "full",
    "level",
    "nation",
    "zone",
    "region",
    "not_leader",
    "not_member",
    "not_allowed",
];

/// NQP-091: the message keys the engine fills with named arguments; a key ending in `.` stands for every key under it
/// (`reset.result.<code>`, `warp.result.<code>`, `party.member_removed.<reason>`, `party.refused.<code>`,
/// `party.board.result.<action>`).
pub(crate) const NQP_ARGUMENT_KEYS: &[&str] = &[
    "reset.result.",
    "warp.no_money",
    "warp.result.",
    "quests.progress.kill",
    "quests.progress.item",
    "quests.progress.title",
    "quests.journal.count",
    "quests.guide.too_high",
    "quests.guide.level",
    "quests.guide.page",
    "party.invited",
    "party.board.asked",
    "party.invite_sent",
    "party.invite_failed",
    "party.joined",
    "party.new_leader",
    "party.confirm_kick",
    "party.member_removed.",
    "party.refused.",
    "party.sign.seeking",
    "party.board.levels",
    "party.board.members",
    "party.board.result.",
];

/// MAP-557: the party strings written empty on purpose (the stock client prints none of them). MAP-673 (Q-1567):
/// `quests.tracker.full` copies 11809, an untranslated row the strings writer blanks.
pub(crate) fn written_empty_by_spec(key: &str) -> bool {
    key.strip_prefix("party.result.")
        .is_some_and(|code| PARTY_RESULTS.contains(&code))
        || matches!(key, "party.block.on" | "party.block.off" | "quests.tracker.full")
}

/// KOP-183: the quest viewer layout whose `btn_accept` and `btn_close` captions label the quest choices.
pub(crate) const QUEST_VIEWER: &str = "ui_us/co_quest_viewer_us.uif";

/// KOP-183 (Q-1504): the quest viewer layout's caption for `control`, from the layout's own literals among `strings`.
fn quest_viewer_caption(strings: &Strings, control: &str) -> Option<String> {
    let prefix = format!("{}.", crate::strings::layout_prefix(QUEST_VIEWER));
    strings
        .iter()
        .find(|(id, text)| {
            id.strip_prefix(&prefix).is_some_and(|path| {
                !path.ends_with(".__tooltip") && path.split('.').any(|part| part == control)
            }) && !text.is_empty()
        })
        .map(|(_, text)| text.clone())
}

/// MAP-198E (Q-2362): the text a look's strings give the quest choice label `id` (`ko.ui.quest_viewer.<control>`)
/// from the look's quest viewer layout, for a later base that has none.
pub(crate) fn quest_label_from(strings: &Strings, id: &str) -> Option<String> {
    let control = id.strip_prefix("ko.ui.quest_viewer.")?;
    ["btn_accept", "btn_close"]
        .contains(&control)
        .then(|| quest_viewer_caption(strings, control))
        .flatten()
}

/// MAP-555–558. Copy stock strings into the engine's message namespaces.
pub(crate) fn messages(
    ko: &mut Strings,
    later_2613: bool,
    report: &mut crate::report::Report,
) -> Vec<(&'static str, Strings)> {
    // KOP-183 (Q-1504): the accept and decline choices take the viewer's `btn_accept` and `btn_close` labels. The
    // literals' prefix is the one the layout's own literals were written under (Q-1565); a caption the converted
    // layout lacks fails the conversion rather than writing an empty label.
    let prefix = format!("{}.", crate::strings::layout_prefix(QUEST_VIEWER));
    // A client without the viewer layout at all (a partial or synthetic tree) has its missing file reported where
    // the layout is resolved; the labels are then written empty and reported here as absent (MAP-499A).
    let converted = ko.iter().any(|(id, _)| id.starts_with(&prefix));
    for control in ["btn_accept", "btn_close"] {
        let caption = quest_viewer_caption(ko, control);
        let id = format!("ko.ui.quest_viewer.{control}");
        let text = caption.unwrap_or_else(|| {
            if converted {
                report.errors.insert(crate::report::FileError {
                    file: QUEST_VIEWER.into(),
                    stage: crate::report::ErrorStage::Convert,
                    reason: format!("KOP-183: {id} has no `{control}` caption in the layout"),
                });
            } else {
                report.warnings.insert(crate::report::Warning {
                    file: QUEST_VIEWER.into(),
                    class: crate::report::WarningClass::Absent,
                    reason: format!("MAP-499A: {id} written empty; the client has no quest viewer layout"),
                });
            }
            String::new()
        });
        ko.insert(id, text);
    }
    let mappings: &[(&str, &[(&str, u32)])] = &[
        (
            "warp",
            &[
                ("no_money", 7612),
                ("result.ok", 6606),
                ("result.level", 6610),
                ("result.siege", 6612),
                ("result.war", 6611),
                ("result.points", 6613),
                ("result.level_range", 7657),
                ("result.not_allowed", 7659),
                ("result.cooldown", 6614),
                ("result.full", 7666),
            ],
        ),
        (
            "reset",
            &[
                ("result.not_enough_money", 6086),
                ("result.nothing_to_reset", 6087),
                ("result.class", 6090),
                ("result.equipped", 6112),
                ("result.level", 6086),
                ("result.ok", 12903),
            ],
        ),
        (
            "party",
            &[
                ("no_target", 7680),
                ("invite_sent", 3411),
                ("invited", 3415),
                ("blocked_self", 7605),
                ("joined", 3405),
                // Q-1141: refusals by the stock code each case gets (the stock server answers the first seven -1).
                ("refused.busy", 3409),
                ("refused.pending", 3409),
                ("refused.full", 3409),
                ("refused.self", 3409),
                ("refused.declined", 3409),
                ("refused.blocked", 3409),
                ("refused.timeout", 3409),
                ("refused.level", 3408),
                ("refused.nation", 3407),
                ("refused.clan", 3416),
                ("refused.clan_zone", 3420),
                ("refused.zone", 3417),
                ("refused.not_found", 3418),
                ("refused.region", 3430),
                ("refused.not_leader", 3406),
                ("refused.not_member", 3406),
                ("refused.not_allowed", 3406),
                ("refused.other", 3406),
                // Q-1433: the kick question is 3402 (with the member's name), the disband question 3401.
                ("confirm_kick", 3402),
                ("confirm_disband", 3401),
                ("confirm_leave", 3403),
                ("disbanded.leader", 3404),
                ("disbanded.too_few", 3404),
                ("disbanded.leader_left", 3404),
                ("disbanded.gm", 3404),
                ("disbanded.other", 3404),
                // Q-1144, Q-1433: removal lines use 3404, a zone change too (the stock server removes the member
                // before the zone change).
                ("removed.left", 3404),
                ("removed.kicked", 3404),
                ("removed.zone", 3404),
                ("removed.offline", 3404),
                // Q-1437: the stock server re-sends the new leader's record, which prints the join line.
                ("new_leader", 3405),
                ("invite_failed", 3412),
                ("locked", 3410),
                ("member_removed.left", 3414),
                ("member_removed.kicked", 3414),
                ("member_removed.zone", 3414),
                ("member_removed.offline", 3414),
                ("member_removed.other", 3414),
                ("sign.seeking", 6123),
                ("sign.recruiting", 8402),
                ("board.too_long", 7651),
                ("board.confirm_remove", 6301),
                ("board.declined", 3423),
                ("board.asked", 3422),
                ("board.ask_sent", 3424),
                ("board.ask_busy", 3425),
                // Q-2588: 2613's 15410 is a level band; its refusal is 15411.
                ("board.no_auto", if later_2613 { 15411 } else { 15410 }),
            ],
        ),
        (
            "quests",
            &[
                ("suffix_active", 7422),
                ("suffix_ready", 7423),
                ("progress.title", 7420),
                ("progress.items_done", 7419),
                ("progress.kills_done", 7442),
                ("result.too_heavy", 7432),
                ("result.money_limit", 7433),
                ("result.no_space", 7434),
                ("help.faq_title", 7430),
                ("help.none", 7431),
                ("guide.too_high", 10100),
                ("journal.count", 7447),
                ("tracker.full", 11809),
            ],
        ),
    ];
    let mut absent = BTreeSet::new();
    let mut groups: Vec<_> = mappings
        .iter()
        .map(|&(name, aliases)| {
            let rows: Strings = aliases
                .iter()
                .map(|&(alias, id)| {
                    let key = format!("ko.text.{id}");
                    let text = ko.entry(key.clone()).or_insert_with(|| {
                        absent.insert(key);
                        String::new()
                    });
                    // MAP-555 and MAP-557 (Q-1565): the strings writer names the texts' directives (6123, 3422,
                    // 7612, 6606, 6610).
                    let mut value = text.clone();
                    if !text.is_empty() {
                        // MAP-557 (Q-1144, Q-1433, Q-1437): these stock lines follow the name.
                        if name == "party"
                            && matches!(
                                alias,
                                "invited"
                                    | "invite_failed"
                                    | "invite_sent"
                                    | "joined"
                                    | "new_leader"
                                    | "member_removed.left"
                                    | "member_removed.kicked"
                                    | "member_removed.zone"
                                    | "member_removed.offline"
                                    | "member_removed.other"
                            )
                        {
                            value.insert_str(0, "{name}");
                        }
                        if (name, alias) == ("quests", "journal.count") {
                            value.insert_str(0, "{count:int}");
                        }
                    }
                    (format!("{name}.{alias}"), value)
                })
                .collect();
            (name, rows)
        })
        .collect();
    // MAP-557 (Q-1144): the stock client prints none of these lines; an empty party string prints no line (NQP-066).
    let party = &mut groups
        .iter_mut()
        .find(|group| group.0 == "party")
        .expect("party aliases")
        .1;
    for key in ["block.on", "block.off"]
        .into_iter()
        .map(str::to_owned)
        .chain(PARTY_RESULTS.iter().map(|code| format!("result.{code}")))
        // Q-2588: the board's results, which the stock client prints none of.
        .chain(
            BOARD_RESULTS
                .iter()
                .map(|action| format!("board.result.{action}")),
        )
    {
        party.insert(format!("party.{key}"), String::new());
    }
    let quests = &mut groups.last_mut().expect("quest aliases").1;
    for (key, value) in [
        // MAP-558: the page as the stock client formats it. The other three are the stock program's (`program_text`);
        // these are MAP-558's fallbacks of our own for when the program gives none (Q-2530).
        ("quests.progress.kill", "{name}: {done}/{count}"),
        ("quests.progress.item", "{name}: {done}/{count}"),
        ("quests.guide.page", "{page:int} / {pages:int}"),
        ("quests.guide.level", "Lv. {level:int}  Exp. {percent:int}%"),
    ] {
        quests.insert(key.into(), value.into());
    }
    for key in absent {
        report.warnings.insert(crate::report::Warning {
            file: "data/texts_us.tbl".into(),
            class: crate::report::WarningClass::Absent,
            reason: format!("MAP-499A missing {key}"),
        });
    }
    groups
}

fn sanitize_quest_references(
    package: &mut Package,
    report: &mut ServerReport,
    portraits: &BTreeSet<i64>,
) -> FormatResult<()> {
    use crate::asset::ValidatedAsset;
    use cs_pack_core::AssetKind;

    let items = crate::server::item_table(package, "items")?;
    // ITM-002A (Q-2198): an item number, variant included, is written as stored unless it is unknown by ITM-002.
    let unpackable_item = |entry: &Value| -> Option<u32> {
        let id = u32::try_from(entry.get("item")?.as_integer()?).ok()?;
        items
            .as_ref()
            .filter(|table| !crate::server::resolves_item_number(Some(table), id))
            .map(|_| id)
    };
    let mut variants = BTreeMap::new();
    // MAP-547 (CONV-076, Q-2357): each unknown item once, with the quests that need or give it.
    let mut unknown: BTreeMap<u32, BTreeSet<u32>> = BTreeMap::new();
    for name in ["quest_steps", "quests"] {
        let mut rows = crate::profile::skill_tables::package_rows(package, name)?;
        rows.retain_mut(|row| {
            let id = row
                .get("id")
                .or_else(|| row.get("quest"))
                .and_then(Value::as_integer)
                .and_then(|id| u32::try_from(id).ok())
                .expect("quest table writer set the key");
            if name == "quest_steps" {
                if let Some(item) = row
                    .get("needs")
                    .and_then(Value::as_array)
                    .into_iter()
                    .flatten()
                    .find_map(unpackable_item)
                {
                    unknown.entry(item).or_default().insert(id);
                    return false;
                }
                let variant = variants.entry(id).or_insert(0_usize);
                row.insert(
                    "variant".into(),
                    i64::try_from(*variant).expect("variant <= 15").into(),
                );
                *variant += 1;
            } else if !variants.contains_key(&id) && !crate::server::quests::is_own_beginner_quest(row) {
                warn(
                    report,
                    name,
                    format!(
                        "MAP-547 quest {id} has no variants with representable requirements; quest omitted"
                    ),
                );
                return false;
            }
            if let Some(portrait) = row.get("portrait").and_then(Value::as_integer)
                && portrait != 0
                && !portraits.contains(&portrait)
            {
                warn(
                    report,
                    name,
                    format!("MAP-544 quest {id} has missing portrait {portrait}"),
                );
                row.remove("portrait");
            }
            // MAP-544 (Q-2620): a giver entry's own portrait that is missing goes, as the quest's does.
            for giver in row
                .get_mut("giver")
                .and_then(Value::as_array_mut)
                .into_iter()
                .flatten()
                .filter_map(Value::as_table_mut)
            {
                if let Some(portrait) = giver.get("portrait").and_then(Value::as_integer)
                    && portrait != 0
                    && !portraits.contains(&portrait)
                {
                    warn(
                        report,
                        name,
                        format!("MAP-544 quest {id} has a giver with missing portrait {portrait}"),
                    );
                    giver.remove("portrait");
                }
            }
            if let Some(rewards) = row.get_mut("rewards").and_then(Value::as_array_mut) {
                rewards.retain(|entry| {
                    if let Some(item) = unpackable_item(entry) {
                        unknown.entry(item).or_default().insert(id);
                        return false;
                    }
                    true
                });
            }
            true
        });
        package.replace(ValidatedAsset::toml(
            &format!("tables/{name}.toml"),
            AssetKind::Table,
            Role::Both,
            &fields([(
                "row",
                rows.into_iter().map(Value::Table).collect::<Vec<_>>().into(),
            )]),
        )?)?;
    }
    for (item, quests) in unknown {
        let noun = if quests.len() == 1 { "quest" } else { "quests" };
        let quests = quests.iter().map(u32::to_string).collect::<Vec<_>>().join(", ");
        warn(
            report,
            "quest_steps",
            format!(
                "MAP-547 (ITM-002A, CONV-076): item {item} is unknown; {noun} {quests} lose the variants that need it \
                 and their rewards of it"
            ),
        );
    }
    report.quest_helper_rows.retain(|id, _| variants.contains_key(id));
    report.quest_variants = variants;
    Ok(())
}

/// KOP-189 (51o §4.6.2): the eight class rows, nation 2's four and then the other rows, which hold any nation: each its
/// classes, its nations and its group. In each the warrior, rogue and mage rows list their base and master classes, and
/// the priest row, last, holds every other class.
pub(crate) fn class_rows() -> Vec<(Vec<i64>, Vec<i64>, i64)> {
    [vec![2], vec![]]
        .into_iter()
        .flat_map(|nations| {
            (0..4).map(move |group| {
                let classes = if group < 3 {
                    [100, 200]
                        .into_iter()
                        .flat_map(|base| [base + 1 + group, base + 5 + 2 * group, base + 6 + 2 * group])
                        .collect()
                } else {
                    Vec::new()
                };
                (classes, nations.clone(), group)
            })
        })
        .collect()
}
fn bind_client_assets(
    context: &ConversionContext<'_>,
    report: &mut ServerReport,
    strings: &mut Strings,
    package: &mut Package,
) -> FormatResult<()> {
    use crate::asset::ValidatedAsset;
    use cs_pack_core::AssetKind;

    let path = "profile/ui/quests_party.toml";
    let mut profile: Table = toml::from_slice(
        &package
            .asset(&path.parse()?)
            .ok_or("missing quests and party client values")?
            .bytes,
    )?;
    let nqp = profile["nqp"].as_table_mut().expect("nqp profile group");
    // KOP-189 (51o §4.6.2): the engine draws the first row whose `classes` and `nations` both hold the member's, an
    // empty list holding any. Nation 2's rows come first; the other rows hold any nation. In each nation the warrior,
    // rogue and mage rows list their base and master classes, and the priest row, last, holds every other class.
    // The board's rows go by `board.class_lines` group (KOP-190) in the same order. A skipped row would hand its
    // members to a later row, so if any of the eight pictures is missing no rows are written and one warning names
    // the missing pictures (Q-1902).
    let ten = texture::referenced_asset_id(context, &class_icon(9), None)?.is_some();
    let mut pictures = Vec::new();
    let mut missing = Vec::new();
    for number in class_pictures(ten) {
        let path = class_icon(number);
        match texture::referenced_asset_id(context, &path, None)? {
            Some(id) => pictures.push(id.to_string()),
            None => missing.push(path),
        }
    }
    if missing.is_empty() {
        let mut party_icons = Vec::new();
        let mut board_icons = Vec::new();
        // `pictures` holds each nation's four in turn, whatever the client's numbers (Q-2426).
        for (at, (classes, nations, group)) in class_rows().into_iter().enumerate() {
            let asset = &pictures[at];
            party_icons.push(Value::Table(fields([
                ("image", asset.clone().into()),
                ("classes", classes.into()),
                ("nations", nations.clone().into()),
            ])));
            board_icons.push(Value::Table(fields([
                ("image", asset.clone().into()),
                ("group", group.into()),
                ("nations", nations.clone().into()),
            ])));
        }
        nqp["party"]
            .as_table_mut()
            .expect("party values")
            .insert("class_icons".into(), party_icons.into());
        nqp["board"]
            .as_table_mut()
            .expect("board values")
            .insert("class_icons".into(), board_icons.into());
    } else {
        warn(
            report,
            "npc images",
            format!(
                "KOP-189 missing class icon pictures {}: no party or board class icon rows (Q-1902)",
                missing.join(", ")
            ),
        );
    }
    // MAP-585 (Q-1162): `s_0_3_0.dxt` is converted as `ko/symbol/party_leader`.
    if let Some(path) = context.parsed.keys().find(|path| path.as_str() == LEADER_SYMBOL)
        && let Some(leader) = image(context, path, report)?
    {
        nqp["party"]
            .as_table_mut()
            .expect("party values")
            .insert("leader_symbol".into(), leader.into());
    }
    let [left, right] = INTRO_PICTURES;
    let left = image(context, left, report)?;
    let right = image(context, right, report)?;
    if let (Some(left), Some(right)) = (left, right) {
        nqp.insert(
            "intro".into(),
            Value::Table(fields([
                ("quest", 500.into()),
                ("text", "ko.text.7350".into()),
                ("left", left.into()),
                ("right", right.into()),
                ("rate", 0.12.into()),
                ("hold", 2.into()),
            ])),
        );
    }
    let talks = read(context.index, "Quest_Talk")?;
    let mut tabs = Vec::new();
    for (index, (tab, button, groups)) in [
        ("quests", "btn_questlist", &["group_questlist"][..]),
        (
            "help",
            "btn_help",
            &["group_help_menu", "group_help_sub_menu"][..],
        ),
        ("story", "btn_story", &[][..]),
        ("guide", "btn_questguide", &["group_questguide"][..]),
        ("options", "btn_option", &["group_help_menu", "group_option"][..]),
    ]
    .into_iter()
    .enumerate()
    {
        let mut talk = Vec::new();
        for (nation, offset) in [(1, 1), (2, 6)] {
            let id = u32::try_from(index).expect("five tabs") + offset;
            let text = format!("ko.quest_talk.{id}");
            if !strings.contains_key(&text) {
                warn(report, "Quest_Talk", format!("MAP-499A missing text {text}"));
                strings.insert(text.clone(), String::new());
            }
            talk.push(Value::Table(fields([
                ("nation", nation.into()),
                ("text", text.into()),
                ("portrait", talks.get(&id).map_or(0, |row| number(row, 3)).into()),
            ])));
        }
        tabs.push(Value::Table(fields([
            ("tab", tab.into()),
            ("button", button.into()),
            ("groups", groups.to_vec().into()),
            ("talk", talk.into()),
        ])));
    }
    nqp["helper"]
        .as_table_mut()
        .expect("helper values")
        .insert("tabs".into(), tabs.into());
    package.replace(ValidatedAsset::toml(
        path,
        AssetKind::Profile,
        Role::Client,
        &profile,
    )?)?;
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn kop_189_the_class_rows_follow_the_client_s_picture_numbers_q_2426() {
        assert_eq!(
            class_pictures(false).collect::<Vec<_>>(),
            [0, 1, 2, 3, 4, 5, 6, 7]
        );
        assert_eq!(class_pictures(true).collect::<Vec<_>>(), [0, 1, 2, 3, 5, 6, 7, 8]);
    }

    /// MAP-547 with ITM-002A (CONV-076, Q-2357): an item number the package's item table doesn't hold is listed once,
    /// with every quest that needs or gives it; the steps that need it go, as does each reward of it, and a quest left
    /// with no step goes too.
    #[test]
    fn conv_076_an_unknown_quest_item_is_listed_once_with_its_quests() {
        use crate::asset::ValidatedAsset;
        use cs_formats::table::{ColumnDef, IntType, ScalarType, Schema};
        use cs_pack_core::AssetKind;
        use ko_formats::server_export::ServerExport;
        let schema = Schema::new(vec![ColumnDef::scalar("id", ScalarType::int(IntType::U32)).key()]).unwrap();
        let entry = |item: i64| Value::Table(fields([("item", item.into()), ("count", 1.into())]));
        let step = |quest: i64, needs: Vec<Value>, rewards: Vec<Value>| {
            Value::Table(fields([
                ("quest", quest.into()),
                ("step", 1.into()),
                ("needs", needs.into()),
                ("rewards", rewards.into()),
            ]))
        };
        let table = |name: &str, rows: Vec<Value>| {
            ValidatedAsset::toml(
                &format!("tables/{name}.toml"),
                AssetKind::Table,
                Role::Both,
                &fields([("row", rows.into())]),
            )
            .unwrap()
        };
        let mut package = Package::default();
        package
            .add(vec![
                crate::items::compile_items(
                    "items",
                    Role::Both,
                    &schema,
                    vec![fields([("id", 100_000_000.into())])],
                )
                .unwrap(),
                table(
                    "quest_steps",
                    vec![
                        step(1, vec![entry(200_000_000)], Vec::new()),
                        step(
                            2,
                            vec![entry(100_000_000)],
                            vec![entry(200_000_000), entry(100_000_000)],
                        ),
                    ],
                ),
                table(
                    "quests",
                    vec![
                        Value::Table(fields([("id", 1.into())])),
                        Value::Table(fields([("id", 2.into())])),
                    ],
                ),
            ])
            .unwrap();
        let data = crate::server::ServerData::new(
            Default::default(),
            ServerExport {
                manifest: Default::default(),
                tables: BTreeMap::new(),
                maps: Vec::new(),
                quests: Vec::new(),
                unknown_files: Vec::new(),
                accepted_not_read: Default::default(),
                backup: None,
                findings: Vec::new(),
            },
            crate::server::NpcHostility::Literal,
        );
        let mut report = data.report();
        sanitize_quest_references(&mut package, &mut report, &BTreeSet::new()).unwrap();
        let report = serde_json::to_value(&report).unwrap();
        let reasons: Vec<&str> = report["findings"]
            .as_array()
            .unwrap()
            .iter()
            .filter_map(|finding| finding["reason"].as_str())
            .filter(|reason| reason.starts_with("MAP-547"))
            .collect();
        assert_eq!(
            reasons,
            [
                "MAP-547 quest 1 has no variants with representable requirements; quest omitted",
                "MAP-547 (ITM-002A, CONV-076): item 200000000 is unknown; quests 1, 2 lose the variants that need it \
                 and their rewards of it",
            ]
        );
        let steps = crate::profile::skill_tables::package_rows(&package, "quest_steps").unwrap();
        assert_eq!(steps.len(), 1);
        assert_eq!(steps[0]["rewards"].as_array().unwrap().len(), 1);
    }

    // KOP-190 (Q-1158): the party-wanted button registers a solo player as a seeker with Text 8402.
    #[test]
    fn kop_190_board_seek_message() {
        let values = values(true).unwrap();
        let seek = &values["nqp"]["board"]["seek_message"];
        assert_eq!(seek.as_str(), Some("ko.text.8402"));
        let schema = cs_profile::engine::profile_schema().unwrap();
        schema
            .entry("nqp.board.seek_message")
            .expect("nqp.board.seek_message is registered")
            .ty
            .from_toml(seek)
            .unwrap();
    }

    #[test]
    fn t_map_750_familiar_event_keeps_pet_levels_and_animation() {
        let mut row: Vec<_> = (0..27).map(|_| Cell::I32(0)).collect();
        row[4] = Cell::U8(255);
        row[5] = Cell::U8(255);
        row[25] = Cell::I32(104);
        row[26] = Cell::U8(20);
        let record = helper(1, &row, &BTreeSet::new(), &mut Strings::new()).unwrap();
        assert_eq!(record["event"].as_str(), Some("familiar_summoned"));
        assert_eq!(record["pet_levels"], vec![255, 255].into());
        // Q-1195: the stock clip index 20 becomes MAP-356's action number 1020.
        assert_eq!(record["pet_action"].as_integer(), Some(1020));
        row[26] = Cell::U8(0);
        let record = helper(1, &row, &BTreeSet::new(), &mut Strings::new()).unwrap();
        assert_eq!(record["pet_action"].as_integer(), Some(0));
    }

    #[test]
    fn t_map_550_helper_zone_filter_and_suppression() {
        let mut row: Vec<_> = (0..27).map(|_| Cell::I32(0)).collect();
        row[1] = Cell::U8(1);
        row[3] = Cell::U8(21);
        row[6] = Cell::U8(12);
        row[15] = Cell::String(b"<selfname>|example".to_vec());
        row[17] = Cell::String(b"example answer".to_vec());
        row[18] = Cell::U32(9);
        row[25] = Cell::I32(22);
        let mut strings = Strings::new();
        let portraits = BTreeSet::from([1, 2]);
        let mapped = helper(5, &row, &portraits, &mut strings).unwrap();
        assert_eq!(mapped["event"].as_str(), Some("zone_enter"));
        assert_eq!(mapped["key"].as_integer(), Some(210));
        assert_eq!(mapped["levels"], vec![0, 0].into());
        assert_eq!(
            mapped["answers"].as_array().unwrap()[0]["next"].as_integer(),
            Some(9)
        );
        assert_eq!(strings["ko.helper.5.text"], "{self}<br>example");
        assert_eq!(mapped["suppressed"].as_bool(), Some(false));
        // TST-044 (Q-1156): a milestone row with column 25 = 1 is kept, suppressed.
        row[24] = Cell::I16(1);
        row[25] = Cell::I32(28);
        let suppressed = helper(5, &row, &portraits, &mut strings).unwrap();
        assert_eq!(suppressed["event"].as_str(), Some("milestone"));
        assert_eq!(suppressed["suppressed"].as_bool(), Some(true));
    }

    #[test]
    fn t_map_549_location_points_mirror_z_and_keep_template_namespace() {
        let mut row: Vec<_> = (0..14).map(|_| Cell::I32(0)).collect();
        row[1] = Cell::U32(17);
        row[2] = Cell::U8(1);
        row[4] = Cell::I32(21);
        row[5] = Cell::U8(2);
        row[6] = Cell::String(b"Example location".to_vec());
        row[8] = Cell::U32(7);
        row[10] = Cell::I32(24);
        row[11] = Cell::I32(31);
        let mut strings = Strings::new();
        let place = location(
            6,
            &row,
            &BTreeSet::from([100_017]),
            &BTreeSet::from([7]),
            &mut strings,
        );
        assert_eq!(place["template"].as_integer(), Some(100_017));
        assert_eq!(place["portrait"].as_integer(), Some(100_007));
        assert_eq!(place["zone"].as_integer(), Some(210));
        let points = place["points"].as_array().unwrap();
        assert_eq!(points.len(), 1);
        assert_eq!(points[0]["z"].as_integer(), Some(-31));
        assert_eq!(strings["ko.quest_place.6.name"], "Example location");
    }

    // TST-044 (Q-1348): MAP-549's `map_mark` is column 3 ≠ 0 (the world map), `show_point` column 3 = 1 (the quest
    // map).
    #[test]
    fn map_549_map_mark_is_column_3_not_zero_q_1348() {
        let mut row: Vec<_> = (0..14).map(|_| Cell::I32(0)).collect();
        row[1] = Cell::U32(17);
        row[5] = Cell::U8(2);
        for (column_3, show_point, map_mark) in [(0, false, false), (1, true, true), (2, false, true)] {
            row[2] = Cell::U8(column_3);
            let place = location(6, &row, &BTreeSet::new(), &BTreeSet::new(), &mut Strings::new());
            assert_eq!(place["show_point"].as_bool(), Some(show_point), "{column_3}");
            assert_eq!(place["map_mark"].as_bool(), Some(map_mark), "{column_3}");
        }
    }

    // TST-044 (Q-1141, Q-1144): MAP-556 and MAP-557 map each refusal by its stock code and silence the lines the
    // stock client never prints. TST-044 (Q-1433, Q-1437): the stock lines MAP-557 now names.
    #[test]
    fn map_557_party_refusals_follow_stock_codes_and_silent_lines() {
        let mut ko: Strings = [
            (3409, "busy"),
            (3412, " not invited"),
            (3416, "clan"),
            (3417, "zone"),
        ]
        .into_iter()
        .chain([
            (3404, "removed"),
            (3405, " joined"),
            (3411, " invited"),
            (3414, " quit"),
            (3401, "disband?"),
            (3402, "kick {name}?"),
            (3418, "missing"),
            (3420, "clan zone"),
            (12903, "reset"),
        ])
        .map(|(id, text)| (format!("ko.text.{id}"), text.into()))
        .collect();
        let mut report = crate::report::Report::new(Default::default(), Default::default(), BTreeMap::new());
        let groups: BTreeMap<_, _> = messages(&mut ko, false, &mut report).into_iter().collect();
        let party = &groups["party"];
        // Q-2588: the board's results are empty, and 2613 takes its refusal from 15411.
        for action in ["register", "update", "remove", "removed"] {
            assert_eq!(party[&format!("party.board.result.{action}")], "", "{action}");
        }
        let mut later = ko.clone();
        later.insert("ko.text.15410".into(), "band".into());
        later.insert("ko.text.15411".into(), "no auto".into());
        let later: BTreeMap<_, _> = messages(&mut later, true, &mut report).into_iter().collect();
        assert_eq!(later["party"]["party.board.no_auto"], "no auto");
        for code in [
            "busy", "pending", "full", "self", "declined", "blocked", "timeout",
        ] {
            assert_eq!(party[&format!("party.refused.{code}")], "busy", "{code}");
        }
        assert_eq!(party["party.refused.clan"], "clan");
        assert_eq!(party["party.refused.clan_zone"], "clan zone");
        assert_eq!(party["party.refused.zone"], "zone");
        assert_eq!(party["party.refused.not_found"], "missing");
        assert_eq!(party["party.removed.kicked"], "removed");
        // Q-1433, Q-1437: a zone change prints 3404; the join, invite, leader and member-left lines follow the name;
        // the kick question is 3402, the disband question 3401.
        assert_eq!(party["party.removed.zone"], "removed");
        assert_eq!(party["party.new_leader"], "{name} joined");
        assert_eq!(party["party.joined"], "{name} joined");
        assert_eq!(party["party.invite_sent"], "{name} invited");
        assert_eq!(party["party.member_removed.left"], "{name} quit");
        assert_eq!(party["party.member_removed.zone"], "{name} quit");
        assert_eq!(party["party.confirm_kick"], "kick {name}?");
        assert_eq!(party["party.confirm_disband"], "disband?");
        assert_eq!(party["party.block.on"], "");
        assert_eq!(party["party.result.full"], "");
        assert_eq!(party["party.invite_failed"], "{name} not invited");
        assert_eq!(groups["reset"]["reset.result.ok"], "reset");
        // MAP-558 (Q-2530): the guide's page line, as the stock client formats it, and the fallbacks of the others.
        let quests = &groups["quests"];
        assert_eq!(quests["quests.guide.page"], "{page:int} / {pages:int}");
        assert_eq!(
            quests["quests.guide.level"],
            "Lv. {level:int}  Exp. {percent:int}%"
        );
        assert_eq!(quests["quests.progress.kill"], "{name}: {done}/{count}");
        assert_eq!(quests["quests.progress.item"], "{name}: {done}/{count}");
    }

    // TST-044 (Q-1504): KOP-183's quest choice label keys: the viewer's accept and close buttons, the quest menu's
    // completion and more-quests labels (texts 4230 and 4160).
    #[test]
    fn kop_183_quest_choice_labels_q_1504() {
        let quests: Table = toml::from_str(include_str!("../server/quests_party.toml")).unwrap();
        let quests = &quests["quests"];
        assert_eq!(
            quests["label_accept"].as_str(),
            Some("ko.ui.quest_viewer.btn_accept")
        );
        assert_eq!(
            quests["label_decline"].as_str(),
            Some("ko.ui.quest_viewer.btn_close")
        );
        assert_eq!(quests["label_complete"].as_str(), Some("ko.quest_menu.4230"));
        let values = values(true).unwrap();
        assert_eq!(
            values["nqp"]["quests"]["more"].as_str(),
            Some("ko.quest_menu.4160")
        );
        // The labels' values: `kop_183_quest_viewer_labels_are_the_layout_captions_q_1565` (kinds/strings.rs).
    }

    // Q-1775 (53, NQP-050): quest strips take the `quest` style: `nqp.notice.style` is its index in the converted
    // `wkc.strip.styles`, with or without the generated nations, and passes the engine's schema type.
    #[test]
    fn q_1775_quest_notices_use_the_quest_strip_style() {
        let war: Table = toml::from_str(include_str!("../server/war_ui.toml")).unwrap();
        let styles: Vec<_> = war["wkc"]["strip"]["styles"]
            .as_array()
            .unwrap()
            .iter()
            .map(|style| style.as_str().unwrap())
            .collect();
        let quest = styles.iter().position(|style| *style == "quest").unwrap() as i64;
        assert_eq!(quest, 1);
        let schema = cs_profile::engine::profile_schema().unwrap();
        for has_nations in [true, false] {
            let values = values(has_nations).unwrap();
            let style = &values["nqp"]["notice"]["style"];
            assert_eq!(style.as_integer(), Some(quest));
            schema
                .entry("nqp.notice.style")
                .unwrap()
                .ty
                .from_toml(style)
                .unwrap();
        }
    }

    // TST-044 (Q-1145, Q-1152): KOP-181's recruiting threshold and KOP-187's helper mute and queue rules.
    #[test]
    fn kop_181_kop_187_recruit_and_helper_queue_values() {
        let values = values(true).unwrap();
        let nqp = &values["nqp"];
        assert_eq!(nqp["party"]["recruit_at"].as_integer(), Some(2));
        assert_eq!(nqp["helper"]["always"].as_array().map(Vec::len), Some(0));
        let queued: Vec<_> = nqp["helper"]["once_queued"]
            .as_array()
            .unwrap()
            .iter()
            .map(|event| event.as_str().unwrap())
            .collect();
        assert_eq!(queued.len(), 20);
        assert!(queued.contains(&"lunar_notice") && queued.contains(&"familiar_idle"));
        assert!(!queued.contains(&"greeting") && !queued.contains(&"level_up"));
        let schema = cs_profile::engine::profile_schema().unwrap();
        for (key, value) in [
            ("nqp.helper.once_queued", &nqp["helper"]["once_queued"]),
            ("nqp.party.recruit_at", &nqp["party"]["recruit_at"]),
        ] {
            schema.entry(key).unwrap().ty.from_toml(value).unwrap();
        }
    }

    // TST-044 (Q-1976, Q-1982): KOP-190's `nqp.party.join_recruit` and `nqp.party.join_self_first` are each written
    // true when the pinned engine declares it, and otherwise left out and reported as waiting with its value.
    #[test]
    fn kop_190_join_recruit_q_1976_join_self_first_q_1982() {
        let values = values(true).unwrap();
        let waiting = waiting().unwrap();
        let schema = cs_profile::engine::profile_schema().unwrap();
        for field in ["join_recruit", "join_self_first"] {
            let key = format!("nqp.party.{field}");
            let written = values["nqp"]["party"].get(field);
            match schema.entry(&key) {
                Some(entry) => {
                    assert_eq!(written, Some(&Value::Boolean(true)), "{key}");
                    entry.ty.from_toml(written.unwrap()).unwrap();
                    assert!(!waiting.contains_key(&key), "{key}");
                }
                None => {
                    assert_eq!(written, None, "{key}");
                    assert_eq!(waiting.get(&key), Some(&Value::Boolean(true)), "{key}");
                }
            }
        }
    }

    // TST-044 (Q-1143, Q-1148, Q-1151, Q-1152, Q-1154, Q-1157, Q-1373): the KOP-185 to KOP-189 and MAP-554 to
    // MAP-556 values the engine declares; each passes its schema type.
    #[test]
    fn kop_187_kop_189_audit_values() {
        let values = values(true).unwrap();
        let nqp = &values["nqp"];
        let expected: Table = toml::from_str(
            r#"
"nqp.dialogue.plate_title" = true
"nqp.popup.max_time" = 30
"nqp.popup.max_time_helper" = 60
"nqp.popup.helper_colour" = 0xff000000
"nqp.reset.colour" = 0xffff3b3b
"nqp.warp.colour" = 0xffffff00
"nqp.warp.no_money_colour" = 0xffff3b3b
"nqp.party.line_colour" = 0xffffffff
"nqp.party.blocked_colour" = 0xffff3b3b
"nqp.party.name_effect" = "drop"
"nqp.helper.removes" = [{ event = "respawn", removes = "hp_low" }]
"nqp.helper.item_services" = ["ko_upgrade"]
"#,
        )
        .unwrap();
        let schema = cs_profile::engine::profile_schema().unwrap();
        for (key, value) in &expected {
            let written = key
                .split('.')
                .skip(1)
                .try_fold(nqp, |value, part| value.get(part))
                .unwrap_or_else(|| panic!("{key} is not written"));
            assert_eq!(written, value, "{key}");
            schema.entry(key).unwrap().ty.from_toml(written).unwrap();
        }
        let texts = nqp["object"]["texts"].as_array().unwrap();
        let switch = texts
            .iter()
            .find(|row| row["service"].as_str() == Some("switch"))
            .expect("MAP-554 switch row");
        assert_eq!(switch["text"].as_str(), Some("ko.text.1005"));
        assert_eq!(switch["colour"].as_integer(), Some(0xff00ff00));
        schema
            .entry("nqp.object.texts")
            .unwrap()
            .ty
            .from_toml(&nqp["object"]["texts"])
            .unwrap();
    }

    /// MAP-554 (Q-1574): a gate of another nation answers `nation`, shown with the refused-gate line 1004, green like
    /// the other object texts; the list passes the engine's declared type.
    #[test]
    fn map_554_gate_nation_text_q_1574() {
        let values = values(true).unwrap();
        let texts = &values["nqp"]["object"]["texts"];
        let rows: Vec<_> = texts
            .as_array()
            .unwrap()
            .iter()
            .filter(|row| row["service"].as_str() == Some("warp"))
            .map(|row| {
                (
                    row["code"].as_str().unwrap(),
                    row["text"].as_str().unwrap(),
                    row["colour"].as_integer().unwrap(),
                )
            })
            .collect();
        assert_eq!(
            rows,
            [
                ("failed", "ko.text.1004", 0xff00ff00),
                ("nation", "ko.text.1004", 0xff00ff00)
            ]
        );
        let schema = cs_profile::engine::profile_schema().unwrap();
        schema
            .entry("nqp.object.texts")
            .unwrap()
            .ty
            .from_toml(texts)
            .unwrap();
    }

    #[test]
    fn t_map_542_554_kop_190_controls_and_object_angles() {
        let values = values(true).unwrap();
        let windows = &values["nqp"]["windows"];
        assert_eq!(
            windows["quest_reward"]["ids"]["area_3"].as_str(),
            Some("group_3/area")
        );
        assert_eq!(windows["party"]["ids"]["class_7"].as_str(), Some("a07"));
        let list = motions();
        let closed = &list[3];
        assert_eq!(closed["kind"].as_integer(), Some(2));
        assert_eq!(closed["open"].as_bool(), Some(false));
        // Q-1049: angles about y and z are negated by the model-frame X mirror, those about x kept.
        let angles = |row: &Table| -> Vec<f64> {
            row["parts"]
                .as_array()
                .unwrap()
                .iter()
                .map(|part| part["angle"].as_float().unwrap().to_degrees().round())
                .collect()
        };
        for (row, expected) in [
            (0, [-80.0, 80.0]),
            (1, [0.0, 0.0]),
            (2, [-90.0, 90.0]),
            (3, [-90.0, 90.0]),
            (4, [-45.0, 45.0]),
            (5, [45.0, -45.0]),
        ] {
            assert_eq!(angles(&list[row]), expected, "row {row}");
        }
        assert_eq!(closed["text_outdoor"].as_str(), Some("ko.text.1801"));
        assert_eq!(list[7]["visible"].as_bool(), Some(false));
    }

    /// MAP-554 (Q-1612): the lever's open row (kind 3, `open` true) prints 2801 indoors and outdoors (no
    /// `text_outdoor`); its closed row keeps `text_outdoor` 1801.
    #[test]
    fn map_554_open_lever_row_has_no_outdoor_text_q_1612() {
        let rows = motions();
        let lever = |open: bool| {
            rows.iter()
                .find(|row| row["kind"].as_integer() == Some(3) && row["open"].as_bool() == Some(open))
                .unwrap()
        };
        assert_eq!(lever(true)["text"].as_str(), Some("ko.text.2801"));
        assert!(lever(true).get("text_outdoor").is_none());
        assert_eq!(lever(false)["text_outdoor"].as_str(), Some("ko.text.1801"));
    }

    // MAP-761: a `Seed_Msg` row naming the missing `emoticon_warsrart` uses `emoticon_warsrart1`; other emoticons
    // (column 13) are kept.
    #[test]
    fn map_761_missing_emoticon_uses_warsrart1() {
        let row = |path: &str| {
            let mut row: Vec<_> = (0..14).map(|_| Cell::String(Vec::new())).collect();
            row[12] = Cell::String(path.as_bytes().to_vec());
            row
        };
        assert_eq!(
            emoticon(&row("NpcImg\\Emoticon_WarsRart.dxt")),
            "npcimg/emoticon_warsrart1.dxt"
        );
        assert_eq!(
            emoticon(&row("npcimg\\emoticon_smile.dxt")),
            "npcimg\\emoticon_smile.dxt"
        );
    }

    /// KOP-185, KOP-186 and KOP-188 (51o §3.16, 51r §1.7; Q-1148, Q-1439): the talk, party layer and dialogue
    /// window values.
    #[test]
    fn kop_185_kop_186_kop_188_dialogue_values() {
        crate::profile::assert_written(
            &values(true).unwrap(),
            r#"
            nqp.npc.ignore_types = [15]
            nqp.menu.page_size = 10
            nqp.dialogue.line_gap = 5
            nqp.dialogue.fit = true
            nqp.dialogue.plate_title = true
            nqp.dialogue.portrait_frame = 0.5
            nqp.popup.bottom = 41
            nqp.quests.skip_single = true
            nqp.prompt.escape = false
            nqp.party.layers = [{ kind = 1, suffix = "lasting" }, { kind = 2, suffix = "drop" }, { kind = 3, suffix = "slow" }]
            "#,
        );
    }
}
