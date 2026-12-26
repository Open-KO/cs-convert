//! MAP-195 and MAP-328 starting items, with the KOP-071 keys required by creation.

use super::{BTreeMap, FormatResult, Package, ValidatedAsset, table_asset};
use crate::profile::front;
use cs_pack_core::{AssetId, Role};
use ko_formats::tables::creation::{CreationRow, CreationTable};
use serde::Serialize;

#[derive(Serialize)]
struct Creation {
    id: u32,
    race: u32,
    class: u32,
    base: [i32; 5],
    points: u16,
    looks: Option<u32>,
    right_hand: u32,
    left_hand: u32,
    parts: [u32; 10],
}

#[derive(Serialize)]
struct Nation {
    id: u8,
    name: String,
    history: String,
    king_label: String,
    #[serde(skip_serializing_if = "Option::is_none")]
    create_text: Option<String>,
    select_scene: Option<AssetId>,
}

#[derive(Serialize)]
struct Race {
    id: u32,
    nation: u8,
    name: String,
    help: String,
    default_class: u32,
    looks: u32,
    face_count: u8,
    hair_count: u8,
    select_character: Option<AssetId>,
}

#[derive(Serialize)]
struct Class {
    id: u32,
    nation: u8,
    name: String,
    help: Option<String>,
    line: Option<u32>,
    create_slot: Option<u8>,
    favoured: [u8; 2],
}

#[derive(Serialize)]
struct Stat {
    id: u8,
    order: u8,
    ui_key: &'static str,
    name: String,
    help: String,
}

#[derive(Serialize)]
struct RaceLook {
    id: u32,
    race: u32,
    line: u32,
    looks: u32,
}

/// The races of the stock profile (MAP-196): id, nation, help text and default class.
const RACES: [(u32, u8, u32, u32); 7] = [
    (1, 1, 3211, 101),
    (2, 1, 3216, 102),
    (3, 1, 3218, 103),
    (4, 1, 3214, 104),
    (11, 2, 3203, 201),
    (12, 2, 3206, 202),
    (13, 2, 3204, 204),
];

/// The classes 1534's creation rows give each race (MAP-195): the classes a row keyed by its race alone stands for.
const RACE_CLASSES: [(u32, &[u32]); 7] = [
    (1, &[101]),
    (2, &[102, 104]),
    (3, &[103]),
    (4, &[103, 104]),
    (11, &[201]),
    (12, &[201, 202, 203, 204]),
    (13, &[201, 202, 203, 204]),
];

/// An older client's creation row keyed by its race alone (a key below 10,000, as in 1.097 and 1.264) stands for each
/// class 1534's rows give that race, keyed race × 10,000 + class with the row's values (Q-2133). Returns each race so
/// expanded with its classes; a race with no 1534 classes keeps its row, which `unknown_races` then counts.
pub(super) fn by_class(table: &mut CreationTable) -> Vec<(u32, &'static [u32])> {
    let mut expanded = Vec::new();
    let mut rows = Vec::with_capacity(table.rows.len());
    for row in std::mem::take(&mut table.rows) {
        let classes = (row.key < 10_000)
            .then(|| RACE_CLASSES.iter().find(|(race, _)| *race == row.key))
            .flatten();
        let Some((race, classes)) = classes else {
            rows.push(row);
            continue;
        };
        expanded.push((*race, *classes));
        for class in *classes {
            rows.push(CreationRow {
                key: race * 10_000 + class,
                race_name: row.race_name.clone(),
                ..row
            });
        }
    }
    table.rows = rows;
    expanded
}

/// CONV-070: the keys of the creation rows whose race is none of the stock profile's (a later client's new races, the
/// Steam client's 6 and 14), which `write` leaves out and the report counts: they wait for the profile to have those
/// races (Q-1873).
pub(super) fn unknown_races(table: &CreationTable) -> Vec<u32> {
    table
        .rows
        .iter()
        .filter(|row| !RACES.iter().any(|(id, ..)| *id == row.race()))
        .map(|row| row.key)
        .collect()
}

