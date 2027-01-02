//! KOP-121–128 against the pinned Luau sandbox with synthetic rows.

use std::{collections::BTreeMap, ops::Range, sync::Arc};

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

fn enum_type(names: &[&str]) -> ValueType {
    ValueType::Enum(names.iter().map(|name| (*name).to_owned()).collect())
}

fn signature(name: &str) -> RuleSignature {
    let view = || ValueType::OpenView(vec![]);
    let int = || ValueType::int_range(0, i64::from(u32::MAX));
    let money = || ValueType::int_range(0, MAX_SAFE_INTEGER);
    let slot = || ValueType::int_range(0, 255);
    let owner = || {
        ValueType::optional(ValueType::record(&[
            ("kind", enum_type(&["character", "party"])),
            ("character", ValueType::optional(int())),
            ("party", ValueType::optional(int())),
        ]))
    };
    let code = || {
        enum_type(&[
            "ok",
            "stale",
            "busy",
            "not_allowed",
            "requirements",
            "too_heavy",
            "no_space",
            "stack_limit",
            "not_enough_money",
            "money_limit",
            "too_far",
            "dead",
            "trading",
            "cooldown",
            "wrong_state",
            "no_target",
            "price_changed",
            "declined",
            "failed",
            "unavailable",
            "other",
        ])
    };
    let (inputs, output) = match name {
        "can_equip" => (
            vec![("character", view()), ("item", view()), ("slot", slot())],
            ValueType::Bool,
        ),
        "can_use" => (
            vec![
                ("character", view()),
                ("item", view()),
                ("target", ValueType::optional(view())),
            ],
            code(),
        ),
        "auto_equip_slot" => (
            vec![("player", view()), ("item", view())],
            ValueType::optional(slot()),
        ),
        "carry_capacity" => (vec![("character", view())], int()),
        "wear_amount" => (
            vec![
                ("event", enum_type(&["attack", "defence", "skill"])),
                ("character", view()),
                ("item", view()),
                ("amount", int()),
            ],
            int(),
        ),
        "buy_price" => (
            vec![
                ("character", view()),
                ("item", view()),
                ("entry", view()),
                ("tax_percent", ValueType::int_range(-100, 1000)),
            ],
            money(),
        ),
        "sell_price" => (
            vec![("character", view()), ("item", view()), ("instance", view())],
            money(),
        ),
        // Q-2025: signed, as the engine declares it from the change that adds `items.server_durability`.
        "repair_price" => (
            vec![
                ("character", view()),
                ("item", view()),
                ("instance", view()),
                ("price_percent", ValueType::int_range(0, 1000)),
            ],
            ValueType::int_range(-MAX_SAFE_INTEGER, MAX_SAFE_INTEGER),
        ),
        "shop_tax" => (
            vec![
                ("character", view()),
                ("shop", view()),
                (
                    "tax",
                    ValueType::record(&[
                        (
                            "kind",
                            ValueType::Enum(vec!["nation".into(), "castle".into(), "none".into()]),
                        ),
                        ("rate", ValueType::int_range(0, 100)),
                    ]),
                ),
            ],
            ValueType::int_range(-100, 1000),
        ),
        "storage_open" => (
            vec![("character", view())],
            ValueType::record(&[("code", code()), ("fee", money())]),
        ),
        "trade_allowed" => (vec![("a", view()), ("b", view())], ValueType::Bool),
        "loot_owner" => (
            vec![
                ("npc", view()),
                ("total_damage", money()),
                ("damage_list", ValueType::list(view())),
                ("parties", ValueType::list(view())),
            ],
            owner(),
        ),
        "drop_money" => (
            vec![
                ("npc", view()),
                ("owner", ValueType::optional(view())),
                ("rng", ValueType::Rng),
            ],
            money(),
        ),
        "drop_rate" => (
            vec![("npc", view()), ("owner", ValueType::optional(view()))],
            ValueType::real_range(0.0, 100.0),
        ),
        "money_gain" => (
            vec![
                ("character", view()),
                ("source", enum_type(&["loot", "party"])),
                ("amount", money()),
            ],
            money(),
        ),
        "party_money_share" => (
            vec![("party", view()), ("taker", view()), ("amount", money())],
            ValueType::list(ValueType::record(&[("character", int()), ("amount", money())])),
        ),
        "produce_item" => (
            vec![
                ("code", int()),
                ("npc", view()),
                ("owner", ValueType::optional(view())),
                ("rng", ValueType::Rng),
            ],
            ValueType::optional(int()),
        ),
        "tooltip_extra" => (
            // IWN-051 (Q-1038): the row's `part`, empty when it names none.
            vec![("item", view()), ("ctx", view()), ("part", ValueType::string())],
            ValueType::list_max(
                ValueType::record(&[
                    ("text", ValueType::string()),
                    ("colour", int()),
                    ("style", ValueType::string()),
                    ("align", enum_type(&["centre", "left", "right"])),
                ]),
                40,
            ),
        ),
        "service_outcome" => (
            vec![
                ("service", view()),
                ("recipe", view()),
                ("inputs", ValueType::list(view())),
                ("character", view()),
                ("rng", ValueType::Rng),
            ],
            ValueType::record(&[("success", ValueType::Bool)]),
        ),
        _ => unreachable!(),
    };
    // ARCH-053 provides the rule RNG. The pin exposes it as an explicit sandbox input.
    RuleSignature {
        name: name.into(),
        inputs: inputs.into_iter().map(|(key, ty)| (key.into(), ty)).collect(),
        outputs: vec![("result".into(), output)],
        client_side: matches!(
            name,
            "auto_equip_slot" | "tooltip_extra" | "buy_price" | "sell_price" | "repair_price"
        ),
        default: DefaultRule::constant(Value::Nil),
    }
}

fn host(rows: Vec<(&str, Rows)>, switches: &[(&str, &str)]) -> ScriptHost {
    host_with_fixture_signature(rows, switches, None)
}

fn host_with_fixture_signature(
    rows: Vec<(&str, Rows)>,
    switches: &[(&str, &str)],
    fixture_rule: Option<&str>,
) -> ScriptHost {
    let derive = &rules::RULES[0];
    let rules: Vec<_> = rules::ITEM_RULES.iter().chain([derive]).collect();
    let sources: Vec<_> = rules
        .iter()
        .map(|rule| {
            let mut source = rule.render();
            for &(from, to) in switches {
                source = source.replace(from, to);
            }
            source
        })
        .collect();
    let chunks: Vec<_> = rules
        .iter()
        .zip(&sources)
        .map(|(r, s)| (r.path, s.as_str()))
        .collect();
    let tables = Tables(
        rows.into_iter()
            .map(|(name, rows)| (name.into(), compiled::by_id(name, rows.0)))
            .collect(),
    );
    let sigs = rules
        .iter()
        .map(|r| {
            if fixture_rule == Some(r.name) {
                signature(r.name)
            } else if let Some(signature) = cs_profile::rules::engine_rule(r.name) {
                assert!(r.registered());
                cs_script::profile::signature(signature).unwrap()
            } else {
                signature(r.name)
            }
        })
        .collect();
    ScriptHost::load(
        &chunks,
        sigs,
        HostOptions::default().with_tables(Arc::new(tables)),
    )
    .unwrap()
}

// ISV-140: the tagged owner of the drop rules, with the winning contributor's nation.
fn owner(id: i64) -> Value {
    owner_of_nation(id, 0)
}

fn owner_of_nation(id: i64, nation: i64) -> Value {
    // ISV-140: character ids are decimal-id strings.
    Value::record([
        ("kind", Value::enum_name("character")),
        ("id", Value::str(&id.to_string())),
        ("representative", Value::str(&id.to_string())),
        ("nation", Value::Int(nation)),
    ])
}

