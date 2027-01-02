//! MAP-630–635, MAP-638 and MAP-883–886 war assets.

use std::collections::{BTreeMap, BTreeSet};

use cs_pack_core::{AssetKind, Role};
use ko_formats::server_export::Severity;
use toml::{Table, Value};

use super::{
    ClientZoneRow, ServerData, ServerReport, integer,
    tables::{valid_row, write_source},
    zones::{ZoneNumbering, ZonesOutput},
};
use crate::{
    asset::{Target, ValidatedAsset},
    index::ClientIndex,
    plugin::FormatResult,
    writer::Package,
};

fn row<const N: usize>(fields: [(&str, Value); N]) -> Table {
    fields
        .into_iter()
        .map(|(name, value)| (name.into(), value))
        .collect()
}

// MAP-635 reserves rows 0 through 8 for the stock zone rules.
const ARENA_HOSTILITY: i32 = 9;
/// KOP-237: the duel's two point rectangles in 480's middle, for the challenger and the accepting target.
const DUEL_POINTS: &str = "[[120.0, -115.0, 120.0, -115.0], [135.0, -115.0, 135.0, -115.0]]";
/// KOP-237 (Q-2508): the point rectangle a clan challenge that only moves sends the other members to: the stock
/// server's, 1 m outside area 30. The two take the duel's points.
const MEMBERS_POINT: &str = "[128.0, -125.0, 128.0, -125.0]";

fn hostility() -> Vec<Table> {
    [
        ("never", "nation_zero"),
        ("other_nation", "other_nation"),
        ("all", "not_nation_npc"),
        ("not_clan", "not_nation_npc"),
        ("not_alliance", "not_nation_npc"),
        ("all", "all"),
        ("not_clan", "not_nation_npc"),
        ("not_clan", "not_nation_npc"),
        ("other_nation", "nation_zero"),
    ]
    .into_iter()
    .enumerate()
    .map(|(id, (players, npcs))| {
        row([
            ("id", (id as i64).into()),
            ("players", players.into()),
            ("npcs", npcs.into()),
            ("opponent", true.into()),
        ])
    })
    .chain([row([
        ("id", ARENA_HOSTILITY.into()),
        ("players", "not_team".into()),
    ])])
    .collect()
}

fn hostility_areas() -> Vec<Table> {
    [
        (38, "not_clan", "not_nation_npc", "zone"),
        (39, "not_clan", "not_nation_npc", "zone"),
        (42, "all", "all", "zone"),
        (50, "not_party", "all", "never"),
    ]
    .into_iter()
    .map(|(code, players, npcs, outside)| {
        row([
            ("code", code.into()),
            ("players", players.into()),
            ("npcs", npcs.into()),
            ("outside", outside.into()),
            ("friendly_npc_types", Value::Array(vec![15.into()])),
        ])
    })
    .collect()
}

fn board_sections() -> Vec<Table> {
    [
        ("King_Base", "King_", 1),
        ("WarHero_base", "WarHero_", 9),
        ("LadderRanking_base", "LadderRanking_", 10),
        ("ClanRanking_base", "ClanRanking_", 10),
        ("BattleKing_base", "BattleKing_", 9),
    ]
    .into_iter()
    .enumerate()
    .map(|(section, (group, prefix, rows))| {
        let mut result = row([
            ("section", (section as i64).into()),
            ("group", group.into()),
            ("prefix", prefix.into()),
            ("rows", rows.into()),
            ("numbered", (section != 0).into()),
        ]);
        if section == 4 {
            result.insert("value_text".into(), "ko.text.15901".into());
        }
        result
    })
    .collect()
}

pub(super) fn zone_columns(zone: &mut ClientZoneRow, neutral_town: bool) {
    let nation = match zone.id {
        10 => 1,
        20 => 2,
        _ => 0,
    };
    let town = zone.id == 210;
    let castle = zone.id == 300;
    zone.columns.extend(row([
        ("home_nation", nation.into()),
        ("hostility", (if town && neutral_town { 0 } else { 8 }).into()),
        ("trade_other_nations", town.into()),
        ("talk_other_nations", false.into()),
        ("tax_nation", nation.into()),
        ("tax_castle", i32::from(town || castle).into()),
        ("tax_town", i32::from(castle).into()),
    ]));
    // MAP-311 (Q-2087): 51k §3.5's town exception for guards, on KO zone 21 (converted 210) and every KO zone
    // whose id ÷ 10 is 5 (converted 500 to 590): a guard's NPC candidates are only NPCs of nation 0, and in zone 21
    // guards take no players (ZON-010). With 1534's group-3 NPC data this changes nothing.
    if town || (500..600).contains(&zone.id) {
        zone.columns
            .insert("guard_npc_targets".into(), "nation_zero".into());
    }
    if town {
        zone.columns.insert("guard_players".into(), false.into());
    }
}

pub(super) fn home_rectangle(x: f32, z: f32, width: f32, depth: f32) -> [f32; 4] {
    [
        x.min(x + width),
        -z.max(z + depth),
        x.max(x + width),
        -z.min(z + depth),
    ]
}

fn homes(data: &ServerData, zones: &ZonesOutput) -> Vec<Table> {
    let mut rows = Vec::new();
    for (zone, nation, prefix) in [(10u16, 1, "KarusZone"), (20, 2, "ElmoZone")] {
        if !zones.zone_servers.contains_key(&zone) {
            continue;
        }
        let mut areas = zones.home_areas.get(&zone).cloned().unwrap_or_default();
        if areas.is_empty() {
            let table = &data.export.tables["HOME"];
            if let Some(home) = table
                .rows
                .iter()
                .find(|home| integer(table, home, "Nation") == nation)
            {
                let [x, z, width, depth] = ["X", "Z", "LX", "LZ"]
                    .map(|suffix| integer(table, home, &format!("{prefix}{suffix}")) as f32);
                areas.push(home_rectangle(x, z, width, depth));
            }
        }
        for area in areas {
            rows.push(row([
                ("id", (rows.len() as i64 + 1).into()),
                ("nation", nation.into()),
                ("zone", i64::from(zone).into()),
                (
                    "area",
                    Value::Array(area.into_iter().map(|c| f64::from(c).into()).collect()),
                ),
            ]));
        }
    }
    rows
}

/// MAP-905: the server zone whose converted zone war 2 takes when 640 comes from server zone 64.
const SNOW_FALLBACK: u16 = 69;

/// KOP-220, KOP-229 (Q-2682): war 3's keys the pinned engine doesn't declare: a nation holding every monument for 15
/// minutes wins, else the higher score of captures (2 each, 10 more for the seventh), and the homelands' gates lead
/// into it; the result line is the client's own.
const ISLAND_WAITING: &str = r#"victory = ["hold_all", "score"]
score = "captured"
all_bonus = 10
hold_all_seconds = 900
gates = [610]
notices = { victory = { text = "ko.text.13020", kind = "war" } }"#;

fn war_definition(id: i32, name: &str, kind: &str, zone: u16) -> Table {
    row([
        ("id", id.into()),
        ("name", name.into()),
        ("kind", kind.into()),
        ("zones", Value::Array(vec![i64::from(zone).into()])),
    ])
}

fn steps(entries: &[(i32, &str, Option<&str>)]) -> Value {
    Value::Array(
        entries
            .iter()
            .map(|&(at, action, text)| {
                let mut step = row([("at", at.into()), ("action", action.into())]);
                step.extend(text.map(|text| ("text".into(), text.into())));
                Value::Table(step)
            })
            .collect(),
    )
}

/// War 1 in 610, or war 2 in `snow_zone` (MAP-630, MAP-905).
fn national_war(id: i32, snow_zone: u16, frontier: Option<u16>) -> Table {
    let (zone, name, kind) = if id == 1 {
        (610, "ko.war.name.national", "nation")
    } else {
        (snow_zone, "ko.war.name.snow", "event")
    };
    let mut war = war_definition(id, name, kind, zone);
    let victory = if id == 1 {
        &[
            "keepers",
            "captures",
            "fewer_lost",
            "fewer_dead",
            "not_last_winner",
        ][..]
    } else {
        &["fewer_dead"][..]
    };
    let mut closing = vec![(18, "decide", None)];
    if id == 1 {
        closing.push((18, "rewards", None));
    }
    closing.extend([
        (30, "announce_result", None),
        (48, "announce", Some("banish")),
        (60, "demote", None),
        (60, "banish", None),
    ]);
    if id == 2 {
        closing.push((60, "rewards", None));
    }
    closing.extend([(60, "despawn", None), (120, "end", None)]);
    war.extend(row([
        ("nations", Value::Array(vec![1.into(), 2.into()])),
        ("min_level", (if id == 1 { 20 } else { 0 }).into()),
        ("cap", (if id == 1 { 200 } else { 0 }).into()),
        ("commanders", (if id == 1 { 5 } else { 0 }).into()),
        ("reward_online", (id == 1).into()),
        (
            "victory",
            Value::Array(victory.iter().map(|&v| v.into()).collect()),
        ),
        ("closing", steps(&closing)),
        (
            "clear_on_open",
            Value::Array(frontier.map(|zone| i64::from(zone).into()).into_iter().collect()),
        ),
        (
            "notices",
            Value::Table(row([
                ("opened", "ko.war.opened".into()),
                ("victory", "ko.war.victory".into()),
                ("won", "ko.war.won".into()),
                ("lost", "ko.war.lost".into()),
                ("no_winner", "ko.war.closing".into()),
                ("banish", "ko.war.banish".into()),
            ])),
        ),
    ]));
    if id == 1 {
        war["notices"].as_table_mut().expect("war notices").extend(row([
            ("commanders", "ko.war.captains".into()),
            ("commander_killed", "ko.war.captain_killed".into()),
        ]));
    }
    war
}

const TEMPLE_NOTICES: [(&str, &str); 5] = [
    (
        "upcoming",
        "The temple event for levels {min_level}–{max_level} begins at {start}.",
    ),
    ("opened", "The temple event has begun."),
    ("monsters_appearing", "Monsters are appearing."),
    ("cleared", "The temple has been cleared. Well fought!"),
    ("cleared_or_over", "The temple event is over."),
];

/// The world program's notice wrapper; `{text}` is the wrapped notice. The original, when the server programs hold
/// it, is `ko.war.notice@wrapper` (`program_text`).
const NOTICE_WRAPPER: &str = "*** {text} ***";

fn wrap_notice(wrapper: &str, text: &str) -> String {
    wrapper.replace("{text}", text)
}

/// The gatekeeper notice of specials 90–93: it names a nation (`{nation}`, texts 11901 and 11902, filled in by
/// `keeper_texts` when the strings are written) and a fortress ordinal (`{fortress}`).
const GATEKEEPER_NOTICE: &str = "The {fortress} fortress keeper of {nation} has fallen to {name} of {clan}.";
const GATEKEEPER_NOTICES: [(i32, u32, &str); 4] = [
    (90, 11901, "1st"),
    (91, 11901, "2nd"),
    (92, 11902, "1st"),
    (93, 11902, "2nd"),
];

/// Fills each gatekeeper notice's `{nation}` with its nation's text (MAP-499A: empty when the table lacks it) and
/// `{fortress}` with its ordinal; `{clan}` and `{name}` stay for the engine.
pub(crate) fn keeper_texts(entries: &mut BTreeMap<String, String>) {
    for (special, nation, fortress) in GATEKEEPER_NOTICES {
        let key = format!("ko.war.keeper.{special}");
        let nation = entries
            .get(&format!("ko.text.{nation}"))
            .cloned()
            .unwrap_or_default();
        if let Some(text) = entries.get_mut(&key) {
            *text = text.replace("{nation}", &nation).replace("{fortress}", fortress);
        }
    }
}

fn temple_war(band: i32, min: i32, max: i32) -> Table {
    let mut war = war_definition(
        band + 3,
        if band == 2 {
            "ko.war.temple_low"
        } else {
            "ko.war.temple_high"
        },
        "event",
        550,
    );
    let notices = TEMPLE_NOTICES
        .iter()
        .map(|&(key, _)| {
            (
                key.into(),
                Value::Table(row([
                    ("text", format!("ko.war.temple.{key}").into()),
                    ("kind", "war".into()),
                ])),
            )
        })
        .collect();
    war.extend(row([
        ("min_level", min.into()),
        ("max_level", max.into()),
        ("joinable", false.into()),
        ("waves_after", 0.into()),
        ("max_minutes", 34.into()),
        ("victory", Value::Array(vec!["cleared".into()])),
        ("close_on_victory", true.into()),
        ("reward_online", true.into()),
        (
            "steps",
            steps(&[(300, "announce_zone", Some("ko.war.temple.monsters_appearing"))]),
        ),
        (
            "closing",
            steps(&[
                (0, "announce_zone", Some("ko.war.temple.cleared_or_over")),
                (0, "rewards", None),
                (60, "banish", None),
                (60, "despawn", None),
                (60, "end", None),
            ]),
        ),
        ("notices", Value::Table(notices)),
    ]));
    war
}

struct Wave {
    id: i32,
    band: i32,
    at: i32,
    template: i32,
    count: i32,
    position: [i32; 2],
    range: i32,
    stage: i32,
}

impl Wave {
    fn source(self) -> Table {
        row([
            ("id", self.id.into()),
            ("war", (self.band + 3).into()),
            ("at", self.at.into()),
            ("template", self.template.into()),
            ("count", self.count.into()),
            ("zone", 550.into()),
            ("x", f64::from(self.position[0]).into()),
            ("z", (-f64::from(self.position[1])).into()),
            ("range", f64::from(self.range).into()),
            ("stage", self.stage.into()),
        ])
    }
}

fn temple_waves(
    data: &ServerData,
    bands: &BTreeSet<i32>,
    report: &mut ServerReport,
) -> FormatResult<Vec<Table>> {
    let mut rows = Vec::new();
    let engine = cs_profile::engine::engine_tables()?;
    let schema = engine.get("war_waves").expect("pinned war wave declaration");
    if let Some(stock) = data.export.tables.get("MONSTER_CHALLENGE_SUMMON_LIST") {
        for source in &stock.rows {
            let get = |name| integer(stock, source, name);
            let (id, band, template) = (get("sIndex"), get("bLevel"), get("sSid"));
            if id < 0 {
                report.c6_row_warning(stock, source, "sIndex", "MAP-884: negative wave index skipped");
                continue;
            }
            if !bands.contains(&band) {
                report.c6_row_warning(stock, source, "bLevel", "MAP-884: wave band has no converted war");
                continue;
            }
            if !u32::try_from(template).is_ok_and(|id| data.template_keys.contains(&id)) {
                report.c6_row_warning(stock, source, "sSid", "MAP-884: wave template was not converted");
                continue;
            }
            let mapped = Wave {
                id,
                band,
                template,
                at: get("sTime"),
                count: get("sCount"),
                position: [get("sPosX"), get("sPosZ")],
                range: get("bRange"),
                stage: get("bStage"),
            }
            .source();
            if valid_row(schema, &mapped, stock, source, report)? {
                rows.push(mapped);
            }
        }
    }
    Ok(rows)
}

