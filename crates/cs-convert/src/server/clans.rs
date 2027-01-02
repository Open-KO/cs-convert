//! Clan duties, tiers and ranking definitions from MAP-586 and KOP-200/201/206.

use std::collections::{BTreeMap, BTreeSet};

use cs_pack_core::{AssetKind, Role};
use ko_formats::{server_export::Severity, tbl::Cell};
use toml::{Table, Value};

use super::{ServerReport, tables::write_source};
use crate::{
    asset::{Target, ValidatedAsset},
    index::{ClientIndex, fold},
    plugin::FormatResult,
    raw_table,
    writer::Package,
};

const CHIEF: &[&str] = &[
    "invite",
    "remove",
    "appoint",
    "notice",
    "disband",
    "transfer",
    "alliance",
    "symbol",
    "points_method",
    "clan_war",
    "donate",
];
const DONATE: &[&str] = &["donate"];

fn text(id: i32) -> Value {
    format!("ko.text.{id}").into()
}

fn flags(names: &[&str]) -> Value {
    Value::Array(names.iter().map(|&name| name.into()).collect())
}

fn duties() -> Vec<Table> {
    [
        (1, Some(2714), Some(2714), CHIEF, 1, false, 0),
        (
            2,
            Some(2720),
            Some(2720),
            &["invite", "notice", "donate"],
            3,
            true,
            1,
        ),
        (3, Some(2717), None, &[], 0, false, 2),
        (4, Some(2718), None, DONATE, 0, false, 2),
        (5, Some(2715), Some(2715), DONATE, 0, true, 2),
        (6, Some(2716), None, DONATE, 0, false, 2),
        (
            100,
            None,
            Some(2714),
            &["invite", "notice", "clan_war", "donate"],
            0,
            false,
            2,
        ),
        (101, None, None, DONATE, 0, false, 2),
        (102, None, None, DONATE, 0, false, 2),
        (103, None, None, DONATE, 0, false, 2),
        (104, None, None, DONATE, 0, false, 2),
    ]
    .into_iter()
    .map(|(id, label, field_label, permissions, max, appointable, sort)| {
        let mut row = Table::from_iter([
            ("id".into(), id.into()),
            ("permissions".into(), flags(permissions)),
            ("chief".into(), (id == 1).into()),
            ("max".into(), max.into()),
            ("appointable".into(), appointable.into()),
            ("sort".into(), sort.into()),
            ("external".into(), (!matches!(id, 1 | 2 | 5)).into()),
        ]);
        row.extend(label.map(|label| ("label".into(), text(label))));
        row.extend(field_label.map(|label| ("field_label".into(), text(label))));
        row
    })
    .collect()
}

fn tiers(package: &Package) -> FormatResult<Vec<Table>> {
    (1..=12)
        .map(|id| {
            let grade_text = match id {
                1 => 15724,
                2 => 15700,
                3..=7 => 15701,
                _ => 15702,
            };
            let mut row =
                Table::from_iter([("id".into(), id.into()), ("grade_text".into(), text(grade_text))]);
            if id >= 2 {
                let mut features = vec!["symbol", "alliance", "clan_war", "clan_battle", "alt_page"];
                if id >= 3 {
                    features.extend(["donate", "points_method"]);
                }
                row.insert("features".into(), flags(&features));
            }
            if id == 2 {
                row.insert("cloak_emblem_max_grade".into(), 2.into());
            }
            if id >= 3 {
                let display_grade = if id <= 7 { 8 - id } else { 13 - id };
                row.insert("display_grade".into(), display_grade.into());
                let picture = Target::Texture.asset_id(&format!("ui/el_grade_{}.dxt", id + 3))?;
                if package.asset(&picture).is_some() {
                    row.insert("picture".into(), picture.to_string().into());
                }
            }
            Ok(row)
        })
        .collect()
}

fn rankings() -> Vec<Table> {
    [
        (1, "clan", "points", "none", 1000, true),
        (2, "character", "stat.national_points_month", "nation", 100, true),
        (3, "clan_member", "stat.national_points", "nation", 100, false),
        (4, "clan", "points", "nation", 5, true),
        (5, "clan", "points", "nation", 10, false),
    ]
    .into_iter()
    .map(|(id, subject, score, partition, size, public)| {
        let mut row = Table::from_iter([
            ("id".into(), id.into()),
            ("subject".into(), subject.into()),
            ("score".into(), score.into()),
            ("partition".into(), partition.into()),
            ("size".into(), size.into()),
            ("at_midnight".into(), true.into()),
            ("sets_clan_ranking".into(), (id == 1).into()),
            ("public".into(), public.into()),
        ]);
        if id == 2 {
            row.insert("tiebreak".into(), "stat.national_points".into());
        }
        row
    })
    .collect()
}

fn cloak_rows(id: u32, price: u32, grade: u32, points: u32, tier: u32) -> (Table, Table) {
    let mapped_id = if id == 0 { 10_000 } else { id };
    let model = if (8..=12).contains(&tier) {
        200_000_002
    } else {
        200_000_001
    };
    let mut design = Table::from_iter([
        ("id".into(), i64::from(mapped_id).into()),
        ("plug_model".into(), model.into()),
        ("grade".into(), i64::from(grade).into()),
        ("label".into(), format!("ko.cloak.{id}").into()),
    ]);
    if tier != 0 {
        design.insert("tier".into(), i64::from(tier).into());
    }
    let prices = Table::from_iter([
        ("cloak".into(), i64::from(mapped_id).into()),
        ("price".into(), i64::from(price).into()),
        (
            "clan_points".into(),
            i64::from(if price == 0 { points } else { 0 }).into(),
        ),
        ("min_tier".into(), i64::from(tier).into()),
        ("max_grade".into(), i64::from(grade).into()),
        ("owner_only".into(), false.into()),
        ("listed".into(), (!matches!(id, 0 | 99)).into()),
    ]);
    (design, prices)
}

fn unsigned(cell: &Cell) -> Option<u32> {
    match *cell {
        Cell::U32(value) => Some(value),
        Cell::U16(value) => Some(value.into()),
        Cell::U8(value) => Some(value.into()),
        Cell::I32(value) => value.try_into().ok(),
        Cell::I16(value) => value.try_into().ok(),
        Cell::I8(value) => value.try_into().ok(),
        _ => None,
    }
}

fn write_cloaks(
    raw: &raw_table::Sources,
    strings: &mut BTreeMap<String, String>,
    report: &mut ServerReport,
    package: &mut Package,
) -> FormatResult<()> {
    let Some(stock) = raw.table("cloak") else {
        return Ok(());
    };
    let mut designs = Vec::new();
    let mut prices = Vec::new();
    let mut pairs = BTreeSet::new();
    let mut colors = BTreeSet::new();
    let mut ids = BTreeSet::new();
    for (&id, cells) in &stock.rows {
        let fields = [2, 3, 4, 5, 6].map(|index| unsigned(&cells[index]));
        let [Some(price), Some(item), Some(grade), Some(points), Some(tier)] = fields else {
            report.c6_find(
                Severity::Warning,
                std::path::Path::new("data/cloak.tbl"),
                0,
                None,
                "MAP-722: non-integer or negative cloak field",
            );
            continue;
        };
        let mapped_id = if id == 0 { 10_000 } else { id };
        if mapped_id > u32::from(u16::MAX)
            || tier > 12
            || grade > u32::from(u8::MAX)
            || !ids.insert(mapped_id)
        {
            report.c6_find(
                Severity::Warning,
                std::path::Path::new("data/cloak.tbl"),
                0,
                None,
                "MAP-722: invalid or duplicate mapped cloak key, tier or grade",
            );
            continue;
        }
        if item != 0 {
            report.c6_find(
                Severity::Warning,
                std::path::Path::new("data/cloak.tbl"),
                0,
                None,
                "MAP-722: purchase item requirement omitted",
            );
        }
        let (mut design, price_row) = cloak_rows(id, price, grade, points, tier);
        let color = id % 100;
        let pattern = id / 100;
        if !matches!(id, 0 | 99) {
            colors.insert(color);
            pairs.insert((color, pattern));
        }
        for (column, kind, number) in [("texture", "c", color), ("blend_texture", "m", pattern)] {
            if kind == "m" && number == 0 {
                continue;
            }
            let asset = Target::Texture.asset_id(&cloak_texture(kind, number))?;
            if package.asset(&asset).is_some() {
                design.insert(column.into(), asset.to_string().into());
            } else {
                report.c6_find(
                    Severity::Warning,
                    std::path::Path::new("data/cloak.tbl"),
                    0,
                    Some(column),
                    "MAP-722: cloak artwork unavailable",
                );
            }
        }
        let label = cells[1]
            .string_bytes()
            .and_then(|bytes| ko_formats::text::decode_cp949(bytes).ok());
        if label.as_deref().is_none_or(str::is_empty) {
            report.c6_find(
                Severity::Warning,
                std::path::Path::new("data/cloak.tbl"),
                0,
                Some("label"),
                "MAP-499A: missing or empty cloak text",
            );
        }
        strings.insert(format!("ko.cloak.{id}"), label.unwrap_or_default().into_owned());
        designs.push(design);
        prices.push(price_row);
    }
    for color in colors {
        for pattern in 0..=5 {
            if !pairs.contains(&(color, pattern)) {
                report.c6_find(
                    Severity::Warning,
                    std::path::Path::new("data/cloak.tbl"),
                    0,
                    None,
                    format!("MAP-881: missing cloak grid pair ({color}, {pattern})"),
                );
            }
        }
    }
    write_source("clan_cloaks", Role::Both, designs, package, report)?;
    write_source("clan_cloak_prices", Role::Server, prices, package, report)
}

