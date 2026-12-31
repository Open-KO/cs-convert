//! KOP-100–105 item slots, requirements and starting equipment.

use std::collections::BTreeMap;

use cs_pack_core::{AssetKind, Role};
use ko_formats::tables::items::VARIANT_DIVISOR;
use serde::Serialize;

use crate::{asset::ValidatedAsset, plugin::FormatResult, writer::Package};

pub(crate) const STAT_COLUMNS: [&str; 5] = ["req_str", "req_sta", "req_dex", "req_int", "req_cha"];
const WEAR_TEXTURES: [(&str, f64); 2] = [("misc/dust_hard.ktx2", 0.3), ("misc/dust_soft.ktx2", 0.7)];
pub(crate) const RIGHT: u8 = 5;
pub(crate) const LEFT: u8 = 7;

#[derive(Serialize)]
struct Slots {
    row: Vec<Slot>,
}

#[derive(Serialize)]
struct Slot {
    id: u8,
    key: &'static str,
    role: &'static str,
    part_slot: Option<&'static str>,
    covers: &'static [u8],
    shown: bool,
    armour_sound: &'static str,
    #[serde(skip_serializing_if = "<[_]>::is_empty")]
    companions: &'static [Companion],
}

/// ITM-090 (Q-2609): a further part a worn costume brings: the item `base` + `offset`'s part in `part_slot`.
#[derive(Serialize)]
struct Companion {
    part_slot: &'static str,
    offset: u32,
}

/// MAP-401 (Q-2609): the upper costume's further pieces, the lower body, hands and feet at base + 1,000, + 3,000 and
/// + 4,000, as the stock client dresses them.
const UPPER_COMPANIONS: [Companion; 3] = [
    Companion {
        part_slot: "lower",
        offset: 1000,
    },
    Companion {
        part_slot: "hands",
        offset: 3000,
    },
    Companion {
        part_slot: "feet",
        offset: 4000,
    },
];

/// The client's cloak slot's key: ITM-076's `back` slot (Q-1859).
pub(crate) const CLOAK_SLOT: &str = "cloak";

fn equipment() -> Slots {
    let rows = [
        ("right_ear", "other", None, &[][..], false, "none"),
        ("head", "body", Some("hair"), &[], true, "none"),
        ("left_ear", "other", None, &[], false, "none"),
        ("neck", "other", None, &[], false, "none"),
        ("upper", "body", Some("upper"), &[], true, "upper"),
        ("right_hand", "right_hand", None, &[], true, "none"),
        ("belt", "other", None, &[], false, "none"),
        ("left_hand", "left_hand", None, &[], true, "none"),
        ("right_ring", "other", None, &[], false, "none"),
        ("lower", "body", Some("lower"), &[], true, "lower"),
        ("left_ring", "other", None, &[], false, "none"),
        ("hands", "body", Some("hands"), &[], true, "none"),
        ("feet", "body", Some("feet"), &[], true, "none"),
        ("shoulder", "other", None, &[], false, "none"),
        (CLOAK_SLOT, "other", None, &[], false, "none"),
        ("costume_head", "costume", Some("hair"), &[1], true, "none"),
        ("costume_right", "costume", None, &[RIGHT], true, "none"),
        ("costume_left", "costume", None, &[LEFT], true, "none"),
        (
            "costume_upper",
            "costume",
            Some("upper"),
            &[4, 9, 11, 12],
            true,
            "none",
        ),
    ];
    Slots {
        row: (0..)
            .zip(rows)
            .map(|(id, (key, role, part_slot, covers, shown, armour_sound))| Slot {
                id,
                key,
                role,
                part_slot,
                covers,
                shown,
                armour_sound,
                companions: if key == "costume_upper" {
                    &UPPER_COMPANIONS
                } else {
                    &[]
                },
            })
            .collect(),
    }
}

/// The equipment slots' keys, in slot order (ITM-030): the slots a look may dress (CONV-067).
pub(crate) fn slot_keys() -> Vec<&'static str> {
    equipment().row.into_iter().map(|slot| slot.key).collect()
}