fn flag_objectives() -> Vec<Table> {
    [
        13015, 13006, 13009, 13010, 13011, 13014, 13005, 13007, 13008, 13012, 13013,
    ]
    .into_iter()
    .enumerate()
    .map(|(index, name)| {
        row([
            ("id", (30000 + index as i64).into()),
            ("war", 3.into()),
            ("index", (index as i64).into()),
            ("kind", "flag".into()),
            ("zone", 640.into()),
            ("points", (if index < 7 { 2 } else { 1 }).into()),
            ("name", format!("ko.text.{name}").into()),
            ("on_destroy", "none".into()),
        ])
    })
    .collect()
}

fn flag_areas(
    index: &ClientIndex,
    package: &Package,
    zone: &ClientZoneRow,
    objectives: &mut [Table],
) -> FormatResult<usize> {
    use cs_formats::{layout, zone::Zone};
    use ko_formats::tables::uis::UiTable;

    let Ok(file) = index.open("data/uis_us.tbl") else {
        return Ok(0);
    };
    let Ok(ui) = UiTable::read(file) else { return Ok(0) };
    let Some(asset) = package.asset(&zone.zone) else {
        return Ok(0);
    };
    let header = Zone::from_slice(&asset.bytes)?.header;
    let group = minimap_war_group()?;
    for source in ui
        .rows
        .iter()
        .filter(|row| matches!(row.nation, 1 | 2))
        .filter_map(|row| row.path(160))
        .filter(|path| !path.is_empty())
    {
        let Some(asset) = Target::Layout
            .asset_id(source)
            .ok()
            .and_then(|id| package.asset(&id))
        else {
            continue;
        };
        let layout = layout::read(&asset.bytes)?;
        let Some(map) = layout.root.find_path(group.split('/')) else {
            continue;
        };
        let Some(mapped) = map_flag_areas(map, [header.map_min, header.map_max], objectives) else {
            continue;
        };
        return Ok(mapped);
    }
    Ok(0)
}

/// MAP-634, MAP-905: flags 0–6's world areas in zone 640, from the client's minimap, for placing the monuments.
pub(super) fn island_areas(
    index: &ClientIndex,
    package: &Package,
    client_zones: &[ClientZoneRow],
) -> FormatResult<Vec<Option<[f32; 4]>>> {
    let Some(zone) = client_zones
        .iter()
        .find(|zone| zone.id == u32::from(super::island::ZONE))
    else {
        return Ok(Vec::new());
    };
    let mut objectives = flag_objectives();
    flag_areas(index, package, zone, &mut objectives)?;
    Ok(objectives
        .iter()
        .take(7)
        .map(|objective| {
            let area: Vec<f32> = objective
                .get("area")?
                .as_array()?
                .iter()
                .filter_map(|value| value.as_float().map(|value| value as f32))
                .collect();
            <[f32; 4]>::try_from(area).ok()
        })
        .collect())
}

/// MAP-639 (Q-1917): the minimap war row's `group`, the control whose `a{n:02}` children the flags are placed over.
fn minimap_war_group() -> FormatResult<String> {
    let profile: Table = toml::from_str(WAR_UI)?;
    profile["wkc"]["war_map"]
        .as_array()
        .into_iter()
        .flatten()
        .find(|row| row.get("window").and_then(Value::as_str) == Some("minimap"))
        .and_then(|row| row.get("group").and_then(Value::as_str))
        .map(str::to_owned)
        .ok_or_else(|| "MAP-639: the minimap war row has no group".into())
}

/// MAP-634 (Q-1917): the world `area` of flags 0–6 from the minimap's war group, whose `a00`–`a06` children are
/// authored over its `Img_WarMap` child (siblings, so their rectangles share the group's origin), mapped onto the
/// zone's `map_min`–`map_max` (`[min, max]`, each `[x, z]`). The number of flags given an area; `None` when the group
/// has no usable `Img_WarMap`.
fn map_flag_areas(
    map: &cs_formats::layout::LayoutNode,
    [map_min, map_max]: [[f32; 2]; 2],
    objectives: &mut [Table],
) -> Option<usize> {
    let image = map.find_child("Img_WarMap")?;
    let [left, top, right, bottom] = image.rect;
    let (width, height) = (
        f64::from(right) - f64::from(left),
        f64::from(bottom) - f64::from(top),
    );
    if width <= 0.0 || height <= 0.0 {
        return None;
    }
    let mut mapped = 0;
    for (n, row) in objectives.iter_mut().take(7).enumerate() {
        let Some(area) = map.find_child(&format!("a{n:02}")) else {
            continue;
        };
        let area = area
            .rect
            .into_iter()
            .enumerate()
            .map(|(i, pixel)| {
                let (reference, size) = if i % 2 == 0 { (left, width) } else { (top, height) };
                let fraction = ((f64::from(pixel) - f64::from(reference)) / size).clamp(0.0, 1.0);
                let axis = i % 2;
                (f64::from(map_min[axis]) + fraction * (f64::from(map_max[axis]) - f64::from(map_min[axis])))
                    .into()
            })
            .collect();
        row.insert("area".into(), Value::Array(area));
        mapped += 1;
    }
    Some(mapped)
}

pub(super) fn write(
    data: &ServerData,
    index: &ClientIndex,
    client_zones: &[ClientZoneRow],
    zones: &ZonesOutput,
    strings: &mut BTreeMap<String, String>,
    report: &mut ServerReport,
    package: &mut Package,
) -> FormatResult<()> {
    report.c6_find(
        Severity::Warning,
        std::path::Path::new("profile/war.toml"),
        0,
        None,
        r#"MAP-660: wars are unscheduled by default; optional KOP-221 schedule { war = 1, weekdays = [2, 5], start = "20:00", end = "00:00" }"#,
    );
    let mut definitions = Vec::new();
    let mut objectives = zones.keeper_objectives.clone();
    let mut profile = row([
        ("homes_closed", true.into()),
        ("notice_kind", "war".into()),
        ("list_separator", ", ".into()),
        ("commander_duty", 100.into()),
        ("command_audience", "commanders".into()),
        ("commander_entry", "ko.war.commander_entry".into()),
        (
            "objective_notice_kinds",
            Value::Array(vec!["war".into(), "public".into()]),
        ),
    ]);
    // KOP-237 (Q-2490, Q-2508): accepting a clan challenge only moves both clans to 480, as the stock server does:
    // the two to the duel's points and the other members to the stock point, where they walk to a ring. Without 480
    // the battle is fought in the arena rooms.
    let clan_battle = if zones.zone_servers.contains_key(&480) {
        let mut table: Table = toml::from_str(&format!(
            "places = {DUEL_POINTS}\nmembers_place = {MEMBERS_POINT}"
        ))?;
        table.insert("zones".into(), Value::Array(vec![480.into()]));
        table.insert("mode".into(), "move".into());
        table
    } else {
        row([(
            "zones",
            Value::Array(vec![510.into(), 520.into(), 530.into(), 540.into(), 550.into()]),
        )])
    };
    profile.insert("clan_battle".into(), Value::Table(clan_battle));
    profile.insert(
        "board".into(),
        Value::Table(row([(
            "sections",
            Value::Array(
                [
                    ("ruler", 1),
                    ("war_heroes:1", 9),
                    ("ranking:2", 10),
                    ("ranking:1", 10),
                    ("war_kills:1", 9),
                ]
                .into_iter()
                .enumerate()
                .map(|(section, (source, rows))| {
                    Value::Table(row([
                        ("section", (section as i64).into()),
                        ("source", source.into()),
                        ("rows", rows.into()),
                    ]))
                })
                .collect(),
            ),
        )])),
    );
    profile.insert(
        "points".into(),
        Value::Table(row([("min", 0.into()), ("max", 4_294_967_295_i64.into())])),
    );
    profile.insert(
        "report".into(),
        Value::Table(row([
            ("charge_max", 30.into()),
            ("consents", 3.into()),
            ("flag_days", 7.into()),
        ])),
    );
    for (war, zone) in [(1, 610), (2, 640), (3, 640), (4, 300), (5, 550), (6, 550)] {
        if !zones.zone_servers.contains_key(&zone) {
            report.c6_find(
                Severity::Warning,
                std::path::Path::new("profile/war.toml"),
                0,
                None,
                format!("MAP-630: war {war} omitted because zone {zone} was not converted"),
            );
        }
    }
    if zones.zone_servers.contains_key(&610) {
        definitions.push(national_war(1, 0, zones.frontier_zone));
    }
    if zones.zone_servers.contains_key(&640) {
        // MAP-905: war 2 keeps 640 only when it comes from server zone 111; else it takes server zone 69's.
        let snow = if zones.war_zone(111) == Some(640) {
            Some(640)
        } else {
            ZoneNumbering::map_stock_zone(SNOW_FALLBACK).filter(|zone| zones.zone_servers.contains_key(zone))
        };
        match snow {
            Some(zone) => definitions.push(national_war(2, zone, zones.frontier_zone)),
            None => report.c6_find(
                Severity::Warning,
                std::path::Path::new("profile/war.toml"),
                0,
                None,
                format!(
                    "MAP-905: war 2 is left out: zone 640 comes from server zone 64, and server zone {SNOW_FALLBACK} doesn't convert"
                ),
            ),
        }
        let mut flags = war_definition(3, "ko.text.11627", "nation", 640);
        flags.extend(row([
            ("nations", Value::Array(vec![1.into(), 2.into()])),
            ("min_level", 20.into()),
            ("cap", 200.into()),
            ("captures_needed", 6.into()),
            ("victory", Value::Array(vec!["captures".into(), "score".into()])),
            // KOP-220 (c): an hour at most.
            ("max_minutes", 60.into()),
            (
                "timer",
                Value::Table(row([
                    ("kind", 10.into()),
                    ("zones", Value::Array(vec![640.into()])),
                ])),
            ),
        ]));
        definitions.push(flags);
        // KOP-220, KOP-229 (Q-2682): what the pinned engine doesn't declare yet waits with its value.
        report
            .values_waiting
            .insert("war.3".into(), Value::Table(toml::from_str(ISLAND_WAITING)?));
        let mut objectives_640 = flag_objectives();
        let zone = client_zones
            .iter()
            .find(|zone| zone.id == 640)
            .expect("converted war zone has a client row");
        let mapped = flag_areas(index, package, zone, &mut objectives_640)?;
        if mapped < 7 {
            report.c6_find(
                Severity::Warning,
                std::path::Path::new("data/uis_us.tbl"),
                0,
                None,
                format!("MAP-634: {} minimap flag areas unavailable", 7 - mapped),
            );
        }
        // MAP-905: a flag with a monument is that monument: its kind, its link (the spawn's `objective`) and its
        // nation at the opening; each monument takes the template of its owner (`owner_templates`, waiting).
        let monuments = &zones.island.monuments;
        let mut owners: Vec<(u8, u32)> = monuments
            .iter()
            .map(|monument| (monument.nation, monument.template))
            .collect();
        owners.sort_unstable();
        owners.dedup_by_key(|(nation, _)| *nation);
        let mut owner_templates = Vec::new();
        for monument in monuments {
            let Some(flag) = objectives_640
                .iter_mut()
                .find(|row| row.get("index").and_then(Value::as_integer) == Some(i64::from(monument.index)))
            else {
                continue;
            };
            flag.insert("kind".into(), "monument".into());
            flag.insert("link".into(), i64::from(monument.link).into());
            flag.insert("nation".into(), i64::from(monument.nation).into());
            owner_templates.push(Value::Table(row([
                ("id", i64::from(monument.link).into()),
                (
                    "owner_templates",
                    Value::Array(
                        owners
                            .iter()
                            .map(|&(owner, template)| {
                                Value::Table(row([
                                    ("owner", i64::from(owner).into()),
                                    ("template", i64::from(template).into()),
                                ]))
                            })
                            .collect(),
                    ),
                ),
            ])));
        }
        if !owner_templates.is_empty() {
            report.values_waiting.insert(
                "war_objectives.owner_templates".into(),
                Value::Array(owner_templates),
            );
        }
        objectives.extend(objectives_640);
    }
    if zones.zone_servers.contains_key(&300) {
        let mut siege = war_definition(4, "ko.war.name.siege", "siege", 300);
        siege.extend(row([
            ("nations", Value::Array(vec![1.into(), 2.into()])),
            ("min_level", 0.into()),
            ("cap", 0.into()),
            ("max_minutes", 90.into()),
            ("victory", Value::Array(Vec::new())),
        ]));
        definitions.push(siege);
        let neutral_town = zones.zone_servers.contains_key(&210).then_some(210.into());
        profile.insert(
            "castle".into(),
            Value::Array(vec![Value::Table(row([
                ("id", 1.into()),
                ("name", "ko.war.name.siege".into()),
                ("war", 4.into()),
                (
                    "towns",
                    Value::Array(vec![
                        Value::Array(neutral_town.into_iter().collect()),
                        Value::Array(vec![300.into()]),
                    ]),
                ),
                ("rate_max", 20.into()),
                ("tax_max", 2_100_000_000.into()),
                ("fee_step", 10_000.into()),
                ("challengers", 10.into()),
                ("fee", 1_000_000.into()),
                ("rate_default", 10.into()),
                ("fee_zones", Value::Array(Vec::new())),
            ]))]),
        );
        // MAP-906 (KOP-236A): the castle's monument is its objective; the modes and the bases' keys wait.
        if zones.siege.monument.is_some() {
            objectives.push(row([
                ("id", i64::from(super::siege::MONUMENT_LINK).into()),
                ("war", 4.into()),
                ("index", i64::from(super::siege::MONUMENT_INDEX).into()),
                ("kind", "monument".into()),
                ("zone", 300.into()),
                ("name", "ko.war.name.siege".into()),
                ("link", i64::from(super::siege::MONUMENT_LINK).into()),
                ("on_destroy", "none".into()),
            ]));
            if let Some(castle) = profile
                .get_mut("castle")
                .and_then(Value::as_array_mut)
                .and_then(|castles| castles.first_mut())
                .and_then(Value::as_table_mut)
            {
                castle.insert("objective".into(), i64::from(super::siege::MONUMENT_INDEX).into());
            }
        }
        for (key, value) in super::siege::waiting(&zones.siege)? {
            report.values_waiting.insert(key, value);
        }
        let (word, text) = super::siege::PLANT_WORD;
        strings.insert(word.into(), text.into());
    }
    let mut bands = BTreeSet::new();
    if zones.zone_servers.contains_key(&550) {
        let schedule = data.export.tables.get("MONSTER_CHALLENGE");
        for band in [2, 3] {
            let bounds = schedule.and_then(|table| {
                table
                    .rows
                    .iter()
                    .find(|row| integer(table, row, "sIndex") == band - 1)
                    .map(|row| (integer(table, row, "bLevelMin"), integer(table, row, "bLevelMax")))
            });
            if let Some((min, max)) = bounds.filter(|&(min, max)| min <= max || max == 0) {
                definitions.push(temple_war(band, min, max));
                bands.insert(band);
            } else {
                report.c6_find(
                    Severity::Warning,
                    std::path::Path::new("MONSTER_CHALLENGE"),
                    0,
                    None,
                    format!("MAP-883: absent or invalid schedule row for band {band}"),
                );
            }
        }
    }
    let eligible_duels = zones
        .zone_servers
        .keys()
        .copied()
        .filter(|&zone| !matches!(zone, 300 | 480 | 610) && Some(zone) != zones.frontier_zone)
        .map(|id| i64::from(id).into())
        .collect();
    let mut duel: Table = toml::from_str(&format!("same_zone = true\nareas = {DUEL_POINTS}"))?;
    duel.insert("zones".into(), Value::Array(eligible_duels));
    // KOP-237 (Q-2490): accepting only moves the two to 480's middle (area 30), where nobody can be struck, and they
    // walk to a ring; `move` refuses a time limit beside it. Without 480 they fight where they stand, for 300 s.
    if zones.zone_servers.contains_key(&480) {
        duel.insert("arenas".into(), Value::Array(vec![480.into()]));
        duel.insert("mode".into(), "move".into());
    } else {
        duel.insert("max_seconds".into(), 300.into());
    }
    profile.insert("duel".into(), Value::Table(duel));
    // KOP-235 (Q-1192): the stock client never opens the map vote, so `ruler.map_vote` stays unset and war 1 stays
    // on 610; an operator who gives an NPC `feature = map_vote` sets it.
    profile.insert("ruler".into(), Value::Table(toml::from_str(RULER)?));
    let stadium_zones: Vec<Value> = [510, 520, 530, 540, 550]
        .into_iter()
        .take_while(|zone| zones.zone_servers.contains_key(zone))
        .map(|zone| i64::from(zone).into())
        .collect();
    profile.insert(
        "arena".into(),
        Value::Table(row([
            ("rooms", 16.into()),
            ("hostility", ARENA_HOSTILITY.into()),
            ("group_size", 16.into()),
            ("stadiums", i64::try_from(stadium_zones.len())?.into()),
            ("stadium_zones", Value::Array(stadium_zones)),
            ("rules", 2.into()),
            (
                "rule_kinds",
                Value::Array(vec!["chief".into(), "survival".into()]),
            ),
        ])),
    );
    profile.insert(
        "war".into(),
        Value::Array(definitions.into_iter().map(Value::Table).collect()),
    );
    profile.insert(
        "cloaks".into(),
        Value::Table(row([("tint_min_tier", 3.into()), ("tint_points", 36_000.into())])),
    );
    package.add(vec![ValidatedAsset::toml(
        "profile/war.toml",
        AssetKind::Profile,
        Role::Both,
        &profile,
    )?])?;
    report.value_groups.insert("war".into());
    write_cloak_ui(package)?;
    strings.insert("ko.war.siege_dates_none".into(), String::new());
    write_war_ui(package)?;
    report.value_groups.insert("wkc".into());
    for (key, text) in TEMPLE_NOTICES {
        strings.insert(format!("ko.war.temple.{key}"), text.into());
    }
    let program = &data.program_texts;
    let wrapper = program.text("ko.war.notice@wrapper").unwrap_or(NOTICE_WRAPPER);
    for (key, text) in [
        ("clock", "{hh}:{mm}:{ss} {ampm}"),
        ("name.national", "National War"),
        ("name.snow", ""),
        ("name.siege", ""),
        ("temple_low", ""),
        ("temple_high", ""),
        ("opened", "The war has begun."),
        ("closing", "The war ends soon."),
        ("prize", "{nation}: {name} receives a prize of {amount}."),
        ("captains", "{nation} captains: {list}"),
        ("commander_entry", "[{clan}][{name}]"),
        ("captain_killed", "{nation} captain {name} of {clan} has fallen."),
        (
            "banish",
            "The war zone is closing. All players are being moved out.",
        ),
        (
            "victory",
            "Victory goes to {winner}! Enemies defeated: {killed}. Allies lost: {lost}.",
        ),
        (
            "won",
            "{nation} has won the war. Enemies defeated: {killed}. Allies lost: {lost}.",
        ),
        (
            "lost",
            "{nation} has lost the war. Enemies defeated: {killed}. Allies lost: {lost}.",
        ),
    ] {
        if text.is_empty() {
            report.c6_find(
                Severity::Warning,
                std::path::Path::new("profile/war.toml"),
                0,
                None,
                format!("MAP-499A: empty ko.war.{key}"),
            );
        }
        // `program_text`: a found unwrapped original is wrapped like the fallback; a found whole original (the
        // id without a form) replaces the string when it is written.
        let text = match key {
            "opened" | "closing" | "captain_killed" | "banish" | "victory" | "won" | "lost" => {
                let inner = program.text(&format!("ko.war.{key}@inner")).unwrap_or(text);
                wrap_notice(wrapper, inner)
            }
            "clock" => program
                .text("ko.war.clock@no_ampm")
                .map_or_else(|| text.into(), |clock| format!("{clock} {{ampm}}")),
            _ => text.into(),
        };
        strings.insert(format!("ko.war.{key}"), text);
    }
    // Specials 90–93 share one wrapped template with a nation and an ordinal put in: the original is looked for with
    // them in place and as a template, each unwrapped and whole.
    for (special, _, _) in GATEKEEPER_NOTICES {
        let id = format!("ko.war.keeper.{special}");
        let text = program
            .text(&format!("{id}@inner"))
            .map(|inner| wrap_notice(wrapper, inner))
            .or_else(|| program.text(&format!("{id}@template")).map(str::to_owned))
            .or_else(|| {
                program
                    .text(&format!("{id}@template_inner"))
                    .map(|inner| wrap_notice(wrapper, inner))
            })
            .unwrap_or_else(|| wrap_notice(wrapper, GATEKEEPER_NOTICE));
        strings.insert(id, text);
    }
    for (special, text) in [
        (98, "{name} of {clan} has defeated a fortress keeper."),
        (99, "{name} of {clan} has defeated a fortress keeper."),
        (100, "{name} of {clan} has taken the fortress."),
    ] {
        let id = format!("ko.war.keeper.{special}");
        let inner = program.text(&format!("{id}@inner")).unwrap_or(text);
        strings.insert(id, wrap_notice(wrapper, inner));
    }
    let waves = temple_waves(data, &bands, report)?;
    for (name, role, rows) in [
        ("hostility", Role::Both, hostility()),
        ("hostility_areas", Role::Both, hostility_areas()),
        ("nation_homes", Role::Server, homes(data, zones)),
        ("war_objectives", Role::Both, objectives),
        ("board_sections", Role::Both, board_sections()),
        ("timer_kinds", Role::Client, timer_kinds()),
        ("war_waves", Role::Server, waves),
    ] {
        write_source(name, role, rows, package, report)?;
    }
    Ok(())
}

