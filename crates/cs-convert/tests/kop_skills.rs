//! KOP-161–176 and SKS-110 against the pinned sandbox with synthetic rows.

use std::{collections::BTreeMap, sync::Arc};

use cs_script::{
    DefaultRule, HostOptions, MAX_SAFE_INTEGER, Rng, RuleSignature, ScriptHost, ScriptTable, Side,
    TableSource, Value, ValueType, View,
};

#[allow(dead_code)]
#[path = "../src/profile/rules.rs"]
mod rules;

#[path = "common/kop_constants.rs"]
mod kop_constants;

#[path = "common/compiled.rs"]
mod compiled;

type Field = (&'static str, ValueType);

fn signature(rule: &rules::Rule) -> RuleSignature {
    let view = || ValueType::OpenView(vec![]);
    let uint = || ValueType::int_range(0, u32::MAX.into());
    let short = || ValueType::int_range(0, u16::MAX.into());
    let wide = || ValueType::int_range(0, MAX_SAFE_INTEGER);
    let signed = || ValueType::int_range(i32::MIN.into(), i32::MAX.into());
    let option = ValueType::optional;
    let real = ValueType::real_range;
    let en = |names: &[&str]| ValueType::Enum(names.iter().map(|name| (*name).into()).collect());
    let str_ty = || ValueType::String { max_len: 4096 };
    let codes = || {
        en(&[
            "ok",
            "unknown",
            "not_known",
            "dead",
            "stunned",
            "silenced",
            "state",
            "busy",
            "cooldown",
            "zone",
            "form",
            "weapon",
            "no_mp",
            "no_hp",
            "no_item",
            "no_target",
            "bad_target",
            "too_far",
            "already",
            "not_allowed",
            "other",
        ])
    };
    let grade = || en(&["miss", "normal", "success", "critical"]);
    let damage = || ValueType::int_range(0, 1_000_000_000);
    let point = || {
        ValueType::record(&[
            ("x", ValueType::real()),
            ("y", ValueType::real()),
            ("z", ValueType::real()),
        ])
    };
    let actors = || {
        vec![
            ("caster", view()),
            ("target", view()),
            ("skill", view()),
            ("effect", view()),
        ]
    };
    let mods = || {
        ValueType::list_max(
            ValueType::record(&[
                ("value", str_ty()),
                ("add", signed()),
                ("percent", ValueType::int_range(0, 10_000)),
            ]),
            16,
        )
    };
    let (inputs, outputs): (Vec<Field>, Vec<Field>) = match rule.name {
        "skill_cost" => (
            vec![("caster", view()), ("skill", view())],
            vec![
                ("mp", uint()),
                ("hp", uint()),
                ("item", option(uint())),
                ("item_count", short()),
                ("on_effect", option(ValueType::Bool)),
                ("at_landing", option(ValueType::Bool)),
            ],
        ),
        "skill_timing" => (
            vec![("caster", view()), ("skill", view())],
            vec![("cast_time", real(0.0, 60.0)), ("cooldown", real(0.0, 86400.0))],
        ),
        "skill_hit" => {
            let mut args = actors();
            args.push(("rng", ValueType::Rng));
            (args, vec![("grade", grade())])
        }
        "skill_damage" => {
            let mut args = actors();
            args.extend([
                ("grade", grade()),
                ("power", option(ValueType::int_range(0, 255))),
                ("rng", ValueType::Rng),
            ]);
            (
                args,
                vec![
                    ("hp", damage()),
                    ("mp", damage()),
                    ("attacker_hp", damage()),
                    ("attacker_mp", damage()),
                    ("defence_wear_amount", option(damage())),
                    ("stun", real(0.0, 60.0)),
                ],
            )
        }
        "skill_heal" => (actors(), vec![("amount", uint())]),
        "skill_flight_speed" => (
            vec![
                ("caster", view()),
                ("skill", view()),
                ("power", option(ValueType::int_range(0, 100))),
            ],
            vec![("speed", real(0.0, 1000.0))],
        ),
        "skill_over_time" => (
            actors(),
            vec![
                ("ticks", ValueType::int_range(1, 10000)),
                ("tick", signed()),
                ("interval", real(0.05, 600.0)),
            ],
        ),
        "status_values" => (
            actors(),
            vec![("duration", real(-1.0, 604800.0)), ("mods", mods())],
        ),
        "status_repeat" => (
            vec![
                ("target", view()),
                ("held", ValueType::list_max(view(), 64)),
                ("new", view()),
                ("area", ValueType::Bool),
            ],
            vec![(
                "policy",
                en(&[
                    "replace",
                    "refuse",
                    "refuse_same_kind",
                    "separate",
                    "keep_stronger",
                ]),
            )],
        ),
        "resurrect_vitals" => (
            vec![
                ("target", view()),
                ("caster", view()),
                ("skill", view()),
                ("effect", view()),
            ],
            vec![("hp", uint()), ("mp", uint()), ("experience", wide())],
        ),
        "resurrect_experience" => (vec![("target", view())], vec![("allowed", ValueType::Bool)]),
        "warp_home" => (
            vec![("character", view()), ("rng", ValueType::Rng)],
            vec![("zone", short()), ("point", point())],
        ),
        "skill_points_total" => (vec![("character", view())], vec![("points", short())]),
        "skill_point_spend" => (
            vec![
                ("character", view()),
                ("page", ValueType::int_range(1, 15)),
                ("n", ValueType::int_range(1, 100)),
            ],
            vec![("code", en(&["ok", "refused"]))],
        ),
        "skill_reset_price" => (vec![("character", view())], vec![("price", wide())]),
        "skill_reset_allowed" => (
            vec![("character", view())],
            vec![("code", en(&["ok", "not_allowed"]))],
        ),
        "class_change_offer" => (
            vec![("character", view())],
            vec![
                ("code", en(&["offer", "too_low", "none"])),
                ("classes", ValueType::list_max(short(), 8)),
            ],
        ),
        "relation" => (
            vec![("a", view()), ("b", view())],
            vec![("relation", en(&["self", "friend", "enemy"]))],
        ),
        "skill_check" => (
            vec![
                ("caster", view()),
                ("skill", view()),
                ("target", option(view())),
                ("point", option(point())),
            ],
            vec![("code", codes()), ("detail", option(ValueType::StringId))],
        ),
        "skill_client_check" => (
            vec![
                ("character", view()),
                ("skill", view()),
                ("target", option(view())),
                ("point", option(point())),
                ("stage", str_ty()),
            ],
            vec![
                ("code", codes()),
                ("string", option(ValueType::StringId)),
                ("colour", option(uint())),
            ],
        ),
        "skill_tooltip" => {
            let arg = ValueType::record(&[
                ("number", option(signed())),
                ("item", option(uint())),
                ("string", option(ValueType::StringId)),
            ]);
            let line = ValueType::record(&[
                ("control", str_ty()),
                ("string", str_ty()),
                ("args", ValueType::list(arg)),
            ]);
            (
                vec![("character", view()), ("skill", view())],
                vec![("lines", ValueType::list_max(line, 8))],
            )
        }
        other => panic!("missing signature for {other}"),
    };
    RuleSignature {
        name: rule.name.into(),
        inputs: inputs.into_iter().map(|(name, ty)| (name.into(), ty)).collect(),
        outputs: outputs.into_iter().map(|(name, ty)| (name.into(), ty)).collect(),
        client_side: rule.role() != cs_pack_core::Role::Server,
        default: DefaultRule::constant(Value::Nil),
    }
}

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
    tables.add(
        "ko/magic",
        [
            (
                7,
                numbers([
                    ("magicnum", 7),
                    ("type1", 2),
                    ("type2", 0),
                    ("msp", 17),
                    ("hp", 99),
                ]),
            ),
            (
                8,
                numbers([("magicnum", 8), ("type1", 3), ("type2", 0), ("msp", 0)]),
            ),
        ],
    );
    tables.add(
        "ko/magic_type1",
        [(
            7,
            numbers([
                ("inum", 7),
                ("type", 0),
                ("hitrate", 100),
                ("hit", 150),
                ("adddamage", 9),
            ]),
        )],
    );
    tables.add(
        "ko/magic_type2",
        [(
            7,
            numbers([
                ("inum", 7),
                ("hittype", 2),
                ("hitrate", 100),
                ("adddamage", 150),
                ("needarrow", 1),
            ]),
        )],
    );
    tables.add(
        "ko/magic_type3",
        [
            7, 106820, 206820, 109743, 109756, 110743, 110756, 209743, 209756, 210743, 210756,
        ]
        .map(|id| {
            (
                id,
                numbers([
                    ("inum", id),
                    ("attribute", 3),
                    ("directtype", 1),
                    ("firstdamage", -186),
                ]),
            )
        }),
    );
    tables.add(
        "ko/magic_type4",
        [(
            7,
            numbers([("inum", 7), ("bufftype", 4), ("duration", 25), ("attack", 150)]),
        )],
    );
    tables.add(
        "ko/magic_type5",
        [(
            7,
            numbers([("inum", 7), ("type", 3), ("exprecover", 50), ("needstone", 10)]),
        )],
    );
    tables.add(
        "ko/skill_magic_6",
        [(
            9,
            numbers([
                ("skill_id", 9),
                ("nation", 2),
                ("scroll_count", 2),
                ("allowed_classes", 1101),
            ]),
        )],
    );
    // CONV-070 (Q-2317): a later client's skill that can't be used.
    tables.add(
        "ko/later_unusable",
        [(
            11,
            Value::record([
                ("skill", int(11)),
                ("column", text("class_page")),
                ("value", int(3200)),
            ]),
        )],
    );
    tables.add(
        "ko/skill_magic_7",
        [(7, numbers([("skill_id", 7), ("radius", 10)]))],
    );
    tables.add(
        "ko/magic_type8",
        [(7, numbers([("inum", 7), ("warptype", 1), ("radius", 0)]))],
    );
    tables.add(
        "ko/skill_magic_main",
        [
            // Q-2498: a base skill and a master tree skill of the same class as 7.
            (19, numbers([("required_level", 10), ("class_page", 1030)])),
            (20, numbers([("required_level", 5), ("class_page", 1038)])),
            (
                7,
                Value::record([
                    ("mana_cost", int(17)),
                    ("weapon_family", int(11)),
                    ("skill_level", int(0)),
                    ("required_level", int(12)),
                    ("class_page", int(1035)),
                    ("requirement", int(1)),
                    ("first_detail_type", int(2)),
                    ("consumed_item", int(370001000)),
                    ("cast_animation", int(12)),
                    ("cast_time", int(30)),
                ]),
            ),
            // KOP-098 (Q-1261): an instant melee skill (first type 1), its `ko_clip_117` twin, and an instant cast
            // without a cast action.
            (
                8,
                numbers([("first_detail_type", 1), ("cast_animation", -1), ("cast_time", 0)]),
            ),
            (
                108575,
                numbers([("first_detail_type", 1), ("cast_animation", -1), ("cast_time", 0)]),
            ),
            (
                9,
                numbers([("first_detail_type", 3), ("cast_animation", 12), ("cast_time", 0)]),
            ),
            // KOP-163 (Q-2375): status skills (first type 4) aimed at an enemy (Moral 7), the caster (1), a party
            // pick (4), around the caster (6) and the ground (10); and a strike with a status (types 1 and 4).
            (
                11,
                numbers([
                    ("first_detail_type", 4),
                    ("second_detail_type", 0),
                    ("target_kind", 7),
                ]),
            ),
            (
                12,
                numbers([
                    ("first_detail_type", 4),
                    ("second_detail_type", 0),
                    ("target_kind", 1),
                ]),
            ),
            (
                13,
                numbers([
                    ("first_detail_type", 4),
                    ("second_detail_type", 0),
                    ("target_kind", 4),
                ]),
            ),
            (
                14,
                numbers([
                    ("first_detail_type", 4),
                    ("second_detail_type", 0),
                    ("target_kind", 6),
                ]),
            ),
            (
                15,
                numbers([
                    ("first_detail_type", 4),
                    ("second_detail_type", 0),
                    ("target_kind", 10),
                ]),
            ),
            (
                16,
                numbers([
                    ("first_detail_type", 1),
                    ("second_detail_type", 4),
                    ("target_kind", 7),
                ]),
            ),
            // KOP-163 (Q-2465): a spell with a flying effect (first type 3) and an arrow with one (2).
            (
                17,
                numbers([("first_detail_type", 3), ("projectile_effect", 191)]),
            ),
            (
                18,
                numbers([("first_detail_type", 2), ("projectile_effect", 191)]),
            ),
            // KOP-170: the special stun ids need their own main rows.
            (106820, Value::record([("skill_level", int(0))])),
            (206820, Value::record([("skill_level", int(0))])),
        ],
    );
    // KOP-170: a player stun also needs the client's type-3 row, of element 3.
    tables.add(
        "ko/skill_magic_3",
        [7, 106820, 206820].map(|id| (id, numbers([("element", 3)]))),
    );
    tables.add(
        "ko/coefficient",
        [(
            101,
            Value::record([("staff", Value::Real(0.125)), ("ac", int(1))]),
        )],
    );
    // WLD-110 keys equipment by slot name; MAP's slot table maps the hand numbers to those names.
    // ITM-001: the tooltip names the consumed item and the stone by their base rows' `name` ids.
    tables.add(
        "items",
        [370001000, 379059000]
            .map(|id| (id, Value::record([("name", text(&format!("items.{id}.name")))])))
            .into_iter()
            // KOP-098: weapons with a reach (MAP-322) and wear position (51g §2.6): a right-hand sword, a
            // two-handed left-hand bow (4) and a left-hand shield (2).
            .chain(
                [(101000000, 0.5, 1), (102000000, 35.0, 4), (103000000, 0.8, 2)].map(|(id, reach, wear)| {
                    (
                        id,
                        Value::record([
                            ("name", text(&format!("items.{id}.name"))),
                            ("reach", Value::Real(reach)),
                            ("ko_wear", int(wear)),
                        ]),
                    )
                }),
            ),
    );
    // The converted skill row: its description is a string id (MAP-481).
    tables.add(
        "skills",
        [(7, Value::record([("description", text("ko.skill_desc.7"))]))],
    );
    tables.add(
        "equipment_slots",
        [
            (5, Value::record([("key", text("right_hand"))])),
            (7, Value::record([("key", text("left_hand"))])),
        ],
    );
    tables.add(
        "ko/item_combat",
        [
            (1, numbers([("kind", 110), ("damage", 30)])),
            (2, numbers([("kind", 20), ("damage", 10)])),
            (3, numbers([("kind", 50), ("damage", 10)])),
            (4, numbers([("cha_b", 4)])),
            (5, numbers([("kind", 71)])),
            (6, numbers([("kind", 22)])),
        ],
    );
    tables.add(
        "ko/skill_magic_1",
        [(
            8,
            numbers([("animation_one_hand", 40), ("animation_two_hand", 41)]),
        )],
    );
    // KOP-098 (Q-1106, Q-1261): MAP-489's strike fractions and spans by (look, clip). TST-007 and TST-044 (Q-1545):
    // a real compiled two-part table read through `cs-script`'s own adapter, the path where compound keys once failed.
    tables.0.insert(
        "ko/cast_strike".into(),
        compiled_cast_strike(&[
            (2, 28, 0.4, 2.0, 0.0),
            (2, 12, 0.6, 1.5, 0.1),
            (900, 4, 0.25, 0.9, 0.0),
            (2, 4, 0.75, 1.0, 0.0),
            (2, 40, 0.5, 0.8, 0.2),
            (2, 41, 0.5, 1.2, 0.0),
            (2, 117, 0.5, 2.5, 0.0),
        ]),
    );
    tables.add(
        "forms",
        [
            (
                500,
                Value::record([("look", int(900)), ("keep_animations", Value::Bool(false))]),
            ),
            (
                501,
                Value::record([("look", int(901)), ("keep_animations", Value::Bool(true))]),
            ),
            (
                502,
                Value::record([("look", int(30010)), ("keep_animations", Value::Bool(false))]),
            ),
        ],
    );
    tables.add("races", [(1, numbers([("looks", 2)]))]);
    tables.add(
        "ko/server_zone",
        [1, 2, 3, 101, 201]
            .map(|id| (id, numbers([("server_zone", id)])))
            .into_iter()
            // KOP-227: CS zone 640 is stock 111, the snow-war zone.
            .chain([(640, numbers([("server_zone", 111)]))]),
    );
    tables.0.insert(
        "class_changes".into(),
        compiled::compile(
            "class_changes",
            &["from", "to"],
            &[
                (vec![101, 105], Value::record([("offered", Value::Bool(true))])),
                (vec![105, 106], Value::record([("offered", Value::Bool(false))])),
            ],
        ),
    );
    tables
}