pub(super) fn write(
    index: &ClientIndex,
    raw: &raw_table::Sources,
    zones: &super::zones::ZonesOutput,
    strings: &mut BTreeMap<String, String>,
    report: &mut ServerReport,
    package: &mut Package,
) -> FormatResult<()> {
    report.stock_symbol_caches_skipped = index.counts().stock_symbol_caches_skipped.unwrap_or_default();
    report_windows(package, report)?;
    let tiers = tiers(package)?;
    write_cloaks(raw, strings, report, package)?;
    write_source("clan_duties", Role::Both, duties(), package, report)?;
    write_source("clan_tiers", Role::Both, tiers, package, report)?;
    write_source("rankings", Role::Server, rankings(), package, report)?;
    let mut social: Table = toml::from_str(SOCIAL_VALUES)?;
    social["clans"].as_table_mut().expect("clans group").insert(
        "create_zones".into(),
        Value::Array(
            zones
                .zone_servers
                .keys()
                .copied()
                .filter(|&zone| zone < 100)
                .map(|zone| i64::from(zone).into())
                .collect(),
        ),
    );
    let emblems = (1..=2)
        .flat_map(|nation| {
            (1..=5).map(move |place| {
                Value::Table(Table::from_iter([
                    ("nation".into(), nation.into()),
                    ("place".into(), place.into()),
                    ("slot".into(), ((nation - 1) * 5 + place).into()),
                ]))
            })
        })
        .collect();
    social["rankings"].as_table_mut().expect("rankings group").insert(
        "top_clans".into(),
        Value::Table(Table::from_iter([
            ("ranking".into(), 4.into()),
            ("emblems".into(), Value::Array(emblems)),
        ])),
    );
    let marks = rank_marks();
    social["rankings"]
        .as_table_mut()
        .expect("rankings profile group")
        .insert("marks".into(), Value::Array(marks));
    social["social"]
        .as_table_mut()
        .expect("social group")
        .insert("results".into(), Value::Array(result_rows()));
    let available = |source: &str| -> FormatResult<Option<Value>> {
        let id = Target::Texture.asset_id(source)?;
        Ok(package.asset(&id).map(|_| id.to_string().into()))
    };
    // MAP-601 (Q-2586): each source's file is the name the preview window tells the player, where it gives one.
    if let Some(Value::Array(sources)) = social["clans"]["symbol"].get_mut("sources") {
        for source in sources.iter_mut().filter_map(Value::as_table_mut) {
            let label = source
                .get("label_controls")
                .and_then(Value::as_array)
                .and_then(|labels| labels.first())
                .and_then(Value::as_str)
                .map(str::to_owned);
            let ending = source
                .get("file")
                .and_then(Value::as_str)
                .and_then(|file| file.rsplit_once('.'))
                .map(|(_, ending)| format!(".{ending}"));
            if let (Some(label), Some(ending)) = (label, ending)
                && let Some(file) = symbol_file_name(package, &label, &ending)?
            {
                source.insert("file".into(), file.into());
            }
        }
    }
    if let Some(placeholder) = available("symbol_us/symbolmark.dxt")? {
        social["clans"]["symbol"]
            .as_table_mut()
            .expect("symbol group")
            .insert("placeholder".into(), placeholder);
    }
    for (key, source) in LETTER_ICONS {
        if let Some(icon) = available(source)? {
            social["mail"]
                .as_table_mut()
                .expect("mail group")
                .insert(key.into(), icon);
        }
    }
    let mut grade_pictures = Vec::new();
    for grade in 1..=5 {
        let source = format!("ui/el_grade_{grade}.dxt");
        match available(&source)? {
            Some(picture) => grade_pictures.push(picture),
            None => {
                report.c6_find(
                    Severity::Warning,
                    std::path::Path::new(&source),
                    0,
                    None,
                    "MAP-584: clan grade artwork unavailable",
                );
                break;
            }
        }
    }
    // The list is indexed by grade, so a missing image ends the contiguous prefix.
    social["clans"]
        .as_table_mut()
        .expect("clans group")
        .insert("grade_pictures".into(), Value::Array(grade_pictures));
    let mut duty_symbols = Vec::new();
    for nation in 1..=2 {
        if let Some(texture) = available(&format!("symbol_us/s_0_{nation}_0.dxt"))? {
            duty_symbols.push(Value::Table(Table::from_iter([
                ("duty".into(), 100.into()),
                ("nation".into(), nation.into()),
                ("texture".into(), texture),
            ])));
        }
    }
    social["clans"]
        .as_table_mut()
        .expect("clans group")
        .insert("duty_symbols".into(), Value::Array(duty_symbols));
    // KOP-216 (Q-1162, Q-1667): the beginner-helper mark, drawn where a rank mark goes when there is none, on entity
    // state bit 16, which `entities.quest_state_bits` holds while quest 50 is `active` (NQS-070, CSC-012).
    if let Some(texture) = available("symbol_us/s_0_4_0.dxt")? {
        social["clans"].as_table_mut().expect("clans group").insert(
            "title_symbols".into(),
            Value::Array(vec![Value::Table(Table::from_iter([
                ("state_bit".into(), super::quests::BEGINNER_STATE_BIT.into()),
                ("texture".into(), texture),
            ]))]),
        );
    }
    let mut mark_textures = Vec::new();
    for mark in RANK_MARKS {
        if let Some(texture) = rank_mark_sources(index, mark).find_map(|key| available(key).ok().flatten()) {
            mark_textures.push(Value::Table(Table::from_iter([
                ("mark".into(), mark.into()),
                ("texture".into(), texture),
            ])));
        }
    }
    let rankings = social["rankings"].as_table_mut().expect("rankings group");
    rankings.insert("mark_textures".into(), Value::Array(mark_textures));
    rankings.insert(
        "mark_wide".into(),
        Value::Array((20..=25).chain(30..=35).map(Value::from).collect()),
    );
    package.add(vec![ValidatedAsset::toml(
        "profile/social.toml",
        AssetKind::Profile,
        Role::Both,
        &social,
    )?])?;
    let mut presentation: Table = toml::from_str(SOCIAL_PRESENTATION)?;
    let join_sound = crate::cli::sound::MappedSound::new(index, "snd/ui_button2.wav")?;
    if let Some((_, encoded)) = cs_pack_core::folder::AudioSource::resolve(&join_sound.id, false)?
        && let Some(id) = room_join_sound(package, &encoded.to_string())?
    {
        presentation["rooms"]
            .as_table_mut()
            .expect("room presentation")
            .insert("join_sound".into(), id);
    }
    symbol_cost_line(
        &mut presentation,
        cs_profile::engine::profile_schema()?
            .entry(SYMBOL_COST_LINE)
            .is_some(),
    );
    package.merge_toml(
        "profile/social.toml",
        AssetKind::Profile,
        Role::Both,
        &presentation,
    )?;
    // MAP-587's clan and knights words and MAP-588's sub task bar buttons are in the helper's command list and
    // `hlp.subbar` (MAP-704, MAP-705), which own `profile/hud.toml`.
    for (id, text) in [
        ("ranking_score", "{score}"),
        ("offline_duty", "...."),
        ("alliance_total", "Alliance clans: {count}"),
        ("alliance_count", "{count}"),
        ("room_count", "{count}/{max}"),
        ("event_joined", "{name} has joined the clan."),
        ("event_left", "{name} has left the clan."),
        ("event_removed", "{name} has been removed from the clan."),
        ("event_duty", "{name}'s clan duty has changed."),
        ("event_chief", "{other} is now the clan leader."),
        ("event_disbanded", "The clan has been disbanded."),
        ("removed_self", "You have been removed from the clan."),
        ("clan_notice_title", "Clan notice"),
        ("unknown_grade", "Unknown rank"),
        ("points_total", "{points}"),
        ("points_div", "{points_div}"),
        ("failed", "The request failed."),
        ("notice_too_long", "The clan notice is too long."),
    ] {
        strings.insert(format!("ko.social.{id}"), text.into());
    }
    report.value_groups.insert("social".into());
    Ok(())
}

fn room_join_sound(package: &Package, asset_id: &str) -> FormatResult<Option<Value>> {
    Ok(crate::profile::skill_tables::package_rows(package, "sound")?
        .into_iter()
        .filter(|row| row.get("asset").and_then(Value::as_str) == Some(asset_id))
        .filter_map(|row| row.get("id").and_then(Value::as_integer))
        .min()
        .map(Value::from))
}

#[derive(Clone, Copy)]
enum ResultText {
    Stock(u32),
    Profile(&'static str),
    Hidden,
}

use ResultText::{Hidden, Profile, Stock};

type ResultGroup = (
    &'static [&'static str],
    &'static str,
    u32,
    &'static [(&'static str, ResultText)],
);

const YELLOW: u32 = 0xffffff00;
const WHITE: u32 = 0xffffffff;
const RED: u32 = 0xffff3b3b;
const ORANGE: u32 = 0xffff6600;
const CLAN_MEMBERSHIP: &[&str] = &["clan_invite", "clan_join", "clan_remove", "clan_duty"];
const FAILED: ResultText = Profile("ko.social.failed");

const SOCIAL_RESULTS: &[ResultGroup] = &[
    (
        &["clan_create"],
        "box",
        YELLOW,
        &[
            ("ok", Stock(6505)),
            ("level_too_low", Stock(6500)),
            ("not_enough_money", Stock(6501)),
            ("already_in_clan", Stock(6503)),
            ("too_soon", Stock(6502)),
            ("limit", Stock(6502)),
            ("name_invalid", Stock(7698)),
            ("name_too_long", Stock(7651)),
            ("*", Stock(6504)),
        ],
    ),
    (
        CLAN_MEMBERSHIP,
        "line",
        YELLOW,
        &[
            ("not_found", Stock(6518)),
            ("offline", Stock(6518)),
            ("dead", Stock(6517)),
            ("other_nation", Stock(6516)),
            ("already_in_clan", Stock(6515)),
            ("no_permission", Stock(6514)),
            ("not_in_clan", Stock(6513)),
            ("clan_full", Stock(6512)),
            ("self", Stock(6519)),
            ("not_member", Stock(6520)),
            ("declined", Stock(6522)),
            ("wrong_zone", Stock(6523)),
        ],
    ),
    (&["clan_join"], "line", YELLOW, &[("ok", Stock(6511))]),
    (
        &["clan_invite"],
        "line",
        0xffff0000,
        &[("no_target", Stock(7680))],
    ),
    (CLAN_MEMBERSHIP, "line", YELLOW, &[("ok", Hidden), ("*", FAILED)]),
    (
        &["clan_leave", "clan_disband"],
        "line",
        YELLOW,
        &[
            ("ok", Stock(6509)),
            ("wrong_zone", Stock(6523)),
            ("in_progress", Stock(6908)),
            ("*", Stock(6510)),
        ],
    ),
    (
        &["clan_notice"],
        "line",
        YELLOW,
        &[
            ("no_permission", Stock(6514)),
            ("too_long", Profile("ko.social.notice_too_long")),
            ("*", FAILED),
        ],
    ),
    (
        &["clan_transfer"],
        "line",
        WHITE,
        &[
            ("ok", Stock(15722)),
            ("no_permission", Stock(15718)),
            ("not_allowed", Stock(15726)),
            ("unavailable", Stock(15726)),
            ("too_soon", Stock(15726)),
            ("*", Stock(15723)),
        ],
    ),
    (
        &["clan_donate"],
        "line",
        WHITE,
        &[
            ("ok", Stock(15703)),
            ("tier_too_low", Stock(15707)),
            ("points_too_low", Stock(15706)),
            ("*", Stock(15725)),
        ],
    ),
    (
        &["clan_method"],
        "line",
        WHITE,
        &[
            ("ok", Hidden),
            ("tier_too_low", Stock(15727)),
            ("*", Stock(15728)),
        ],
    ),
    (
        &[
            "alliance_invite",
            "alliance_join",
            "alliance_remove",
            "alliance_leave",
        ],
        "none",
        YELLOW,
        &[("*", Hidden)],
    ),
    (&["symbol_upload"], "box", YELLOW, &[("ok", Stock(7610))]),
    (
        &["symbol_check", "symbol_upload"],
        "box",
        YELLOW,
        &[
            ("no_permission", Stock(2732)),
            ("tier_too_low", Stock(2732)),
            ("not_enough_money", Stock(2733)),
            ("*", Stock(7611)),
        ],
    ),
    (
        &["clan_war"],
        "box",
        YELLOW,
        &[
            ("offline", Stock(6901)),
            ("not_found", Stock(6901)),
            ("dead", Stock(6902)),
            ("other_nation", Stock(6903)),
            ("no_permission", Stock(6904)),
            ("tier_too_low", Stock(6904)),
            ("declined", Stock(6905)),
            ("not_member", Stock(6906)),
            ("wrong_zone", Stock(6907)),
            ("in_progress", Stock(6908)),
            ("not_in_progress", Stock(6909)),
            ("*", FAILED),
        ],
    ),
    (
        &["clan_battle"],
        "line",
        RED,
        &[
            ("wrong_zone", Stock(10956)),
            ("no_permission", Stock(10957)),
            ("tier_too_low", Stock(10957)),
            ("*", Stock(10955)),
        ],
    ),
    (&["friend_add"], "line", 0xffff0000, &[("no_target", Stock(7680))]),
    (
        &["friend_add"],
        "box",
        YELLOW,
        &[("ok", Hidden), ("limit", Stock(10401)), ("*", Stock(10400))],
    ),
    (
        &["friend_remove"],
        "box",
        YELLOW,
        &[("ok", Hidden), ("not_found", Stock(10403)), ("*", Stock(10402))],
    ),
    (
        &["mail_send"],
        "line",
        ORANGE,
        &[
            ("self", Stock(12414)),
            ("too_long", Stock(12416)),
            ("amount_too_high", Stock(12415)),
            ("not_enough_money", Stock(12412)),
            ("item_not_allowed", Stock(12421)),
            ("not_allowed", Stock(12422)),
            ("dead", Stock(12426)),
            ("*", Stock(12413)),
        ],
    ),
    (&["mail_take"], "box", ORANGE, &[("no_space", Stock(10714))]),
    (
        &["mail_take"],
        "line",
        ORANGE,
        &[
            ("ok", Hidden),
            ("too_heavy", Stock(12424)),
            ("stale", Stock(12423)),
            ("not_found", Stock(12423)),
            ("*", Stock(12425)),
        ],
    ),
    (&["mail_delete", "mail_read"], "none", YELLOW, &[("*", Hidden)]),
    (
        &["room_create"],
        "line",
        YELLOW,
        &[
            ("busy", Stock(16006)),
            ("name_invalid", Stock(16000)),
            ("amount_too_high", Stock(16001)),
            ("amount_too_low", Stock(16002)),
            ("*", Hidden),
        ],
    ),
    (
        &["room_enter"],
        "line",
        YELLOW,
        &[
            ("password", Stock(16009)),
            ("full", Stock(16010)),
            ("not_allowed", Stock(16015)),
            ("too_far", Stock(16014)),
            ("*", Hidden),
        ],
    ),
    (
        &["room_password"],
        "line",
        YELLOW,
        &[("no_permission", Stock(16011))],
    ),
    (
        &["room_leave", "room_say", "room_kick"],
        "none",
        YELLOW,
        &[("*", Hidden)],
    ),
    (
        &["name_change"],
        "box",
        YELLOW,
        &[
            ("already_in_clan", Stock(7670)),
            ("no_permission", Stock(7712)),
            ("*", FAILED),
        ],
    ),
];

