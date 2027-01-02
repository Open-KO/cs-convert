//! Deterministic TOML serialization and engine validation for `.cszsrv` files (ZON-101, SVD-010).

use std::collections::{BTreeMap, BTreeSet};

use cs_formats::zone_server::{FORMAT_VERSION, ZoneServer};
use cs_pack_core::{AssetKind, Role};
use serde::Serialize;

use crate::{asset::Asset, plugin::FormatResult};

/// Serializable `.cszsrv` document matching `cs_formats::zone_server::ZoneServer`.
///
/// Field ordering keeps scalar keys first, single tables next, and array-of-tables last
/// so `toml::to_string` always produces canonical, valid TOML without `ValueAfterTable`.
#[derive(Clone, Debug, Serialize)]
pub(crate) struct ZoneServerDoc {
    pub format: u32,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub events: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub walk_grid: Option<String>,
    pub start: StartDoc,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub weather: Option<WeatherDoc>,
    #[serde(default, rename = "bind", skip_serializing_if = "Vec::is_empty")]
    pub binds: Vec<BindDoc>,
    #[serde(default, rename = "warp", skip_serializing_if = "Vec::is_empty")]
    pub warps: Vec<WarpDoc>,
    #[serde(default, rename = "spawn", skip_serializing_if = "Vec::is_empty")]
    pub spawns: Vec<SpawnDoc>,
    #[serde(rename = "object", skip_serializing_if = "Vec::is_empty")]
    pub objects: Vec<ObjectDoc>,
    #[serde(rename = "switch", skip_serializing_if = "Vec::is_empty")]
    pub switches: Vec<SwitchDoc>,
    /// ZON-101 server-only areas: MAP-144's PvP tile areas (Q-1604).
    #[serde(rename = "area", skip_serializing_if = "Vec::is_empty")]
    pub areas: Vec<AreaDoc>,
    /// ZON-105 (MAP-903): the walkable looks' surfaces that this zone's spawns name.
    #[serde(rename = "surface", skip_serializing_if = "Vec::is_empty")]
    pub surfaces: Vec<SurfaceDoc>,
}

/// ZON-105 `[[surface]]`: a walkable look's collision triangles in the part's own space, nine numbers each.
#[derive(Clone, Debug, Serialize)]
pub(crate) struct SurfaceDoc {
    pub name: String,
    pub triangles: Vec<[f32; 9]>,
}

/// ZON-101 `[[area]]`: a server-only area code over a rectangle `[min_x, min_z, max_x, max_z]` (MAP-144, Q-1604).
#[derive(Clone, Debug, Serialize)]
pub(crate) struct AreaDoc {
    pub code: u16,
    pub rect: [f32; 4],
}

#[derive(Clone, Debug, Serialize)]
pub(crate) struct StartDoc {
    pub position: [f32; 3],
    pub heading: f32,
}

#[derive(Clone, Debug, Serialize)]
pub(crate) struct WeatherDoc {
    pub interval: [f32; 2],
    pub presets: Vec<WeatherPresetDoc>,
}

#[derive(Clone, Debug, Serialize)]
pub(crate) struct WeatherPresetDoc {
    pub id: u8,
    pub weight: f32,
    pub intensity: [f32; 2],
}

#[derive(Clone, Debug, Serialize)]
pub(crate) struct BindDoc {
    pub id: u16,
    pub nation: u8,
    pub position: [f32; 3],
    pub heading: f32,
    pub radius: f32,
}

#[derive(Clone, Debug, Serialize)]
pub(crate) struct ObjectDoc {
    pub event_id: u32,
    pub position: [f32; 3],
    pub service: &'static str,
    pub nation: u8,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub bind: Option<u16>,
}

#[derive(Clone, Debug, Serialize)]
pub(crate) struct SwitchDoc {
    pub object: u32,
    pub gate: Option<u32>,
    pub kind: &'static str,
    pub nation: u8,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub block: Option<[f32; 4]>,
    /// MAP-633 (Q-1610): a gate NPC's switch starts open, as its record's status 1 says.
    #[serde(skip_serializing_if = "std::ops::Not::not")]
    pub open: bool,
}

