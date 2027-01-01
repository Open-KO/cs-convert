//! MAP-903 (Q-2655): walkable NPCs. A spawn whose template's look has `walk_on` gets `surface`, and its zone one
//! `[[surface]]` per look: the look's collision part's triangles as the character conversion wrote them (ZON-105).
//! The pinned zone server format declares neither, so both wait under `profile.keys_waiting`.

use std::{
    collections::{BTreeMap, BTreeSet},
    path::Path,
};

use cs_formats::{
    character::{descriptor, part},
    mesh::Indices,
};
use ko_formats::server_export::Severity;
use toml::{Table, Value};

use super::{ServerReport, zones::ZonesOutput};
use crate::{plugin::FormatResult, profile::skill_tables::package_rows, writer::Package};

/// ZON-105: the most triangles a surface holds.
const MAX_TRIANGLES: usize = 4096;

/// ENT-084 (Q-2672): the looks columns of a walkable look's lean, waiting as `looks.open_lean = 110` and
/// `looks.lean_speed = 45`.
const LEAN_COLUMNS: [(&str, &str); 2] = [
    ("open_lean", "looks.open_lean = 110"),
    ("lean_speed", "looks.lean_speed = 45"),
];

/// The file the findings name.
const FILE: &str = "tables/looks.toml";

/// The surface name of look `look`.
fn name(look: i64) -> String {
    format!("look.{look}")
}

/// The triangles of the collision part of `character`, each nine numbers, or why there are none.
fn triangles(package: &Package, character: &str) -> FormatResult<Result<Vec<Value>, String>> {
    let Some(asset) = package.asset(&character.parse()?) else {
        return Ok(Err(format!("its character {character} is not in the package")));
    };
    let Some(collision) = descriptor::parse(&asset.bytes)?.collision else {
        return Ok(Err("its character has no collision part".into()));
    };
    let Some(asset) = package.asset(&collision.parse()?) else {
        return Ok(Err(format!(
            "its collision part {collision} is not in the package"
        )));
    };
    let data = part::read(&asset.bytes)?;
    let mut triangles = Vec::new();
    for primitive in data.lods[0].iter().flatten() {
        let corners: Vec<usize> = match &primitive.indices {
            Indices::None => (0..primitive.positions.len()).collect(),
            Indices::U16(indices) => indices.iter().map(|&index| usize::from(index)).collect(),
            Indices::U32(indices) => indices
                .iter()
                .map(|&index| usize::try_from(index).expect("32-bit indices fit"))
                .collect(),
        };
        for corner in corners.as_chunks::<3>().0 {
            let mut numbers = Vec::with_capacity(9);
            for &index in corner {
                let Some(position) = primitive.positions.get(index) else {
                    return Ok(Err(format!(
                        "its collision part indexes past its {} positions",
                        primitive.positions.len()
                    )));
                };
                numbers.extend(position.iter().map(|&number| Value::Float(f64::from(number))));
            }
            triangles.push(Value::Array(numbers));
        }
    }
    if triangles.is_empty() || triangles.len() > MAX_TRIANGLES {
        return Ok(Err(format!(
            "its collision part has {} triangles, not 1 to {MAX_TRIANGLES}",
            triangles.len()
        )));
    }
    Ok(Ok(triangles))
}

/// MAP-903: the surfaces of the zones' walkable spawns and the spawns that name them, as waiting values: `surface`
/// (per zone, each look's name and triangles) and `spawn.surface` (per zone, each template and its surface). A look
/// whose collision part cannot be read is left out with a warning, and so are its spawns' surfaces.
pub(crate) fn write(zones: &ZonesOutput, package: &Package, report: &mut ServerReport) -> FormatResult<()> {
    let spawned = zones
        .zone_servers
        .iter()
        .map(|(&zone, server)| (zone, server.spawns.iter().map(|spawn| spawn.template).collect()))
        .collect();
    write_spawned(&spawned, package, report)
}