pub(super) fn keeper(stock_zone: u16, special: i32) -> Table {
    let nation = match special {
        90 | 91 | 98 => 1,
        92 | 93 | 99 => 2,
        _ => 0,
    };
    let mut result = row([
        ("id", (i32::from(stock_zone) * 100 + special).into()),
        ("war", 1.into()),
        ("index", (special - 90).into()),
        ("kind", "keeper".into()),
        ("zone", 610.into()),
        ("nation", nation.into()),
        ("on_destroy", (if nation == 0 { "none" } else { "count" }).into()),
    ]);
    if !matches!(special, 94..=97) {
        result.insert("notice".into(), format!("ko.war.keeper.{special}").into());
    }
    result
}

/// A switch is itself an object event. The pinned zone schema reserves that event ID
/// for the switch and rejects a second object row with the same ID.
pub(super) fn switches(
    zone: u16,
    smd: &ko_formats::server_maps::smd::Smd,
    placed: &cs_formats::zone::Zone,
    template_types: &BTreeMap<u32, u8>,
    package: Option<&Package>,
    warnings: &mut Vec<super::zones::ZoneWarning>,
) -> Vec<super::zones::toml_doc::SwitchDoc> {
    use super::zones::{ZoneWarning, placed_event_id, toml_doc::SwitchDoc};

    let file = format!("zones/{zone}.cszsrv");
    let mut warning = |reason: &str| {
        warnings.push(ZoneWarning {
            cs_zone: Some(zone),
            file: file.clone(),
            reason: reason.into(),
        })
    };
    let mut rows = BTreeMap::new();
    let objects: BTreeMap<_, _> = smd.objects.iter().map(|object| (object.index, object)).collect();
    for object in smd
        .objects
        .iter()
        .filter(|object| object.index > 0 && matches!(object.kind, 3 | 4))
    {
        // MAP-553 (Q-1574): switches and their gates pair with placed objects by event id, as every map object does.
        let Some(id) = placed_event_id(placed, object) else {
            warning("MAP-633: switch with no placed event skipped");
            continue;
        };
        let gate = objects
            .get(&object.controlled_number)
            .and_then(|gate| placed_event_id(placed, gate));
        // Use the MAP-255 NPC key space for gate templates.
        let gate_template = u32::try_from(object.controlled_number)
            .ok()
            .map(|id| id + super::templates::NPC_TEMPLATE_OFFSET);
        let is_gate = gate_template
            .and_then(|id| template_types.get(&id))
            .is_some_and(|kind| matches!(kind, 50..=52));
        if object.kind == 3 && !is_gate {
            warning("MAP-633: lever has no matching gate NPC type 50–52");
        }
        if rows.len() == 256 || rows.contains_key(&id) {
            warning("MAP-633: duplicate or excess switch skipped");
            continue;
        }
        rows.insert(
            id,
            SwitchDoc {
                object: id,
                gate,
                kind: if object.kind == 3 { "lever" } else { "flag" },
                nation: u8::try_from(object.nation).unwrap_or(0),
                block: gate
                    .zip(package)
                    .and_then(|(gate, package)| gate_footprint(package, placed, gate)),
                // MAP-633 (Q-1610): gate NPCs (types 50–52) start open, as their records' status 1 says.
                open: is_gate,
            },
        );
    }
    rows.into_values().collect()
}

fn gate_footprint(package: &Package, zone: &cs_formats::zone::Zone, event_id: u32) -> Option<[f32; 4]> {
    use cs_formats::{
        mesh::collision::CollisionKind,
        shape::{ShapeAsset, Transform},
    };
    let placed = zone.objects.iter().find(|object| object.event_id == event_id)?;
    let shape_id = zone.shapes.get(placed.shape as usize)?.parse().ok()?;
    let shape = ShapeAsset::from_slice(&package.asset(&shape_id)?.bytes).ok()?;
    let collision = shape.collision(CollisionKind::Solid)?;
    let mesh = shape.collision_mesh(collision.mesh)?.geometry;
    let local = collision.local_matrix();
    let root = shape.bind_transform().matrix().ok()?;
    let placement = Transform {
        translation: placed.position,
        rotation: placed.rotation,
        scale: placed.scale,
    }
    .matrix()
    .ok()?;
    let footprint = mesh
        .primitives
        .iter()
        .flat_map(|primitive| &primitive.positions)
        .fold(
            [f32::INFINITY, f32::INFINITY, f32::NEG_INFINITY, f32::NEG_INFINITY],
            |[left, top, right, bottom], &point| {
                let [x, _, z] = placement
                    .transform_point(root.transform_point(local.transform_point(point.map(f64::from))))
                    .map(|v| v as f32);
                [left.min(x), top.min(z), right.max(x), bottom.max(z)]
            },
        );
    footprint
        .iter()
        .all(|value| value.is_finite())
        .then_some(footprint)
}

const RULER: &str = r#"
title = 1
nominate_hours = 23
election_hours = 24
senator_ranking = 5
senators = 10
nominees = 10
plan_max = 480
vote_min_level = 20
impeach_blackout_days = 5
senate_hours = 24
public_hours = 48
reelect_after_hours = 24
impeach_cost = 10000000
coin_rates = [1, 2, 3]
exp_rates = [10, 30, 50]
event_minutes = 30
weather_minutes = 5
prize_max = 2100000000
order_max = 100
tax_max = 10
tax_default = 0
fund_share = 10
intro_max = 200
item = 910074311
item_limit = "bag"
map_vote_ranking = 2
weathers = [1, 2, 3]
"#;

pub(crate) fn window_name(column: usize) -> Option<&'static str> {
    Some(match column {
        60 => "arena_create",
        61 => "arena_list",
        62 => "arena_message",
        63 => "arena_password",
        64 => "arena_lobby",
        66 => "arena_count",
        81 => "castle_guard",
        82 => "siege_applicants",
        83 => "siege_defenders",
        84 => "siege_schedule",
        // MAP-636: the castle administration windows.
        90 => "castle_admin",
        91 => "castle_tariff",
        94 => "castle_collect",
        95 => "castle_rate",
        96 => "castle_rate_message",
        92 => "cloak_list",
        93 => "cloak_shop",
        133 => "treasury",
        134 => "tax_rate",
        135 => "ruler_box",
        136 => "ruler_choice",
        137 => "election_board",
        138 => "election_list",
        139 => "election",
        140 => "election_nominate",
        141 => "election_plan",
        146 => "war_timer",
        173 => "event_strip_premium",
        174 => "event_strip_notice",
        175 => "event_strip_quest",
        176 => "event_content",
        182 => "report_check",
        198 => "introduction",
        204 => "cloak_palette",
        214 => "vote_board",
        215 => "map_vote",
        _ => return None,
    })
}

fn timer_kinds() -> Vec<Table> {
    let list = |items: &[i32]| Value::Array(items.iter().map(|&item| item.into()).collect());
    [
        (1, "hours_minutes", Some(11800), None),
        (2, "hours_minutes", Some(11801), None),
        (3, "hours_minutes", Some(11802), None),
        (4, "hours_minutes", Some(11803), None),
        (6, "value", Some(11805), Some(11850)),
        (7, "minutes_seconds", Some(11806), Some(11851)),
        (8, "item_count", Some(11808), Some(11853)),
        (9, "item_count", Some(11807), Some(11852)),
        (10, "hours_minutes", None, None),
    ]
    .into_iter()
    .map(|(id, format, tooltip, note)| {
        let mut result = row([("id", id.into()), ("format", format.into())]);
        for (field, text) in [("tooltip", tooltip), ("note", note)] {
            result.extend(text.map(|id| (field.into(), format!("ko.text.{id}").into())));
        }
        match id {
            1..=4 | 10 => {
                result.insert("hide_outside".into(), list(&[710, 310, 640]));
            }
            6 => {
                result.insert("range".into(), list(&[0, 300]));
            }
            7..=9 => {
                result.insert("exclusive".into(), list(&[1]));
                if id == 8 {
                    result.insert("items".into(), list(&[389204000]));
                    result.insert("text".into(), "ko.text.11855".into());
                    result.insert("count".into(), "last_stack".into());
                }
                if id == 9 {
                    result.insert("items".into(), list(&[389203000, 389202000]));
                    result.insert("text".into(), "ko.text.11854".into());
                }
            }
            _ => unreachable!(),
        }
        result
    })
    .collect()
}