/// KOP-206 (Q-1036): the clan-member place (ranking 3) draws marks 20 to 24 and the monthly place (ranking 2)
/// marks 30 to 34, in either nation; `SOCIAL_VALUES` sets `rankings.mark_choice = "best_place"`.
fn rank_marks() -> Vec<Value> {
    let mut marks = Vec::new();
    for (ranking, first) in [(3, 20), (2, 30)] {
        for (offset, (from, to)) in [(1, 1), (2, 4), (5, 10), (11, 40), (41, 50)]
            .into_iter()
            .enumerate()
        {
            marks.push(Value::Table(Table::from_iter([
                ("ranking".into(), ranking.into()),
                ("nation".into(), 0.into()),
                ("from".into(), from.into()),
                ("to".into(), to.into()),
                ("mark".into(), (first + offset as i64).into()),
            ])));
        }
    }
    marks
}

fn result_rows() -> Vec<Value> {
    let mut rows = Vec::new();
    for &(actions, display, colour, codes) in SOCIAL_RESULTS {
        for &action in actions {
            for &(code, text) in codes {
                let (text, show) = match text {
                    Stock(id) => (Some(format!("ko.text.{id}")), display),
                    Profile(id) => (Some(id.into()), display),
                    Hidden => (None, "none"),
                };
                let mut row = Table::from_iter([
                    ("action".into(), action.into()),
                    ("code".into(), code.into()),
                    ("show".into(), show.into()),
                    ("colour".into(), i64::from(colour).into()),
                ]);
                row.extend(text.map(|text| ("text".into(), text.into())));
                rows.push(Value::Table(row));
            }
        }
    }
    rows
}

pub(crate) fn window_name(column: usize) -> Option<&'static str> {
    Some(match column {
        9 => "clan",
        11 => "friends",
        45 => "clan_name",
        73 => "clan_alt",
        74 => "alliance_leader",
        75 => "alliance_member",
        78 => "symbol_preview",
        87 => "name_change",
        88 => "name_change_ok",
        89 => "name_change_confirm",
        101 => "whisper_open",
        102 => "whisper_folded",
        103 => "symbol_preview_char",
        150 => "mail_alarm",
        151 => "mail",
        152 => "mail_read",
        153 => "mail_address",
        178 => "player_menu",
        205 => "clan_points",
        206 => "clan_points_method",
        207 => "clan_transfer",
        209 => "clan_donations",
        210 => "clan_points_menu",
        211 => "ranking_ladder",
        217 => "room_create",
        218 => "room",
        219 => "room_enter",
        220 => "room_title",
        222 => "room_menu",
        226 => "symbol_source",
        _ => return None,
    })
}

fn required_controls(name: &str) -> Vec<String> {
    // MAP-581 lists stock omissions; the CSC-001 controls below exclude those omissions.
    let fixed = match name {
        "clan" | "clan_alt" => {
            "Text_ClansName Text_clan_Duty Text_clan_MemberCount Text_ClansGrade List_clan_Grade List_clan_ChrID List_clan_Level List_clan_Job scrollbar_list btn_clan_refresh btn_clan_admit Btn_clan_Appoint Btn_clan_Remove btn_clan_whisper btn_Clan_party Btn_clan_transfer"
        }
        "alliance_leader" | "alliance_member" => {
            "text_membercount text_knightsname text_knights_duty text_knightsgrade img_symbol list_member list_count btn_refresh btn_union_chat btn_knights_chat btn_knights"
        }
        "clan_name" => "Text_Message Edit_Clan btn_yes btn_no",
        "clan_points" => "text_realm text_clan edit_point btn_save btn_close",
        "clan_points_menu" => "btn_method btn_list btn_cancel",
        "clan_donations" => "List_clan_ID List_clan_Point scrollbar_list btn_confirm btn_close",
        "clan_points_method" => "btn_autosave btn_freesave btn_confirm btn_close",
        "clan_transfer" => "text_info btn_confirm btn_close",
        "symbol_source" => "btn_bmp btn_tga image_karu image_elmo",
        "symbol_preview" => "area_crest btn_ok btn_cancel str_bmp1 str_bmp2 str_tga1 str_tga2",
        "symbol_preview_char" => "area_chr btn_ok btn_cancel",
        "player_menu" => "base_dynamic img_head base_default",
        "friends" => "List_Friends scrollbar_list Btn_Add Btn_Delete Btn_Whisper Btn_Party Btn_Refresh",
        "whisper_open" => "btn_bar btn_close btn_hide scroll btn_chat exit_id edit_chat exit_chat",
        "whisper_folded" => "btn_bar exit_id btn_open",
        "mail" => {
            "group_receive_item btn_pre btn_next str_page str_mailcount group_remove_item btn_remove_check_all btn_remove_pre btn_remove_next btn_remove_page btn_remove_delete btn_remove_close group_mailsend edit_receivername edit_subject edit_text scroll btn_address_list area_item area_sendmoney str_count str_mymoney str_sendmoney str_mailmoney btn_receive_item btn_remove_item btn_mailsend btn_close"
        }
        "mail_read" => {
            "str_mailsubject str_sendername str_mailtext scroll str_mailmoney str_itemcount area_mailitem btn_receive_item btn_remove btn_remail btn_close"
        }
        "mail_alarm" => "str_username str_text btn_ok",
        "mail_address" => "list_address",
        "room_create" => "edit_room_name edit_limit deit_secret_number btn_ok btn_cancel",
        "room" => {
            "btn_cancel btn_small btn_secret_change text_btn_secret exit_room_secret text_secret img_seret_bg edit_chat text_chat scr_main exit_user_name scr_id text_user_now_count text_name text_room_name img_room_name_bg img_size_change img_move"
        }
        "room_enter" => "str_room_name edit_secret_num bt_ok bt_cancel img_secret_bg text_secret",
        "room_title" => "str_room_name img_secret",
        "room_menu" => "btn_add_friend btn_wisper btn_out",
        "name_change" => "text_explanation edit_id btn_ok btn_cancel",
        "name_change_ok" => "text_01 btn_ok",
        "name_change_confirm" => "text_01 btn_ok btn_cancel",
        _ => "",
    };
    let mut ids: Vec<_> = fixed.split_ascii_whitespace().map(str::to_owned).collect();
    match name {
        "clan" => ids.extend((0..5).map(|n| format!("image_grade0{n}"))),
        "clan_alt" => {
            ids.extend(["img_symbol", "btn_union", "btn_clan_save", "btn_clan_point"].map(str::to_owned))
        }
        "alliance_leader" => ids.extend(["btn_knights_admit", "btn_remove"].map(str::to_owned)),
        "alliance_member" => ids.extend(["btn_knights_join", "btn_knights_leave"].map(str::to_owned)),
        "clan_transfer" => ids.extend((0..3).flat_map(|n| [format!("btn_{n}"), format!("text_{n}")])),
        "player_menu" => {
            ids.extend((0..6).map(|n| format!("btn_default{n:02}")));
            ids.extend((0..5).flat_map(|n| [format!("btn_dynamic{n:02}"), format!("img_dynamic{n:02}")]));
        }
        "ranking_ladder" => {
            for prefix in ["KA", "EL"] {
                let group = format!("{prefix}_base");
                ids.push(group.clone());
                for n in 0..=10 {
                    ids.extend(
                        ["num", "mark", "id", "clan", "ladder"]
                            .map(|cell| format!("{group}/{prefix}_{cell}_{n}")),
                    );
                }
            }
        }
        "mail" => {
            for n in 0..5 {
                let received = format!("group_mail{n:02}");
                let removed = format!("group_remove_mail{n:02}");
                for (group, children) in [
                    (
                        &received,
                        &[
                            "str_subject",
                            "str_sendretext",
                            "str_date",
                            "str_count",
                            "str_eliminateday",
                            "area_item",
                            "area_mail",
                        ][..],
                    ),
                    (
                        &removed,
                        &[
                            "btn_check",
                            "str_remove_subject",
                            "str_remove_sender",
                            "str_remove_date",
                            "str_eliminateday",
                            "area_remove_item",
                            "area_remove_mail",
                        ][..],
                    ),
                ] {
                    ids.push(group.clone());
                    ids.extend(children.iter().map(|child| format!("{group}/{child}")));
                }
            }
        }
        _ => {}
    }
    ids
}

fn has_control(root: &cs_formats::layout::LayoutNode, path: &str) -> bool {
    match path.split_once('/') {
        Some((group, child)) if root.id.eq_ignore_ascii_case(group) => root.find_child(child).is_some(),
        None if root.id.eq_ignore_ascii_case(path) => true,
        _ => root.children.iter().any(|node| has_control(node, path)),
    }
}

/// MAP-601 (Q-2586): the symbol preview window's text `control`, when it is a plain file name ending in `ending`
/// (without case): no folder, no space, and a stem before the ending.
fn symbol_file_name(package: &Package, control: &str, ending: &str) -> FormatResult<Option<String>> {
    use cs_formats::layout::{self, registry};
    let Some(asset) = package.asset(&registry::ASSET_ID.parse()?) else {
        return Ok(None);
    };
    let windows = registry::read(&asset.bytes)?;
    let Some(id) = windows
        .get("symbol_preview")
        .and_then(|window| window.layout.as_ref()?.for_nation(1))
    else {
        return Ok(None);
    };
    let Some(asset) = package.asset(&id.parse()?) else {
        return Ok(None);
    };
    Ok(symbol_file_in(&layout::read(&asset.bytes)?.root, control, ending))
}

/// MAP-601 (Q-2586): the text `control` of a symbol preview window's layout `root`, when it is a plain file name
/// ending in `ending`.
pub(crate) fn symbol_file_in(
    root: &cs_formats::layout::LayoutNode,
    control: &str,
    ending: &str,
) -> Option<String> {
    use cs_formats::layout::{LayoutNode, NodeKind, TextValue};
    fn find<'a>(node: &'a LayoutNode, id: &str) -> Option<&'a LayoutNode> {
        node.children.iter().find_map(|child| {
            (child.id.eq_ignore_ascii_case(id))
                .then_some(child)
                .or_else(|| find(child, id))
        })
    }
    let LayoutNode {
        kind: NodeKind::Text(text),
        ..
    } = find(root, control)?
    else {
        return None;
    };
    let Some(TextValue::Literal(name)) = &text.text else {
        return None;
    };
    plain_file_name(name, ending).then(|| name.clone())
}