pub(super) fn write(
    table: &CreationTable,
    strings: &mut BTreeMap<String, String>,
    package: &Package,
) -> FormatResult<Vec<ValidatedAsset>> {
    let has_looks = package.asset(&"tables/looks.toml".parse()?).is_some();
    // MAP-196: the race 4 class 103 line's own look, row 5. A client without that row (the 1.298 client, CONV-062)
    // gives the line no look of its own.
    let line_look = has_looks && looks_row(package, 5)?;
    let has_front = front::select_scene(package, 1)?.is_some();
    let create_screen = front::create_screen(package)?;
    let mut rows = Vec::new();
    let mut race_names = BTreeMap::new();
    let unknown = unknown_races(table);
    for row in table.rows.iter().filter(|row| !unknown.contains(&row.key)) {
        let mut parts = row.body_items;
        parts[2] = 0;
        race_names.entry(row.race()).or_insert(&row.race_name);
        rows.push(Creation {
            id: row.key,
            race: row.race(),
            class: row.class(),
            base: row.stats,
            points: row.free_points.try_into()?,
            looks: (line_look && row.race() == 4 && row.class() == 103).then_some(5),
            right_hand: row.right_hand,
            left_hand: row.left_hand,
            parts,
        });
    }

    // KOP-071: omit the nullable create_text field for both nations, except with MAP-198B's create screen (Q-2262).
    let nations = [(1, 10421, 11414), (2, 10422, 11415)]
        .map(|(id, history, king_label)| {
            Ok(Nation {
                id,
                name: if has_front {
                    format!("ko.front.nation.{id}")
                } else {
                    super::insert_text(strings, format!("ko.front.nation.{id}"), format!("Nation {id}"))
                },
                history: text_ref(history),
                king_label: text_ref(king_label),
                create_text: create_screen
                    .then(|| {
                        crate::version::OLDER_CREATE_TEXTS
                            .iter()
                            .find(|&&(nation, _)| nation == id)
                    })
                    .flatten()
                    .map(|&(_, text)| text.to_owned()),
                select_scene: front::select_scene(package, id)?,
            })
        })
        .into_iter()
        .collect::<FormatResult<Vec<_>>>()?;
    let races = RACES
        .map(|(id, nation, help, default_class)| {
            let name = if has_front {
                format!("ko.front.race.{id}")
            } else {
                race_names.get(&id).filter(|name| !name.is_empty()).map_or_else(
                    || text_ref(help),
                    |name| super::insert_text(strings, format!("ko.front.race.{id}"), super::text(name)),
                )
            };
            Ok(Race {
                id,
                nation,
                name,
                help: text_ref(help),
                default_class,
                looks: if has_looks { id } else { 0 },
                face_count: 4,
                hair_count: 3,
                select_character: front::select_character(package, id)?,
            })
        })
        .into_iter()
        .collect::<FormatResult<Vec<_>>>()?;
    let mut classes = Vec::new();
    for (nation, help, mastery) in [
        (
            1,
            [3217, 3215, 3212, 3213],
            [1409, 1411, 1412, 1414, 1416, 1413, 1415, 1410],
        ),
        (
            2,
            [3209, 3208, 3205, 3207],
            [1402, 1407, 1408, 1401, 1406, 1405, 1403, 1404],
        ),
    ] {
        let prefix = u32::from(nation) * 100;
        let favoured = [[1, 2], [3, 2], [4, 5], [1, 4]];
        for (index, (name, help)) in [1420, 1418, 1421, 1417].into_iter().zip(help).enumerate() {
            let slot = u8::try_from(index + 1)?;
            classes.push(Class {
                id: prefix + u32::from(slot),
                nation,
                name: text_ref(name),
                help: Some(text_ref(help)),
                line: None,
                create_slot: Some(slot),
                favoured: favoured[index],
            });
        }
        for (index, name) in mastery.into_iter().enumerate() {
            classes.push(Class {
                id: prefix + u32::try_from(index + 5)?,
                nation,
                name: text_ref(name),
                help: None,
                line: class_line(prefix + u32::try_from(index + 5)?),
                create_slot: None,
                favoured: favoured[index / 2],
            });
        }
    }
    let stats = [
        ("str", "str", "Strength", 3219),
        ("sta", "sta", "Health", 3220),
        ("dex", "dex", "Dexterity", 3202),
        ("int", "int", "Intelligence", 3210),
        ("mp", "map", "Magic Power", 3201),
    ]
    .into_iter()
    .zip(1..)
    .map(|((stat, ui_key, label, help), id)| Stat {
        id,
        order: id,
        ui_key,
        name: if has_front {
            format!("ko.front.stat.{stat}")
        } else {
            super::insert_text(strings, format!("ko.front.stat.{stat}"), label.into())
        },
        help: text_ref(help),
    })
    .collect();
    let mut assets = vec![
        table_asset("creation", Role::Both, rows)?,
        table_asset("nations", Role::Both, nations)?,
        table_asset("races", Role::Both, races)?,
        table_asset("classes", Role::Both, classes)?,
        table_asset("creation_stats", Role::Both, stats)?,
    ];
    if line_look {
        assets.push(table_asset(
            "race_looks",
            Role::Both,
            vec![RaceLook {
                id: 1,
                race: 4,
                line: 103,
                looks: 5,
            }],
        )?);
    }
    Ok(assets)
}

