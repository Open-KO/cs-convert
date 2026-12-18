//! MAP-410 and KOP-127 (Q-1038, Q-1041, Q-1580): a synthetic client item through the whole conversion, in process.
//! The written `tooltip.lines` are composed as IWN-051 states: each row's condition and colour rules are the loaded
//! profile's compiled item conditions over the engine's combined item view, each `rule = true` row runs the written
//! `tooltip_extra` chunk in the pinned rule host over the package's compiled tables, and every text is the written
//! string formatted with the pinned formatter.

use std::{collections::BTreeMap, sync::Arc};

use cs_formats::{
    strings::format::{Formatter, Value as Argument},
    table::{self, NoResolver, SourceOptions},
};
use cs_profile::{
    MemorySource,
    engine::items_ui::{Align, Rows},
    items::condition::{Context, Value as Field},
};
use cs_script::{CompiledTables, HostOptions, ScriptHost, Side, Value, View};
use cs_world::items::{ItemAudience, ItemCatalog, ItemProfile, ItemValue, ItemView};
use ko_formats::tbl::{Cell, Column};

use crate::{
    test_support::{Client, convert, tbl, text},
    writer::Package,
};

const RED: u32 = 0xFFFF3C3C;
const WHITE: u32 = 0xFFFFFFFF;

/// The base item table's column types (51g §2.6).
const BASE: [Column; 39] = {
    use Column::{I8, I16, I32, String, U8, U32};
    [
        U32, U8, String, String, U32, U8, U32, U32, U32, U32, U8, U8, U8, U8, U8, I16, I16, I16, I16, I16,
        I32, I32, I16, U8, U32, U32, I8, I8, U8, U8, U8, U8, U8, U8, U8, U8, U8, I32, I16,
    ]
};

/// The extension table's column types (51g §2.7).
const EXTENSION: [Column; 53] = {
    use Column::{I16, String, U8, U32};
    [
        U32, String, U32, String, U32, U32, U32, U8, I16, I16, I16, I16, I16, I16, I16, I16, I16, I16, I16,
        I16, I16, U8, U8, U8, U8, U8, U8, U8, U8, U8, I16, I16, I16, I16, I16, I16, I16, I16, I16, I16, I16,
        I16, I16, U32, U32, I16, I16, I16, I16, I16, I16, I16, I16,
    ]
};

/// A zero cell of `column`'s type.
fn zero(column: Column) -> Cell {
    match column {
        Column::I8 => Cell::I8(0),
        Column::U8 => Cell::U8(0),
        Column::I16 => Cell::I16(0),
        Column::U16 => Cell::U16(0),
        Column::I32 => Cell::I32(0),
        Column::U32 => Cell::U32(0),
        Column::F32 => Cell::F32(0.0),
        Column::F64 => Cell::F64(0.0),
        Column::I64 => Cell::I64(0),
        Column::String => text(""),
    }
}

/// A row of `columns` with the given 1-based stock columns set and every other cell zero or empty.
fn row(columns: &[Column], cells: impl IntoIterator<Item = (usize, Cell)>) -> Vec<Cell> {
    let mut row: Vec<Cell> = columns.iter().copied().map(zero).collect();
    for (column, cell) in cells {
        row[column - 1] = cell;
    }
    row
}

/// Every written string, flattened to its id.
fn strings(package: &Package) -> BTreeMap<String, String> {
    fn flatten(prefix: &str, table: &toml::Table, out: &mut BTreeMap<String, String>) {
        for (key, value) in table {
            let id = if prefix.is_empty() {
                key.clone()
            } else {
                format!("{prefix}.{key}")
            };
            match value {
                toml::Value::String(text) => {
                    out.insert(id, text.clone());
                }
                toml::Value::Table(table) => flatten(&id, table, out),
                _ => {}
            }
        }
    }
    let mut out = BTreeMap::new();
    for id in package.ids().filter(|id| id.as_str().starts_with("strings/")) {
        let table: toml::Table = toml::from_slice(&package.asset(id).unwrap().bytes).unwrap();
        flatten("", &table, &mut out);
    }
    out
}

