//! `ko/constants` (KOP-040, Q-801) as rules see it: the converter's own schema (a `string` key `name`, an `f64`
//! `value`) and rows, written through the real table writer and read through `cs-script`'s `CompiledTable`
//! (TST-007, Q-1545).

use std::sync::{Arc, OnceLock};

use cs_formats::table::{
    ColumnDef, FloatType, NoResolver, RowInput, ScalarType, Schema, Table, TableBuilder,
};
use cs_script::{CompiledTable, ScriptTable};

/// The compiled `ko/constants` table, built once per test binary.
pub fn table() -> Arc<dyn ScriptTable> {
    static TABLE: OnceLock<Arc<CompiledTable>> = OnceLock::new();
    let table = TABLE.get_or_init(|| {
        let schema = Schema::new(vec![
            ColumnDef::scalar("name", ScalarType::String { max_len: 64 }).key(),
            ColumnDef::scalar("value", ScalarType::float(FloatType::F64)),
        ])
        .expect("ko/constants schema");
        let mut builder = TableBuilder::new(&schema);
        for &(_, name, value) in super::rules::CONSTANTS {
            builder.push_row(
                RowInput::new(name)
                    .with("name", name)
                    .with("value", super::rules::constant_value(name, value)),
            );
        }
        let built = builder.finish(&NoResolver).expect("ko/constants rows");
        Arc::new(CompiledTable::new(
            Table::from_bytes(built.bytes()).expect("ko/constants reads back"),
        ))
    });
    Arc::clone(table) as Arc<dyn ScriptTable>
}