#[derive(Clone, Debug, Serialize)]
pub(crate) struct WarpDoc {
    pub id: u32,
    #[serde(skip_serializing_if = "is_zero_u32")]
    pub group: u32,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub name: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub notice: Option<String>,
    #[serde(skip_serializing_if = "is_zero_u32")]
    pub price: u32,
    pub to_zone: u16,
    pub to_position: [f32; 3],
    #[serde(skip_serializing_if = "is_zero_f32")]
    pub spread: f32,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub trigger: Option<WarpTriggerDoc>,
}

#[derive(Clone, Debug, Serialize)]
#[serde(untagged)]
pub(crate) enum WarpTriggerDoc {
    Rects { rects: Vec<[f32; 4]> },
    Object { object: u32 },
}

#[derive(Clone, Debug, Serialize)]
pub(crate) struct SpawnDoc {
    pub template: u32,
    /// MAP-255 (Q-2014): the stock AI server's serial for a `K_NPCPOS` spawn's first copy (SVD-012), written only
    /// when the pinned zone server format declares the field ([`id_index_declared`]).
    #[serde(skip_serializing_if = "Option::is_none")]
    pub id_index: Option<u32>,
    /// MAP-553 (Q-1610): an object NPC stands at its record's point; `K_NPCPOS` spawns use `area`.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub position: Option<[f32; 3]>,
    pub count: u16,
    pub heading: HeadingDoc,
    /// `RegTime` (MAP-255) or 10,000 s for object NPCs (MAP-553, Q-1623).
    #[serde(skip_serializing_if = "Option::is_none")]
    pub respawn: Option<f32>,
    #[serde(rename = "move")]
    pub movement: &'static str,
    #[serde(skip_serializing_if = "Vec::is_empty")]
    pub path: Vec<[f32; 2]>,
    pub respawn_mode: &'static str,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub placement: Option<&'static str>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub confine: Option<[f32; 4]>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub zone_object: Option<u32>,
    #[serde(skip_serializing_if = "is_zero_u16")]
    pub room: u16,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub area: Option<SpawnAreaDoc>,
    #[serde(skip_serializing_if = "BTreeMap::is_empty")]
    pub marks: BTreeMap<&'static str, i32>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub war: Option<u16>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub objective: Option<u32>,
    /// MAP-560 (Q-2192): the spawn's own entry event where it differs from its template's (0: none).
    #[serde(skip_serializing_if = "Option::is_none")]
    pub talk_arg: Option<u32>,
    /// ZON-105 (MAP-903): the `[[surface]]` a copy of this spawn is, for a walkable look.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub surface: Option<String>,
    /// WLD-091 (MAP-912, Q-2708): the places one copy stands at in turn, instead of `position` or `area`.
    #[serde(skip_serializing_if = "Vec::is_empty")]
    pub places: Vec<SpawnPlaceDoc>,
    /// The `K_NPCPOS` line the spawn comes from; not written.
    #[serde(skip)]
    pub line: Option<usize>,
}

/// One of a spawn's `places` (WLD-091): a position or an area, and a heading.
#[derive(Clone, Debug, Serialize)]
pub(crate) struct SpawnPlaceDoc {
    #[serde(skip_serializing_if = "Option::is_none")]
    pub position: Option<[f32; 3]>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub area: Option<SpawnAreaDoc>,
    pub heading: HeadingDoc,
}