/// The hovered bag item as IWN-051's row conditions read it (the client's tooltip context): the window kind, the
/// instance's durability and state, the player's values and the combined item columns.
struct Hovered<'a> {
    view: ItemView<'a>,
    durability: i128,
    player: &'a BTreeMap<&'static str, i128>,
}

impl Context for Hovered<'_> {
    fn value(&self, field: &str) -> Option<Field<'_>> {
        match field {
            "ctx" => return Some(Field::Name("inventory")),
            "durability" => return Some(Field::Int(self.durability)),
            "state" => return Some(Field::Int(0)),
            "count" | "expires_in" => return None,
            _ => {}
        }
        if let Some(stat) = field.strip_prefix("player.") {
            return self.player.get(stat).map(|value| Field::Int(*value));
        }
        Some(match self.view.get(field)? {
            ItemValue::Null => Field::Null,
            ItemValue::Bool(value) => Field::Bool(value),
            ItemValue::Int(value) => Field::Int(value.into()),
            ItemValue::UInt(value) => Field::Int(value.into()),
            ItemValue::F32(value) => Field::Float(value.into()),
            ItemValue::F64(value) => Field::Float(value),
            ItemValue::Str(value) | ItemValue::Text(value) | ItemValue::Asset(value) => Field::Name(value),
            ItemValue::Enum { name, .. } => Field::Name(name),
            ItemValue::Flags(flags) => Field::List(flags.names().map(Field::Name).collect()),
            ItemValue::List(values) => Field::List(
                values
                    .into_iter()
                    .map(Field::from_column)
                    .collect::<Option<_>>()?,
            ),
        })
    }
}

/// The view's columns as the rule's `item` (ITM-027).
fn rule_item(view: ItemView<'_>) -> Value {
    let fields = view.columns().filter_map(|(name, value)| {
        let value = match value {
            ItemValue::Bool(value) => Value::Bool(value),
            ItemValue::Int(value) => Value::Int(value),
            ItemValue::UInt(value) => Value::Int(i64::try_from(value).ok()?),
            ItemValue::F32(value) => Value::Real(value.into()),
            ItemValue::F64(value) => Value::Real(value),
            ItemValue::Str(value) | ItemValue::Text(value) | ItemValue::Asset(value) => Value::str(value),
            ItemValue::Enum { name, .. } => Value::enum_name(name),
            _ => return None,
        };
        Some((name.to_owned(), value))
    });
    Value::View(View::new(
        fields.chain([("id".to_owned(), Value::Int(view.id().into()))]),
    ))
}