// The hand-worked cases supply the fields used by the rule. Complete the
// rest of each fixture with values of the pinned registry's declared types.
fn fixture_value(value: Option<Value>, ty: &ValueType) -> Value {
    match (value, ty) {
        (None | Some(Value::Nil), ValueType::Optional(_)) => Value::Nil,
        (value, ValueType::Optional(inner)) => fixture_value(value, inner),
        (value, ValueType::OpenView(fields) | ValueType::View(fields) | ValueType::Record(fields)) => {
            let mut completed: BTreeMap<String, Value> = match (&value, ty) {
                (Some(Value::View(view)), ValueType::OpenView(_)) => view
                    .fields()
                    .map(|(key, value)| (key.to_owned(), value.clone()))
                    .collect(),
                _ => BTreeMap::new(),
            };
            for (name, field_type) in fields {
                let field = value.as_ref().and_then(|record| record.field(name));
                let field = fixture_value(field, field_type);
                if field != Value::Nil {
                    completed.insert(name.clone(), field);
                }
            }
            if matches!(ty, ValueType::Record(_)) {
                Value::Record(completed)
            } else {
                Value::View(View::new(completed))
            }
        }
        (Some(Value::List(values)), ValueType::List { item, .. }) => Value::List(
            values
                .into_iter()
                .map(|value| fixture_value(Some(value), item))
                .collect(),
        ),
        (Some(Value::Map(values)), ValueType::Map { value, .. }) => Value::Map(
            values
                .into_iter()
                .map(|(key, entry)| (key, fixture_value(Some(entry), value)))
                .collect(),
        ),
        // A record of one of several record types completes as the one whose tags (single-name enums) it matches.
        (Some(value @ Value::Record(_)), ValueType::OneOf(variants)) => {
            let chosen = variants.iter().find(|variant| match variant {
                ValueType::Record(fields) => fields.iter().all(|(name, field_type)| match field_type {
                    ValueType::Enum(names) if names.len() == 1 => {
                        value.field(name) == Some(Value::enum_name(&names[0]))
                    }
                    _ => true,
                }),
                _ => false,
            });
            match chosen {
                Some(variant) => fixture_value(Some(value), variant),
                None => value,
            }
        }
        (Some(value), _) => value,
        (None, ValueType::Int { min, max }) => Value::Int(0.clamp(*min, *max)),
        (None, ValueType::Real { min, max }) => Value::Real(0.0_f64.clamp(*min, *max)),
        (None, ValueType::Bool) => Value::Bool(false),
        (None, ValueType::Enum(names)) => Value::enum_name(&names[0]),
        (None, ValueType::String { .. }) => Value::str(""),
        (None, ValueType::DecimalId { min, .. }) => Value::str(min),
        (None, ValueType::List { .. }) => Value::List(Vec::new()),
        (None, ValueType::Map { .. }) => Value::Map(BTreeMap::new()),
        (None, _) => panic!("missing fixture value of type {ty:?}"),
    }
}

fn call(host: &mut ScriptHost, name: &str, args: &[Value]) -> Value {
    let mut values = args.to_vec();
    if let Some(rule) = cs_profile::rules::engine_rule(name)
        .filter(|_| name != "produce_item" || matches!(args[2], Value::Record(_)))
    {
        let signature = cs_script::profile::signature(rule).unwrap();
        for (value, (_, field_type)) in values.iter_mut().zip(&signature.inputs) {
            *value = fixture_value(Some(value.clone()), field_type);
        }
    }
    let result = host.call(name, &values).unwrap();
    assert_eq!(host.consecutive_failures(name), 0, "{name} failed for {values:?}");
    result
}