/// [`write`] for each zone's spawned templates.
fn write_spawned(
    spawned: &BTreeMap<u16, BTreeSet<u32>>,
    package: &Package,
    report: &mut ServerReport,
) -> FormatResult<()> {
    let walkable: BTreeMap<i64, String> = package_rows(package, "looks")?
        .into_iter()
        .filter(|row| row.get("walk_on").and_then(Value::as_bool) == Some(true))
        .filter_map(|row| {
            Some((
                row.get("id")?.as_integer()?,
                row.get("character")?.as_str()?.to_owned(),
            ))
        })
        .collect();
    if walkable.is_empty() {
        return Ok(());
    }
    // Q-2672: a walkable look leans open by 110 degrees at 45 degrees a second (ENT-084); the pinned looks table declares
    // neither column, so both wait.
    let engine = cs_profile::engine::engine_tables()?;
    for (column, waiting) in LEAN_COLUMNS {
        if engine
            .get("looks")
            .is_some_and(|schema| schema.column(column).is_none())
        {
            report.tables_waiting.insert(waiting, "ENT-084 (Q-2672)");
        }
    }
    let looks: BTreeMap<u32, i64> = package_rows(package, "npc_templates")?
        .into_iter()
        .filter_map(|row| {
            let look = row.get("look")?.as_integer()?;
            walkable.contains_key(&look).then_some(())?;
            Some((u32::try_from(row.get("id")?.as_integer()?).ok()?, look))
        })
        .collect();
    let mut read: BTreeMap<i64, Option<Vec<Value>>> = BTreeMap::new();
    let mut surfaces = Vec::new();
    let mut spawns = Vec::new();
    for (&zone, templates) in spawned {
        let used: BTreeSet<(u32, i64)> = templates
            .iter()
            .filter_map(|&template| Some((template, *looks.get(&template)?)))
            .collect();
        let mut named = BTreeSet::new();
        for (template, look) in used {
            if let std::collections::btree_map::Entry::Vacant(entry) = read.entry(look) {
                let triangles = match triangles(package, &walkable[&look])? {
                    Ok(triangles) => Some(triangles),
                    Err(reason) => {
                        report.find(
                            Severity::Warning,
                            Path::new(FILE),
                            0,
                            None,
                            format!("MAP-903: look {look} gives no surface: {reason}"),
                        );
                        None
                    }
                };
                entry.insert(triangles);
            }
            let Some(triangles) = &read[&look] else {
                continue;
            };
            if named.insert(look) {
                surfaces.push(Value::Table(Table::from_iter([
                    ("zone".to_owned(), Value::Integer(i64::from(zone))),
                    ("name".to_owned(), Value::String(name(look))),
                    ("triangles".to_owned(), Value::Array(triangles.clone())),
                ])));
            }
            spawns.push(Value::Table(Table::from_iter([
                ("zone".to_owned(), Value::Integer(i64::from(zone))),
                ("template".to_owned(), Value::Integer(i64::from(template))),
                ("surface".to_owned(), Value::String(name(look))),
            ])));
        }
    }
    if !surfaces.is_empty() {
        report
            .values_waiting
            .insert("surface".into(), Value::Array(surfaces));
        report
            .values_waiting
            .insert("spawn.surface".into(), Value::Array(spawns));
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use std::collections::{BTreeMap, BTreeSet};

    use super::super::{NpcHostility, ServerData, tables, templates};
    use crate::{
        asset::{Asset, ValidatedAsset},
        writer::Package,
    };
    use cs_formats::character::{
        descriptor::Character,
        part::{self, PartData, PartJoint, PartPrimitive},
    };
    use cs_pack_core::{AssetKind, Role};

    /// The pinned zone server format declares neither `[[surface]]` nor `[[spawn]].surface` (ZON-105), so both wait.
    #[test]
    fn map_903_the_pinned_zone_format_has_no_surface() {
        let with_surface = "format = 1\nzone = 1\n[[surface]]\nname = \"look.1\"\ntriangles = [[0, 0, 0, 1, 0, 0, 0, 0, 1]]\n";
        let error = toml::from_str::<cs_formats::zone_server::ZoneServer>(with_surface).unwrap_err();
        assert!(error.to_string().contains("unknown field `surface`"), "{error}");
    }

    /// MAP-903 (Q-2655): a spawned template whose look has `walk_on` gets its look's surface, the collision part's
    /// triangles in the part's own space; a zone lists each look once. A look that is not walkable, or not spawned,
    /// gives none, and a walkable look whose character has no collision part is left out with a warning.
    #[test]
    fn map_903_walkable_spawns_name_their_looks_surface() {
        let server = tempfile::tempdir().unwrap();
        let data = ServerData::new(
            server.path().into(),
            templates::menu_tests::export(server.path(), &[], &[]),
            NpcHostility::Literal,
        );
        let mut report = data.report();
        let mut package = Package::default();
        let mut collision = PartData::new(vec![PartJoint {
            name: None,
            parent: None,
            inverse_bind_matrix: part::IDENTITY,
        }]);
        collision.materials.push(Default::default());
        let positions = vec![[0.0, 0.0, 0.0], [4.0, 0.0, 0.0], [0.0, 0.0, 4.0], [4.0, 0.0, 4.0]];
        let mut primitive = PartPrimitive::new(positions, vec![[0; 4]; 4], vec![[1.0, 0.0, 0.0, 0.0]; 4], 0);
        primitive.indices = cs_formats::mesh::Indices::U16(vec![0, 1, 2, 1, 3, 2]);
        collision.lods[0] = Some(vec![primitive]);
        let mut with = Character::new("skeletons/a.csskel", "timelines/a.cstime", "clips/a.csclips");
        with.collision = Some("parts/bridge.part.glb".into());
        let without = Character::new("skeletons/b.csskel", "timelines/b.cstime", "clips/b.csclips");
        let asset = |id: &str, kind: AssetKind, bytes: Vec<u8>| {
            ValidatedAsset::new(Asset {
                id: id.parse().unwrap(),
                kind,
                role: Role::Client,
                bytes,
            })
            .unwrap()
        };
        package
            .add(vec![
                asset(
                    "parts/bridge.part.glb",
                    AssetKind::Part,
                    collision.to_glb().unwrap(),
                ),
                asset(
                    "characters/bridge.cschr",
                    AssetKind::Character,
                    with.to_toml().into_bytes(),
                ),
                asset(
                    "characters/plain.cschr",
                    AssetKind::Character,
                    without.to_toml().into_bytes(),
                ),
            ])
            .unwrap();
        let look = |id: i64, walk_on: bool, character: &str| {
            toml::Table::from_iter([
                ("id".to_owned(), id.into()),
                ("walk_on".to_owned(), walk_on.into()),
                ("character".to_owned(), character.into()),
            ])
        };
        tables::write_source(
            "looks",
            Role::Both,
            vec![
                look(6700, true, "characters/bridge.cschr"),
                look(6701, false, "characters/bridge.cschr"),
                look(6702, true, "characters/plain.cschr"),
            ],
            &mut package,
            &mut report,
        )
        .unwrap();
        let template = |id: i64, look: i64| {
            toml::Table::from_iter([("id".to_owned(), id.into()), ("look".to_owned(), look.into())])
        };
        tables::write_source(
            "npc_templates",
            Role::Both,
            vec![
                template(108_110, 6700),
                template(108_111, 6700),
                template(108_112, 6701),
                template(108_113, 6702),
            ],
            &mut package,
            &mut report,
        )
        .unwrap();
        let spawned = BTreeMap::from([
            (870, BTreeSet::from([108_110, 108_111, 108_112, 108_113])),
            (210, BTreeSet::from([108_112])),
        ]);
        super::write_spawned(&spawned, &package, &mut report).unwrap();

        let surfaces = report.values_waiting["surface"].as_array().unwrap();
        assert_eq!(surfaces.len(), 1);
        assert_eq!(surfaces[0]["zone"].as_integer(), Some(870));
        assert_eq!(surfaces[0]["name"].as_str(), Some("look.6700"));
        let triangles: Vec<Vec<f64>> = surfaces[0]["triangles"]
            .as_array()
            .unwrap()
            .iter()
            .map(|triangle| {
                triangle
                    .as_array()
                    .unwrap()
                    .iter()
                    .map(|n| n.as_float().unwrap())
                    .collect()
            })
            .collect();
        assert_eq!(
            triangles,
            [
                [0.0, 0.0, 0.0, 4.0, 0.0, 0.0, 0.0, 0.0, 4.0],
                [4.0, 0.0, 0.0, 4.0, 0.0, 4.0, 0.0, 0.0, 4.0]
            ]
        );
        let spawns: Vec<(i64, i64, &str)> = report.values_waiting["spawn.surface"]
            .as_array()
            .unwrap()
            .iter()
            .map(|spawn| {
                (
                    spawn["zone"].as_integer().unwrap(),
                    spawn["template"].as_integer().unwrap(),
                    spawn["surface"].as_str().unwrap(),
                )
            })
            .collect();
        assert_eq!(spawns, [(870, 108_110, "look.6700"), (870, 108_111, "look.6700")]);
        assert_eq!(
            report
                .tables_waiting
                .keys()
                .copied()
                .filter(|key| key.starts_with("looks."))
                .collect::<Vec<_>>(),
            ["looks.lean_speed = 45", "looks.open_lean = 110"]
        );
        let reasons: Vec<String> = serde_json::to_value(&report).unwrap()["findings"]
            .as_array()
            .unwrap()
            .iter()
            .filter_map(|finding| {
                finding["reason"]
                    .as_str()
                    .filter(|r| r.starts_with("MAP-903"))
                    .map(str::to_owned)
            })
            .collect();
        assert_eq!(
            reasons,
            ["MAP-903: look 6702 gives no surface: its character has no collision part"]
        );
    }
}