/// MAP-601 (Q-2586): `sources` with each row's `file` the name `root` gives for its first label control, where it
/// gives one; `None` where nothing changes.
pub(crate) fn symbol_sources_from(sources: &Value, root: &cs_formats::layout::LayoutNode) -> Option<Value> {
    let mut changed = sources.clone();
    let rows = changed.as_array_mut()?;
    let mut any = false;
    for row in rows.iter_mut().filter_map(Value::as_table_mut) {
        let label = row
            .get("label_controls")
            .and_then(Value::as_array)
            .and_then(|labels| labels.first())
            .and_then(Value::as_str)
            .map(str::to_owned);
        let ending = row
            .get("file")
            .and_then(Value::as_str)
            .and_then(|file| file.rsplit_once('.'))
            .map(|(_, ending)| format!(".{ending}"));
        if let (Some(label), Some(ending)) = (label, ending)
            && let Some(file) = symbol_file_in(root, &label, &ending)
            && row.get("file").and_then(Value::as_str) != Some(file.as_str())
        {
            row.insert("file".into(), file.into());
            any = true;
        }
    }
    any.then_some(changed)
}

/// MAP-601: whether `name` is a plain file name ending in `ending` (without case), with a stem before it.
fn plain_file_name(name: &str, ending: &str) -> bool {
    name.len() > ending.len()
        && name
            .get(name.len() - ending.len()..)
            .is_some_and(|tail| tail.eq_ignore_ascii_case(ending))
        && !name.contains(['/', '\\', ':'])
        && !name.chars().any(char::is_whitespace)
}

fn report_windows(package: &Package, report: &mut ServerReport) -> FormatResult<()> {
    use cs_formats::layout::{self, registry};
    let Some(asset) = package.asset(&registry::ASSET_ID.parse()?) else {
        return Ok(());
    };
    let windows = registry::read(&asset.bytes)?;
    for name in (2..=ko_formats::tables::uis::COLUMN_COUNT).filter_map(window_name) {
        let layouts: Vec<_> = [1, 2]
            .into_iter()
            .filter_map(|nation| windows.get(name)?.layout.as_ref()?.for_nation(nation))
            .collect();
        let mapped = layouts.len();
        report.c6_clan_windows.insert(name, mapped);
        if mapped < 2 {
            report.c6_find(
                Severity::Warning,
                std::path::Path::new("data/uis_us.tbl"),
                0,
                None,
                format!("MAP-596: {name} has {} missing nation layouts", 2 - mapped),
            );
        }
        let controls = required_controls(name);
        for id in layouts.into_iter().collect::<BTreeSet<_>>() {
            let Some(asset) = package.asset(&id.parse()?) else {
                continue;
            };
            let layout = layout::read(&asset.bytes)?;
            for control in controls
                .iter()
                .filter(|control| !has_control(&layout.root, control))
            {
                report.c6_find(
                    Severity::Warning,
                    std::path::Path::new(id),
                    0,
                    Some(control),
                    format!("MAP-581: missing control in {name}"),
                );
            }
        }
    }
    report
        .c6_clan_remaps
        .insert("room_create.edit_password", "deit_secret_number");
    Ok(())
}

const SOCIAL_VALUES: &str = r#"
[clans]
chief_duty = 1
join_duty = 5
appoint_duty = 2
create_tier = 1
grade_max = 5
notice_max = 128
invite_timeout = 30
list_interval = 2
chat_scope = "world"
donate_interval = 5
method_interval = 5
donations_all = false
notice_show = "strip"
notice_style = 2
notice_title = "ko.social.clan_notice_title"
offline_duty = "ko.social.offline_duty"
event_channel = "clan"
event_colour = 4278255360
member_max = 36
grades = [{ points = 720000, grade = 1 }, { points = 360000, grade = 2 }, { points = 144000, grade = 3 }, { points = 72000, grade = 4 }]
create_npc = true
create_checks = [
    { fail_when = "level < 20", text = "ko.text.6500" },
    { fail_when = "money < 500000", text = "ko.text.6501" },
    { fail_when = "me:in_clan", text = "ko.text.6503" },
]
create_level = 20
create_cost = 500000
action_zones = [10, 20]
points_counter = "national_points"
chief_leave = "disband"
transfer_to = [2]
transfer_rows = 3
transfer_online = true
transfer_old_duty = 5
transfer_interval = 5.0
duty_offline = false
confirm_remove = false
list_rows = 40
# KOP-216 (Q-1160): the stock client draws the clan line for every clan name.
line_needs_symbol = false
donate_min_counter = 1000
donate_max = 1000000000
cloak_replaces = true
cloak_hidden_zones = [310]
cloak_palette = []
title_cloak = { title = 1, cloak = 99 }

[clans.name]
min_bytes = 1
max_bytes = 20
min_graphemes = 1
max_graphemes = 20
chars = "ascii_alnum"

[clans.points]
divisor = 36
confirms = ["ko.text.15734", "ko.text.15731"]
fields = [
    { control = "text_realm", text = "ko.social.points_total" },
    { control = "text_clan", text = "ko.social.points_div" },
]

[clans.war]
record_on_entry = true

[clans.symbol]
pixel_format = "a1r5g5b5"
cost = 5000000
sources = [
    { button = "btn_bmp", label_controls = ["str_bmp1", "str_bmp2"], file = "symbol.bmp" },
    { button = "btn_tga", label_controls = ["str_tga1", "str_tga2"], file = "symbol.tga" },
]
nation_images = [{ nation = 1, control = "image_karu" }, { nation = 2, control = "image_elmo" }]

[alliances]
max_clans = 4
share_cloak = true
count_text = "ko.social.alliance_total"
count_text_member = "ko.social.alliance_count"

[rankings]
page_size = 10
# KOP-206, KOP-232 (CSS-095, Q-1036): of the two places, the better one draws its mark, ties going to the first row.
mark_choice = "best_place"

[[rankings.windows]]
window = "ranking_ladder"
ranking = 2
open = "hold"
action = "ranking.ladder"
zones = [710]
rows = 10
own_row = 10
score_text = "ko.social.ranking_score"
groups = [{ nation = 1, group = "KA_base", prefix = "KA_" }, { nation = 2, group = "EL_base", prefix = "EL_" }]
ids = { place = "{prefix}num_{n}", mark = "{prefix}mark_{n}", name = "{prefix}id_{n}", clan = "{prefix}clan_{n}", score = "{prefix}ladder_{n}" }

[friends]
max = 24
cross_nation = false

[blocks]
max = 0

[mail]
capacity = 20
money_max = 100000000
cross_nation = true
dead_can_send = false
daily_max = 50
interval = 5
unread_days = 7
read_extends = false
returned_days = 7
system_days = 30
system_over_capacity = true
delete_when_empty = true
delete_with_contents = false
page_size = 5
order = "system_first"
hide_days_for = ["system"]
alarm_on_entry = true
alarm_above = 160
alarm_sound = 0
subject_max = 31
text_max = 128
refuse_items = "kind = 160"

[mail.postage]
letter = 1000
money = 5000
item = 10000

[social]
fail_colour = 4294916923

[social.windows.room_create.ids]
edit_password = "deit_secret_number"

[menu]
# KOP-208 (Q-1165): any non-hostile player, other nations included. For an other-nation target the stock menu adds
# neither the 12815 entry nor the ones below it (CSC-101 `stop_when`).
open_when = "!hostile"
dynamic = [
    { label = "ko.text.12813", action = "party_remove", when = "me:party_leader & party" },
    # KOP-208 (Q-1435): an invitation for any target outside the player's party that leads no party, a join request
    # only for a party leader with a party entry (51o §4.2.2).
    { label = "ko.text.12801", action = "party_invite", when = "me:party_leader & !party & !party_leader" },
    { label = "ko.text.12801", action = "party_invite", when = "!me:in_party & !party_leader" },
    { label = "ko.text.12801", action = "party_request", when = "!me:in_party & party_leader & recruiting" },
    { label = "ko.text.12815", action = "print", arg = "ko.text.11512", when = "me:title:1 | me:clan_duty:1 & me:clan_tier:2-2 & me:clan_grade:1-1 | me:clan_duty:1 & me:clan_tier:3-12 | me:gm", stop_when = "player_enemy & !me:gm" },
    { label = "ko.text.12817", action = "print", arg = "ko.text.1916", when = "me:top_clan & me:area:10262 | me:top_clan & me:area:10161" },
]
fixed = [
    { control = "btn_default00", action = "trade" },
    { control = "btn_default01", action = "whisper" },
    { control = "btn_default02", action = "friend_add" },
    { control = "btn_default03", action = "none", shown = false },
    { control = "btn_default04", action = "duel" },
    { control = "btn_default05", action = "none", shown = false },
]

[rooms]
password_digits = true
window_y = 0.3
own_colour = 4294967040
event_colour = 4294967040
line_colour = 4294967295
garble_enemy = true
title_raise = 70

[names]
clan_duties = [1]
character_in_clan = false
"#;

const SOCIAL_PRESENTATION: &str = r#"
[clans]
no_clan = "ko.text.2737"
# KOP-216 (Q-1168): the stock refresh empties the lists and shows Text 2737 until the list arrives.
refresh_clears = "ko.text.2737"
# KOP-216 (Q-1163): ClanAddOn_<race>_<grade> (MAP-723) for clan types up to 2, grade 1's for higher types, and the
# glow of the clans ranked 1 to 5.
grade_plugs = [
    { tiers = [1, 2], grades = [1, 1], plug_model = 200000011 },
    { tiers = [1, 2], grades = [2, 2], plug_model = 200000012 },
    { tiers = [1, 2], grades = [3, 3], plug_model = 200000013 },
    { tiers = [1, 2], grades = [4, 4], plug_model = 200000014 },
    { tiers = [1, 2], grades = [5, 5], plug_model = 200000015 },
    { tiers = [3, 12], grades = [0, 255], plug_model = 200000011 },
]
rank_effect = { places = [1, 5], effect = 10041 }
member_count = "ko.text.2736"
offline_duty = "ko.social.offline_duty"
notice_title = "ko.social.clan_notice_title"
notice_style = 2
buttons = [
    { control = "btn_clan_admit", shown_when = "me:clan_perm:invite & !me:clan_duty:100" },
    { control = "Btn_clan_Appoint", shown_when = "me:clan_perm:appoint & !me:selected_self" },
    { control = "Btn_clan_Remove", shown_when = "me:clan_perm:remove" },
    { control = "Btn_clan_transfer", shown_when = "me:clan_perm:transfer & me:selected_self" },
    { control = "btn_union", shown_when = "me:clan_feature:alliance | me:in_alliance" },
    { control = "btn_clan_save", shown_when = "me:clan_feature:donate & me:clan_perm:points_method" },
    { control = "btn_clan_point", shown_when = "me:clan_feature:donate" },
]

# KOP-203, MAP-616 and MAP-622.
[clans.create]
prompt = "ko.text.6507"
taken = "ko.text.6508"
confirm = "ko.text.6506"
in_clan = "ko.text.6503"
cost_line = "ko.text.6089"

[clans.invite]
question = "ko.text.6521"

[clans.leave]
confirm = "ko.text.7694"
chief_confirm = "ko.text.7695"

[clans.disband]
confirm = "ko.text.7695"

[clans.event]
online = "ko.text.2734"
offline = "ko.text.2735"
joined = "ko.social.event_joined"
left = "ko.social.event_left"
removed = "ko.social.event_removed"
removed_self = "ko.social.removed_self"
duty = "ko.social.event_duty"
chief = "ko.social.event_chief"
disbanded = "ko.social.event_disbanded"
points_used = "ko.text.15721"

# KOP-205.
[clans.points]
too_low_text = "ko.text.15733"
too_high_text = "ko.text.15732"
method_text = { auto = "ko.text.15708", free = "ko.text.15709" }
line_colour = 0xffffffff
list_colour = 0xff00ff00

[clans.transfer]
info = "ko.text.15720"
none = "ko.text.15719"

# KOP-209 to KOP-211 and KOP-214.
[social.gates]
friend_remove = 3.0

[mail]
blocked_by = ["quest_viewer", "stall_setup"]
count_text = "ko.text.12419"
page_text = "ko.text.12402"
sender_text = "ko.text.12403"
days_text = "ko.text.12400"
postage_text = "ko.text.12407"
alarm_text = "ko.text.12408"
alarm_name = "ko.text.12406"
sent_text = "ko.text.12409"
full_text = "ko.text.12410"
date_text = "ko.text.12404"
history_date_text = "ko.text.12405"
notice_subject = "ko.text.12401"
reply_subject = "ko.text.12401"

