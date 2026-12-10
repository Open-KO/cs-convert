//! CHA-010 stat IDs for the ko1534 profile.

use cs_pack_core::{AssetKind, Role};
use serde::Serialize;

use crate::{asset::ValidatedAsset, plugin::FormatResult};

pub(super) fn asset() -> FormatResult<ValidatedAsset> {
    #[derive(Serialize)]
    struct Row {
        id: u16,
        key: &'static str,
        #[serde(skip_serializing_if = "Option::is_none")]
        bonus: Option<u16>,
    }

    #[derive(Serialize)]
    struct Stats {
        row: Vec<Row>,
    }

    let base = ["str", "sta", "dex", "int", "cha"];
    let bonuses = ["str_bonus", "sta_bonus", "dex_bonus", "int_bonus", "cha_bonus"];
    // KOP-062 values in table order, then the other rule, window and profile keys.
    let other = [
        "attack",
        "defence",
        "accuracy",
        "evasion",
        "pvp_defence",
        "weight_limit",
        "item_defence",
        "elem_r_kind",
        "elem_r_amount",
        "elem_l_kind",
        "elem_l_amount",
        "def_dagger",
        "def_sword",
        "def_mace",
        "def_axe",
        "def_spear",
        "def_bow",
        "res_fire",
        "res_cold",
        "res_lightning",
        "res_magic",
        "res_poison",
        "res_curse",
        "move_speed",
        "attack_speed",
        "free_stat_points",
        "free_skill_points",
        "cha_equipment",
        "ko_spell_cha",
        "res_all",
        "ko_attack_percent",
        "national_points",
        "national_points_month",
        "manner",
        "ko_experience_percent",
    ];
    let row = (1..)
        .zip(base)
        .map(|(id, key)| Row {
            id,
            key,
            bonus: Some(id + 10),
        })
        .chain((11..).zip(bonuses).map(|(id, key)| Row { id, key, bonus: None }))
        .chain((20..).zip(other).map(|(id, key)| Row { id, key, bonus: None }))
        .collect();

    ValidatedAsset::toml("tables/stats.toml", AssetKind::Table, Role::Both, &Stats { row })
}

#[cfg(test)]
mod tests {
    use cs_formats::table::{NoResolver, SourceOptions, Table, Value, compile_with_schema};

    use super::*;

    #[test]
    fn cha_010_stats_compile_with_stable_ids_and_bonus_links() {
        let mut package = crate::writer::Package::default();
        super::super::write(&mut package, false, false, false, None).unwrap();
        let manifest = package.asset(&cs_profile::MANIFEST_ID.parse().unwrap()).unwrap();
        let manifest: toml::Table = toml::from_slice(&manifest.bytes).unwrap();
        // An engine table: found without a profile schema, so not listed in parts.tables.
        assert!(
            !manifest["parts"]["tables"]
                .as_array()
                .unwrap()
                .contains(&"stats".into())
        );
        assert!(
            package
                .asset(&cs_profile::schema_file_id("stats").parse().unwrap())
                .is_none()
        );

        let asset = package.asset(&"tables/stats.toml".parse().unwrap()).unwrap();
        assert_eq!(asset.role, Role::Both);
        let engine = cs_profile::engine::engine_tables().unwrap();
        let schema = engine.get("stats").unwrap();
        let compiled = compile_with_schema(
            schema,
            "tables/stats.toml",
            &asset.bytes,
            &NoResolver,
            &SourceOptions::default(),
        )
        .unwrap();
        let table = Table::from_bytes_expecting(&compiled.bytes, schema).unwrap();
        for (id, key) in (1_u32..).zip(["str", "sta", "dex", "int", "cha"]) {
            let row = table.get(id).unwrap();
            assert_eq!(row.get("key"), Some(Value::Str(key)));
            assert_eq!(row.get("bonus"), Some(Value::UInt(u64::from(id + 10))));
            let bonus = table.get(id + 10).unwrap();
            assert_eq!(bonus.get("key"), Some(Value::Str(&format!("{key}_bonus"))));
            assert_eq!(bonus.get("bonus"), Some(Value::Null));
        }
        assert!(table.get(19_u32).is_none());
        assert_eq!(table.get(20_u32).unwrap().get("key"), Some(Value::Str("attack")));
        assert_eq!(
            table.get(42_u32).unwrap().get("key"),
            Some(Value::Str("res_curse"))
        );
        // Q-1330: the points pool is `free_stat_points`; no separate `stat_points` stat is written.
        assert!(
            (1..=60_u32)
                .all(|id| table.get(id).and_then(|row| row.get("key")) != Some(Value::Str("stat_points")))
        );
        assert_eq!(
            table.get(54_u32).unwrap().get("key"),
            Some(Value::Str("ko_experience_percent"))
        );
        assert_eq!(table.len(), 45);
        // Q-1044, Q-1330 (KOP-071): the rows the engine names are always written: SKS-057's speeds and WLD-094's
        // free pools (each with the engine's stat default 0; the pinned `stats` schema has no default column).
        for key in [
            "move_speed",
            "attack_speed",
            "free_stat_points",
            "free_skill_points",
        ] {
            assert!(
                (1..=60_u32).any(|id| table
                    .get(id)
                    .is_some_and(|row| row.get("key") == Some(Value::Str(key)))),
                "{key} row missing"
            );
        }
    }
}
