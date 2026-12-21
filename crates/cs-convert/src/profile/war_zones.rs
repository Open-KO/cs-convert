//! MAP-144 (Q-2102): the profile rules and tables name each war zone by the row it resolved to.
//!
//! The converter's profile values name the war zones (stock 101, 102, 103 and 111) by 1534's rows 610, 620, 630 and
//! 640. On a client without those rows, a war zone resolves to its own × 10 row instead (Q-2099), and every value
//! naming one of the four rows names that row instead. A row rewritten this way was not converted, so no value
//! naming it could refer to anything else. On 1534 nothing changes.

use std::collections::BTreeMap;

use toml::{Table, Value};

use crate::{asset::ValidatedAsset, plugin::FormatResult, server::zones::ZoneNumbering, writer::Package};

/// The converted client zone table, whose rows are the zones the client conversion produced.
const ZONE_TABLE: &str = "tables/zones.toml";

/// Rewrite, in every profile and table document but the client's own tables, each zone value naming a war zone's
/// 610–640 row to the row that zone resolved to. Returns how many values changed.
pub(crate) fn apply(package: &mut Package) -> FormatResult<usize> {
    let Some(zones) = package.asset(&ZONE_TABLE.parse()?) else {
        return Ok(0);
    };
    let rows: Table = toml::from_slice(&zones.bytes)?;
    let converted = rows
        .get("row")
        .and_then(Value::as_array)
        .into_iter()
        .flatten()
        .filter_map(|row| row.get("id")?.as_integer())
        .filter_map(|id| u32::try_from(id).ok());
    let numbering = ZoneNumbering::new(converted);
    let moved: BTreeMap<i64, i64> = [101, 102, 103, 111]
        .into_iter()
        .filter_map(|stock| {
            let row = ZoneNumbering::map_stock_zone(stock)?;
            let resolved = numbering.resolve_converted(stock)?;
            (resolved != row).then_some((i64::from(row), i64::from(resolved)))
        })
        .collect();
    if moved.is_empty() {
        return Ok(0);
    }
    let ids: Vec<String> = package
        .ids()
        .map(ToString::to_string)
        .filter(|id| {
            (id.starts_with("profile/") || id.starts_with("tables/"))
                && id.ends_with(".toml")
                && !id.starts_with("tables/ko/")
                && id != ZONE_TABLE
        })
        .collect();
    let mut changed = 0;
    for id in ids {
        let asset = package.asset(&id.parse()?).ok_or("listed asset is missing")?;
        let (kind, role) = (asset.kind, asset.role);
        let mut doc: Table = toml::from_slice(&asset.bytes)?;
        let count = rewrite_table(&mut doc, &moved);
        if count > 0 {
            package.replace(ValidatedAsset::toml(&id, kind, role, &doc)?)?;
            changed += count;
        }
    }
    Ok(changed)
}

/// A zone's name alias, `ko.zone.<full id>` (MAP-549).
fn zone_alias(id: i64) -> String {
    format!("ko.zone.{id}")
}

fn rewrite_table(table: &mut Table, moved: &BTreeMap<i64, i64>) -> usize {
    table
        .iter_mut()
        .map(|(key, value)| rewrite(value, key.contains("zone"), moved))
        .sum()
}

/// Rewrite `value`: a zone id under a key naming zones (`zone_key`), in a value or a list, and any zone alias string.
fn rewrite(value: &mut Value, zone_key: bool, moved: &BTreeMap<i64, i64>) -> usize {
    match value {
        Value::Integer(id) if zone_key => moved.get(id).map_or(0, |&to| {
            *id = to;
            1
        }),
        Value::String(text) => {
            moved
                .iter()
                .find(|&(&from, _)| *text == zone_alias(from))
                .map_or(0, |(_, &to)| {
                    *text = zone_alias(to);
                    1
                })
        }
        Value::Array(items) => {
            let count = items.iter_mut().map(|item| rewrite(item, zone_key, moved)).sum();
            if count > 0 && zone_key {
                // A list naming both rows names the resolved one once.
                let mut seen = Vec::new();
                items.retain(|item| {
                    let first = !seen.contains(item);
                    seen.push(item.clone());
                    first
                });
            }
            count
        }
        Value::Table(table) => rewrite_table(table, moved),
        _ => 0,
    }
}

#[cfg(test)]
mod tests {
    use cs_pack_core::{AssetKind, Role};

    use super::*;