type ReplyCode = (&'static str, u32);
type ReplyGroup = (
    &'static str,
    &'static [&'static str],
    &'static str,
    &'static [ReplyCode],
);

const REPLIES: &[ReplyGroup] = &[
    (
        "ElectionReply",
        &["nominate"],
        "ruler_box",
        &[
            ("ok", 11367),
            ("not_found", 11364),
            ("not_open", 11384),
            ("not_allowed", 11321),
            ("other_nation", 11365),
            ("already", 11366),
            ("full", 11384),
        ],
    ),
    (
        "ElectionReply",
        &["turn_down"],
        "ruler_box",
        &[("ok", 11368), ("not_open", 11384), ("not_nominee", 11369)],
    ),
    (
        "ElectionReply",
        &["nominees", "plans"],
        "ruler_box",
        &[("not_open", 11322)],
    ),
    (
        "ElectionReply",
        &["vote"],
        "ruler_box",
        &[
            ("ok", 11370),
            ("not_open", 11322),
            ("not_nominee", 11369),
            ("already", 11372),
            ("level", 11381),
        ],
    ),
    (
        "ElectionReply",
        &["plan"],
        "ruler_box",
        &[("not_nominee", 11369), ("nothing", 11376)],
    ),
    (
        "ElectionReply",
        &["post_plan"],
        "ruler_box",
        &[
            ("ok", 11374),
            ("not_open", 11384),
            ("too_long", 11375),
            ("not_nominee", 11369),
        ],
    ),
    (
        "ImpeachReply",
        &["propose"],
        "ruler_box",
        &[
            ("ok", 11387),
            ("not_senator", 11329),
            ("not_enough_money", 11303),
            ("no_ruler", 11388),
            ("in_progress", 11331),
            ("too_soon", 11401),
        ],
    ),
    (
        "ImpeachReply",
        &["senate_vote"],
        "ruler_box",
        &[
            ("ok", 11370),
            ("not_senator", 11329),
            ("not_in_progress", 11397),
            ("already", 11372),
        ],
    ),
    (
        "ImpeachReply",
        &["public_vote"],
        "ruler_box",
        &[
            ("ok", 11370),
            ("not_in_progress", 11396),
            ("already", 11372),
            ("level", 11381),
        ],
    ),
    (
        "ImpeachReply",
        &["status"],
        "ruler_box",
        &[("not_in_progress", 11397)],
    ),
    (
        "ImpeachReply",
        &["supporters"],
        "ruler_box",
        &[("not_in_progress", 11322)],
    ),
    (
        "RulerCommandResult",
        &["coin_event", "exp_event", "prize", "weather", "royal_order"],
        "ruler_box",
        &[
            ("ok", 0),
            ("not_ruler", 11300),
            ("not_enough_treasury", 11408),
            ("not_found", 11305),
        ],
    ),
    (
        "RulerCommandResult",
        &["coin_event", "exp_event", "weather"],
        "ruler_box",
        &[("invalid", 11304), ("limit", 11304)],
    ),
    (
        "RulerCommandResult",
        &["prize"],
        "ruler_box",
        &[("invalid", 11306), ("limit", 11306)],
    ),
    (
        "RulerCommandResult",
        &["weather"],
        "ruler_box",
        &[("already", 11386)],
    ),
    (
        "TreasuryReply",
        &[
            "check",
            "collect",
            "rate",
            "set_rate",
            "ruler_item",
            "introduction",
            "write_introduction",
        ],
        "ruler_box",
        &[("not_ruler", 11300)],
    ),
    ("TreasuryReply", &["collect"], "ruler_box", &[("ok", 11407)]),
    ("TreasuryReply", &["set_rate"], "ruler_box", &[("ok", 11359)]),
    (
        "TreasuryReply",
        &["ruler_item"],
        "ruler_box",
        &[("ok", 11411), ("already", 11410), ("no_space", 11409)],
    ),
    (
        "TreasuryReply",
        &["write_introduction"],
        "info",
        &[("ok", 3429), ("other", 6305)],
    ),
    (
        "SiegeReply",
        &["apply", "cancel", "challengers", "defenders", "schedule"],
        "box",
        &[
            ("not_member", 10210),
            ("not_open", 10211),
            ("not_leader", 10212),
            ("not_allowed", 10213),
            ("not_enough_money", 1702),
        ],
    ),
    (
        "SiegeReply",
        &["collect"],
        "box",
        &[
            ("ok", 10231),
            ("not_leader", 6514),
            ("not_allowed", 6514),
            ("money_limit", 10229),
            ("nothing", 10235),
        ],
    ),
    (
        "SiegeReply",
        &["tariff", "set_rate", "set_fee"],
        "box",
        &[
            ("ok", 0),
            ("not_leader", 6514),
            ("not_allowed", 6514),
            ("invalid", 10230),
        ],
    ),
    // Q-2509, Q-2510: a create, join or watch that succeeds shows nothing, as the stock client; without the row the
    // client fell back to `other`, a refusal.
    (
        "ArenaResult",
        &["create"],
        "box",
        &[
            ("ok", 0),
            ("not_allowed", 7020),
            ("wrong_zone", 7021),
            ("full", 7022),
            ("not_found", 7023),
            ("not_enough_money", 7048),
            ("other", 7024),
        ],
    ),
    (
        "ArenaResult",
        &["join", "spectate"],
        "box",
        &[
            ("ok", 0),
            ("not_allowed", 7040),
            ("wrong_zone", 7041),
            ("busy", 7042),
            ("not_found", 7043),
            ("password", 7044),
            ("not_enough_money", 7048),
            ("not_ready", 7049),
            ("full", 7050),
            ("unavailable", 7051),
            ("other", 7045),
        ],
    ),
    (
        "DuelState",
        &[],
        "info",
        // Q-2509: an accepted duel answers both with `none`/`ok`, which shows nothing; without the row the client
        // falls back to `other`, a refusal.
        &[
            ("ok", 0),
            ("declined", 10954),
            ("cancelled", 10954),
            ("wrong_zone", 10956),
            ("not_leader", 10957),
            ("other", 10955),
        ],
    ),
    ("ReportResult", &[], "box", &[("ok", 11513), ("other", 11516)]),
    // Q-2509: a vote that succeeds shows nothing; `other` is the failure.
    ("ReportVoteResult", &[], "box", &[("ok", 0), ("other", 11527)]),
    (
        "CloakResult",
        &[],
        "box",
        &[
            ("ok", 10303),
            ("not_leader", 10305),
            ("not_allowed", 10307),
            ("level", 10308),
            ("not_enough_money", 10309),
            ("not_enough_points", 15714),
        ],
    ),
];

fn reply_bindings() -> Table {
    let mut result = Table::new();
    for &(message, operations, show, codes) in REPLIES {
        let bindings = || {
            codes.iter().map(|&(code, id)| {
                let mut binding = row([("show", if id == 0 { "none" } else { show }.into())]);
                if id != 0 {
                    binding.insert("text".into(), format!("ko.text.{id}").into());
                }
                if show == "info" && id != 0 {
                    let colour = match (message, code) {
                        ("DuelState", _) => 0xffff3b3b_u32,
                        (_, "ok") => 0xffffff00_u32,
                        _ => 0xffff2222_u32,
                    };
                    binding.insert("colour".into(), i64::from(colour).into());
                }
                (code.into(), Value::Table(binding))
            })
        };
        let message = result
            .entry(message)
            .or_insert_with(|| Value::Table(Table::new()))
            .as_table_mut()
            .expect("message table");
        if operations.is_empty() {
            message.extend(bindings());
        }
        for &op in operations {
            message
                .entry(op)
                .or_insert_with(|| Value::Table(Table::new()))
                .as_table_mut()
                .expect("operation table")
                .extend(bindings());
        }
    }
    result
}

pub(crate) fn write_cloak_ui(package: &mut Package) -> FormatResult<()> {
    let mut profile: Table = toml::from_str(
        r#"
[wkc]
titles = []

[wkc.board]
empty = "ko.text.15900"

[wkc.catapult]
forms = [30010]

[wkc.arena]
paging = false
music_fade = 3.0
manager_colour = 4294967040
ready_colour = 4294967040
keys = { join = "J", create = "C", visit = "V" }
state_colour = { waiting = 4286644096, playing = 4294934656 }

[wkc.report]
fields = { target = "ko.text.11518", reporter = "ko.text.11519", date = "ko.text.11521" }
labels = { cancel = "ko.text.11522", close = "ko.text.11523", consent = "ko.text.11524", object = "ko.text.11525" }

[wkc.cloak]
mode = "grid"
turn_step = 10
# Q-1190: the stock 20 degrees, mirrored as IWN-023's `turn` (MAP-010).
turn_start = -20
select_colour = 0xff00ff00
flip = 4.0
current = "ko.text.10313"
none = "ko.text.10314"
confirm = "ko.text.10311"
confirm_tinted = "ko.text.10315"
confirm_repaint = "ko.text.10312"
tint_refused = "ko.text.15729"
# MAP-882 (Q-1550): the grade line of `text_grade` (WKC-110).
grade = "ko.text.15711"

[wkc.cloak.price]
money = "ko.text.15713"
points = "ko.text.15712"

[wkc.windows.cloak_shop.ids]
btn_base_prev = "btn_colordown"
btn_base_next = "btn_colorup"
text_base_page = "text_colorpage"
img_current = "img_cloak"
img_current_back = "img_cloak_back"
area_current = "area_cloak"
btn_turn_left = "btn_left"
btn_turn_right = "btn_right"
text_price = "text_money"
btn_buy = "btn_purchase"
btn_close = "btn_cancel"
"#,
    )?;
    profile["wkc"]
        .as_table_mut()
        .expect("wkc profile group")
        .insert("codes".into(), Value::Table(reply_bindings()));
    let ids = profile["wkc"]["windows"]["cloak_shop"]["ids"]
        .as_table_mut()
        .expect("cloak control IDs");
    for (canonical, stock) in [
        ("img_pattern_back", "img_backcolor"),
        ("area_pattern", "area_pattern_"),
        ("img_base", "img_color"),
        ("area_base", "area_color_"),
    ] {
        // MAP-880: six cells each; HUD-002's ids map each canonical id to its stock name.
        for n in 0..6 {
            ids.insert(format!("{canonical}{n}"), format!("{stock}{n}").into());
        }
    }
    package.add(vec![ValidatedAsset::toml(
        "profile/wkc.toml",
        AssetKind::Profile,
        Role::Client,
        &profile,
    )?])
}

const WAR_UI: &str = include_str!("war_ui.toml");

/// MAP-649 (Q-2533): the reported player's box, with `{reporter}` and `{date}`.
const REPORT_REPORTED: &str = "ko.text.11517";

fn report_reported_declared() -> bool {
    cs_profile::engine::profile_schema().is_ok_and(|schema| schema.entry("wkc.report.reported").is_some())
}

/// KOP-238 (Q-2555): the report list's page and page count, which read "1 / 1" in every client version: the strings
/// `wkc.report.page_text` and `pages_text` name, the page count's with its leading space.
pub(crate) const REPORT_PAGES: [(&str, &str, &str); 2] = [
    ("page_text", "report.page", "{page} /"),
    ("pages_text", "report.pages", " {pages}"),
];

/// Whether the pinned engine shows the report list's pages through `wkc.report.page_text` (KOP-238).
pub(crate) fn report_pages_declared() -> bool {
    cs_profile::engine::profile_schema().is_ok_and(|schema| schema.entry("wkc.report.page_text").is_some())
}

fn write_war_ui(package: &mut Package) -> FormatResult<()> {
    let mut profile: Table = toml::from_str(WAR_UI)?;
    let maps = profile["wkc"]["war_map"].as_array_mut().expect("war maps");
    // MAP-639 (Q-1925): the flag pictures' edges on the 512 × 512 flag atlas, in texels of its level 0 from the
    // top left (WKC-021, as LAY-022's layout images), not fractions of the texture.
    let texture = Target::Texture.asset_id("ui/co_pat_ui.dxt")?.to_string();
    let flag_pictures = Value::Array(
        [
            (0, [275, 387, 310, 422]),
            (1, [373, 388, 408, 423]),
            (2, [321, 386, 356, 421]),
        ]
        .into_iter()
        .map(|(owner, rect)| {
            Value::Table(row([
                ("owner", owner.into()),
                ("texture", texture.clone().into()),
                ("uv", Value::Array(rect.map(|edge| f64::from(edge).into()).into())),
            ]))
        })
        .collect(),
    );
    for map in maps.iter_mut() {
        map.as_table_mut()
            .expect("war map row")
            .insert("pictures".into(), flag_pictures.clone());
    }
    let world_map = maps[0].clone();
    for window in ["world_map_1280", "world_map_1600"] {
        let mut map = world_map.clone();
        map["window"] = window.into();
        maps.push(map);
    }
    war_map_show(package, maps)?;
    let mut pictures = Table::new();
    for stadium in 1..=5 {
        let id = Target::Texture.asset_id(&format!("ui/stadium_{stadium:02}.dxt"))?;
        if package.asset(&id).is_some() {
            pictures.insert(stadium.to_string(), id.to_string().into());
        }
    }
    profile["wkc"]["arena"]
        .as_table_mut()
        .expect("arena profile group")
        .insert("stadium_picture".into(), Value::Table(pictures));
    // MAP-649 (Q-2533): the reported player's box, once the engine declares it; without it the box shows the charge.
    if report_reported_declared() {
        profile["wkc"]["report"]
            .as_table_mut()
            .expect("report profile group")
            .insert("reported".into(), REPORT_REPORTED.into());
    }
    // KOP-238 (Q-2555): the report list's pages, once the engine declares them; without them it shows the bare numbers.
    if report_pages_declared() {
        let report = profile["wkc"]["report"]
            .as_table_mut()
            .expect("report profile group");
        for (key, id, _) in REPORT_PAGES {
            report.insert(key.into(), id.into());
        }
    }
    package.merge_toml("profile/wkc.toml", AssetKind::Profile, Role::Client, &profile)?;
    // MAP-408, WKC-030: suppress the zero-points warning in the configured hostility rows.
    // Q-1600: national points 0 or less (the stock test is `<= 0`), shown in an OK box (IWN-033, 51m §2A.5).
    let status: Table = toml::from_str(
        r#"
[[iwn.status.warnings]]
when = "stat.national_points <= 0"
text = "ko.text.7618"
zone_rule_not = true
box = true
"#,
    )?;
    package.merge_toml(
        cs_profile::engine::items_ui::FILE,
        AssetKind::Profile,
        Role::Client,
        &status,
    )
}

