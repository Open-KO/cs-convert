//! MAP-836 and MAP-838 projected from the bounded stock table readers.

use super::skill_tables::{number, package_rows};
use crate::{
    asset::ValidatedAsset,
    plugin::FormatResult,
    raw_table::Sources,
    report::{Report, Warning, WarningClass},
    writer::Package,
};
use cs_pack_core::{AssetKind, Role};
use ko_formats::{tables::items::VARIANT_DIVISOR, tbl::Cell, text::decode_cp949_lossy};
use std::collections::{BTreeMap, BTreeSet};
use toml::{Table, Value};

pub(crate) const TABLES: &[&str] = &["preview_items", "fortunes", "fortune_weights", "fortune_cards"];

fn emit(package: &mut Package, name: &str, role: Role, rows: Vec<Table>) -> FormatResult<()> {
    package.add(vec![ValidatedAsset::toml(
        &format!("tables/{name}.toml"),
        AssetKind::Table,
        role,
        &Table::from_iter([("row".into(), Value::try_from(rows)?)]),
    )?])
}

fn row<const N: usize>(columns: [(&str, Value); N]) -> Table {
    columns
        .into_iter()
        .map(|(key, value)| (key.into(), value))
        .collect()
}

fn warning(report: &mut Report, file: &str, reason: String) {
    report.warnings.insert(Warning {
        file: file.into(),
        class: WarningClass::KnownDefect,
        reason,
    });
}

fn text(cell: &Cell) -> Option<String> {
    Some(decode_cp949_lossy(cell.string_bytes()?).into_owned())
}

fn localize(rows: &mut [Table], namespace: &str, columns: &[&str], strings: &mut BTreeMap<String, String>) {
    for row in rows {
        let id = row["id"].as_integer().expect("projected row key");
        for &column in columns {
            if let Some(Value::String(value)) = row.get_mut(column) {
                let key = format!("ko.{namespace}.{id}.{column}");
                let text = std::mem::replace(value, key.clone());
                // KOP-020 (Q-1219): stock text is escaped before it becomes a string.
                strings.insert(key, crate::strings::escape_braces(&text));
            }
        }
    }
}

fn picture(card: u8) -> String {
    format!("ui/cardimg/card{card:02}.ktx2")
}

struct FortuneRows {
    fortunes: Vec<Table>,
    weights: Vec<Table>,
}

fn fortunes(
    source: &ko_formats::tbl::Table,
    cards: &BTreeSet<u8>,
    skills: &BTreeSet<i64>,
    report: &mut Report,
) -> FortuneRows {
    let mut output = FortuneRows {
        fortunes: Vec::new(),
        weights: Vec::new(),
    };
    for (&id, cells) in &source.rows {
        let mapped = (|| {
            let card = u8::try_from(number(Some(cells), 2)?).ok()?;
            let stars = u8::try_from(number(Some(cells), 3)?).ok()?;
            let weight = u32::try_from(number(Some(cells), 6)?).ok()?;
            (id <= u32::from(u16::MAX) && stars <= 8).then_some((
                card,
                stars,
                weight,
                text(cells.get(3)?)?,
                text(cells.get(4)?)?,
            ))
        })();
        let Some((card, stars, weight, title, description)) = mapped else {
            warning(
                report,
                "data/fortune_us.tbl",
                format!("MAP-838: invalid fortune row {id}"),
            );
            continue;
        };
        if !cards.contains(&card) {
            warning(
                report,
                "data/fortune_us.tbl",
                format!("MAP-838: fortune {id} omitted, no picture for card {card}"),
            );
            continue;
        }
        let skill = 491038 + i64::from(card);
        let mut weights = row([("fortune", id.into()), ("weight", weight.into())]);
        if skills.contains(&skill) {
            weights.insert("skill".into(), skill.into());
        } else {
            warning(
                report,
                "data/fortune_us.tbl",
                format!("MAP-838: fortune {id} has no converted skill {skill}"),
            );
        }
        output.weights.push(weights);
        output.fortunes.push(row([
            ("id", id.into()),
            ("card", card.into()),
            ("stars", stars.into()),
            ("title", title.into()),
            ("text", description.replace('\\', "\n").into()),
        ]));
    }
    output
}