[rooms]
blocked_by = ["stall_setup"]
garble_enemy = true
title_centre = "enter_window"
count_text = "ko.social.room_count"
spam_text = "ko.text.16005"
owner_only = "ko.text.16011"
too_far = "ko.text.16014"
no_move = "ko.text.16007"
no_zone = "ko.text.16008"

[rooms.event]
joined = "ko.social.room_joined"
left = "ko.social.room_left"
kicked = "ko.social.room_left"
password_set = "ko.text.16012"
password_cleared = "ko.text.16013"

[names]
invalid = "ko.text.7698"
too_long = "ko.text.7651"
clan_duties = [1]
character_in_clan = false

[names.character]
start = "ko.text.7619"
taken = "ko.text.7620"
invalid = "ko.text.7698"
confirm = "ko.text.7622"
ok = "ko.text.7621"

[names.clan]
start = "ko.text.7708"
taken = "ko.text.7709"
invalid = "ko.text.7698"
confirm = "ko.text.7622"
ok = "ko.text.7710"

[alliances.invite]
question = "ko.text.10000"

[clans.war.war]
question = "ko.text.6900"

[clans.war.battle]
question = "ko.text.10952"
waiting = "ko.text.10953"

[whisper]
open_name_friend = false
clear_on_zone = true
boxes_take_keys = false

[clans.war]
# KOP-215 (Q-2505): a chief who refuses or withdraws a clan challenge reads nothing; the other one does.
own_answer_text = false
checks = [
    { kind = "battle", fail_when = "me:in_party", text = "ko.text.10959" },
    { kind = "battle", fail_when = "!me:clan_duty:1", text = "ko.text.10958" },
]
states = [
    { kind = "war", state = "begun", text = "ko.text.6912", show = "box" },
    { kind = "war", state = "ended", result = "won", text = "ko.social.war_won", show = "box" },
    { kind = "war", state = "ended", result = "lost", text = "ko.social.war_lost", show = "box" },
    { kind = "war", state = "declined", text = "ko.text.6905", show = "box" },
    { kind = "war", state = "record", result = "won", text = "ko.social.war_record_won", show = "line", colour = 0xffffff00, channel = "public" },
    { kind = "war", state = "record", result = "lost", text = "ko.social.war_record_lost", show = "line", colour = 0xffffff00, channel = "public" },
    # KOP-237 (Q-2490): accepting a clan challenge only moves both clans, so `battle` / `begun` has no row: 7100 belongs
    # to another match notice.
    { kind = "battle", state = "ended", result = "won", text = "ko.text.7101", show = "line", colour = 0xffffff00 },
    { kind = "battle", state = "ended", result = "lost", text = "ko.text.7102", show = "line", colour = 0xffffff00 },
    { kind = "battle", state = "declined", text = "ko.text.10954", show = "line", colour = 0xffff3b3b },
    { kind = "battle", state = "withdrawn", text = "ko.text.10954", show = "line", colour = 0xffff3b3b },
]
"#;

/// KOP-213 (CSC-084, CSC-180): the clans string namespace. `clans.symbol.confirm`, the symbol registration's yes/no
/// box, is text 7617 and takes no arguments; the engine names it by ID, so it is a string, not a profile key. An
/// absent or empty 7617 is written empty and reported with the other missing server texts (`text_ids`, MAP-499A).
pub(crate) fn strings(entries: &BTreeMap<String, String>) -> BTreeMap<String, String> {
    let text = entries.get("ko.text.7617").cloned().unwrap_or_default();
    BTreeMap::from([("clans.symbol.confirm".to_owned(), text)])
}

pub(crate) fn text_ids() -> impl Iterator<Item = u32> {
    [
        1101, 6500, 6501, 6503, 6912, 7101, 7102, 10954, 10958, 10959, 2714, 2715, 2716, 2717, 2718, 2720,
        6910, 6911, 6913, 6914, 6915, 12401, 12404, 12405, 15700, 15701, 15702, 15724, 16003, 16004, 1916,
        8015, 8016, 8600, 8601, 8602, 8604, 8605, 8606, 8607, 8608, 8609, 8610, 8800, 8801, 8802, 11512,
        12801, 12813, 12815, 12817, 15731, 15734, 7617,
    ]
    .into_iter()
    .chain(
        SOCIAL_PRESENTATION
            .split('"')
            .filter_map(|part| part.strip_prefix("ko.text.").and_then(|id| id.parse().ok())),
    )
    .chain(SOCIAL_RESULTS.iter().flat_map(|(_, _, _, codes)| {
        codes
            .iter()
            .filter_map(|(_, text)| if let Stock(id) = text { Some(*id) } else { None })
    }))
}

pub(crate) fn composite_texts(entries: &mut BTreeMap<String, String>) {
    let mut composites = BTreeMap::new();
    let text = |id| {
        entries
            .get(&format!("ko.text.{id}"))
            .filter(|value| !value.is_empty())
    };
    for (key, id) in [
        ("room_joined", 16003),
        ("room_left", 16004),
        ("whisper_failed", 1101),
    ] {
        composites.insert(
            format!("ko.social.{key}"),
            text(id)
                .map(|value| format!("{{name}}{value}"))
                .unwrap_or_default(),
        );
    }
    for (key, id, record) in [
        ("war_won", 6910, false),
        ("war_lost", 6911, false),
        ("war_record_won", 6913, true),
        ("war_record_lost", 6914, true),
    ] {
        let value = text(id)
            .zip(text(6915))
            .map(|(first, last)| {
                let joined = if record {
                    format!("{first}\n##{last}##")
                } else {
                    format!("{first}\n{last}")
                };
                // Q-2588: the clan, the wins and the losses, in the stock order.
                crate::strings::rewrite_placeholders(&joined, Some(&["clan", "wins", "losses"])).0
            })
            .unwrap_or_default();
        composites.insert(format!("ko.social.{key}"), value);
    }
    entries.extend(composites);
}

/// MAP-593: the letter icons of `mail.icon_letter` and `mail.icon_money`.
const LETTER_ICONS: [(&str, &str); 2] = [
    ("icon_letter", "ui/mail.dxt"),
    ("icon_money", "ui/itemicon_9_0001_00_0.dxt"),
];
/// MAP-585: the rank marks with symbol pictures.
const RANK_MARKS: [u32; 12] = [20, 21, 22, 23, 24, 25, 30, 31, 32, 33, 34, 35];

/// MAP-585: the stock files of one rank mark, `symbol_us\s_0_<mark>_<version>.dxt`, in index order.
fn rank_mark_sources(index: &ClientIndex, mark: u32) -> impl Iterator<Item = &str> {
    let prefix = format!("symbol_us/s_0_{mark}_");
    index
        .files()
        .map(|file| file.key())
        .filter(move |key| key.starts_with(&prefix) && key.ends_with(".dxt"))
}

/// MAP-722: a cloak design's colour (`c`) or pattern (`m`) artwork.
fn cloak_texture(kind: &str, number: u32) -> String {
    format!("item/cloak_{kind}_{number:02}.dxt")
}

/// CONV-012: the textures `write` looks up by asset ID, followed as references from the clan values and
/// `Cloak.tbl`: the grade pictures `UI\el_grade_1` to `el_grade_15` (MAP-584), the placeholder, nation, king and
/// first rank-mark symbols (MAP-585), the letter icons (MAP-593) and each design's colour and pattern (MAP-722).
pub(crate) fn texture_references(index: &ClientIndex, raw: &raw_table::Sources) -> Vec<String> {
    let mut paths: Vec<String> = (1..=15).map(|grade| format!("ui/el_grade_{grade}.dxt")).collect();
    paths.extend(
        [
            "symbol_us/symbolmark.dxt",
            "symbol_us/s_0_1_0.dxt",
            "symbol_us/s_0_2_0.dxt",
            "symbol_us/s_0_4_0.dxt",
        ]
        .into_iter()
        .chain(LETTER_ICONS.map(|(_, source)| source))
        .chain(
            RANK_MARKS
                .into_iter()
                .filter_map(|mark| rank_mark_sources(index, mark).next()),
        )
        .map(str::to_owned),
    );
    for &id in raw.table("cloak").into_iter().flat_map(|table| table.rows.keys()) {
        paths.push(cloak_texture("c", id % 100));
        if id / 100 != 0 {
            paths.push(cloak_texture("m", id / 100));
        }
    }
    paths
}

fn symbol_components(path: &str) -> Option<(u32, u32, u32)> {
    let mut fields = path
        .strip_prefix("symbol_us/s_")?
        .strip_suffix(".dxt")?
        .split('_');
    let (group, id, version) = (
        fields.next()?.parse().ok()?,
        fields.next()?.parse().ok()?,
        fields.next()?.parse().ok()?,
    );
    fields.next().is_none().then_some((group, id, version))
}

pub(crate) fn is_symbol_cache(path: &str) -> bool {
    symbol_components(path).is_some_and(|(group, _, _)| group >= 1)
}

pub(crate) fn texture_alias(source: &str) -> Option<String> {
    let path = fold(source);
    if let Some(grade) = path
        .strip_prefix("ui/el_grade_")
        .and_then(|tail| tail.strip_suffix(".dxt"))
        .and_then(|grade| grade.parse::<u8>().ok())
        .filter(|grade| (1..=15).contains(grade))
    {
        return Some(format!("ko/ui/el_grade_{grade}.ktx2"));
    }
    if path == "symbol_us/symbolmark.dxt" {
        return Some("ko/symbol/mark.ktx2".into());
    }
    match symbol_components(&path)? {
        (0, nation @ 1..=2, 0) => Some(format!("ko/symbol/nation_{nation}.ktx2")),
        // MAP-585 (Q-1162, Q-1667): the party leader's symbol and the beginner-helper mark.
        (0, 3, 0) => Some("ko/symbol/party_leader.ktx2".into()),
        (0, 4, 0) => Some("ko/symbol/title_1.ktx2".into()),
        (0, mark @ (20..=25 | 30..=35), version) => {
            // Keep versions distinct so multiple supplied files never collide.
            Some(if version == 0 {
                format!("ko/symbol/rank_{mark}.ktx2")
            } else {
                format!("ko/symbol/rank_{mark}_{version}.ktx2")
            })
        }
        _ => None,
    }
}

/// MAP-723's `item_looks` plug rows: the two cloak models per player body, then the clan-grade plugs
/// 200,000,010 + g for grades 1 to 5 (Q-1163).
/// CSC-084 (Q-2176): the line printed for the clan symbol's cost.
const SYMBOL_COST_LINE: &str = "clans.symbol.cost_line";

/// CSC-084 (Q-2176): the symbol's cost prints as the money-lost line (`items.money.lost`, text 6089), as clan
/// creation's `cost_line` does, where the pinned engine takes the line (`known`); an engine without it prints none.
fn symbol_cost_line(presentation: &mut Table, known: bool) {
    if !known {
        return;
    }
    presentation["clans"]
        .as_table_mut()
        .expect("clan presentation")
        .entry("symbol")
        .or_insert_with(|| Table::new().into())
        .as_table_mut()
        .expect("a symbol group")
        .insert("cost_line".into(), "ko.text.6089".into());
}

pub(crate) fn clan_plugs() -> impl Iterator<Item = (u32, u32, String)> {
    const BODIES: [u32; 7] = [1, 2, 3, 4, 11, 12, 13];
    let cloaks = BODIES.into_iter().flat_map(|body| {
        [
            (200_000_001, body, format!("item/cloak_{body:03}.n3cplug")),
            (200_000_002, body, format!("item/cloak_1{body:02}.n3cplug")),
        ]
    });
    let grades = BODIES.into_iter().flat_map(|body| {
        (1..=5).map(move |grade| {
            (
                200_000_010 + grade,
                body,
                format!("item/clanaddon_{body:03}_{grade}.n3cplug"),
            )
        })
    });
    cloaks.chain(grades)
}