/// MAP-639 (Q-1913): WKC-021 shows each control its row's `show` names (a `/` path of control IDs from the window
/// root) and only that control, and a control draws only while every control above it is shown. So every row's
/// `show` keeps its own entries and gains, in order, each hidden control on the path to its `full_view`, `group`,
/// `toggle`, `totals` and `scores` controls, in every converted layout the window registry gives the row's window
/// (each nation's, and each `by_width` variant); the window root is never listed. The client shows the `totals`,
/// `scores` and minimap `full_view` controls themselves; a hidden `toggle` (a button nobody could press) or `group` is
/// listed itself. An entry is added once, compared as the client compares IDs. Without a registry the rows stay.
fn war_map_show(package: &Package, maps: &mut [Value]) -> FormatResult<()> {
    let Some(registry) = package.asset(&cs_formats::layout::registry::ASSET_ID.parse()?) else {
        return Ok(());
    };
    let registry: Table = toml::from_slice(&registry.bytes)?;
    for map in maps.iter_mut().filter_map(Value::as_table_mut) {
        let window = map.get("window").and_then(Value::as_str).unwrap_or_default();
        let roots = window_layouts(package, registry.get(window))?;
        let path = |key: &str| map.get(key).and_then(Value::as_str).map(str::to_owned);
        let nations = |key: &str| -> Vec<String> {
            map.get(key)
                .and_then(Value::as_table)
                .into_iter()
                .flat_map(Table::values)
                .filter_map(Value::as_str)
                .map(str::to_owned)
                .collect()
        };
        let controls: Vec<(String, bool)> = path("full_view")
            .map(|path| (path, window != "minimap"))
            .into_iter()
            .chain(path("group").map(|path| (path, true)))
            .chain(path("toggle").map(|path| (path, true)))
            .chain(nations("totals").into_iter().map(|path| (path, false)))
            .chain(nations("scores").into_iter().map(|path| (path, false)))
            .collect();
        let mut show: Vec<String> = map
            .get("show")
            .and_then(Value::as_array)
            .into_iter()
            .flatten()
            .filter_map(Value::as_str)
            .map(str::to_owned)
            .collect();
        let before = show.len();
        for root in &roots {
            for (control, itself) in &controls {
                for hidden in hidden_on_path(root, control, *itself) {
                    if !show.iter().any(|name| same_path(name, &hidden)) {
                        show.push(hidden);
                    }
                }
            }
        }
        if show.len() > before {
            map.insert(
                "show".into(),
                Value::Array(show.into_iter().map(Value::String).collect()),
            );
        }
    }
    Ok(())
}

/// The root of every converted layout a window registry entry names: its `layout` (one, or one per nation) and its
/// `place.by_width` variants.
fn window_layouts(
    package: &Package,
    entry: Option<&Value>,
) -> FormatResult<Vec<cs_formats::layout::LayoutNode>> {
    let Some(entry) = entry else {
        return Ok(Vec::new());
    };
    let named = |value: Option<&Value>| -> Vec<String> {
        match value {
            Some(Value::String(id)) => vec![id.clone()],
            Some(Value::Table(nations)) => nations
                .values()
                .filter_map(Value::as_str)
                .map(str::to_owned)
                .collect(),
            _ => Vec::new(),
        }
    };
    let mut ids = named(entry.get("layout"));
    for variant in entry
        .get("place")
        .and_then(|place| place.get("by_width"))
        .and_then(Value::as_array)
        .into_iter()
        .flatten()
    {
        ids.extend(named(variant.get("layout")));
    }
    let mut roots = Vec::new();
    for id in ids {
        if let Some(asset) = package.asset(&id.parse()?) {
            roots.push(cs_formats::layout::read(&asset.bytes)?.root);
        }
    }
    Ok(roots)
}

/// The hidden controls on the way from `root` to the control at `path`, outermost first, each as the path of the
/// IDs `path` names; the control itself counts when `itself`. Nothing when the path does not resolve.
fn hidden_on_path(root: &cs_formats::layout::LayoutNode, path: &str, itself: bool) -> Vec<String> {
    let ids: Vec<&str> = path.split('/').collect();
    let mut node = root;
    let mut hidden = Vec::new();
    for (depth, id) in ids.iter().enumerate() {
        let Some(child) = node.find_child(id) else {
            return Vec::new();
        };
        let last = depth + 1 == ids.len();
        if child.hidden && (itself || !last) {
            hidden.push(ids[..=depth].join("/"));
        }
        node = child;
    }
    hidden
}

/// Whether two control paths name the same control, as the client compares IDs (ASCII case ignored, other text
/// lower-cased).
fn same_path(a: &str, b: &str) -> bool {
    a.to_lowercase() == b.to_lowercase()
}

fn ui_text_ids() -> impl Iterator<Item = u32> {
    let literal_prefix = "ko.text.";
    WAR_UI
        .split('"')
        .filter_map(move |part| part.strip_prefix(literal_prefix).and_then(|id| id.parse().ok()))
}