fn write_fortunes(
    sources: &Sources,
    strings: &mut BTreeMap<String, String>,
    report: &mut Report,
    package: &mut Package,
) -> FormatResult<()> {
    let Some(source) = sources.table("fortune") else {
        return Ok(());
    };
    let mut cards = BTreeSet::new();
    let mut card_rows = Vec::new();
    for card in 0..=u8::MAX {
        let asset = picture(card);
        if package.asset(&asset.parse()?).is_some() {
            cards.insert(card);
            card_rows.push(row([
                ("card", card.into()),
                ("picture", asset.into()),
                (
                    "uv",
                    row([("min", vec![0.0, 0.0].into()), ("max", vec![0.7, 0.95].into())]).into(),
                ),
            ]));
        }
    }
    let skills = package_rows(package, "skills")?
        .iter()
        .filter_map(|row| row["id"].as_integer())
        .collect();
    let mut rows = fortunes(source, &cards, &skills, report);
    localize(&mut rows.fortunes, "fortune", &["title", "text"], strings);
    emit(package, "fortune_cards", Role::Client, card_rows)?;
    emit(package, "fortunes", Role::Both, rows.fortunes)?;
    emit(package, "fortune_weights", Role::Server, rows.weights)
}

fn preview_row(
    id: u32,
    cells: &[Cell],
    order: u16,
    form: bool,
    items: &BTreeMap<i64, bool>,
    forms: &BTreeSet<i64>,
) -> Option<Table> {
    let selector = number(Some(cells), 2)?;
    let base = i64::from(id - id % VARIANT_DIVISOR);
    let sub_tab = u8::try_from(number(Some(cells), 5)?).ok()?;
    let mut mapped = row([
        ("id", id.into()),
        ("tab", u8::from(form).into()),
        ("sub_tab", sub_tab.into()),
        ("name", text(cells.get(2)?)?.into()),
        ("order", i64::from(order).into()),
    ]);
    let description = text(cells.get(3)?)?;
    if form || !description.is_empty() {
        mapped.insert("text".into(), description.into());
    }
    if form {
        if !forms.contains(&selector) {
            return None;
        }
        let nation = u8::try_from(number(Some(cells), 6)?).ok()?;
        mapped.extend(row([
            ("form", selector.into()),
            ("nations", if nation == 3 { vec![] } else { vec![nation] }.into()),
        ]));
        if items.contains_key(&base) {
            mapped.insert("icon".into(), base.into());
        }
    } else {
        let race = u16::try_from(selector).ok()?;
        let head = *items.get(&base)?;
        let peers = if head {
            vec![]
        } else {
            [1000, 3000, 4000]
                .map(|offset| base + offset)
                .into_iter()
                .filter(|item| items.contains_key(item))
                .collect()
        };
        mapped.extend(row([
            ("item", base.into()),
            ("with", peers.into()),
            (
                "races",
                if race == 0 { vec![] } else { vec![i64::from(race)] }.into(),
            ),
        ]));
    }
    Some(mapped)
}

