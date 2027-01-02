//! Spec 53 §16 – §18 (KOP-180, KOP-181, KOP-193, KOP-202, KOP-218, KOP-223 to KOP-225, KOP-228, KOP-230) against the
//! pinned sandbox with synthetic rows and hand-worked values.

use std::{collections::BTreeMap, sync::Arc};

use cs_script::{HostOptions, ScriptHost, ScriptTable, Side, TableSource, Value, ValueType, View};

#[allow(dead_code)]
#[path = "../src/profile/rules.rs"]
mod rules;

#[path = "common/kop_constants.rs"]
mod kop_constants;

#[path = "common/compiled.rs"]
mod compiled;

#[derive(Debug, Default)]
struct Tables(BTreeMap<String, Arc<dyn ScriptTable>>);

impl TableSource for Tables {
    fn names(&self) -> Vec<String> {
        self.0
            .keys()
            .cloned()
            .chain([String::from("ko/constants")])
            .collect()
    }
    fn table(&self, name: &str) -> Option<Arc<dyn ScriptTable>> {
        if name == "ko/constants" {
            return Some(kop_constants::table());
        }
        self.0.get(name).cloned()
    }
}

impl Tables {
    fn add(&mut self, table: &str, rows: impl IntoIterator<Item = (i64, Value)>) {
        self.0.insert(table.into(), compiled::by_id(table, rows));
    }
}

fn int(n: i64) -> Value {
    Value::Int(n)
}
fn text(s: &str) -> Value {
    Value::str(s)
}
static NEXT_ID: std::sync::atomic::AtomicI64 = std::sync::atomic::AtomicI64::new(900);

