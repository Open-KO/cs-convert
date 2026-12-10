//! TST-007 (Q-1545): rule tests see their fixture tables as real compiled tables. Rows are written through the
//! real table writer (`TableBuilder`), read back with `Table::from_bytes` and handed to rules through `cs-script`'s
//! own `CompiledTable` adapter, never through a test double of `ScriptTable`.

use std::{
    collections::{BTreeMap, BTreeSet},
    sync::Arc,
};

use cs_formats::table::{InputValue, NoResolver, RowInput, Schema, Table, TableBuilder};
use cs_script::{CompiledTable, ScriptTable, Value};

/// The stored type of a fixture column (or of a list column's items), widened across its rows.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
enum Scalar {
    Bool,
    Int,
    Real,
    Str,
}

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
enum Kind {
    One(Scalar),
    /// A list; `None` while every list seen so far is empty.
    List(Option<Scalar>),
}

fn scalar(table: &str, column: &str, value: &Value) -> Scalar {
    match value {
        Value::Bool(_) => Scalar::Bool,
        Value::Int(_) => Scalar::Int,
        Value::Real(_) => Scalar::Real,
        Value::Str(_) | Value::Enum(_) => Scalar::Str,
        other => panic!("{table}.{column}: a compiled table cell cannot hold {other:?}"),
    }
}

fn widen(table: &str, column: &str, a: Scalar, b: Scalar) -> Scalar {
    match (a, b) {
        (a, b) if a == b => a,
        (Scalar::Int, Scalar::Real) | (Scalar::Real, Scalar::Int) => Scalar::Real,
        (a, b) => panic!("{table}.{column}: mixed types {a:?} and {b:?}"),
    }
}

fn kind(table: &str, column: &str, value: &Value) -> Option<Kind> {
    Some(match value {
        Value::Nil => return None,
        Value::List(items) => Kind::List(
            items
                .iter()
                .map(|item| scalar(table, column, item))
                .reduce(|a, b| widen(table, column, a, b)),
        ),
        other => Kind::One(scalar(table, column, other)),
    })
}

fn merge(table: &str, column: &str, a: Kind, b: Kind) -> Kind {
    match (a, b) {
        (Kind::One(a), Kind::One(b)) => Kind::One(widen(table, column, a, b)),
        (Kind::List(None), Kind::List(b)) => Kind::List(b),
        (Kind::List(a), Kind::List(None)) => Kind::List(a),
        (Kind::List(Some(a)), Kind::List(Some(b))) => Kind::List(Some(widen(table, column, a, b))),
        (a, b) => panic!("{table}.{column}: mixed types {a:?} and {b:?}"),
    }
}

fn one(kind: Scalar, value: &Value) -> InputValue {
    match (kind, value) {
        (Scalar::Bool, Value::Bool(b)) => (*b).into(),
        (Scalar::Int, Value::Int(n)) => InputValue::Int(i128::from(*n)),
        (Scalar::Real, Value::Int(n)) => (*n as f64).into(),
        (Scalar::Real, Value::Real(x)) => (*x).into(),
        (Scalar::Str, Value::Str(s) | Value::Enum(s)) => s.as_str().into(),
        (_, other) => panic!("mixed column types: {other:?}"),
    }
}

fn input(kind: Kind, value: &Value) -> InputValue {
    match (kind, value) {
        (Kind::List(item), Value::List(items)) => InputValue::List(
            items
                .iter()
                .map(|v| one(item.unwrap_or(Scalar::Int), v))
                .collect(),
        ),
        (Kind::One(k), v) => one(k, v),
        (_, other) => panic!("mixed column types: {other:?}"),
    }
}

fn type_name(kind: Scalar) -> &'static str {
    match kind {
        Scalar::Bool => "bool",
        Scalar::Int => "i64",
        Scalar::Real => "f64",
        Scalar::Str => "string",
    }
}

/// A fixture row's fields, by name.
type Fields = Vec<(String, Value)>;

