//! MAP-903 (Q-2655): walkable NPCs. A spawn whose template's look has `walk_on` gets `surface`, and its zone one
//! `[[surface]]` per look: the look's collision part's triangles as the character conversion wrote them (ZON-105);
//! each such look leans open as ENT-084 says.

use std::collections::{BTreeMap, BTreeSet};

use cs_formats::{
    character::{descriptor, part},
    mesh::Indices,
};
use toml::{Table, Value};

use super::ServerReport;
use crate::{plugin::FormatResult, profile::skill_tables::package_rows, writer::Package};

/// ZON-105: the most triangles a surface holds.
const MAX_TRIANGLES: usize = 4096;

/// ENT-084 (Q-2672): a walkable look's lean columns and their values.
const LEAN: [(&str, i64); 2] = [("open_lean", 110), ("lean_speed", 45)];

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

/// MAP-903: each walkable look's surface by the templates that have the look, and its triangles; the reasons a
/// walkable look gives none.
#[derive(Debug, Default)]
pub(crate) struct Walkable {
    pub surface_of: BTreeMap<u32, String>,
    pub triangles: BTreeMap<String, Vec<[f32; 9]>>,
    pub unreadable: Vec<String>,
}

/// MAP-903: the templates whose look has `walk_on`, each with its look's surface, and each surface's triangles (the
/// look's collision part, in its own space). A look whose collision part cannot be read gives none, with a reason.
pub(crate) fn walkable(package: &Package) -> FormatResult<Walkable> {
    let looks: BTreeMap<i64, String> = package_rows(package, "looks")?
        .into_iter()
        .filter(|row| row.get("walk_on").and_then(Value::as_bool) == Some(true))
        .filter_map(|row| {
            Some((
                row.get("id")?.as_integer()?,
                row.get("character")?.as_str()?.to_owned(),
            ))
        })
        .collect();
    let mut walkable = Walkable::default();
    if looks.is_empty() {
        return Ok(walkable);
    }
    let templates: BTreeMap<u32, i64> = package_rows(package, "npc_templates")?
        .into_iter()
        .filter_map(|row| {
            let look = row.get("look")?.as_integer()?;
            looks.contains_key(&look).then_some(())?;
            Some((u32::try_from(row.get("id")?.as_integer()?).ok()?, look))
        })
        .collect();
    let used: BTreeSet<i64> = templates.values().copied().collect();
    for look in used {
        match triangles(package, &looks[&look])? {
            Ok(values) => {
                let triangles = values
                    .iter()
                    .filter_map(|triangle| {
                        let numbers: Vec<f32> = triangle
                            .as_array()?
                            .iter()
                            .filter_map(|number| number.as_float().map(|number| number as f32))
                            .collect();
                        <[f32; 9]>::try_from(numbers).ok()
                    })
                    .collect();
                walkable.triangles.insert(name(look), triangles);
            }
            Err(reason) => walkable
                .unreadable
                .push(format!("MAP-903: look {look} gives no surface: {reason}")),
        }
    }
    for (template, look) in templates {
        if walkable.triangles.contains_key(&name(look)) {
            walkable.surface_of.insert(template, name(look));
        }
    }
    Ok(walkable)
}

/// ENT-084 (Q-2672): each walkable look leans open by 110 degrees at 45 degrees a second.
pub(crate) fn write_lean(package: &mut Package, report: &mut ServerReport) -> FormatResult<()> {
    let mut rows = package_rows(package, "looks")?;
    let mut changed = false;
    for row in &mut rows {
        if row.get("walk_on").and_then(Value::as_bool) == Some(true) {
            for (column, value) in LEAN {
                row.insert(column.to_owned(), Value::Integer(value));
            }
            changed = true;
        }
    }
    let id = "tables/looks.toml";
    if changed && let Some(role) = package.asset(&id.parse()?).map(|asset| asset.role) {
        let document = Table::from_iter([(
            "row".to_owned(),
            Value::Array(rows.into_iter().map(Value::Table).collect()),
        )]);
        package.replace(crate::asset::ValidatedAsset::toml(
            id,
            cs_pack_core::AssetKind::Table,
            role,
            &document,
        )?)?;
        report.tables.insert("looks".to_owned());
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use std::collections::BTreeMap;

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

    /// The pinned zone server format reads `[[surface]]` and `[[spawn]].surface` (ZON-105), so both are written.
    #[test]
    fn map_903_the_pinned_zone_format_has_surfaces() {
        let with_surface = "format = 1\n[start]\nposition = [1.0, 0.0, -1.0]\nheading = 0.0\n[[surface]]\nname = \"look.1\"\ntriangles = [[0, 0, 0, 1, 0, 0, 0, 0, 1]]\n";
        let server = toml::from_str::<cs_formats::zone_server::ZoneServer>(with_surface).unwrap();
        assert_eq!(server.surfaces.len(), 1);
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
        let walkable = super::walkable(&package).unwrap();
        assert_eq!(
            walkable.surface_of,
            BTreeMap::from([
                (108_110, "look.6700".to_owned()),
                (108_111, "look.6700".to_owned())
            ])
        );
        assert_eq!(
            walkable.triangles["look.6700"],
            [
                [0.0, 0.0, 0.0, 4.0, 0.0, 0.0, 0.0, 0.0, 4.0],
                [4.0, 0.0, 0.0, 4.0, 0.0, 4.0, 0.0, 0.0, 4.0]
            ]
        );
        assert_eq!(
            walkable.unreadable,
            ["MAP-903: look 6702 gives no surface: its character has no collision part"]
        );
        // ENT-084 (Q-2672): every walkable look leans open by 110 degrees at 45 a second.
        super::write_lean(&mut package, &mut report).unwrap();
        let leans: Vec<(i64, Option<i64>, Option<i64>)> = super::package_rows(&package, "looks")
            .unwrap()
            .iter()
            .map(|row| {
                (
                    row["id"].as_integer().unwrap(),
                    row.get("open_lean").and_then(toml::Value::as_integer),
                    row.get("lean_speed").and_then(toml::Value::as_integer),
                )
            })
            .collect();
        assert_eq!(
            leans,
            [
                (6700, Some(110), Some(45)),
                (6701, None, None),
                (6702, Some(110), Some(45))
            ]
        );
    }
}