/// The classes the converted class table holds: for each nation n, n × 100 + 1 – 4 the base classes and
/// n × 100 + 5 – 12 their promotions.
pub(crate) fn class_ids() -> impl Iterator<Item = u32> {
    [100, 200]
        .into_iter()
        .flat_map(|prefix| (1..=12).map(move |slot| prefix + slot))
}

/// The `line` of a converted class: a promotion (n × 100 + 5 – 12) belongs to its base class, two promotions to each;
/// a base class has none.
pub(crate) fn class_line(id: u32) -> Option<u32> {
    let slot = id % 100;
    (5..=12).contains(&slot).then(|| id - slot + (slot - 5) / 2 + 1)
}

/// Whether the converted looks table has row `id`.
fn looks_row(package: &Package, id: i64) -> FormatResult<bool> {
    let Some(asset) = package.asset(&"tables/looks.toml".parse()?) else {
        return Ok(false);
    };
    let doc: toml::Table = toml::from_slice(&asset.bytes)?;
    Ok(doc
        .get("row")
        .and_then(toml::Value::as_array)
        .is_some_and(|rows| {
            rows.iter()
                .any(|row| row.get("id").and_then(toml::Value::as_integer) == Some(id))
        }))
}

fn text_ref(id: u32) -> String {
    format!("ko.text.{id}")
}

#[cfg(test)]
mod tests {
    use std::collections::BTreeMap;

    use cs_pack_core::{AssetKind, Role};
    use ko_formats::{
        tables::creation::CreationTable,
        tbl::{Cell, Column},
    };

    use super::write;
    use crate::{
        asset::ValidatedAsset,
        test_support::{tbl, text},
        writer::Package,
    };

    /// A stock `NewChrValue.tbl` (51g §2.11): key, race name, five stats, free points, both hands, ten parts.
    fn table(rows: &[(u32, [i32; 6], [u32; 12])]) -> Vec<u8> {
        use Column::{I32, String, U32};
        let columns = [
            U32, String, I32, I32, I32, I32, I32, I32, U32, U32, U32, U32, U32, U32, U32, U32, U32, U32, U32,
            U32,
        ];
        let rows: Vec<Vec<Cell>> = rows
            .iter()
            .map(|(key, stats, items)| {
                [Cell::U32(*key), text("synthetic")]
                    .into_iter()
                    .chain(stats.iter().map(|&value| Cell::I32(value)))
                    .chain(items.iter().map(|&value| Cell::U32(value)))
                    .collect()
            })
            .collect();
        tbl(&columns, &rows)
    }

    fn rows(asset: &ValidatedAsset) -> Vec<toml::Value> {
        let table: toml::Table = toml::from_slice(&asset.asset().bytes).unwrap();
        table["row"].as_array().unwrap().clone()
    }