/// The fields of a fixture row: a record, a map or a view.
fn fields(row: &Value) -> Fields {
    match row {
        Value::Record(map) | Value::Map(map) => map.iter().map(|(k, v)| (k.clone(), v.clone())).collect(),
        Value::View(view) => view.fields().map(|(k, v)| (k.to_owned(), v.clone())).collect(),
        other => panic!("a fixture row must be a record, map or view, not {other:?}"),
    }
}

/// Compiles `rows` (key parts, then the row's fields) into a table keyed by `keys`.
///
/// Key columns are `u32` (`i32` when a part is negative), as the converter's `ko/` tables are (TBL-005). Field
/// columns are `i64`, `f64` (when any row holds a real), `string` (text and enum names), `bool` or a `list` of
/// one of these, nullable where a row leaves the field out.
pub fn compile(table: &str, keys: &[&str], rows: &[(Vec<i64>, Value)]) -> Arc<dyn ScriptTable> {
    let rows: Vec<(Vec<i64>, Fields)> = rows
        .iter()
        .map(|(parts, row)| {
            assert_eq!(parts.len(), keys.len(), "{table}: key parts");
            let cells = fields(row)
                .into_iter()
                .filter(|(name, _)| !keys.contains(&name.as_str()))
                .collect();
            (parts.clone(), cells)
        })
        .collect();
    let mut kinds = BTreeMap::<String, Kind>::new();
    let mut present = BTreeMap::<String, usize>::new();
    for (_, cells) in &rows {
        for (name, value) in cells {
            if let Some(k) = kind(table, name, value) {
                let entry = kinds.entry(name.clone()).or_insert(k);
                *entry = merge(table, name, *entry, k);
                *present.entry(name.clone()).or_default() += 1;
            }
        }
    }
    let negative: BTreeSet<usize> = rows
        .iter()
        .flat_map(|(parts, _)| parts.iter().enumerate().filter(|(_, p)| **p < 0).map(|(i, _)| i))
        .collect();
    let mut schema = String::new();
    if keys.len() > 1 {
        let names: Vec<String> = keys.iter().map(|k| format!("{k:?}")).collect();
        schema.push_str(&format!("key = [{}]\n", names.join(", ")));
    }
    for (i, key) in keys.iter().enumerate() {
        let ty = if negative.contains(&i) { "i32" } else { "u32" };
        schema.push_str(&format!("[[column]]\nname = {key:?}\ntype = \"{ty}\"\n"));
        if keys.len() == 1 {
            schema.push_str("key = true\n");
        }
    }
    for (name, k) in &kinds {
        let ty = match *k {
            Kind::One(k) => type_name(k).to_owned(),
            Kind::List(item) => format!("list<{}>", type_name(item.unwrap_or(Scalar::Int))),
        };
        schema.push_str(&format!("[[column]]\nname = {name:?}\ntype = \"{ty}\"\n"));
        if present[name] < rows.len() {
            schema.push_str("nullable = true\n");
        }
    }
    let schema = Schema::from_toml(&schema).unwrap_or_else(|e| panic!("{table}: schema: {e:?}\n{schema}"));
    let mut builder = TableBuilder::new(&schema);
    for (n, (parts, cells)) in rows.iter().enumerate() {
        let mut input_row = RowInput::new(format!("{table} row {n}"));
        for (key, part) in keys.iter().zip(parts) {
            input_row = input_row.with(*key, InputValue::Int(i128::from(*part)));
        }
        for (name, value) in cells {
            if let Some(k) = kinds.get(name)
                && !matches!(value, Value::Nil)
            {
                input_row = input_row.with(name.as_str(), input(*k, value));
            }
        }
        builder.push_row(input_row);
    }
    let built = builder
        .finish(&NoResolver)
        .unwrap_or_else(|e| panic!("{table}: build: {e:?}"));
    let compiled = Table::from_bytes(built.bytes()).unwrap_or_else(|e| panic!("{table}: read: {e:?}"));
    Arc::new(CompiledTable::new(compiled))
}

/// A one-part table keyed `id`.
pub fn by_id(table: &str, rows: impl IntoIterator<Item = (i64, Value)>) -> Arc<dyn ScriptTable> {
    let rows: Vec<_> = rows.into_iter().map(|(id, row)| (vec![id], row)).collect();
    compile(table, &["id"], &rows)
}
