//! KOP-229, MAP-905 (Q-2682): the monuments of war 3's zone. Each NPC spawn of type 211 in zone 640 becomes the
//! monument of the flag area (MAP-634) that holds it; a source without them gets them supplied, with the arrival
//! points, when the client converts zone 640.

use std::collections::{BTreeMap, BTreeSet};

use ko_formats::server_export::{Cell, Row, ServerExport, Storage};

use super::{
    ServerReport,
    templates::NPC_TEMPLATE_OFFSET,
    zones::{HeadingDoc, SpawnAreaDoc, SpawnDoc, ZoneWarning, ZonesReport},
};

/// The zone of war 3.
pub(crate) const ZONE: u16 = 640;

/// MAP-905: the NPC type of a monument.
pub(super) const MONUMENT_TYPE: u8 = 211;

/// MAP-634: the id of flag 0's objective row; each flag's row is this plus its index, and a monument's link is its
/// row's id.
pub(crate) const FIRST_OBJECTIVE: u32 = 30_000;

/// MAP-905: the supplied monuments' stock places and nations, and their respawn seconds.
const SUPPLIED: [([i32; 2], u8); 7] = [
    ([680, 715], 1),
    ([226, 468], 2),
    ([338, 638], 2),
    ([506, 510], 0),
    ([667, 384], 1),
    ([806, 540], 1),
    ([337, 308], 2),
];
const RESPAWN: f32 = 120.0;

/// MAP-905: the supplied monuments' templates by nation: the NPC number and look. The numbers are those of the stock
/// rows that have them.
const TEMPLATES: [(u8, u32, i32); 3] = [(1, 24_527, 14_003), (2, 24_528, 14_004), (0, 24_529, 14_006)];

/// MAP-905: the supplied templates' level and hp.
const LEVEL: i32 = 80;
const HP: i32 = 350_000;

/// MAP-905: where each nation arrives in zone 640 when its monuments are supplied, in stock metres.
pub(super) const ARRIVALS: [(u8, [i32; 2]); 2] = [(1, [810, 780]), (2, [236, 230])];

/// A monument: its flag's index, the objective it is (its row's id), its nation at the war's opening and its template.
#[derive(Clone, Debug, PartialEq, Eq)]
pub(crate) struct Monument {
    pub index: u8,
    pub link: u32,
    pub nation: u8,
    pub template: u32,
}

/// The monuments of zone 640 and whether they were supplied.
#[derive(Clone, Debug, Default)]
pub(crate) struct Monuments {
    pub monuments: Vec<Monument>,
    pub supplied: bool,
}

/// MAP-905: a `K_NPC` row of type 211 for each nation's monument, when the client converts zone 640 and the source
/// has no NPC of that type; each supplied row is reported.
pub(crate) fn supply_templates(export: &mut ServerExport, client_has_zone: bool, report: &mut ServerReport) {
    if !client_has_zone {
        return;
    }
    let Some(table) = export.tables.get_mut("K_NPC") else {
        return;
    };
    let has_type = table
        .rows
        .iter()
        .any(|row| table.cell(row, "byType") == Some(&Cell::Integer(i32::from(MONUMENT_TYPE))));
    if has_type {
        return;
    }
    for (nation, npc, look) in TEMPLATES {
        let npc = i32::try_from(npc).expect("a small number");
        let cells = table
            .columns
            .iter()
            .map(|column| {
                let value = match column.name.as_ref() {
                    "sSid" => Some(npc),
                    "sPid" => Some(look),
                    "sSize" | "sBulk" => Some(100),
                    "byGroup" => Some(i32::from(nation)),
                    "byType" => Some(i32::from(MONUMENT_TYPE)),
                    "sLevel" => Some(LEVEL),
                    "iHpPoint" => Some(HP),
                    // Whole seconds, as the stock rows have them: 0 is refused.
                    "sAttackDelay" | "sStandtime" => Some(1000),
                    _ => None,
                };
                match column.storage {
                    Storage::Text => Cell::Text(String::new()),
                    Storage::Float64 => Cell::Real(f64::from(value.unwrap_or(0))),
                    _ => Cell::Integer(value.unwrap_or(0)),
                }
            })
            .collect();
        table.rows.push(Row { line: 0, cells });
        report.find(
            ko_formats::server_export::Severity::Warning,
            &table.file.clone(),
            0,
            Some("sSid"),
            format!(
                "MAP-905: template of NPC {npc} supplied: the source has no monument of type {MONUMENT_TYPE}"
            ),
        );
    }
}

/// Whether `area` (`min x, min z, max x, max z`) holds the point.
fn holds(area: [f32; 4], x: f32, z: f32) -> bool {
    (area[0]..=area[2]).contains(&x) && (area[1]..=area[3]).contains(&z)
}

