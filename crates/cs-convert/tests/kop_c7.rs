//! Spec 53 §20 – §22 (KOP-263, KOP-265, KOP-282 – KOP-284, KOP-310) against the pinned sandbox with synthetic views and
//! hand-worked values.

use std::sync::Arc;

use cs_script::{HostOptions, ScriptHost, ScriptTable, Side, TableSource, Value, ValueType, View};

#[allow(dead_code)]
#[path = "../src/profile/rules.rs"]
mod rules;

#[path = "common/kop_constants.rs"]
mod kop_constants;

#[derive(Debug, Default)]
struct Tables;

impl TableSource for Tables {
    fn names(&self) -> Vec<String> {
        vec![String::from("ko/constants")]
    }
    fn table(&self, name: &str) -> Option<Arc<dyn ScriptTable>> {
        (name == "ko/constants").then(|| kop_constants::table())
    }
}

/// A host for the familiar, stall, disguise-form, menu and mall rules; `replacements` swap rendered lines that start with the given text.
fn host_with(replacements: &[(&str, &str)]) -> ScriptHost {
    let rules = rules::C7_RULES;
    let sources: Vec<_> = rules
        .iter()
        .map(|rule| {
            rule.render()
                .lines()
                .map(|line| {
                    replacements
                        .iter()
                        .find(|(from, _)| line.starts_with(from))
                        .map_or(line, |&(_, to)| to)
                })
                .collect::<Vec<_>>()
                .join("\n")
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
            .with_side(Side::Server)
            .with_tables(Arc::new(Tables)),
    )
    .unwrap()
}

/// The rendered `ko/constants` lookup line, and a replacement that answers `value` for `name`.
const LOOKUP: &str = "    return tables[\"ko/constants\"]";

fn switch(name: &str, value: i64) -> String {
    format!(
        "    if name == \"{name}\" then return {value} end return tables[\"ko/constants\"]:get(name).value"
    )
}

fn host() -> ScriptHost {
    host_with(&[])
}

fn int(n: i64) -> Value {
    Value::Int(n)
}

fn view(fields: impl IntoIterator<Item = (&'static str, Value)>) -> Value {
    Value::View(View::new(fields.into_iter().collect::<Vec<_>>()))
}

fn player(nation: i64, zone: i64) -> Value {
    view([
        ("kind", Value::enum_name("player")),
        ("nation", int(nation)),
        ("zone", int(zone)),
        ("level", int(60)),
        ("hp_max", int(1000)),
        ("character_id", Value::str("7001")),
    ])
}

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

#[test]
fn kop_263_familiar_experience_next() {
    let mut host = host();
    let kind = view([("id", int(1))]);
    for (level, experience) in [(1, 100), (10, 10_000), (98, 960_400)] {
        let result = call(&mut host, "familiar_experience_next", &[kind.clone(), int(level)]);
        assert_eq!(
            result.as_int().or(result.as_real().map(|r| r as i64)),
            Some(experience),
            "level {level}"
        );
    }
}

#[test]
fn kop_265_familiar_loot_wanted() {
    let mut host = host();
    let owner = player(1, 210);
    let item = |variant: Option<i64>, rarity: i64, stack: i64, price: i64| {
        view([
            ("id", int(100_000)),
            ("variant", variant.map_or(Value::Nil, int)),
            ("rarity", int(rarity)),
            ("ko_stack", int(stack)),
            ("price", int(price)),
        ])
    };
    let filter = |stackable: bool, min_value: i64| {
        Value::record([
            ("stackable", Value::Bool(stackable)),
            ("min_value", int(min_value)),
            ("enabled", Value::Bool(true)),
        ])
    };
    let wanted = |host: &mut ScriptHost, item: Value, filter: Value| {
        call(
            host,
            "familiar_loot_wanted",
            &[owner.clone(), item, int(1), filter],
        ) == Value::Bool(true)
    };
    // No resolved variant: never, even a unique.
    assert!(!wanted(&mut host, item(None, 4, 0, 1_000_000), filter(true, 0)));
    // Rarity 4 always.
    assert!(wanted(
        &mut host,
        item(Some(0), 4, 0, 0),
        filter(false, 1_000_000)
    ));
    // Stackable kinds 1 and 2 when the filter takes stackables; kind 0 does not count.
    assert!(wanted(&mut host, item(Some(0), 1, 1, 0), filter(true, 1_000_000)));
    assert!(wanted(&mut host, item(Some(0), 1, 2, 0), filter(true, 1_000_000)));
    assert!(!wanted(
        &mut host,
        item(Some(0), 1, 2, 0),
        filter(false, 1_000_000)
    ));
    assert!(!wanted(
        &mut host,
        item(Some(0), 1, 0, 0),
        filter(true, 1_000_000)
    ));
    // floor(price ÷ 4) against min_value: 4,003 ÷ 4 = 1,000.
    assert!(wanted(
        &mut host,
        item(Some(0), 1, 0, 4_003),
        filter(false, 1_000)
    ));
    assert!(!wanted(
        &mut host,
        item(Some(0), 1, 0, 3_999),
        filter(false, 1_000)
    ));
}

#[test]
fn kop_282_stall_rules() {
    let mut host = host();
    let seller = player(1, 10);
    let item = view([("id", int(100_000))]);
    let instance = |state: i64| view([("count", int(1)), ("durability", int(0)), ("state", int(state))]);
    for (state, code) in [(0, "ok"), (1, "not_allowed"), (3, "not_allowed")] {
        let result = call(
            &mut host,
            "stall_item_allowed",
            &[seller.clone(), item.clone(), instance(state)],
        );
        assert_eq!(result, Value::enum_name(code), "state {state}");
    }
    assert_eq!(
        call(&mut host, "stall_style", std::slice::from_ref(&seller)).as_int(),
        Some(0)
    );
    let mut wide = host_with(&[(LOOKUP, &switch("ko.stalls.wide_style", 1))]);
    let wide_style = call(&mut wide, "stall_style", std::slice::from_ref(&seller));
    assert!(wide_style.as_int() == Some(1) || wide_style.as_real() == Some(1.0));
    let buy = |host: &mut ScriptHost, buyer: Value, owner: Value| {
        call(host, "stall_buy_allowed", &[buyer, owner]) == Value::Bool(true)
    };
    assert!(buy(&mut host, player(1, 10), player(1, 10)));
    assert!(!buy(&mut host, player(2, 10), player(1, 10)));
    assert!(buy(&mut host, player(2, 210), player(1, 210)));
    assert!(!buy(&mut host, player(2, 210), player(1, 10)));
}

#[test]
fn kop_310_form_choice_allowed() {
    let row = |tag: i64| view([("tag", int(tag)), ("name", Value::str("test.form"))]);
    let allowed = |host: &mut ScriptHost, tag: i64| {
        call(host, "form_choice_allowed", &[player(1, 10), row(tag)]) == Value::Bool(true)
    };
    // Default flag 1: tags 1 and 3 are offered.
    let mut host = host();
    assert!(allowed(&mut host, 1));
    assert!(!allowed(&mut host, 2));
    assert!(allowed(&mut host, 3));
    assert!(!allowed(&mut host, 0));
    assert!(!allowed(&mut host, 4));
    for (flag, tag2, tag3) in [(0, true, false), (2, false, true), (3, false, false)] {
        let mut host = host_with(&[(LOOKUP, &switch("ko.disguise.flag", flag))]);
        assert_eq!(allowed(&mut host, 2), tag2, "flag {flag}");
        assert_eq!(allowed(&mut host, 3), tag3, "flag {flag}");
        assert!(allowed(&mut host, 1), "flag {flag}");
    }
}

fn code_of(result: &Value) -> (String, Option<String>) {
    let code = result
        .field("code")
        .and_then(|code| code.as_str().map(str::to_owned))
        .unwrap_or_default();
    let text = result
        .field("detail")
        .and_then(|detail| detail.field("text"))
        .and_then(|text| text.as_str().map(str::to_owned));
    (code, text)
}

#[test]
fn kop_283_menu_allowed() {
    let character = |level: i64| view([("level", int(level)), ("zone", int(210))]);
    let rental = |kind: i64, menu: i64| {
        view([
            ("kind", Value::enum_name("npc")),
            ("template", view([("type", int(kind)), ("menu", int(menu))])),
        ])
    };
    let menu = |id: i64| {
        view([
            ("id", int(id)),
            (
                "choices",
                Value::List(
                    ["btn_00", "btn_01", "btn_02"]
                        .iter()
                        .map(|control| view([("control", Value::str(control))]))
                        .collect(),
                ),
            ),
        ])
    };
    let check = |host: &mut ScriptHost, level: i64, npc: Value, menu: Value, choice: Option<i64>| {
        code_of(&call(
            host,
            "menu_allowed",
            &[character(level), npc, menu, choice.map_or(Value::Nil, int)],
        ))
    };
    let ok = (String::from("ok"), None);
    let unavailable = (
        String::from("unavailable"),
        Some(String::from("ko.rental.unavailable")),
    );
    let level_max = (
        String::from("requirements"),
        Some(String::from("ko.rental.level_max")),
    );
    let mut host = host();
    // The rental root opens only with `ko.rental.beginner`.
    assert_eq!(check(&mut host, 10, rental(78, 7), menu(7), None), unavailable);
    // Another NPC type, or another menu of the rental NPC, is not checked.
    assert_eq!(check(&mut host, 10, rental(77, 7), menu(7), None), ok);
    assert_eq!(check(&mut host, 10, rental(78, 7), menu(8), None), ok);
    // `btn_01` (choice 1) above level 30 is refused; level 30 and the other choices are not.
    assert_eq!(check(&mut host, 31, rental(78, 7), menu(7), Some(1)), level_max);
    assert_eq!(check(&mut host, 30, rental(78, 7), menu(7), Some(1)), ok);
    assert_eq!(check(&mut host, 60, rental(78, 7), menu(7), Some(0)), ok);
    assert_eq!(check(&mut host, 60, rental(78, 7), menu(7), Some(2)), ok);
    assert_eq!(check(&mut host, 60, rental(78, 7), menu(7), Some(5)), ok);
    let mut beginner = host_with(&[(LOOKUP, &switch("ko.rental.beginner", 1))]);
    assert_eq!(check(&mut beginner, 10, rental(78, 7), menu(7), None), ok);
    assert_eq!(
        check(&mut beginner, 31, rental(78, 7), menu(7), Some(1)),
        level_max
    );
}

#[test]
fn kop_284_mall_open_allowed() {
    let character = |zone: i64, bag_free: Option<i64>| {
        view([
            ("level", int(10)),
            ("zone", int(zone)),
            ("bag_free", bag_free.map_or(Value::Nil, int)),
        ])
    };
    let mut host = host();
    let code = |host: &mut ScriptHost, zone: i64, bag_free: Option<i64>| {
        code_of(&call(host, "mall_open_allowed", &[character(zone, bag_free)])).0
    };
    for zone in [400, 410, 420, 430, 440, 450] {
        assert_eq!(code(&mut host, zone, Some(10)), "unavailable", "zone {zone}");
    }
    for zone in [210, 390, 460, 405] {
        assert_eq!(code(&mut host, zone, Some(10)), "ok", "zone {zone}");
    }
    assert_eq!(code(&mut host, 210, Some(0)), "no_space");
    assert_eq!(code(&mut host, 210, None), "ok");
    // The zone refusal comes first.
    assert_eq!(code(&mut host, 400, Some(0)), "unavailable");
}