#[cfg(test)]
mod tests {
    /// The social values and presentation merged into `profile/social.toml` as `write` merges them, loaded through
    /// the pinned loader.
    fn social_profile() -> cs_profile::Profile {
        let mut package = Package::default();
        let values: Table = toml::from_str(SOCIAL_VALUES).unwrap();
        package
            .add(vec![
                ValidatedAsset::toml("profile/social.toml", AssetKind::Profile, Role::Both, &values).unwrap(),
            ])
            .unwrap();
        let presentation: Table = toml::from_str(SOCIAL_PRESENTATION).unwrap();
        package
            .merge_toml(
                "profile/social.toml",
                AssetKind::Profile,
                Role::Both,
                &presentation,
            )
            .unwrap();
        let bytes = package
            .asset(&"profile/social.toml".parse().unwrap())
            .unwrap()
            .bytes
            .clone();
        crate::profile::load_written(&["social"], &[("profile/social.toml".into(), bytes)])
    }

    /// CSC-084 (Q-2176): the symbol's cost line is the money-lost text, written only where the engine takes it.
    #[test]
    fn csc_084_q_2176_the_symbol_cost_line_is_the_money_lost_text() {
        let mut presentation: Table = toml::from_str(SOCIAL_PRESENTATION).unwrap();
        symbol_cost_line(&mut presentation, false);
        assert!(presentation["clans"].get("symbol").is_none());
        symbol_cost_line(&mut presentation, true);
        assert_eq!(
            presentation["clans"]["symbol"]["cost_line"].as_str(),
            presentation["clans"]["create"]["cost_line"].as_str()
        );
        assert_eq!(
            presentation["clans"]["symbol"]["cost_line"].as_str(),
            Some("ko.text.6089")
        );
        // The pinned engine registers the key (CSC-084), so every conversion with server data writes it.
        assert!(
            cs_profile::engine::profile_schema()
                .unwrap()
                .entry(SYMBOL_COST_LINE)
                .is_some()
        );
    }

    /// KOP-203 (51o §5.3 to §5.4, 51s §1.6, 51i §6.3.5): the clan creation, membership and event keys, read back
    /// through the pinned loader.
    #[test]
    fn kop_203_clan_creation_membership_and_event_keys() {
        crate::profile::assert_values(
            &social_profile(),
            r#"
            "clans.name" = { min_bytes = 1, max_bytes = 20, min_graphemes = 1, max_graphemes = 20, chars = "ascii_alnum" }
            "clans.create_npc" = true
            "clans.create_level" = 20
            "clans.create_cost" = 500000
            "clans.create_checks" = [
                { fail_when = "level < 20", text = "ko.text.6500" },
                { fail_when = "money < 500000", text = "ko.text.6501" },
                { fail_when = "me:in_clan", text = "ko.text.6503" },
            ]
            "clans.create.prompt" = "ko.text.6507"
            "clans.create.taken" = "ko.text.6508"
            "clans.create.confirm" = "ko.text.6506"
            "clans.create.in_clan" = "ko.text.6503"
            "clans.create.cost_line" = "ko.text.6089"
            "clans.action_zones" = [10, 20]
            "clans.invite_timeout" = 30
            "clans.chief_leave" = "disband"
            "clans.transfer_to" = [2]
            "clans.transfer_rows" = 3
            "clans.transfer_online" = true
            "clans.transfer_old_duty" = 5
            "clans.transfer_interval" = 5
            "clans.notice_max" = 128
            "clans.list_interval" = 2
            "clans.chat_scope" = "world"
            "clans.no_clan" = "ko.text.2737"
            "clans.member_count" = "ko.text.2736"
            "clans.duty_offline" = false
            "clans.invite.question" = "ko.text.6521"
            "clans.leave.confirm" = "ko.text.7694"
            "clans.leave.chief_confirm" = "ko.text.7695"
            "clans.disband.confirm" = "ko.text.7695"
            "clans.event_channel" = "clan"
            "clans.event_colour" = 0xff00ff00
            "clans.event.online" = "ko.text.2734"
            "clans.event.offline" = "ko.text.2735"
            "clans.event.joined" = "ko.social.event_joined"
            "clans.event.left" = "ko.social.event_left"
            "clans.event.removed" = "ko.social.event_removed"
            "clans.event.duty" = "ko.social.event_duty"
            "clans.event.chief" = "ko.social.event_chief"
            "clans.event.disbanded" = "ko.social.event_disbanded"
            "clans.event.removed_self" = "ko.social.removed_self"
            "clans.event.points_used" = "ko.text.15721"
            "#,
        );
    }

    /// KOP-204: the clan notice is stripped, in specs/4A's `notice` style, titled by the profile string.
    #[test]
    fn kop_204_clan_notice_keys() {
        crate::profile::assert_values(
            &social_profile(),
            r#"
            "clans.notice_show" = "strip"
            "clans.notice_style" = 2
            "clans.notice_title" = "ko.social.clan_notice_title"
            "#,
        );
    }

    /// KOP-205 (51o §5.6, §5.7): the clan points, method and transfer keys.
    #[test]
    fn kop_205_clan_points_method_and_transfer_keys() {
        crate::profile::assert_values(
            &social_profile(),
            r#"
            "clans.points_counter" = "national_points"
            "clans.donate_min_counter" = 1000
            "clans.donate_max" = 1000000000
            "clans.donate_interval" = 5
            "clans.method_interval" = 5
            "clans.points.fields" = [
                { control = "text_realm", text = "ko.social.points_total" },
                { control = "text_clan", text = "ko.social.points_div" },
            ]
            "clans.points.divisor" = 36
            "clans.points.confirms" = ["ko.text.15734", "ko.text.15731"]
            "clans.points.too_low_text" = "ko.text.15733"
            "clans.points.too_high_text" = "ko.text.15732"
            "clans.points.method_text" = { auto = "ko.text.15708", free = "ko.text.15709" }
            "clans.points.line_colour" = 0xffffffff
            "clans.points.list_colour" = 0xff00ff00
            "clans.donations_all" = false
            "clans.transfer.info" = "ko.text.15720"
            "clans.transfer.none" = "ko.text.15719"
            "#,
        );
    }

    /// KOP-209 (51o §6.2, §6.3; 51s §4.1, §4.2): friends, blocks and whisper windows.
    #[test]
    fn kop_209_friends_blocks_and_whispers() {
        crate::profile::assert_values(
            &social_profile(),
            r#"
            "friends.max" = 24
            "friends.cross_nation" = false
            "friends.interval" = 1
            "friends.list_interval" = 3
            "social.gates.friend_add" = 3
            "social.gates.friend_remove" = 3
            "social.gates.friend_refresh" = 3
            "blocks.max" = 0
            "whisper.block_persist" = false
            "whisper.own_colour" = 0xff80ffff
            "whisper.lines" = 255
            "whisper.display_lines" = 100
            "whisper.open_name_colour" = 0xff80ffff
            "whisper.open_name_friend" = false
            "whisper.flash_period" = 1
            "whisper.clear_on_zone" = true
            "whisper.boxes_take_keys" = false
            "#,
        );
    }

    /// KOP-210 (51o §6.4): the letter values.
    #[test]
    fn kop_210_letter_values() {
        crate::profile::assert_values(
            &social_profile(),
            r#"
            "mail.capacity" = 20
            "mail.subject_max" = 31
            "mail.text_max" = 128
            "mail.money_max" = 100000000
            "mail.postage" = { letter = 1000, money = 5000, item = 10000 }
            "mail.refuse_items" = "kind = 160"
            "mail.cross_nation" = true
            "mail.dead_can_send" = false
            "mail.daily_max" = 50
            "mail.interval" = 5
            "mail.unread_days" = 7
            "mail.read_extends" = false
            "mail.returned_days" = 7
            "mail.system_days" = 30
            "mail.system_over_capacity" = true
            "mail.delete_when_empty" = true
            "mail.delete_with_contents" = false
            "mail.order" = "system_first"
            "mail.hide_days_for" = ["system"]
            "mail.blocked_by" = ["quest_viewer", "stall_setup"]
            "mail.alarm_on_entry" = true
            "mail.alarm_above" = 160
            "mail.alarm_sound" = 0
            "mail.count_text" = "ko.text.12419"
            "mail.page_text" = "ko.text.12402"
            "mail.sender_text" = "ko.text.12403"
            "mail.date_text" = "ko.text.12404"
            "mail.history_date_text" = "ko.text.12405"
            "mail.days_text" = "ko.text.12400"
            "mail.notice_subject" = "ko.text.12401"
            "mail.reply_subject" = "ko.text.12401"
            "mail.postage_text" = "ko.text.12407"
            "mail.alarm_text" = "ko.text.12408"
            "mail.alarm_name" = "ko.text.12406"
            "mail.sent_text" = "ko.text.12409"
            "mail.full_text" = "ko.text.12410"
            "#,
        );
    }

    /// KOP-211 (51o §6.5): the chat room values.
    #[test]
    fn kop_211_chat_room_values() {
        crate::profile::assert_values(
            &social_profile(),
            r#"
            "rooms.name_max" = 20
            "rooms.max_members" = 15
            "rooms.password_max" = 4
            "rooms.password_digits" = true
            "rooms.text_max" = 100
            "rooms.repeat_interval" = 1
            "rooms.spam_lines" = 3
            "rooms.spam_window" = 1.5
            "rooms.spam_mute" = 10
            "rooms.spam_text" = "ko.text.16005"
            "rooms.kick" = true
            "rooms.sit" = true
            "rooms.enter_range" = 5
            "rooms.forbidden_zones" = []
            "rooms.max_per_zone" = 200
            "rooms.window_y" = 0.3
            "rooms.own_colour" = 0xffffff00
            "rooms.event_colour" = 0xffffff00
            "rooms.line_colour" = 0xffffffff
            "rooms.garble_enemy" = true
            "rooms.title_raise" = 70
            "rooms.title_centre" = "enter_window"
            "rooms.count_text" = "ko.social.room_count"
            "rooms.event.joined" = "ko.social.room_joined"
            "rooms.event.left" = "ko.social.room_left"
            "rooms.event.kicked" = "ko.social.room_left"
            "rooms.event.password_set" = "ko.text.16012"
            "rooms.event.password_cleared" = "ko.text.16013"
            "rooms.owner_only" = "ko.text.16011"
            "rooms.too_far" = "ko.text.16014"
            "rooms.no_move" = "ko.text.16007"
            "rooms.no_zone" = "ko.text.16008"
            "rooms.blocked_by" = ["stall_setup"]
            "#,
        );
    }

    /// KOP-212 (51o §6.6.1): the name change texts and rules.
    #[test]
    fn kop_212_name_change_keys() {
        crate::profile::assert_values(
            &social_profile(),
            r#"
            "names.character" = { start = "ko.text.7619", taken = "ko.text.7620", invalid = "ko.text.7698", confirm = "ko.text.7622", ok = "ko.text.7621" }
            "names.clan" = { start = "ko.text.7708", taken = "ko.text.7709", invalid = "ko.text.7698", confirm = "ko.text.7622", ok = "ko.text.7710" }
            "names.invalid" = "ko.text.7698"
            "names.too_long" = "ko.text.7651"
            "names.clan_duties" = [1]
            "names.character_in_clan" = false
            "names.ticket_timeout" = 300
            "#,
        );
    }

    /// KOP-214 (51o §5.8): the alliance keys.
    #[test]
    fn kop_214_alliance_keys() {
        crate::profile::assert_values(
            &social_profile(),
            r#"
            "alliances.max_clans" = 4
            "alliances.share_cloak" = true
            "alliances.count_text" = "ko.social.alliance_total"
            "alliances.count_text_member" = "ko.social.alliance_count"
            "alliances.invite.question" = "ko.text.10000"
            "#,
        );
    }

    #[test]
    fn kop_206_rank_marks_follow_the_two_places() {
        let marks: Vec<[i64; 5]> = super::rank_marks()
            .iter()
            .map(|row| ["ranking", "nation", "from", "to", "mark"].map(|key| row[key].as_integer().unwrap()))
            .collect();
        assert_eq!(marks.len(), 10);
        assert_eq!(marks[0], [3, 0, 1, 1, 20]);
        assert_eq!(marks[4], [3, 0, 41, 50, 24]);
        assert_eq!(marks[5], [2, 0, 1, 1, 30]);
        assert_eq!(marks[9], [2, 0, 41, 50, 34]);
    }