fn host() -> ScriptHost {
    host_for(Side::Server)
}

fn host_for(side: Side) -> ScriptHost {
    host_with(side, &[])
}

/// KOP-129: the reset rules read `ko.reset_discount` from `ko/constants` into this local when they run.
const DISCOUNT_LINE: &str = "    local discount = constant(\"ko.reset_discount\")";

/// A host whose rendered scripts have each `from` line replaced by `to` (profile values the renderer bakes in).
fn host_with(side: Side, replacements: &[(&str, &str)]) -> ScriptHost {
    host_full(side, replacements, "")
}

/// A server host whose scripts see the WAR-121 realm view `wars` as the Luau table `wars`.
fn host_with_wars(wars: &str) -> ScriptHost {
    host_full(Side::Server, &[], &format!("local wars = {wars}\n"))
}

fn host_full(side: Side, replacements: &[(&str, &str)], prefix: &str) -> ScriptHost {
    let rules = rules::SKILL_RULES;
    let sources: Vec<_> = rules
        .iter()
        .map(|rule| {
            let mut source = format!("{prefix}{}", rule.render());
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
            .map(|rule| match cs_profile::rules::engine_rule(rule.name) {
                Some(registered) => {
                    assert!(rule.registered());
                    cs_script::profile::signature(registered).unwrap()
                }
                None => signature(rule),
            })
            .collect(),
        HostOptions::default()
            .with_side(side)
            .with_tables(Arc::new(tables())),
    )
    .unwrap()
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

fn roll_seed(min: i64, max: i64, expected: i64) -> u64 {
    (0..100_000)
        .find(|&seed| Rng::seeded(seed).int_in(min, max) == Some(expected))
        .unwrap()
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

/// MAP-489's `ko/cast_strike` (keyed `look`, `clip`), compiled through the real table writer and reader and seen
/// through `cs-script`'s `CompiledTable`, as a rule sees it in a release.
fn compiled_cast_strike(rows: &[(u32, u32, f32, f32, f32)]) -> Arc<dyn ScriptTable> {
    use cs_formats::table::{NoResolver, RowInput, Schema, Table, TableBuilder};
    let schema = Schema::from_toml(
        r#"
        key = ["look", "clip"]
        [[column]]
        name = "look"
        type = "u32"
        [[column]]
        name = "clip"
        type = "u32"
        [[column]]
        name = "fraction"
        type = "f32"
        [[column]]
        name = "span"
        type = "f32"
        [[column]]
        name = "blend"
        type = "f32"
        "#,
    )
    .unwrap();
    let mut builder = TableBuilder::new(&schema);
    for (n, &(look, clip, fraction, span, blend)) in rows.iter().enumerate() {
        builder.push_row(
            RowInput::new(format!("row {n}"))
                .with("look", look)
                .with("clip", clip)
                .with("fraction", fraction)
                .with("span", span)
                .with("blend", blend),
        );
    }
    let built = builder.finish(&NoResolver).unwrap();
    let table = Table::from_bytes(built.bytes()).unwrap();
    Arc::new(cs_script::CompiledTable::new(table))
}

fn skill(id: i64) -> Value {
    view([
        ("id", int(id)),
        ("mp_cost", int(8)),
        ("hp_cost", int(12)),
        ("item", int(123)),
        ("item_count", int(2)),
        ("cast_time", int(5)),
        ("cooldown", int(7)),
    ])
}

fn equipment(items: impl IntoIterator<Item = (&'static str, i64, i64)>) -> Value {
    Value::map(items.into_iter().map(|(slot, id, durability)| {
        (
            slot,
            view([
                ("id", int(id)),
                ("durability", int(durability)),
                ("repairable", Value::Bool(false)),
            ]),
        )
    }))
}

fn caster(gear: Value) -> Value {
    view([
        ("kind", text("player")),
        ("level", int(60)),
        ("class", int(103)),
        ("nation", int(1)),
        ("equipment", gear),
        (
            "stats",
            numbers([
                ("attack", 200),
                ("accuracy", 10),
                ("elem_r_kind", 1),
                ("cha_b", 4),
            ]),
        ),
        ("base_values", numbers([("attack", 120), ("cha", 186)])),
        // KOP-161: spells read base charisma from `base_stats`.
        ("base_stats", numbers([("cha", 186)])),
    ])
}

fn player(class: i64) -> Value {
    view([
        ("kind", text("player")),
        ("class", int(class)),
        ("nation", int(1)),
        (
            "stats",
            numbers([
                ("defence", 60),
                ("evasion", 10),
                ("int", 149),
                ("res_fire", 10),
                ("res_cold", 20),
                ("res_lightning", 0),
                ("res_magic", 40),
                ("res_curse", 50),
                ("res_poison", 60),
                ("res_all", 5),
            ]),
        ),
    ])
}

fn npc() -> Value {
    view([
        ("kind", text("npc")),
        (
            "template",
            numbers([
                ("accuracy", 10),
                ("evasion", 10),
                ("defence", 60),
                ("nation", 0),
                ("type", 3),
                ("res_lightning", 40),
            ]),
        ),
    ])
}

fn damage(
    host: &mut ScriptHost,
    caster: &Value,
    target: &Value,
    id: i64,
    effect: Value,
    grade: &str,
    seed: u64,
) -> Value {
    call(
        host,
        "skill_damage",
        &[
            caster.clone(),
            target.clone(),
            skill(id),
            effect,
            Value::enum_name(grade),
            Value::Nil,
            Value::Rng(Rng::seeded(seed)),
        ],
    )
}

fn spell(element: i64, stat: &str, flat: bool) -> Value {
    view([
        ("kind", text("spell")),
        ("element", int(element)),
        ("stat", text(stat)),
        ("ko_flat", Value::Bool(flat)),
        ("amount", int(-186)),
    ])
}

#[test]
fn spell_elements_staff_and_npc_scaling() {
    let mut host = host();
    // KOP-164: the worn `cha_b` (item 4's 4) reaches spells as `base_values.cha_equipment`.
    let worn_charisma = numbers([("attack", 120), ("cha", 186), ("cha_equipment", 4)]);
    let bare = complete_view(
        caster(equipment([("left_ear", 4, 1)])),
        [("base_values", worn_charisma.clone())],
    );
    let staff = complete_view(
        caster(equipment([("right_hand", 1, 1), ("left_ear", 4, 1)])),
        [("base_values", worn_charisma)],
    );
    let broken = caster(equipment([("right_hand", 1, 0)]));
    let occupied = caster(equipment([("right_hand", 1, 1), ("left_hand", 2, 1)]));
    let victim = player(103);
    // h=-186, b=100. KOP-164 (Q-668): R is `res_all` for e=0 and the effective elemental value, which already
    // includes `res_all`, for e=1-6: R=[5,10,20,0,40,50,60]; m=[-167,-164,-158,-171,-147,-142,-138].
    // At r=0, truncate .85*m, subtract 100, then truncate /3.
    let expected = [80, 79, 78, 81, 74, 73, 72];
    for (element, (m, expected)) in (0..=6).zip(
        [-167, -164, -158, -171, -147, -142, -138]
            .into_iter()
            .zip(expected),
    ) {
        let seed = roll_seed(m, 0, 0);
        let effect = spell(element, "hp", false);
        assert_eq!(
            field(
                &damage(&mut host, &bare, &victim, 8, effect.clone(), "normal", seed),
                "hp"
            ),
            expected
        );
        assert_eq!(
            field(
                &damage(&mut host, &occupied, &victim, 8, effect, "normal", seed),
                "hp"
            ),
            expected
        );
    }
    // Fire: d=-239, staff terms 54 and 84. Broken: terms 18 and 28.
    let seed = roll_seed(-164, 0, 0);
    for (actor, loss) in [(&staff, 125), (&broken, 95)] {
        assert_eq!(
            field(
                &damage(
                    &mut host,
                    actor,
                    &victim,
                    8,
                    spell(1, "hp", false),
                    "normal",
                    seed
                ),
                "hp"
            ),
            loss
        );
    }
    // Magic affinity is disabled. Warrior fire resistance is int(10*1.4)=14, m=-162,
    // d=-137-100=-237, so loss=79. Flat and MP hits use the raw loss.
    for (actor, target, effect, min, field_name, loss) in [
        (&staff, victim.clone(), spell(4, "hp", false), -145, "hp", 74),
        (&bare, player(205), spell(1, "hp", false), -162, "hp", 79),
        (&bare, victim.clone(), spell(1, "hp", true), 0, "hp", 186),
        (&bare, victim.clone(), spell(1, "mp", false), 0, "mp", 186),
    ] {
        assert_eq!(
            field(
                &damage(
                    &mut host,
                    actor,
                    &target,
                    8,
                    effect,
                    "normal",
                    roll_seed(min, 0, 0)
                ),
                field_name
            ),
            loss
        );
    }
    // KOP-162 and KOP-164: a buff-10 gain (the engine applies status_values' `ko_spell_cha` mod to `stats`)
    // is subtracted after spell spread. R=10 (Q-668): m=-164, (-139-100-14)/3 gives loss 84.
    // Below charisma 86 there is no charisma bonus: h=-80, m=-70, d=-59, loss 19.
    for (charisma, buff, m, expected) in [(186, 14, -164, 84), (80, 0, -70, 19)] {
        let actor = view([
            ("kind", text("player")),
            ("stats", numbers([("ko_spell_cha", buff)])),
            ("base_stats", numbers([("cha", charisma)])),
        ]);
        assert_eq!(
            field(
                &damage(
                    &mut host,
                    &actor,
                    &victim,
                    8,
                    spell(1, "hp", false),
                    "normal",
                    roll_seed(m, 0, 0)
                ),
                "hp"
            ),
            expected
        );
    }
    // NPC fire target: m=int(186*210/170)=229, R=0, r=0, base=160. Staff adds 54+84.
    let seed = roll_seed(0, 229, 0);
    for (actor, loss) in [(&bare, 160), (&staff, 298)] {
        assert_eq!(
            field(
                &damage(&mut host, actor, &npc(), 8, spell(1, "hp", false), "normal", seed),
                "hp"
            ),
            loss
        );
    }
    let resistant_npc = view([
        ("kind", text("npc")),
        (
            "template",
            numbers([
                ("res_fire", 10),
                ("res_cold", 20),
                ("res_lightning", 30),
                ("res_magic", 40),
                ("res_curse", 50),
                ("res_poison", 60),
            ]),
        ),
    ]);
    // With m=229 and r=0, each resistance changes the roll ceiling and the base independently.
    // For fire d1=int(229-.7*229*10/200)=220 and loss=int(.7*(229-.9*229*10/200))=153.
    for (element, (ceiling, loss)) in (0..=6).zip([
        (229, 160),
        (220, 153),
        (212, 145),
        (204, 138),
        (196, 131),
        (188, 124),
        (180, 117),
    ]) {
        assert_eq!(
            field(
                &damage(
                    &mut host,
                    &bare,
                    &resistant_npc,
                    8,
                    spell(element, "hp", false),
                    "normal",
                    roll_seed(0, ceiling, 0)
                ),
                "hp"
            ),
            loss
        );
    }
    // NPC on player: at grade roll 9001–10000, rate 1 misses. At the normal grade
    // with m=-161 and r=0, no charisma bonus gives int(136/3)=45.
    let miss = roll_seed(1, 10000, 9001);
    assert_eq!(
        field(
            &damage(
                &mut host,
                &npc(),
                &victim,
                8,
                spell(1, "hp", false),
                "normal",
                miss
            ),
            "hp"
        ),
        0
    );
    let hit = (0..100_000)
        .find(|&seed| {
            let rng = Rng::seeded(seed);
            rng.int_in(1, 10000).unwrap() <= 9000 && rng.int_in(-164, 0) == Some(0)
        })
        .unwrap();
    assert_eq!(
        field(
            &damage(
                &mut host,
                &npc(),
                &victim,
                8,
                spell(1, "hp", false),
                "normal",
                hit
            ),
            "hp"
        ),
        // An NPC caster's hit is unscaled: R=10 (Q-668), m=-164, d=int(.85*-164)=-139, loss 46.
        46
    );
}

#[test]
fn strike_grades_hit_kinds_and_stun_bounds() {
    let mut host = host();
    let actor = caster(equipment([]));
    let target = player(103);
    // H0=120, A=100, D=60 and P=150: B=80. Type 1 h=120;
    // type 2 h=180 for kind 1, 120 otherwise. At roll zero, /3 and add 9/3.
    for (kind, h, hp) in [
        (Value::Nil, 120, 43),
        (int(0), 120, 27),
        (int(1), 180, 39),
        (int(2), 120, 27),
    ] {
        let effect = view([
            ("kind", text("strike")),
            ("percent", int(150)),
            ("amount", int(9)),
            ("ko_hit_kind", kind),
        ]);
        assert_eq!(
            field(
                &damage(
                    &mut host,
                    &actor,
                    &target,
                    7,
                    effect.clone(),
                    "normal",
                    roll_seed(0, h, 0)
                ),
                "hp"
            ),
            hp
        );
        assert_eq!(
            field(&damage(&mut host, &actor, &target, 7, effect, "miss", 0), "hp"),
            3
        );
    }
    // PvE uses H=int(120*100/100). B=int(120*200/300)=80. There is no division or flat add.
    for (kind, h, hp) in [
        (Value::Nil, 120, 120),
        (int(0), 120, 72),
        (int(1), 180, 108),
        (int(2), 120, 72),
    ] {
        let effect = view([
            ("kind", text("strike")),
            ("percent", int(150)),
            ("amount", int(9)),
            ("ko_hit_kind", kind),
        ]);
        assert_eq!(
            field(
                &damage(
                    &mut host,
                    &actor,
                    &npc(),
                    7,
                    effect.clone(),
                    "normal",
                    roll_seed(0, h, 0)
                ),
                "hp"
            ),
            hp
        );
        assert_eq!(
            field(&damage(&mut host, &actor, &npc(), 7, effect, "miss", 0), "hp"),
            0
        );
    }
    // With A=150 and H0=120, B=120 on both targets. On the player fire
    // adds int(int(.85*8)*(1+60/60))=12 after two zero rolls, then (120+12)/3=44.
    // Against the NPC the unresisted element adds 10, for 130.
    let buffed = view([
        ("kind", text("player")),
        ("level", int(60)),
        (
            "stats",
            numbers([("attack", 500), ("elem_r_kind", 1), ("elem_r_amount", 10)]),
        ),
        ("base_values", numbers([("attack", 120)])),
        (
            "statuses",
            Value::List(vec![view([
                ("status", text("ko_buff_4")),
                (
                    "mods",
                    // MAP-493: a type-4 buff's attack percent is a mod on `ko_attack_percent`.
                    Value::List(vec![Value::record([
                        ("value", text("ko_attack_percent")),
                        ("percent", int(150)),
                    ])]),
                ),
            ])]),
        ),
    ]);
    let effect = view([("kind", text("strike")), ("percent", int(100))]);
    let two_zeroes = (0..100_000)
        .find(|&seed| {
            let rng = Rng::seeded(seed);
            rng.int_in(0, 120) == Some(0) && rng.int_in(0, 8) == Some(0)
        })
        .unwrap();
    assert_eq!(
        field(
            &damage(
                &mut host,
                &buffed,
                &target,
                7,
                effect.clone(),
                "normal",
                two_zeroes
            ),
            "hp"
        ),
        44
    );
    assert_eq!(
        field(
            &damage(
                &mut host,
                &buffed,
                &npc(),
                7,
                effect,
                "normal",
                roll_seed(0, 120, 0)
            ),
            "hp"
        ),
        130
    );
    for (mode, percent, min, max, roll, grade) in [
        ("absolute", 50, 0, 100, 49, "normal"),
        ("absolute", 50, 0, 100, 50, "miss"),
        ("relative", 100, 1, 10000, 1000, "critical"),
        ("relative", 100, 1, 10000, 9001, "miss"),
        ("always", 0, 0, 100, 100, "normal"),
    ] {
        let effect = view([
            ("kind", text("strike")),
            ("hit_mode", text(mode)),
            ("hit_percent", int(percent)),
        ]);
        let result = call(
            &mut host,
            "skill_hit",
            &[
                actor.clone(),
                target.clone(),
                skill(7),
                effect,
                Value::Rng(Rng::seeded(roll_seed(min, max, roll))),
            ],
        );
        assert_eq!(result.as_str(), Some(grade));
    }
    assert_eq!(
        call(
            &mut host,
            "skill_hit",
            &[
                actor.clone(),
                target.clone(),
                skill(7),
                spell(3, "hp", true),
                Value::Rng(Rng::seeded(0))
            ]
        )
        .as_str(),
        Some("normal")
    );
    // R=0 and c=0: int(149+1)=150, so int(150/30*10)=50. The special IDs also use 50.
    for id in [7, 106820, 206820] {
        for (roll, stun) in [(0, 3), (49, 3), (50, 0), (100, 0)] {
            let effect = view([
                ("kind", text("spell")),
                ("element", int(3)),
                ("amount", int(0)),
                ("ko_flat", Value::Bool(true)),
            ]);
            assert_eq!(
                field(
                    &damage(
                        &mut host,
                        &actor,
                        &target,
                        id,
                        effect,
                        "normal",
                        roll_seed(0, 100, roll)
                    ),
                    "stun"
                ),
                stun
            );
        }
    }
    for id in [109743, 109756, 110743, 110756, 209743, 209756, 210743, 210756] {
        assert_eq!(
            field(
                &damage(
                    &mut host,
                    &actor,
                    &target,
                    id,
                    spell(3, "hp", true),
                    "normal",
                    roll_seed(0, 100, 0)
                ),
                "stun"
            ),
            0
        );
    }
    // NPC R=40: KOP-170 stuns for rand(1..100) < 50-40*40/80 = 30. Flat damage avoids a prior roll.
    for (roll, stun) in [(1, 2), (29, 2), (30, 0), (100, 0)] {
        assert_eq!(
            field(
                &damage(
                    &mut host,
                    &actor,
                    &npc(),
                    7,
                    spell(3, "hp", true),
                    "normal",
                    roll_seed(1, 100, roll)
                ),
                "stun"
            ),
            stun
        );
    }
}

#[test]
fn costs_heals_status_columns_and_death_recovery() {
    let mut host = host();
    let player = caster(equipment([]));
    let npc = npc();
    // KOP-163: mana is the combined row's `mp_cost` (MAP-481 applies the export's override when it writes
    // `skills`). HP applies only at zero mana.
    for (id, mp_cost, mp, hp) in [(7, 17, 17, 0), (8, 0, 0, 12), (99, 8, 8, 0)] {
        let skill = complete_view(skill(id), [("mp_cost", int(mp_cost))]);
        let result = call(&mut host, "skill_cost", &[player.clone(), skill]);
        assert_eq!((field(&result, "mp"), field(&result, "hp")), (mp, hp));
        assert_eq!((field(&result, "item"), field(&result, "item_count")), (123, 2));
    }
    for (actor, cast_time) in [(&player, 5), (&npc, 0)] {
        let timing = call(&mut host, "skill_timing", &[actor.clone(), skill(7)]);
        assert_eq!(
            (field(&timing, "cast_time"), field(&timing, "cooldown")),
            (cast_time, 7)
        );
        assert_eq!(
            call(
                &mut host,
                "skill_heal",
                &[
                    actor.clone(),
                    player.clone(),
                    skill(7),
                    view([("amount", int(25))])
                ]
            )
            .as_int(),
            Some(25)
        );
    }

    // A duration of seven makes three two-second ticks, each +3 from a total of 10.
    // A duration of one still produces one tick. Harmful fire: m=-171 at R=0
    // (caster charisma 186), r=-171, d=-145-51.3-100 truncated in steps gives loss 98.
    let target = view([
        ("kind", text("player")),
        ("class", int(103)),
        ("stats", numbers([])),
    ]);
    for (duration, total, ticks, tick) in [
        (7, 10, 3, 3),
        (1, 10, 1, 10),
        (7, -186, 3, -32),
        (604800, 10, 10000, 0),
    ] {
        let effect = view([
            ("duration", int(duration)),
            ("total", int(total)),
            ("element", int(1)),
        ]);
        let result = call(
            &mut host,
            "skill_over_time",
            &[
                player.clone(),
                target.clone(),
                skill(7),
                effect,
                // The harmful case draws r in [m, 0]; this seed gives r = m = -171.
                Value::Rng(Rng::seeded(roll_seed(-171, 0, -171))),
            ],
        );
        assert_eq!(
            (
                field(&result, "ticks"),
                field(&result, "tick"),
                field(&result, "interval")
            ),
            (ticks, tick, 2)
        );
    }

    let mods = Value::List(vec![Value::record([
        ("value", text("attack")),
        ("add", int(0)),
        ("percent", int(150)),
    ])]);
    let status = call(
        &mut host,
        "status_values",
        &[
            player.clone(),
            target,
            skill(7),
            view([("duration", int(25)), ("mods", mods.clone())]),
        ],
    );
    assert_eq!(field(&status, "duration"), 25);
    assert_eq!(status.field("mods"), Some(mods));

    // 201*50%=100, 101*25%=25, 999*50%=499. At zero HP percent return one HP.
    for (pvp, hp_percent, hp, experience) in [(false, 50, 100, 499), (true, 0, 1, 499)] {
        let target = view([
            ("hp_max", int(201)),
            ("mp_max", int(101)),
            (
                "last_death",
                Value::record([
                    ("experience_loss", int(999)),
                    ("source_kind", if pvp { text("player") } else { Value::Nil }),
                ]),
            ),
        ]);
        let effect = view([
            ("hp_percent", int(hp_percent)),
            ("mp_percent", int(25)),
            ("experience_percent", int(50)),
        ]);
        assert_eq!(
            call(&mut host, "resurrect_experience", std::slice::from_ref(&target)),
            Value::Bool(!pvp)
        );
        let result = call(
            &mut host,
            "resurrect_vitals",
            &[target, player.clone(), skill(7), effect],
        );
        assert_eq!(
            (
                field(&result, "hp"),
                field(&result, "mp"),
                field(&result, "experience")
            ),
            (hp, 25, experience)
        );
    }
}

#[test]
fn repeat_policies_and_nation_relations() {
    let mut host = host();
    let player = player(103);
    let npc = npc();
    let instance = |beneficial| view([("beneficial", Value::Bool(beneficial))]);
    for (target, slot, relation, area, held, policy) in [
        (&player, 4, "friend", false, vec![instance(false)], "refuse"),
        (&player, 4, "self", false, vec![instance(true)], "refuse"),
        (&player, 4, "friend", false, vec![], "replace"),
        (&player, 4, "enemy", false, vec![instance(true)], "replace"),
        (
            &player,
            4,
            "enemy",
            true,
            vec![instance(false), instance(true)],
            "refuse",
        ),
        (&player, 4, "friend", true, vec![instance(true)], "refuse"),
        (&player, 4, "friend", true, vec![instance(false)], "replace"),
        (&npc, 4, "friend", false, vec![instance(true)], "replace"),
        (&npc, 4, "enemy", true, vec![instance(true)], "replace"),
        (&player, 100, "friend", false, vec![instance(true)], "refuse"),
        (&player, 100, "friend", false, vec![], "separate"),
        (&player, 100, "friend", true, vec![instance(true)], "separate"),
        (&player, 100, "enemy", false, vec![instance(true)], "separate"),
        (&player, 200, "friend", false, vec![instance(false)], "separate"),
    ] {
        let new = view([("slot", int(slot)), ("relation", text(relation))]);
        assert_eq!(
            call(
                &mut host,
                "status_repeat",
                &[target.clone(), Value::List(held), new, Value::Bool(area)]
            )
            .as_str(),
            Some(policy)
        );
    }
    let a = view([("kind", text("player")), ("id", int(1)), ("nation", int(1))]);
    let b = view([("kind", text("npc")), ("id", int(2)), ("nation", int(1))]);
    for (other, relation) in [(&a, "self"), (&b, "friend"), (&player, "friend"), (&npc, "enemy")] {
        assert_eq!(
            call(&mut host, "relation", &[a.clone(), other.clone()]).as_str(),
            Some(relation)
        );
    }
}

#[test]
fn skill_points_reset_and_class_offers() {
    let mut host = host();
    // Two points per level over nine. Prices floor (2L)^3.4 to hundreds, then apply the bracket
    // and skill factor. The bases for 9, 10, 29, 30, 59, 60 are 18500, 26500, 990000,
    // 1111000, 11076400, 11727700.
    for (level, points, price) in [
        (9, 0, 11100),
        (10, 2, 15900),
        (29, 40, 594000),
        (30, 42, 1666500),
        (59, 100, 16614600),
        (60, 102, 26387325),
    ] {
        let character = view([("level", int(level))]);
        assert_eq!(
            call(&mut host, "skill_points_total", std::slice::from_ref(&character)).as_int(),
            Some(points)
        );
        assert_eq!(
            call(&mut host, "skill_reset_price", std::slice::from_ref(&character)).as_int(),
            Some(price)
        );
        assert_eq!(
            call(&mut host, "skill_reset_allowed", &[character]).as_str(),
            Some(if level < 10 { "not_allowed" } else { "ok" })
        );
    }
    // Half of 26,387,325 truncates to 13,193,662. Mode 1 discounts only for the last war winner's nation; no
    // war view here, so it charges full price.
    for (mode, price) in [(0, 26387325), (1, 26387325), (2, 13193662)] {
        let line = format!("    local discount = {mode}");
        let mut host = host_with(Side::Server, &[(DISCOUNT_LINE, &line)]);
        let character = view([("level", int(60))]);
        assert_eq!(
            call(&mut host, "skill_reset_price", &[character]).as_int(),
            Some(price)
        );
    }
    // Level 60 allows zero page-8 points. At level 62, one held plus one fits, plus two exceeds.
    for (page, level, n, code) in [
        (8, 60, 1, "refused"),
        (8, 62, 1, "ok"),
        (8, 62, 2, "refused"),
        (7, 10, 2, "ok"),
    ] {
        let character = view([("level", int(level)), ("skill_pages", numbers([("8", 1)]))]);
        assert_eq!(
            call(&mut host, "skill_point_spend", &[character, int(page), int(n)]).as_str(),
            Some(code)
        );
    }
    for (class, level, code, classes) in [
        (101, 9, "too_low", vec![]),
        (105, 9, "too_low", vec![]),
        (105, 10, "none", vec![]),
        (106, 60, "none", vec![]),
        (101, 10, "offer", vec![int(105)]),
        (104, 10, "none", vec![]),
    ] {
        let result = call(
            &mut host,
            "class_change_offer",
            &[view([("class", int(class)), ("level", int(level))])],
        );
        assert_eq!(result.field("kind"), Some(Value::enum_name(code)));
        assert_eq!(result.field("classes"), Some(Value::List(classes)));
    }
}

#[test]
fn server_and_client_checks_and_tooltip() {
    let mut host = host();
    let player = caster(equipment([]));
    let two_hands = caster(equipment([("right_hand", 2, 1), ("left_hand", 1, 1)]));
    let spear = caster(equipment([("right_hand", 3, 1)]));
    // KOP-176: mending needs a broken sale-type-2 item in a mending slot that is not sealed.
    let worn = caster(Value::map([(
        "head",
        view([
            ("id", int(1)),
            ("durability", int(0)),
            ("ko_sale", int(2)),
            ("state", int(0)),
        ]),
    )]));
    let protected = view([("kind", text("player")), ("protected", Value::Bool(true))]);
    let unique = npc();
    for (actor, id, target, code) in [
        (&player, 8, &protected, "bad_target"),
        (&player, 7, &Value::Nil, "no_item"),
        (&player, 1055, &Value::Nil, "weapon"),
        (&two_hands, 2055, &Value::Nil, "ok"),
        (&two_hands, 1056, &Value::Nil, "weapon"),
        (&spear, 2056, &Value::Nil, "ok"),
        (&player, 112771, &unique, "bad_target"),
        (&player, 490215, &Value::Nil, "no_item"),
        (&worn, 490217, &Value::Nil, "ok"),
        (&player, 9, &Value::Nil, "form"),
    ] {
        let result = call(
            &mut host,
            "skill_check",
            &[actor.clone(), skill(id), target.clone(), Value::Nil],
        );
        assert_eq!(result.field("kind"), Some(Value::enum_name(code)));
        if id == 112771 {
            let detail = result.field("detail").unwrap();
            assert_eq!(detail.field("text"), Some(text("ko.extra.unique")));
        }
    }
    let mut host = host_for(Side::Client);
    let denied_class = view([("class", int(103)), ("nation", int(2))]);
    let transformed = view([("class", int(103)), ("form", int(321))]);
    for (actor, id, target, stage, message) in [
        (&player, 500038, &Value::Nil, "pre", "ko.text.7616"),
        (&player, 501011, &Value::Nil, "pre", "ko.text.7680"),
        (&player, 9, &Value::Nil, "pre", "ko.text.1907"),
        (&player, 490216, &Value::Nil, "first", "ko.text.15152"),
        (&player, 7, &Value::Nil, "stones", "ko.text.7606"),
        (&player, 9, &Value::Nil, "gem", "ko.text.7626"),
        (&denied_class, 9, &Value::Nil, "last", "ko.text.4002"),
        (&transformed, 7, &Value::Nil, "last", "ko.text.7650"),
        (&player, 212771, &unique, "last", "ko.extra.unique"),
    ] {
        let result = call(
            &mut host,
            "skill_client_check",
            &[actor.clone(), skill(id), target.clone(), Value::Nil, text(stage)],
        );
        assert_eq!(result.field("text"), Some(text(message)), "{stage} {id}");
    }
    let ok = call(
        &mut host,
        "skill_client_check",
        &[worn, skill(490215), Value::Nil, Value::Nil, text("first")],
    );
    assert_eq!(ok.field("kind"), Some(Value::enum_name("ok")));
    let Value::List(lines) = call(&mut host, "skill_tooltip", &[player, skill(7)]) else {
        panic!("expected tooltip lines");
    };
    assert_eq!(lines.len(), 6);
    for (line, message) in lines.iter().zip([
        "ko.skill_desc.7",
        "ko.text.4323",
        "ko.text.4325",
        "ko.text.4327",
        "ko.text.4329",
        "ko.text.4321",
    ]) {
        assert_eq!(line.field("string"), Some(text(message)));
    }
}

#[test]
fn conv_070_a_later_skill_of_unknown_meaning_is_refused_first() {
    // CONV-070 (Q-2317): a skill `ko/later_unusable` lists is refused `not_allowed` with no text by both rules,
    // before any other check (here a protected target, which would refuse `bad_target`) and at every client stage.
    let mut host = host_for(Side::Server);
    let player = caster(equipment([]));
    let protected = view([("kind", text("player")), ("protected", Value::Bool(true))]);
    for target in [Value::Nil, protected.clone()] {
        let result = call(
            &mut host,
            "skill_check",
            &[player.clone(), skill(11), target, Value::Nil],
        );
        assert_eq!(result.field("kind"), Some(Value::enum_name("not_allowed")));
        assert!(matches!(result.field("detail"), None | Some(Value::Nil)));
    }
    let other = call(
        &mut host,
        "skill_check",
        &[player.clone(), skill(8), protected, Value::Nil],
    );
    assert_eq!(other.field("kind"), Some(Value::enum_name("bad_target")));
    let mut host = host_for(Side::Client);
    for stage in ["pre", "first", "stones", "gem", "last"] {
        let result = call(
            &mut host,
            "skill_client_check",
            &[player.clone(), skill(11), Value::Nil, Value::Nil, text(stage)],
        );
        assert_eq!(
            result.field("kind"),
            Some(Value::enum_name("not_allowed")),
            "{stage}"
        );
        assert!(matches!(result.field("text"), None | Some(Value::Nil)), "{stage}");
    }
}

#[test]
fn kop_227_war_2_accepts_only_skill_490077_and_its_hit_is_ten() {
    // KOP-227 and MAP-645: in zone 640 (stock 111) while war 2 is open only skill 490077 passes `skill_check`,
    // and its initial HP hit is 10 before HP passives.
    let mut open = host_with_wars(r#"{[2]={state="open"}}"#);
    let mut closed = host_with_wars(r#"{[2]={state="closed"}}"#);
    let snow = complete_view(caster(equipment([])), [("zone", int(640))]);
    let elsewhere = caster(equipment([]));
    let kind = |host: &mut ScriptHost, actor: &Value, id: i64| {
        call(
            host,
            "skill_check",
            &[actor.clone(), skill(id), Value::Nil, Value::Nil],
        )
        .field("kind")
        .unwrap()
    };
    assert_eq!(kind(&mut open, &snow, 8), Value::enum_name("zone"));
    assert_ne!(kind(&mut open, &snow, 490077), Value::enum_name("zone"));
    assert_ne!(kind(&mut closed, &snow, 8), Value::enum_name("zone"));
    assert_ne!(kind(&mut open, &elsewhere, 8), Value::enum_name("zone"));

    let target = complete_view(player(101), [("zone", int(640))]);
    let effect = spell(0, "hp", false);
    let hit = |host: &mut ScriptHost, actor: &Value, id: i64| {
        field(
            &damage(host, actor, &target, id, effect.clone(), "normal", 1),
            "hp",
        )
    };
    assert_eq!(hit(&mut open, &snow, 490077), 10);
    assert_ne!(hit(&mut closed, &snow, 490077), 10);
    assert_ne!(hit(&mut open, &elsewhere, 490077), 10);
}

#[test]
fn catapult_flight_speed_follows_the_power_bar() {
    // MAP-646 (51o §8.19): power × 0.1 + 8 m/s with a siege engine's power; the skill's column otherwise.
    let mut host = host();
    let speed = |host: &mut ScriptHost, power: Value| {
        let skill = complete_view(skill(500), [("flight_speed", Value::Real(25.0))]);
        let result = call(host, "skill_flight_speed", &[view([]), skill, power]);
        result
            .as_real()
            .or_else(|| result.as_int().map(|n| n as f64))
            .unwrap()
    };
    assert!((speed(&mut host, int(100)) - 18.0).abs() < 1e-9);
    assert!((speed(&mut host, int(0)) - 8.0).abs() < 1e-9);
    assert!((speed(&mut host, int(55)) - 13.5).abs() < 1e-9);
    assert!((speed(&mut host, Value::Nil) - 25.0).abs() < 1e-9);
}

// TST-044 (Q-1106): KOP-098's `fire_at` is the strike fraction of the caster's cast clip, by look and clip.
#[test]
fn kop_098_fire_at_is_the_cast_clip_strike_point() {
    let mut host = host();
    let fire_at = |host: &mut ScriptHost, actor: Value| {
        // The compiled column is f32 (MAP-489), so compare at a thousandth.
        call(host, "skill_timing", &[actor, skill(7)])
            .field("fire_at")
            .and_then(|value| value.as_real())
            .map(|value| (value * 1000.0).round() / 1000.0)
    };
    let player = |gear: Value, form: Option<i64>| {
        let mut fields = vec![
            ("kind", text("player")),
            ("race", int(1)),
            ("class", int(105)),
            ("equipment", gear),
        ];
        if let Some(form) = form {
            fields.push(("form", int(form)));
        }
        view(fields)
    };
    let bow = || equipment([("right_hand", 5, 100)]);
    // An archery skill (first type 2) with a kind-71 item in hand plays clip 28 on the race's looks row 2.
    assert_eq!(fire_at(&mut host, player(bow(), None)), Some(0.4));
    // Without the item: main column 5, clip 12.
    assert_eq!(fire_at(&mut host, player(equipment([]), None)), Some(0.6));
    // A non-siege form without kept animations: the form's look 900 and clip 4.
    assert_eq!(fire_at(&mut host, player(bow(), Some(500))), Some(0.25));
    // A non-siege form that keeps the caster's animations: looks row 2 and clip 4.
    assert_eq!(fire_at(&mut host, player(bow(), Some(501))), Some(0.75));
    // A siege form plays its own look's main clip; (30010, 28) has no row, so the strike is the clip's end.
    assert_eq!(fire_at(&mut host, player(bow(), Some(502))), Some(1.0));
    // NPCs cast without a delay and report no strike point.
    assert_eq!(fire_at(&mut host, npc()), None);
}

/// KOP-163 (Q-2375): a skill whose only type is 4 and that is aimed at one target pays its mana when the status takes
/// hold (`on_effect`); a party, around-the-caster or ground cast, a skill with another type, and one without a client
/// main row pay at fire.
#[test]
fn kop_163_a_single_target_status_skill_pays_when_it_takes_hold() {
    let mut host = host();
    let player = caster(equipment([]));
    for (id, on_effect) in [
        (11, true),
        (12, true),
        (13, false),
        (14, false),
        (15, false),
        (16, false),
        (7, false),
        (99, false),
    ] {
        let skill = complete_view(skill(id), [("mp_cost", int(30))]);
        let result = call(&mut host, "skill_cost", &[player.clone(), skill]);
        assert_eq!(
            result.field("on_effect").and_then(|value| value.as_bool()),
            Some(on_effect),
            "{id}"
        );
        assert_eq!(field(&result, "mp"), 30, "{id}");
    }
}

/// KOP-163 (Q-2465): a skill with a flying effect pays when the flight lands (`at_landing`), unless it is an arrow
/// (first type 2); a spell without a flight, a melee skill and one without a client main row pay at fire.
#[test]
fn kop_163_a_flying_spell_pays_when_it_lands() {
    let mut host = host();
    let player = caster(equipment([]));
    for (id, at_landing) in [(17, true), (18, false), (9, false), (8, false), (99, false)] {
        let skill = complete_view(skill(id), [("mp_cost", int(30))]);
        let result = call(&mut host, "skill_cost", &[player.clone(), skill]);
        assert_eq!(
            result.field("at_landing").and_then(|value| value.as_bool()),
            Some(at_landing),
            "{id}"
        );
        assert_eq!(field(&result, "mp"), 30, "{id}");
    }
}

/// KOP-098 (Q-2390): a cast with a cast time fires its cast clip's blend later (`fire_delay`, the `ko/cast_strike`
/// row's `blend`); an instant skill, a clip without a row and an NPC have none.
#[test]
fn q_2390_a_cast_fires_its_clip_s_blend_later() {
    let mut host = host();
    let fire_delay = |host: &mut ScriptHost, actor: Value, id: i64, cast_time: f64| {
        let skill = view([
            ("id", int(id)),
            ("mp_cost", int(0)),
            ("hp_cost", int(0)),
            ("item_count", int(1)),
            ("cast_time", Value::Real(cast_time)),
            ("cooldown", int(0)),
        ]);
        let value = call(host, "skill_timing", &[actor, skill])
            .field("fire_delay")
            .and_then(|value| value.as_real())
            .unwrap_or(0.0);
        (value * 1000.0).round() / 1000.0
    };
    let player = |gear: Value| {
        view([
            ("kind", text("player")),
            ("race", int(1)),
            ("class", int(105)),
            ("equipment", gear),
        ])
    };
    // Main column 5, clip 12, blends in for 0.1 s.
    assert_eq!(fire_delay(&mut host, player(equipment([])), 7, 5.0), 0.1);
    // With a crossbow the archery skill plays clip 28, which has no blend.
    assert_eq!(
        fire_delay(&mut host, player(equipment([("right_hand", 5, 100)])), 7, 5.0),
        0.0
    );
    // The same skill without a cast time fires at once.
    assert_eq!(fire_delay(&mut host, player(equipment([])), 7, 0.0), 0.0);
    // An instant melee skill on a blended clip has none either.
    assert_eq!(
        fire_delay(&mut host, player(equipment([("left_hand", 1, 100)])), 8, 0.0),
        0.0
    );
    assert_eq!(fire_delay(&mut host, npc(), 7, 5.0), 0.0);
}

#[test]
fn kop_098_action_time_is_the_rest_of_the_cast_clip() {
    let mut host = host();
    let action_time = |host: &mut ScriptHost, gear: Value, form: Option<i64>, id: i64, cast_time: f64| {
        let mut fields = vec![
            ("kind", text("player")),
            ("race", int(1)),
            ("class", int(105)),
            ("equipment", gear),
        ];
        if let Some(form) = form {
            fields.push(("form", int(form)));
        }
        let skill = view([
            ("id", int(id)),
            ("mp_cost", int(0)),
            ("hp_cost", int(0)),
            ("item_count", int(1)),
            ("cast_time", Value::Real(cast_time)),
            ("cooldown", int(0)),
        ]);
        let value = call(host, "skill_timing", &[view(fields), skill])
            .field("action_time")
            .and_then(|value| value.as_real())
            .unwrap_or(0.0);
        (value * 1000.0).round() / 1000.0
    };
    let none = || equipment([]);
    let bow = || equipment([("right_hand", 5, 100)]);
    let two_handed = || equipment([("right_hand", 6, 100)]);
    let one_handed = || equipment([("left_hand", 1, 100)]);
    // A cast of 5 s (above `stretch_min`) on clip 12 (fire 0.6): the rest of the stretched clip, 5 × 0.4.
    assert_eq!(action_time(&mut host, none(), None, 7, 5.0), 2.0);
    // An archery skill with a crossbow plays clip 28 (fire 0.4): 5 × 0.6.
    assert_eq!(action_time(&mut host, bow(), None, 7, 5.0), 3.0);
    // A cast time at or below `stretch_min` keeps the clip's own span: 1.5 × 0.4.
    assert_eq!(action_time(&mut host, none(), None, 7, 0.05), 0.6);
    // A non-siege form plays clip 4 on its own look 900 (fire 0.25, span 0.9): 5 × 0.75.
    assert_eq!(action_time(&mut host, none(), Some(500), 7, 5.0), 3.75);
    // An instant melee skill: b (41) with a two-handed weapon, a (40) with a one-handed one, the whole span.
    assert_eq!(action_time(&mut host, two_handed(), None, 8, 0.0), 1.2);
    // Q-2390: an instant cast lasts its clip's blend as well, 0.2 + 0.8.
    assert_eq!(action_time(&mut host, one_handed(), None, 8, 0.0), 1.0);
    // No row for a crossbow or an empty hand.
    assert_eq!(action_time(&mut host, bow(), None, 8, 0.0), 0.0);
    assert_eq!(action_time(&mut host, none(), None, 8, 0.0), 0.0);
    // In a non-siege form every melee action plays clip 4.
    assert_eq!(action_time(&mut host, none(), Some(500), 8, 0.0), 0.9);
    // 108575 plays `ko_clip_117` whatever the weapon.
    assert_eq!(action_time(&mut host, none(), None, 108575, 0.0), 2.5);
    // An instant cast that is not melee has no cast action.
    assert_eq!(action_time(&mut host, two_handed(), None, 9, 0.0), 0.0);
    // NPCs have none.
    let npc_time = call(&mut host, "skill_timing", &[npc(), skill(7)]).field("action_time");
    assert!(npc_time.is_none() || npc_time.and_then(|value| value.as_real()) == Some(0.0));
}

// KOP-098 and KOP-102 (51i §4.9): half the radii (a sixth against `marker_class` 1) plus the right-hand item's
// reach, or else a two-handed left-hand item's; a non-siege form uses the inventory hands.
#[test]
fn kop_098_attack_distance_adds_the_weapon_reach() {
    let mut h = host_for(Side::Client);
    let hands = |right: Option<i64>, left: Option<i64>| {
        Value::record([
            ("right", right.map_or(Value::Nil, int)),
            ("left", left.map_or(Value::Nil, int)),
        ])
    };
    let none = || hands(None, None);
    let mut distance =
        |displayed: Value, inventory: Value, form: Option<(i64, bool)>, marker: Option<i64>| {
            let attacker = view([
                ("radius", Value::Real(1.0)),
                ("form", form.map_or(Value::Nil, |(id, _)| int(id))),
                ("form_siege", Value::Bool(form.is_some_and(|(_, siege)| siege))),
                ("hands", displayed),
                ("inventory_hands", inventory),
            ]);
            let target = view([
                ("radius", Value::Real(3.0)),
                (
                    "template",
                    marker.map_or(Value::Nil, |class| view([("marker_class", int(class))])),
                ),
            ]);
            let result = call(&mut h, "attack_distance", &[attacker, target]);
            let metres = result.as_real().or(result.as_int().map(|n| n as f64)).unwrap();
            (metres * 1000.0).round() / 1000.0
        };
    assert_eq!(distance(none(), none(), None, None), 2.0);
    assert_eq!(distance(none(), none(), None, Some(0)), 2.0);
    assert_eq!(distance(none(), none(), None, Some(1)), 0.667);
    // A variant reads its base row's reach.
    assert_eq!(distance(hands(Some(101000005), None), none(), None, None), 2.5);
    assert_eq!(distance(hands(None, Some(102000000)), none(), None, None), 37.0);
    // Only a two-handed left-hand item adds its reach; a right-hand item comes first.
    assert_eq!(distance(hands(None, Some(103000000)), none(), None, None), 2.0);
    assert_eq!(
        distance(hands(Some(101000000), Some(102000000)), none(), None, None),
        2.5
    );
    // A non-siege form strikes with the inventory hands; a siege form with the displayed ones.
    let bow = || hands(None, Some(102000000));
    let sword = || hands(Some(101000000), None);
    assert_eq!(distance(bow(), sword(), Some((5, false)), None), 2.5);
    assert_eq!(distance(bow(), sword(), Some((5, true)), None), 37.0);
}

// KOP-167: a buff of type 10 on a player adds a `ko_spell_cha` mod (percent 100) of
// int(base cha × (ko_magic_attack − 100) ÷ 100); on an NPC, or for another buff type, the mods are the columns'.
#[test]
fn kop_167_type_10_buff_keeps_the_charisma_gain() {
    let mut host = host();
    let mods = Value::List(vec![Value::record([
        ("value", text("attack")),
        ("add", int(0)),
        ("percent", int(100)),
    ])]);
    let player = view([
        ("kind", text("player")),
        ("class", int(103)),
        ("base_stats", numbers([("cha", 186)])),
    ]);
    let effect = |status| {
        view([
            ("duration", int(60)),
            ("status", int(status)),
            ("ko_magic_attack", int(120)),
            ("mods", mods.clone()),
        ])
    };
    let caster = caster(equipment([]));
    let result = call(
        &mut host,
        "status_values",
        &[caster.clone(), player.clone(), skill(7), effect(10)],
    );
    let Some(Value::List(loaded)) = result.field("mods") else {
        panic!("status_values returns mods")
    };
    assert_eq!(loaded.len(), 2);
    let gain = &loaded[1];
    assert_eq!(gain.field("value"), Some(text("ko_spell_cha")));
    // int(186 × 20 ÷ 100) = 37.
    assert_eq!(field(gain, "add"), 37);
    assert_eq!(field(gain, "percent"), 100);
    for (target, status) in [(npc(), 10), (player, 4)] {
        let result = call(
            &mut host,
            "status_values",
            &[caster.clone(), target, skill(7), effect(status)],
        );
        assert_eq!(result.field("mods"), Some(mods.clone()), "status {status}");
    }
}

// KOP-171 and KOP-220 (WAR-121): `ko.reset_discount` mode 1 halves the reset price only for the nation that won
// the last national war, `wars[1].last_winner`.
#[test]
fn kop_171_kop_220_reset_discount_follows_the_last_winner() {
    let line = "    local discount = 1";
    let mut host = host_full(
        Side::Server,
        &[(DISCOUNT_LINE, line)],
        "local wars = {[1]={last_winner=1}}\n",
    );
    for (nation, price) in [(1, 13193662), (2, 26387325)] {
        let character = view([("level", int(60)), ("nation", int(nation))]);
        assert_eq!(
            call(&mut host, "skill_reset_price", &[character]).as_int(),
            Some(price),
            "nation {nation}"
        );
    }
}

/// Q-2498: with the later step's level line named, a skill outside the base tree adds `tip_6`, text 4324 with
/// `tip_2`'s value, 60 more for the master tree and 0 in the ladder forms; a base skill adds none, and the rule as
/// converted (1534's look) writes none at all.
#[test]
fn q_2498_the_required_level_line() {
    let named = [("local LEVEL_LINE = nil", "local LEVEL_LINE = \"tip_6\"")];
    let level_line = |host: &mut ScriptHost, character: &Value, id: i64| {
        let Value::List(lines) = call(host, "skill_tooltip", &[character.clone(), skill(id)]) else {
            panic!("expected tooltip lines");
        };
        let value = |control: &str| {
            lines
                .iter()
                .find(|line| line.field("control") == Some(text(control)))
                .map(|line| {
                    let args = line.field("args").unwrap();
                    (line.field("string").unwrap(), args.field("value"))
                })
        };
        (value("tip_2"), value("tip_6"))
    };
    let player = caster(equipment([]));
    let ladder = view([("class", int(103)), ("form", int(30060))]);
    let mut host = host_with(Side::Client, &named);
    let level = |n: i64| Some((text("ko.text.4324"), Some(int(n))));
    let points = |n: i64| Some((text("ko.text.4325"), Some(int(n))));
    assert_eq!(level_line(&mut host, &player, 19), (level(10), None));
    assert_eq!(level_line(&mut host, &player, 7), (points(12), level(12)));
    assert_eq!(level_line(&mut host, &player, 20), (points(5), level(65)));
    assert_eq!(level_line(&mut host, &ladder, 20), (points(0), level(0)));
    let mut converted = host_for(Side::Client);
    for id in [19, 7, 20] {
        assert_eq!(level_line(&mut converted, &player, id).1, None, "{id}");
    }
}
