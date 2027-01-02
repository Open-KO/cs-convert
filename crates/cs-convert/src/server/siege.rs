//! KOP-236, KOP-236A, MAP-906 (Q-2687): the siege's objects in the castle's zone: the monument from the server map's
//! object, the field where bases may stand, and each side's arrival rectangle; and the siege modes, as waiting
//! profile keys.

use std::collections::{BTreeMap, BTreeSet};

use ko_formats::server_maps::Smd;
use toml::{Table, Value};

use super::{
    templates::NPC_TEMPLATE_OFFSET,
    zones::{AreaDoc, HeadingDoc, SpawnAreaDoc, SpawnDoc, ZoneWarning},
};

/// The stock zone of the castle.
pub(crate) const ZONE: u16 = 30;

/// MAP-906: the NPC type of the castle's monument, and the map object kind that places it.
const MONUMENT_TYPE: u8 = 61;
const MONUMENT_OBJECT_KIND: i16 = 9;

/// MAP-906: the monument's objective (its spawn's `objective` and its row's link), and its index in war 4.
pub(crate) const MONUMENT_LINK: u32 = 40_000;
pub(crate) const MONUMENT_INDEX: u8 = 0;

/// MAP-906: the monument's respawn seconds (WAR-051; no source gives one).
const MONUMENT_RESPAWN: f32 = 60.0;

/// MAP-906: the tile events of the field where bases may stand: 37, and 33, which the older server asks for.
const BASE_TILES: [i16; 2] = [37, 33];

/// MAP-906: the `[[area]]` code of that field (MAP-144's 9000 + the tile value).
pub(crate) const BASE_AREA: u16 = 9037;

/// MAP-906: the tile events of the challengers' town and of the owner's castle.
const CHALLENGERS_TILE: i16 = 30;
const OWNER_TILE: i16 = 35;

/// KOP-236A: the NPC types whose templates standing in the castle's zone change side with the monument.
const SIDE_TYPES: [u8; 10] = [11, 27, 50, 55, 61, 63, 65, 66, 67, 68];

/// What the castle's zone gave the siege.
#[derive(Clone, Debug, Default)]
pub(crate) struct Siege {
    /// The monument's template, when the zone has one.
    pub monument: Option<u32>,
    /// Each side's arrival rectangle (`min x, min z, max x, max z`, world metres): the owner's and the challengers'.
    pub arrive: Option<([f32; 4], [f32; 4])>,
    /// The templates of the side types that stand in the zone.
    pub side_templates: BTreeSet<u32>,
    /// Whether the zone has a field for bases.
    pub base_area: bool,
}

/// A merged tile rectangle's area, for choosing the largest.
fn extent(rect: &[f32; 4]) -> f32 {
    (rect[2] - rect[0]).abs() * (rect[3] - rect[1]).abs()
}

/// MAP-906: the castle zone's monument spawn (linked to the castle's objective, or supplied from the map's object),
/// its base field as `[[area]]`s and its arrival rectangles; each thing the map gave is reported.
#[allow(clippy::too_many_arguments)]
pub(super) fn objects(
    cs_zone: u16,
    smd: &Smd,
    template_by_type: &BTreeMap<u32, u8>,
    kept_templates: &BTreeSet<u32>,
    spawns: &mut Vec<SpawnDoc>,
    areas: &mut Vec<AreaDoc>,
    merge: impl Fn(&Smd, i16) -> Vec<[f32; 4]>,
    warnings: &mut Vec<ZoneWarning>,
) -> Siege {
    let file = format!("zones/{cs_zone}.cszsrv");
    let mut warn = |reason: String| {
        warnings.push(ZoneWarning {
            cs_zone: Some(cs_zone),
            file: file.clone(),
            reason,
        });
    };
    let mut siege = Siege::default();
    let object = smd.objects.iter().find(|object| {
        object.kind == MONUMENT_OBJECT_KIND
            && u32::try_from(object.index)
                .is_ok_and(|npc| template_by_type.get(&(npc + NPC_TEMPLATE_OFFSET)) == Some(&MONUMENT_TYPE))
    });
    if let Some(object) = object {
        let template = u32::try_from(object.index).expect("a positive index") + NPC_TEMPLATE_OFFSET;
        if let Some(spawn) = spawns.iter_mut().find(|spawn| spawn.template == template) {
            spawn.objective = Some(MONUMENT_LINK);
            siege.monument = Some(template);
            // A spawn with no source line is the map object's own (MAP-553), not a server database row.
            if spawn.line.is_none() {
                warn(format!(
                    "MAP-906: the castle's monument, NPC {}, stands where the server map's object of kind 9 places it: no server database row places it",
                    object.index
                ));
            }
        } else if kept_templates.contains(&template) {
            let (x, z) = (object.x, object.z);
            spawns.push(SpawnDoc {
                template,
                id_index: None,
                position: None,
                count: 1,
                heading: HeadingDoc::Radians(std::f32::consts::PI),
                respawn: Some(MONUMENT_RESPAWN),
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
                objective: Some(MONUMENT_LINK),
                talk_arg: None,
                surface: None,
                places: Vec::new(),
                line: None,
            });
            siege.monument = Some(template);
            warn(format!(
                "MAP-906: the castle's monument, NPC {}, placed at stock ({}, {}) from the server map's object of kind 9: no server database row places it",
                object.index, x as i32, z as i32
            ));
        } else {
            warn(format!(
                "MAP-906: the server map places NPC {} as the castle's monument, but the source has no such template",
                object.index
            ));
        }
    }
    let mut base = Vec::new();
    for value in BASE_TILES {
        base.extend(merge(smd, value));
    }
    if !base.is_empty() {
        warn(format!(
            "MAP-906: {} rectangle(s) of tile events 37 and 33 are where bases may stand (area {BASE_AREA}); that tile 37 is meant for it is a reading",
            base.len()
        ));
        areas.extend(base.into_iter().map(|rect| AreaDoc {
            code: BASE_AREA,
            rect,
        }));
        siege.base_area = true;
    }
    let largest = |value: i16| {
        merge(smd, value)
            .into_iter()
            .max_by(|a, b| extent(a).total_cmp(&extent(b)))
    };
    siege.arrive = largest(OWNER_TILE).zip(largest(CHALLENGERS_TILE));
    siege.side_templates = spawns
        .iter()
        .filter(|spawn| {
            template_by_type
                .get(&spawn.template)
                .is_some_and(|kind| SIDE_TYPES.contains(kind))
        })
        .map(|spawn| spawn.template)
        .collect();
    siege
}