    /// KOP-206, KOP-232 (CSS-095, Q-1036): the better of the two places draws its mark; the value passes the
    /// pinned engine's declaration and lands in the file it names.
    #[test]
    fn kop_206_kop_232_mark_choice_is_best_place() {
        let values: Table = toml::from_str(SOCIAL_VALUES).unwrap();
        let choice = &values["rankings"]["mark_choice"];
        assert_eq!(choice.as_str(), Some("best_place"));
        let schema = cs_profile::engine::profile_schema().unwrap();
        let entry = schema.entry("rankings.mark_choice").unwrap();
        entry.ty.from_toml(choice).unwrap();
        assert_eq!(entry.file(), "profile/social.toml");
    }

    use super::*;

    #[test]
    fn map_583_kop_215_composites_and_state_bindings() {
        let mut entries = BTreeMap::from([
            ("ko.text.1101".into(), " failed".into()),
            ("ko.text.6913".into(), "victory".into()),
            ("ko.text.6915".into(), "score".into()),
        ]);
        composite_texts(&mut entries);
        assert_eq!(entries["ko.social.whisper_failed"], "{name} failed");
        assert_eq!(entries["ko.social.war_record_won"], "victory\n##score##");
        assert_eq!(entries["ko.social.war_won"], "");
        let data: Table = toml::from_str(SOCIAL_PRESENTATION).unwrap();
        let schema = cs_profile::engine::profile_schema().unwrap();
        for (group, key) in [
            ("mail", "blocked_by"),
            ("rooms", "blocked_by"),
            ("rooms", "garble_enemy"),
            ("names", "character_in_clan"),
            ("names", "clan_duties"),
        ] {
            schema
                .entry(&format!("{group}.{key}"))
                .unwrap()
                .ty
                .from_toml(&data[group][key])
                .unwrap();
        }
        assert_eq!(data["names"]["character_in_clan"].as_bool(), Some(false));
        assert_eq!(data["mail"]["blocked_by"][0].as_str(), Some("quest_viewer"));
        assert_eq!(
            data["clans"]["war"]["states"][4]["text"].as_str(),
            Some("ko.social.war_record_won")
        );
        // KOP-215 (Q-2505): the player's own refusal or withdrawal prints nothing.
        assert_eq!(data["clans"]["war"]["own_answer_text"].as_bool(), Some(false));
        // KOP-237 (Q-2490): accepting a clan challenge only moves both clans, so its `begun` shows nothing.
        let states = data["clans"]["war"]["states"].as_array().unwrap();
        assert!(
            !states.iter().any(|row| {
                row["kind"].as_str() == Some("battle") && row["state"].as_str() == Some("begun")
            })
        );
    }

    #[test]
    fn kop_217_keeps_specific_results_before_wildcards() {
        let rows = result_rows();
        let find = |action, code| {
            rows.iter()
                .find(|row| {
                    row["action"].as_str() == Some(action)
                        && matches!(row["code"].as_str(), Some(found) if found == code || found == "*")
                })
                .unwrap()
        };
        assert_eq!(find("clan_join", "ok")["text"].as_str(), Some("ko.text.6511"));
        assert_eq!(
            find("clan_battle", "wrong_zone")["colour"].as_integer(),
            Some(i64::from(RED))
        );
        assert_eq!(find("room_enter", "unlisted")["show"].as_str(), Some("none"));
    }

    #[test]
    fn map_581_map_596_check_remaps_and_stock_omissions() {
        let clan = required_controls("clan");
        let alternate = required_controls("clan_alt");
        assert!(clan.iter().any(|id| id == "image_grade04"));
        assert!(!clan.iter().any(|id| id == "img_symbol"));
        assert!(alternate.iter().any(|id| id == "img_symbol"));
        assert!(!alternate.iter().any(|id| id == "text_notice"));
        assert!(
            required_controls("room_create")
                .iter()
                .any(|id| id == "deit_secret_number")
        );
        assert!(
            required_controls("mail")
                .iter()
                .any(|id| id == "group_remove_mail04/btn_check")
        );
        assert!(
            required_controls("ranking_ladder")
                .iter()
                .any(|id| id == "EL_base/EL_ladder_10")
        );
    }

    #[test]
    fn map_580_map_584_map_585_map_723_names_and_cache_exclusion() {
        assert_eq!(window_name(45), Some("clan_name"));
        assert_eq!(window_name(226), Some("symbol_source"));
        assert_eq!(
            texture_alias("UI/El_Grade_15.DXT").as_deref(),
            Some("ko/ui/el_grade_15.ktx2")
        );
        assert_eq!(
            texture_alias("symbol_us/s_0_1_0.dxt").as_deref(),
            Some("ko/symbol/nation_1.ktx2")
        );
        assert!(is_symbol_cache("symbol_us/s_3_7_4.dxt"));
        assert!(!is_symbol_cache("symbol_us/s_0_20_0.dxt"));
        let plugs: Vec<_> = clan_plugs().collect();
        assert_eq!(plugs.len(), 14 + 35);
        assert_eq!(plugs[1], (200_000_002, 1, "item/cloak_101.n3cplug".into()));
        assert!(plugs.iter().all(|(_, body, _)| *body != 0));
        // TST-044 (Q-1163): the clan-grade plugs per body and grade.
        assert_eq!(plugs[14], (200_000_011, 1, "item/clanaddon_001_1.n3cplug".into()));
        assert_eq!(
            plugs[48],
            (200_000_015, 13, "item/clanaddon_013_5.n3cplug".into())
        );
        // TST-044 (Q-1162, Q-1667): the party leader's symbol and the beginner-helper mark.
        assert_eq!(
            texture_alias("symbol_us/s_0_3_0.dxt").as_deref(),
            Some("ko/symbol/party_leader.ktx2")
        );
        assert_eq!(
            texture_alias("symbol_us/s_0_4_0.dxt").as_deref(),
            Some("ko/symbol/title_1.ktx2")
        );
    }

    #[test]
    fn map_722_kop_251_cloak_design_and_prices() {
        let (design, price) = cloak_rows(0, 300, 2, 36_000, 8);
        assert_eq!(design["id"].as_integer(), Some(10_000));
        assert_eq!(design["plug_model"].as_integer(), Some(200_000_002));
        assert_eq!(price["price"].as_integer(), Some(300));
        assert_eq!(price["clan_points"].as_integer(), Some(0));
        assert_eq!(price["listed"].as_bool(), Some(false));
        let (design, price) = cloak_rows(102, 0, 3, 36_000, 2);
        assert_eq!(design["tier"].as_integer(), Some(2));
        assert_eq!(price["clan_points"].as_integer(), Some(36_000));
        assert_eq!(price["listed"].as_bool(), Some(true));
    }

    #[test]
    fn map_586_kop_200_duties() {
        let rows = duties();
        assert_eq!(rows.len(), 11);
        assert_eq!(rows[0]["permissions"].as_array().unwrap().len(), 11);
        assert_eq!(rows[1]["max"].as_integer(), Some(3));
        assert_eq!(rows[4]["appointable"].as_bool(), Some(true));
        assert_eq!(rows[6]["field_label"].as_str(), Some("ko.text.2714"));
        assert!(!rows[6].contains_key("label"));
    }

    #[test]
    fn map_586_kop_201_tiers() {
        let rows = tiers(&Package::default()).unwrap();
        assert_eq!(rows.len(), 12);
        assert_eq!(rows[1]["cloak_emblem_max_grade"].as_integer(), Some(2));
        assert_eq!(rows[2]["display_grade"].as_integer(), Some(5));
        assert_eq!(rows[7]["display_grade"].as_integer(), Some(5));
        assert_eq!(rows[11]["display_grade"].as_integer(), Some(1));
    }

    // TST-044 (Q-1160, Q-1165, Q-1167): KOP-216's clan line and Admit gate and KOP-208's menu opening.
    #[test]
    fn kop_208_kop_216_menu_line_and_admit_gate() {
        let values: Table = toml::from_str(SOCIAL_VALUES).unwrap();
        let presentation: Table = toml::from_str(SOCIAL_PRESENTATION).unwrap();
        assert_eq!(values["clans"]["line_needs_symbol"].as_bool(), Some(false));
        assert_eq!(values["menu"]["open_when"].as_str(), Some("!hostile"));
        let admit = presentation["clans"]["buttons"]
            .as_array()
            .unwrap()
            .iter()
            .find(|row| row["control"].as_str() == Some("btn_clan_admit"))
            .unwrap();
        assert_eq!(
            admit["shown_when"].as_str(),
            Some("me:clan_perm:invite & !me:clan_duty:100")
        );
        let schema = cs_profile::engine::profile_schema().unwrap();
        for (key, value) in [
            ("clans.line_needs_symbol", &values["clans"]["line_needs_symbol"]),
            ("menu.open_when", &values["menu"]["open_when"]),
            ("menu.dynamic", &values["menu"]["dynamic"]),
            ("clans.buttons", &presentation["clans"]["buttons"]),
        ] {
            schema.entry(key).unwrap().ty.from_toml(value).unwrap();
        }
        // Q-1165: the 12815 entry stops the list for an other-nation target unless the player is a GM.
        let stop: Vec<_> = values["menu"]["dynamic"]
            .as_array()
            .unwrap()
            .iter()
            .filter_map(|row| Some((row["label"].as_str()?, row.get("stop_when")?.as_str()?)))
            .collect();
        assert_eq!(stop, [("ko.text.12815", "player_enemy & !me:gm")]);
    }

    // TST-044 (Q-1435): KOP-208's party rows offer an invitation to any target outside the player's party that leads
    // no party, and a join request only to a recruiting party leader, never both.
    #[test]
    fn kop_208_party_rows_q_1435() {
        let values: Table = toml::from_str(SOCIAL_VALUES).unwrap();
        let rows: Vec<_> = values["menu"]["dynamic"]
            .as_array()
            .unwrap()
            .iter()
            .filter(|row| row["label"].as_str() == Some("ko.text.12801"))
            .map(|row| (row["action"].as_str().unwrap(), row["when"].as_str().unwrap()))
            .collect();
        let offered = |marks: &[&str]| -> Vec<&str> {
            let mut actions: Vec<_> = rows
                .iter()
                .filter(|(_, when)| {
                    when.split(" & ").all(|term| match term.strip_prefix('!') {
                        Some(mark) => !marks.contains(&mark),
                        None => marks.contains(&term),
                    })
                })
                .map(|(action, _)| *action)
                .collect();
            actions.dedup();
            actions
        };
        // A party leader: a solo player and a plain member of another party are invited; a leader is not.
        let leader = ["me:party_leader", "me:in_party"];
        assert_eq!(offered(&leader), ["party_invite"]);
        assert_eq!(offered(&[&leader[..], &["in_party"]].concat()), ["party_invite"]);
        assert!(offered(&[&leader[..], &["in_party", "party_leader", "recruiting"]].concat()).is_empty());
        assert!(offered(&[&leader[..], &["party", "in_party"]].concat()).is_empty());
        // A plain member offers nothing.
        assert!(offered(&["me:in_party"]).is_empty());
        // A player in no party: a seeker and another party's member are invited, a recruiting leader asked.
        assert_eq!(offered(&["recruiting"]), ["party_invite"]);
        assert_eq!(offered(&["in_party"]), ["party_invite"]);
        assert_eq!(
            offered(&["in_party", "party_leader", "recruiting"]),
            ["party_request"]
        );
        assert!(offered(&["in_party", "party_leader"]).is_empty());
    }