/// MAP-255 (Q-1574): a spawn's heading, in radians or `"random"`.
#[derive(Clone, Copy, Debug, PartialEq, Serialize)]
#[serde(untagged)]
pub(crate) enum HeadingDoc {
    Radians(f32),
    Word(&'static str),
}

#[derive(Clone, Debug, Serialize)]
pub(crate) struct SpawnAreaDoc {
    pub rect: [f32; 4],
}

fn is_zero_u16(value: &u16) -> bool {
    *value == 0
}

fn is_zero_u32(value: &u32) -> bool {
    *value == 0
}

fn is_zero_f32(value: &f32) -> bool {
    *value == 0.0
}

impl ZoneServerDoc {
    /// Serialize to canonical TOML, validate the zone server,
    /// and package as an `Asset` with kind `zone` and role `server`.
    pub(crate) fn into_validated_asset(self, cs_zone_id: u16) -> FormatResult<(Asset, ZoneServer)> {
        debug_assert_eq!(self.format, FORMAT_VERSION);
        let text = toml::to_string(&self)?;
        let validated = parse_zone_server(text.as_bytes())
            .map_err(|err| format!("zones/{cs_zone_id}.cszsrv failed validation: {err}"))?;
        let id = format!("zones/{cs_zone_id}.cszsrv").parse()?;
        Ok((
            Asset {
                id,
                kind: AssetKind::Zone,
                role: Role::Server,
                bytes: text.into_bytes(),
            },
            validated,
        ))
    }
}

/// MAP-255 (Q-2014): a zone server file whose one spawn carries `id_index` and is otherwise valid.
const ID_INDEX_PROBE: &str = "format = 1\n[start]\nposition = [0, 0, 0]\nheading = 0\n\n[[spawn]]\ntemplate = 1\n\
                              id_index = 0\nposition = [0, 0, 0]\n";

/// MAP-255 (Q-2014): whether the pinned zone server format declares the spawn field `id_index` (SVD-010), that is,
/// reads [`ID_INDEX_PROBE`]. Its spawn schema refuses a field it does not declare.
pub(crate) fn id_index_declared() -> bool {
    parse_zone_server(ID_INDEX_PROBE.as_bytes()).is_ok()
}

pub(crate) fn parse_zone_server(bytes: &[u8]) -> FormatResult<ZoneServer> {
    let zone = toml::from_str(std::str::from_utf8(bytes)?)?;
    check_zone_server(&zone)?;
    Ok(zone)
}

fn check_zone_server(zone: &ZoneServer) -> FormatResult<()> {
    let mut pairs = BTreeSet::new();
    let ids: BTreeSet<_> = zone.binds.iter().map(|bind| bind.id).collect();
    if zone.binds.len() == ids.len() {
        zone.check()?;
        return Ok(());
    }

    // The pinned engine checks ID alone. Validate the real pairs here and give its
    // checker a copy with temporary IDs for repeated binds. Preserve object references.
    for bind in &zone.binds {
        if !pairs.insert((bind.id, bind.nation)) {
            return Err(format!("duplicate bind ID {} for nation {}", bind.id, bind.nation).into());
        }
    }
    for object in &zone.objects {
        if object.bind.is_some_and(|id| !ids.contains(&id)) {
            return Err(format!("object {} refers to a missing bind", object.event_id).into());
        }
    }
    let mut checked = zone.clone();
    let mut seen = BTreeSet::new();
    let mut spare_ids = (0..=u16::MAX).rev().filter(|id| !ids.contains(id));
    for bind in &mut checked.binds {
        if !seen.insert(bind.id) {
            bind.id = spare_ids.next().ok_or("no temporary bind ID available")?;
        }
    }
    checked.check()?;
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    // MAP-255 (Q-2014): the probe tests only `id_index`: without that line it reads, and when the pinned format does
    // not read it, it fails on `id_index` alone.
    #[test]
    fn map_255_id_index_probe_tests_only_the_field_q_2014() {
        assert!(ID_INDEX_PROBE.starts_with(&format!("format = {FORMAT_VERSION}\n")));
        let without = ID_INDEX_PROBE.replace("id_index = 0\n", "");
        assert_ne!(without, ID_INDEX_PROBE);
        parse_zone_server(without.as_bytes()).unwrap();
        match parse_zone_server(ID_INDEX_PROBE.as_bytes()) {
            Ok(zone) => assert!(id_index_declared(), "{zone:?}"),
            Err(error) => {
                assert!(!id_index_declared());
                let error = error.to_string();
                assert!(error.contains("unknown field `id_index`"), "{error}");
            }
        }
    }
}