pub(crate) fn text_ids() -> impl Iterator<Item = u32> {
    [
        10311, 10312, 10313, 10314, 10315, 11627, 11800, 11801, 11802, 11803, 11805, 11806, 11807, 11808,
        11850, 11851, 11852, 11853, 11854, 11855, 13005, 13006, 13007, 13008, 13009, 13010, 13011, 13012,
        13013, 13014, 13015, 15711, 15712, 15713, 15729, 15900, 15901, 11518, 11519, 11521, 11522, 11523,
        11524, 11525,
    ]
    .into_iter()
    .chain(
        REPLIES
            .iter()
            .flat_map(|(_, _, _, codes)| codes.iter().map(|(_, id)| *id))
            .filter(|&id| id != 0),
    )
    .chain(ui_text_ids())
    // MAP-641: stock UI rows also retained when the corresponding profile binding is absent.
    .chain([
        1702, 3028, 3101, 3102, 3429, 6034, 6305, 6514, 7001, 7002, 7004, 7005, 7046, 7047, 7103, 7104, 7105,
        7106, 7107, 7436, 7618, 7630, 7631, 7636, 7661, 7662, 7663, 7686, 7696, 8002, 9904, 10214, 10215,
        10216, 10217, 10219, 10220, 10221, 10228, 10234, 10236, 10950, 10951, 10959, 11307, 11314, 11319,
        11320, 11361, 11362, 11363, 11371, 11382, 11383, 11385, 11402, 11405, 11412, 11413, 11416, 11423,
        11424, 11505, 11506, 11507, 11508, 11509, 11510, 11514, 11515, 11517, 11520, 11529, 11609, 11610,
        11611, 11804, 13017, 13018, 13019, 13020,
        // 51o §7.9, §7.14 and §8.14–8.18, including explicitly absent rows.
        1101, 1490, 1492, 4533, 7203, 7302, 8000, 8607, 9007, 10200,
    ])
    .chain(1479..=1486)
    .chain(11356..=11358)
    .chain(11431..=11445)
    .chain(15000..=15013)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn map_636_map_637_map_649_map_880_map_882_war_client_data() {
        assert_eq!(window_name(93), Some("cloak_shop"));
        assert_eq!(window_name(146), Some("war_timer"));
        let timers = timer_kinds();
        assert_eq!(timers.len(), 9);
        assert_eq!(
            timers[4]["range"].as_array().unwrap(),
            &[Value::Integer(0), Value::Integer(300)]
        );
        assert_eq!(timers[6]["count"].as_str(), Some("last_stack"));
        let replies = reply_bindings();
        assert_eq!(
            replies["ArenaResult"]["join"]["password"]["text"].as_str(),
            Some("ko.text.7044")
        );
        assert_eq!(
            replies["SiegeReply"]["set_fee"]["ok"]["show"].as_str(),
            Some("none")
        );
        assert_eq!(
            replies["DuelState"]["wrong_zone"]["text"].as_str(),
            Some("ko.text.10956")
        );
        // Q-2509: an accepted duel, a successful arena create, join or watch and a successful vote show nothing.
        let nothing = Value::Table(row([("show", "none".into())]));
        for reply in [
            &replies["DuelState"],
            &replies["ArenaResult"]["create"],
            &replies["ArenaResult"]["join"],
            &replies["ArenaResult"]["spectate"],
            &replies["ReportVoteResult"],
        ] {
            assert_eq!(reply["ok"], nothing);
        }
        let mut package = Package::default();
        write_cloak_ui(&mut package).unwrap();
        write_war_ui(&mut package).unwrap();
        let asset = package.asset(&"profile/wkc.toml".parse().unwrap()).unwrap();
        let manifest = format!(
            "name='test'\nversion='1.0.0'\nprofile_api='{}'\n[parts]\nvalues=['wkc']",
            cs_profile::PROFILE_API
        );
        let status_file = cs_profile::engine::items_ui::FILE;
        let status = package.asset(&status_file.parse().unwrap()).unwrap();
        let source = cs_profile::MemorySource::new()
            .with_deferred_references()
            .with(status_file, status.bytes.clone())
            .with(cs_profile::MANIFEST_ID, manifest)
            .with("profile/wkc.toml", asset.bytes.clone());
        let schema = cs_profile::engine::profile_schema().unwrap();
        let tables = cs_profile::engine::engine_tables().unwrap();
        let profile = cs_profile::Profile::load(&source, &schema, &tables).unwrap();
        assert_eq!(
            profile.list("wkc.zone_rule_not"),
            Some([cs_profile::ProfileValue::Int(4)].as_slice())
        );
        // MAP-408 (Q-1600): one row, text 7618, national points 0 or less outside zone-rule 4, in an OK box.
        let warnings = profile.list("iwn.status.warnings").unwrap();
        assert_eq!(warnings.len(), 1);
        let cs_profile::ProfileValue::Record(warning) = &warnings[0] else {
            panic!("status warning row")
        };
        assert_eq!(
            warning.get("when"),
            Some(&cs_profile::ProfileValue::Str("stat.national_points <= 0".into()))
        );
        assert_eq!(
            warning.get("text"),
            Some(&cs_profile::ProfileValue::Str("ko.text.7618".into()))
        );
        assert_eq!(
            warning.get("zone_rule_not"),
            Some(&cs_profile::ProfileValue::Bool(true))
        );
        assert_eq!(warning.get("box"), Some(&cs_profile::ProfileValue::Bool(true)));
        let rows = cs_profile::engine::items_ui::Rows::from_profile(&profile);
        assert!(rows.status_warnings[0].open_box);
        assert_eq!(profile.str("wkc.cloak.mode"), Some("grid"));
        // TST-044 (Q-1190): the stock start angle, mirrored.
        assert_eq!(
            profile.get("wkc.cloak.turn_start"),
            Some(&cs_profile::ProfileValue::Float(-20.0))
        );
        assert_eq!(profile.str("wkc.cloak.confirm"), Some("ko.text.10311"));
        // MAP-882 (Q-1550): the grade line, declared at profile API 1.25; the manifest above declares the pin's.
        assert_eq!(profile.str("wkc.cloak.grade"), Some("ko.text.15711"));
        assert!(cs_profile::PROFILE_API >= cs_profile::ApiVersion { major: 1, minor: 25 });
        for (key, id) in [
            ("wkc.ruler.exp_rates_text", "ko.text.11382"),
            ("wkc.ruler.coin_rates_text", "ko.text.11383"),
            ("wkc.ruler.same_weather", "ko.text.11386"),
            ("wkc.ruler.clear_only", "ko.text.11385"),
            ("wkc.siege.fee_changed", "ko.text.10234"),
            ("wkc.duel.in_party", "ko.text.10959"),
            ("wkc.duel.challenged", "ko.text.10950"),
            ("wkc.duel.waiting", "ko.text.10951"),
        ] {
            assert_eq!(profile.str(key), Some(id));
        }
        assert_eq!(profile.str("wkc.siege.fee_prompt"), None);
        // WKC-071 (Q-2505): the player's own refusal or withdrawal prints nothing.
        assert_eq!(
            profile.get("wkc.duel.own_answer_text"),
            Some(&cs_profile::ProfileValue::Bool(false))
        );
        let pages = profile.list("wkc.map_vote.pages").unwrap();
        assert_eq!(pages.len(), 8);
        let document: Table = toml::from_slice(&asset.bytes).unwrap();
        let wkc = &document["wkc"];
        assert_eq!(wkc["arena"]["music"].as_integer(), Some(20010));
        assert_eq!(wkc["arena"]["chat_colour"].as_integer(), Some(0xffff00ff));
        assert_eq!(wkc["arena"]["stadium"]["3"].as_str(), Some("ko.text.7202"));
        assert_eq!(
            wkc["election"]["pages"][2]["buttons"][0]["for_nomination"].as_bool(),
            Some(true)
        );
        assert_eq!(wkc["siege"]["towns"][1]["prompt"].as_str(), Some("ko.text.10224"));
        assert_eq!(wkc["war_map"][0]["page"].as_integer(), Some(12));
        assert_eq!(wkc["war_map"][1]["toggle"].as_str(), Some("Btn_WarMap"));
        let maps = wkc["war_map"].as_array().unwrap();
        assert_eq!(maps.len(), 4);
        for map in maps {
            assert_eq!(map["zones"][0].as_integer(), Some(640));
            let pictures = map["pictures"].as_array().unwrap();
            assert_eq!(pictures.len(), 3);
            for (owner, (picture, rect)) in pictures
                .iter()
                .zip([[275, 387, 310, 422], [373, 388, 408, 423], [321, 386, 356, 421]])
                .enumerate()
            {
                assert_eq!(picture["owner"].as_integer(), Some(owner as i64));
                assert_eq!(picture["texture"].as_str(), Some("ui/co_pat_ui.ktx2"));
                let uv = picture["uv"].as_array().unwrap();
                assert_eq!(uv.len(), 4);
                // MAP-639 (Q-1925): texels of the atlas's level 0, not fractions of it.
                for (edge, pixel) in uv.iter().zip(rect) {
                    assert_eq!(edge.as_float(), Some(f64::from(pixel)));
                }
            }
        }
        assert!(text_ids().any(|id| id == 10224));
        assert!(text_ids().any(|id| id == 11529));
        // TST-044: HUD-002 ids map canonical ids to stock names, one key per cell.
        let ids = |window: &str| wkc["windows"][window]["ids"].as_table().unwrap().clone();
        assert_eq!(
            ids("ruler_choice")["btn_against"].as_str(),
            Some("btn_opposition")
        );
        assert_eq!(
            ids("ruler_choice")["text_against"].as_str(),
            Some("text_opposite")
        );
        assert_eq!(ids("castle_tariff")["btn_fee"].as_str(), Some("btn_dungeon"));
        let cloak = ids("cloak_shop");
        assert!(cloak.keys().all(|key| !key.contains('{')));
        for n in 0..6 {
            assert_eq!(
                cloak[&format!("area_pattern{n}")].as_str(),
                Some(format!("area_pattern_{n}").as_str())
            );
            assert_eq!(
                cloak[&format!("img_pattern_back{n}")].as_str(),
                Some(format!("img_backcolor{n}").as_str())
            );
            assert_eq!(
                cloak[&format!("area_base{n}")].as_str(),
                Some(format!("area_color_{n}").as_str())
            );
            assert_eq!(
                cloak[&format!("img_base{n}")].as_str(),
                Some(format!("img_color{n}").as_str())
            );
        }
        assert_eq!(
            ids("event_strip_quest")["btn_unfold"].as_str(),
            Some("btn_extention")
        );
        assert_eq!(
            ids("event_strip_quest")["btn_fold"].as_str(),
            Some("btn_reduction")
        );
        let first_page = &wkc["map_vote"]["pages"][0]["texts"];
        assert_eq!(first_page["group_menu/Main_talk"].as_str(), Some("ko.text.11423"));
        for (column, name) in [
            (90, "castle_admin"),
            (91, "castle_tariff"),
            (94, "castle_collect"),
            (95, "castle_rate"),
            (96, "castle_rate_message"),
        ] {
            assert_eq!(window_name(column), Some(name));
        }
    }

    /// A synthetic layout written and read back through the pinned layout format. `nodes` are `(path, hidden)` in
    /// depth-first order, each parent before its children.
    fn layout_asset(id: &str, root_hidden: bool, nodes: &[(&str, bool)]) -> ValidatedAsset {
        let mut text = format!(
            "format = 1\ndesign_size = [1024, 768]\n[root]\nkind = \"window\"\nrect = [0, 0, 200, 200]\nhidden = {root_hidden}\n"
        );
        for (path, hidden) in nodes {
            let depth = path.split('/').count();
            let id = path.rsplit('/').next().unwrap();
            text += &format!(
                "[[root{}]]\nid = \"{id}\"\nkind = \"window\"\nrect = [0, 0, 10, 10]\nhidden = {hidden}\n",
                ".children".repeat(depth)
            );
        }
        let layout = cs_formats::layout::read(text.as_bytes()).unwrap();
        ValidatedAsset::new(crate::asset::Asset {
            id: id.parse().unwrap(),
            kind: AssetKind::Layout,
            role: Role::Client,
            bytes: cs_formats::layout::write(&layout).unwrap().into_bytes(),
        })
        .unwrap()
    }

    fn package_with(registry: &str, layouts: Vec<ValidatedAsset>) -> Package {
        let mut package = Package::default();
        let registry: Table = toml::from_str(registry).unwrap();
        package
            .add(vec![
                ValidatedAsset::toml(
                    cs_formats::layout::registry::ASSET_ID,
                    AssetKind::Profile,
                    Role::Both,
                    &registry,
                )
                .unwrap(),
            ])
            .unwrap();
        package.add(layouts).unwrap();
        package
    }

    fn show(row: &Value) -> Vec<&str> {
        row["show"]
            .as_array()
            .unwrap()
            .iter()
            .map(|name| name.as_str().unwrap())
            .collect()
    }

    /// A minimap whose two nation layouts hide controls on the way to a row's named controls.
    fn hidden_minimap() -> Package {
        let nodes = |flags_hidden| {
            vec![
                ("G1", false),
                ("G1/G2", true),
                ("G1/G2/View", true),
                ("G1/G2/flags", flags_hidden),
                ("Box", false),
                ("Box/Toggle", true),
                ("Totals", true),
                ("Totals/one", true),
                ("Totals/two", false),
                ("Inner", true),
                ("Inner/Deep", true),
                ("Inner/Deep/score", false),
            ]
        };
        package_with(
            "[minimap.layout]\n1 = \"ui_us/fixture_mini_1.cslayout\"\n2 = \"ui_us/fixture_mini_2.cslayout\"\n",
            vec![
                layout_asset("ui_us/fixture_mini_1.cslayout", true, &nodes(false)),
                layout_asset("ui_us/fixture_mini_2.cslayout", true, &nodes(true)),
            ],
        )
    }

    fn hidden_row(show: &str) -> Value {
        Value::Table(
            toml::from_str(&format!(
                r#"
window = "minimap"
full_view = "G1/G2/View"
group = "G1/G2/flags"
toggle = "Box/Toggle"
totals = {{ 1 = "Totals/one", 2 = "Totals/two" }}
scores = {{ 1 = "Inner/Deep/score" }}
{show}
"#
            ))
            .unwrap(),
        )
    }

    /// MAP-639 (Q-1913): a row's `show` gains every hidden control on the way to its `full_view`, `group`, `toggle`,
    /// `totals` and `scores` controls in each of its window's layouts (here the second nation's hides the group
    /// itself), the hidden toggle itself, and never a visible control, the window root or a control the client shows
    /// itself (the minimap's `full_view`, `totals`, `scores`).
    #[test]
    fn map_639_show_lists_every_hidden_ancestor_q_1913() {
        let package = hidden_minimap();
        let mut maps = vec![hidden_row("")];
        war_map_show(&package, &mut maps).unwrap();
        assert_eq!(
            show(&maps[0]),
            [
                "G1/G2",
                "Box/Toggle",
                "Totals",
                "Inner",
                "Inner/Deep",
                "G1/G2/flags"
            ]
        );
        // The same row in a window with no layout, or a package with no registry, is left as it is.
        let mut maps = vec![hidden_row("")];
        maps[0]["window"] = "world_map".into();
        war_map_show(&package, &mut maps).unwrap();
        assert!(maps[0].get("show").is_none());
        let mut maps = vec![hidden_row("")];
        war_map_show(&Package::default(), &mut maps).unwrap();
        assert!(maps[0].get("show").is_none());
    }

    /// MAP-639 (Q-1913): a row's own `show` entries stay first and in order; a hidden control already listed (IDs
    /// compared as the client compares them) is not added again, and a second pass changes nothing.
    #[test]
    fn map_639_show_keeps_its_entries_once_q_1913() {
        let package = hidden_minimap();
        let mut maps = vec![hidden_row(r#"show = ["kept", "g1/G2", "TOTALS"]"#)];
        war_map_show(&package, &mut maps).unwrap();
        let expected = [
            "kept",
            "g1/G2",
            "TOTALS",
            "Box/Toggle",
            "Inner",
            "Inner/Deep",
            "G1/G2/flags",
        ];
        assert_eq!(show(&maps[0]), expected);
        war_map_show(&package, &mut maps).unwrap();
        assert_eq!(show(&maps[0]), expected);
    }

    /// MAP-639 (Q-1913): the minimap row's `show` is the settled list, with or without converted layouts shaped as
    /// the stock minimap (its war group, totals group and toggle hidden); the world-map row is checked against every
    /// `by_width` layout of its window and each copy against its own window's layout.
    #[test]
    fn map_639_minimap_show_is_the_settled_list_q_1913() {
        let settled = ["Group_MiniMap/Group_WarMap", "Group_Toggle", "Btn_WarMap"];
        let minimap = [
            ("Group_MiniMap", false),
            ("Group_MiniMap/Group_WarMap", true),
            ("Group_MiniMap/Group_WarMap/Img_WarMap", false),
            ("Group_MiniMap/Group_WarMap/flagbase", false),
            ("Group_MiniMap/Group_WarMap/a00", false),
            ("Group_Toggle", true),
            ("Group_Toggle/karu_score", false),
            ("Group_Toggle/elmo_score", false),
            ("Btn_WarMap", true),
        ];
        let world = |luna_hidden| {
            vec![
                ("Group_luna_D", luna_hidden),
                ("Group_luna_D/flagbase", false),
                ("Group_luna_D/scoreboard", false),
                ("Group_luna_D/scoreboard/karuscore", false),
                ("Group_luna_D/scoreboard/elmoscore", false),
                ("Group_luna_D/flagboard", false),
                ("Group_luna_D/flagboard/karuflag", false),
                ("Group_luna_D/flagboard/elmoflag", false),
            ]
        };
        let registry = r#"
[minimap.layout]
1 = "ui_us/fixture_minimap.cslayout"
2 = "ui_us/fixture_minimap.cslayout"
[world_map.layout]
1 = "ui_us/fixture_map.cslayout"
[[world_map.place.by_width]]
min_width = 0
layout = "ui_us/fixture_map.cslayout"
[[world_map.place.by_width]]
min_width = 1280
layout = "ui_us/fixture_map_1280.cslayout"
[world_map_1280.layout]
1 = "ui_us/fixture_map_1280.cslayout"
[world_map_1600.layout]
1 = "ui_us/fixture_map_1600.cslayout"
"#;
        let layouts = vec![
            layout_asset("ui_us/fixture_minimap.cslayout", false, &minimap),
            layout_asset("ui_us/fixture_map.cslayout", false, &world(false)),
            layout_asset("ui_us/fixture_map_1280.cslayout", false, &world(true)),
            layout_asset("ui_us/fixture_map_1600.cslayout", false, &world(false)),
        ];
        let stock_world: Vec<String> = ["flagbase", "scoreboard", "flagboard"]
            .into_iter()
            .map(str::to_owned)
            .chain((0..14).map(|n| format!("s{n:02}")))
            .map(|name| format!("Group_luna_D/{name}"))
            .collect();
        for package in [Package::default(), package_with(registry, layouts)] {
            let with_layouts = package
                .asset(&"profile/ui/windows.toml".parse().unwrap())
                .is_some();
            let mut package = package;
            write_war_ui(&mut package).unwrap();
            let wkc: Table =
                toml::from_slice(&package.asset(&"profile/wkc.toml".parse().unwrap()).unwrap().bytes)
                    .unwrap();
            let maps = wkc["wkc"]["war_map"].as_array().unwrap();
            let windows: Vec<_> = maps.iter().map(|map| map["window"].as_str().unwrap()).collect();
            assert_eq!(
                windows,
                ["world_map", "minimap", "world_map_1280", "world_map_1600"]
            );
            assert_eq!(show(&maps[1]), settled);
            for (map, luna) in maps.iter().zip([true, false, true, false]) {
                if map["window"].as_str() == Some("minimap") {
                    continue;
                }
                let mut expected = stock_world.clone();
                if with_layouts && luna {
                    expected.push("Group_luna_D".into());
                }
                assert_eq!(show(map), expected, "{}", map["window"]);
            }
        }
    }

    /// The `wkc.war_map` rows `write_war_ui` writes into `package`.
    fn written_war_maps(package: &mut Package) -> Vec<Value> {
        write_war_ui(package).unwrap();
        let wkc: Table =
            toml::from_slice(&package.asset(&"profile/wkc.toml".parse().unwrap()).unwrap().bytes).unwrap();
        wkc["wkc"]["war_map"].as_array().unwrap().clone()
    }

    /// Every control path a row names in `keys` (a string, a nation table or a list).
    fn row_paths<'a>(row: &'a Value, keys: &[&str]) -> Vec<&'a str> {
        keys.iter()
            .filter_map(|key| row.get(key))
            .flat_map(|value| match value {
                Value::String(path) => vec![path.as_str()],
                Value::Table(nations) => nations.values().filter_map(Value::as_str).collect(),
                Value::Array(paths) => paths.iter().filter_map(Value::as_str).collect(),
                _ => Vec::new(),
            })
            .collect()
    }

    /// MAP-639 (Q-1916): in a full-screen map layout shaped as the stock one (the flag group, the score and flag
    /// boards and the fourteen `sNN` controls all under `Group_luna_D`, nothing of them at the root), every `group`,
    /// `totals`, `scores` and `show` path of the world-map row and of both copies resolves, each under `Group_luna_D`,
    /// and the client-filled totals and scores name the boards' controls. (Q-1927) The rows' `group` is
    /// `Group_luna_D` itself, whose `a00`–`a06` children (siblings of `flagbase`) give the pictures their rectangles.
    #[test]
    fn map_639_world_map_paths_resolve_under_group_luna_d_q_1916() {
        let mut nodes = vec![
            ("Group_luna_D", false),
            ("Group_luna_D/flagbase", false),
            ("Group_luna_D/scoreboard", false),
            ("Group_luna_D/scoreboard/karuscore", false),
            ("Group_luna_D/scoreboard/elmoscore", false),
            ("Group_luna_D/flagboard", false),
            ("Group_luna_D/flagboard/karuflag", false),
            ("Group_luna_D/flagboard/elmoflag", false),
        ];
        let stars: Vec<String> = (0..14).map(|n| format!("Group_luna_D/s{n:02}")).collect();
        nodes.extend(stars.iter().map(|path| (path.as_str(), false)));
        let areas: Vec<String> = (0..7).map(|n| format!("Group_luna_D/a{n:02}")).collect();
        nodes.extend(areas.iter().map(|path| (path.as_str(), false)));
        let registry = r#"
[world_map.layout]
1 = "ui_us/fixture_luna.cslayout"
[world_map_1280.layout]
1 = "ui_us/fixture_luna.cslayout"
[world_map_1600.layout]
1 = "ui_us/fixture_luna.cslayout"
"#;
        let layout = layout_asset("ui_us/fixture_luna.cslayout", false, &nodes);
        let mut package = package_with(registry, vec![layout]);
        let asset = package
            .asset(&"ui_us/fixture_luna.cslayout".parse().unwrap())
            .unwrap();
        let root = cs_formats::layout::read(&asset.bytes).unwrap().root;
        let maps = written_war_maps(&mut package);
        let world: Vec<&Value> = maps
            .iter()
            .filter(|map| map["window"].as_str() != Some("minimap"))
            .collect();
        assert_eq!(world.len(), 3);
        for map in world {
            let window = map["window"].as_str().unwrap();
            let paths = row_paths(map, &["totals", "scores", "show"]);
            assert_eq!(paths.len(), 2 + 2 + 17, "{window}");
            for path in paths {
                assert!(path.starts_with("Group_luna_D/"), "{window} {path}");
                assert!(
                    root.find_path(path.split('/')).is_some(),
                    "{window} {path} does not resolve"
                );
            }
            assert_eq!(
                row_paths(map, &["totals"]),
                [
                    "Group_luna_D/flagboard/karuflag",
                    "Group_luna_D/flagboard/elmoflag"
                ],
                "{window}"
            );
            assert_eq!(
                row_paths(map, &["scores"]),
                [
                    "Group_luna_D/scoreboard/karuscore",
                    "Group_luna_D/scoreboard/elmoscore"
                ],
                "{window}"
            );
            // Q-1927: the group is `Group_luna_D`, and WKC-021's areas resolve as its children.
            assert_eq!(map["group"].as_str(), Some("Group_luna_D"), "{window}");
            assert_eq!(map["area"].as_str(), Some("a{n:02}"), "{window}");
            let group = root.find_path(["Group_luna_D"]).expect("group resolves");
            for n in 0..7 {
                assert!(
                    group.find_child(&format!("a{n:02}")).is_some(),
                    "{window} a{n:02}"
                );
            }
        }
    }

    /// MAP-639, MAP-634 (Q-1917): the minimap row's `group` is the war group itself, and the flags' world areas come
    /// from its `a00`–`a06` children (siblings of `Img_WarMap` and of an empty `flagbase`), mapped over the image's
    /// rectangle onto the zone's bounds; flags 7–10 get none, even with an `a07` control.
    #[test]
    fn map_639_minimap_group_is_the_war_group_and_flags_use_its_areas_q_1917() {
        let mut package = Package::default();
        let maps = written_war_maps(&mut package);
        let minimap = maps
            .iter()
            .find(|map| map["window"].as_str() == Some("minimap"))
            .unwrap();
        let group = minimap["group"].as_str().unwrap();
        assert_eq!(group, "Group_MiniMap/Group_WarMap");
        assert_eq!(minimap_war_group().unwrap(), group);

        let mut text = String::from(
            "format = 1\ndesign_size = [1024, 768]\n[root]\nkind = \"window\"\nrect = [0, 0, 300, 300]\n\
             [[root.children]]\nid = \"Group_MiniMap\"\nkind = \"window\"\nrect = [5, 5, 295, 295]\n\
             [[root.children.children]]\nid = \"Group_WarMap\"\nkind = \"window\"\nrect = [7, 9, 250, 280]\nhidden = true\n\
             [[root.children.children.children]]\nid = \"Img_WarMap\"\nkind = \"window\"\nrect = [10, 20, 110, 220]\n\
             [[root.children.children.children]]\nid = \"flagbase\"\nkind = \"window\"\nrect = [40, 40, 90, 90]\n",
        );
        for n in 0..8 {
            let (left, top) = (10 + 10 * n, 20 + 20 * n);
            text += &format!(
                "[[root.children.children.children]]\nid = \"a{n:02}\"\nkind = \"window\"\nrect = [{left}, {top}, {}, {}]\n",
                left + 10,
                top + 20
            );
        }
        let written = cs_formats::layout::write(&cs_formats::layout::read(text.as_bytes()).unwrap()).unwrap();
        let root = cs_formats::layout::read(written.as_bytes()).unwrap().root;
        let war_group = root.find_path(group.split('/')).expect("the group resolves");
        let mut flags = flag_objectives();
        let mapped = map_flag_areas(war_group, [[-100.0, -200.0], [100.0, 200.0]], &mut flags);
        assert_eq!(mapped, Some(7));
        for (n, flag) in flags.iter().enumerate() {
            let area = flag.get("area").and_then(Value::as_array);
            if n >= 7 {
                assert!(area.is_none(), "flag {n}");
                continue;
            }
            // Image 100 × 200 at (10, 20); area n spans 0.1 n to 0.1 (n + 1) of both sides.
            let n = n as f64;
            let expected = [
                -100.0 + 20.0 * n,
                -200.0 + 40.0 * n,
                -100.0 + 20.0 * (n + 1.0),
                -200.0 + 40.0 * (n + 1.0),
            ];
            let area: Vec<f64> = area.unwrap().iter().map(|v| v.as_float().unwrap()).collect();
            for (got, want) in area.iter().zip(expected) {
                assert!((got - want).abs() < 1e-9, "flag {n}: {area:?} vs {expected:?}");
            }
        }
    }

    /// MAP-639 (Q-1918): every war-map row, the world-map copies included, starts its objectives on nation 2's
    /// picture.
    #[test]
    fn map_639_every_war_map_row_has_default_owner_2_q_1918() {
        let maps = written_war_maps(&mut Package::default());
        let windows: Vec<_> = maps.iter().map(|map| map["window"].as_str().unwrap()).collect();
        assert_eq!(
            windows,
            ["world_map", "minimap", "world_map_1280", "world_map_1600"]
        );
        for map in &maps {
            assert_eq!(map["default_owner"].as_integer(), Some(2), "{}", map["window"]);
        }
    }

    // TST-044 (Q-1192): no map vote is configured; the vote ranking stays for an operator.
    #[test]
    fn kop_235_map_vote_is_left_unset() {
        let ruler: Table = toml::from_str(RULER).unwrap();
        assert!(!ruler.contains_key("map_vote"));
        assert_eq!(ruler["map_vote_ranking"].as_integer(), Some(2));
    }

    /// TST-044 (HUD-007 rule 1): the nation-introduction window maps both nation images to no control, and the
    /// pinned `wkc.windows` declaration accepts the entry.
    #[test]
    fn hud_007_introduction_window_has_no_nation_images() {
        let profile: Table = toml::from_str(WAR_UI).unwrap();
        let windows = &profile["wkc"]["windows"];
        let ids = windows["introduction"]["ids"].as_table().unwrap();
        assert_eq!(ids.len(), 2);
        for image in ["nation_image_1", "nation_image_2"] {
            assert_eq!(ids[image].as_str(), Some(""), "{image}");
        }
        let schema = cs_profile::engine::profile_schema().unwrap();
        schema
            .entry("wkc.windows")
            .expect("wkc.windows is declared")
            .ty
            .from_toml(windows)
            .unwrap();
    }

    #[test]
    fn kop_234_clock_uses_stock_format_and_world_title_default() {
        let profile: Table = toml::from_str(WAR_UI).unwrap();
        let strip = &profile["wkc"]["strip"];
        assert_eq!(strip["clock"].as_str(), Some("ko.war.clock"));
        assert!(strip.get("clock_title").is_none());
    }

    // MAP-311 (Q-2087): 51k §3.5's town exception for guards. The rows of KO zone 21 (converted 210) and of every KO
    // zone whose id ÷ 10 is 5 (converted 500 to 590) limit their guards' NPC candidates to NPCs of nation 0, and zone
    // 21's guards take no players. Every other zone keeps the defaults (no column).
    #[test]
    fn map_311_town_guards_take_only_nation_0_npcs_q_2087() {
        let columns = |id: u32| {
            let mut zone = ClientZoneRow {
                id,
                zone: "zones/example.cszone".parse().unwrap(),
                server: None,
                columns: Table::new(),
            };
            zone_columns(&mut zone, false);
            (
                zone.columns
                    .get("guard_npc_targets")
                    .and_then(Value::as_str)
                    .map(str::to_owned),
                zone.columns.get("guard_players").and_then(Value::as_bool),
            )
        };
        assert_eq!(columns(210), (Some("nation_zero".into()), Some(false)));
        for id in [500, 510, 550, 590] {
            assert_eq!(columns(id), (Some("nation_zero".into()), None), "{id}");
        }
        for id in [10, 20, 30, 200, 220, 300, 490, 600, 610, 640, 710, 5] {
            assert_eq!(columns(id), (None, None), "{id}");
        }
    }

    #[test]
    fn map_631_map_635_hostility_and_tax() {
        let rows = hostility();
        assert_eq!(rows.len(), 10);
        assert_eq!(rows[9]["id"].as_integer(), Some(i64::from(ARENA_HOSTILITY)));
        assert_eq!(rows[9]["players"].as_str(), Some("not_team"));
        assert_eq!(rows[0]["players"].as_str(), Some("never"));
        assert_eq!(rows[4]["players"].as_str(), Some("not_alliance"));
        assert_eq!(rows[8]["npcs"].as_str(), Some("nation_zero"));
        let areas = hostility_areas();
        assert_eq!(areas[3]["code"].as_integer(), Some(50));
        assert_eq!(areas[3]["outside"].as_str(), Some("never"));
        assert_eq!(
            areas[0]["friendly_npc_types"].as_array().unwrap(),
            &[Value::Integer(15)]
        );
        let mut zone = ClientZoneRow {
            id: 210,
            zone: "zones/example.cszone".parse().unwrap(),
            server: None,
            columns: Table::new(),
        };
        zone_columns(&mut zone, false);
        assert_eq!(zone.columns["hostility"].as_integer(), Some(8));
        zone_columns(&mut zone, true);
        assert_eq!(zone.columns["hostility"].as_integer(), Some(0));
        assert_eq!(zone.columns["trade_other_nations"].as_bool(), Some(true));
        zone.id = 300;
        zone_columns(&mut zone, true);
        assert_eq!(zone.columns["tax_castle"].as_integer(), Some(1));
        assert_eq!(zone.columns["tax_town"].as_integer(), Some(1));
    }

    #[test]
    fn map_632_nation_home_reflection() {
        assert_eq!(home_rectangle(10.0, 20.0, 3.0, 8.0), [10.0, -28.0, 13.0, -20.0]);
    }

    #[test]
    fn map_633_map_634_map_638_objectives_and_board() {
        let keeper = keeper(101, 98);
        assert_eq!(keeper["id"].as_integer(), Some(10198));
        assert_eq!(keeper["nation"].as_integer(), Some(1));
        assert_eq!(keeper["on_destroy"].as_str(), Some("count"));
        let flags = flag_objectives();
        assert_eq!(flags.len(), 11);
        assert_eq!(flags[6]["points"].as_integer(), Some(2));
        assert_eq!(flags[7]["points"].as_integer(), Some(1));
        let sections = board_sections();
        assert_eq!(sections[0]["numbered"].as_bool(), Some(false));
        assert_eq!(sections[4]["value_text"].as_str(), Some("ko.text.15901"));
    }

    #[test]
    fn map_630_map_883_map_884_map_885_map_886_kop_230_wars_and_waves() {
        let national = national_war(1, 0, Some(710));
        assert!(!national.contains_key("schedule"));
        assert_eq!(national["min_level"].as_integer(), Some(20));
        assert_eq!(
            national["notices"]["commanders"].as_str(),
            Some("ko.war.captains")
        );
        assert_eq!(
            national["notices"]["commander_killed"].as_str(),
            Some("ko.war.captain_killed")
        );
        assert_eq!(national["notices"]["no_winner"].as_str(), Some("ko.war.closing"));
        assert!(
            national["victory"]
                .as_array()
                .unwrap()
                .iter()
                .any(|rule| rule.as_str() == Some("captures"))
        );
        assert_eq!(national["cap"].as_integer(), Some(200));
        let closing = national["closing"].as_array().unwrap();
        assert!(
            closing
                .iter()
                .any(|step| step["action"].as_str() == Some("banish"))
        );
        assert_eq!(closing[1]["at"].as_integer(), Some(18));
        assert_eq!(closing[1]["action"].as_str(), Some("rewards"));
        let temple = temple_war(3, 60, 80);
        assert_eq!(temple["id"].as_integer(), Some(6));
        assert_eq!(temple["min_level"].as_integer(), Some(60));
        assert_eq!(temple["steps"][0]["at"].as_integer(), Some(300));
        assert!(!temple.contains_key("schedule"));
        let mapped = Wave {
            id: 42,
            band: 3,
            at: 31,
            template: 101,
            count: 7,
            position: [126, 48],
            range: 20,
            stage: 2,
        }
        .source();
        assert_eq!(mapped["war"].as_integer(), Some(6));
        assert_eq!(mapped["at"].as_integer(), Some(31));
        assert_eq!(mapped["z"].as_float(), Some(-48.0));
        assert_eq!(mapped["count"].as_integer(), Some(7));

        let source = cs_profile::MemorySource::new()
            .with(
                cs_profile::MANIFEST_ID,
                format!(
                    "name='test'\nversion='1.0.0'\nprofile_api='{}'\n[parts]\nvalues=['war']",
                    crate::PROFILE_API_TARGET
                ),
            )
            .with(
                "profile/war.toml",
                toml::to_string(&row([
                    ("homes_closed", true.into()),
                    (
                        "war",
                        Value::Array(vec![Value::Table(national), Value::Table(temple)]),
                    ),
                ]))
                .unwrap(),
            );
        let schema = cs_profile::engine::profile_schema().unwrap();
        let tables = cs_profile::engine::engine_tables().unwrap();
        let loaded = cs_profile::Profile::load(&source, &schema, &tables).unwrap();
        assert_eq!(loaded.list("war.definitions").unwrap().len(), 2);
    }

    // MAP-642 (KOP-239, MAP-664) and MAP-660: the war writer with no converted zone. The world program's texts are
    // `ko.war.<key>` strings with named fill-ins, each wrapped text wrapped exactly once and the others not at all;
    // wars stay unscheduled, reported with the optional schedule.
    #[test]
    fn map_642_660_war_announcements_and_no_schedule() {
        let data = ServerData::new(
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
        let zones = ZonesOutput {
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
        let directory = tempfile::tempdir().unwrap();
        let index = ClientIndex::build(directory.path()).unwrap();
        let mut strings = BTreeMap::new();
        let mut package = Package::default();
        write(
            &data,
            &index,
            &[],
            &zones,
            &mut strings,
            &mut report,
            &mut package,
        )
        .unwrap();
        let wrapped = |text: &str| text.starts_with("*** ") && text.ends_with(" ***");
        for (key, fill_ins, is_wrapped) in [
            ("opened", &[][..], true),
            ("closing", &[], true),
            ("banish", &[], true),
            ("victory", &["{winner}", "{killed}", "{lost}"], true),
            ("won", &["{nation}", "{killed}", "{lost}"], true),
            ("lost", &["{nation}", "{killed}", "{lost}"], true),
            ("captain_killed", &["{clan}", "{name}", "{nation}"], true),
            ("prize", &["{nation}", "{name}", "{amount}"], false),
            ("captains", &["{nation}", "{list}"], false),
            ("commander_entry", &["{clan}", "{name}"], false),
            ("clock", &["{hh}", "{mm}", "{ss}", "{ampm}"], false),
            ("keeper.90", &["{clan}", "{name}", "{nation}", "{fortress}"], true),
            ("keeper.98", &["{clan}", "{name}"], true),
            ("keeper.100", &["{clan}", "{name}"], true),
            (
                "temple.upcoming",
                &["{min_level}", "{max_level}", "{start}"],
                false,
            ),
        ] {
            let text = &strings[&format!("ko.war.{key}")];
            assert_eq!(wrapped(text), is_wrapped, "{key}: {text}");
            for fill_in in fill_ins {
                assert!(text.contains(fill_in), "{key}: {text}");
            }
            assert!(!text.contains('%'), "{key}: {text}");
        }
        for (key, text) in strings.iter().filter(|(key, _)| key.starts_with("ko.war.")) {
            assert!(text.matches("*** ").count() <= 1, "{key}: {text}");
        }
        // The gatekeeper notices take their nation's text (empty when the table lacks it) and fortress ordinal.
        let mut entries: BTreeMap<String, String> = [
            ("ko.text.11901", "Synthetic one"),
            ("ko.war.keeper.91", "{nation} {fortress} [{clan}][{name}]"),
            ("ko.war.keeper.92", "{nation}|{fortress}"),
        ]
        .into_iter()
        .map(|(key, value)| (key.to_owned(), value.to_owned()))
        .collect();
        keeper_texts(&mut entries);
        assert_eq!(entries["ko.war.keeper.91"], "Synthetic one 2nd [{clan}][{name}]");
        assert_eq!(entries["ko.war.keeper.92"], "|1st");

        // `program_text`: originals found in the server programs (synthetic here, among junk) replace the fallbacks,
        // their printf conversions renamed in order and their braces escaped; the unwrapped ones take the found
        // wrapper, as do the fallbacks; the gatekeeper template keeps its nation and ordinal for `keeper_texts`.
        {
            use crate::program_text::{Source, scan_files, test_entry};
            let table = [
                test_entry("ko.war.notice@wrapper", Source::Server, "<< %s >>", &["text"]),
                test_entry("ko.war.opened@inner", Source::Server, "Synthetic opening", &[]),
                test_entry(
                    "ko.war.victory@inner",
                    Source::Server,
                    "Synthetic %s won %d/%ld",
                    &["winner", "killed", "lost"],
                ),
                test_entry(
                    "ko.war.keeper.91@template_inner",
                    Source::Server,
                    "Synthetic %s %s [%s][%s]",
                    &["nation", "fortress", "clan", "name"],
                ),
                test_entry(
                    "ko.war.keeper.100@inner",
                    Source::Server,
                    "Synthetic {50% [%s][%s]",
                    &["clan", "name"],
                ),
                test_entry(
                    "ko.war.clock@no_ampm",
                    Source::Server,
                    "Synthetic %02d:%02d:%02d",
                    &["hh", "mm", "ss"],
                ),
            ];
            let mut bytes = b"\x90\x01junk\0".to_vec();
            for text in [
                "<< %s >>",
                "Synthetic opening",
                "Synthetic %s won %d/%ld",
                "Synthetic %s %s [%s][%s]",
                "Synthetic {50% [%s][%s]",
                "Synthetic %02d:%02d:%02d",
            ] {
                bytes.extend(text.as_bytes());
                bytes.extend(b"\0\x07");
            }
            let mut data = data;
            data.program_texts =
                std::sync::Arc::new(scan_files(&table, vec![(Source::Server, "world", bytes)]));
            let mut report = data.report();
            let mut strings = BTreeMap::new();
            write(
                &data,
                &index,
                &[],
                &zones,
                &mut strings,
                &mut report,
                &mut Package::default(),
            )
            .unwrap();
            for (key, text) in [
                ("opened", "<< Synthetic opening >>"),
                ("victory", "<< Synthetic {winner} won {killed}/{lost} >>"),
                ("closing", "<< The war ends soon. >>"),
                (
                    "keeper.91",
                    "<< Synthetic {nation} {fortress} [{clan}][{name}] >>",
                ),
                ("keeper.100", "<< Synthetic {{50% [{clan}][{name}] >>"),
                ("clock", "Synthetic {hh:int:02}:{mm:int:02}:{ss:int:02} {ampm}"),
            ] {
                assert_eq!(strings[&format!("ko.war.{key}")], text, "{key}");
            }
            strings.insert("ko.text.11901".into(), "Synthetic one".into());
            keeper_texts(&mut strings);
            assert_eq!(
                strings["ko.war.keeper.91"],
                "<< Synthetic Synthetic one 2nd [{clan}][{name}] >>"
            );
        }
        assert!(report.c6_findings.iter().any(|finding| {
            finding
                .reason
                .starts_with("MAP-660: wars are unscheduled by default")
        }));
        let profile: Table =
            toml::from_slice(&package.asset(&"profile/war.toml".parse().unwrap()).unwrap().bytes).unwrap();
        for war in profile["war"].as_array().unwrap() {
            assert!(war.get("schedule").is_none());
        }
    }

    /// KOP-237: `duel.same_zone` true; `duel.zones` the converted zones except 480, 300, the frontier destination and
    /// war 1's battlefield (610, KOP-235); the two point areas at (120, −115) and (135, −115); fights in arena 480;
    /// the stadium zones from 510 up, two rules (`chief`, `survival`) and lobby music 20010. The zone server files
    /// go through the zone-server parser.
    #[test]
    fn kop_237_duel_zones_areas_and_arenas() {
        use crate::server::zones::toml_doc::{StartDoc, ZoneServerDoc};

        let data = ServerData::new(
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
        let zone_servers = [110, 210, 300, 480, 510, 520, 530, 610, 620, 710]
            .into_iter()
            .map(|id| {
                let doc = ZoneServerDoc {
                    format: cs_formats::zone_server::FORMAT_VERSION,
                    events: None,
                    walk_grid: None,
                    start: StartDoc {
                        position: [1.0, 0.0, -1.0],
                        heading: 0.0,
                    },
                    weather: None,
                    binds: Vec::new(),
                    warps: Vec::new(),
                    spawns: Vec::new(),
                    objects: Vec::new(),
                    switches: Vec::new(),
                    areas: Vec::new(),
                    surfaces: Vec::new(),
                };
                (id, doc.into_validated_asset(id).unwrap().1)
            })
            .collect();
        let zones = ZonesOutput {
            global_events: Vec::new(),
            assets: Vec::new(),
            strings: BTreeMap::new(),
            warp_texts: Vec::new(),
            zone_servers,
            frontier_zone: Some(710),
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
        let directory = tempfile::tempdir().unwrap();
        let index = ClientIndex::build(directory.path()).unwrap();
        let mut package = Package::default();
        write(
            &data,
            &index,
            &[],
            &zones,
            &mut BTreeMap::new(),
            &mut report,
            &mut package,
        )
        .unwrap();
        let profile: Table =
            toml::from_slice(&package.asset(&"profile/war.toml".parse().unwrap()).unwrap().bytes).unwrap();
        let ints = |value: &Value| -> Vec<i64> {
            value
                .as_array()
                .unwrap()
                .iter()
                .map(|value| value.as_integer().unwrap())
                .collect()
        };
        let duel = &profile["duel"];
        assert_eq!(duel["same_zone"].as_bool(), Some(true));
        assert_eq!(ints(&duel["zones"]), [110, 210, 510, 520, 530, 620]);
        assert_eq!(ints(&duel["arenas"]), [480]);
        // KOP-237 (Q-2490, Q-2508): with 480, accepting only moves, without a time limit or hostility; so does a clan
        // challenge, to the duel's points, the other members to the stock point.
        let clan_battle = &profile["clan_battle"];
        assert_eq!(ints(&clan_battle["zones"]), [480]);
        assert_eq!(clan_battle["mode"].as_str(), Some("move"));
        assert_eq!(clan_battle["places"], duel["areas"]);
        assert_eq!(clan_battle["members_place"].as_array().map(Vec::len), Some(4));
        assert!(clan_battle.get("areas").is_none() && clan_battle.get("members_area").is_none());
        assert_eq!(duel["mode"].as_str(), Some("move"));
        assert!(duel.get("max_seconds").is_none() && duel.get("hostility").is_none());
        let areas: Vec<Vec<f64>> = duel["areas"]
            .as_array()
            .unwrap()
            .iter()
            .map(|area| {
                area.as_array()
                    .unwrap()
                    .iter()
                    .map(|v| v.as_float().unwrap())
                    .collect()
            })
            .collect();
        assert_eq!(
            areas,
            [[120.0, -115.0, 120.0, -115.0], [135.0, -115.0, 135.0, -115.0]]
        );
        let arena = &profile["arena"];
        assert_eq!(ints(&arena["stadium_zones"]), [510, 520, 530]);
        assert_eq!(arena["stadiums"].as_integer(), Some(3));
        assert_eq!(arena["rules"].as_integer(), Some(2));
        assert_eq!(
            arena["rule_kinds"],
            Value::Array(vec!["chief".into(), "survival".into()])
        );
        let wkc: Table =
            toml::from_slice(&package.asset(&"profile/wkc.toml".parse().unwrap()).unwrap().bytes).unwrap();
        assert_eq!(wkc["wkc"]["arena"]["music"].as_integer(), Some(20010));
    }

    /// The written `profile/wkc.toml`, loaded through the pinned loader.
    fn written_wkc() -> cs_profile::Profile {
        let mut package = Package::default();
        write_cloak_ui(&mut package).unwrap();
        write_war_ui(&mut package).unwrap();
        let files = ["profile/wkc.toml", cs_profile::engine::items_ui::FILE].map(|file| {
            let asset = package.asset(&file.parse().unwrap()).unwrap();
            (file.to_owned(), asset.bytes.clone())
        });
        crate::profile::load_written(&["wkc"], &files)
    }

    /// MAP-649 (Q-2533): the reported player's box is written exactly when the engine declares it.
    #[test]
    fn q2533_the_reported_player_s_box() {
        let profile = written_wkc();
        let expected = report_reported_declared().then_some(REPORT_REPORTED);
        assert_eq!(profile.str("wkc.report.reported"), expected);
    }

    /// KOP-238 (Q-2555): the report list's page texts, once the engine declares them, name the report strings that read
    /// "1 / 1"; each holds only the placeholder its key fills.
    #[test]
    fn q2555_the_report_list_s_pages() {
        let profile = written_wkc();
        let declared = report_pages_declared();
        for (key, id, text) in REPORT_PAGES {
            assert_eq!(
                profile.str(&format!("wkc.report.{key}")),
                declared.then_some(id),
                "{key}"
            );
            let placeholder = if key == "page_text" { "{page}" } else { "{pages}" };
            assert_eq!(text.matches('{').count(), 1, "{key}");
            assert!(text.contains(placeholder), "{key}");
        }
        assert_eq!(
            format!(
                "{}{}",
                REPORT_PAGES[0].2.replace("{page}", "1"),
                REPORT_PAGES[1].2.replace("{pages}", "1")
            ),
            "1 / 1"
        );
    }

    /// KOP-238 (MAP-649): the siege, ruler, treasury, arena, report and question values the row lists, read back
    /// through the pinned loader.
    #[test]
    fn kop_238_report_and_window_values() {
        let profile = written_wkc();
        crate::profile::assert_values(
            &profile,
            r#"
            "wkc.siege.applicants_text" = "ko.text.10214"
            "wkc.siege.chosen_text" = "ko.text.10215"
            "wkc.siege.fee_text" = "ko.text.10217"
            "wkc.siege.kind.register_from" = "ko.text.10102"
            "wkc.siege.kind.register_until" = "ko.text.10102"
            "wkc.siege.kind.siege" = "ko.text.10101"
            "wkc.ruler_choice.against_label" = "ko.text.11393"
            "wkc.treasury.check" = "ko.text.11412"
            "wkc.treasury.amount" = "ko.text.11405"
            "wkc.treasury.ruler" = { 1 = "ko.text.11399", 2 = "ko.text.11400" }
            "wkc.treasury.citizen" = { 1 = "ko.text.11403", 2 = "ko.text.11404" }
            "wkc.arena.count_prompt" = "ko.text.6034"
            "wkc.arena.keys" = { join = "J", create = "C", visit = "V" }
            "wkc.arena.music_fade" = 3
            "wkc.arena.kind" = { clan = "ko.text.7001", single = "ko.text.7002" }
            "wkc.arena.state" = { waiting = "ko.text.7005", playing = "ko.text.7004" }
            "wkc.arena.state_colour" = { waiting = 0xff80ff80, playing = 0xffff8080 }
            "wkc.arena.visit" = "ko.text.7046"
            "wkc.arena.password_prompt" = "ko.text.7047"
            "wkc.arena.not_manager" = "ko.text.7103"
            "wkc.arena.manager_colour" = 0xffffff00
            "wkc.arena.ready_colour" = 0xffffff00
            "wkc.arena.stadium" = { 1 = "ko.text.7200", 2 = "ko.text.7201", 3 = "ko.text.7202" }
            "wkc.arena.rule" = { 1 = "ko.text.7300", 2 = "ko.text.7301" }
            "wkc.report.max_bytes" = 30
            "wkc.report.authority" = "gm_level >= 2 | title:1"
            "wkc.report.fields" = { target = "ko.text.11518", reporter = "ko.text.11519", date = "ko.text.11521" }
            "wkc.report.labels" = { cancel = "ko.text.11522", close = "ko.text.11523", consent = "ko.text.11524", object = "ko.text.11525" }
            "wkc.report.prompt" = "ko.text.11529"
            "wkc.question.prompt" = "ko.text.11505"
            "wkc.question.asked" = "ko.text.11506"
            "wkc.question.answered" = "ko.text.11507"
            "wkc.question.no_answer" = "ko.text.11509"
            "wkc.question.detained" = "ko.text.11510"
            "wkc.question.remaining" = "ko.text.11508"
            "#,
        );
    }

    /// KOP-233 (51o §7.6, MAP-638): the board's sections and rows: the ruler; three heroes for each of three wars;
    /// ladder and clan places 1 to 10; three battle kings for each of three wars with their kill text.
    #[test]
    fn kop_233_board_sections() {
        let sections: Vec<_> = board_sections()
            .iter()
            .map(|section| {
                (
                    section["group"].as_str().unwrap().to_owned(),
                    section["rows"].as_integer().unwrap(),
                    section
                        .get("value_text")
                        .and_then(Value::as_str)
                        .map(str::to_owned),
                )
            })
            .collect();
        assert_eq!(
            sections,
            [
                ("King_Base".to_owned(), 1, None),
                ("WarHero_base".to_owned(), 9, None),
                ("LadderRanking_base".to_owned(), 10, None),
                ("ClanRanking_base".to_owned(), 10, None),
                ("BattleKing_base".to_owned(), 9, Some("ko.text.15901".to_owned())),
            ]
        );
    }

    /// KOP-239 (KOP-083): wars 1 and 2 announce through these strings only; war 1 adds the captain lines.
    #[test]
    fn kop_239_war_notices() {
        let common = [
            ("opened", "ko.war.opened"),
            ("victory", "ko.war.victory"),
            ("won", "ko.war.won"),
            ("lost", "ko.war.lost"),
            ("no_winner", "ko.war.closing"),
            ("banish", "ko.war.banish"),
        ];
        for id in [1, 2] {
            let war = national_war(id, 640, Some(710));
            let mut expected: Table = common
                .iter()
                .map(|&(key, text)| (key.into(), text.into()))
                .collect();
            if id == 1 {
                expected.insert("commanders".into(), "ko.war.captains".into());
                expected.insert("commander_killed".into(), "ko.war.captain_killed".into());
            }
            assert_eq!(war["notices"], Value::Table(expected), "war {id}");
        }
    }
}