    // KOP-216 (Q-1163, Q-1168): the clan page refresh and the clan-grade plugs and rank glow.
    #[test]
    fn kop_216_refresh_grade_plugs_and_rank_effect() {
        let presentation: Table = toml::from_str(SOCIAL_PRESENTATION).unwrap();
        let clans = &presentation["clans"];
        assert_eq!(clans["refresh_clears"].as_str(), Some("ko.text.2737"));
        let plugs: Vec<_> = clans["grade_plugs"]
            .as_array()
            .unwrap()
            .iter()
            .map(|row| {
                let pair = |key: &str| -> Vec<i64> {
                    row[key]
                        .as_array()
                        .unwrap()
                        .iter()
                        .map(|value| value.as_integer().unwrap())
                        .collect()
                };
                (
                    pair("tiers"),
                    pair("grades"),
                    row["plug_model"].as_integer().unwrap(),
                )
            })
            .collect();
        assert_eq!(plugs.len(), 6);
        assert_eq!(plugs[0], (vec![1, 2], vec![1, 1], 200_000_011));
        assert_eq!(plugs[4], (vec![1, 2], vec![5, 5], 200_000_015));
        assert_eq!(plugs[5], (vec![3, 12], vec![0, 255], 200_000_011));
        // Every plug model is one of MAP-723's clan-grade rows.
        let models: BTreeSet<_> = clan_plugs().map(|(model, ..)| i64::from(model)).collect();
        assert!(plugs.iter().all(|(.., model)| models.contains(model)));
        assert_eq!(clans["rank_effect"]["places"].as_array().unwrap().len(), 2);
        assert_eq!(clans["rank_effect"]["effect"].as_integer(), Some(10041));
        let schema = cs_profile::engine::profile_schema().unwrap();
        for key in ["refresh_clears", "grade_plugs", "rank_effect"] {
            schema
                .entry(&format!("clans.{key}"))
                .unwrap_or_else(|| panic!("clans.{key} is not registered"))
                .ty
                .from_toml(&clans[key])
                .unwrap();
        }
    }

    #[test]
    fn kop_206_kop_232_rankings() {
        let rows = rankings();
        assert_eq!(rows[0]["size"].as_integer(), Some(1000));
        assert_eq!(rows[1]["tiebreak"].as_str(), Some("stat.national_points"));
        assert_eq!(rows[2]["public"].as_bool(), Some(false));
        assert_eq!(rows[3]["size"].as_integer(), Some(5));
        assert_eq!(rows[4]["public"].as_bool(), Some(false));
    }

    /// A 1 × 1 texture asset at the converted ID of the stock texture `source` (MAP-001).
    fn texture(source: &str) -> ValidatedAsset {
        use cs_formats::texture::{
            ColorSpace, Metadata, Payload, PixelFormat, Supercompression, TextureInfo, TextureShape,
            WriteTexture,
        };
        let bytes = cs_formats::texture::write(&WriteTexture {
            info: TextureInfo {
                width: 1,
                height: 1,
                shape: TextureShape::D2,
                payload: Payload::Native(PixelFormat::Rgba8),
                color_space: ColorSpace::Srgb,
                color_primaries: 1,
                premultiplied_alpha: false,
                metadata: Metadata::default(),
            },
            supercompression: Supercompression::None,
            levels: &[&[0, 0, 0, 255]],
            global_data: &[],
        })
        .unwrap();
        ValidatedAsset::new(crate::asset::Asset {
            id: Target::Texture.asset_id(source).unwrap(),
            kind: AssetKind::Texture,
            role: Role::Client,
            bytes,
        })
        .unwrap()
    }

    // MAP-591 to MAP-595, MAP-608, MAP-613, MAP-616, MAP-617, MAP-622 and MAP-881: the clan writer with a synthetic
    // cloak table (51m: key, label, price, item, grade, points, tier) and the two letter icons; the written social
    // values, strings and findings.
    /// MAP-601 (Q-2586): a source's file is the preview window's text where that is a plain file name with the
    /// source's ending; otherwise none is taken.
    #[test]
    fn map_601_q_2586_symbol_file_names_from_the_window() {
        assert!(plain_file_name("Symbol_New.bmp", ".bmp"));
        assert!(plain_file_name("SYMBOL.TGA", ".tga"));
        for name in [
            ".bmp",
            "Symbol.tga",
            "a b.bmp",
            "dir/Symbol.bmp",
            "c:Symbol.bmp",
            "Symbol.bmpx",
        ] {
            assert!(!plain_file_name(name, ".bmp"), "{name}");
        }
        let package = |text: &str| {
            let layout = format!(
                "format = 1\ndesign_size = [1024, 768]\n\n[root]\nkind = \"window\"\nid = \"root\"\n\
                 rect = [0, 0, 100, 100]\n\n[[root.children]]\nkind = \"window\"\nid = \"group\"\n\
                 rect = [0, 0, 100, 100]\n\n[[root.children.children]]\nkind = \"text\"\nid = \"str_bmp1\"\n\
                 rect = [0, 0, 50, 10]\nfont = {{ role = \"ui\", size = 9.0 }}\ntext = {{ literal = \"{text}\" }}\n"
            );
            let mut package = Package::default();
            package
                .add(vec![
                    crate::asset::ValidatedAsset::new(crate::asset::Asset {
                        id: "ui/crest.cslayout".parse().unwrap(),
                        kind: AssetKind::Layout,
                        role: Role::Client,
                        bytes: layout.into_bytes(),
                    })
                    .unwrap(),
                    crate::asset::ValidatedAsset::new(crate::asset::Asset {
                        id: cs_formats::layout::registry::ASSET_ID.parse().unwrap(),
                        kind: AssetKind::Profile,
                        role: Role::Client,
                        bytes: b"[symbol_preview]\nlayout = \"ui/crest.cslayout\"\n".to_vec(),
                    })
                    .unwrap(),
                ])
                .unwrap();
            package
        };
        let named = package("Symbol_New.bmp");
        assert_eq!(
            symbol_file_name(&named, "str_bmp1", ".bmp").unwrap().as_deref(),
            Some("Symbol_New.bmp")
        );
        assert_eq!(symbol_file_name(&named, "str_tga1", ".tga").unwrap(), None);
        assert_eq!(
            symbol_file_name(&package("Name the file"), "str_bmp1", ".bmp").unwrap(),
            None
        );
        assert_eq!(
            symbol_file_name(&Package::default(), "str_bmp1", ".bmp").unwrap(),
            None
        );
    }

    #[test]
    fn map_591_to_622_map_881_social_values_and_cloak_grid() {
        let directory = tempfile::tempdir().unwrap();
        let index = ClientIndex::build(directory.path()).unwrap();
        let cloak = |id: u32| {
            let mut row = vec![Cell::U32(id), Cell::String(b"Synthetic".to_vec())];
            row.extend([0, 0, 1, 0, 1].map(Cell::U32));
            (id, row)
        };
        // Colour 1 has patterns 0 to 5; colour 2 only 0 and 1; keys 0 and 99 are never listed.
        let rows: BTreeMap<_, _> = [0, 99, 1, 101, 201, 301, 401, 501, 2, 102].map(cloak).into();
        let mut raw = raw_table::Sources::default();
        raw.insert_fixture(
            "cloak",
            ko_formats::tbl::Table {
                columns: vec![ko_formats::tbl::Column::U32; 7],
                rows,
                row_order: Vec::new(),
                duplicate_rows: 0,
                trailing_bytes: 0,
            },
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
        let mut package = Package::default();
        package
            .add(LETTER_ICONS.map(|(_, source)| texture(source)).into())
            .unwrap();
        let mut strings = BTreeMap::new();
        write(&index, &raw, &zones, &mut strings, &mut report, &mut package).unwrap();
        let social: Table = toml::from_slice(
            &package
                .asset(&"profile/social.toml".parse().unwrap())
                .unwrap()
                .bytes,
        )
        .unwrap();
        let clans = &social["clans"];

        // MAP-591: player menu entries n are labelled 12800 + n; none of 3 to 12, 14 and 16.
        let entries: BTreeSet<_> = social["menu"]["dynamic"]
            .as_array()
            .unwrap()
            .iter()
            .map(|row| {
                row["label"].as_str().unwrap()["ko.text.".len()..]
                    .parse::<i64>()
                    .unwrap()
                    - 12800
            })
            .collect();
        assert_eq!(entries, BTreeSet::from([1, 13, 15, 17]));
        // MAP-592 and MAP-594: the date and notice-subject texts.
        let mail = &social["mail"];
        assert_eq!(mail["date_text"].as_str(), Some("ko.text.12404"));
        assert_eq!(mail["history_date_text"].as_str(), Some("ko.text.12405"));
        assert_eq!(mail["notice_subject"].as_str(), Some("ko.text.12401"));
        // MAP-593: the letter icons, by their converted texture names.
        for (key, source) in LETTER_ICONS {
            let id = Target::Texture.asset_id(source).unwrap().to_string();
            assert_eq!(mail[key].as_str(), Some(id.as_str()), "{key}");
        }
        assert_eq!(LETTER_ICONS[0], ("icon_letter", "ui/mail.dxt"));
        assert_eq!(LETTER_ICONS[1], ("icon_money", "ui/itemicon_9_0001_00_0.dxt"));
        // MAP-589: holding the ladder key shows `ranking_ladder` in zone 710 only.
        let ladder = &social["rankings"]["windows"][0];
        assert_eq!(ladder["window"].as_str(), Some("ranking_ladder"));
        assert_eq!(ladder["open"].as_str(), Some("hold"));
        assert_eq!(ladder["zones"], Value::from(vec![710]));
        // MAP-595.
        assert_eq!(clans["symbol"]["pixel_format"].as_str(), Some("a1r5g5b5"));
        // MAP-608: the notice strip item, titled with the CS-written English title.
        assert_eq!(clans["notice_show"].as_str(), Some("strip"));
        assert_eq!(
            clans["notice_title"].as_str(),
            Some("ko.social.clan_notice_title")
        );
        assert_eq!(strings["ko.social.clan_notice_title"], "Clan notice");
        // MAP-613.
        assert_eq!(clans["member_max"].as_integer(), Some(36));
        // MAP-616 and MAP-622: the stock online and offline texts, CS-written lines for the rest.
        let event = &clans["event"];
        assert_eq!(event["online"].as_str(), Some("ko.text.2734"));
        assert_eq!(event["offline"].as_str(), Some("ko.text.2735"));
        for (key, text) in [
            ("joined", "{name} has joined the clan."),
            ("left", "{name} has left the clan."),
            ("removed", "{name} has been removed from the clan."),
            ("disbanded", "The clan has been disbanded."),
            ("removed_self", "You have been removed from the clan."),
        ] {
            let id = format!(
                "ko.social.{}",
                if key == "removed_self" {
                    key.to_owned()
                } else {
                    format!("event_{key}")
                }
            );
            assert_eq!(event[key].as_str(), Some(id.as_str()), "{key}");
            assert_eq!(strings[&id], text, "{key}");
        }
        // MAP-617.
        assert_eq!(clans["chat_scope"].as_str(), Some("world"));
        // MAP-618: no converted zone, so no creation zone; names are ASCII letters and digits.
        assert_eq!(clans["create_zones"], Value::Array(Vec::new()));
        assert_eq!(clans["name"]["chars"].as_str(), Some("ascii_alnum"));
        // MAP-881: colour 2 lacks patterns 2 to 5; colours 0, 1 and 99 have no gap.
        let gaps: Vec<_> = report
            .c6_findings
            .iter()
            .filter(|finding| finding.reason.starts_with("MAP-881"))
            .map(|finding| finding.reason.as_str())
            .collect();
        assert_eq!(
            gaps,
            (2..=5)
                .map(|pattern| format!("MAP-881: missing cloak grid pair (2, {pattern})"))
                .collect::<Vec<_>>()
        );
        let schema = cs_profile::engine::profile_schema().unwrap();
        for (key, value) in [
            ("mail.date_text", &mail["date_text"]),
            ("mail.icon_letter", &mail["icon_letter"]),
            ("clans.symbol.pixel_format", &clans["symbol"]["pixel_format"]),
            ("clans.member_max", &clans["member_max"]),
            ("clans.chat_scope", &clans["chat_scope"]),
        ] {
            schema.entry(key).unwrap().ty.from_toml(value).unwrap();
        }
    }
}