    fn package(zones: &[u32]) -> Package {
        let mut package = Package::default();
        let rows = zones
            .iter()
            .map(|&id| format!("[[row]]\nid = {id}\n"))
            .collect::<String>();
        let asset = |id: &str, kind, text: &str| {
            ValidatedAsset::toml(id, kind, Role::Both, &toml::from_str::<Table>(text).unwrap()).unwrap()
        };
        package
            .add(vec![
                asset(ZONE_TABLE, AssetKind::Table, &rows),
                asset(
                    "profile/skills.toml",
                    AssetKind::Profile,
                    "[skills]\nsight_ignore_zones = [300, 610, 620, 630]\nprice = 610\n",
                ),
                asset(
                    "profile/ui/helper.toml",
                    AssetKind::Profile,
                    "[[helper.when]]\nzones = [610, 620, 630]\nevent = \"war_zone_enter\"\n\
                     [[helper.page]]\nzones = [640]\nminimap_zones = [640, 1110]\n",
                ),
                asset(
                    "tables/quest_headings.toml",
                    AssetKind::Table,
                    "[[row]]\nid = 61\ntitle = \"ko.zone.610\"\n[[row]]\nid = 30\ntitle = \"ko.zone.300\"\n",
                ),
                asset(
                    "tables/ko/zones.toml",
                    AssetKind::Table,
                    "[[row]]\nfull_zone_id = 610\n",
                ),
            ])
            .unwrap();
        package
    }

    fn doc(package: &Package, id: &str) -> Table {
        toml::from_slice(&package.asset(&id.parse().unwrap()).unwrap().bytes).unwrap()
    }

    /// MAP-144 (Q-2102): on a client whose war zones resolved to their own × 10 rows, zone values naming 610–640
    /// name those rows; other values, the client's own tables and a 1534 package are unchanged.
    #[test]
    fn map_144_profile_names_the_resolved_war_zone_rows_q_2102() {
        // 1.298: 610 and 620 convert, so stock 101 and 102 keep them; 103 and 111 resolve to 1030 and 1110.
        let mut ko1298 = package(&[10, 300, 610, 620, 1010, 1020, 1030, 1110]);
        assert_eq!(apply(&mut ko1298).unwrap(), 4);
        let skills = doc(&ko1298, "profile/skills.toml");
        assert_eq!(
            skills["skills"]["sight_ignore_zones"],
            Value::Array([300, 610, 620, 1030].map(Value::from).to_vec())
        );
        assert_eq!(skills["skills"]["price"], Value::from(610), "not a zone key");
        let helper = doc(&ko1298, "profile/ui/helper.toml");
        assert_eq!(
            helper["helper"]["when"][0]["zones"],
            Value::Array([610, 620, 1030].map(Value::from).to_vec())
        );
        assert_eq!(
            helper["helper"]["page"][0]["zones"],
            Value::Array(vec![1110.into()])
        );
        assert_eq!(
            helper["helper"]["page"][0]["minimap_zones"],
            Value::Array(vec![1110.into()]),
            "no duplicate after the rewrite"
        );
        assert_eq!(
            doc(&ko1298, "tables/quest_headings.toml")["row"][0]["title"],
            Value::from("ko.zone.610")
        );
        assert_eq!(
            doc(&ko1298, "tables/ko/zones.toml")["row"][0]["full_zone_id"],
            Value::from(610)
        );

        // Neither 610 nor 620: the headings follow too.
        let mut only_own = package(&[10, 300, 1010, 1020, 1030, 1110]);
        apply(&mut only_own).unwrap();
        assert_eq!(
            doc(&only_own, "tables/quest_headings.toml")["row"][0]["title"],
            Value::from("ko.zone.1010")
        );
        assert_eq!(
            doc(&only_own, "tables/quest_headings.toml")["row"][1]["title"],
            Value::from("ko.zone.300")
        );
        assert_eq!(
            doc(&only_own, "tables/ko/zones.toml")["row"][0]["full_zone_id"],
            Value::from(610)
        );

        // 1534: every war zone keeps its 610–640 row, and nothing is rewritten.
        let mut ko1534 = package(&[10, 300, 610, 620, 630, 640]);
        let before = ko1534
            .asset(&"profile/skills.toml".parse().unwrap())
            .unwrap()
            .bytes
            .clone();
        assert_eq!(apply(&mut ko1534).unwrap(), 0);
        assert_eq!(
            ko1534
                .asset(&"profile/skills.toml".parse().unwrap())
                .unwrap()
                .bytes,
            before
        );
    }
}