/// KOP-236A: the five siege modes, the first the one that runs (`mode` = 5).
const MODES: &str = r#"mode = 5
modes = [
    { id = 1, kind = "bases", clans = 10, choose = "order", allies = false, min_tier = 2, prepare = 1800, plant = 600, fight = 3000, next = 2 },
    { id = 2, kind = "castle", clans = 1, choose = "order", allies = true, min_tier = 2, prepare = 1200, plant = 600, fight = 4200 },
    { id = 3, kind = "castle", clans = 1, choose = "order", allies = true, min_tier = 2, prepare = 1800, plant = 600, fight = 3000 },
    { id = 4, kind = "castle", clans = 9, choose = "order", allies = true, min_tier = 2, prepare = 600, plant = 600, fight = 7200 },
    { id = 5, kind = "open", clans = 0, choose = "order", allies = false, max_grade = 4, prepare = 600, fight = 3600, recall = true },
]
base_template = 100511
token = { item = 910016000, count = 5 }
token_out = 210"#;

/// KOP-236A: Sunday at 20:00, mode 5, which takes no registration.
const SCHEDULE: &str = r#"start = { day = 0, time = "20:00" }"#;

/// KOP-236A: the planting command's word, in the converter's own words, and the client's replies to it.
pub(crate) const PLANT_WORD: (&str, &str) = ("ko.cmd.base", "base");
const PLANT_REPLIES: &str = r#"command = "ko.cmd.base"
not_open = "ko.text.10219"
wrong_zone = "ko.text.10220"
refused = "ko.text.10221""#;

/// KOP-236A: the castle's keys the pinned engine doesn't declare yet, with the zone's findings.
pub(crate) fn waiting(siege: &Siege) -> FormatResult<Vec<(String, Value)>> {
    let mut castle: Table = toml::from_str(MODES)?;
    if siege.base_area {
        castle.insert("base_area".into(), i64::from(BASE_AREA).into());
    }
    if !siege.side_templates.is_empty() {
        castle.insert(
            "side_templates".into(),
            Value::Array(
                siege
                    .side_templates
                    .iter()
                    .map(|&template| i64::from(template).into())
                    .collect(),
            ),
        );
    }
    if let Some((owner, challengers)) = siege.arrive {
        let rect =
            |rect: [f32; 4]| Value::Array(rect.iter().map(|&value| Value::Float(f64::from(value))).collect());
        castle.insert(
            "arrive".into(),
            Value::Table(Table::from_iter([
                ("owner".to_owned(), rect(owner)),
                ("challengers".to_owned(), rect(challengers)),
            ])),
        );
    }
    Ok(vec![
        ("castle.1".into(), Value::Table(castle)),
        ("war.siege.1".into(), Value::Table(toml::from_str(SCHEDULE)?)),
        (
            "wkc.siege.plant".into(),
            Value::Table(toml::from_str(PLANT_REPLIES)?),
        ),
    ])
}

use crate::plugin::FormatResult;

#[cfg(test)]
mod tests {
    /// KOP-236A: the modes, mode 5 first, and the zone's findings wait as the castle's keys; the schedule is Sunday at
    /// 20:00; the plant replies name the client's three texts.
    #[test]
    fn kop_236a_the_siege_keys_wait() {
        let siege = super::Siege {
            monument: Some(100_541),
            arrive: Some(([1.0, -2.0, 3.0, -1.0], [5.0, -6.0, 7.0, -5.0])),
            side_templates: [100_541, 102_561].into(),
            base_area: true,
        };
        let waiting: std::collections::BTreeMap<String, toml::Value> =
            super::waiting(&siege).unwrap().into_iter().collect();
        let castle = &waiting["castle.1"];
        assert_eq!(castle["mode"].as_integer(), Some(5));
        let modes = castle["modes"].as_array().unwrap();
        assert_eq!(modes.len(), 5);
        assert_eq!(modes[4]["kind"].as_str(), Some("open"));
        assert_eq!(modes[4]["recall"].as_bool(), Some(true));
        assert_eq!(modes[0]["next"].as_integer(), Some(2));
        assert_eq!(castle["base_area"].as_integer(), Some(9037));
        assert_eq!(castle["base_template"].as_integer(), Some(100_511));
        assert_eq!(castle["side_templates"].as_array().unwrap().len(), 2);
        assert_eq!(castle["arrive"]["owner"].as_array().unwrap().len(), 4);
        assert_eq!(waiting["war.siege.1"]["start"]["time"].as_str(), Some("20:00"));
        assert_eq!(
            waiting["wkc.siege.plant"]["wrong_zone"].as_str(),
            Some("ko.text.10220")
        );
        let schema = cs_profile::engine::profile_schema().unwrap();
        for key in ["castle.modes", "castle.base_template"] {
            assert!(
                schema.entry(key).is_none(),
                "{key} is declared: write it instead of holding it"
            );
        }
    }
}