pub(crate) fn wear_slots(position: u8) -> (&'static [u8], &'static [u8]) {
    match position {
        0 => (&[RIGHT, LEFT], &[]),
        1 => (&[RIGHT], &[]),
        2 => (&[LEFT], &[]),
        3 => (&[RIGHT], &[LEFT]),
        4 => (&[LEFT], &[RIGHT]),
        5 => (&[4], &[]),
        6 => (&[9], &[]),
        7 => (&[1], &[]),
        8 => (&[11], &[]),
        9 => (&[12], &[]),
        10 => (&[0, 2], &[]),
        11 => (&[3], &[]),
        12 => (&[8, 10], &[]),
        13 => (&[14], &[]),
        14 => (&[6], &[]),
        20 => (&[13], &[]),
        100 => (&[16, 17], &[]),
        101 => (&[16], &[]),
        102 => (&[17], &[]),
        105 => (&[18], &[]),
        107 => (&[15], &[]),
        _ => (&[], &[]),
    }
}

pub(crate) fn class_ids(requirement: u8) -> Vec<u16> {
    let groups: &[u8] = match requirement {
        1 => &[1, 5, 6],
        2 => &[2, 7, 8],
        3 => &[3, 9, 10],
        4 => &[4, 11, 12],
        5..=12 => std::slice::from_ref(&requirement),
        21 => &[6, 8, 10, 12],
        _ => &[],
    };
    [100, 200]
        .into_iter()
        .flat_map(|nation| groups.iter().map(move |code| nation + u16::from(*code)))
        .collect()
}

#[derive(Serialize)]
struct Values {
    variant_divisor: u32,
    missing_variant: &'static str,
    characters: Characters,
    combine: BTreeMap<&'static str, &'static str>,
    requirements: BTreeMap<&'static str, &'static str>,
}

#[derive(Serialize)]
struct Characters {
    start_equipment: &'static str,
}

#[derive(Serialize)]
pub(crate) struct Overlay {
    at_most: f64,
    texture: &'static str,
}

pub(crate) fn wear_overlays(package: &Package) -> Vec<Overlay> {
    WEAR_TEXTURES
        .into_iter()
        .filter(|(texture, _)| texture.parse().is_ok_and(|id| package.asset(&id).is_some()))
        .map(|(texture, at_most)| Overlay { texture, at_most })
        .collect()
}

pub(crate) fn write(package: &mut Package) -> FormatResult<()> {
    package.add(vec![
        ValidatedAsset::toml(
            "tables/equipment_slots.toml",
            AssetKind::Table,
            Role::Both,
            &equipment(),
        )?,
        ValidatedAsset::toml(
            "profile/items.toml",
            AssetKind::Profile,
            Role::Both,
            &Values {
                variant_divisor: VARIANT_DIVISOR,
                missing_variant: "base",
                characters: Characters {
                    // KOP-104 (Q-1126): the stock creation gives no items; the creation rows are only the preview.
                    start_equipment: "none",
                },
                combine: STAT_COLUMNS
                    .into_iter()
                    .map(|column| (column, "add_if_base"))
                    .chain([("ko_rank", "add"), ("ko_title", "add")])
                    .collect(),
                requirements: ["str", "sta", "dex", "int", "cha"]
                    .into_iter()
                    .zip(STAT_COLUMNS)
                    .collect(),
            },
        )?,
    ])
}

/// MAP-400, MAP-405 and MAP-746.
pub(super) fn write_system_tables(package: &mut Package) -> FormatResult<()> {
    package.add(vec![
        ValidatedAsset::toml(
            "tables/inventory_areas.toml",
            AssetKind::Table,
            Role::Both,
            &toml::from_str::<toml::Table>(include_str!("inventory_areas.toml"))?,
        )?,
        ValidatedAsset::toml(
            "tables/item_states.toml",
            AssetKind::Table,
            Role::Both,
            &toml::from_str::<toml::Table>(include_str!("item_states.toml"))?,
        )?,
    ])
}

