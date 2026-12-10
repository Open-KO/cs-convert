//! MAP-420, MAP-480 and MAP-492 server profile tables.

use cs_formats::table::{ColumnDef, IntType, ScalarType, Schema};
use ko_formats::server_export::Storage;

use super::{
    ServerData, ServerReport,
    tables::{cell, write_profile},
};
use crate::{plugin::FormatResult, writer::Package};

const MAGIC: &[&str] = &[
    "MAGIC",
    "MAGIC_TYPE1",
    "MAGIC_TYPE2",
    "MAGIC_TYPE3",
    "MAGIC_TYPE4",
    "MAGIC_TYPE5",
    "MAGIC_TYPE8",
];

const PRODUCTION: &[(&str, &str, &str, &str)] = &[
    ("MAKE_ITEM_GRADECODE", "make_grade", "code", "byItemIndex"),
    ("MAKE_WEAPON", "make_weapon", "band", "byLevel"),
    ("MAKE_DEFENSIVE", "make_defensive", "band", "byLevel"),
    ("MAKE_ITEM_LARECODE", "make_code", "band", "byLevelGrade"),
];

pub(super) fn write(data: &ServerData, report: &mut ServerReport, package: &mut Package) -> FormatResult<()> {
    for &(stock, name, key, stock_key) in PRODUCTION {
        let Some(table) = data.export.tables.get(stock) else {
            continue;
        };
        let mut fields = vec![(key.to_owned(), stock_key.to_owned())];
        match name {
            "make_grade" => fields.extend((1..=9).map(|i| (format!("grade_{i}"), format!("byGrade_{i}")))),
            "make_code" => fields.extend(
                [
                    ("rare", "sLareItem"),
                    ("magic", "sMagicItem"),
                    ("general", "sGereralItem"),
                ]
                .map(|(name, stock)| (name.to_owned(), stock.to_owned())),
            ),
            _ => fields.extend((1..=12).map(|i| (format!("class_{i}"), format!("sClass_{i}")))),
        }
        let mut columns: Vec<_> = fields
            .iter()
            .map(|(name, _)| ColumnDef::scalar(name, ScalarType::int(IntType::I32)))
            .collect();
        // TBL-004 represents a u8 key as u32 with the original bounds.
        columns[0] = ColumnDef::scalar(
            key,
            ScalarType::Int {
                ty: IntType::U32,
                min: Some(0),
                max: Some(i128::from(u8::MAX)),
            },
        )
        .key();
        // The defensive export has seven class columns.
        let stored_fields = if name == "make_defensive" { 8 } else { fields.len() };
        write_profile(
            &format!("ko/{name}"),
            &Schema::new(columns)?,
            table,
            |row| {
                let (stored, missing) = fields.split_at(stored_fields);
                stored
                    .iter()
                    .map(|(name, stock)| (name.clone(), cell(table, row, stock)))
                    .chain(missing.iter().map(|(name, _)| (name.clone(), 0.into())))
                    .collect()
            },
            report,
            package,
        )?;
    }
    for &stock in MAGIC {
        let Some(table) = data.export.tables.get(stock) else {
            continue;
        };
        let mut columns: Vec<_> = table
            .columns
            .iter()
            .map(|column| {
                let scalar = match column.storage {
                    Storage::Text => ScalarType::String { max_len: 4096 },
                    Storage::Int32 => ScalarType::int(IntType::I32),
                    _ => unreachable!("magic export column type"),
                };
                ColumnDef::scalar(&column.name.to_ascii_lowercase(), scalar)
            })
            .collect();
        columns[0].key = true;
        write_profile(
            &format!("ko/{}", stock.to_ascii_lowercase()),
            &Schema::new(columns)?,
            table,
            |row| {
                let mut values: toml::Table = table
                    .columns
                    .iter()
                    .map(|column| (column.name.to_ascii_lowercase(), cell(table, row, &column.name)))
                    .collect();
                if stock == "MAGIC_TYPE3" {
                    if table.magic_type3_shifted {
                        for (name, source) in [
                            ("directtype", "Angle"),
                            ("firstdamage", "DirectType"),
                            ("timedamage", "FirstDamage"),
                            ("duration", "EndDamage"),
                            ("attribute", "TimeDamage"),
                        ] {
                            values.insert(name.into(), cell(table, row, source));
                        }
                    }
                    values.insert("angle".into(), 0.into());
                    values.insert("enddamage".into(), 0.into());
                }
                values
            },
            report,
            package,
        )?;
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use std::fs;

    use ko_formats::server_export::ServerExport;

    use super::*;
    use crate::{profile::skill_tables::package_rows, server::NpcHostility};

    /// MAP-420: the four production tables become server-role profile tables with one row per kept row and the values
    /// as stored: `ko/make_grade` (`code`, `grade_1` … `grade_9`), `ko/make_weapon` (`band`, `class_1` … `class_12`),
    /// `ko/make_defensive` (`band`, the seven stored classes and `class_8` … `class_12` written 0) and `ko/make_code`
    /// (`band`, `rare`, `magic`, `general`). The export goes through the stock export reader.
    #[test]
    fn map_420_production_tables() {
        let root = tempfile::tempdir().unwrap();
        crate::server::templates::menu_tests::export(root.path(), &[], &[]);
        let classes = |count: usize| {
            (1..=count)
                .map(|n| format!("sClass_{n}"))
                .collect::<Vec<_>>()
                .join(",")
        };
        let values = |first: i32, count: i32| {
            (first..first + count)
                .map(|v| v.to_string())
                .collect::<Vec<_>>()
                .join(",")
        };
        for (name, header, rows) in [
            (
                "MAKE_ITEM_GRADECODE",
                format!(
                    "byItemIndex,{}",
                    (1..=9)
                        .map(|n| format!("byGrade_{n}"))
                        .collect::<Vec<_>>()
                        .join(",")
                ),
                vec![format!("3,{}", values(-4, 9))],
            ),
            (
                "MAKE_WEAPON",
                format!("byLevel,{}", classes(12)),
                vec![
                    format!("10,{}", values(101, 12)),
                    format!("5,{}", values(201, 12)),
                ],
            ),
            (
                "MAKE_DEFENSIVE",
                format!("byLevel,{}", classes(7)),
                vec![format!("10,{}", values(301, 7))],
            ),
            (
                "MAKE_ITEM_LARECODE",
                "byLevelGrade,sLareItem,sMagicItem,sGereralItem".to_owned(),
                vec!["7,100,2000,7900".to_owned()],
            ),
        ] {
            fs::write(
                root.path().join(format!("{name}.csv")),
                format!("{header}\n{}\n", rows.join("\n")),
            )
            .unwrap();
        }
        let data = ServerData::new(
            root.path().into(),
            ServerExport::open(root.path(), None).unwrap(),
            NpcHostility::Literal,
        );
        let mut report = data.report();
        let mut package = Package::default();
        write(&data, &mut report, &mut package).unwrap();

        let rows = |name: &str, key: &str| -> Vec<(i64, Vec<i64>)> {
            let id = format!("tables/{name}.toml");
            assert_eq!(
                package.asset(&id.parse().unwrap()).unwrap().role,
                cs_pack_core::Role::Server,
                "{name}"
            );
            let mut rows: Vec<_> = package_rows(&package, name)
                .unwrap()
                .into_iter()
                .map(|row| {
                    let mut columns: Vec<_> = row.keys().filter(|column| *column != key).cloned().collect();
                    columns.sort_by_key(|column| {
                        let (prefix, number) = column.rsplit_once('_').unwrap_or((column, "0"));
                        (prefix.to_owned(), number.parse::<u32>().unwrap_or(0))
                    });
                    (
                        row[key].as_integer().unwrap(),
                        columns
                            .iter()
                            .map(|column| row[column].as_integer().unwrap())
                            .collect(),
                    )
                })
                .collect();
            rows.sort();
            rows
        };
        assert_eq!(rows("ko/make_grade", "code"), [(3, (-4..5).collect())]);
        assert_eq!(
            rows("ko/make_weapon", "band"),
            [(5, (201..213).collect()), (10, (101..113).collect())]
        );
        let mut defensive: Vec<i64> = (301..308).collect();
        defensive.extend([0; 5]);
        assert_eq!(rows("ko/make_defensive", "band"), [(10, defensive)]);
        let code = package_rows(&package, "ko/make_code").unwrap();
        assert_eq!(code.len(), 1);
        assert_eq!(
            ["band", "rare", "magic", "general"].map(|key| code[0][key].as_integer().unwrap()),
            [7, 100, 2000, 7900]
        );
    }
}