    /// MAP-195 (Q-2133): an older client's row keyed by its race alone stands for each class 1534's rows give that race, with
    /// the row's values; a race-keyed row of a race with no 1534 classes, and a race × 10,000 + class row, are kept.
    #[test]
    fn map_195_a_race_keyed_row_stands_for_its_classes() {
        let mut items = [0; 12];
        items[0] = 120_000;
        let mut stock = CreationTable::from_slice(&table(&[
            (4, [50, 60, 70, 80, 90, 10], items),
            (13, [65, 65, 60, 50, 50, 9], [0; 12]),
            (7, [1, 1, 1, 1, 1, 1], [0; 12]),
            (10101, [2, 2, 2, 2, 2, 2], [0; 12]),
        ]))
        .unwrap();
        let races: Vec<_> = super::by_class(&mut stock)
            .into_iter()
            .map(|(race, _)| race)
            .collect();
        assert_eq!(races, [4, 13]);
        let keys: Vec<_> = stock.rows.iter().map(|row| row.key).collect();
        assert_eq!(keys, [40103, 40104, 7, 130_201, 130_202, 130_203, 130_204, 10101]);
        let line = &stock.rows[1];
        assert_eq!((line.race(), line.class()), (4, 104));
        assert_eq!(
            (line.stats, line.free_points, line.right_hand),
            ([50, 60, 70, 80, 90], 10, 120_000)
        );
        assert_eq!(stock.rows[3].free_points, 9);
        assert_eq!(super::unknown_races(&stock), [7]);
    }

    /// MAP-195 and MAP-196: each row → a `creation` row: id, race = key div 10,000, class = key mod 10,000, the five base stats,
    /// points, both hands and the ten parts with the face entry 0; `looks` 5 for key 40103 only (with a converted
    /// looks table). The table goes through the stock reader.
    #[test]
    fn map_195_196_creation_rows_and_race_looks() {
        let parts = [101, 201, 301, 401, 501, 601, 701, 801, 901, 1001];
        let mut items = [0; 12];
        items[0] = 110_000;
        items[2..].copy_from_slice(&parts);
        let stock = CreationTable::from_slice(&table(&[
            (40103, [50, 60, 70, 80, 90, 10], items),
            (110_201, [65, 65, 60, 50, 50, 10], [0; 12]),
        ]))
        .unwrap();
        let mut package = Package::default();
        package
            .add(vec![
                ValidatedAsset::toml(
                    "tables/looks.toml",
                    AssetKind::Table,
                    Role::Both,
                    &toml::from_str::<toml::Table>("row = [{ id = 5 }]").unwrap(),
                )
                .unwrap(),
            ])
            .unwrap();
        // CONV-062: a looks table without row 5 (the 1.298 client's) gives the line no look and no `race_looks`.
        let mut without = Package::default();
        without
            .add(vec![
                ValidatedAsset::toml(
                    "tables/looks.toml",
                    AssetKind::Table,
                    Role::Both,
                    &toml::from_str::<toml::Table>("row = [{ id = 1 }]").unwrap(),
                )
                .unwrap(),
            ])
            .unwrap();
        let assets = write(&stock, &mut BTreeMap::new(), &without).unwrap();
        assert!(
            assets
                .iter()
                .all(|asset| asset.asset().id.as_str() != "tables/race_looks.toml")
        );
        let assets = write(&stock, &mut BTreeMap::new(), &package).unwrap();
        let creation = assets
            .iter()
            .find(|asset| asset.asset().id.as_str() == "tables/creation.toml")
            .unwrap();
        let rows = rows(creation);
        let int = |row: &toml::Value, key: &str| row[key].as_integer().unwrap();
        let ints = |row: &toml::Value, key: &str| {
            row[key]
                .as_array()
                .unwrap()
                .iter()
                .map(|v| v.as_integer().unwrap())
                .collect::<Vec<_>>()
        };
        assert_eq!(
            (int(&rows[0], "id"), int(&rows[0], "race"), int(&rows[0], "class")),
            (40103, 4, 103)
        );
        assert_eq!(ints(&rows[0], "base"), [50, 60, 70, 80, 90]);
        assert_eq!(int(&rows[0], "points"), 10);
        assert_eq!(
            (int(&rows[0], "right_hand"), int(&rows[0], "left_hand")),
            (110_000, 0)
        );
        assert_eq!(
            ints(&rows[0], "parts"),
            [101, 201, 0, 401, 501, 601, 701, 801, 901, 1001]
        );
        assert_eq!(int(&rows[0], "looks"), 5);
        assert_eq!((int(&rows[1], "race"), int(&rows[1], "class")), (11, 201));
        assert!(rows[1].get("looks").is_none());

        // MAP-196: `races.looks` = the race number, faces 4 and hair 3 for every race; one `race_looks` row.
        let table = |id: &str| rows_of(&assets, id);
        let races = table("tables/races.toml");
        assert_eq!(
            races.iter().map(|race| int(race, "id")).collect::<Vec<_>>(),
            [1, 2, 3, 4, 11, 12, 13]
        );
        for race in &races {
            assert_eq!(int(race, "looks"), int(race, "id"));
            assert_eq!((int(race, "face_count"), int(race, "hair_count")), (4, 3));
        }
        let race_looks = table("tables/race_looks.toml");
        assert_eq!(race_looks.len(), 1);
        assert_eq!(
            (
                int(&race_looks[0], "race"),
                int(&race_looks[0], "line"),
                int(&race_looks[0], "looks")
            ),
            (4, 103, 5)
        );
        // Without a converted looks table, no race has looks and there is no `race_looks` table.
        let assets = write(&stock, &mut BTreeMap::new(), &Package::default()).unwrap();
        assert!(
            rows_of(&assets, "tables/races.toml")
                .iter()
                .all(|race| int(race, "looks") == 0)
        );
        assert!(
            assets
                .iter()
                .all(|asset| asset.asset().id.as_str() != "tables/race_looks.toml")
        );
    }