fn ints<const N: usize>(fields: [(&'static str, i64); N]) -> Value {
    entity(fields.map(|(name, value)| (name, Value::Int(value))))
}

fn list(values: &[i64]) -> Value {
    Value::List(values.iter().copied().map(Value::Int).collect())
}

fn rng(seed: u64) -> Value {
    Value::Rng(Rng::seeded(seed))
}

#[test]
fn requirements_and_slot_selection() {
    let mut host = host(vec![], &[]);
    let player = |equipment, hp| {
        entity([
            ("race", Value::Int(1)),
            ("class", Value::Int(101)),
            ("level", Value::Int(20)),
            ("hp", Value::Int(hp)),
            ("stats", numbers([("str", 50), ("str_bonus", 5), ("int", 10)])),
            ("equipment", equipment),
        ])
    };
    let equipment = |items: &[(&str, i64)]| {
        Value::map(items.iter().map(|(key, wear)| (*key, ints([("ko_wear", *wear)]))))
    };
    let p = player(equipment(&[]), 10);
    for (slots, slot, extra, expected) in [
        // MAP-406 (Q-1108): the base strength 50 counts, not the bonus 5.
        (&[5][..], 5, ("req_str", 50), true),
        (&[5][..], 5, ("req_str", 51), false),
        (&[7][..], 5, ("req_str", 50), false),
        (&[15][..], 15, ("rarity", 8), true),
        (&[15][..], 15, ("rarity", 7), false),
        (&[5][..], 5, ("rarity", 8), false),
        (&[5][..], 5, ("ko_race", 20), true),
        (&[5][..], 5, ("ko_race", 2), false),
        (&[5][..], 5, ("ko_rank", 1), false),
        (&[5][..], 5, ("ko_rank", 99), false),
        (&[5][..], 5, ("ko_rank", 100), true),
        (&[5][..], 5, ("ko_title", 128), true),
        (&[5][..], 5, ("ko_title", 129), false),
        (&[5][..], 5, ("level_min", 21), true),
    ] {
        let item = entity([("slots", list(slots)), (extra.0, Value::Int(extra.1))]);
        assert_eq!(
            call(&mut host, "can_equip", &[p.clone(), item, Value::Int(slot)]).as_bool(),
            Some(expected)
        );
    }
    for (field, value) in [("ko_wear", 17), ("state", 2)] {
        for (min, max, expected) in [(21, 0, false), (1, 19, false), (20, 20, true)] {
            let item = entity([
                ("slots", list(&[5])),
                (field, Value::Int(value)),
                ("level_min", Value::Int(min)),
                ("level_max", Value::Int(max)),
            ]);
            assert_eq!(
                call(&mut host, "can_equip", &[p.clone(), item, Value::Int(5)]).as_bool(),
                Some(expected)
            );
        }
    }
    let right = |wear: i64| ints([("ko_wear", wear)]);
    let both = equipment(&[("right_hand", 1), ("left_hand", 2)]);
    for (wear, equip, slot) in [
        (0, equipment(&[]), Some(5)),
        (0, equipment(&[("right_hand", 1)]), Some(7)),
        (0, equipment(&[("right_hand", 3)]), Some(5)),
        (0, both.clone(), Some(5)),
        (3, both.clone(), None),
        (4, both, None),
        (3, equipment(&[]), Some(5)),
        (4, equipment(&[]), Some(7)),
        (10, equipment(&[("right_ear", 10)]), Some(2)),
        (12, equipment(&[("right_ring", 12), ("left_ring", 12)]), Some(8)),
        (100, equipment(&[("costume_right", 100)]), Some(17)),
        (100, equipment(&[]), Some(16)),
        (255, equipment(&[]), None),
    ] {
        assert_eq!(
            call(&mut host, "auto_equip_slot", &[player(equip, 10), right(wear)]).as_int(),
            slot
        );
    }
    for (wear, slot) in [
        (1, 5),
        (2, 7),
        (7, 1),
        (11, 3),
        (5, 4),
        (20, 13),
        (14, 6),
        (6, 9),
        (8, 11),
        (9, 12),
        (101, 16),
        (102, 17),
        (107, 15),
        (105, 18),
    ] {
        assert_eq!(
            call(&mut host, "auto_equip_slot", &[p.clone(), right(wear)]).as_int(),
            Some(slot)
        );
    }
    for (hp, race, class, level, dead, expected) in [
        (0, 1, 101, 20, false, "dead"),
        (0, 1, 101, 20, true, "ok"),
        (1, 2, 101, 20, false, "requirements"),
        (1, 1, 102, 20, false, "requirements"),
        (1, 1, 101, 21, false, "requirements"),
        (1, 1, 101, 20, false, "ok"),
    ] {
        let item = entity([
            ("races", list(&[race])),
            ("classes", list(&[class])),
            ("level_min", Value::Int(level)),
            ("use_dead", Value::Bool(dead)),
        ]);
        assert_eq!(
            call(
                &mut host,
                "can_use",
                &[player(equipment(&[]), hp), item, Value::Nil]
            )
            .as_str(),
            Some(expected)
        );
    }
}

/// KOP-062 (Q-1758): the weight limit has no level term. A level-70 rogue with strength 71 and +26 strength from
/// equipment carries (71 + 26) × 50 = 4850 tenths, shown as 485.0.
#[test]
fn kop_062_weight_limit_has_no_level_term_q_1758() {
    let mut host = host(
        vec![
            ("ko/coefficient", Rows(vec![(102, numbers([("ac", 1)]))])),
            ("ko/item_combat", Rows(vec![(1, numbers([("str_b", 26)]))])),
        ],
        &[],
    );
    for level in [1, 70] {
        let derived = call(
            &mut host,
            "derive_stats",
            &[Value::record([
                ("race", Value::Int(1)),
                ("class", Value::Int(102)),
                ("level", Value::Int(level)),
                ("zone", Value::Int(1)),
                ("stats", numbers([("str", 71)])),
                (
                    "equipment",
                    Value::map([("5", ints([("id", 1), ("durability", 10)]))]),
                ),
            ])],
        );
        let values = derived.field("values").unwrap();
        assert_eq!(
            values.field("weight_limit").unwrap().as_real(),
            Some(4850.0),
            "level {level}"
        );
    }
}

#[test]
fn weight_and_wear() {
    let mut host = host(
        vec![
            ("ko/coefficient", Rows(vec![(101, numbers([("ac", 1)]))])),
            (
                "ko/item_combat",
                Rows(vec![(
                    1,
                    numbers([
                        ("str_b", 5),
                        ("sta_b", 2),
                        ("dex_b", 3),
                        ("int_b", 4),
                        ("cha_b", 5),
                    ]),
                )]),
            ),
        ],
        &[],
    );
    let derived = call(
        &mut host,
        "derive_stats",
        &[Value::record([
            ("race", Value::Int(1)),
            ("class", Value::Int(101)),
            ("level", Value::Int(20)),
            ("zone", Value::Int(1)),
            ("stats", numbers([("str", 50)])),
            (
                "equipment",
                Value::map([("5", ints([("id", 1), ("durability", 10)]))]),
            ),
        ])],
    );
    let values = derived.field("values").unwrap();
    for (name, value) in [
        ("str_bonus", 5.0),
        ("sta_bonus", 2.0),
        ("dex_bonus", 3.0),
        ("int_bonus", 4.0),
        ("cha_bonus", 5.0),
        // Q-1758: (50 + 5) × 50, no level term.
        ("weight_limit", 2750.0),
    ] {
        assert_eq!(values.field(name).unwrap().as_real(), Some(value));
    }
    // KOP-122: int(stats.weight_limit), the derived limit in tenths.
    let weight_limit = derived.field("values").unwrap().field("weight_limit").unwrap();
    let player = entity([("stats", Value::map([("weight_limit", weight_limit.clone())]))]);
    assert_eq!(
        call(&mut host, "carry_capacity", &[player]).as_int(),
        Some(weight_limit.as_real().unwrap() as i64)
    );
    let player = entity([("stats", Value::map([("weight_limit", Value::Real(2750.9))]))]);
    assert_eq!(call(&mut host, "carry_capacity", &[player]).as_int(), Some(2750));
    for event in ["attack", "defence"] {
        // sqrt(39/10) truncates to 1; 40/10 and 90/10 are perfect squares.
        for (amount, wear) in [(0, 0), (9, 0), (10, 1), (39, 1), (40, 2), (90, 3), (160, 4)] {
            assert_eq!(
                call(
                    &mut host,
                    "wear_amount",
                    &[
                        Value::enum_name(event),
                        entity([]),
                        entity([]),
                        Value::Int(amount)
                    ]
                )
                .as_int(),
                Some(wear)
            );
        }
    }
    for (amount, wear) in [
        (0, 0),
        (9, 0),
        (10, 10),
        (25, 25),
        (i64::from(u32::MAX), i64::from(u32::MAX)),
    ] {
        assert_eq!(
            call(
                &mut host,
                "wear_amount",
                &[
                    Value::enum_name("skill"),
                    entity([]),
                    entity([]),
                    Value::Int(amount)
                ]
            )
            .as_int(),
            Some(wear)
        );
    }
}

#[test]
fn prices_and_windows() {
    let rows = || {
        // KOP-123: the MAP-261 `ko/item_prices` rows, by `item.id`.
        vec![(
            "ko/item_prices",
            Rows(vec![
                (1, numbers([("buy_price", 10000), ("sell_flag", 0)])),
                (2, numbers([("buy_price", 10000), ("sell_flag", 2)])),
            ]),
        )]
    };
    let mut h = host(rows(), &[]);
    let instance = |durability| ints([("count", 1), ("state", 0), ("durability", durability)]);
    let price =
        |host: &mut ScriptHost, item| call(host, "sell_price", &[entity([]), item, instance(0)]).as_int();
    // 101 / 4 is 25, / 6 is 16. Full-price flag pays 101.
    for (p, sale, expected) in [(101, 0, 25), (101, 1, 101), (1, 0, 1), (0, 0, 0)] {
        assert_eq!(
            price(&mut h, ints([("price", p), ("ko_sale", sale)])),
            Some(expected)
        );
    }
    let mut nonpremium = host(rows(), &[("constant(\"ko.premium\")", "0")]);
    assert_eq!(price(&mut nonpremium, ints([("price", 101)])), Some(16));
    // KOP-361: with `accounts`, the premium divisor only for an account with premium.
    let mut accounts = host(rows(), &[("constant(\"ko.premium\")", "2")]);
    let sale = |host: &mut ScriptHost, premium: i64| {
        call(
            host,
            "sell_price",
            &[
                entity([("premium", Value::Int(premium))]),
                ints([("price", 101)]),
                instance(0),
            ],
        )
        .as_int()
    };
    assert_eq!(
        (sale(&mut accounts, 1), sale(&mut accounts, 0)),
        (Some(25), Some(16))
    );
    let mut flag = host(rows(), &[("constant(\"ko.sale_rule\")", "1")]);
    assert_eq!(price(&mut flag, ints([("id", 2)])), Some(2));
    // Without a price row the flag is `ko_sale`.
    assert_eq!(price(&mut flag, ints([("id", 3), ("ko_sale", 1)])), Some(1));
    // KOP-123: coin entries (currency 0) are taxed for flag 0, from an explicit untaxed price or P; national-point
    // entries keep their explicit price. Item 3 has no price row, so `ko_sale` is the flag.
    for (id, sale, currency, explicit, tax, expected) in [
        (1, 0, 0, Value::Nil, 10, 111),
        (2, 0, 0, Value::Nil, 10, 101),
        (1, 0, 0, Value::Int(56), 10, 61),
        (1, 0, 1, Value::Int(56), 10, 56),
        (1, 0, 0, Value::Nil, -100, 0),
        (3, 0, 0, Value::Nil, 10, 111),
        (3, 1, 0, Value::Nil, 10, 101),
    ] {
        let entry = Value::record([
            ("shop", Value::Int(1)),
            ("item", Value::Int(id)),
            ("page", Value::Int(0)),
            ("place", Value::Int(0)),
            ("price", explicit),
            ("restock", Value::Int(0)),
            ("currency", Value::Int(currency)),
        ]);
        assert_eq!(
            call(
                &mut h,
                "buy_price",
                &[
                    entity([]),
                    ints([("id", id), ("price", 101), ("ko_sale", sale)]),
                    entry,
                    Value::Int(tax)
                ]
            )
            .as_int(),
            Some(expected)
        );
    }
    let shop = entity([
        ("id", Value::Int(1)),
        ("currency", Value::Int(0)),
        ("buys", Value::Bool(true)),
        ("pages", Value::Int(12)),
        ("page_size", Value::Int(24)),
        ("grant_state", Value::Int(0)),
        ("grant_lifetime", Value::Int(0)),
    ]);
    // KOP-123: nation → its rate; castle → rate − 10; none → 0.
    let tax =
        |kind: &str, rate| Value::record([("kind", Value::enum_name(kind)), ("rate", Value::Int(rate))]);
    for (kind, rate, expected) in [
        ("nation", 10, 10),
        ("nation", 0, 0),
        ("castle", 10, 0),
        ("castle", 25, 15),
        ("castle", 0, -10),
        ("none", 30, 0),
    ] {
        assert_eq!(
            call(&mut h, "shop_tax", &[entity([]), shop.clone(), tax(kind, rate)]).as_int(),
            Some(expected),
            "{kind} {rate}"
        );
    }

    // With P=100, base ≈43.66 and half durability costs floor(base/4)=10 with premium.
    // B=10000 gives base ≈1906.46, hence floor(base/4)=476.
    let repair = |host: &mut ScriptHost, item, durability| {
        call(
            host,
            "repair_price",
            &[entity([]), item, instance(durability), Value::Int(100)],
        )
        .as_int()
    };
    let item = ints([("price", 100), ("durability_max", 100), ("id", 1)]);
    assert_eq!(repair(&mut h, item.clone(), 50), Some(10));
    assert_eq!(repair(&mut h, item.clone(), 100), Some(0));
    // KOP-123 (Q-2025): a durability above the maximum quotes 0 until the engine's quote is signed; then stock's
    // signed price, truncated toward zero (base × −0.5 × 0.5 ≈ −10.9 → −10).
    assert_eq!(repair(&mut h, item.clone(), 150), Some(0));
    // The signed quote is checked against the fixture's signed signature, which the engine's takes in Q-2025.
    let mut signed = host_with_fixture_signature(
        rows(),
        &[("constant(\"ko.repair_signed\")", "1")],
        Some("repair_price"),
    );
    assert_eq!(repair(&mut signed, item.clone(), 150), Some(-10));
    assert_eq!(repair(&mut signed, item.clone(), 50), Some(10));
    assert_eq!(repair(&mut signed, item.clone(), 100), Some(0));
    assert_eq!(repair(&mut nonpremium, item.clone(), 50), Some(21));
    let mut server = host(rows(), &[("constant(\"ko.repair_rule\")", "1")]);
    assert_eq!(repair(&mut server, item, 50), Some(476));
    // With no price row the server formula uses P.
    let unlisted = ints([("price", 100), ("durability_max", 100), ("id", 3)]);
    assert_eq!(repair(&mut server, unlisted, 50), Some(10));
    for (maximum, kind, stack, sale) in [
        (0, 0, 0, 0),
        (1, 0, 0, 0),
        (100, 255, 0, 0),
        (100, 0, 1, 0),
        (100, 0, 0, 2),
    ] {
        assert_eq!(
            repair(
                &mut h,
                ints([
                    ("price", 100),
                    ("durability_max", maximum),
                    ("kind", kind),
                    ("ko_stack", stack),
                    ("ko_sale", sale)
                ]),
                0
            ),
            Some(0)
        );
    }
    for (zone, fee) in [(110, 10000), (120, 10000), (11, 0), (210, 0)] {
        assert_eq!(
            call(&mut h, "storage_open", &[ints([("zone", zone)])])
                .field("fee")
                .unwrap()
                .as_int(),
            Some(fee)
        );
    }
    for (a, b, za, zb, allowed) in [
        (1, 1, 1, 1, true),
        (1, 2, 1, 1, false),
        (1, 2, 210, 1, true),
        (1, 2, 1, 210, true),
    ] {
        assert_eq!(
            call(
                &mut h,
                "trade_allowed",
                &[
                    ints([("nation", a), ("zone", za)]),
                    ints([("nation", b), ("zone", zb)])
                ]
            )
            .as_bool(),
            Some(allowed)
        );
    }
}

#[test]
fn owner_coins_and_party_shares() {
    let mut h = host(vec![], &[]);
    // The registered drop_money takes a present owner. Test the nil branch
    // against the hand-worked signature as well.
    let mut without_owner = host_with_fixture_signature(vec![], &[], Some("drop_money"));
    let player = |id| ints([("id", id)]);
    let hit = |id: i64, party, damage, distance| {
        Value::record([
            ("id", Value::str(&id.to_string())),
            ("player", player(id)),
            ("party", party),
            ("damage", Value::Int(damage)),
            ("distance", Value::Real(distance)),
        ])
    };
    let loot = |host: &mut ScriptHost, hits: Vec<Value>| {
        call(
            host,
            "loot_owner",
            &[entity([]), Value::Int(0), Value::List(hits), Value::List(vec![])],
        )
    };
    let party = Value::Int(9);
    // KOP-125: party 9 has 10+20=30 damage and wins an equal-damage tie by its first entry, which represents it.
    let winner = loot(
        &mut h,
        vec![
            hit(3, party.clone(), 10, 0.0),
            hit(1, Value::Nil, 30, 1.0),
            hit(4, party.clone(), 20, 2.0),
        ],
    );
    assert_eq!(winner.field("kind").unwrap().as_str(), Some("party"));
    assert_eq!(winner.field("id").unwrap().as_int(), Some(9));
    assert_eq!(winner.field("representative").unwrap().as_str(), Some("3"));
    let winner = loot(&mut h, vec![hit(1, Value::Nil, 30, 50.9)]);
    assert_eq!(winner.field("kind").unwrap().as_str(), Some("character"));
    assert_eq!(winner.field("id").unwrap().as_str(), Some("1"));
    // int(distance) 51 is out of range; so are an entry without a player view, a zero hit and an unknown distance.
    let far = loot(
        &mut h,
        vec![
            hit(3, party.clone(), 10, 0.0),
            hit(1, Value::Nil, 30, 51.0),
            hit(4, party, 20, 2.0),
        ],
    );
    assert_eq!(far.field("id").unwrap().as_int(), Some(9));
    let without_player = Value::record([
        ("id", Value::str("5")),
        ("damage", Value::Int(100)),
        ("distance", Value::Real(1.0)),
    ]);
    let unknown_distance = Value::record([
        ("id", Value::str("6")),
        ("player", player(6)),
        ("damage", Value::Int(100)),
    ]);
    for hits in [
        vec![],
        vec![hit(1, Value::Nil, 0, 1.0)],
        vec![without_player],
        vec![unknown_distance],
    ] {
        assert_eq!(loot(&mut h, hits), Value::Nil);
    }

    for rate in [70, 100] {
        let seed = (0..)
            .find(|&s| Rng::seeded(s).int_in(70, 100) == Some(rate))
            .unwrap();
        // 101 * 70 / 100 truncates to 70. At 100%, 32767 survives and 32768 becomes 32000.
        for (money, expected) in [
            (0, 0),
            (101, 101 * rate / 100),
            (32767, 32767 * rate / 100),
            (32768, if rate == 100 { 32000 } else { 22937 }),
        ] {
            let npc = entity([("template", numbers([("money_min", money)]))]);
            assert_eq!(
                call(&mut h, "drop_money", &[npc.clone(), owner(1), rng(seed)]).as_int(),
                Some(expected)
            );
            assert_eq!(
                without_owner
                    .call("drop_money", &[npc, Value::Nil, rng(seed)])
                    .unwrap()
                    .as_int(),
                Some(0)
            );
        }
    }
    assert_eq!(
        call(&mut h, "drop_rate", &[entity([]), owner(1)]).as_real(),
        Some(1.0)
    );
    // KOP-361: with `ko.premium` `accounts`, a character owner with premium draws at 1.3, and a premium account picks
    // up min(int(a × 1.33), 32,700) when that is more; others and the `all` default are unchanged.
    let mut accounts = host(vec![], &[("constant(\"ko.premium\")", "2")]);
    let premium_owner = || {
        Value::record([
            ("kind", Value::enum_name("character")),
            ("id", Value::str("1")),
            ("representative", Value::str("1")),
            ("nation", Value::Int(0)),
            ("premium", Value::Int(2)),
        ])
    };
    for (host, owner_value, expected) in [
        (&mut accounts, premium_owner(), 1.3),
        (&mut h, premium_owner(), 1.0),
    ] {
        assert_eq!(
            call(host, "drop_rate", &[entity([]), owner_value]).as_real(),
            Some(expected)
        );
    }
    assert_eq!(
        call(&mut accounts, "drop_rate", &[entity([]), owner(1)]).as_real(),
        Some(1.0)
    );
    // Q-2719: with the member counts, a party of three with one premium member draws at 1.1.
    let party = Value::record([
        ("kind", Value::enum_name("party")),
        ("id", Value::Int(7)),
        ("representative", Value::str("1")),
        ("nation", Value::Int(0)),
        ("members", Value::Int(3)),
        ("premium_members", Value::Int(1)),
    ]);
    let rate = call(&mut accounts, "drop_rate", &[entity([]), party])
        .as_real()
        .unwrap();
    assert!((rate - 1.1).abs() < 1e-9, "{rate}");
    let gain = |host: &mut ScriptHost, premium: i64, amount: i64| {
        call(
            host,
            "money_gain",
            &[
                entity([("premium", Value::Int(premium))]),
                Value::enum_name("loot"),
                Value::Int(amount),
            ],
        )
        .as_int()
    };
    for (premium, amount, expected) in [
        (2, 100, 133),
        (2, 1, 1),
        (2, 3, 3),
        (2, 30_000, 32_700),
        (2, 32_700, 32_700),
        (2, 40_000, 40_000),
        (0, 100, 100),
    ] {
        assert_eq!(
            gain(&mut accounts, premium, amount),
            Some(expected),
            "{premium} {amount}"
        );
    }
    assert_eq!(gain(&mut h, 2, 100), Some(100));
    // KOP-125: only members the engine marks eligible (ISV-053) share, by level.
    let member = |id: i64, level, eligible| {
        Value::record([
            ("id", Value::str(&id.to_string())),
            ("level", Value::Int(level)),
            ("eligible", Value::Bool(eligible)),
        ])
    };
    let party = entity([(
        "members",
        Value::List(vec![
            member(1, 1, true),
            member(2, 2, true),
            member(3, 3, false),
            member(4, 4, false),
        ]),
    )]);
    // 11 coins over three levels gives 3 and 7. The eleventh coin is discarded.
    let result = call(&mut h, "party_money_share", &[party, player(1), Value::Int(11)]);
    assert_eq!(
        result,
        Value::List(vec![
            Value::record([("character", Value::str("1")), ("amount", Value::Int(3))]),
            Value::record([("character", Value::str("2")), ("amount", Value::Int(7))]),
        ])
    );
    let empty = Value::List(vec![]);
    assert_eq!(
        call(
            &mut h,
            "party_money_share",
            &[entity([("members", empty.clone())]), player(1), Value::Int(11)]
        ),
        empty
    );
}

// Draw-order tests without an item catalogue: keep the first drawn number whether or not it exists.
const ANY_NUMBER: &[(&str, &str)] = &[
    ("constant(\"ko.production.unknown\") == 1", "true"),
    ("if exists(number) then return number end", "do return number end"),
];

fn production_rows(code: i64, level: i64, kind: &str, numbers: &[i64]) -> Vec<(&'static str, Rows)> {
    let grade = format!("grade_{code}");
    vec![
        (
            "ko/make_grade",
            Rows(vec![(code, Value::map([(grade, Value::Int(1000))]))]),
        ),
        (
            "ko/make_weapon",
            Rows(vec![(level / 10, numbers_row("class_12"))]),
        ),
        (
            "ko/make_defensive",
            Rows(vec![(level / 10, numbers_row("class_7"))]),
        ),
        ("ko/make_code", Rows(vec![(level / 5, numbers_row(kind))])),
        (
            "items",
            Rows(
                numbers
                    .iter()
                    .map(|&number| (number, Value::map([] as [(&str, Value); 0])))
                    .collect(),
            ),
        ),
        // KOP-126: a produced number also needs its MAP-261 `ko/item_combat` row.
        (
            "ko/item_combat",
            Rows(
                numbers
                    .iter()
                    .map(|&number| (number, Value::map([] as [(&str, Value); 0])))
                    .collect(),
            ),
        ),
    ]
}

fn numbers_row(key: &str) -> Value {
    Value::map([(key, Value::Int(1000))])
}

fn produce(host: &mut ScriptHost, code: i64, level: i64, nation: i64, seed: u64) -> Option<i64> {
    call(
        host,
        "produce_item",
        &[
            Value::Int(code),
            ints([("level", level)]),
            owner_of_nation(1, nation),
            rng(seed),
        ],
    )
    .as_int()
}

fn production_seed(family: i64, class_roll: i64, code_roll: i64) -> u64 {
    (0..)
        .find(|&seed| {
            let rng = Rng::seeded(seed);
            let family_roll = rng.int_in(1, 10000).unwrap();
            let grade = rng.int_in(1, 1000).unwrap();
            if family == 1 {
                rng.int_in(1, 10000).unwrap();
            }
            let class = if family == 3 {
                0
            } else {
                rng.int_in(0, 1000).unwrap()
            };
            match family {
                1 => {
                    rng.int_in(1, 10000).unwrap();
                    rng.int_in(1, 10000).unwrap();
                }
                2 => {
                    rng.int_in(0, 10000).unwrap();
                }
                _ => {
                    rng.int_in(0, 10000).unwrap();
                    rng.int_in(1, 10000).unwrap();
                }
            }
            let code = rng.int_in(0, 1000).unwrap();
            grade < 1000 && (family_roll - 1) / 4000 + 1 == family && class < class_roll && code < code_roll
        })
        .unwrap()
}

#[test]
fn production_lookup_and_code_bands_rare() {
    production_lookup_and_code_bands(1..=3);
}

#[test]
fn production_lookup_and_code_bands_magic() {
    production_lookup_and_code_bands(4..=6);
}

#[test]
fn production_lookup_and_code_bands_general() {
    production_lookup_and_code_bands(7..=9);
}

/// One grade code band (Q-1545: each test stays under a second, so the nine codes run as three tests).
fn production_lookup_and_code_bands(codes: std::ops::RangeInclusive<i64>) {
    for code in codes {
        // Different nonzero L5/L10 keys, grade code, family, and code column in one matrix.
        let level = code * 11;
        let family = (code - 1) % 3 + 1;
        let band = ["rare", "magic", "general"][usize::try_from((code - 1) / 3).unwrap()];
        let seed = production_seed(family, 1000, 1000);
        let r = Rng::seeded(seed);
        r.int_in(1, 10000).unwrap();
        r.int_in(1, 1000).unwrap();
        // Weapon class 12 contributes 1,200,000. Armour class 7 contributes 7,000,000.
        // Nation zero adds no A/B to armour. Append the code in tens and grade in units.
        let components = match family {
            1 => {
                let a = [700, 1400, 2100, 2800, 3500, 5500, 6500, 8500, 10000];
                let roll = r.int_in(1, 10000).unwrap();
                let tier = i64::try_from(a.iter().position(|&upper| roll <= upper).unwrap()).unwrap() + 1;
                r.int_in(0, 1000).unwrap();
                101_200_000
                    + tier * 10_000_000
                    + if r.int_in(1, 10000).unwrap() < 5000 {
                        10000
                    } else {
                        50000
                    }
                    + if r.int_in(1, 10000).unwrap() < 5000 {
                        0
                    } else {
                        5_000_000
                    }
            }
            2 => {
                r.int_in(0, 1000).unwrap();
                207_000_000 + (r.int_in(0, 10000).unwrap() / 2000 + 1).min(5) * 1000
            }
            _ => {
                300_000_000
                    + (r.int_in(0, 10000).unwrap() / 2500 + 1).min(4) * 10_000_000
                    + if r.int_in(1, 10000).unwrap() < 5000 {
                        110000
                    } else {
                        150000
                    }
            }
        };
        r.int_in(0, 1000).unwrap();
        let suffix = match (family, band) {
            (3, _) => r.int_in(0, 10).unwrap(),
            (_, "general") => 5,
            (1, "rare") => r.int_in(16, 24).unwrap(),
            (2, "rare") => r.int_in(12, 24).unwrap(),
            (1, _) => r.int_in(6, 15).unwrap(),
            _ => r.int_in(6, 11).unwrap(),
        };
        let expected = components + suffix * 10 + code;
        let mut h = host_with_fixture_signature(production_rows(code, level, band, &[expected]), &[], None);
        let pinned_result = call(
            &mut h,
            "produce_item",
            &[
                Value::Int(code),
                ints([("level", level), ("id", 1)]),
                owner(1),
                rng(seed),
            ],
        );
        assert_eq!(pinned_result.as_int(), Some(expected));
        for missing in [
            "ko/make_grade",
            "ko/make_weapon",
            "ko/make_defensive",
            "ko/make_code",
        ] {
            if (missing == "ko/make_weapon" && family != 1) || (missing == "ko/make_defensive" && family != 2)
            {
                continue;
            }
            let mut rows = production_rows(code, level, band, &[expected]);
            rows.iter_mut()
                .find(|(name, _)| *name == missing)
                .unwrap()
                .1
                .0
                .clear();
            assert_eq!(produce(&mut host(rows, &[]), code, level, 0, seed), None);
        }
        let rows = || production_rows(code, level, band, &[]);
        assert_eq!(produce(&mut host(rows(), &[]), code, level, 0, seed), None);
        let discard = &[("constant(\"ko.production.unknown\") == 1", "true")];
        // KOP-126: `discard` keeps the first number only when it exists.
        assert_eq!(produce(&mut host(rows(), discard), code, level, 0, seed), None);
        let existing = production_rows(code, level, band, &[expected]);
        assert_eq!(
            produce(&mut host(existing, discard), code, level, 0, seed),
            Some(expected)
        );
        // A base or item row without the `ko/item_combat` row is not a full-number match.
        let mut without_combat = production_rows(code, level, band, &[expected]);
        without_combat.retain(|(name, _)| *name != "ko/item_combat");
        assert_eq!(
            produce(&mut host(without_combat, &[]), code, level, 0, seed),
            None
        );
    }
}

#[test]
fn service_and_tooltip() {
    let mut h = host(
        vec![
            (
                "items",
                Rows(vec![
                    (1000, entity([("name", Value::str("ko.item.1000.name"))])),
                    (2000, entity([("name", Value::str("ko.item.2000.name"))])),
                ]),
            ),
            (
                "ko/set_bonuses",
                Rows(vec![(
                    1_110_002,
                    entity([
                        ("name", Value::str("ko.set.1110002.name")),
                        ("bonuses", list(&[3, 5, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0])),
                    ]),
                )]),
            ),
            (
                "ko/set_pieces",
                Rows(vec![
                    (
                        11_100,
                        entity([
                            ("base", Value::Int(1000)),
                            ("wear", Value::Int(7)),
                            ("selfname", Value::Bool(false)),
                        ]),
                    ),
                    (
                        11_101,
                        entity([
                            ("base", Value::Int(2000)),
                            ("wear", Value::Int(9)),
                            ("selfname", Value::Bool(true)),
                        ]),
                    ),
                ]),
            ),
        ],
        &[],
    );
    let piece = || ints([("id", 1001), ("ko_race", 111), ("ko_wear", 7)]);
    let equipment = Value::map([("head", piece())]);
    let tooltip = |host: &mut ScriptHost, item, worn| {
        call(
            host,
            "tooltip_extra",
            &[
                item,
                entity([
                    ("kind", Value::enum_name("inventory")),
                    ("worn", Value::Bool(worn)),
                    (
                        "player",
                        entity([("name", Value::str("Ann")), ("equipment", equipment.clone())]),
                    ),
                ]),
                // KOP-127: MAP-410's set row is the part "line25".
                Value::str("line25"),
            ],
        )
    };
    assert_eq!(tooltip(&mut h, piece(), false), Value::List(vec![]));
    assert_eq!(
        tooltip(&mut h, ints([("id", 4001), ("ko_race", 20)]), true),
        Value::List(vec![])
    );
    // KOP-127: head gives bit 1, so set 111 selects row 1,110,002: bonuses in 51m §3.4.5 order (HP, then
    // defence last), the set name, then one line per wear position, lemon when worn.
    let Value::List(lines) = tooltip(&mut h, piece(), true) else {
        panic!("expected lines")
    };
    let text = |index: usize| lines[index].field("text").unwrap().as_str().unwrap().to_owned();
    let colour = |index: usize| lines[index].field("colour").unwrap().as_int().unwrap();
    let arg = |index: usize, key: &str| lines[index].field("args").and_then(|args| args.field(key));
    assert_eq!(lines.len(), 5);
    assert_eq!((text(0), colour(0)), ("ko.text.4519".into(), 0xFF80FF00));
    assert_eq!(arg(0, "value").and_then(|value| value.as_int()), Some(5));
    assert_eq!(text(1), "ko.text.4526");
    assert_eq!(arg(1, "value").and_then(|value| value.as_int()), Some(3));
    assert_eq!((text(2), colour(2)), ("ko.set.1110002.name".into(), 0xFFCDC300));
    assert_eq!((text(3), colour(3)), ("ko.item.1000.name".into(), 0xFFEAF50C));
    assert_eq!(arg(3, "selfname"), None);
    assert_eq!((text(4), colour(4)), ("ko.item.2000.name".into(), 0xFF969696));
    assert_eq!(
        arg(4, "selfname").and_then(|name| name.as_str().map(str::to_owned)),
        Some("Ann".into())
    );

    let outcome = |host: &mut ScriptHost, key, chance| {
        call(
            host,
            "service_outcome",
            &[
                entity([("key", Value::str(key)), ("id", Value::Int(1))]),
                ints([("id", 1), ("chance", chance), ("cost", 0)]),
                Value::List(vec![]),
                entity([]),
                rng(0),
            ],
        )
        .field("success")
        .unwrap()
        .as_bool()
    };
    let r = Rng::seeded(0);
    // A roll equal to nGenRate fails; raising the threshold by one succeeds.
    let divisor = r.int_in(9000, 10000).unwrap();
    let roll = r.int_in(0, divisor - 1).unwrap();
    assert_eq!(outcome(&mut h, "ko_upgrade", roll * 100), Some(false));
    assert_eq!(outcome(&mut h, "ko_upgrade", (roll + 1) * 100), Some(true));
    assert_eq!(outcome(&mut h, "ko_compound", 0), Some(false));
    assert_eq!(outcome(&mut h, "ko_compound", 1_000_000), Some(true));
    let mut disabled = host(vec![], &[("SERVICES_ENABLED = true", "SERVICES_ENABLED = false")]);
    assert_eq!(outcome(&mut disabled, "ko_upgrade", 1_000_000), Some(false));
}

#[test]
fn production_redraw_and_unmatched_rolls() {
    let seed = production_seed(3, 1000, 1000);
    let expected_rng = Rng::seeded(seed);
    expected_rng.int_in(1, 10000).unwrap();
    expected_rng.int_in(1, 1000).unwrap();
    let draw = || {
        // Accessory A is one of four ten-million increments. B adds 110,000 or 150,000.
        let a = 10_000_000 * (expected_rng.int_in(0, 10000).unwrap() / 2500 + 1).min(4);
        let b = if expected_rng.int_in(1, 10000).unwrap() < 5000 {
            110_000
        } else {
            150_000
        };
        300_000_000 + a + b
    };
    let first = draw();
    expected_rng.int_in(0, 1000).unwrap();
    let suffix = expected_rng.int_in(0, 10).unwrap();
    let (later, _) = (1..32)
        .find_map(|index| {
            let item = draw();
            (item != first).then_some((item, index))
        })
        .unwrap();
    let later = later + suffix * 10 + 1;
    let mut h = host(production_rows(1, 65, "rare", &[later]), &[]);
    assert_eq!(produce(&mut h, 1, 65, 1, seed), Some(later));

    let mut h = host(production_rows(1, 65, "rare", &[]), &[]);
    let rng = Rng::seeded(seed);
    assert_eq!(
        call(
            &mut h,
            "produce_item",
            &[
                Value::Int(1),
                ints([("level", 65)]),
                owner_of_nation(1, 1),
                Value::Rng(rng.clone())
            ]
        ),
        Value::Nil
    );
    let expected = Rng::seeded(seed);
    expected.int_in(1, 10000).unwrap();
    expected.int_in(1, 1000).unwrap();
    expected.int_in(0, 10000).unwrap();
    expected.int_in(1, 10000).unwrap();
    expected.int_in(0, 1000).unwrap();
    expected.int_in(0, 10).unwrap();
    for _ in 1..32 {
        expected.int_in(0, 10000).unwrap();
        expected.int_in(1, 10000).unwrap();
    }
    assert_eq!(rng.next_u64(), expected.next_u64());

    let grade_miss = (0..)
        .find(|&s| {
            let r = Rng::seeded(s);
            r.int_in(1, 10000).unwrap();
            r.int_in(1, 1000) == Some(1000)
        })
        .unwrap();
    for (rows, seed) in [(vec![], seed), (production_rows(1, 65, "rare", &[]), grade_miss)] {
        let mut host = host(rows, &[]);
        let rng = Rng::seeded(seed);
        assert_eq!(
            call(
                &mut host,
                "produce_item",
                &[
                    Value::Int(1),
                    ints([("level", 65)]),
                    owner_of_nation(1, 1),
                    Value::Rng(rng.clone()),
                ]
            ),
            Value::Nil
        );
        let expected = Rng::seeded(seed);
        expected.int_in(1, 10000).unwrap();
        expected.int_in(1, 1000).unwrap();
        assert_eq!(
            rng.next_u64(),
            expected.next_u64(),
            "consume only family and grade"
        );
    }
    let class_miss = (0..)
        .find(|&s| {
            let r = Rng::seeded(s);
            r.int_in(1, 10000).unwrap() <= 4000 && r.int_in(1, 1000).unwrap() < 1000 && {
                r.int_in(1, 10000).unwrap();
                r.int_in(0, 1000).unwrap() == 1000
            }
        })
        .unwrap();
    let discard = &[("constant(\"ko.production.unknown\") == 1", "true")];
    let mut h = host(production_rows(1, 65, "rare", &[]), discard);
    // Grade and class rolls at 1000 miss. Out-of-range codes are rejected before drawing.
    for (code, seed) in [(1, grade_miss), (1, class_miss), (0, seed), (10, seed)] {
        assert_eq!(produce(&mut h, code, 65, 1, seed), None);
    }
    let mut rows = production_rows(1, 65, "rare", &[]);
    rows.iter_mut()
        .find(|(name, _)| *name == "ko/make_code")
        .unwrap()
        .1
        .0[0]
        .1 = numbers([]);
    let mut h = host(rows, ANY_NUMBER);
    // An unmatched code roll still produces an item, with zero in its tens digit.
    assert_eq!(produce(&mut h, 1, 65, 1, seed).unwrap() % 100, 1);
}

#[test]
fn equipment_blockers_and_server_race() {
    let mut h = host(vec![], &[]);
    let item = entity([("slots", list(&[5]))]);
    let occupied = |blocks: &[i64]| Value::map([("left_hand", entity([("blocks", list(blocks))]))]);
    let player = |equipment| {
        entity([
            ("race", Value::Int(1)),
            ("level", Value::Int(20)),
            ("class", Value::Int(101)),
            ("equipment", equipment),
            ("stats", numbers([("int", 10)])),
        ])
    };
    assert_eq!(
        call(
            &mut h,
            "can_equip",
            &[player(occupied(&[5])), item.clone(), Value::Int(5)]
        )
        .as_bool(),
        Some(false)
    );
    let blocking = entity([("slots", list(&[5])), ("blocks", list(&[7]))]);
    assert_eq!(
        call(
            &mut h,
            "can_equip",
            &[player(occupied(&[])), blocking, Value::Int(5)]
        )
        .as_bool(),
        Some(false)
    );

    let empty = player(Value::map([] as [(&str, Value); 0]));
    let sealed = entity([
        ("slots", list(&[5])),
        ("state_flags", Value::List(vec![Value::str("no_equip")])),
    ]);
    assert_eq!(
        call(&mut h, "can_equip", &[empty.clone(), sealed, Value::Int(5)]).as_bool(),
        Some(false)
    );
    // KOP-139 item 11 (Q-1109): int_need = B + A, kind 230 counting A only when negative, 0 when B is 0.
    for (kind, base, ext, expected) in [
        (230, 12, -2, true),
        (230, 12, -1, false),
        (230, 9, 5, true),
        (220, 9, 5, false),
        (220, 0, 50, true),
    ] {
        let armour = entity([
            ("slots", list(&[5])),
            ("kind", Value::Int(kind)),
            ("req_int", Value::Int(99)),
            ("ko_base_int", Value::Int(base)),
            ("ko_ext_int", Value::Int(ext)),
        ]);
        assert_eq!(
            call(&mut h, "can_equip", &[empty.clone(), armour, Value::Int(5)]).as_bool(),
            Some(expected),
            "kind {kind}, B {base}, A {ext}"
        );
    }

    let mut h = host(
        vec![("ko/item_combat", Rows(vec![(1, numbers([("race", 2)]))]))],
        &[("constant(\"ko.equip.server_race\") == 1", "true")],
    );
    let item = entity([
        ("slots", list(&[5])),
        ("id", Value::Int(1)),
        ("ko_race", Value::Int(20)),
    ]);
    assert_eq!(
        call(&mut h, "can_equip", &[empty, item, Value::Int(5)]).as_bool(),
        Some(false)
    );
}

#[test]
fn stock_armour_nation_bands() {
    // Force code 5 (general) and grade 1. Class 7 contributes 7,000,000.
    // For all cases below C=1,000; expected values add A and B from the listed nation band.
    // Exercise the nation bands directly.
    let mut h = host_with_fixture_signature(production_rows(1, 10, "general", &[]), ANY_NUMBER, None);
    for (nation, roll, second, number) in [
        (1, 0..2000, None, 207_011_051),
        (1, 2000..4000, None, 247_021_051),
        (1, 4000..6000, None, 267_031_051),
        (1, 6000..10001, Some(0..5000), 287_021_051),
        (1, 6000..10001, Some(5000..10001), 287_041_051),
        (2, 0..3300, Some(0..3333), 207_111_051),
        (2, 0..3300, Some(3333..6666), 207_121_051),
        (2, 0..3300, Some(6666..10001), 207_131_051),
        (2, 3300..5600, Some(0..5000), 247_121_051),
        (2, 5600..7800, Some(5000..10001), 267_131_051),
        (2, 7800..10001, Some(5000..10001), 287_131_051),
    ] {
        let seed = (0..)
            .find(|&s| {
                let r = Rng::seeded(s);
                if !(4001..=8000).contains(&r.int_in(1, 10000).unwrap())
                    || r.int_in(1, 1000).unwrap() == 1000
                    || r.int_in(0, 1000).unwrap() == 1000
                {
                    return false;
                }
                roll.contains(&r.int_in(0, 10000).unwrap())
                    && second
                        .as_ref()
                        .is_none_or(|range: &Range<i64>| range.contains(&r.int_in(0, 10000).unwrap()))
                    && r.int_in(0, 10000).unwrap() < 2000
                    && r.int_in(0, 1000).unwrap() < 1000
            })
            .unwrap();
        assert_eq!(
            call(
                &mut h,
                "produce_item",
                &[
                    Value::Int(1),
                    ints([("level", 10)]),
                    owner_of_nation(1, nation),
                    rng(seed),
                ]
            )
            .as_int(),
            Some(number)
        );
    }
}

/// KOP-121 and KOP-139 item 11 (Q-831): the shared check values, the shared move check and the form rows of
/// `can_equip`, with forms resolved through `forms.id` (MAP-232).
#[test]
fn check_values_moves_and_form_rows() {
    let forms = Rows(vec![
        (1, ints([("look", 2600)])),
        (2, ints([("look", 30010)])),
        (3, entity([("look", Value::Nil)])),
    ]);
    let mut host = host(vec![("forms", forms)], &[]);
    let character = |class: i64, form: Option<i64>, party: Option<bool>, states: &[&str]| {
        let mut fields = vec![
            ("race", Value::Int(1)),
            ("class", Value::Int(class)),
            ("level", Value::Int(30)),
            ("stats", numbers([("str", 50)])),
            ("equipment", Value::map::<&str>([])),
            ("states", Value::flags(states)),
        ];
        if let Some(form) = form {
            fields.push(("form", Value::Int(form)));
        }
        match party {
            Some(leader) => {
                fields.push(("in_party", Value::Bool(true)));
                fields.push(("party_leader", Value::Bool(leader)));
            }
            None => fields.push(("in_party", Value::Bool(false))),
        }
        entity(fields)
    };
    let values = |host: &mut ScriptHost, character: Value, item: Value| {
        let result = call(host, "item_check_values", &[character, item]);
        ["class_ok", "equip_title", "title_overlap", "bow_only", "int_need"].map(|key| {
            match result.field(key) {
                Some(Value::Int(value)) => value,
                Some(Value::Real(value)) => value as i64,
                other => panic!("{key}: {other:?}"),
            }
        })
    };
    // Class rule: empty list allows anyone; a listed class; any other value compares class code with kind.
    let solo = character(105, None, None, &[]);
    assert_eq!(
        values(&mut host, solo.clone(), entity([("classes", list(&[]))])),
        [1, 128, 0, 0, 0]
    );
    // KOP-139 item 11 (Q-1109): int_need = B + A; kind 230 counts A only when negative.
    for (kind, ext, need) in [(220, 5, 17), (230, 5, 12), (230, -3, 9)] {
        let item = ints([("kind", kind), ("ko_base_int", 12), ("ko_ext_int", ext)]);
        assert_eq!(
            values(&mut host, solo.clone(), item)[4],
            need,
            "kind {kind}, A {ext}"
        );
    }
    assert_eq!(
        values(
            &mut host,
            solo.clone(),
            entity([("ko_class", Value::Int(1)), ("classes", list(&[101, 105, 106]))])
        )[0],
        1
    );
    assert_eq!(
        values(
            &mut host,
            solo.clone(),
            entity([("ko_class", Value::Int(2)), ("classes", list(&[102, 107, 108]))])
        )[0],
        0
    );
    assert_eq!(
        values(&mut host, solo.clone(), ints([("ko_class", 40), ("kind", 5)]))[0],
        1
    );
    assert_eq!(
        values(&mut host, solo.clone(), ints([("ko_class", 40), ("kind", 6)]))[0],
        0
    );
    // Title: solo 128, party leader 64, other member 0; overlap is a bit test against the item's title.
    assert_eq!(
        values(
            &mut host,
            character(105, None, Some(true), &[]),
            ints([("ko_title", 64)])
        )[1..3],
        [64, 1]
    );
    assert_eq!(
        values(
            &mut host,
            character(105, None, Some(false), &[]),
            ints([("ko_title", 64)])
        )[1..3],
        [0, 0]
    );
    // Bow-only look through forms.id; a siege look or a null look is not bow-only.
    for (form, bow_only) in [(Some(1), 1), (Some(2), 0), (Some(3), 0), (Some(9), 0), (None, 0)] {
        assert_eq!(
            values(&mut host, character(105, form, None, &[]), ints([]))[3],
            bow_only,
            "{form:?}"
        );
    }

    let pos =
        |area: i64, index: i64| Value::record([("area", Value::Int(area)), ("index", Value::Int(index))]);
    let moved = |host: &mut ScriptHost, character: Value, base: i64, from: Value, to: Value| {
        let item = ints([("id", base + 1), ("base", base)]);
        match call(host, "can_move", &[character, item, from, to]) {
            Value::Enum(name) => name,
            other => panic!("{other:?}"),
        }
    };
    let plain = character(105, None, None, &[]);
    let disarmed = character(105, None, None, &["disarmed"]);
    let siege = character(105, Some(2), None, &[]);
    assert_eq!(moved(&mut host, plain, 120_050_000, pos(0, 3), pos(1, 5)), "ok");
    assert_eq!(
        moved(&mut host, disarmed.clone(), 120_050_000, pos(0, 3), pos(1, 5)),
        "not_allowed"
    );
    assert_eq!(
        moved(&mut host, disarmed.clone(), 120_050_000, pos(1, 5), pos(4, 0)),
        "not_allowed"
    );
    // Moves leaving the inventory keep their own checks.
    assert_eq!(
        moved(&mut host, disarmed, 120_050_000, pos(0, 3), pos(5, 0)),
        "ok"
    );
    for (base, expected) in [
        (389_083_000, "not_allowed"),
        (389_084_000, "ok"),
        (389_104_000, "ok"),
        (389_105_000, "not_allowed"),
    ] {
        assert_eq!(
            moved(&mut host, siege.clone(), base, pos(0, 0), pos(1, 5)),
            expected,
            "{base}"
        );
    }

    // can_equip: a bow-only look takes only kinds 70 to 79 in either hand, and nothing changes elsewhere.
    let bow = character(105, Some(1), None, &[]);
    for (kind, slot, expected) in [
        (70, 5, true),
        (79, 7, true),
        (11, 5, false),
        (11, 7, false),
        (11, 1, true),
    ] {
        let item = entity([("slots", list(&[slot])), ("kind", Value::Int(kind))]);
        assert_eq!(
            call(&mut host, "can_equip", &[bow.clone(), item, Value::Int(slot)]).as_bool(),
            Some(expected),
            "kind {kind} slot {slot}"
        );
    }
    // can_equip applies the class rule through class_ok.
    let item = entity([
        ("slots", list(&[5])),
        ("ko_class", Value::Int(2)),
        ("classes", list(&[102, 107, 108])),
    ]);
    assert_eq!(
        call(&mut host, "can_equip", &[solo, item, Value::Int(5)]).as_bool(),
        Some(false)
    );
}

// TST-044 (Q-1333): KOP-067's stat_point_cost keeps a stored stat at or below 255.
#[test]
fn kop_067_stat_point_cost_stops_at_255() {
    let mut host = host(vec![], &[]);
    let character = |strength| {
        // WLD-110's `base_stats` is a named map: the two free pools plus integer extras, passed as a view.
        entity([(
            "base_stats",
            entity([
                ("str", Value::Int(strength)),
                ("sta", Value::Int(60)),
                ("free_stat_points", Value::Int(10)),
                ("free_skill_points", Value::Int(0)),
            ]),
        )])
    };
    let cost = |host: &mut ScriptHost, strength, points| {
        call(
            host,
            "stat_point_cost",
            &[character(strength), Value::Str("str".into()), Value::Int(points)],
        )
        .as_int()
        .unwrap()
    };
    assert_eq!(cost(&mut host, 254, 1), 1);
    assert_eq!(cost(&mut host, 250, 5), 5);
    assert_eq!(cost(&mut host, 255, 1), 4_294_967_295);
    assert_eq!(cost(&mut host, 253, 3), 4_294_967_295);
}

/// KOP-127 and MAP-410 (Q-1038, Q-1041): `tooltip_extra`'s `line<N>` parts compose 51m §3.4.3's lines from the raw
/// `ko/item_org` and `ko/item_ext` rows: the attack speed band, the extension columns in stock order, the rank and
/// title lines with their `%s` from the raw text table, the requirement colours against the base statistics with
/// the text-4554 suffix and the mage-armour intelligence exception, the set-table lines, the skill line and
/// grade 4 of line 35.
#[test]
fn kop_127_tooltip_parts_compose_51m_lines_from_the_raw_rows() {
    let org = |fields: &[(&'static str, i64)]| {
        entity(fields.iter().map(|&(name, value)| (name, Value::Int(value))))
    };
    let mut h = host(
        vec![
            (
                "ko/item_org",
                Rows(vec![
                    (
                        100_000_000,
                        org(&[
                            ("extension_table", 0),
                            ("wear_position", 1),
                            ("item_kind", 11),
                            ("damage", 10),
                            ("attack_interval", 100),
                            ("weight", 25),
                            ("rank", 1),
                            ("title", 2),
                            ("grade", 0),
                            ("required_strength", 0),
                            ("required_dexterity", 80),
                            ("required_intelligence", 0),
                        ]),
                    ),
                    (
                        200_000_000,
                        org(&[
                            ("extension_table", 0),
                            ("wear_position", 20),
                            ("item_kind", 230),
                            ("damage", 10),
                            ("attack_interval", 100),
                            ("required_intelligence", 50),
                        ]),
                    ),
                    (330_112_000, org(&[("extension_table", 0), ("item_kind", 210)])),
                ]),
            ),
            (
                "ko/item_ext",
                Rows(vec![
                    (
                        5,
                        org(&[
                            ("extension_id", 5),
                            ("variant_kind", 5),
                            ("owning_base_item", 200_000_000),
                            ("skill_or_grade", 500),
                            ("damage", 1),
                            ("attack_interval_percent", 95),
                            ("hit_rate", 3),
                            ("dagger_defence", 2),
                            ("arrow_defence", 4),
                            ("fire_damage", 7),
                            ("bonus_strength", 1),
                            ("bonus_health", 9),
                            ("curse_resistance", 6),
                            ("physical_repel", 8),
                            ("grade_addend", 4),
                            ("required_dexterity", -5),
                        ]),
                    ),
                    (
                        150,
                        org(&[
                            ("extension_id", 150),
                            ("variant_kind", 0),
                            ("attack_interval_percent", 89),
                            ("required_intelligence", -10),
                        ]),
                    ),
                    (146, org(&[("extension_id", 146), ("variant_kind", 8)])),
                ]),
            ),
            (
                "ko/texts",
                Rows(
                    [(4554, "(cut)"), (6804, "Crown"), (6813, "Second")]
                        .map(|(id, text)| (id, entity([("text", Value::str(text))])))
                        .into(),
                ),
            ),
            (
                "ko/set_item",
                Rows(vec![(
                    330_112_146,
                    org(&[
                        ("gold_percent", 3),
                        ("health", 40),
                        ("selector_a", 0),
                        ("value_a", 5),
                        ("selector_b", 2),
                        ("value_b", 7),
                    ]),
                )]),
            ),
            (
                "ko/skill_magic_main",
                Rows(vec![(500, org(&[("class_page", 0)]))]),
            ),
            (
                "skills",
                Rows(vec![(500, entity([("name", Value::str("ko.skill.500"))]))]),
            ),
        ],
        &[],
    );
    let part = |host: &mut ScriptHost, id: i64, player: Value, part: &str| {
        let item = ints([("id", id), ("base", id - id % 1000)]);
        let ctx = entity([
            ("kind", Value::enum_name("inventory")),
            ("worn", Value::Bool(false)),
            ("player", player),
        ]);
        let Value::List(lines) = call(host, "tooltip_extra", &[item, ctx, Value::str(part)]) else {
            panic!("expected lines")
        };
        lines
            .iter()
            .map(|line| {
                let args = line.field("args");
                let arg = |key| args.as_ref().and_then(|args| args.field(key));
                (
                    line.field("text").unwrap().as_str().unwrap().to_owned(),
                    line.field("colour").unwrap().as_int().unwrap(),
                    arg("value").map(|value| {
                        value
                            .as_int()
                            .map_or_else(|| format!("{value:?}"), |v| v.to_string())
                    }),
                    arg("title")
                        .or_else(|| arg("reduce"))
                        .and_then(|text| text.as_str().map(str::to_owned)),
                )
            })
            .collect::<Vec<_>>()
    };
    let solo = || {
        entity([
            ("base_stats", ints([("dex", 60), ("int", 45)])),
            ("in_party", Value::Bool(false)),
        ])
    };
    let line = |text: &str, colour: i64, value: Option<&str>, extra: Option<&str>| {
        (
            text.to_owned(),
            colour,
            value.map(str::to_owned),
            extra.map(str::to_owned),
        )
    };
    const WHITE: i64 = 0xFFFFFFFF;
    const RED: i64 = 0xFFFF3C3C;
    const GREEN: i64 = 0xFF80FF00;
    let item = 100_000_005;
    assert_eq!(
        part(&mut h, item, solo(), "line6"),
        [line("ko.text.4525", WHITE, Some("11"), None)]
    );
    // t = 100 × 95 ÷ 100 = 95 is the speed band of text 4502; wear position 20 shows neither line 6 nor line 7.
    assert_eq!(
        part(&mut h, item, solo(), "line7"),
        [line("ko.text.4502", WHITE, None, None)]
    );
    assert!(part(&mut h, 200_000_150, solo(), "line7").is_empty());
    assert!(part(&mut h, 200_000_150, solo(), "line6").is_empty());
    assert_eq!(
        part(&mut h, item, solo(), "line9"),
        [line("ko.text.4534", WHITE, Some("3"), None)]
    );
    assert!(part(&mut h, item, solo(), "line10").is_empty());
    let weight = part(&mut h, item, solo(), "line11");
    assert_eq!((weight.len(), weight[0].0.as_str()), (1, "ko.text.4553"));
    assert!(weight[0].2.as_deref().unwrap().contains("2.5"), "{weight:?}");
    assert_eq!(
        part(&mut h, item, solo(), "line14"),
        [
            line("ko.text.4530", GREEN, Some("2"), None),
            line("ko.text.4527", GREEN, Some("4"), None)
        ]
    );
    assert_eq!(
        part(&mut h, item, solo(), "line15"),
        [line("ko.text.4508", GREEN, Some("7"), None)]
    );
    // Column 31 (strength) precedes column 36 (health).
    assert_eq!(
        part(&mut h, item, solo(), "line16"),
        [
            line("ko.text.4521", GREEN, Some("1"), None),
            line("ko.text.4519", GREEN, Some("9"), None)
        ]
    );
    assert_eq!(
        part(&mut h, item, solo(), "line17"),
        [line("ko.text.4546", GREEN, Some("6"), None)]
    );
    // Rank 1 shows text 6804; every player's rank is 0 (Q-271), so it is red.
    assert_eq!(
        part(&mut h, item, solo(), "line19"),
        [line("ko.text.4559", RED, None, Some("Crown"))]
    );
    // Title bit 2 is text 6813: red for a solo player (128), white for clan duty 2.
    assert_eq!(
        part(&mut h, item, solo(), "line20"),
        [line("ko.text.4545", RED, None, Some("Second"))]
    );
    let deputy = entity([("clan", ints([("duty", 2)])), ("in_party", Value::Bool(true))]);
    assert_eq!(
        part(&mut h, item, deputy, "line20"),
        [line("ko.text.4545", WHITE, None, Some("Second"))]
    );
    // Dexterity 80 − 5 = 75 with the text-4554 suffix (ext kind 5, a negative adjustment); base 60 is below it.
    assert_eq!(
        part(&mut h, item, solo(), "line21"),
        [line("ko.text.4538", RED, Some("75"), Some("(cut)"))]
    );
    let nimble = entity([("base_stats", ints([("dex", 75)]))]);
    assert_eq!(
        part(&mut h, item, nimble, "line21"),
        [line("ko.text.4538", WHITE, Some("75"), Some("(cut)"))]
    );
    // Mage armour above key 100 counts a negative intelligence adjustment: 50 − 10 = 40, met by 45, no suffix.
    assert_eq!(
        part(&mut h, 200_000_150, solo(), "line21"),
        [line("ko.text.4540", WHITE, Some("40"), Some(""))]
    );
    assert_eq!(
        part(&mut h, item, solo(), "line22"),
        [line("ko.text.4555", GREEN, Some("8"), None)]
    );
    assert_eq!(
        part(&mut h, 330_112_146, solo(), "line23"),
        [line("ko.text.4591", GREEN, Some("5"), None)]
    );
    assert!(part(&mut h, item, solo(), "line23").is_empty());
    // The costume lines: currency (column 18), HP (column 4), then selector B = 2 → text 9610 with its value.
    assert_eq!(
        part(&mut h, 330_112_146, solo(), "line24"),
        [
            line("ko.text.9600", GREEN, Some("3"), None),
            line("ko.text.9602", GREEN, Some("40"), None),
            line("ko.text.9610", GREEN, Some("7"), None),
        ]
    );
    // Owning base item 2… and skill 500 in the client skill table: the skill's name, centred blue.
    let skill = part(&mut h, item, solo(), "line28");
    assert_eq!(skill, [line("ko.skill.500", 0xFF8080FF, None, None)]);
    // Grade 0 + 4 = 4 on ext kind 5 with key 5 (not above 10) is text 4564.
    assert_eq!(
        part(&mut h, item, solo(), "line35"),
        [line("ko.text.4564", GREEN, None, None)]
    );
    assert!(part(&mut h, item, solo(), "").is_empty());
}