fn write_preview(
    sources: &Sources,
    strings: &mut BTreeMap<String, String>,
    report: &mut Report,
    package: &mut Package,
) -> FormatResult<()> {
    let mut rows = BTreeMap::new();
    let forms = package_rows(package, "forms")?
        .iter()
        .filter_map(|row| row["id"].as_integer())
        .collect();
    use cs_formats::table::{KeyRef, Value as TableValue};
    let compiled_items = crate::server::item_table(package, "items")?;
    let items = compiled_items
        .iter()
        .flat_map(|table| table.rows())
        .filter_map(|row| {
            let KeyRef::U32(id) = row.key() else {
                return None;
            };
            let head = matches!(
                row.get("slots"),
                Some(TableValue::List(slots))
                    if slots.iter().any(|slot| matches!(slot, TableValue::UInt(1 | 15)))
            );
            Some((i64::from(id), head))
        })
        .collect();
    let mut found = false;
    for (name, form) in [("review_cospre", false), ("review_transform", true)] {
        let Some(source) = sources.table(name) else {
            continue;
        };
        found = true;
        for (order, &id) in source.row_order.iter().enumerate() {
            let cells = &source.rows[&id];
            if let Some(mapped) = u16::try_from(order)
                .ok()
                .and_then(|order| preview_row(id, cells, order, form, &items, &forms))
                && let std::collections::btree_map::Entry::Vacant(entry) = rows.entry(id)
            {
                if form && !mapped.contains_key("icon") {
                    warning(
                        report,
                        name,
                        format!("MAP-836: preview row {id} has no converted scroll icon item"),
                    );
                }
                entry.insert(mapped);
            } else {
                warning(
                    report,
                    name,
                    format!(
                        "MAP-836: omitted preview row {id}, duplicate key, invalid cells or missing converted reference"
                    ),
                );
            }
        }
    }
    if found {
        let mut rows: Vec<_> = rows.into_values().collect();
        localize(&mut rows, "preview", &["name", "text"], strings);
        emit(package, "preview_items", Role::Client, rows)?;
    }
    Ok(())
}

pub(crate) fn write(
    sources: &Sources,
    strings: &mut BTreeMap<String, String>,
    report: &mut Report,
    package: &mut Package,
) -> FormatResult<()> {
    write_preview(sources, strings, report, package)?;
    write_fortunes(sources, strings, report, package)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn map_836_preview_companions_and_filters() {
        let cells = [
            Cell::U32(10001),
            Cell::U8(4),
            Cell::String(b"Sample".to_vec()),
            Cell::String(vec![]),
            Cell::U8(1),
        ];
        let items = BTreeMap::from([(10000, false), (11000, false), (14000, false)]);
        let row = preview_row(10001, &cells, 3, false, &items, &BTreeSet::new()).unwrap();
        assert_eq!(row["id"].as_integer(), Some(10001));
        assert_eq!(row["item"].as_integer(), Some(10000));
        assert_eq!(row["with"], Value::from(vec![11000, 14000]));
        assert_eq!(row["races"], Value::from(vec![4]));
        assert!(!row.contains_key("text"));
        assert!(preview_row(10001, &cells, 3, false, &BTreeMap::new(), &BTreeSet::new()).is_none());
    }

    #[test]
    fn map_836_and_838_text_columns_reference_the_localized_namespace() {
        let mut rows = [row([("id", 42.into()), ("text", "First\nSecond".into())])];
        let mut strings = BTreeMap::new();
        localize(&mut rows, "fortune", &["text"], &mut strings);
        assert_eq!(rows[0]["text"].as_str(), Some("ko.fortune.42.text"));
        assert_eq!(strings["ko.fortune.42.text"], "First\nSecond");
    }

    #[test]
    fn map_838_fortune_keeps_line_breaks_and_missing_skill() {
        let cells = vec![
            Cell::U32(1),
            Cell::U8(2),
            Cell::U8(3),
            Cell::String(b"Sample".to_vec()),
            Cell::String(b"First\\Second".to_vec()),
            Cell::U32(12),
        ];
        let source = ko_formats::tbl::Table {
            columns: vec![],
            rows: BTreeMap::from([(1, cells)]),
            row_order: Vec::new(),
            duplicate_rows: 0,
            trailing_bytes: 0,
        };
        let rows = fortunes(
            &source,
            &BTreeSet::from([2]),
            &BTreeSet::new(),
            &mut Report::new(Default::default(), Default::default(), BTreeMap::new()),
        );
        assert_eq!(rows.fortunes[0]["text"].as_str(), Some("First\nSecond"));
        assert_eq!(rows.weights[0]["weight"].as_integer(), Some(12));
        assert!(!rows.weights[0].contains_key("skill"));
    }
}