/// MAP-905: links each type-211 spawn in zone 640 to the flag area that holds its area's centre, and supplies the
/// seven monuments when there is none; a monument in no area, or a second one in an area, stays a plain NPC and is
/// reported. `areas` are flags 0–6's areas (MAP-634); `groups` each NPC template's group.
pub(super) fn monuments(
    spawns_by_zone: &mut BTreeMap<u16, Vec<SpawnDoc>>,
    zone_converts: bool,
    template_by_type: &BTreeMap<u32, u8>,
    groups: &BTreeMap<u32, i32>,
    kept_templates: &BTreeSet<u32>,
    areas: &[Option<[f32; 4]>],
    report: &mut ZonesReport,
) -> Monuments {
    let mut found = Monuments::default();
    if !zone_converts {
        return found;
    }
    let file = format!("zones/{ZONE}.cszsrv");
    let warn = |report: &mut ZonesReport, reason: String| {
        report.warnings.push(ZoneWarning {
            cs_zone: Some(ZONE),
            file: file.clone(),
            reason,
        });
    };
    let spawns = spawns_by_zone.entry(ZONE).or_default();
    let mut any = false;
    for spawn in spawns.iter_mut() {
        if template_by_type.get(&spawn.template) != Some(&MONUMENT_TYPE) {
            continue;
        }
        any = true;
        let Some(SpawnAreaDoc { rect }) = spawn.area.as_ref() else {
            continue;
        };
        let (x, z) = ((rect[0] + rect[2]) / 2.0, (rect[1] + rect[3]) / 2.0);
        let index = areas
            .iter()
            .position(|area| area.is_some_and(|area| holds(area, x, z)));
        let Some(index) = index else {
            warn(
                report,
                format!(
                    "MAP-905: the type-{MONUMENT_TYPE} spawn of template {} at ({x}, {z}) is in no flag area; a plain NPC",
                    spawn.template
                ),
            );
            continue;
        };
        let index = u8::try_from(index).expect("seven areas");
        if found.monuments.iter().any(|monument| monument.index == index) {
            warn(
                report,
                format!(
                    "MAP-905: a second type-{MONUMENT_TYPE} spawn (template {}) in flag area {index}; a plain NPC",
                    spawn.template
                ),
            );
            continue;
        }
        let link = FIRST_OBJECTIVE + u32::from(index);
        spawn.objective = Some(link);
        let nation = match groups.get(&spawn.template) {
            Some(&group @ (1 | 2)) => u8::try_from(group).expect("1 or 2"),
            _ => 0,
        };
        found.monuments.push(Monument {
            index,
            link,
            nation,
            template: spawn.template,
        });
    }
    if any {
        found.monuments.sort_by_key(|monument| monument.index);
        return found;
    }
    for ([x, z], nation) in SUPPLIED {
        let template = TEMPLATES
            .iter()
            .find(|&&(owner, ..)| owner == nation)
            .map(|&(_, npc, _)| npc + NPC_TEMPLATE_OFFSET)
            .expect("a template per nation");
        if !kept_templates.contains(&template) {
            warn(
                report,
                format!(
                    "MAP-905: the monument at stock ({x}, {z}) is not supplied: the source has no template {template}"
                ),
            );
            continue;
        }
        let (x, z) = (x as f32, z as f32);
        let index = areas
            .iter()
            .position(|area| area.is_some_and(|area| holds(area, x, -z)))
            .and_then(|index| u8::try_from(index).ok());
        let objective = index.map(|index| FIRST_OBJECTIVE + u32::from(index));
        spawns.push(SpawnDoc {
            template,
            id_index: None,
            position: None,
            count: 1,
            heading: HeadingDoc::Radians(std::f32::consts::PI),
            respawn: Some(RESPAWN),
            movement: "stand",
            path: Vec::new(),
            respawn_mode: "always",
            placement: Some("first"),
            confine: None,
            zone_object: None,
            room: 0,
            area: Some(SpawnAreaDoc {
                rect: [x, -z, x + 1.0, -z + 1.0],
            }),
            marks: BTreeMap::new(),
            war: None,
            objective,
            talk_arg: None,
            surface: None,
            places: Vec::new(),
            line: None,
        });
        match (index, objective) {
            (Some(index), Some(link)) if !found.monuments.iter().any(|monument| monument.index == index) => {
                found.monuments.push(Monument {
                    index,
                    link,
                    nation,
                    template,
                });
                warn(
                    report,
                    format!(
                        "MAP-905: monument supplied at stock ({}, {}) for flag {index}, nation {nation}",
                        x as i32, z as i32
                    ),
                );
            }
            _ => warn(
                report,
                format!(
                    "MAP-905: monument supplied at stock ({}, {}) in no free flag area; a plain NPC",
                    x as i32, z as i32
                ),
            ),
        }
    }
    found.supplied = !found.monuments.is_empty();
    found.monuments.sort_by_key(|monument| monument.index);
    found
}

/// Each template's group, from the source's `K_NPC` rows.
pub(super) fn npc_groups(export: &ServerExport) -> BTreeMap<u32, i32> {
    let Some(table) = export.tables.get("K_NPC") else {
        return BTreeMap::new();
    };
    table
        .rows
        .iter()
        .filter_map(|row| {
            let (Some(Cell::Integer(sid)), Some(Cell::Integer(group))) =
                (table.cell(row, "sSid"), table.cell(row, "byGroup"))
            else {
                return None;
            };
            Some((u32::try_from(*sid).ok()? + NPC_TEMPLATE_OFFSET, *group))
        })
        .collect()
}