fn view(fields: impl IntoIterator<Item = (&'static str, Value)>) -> Value {
    let mut fields: Vec<_> = fields.into_iter().collect();
    // An entity view (WLD-110 at the pin) takes every required field; a fixture names only those it tests.
    let entity = fields.iter().any(|(name, value)| {
        *name == "kind" && [text("player"), text("npc"), text("monster")].contains(value)
    });
    let player = fields
        .iter()
        .any(|(name, value)| *name == "kind" && *value == text("player"));
    if entity {
        for (name, value) in &mut fields {
            if *name == "kind"
                && let Value::Str(kind) = value
            {
                *value = Value::enum_name(&kind.to_string());
            }
        }
        let defaults = [
            // Distinct, so two fixtures are never the same entity by accident.
            (
                "id",
                int(NEXT_ID.fetch_add(1, std::sync::atomic::Ordering::Relaxed)),
            ),
            ("level", int(60)),
            ("nation", int(if player { 1 } else { 0 })),
            ("hp_max", int(1000)),
            ("mp", int(500)),
            ("mp_max", int(1000)),
            ("zone", int(1)),
            ("gm", int(0)),
            ("protected", Value::Bool(false)),
            ("posture", Value::enum_name("standing")),
            ("stats", numbers([])),
            ("base_values", numbers([])),
        ];
        for (name, value) in defaults {
            if !fields.iter().any(|(present, _)| *present == name) {
                fields.push((name, value));
            }
        }
    }
    Value::View(View::new(fields))
}
fn numbers<const N: usize>(fields: [(&str, i64); N]) -> Value {
    Value::map(fields.map(|(name, n)| (name, int(n))))
}

fn tables() -> Tables {
    let mut tables = Tables::default();
    // MAP-262: zone 10 keeps its stock number and a 4 m grid; 610 is stock 61 and 650 stock 101 (a 100 – 199 zone).
    tables.add(
        "ko/server_zone",
        [
            (
                10,
                Value::record([("server_zone", int(1)), ("cell_size", Value::Real(4.0))]),
            ),
            (610, Value::record([("server_zone", int(61))])),
            (650, Value::record([("server_zone", int(101))])),
        ],
    );
    // MAP-257: one double-point tile in zone 10.
    tables.0.insert(
        "ko/double_point_tiles".into(),
        compiled::compile(
            "ko/double_point_tiles",
            &["zone", "tx", "tz"],
            &[(vec![10, 2, 3], Value::record::<&str>([]))],
        ),
    );
    tables.add(
        rules::STAT_RESET_TABLE,
        rules::STAT_RESET_ROWS.iter().map(|(race, values)| {
            let stats = ["str", "sta", "dex", "int", "cha"];
            (
                i64::from(*race),
                Value::record(
                    stats
                        .into_iter()
                        .zip(values)
                        .map(|(name, &value)| (name, int(value.into()))),
                ),
            )
        }),
    );
    tables
}

/// A host for the clan and war rules; `wars` is the WAR-121 realm view as a Luau table, `replacements` swap rendered lines.
fn host_with(side: Side, wars: &str, replacements: &[(&str, &str)]) -> ScriptHost {
    let rules = rules::C6_RULES;
    let sources: Vec<_> = rules
        .iter()
        .map(|rule| {
            let mut source = format!("local wars = {wars}\n{}", rule.render());
            for &(from, to) in replacements {
                source = source
                    .lines()
                    .map(|line| if line.starts_with(from) { to } else { line })
                    .collect::<Vec<_>>()
                    .join("\n");
            }
            source
        })
        .collect();
    let chunks: Vec<_> = rules
        .iter()
        .zip(&sources)
        .map(|(rule, source)| (rule.path, source.as_str()))
        .collect();
    ScriptHost::load(
        &chunks,
        rules
            .iter()
            .map(|rule| {
                let registered = cs_profile::rules::engine_rule(rule.name)
                    .unwrap_or_else(|| panic!("{} is not registered at the pin", rule.name));
                cs_script::profile::signature(registered).unwrap()
            })
            .collect(),
        HostOptions::default()
            .with_side(side)
            .with_tables(Arc::new(tables())),
    )
    .unwrap()
}

fn host() -> ScriptHost {
    host_with(Side::Server, "{}", &[])
}

fn player(nation: i64, level: i64, zone: i64) -> Value {
    view([
        ("kind", text("player")),
        ("nation", int(nation)),
        ("level", int(level)),
        ("zone", int(zone)),
        ("character_id", text(&format!("{}", 7000 + level * 10 + nation))),
    ])
}

fn with(base: &Value, fields: impl IntoIterator<Item = (&'static str, Value)>) -> Value {
    complete_view(base.clone(), fields)
}

fn clan(id: i64) -> Value {
    Value::record([("id", int(id))])
}

fn quest_50_active() -> Value {
    Value::map([("50", Value::enum_name("active"))])
}

fn awards(result: &Value) -> Vec<(String, i64)> {
    let Value::List(items) = result else {
        panic!("not a list: {result:?}")
    };
    items
        .iter()
        .map(|item| {
            (
                item.field("player").unwrap().as_str().unwrap().to_owned(),
                field(item, "amount"),
            )
        })
        .collect()
}

fn id_of(entity: &Value) -> String {
    entity.field("character_id").unwrap().as_str().unwrap().to_owned()
}

fn member(id: &str, level: i64, online: bool, alive: bool) -> Value {
    Value::record([
        ("id", text(id)),
        ("level", int(level)),
        ("online", Value::Bool(online)),
        ("alive", Value::Bool(alive)),
        ("same_zone", Value::Bool(true)),
        ("distance", Value::Real(10.0)),
    ])
}

fn party(members: impl IntoIterator<Item = Value>) -> Value {
    Value::record([
        ("id", int(7)),
        ("leader", text("1")),
        ("members", Value::List(members.into_iter().collect())),
    ])
}

#[test]
fn party_band_level_checks_and_invitations() {
    let mut host = host();
    // KOP-180's examples; the stock 0 at level 8 is written as 1 (the signature's lower bound).
    for (level, low, high) in [(3, 1, 11), (8, 1, 16), (10, 2, 18), (60, 40, 80), (80, 53, 80)] {
        let band = call(&mut host, "party_level_band", &[int(level)]);
        assert_eq!(
            (field(&band, "low"), field(&band, "high")),
            (low, high),
            "level {level}"
        );
    }

    let ok = |host: &mut ScriptHost, inviter: &Value, invitee: &Value, side: &str| {
        call(
            host,
            "party_level_ok",
            &[inviter.clone(), invitee.clone(), Value::enum_name(side)],
        ) == Value::Bool(true)
    };
    let (ten, twenty, fifteen) = (player(1, 10, 10), player(1, 20, 10), player(1, 15, 10));
    let thirty_one = player(1, 31, 10);
    // band(10) = 2 – 18, band(20) = 12 – 30, band(31) = 20 – 46. Client: the inviter's level in the invitee's band.
    assert!(!ok(&mut host, &twenty, &ten, "client"));
    assert!(!ok(&mut host, &thirty_one, &twenty, "client"));
    assert!(ok(&mut host, &twenty, &thirty_one, "client"));
    // Server: the invitee against the inviter's band, the other direction.
    assert!(!ok(&mut host, &ten, &twenty, "server"));
    assert!(ok(&mut host, &thirty_one, &twenty, "server"));
    assert!(!ok(&mut host, &twenty, &thirty_one, "server"));
    assert!(ok(&mut host, &twenty, &fifteen, "server"));
    // The same non-zero clan excuses; clan 0 does not; quest 50 active exempts on the server only.
    let (ten_clan, twenty_clan) = (
        with(&ten, [("clan", clan(5))]),
        with(&twenty, [("clan", clan(5))]),
    );
    assert!(ok(&mut host, &ten_clan, &twenty_clan, "server"));
    assert!(!ok(
        &mut host,
        &with(&ten, [("clan", clan(0))]),
        &with(&twenty, [("clan", clan(0))]),
        "server"
    ));
    let exempt = with(&twenty, [("quest_events", quest_50_active())]);
    assert!(ok(&mut host, &ten, &exempt, "server"));
    assert!(!ok(
        &mut host,
        &twenty,
        &with(&ten, [("quest_events", quest_50_active())]),
        "client"
    ));
    // `ko.party.server_band` false: the server compares in the client's direction.
    let mut client_band = host_with(
        Side::Server,
        "{}",
        &[(
            "    if constant(\"ko.party.server_band\") == 1",
            "    if false then return in_party_band(invitee.level, inviter.level) end",
        )],
    );
    assert!(ok(&mut client_band, &twenty, &thirty_one, "server"));
    assert!(!ok(&mut client_band, &thirty_one, &twenty, "server"));

    // Formation needs the clan exception only for a non-exempt, out-of-band first invitee.
    let clan_only = |host: &mut ScriptHost, inviter: &Value, invitee: &Value| {
        call(host, "party_form_clan_only", &[inviter.clone(), invitee.clone()]) == Value::Bool(true)
    };
    assert!(clan_only(&mut host, &ten_clan, &twenty_clan));
    assert!(!clan_only(
        &mut host,
        &ten_clan,
        &with(&twenty_clan, [("quest_events", quest_50_active())])
    ));
    assert!(!clan_only(
        &mut host,
        &with(&twenty, [("clan", clan(5))]),
        &with(&fifteen, [("clan", clan(5))])
    ));
    assert!(!clan_only(&mut host, &ten, &twenty));

    // KOP-181: other nations only in 210 and 550; a clan-only party refuses a non-exempt invitee outside the clan.
    let allowed = |host: &mut ScriptHost, inviter: &Value, invitee: &Value, only: bool| {
        call(
            host,
            "party_allowed",
            &[inviter.clone(), invitee.clone(), Value::Bool(only)],
        )
    };
    let nation_2 = player(2, 20, 10);
    assert_eq!(
        allowed(&mut host, &twenty, &nation_2, false),
        Value::enum_name("nation")
    );
    for zone in [210, 550] {
        let (a, b) = (
            with(&twenty, [("zone", int(zone))]),
            with(&nation_2, [("zone", int(zone))]),
        );
        assert_eq!(allowed(&mut host, &a, &b, false), Value::enum_name("ok"));
    }
    assert_eq!(
        allowed(&mut host, &ten_clan, &fifteen, true),
        Value::enum_name("clan")
    );
    assert_eq!(
        allowed(&mut host, &ten_clan, &with(&fifteen, [("clan", clan(5))]), true),
        Value::enum_name("ok")
    );
    assert_eq!(
        allowed(
            &mut host,
            &ten_clan,
            &with(&fifteen, [("quest_events", quest_50_active())]),
            true
        ),
        Value::enum_name("ok")
    );
    assert_eq!(
        allowed(&mut host, &ten_clan, &fifteen, false),
        Value::enum_name("ok")
    );

    // KOP-181 (Q-1141): 300 refuses players of different clans, no clan counting as one id.
    let in_zone = |view: &Value, zone: i64| with(view, [("zone", int(zone))]);
    let clan_5 = |view: &Value, zone: i64| with(view, [("zone", int(zone)), ("clan", clan(5))]);
    let clan_6 = |view: &Value, zone: i64| with(view, [("zone", int(zone)), ("clan", clan(6))]);
    for (inviter, invitee, code) in [
        (clan_5(&twenty, 300), clan_6(&fifteen, 300), "clan_zone"),
        (clan_5(&twenty, 300), in_zone(&fifteen, 300), "clan_zone"),
        (clan_5(&twenty, 300), clan_5(&fifteen, 300), "ok"),
        (in_zone(&twenty, 300), in_zone(&fifteen, 300), "ok"),
        (clan_5(&twenty, 20), clan_6(&fifteen, 20), "ok"),
    ] {
        assert_eq!(
            allowed(&mut host, &inviter, &invitee, false),
            Value::enum_name(code),
            "{inviter:?} invites {invitee:?}"
        );
    }

    // KOP-181 (Q-2492): in 480 both must stand in one clan ring (area 38 or 39) and neither in the middle (30), else
    // the region refuses; in a ring they must be of one clan. The nation test comes first, the clan-only one after.
    let at = |view: &Value, clan_of: Option<i64>, areas: &[i64]| {
        let mut fields = vec![
            ("zone", int(480)),
            (
                "areas",
                Value::List(areas.iter().map(|&code| int(code)).collect()),
            ),
        ];
        if let Some(id) = clan_of {
            fields.push(("clan", clan(id)));
        }
        with(view, fields)
    };
    for (inviter, invitee, code) in [
        (
            at(&twenty, Some(5), &[42]),
            at(&fifteen, Some(5), &[42]),
            "region",
        ),
        (
            at(&twenty, Some(5), &[38]),
            at(&fifteen, Some(5), &[39]),
            "region",
        ),
        (at(&twenty, Some(5), &[]), at(&fifteen, Some(5), &[]), "region"),
        (at(&twenty, Some(5), &[38]), at(&fifteen, Some(5), &[38]), "ok"),
        (at(&twenty, Some(5), &[39]), at(&fifteen, Some(5), &[39]), "ok"),
        (
            at(&twenty, Some(5), &[38]),
            at(&fifteen, Some(6), &[38]),
            "clan_zone",
        ),
        (at(&twenty, None, &[38]), at(&fifteen, None, &[38]), "clan_zone"),
        (
            at(&twenty, Some(5), &[38, 30]),
            at(&fifteen, Some(5), &[38]),
            "region",
        ),
        (
            at(&twenty, Some(5), &[38]),
            at(&nation_2, Some(5), &[38]),
            "nation",
        ),
    ] {
        assert_eq!(
            allowed(&mut host, &inviter, &invitee, false),
            Value::enum_name(code),
            "{inviter:?} invites {invitee:?}"
        );
    }
    assert_eq!(
        allowed(
            &mut host,
            &at(&ten_clan, None, &[42]),
            &at(&fifteen, None, &[42]),
            true
        ),
        Value::enum_name("region")
    );
}

/// KOP-216 (51k §3.11 (1), NQS-071, NQS-140; Q-1667): a beginner helper (state bit 16) whose level-up awards stat
/// points gives each other member that is alive, not a beginner, level 35 or higher and within 50 m (truncated)
/// 1, 2 or 3 manner points for a new level of 1 – 20, 21 – 30 or 31 – 40, with message 6101; at most 8 rows.
#[test]
fn kop_216_party_level_award_q_1667() {
    const BEGINNER: i64 = 1 << 16;
    let mut host = host();
    let subject = |level: i64, points: bool, bits: i64| {
        Value::record([
            ("level", int(level)),
            ("awards_stat_points", Value::Bool(points)),
            ("state_bits", int(bits)),
        ])
    };
    let member = |id: &str, level: i64, alive: bool, bits: i64, distance: Option<f64>| {
        let mut fields = vec![
            ("id", text(id)),
            ("alive", Value::Bool(alive)),
            ("level", int(level)),
            ("state_bits", int(bits)),
        ];
        fields.extend(distance.map(|metres| ("distance", Value::Real(metres))));
        Value::record(fields)
    };
    let mut award = |subject: Value, members: Vec<Value>| -> Vec<(String, String, i64, String)> {
        let Value::List(rows) = call(&mut host, "party_level_award", &[subject, Value::List(members)]) else {
            panic!("not a list")
        };
        rows.iter()
            .map(|row| {
                let text = |name| row.field(name).unwrap().as_str().unwrap().to_owned();
                (
                    text("member"),
                    text("stat"),
                    field(row, "amount"),
                    text("message"),
                )
            })
            .collect()
    };
    let manner = |id: &str, amount: i64| {
        (
            id.to_owned(),
            "manner".to_owned(),
            amount,
            "ko.text.6101".to_owned(),
        )
    };
    let party = || {
        vec![
            member("11", 35, true, 0, Some(50.9)),
            member("12", 34, true, 0, Some(1.0)),
            member("13", 60, false, 0, Some(1.0)),
            member("14", 60, true, BEGINNER, Some(1.0)),
            member("15", 60, true, 0, Some(51.0)),
            member("16", 60, true, 0, None),
            member("17", 80, true, 1 << 17, Some(0.0)),
        ]
    };
    // Only 11 (50.9 m truncates to 50) and 17 (another bit) qualify.
    for (level, amount) in [(2, 1), (20, 1), (21, 2), (30, 2), (31, 3), (40, 3)] {
        assert_eq!(
            award(subject(level, true, BEGINNER | 1 << 9), party()),
            [manner("11", amount), manner("17", amount)],
            "level {level}"
        );
    }
    assert_eq!(award(subject(41, true, BEGINNER), party()), []);
    assert_eq!(award(subject(10, false, BEGINNER), party()), []);
    assert_eq!(award(subject(10, true, 1 << 17), party()), []);
    let crowd: Vec<_> = (0..10)
        .map(|n| member(&format!("{}", 20 + n), 50, true, 0, Some(5.0)))
        .collect();
    assert_eq!(award(subject(10, true, BEGINNER), crowd).len(), 8);
}

#[test]
fn stat_reset_price_check_and_allocations() {
    let mut host = host_with(
        Side::Server,
        "{}",
        &[(
            "    local discount = constant(\"ko.reset_discount\")",
            "    local discount = 0",
        )],
    );
    // KOP-193: int((2L)^3.4) rounded down to hundreds, × 0.4 below 30, × 1 for 30 – 59, × 1.5 from 60.
    let price = |level: i64| {
        let base = ((2.0 * level as f64).powf(3.4) / 100.0).floor() * 100.0;
        let factor = if level < 30 {
            0.4
        } else if level < 60 {
            1.0
        } else {
            1.5
        };
        (base * factor).floor() as i64
    };
    for level in [10, 29, 30, 59, 60, 80] {
        let character = view([("level", int(level))]);
        assert_eq!(
            call(&mut host, "stat_reset_price", &[character]).as_int(),
            Some(price(level)),
            "level {level}"
        );
    }
    // Mode 2 halves for everyone.
    let mut halved = host_with(
        Side::Server,
        "{}",
        &[(
            "    local discount = constant(\"ko.reset_discount\")",
            "    local discount = 2",
        )],
    );
    assert_eq!(
        call(&mut halved, "stat_reset_price", &[view([("level", int(60))])]).as_int(),
        Some(price(60) / 2)
    );

    let start = numbers([("str", 65), ("sta", 65), ("dex", 60), ("int", 50), ("cha", 50)]);
    let spent = numbers([("str", 90), ("sta", 65), ("dex", 60), ("int", 50), ("cha", 50)]);
    let character = |level: i64, money: i64, stats: &Value, equipment: Value| {
        view([
            ("race", int(1)),
            ("level", int(level)),
            ("money", int(money)),
            ("base_stats", stats.clone()),
            ("equipment", equipment),
        ])
    };

    let none = || Value::map(Vec::<(&str, Value)>::new());
    let check = |host: &mut ScriptHost, c: Value| call(host, "stat_reset_check", &[c]);
    let rich = 1_000_000_000;
    // The stock order: level, money, equipment, nothing to reset.
    assert_eq!(
        check(&mut host, character(81, 0, &start, none())),
        Value::enum_name("level")
    );
    let worn = Value::map([("head", view([("id", int(201001000))]))]);
    assert_eq!(
        check(&mut host, character(60, price(60) - 1, &spent, worn.clone())),
        Value::enum_name("not_enough_money")
    );
    assert_eq!(
        check(&mut host, character(60, rich, &spent, worn)),
        Value::enum_name("equipped")
    );
    assert_eq!(
        check(&mut host, character(60, rich, &start, none())),
        Value::enum_name("nothing_to_reset")
    );
    assert_eq!(
        check(&mut host, character(60, rich, &spent, none())),
        Value::enum_name("ok")
    );
    assert_eq!(
        check(&mut host, character(5, rich, &spent, none())),
        Value::enum_name("ok")
    );
    // A race without a row skips the equality check.
    let unknown = complete_view(character(60, rich, &start, none()), [("race", int(9))]);
    assert_eq!(check(&mut host, unknown), Value::enum_name("ok"));

    // `stat_reset`: the race's row and (L − 1) × 3 + 10 + 2 × max(0, L − 60) free points.
    let reset = call(
        &mut host,
        "stat_reset",
        &[complete_view(
            character(70, rich, &spent, none()),
            [("race", int(2))],
        )],
    );
    assert_eq!(field(&reset, "free_points"), 69 * 3 + 10 + 2 * 10);
    let stats = reset.field("base_stats").unwrap();
    for (name, value) in [("str", 60), ("sta", 60), ("dex", 70), ("int", 50), ("cha", 50)] {
        assert_eq!(field(&stats, name), value, "{name}");
    }
    let kept = call(
        &mut host,
        "stat_reset",
        &[complete_view(
            character(40, rich, &spent, none()),
            [("race", int(9))],
        )],
    );
    assert_eq!(field(&kept, "free_points"), 39 * 3 + 10);
    assert_eq!(field(&kept.field("base_stats").unwrap(), "str"), 90);
}

#[test]
fn clan_tier_refund_share_and_mail_capacity() {
    let mut host = host();
    // KOP-202: royal by ranking place, accredited by grade, training, plain.
    let tier = |host: &mut ScriptHost, members: i64, ranking: i64, grade: i64| {
        let clan = Value::record([
            ("members", int(members)),
            ("ranking", int(ranking)),
            ("grade", int(grade)),
        ]);
        call(host, "clan_tier", &[clan]).as_int().unwrap()
    };
    assert_eq!(tier(&mut host, 25, 1, 1), 12);
    assert_eq!(tier(&mut host, 20, 5, 1), 8);
    assert_eq!(tier(&mut host, 25, 6, 2), 6);
    assert_eq!(tier(&mut host, 25, 0, 5), 3);
    assert_eq!(tier(&mut host, 19, 1, 1), 2);
    assert_eq!(tier(&mut host, 10, 0, 5), 2);
    assert_eq!(tier(&mut host, 9, 0, 5), 1);

    // KOP-218: ⌊donated × 0.3⌋ (exact up to 2^53 − 1) and ⌊gain × 0.1⌋.
    let character = view([("level", int(60))]);
    let refund = |host: &mut ScriptHost, donated: i64| {
        call(
            host,
            "clan_leave_refund",
            &[character.clone(), Value::Nil, int(donated)],
        )
        .as_int()
        .unwrap()
    };
    assert_eq!(refund(&mut host, 1001), 300);
    assert_eq!(refund(&mut host, 9), 2);
    assert_eq!(
        refund(&mut host, 9_007_199_254_740_991),
        9_007_199_254_740_991 * 3 / 10
    );
    let share = call(
        &mut host,
        "clan_auto_share",
        &[character.clone(), Value::Nil, int(999)],
    );
    assert_eq!(share.as_int(), Some(99));

    // KOP-218: 20 with `ko.premium` `all` (the checked-in value), 10 with `none`; with `accounts` (KOP-361), 20 for
    // an account with premium.
    assert_eq!(
        call(&mut host, "mail_capacity", std::slice::from_ref(&character)).as_int(),
        Some(20)
    );
    let mut none = host_with(
        Side::Server,
        "{}",
        &[("    local premium = ", "    local premium = false")],
    );
    assert_eq!(
        call(&mut none, "mail_capacity", std::slice::from_ref(&character)).as_int(),
        Some(10)
    );
    let mut accounts = host_with(
        Side::Server,
        "{}",
        &[(
            "    local premium = ",
            "    local premium = (character.premium or 0) ~= 0",
        )],
    );
    let premium = view([("level", int(60)), ("premium", int(3))]);
    assert_eq!(
        call(&mut accounts, "mail_capacity", &[character]).as_int(),
        Some(10)
    );
    assert_eq!(
        call(&mut accounts, "mail_capacity", &[premium]).as_int(),
        Some(20)
    );
}

fn kill(killer: &Value, victim: &Value, war: Value, party: Value) -> Value {
    let zone = victim.field("zone").unwrap();
    Value::record([
        ("killer", killer.clone()),
        ("victim", victim.clone()),
        ("zone", zone),
        ("war", war),
        ("in_enemy_home", Value::Bool(false)),
        ("party", party),
    ])
}

fn war(id: i64, state: &str) -> Value {
    view([
        ("id", int(id)),
        ("state", Value::enum_name(state)),
        ("seconds_open", int(60)),
    ])
}

#[test]
fn kill_points_by_zone_party_and_tile() {
    let mut host = host();
    let points = |host: &mut ScriptHost, context: Value| awards(&call(host, "kill_points", &[context]));
    let killer = player(1, 60, 10);
    let victim = with(
        &player(2, 60, 10),
        [
            ("points", int(100)),
            (
                "position",
                Value::record([
                    ("x", Value::Real(1.0)),
                    ("y", Value::Real(0.0)),
                    ("z", Value::Real(-1.0)),
                ]),
            ),
        ],
    );
    let (k, v) = (id_of(&killer), id_of(&victim));
    // KOP-223: a homeland kill, solo: +50 / −50.
    assert_eq!(
        points(&mut host, kill(&killer, &victim, Value::Nil, Value::Nil)),
        [(k.clone(), 50), (v.clone(), -50)]
    );
    // Same nation, no balance, an excluded zone, zone 480 and a killer in 310 give nothing.
    assert!(
        points(
            &mut host,
            kill(
                &with(&killer, [("nation", int(2))]),
                &victim,
                Value::Nil,
                Value::Nil
            )
        )
        .is_empty()
    );
    assert!(
        points(
            &mut host,
            kill(
                &killer,
                &with(&victim, [("points", int(0))]),
                Value::Nil,
                Value::Nil
            )
        )
        .is_empty()
    );
    for zone in [210, 320, 330, 400, 450, 480] {
        let elsewhere = with(&victim, [("zone", int(zone))]);
        assert!(
            points(&mut host, kill(&killer, &elsewhere, Value::Nil, Value::Nil)).is_empty(),
            "zone {zone}"
        );
    }
    assert!(
        points(
            &mut host,
            kill(
                &with(&killer, [("zone", int(310))]),
                &victim,
                Value::Nil,
                Value::Nil
            )
        )
        .is_empty()
    );
    // Another zone: +50 / −25; war 3's open zone: +30 / −15.
    let field_zone = with(&victim, [("zone", int(500))]);
    assert_eq!(
        points(&mut host, kill(&killer, &field_zone, Value::Nil, Value::Nil)),
        [(k.clone(), 50), (v.clone(), -25)]
    );
    assert_eq!(
        points(&mut host, kill(&killer, &field_zone, war(3, "open"), Value::Nil)),
        [(k.clone(), 30), (v.clone(), -15)]
    );
    // Zone 300: a solo kill outside a siege gives nothing; in war 4 the victim loses 50, any nations.
    let delos = with(&victim, [("zone", int(300))]);
    assert!(points(&mut host, kill(&killer, &delos, Value::Nil, Value::Nil)).is_empty());
    let same = with(&killer, [("nation", int(2))]);
    assert_eq!(
        points(&mut host, kill(&same, &delos, war(4, "open"), Value::Nil)),
        [(v.clone(), -50)]
    );

    // A party: n = 3 living connected members each get ⌊⌊(14 × 3 + 86) × 25 … ⌋⌋; here the ordinary 50: ⌊⌊128 × 50 ÷ 100⌋ ÷ 3⌋ = 21.
    let members = party([
        member("11", 60, true, true),
        member("12", 50, true, true),
        member("13", 40, true, true),
        member("14", 40, false, true),
        member("15", 40, true, false),
    ]);
    assert_eq!(
        points(&mut host, kill(&killer, &field_zone, Value::Nil, members.clone())),
        [
            ("11".into(), 21),
            ("12".into(), 21),
            ("13".into(), 21),
            (v.clone(), -25)
        ]
    );
    // A victim in 210 is not excluded for a party; a killer in 540 is.
    let neutral_town = with(&victim, [("zone", int(210))]);
    assert_eq!(
        points(
            &mut host,
            kill(&killer, &neutral_town, Value::Nil, members.clone())
        )
        .len(),
        4
    );
    assert!(
        points(
            &mut host,
            kill(
                &with(&killer, [("zone", int(540))]),
                &field_zone,
                Value::Nil,
                members.clone()
            )
        )
        .is_empty()
    );
    // A balance below the loss: the victim loses it and the base gain is twice it. n = 2: ⌊⌊114 × 20 ÷ 100⌋ ÷ 2⌋ = 11.
    let poor = with(&field_zone, [("points", int(10))]);
    let pair = party([member("11", 60, true, true), member("12", 60, true, true)]);
    assert_eq!(
        points(&mut host, kill(&killer, &poor, Value::Nil, pair)),
        [("11".into(), 11), ("12".into(), 11), (v.clone(), -10)]
    );
    // No living connected member: nothing changes.
    assert!(
        points(
            &mut host,
            kill(
                &killer,
                &field_zone,
                Value::Nil,
                party([member("11", 60, false, true)])
            )
        )
        .is_empty()
    );
    // A death on zone 10's double-point tile (4 m cells: x 9, z −13 → tile (2, 3)) doubles only the gain.
    let tile = Value::record([
        ("x", Value::Real(9.0)),
        ("y", Value::Real(0.0)),
        ("z", Value::Real(-13.0)),
    ]);
    assert_eq!(
        points(
            &mut host,
            kill(
                &killer,
                &with(&victim, [("position", tile)]),
                Value::Nil,
                Value::Nil
            )
        ),
        [(k.clone(), 100), (v.clone(), -50)]
    );
    // KOP-227: nothing in zone 640 while war 2 is open.
    let mut snow = host_with(Side::Server, r#"{[2]={state="open"}}"#, &[]);
    let snowfield = with(&victim, [("zone", int(640))]);
    assert!(points(&mut snow, kill(&killer, &snowfield, Value::Nil, Value::Nil)).is_empty());
    assert_eq!(
        points(&mut host, kill(&killer, &snowfield, Value::Nil, Value::Nil)).len(),
        2
    );
}

#[test]
fn kill_money_and_npc_points() {
    // KOP-225: the snow award first (2,000, the victim loses nothing), else nothing in service region 1.
    let mut snow = host_with(Side::Server, r#"{[2]={state="open"}}"#, &[]);
    let mut host = host();
    let killer = player(1, 60, 640);
    let victim = with(&player(2, 60, 640), [("money", int(0))]);
    let money = |host: &mut ScriptHost| {
        awards(&call(
            host,
            "kill_money",
            &[kill(&killer, &victim, Value::Nil, Value::Nil)],
        ))
    };
    assert_eq!(money(&mut snow), [(id_of(&killer), 2000)]);
    assert!(money(&mut host).is_empty());

    // KOP-224: loyalty shares with experience's factors; the party rule with 0.2.
    let npc = view([
        ("kind", text("monster")),
        ("level", int(30)),
        ("zone", int(10)),
        ("template", Value::record([("loyalty", int(100))])),
    ]);
    let solo = player(1, 40, 10);
    let entry = |id: &str, player: Value, party: Value| {
        Value::record([
            ("id", text(id)),
            ("player", player),
            ("damage", int(50)),
            ("distance", Value::Real(10.0)),
            ("party", party),
        ])
    };
    let damage_list = Value::List(vec![
        entry("21", solo.clone(), Value::Nil),
        entry("22", player(1, 30, 10), int(7)),
    ]);
    let parties = Value::List(vec![party([
        member("22", 30, true, true),
        member("23", 30, true, true),
    ])]);
    let result = awards(&call(
        &mut host,
        "npc_points",
        &[npc, int(100), damage_list, parties],
    ));
    // Solo: ceil(100 × 50 ÷ 100) × 0.5 (Δ = −10) = 25. Party: 50 × (1 + 0.2) = 60, each ceil(60 × 30 ÷ 60) = 30.
    assert_eq!(result, [("21".into(), 25), ("22".into(), 30), ("23".into(), 30)]);

    // MAP-676: a loyalty award above the u16 range retains its full value.
    let npc = view([
        ("kind", text("monster")),
        ("level", int(30)),
        ("zone", int(10)),
        ("template", Value::record([("loyalty", int(70_000))])),
    ]);
    let result = awards(&call(
        &mut host,
        "npc_points",
        &[
            npc,
            int(50),
            Value::List(vec![entry("21", player(1, 30, 10), Value::Nil)]),
            Value::List(vec![]),
        ],
    ));
    assert_eq!(result, [("21".into(), 70_000)]);
}

fn reward_awards(result: &Value) -> Vec<(String, i64, i64)> {
    let Value::List(items) = result else {
        panic!("not a list")
    };
    items
        .iter()
        .map(|item| {
            (
                item.field("player").unwrap().as_str().unwrap().to_owned(),
                field(item, "coins"),
                field(item, "points"),
            )
        })
        .collect()
}

#[test]
fn keeper_and_war_rewards() {
    let mut host = host();
    let objective = |kind: i64| view([("id", int(6100 + kind)), ("index", int(0))]);
    let top = player(1, 60, 610);
    let keeper = |host: &mut ScriptHost, war_id: i64, kind: i64, top: &Value, party: Value| {
        reward_awards(&call(
            host,
            "keeper_reward",
            &[war(war_id, "open"), objective(kind), top.clone(), party],
        ))
    };
    // KOP-228: types 90 – 93 pay 300,000 and 1,000; 98 – 99 pay 500,000 and 2,000; war 3 halves the points.
    assert_eq!(
        keeper(&mut host, 1, 90, &top, Value::Nil),
        [(id_of(&top), 300_000, 1000)]
    );
    assert_eq!(
        keeper(&mut host, 1, 99, &top, Value::Nil),
        [(id_of(&top), 500_000, 2000)]
    );
    assert_eq!(
        keeper(&mut host, 3, 93, &top, Value::Nil),
        [(id_of(&top), 300_000, 500)]
    );
    assert!(keeper(&mut host, 1, 95, &top, Value::Nil).is_empty());
    assert!(keeper(&mut host, 1, 90, &with(&top, [("zone", int(640))]), Value::Nil).is_empty());
    // A party's connected places share by level (30 + 60 = 90), without a life check.
    let members = party([
        member("31", 30, true, false),
        member("32", 60, true, true),
        member("33", 60, false, true),
    ]);
    assert_eq!(
        keeper(&mut host, 1, 90, &top, members),
        [("31".into(), 100_000, 333), ("32".into(), 200_000, 666)]
    );

    // KOP-228 and KOP-230: war 1's capture coins in the own homeland, and ruler or commander points in a 100 – 199 zone.
    let reward = |host: &mut ScriptHost, war_id: i64, outcome: &str, decided: &str, character: Value| {
        let result = call(
            host,
            "war_reward",
            &[
                war(war_id, "closing"),
                character,
                Value::enum_name(outcome),
                Value::enum_name(decided),
                Value::Nil,
            ],
        );
        (field(&result, "points"), field(&result, "money"))
    };
    let winner = with(
        &player(1, 60, 650),
        [("online", Value::Bool(true)), ("in_own_home", Value::Bool(true))],
    );
    assert_eq!(reward(&mut host, 1, "won", "captures", winner.clone()), (0, 5000));
    assert_eq!(
        reward(
            &mut host,
            1,
            "won",
            "captures",
            with(&winner, [("commander", Value::Bool(true))])
        ),
        (300, 5000)
    );
    assert_eq!(
        reward(
            &mut host,
            1,
            "won",
            "keepers",
            with(
                &winner,
                [("is_ruler", Value::Bool(true)), ("commander", Value::Bool(true))]
            )
        ),
        (500, 0)
    );
    assert_eq!(
        reward(
            &mut host,
            1,
            "won",
            "captures",
            with(&winner, [("zone", int(10)), ("commander", Value::Bool(true))])
        ),
        (0, 5000)
    );
    assert_eq!(reward(&mut host, 1, "lost", "captures", winner.clone()), (0, 0));
    assert_eq!(reward(&mut host, 2, "won", "captures", winner.clone()), (0, 0));
    assert_eq!(
        reward(
            &mut host,
            1,
            "won",
            "captures",
            with(&winner, [("online", Value::Bool(false))])
        ),
        (0, 0)
    );

    // KOP-340 (Q-787): a cleared temple war gives its item to a character online, alive and in zone 550.
    let temple = |host: &mut ScriptHost, war_id: i64, outcome: &str, character: Value| {
        let result = call(
            host,
            "war_reward",
            &[
                war(war_id, "closing"),
                character,
                Value::enum_name(outcome),
                Value::Nil,
                Value::Nil,
            ],
        );
        (
            field(&result, "points"),
            field(&result, "money"),
            temple_items(&result),
        )
    };
    let inside = with(
        &player(1, 60, 550),
        [("online", Value::Bool(true)), ("hp", int(100))],
    );
    assert_eq!(
        temple(&mut host, 5, "cleared", inside.clone()),
        (0, 0, vec![(379_155_000, 1)])
    );
    assert_eq!(
        temple(&mut host, 6, "cleared", inside.clone()),
        (0, 0, vec![(379_156_000, 1)])
    );
    assert_eq!(temple(&mut host, 5, "lost", inside.clone()), (0, 0, vec![]));
    assert_eq!(
        temple(&mut host, 5, "cleared", with(&inside, [("hp", int(0))])),
        (0, 0, vec![])
    );
    assert_eq!(
        temple(&mut host, 6, "cleared", with(&inside, [("zone", int(210))])),
        (0, 0, vec![])
    );
    assert_eq!(
        temple(
            &mut host,
            6,
            "cleared",
            with(&inside, [("online", Value::Bool(false))])
        ),
        (0, 0, vec![])
    );
}

/// Completes a fixture to its registered input type: a missing required field takes a neutral value (zero
/// clamped into range, empty, false, the first name), names given as text become enum names, and integers
/// given for reals become reals. A fixture names only what its test depends on.
fn complete(ty: &ValueType, value: Value) -> Value {
    let fields_of = |fields: &[(String, ValueType)], given: Vec<(String, Value)>| {
        let mut out: Vec<(String, Value)> = given
            .into_iter()
            .map(
                |(name, value)| match fields.iter().find(|(field, _)| *field == name) {
                    Some((_, ty)) => (name, complete(ty, value)),
                    None => (name, value),
                },
            )
            .collect();
        for (name, ty) in fields {
            if !ty.accepts_nil() && !out.iter().any(|(present, _)| present == name) {
                out.push((name.clone(), complete(ty, Value::Nil)));
            }
        }
        out
    };
    match (ty, value) {
        (ValueType::Optional(_), Value::Nil) => Value::Nil,
        (ValueType::Optional(inner), value) => complete(inner, value),
        (ValueType::Enum(_), Value::Str(name)) => Value::enum_name(&name.to_string()),
        (ValueType::Real { .. }, Value::Int(n)) => Value::Real(n as f64),
        (ValueType::View(fields) | ValueType::OpenView(fields), Value::View(view)) => {
            Value::View(View::new(fields_of(
                fields,
                view.fields().map(|(k, v)| (k.to_owned(), v.clone())).collect(),
            )))
        }
        (ValueType::NamedMap { fields, .. }, Value::Map(entries)) => {
            Value::View(View::new(fields_of(fields, entries.into_iter().collect())))
        }
        (ValueType::Record(fields), Value::View(view)) => Value::Record(
            fields_of(
                fields,
                view.fields().map(|(k, v)| (k.to_owned(), v.clone())).collect(),
            )
            .into_iter()
            .collect(),
        ),
        (ValueType::Record(fields), Value::Record(given)) => Value::Record(
            fields_of(fields, given.into_iter().collect())
                .into_iter()
                .collect(),
        ),
        (ValueType::List { item, .. }, Value::List(items)) => {
            Value::List(items.into_iter().map(|value| complete(item, value)).collect())
        }
        (ty, Value::Nil) => match ty {
            ValueType::Int { min, max } => Value::Int(0.clamp(*min, *max)),
            ValueType::Real { min, max } => Value::Real(0f64.clamp(*min, *max)),
            ValueType::Bool => Value::Bool(false),
            ValueType::String { .. } => Value::str(""),
            ValueType::DecimalId { min, .. } => Value::str(min),
            ValueType::Enum(names) => Value::enum_name(&names[0]),
            ValueType::Map { .. } | ValueType::KeyedMap { .. } => Value::Map(Default::default()),
            ValueType::List { .. } => Value::List(Vec::new()),
            ValueType::NamedMap { .. } => Value::View(View::new(Vec::<(String, Value)>::new())),
            ValueType::View(fields) | ValueType::OpenView(fields) => {
                Value::View(View::new(fields_of(fields, Vec::new())))
            }
            ValueType::Record(fields) => Value::Record(fields_of(fields, Vec::new()).into_iter().collect()),
            _ => Value::Nil,
        },
        (_, value) => value,
    }
}

fn call(host: &mut ScriptHost, name: &str, args: &[Value]) -> Value {
    let inputs: Vec<ValueType> = host
        .signatures()
        .find(|signature| signature.name == name)
        .unwrap()
        .inputs
        .iter()
        .map(|(_, ty)| ty.clone())
        .collect();
    let args: Vec<Value> = args
        .iter()
        .zip(&inputs)
        .map(|(value, ty)| complete(ty, value.clone()))
        .collect();
    let args = args.as_slice();
    let result = host.call(name, args).unwrap();
    assert_eq!(host.consecutive_failures(name), 0, "{name} failed for {args:?}");
    assert_ne!(result, Value::Nil, "{name} returned fallback");
    result
}

fn field(result: &Value, field: &str) -> i64 {
    let value = result.field(field).unwrap();
    if let Some(integer) = value.as_int() {
        return integer;
    }
    let real = value.as_real().unwrap();
    assert_eq!(real.fract(), 0.0);
    real as i64
}

/// The view with `fields` added or replaced.
fn complete_view(base: Value, fields: impl IntoIterator<Item = (&'static str, Value)>) -> Value {
    let Value::View(base) = base else {
        panic!("not a view")
    };
    let fields: Vec<_> = fields.into_iter().collect();
    let mut out: Vec<(String, Value)> = base
        .fields()
        .filter(|(name, _)| !fields.iter().any(|(replaced, _)| replaced == name))
        .map(|(name, value)| (name.to_owned(), value.clone()))
        .collect();
    out.extend(fields.into_iter().map(|(name, value)| (name.to_owned(), value)));
    Value::View(View::new(out))
}

fn temple_items(result: &Value) -> Vec<(i64, i64)> {
    let Some(Value::List(items)) = result.field("items") else {
        panic!("war_reward items is not a list")
    };
    items
        .iter()
        .map(|item| (field(item, "item"), field(item, "count")))
        .collect()
}

#[test]
fn map_voter_and_ruler_command_costs() {
    let mut host = host();
    // KOP-235: places 1 to 10 vote; nil and later places are refused.
    let voter = |host: &mut ScriptHost, place: Value| {
        call(host, "map_voter", &[view([("level", int(60))]), place]) == Value::Bool(true)
    };
    assert!(voter(&mut host, int(1)));
    assert!(voter(&mut host, int(10)));
    assert!(!voter(&mut host, int(11)));
    assert!(!voter(&mut host, Value::Nil));

    // KOP-235 (51s §4.4): coin rate × 50,000,000; experience 300M, 900M, 1.5G; weather 100,000; prize and order free.
    let cost = |host: &mut ScriptHost, command: &str, rate: Value, amount: Value| {
        call(
            host,
            "ruler_command_cost",
            &[Value::enum_name(command), rate, amount],
        )
        .as_int()
        .unwrap()
    };
    assert_eq!(cost(&mut host, "coin_event", int(3), Value::Nil), 150_000_000);
    assert_eq!(cost(&mut host, "exp_event", int(10), Value::Nil), 300_000_000);
    assert_eq!(cost(&mut host, "exp_event", int(30), Value::Nil), 900_000_000);
    assert_eq!(cost(&mut host, "exp_event", int(50), Value::Nil), 1_500_000_000);
    assert_eq!(cost(&mut host, "weather", Value::Nil, Value::Nil), 100_000);
    assert_eq!(cost(&mut host, "prize", Value::Nil, int(5_000_000)), 0);
    assert_eq!(cost(&mut host, "royal_order", Value::Nil, Value::Nil), 0);
}

/// KOP-069 (WAR-120, WLD-110; Q-1604): `strike_allowed` is the 51k §4.5 tile test; Hostile (WAR-006) is the engine's.
#[test]
fn kop_069_strike_allowed_tile_test_q_1604() {
    let mut host = host();
    let at = |nation: i64, areas: &[i64]| {
        let base = player(nation, 60, 21);
        if areas.is_empty() {
            base
        } else {
            with(
                &base,
                [(
                    "areas",
                    Value::List(areas.iter().map(|&code| int(code)).collect()),
                )],
            )
        }
    };
    let mut allowed = |attacker: &Value, target: &Value, skill: bool| {
        call(
            &mut host,
            "strike_allowed",
            &[attacker.clone(), target.clone(), Value::Bool(skill)],
        )
        .as_bool()
        .unwrap()
    };
    // No areas (nil) and unrelated codes allow.
    assert!(allowed(&at(1, &[]), &at(2, &[]), false));
    assert!(allowed(&at(1, &[7]), &at(2, &[9033]), true));
    // 9030 on either side.
    assert!(!allowed(&at(1, &[9030]), &at(2, &[]), false));
    assert!(!allowed(&at(1, &[]), &at(2, &[9030]), false));
    // 9031 / 9032 protect a target of nation 1 / 2 only.
    assert!(!allowed(&at(2, &[]), &at(1, &[9031]), false));
    assert!(allowed(&at(1, &[]), &at(2, &[9031]), false));
    assert!(!allowed(&at(1, &[]), &at(2, &[9032]), false));
    assert!(allowed(&at(2, &[]), &at(1, &[9032]), false));
    // 9112 / 9111 stop an attacker of nation 1 / 2 standing on them.
    assert!(!allowed(&at(1, &[9112]), &at(2, &[]), false));
    assert!(allowed(&at(2, &[9112]), &at(1, &[]), false));
    assert!(!allowed(&at(2, &[9111]), &at(1, &[]), false));
    assert!(allowed(&at(1, &[9111]), &at(2, &[]), false));
    // 9202 / 9102 under the attacker protect a target of nation 1 / 2.
    assert!(!allowed(&at(2, &[9202]), &at(1, &[]), false));
    assert!(allowed(&at(1, &[9202]), &at(2, &[]), false));
    assert!(!allowed(&at(1, &[9102]), &at(2, &[]), false));
    assert!(allowed(&at(2, &[9102]), &at(1, &[]), false));
    // 9034 under the target refuses harmful skills only.
    assert!(!allowed(&at(1, &[]), &at(2, &[9034]), true));
    assert!(allowed(&at(1, &[]), &at(2, &[9034]), false));
}