/// MAP-410 and KOP-127 (Q-1038, Q-1041): the item of Q-1580 in synthetic form (a base row of
/// kind 11 with attack 11, interval 100, reach 10, weight 20, durability 4000 and dexterity 80; a plain extension
/// row with interval percent 100; synthetic texts with the stock format specifiers). A player with base dexterity 60
/// hovering it in the bag gets, in order, the name, the kind, lines 6, 7, 8, 11 and 12 (two lines) and line 21 in red.
#[test]
fn map_410_kop_127_rule_parts_compose_in_line_order_q_1580() {
    let started = std::time::Instant::now();
    let number = 110_410_000_u32;
    let client = Client::new();
    client
        .file(
            "data/item_org_us.tbl",
            tbl(
                &BASE,
                &[row(
                    &BASE,
                    [
                        (1, Cell::U32(number)),
                        (2, Cell::U8(3)),
                        (3, text("Blade")),
                        (11, Cell::U8(11)),
                        (13, Cell::U8(1)),
                        (16, Cell::I16(11)),
                        (17, Cell::I16(100)),
                        (18, Cell::I16(10)),
                        (19, Cell::I16(20)),
                        (20, Cell::I16(4000)),
                        (21, Cell::I32(100)),
                        (33, Cell::U8(80)),
                    ],
                )],
            ),
        )
        .file(
            "data/item_ext_3_us.tbl",
            tbl(
                &EXTENSION,
                &[row(
                    &EXTENSION,
                    [(3, Cell::U32(number)), (10, Cell::I16(100)), (14, Cell::I16(1))],
                )],
            ),
        )
        .file(
            "data/texts_us.tbl",
            tbl(
                &[Column::U32, Column::String],
                &[
                    (2514, "Edge"),
                    (4502, "Pace : Brisk"),
                    (4507, "Span : %.2f"),
                    (4524, "Now D : %d"),
                    (4525, "Power : %d"),
                    (4536, "Top D : %d"),
                    (4538, "Need Agility : %d %s"),
                    (4553, "Mass : %.2f"),
                    (4554, "(Cut)"),
                ]
                .map(|(id, value)| vec![Cell::U32(id), text(value)]),
            ),
        );
    let (package, report) = convert(&client);
    assert!(report.errors.is_empty(), "{:?}", report.errors);

    // The written profile, loaded by the pinned loader with the package's compiled tables.
    let mut source = MemorySource::new().with_deferred_references();
    for id in package.ids() {
        let id = id.as_str();
        if id.starts_with("profile/") || id.ends_with(".cstbl") {
            source.insert(id, package.asset(&id.parse().unwrap()).unwrap().bytes.clone());
        }
    }
    // Each written chunk exports the rule its file names (KOP-120); the profile's rule bindings take that list, and
    // `tooltip_extra`'s own chunk runs in the pinned rule host below.
    let bytes = |id: &str| package.asset(&id.parse().unwrap()).unwrap().bytes.clone();
    let options = SourceOptions::default();
    let items = ItemProfile::load_with_rule_exports(
        &source,
        &cs_profile::engine::profile_schema().unwrap(),
        &cs_profile::engine::engine_tables().unwrap(),
        |_, file, _| {
            let name = file
                .strip_prefix("profile/rules/")
                .and_then(|file| file.strip_suffix(".luau"));
            Ok(name.into_iter().map(str::to_owned).collect())
        },
    )
    .unwrap();
    let profile = items.profile().clone();
    let mut compiled = CompiledTables::new();
    for id in package.ids().map(|id| id.as_str().to_owned()) {
        let Some(name) = id.strip_prefix("tables/").and_then(|id| id.strip_suffix(".toml")) else {
            continue;
        };
        let Some(table_schema) = profile.tables().schema(name) else {
            continue;
        };
        let result =
            table::compile_with_schema(table_schema, &id, &bytes(&id), &NoResolver, &options).unwrap();
        source.insert(cs_profile::compiled_table_id(name), result.bytes.clone());
        compiled.insert(name, table::Table::from_bytes(&result.bytes).unwrap());
    }
    let items_table = cs_profile::compiled_table_id("items");
    compiled.insert(
        "items",
        table::Table::from_bytes(&package.asset(&items_table.parse().unwrap()).unwrap().bytes).unwrap(),
    );
    let catalog = ItemCatalog::open(items, &source, ItemAudience::Server).unwrap();
    let view = catalog.resolve(number).unwrap();

    let rule = "profile/rules/tooltip_extra.luau";
    let chunk = String::from_utf8(package.asset(&rule.parse().unwrap()).unwrap().bytes.clone()).unwrap();
    let signature =
        cs_script::profile::signature(cs_profile::rules::engine_rule("tooltip_extra").unwrap()).unwrap();
    let mut host = ScriptHost::load(
        &[(rule, chunk.as_str())],
        vec![signature],
        HostOptions::default()
            .with_side(Side::Client)
            .with_tables(Arc::new(compiled)),
    )
    .unwrap();

    let strings = strings(&package);
    let formatter = Formatter::new(crate::strings::LANGUAGE);
    let format = |id: &str, args: &dyn Fn(&str) -> Option<Argument<'static>>| {
        let template = strings.get(id).map_or(id, String::as_str);
        formatter.format(template, |name| args(name))
    };
    let player = BTreeMap::from([("level", 1), ("race", 1), ("class", 101), ("money", 0)]);
    let hovered = Hovered {
        view,
        durability: 4000,
        player: &player,
    };
    let rule_ctx = Value::View(View::new([
        ("kind".to_owned(), Value::enum_name("inventory")),
        ("worn".to_owned(), Value::Bool(false)),
        (
            "player".to_owned(),
            Value::View(View::new([
                ("name".to_owned(), Value::str("Ann")),
                ("equipment".to_owned(), Value::map::<String>([])),
                ("base_stats".to_owned(), Value::map([("dex", Value::Int(60))])),
                ("in_party".to_owned(), Value::Bool(false)),
            ])),
        ),
    ]));
    let holds = |condition: &str| {
        condition.trim().is_empty()
            || profile
                .item_conditions()
                .get(condition)
                .unwrap_or_else(|| panic!("{condition} is not compiled"))
                .evaluate(&hovered)
    };
    let name = format(
        view.get("name")
            .and_then(|name| match name {
                ItemValue::Text(id) => Some(id),
                _ => None,
            })
            .unwrap(),
        &|_| None,
    );

    // IWN-051: rows top to bottom, body before tail, each line at its row's place.
    let rows = Rows::from_profile(&profile);
    let mut lines: Vec<(bool, usize, String, u32, Align)> = Vec::new();
    for (index, line) in rows.tooltip_lines.iter().enumerate() {
        // IWN-051 (Q-2019): the extras row adds no line; this item has no seal or familiar rows.
        if line.extras || !holds(&line.when) {
            continue;
        }
        if line.rule {
            let Value::List(extra) = host
                .call(
                    "tooltip_extra",
                    &[rule_item(view), rule_ctx.clone(), Value::str(&line.part)],
                )
                .unwrap()
            else {
                panic!("tooltip_extra returns lines")
            };
            for extra in extra {
                let args = extra.field("args");
                let text = format(extra.field("text").unwrap().as_str().unwrap(), &|key| match args
                    .as_ref()?
                    .field(key)?
                {
                    Value::Int(value) => Some(Argument::Int(value)),
                    Value::Real(value) => Some(Argument::Float(value)),
                    Value::Str(value) => Some(Argument::Text(Box::leak(value.into_boxed_str()))),
                    _ => None,
                });
                let align = if extra.field("align").unwrap().as_str() == Some("left") {
                    Align::Left
                } else {
                    Align::Centre
                };
                let colour = u32::try_from(extra.field("colour").unwrap().as_int().unwrap()).unwrap();
                lines.push((line.tail, index, text, colour, align));
            }
            continue;
        }
        let text = format(&line.text, &|field| match field {
            "name" => Some(Argument::Text(Box::leak(name.clone().into_boxed_str()))),
            "durability" => Some(Argument::UInt(4000)),
            _ => match view.get(field)? {
                ItemValue::UInt(value) => Some(Argument::UInt(value)),
                ItemValue::Int(value) => Some(Argument::Int(value)),
                ItemValue::F32(value) => Some(Argument::Float(value.into())),
                ItemValue::F64(value) => Some(Argument::Float(value)),
                _ => None,
            },
        });
        let colour = line
            .colours
            .iter()
            .find(|rule| rule.when != "default" && holds(&rule.when))
            .or_else(|| line.colours.iter().find(|rule| rule.when == "default"))
            .map_or(WHITE, |rule| rule.colour);
        lines.push((line.tail, index, text, colour, line.align));
    }
    lines.sort_by_key(|&(tail, index, ..)| (tail, index));
    let shown: Vec<_> = lines
        .iter()
        .map(|(_, _, text, colour, _)| (text.as_str(), *colour))
        .collect();
    assert_eq!(
        shown,
        [
            ("Blade", WHITE),
            ("Edge", WHITE),
            ("Power : 11", WHITE),
            ("Pace : Brisk", WHITE),
            ("Span : 1.00", WHITE),
            ("Mass : 2.00", WHITE),
            ("Top D : 4000", WHITE),
            ("Now D : 4000", WHITE),
            ("Need Agility : 80 ", RED),
        ]
    );
    // 51m §3.4.3: the name and kind are centred, the body lines from line 6 on left-aligned.
    let aligns: Vec<_> = lines.iter().map(|line| line.4).collect();
    assert_eq!(&aligns[..2], [Align::Centre, Align::Centre]);
    assert!(aligns[2..].iter().all(|align| *align == Align::Left));
    // A guard against a pathologically slow conversion or rule run, not a performance target: the test times a whole
    // debug-build conversion and the engine's rule run, which take well under a second alone but several times that
    // beside a parallel test run on a busy machine.
    assert!(started.elapsed().as_secs_f64() < 10.0, "{:?}", started.elapsed());
}