#[cfg(test)]
mod tests {
    /// MAP-401 (Q-2609): the head costume dresses the hair slot and the upper one the upper body; the two hand
    /// costumes dress none.
    #[test]
    fn map_401_q_2609_the_costume_slots_dress_their_part_slots() {
        let slots = super::equipment();
        let part = |id: u8| slots.row.iter().find(|slot| slot.id == id).unwrap().part_slot;
        assert_eq!(
            [15, 16, 17, 18].map(part),
            [Some("hair"), None, None, Some("upper")]
        );
        // ITM-090: the upper costume brings the lower body, hands and feet; no other slot brings any.
        let written: toml::Table = toml::from_str(&toml::to_string(&slots).unwrap()).unwrap();
        for row in written["row"].as_array().unwrap() {
            let companions: Vec<_> = row
                .get("companions")
                .and_then(toml::Value::as_array)
                .into_iter()
                .flatten()
                .map(|companion| {
                    (
                        companion["part_slot"].as_str().unwrap(),
                        companion["offset"].as_integer().unwrap(),
                    )
                })
                .collect();
            let expected: &[(&str, i64)] = if row["id"].as_integer() == Some(18) {
                &[("lower", 1000), ("hands", 3000), ("feet", 4000)]
            } else {
                &[]
            };
            assert_eq!(companions, expected, "slot {}", row["id"]);
        }
    }

    #[test]
    fn map_746_familiar_inventory_has_seven_restricted_places() {
        let document: toml::Table = toml::from_str(include_str!("inventory_areas.toml")).unwrap();
        let row = document["row"]
            .as_array()
            .unwrap()
            .iter()
            .find(|row| row["id"].as_integer() == Some(6))
            .unwrap();
        assert_eq!(row["size"].as_integer(), Some(7));
        assert_eq!(row["pages"].as_integer(), Some(1));
        assert_eq!(row["place_accept"].as_array().unwrap().len(), 7);
        assert_eq!(row["distinct"].as_str(), Some("kind"));
        for key in ["weight", "trade", "sell", "destroy"] {
            assert_eq!(row[key].as_bool(), Some(false));
        }
    }

    /// MAP-320 and MAP-328 (KOP-040, KOP-104): the written variant divisor, missing-variant rule and no start
    /// equipment; MAP-400 and MAP-405: the inventory areas and item states,
    /// compiled with the engine's table schemas.
    #[test]
    fn map_320_328_400_405_item_values_areas_and_states() {
        use cs_formats::table::{NoResolver, SourceOptions, compile_with_schema};

        let mut package = crate::writer::Package::default();
        super::write(&mut package).unwrap();
        super::write_system_tables(&mut package).unwrap();
        let values: toml::Table = toml::from_slice(
            &package
                .asset(&"profile/items.toml".parse().unwrap())
                .unwrap()
                .bytes,
        )
        .unwrap();
        assert_eq!(values["variant_divisor"].as_integer(), Some(1000));
        assert_eq!(values["missing_variant"].as_str(), Some("base"));
        assert_eq!(values["characters"]["start_equipment"].as_str(), Some("none"));

        let tables = cs_profile::engine::engine_tables().unwrap();
        let rows = |name: &str| -> Vec<toml::Table> {
            let id = format!("tables/{name}.toml");
            let source = package.asset(&id.parse().unwrap()).unwrap();
            let compiled = compile_with_schema(
                tables.get(name).unwrap(),
                &id,
                &source.bytes,
                &NoResolver,
                &SourceOptions::default(),
            )
            .unwrap();
            let document: toml::Table = toml::from_slice(&source.bytes).unwrap();
            let rows: Vec<_> = document["row"]
                .as_array()
                .unwrap()
                .iter()
                .map(|row| row.as_table().unwrap().clone())
                .collect();
            assert_eq!(compiled.rows, rows.len(), "{name}");
            rows
        };
        let areas = rows("inventory_areas");
        let summary: Vec<_> = areas
            .iter()
            .map(|row| {
                (
                    row["id"].as_integer().unwrap(),
                    row["key"].as_str().unwrap(),
                    row["kind"].as_str().unwrap(),
                    row.get("size").and_then(toml::Value::as_integer),
                )
            })
            .collect();
        assert_eq!(
            summary,
            [
                (0, "worn", "worn", None),
                (1, "bag", "bag", Some(28)),
                (2, "bag_holders", "extra", Some(2)),
                (3, "magic_bag_1", "extra", Some(12)),
                (4, "magic_bag_2", "extra", Some(12)),
                (5, "storage", "storage", Some(192)),
                (6, "familiar", "companion", Some(7)),
            ]
        );
        assert_eq!(areas[2]["accept"].as_str(), Some("ko_wear = 25"));
        assert_eq!(areas[2]["locked_out"].as_bool(), Some(true));
        for key in ["destroy", "trade", "sell", "repair", "use"] {
            assert_eq!(areas[2][key].as_bool(), Some(false), "{key}");
        }
        for (area, index) in [(3, 0), (4, 1)] {
            let row = &areas[area];
            assert_eq!(row["enabled_by"]["area"].as_integer(), Some(2));
            assert_eq!(row["enabled_by"]["index"].as_integer(), Some(index));
            assert_eq!(row["destroy"].as_bool(), Some(false));
            assert_eq!(row["repair"].as_bool(), Some(false));
        }
        assert_eq!(areas[5]["pages"].as_integer(), Some(8));
        assert_eq!(areas[5]["weight"].as_bool(), Some(false));

        let states: Vec<_> = rows("item_states")
            .iter()
            .map(|row| {
                let flags: Vec<String> = row["flags"]
                    .as_array()
                    .unwrap()
                    .iter()
                    .map(|flag| flag.as_str().unwrap().to_owned())
                    .collect();
                (
                    row["id"].as_integer().unwrap(),
                    row["key"].as_str().unwrap().to_owned(),
                    row["tint"].as_integer().unwrap(),
                    row.get("countdown").and_then(toml::Value::as_bool) == Some(true),
                    flags,
                )
            })
            .collect();
        let flags = |names: &[&str]| names.iter().map(|name| (*name).to_owned()).collect::<Vec<_>>();
        assert_eq!(
            states,
            [
                (
                    1,
                    "rental".to_owned(),
                    0x46FF_FF80,
                    true,
                    flags(&["no_trade", "no_sell", "no_store", "no_service"])
                ),
                (
                    2,
                    "timed".to_owned(),
                    0x46FF_FF80,
                    false,
                    flags(&["no_service", "no_sell"])
                ),
                (
                    3,
                    "duplicate".to_owned(),
                    0xA028_2828,
                    false,
                    flags(&["no_service", "no_sell"])
                ),
                (
                    4,
                    "sealed".to_owned(),
                    0x4614_14FF,
                    false,
                    flags(&["no_trade", "no_destroy", "no_service", "no_sell"])
                ),
            ]
        );
        let values: toml::Table = toml::from_str(include_str!("item_values.toml")).unwrap();
        assert_eq!(values["inventory.duplicate_state"].as_integer(), Some(3));
    }

