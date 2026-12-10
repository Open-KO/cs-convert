//! MAP-719 and KOP-245/246 server helper values.

use toml::{Table, Value};

use super::zones::ZoneNumbering;
use crate::plugin::FormatResult;

pub(super) fn values(is_converted: impl Fn(u16) -> bool) -> FormatResult<Table> {
    let mut values: Table = toml::from_str(
        r#"
[town]
enabled = true
cooldown = 0
server_checks = true
min_hp_percent = 50
hp_exempt_zones = [550]
sources = ["table", "start"]

[[town.points]]
zone = 550
nation = 0
to_zone = 210
area = [306, -352, 306, -352]
whole_metres = true

[recommend]
cooldown = 10
"#,
    )?;
    let refuse_zones = (40..=47)
        .chain(49..=59)
        .filter(|&zone| zone != 55)
        .filter_map(ZoneNumbering::map_stock_zone)
        .filter(|&zone| is_converted(zone))
        .chain([840])
        .map(|zone| Value::Integer(i64::from(zone)))
        .collect();
    values["town"]
        .as_table_mut()
        .expect("town values")
        .insert("refuse_zones".into(), Value::Array(refuse_zones));
    Ok(values)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn kop_245_refuses_only_converted_server_zones_and_840() {
        let converted = [400, 470, 480, 490, 540, 550, 560, 590, 600];
        let helper = values(|zone| converted.contains(&zone)).unwrap();
        assert_eq!(
            helper["town"]["refuse_zones"].as_array().unwrap(),
            &[400, 470, 490, 540, 560, 590, 840].map(Value::Integer)
        );
    }

    // MAP-719 (51t §8.2, 51k §1.6): the one town point, from 550 to 210's single point in whole metres, and the
    // sources in order: the start-position table, then the start point.
    #[test]
    fn map_719_town_points_and_sources() {
        let helper = values(|_| true).unwrap();
        let town = &helper["town"];
        assert_eq!(town["sources"], Value::from(vec!["table", "start"]));
        let point: Table = toml::from_str(
            "zone = 550\nnation = 0\nto_zone = 210\narea = [306, -352, 306, -352]\nwhole_metres = true",
        )
        .unwrap();
        assert_eq!(town["points"], Value::Array(vec![Value::Table(point)]));
        let schema = cs_profile::engine::profile_schema().unwrap();
        for key in ["sources", "points"] {
            schema
                .entry(&format!("town.{key}"))
                .unwrap()
                .ty
                .from_toml(&town[key])
                .unwrap();
        }
    }
}
