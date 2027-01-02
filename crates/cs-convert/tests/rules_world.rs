//! T-KOP-06 and KOP-060–069 against the pinned Luau sandbox.

use std::{collections::BTreeMap, sync::Arc};

use cs_script::{
    DefaultRule, HostOptions, MAX_SAFE_INTEGER, Rng, RuleSignature, ScriptHost, ScriptTable, TableSource,
    Value, ValueType, View,
};

#[allow(dead_code)]
#[path = "../src/profile/rules.rs"]
mod rules;

#[path = "common/kop_constants.rs"]
mod kop_constants;

#[path = "common/compiled.rs"]
mod compiled;

/// Fixture rows by id; `host` compiles them through the real table writer (`compiled::by_id`).
#[derive(Debug)]
struct Rows(Vec<(i64, Value)>);

#[derive(Debug)]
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

fn numbers<const N: usize>(fields: [(&str, i64); N]) -> Value {
    Value::map(fields.map(|(key, value)| (key, Value::Int(value))))
}

fn entity(fields: impl IntoIterator<Item = (&'static str, Value)>) -> Value {
    Value::View(View::new(fields))
}

fn tables(frontier: i64) -> Tables {
    let coefficients = [101, 102, 103, 104, 106].map(|class| {
        let magic = class >= 103;
        (
            class,
            Value::record([
                ("sword", Value::Real(0.125)),
                ("short_sword", Value::Real(0.125)),
                ("bow", Value::Real(0.125)),
                ("hp", Value::Real(0.125)),
                ("mp", Value::Real(if magic { 0.125 } else { 0.0 })),
                ("sp", Value::Real(if magic { 0.0 } else { 0.25 })),
                ("ac", Value::Int(2)),
                ("hitrate", Value::Real(0.01)),
                ("evasionrate", Value::Real(0.02)),
            ]),
        )
    });
    Tables(
        [
            ("ko/coefficient", Rows(coefficients.into())),
            (
                "equipment_slots",
                Rows(vec![
                    (5, Value::record([("key", Value::str("right_hand"))])),
                    (7, Value::record([("key", Value::str("left_hand"))])),
                ]),
            ),
            (
                "ko/item_combat",
                Rows(vec![
                    (
                        1,
                        numbers([
                            ("kind", 20),
                            ("damage", 10),
                            ("delay", 150),
                            ("range", 25),
                            ("ac", 10),
                            ("max_hp_b", 7),
                            ("max_mp_b", 9),
                            ("hit_rate", 20),
                            ("evasion_rate", 10),
                            ("fire_damage", 4),
                            ("ice_damage", 5),
                            ("sword_ac", 11),
                        ]),
                    ),
                    (
                        2,
                        numbers([
                            ("kind", 70),
                            ("damage", 20),
                            ("delay", 200),
                            ("range", 300),
                            ("slot", 4),
                        ]),
                    ),
                    (3, numbers([("kind", 10), ("damage", 8)])),
                    (4, numbers([("kind", 80), ("damage", 20)])),
                    (5, numbers([("kind", 20), ("delay", 32_000), ("range", 0)])),
                    // KOP-062 step 8 (Q-1561): base 9000 with variants 1 (95 %), 2 (0 %) and 4 (90 %); 3 has none.
                    (9001, numbers([("kind", 20), ("delay", 114)])),
                    (9002, numbers([("kind", 20), ("delay", 114)])),
                    (9003, numbers([("kind", 20), ("delay", 114)])),
                    (9004, numbers([("kind", 20), ("delay", 114)])),
                    (9005, numbers([("kind", 20), ("delay", 0)])),
                ]),
            ),
            (
                "items",
                Rows(vec![(
                    9000,
                    Value::record([
                        ("attack_interval", Value::Real(1.14)),
                        ("variant_set", Value::Int(7)),
                    ]),
                )]),
            ),
            (
                "item_variants",
                Rows(
                    [(1, 95), (2, 0), (4, 90), (5, 0)]
                        .map(|(variant, percent)| (7000 + variant, numbers([("interval_percent", percent)])))
                        .into(),
                ),
            ),
            (
                "ko/server_zone",
                Rows(
                    [
                        1, 2, 3, 11, 12, 30, 31, 32, 33, 40, 45, 48, 53, 54, 55, 60, 69, 71, 101, 102, 111,
                        201, 210,
                    ]
                    .into_iter()
                    .map(|zone| (zone, numbers([("server_zone", zone)])))
                    .chain([
                        (710, numbers([("server_zone", 71)])),
                        (2010, numbers([("server_zone", 201)])),
                    ])
                    .collect(),
                ),
            ),
            (
                "ko/frontier",
                Rows([(frontier, numbers([("zone", frontier)]))].into()),
            ),
            (
                "ko/skill_home",
                Rows(vec![
                    (1, numbers([("free_x", 55), ("free_z", 66)])),
                    (2, numbers([("battle_x", 33), ("battle_z", 44)])),
                ]),
            ),
            (
                "levels",
                Rows(
                    (1..=10)
                        .map(|level| (level, numbers([("experience", level * 1000)])))
                        .collect(),
                ),
            ),
        ]
        .map(|(name, rows)| (name.to_owned(), compiled::by_id(name, rows.0)))
        .into(),
    )
}

fn signature(name: &str) -> RuleSignature {
    if name == "derive_stats" {
        return cs_script::profile::signature(cs_profile::rules::engine_rule(name).unwrap()).unwrap();
    }
    let view = || ValueType::OpenView(vec![]);
    let int = || ValueType::int_range(0, i64::from(u32::MAX));
    let wide = || ValueType::int_range(0, MAX_SAFE_INTEGER);
    let character_id = || ValueType::DecimalId {
        min: "0".into(),
        max: u64::MAX.to_string(),
    };
    let skill_points = || ValueType::int_range(0, i64::from(u16::MAX));
    let en = |names: &[&str]| ValueType::Enum(names.iter().map(|name| (*name).to_owned()).collect());
    let grade = || en(&["miss", "normal", "success", "critical"]);
    let action = |fields: &[(&str, ValueType)]| ValueType::record(fields);
    let kind = || en(&["strike", "ranged", "special"]);
    let real = |max| ValueType::Real { min: 0.0, max };
    let damage = || ValueType::int_range(0, 1_000_000_000);
    let (inputs, outputs) = match name {
        "hit_chance" => (
            vec![
                ("attacker", view()),
                ("target", view()),
                ("action", action(&[("kind", kind()), ("action", int())])),
                ("rng", ValueType::Rng),
            ],
            vec![("grade", grade())],
        ),
        "damage" => (
            vec![
                ("attacker", view()),
                ("target", view()),
                (
                    "action",
                    action(&[("kind", kind()), ("grade", grade()), ("action", skill_points())]),
                ),
                ("rng", ValueType::Rng),
            ],
            vec![
                ("hp", damage()),
                ("mp", damage()),
                ("attacker_hp", damage()),
                ("attacker_mp", damage()),
                ("stun", real(60.0)),
                ("attacker_hp_loss", ValueType::optional(damage())),
                ("defence_wear_amount", ValueType::optional(damage())),
            ],
        ),
        "regen" => (
            vec![
                ("entity", view()),
                (
                    "context",
                    action(&[
                        ("posture", en(&["standing", "moving", "sitting"])),
                        ("in_combat", ValueType::Bool),
                    ]),
                ),
            ],
            vec![("hp", int()), ("mp", int())],
        ),
        "experience" => (
            vec![
                ("victim", view()),
                ("total_damage", wide()),
                (
                    "damage_list",
                    ValueType::list(ValueType::record(&[
                        ("id", character_id()),
                        ("player", ValueType::optional(view())),
                        ("damage", wide()),
                        ("distance", ValueType::optional(real(f64::MAX))),
                        ("party", ValueType::optional(int())),
                    ])),
                ),
                (
                    "parties",
                    ValueType::list(ValueType::record(&[
                        ("id", int()),
                        ("members", ValueType::list(view())),
                    ])),
                ),
            ],
            vec![(
                "awards",
                ValueType::list(ValueType::record(&[
                    ("player", character_id()),
                    ("amount", wide()),
                    ("bonus", ValueType::optional(skill_points())),
                ])),
            )],
        ),
        "level_rewards" => (
            vec![("character", view()), ("new_level", skill_points())],
            vec![("stat_points", skill_points()), ("skill_points", skill_points())],
        ),
        "death_penalty" => (
            vec![
                ("victim", view()),
                ("killer", ValueType::optional(view())),
                ("cause", en(&["strike", "skill", "other"])),
            ],
            vec![("amount", wide())],
        ),
        "respawn_redirect" => (
            vec![("character", view())],
            vec![("zone", ValueType::optional(int()))],
        ),
        "respawn_vitals" => (
            vec![("character", view())],
            vec![
                ("hp", int()),
                ("mp", int()),
                ("protect_seconds", ValueType::optional(real(60.0))),
            ],
        ),
        "retarget" => (
            vec![
                ("npc", view()),
                ("current_target", view()),
                ("attacker", view()),
                ("rng", ValueType::Rng),
            ],
            vec![("kind", en(&["keep", "switch"]))],
        ),
        "npc_action" => (
            vec![("npc", view()), ("target", view()), ("rng", ValueType::Rng)],
            vec![(
                "result",
                ValueType::record(&[
                    ("kind", en(&["strike", "special", "skill"])),
                    ("action", ValueType::optional(skill_points())),
                    ("skill", ValueType::optional(int())),
                    ("area", ValueType::optional(ValueType::Bool)),
                    ("extra_delay", ValueType::optional(real(10.0))),
                ]),
            )],
        ),
        "npc_heal" => (vec![("healer", view()), ("target", view())], vec![("hp", int())]),
        "attack_result" => (
            vec![
                ("attacker", view()),
                ("target", view()),
                (
                    "action",
                    action(&[
                        ("kind", en(&["strike", "ranged", "special", "skill"])),
                        ("action", int()),
                    ]),
                ),
                ("grade", grade()),
                ("hp_lost", int()),
            ],
            vec![("result", en(&["miss", "hit", "critical", "block"]))],
        ),
        "experience_gain" => (
            vec![
                ("character", view()),
                ("amount", ValueType::int_range(1, MAX_SAFE_INTEGER)),
            ],
            vec![("amount", wide())],
        ),
        "npc_strike_allowed" => (
            vec![("player", view()), ("npc", view())],
            vec![("allowed", ValueType::Bool)],
        ),
        "warp_allowed" => (
            vec![("character", view()), ("warp", view())],
            vec![
                ("kind", en(&["ok", "not_allowed", "level", "points"])),
                (
                    "args",
                    ValueType::optional(ValueType::list(ValueType::String { max_len: 64 })),
                ),
            ],
        ),
        _ => unreachable!(),
    };
    RuleSignature {
        name: name.into(),
        inputs: inputs.into_iter().map(|(name, ty)| (name.into(), ty)).collect(),
        outputs: outputs.into_iter().map(|(name, ty)| (name.into(), ty)).collect(),
        client_side: false,
        default: DefaultRule::constant(Value::Nil),
    }
}

fn host() -> ScriptHost {
    host_with_frontier(71)
}

fn host_with_frontier(frontier: i64) -> ScriptHost {
    host_with_wars(frontier, "{}", &[])
}

fn host_with_wars(frontier: i64, wars: &str, extra_rules: &[&str]) -> ScriptHost {
    host_with_tables(tables(frontier), wars, extra_rules)
}

fn host_with_tables(tables: Tables, wars: &str, extra_rules: &[&str]) -> ScriptHost {
    host_replacing(tables, wars, extra_rules, &[])
}

/// The world rules with each `(from, to)` of `replacements` replaced in their text, as a switch's value.
fn host_replacing(
    tables: Tables,
    wars: &str,
    extra_rules: &[&str],
    replacements: &[(&str, &str)],
) -> ScriptHost {
    assert!(
        rules::ITEM_RULES
            .iter()
            .all(|item| rules::RULES.iter().all(|rule| item.name != rule.name))
    );
    assert!(
        rules::RULES
            .iter()
            .find(|rule| rule.name == "derive_stats")
            .unwrap()
            .registered()
    );
    let rules: Vec<_> = rules::RULES
        .iter()
        .chain(
            rules::SKILL_RULES
                .iter()
                .filter(|rule| extra_rules.contains(&rule.name)),
        )
        .collect();
    let sources: Vec<_> = rules
        .iter()
        .map(|rule| {
            let mut source = format!("local wars = {wars}\n{}", rule.render());
            for &(from, to) in replacements {
                source = source.replace(from, to);
            }
            source
        })
        .collect();
    let chunks: Vec<_> = rules
        .iter()
        .zip(&sources)
        .map(|(rule, source)| (rule.path, source.as_str()))
        .collect();
    let signatures = rules
        .iter()
        .map(|rule| {
            if extra_rules.contains(&rule.name) {
                cs_script::profile::signature(cs_profile::rules::engine_rule(rule.name).unwrap()).unwrap()
            } else {
                signature(rule.name)
            }
        })
        .collect();
    ScriptHost::load(
        &chunks,
        signatures,
        HostOptions::default().with_tables(Arc::new(tables)),
    )
    .unwrap()
}

fn call(host: &mut ScriptHost, name: &str, args: &[Value]) -> Value {
    let result = host.call(name, args).unwrap();
    assert_eq!(host.consecutive_failures(name), 0, "{name} failed for {args:?}");
    result
}

fn field(result: &Value, name: &str) -> i64 {
    result.field(name).unwrap().as_int().unwrap()
}

fn rng(seed: u64) -> Value {
    Value::Rng(Rng::seeded(seed))
}

fn item(id: i64, durability: i64) -> Value {
    entity([("id", Value::Int(id)), ("durability", Value::Int(durability))])
}

fn derive(host: &mut ScriptHost, class: i64, level: i64, zone: i64, stats: Value, equipment: Value) -> Value {
    call(
        host,
        "derive_stats",
        &[Value::record([
            ("race", Value::Int(1)),
            ("class", Value::Int(class)),
            ("level", Value::Int(level)),
            ("stats", stats),
            ("equipment", equipment),
            ("zone", Value::Int(zone)),
        ])],
    )
}

fn whole_stat(values: &Value, name: &str) -> i64 {
    // WLD-111 exposes derived values as reals even for whole-number formulas.
    let value = values.field(name).unwrap().as_real().unwrap();
    assert_eq!(value.fract(), 0.0, "{name}");
    value as i64
}

#[test]
fn derived_stats() {
    let mut host = host();
    let stats = numbers([("str", 60), ("sta", 40), ("dex", 50), ("int", 50), ("cha", 50)]);
    // T=40: at L10 HP = 500+40+8, at L20 HP = 2000+80+8 (no + 20, Q-1004).
    // SP = 1000+40+8 or 4000+80+8. I+30=80: MP = 1000+160+16+20 or 4000+320+16+20.
    for (level, hp, sp, mp, sword, dex_sword) in [
        (10, 548, 1048, 1196, 758, 632),
        (20, 2088, 4088, 4356, 1508, 1257),
    ] {
        for class in [101, 102, 103, 104] {
            for armed in [false, true] {
                let equipment = Value::map(armed.then_some(("right_hand", item(1, 100))));
                let result = derive(&mut host, class, level, 1, stats.clone(), equipment);
                let values = result.field("values").unwrap();
                assert_eq!(field(&result, "hp_max"), hp + if armed { 7 } else { 0 });
                assert_eq!(
                    field(&result, "mp_max"),
                    if class < 103 { sp } else { mp } + if armed { 9 } else { 0 }
                );
                // Bare: int(.005*3*100 + 3)=4, or 3 with W=0 for the rogue.
                // Sword: int(5+.125*10*L*60+3), or int(4.5+.125*10*L*50+3).
                let attack = match (armed, class == 102) {
                    (true, true) => dex_sword,
                    (true, false) => sword,
                    (false, true) => 3,
                    (false, false) => 4,
                };
                assert_eq!(whole_stat(&values, "attack"), attack);
                // Sword adds 10 AC, 8 effective PvP AC and 20/10 points to the HR/EV totals.
                assert_eq!(
                    whole_stat(&values, "defence"),
                    2 * (level + if armed { 10 } else { 0 })
                );
                assert_eq!(
                    whole_stat(&values, "pvp_defence"),
                    2 * (level + if armed { 8 } else { 0 })
                );
                assert_eq!(whole_stat(&values, "elem_r_kind"), if armed { 2 } else { 0 });
                assert_eq!(whole_stat(&values, "elem_r_amount"), if armed { 5 } else { 0 });
                assert_eq!(whole_stat(&values, "def_sword"), if armed { 11 } else { 0 });
                assert_eq!(
                    result.field("attack_interval").unwrap().as_real(),
                    Some(if armed { 1.5 } else { 1.0 })
                );
                assert_eq!(
                    result.field("attack_reach").unwrap().as_real(),
                    Some(if armed { 2.5 } else { 0.0 })
                );
                // KOP-062 step 9: 15 m with a right-hand item row.
                assert_eq!(
                    result.field("attack_centre_limit").unwrap().as_real(),
                    Some(if armed { 15.0 } else { 0.0 })
                );
            }
        }
    }

    // Left bow B=20, D=50: int(9 + .125*20*10*50 + 3) = 1262.
    let bow = derive(
        &mut host,
        101,
        10,
        1,
        stats.clone(),
        Value::map([("left_hand", item(2, 99))]),
    );
    assert_eq!(whole_stat(&bow.field("values").unwrap(), "attack"), 1262);
    assert_eq!(bow.field("attack_reach").unwrap().as_real(), Some(30.0));
    // A bow held left has no right-hand row, so no centre limit.
    assert_eq!(bow.field("attack_centre_limit").unwrap().as_real(), Some(0.0));
    // Right dagger plus left bow replaces bow mode: W=8+20, int(12.6+1750+3)=1765.
    let dex = derive(
        &mut host,
        102,
        10,
        1,
        stats,
        Value::map([("right_hand", item(3, 99)), ("left_hand", item(2, 99))]),
    );
    assert_eq!(whole_stat(&dex.field("values").unwrap(), "attack"), 1765);

    let slow = derive(
        &mut host,
        101,
        10,
        1,
        numbers([("sta", 40)]),
        Value::map([("right_hand", item(5, 99)), ("left_hand", item(2, 99))]),
    );
    assert_eq!(slow.field("attack_reach").unwrap().as_real(), Some(0.0));
    // KOP-062 step 8: the stock base interval of 320 seconds stands (WLD-111 allows up to 600 s).
    assert_eq!(slow.field("attack_interval").unwrap().as_real(), Some(320.0));
    assert_eq!(slow.field("attack_centre_limit").unwrap().as_real(), Some(15.0));

    // Broken sword: IH=max(3,10/10)=3, AC=0. S=160, so 3+600+3+10=616.
    // T=106 gives +6 defence, +2 PvP defence; I=110 gives +5 to each resistance.
    // Snow zone fixes HP at 100, and SP = int(2650+106+21.2)+9 = 2786.
    let broken = derive(
        &mut host,
        101,
        10,
        111,
        numbers([("str", 160), ("sta", 106), ("int", 110)]),
        Value::map([("right_hand", item(1, 0))]),
    );
    let values = broken.field("values").unwrap();
    assert_eq!(whole_stat(&values, "attack"), 616);
    assert_eq!(whole_stat(&values, "defence"), 26);
    assert_eq!(whole_stat(&values, "pvp_defence"), 22);
    assert_eq!(whole_stat(&values, "res_fire"), 5);
    assert_eq!(whole_stat(&values, "elem_r_kind"), 0);
    assert_eq!(field(&broken, "hp_max"), 100);
    assert_eq!(field(&broken, "mp_max"), 2786);
}

fn fighter(kind: &str, stats: Value, extra: impl IntoIterator<Item = (&'static str, Value)>) -> Value {
    entity(
        [
            ("kind", Value::str(kind)),
            ("level", Value::Int(60)),
            ("hp", Value::Int(10)),
            ("nation", Value::Int(if kind == "player" { 1 } else { 0 })),
            (
                "stats",
                if kind == "player" {
                    stats.clone()
                } else {
                    numbers([])
                },
            ),
            ("template", if kind == "player" { Value::Nil } else { stats }),
            ("zone", Value::Int(1)),
        ]
        .into_iter()
        .chain(extra),
    )
}

#[test]
fn hit_rate_bounds() {
    let mut host = host();
    let rows = [
        (5.0, [3500, 7500, 9800]),
        (3.0, [2500, 6000, 9600]),
        (2.0, [2000, 5000, 9400]),
        (1.25, [1500, 4000, 9200]),
        (0.8, [1000, 3000, 9000]),
        (0.5, [800, 2500, 8000]),
        (0.33, [600, 2000, 7000]),
        (0.2, [400, 1500, 6000]),
        (0.0, [200, 1000, 5000]),
    ];
    let action = Value::record([("kind", Value::enum_name("strike")), ("action", Value::Int(0))]);
    let boundary_seeds = rows.iter().flat_map(|(_, cuts)| cuts).flat_map(|&cut| {
        [cut, cut + 1].map(|roll| {
            (0..)
                .find(|&seed| Rng::seeded(seed).int_in(1, 10000) == Some(roll))
                .unwrap()
        })
    });
    for seed in (0..128).chain(boundary_seeds) {
        let roll = Rng::seeded(seed).int_in(1, 10000).unwrap();
        for (index, (bound, _)) in rows.iter().enumerate() {
            for offset in [-0.00001, 0.0, 0.00001] {
                let rate = bound + offset;
                let cuts = rows[(index + usize::from(offset < 0.0)).min(8)].1;
                let grade =
                    ["critical", "success", "normal", "miss"][cuts.iter().filter(|cut| roll > **cut).count()];
                let attacker = fighter("player", Value::map([("accuracy", Value::Real(rate))]), []);
                let target = fighter("monster", numbers([("evasion", 1)]), []);
                assert_eq!(
                    call(
                        &mut host,
                        "hit_chance",
                        &[attacker, target, action.clone(), rng(seed)]
                    )
                    .as_str(),
                    Some(grade)
                );
            }
        }
        for evasion in [0, -1] {
            let attacker = fighter("npc", numbers([("accuracy", 0)]), []);
            let target = fighter("player", numbers([("evasion", evasion)]), []);
            let grade = ["critical", "success", "normal", "miss"]
                [rows[0].1.iter().filter(|cut| roll > **cut).count()];
            assert_eq!(
                call(
                    &mut host,
                    "hit_chance",
                    &[attacker, target, action.clone(), rng(seed)]
                )
                .as_str(),
                Some(grade)
            );
        }
    }
}

fn strike(
    host: &mut ScriptHost,
    attacker: &Value,
    target: &Value,
    grade: &str,
    kind: &str,
    seed: u64,
) -> Value {
    call(
        host,
        "damage",
        &[
            attacker.clone(),
            target.clone(),
            Value::record([
                ("kind", Value::enum_name(kind)),
                ("grade", Value::enum_name(grade)),
                ("action", Value::Int(0)),
            ]),
            rng(seed),
        ],
    )
}

#[test]
fn damage_pairings() {
    let mut host = host();
    let seed = 0;
    let roll = |end| Rng::seeded(seed).int_in(0, end).unwrap();
    let monster = fighter(
        "monster",
        numbers([
            ("attack", 120),
            ("defence", 60),
            ("res_fire", 300),
            ("res_cold", 300),
            ("res_lightning", -100),
        ]),
        [],
    );
    let player = fighter("player", numbers([("defence", 0)]), []);
    // NPC base 100. NPC PvE truncates each term individually.
    let hit = 85 + roll(100) * 3 / 10;
    for kind in ["strike", "ranged", "special"] {
        for (grade, expected) in [
            ("normal", hit),
            ("success", hit),
            ("critical", hit * 3 / 2),
            ("miss", 0),
        ] {
            assert_eq!(
                field(&strike(&mut host, &monster, &player, grade, kind, seed), "hp"),
                expected
            );
        }
    }
    let seed = (0..)
        .find(|&seed| Rng::seeded(seed).int_in(0, 90) == Some(3))
        .unwrap();
    let attacker = fighter("npc", numbers([("attack", 108)]), []);
    let master = fighter(
        "player",
        numbers([("defence", 0)]),
        [
            ("class", Value::Int(106)),
            ("level", Value::Int(70)),
            ("skill_pages", numbers([("8", 10)])),
        ],
    );
    for (grade, hp, wear) in [("normal", 64, 76), ("critical", 96, 114)] {
        let result = strike(&mut host, &attacker, &master, grade, "strike", seed);
        assert_eq!(field(&result, "hp"), hp);
        assert_eq!(field(&result, "defence_wear_amount"), wear);
    }
    let seed = 0;
    let weak = fighter("npc", numbers([("attack", 0), ("defence", 120)]), []);
    assert_eq!(
        field(
            &strike(&mut host, &weak, &player, "critical", "strike", seed),
            "hp"
        ),
        0
    );
    let negative_defence = fighter("player", numbers([("defence", -240)]), []);
    assert_eq!(
        field(
            &strike(&mut host, &monster, &negative_defence, "normal", "strike", seed),
            "hp"
        ),
        312
    );
    // NPC on NPC ignores defence for criticals and deals zero on a miss.
    for (grade, expected) in [
        ("critical", 84 + roll(72)),
        ("normal", 42 + roll(36)),
        ("miss", 0),
    ] {
        assert_eq!(
            field(
                &strike(&mut host, &monster, &monster, grade, "strike", seed),
                "hp"
            ),
            expected
        );
    }
    assert_eq!(
        field(
            &strike(&mut host, &monster, &weak, "normal", "strike", seed),
            "hp"
        ),
        0
    );

    let elemental = |right, left| {
        fighter(
            "player",
            numbers([
                ("attack", 150),
                ("elem_r_kind", right),
                ("elem_r_amount", 40),
                ("elem_l_kind", left),
                ("elem_l_amount", 20),
            ]),
            [],
        )
    };
    // Player base 100. Fire loses 20 on the right, cold adds 0 on the left; crits have no multiplier.
    let result = strike(&mut host, &elemental(1, 2), &monster, "critical", "strike", seed);
    assert_eq!(field(&result, "hp"), hit - 20);
    assert_eq!(
        field(
            &strike(&mut host, &elemental(3, 5), &monster, "miss", "strike", seed),
            "hp"
        ),
        60
    );
    // Lightning adds 60 without stun; HP drain uses the final hit and kind 5.
    let result = strike(&mut host, &elemental(3, 5), &monster, "normal", "strike", seed);
    assert_eq!(field(&result, "hp"), hit + 60);
    assert_eq!(field(&result, "attacker_hp"), (hit + 60) * 5 / 100);
    assert_eq!(result.field("stun").unwrap().as_real(), Some(0.0));
    let result = strike(&mut host, &elemental(6, 7), &monster, "normal", "strike", seed);
    assert_eq!(field(&result, "mp"), hit * 40 / 100);
    assert_eq!(field(&result, "attacker_mp"), hit * 7 / 100);
    let result = strike(&mut host, &elemental(8, 3), &monster, "normal", "strike", seed);
    assert_eq!(field(&result, "hp"), hit + 30);
    let tank = fighter("npc", numbers([("defence", 60), ("res_lightning", 1000)]), []);
    let result = strike(&mut host, &elemental(3, 7), &tank, "normal", "strike", seed);
    assert_eq!(field(&result, "hp"), 0);
    assert_eq!(field(&result, "attacker_mp"), 0);
    assert_eq!(result.field("stun").unwrap().as_real(), Some(0.0));

    // PvP miss still adds fire: X=40*230/250=36, then double for L60.
    // Left MP drain receives 20% / 3 of that hit. Sword defence halves it, longbow group 8 is ignored.
    let wizard = fighter(
        "player",
        numbers([
            ("attack", 120),
            ("elem_r_kind", 1),
            ("elem_r_amount", 40),
            ("elem_l_kind", 7),
            ("elem_l_amount", 20),
        ]),
        [(
            "equipment",
            Value::map([("right_hand", item(1, 100)), ("left_hand", item(4, 100))]),
        )],
    );
    let opponent = |nation, hp, protected, mirror| {
        fighter(
            "player",
            numbers([
                ("pvp_defence", 0),
                ("def_sword", 100),
                ("def_bow", 100),
                ("elem_l_kind", 8),
                ("elem_l_amount", mirror),
            ]),
            [
                ("nation", Value::Int(nation)),
                ("hp", Value::Int(hp)),
                ("protected", Value::Bool(protected)),
            ],
        )
    };
    let target = opponent(2, 10, false, 30);
    let elemental_hit = (306 + roll(36) * 3) / 10 * 2;
    let result = strike(&mut host, &wizard, &target, "miss", "strike", seed);
    assert_eq!(field(&result, "hp"), (elemental_hit - elemental_hit / 2) / 3);
    assert_eq!(field(&result, "attacker_mp"), elemental_hit * 20 / 100 / 3);
    assert_eq!(field(&result, "attacker_hp"), 0);
    let result = strike(&mut host, &elemental(5, 6), &target, "normal", "strike", seed);
    // Base=125. Drain and mirror are independent outputs.
    let hit = (10625 + roll(125) * 30) / 100;
    assert_eq!(field(&result, "attacker_hp"), hit * 40 / 100 / 3);
    assert_eq!(field(&result, "attacker_hp_loss"), (hit / 3) * 30 / 100);
    assert_eq!(field(&result, "mp"), 0);
    for target in [opponent(2, 0, false, 0), opponent(2, 10, true, 0)] {
        assert_eq!(
            field(
                &strike(&mut host, &wizard, &target, "normal", "strike", seed),
                "hp"
            ),
            0
        );
    }

    let buffed = fighter(
        "player",
        numbers([("attack", 100)]),
        [(
            "statuses",
            Value::List(vec![Value::record([
                ("status", Value::str("ko_buff_4")),
                ("beneficial", Value::Bool(true)),
                (
                    "mods",
                    Value::List(vec![Value::record([
                        ("value", Value::str("ko_attack_percent")),
                        ("percent", Value::Int(150)),
                    ])]),
                ),
            ])]),
        )],
    );
    assert_eq!(
        field(
            &strike(&mut host, &buffed, &monster, "normal", "strike", seed),
            "hp"
        ),
        85 + roll(100) * 3 / 10
    );
}

#[test]
fn regeneration_and_respawn() {
    let mut host = host();
    let subject = |kind, class, mp, zone, war| {
        entity([
            ("kind", Value::str(kind)),
            ("class", Value::Int(class)),
            ("level", Value::Int(60)),
            ("hp_max", Value::Int(101)),
            ("mp", Value::Int(mp)),
            ("mp_max", Value::Int(1000)),
            ("zone", Value::Int(zone)),
            ("war", war),
        ])
    };
    let regen = |host: &mut ScriptHost, subject, posture| {
        let result = call(
            host,
            "regen",
            &[
                subject,
                Value::record([
                    ("posture", Value::enum_name(posture)),
                    ("in_combat", Value::Bool(false)),
                ]),
            ],
        );
        (field(&result, "hp"), field(&result, "mp"))
    };
    let snow = Value::record([("state", Value::str("open"))]);
    assert_eq!(
        regen(&mut host, subject("npc", 0, 0, 1, Value::Nil), "standing"),
        (5, 0)
    );
    // Standing: int(121*.2)+3=27. Sitting: 60*3+3=183, 5000/89+3=59.
    for class in [110, 210] {
        assert_eq!(
            regen(&mut host, subject("player", class, 299, 1, Value::Nil), "sitting"),
            (183, 70)
        );
        assert_eq!(
            regen(&mut host, subject("player", class, 300, 1, Value::Nil), "moving"),
            (0, 27)
        );
    }
    assert_eq!(
        regen(
            &mut host,
            subject("player", 101, 200, 102, Value::Nil),
            "standing"
        ),
        (0, 27)
    );
    assert_eq!(
        regen(
            &mut host_with_wars(71, r#"{[2]={state="open"}}"#, &[]),
            subject("player", 101, 200, 111, snow),
            "standing"
        ),
        (5, 0)
    );
    let result = call(
        &mut host,
        "respawn_vitals",
        &[subject("player", 101, 200, 1, Value::Nil)],
    );
    assert_eq!(field(&result, "hp"), 101);
    assert_eq!(field(&result, "mp"), 200);
}

#[test]
fn experience_and_rewards() {
    let mut host = host();
    let victim = entity([
        ("level", Value::Int(20)),
        ("template", numbers([("experience", 99)])),
    ]);
    let player = |id, level| entity([("id", Value::Int(id)), ("level", Value::Int(level))]);
    let entry = |id, level, party| {
        Value::record([
            ("id", Value::str(&format!("{id}"))),
            ("player", player(id, level)),
            ("damage", Value::Int(10)),
            ("distance", Value::Real(10.0)),
            ("party", party),
        ])
    };
    let amount = |player, amount| {
        Value::record([
            ("player", Value::str(&format!("{player}"))),
            ("amount", Value::Int(amount)),
        ])
    };
    // Each base share is ceil(99*10/40)=25; the boundaries give 5, 13, 20, 25.
    assert_eq!(
        call(
            &mut host,
            "experience",
            &[
                victim.clone(),
                Value::Int(40),
                Value::List(vec![
                    entry(1, 34, Value::Nil),
                    entry(2, 33, Value::Nil),
                    entry(3, 27, Value::Nil),
                    entry(4, 21, Value::Nil),
                ]),
                Value::List(vec![])
            ]
        ),
        Value::List(vec![amount(1, 5), amount(2, 13), amount(3, 20), amount(4, 25)])
    );
    assert_eq!(
        call(
            &mut host,
            "experience",
            &[
                victim.clone(),
                Value::Int(0),
                Value::List(vec![]),
                Value::List(vec![])
            ]
        ),
        Value::List(vec![])
    );
    for (zone, level, exempt) in [
        (30, 20, true),
        (45, 20, true),
        (48, 20, true),
        (111, 20, true),
        (53, 40, false),
        (53, 41, true),
    ] {
        let result = call(
            &mut host,
            "experience",
            &[
                entity([
                    ("level", Value::Int(20)),
                    ("zone", Value::Int(zone)),
                    ("template", numbers([("experience", 99)])),
                ]),
                Value::Int(10),
                Value::List(vec![Value::record([
                    ("id", Value::str("1")),
                    (
                        "player",
                        entity([
                            ("id", Value::Int(1)),
                            ("level", Value::Int(level)),
                            ("zone", Value::Int(zone)),
                        ]),
                    ),
                    ("damage", Value::Int(10)),
                    ("distance", Value::Real(0.0)),
                ])]),
                Value::List(vec![]),
            ],
        );
        assert_eq!(
            result,
            Value::List(if exempt { vec![] } else { vec![amount(1, 20)] })
        );
    }
    let member = |id, level, distance, alive| {
        entity([
            ("id", Value::str(&format!("{id}"))),
            ("entity", player(id, level)),
            ("level", Value::Int(level)),
            ("online", Value::Bool(true)),
            ("same_zone", Value::Bool(true)),
            ("distance", Value::Real(distance)),
            ("alive", Value::Bool(alive)),
        ])
    };
    // Party damage 20 of 40 -> 50. Three equal levels count, even one dead and one distant.
    // Party pools 50, 60, 75 and 100 times 1.6 / 3, rounding up.
    for (level, expected) in [(19, 27), (18, 32), (15, 40), (12, 54)] {
        let party = Value::record([
            ("id", Value::Int(1)),
            (
                "members",
                Value::List(vec![
                    member(1, level, 50.0, true),
                    member(2, level, 51.0, true),
                    member(3, level, 0.0, false),
                ]),
            ),
        ]);
        let list = Value::List(vec![
            entry(1, level, Value::Int(1)),
            entry(2, level, Value::Int(1)),
        ]);
        assert_eq!(
            call(
                &mut host,
                "experience",
                &[victim.clone(), Value::Int(40), list, Value::List(vec![party])]
            ),
            Value::List(vec![amount(1, expected)])
        );
    }
    for (level, assigned, free, skills, expected) in [
        (9, 300, 0, 0, (3, 0)),
        (10, 300, 0, 1, (3, 2)),
        (60, 475, 2, 102, (0, 0)),
        (61, 477, 4, 103, (5, 2)),
        (61, 477, 5, 104, (0, 0)),
    ] {
        let character = entity([(
            "stats",
            numbers([
                ("str", assigned - 200),
                ("sta", 50),
                ("dex", 50),
                ("int", 50),
                ("cha", 50),
                ("free_stat_points", free),
                ("free_skill_points", skills),
            ]),
        )]);
        let result = call(&mut host, "level_rewards", &[character, Value::Int(level)]);
        assert_eq!(
            (field(&result, "stat_points"), field(&result, "skill_points")),
            expected
        );
    }
}

#[test]
fn death_losses() {
    let mut host = host();
    let victim = |level, zone, war| {
        entity([
            ("level", Value::Int(level)),
            ("zone", Value::Int(zone)),
            ("nation", Value::Int(1)),
            ("war", war),
        ])
    };
    let npc = |kind| fighter("npc", numbers([("type", kind)]), []);
    let player = |nation| fighter("player", numbers([]), [("nation", Value::Int(nation))]);
    let war = Value::record([("id", Value::Int(1)), ("state", Value::str("open"))]);
    // The last row has 10000 XP, so the divisors give 0/50/100/300/500.
    for (level, zone, war, killer, expected) in [
        (5, 1, Value::Nil, npc(1), 0),
        (6, 1, Value::Nil, npc(1), 300),
        (10, 1, Value::Nil, Value::Nil, 0),
        (11, 1, Value::Nil, npc(1), 500),
        (10, 2, Value::Nil, npc(1), 100),
        (10, 1, Value::Nil, npc(11), 100),
        (10, 2, Value::Nil, npc(14), 0),
        (10, 1, Value::Nil, npc(30), 0),
        (10, 101, war, npc(11), 0),
        (10, 101, Value::Nil, npc(11), 0),
        (10, 3, Value::Nil, player(2), 0),
        (10, 71, Value::Nil, player(2), 0),
        (10, 31, Value::Nil, player(1), 300),
        (10, 31, Value::Nil, player(2), 50),
        (10, 210, Value::Nil, player(2), 100),
    ] {
        assert_eq!(
            call(
                &mut host,
                "death_penalty",
                &[victim(level, zone, war), killer, Value::enum_name("strike")]
            )
            .as_int(),
            Some(expected)
        );
    }
    for (level, zone, kind, cause, expected) in [
        (10, 2, 14, "skill", 100),
        (10, 1, 11, "skill", 500),
        (10, 1, 14, "skill", 0),
        (10, 30, 1, "strike", 0),
        (10, 111, 1, "strike", 0),
        (40, 53, 1, "strike", 500),
        (41, 53, 1, "strike", 0),
    ] {
        assert_eq!(
            call(
                &mut host,
                "death_penalty",
                &[
                    victim(level, zone, Value::Nil),
                    npc(kind),
                    Value::enum_name(cause),
                ]
            )
            .as_int(),
            Some(expected)
        );
    }
}

#[test]
fn frontier_rules_follow_the_converted_role() {
    for (frontier, ordinary) in [(710, 2010), (2010, 710)] {
        let mut host = host_with_frontier(frontier);
        let player = |zone, level, points| {
            entity(
                [
                    ("zone", zone),
                    ("level", level),
                    ("points", points),
                    ("nation", 1),
                    ("hp_max", 100),
                    ("mp_max", 50),
                    ("mp", 20),
                ]
                .map(|(name, value)| (name, Value::Int(value))),
            )
        };
        let killer = fighter("player", numbers([]), [("nation", Value::Int(2))]);
        for (zone, protection, loss) in [(frontier, 0.0, 0), (ordinary, 15.0, 100)] {
            let character = player(zone, 30, 0);
            let args = std::slice::from_ref(&character);
            assert_eq!(
                call(&mut host, "respawn_vitals", args)
                    .field("protect_seconds")
                    .unwrap()
                    .as_real(),
                Some(protection),
            );
            assert_eq!(
                call(&mut host, "respawn_redirect", args).as_int(),
                (zone == frontier).then_some(10),
            );
            assert_eq!(
                call(
                    &mut host,
                    "death_penalty",
                    &[character, killer.clone(), Value::enum_name("strike")]
                )
                .as_int(),
                Some(loss),
            );
        }
        for (zone, level, destination) in [
            (31, 29, Some(10)),
            (31, 30, None),
            (11, 39, Some(210)),
            (12, 40, None),
            (60, 59, Some(210)),
            (69, 60, None),
            (55, 80, Some(210)),
        ] {
            assert_eq!(
                call(&mut host, "respawn_redirect", &[player(zone, level, 0)]).as_int(),
                destination,
            );
        }
        for (id, expected) in [(1, "not_allowed"), (2, "ok")] {
            let mut war_host = host_with_wars(frontier, &format!(r#"{{[{id}]={{state="open"}}}}"#), &[]);
            let character = entity([
                ("level", Value::Int(29)),
                ("points", Value::Int(1)),
                (
                    "war",
                    Value::record([("id", Value::Int(id)), ("state", Value::str("open"))]),
                ),
            ]);
            let warp = entity([("to_zone", Value::Int(frontier))]);
            assert_eq!(
                call(&mut war_host, "warp_allowed", &[character, warp])
                    .field("kind")
                    .unwrap()
                    .as_str(),
                Some(expected),
            );
        }
        let result = call(
            &mut host,
            "warp_allowed",
            &[player(1, 39, 1), entity([("to_zone", Value::Int(12))])],
        );
        assert_eq!(result.field("kind").unwrap().as_str(), Some("level"));
        assert_eq!(result.field("args"), Some(Value::List(vec![Value::str("40")])));
        for (level, points, expected) in [(29, 1, "level"), (30, 0, "points"), (30, 1, "ok")] {
            let result = call(
                &mut host,
                "warp_allowed",
                &[
                    player(1, level, points),
                    entity([("to_zone", Value::Int(frontier))]),
                ],
            );
            assert_eq!(result.field("kind").unwrap().as_str(), Some(expected));
        }
    }
}

fn seed_for(min: i64, max: i64) -> u64 {
    (0..)
        .find(|seed| (min..=max).contains(&Rng::seeded(*seed).int_in(0, 100).unwrap()))
        .unwrap()
}

#[test]
fn retarget_and_npc_actions() {
    let mut host = host();
    let pos = |x, y| numbers([("x", x), ("y", y), ("z", 0)]);
    let npc = fighter(
        "npc",
        numbers([("attack", 100), ("accuracy", 10), ("evasion", 0), ("defence", 0)]),
        [("position", pos(0, 0))],
    );
    let player = |power, defence, distance| {
        fighter(
            "player",
            numbers([
                ("attack", power),
                ("accuracy", 10),
                ("defence", defence),
                ("evasion", 0),
            ]),
            [("position", pos(distance, 99))],
        )
    };
    let retarget = |host: &mut ScriptHost, current, challenger, seed| {
        call(host, "retarget", &[npc.clone(), current, challenger, rng(seed)])
    };
    let early = seed_for(0, 49);
    assert_eq!(
        retarget(&mut host, npc.clone(), player(0, 0, 1), early).as_str(),
        Some("switch")
    );
    assert_eq!(
        retarget(&mut host, player(0, 0, 1), player(100, 0, 1), early).as_str(),
        Some("switch")
    );
    let distance = seed_for(50, 79);
    assert_eq!(
        retarget(&mut host, player(0, 0, 1), player(0, 0, 2), distance).as_str(),
        Some("keep")
    );
    assert_eq!(
        retarget(&mut host, player(0, 0, 1), player(0, 0, 1), distance).as_str(),
        Some("switch")
    );
    let late = seed_for(80, 94);
    assert_eq!(
        retarget(&mut host, player(0, 0, 1), player(0, 99_999, 1), late).as_str(),
        Some("keep")
    );
    assert_eq!(
        retarget(&mut host, player(0, 99_999, 1), player(0, 0, 1), late).as_str(),
        Some("switch")
    );
    assert_eq!(
        retarget(&mut host, player(0, 0, 1), player(0, 0, 2), seed_for(95, 100)).as_str(),
        Some("switch")
    );

    let npc_at = |x| fighter("monster", numbers([]), [("position", pos(x, 100))]);
    // Compare truncated horizontal distances from this defender at ground height.
    for (current, challenger, expected) in [(4, 3, "keep"), (4, 4, "switch"), (4, 5, "switch")] {
        assert_eq!(
            retarget(&mut host, npc_at(current), npc_at(challenger), early).as_str(),
            Some(expected)
        );
    }
    assert_eq!(
        retarget(&mut host, player(0, 0, 1), npc_at(5), early).as_str(),
        Some("switch")
    );

    let target = player(0, 0, 1);
    let caster = |chance| {
        fighter(
            "monster",
            Value::record([
                ("special_skill", Value::Int(30)),
                ("special_chance", Value::Int(chance)),
                ("special_area", Value::Bool(true)),
                ("special_delay", Value::Real(2.0)),
            ]),
            [],
        )
    };
    for (actor, kind) in [
        (npc.clone(), "strike"),
        (caster(0), "strike"),
        (caster(10_000), "skill"),
    ] {
        let result = call(&mut host, "npc_action", &[actor, target.clone(), rng(0)]);
        assert_eq!(result.field("kind").unwrap().as_str(), Some(kind));
        if kind == "skill" {
            assert_eq!(field(&result, "skill"), 30);
            assert_eq!(result.field("area").unwrap().as_bool(), Some(true));
            assert_eq!(result.field("extra_delay").unwrap().as_real(), Some(2.0));
        }
    }
    assert_eq!(
        call(&mut host, "npc_heal", &[npc, target.clone()]).as_int(),
        Some(0)
    );
    assert_eq!(
        call(&mut host, "warp_allowed", &[target, entity([])])
            .field("kind")
            .unwrap()
            .as_str(),
        Some("ok")
    );
}

#[test]
fn kop_069_attack_result_follows_the_stock_strike_report() {
    // Q-1128: player on NPC always `hit`; NPC strikes and player on player `miss` at 0 hp lost, else `hit`.
    let mut host = host();
    let player = fighter("player", numbers([]), []);
    let npc = fighter("npc", numbers([]), []);
    let action = Value::record([("kind", Value::enum_name("strike")), ("action", Value::Int(0))]);
    let report = |host: &mut ScriptHost, attacker: &Value, target: &Value, grade: &str, lost: i64| {
        call(
            host,
            "attack_result",
            &[
                attacker.clone(),
                target.clone(),
                action.clone(),
                Value::enum_name(grade),
                Value::Int(lost),
            ],
        )
        .as_str()
        .map(str::to_owned)
    };
    for (attacker, target, grade, lost, expected) in [
        (&player, &npc, "miss", 0, "hit"),
        (&player, &npc, "critical", 40, "hit"),
        (&player, &npc, "normal", 0, "hit"),
        (&npc, &player, "normal", 0, "miss"),
        (&npc, &player, "critical", 7, "hit"),
        (&npc, &npc, "miss", 0, "miss"),
        (&player, &player, "normal", 0, "miss"),
        (&player, &player, "success", 12, "hit"),
    ] {
        assert_eq!(
            report(&mut host, attacker, target, grade, lost).as_deref(),
            Some(expected),
            "{grade} {lost}"
        );
    }
}

#[test]
fn kop_162_derivation_with_a_status_view() {
    let rule = rules::RULES
        .iter()
        .find(|rule| rule.name == "derive_stats")
        .unwrap();
    let source = rule.render();
    let sig = signature(rule.name);
    let mut host = ScriptHost::load(
        &[(rule.path, &source)],
        vec![sig],
        HostOptions::default().with_tables(Arc::new(tables(71))),
    )
    .unwrap();
    let modifier = |name, add, percent| {
        Value::record([
            ("value", Value::str(name)),
            ("add", Value::Int(add)),
            ("percent", Value::Int(percent)),
        ])
    };
    let statuses = Value::List(vec![Value::record([
        ("status", Value::str("ko_buff_4")),
        ("beneficial", Value::Bool(true)),
        (
            "mods",
            Value::List(vec![
                modifier("base.str", 10, 100),
                modifier("base.sta", 10, 100),
                modifier("ko_attack_percent", 0, 150),
                modifier("hp_max", 100, 100),
                modifier("defence", 20, 100),
                modifier("res_fire", 30, 100),
                modifier("attack_speed", 0, 150),
                modifier("move_speed", 0, 80),
            ]),
        ),
    ])]);
    let result = call(
        &mut host,
        rule.name,
        &[Value::record([
            ("race", Value::Int(1)),
            ("class", Value::Int(101)),
            ("level", Value::Int(10)),
            ("stats", numbers([("str", 160), ("sta", 50)])),
            (
                "base_stats",
                entity([
                    ("str", Value::Int(150)),
                    ("sta", Value::Int(40)),
                    ("free_stat_points", Value::Int(0)),
                    ("free_skill_points", Value::Int(0)),
                ]),
            ),
            ("equipment", Value::map([("right_hand", item(1, 100))])),
            ("zone", Value::Int(1)),
            ("statuses", statuses),
        ])],
    );
    let values = result.field("values").unwrap();
    // KOP-162: S=160 gives integer attack 2013. Stored strength 150 gives no excess.
    assert_eq!(whole_stat(&values, "attack"), 3019);
    // The rule returns base vitals and defences for SKS-057's post-derivation pass.
    assert_eq!(field(&result, "hp_max"), 692);
    assert_eq!(whole_stat(&values, "defence"), 40);
    assert_eq!(whole_stat(&values, "res_fire"), 0);
    // Q-1758: stored strength 150 × 50, no level term.
    assert_eq!(whole_stat(&values, "weight_limit"), 7500);
    assert_eq!(result.field("attack_interval").unwrap().as_real(), Some(1.5));
}

#[test]
fn kop_062_step_8_attack_interval_is_the_stock_client_cadence_q_1561() {
    // The server row's delay 114 × 0.01 s, as the rule computes it.
    const SERVER_ROW: f64 = 114.0 * 0.01;
    let mut host = host();
    let interval = |host: &mut ScriptHost, id: i64| {
        let equipment = Value::map([("right_hand", item(id, 100))]);
        derive(host, 101, 10, 1, numbers([("sta", 40)]), equipment)
            .field("attack_interval")
            .unwrap()
            .as_real()
            .unwrap()
    };
    // 1.14 s × 95 % = 1.083 s: the stock server accepts it ((T + 0.1) × 100 = 118.3 ≥ 114), so it stands.
    assert_eq!(interval(&mut host, 9001), 1.14 * 95.0 / 100.0);
    // T = 0 falls back to the server row's delay × 0.01.
    assert_eq!(interval(&mut host, 9002), SERVER_ROW);
    // No variant row: T = 1 s, which the stock server refuses (110 < 114), so the server row stands.
    assert_eq!(interval(&mut host, 9003), SERVER_ROW);
    // 1.14 s × 90 % = 1.026 s: (T + 0.1) × 100 = 112.6 < 114 is refused, so the server row stands.
    assert_eq!(interval(&mut host, 9004), SERVER_ROW);
    // T = 0 and no server delay: 1 s.
    assert_eq!(interval(&mut host, 9005), 1.0);
}

#[test]
fn kop_168_seeded_home_sources() {
    let mut host = host_with_wars(710, "{}", &["warp_home"]);
    let centre = |zone, x, z| {
        Value::record([
            ("zone", Value::Int(zone)),
            ("x", Value::Real(x)),
            ("z", Value::Real(z)),
        ])
    };
    let seed = (0..)
        .find(|&seed| Rng::seeded(seed).int_in(0, 400) == Some(249))
        .unwrap();
    let rolls = Rng::seeded(seed);
    assert_eq!(rolls.int_in(0, 400), Some(249));
    let z_roll = rolls.int_in(0, 400).unwrap();
    assert_ne!(z_roll, 249);
    let z_tenths = (z_roll + if z_roll < 250 { 150 } else { 0 }) / 100;
    for (zone, nation, bind, destination, x, z, fixed) in [
        (2, 1, true, 11, 10, -20, false),
        (2, 1, false, 2, 852, -164, false),
        (1, 2, false, 1, 177, -923, false),
        (101, 2, false, 101, 33, -44, false),
        (201, 1, false, 201, 55, -66, true),
        (3, 2, false, 3, 10, -20, false),
    ] {
        let character = entity([
            ("id", Value::Int(1)),
            ("kind", Value::enum_name("player")),
            ("level", Value::Int(60)),
            ("zone", Value::Int(zone)),
            ("nation", Value::Int(nation)),
            ("gm", Value::Int(0)),
            ("protected", Value::Bool(false)),
            ("posture", Value::enum_name("standing")),
            ("hp_max", Value::Int(100)),
            ("mp", Value::Int(20)),
            ("mp_max", Value::Int(50)),
            ("stats", numbers([])),
            ("base_values", numbers([])),
            (
                "position",
                Value::List(vec![Value::Real(1.0), Value::Real(2.0), Value::Real(3.0)]),
            ),
            (
                "home",
                Value::record([
                    ("start", centre(zone, 10.0, -20.0)),
                    ("bind", if bind { centre(11, 10.0, -20.0) } else { Value::Nil }),
                ]),
            ),
        ]);
        let result = call(&mut host, "warp_home", &[character, rng(seed)]);
        assert_eq!(field(&result, "zone"), destination);
        let point = result.field("point").unwrap();
        let x = (x * 10 + if fixed { 0 } else { 3 }) as f64 / 10.0;
        let z = (z * 10 - if fixed { 0 } else { z_tenths }) as f64 / 10.0;
        assert_eq!(point.field("x").unwrap().as_real(), Some(x));
        // The engine grounds the landing point (KOP-168), so the rule leaves the height out.
        assert_eq!(point.field("y"), None);
        assert_eq!(point.field("z").unwrap().as_real(), Some(z));
    }
}

#[test]
fn kop_067_distance_cutoff_keeps_the_full_denominator() {
    let mut host = host();
    let victim = entity([
        ("level", Value::Int(20)),
        ("zone", Value::Int(1)),
        ("template", numbers([("experience", 99)])),
    ]);
    let contributor = |id, distance| {
        Value::record([
            ("id", Value::str(id)),
            ("damage", Value::Int(10)),
            ("distance", Value::Real(distance)),
            (
                "player",
                entity([
                    ("id", Value::Int(999)),
                    ("zone", Value::Int(1)),
                    ("level", Value::Int(20)),
                ]),
            ),
        ])
    };
    let result = call(
        &mut host,
        "experience",
        &[
            victim,
            Value::Int(40),
            Value::List(vec![
                contributor("18446744073709551615", 50.9),
                contributor("6", 51.0),
            ]),
            Value::List(vec![]),
        ],
    );
    assert_eq!(
        result,
        Value::List(vec![Value::record([
            ("player", Value::str("18446744073709551615")),
            ("amount", Value::Int(25)),
        ])])
    );

    let stored = numbers([
        ("str", 126),
        ("sta", 50),
        ("dex", 50),
        ("int", 50),
        ("cha", 50),
        ("free_skill_points", 1),
    ]);
    let character = entity([
        ("base_stats", stored),
        (
            "stats",
            numbers([("str", 146), ("sta", 50), ("dex", 50), ("int", 50), ("cha", 50)]),
        ),
        ("skill_pages", numbers([("6", 1)])),
    ]);
    let rewards = call(&mut host, "level_rewards", &[character, Value::Int(10)]);
    assert_eq!(field(&rewards, "stat_points"), 3);
    assert_eq!(field(&rewards, "skill_points"), 0);
}

#[test]
fn kop_065_reflection_snow_and_ordered_mp_damage() {
    let mut host = host_with_wars(710, r#"{[2]={state="open"}}"#, &[]);
    // At base 300 a physical roll of 150 gives 300 damage before PvP division.
    let seed = (0..)
        .find(|&seed| Rng::seeded(seed).int_in(0, 300) == Some(150))
        .unwrap();
    let attacker = fighter(
        "player",
        numbers([("attack", 360), ("elem_r_kind", 5), ("elem_r_amount", 5)]),
        [],
    );
    for (zone, hp) in [(1, 85), (111, 0)] {
        let target = fighter(
            "player",
            numbers([("pvp_defence", 0), ("elem_l_kind", 8), ("elem_l_amount", 12)]),
            [
                ("zone", Value::Int(zone)),
                ("class", Value::Int(106)),
                ("level", Value::Int(70)),
                ("skill_pages", numbers([("8", 10)])),
            ],
        );
        let result = strike(&mut host, &attacker, &target, "normal", "strike", seed);
        assert_eq!(field(&result, "hp"), hp);
        assert_eq!(field(&result, "attacker_hp"), 5);
        assert_eq!(field(&result, "attacker_hp_loss"), 12);
    }

    let attacker = fighter(
        "player",
        numbers([
            ("attack", 360),
            ("elem_r_kind", 6),
            ("elem_r_amount", 10),
            ("elem_l_kind", 1),
            ("elem_l_amount", 20),
        ]),
        [],
    );
    let target = fighter("npc", numbers([("defence", 0), ("res_fire", 50)]), []);
    let result = strike(&mut host, &attacker, &target, "normal", "strike", seed);
    assert_eq!(field(&result, "hp"), 315);
    assert_eq!(field(&result, "mp"), 30);
    assert_eq!(
        field(
            &strike(&mut host, &attacker, &target, "miss", "strike", seed),
            "hp"
        ),
        15
    );
}

// KOP-062 step 7 (Q-1601): both MP formulas divide by 5 as whole numbers (KOP-061), as hp_max does.
// Synthetic class rows: a fighter with C.sp 0.002 and a magic user with C.mp 0.001; no items, A = 100.
#[test]
fn kop_062_step_7_mp_max_divides_whole_numbers_q_1601() {
    let mut tables = tables(71);
    let coefficient = |name, value| Value::record([(name, Value::Real(value))]);
    tables.0.insert(
        "ko/coefficient".into(),
        compiled::by_id(
            "ko/coefficient",
            vec![(101, coefficient("sp", 0.002)), (103, coefficient("mp", 0.001))],
        ),
    );
    let mut host = host_with_tables(tables, "{}", &[]);
    // 101, sta 68: int(0.136 + 6.8 + 68 ÷ 5) = 19 (real division gave int(20.536) = 20).
    // 103, int 74: int(0.104 + 20.8 + 104 ÷ 5) + 20 = 60 (real division gave 61).
    // 101, sta 65: int(0.13 + 6.5 + 13) = 19 either way.
    for (class, stat, value, expected) in [(101, "sta", 68, 19), (103, "int", 74, 60), (101, "sta", 65, 19)] {
        let result = derive(&mut host, class, 1, 1, numbers([(stat, value)]), numbers([]));
        assert_eq!(
            field(&result, "mp_max"),
            expected,
            "class {class}, {stat} {value}"
        );
    }
}

#[test]
fn kop_062_samples_the_truncated_effective_hp_threshold() {
    let mut host = host();
    // Base HP at L10 with stamina 40 is 548 (no + 20, Q-1004). An active +100 HP mod
    // makes the threshold trunc(648 * 30 / 100) = 194. The passive triggers below it.
    for (hp, quest, expected) in [(193, "done", 30), (194, "done", 26), (194, "active", 25)] {
        let result = call(
            &mut host,
            "derive_stats",
            &[Value::record([
                ("race", Value::Int(1)),
                ("class", Value::Int(106)),
                ("level", Value::Int(10)),
                ("zone", Value::Int(1)),
                ("hp", Value::Int(hp)),
                ("stats", numbers([("sta", 40)])),
                ("equipment", numbers([])),
                ("skill_pages", numbers([("6", 70)])),
                ("quest_events", Value::map([("51", Value::enum_name(quest))])),
                (
                    "statuses",
                    Value::List(vec![Value::record([
                        ("status", Value::str("hp")),
                        ("beneficial", Value::Bool(true)),
                        (
                            "mods",
                            Value::List(vec![Value::record([
                                ("value", Value::str("hp_max")),
                                ("percent", Value::Int(100)),
                                ("add", Value::Int(100)),
                            ])]),
                        ),
                    ])]),
                ),
            ])],
        );
        assert_eq!(field(&result, "hp_max"), 548);
        assert_eq!(whole_stat(&result.field("values").unwrap(), "defence"), expected);
    }
}

#[test]
fn kop_067_experience_gain_applies_the_held_percent() {
    let mut host = host();
    let character = |percents: &[i64]| {
        let statuses = percents
            .iter()
            .map(|&percent| {
                Value::record([
                    ("status", Value::Int(11)),
                    (
                        "mods",
                        Value::List(vec![Value::record([
                            ("value", Value::str("ko_experience_percent")),
                            ("percent", Value::Int(percent)),
                        ])]),
                    ),
                ])
            })
            .collect();
        entity([("zone", Value::Int(21)), ("statuses", Value::List(statuses))])
    };
    let gain = |host: &mut ScriptHost, percents: &[i64], amount| {
        call(
            host,
            "experience_gain",
            &[character(percents), Value::Int(amount)],
        )
        .as_int()
        .unwrap()
    };
    // Default 100: unchanged.
    assert_eq!(gain(&mut host, &[], 101), 101);
    // 101 × 150 ÷ 100 = 151.5, truncated.
    assert_eq!(gain(&mut host, &[150], 101), 151);
    assert_eq!(gain(&mut host, &[150], 100_000), 150_000);
    // Above 100000 the amount passes through.
    assert_eq!(gain(&mut host, &[150], 100_001), 100_001);
    assert_eq!(gain(&mut host, &[50], 1), 0);
}

/// KOP-361: with `ko.premium` `accounts`, an account with premium gains int(gain × 1.2) last, on ordinary gains only,
/// and loses at death the base loss less half of it, rounded down; without premium, or with `all`, nothing changes.
#[test]
fn kop_361_premium_experience_and_death() {
    let mut accounts = host_replacing(tables(71), "{}", &[], &[("constant(\"ko.premium\")", "2")]);
    let mut all = host();
    let gain = |host: &mut ScriptHost, premium: i64, amount: i64| {
        let character = entity([
            ("zone", Value::Int(21)),
            ("statuses", Value::List(Vec::new())),
            ("premium", Value::Int(premium)),
        ]);
        call(host, "experience_gain", &[character, Value::Int(amount)])
            .as_int()
            .unwrap()
    };
    assert_eq!(gain(&mut accounts, 2, 101), 121);
    assert_eq!(gain(&mut accounts, 2, 100_000), 120_000);
    assert_eq!(gain(&mut accounts, 2, 100_001), 100_001);
    assert_eq!(gain(&mut accounts, 0, 101), 101);
    assert_eq!(gain(&mut all, 2, 101), 101);
    let victim = |premium: i64| {
        entity([
            ("level", Value::Int(10)),
            ("zone", Value::Int(21)),
            ("nation", Value::Int(1)),
            ("war", Value::Nil),
            ("premium", Value::Int(premium)),
        ])
    };
    let killer = fighter("npc", numbers([("type", 1)]), []);
    let loss = |host: &mut ScriptHost, premium: i64| {
        call(
            host,
            "death_penalty",
            &[victim(premium), killer.clone(), Value::enum_name("strike")],
        )
        .as_int()
        .unwrap()
    };
    let base = loss(&mut all, 0);
    assert!(base > 0, "the fixture's level loses experience");
    assert_eq!(loss(&mut accounts, 2), base - base / 2);
    assert_eq!(loss(&mut accounts, 0), base);
    assert_eq!(loss(&mut all, 2), base);
}

#[test]
fn kop_069_npc_strike_allowed_by_zone_and_template() {
    let mut host = host();
    let player = entity([("nation", Value::Int(1)), ("zone", Value::Int(1))]);
    let mut allowed = |zone: i64, kind: i64, nation: i64, attackable: bool| {
        let npc = entity([
            ("zone", Value::Int(zone)),
            (
                "template",
                entity([
                    ("type", Value::Int(kind)),
                    ("nation", Value::Int(nation)),
                    ("attackable", Value::Bool(attackable)),
                ]),
            ),
        ]);
        call(&mut host, "npc_strike_allowed", &[player.clone(), npc])
            .as_bool()
            .unwrap()
    };
    // An ordinary monster anywhere outside the special zones.
    assert!(allowed(1, 0, 0, true));
    assert!(allowed(1, 0, 2, true));
    // Non-zero nation in server zones 21, 31 and 50–59.
    for zone in [31, 53, 55] {
        assert!(!allowed(zone, 0, 2, true), "zone {zone}");
        assert!(allowed(zone, 0, 0, true), "zone {zone}");
    }
    // Type 150 in the frontier (zone 71 here) only.
    assert!(!allowed(71, 150, 0, true));
    assert!(allowed(1, 150, 0, true));
    // Type 154: no roast battle is scheduled.
    assert!(!allowed(1, 154, 0, true));
    // Server zone 30 until KOP-236 supplies the siege phases.
    assert!(!allowed(30, 64, 0, true));
    // WLD-083's template check, including peaceful townsfolk.
    assert!(!allowed(1, 0, 0, false));
}

fn derive_with(host: &mut ScriptHost, class: i64, level: i64, equipment: Value, statuses: Value) -> Value {
    call(
        host,
        "derive_stats",
        &[Value::record([
            ("race", Value::Int(1)),
            ("class", Value::Int(class)),
            ("level", Value::Int(level)),
            (
                "stats",
                numbers([("str", 60), ("sta", 40), ("dex", 50), ("int", 50), ("cha", 50)]),
            ),
            ("equipment", equipment),
            ("zone", Value::Int(1)),
            ("statuses", statuses),
        ])],
    )
}

fn attack_buff(status: &str, percent: i64) -> Value {
    Value::List(vec![Value::record([
        ("status", Value::str(status)),
        ("beneficial", Value::Bool(true)),
        (
            "mods",
            Value::List(vec![Value::record([
                ("value", Value::str("ko_attack_percent")),
                ("add", Value::Int(0)),
                ("percent", Value::Int(percent)),
            ])]),
        ),
    ])])
}

// KOP-061 and KOP-162 (Q-1130): A is the held ko_buff_4 instance's percent; another status's mod is ignored.
#[test]
fn kop_162_attack_percent_reads_only_the_held_ko_buff_4() {
    let mut host = host();
    let sword = || Value::map([("right_hand", item(1, 100))]);
    let attack = |host: &mut ScriptHost, statuses| {
        let result = derive_with(host, 101, 10, sword(), statuses);
        whole_stat(&result.field("values").unwrap(), "attack")
    };
    assert_eq!(attack(&mut host, Value::List(vec![])), 758);
    assert_eq!(attack(&mut host, attack_buff("ko_buff_9", 150)), 758);
    assert_eq!(attack(&mut host, attack_buff("ko_buff_4", 150)), 758 * 3 / 2);
}

// KOP-062 step 5 (Q-1132): durability 0 in dexterity mode halves the broken hand's share of W, uses the
// both-broken formula, or halves the lone broken weapon's result; strength mode counts it at a tenth.
#[test]
fn kop_062_durability_zero_in_dexterity_and_strength_mode() {
    let mut host = host();
    let attack = |host: &mut ScriptHost, class, right: Option<i64>, left: Option<i64>, id| {
        let equipment = Value::map(
            right
                .map(|durability| ("right_hand", item(id, durability)))
                .into_iter()
                .chain(left.map(|durability| ("left_hand", item(3, durability)))),
        );
        let result = derive_with(host, class, 10, equipment, Value::List(vec![]));
        whole_stat(&result.field("values").unwrap(), "attack")
    };
    // Rogue, two daggers (8 each): W = 8 + 8 / 2 = 12; F = 0.125, L = 10, D = 50.
    // attack(W) = int(0.005 × W × 90 + 0.125 × W × 10 × 50 + 3).
    assert_eq!(attack(&mut host, 102, Some(100), Some(100), 3), 758);
    // Right broken: its share 8 halved, W = 8: int(3.6 + 500 + 3).
    assert_eq!(attack(&mut host, 102, Some(0), Some(100), 3), 506);
    // Left broken: its share 4 halved, W = 10: int(4.5 + 625 + 3).
    assert_eq!(attack(&mut host, 102, Some(100), Some(0), 3), 632);
    // Both broken: int(0.5 × 0.125 × 12 × 10 × 50 + 0.0025 × 12 × 90 + 3) = int(375 + 2.7 + 3).
    assert_eq!(attack(&mut host, 102, Some(0), Some(0), 3), 380);
    // One dagger alone, broken: the full-damage result halved, 506 ÷ 2.
    assert_eq!(attack(&mut host, 102, Some(0), None, 3), 253);
    // Rogue class with a sword (no weapon dexterity): the right item at 0 halves q = 632.
    assert_eq!(attack(&mut host, 102, Some(0), None, 1), 316);
    // Warrior, strength mode: IH = max(3, 10 ÷ 10) = 3, int(1.5 + 225 + 3).
    assert_eq!(attack(&mut host, 101, Some(0), None, 1), 229);
}

// KOP-065's worked example (Q-1130): unbuffed level-1 characters with empty hands deal at least 1 to a worm.
#[test]
fn kop_065_level_1_empty_hands_damage_a_worm() {
    let mut host = host();
    let worm = fighter("monster", numbers([("defence", 5), ("evasion", 1)]), []);
    for class in [101, 102, 103, 104] {
        let result = derive_with(&mut host, class, 1, Value::map::<&str>([]), Value::List(vec![]));
        let attack = whole_stat(&result.field("values").unwrap(), "attack");
        assert_eq!(attack, if class == 102 { 3 } else { 4 }, "class {class}");
        let player = fighter("player", numbers([("attack", attack)]), []);
        for seed in 0..20 {
            let hp = field(&strike(&mut host, &player, &worm, "normal", "strike", seed), "hp");
            assert!(hp >= 1, "class {class} seed {seed}: {hp}");
        }
    }
}