    // MAP-437 (Q23): the written storage area has the stock 192 records (indexes 0 to 191) on 8 pages, so index 192
    // lies outside it and is refused.
    #[test]
    fn map_437_storage_has_192_places() {
        let mut package = crate::writer::Package::default();
        super::write_system_tables(&mut package).unwrap();
        let asset = package
            .asset(&"tables/inventory_areas.toml".parse().unwrap())
            .unwrap();
        let document: toml::Table = toml::from_slice(&asset.bytes).unwrap();
        let rows: Vec<_> = document["row"]
            .as_array()
            .unwrap()
            .iter()
            .filter(|row| row["kind"].as_str() == Some("storage"))
            .collect();
        assert_eq!(rows.len(), 1);
        assert_eq!(rows[0]["key"].as_str(), Some("storage"));
        assert_eq!(rows[0]["size"].as_integer(), Some(192));
        assert_eq!(rows[0]["pages"].as_integer(), Some(8));
    }

    /// KOP-101 (MAP-322): each stock wear position's `slots` and `blocks`; positions 15 to 99 without a row wear
    /// nowhere. Costume positions (100 and above) are MAP-401's.
    #[test]
    fn kop_101_wear_positions() {
        let expected: [(u8, &[u8], &[u8]); 15] = [
            (0, &[5, 7], &[]),
            (1, &[5], &[]),
            (2, &[7], &[]),
            (3, &[5], &[7]),
            (4, &[7], &[5]),
            (5, &[4], &[]),
            (6, &[9], &[]),
            (7, &[1], &[]),
            (8, &[11], &[]),
            (9, &[12], &[]),
            (10, &[0, 2], &[]),
            (11, &[3], &[]),
            (12, &[8, 10], &[]),
            (13, &[14], &[]),
            (14, &[6], &[]),
        ];
        for (position, slots, blocks) in expected {
            assert_eq!(super::wear_slots(position), (slots, blocks), "{position}");
        }
        assert_eq!(super::wear_slots(20), (&[13][..], &[][..]));
        for position in (15..100).filter(|&position| position != 20) {
            assert_eq!(super::wear_slots(position), (&[][..], &[][..]), "{position}");
        }
    }
}