    /// KOP-071: the `nations`, `races`, `classes` and `creation_stats` rows, with the front end's scenes and select
    /// characters converted (their names then are the `ko.front.*` profile strings): every value of 53 §8.1's
    /// tables, `create_text` absent (null), each mastery class's `line` its base class and its `favoured` the base
    /// class's. The creation table goes through the stock reader.
    #[test]
    fn kop_071_nation_race_class_and_stat_rows() {
        let stock = CreationTable::from_slice(&table(&[(10101, [65, 65, 60, 50, 50, 10], [0; 12])])).unwrap();
        let mut package = Package::default();
        let mut placeholders = vec![];
        for id in ["profile/front/scenes/ka.toml", "profile/front/scenes/el.toml"]
            .into_iter()
            .map(str::to_owned)
            .chain(
                ["ka_at", "ka_tu", "ka_wt", "ka_pu", "el_ba", "el_rm", "el_rf"]
                    .map(|race| format!("chrselect/upc_{race}.cschr")),
            )
        {
            let kind = if id.ends_with(".cschr") {
                AssetKind::Character
            } else {
                AssetKind::Profile
            };
            placeholders.push(ValidatedAsset::toml(&id, kind, Role::Client, &toml::Table::new()).unwrap());
        }
        package.add(placeholders).unwrap();
        let assets = write(&stock, &mut BTreeMap::new(), &package).unwrap();
        let table = |id: &str| rows_of(&assets, id);
        let int = |row: &toml::Value, key: &str| row[key].as_integer().unwrap();
        let text =
            |row: &toml::Value, key: &str| row.get(key).and_then(toml::Value::as_str).map(str::to_owned);

        let nations: Vec<_> = table("tables/nations.toml")
            .iter()
            .map(|row| {
                assert!(row.get("create_text").is_none());
                (
                    int(row, "id"),
                    ["name", "history", "king_label", "select_scene"].map(|key| text(row, key).unwrap()),
                )
            })
            .collect();
        assert_eq!(
            nations,
            [
                (
                    1,
                    [
                        "ko.front.nation.1",
                        "ko.text.10421",
                        "ko.text.11414",
                        "profile/front/scenes/ka.toml"
                    ]
                    .map(str::to_owned)
                ),
                (
                    2,
                    [
                        "ko.front.nation.2",
                        "ko.text.10422",
                        "ko.text.11415",
                        "profile/front/scenes/el.toml"
                    ]
                    .map(str::to_owned)
                ),
            ]
        );

        let races: Vec<_> = table("tables/races.toml")
            .iter()
            .map(|row| {
                assert_eq!(
                    text(row, "name"),
                    Some(format!("ko.front.race.{}", int(row, "id")))
                );
                assert_eq!((int(row, "face_count"), int(row, "hair_count")), (4, 3));
                (
                    int(row, "id"),
                    int(row, "nation"),
                    text(row, "help").unwrap(),
                    int(row, "default_class"),
                    text(row, "select_character").unwrap(),
                )
            })
            .collect();
        let expected_races = [
            (1, 1, 3211, 101, "ka_at"),
            (2, 1, 3216, 102, "ka_tu"),
            (3, 1, 3218, 103, "ka_wt"),
            (4, 1, 3214, 104, "ka_pu"),
            (11, 2, 3203, 201, "el_ba"),
            (12, 2, 3206, 202, "el_rm"),
            (13, 2, 3204, 204, "el_rf"),
        ]
        .map(|(id, nation, help, class, rig)| {
            (
                id,
                nation,
                format!("ko.text.{help}"),
                class,
                format!("chrselect/upc_{rig}.cschr"),
            )
        });
        assert_eq!(races, expected_races);

        let classes: BTreeMap<i64, toml::Value> = table("tables/classes.toml")
            .into_iter()
            .map(|row| (int(&row, "id"), row))
            .collect();
        let ids: Vec<_> = classes.keys().copied().collect();
        assert_eq!(ids, (101..=112).chain(201..=212).collect::<Vec<_>>());
        let favoured = |row: &toml::Value| -> Vec<i64> {
            row["favoured"]
                .as_array()
                .unwrap()
                .iter()
                .map(|v| v.as_integer().unwrap())
                .collect()
        };
        for (id, help, slot, favours, name) in [
            (101, 3217, 1, [1, 2], 1420),
            (102, 3215, 2, [3, 2], 1418),
            (103, 3212, 3, [4, 5], 1421),
            (104, 3213, 4, [1, 4], 1417),
            (201, 3209, 1, [1, 2], 1420),
            (202, 3208, 2, [3, 2], 1418),
            (203, 3205, 3, [4, 5], 1421),
            (204, 3207, 4, [1, 4], 1417),
        ] {
            let row = &classes[&id];
            assert_eq!(int(row, "nation"), id / 100, "{id}");
            assert_eq!(text(row, "help"), Some(format!("ko.text.{help}")), "{id}");
            assert_eq!(int(row, "create_slot"), slot, "{id}");
            assert_eq!(favoured(row), favours, "{id}");
            assert_eq!(text(row, "name"), Some(format!("ko.text.{name}")), "{id}");
            assert!(row.get("line").is_none(), "{id}");
        }
        let mastery_names = [
            (105, 1409),
            (106, 1411),
            (107, 1412),
            (108, 1414),
            (109, 1416),
            (110, 1413),
            (111, 1415),
            (112, 1410),
            (205, 1402),
            (206, 1407),
            (207, 1408),
            (208, 1401),
            (209, 1406),
            (210, 1405),
            (211, 1403),
            (212, 1404),
        ];
        for (id, name) in mastery_names {
            let row = &classes[&id];
            let line = id / 100 * 100 + (id % 100 - 5) / 2 + 1;
            assert_eq!(int(row, "line"), line, "{id}");
            assert_eq!(favoured(row), favoured(&classes[&line]), "{id}");
            assert_eq!(text(row, "name"), Some(format!("ko.text.{name}")), "{id}");
            assert!(
                row.get("help").is_none() && row.get("create_slot").is_none(),
                "{id}"
            );
        }

        let stats: Vec<_> = table("tables/creation_stats.toml")
            .iter()
            .map(|row| {
                assert_eq!(int(row, "order"), int(row, "id"));
                (
                    int(row, "id"),
                    text(row, "name").unwrap(),
                    text(row, "help").unwrap(),
                    text(row, "ui_key").unwrap(),
                )
            })
            .collect();
        let expected_stats = [
            (1, "str", 3219, "str"),
            (2, "sta", 3220, "sta"),
            (3, "dex", 3202, "dex"),
            (4, "int", 3210, "int"),
            (5, "mp", 3201, "map"),
        ]
        .map(|(id, stat, help, key)| {
            (
                id,
                format!("ko.front.stat.{stat}"),
                format!("ko.text.{help}"),
                key.to_owned(),
            )
        });
        assert_eq!(stats, expected_stats);
    }

    fn rows_of(assets: &[ValidatedAsset], id: &str) -> Vec<toml::Value> {
        rows(
            assets
                .iter()
                .find(|asset| asset.asset().id.as_str() == id)
                .unwrap(),
        )
    }
}
