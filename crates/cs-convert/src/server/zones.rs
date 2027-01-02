//! Server zone files (`zones/<full id>.cszsrv`), spawns and walk grids (`zones/<map stem>.cswalk`).
//!
//! Implements MAP-144, MAP-255, MAP-256, MAP-257, MAP-264, MAP-266, MAP-312, MAP-313, MAP-317,
//! SVD-116, SVD-121, SVD-122, ZON-022, ZON-044, and ZON-100 to ZON-104.

mod fit;
pub(super) mod ground;
mod tiles;
pub(super) mod toml_doc;
pub mod verify;

use std::{
    collections::{BTreeMap, BTreeSet},
    fs::File,
    io::Read,
    path::{Path, PathBuf},
};

use cs_formats::{
    events::Event,
    strings::StringId,
    terrain::Terrain as TerrainAsset,
    zone::Zone as ZoneAsset,
    zone_server::{FORMAT_VERSION, ZoneServer},
};
use ko_formats::{
    server_export::{Cell, MapSource, MapSubstitution, Row, ServerExport, Table, map_file_name},
    server_maps::{
        Smd,
        evt::{MAX_BYTES as MAX_EVT_BYTES, read_evt, read_quests_evt},
        smd::{MAX_BYTES as MAX_SMD_BYTES, read_smd},
    },
};
use serde::Serialize;

use crate::{asset::Asset, plugin::FormatResult, strings::escape_braces};

pub use ground::GroundComparison;
pub(crate) use toml_doc::{
    AreaDoc, HeadingDoc, SpawnAreaDoc, SpawnDoc, SpawnPlaceDoc, SurfaceDoc, id_index_declared,
    parse_zone_server,
};

use self::{
    ground::{ZoneGround, normalize_zero},
    tiles::{
        MAX_RECTS_PER_WARP, active_event_at_point, active_events_in_stock_rect, allocate_tile_warp_ids,
        build_walk_grid, merge_event_tile_rects,
    },
    toml_doc::{
        BindDoc, ObjectDoc, StartDoc, WarpDoc, WarpTriggerDoc, WeatherDoc, WeatherPresetDoc, ZoneServerDoc,
    },
};

use super::{events, room_events::MONUMENT, templates::NPC_TEMPLATE_OFFSET};

/// Default bind radius in metres (MAP-144, MAP-307).
const BIND_RADIUS_M: f32 = 4.0;

/// MAP-144 zone numbering: stock server `ZONE_INFO.ZoneNo` → CS full zone ID, tracking which
/// client zone rows were converted.
#[derive(Clone, Debug, Default, Eq, PartialEq)]
pub struct ZoneNumbering {
    converted: BTreeSet<u16>,
    shadowed: BTreeSet<u16>,
}

impl ZoneNumbering {
    /// Construct a numbering table from the CS full zone IDs whose client `zones` rows were converted.
    pub fn new(converted_client_zones: impl IntoIterator<Item = u32>) -> Self {
        let converted = converted_client_zones
            .into_iter()
            .filter_map(|id| u16::try_from(id).ok().filter(|&id| id != 0))
            .collect();
        Self {
            converted,
            shadowed: BTreeSet::new(),
        }
    }

    pub(crate) fn for_export(
        converted_client_zones: impl IntoIterator<Item = u32>,
        export: &ServerExport,
    ) -> Self {
        let mut numbering = Self::new(converted_client_zones);
        let table = &export.tables["ZONE_INFO"];
        numbering.shadow_war_zones(
            table
                .rows
                .iter()
                .filter_map(|row| u16::try_from(int_cell(table, row, "ZoneNo")).ok()),
        );
        numbering
    }

    /// An explicit war zone takes precedence over the ordinary mapping of the zone whose row it uses.
    fn shadow_war_zones(&mut self, stock_zones: impl IntoIterator<Item = u16>) {
        for stock_zone in stock_zones {
            if Self::is_war_zone_remap(stock_zone)
                && let Some(id) = self.resolve_converted(stock_zone)
                && Some(id) == Self::map_stock_zone(stock_zone)
            {
                self.shadowed.insert(id / 10);
            }
        }
    }

    /// Map a stock server zone number to its CS full zone ID (MAP-144).
    ///
    /// War zones 101, 102, 103 and 111 map to 610, 620, 630 and 640; all other zones map to
    /// `stock_zone * 10`.
    pub const fn map_stock_zone(stock_zone: u16) -> Option<u16> {
        match stock_zone {
            0 => None,
            101 => Some(610),
            102 => Some(620),
            103 => Some(630),
            111 => Some(640),
            other => other.checked_mul(10),
        }
    }

    /// Whether `stock_zone` uses MAP-144's war-zone remapping (101/102/103/111 → 610/620/630/640).
    pub const fn is_war_zone_remap(stock_zone: u16) -> bool {
        matches!(stock_zone, 101 | 102 | 103 | 111)
    }

    /// Map `stock_zone` to its CS full zone ID if and only if that client zone row was converted.
    ///
    /// A war zone whose 610–640 row was not converted uses its own × 10 row when that was (the 1.298 client; Q-2099).
    pub fn resolve_converted(&self, stock_zone: u16) -> Option<u16> {
        if self.shadowed.contains(&stock_zone) {
            return None;
        }
        let cs_zone = Self::map_stock_zone(stock_zone)?;
        if self.converted.contains(&cs_zone) {
            return Some(cs_zone);
        }
        Self::is_war_zone_remap(stock_zone)
            .then(|| stock_zone.checked_mul(10))
            .flatten()
            .filter(|own| self.converted.contains(own))
    }

    /// Resolve the frontier role against the server zones that will actually be emitted.
    fn frontier_zone(server_zones: &BTreeMap<u16, u16>) -> Option<u16> {
        server_zones.get(&201).or_else(|| server_zones.get(&71)).copied()
    }

    fn resolve_destination(&self, stock_zone: u16, frontier_zone: Option<u16>) -> Option<u16> {
        if stock_zone == 201 {
            return frontier_zone;
        }
        self.resolve_converted(stock_zone)
    }

    /// Whether a CS full zone ID had its client row converted.
    pub fn is_converted(&self, cs_zone: u16) -> bool {
        self.converted.contains(&cs_zone)
    }

    /// Converted CS full zone IDs in ascending order.
    pub fn converted_zones(&self) -> &BTreeSet<u16> {
        &self.converted
    }
}

/// Converted client zone and terrain assets needed for one CS zone ID.
#[derive(Clone, Copy)]
pub struct ClientZoneData<'a> {
    pub zone: &'a ZoneAsset,
    pub terrain: &'a TerrainAsset,
}

impl ZonesOutput {
    /// The CS zone a converted war zone (stock 101, 102, 103 or 111) became (MAP-144, Q-2099).
    pub fn war_zone(&self, stock_zone: u16) -> Option<u16> {
        self.report
            .war_zone_mappings
            .iter()
            .find(|mapping| mapping.stock_zone == stock_zone)
            .map(|mapping| mapping.cs_zone)
            .filter(|cs_zone| self.zone_servers.contains_key(cs_zone))
    }
}

/// Output of server zone, spawn and walk-grid conversion.
#[derive(Debug)]
pub struct ZonesOutput {
    /// Validated `.cszsrv` and `.cswalk` assets (`AssetKind::Zone`, `Role::Server`), in deterministic ID order.
    pub assets: Vec<Asset>,
    /// Warp display strings (`ko.warp.<full id>.<warp id>.name` and `.notice`) to merge into `strings/en/ko.toml`.
    pub strings: BTreeMap<String, String>,
    /// Parsed & engine-validated `ZoneServer` structs keyed by CS full zone ID.
    pub zone_servers: BTreeMap<u16, ZoneServer>,
    /// Frontier role in the emitted server zones (MAP-144).
    pub frontier_zone: Option<u16>,
    pub(super) home_areas: BTreeMap<u16, Vec<[f32; 4]>>,
    pub(super) keeper_objectives: Vec<toml::Table>,
    /// MAP-257 rows in original tile coordinates, ordered by zone, x, and z.
    pub double_point_tiles: Vec<[u32; 3]>,
    /// MAP-553 (Q-1610): templates spawned as object NPCs, whose `look` MAP-251 leaves null.
    pub object_npc_templates: BTreeSet<u32>,
    /// MAP-560 (Q-2192, Q-2197): with `EVENT_TRIGGER` read, the NPC types its rows name and each NPC template's entry
    /// event, the first its placements' trigger rows give in spawn order; `None` when the table was not read.
    pub talk_triggers: Option<TalkTriggers>,
    /// 52 `[[warp]]` (Q-2288): the warps whose name or notice is not English, in conversion order.
    pub(crate) warp_texts: Vec<super::warp_texts::PendingWarp>,
    /// KOP-351: the ground's height at each stage's respawn point (`room_events::STAGES`), when its zone converts.
    pub(crate) stage_heights: Vec<f32>,
    /// MAP-906: what the castle's zone gave the siege.
    pub(crate) siege: super::siege::Siege,
    /// MAP-905: the island's monuments, and whether they were supplied.
    pub(crate) island: super::island::Monuments,
    /// KOP-355, KOP-356: the ground's height at each of the contest's arrival points (`contest::ARRIVALS`) and then at
    /// the chamber (`contest::CHAMBER`), when the prize zone converts.
    pub(crate) contest_heights: Vec<f32>,
    /// MAP-910: the quest scripts' events, their zone changes placed, for the global event set.
    pub global_events: Vec<Event>,
    /// Structured report entries for `report.json` under `server`.
    pub report: ZonesReport,
}

/// Structured report entries produced by zone server conversion (SVD-116, SVD-121, MAP-144,
/// MAP-255, MAP-256, MAP-264, MAP-312, MAP-313, MAP-317).
#[derive(Clone, Debug, Default, Serialize)]
pub struct ZonesReport {
    /// Number of `.smd` map files that parsed and passed 51k §2.5 checks.
    pub smd_parsed: usize,
    /// Number of `.smd` map files that failed to read or parse (SVD-116).
    pub smd_failed: usize,
    /// Number of `.evt` script files that parsed and passed 51k §2.3 checks (SVD-116).
    pub evt_parsed: usize,
    /// Number of `.evt` script files that failed to read or parse (SVD-116).
    pub evt_failed: usize,
    pub event_counts: BTreeMap<u16, usize>,
    pub event_roots: BTreeMap<u16, Vec<u32>>,
    /// Map files (`.smd` or `.evt`) that failed to read or validate (SVD-116).
    pub failed_maps: Vec<MapFailure>,
    /// Map files under `maps/` not named by any `ZONE_INFO` row (SVD-116); with a `quests/` folder, every `.evt` under
    /// `maps/` and each `quests/` script whose stem is no `ZONE_INFO` zone number (SVD-146).
    pub unused_maps: Vec<PathBuf>,
    /// SVD-146: each converted script's verbs MAP-552 has no row for, counted by verb, by the script's path.
    #[serde(skip_serializing_if = "BTreeMap::is_empty")]
    pub unmapped_verbs: BTreeMap<String, events::VerbCounts>,
    /// SVD-145 (Q-1995): every zone's map and where it came from, in zone order; only with `--server-maps`.
    #[serde(skip_serializing_if = "Vec::is_empty")]
    pub zone_maps: Vec<ZoneMapSource>,
    /// War zone remappings applied (MAP-144: 101/102/103/111 → 610/620/630/640).
    pub war_zone_mappings: Vec<WarZoneMapping>,
    /// `ZONE_INFO` rows whose client zone row was not converted (SVD-114).
    pub unconverted_zones: Vec<UnconvertedZone>,
    /// SVD-147 (Q-2648): the zones converted without a server map, in zone order.
    #[serde(skip_serializing_if = "Vec::is_empty")]
    pub no_server_map: Vec<NoServerMapZone>,
    /// SVD-145 (Q-2656, Q-2662): how the spawn rows of each zone whose map was taken from the other source stand on
    /// it, and what became of the map, in zone order.
    #[serde(skip_serializing_if = "Vec::is_empty")]
    pub map_fits: Vec<MapFit>,
    /// SVD-145 (Q-2662): the rows off a kept grid moved onto it or a built floor, in `K_NPCPOS` order.
    #[serde(skip_serializing_if = "Vec::is_empty")]
    pub moved_spawns: Vec<MovedSpawn>,
    /// Per-zone `.smd` vs client terrain height comparison and face counts (SVD-121, MAP-317).
    pub ground_comparisons: BTreeMap<u16, GroundComparison>,
    /// Physical CSV data rows in `K_NPCPOS` (before export-reader validation).
    pub spawns_input_rows: usize,
    /// MAP-912 (Q-2708): the spawns made of several rows, one copy at their places in turn.
    pub spawns_with_places: usize,
    /// `K_NPCPOS` rows already dropped by `ServerExport::open` (reported in `export.findings`).
    pub spawns_dropped_by_export: usize,
    /// `[[spawn]]` entries written from `K_NPCPOS` rows across all `.cszsrv` files (MAP-255).
    pub spawns_emitted: usize,
    /// MAP-560 (Q-2192): spawns given their own `talk_arg` from `EVENT_TRIGGER`.
    pub talk_trigger_spawns: usize,
    /// `[[spawn]]` entries written for MAP-553's object NPCs (Q-1610), after the `K_NPCPOS` ones.
    pub object_npc_spawns: usize,
    /// MAP-255 (Q-2014, Q-2015): the first `id_index` of the `K_NPCPOS` rows, the number of NPCs the stock monster
    /// program makes from the map object records of every `ZONE_INFO` row ([`object_npc_serials`]).
    pub id_index_base: u32,
    /// MAP-255 (Q-2014): `K_NPCPOS` spawns written with an `id_index` (none while the engine does not declare it).
    pub id_index_spawns: usize,
    /// MAP-255, MAP-553 (Q-2015): object-NPC spawns written with an `id_index` (kinds 1–3; none while the engine does
    /// not declare it).
    pub id_index_object_npc_spawns: usize,
    /// MAP-255 (Q-2015): `ZONE_INFO` rows whose map's object records [`ZonesReport::id_index_base`] counts.
    pub id_index_zone_rows: usize,
    /// MAP-255 (Q-2015): `ZONE_INFO` rows that count nothing: their map was missing or did not read, or the export
    /// reader could not read the row whole.
    pub id_index_unread_zone_maps: usize,
    /// MAP-255 (Q-2014): `K_NPCPOS` rows the export reader could not read whole, whose `NumNPC` no later `id_index`
    /// counts.
    #[serde(skip_serializing_if = "is_zero")]
    pub id_index_unread_rows: usize,
    /// MAP-255 (Q-2014): spawns were written without the `id_index` the pinned zone server format does not declare
    /// (reported in `tables_waiting`).
    #[serde(skip)]
    pub id_index_waiting: bool,
    /// `K_NPCPOS` rows skipped during zone conversion (MAP-255, SVD-114, SVD-116).
    pub skipped_spawns: Vec<SkippedSpawn>,
    /// Spawns whose `confine` rectangle held no corner of the area and was omitted (MAP-255, SVD-011).
    pub omitted_confines: Vec<OmittedConfine>,
    /// Warp groups with no kind-5 map object paired by event id, whose warps were dropped (MAP-144, Q-1574).
    pub dropped_warp_groups: Vec<DroppedWarpGroup>,
    /// `EVENT` rows skipped during zone conversion.
    pub skipped_events: Vec<SkippedEvent>,
    /// Arrival points (binds, respawn rows, warp destinations) lying on active event tiles (MAP-312).
    pub arrival_points_on_event_tiles: Vec<ArrivalOnEventTile>,
    /// Converted zones with no MAP-258 respawn rows, falling back to `start` (MAP-313).
    pub respawn_fallback_zones: Vec<RespawnFallbackZone>,
    /// Unconverted map objects of kinds 6, 8 and 9 (MAP-264).
    pub unconverted_map_objects: Vec<UnconvertedMapObject>,
    /// Unconverted `.smd` respawn areas (MAP-264).
    pub unconverted_respawn_areas: Vec<UnconvertedRespawnAreas>,
    /// Converted zones that received the default preset-1 `[weather]` block (MAP-144).
    pub default_weather_zones: Vec<u16>,
    /// Additional non-fatal warnings encountered during zone conversion.
    pub warnings: Vec<ZoneWarning>,
}

fn is_zero(count: &usize) -> bool {
    *count == 0
}

#[derive(Clone, Debug, Eq, PartialEq, Serialize)]
pub struct MapFailure {
    #[serde(serialize_with = "crate::report::serialize_slash")]
    pub file: PathBuf,
    pub reason: String,
    pub affected_zones: Vec<u16>,
}

/// SVD-145 (Q-2656, Q-2662): a map taken from the other source, how the zone's spawn rows stand on it, and its fate.
#[derive(Clone, Debug, Eq, PartialEq, Serialize)]
pub struct MapFit {
    pub stock_zone: u16,
    /// The map file, relative to the `--server-maps` folder.
    pub map: String,
    /// The zone's `K_NPCPOS` rows: on the map's grid, on a built floor, and off both.
    pub spawn_rows: usize,
    pub on_grid: usize,
    pub on_floor: usize,
    pub off_both: usize,
    /// `kept`, `grid_left_out` or `given_back`.
    pub verdict: &'static str,
}

/// SVD-145 (Q-2662): a spawn row off a kept grid, moved by whole metres onto it or a built floor.
#[derive(Clone, Debug, Eq, PartialEq, Serialize)]
pub struct MovedSpawn {
    pub line: usize,
    pub stock_zone: u16,
    /// `[LeftX, TopZ, RightX, BottomZ]` as read and as moved, in stock metres.
    pub from: [i32; 4],
    pub to: [i32; 4],
}

/// SVD-145: a zone whose map came from the other source, with the map's floors and whether its grid is kept.
struct Substituted<'a> {
    smd: &'a Smd,
    file: String,
    floors: fit::Floors,
    grid: bool,
}

/// SVD-145: one zone's map and where it came from.
#[derive(Clone, Debug, Eq, PartialEq, Serialize)]
pub struct ZoneMapSource {
    pub stock_zone: u16,
    /// The `ZONE_INFO` row's `strZoneName`.
    pub map: String,
    /// `own` (the server source's map folder), `other_by_name` (the `--server-maps` folder, by `map`),
    /// `other_by_zone` (that folder's map for the same zone number) or `none`.
    pub source: &'static str,
    /// The map file taken, relative to the folder it came from; absent for `none`.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub file: Option<String>,
    /// Q-1997: the zone event script taken with a map from the `--server-maps` folder, relative to it; absent when
    /// none was taken.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub events: Option<String>,
}

#[derive(Clone, Debug, Eq, PartialEq, Serialize)]
pub struct WarZoneMapping {
    pub stock_zone: u16,
    pub cs_zone: u16,
}

/// SVD-147 (Q-2648): a zone converted without a server map.
#[derive(Clone, Debug, Eq, PartialEq, Serialize)]
pub struct NoServerMapZone {
    pub stock_zone: u16,
    pub cs_zone: u16,
    pub map: String,
}

#[derive(Clone, Debug, Eq, PartialEq, Serialize)]
pub struct UnconvertedZone {
    pub stock_zone: u16,
    pub cs_zone: Option<u16>,
    pub map: String,
}

#[derive(Clone, Debug, Eq, PartialEq, Serialize)]
pub struct SkippedSpawn {
    pub line: usize,
    pub stock_zone: i32,
    pub npc_id: i32,
    pub reason: String,
}

#[derive(Clone, Debug, PartialEq, Serialize)]
pub struct OmittedConfine {
    pub cs_zone: u16,
    pub line: usize,
    pub template: u32,
    pub confine: [f32; 4],
    pub area: [f32; 4],
}

#[derive(Clone, Debug, Eq, PartialEq, Serialize)]
pub struct DroppedWarpGroup {
    pub cs_zone: u16,
    pub group: i16,
    pub warps_dropped: usize,
}

#[derive(Clone, Debug, Eq, PartialEq, Serialize)]
pub struct SkippedEvent {
    pub line: usize,
    pub stock_zone: i32,
    pub event_num: i32,
    pub reason: String,
}

#[derive(Clone, Copy, Debug, Eq, PartialEq, Serialize)]
#[serde(rename_all = "snake_case")]
pub enum ArrivalKind {
    Bind,
    Respawn,
    WarpDestination,
}

#[derive(Clone, Debug, PartialEq, Serialize)]
pub struct ArrivalOnEventTile {
    pub cs_zone: u16,
    pub kind: ArrivalKind,
    pub source_zone: u16,
    pub id: u32,
    pub event_num: i16,
    pub position: [f32; 3],
}

#[derive(Clone, Debug, PartialEq, Serialize)]
pub struct RespawnFallbackZone {
    pub cs_zone: u16,
    pub stock_zone: u16,
    pub start_position: [f32; 3],
}

#[derive(Clone, Debug, Eq, PartialEq, Serialize)]
pub struct UnconvertedMapObject {
    pub map: String,
    pub kind: i16,
    pub count: usize,
}

#[derive(Clone, Debug, Eq, PartialEq, Serialize)]
pub struct UnconvertedRespawnAreas {
    pub map: String,
    pub count: usize,
}

#[derive(Clone, Debug, Eq, PartialEq, Serialize)]
pub struct ZoneWarning {
    pub cs_zone: Option<u16>,
    pub file: String,
    pub reason: String,
}

/// Build the MAP-250 kept template key set directly from a parsed `ServerExport`.
///
/// `K_MONSTER` rows contribute `sSid`; `K_NPC` rows contribute `100_000 + sSid`.
pub fn kept_template_keys(export: &ServerExport) -> BTreeSet<u32> {
    let mut keys = BTreeSet::new();
    if let Some(monsters) = export.tables.get("K_MONSTER") {
        for row in &monsters.rows {
            let sid = int_cell(monsters, row, "sSid");
            if let Ok(id) = u32::try_from(sid)
                && id >= 1
            {
                keys.insert(id);
            }
        }
    }
    if let Some(npcs) = export.tables.get("K_NPC") {
        for row in &npcs.rows {
            let sid = int_cell(npcs, row, "sSid");
            if let Ok(id) = u32::try_from(sid)
                && id >= 1
            {
                keys.insert(NPC_TEMPLATE_OFFSET + id);
            }
        }
    }
    keys
}

/// Convert the export's server maps, zones, events and spawns into `.cszsrv` files and `.cswalk`
/// walk grids.
///
/// Arguments kept explicit for wiring into `ServerData`:
/// - `export`: parsed `ServerExport` (from `ko_formats::server_export::ServerExport::open`).
/// - `zones`: MAP-144 `ZoneNumbering` constructed from converted client zone IDs.
/// - `server_dir`: root folder of the server export (containing `maps/<name>.smd` and `.evt`).
/// - `maps`: SVD-145's maps taken from another source (`--server-maps`), and every zone's map.
/// - `client_zones`: converted `.cszone` and `.csterrain` assets keyed by CS full zone ID.
/// - `kept_templates`: MAP-250 template keys kept by template conversion (`sSid` for `K_MONSTER`,
///   `100_000 + sSid` for `K_NPC`).
/// - `undrawable_templates`: MAP-251 (Q-1235) templates whose `K_NPCPOS` spawns are dropped; MAP-553's object NPCs
///   are drawn through their zone object and keep theirs (Q-1610).
/// - `still_templates`: MAP-255 (Q-1574) template keys whose looks row has `turns` false ([`still_templates`]).
#[allow(clippy::too_many_arguments)]
pub(crate) fn convert(
    export: &ServerExport,
    zones: &ZoneNumbering,
    server_dir: &Path,
    maps: Option<&MapSubstitution>,
    client_zones: &BTreeMap<u16, ClientZoneData<'_>>,
    kept_templates: &BTreeSet<u32>,
    undrawable_templates: &BTreeSet<u32>,
    still_templates: &BTreeSet<u32>,
    dialogue: &events::Dialogue,
    package: Option<&crate::writer::Package>,
    island_areas: &[Option<[f32; 4]>],
    global_events: Vec<Event>,
) -> FormatResult<ZonesOutput> {
    let mut report = ZonesReport::default();
    let mut strings = BTreeMap::new();
    // MAP-903: the walkable looks' surfaces, by template.
    let walkable = match package {
        Some(package) => super::surfaces::walkable(package)?,
        None => super::surfaces::Walkable::default(),
    };
    for reason in &walkable.unreadable {
        report.warnings.push(ZoneWarning {
            cs_zone: None,
            file: "tables/looks.toml".into(),
            reason: reason.clone(),
        });
    }
    let mut warp_texts = Vec::new();

    let zone_info_table = export
        .tables
        .get("ZONE_INFO")
        .ok_or("missing required ZONE_INFO table")?;
    let npcpos_table = export
        .tables
        .get("K_NPCPOS")
        .ok_or("missing required K_NPCPOS table")?;
    let event_table = export.tables.get("EVENT").ok_or("missing required EVENT table")?;

    // SVD-145 (Q-1995): the maps taken from another source, by the `ZONE_INFO` row (its line) they serve.
    let mut taken: BTreeMap<usize, &Path> = BTreeMap::new();
    // Q-1997: the other source's zone event scripts taken with their maps, by zone number.
    let mut taken_events: BTreeMap<u16, &Path> = BTreeMap::new();
    if let Some(maps) = maps {
        for map in &maps.zones {
            let source = match map.source {
                MapSource::Own => "own",
                MapSource::OtherByName => "other_by_name",
                MapSource::OtherByZone => "other_by_zone",
                MapSource::None => "none",
            };
            if let (MapSource::OtherByName | MapSource::OtherByZone, Some(file)) = (map.source, &map.file) {
                taken.insert(map.line, file);
                if let Some(events) = &map.events {
                    taken_events.insert(map.zone, events);
                }
            }
            report.zone_maps.push(ZoneMapSource {
                stock_zone: map.zone,
                map: map.name.clone(),
                source,
                file: map.file.as_deref().map(ko_formats::paths::slash),
                events: map.events.as_deref().map(ko_formats::paths::slash),
            });
        }
    }

    // Collect ZONE_INFO rows sorted by ZoneNo for determinism (SVD-115, T-SVD-08).
    let mut zone_rows: Vec<ZoneInfoRow> = zone_info_table
        .rows
        .iter()
        .filter_map(|row| {
            let stock_zone = u16::try_from(int_cell(zone_info_table, row, "ZoneNo")).ok()?;
            if stock_zone == 0 {
                return None;
            }
            let taken = taken.get(&row.line).map(|file| file.to_path_buf());
            let map_lower = match &taken {
                Some(file) => map_file_name(&file.file_name()?.to_string_lossy()),
                None => map_file_name(text_cell(zone_info_table, row, "strZoneName")),
            };
            Some(ZoneInfoRow {
                line: row.line,
                stock_zone,
                map_name: text_cell(zone_info_table, row, "strZoneName").to_owned(),
                map_lower,
                taken,
                init_x: int_cell(zone_info_table, row, "InitX"),
                init_z: int_cell(zone_info_table, row, "InitZ"),
            })
        })
        .collect();
    zone_rows.sort_by_key(|row| row.stock_zone);

    // SVD-145 (Q-2656, Q-2660, Q-2662): a map taken from the other source, by name or by zone number, must fit its
    // zone. Each of the zone's spawn rows is on the map's grid, on a built floor, or off both (`fit`). When more than
    // 10 % of the rows (at least 5) are off both, or the grid has no walkable tile, the map belongs to another layout of
    // the place: it is given back, with its event script, and the zone has no server map (SVD-147). Else, when more
    // than 10 % (at least 5) stand on a built floor, only its walk grid is left out. The spawns alone decide. A map that
    // fails to read is reported below, as before.
    let mut grid_left_out = BTreeSet::new();
    if let Some(maps) = maps {
        for row in &mut zone_rows {
            let Some(file) = row.taken.clone() else {
                continue;
            };
            let Ok(smd) = read_bounded(&maps.other.root.join(&file), MAX_SMD_BYTES)
                .and_then(|bytes| read_smd(&bytes).map_err(|err| err.to_string()))
            else {
                continue;
            };
            let floors = fit::Floors::new(&smd);
            let mut counts = [0_usize; 3];
            for spawn in npcpos_table
                .rows
                .iter()
                .filter(|spawn| int_cell(npcpos_table, spawn, "ZoneID") == i32::from(row.stock_zone))
            {
                let area = ["LeftX", "TopZ", "RightX", "BottomZ"]
                    .map(|column| int_cell(npcpos_table, spawn, column));
                counts[fit::classify(&smd, &floors, area) as usize] += 1;
            }
            let [on_grid, on_floor, off_both] = counts;
            let spawn_rows = on_grid + on_floor + off_both;
            let many = |rows: usize| rows >= 5 && rows * 10 > spawn_rows;
            let no_walkable_tile = smd.tiles.iter().all(|&tile| tile == 0);
            let file = ko_formats::paths::slash(&file);
            let cs_zone = zones.resolve_converted(row.stock_zone);
            let counted = format!("{on_grid} on its grid, {on_floor} on a built floor, {off_both} off both");
            let verdict = if no_walkable_tile || many(off_both) {
                let why = if no_walkable_tile {
                    "its grid has no walkable tile".to_owned()
                } else {
                    format!("of the zone's {spawn_rows} spawn rows, {counted}")
                };
                report.warnings.push(ZoneWarning {
                    cs_zone,
                    file: file.clone(),
                    reason: format!(
                        "SVD-145 (Q-2662): zone {}'s map {file}, taken from the other server source, is given back: \
                         {why}; the zone has no server map (SVD-147)",
                        row.stock_zone
                    ),
                });
                if let Some(source) = report
                    .zone_maps
                    .iter_mut()
                    .find(|map| map.stock_zone == row.stock_zone)
                {
                    source.source = "none";
                    source.file = None;
                    source.events = None;
                }
                taken.remove(&row.line);
                taken_events.remove(&row.stock_zone);
                row.taken = None;
                row.map_lower = map_file_name(&row.map_name);
                "given_back"
            } else if many(on_floor) {
                report.warnings.push(ZoneWarning {
                    cs_zone,
                    file: file.clone(),
                    reason: format!(
                        "SVD-145 (Q-2662): zone {}'s map {file}, taken from the other server source, keeps all but its \
                         walk grid: of the zone's {spawn_rows} spawn rows, {counted}",
                        row.stock_zone
                    ),
                });
                grid_left_out.insert(row.stock_zone);
                "grid_left_out"
            } else {
                "kept"
            };
            report.map_fits.push(MapFit {
                stock_zone: row.stock_zone,
                map: file,
                spawn_rows,
                on_grid,
                on_floor,
                off_both,
                verdict,
            });
        }
    }

    let all_zone_info_ids: BTreeSet<u16> = zone_rows.iter().map(|r| r.stock_zone).collect();
    let mut smd_zones: BTreeMap<String, Vec<u16>> = BTreeMap::new();
    for row in &zone_rows {
        smd_zones
            .entry(row.map_lower.clone())
            .or_default()
            .push(row.stock_zone);
    }

    // Index map files under maps/ case-insensitively (SVD-100, SVD-116).
    let mut smd_paths: BTreeMap<String, PathBuf> = BTreeMap::new();
    let mut evt_paths: BTreeMap<String, PathBuf> = BTreeMap::new();
    let mut sorted_maps = export.maps.clone();
    sorted_maps.sort_by_key(|p| ko_formats::paths::slash(p).to_ascii_lowercase());
    for rel_path in sorted_maps {
        let Some(file_name) = rel_path.file_name().and_then(|s| s.to_str()) else {
            continue;
        };
        let lower = file_name.to_ascii_lowercase();
        if lower.ends_with(".smd") {
            smd_paths.insert(lower, rel_path);
        } else if lower.ends_with(".evt") {
            evt_paths.insert(lower, rel_path);
        }
    }
    // SVD-145: a map taken from the other source is read from its folder. The reader takes none whose name this
    // source's own maps hold, so the names never clash.
    let mut other_smds: BTreeSet<String> = BTreeSet::new();
    for row in &zone_rows {
        if let Some(file) = &row.taken
            && row.map_lower.ends_with(".smd")
        {
            smd_paths.insert(row.map_lower.clone(), file.clone());
            other_smds.insert(row.map_lower.clone());
        }
    }

    // Unused maps still get checked, but contribute no assets.
    for (lower, rel_path) in &smd_paths {
        if !smd_zones.contains_key(lower) {
            report.unused_maps.push(rel_path.clone());
            smd_zones.insert(lower.clone(), Vec::new());
        }
    }

    let mut assets_by_id: BTreeMap<String, Asset> = BTreeMap::new();
    let global = cs_formats::events::GLOBAL_ID;
    assets_by_id.insert(global.into(), events::asset(global, Vec::new())?);
    let mut zone_event_sets = BTreeMap::new();

    // The zone event scripts: the source's own, then (Q-1997) those taken with their maps from the other source,
    // which replace an own script of the same zone; that one is listed as unused and not converted.
    // SVD-146: a `quests/` folder holds the zone scripts instead; the `.evt` files under `maps/` are then the AI
    // server's room events, each unused, and a map taken from the other source brings no script.
    let mut quest_paths = export.quests.clone();
    quest_paths.sort_by_key(|p| ko_formats::paths::slash(p).to_ascii_lowercase());
    // The last field: a `quests/` script, read by SVD-146's text rule (Q-2065).
    let mut scripts: Vec<(&Path, PathBuf, Option<u16>, bool)> = Vec::new();
    if !quest_paths.is_empty() {
        report.unused_maps.extend(evt_paths.values().cloned());
        evt_paths.clear();
        taken_events.clear();
    }
    for rel_path in &quest_paths {
        let lower = rel_path
            .file_name()
            .map(|name| name.to_string_lossy().to_ascii_lowercase())
            .unwrap_or_default();
        let zone_no = lower
            .strip_suffix(".evt")
            .and_then(|stem| stem.parse::<u16>().ok())
            .filter(|zone| all_zone_info_ids.contains(zone));
        if zone_no.is_none() {
            report.unused_maps.push(rel_path.clone());
            continue;
        }
        scripts.push((rel_path, server_dir.join(rel_path), zone_no, true));
    }
    for (lower, rel_path) in &evt_paths {
        let stem = lower.strip_suffix(".evt").unwrap_or(lower);
        let zone_no = stem.parse::<u16>().ok();
        if zone_no.is_some_and(|zone| taken_events.contains_key(&zone)) {
            report.unused_maps.push(rel_path.clone());
            continue;
        }
        if !zone_no.is_some_and(|zone| all_zone_info_ids.contains(&zone)) {
            report.unused_maps.push(rel_path.clone());
        }
        scripts.push((rel_path, server_dir.join(rel_path), zone_no, false));
    }
    if let Some(maps) = maps {
        for (&zone, &rel_path) in &taken_events {
            scripts.push((rel_path, maps.other.root.join(rel_path), Some(zone), false));
        }
    }

    let mut verbs_by_script = BTreeMap::new();
    let mut unplaced_sets = Vec::new();
    // MAP-552 (Q-2193): whether a converted set runs the promotion chain.
    let mut promotion = false;
    // SVD-116 and MAP-552: rejected scripts still emit an empty set.
    for (rel_path, path, zone_no, quests) in scripts {
        let converted = match read_bounded(&path, MAX_EVT_BYTES).and_then(|bytes| {
            if quests {
                read_quests_evt(&bytes)
            } else {
                read_evt(&bytes)
            }
            .map_err(|err| err.to_string())
        }) {
            Ok(script) => {
                report.evt_parsed += 1;
                let mut verbs = events::VerbCounts::default();
                let converted =
                    events::convert(&script, rel_path, dialogue, &mut strings, &mut verbs, |reason| {
                        report.warnings.push(ZoneWarning {
                            cs_zone: zone_no.and_then(|zone| zones.resolve_converted(zone)),
                            file: ko_formats::paths::slash(rel_path),
                            reason,
                        });
                    });
                verbs_by_script.insert(rel_path, verbs);
                events::promotion_rule_texts(&converted, dialogue, &mut strings);
                promotion |= events::runs_promotion_chain(&converted);
                converted
            }
            Err(reason) => {
                report.evt_failed += 1;
                report.failed_maps.push(MapFailure {
                    file: rel_path.to_path_buf(),
                    reason,
                    affected_zones: zone_no.into_iter().collect(),
                });
                Vec::new()
            }
        };
        if let Some(zone) = zone_no {
            let id = format!("events/{}.csevt", u32::from(zone) * 10);
            report.event_counts.insert(zone, converted.len());
            if converted.iter().any(|event| event.id == 1100) {
                report.event_roots.insert(zone, vec![1100]);
            }
            // Written once `ZONE_CHANGE` is placed, below (Q-2074).
            unplaced_sets.push((zone, rel_path, id.clone(), converted));
            zone_event_sets.insert(zone, id);
        }
    }

    // MAP-552 (Q-2193): the promotion chain, in the global set, when a converted set runs it.
    if promotion {
        assets_by_id.insert(
            global.into(),
            events::asset(global, events::promotion_chain(dialogue, &mut strings))?,
        );
    }

    // Parse each .smd once (SVD-116).
    let mut parsed_smds: BTreeMap<String, Smd> = BTreeMap::new();
    let mut failed_smd_zones: BTreeSet<u16> = BTreeSet::new();
    // SVD-147 (Q-2648): the zones whose map is found nowhere; each converts without one where its client zone does.
    let mut unmapped_zones: BTreeSet<u16> = BTreeSet::new();
    // MAP-255 (Q-2015): each map read, with the number of object NPCs the stock monster program makes from it.
    let mut object_npc_counts: BTreeMap<String, usize> = BTreeMap::new();
    for (map_lower, affected_zones) in &smd_zones {
        let Some(rel_path) = smd_paths.get(map_lower) else {
            unmapped_zones.extend(affected_zones.iter().copied());
            continue;
        };
        let folder = match maps {
            Some(maps) if other_smds.contains(map_lower) => maps.other.root.as_path(),
            _ => server_dir,
        };
        match read_bounded(&folder.join(rel_path), MAX_SMD_BYTES)
            .and_then(|bytes| read_smd(&bytes).map_err(|err| err.to_string()))
        {
            Ok(smd) => {
                report.smd_parsed += 1;
                object_npc_counts.insert(map_lower.clone(), object_event_npcs(&smd));
                report
                    .warnings
                    .extend(smd.warp_text_warnings.iter().map(|warning| ZoneWarning {
                        cs_zone: None,
                        file: ko_formats::paths::slash(rel_path),
                        reason: warning.to_string(),
                    }));
                if smd.non_finite_collision_vertices > 0 {
                    report.warnings.push(ZoneWarning {
                        cs_zone: None,
                        file: ko_formats::paths::slash(rel_path),
                        reason: format!(
                            "{} collision vertices have a non-finite coordinate; kept as read (collision faces are not converted)",
                            smd.non_finite_collision_vertices
                        ),
                    });
                }
                if !affected_zones.is_empty() {
                    parsed_smds.insert(map_lower.clone(), smd);
                }
            }
            Err(reason) => {
                report.smd_failed += 1;
                report.failed_maps.push(MapFailure {
                    file: rel_path.clone(),
                    reason,
                    affected_zones: affected_zones.clone(),
                });
                failed_smd_zones.extend(affected_zones.iter().copied());
            }
        }
    }

    // Resolve which ZONE_INFO rows are converted (valid .smd + converted client zone).
    let mut converted_zone_rows: BTreeMap<u16, (ZoneInfoRow, u16)> = BTreeMap::new();
    let mut stock_to_converted_cs: BTreeMap<u16, u16> = BTreeMap::new();
    let mut converted_maps: BTreeSet<String> = BTreeSet::new();
    for row in zone_rows {
        let mapped = ZoneNumbering::map_stock_zone(row.stock_zone);
        let Some(cs_zone) = zones
            .resolve_converted(row.stock_zone)
            .filter(|cs_id| client_zones.contains_key(cs_id))
        else {
            report.unconverted_zones.push(UnconvertedZone {
                stock_zone: row.stock_zone,
                cs_zone: mapped,
                map: row.map_name,
            });
            continue;
        };
        if ZoneNumbering::is_war_zone_remap(row.stock_zone) {
            report.war_zone_mappings.push(WarZoneMapping {
                stock_zone: row.stock_zone,
                cs_zone,
            });
        }
        if failed_smd_zones.contains(&row.stock_zone) {
            continue;
        }
        if unmapped_zones.contains(&row.stock_zone) {
            report.no_server_map.push(NoServerMapZone {
                stock_zone: row.stock_zone,
                cs_zone,
                map: row.map_name.clone(),
            });
            report.warnings.push(ZoneWarning {
                cs_zone: Some(cs_zone),
                file: format!("zones/{cs_zone}.cszsrv"),
                reason: format!(
                    "SVD-147 (Q-2648): zone {} has no server map; its spawns, respawn points and the warps into it are \
                     kept on the converted terrain and collision, with no walk grid, zone event tiles, warp list or \
                     map objects",
                    row.stock_zone
                ),
            });
        } else {
            converted_maps.insert(row.map_lower.clone());
        }
        stock_to_converted_cs.insert(row.stock_zone, cs_zone);
        if converted_zone_rows.insert(cs_zone, (row, cs_zone)).is_some() {
            return Err(format!("multiple ZONE_INFO rows map to CS zone {cs_zone}").into());
        }
    }

    let frontier_zone = ZoneNumbering::frontier_zone(&stock_to_converted_cs);

    // MAP-255 (Q-2014, Q-2015): the stock AI server numbers the NPCs of the map object records of every `ZONE_INFO`
    // row first, then the copies of every `K_NPCPOS` row in the table's stored order.
    let object_serials = object_npc_serials(zone_info_table, &taken, &object_npc_counts, &mut report)?;
    let id_indexes = spawn_id_indexes(npcpos_table, report.id_index_base, &mut report)?;
    let id_index_declared = id_index_declared();

    // Build ground query handles for all converted client zones (needed for start & cross-zone event destinations).
    let mut grounds: BTreeMap<u16, ZoneGround> = BTreeMap::new();
    for (&cs_zone, client) in client_zones {
        if !zones.is_converted(cs_zone) {
            continue;
        }
        grounds.insert(cs_zone, ZoneGround::new(client.zone, client.terrain)?);
    }

    // MAP-560 (Q-2192): each stock zone's event ids, which a placement's talk trigger must name.
    let zone_event_ids: BTreeMap<u16, BTreeSet<u32>> = unplaced_sets
        .iter()
        .map(|(zone, _, _, converted)| (*zone, converted.iter().map(|event| event.id).collect()))
        .collect();

    // MAP-552 (Q-2193): a clan teleport reaches the converted zones whose stock number is below 30; `CHANGE_LOYALTY`
    // does nothing in stock zone 48's converted zone.
    let places = events::Places {
        clan_zones: (1..30)
            .filter_map(|stock| zones.resolve_converted(stock))
            .collect(),
        loyalty_free_zone: zones.resolve_converted(events::LOYALTY_FREE_ZONE),
    };

    // MAP-552 (Q-2074): each set's `ZONE_CHANGE` lands as MAP-144's tile events do.
    for (zone, rel_path, id, mut converted) in unplaced_sets {
        let verbs = verbs_by_script.entry(rel_path).or_default();
        let land = |stock, x, z| match zones.resolve_destination(stock, frontier_zone) {
            Some(to_zone) => events::Landing::Zone(
                to_zone,
                grounds
                    .get(&to_zone)
                    .and_then(|ground| ground.ground_height(x, z)),
            ),
            None => events::Landing::Unconverted,
        };
        for reason in events::place_zone_changes(&mut converted, land, &places, verbs) {
            report.warnings.push(ZoneWarning {
                cs_zone: zones.resolve_converted(zone),
                file: ko_formats::paths::slash(rel_path),
                reason,
            });
        }
        assets_by_id.insert(id.clone(), events::asset(&id, converted)?);
    }
    // MAP-910: the quest scripts' zone changes land as the verbs' do.
    let mut global_events = global_events;
    let mut verbs = events::VerbCounts::default();
    let land = |stock, x, z| match zones.resolve_destination(stock, frontier_zone) {
        Some(to_zone) => events::Landing::Zone(
            to_zone,
            grounds
                .get(&to_zone)
                .and_then(|ground| ground.ground_height(x, z)),
        ),
        None => events::Landing::Unconverted,
    };
    for reason in events::place_zone_changes(&mut global_events, land, &places, &mut verbs) {
        report.warnings.push(ZoneWarning {
            cs_zone: None,
            file: "quest scripts".into(),
            reason,
        });
    }
    // MAP-552 (Q-2637): one line per kind of change to talk the client has no text for.
    let mut missing_text = BTreeMap::<&str, usize>::new();
    for verbs in verbs_by_script.values() {
        for (&kind, &count) in &verbs.missing_text {
            *missing_text.entry(kind).or_default() += count;
        }
    }
    for (kind, count) in missing_text {
        report.warnings.push(ZoneWarning {
            cs_zone: None,
            file: "events".into(),
            reason: format!("MAP-552 (Q-2637): {count} {kind}"),
        });
    }
    for (rel_path, verbs) in verbs_by_script {
        if !verbs.is_empty() {
            report
                .unmapped_verbs
                .insert(ko_formats::paths::slash(rel_path), verbs);
        }
    }

    let mut double_point_tiles = Vec::new();
    for (&cs_zone, (row, _)) in &converted_zone_rows {
        let Some(smd) = parsed_smds.get(&row.map_lower) else {
            continue;
        };
        for (index, &value) in smd.tiles.iter().enumerate() {
            if value == 40 {
                double_point_tiles.push([
                    u32::from(cs_zone),
                    u32::try_from(index / smd.grid_size)?,
                    u32::try_from(index % smd.grid_size)?,
                ]);
            }
        }
    }

    // Build walk grids for each .smd with at least one converted zone (MAP-257) and record MAP-264 reports.
    let mut walk_grid_ids: BTreeMap<String, String> = BTreeMap::new();
    for map_lower in &converted_maps {
        let smd = &parsed_smds[map_lower];
        let stem = map_lower.strip_suffix(".smd").unwrap_or(map_lower);
        // SVD-145 (Q-2662): a grid every zone of the map leaves out is not written.
        if converted_zone_rows
            .values()
            .any(|(row, _)| row.map_lower == *map_lower && !grid_left_out.contains(&row.stock_zone))
        {
            let walk_asset = build_walk_grid(stem, smd)?;
            walk_grid_ids.insert(map_lower.clone(), walk_asset.id.to_string());
            assets_by_id.insert(walk_asset.id.to_string(), walk_asset);
        }

        // MAP-264: report unconverted map objects of kinds 6, 8 and 9 and .smd respawn areas.
        let mut kind_counts: BTreeMap<i16, usize> = BTreeMap::new();
        for obj in &smd.objects {
            if obj.index > 0 && matches!(obj.kind, 6 | 8 | 9) {
                *kind_counts.entry(obj.kind).or_default() += 1;
            }
        }
        for (kind, count) in kind_counts {
            report.unconverted_map_objects.push(UnconvertedMapObject {
                map: map_lower.clone(),
                kind,
                count,
            });
        }
        let used_for_homes = [10, 20].into_iter().any(|zone| {
            converted_zone_rows
                .get(&zone)
                .is_some_and(|(row, _)| &row.map_lower == map_lower)
        });
        if !used_for_homes && !smd.respawn_areas.is_empty() {
            report.unconverted_respawn_areas.push(UnconvertedRespawnAreas {
                map: map_lower.clone(),
                count: smd.respawn_areas.len(),
            });
        }
    }

    // Build spawns in K_NPCPOS row order (MAP-255, MAP-256).
    let template_by_type = collect_template_by_type(export);
    let npc_looks = collect_npc_looks(export);
    let spawnable: BTreeSet<u32> = kept_templates.difference(undrawable_templates).copied().collect();
    // SVD-145: the zones whose map came from the other source, whose spawns must fall on its walk grid or a built floor.
    let substituted: BTreeMap<u16, Substituted<'_>> = converted_zone_rows
        .values()
        .filter_map(|(row, _)| {
            let file = row.taken.as_deref()?;
            let smd = &parsed_smds[&row.map_lower];
            Some((
                row.stock_zone,
                Substituted {
                    smd,
                    file: ko_formats::paths::slash(file),
                    floors: fit::Floors::new(smd),
                    grid: !grid_left_out.contains(&row.stock_zone),
                },
            ))
        })
        .collect();
    let mut spawns_by_zone = convert_spawns(
        npcpos_table,
        &stock_to_converted_cs,
        &failed_smd_zones,
        &unmapped_zones,
        &substituted,
        &spawnable,
        still_templates,
        &template_by_type,
        id_index_declared.then_some(&id_indexes),
        &grounds,
        &mut report,
    );
    // MAP-905: the island's monuments, linked to their flags, or supplied.
    let island = super::island::monuments(
        &mut spawns_by_zone,
        stock_to_converted_cs
            .values()
            .any(|&zone| zone == super::island::ZONE),
        &template_by_type,
        &super::island::npc_groups(export),
        &spawnable,
        island_areas,
        &mut report,
    );
    // MAP-904: the contest's monument and gate, for a source that places no monument.
    super::contest::supply_spawns(
        &stock_to_converted_cs,
        &spawnable,
        &mut spawns_by_zone,
        &mut report,
    );
    // MAP-560 (Q-2192): a source whose `EVENT_TRIGGER` was read starts talk from it.
    let talk_triggers = export.tables.get("EVENT_TRIGGER").map(|table| {
        talk_triggers(
            table,
            npcpos_table,
            &template_by_type,
            &zone_event_ids,
            &mut spawns_by_zone,
            &mut report,
        )
    });

    // Group EVENT rows by stock zone, sorted by EventNum for T-SVD-08 determinism.
    let mut events_by_zone: BTreeMap<u16, Vec<EventRow>> = BTreeMap::new();
    for row in &event_table.rows {
        let zone_num = int_cell(event_table, row, "ZoneNum");
        let event_num = int_cell(event_table, row, "EventNum");
        let event_type = int_cell(event_table, row, "Type");
        if event_type != 1 {
            report.skipped_events.push(SkippedEvent {
                line: row.line,
                stock_zone: zone_num,
                event_num,
                reason: format!("unsupported event type {event_type}"),
            });
            continue;
        }
        let Ok(stock_zone) = u16::try_from(zone_num) else {
            report.skipped_events.push(SkippedEvent {
                line: row.line,
                stock_zone: zone_num,
                event_num,
                reason: "invalid zone number".into(),
            });
            continue;
        };
        if failed_smd_zones.contains(&stock_zone) {
            report.skipped_events.push(SkippedEvent {
                line: row.line,
                stock_zone: zone_num,
                event_num,
                reason: "zone's .smd map failed to parse".into(),
            });
            continue;
        }
        if unmapped_zones.contains(&stock_zone) {
            report.skipped_events.push(SkippedEvent {
                line: row.line,
                stock_zone: zone_num,
                event_num,
                reason: "SVD-147: the zone has no server map, whose tiles place its events".into(),
            });
            continue;
        }
        if !stock_to_converted_cs.contains_key(&stock_zone) {
            report.skipped_events.push(SkippedEvent {
                line: row.line,
                stock_zone: zone_num,
                event_num,
                reason: "event zone client row was not converted".into(),
            });
            continue;
        }
        let exec1 = text_cell(event_table, row, "Exec1").parse::<i32>();
        let exec2 = text_cell(event_table, row, "Exec2").parse::<i32>();
        let exec3 = text_cell(event_table, row, "Exec3").parse::<i32>();
        let (Ok(dest_zone), Ok(dest_x), Ok(dest_z)) = (exec1, exec2, exec3) else {
            report.skipped_events.push(SkippedEvent {
                line: row.line,
                stock_zone: zone_num,
                event_num,
                reason: "non-integer Exec1-Exec3".into(),
            });
            continue;
        };
        events_by_zone.entry(stock_zone).or_default().push(EventRow {
            line: row.line,
            event_num,
            dest_zone,
            dest_x,
            dest_z,
        });
    }
    for rows in events_by_zone.values_mut() {
        rows.sort_by_key(|row| (row.event_num, row.line));
    }

    // Build each converted zone's `.cszsrv` file (MAP-144).
    let mut zone_servers: BTreeMap<u16, ZoneServer> = BTreeMap::new();
    let mut home_areas = BTreeMap::new();
    let mut keeper_objectives = BTreeMap::new();
    let mut active_events_by_zone: BTreeMap<u16, BTreeSet<i16>> = BTreeMap::new();
    let mut object_npc_templates = BTreeSet::new();
    let mut stage_heights = Vec::new();
    let mut siege = super::siege::Siege::default();
    let mut contest_heights = Vec::new();

    for (&cs_zone, (zone_row, _)) in &converted_zone_rows {
        // SVD-147 (Q-2648): a zone without a server map has none of what only the map holds.
        let smd = parsed_smds.get(&zone_row.map_lower);
        let client = &client_zones[&cs_zone];
        let ground = &grounds[&cs_zone];
        if matches!(cs_zone, 10 | 20) {
            home_areas.insert(
                cs_zone,
                smd.map(|smd| {
                    smd.respawn_areas
                        .iter()
                        .map(|area| super::war::home_rectangle(area.x, area.z, area.width, area.depth))
                        .collect()
                })
                .unwrap_or_default(),
            );
        }

        // SVD-121 & MAP-317: height comparison and face counts.
        if let Some(smd) = smd {
            let comparison = ground.compare_smd(
                zone_row.stock_zone,
                zone_row.map_lower.clone(),
                smd,
                client.zone.faces.len(),
            );
            report.ground_comparisons.insert(cs_zone, comparison);
        }

        // KOP-351: the ground under the bridges' respawn points, mirrored as spawns are.
        if zone_row.stock_zone == super::room_events::STAGE_ZONE {
            stage_heights = super::room_events::STAGES
                .iter()
                .map(|&(_, _, _, _, [x, z])| {
                    normalize_zero(ground.ground_height(x as f32, -(z as f32)).unwrap_or(0.0))
                })
                .collect();
        }

        // KOP-355, KOP-356: the ground under the contest's arrival points and the chamber, mirrored as spawns are.
        if zone_row.stock_zone == super::contest::PRIZE {
            contest_heights = super::contest::ARRIVALS
                .iter()
                .map(|&(_, point)| point)
                .chain([super::contest::CHAMBER])
                .map(|[x, z]| normalize_zero(ground.ground_height(x as f32, -(z as f32)).unwrap_or(0.0)))
                .collect();
        }

        // Binds and their services (MAP-144, MAP-553).
        let binds = match smd {
            Some(smd) => convert_binds(cs_zone, smd, client.zone, &mut report.warnings),
            // KOP-349, KOP-351: an event zone without a server map arrives at its `START_POSITION` row.
            None if ROOM_EVENT_ZONES.contains(&zone_row.stock_zone) => {
                start_position_binds(export, zone_row.stock_zone, ground)
            }
            None => Vec::new(),
        };
        // MAP-905: the island's arrival points, when its monuments were supplied; a source with its own monuments
        // but no arrival points gets them too, reported.
        let mut binds = binds;
        if cs_zone == super::island::ZONE
            && !island.monuments.is_empty()
            && !binds.iter().any(|bind| matches!(bind.nation, 1 | 2))
        {
            for (nation, [x, z]) in super::island::ARRIVALS {
                let (x, z) = (x as f32, -(z as f32));
                binds.push(BindDoc {
                    id: 6400 + u16::from(nation),
                    nation,
                    position: [x, normalize_zero(ground.ground_height(x, z).unwrap_or(0.0)), z],
                    heading: 0.0,
                    radius: START_BIND_RADIUS_M,
                });
            }
            if !island.supplied {
                report.warnings.push(ZoneWarning {
                    cs_zone: Some(cs_zone),
                    file: format!("zones/{cs_zone}.cszsrv"),
                    reason:
                        "MAP-905: the zone has monuments but no arrival points; each nation's is supplied"
                            .into(),
                });
            }
        }

        // Start point (MAP-144): (InitX, InitZ) / 100 m mirrored, height from ZON-044, heading 0. A point not inside
        // the usable terrain (ZON-101, TER-033 with its edge margin) moves to the nearest one that is, reported (Q-898).
        let mut start_x = normalize_zero(zone_row.init_x as f32 / 100.0);
        let mut start_z = normalize_zero(-(zone_row.init_z as f32) / 100.0);
        if let Some((x, z)) = ground.inside_point(start_x, start_z) {
            let (x, z) = (normalize_zero(x), normalize_zero(z));
            report.warnings.push(ZoneWarning {
                cs_zone: Some(cs_zone),
                file: format!("zones/{cs_zone}.cszsrv"),
                reason: format!(
                    "start position ({start_x}, {start_z}) is not inside the usable terrain; moved to ({x}, {z})"
                ),
            });
            (start_x, start_z) = (x, z);
        }
        let start_y = match ground.ground_height(start_x, start_z) {
            Some(y) => normalize_zero(y),
            None => {
                report.warnings.push(ZoneWarning {
                    cs_zone: Some(cs_zone),
                    file: format!("zones/{cs_zone}.cszsrv"),
                    reason: format!(
                        "start position ({start_x}, {start_z}) outside client terrain/zone; height defaulted to 0"
                    ),
                });
                0.0
            }
        };
        let start = StartDoc {
            position: [start_x, start_y, start_z],
            heading: 0.0,
        };

        let switches = smd
            .map(|smd| {
                super::war::switches(
                    cs_zone,
                    smd,
                    client.zone,
                    &template_by_type,
                    package,
                    &mut report.warnings,
                )
            })
            .unwrap_or_default();
        let mut objects = smd
            .map(|smd| convert_objects(cs_zone, smd, client.zone, &binds, &mut report.warnings))
            .unwrap_or_default();
        objects.retain(|object| !switches.iter().any(|switch| switch.object == object.event_id));

        // Warps from .smd warp list (MAP-144).
        let mut used_warp_ids = BTreeSet::new();
        let mut warps = match smd {
            Some(smd) => convert_warp_list(
                cs_zone,
                smd,
                client.zone,
                |dest| zones.resolve_destination(dest, frontier_zone),
                &mut used_warp_ids,
                &mut strings,
                &mut report,
            )?,
            None => Vec::new(),
        };
        // 52 `[[warp]]` (Q-2288): each written warp's stored texts, from the first record of its ID.
        for doc in &warps {
            if let Some(warp) = smd.and_then(|smd| {
                smd.warps
                    .iter()
                    .find(|warp| u32::try_from(warp.id).ok() == Some(doc.id))
            }) {
                warp_texts.extend(super::warp_texts::PendingWarp::of(
                    cs_zone,
                    doc.id,
                    (doc.name.as_deref().unwrap_or_default(), &warp.name_bytes),
                    (
                        doc.notice.as_deref().unwrap_or_default(),
                        &warp.announcement_bytes,
                    ),
                    warp.price,
                ));
            }
        }

        // Tile-event warps from EVENT (MAP-144).
        let mut active_events = BTreeSet::new();
        if let (Some(smd), Some(zone_events)) = (smd, events_by_zone.get(&zone_row.stock_zone)) {
            convert_tile_events(
                cs_zone,
                zone_row.stock_zone,
                smd,
                zone_events,
                |dest| zones.resolve_destination(dest, frontier_zone),
                &grounds,
                &mut used_warp_ids,
                &mut warps,
                &mut active_events,
                &mut report,
            )?;
        }
        active_events_by_zone.insert(cs_zone, active_events);

        // Weather (MAP-144): preset 1, weight 1.
        report.default_weather_zones.push(cs_zone);
        let weather = Some(WeatherDoc {
            interval: [3600.0, 3600.0],
            presets: vec![WeatherPresetDoc {
                id: 1,
                weight: 1.0,
                intensity: [0.0, 0.0],
            }],
        });

        let mut spawns = spawns_by_zone.remove(&cs_zone).unwrap_or_default();
        report.spawns_emitted += spawns.len();
        report.id_index_spawns += spawns.iter().filter(|spawn| spawn.id_index.is_some()).count();
        // MAP-553 (Q-1610): object NPCs follow the `K_NPCPOS` spawns, in record order; those of kinds 1–3 take the
        // serials of their records (MAP-255, Q-2015).
        let object_npcs = smd
            .map(|smd| {
                object_npc_spawns(
                    cs_zone,
                    smd,
                    client.zone,
                    ground,
                    &npc_looks,
                    kept_templates,
                    object_serials
                        .get(&zone_row.line)
                        .copied()
                        .filter(|_| id_index_declared),
                    &mut report.warnings,
                )
            })
            .unwrap_or_default();
        object_npc_templates.extend(object_npcs.iter().map(|spawn| spawn.template));
        report.object_npc_spawns += object_npcs.len();
        report.id_index_object_npc_spawns += object_npcs
            .iter()
            .filter(|spawn| spawn.id_index.is_some())
            .count();
        spawns.extend(object_npcs);
        if zone_row.stock_zone == 101 {
            for spawn in &mut spawns {
                if let Some(&special @ 90..=100) = spawn.marks.get("special") {
                    spawn.war = Some(1);
                    spawn.objective = Some(u32::from(zone_row.stock_zone) * 100 + special as u32);
                    keeper_objectives
                        .entry(special)
                        .or_insert_with(|| super::war::keeper(zone_row.stock_zone, special));
                }
            }
        }

        let mut areas = smd
            .map(|smd| pvp_tile_areas(cs_zone, smd, client.zone, &mut report.warnings))
            .unwrap_or_default();
        // MAP-906: the castle zone's monument, base field and arrival rectangles, from its server map.
        if zone_row.stock_zone == super::siege::ZONE
            && let Some(smd) = smd
        {
            siege = super::siege::objects(
                cs_zone,
                smd,
                &template_by_type,
                &spawnable,
                &mut spawns,
                &mut areas,
                merge_event_tile_rects,
                &mut report.warnings,
            );
        }
        // MAP-903 (ZON-105): each spawn of a walkable look is its surface; the zone lists each surface its spawns name.
        let mut surfaces = Vec::new();
        for spawn in &mut spawns {
            if let Some(name) = walkable.surface_of.get(&spawn.template) {
                spawn.surface = Some(name.clone());
                if !surfaces.iter().any(|surface: &SurfaceDoc| &surface.name == name) {
                    surfaces.push(SurfaceDoc {
                        name: name.clone(),
                        triangles: walkable.triangles[name].clone(),
                    });
                }
            }
        }
        let doc = ZoneServerDoc {
            format: FORMAT_VERSION,
            events: zone_event_sets.get(&zone_row.stock_zone).cloned(),
            // SVD-145 (Q-2662): a taken map whose rows stand on built floors keeps all but its grid.
            walk_grid: walk_grid_ids
                .get(&zone_row.map_lower)
                .filter(|_| !grid_left_out.contains(&zone_row.stock_zone))
                .cloned(),
            start,
            weather,
            binds,
            warps,
            spawns,
            objects,
            switches,
            areas,
            surfaces,
        };
        let (asset, validated) = doc.into_validated_asset(cs_zone)?;
        assets_by_id.insert(asset.id.to_string(), asset);
        zone_servers.insert(cs_zone, validated);
    }

    report.id_index_waiting = !id_index_declared && report.spawns_emitted > 0;

    // MAP-313 & MAP-312 checks across all converted zones.
    check_respawn_fallbacks_and_arrival_tiles(
        export,
        &converted_zone_rows,
        &parsed_smds,
        &zone_servers,
        &active_events_by_zone,
        &mut report,
    );

    Ok(ZonesOutput {
        assets: assets_by_id.into_values().collect(),
        strings,
        warp_texts,
        zone_servers,
        frontier_zone,
        home_areas,
        keeper_objectives: keeper_objectives.into_values().collect(),
        double_point_tiles,
        object_npc_templates,
        talk_triggers,
        stage_heights,
        siege,
        island,
        contest_heights,
        global_events,
        report,
    })
}

/// MAP-255 (Q-2015), 51k §2.2.6: whether the stock monster program makes an NPC from a map object record, and so
/// gives it the next serial: a record of kind 1, 2 or 3 whose index is above 0, whether or not MAP-553 converts it.
fn is_stock_object_npc(object: &ko_formats::server_maps::smd::MapObject) -> bool {
    object.index > 0 && matches!(object.kind, 1..=3)
}

/// MAP-255 (Q-2015), 51k §2.2.6: the NPCs the stock monster program makes from a map's object records.
fn object_event_npcs(smd: &Smd) -> usize {
    smd.objects
        .iter()
        .filter(|object| is_stock_object_npc(object))
        .count()
}

/// MAP-255 (Q-2014, Q-2015): the stock monster program's serial for the first object NPC of each `ZONE_INFO` row, by
/// line, and the number of them all, [`ZonesReport::id_index_base`]. It walks every row in the table's stored order
/// (the export's row order, or the backup's scan order), whether the export reader or the conversion keeps it or
/// not, and counts its map's object NPCs ([`object_event_npcs`]); rows sharing a map count it once each. A row whose
/// map was not read counts nothing, and so does a row the reader could not read whole; both are reported. Every row
/// counts whatever its `ServerNo` (one server hosts every zone, 51k §1.5); rows of more than one are reported.
fn object_npc_serials(
    zone_info: &Table,
    taken: &BTreeMap<usize, &Path>,
    object_npc_counts: &BTreeMap<String, usize>,
    report: &mut ZonesReport,
) -> FormatResult<BTreeMap<usize, u32>> {
    let mut rows: Vec<&Row> = zone_info
        .rows
        .iter()
        .chain(&zone_info.dropped_rows)
        .chain(&zone_info.rejected_rows)
        .collect();
    rows.sort_by_key(|row| row.line);
    let mut server_numbers = BTreeSet::new();
    let mut next = 0usize;
    let mut serials = BTreeMap::new();
    for row in &rows {
        if let Some(Cell::Integer(server)) = zone_info.cell(row, "ServerNo") {
            server_numbers.insert(*server);
        }
        let map = match taken.get(&row.line) {
            Some(file) => file
                .file_name()
                .map(|name| map_file_name(&name.to_string_lossy())),
            None => match zone_info.cell(row, "strZoneName") {
                Some(Cell::Text(name)) => Some(map_file_name(name)),
                _ => None,
            },
        };
        match map.and_then(|map| object_npc_counts.get(&map)) {
            Some(&count) => {
                serials.insert(row.line, u32::try_from(next)?);
                next += count;
                report.id_index_zone_rows += 1;
            }
            None => report.id_index_unread_zone_maps += 1,
        }
    }
    report.id_index_unread_zone_maps += zone_info.input_rows.saturating_sub(rows.len());
    report.id_index_base = u32::try_from(next)?;
    if server_numbers.len() > 1 {
        let numbers: Vec<String> = server_numbers.iter().map(i32::to_string).collect();
        report.warnings.push(ZoneWarning {
            cs_zone: None,
            file: ko_formats::paths::slash(&zone_info.file),
            reason: format!(
                "MAP-255 (Q-2015): ZONE_INFO rows name more than one server ({}); the map objects of every row are counted",
                numbers.join(", ")
            ),
        });
    }
    Ok(serials)
}

/// MAP-255 (Q-2014): each `K_NPCPOS` row's `id_index`, by line: `base` plus the `NumNPC` of every row before it in
/// the table's stored order (the export's row order, or the backup's scan order), whether the export reader or the
/// conversion keeps it or not. Rows the reader could not read whole are counted in the report.
fn spawn_id_indexes(
    npcpos: &Table,
    base: u32,
    report: &mut ZonesReport,
) -> FormatResult<BTreeMap<usize, u32>> {
    let mut rows: Vec<&Row> = npcpos
        .rows
        .iter()
        .chain(&npcpos.dropped_rows)
        .chain(&npcpos.rejected_rows)
        .collect();
    rows.sort_by_key(|row| row.line);
    report.id_index_unread_rows = npcpos.input_rows.saturating_sub(rows.len());
    let mut next = u64::from(base);
    let mut indexes = BTreeMap::new();
    for row in rows {
        indexes.insert(row.line, u32::try_from(next)?);
        next += u64::try_from(int_cell(npcpos, row, "NumNPC")).unwrap_or(0);
    }
    Ok(indexes)
}

struct ZoneInfoRow {
    /// The row's line in its table: its place in the stored order (MAP-255, Q-2015).
    line: usize,
    stock_zone: u16,
    map_name: String,
    map_lower: String,
    /// SVD-145: the map file taken from the other source, relative to its folder.
    taken: Option<PathBuf>,
    init_x: i32,
    init_z: i32,
}

struct EventRow {
    line: usize,
    event_num: i32,
    dest_zone: i32,
    dest_x: i32,
    dest_z: i32,
}

fn read_bounded(path: &Path, limit: usize) -> Result<Vec<u8>, String> {
    let file = File::open(path).map_err(|err| err.to_string())?;
    let mut bytes = Vec::new();
    file.take(limit as u64 + 1)
        .read_to_end(&mut bytes)
        .map_err(|err| err.to_string())?;
    if bytes.len() > limit {
        return Err(format!("file exceeds maximum size of {limit} bytes"));
    }
    Ok(bytes)
}

fn collect_template_by_type(export: &ServerExport) -> BTreeMap<u32, u8> {
    let mut by_type = BTreeMap::new();
    if let Some(monsters) = export.tables.get("K_MONSTER") {
        for row in &monsters.rows {
            if let (Ok(sid), Ok(kind)) = (
                u32::try_from(int_cell(monsters, row, "sSid")),
                u8::try_from(int_cell(monsters, row, "byType")),
            ) {
                by_type.insert(sid, kind);
            }
        }
    }
    if let Some(npcs) = export.tables.get("K_NPC") {
        for row in &npcs.rows {
            if let (Ok(sid), Ok(kind)) = (
                u32::try_from(int_cell(npcs, row, "sSid")),
                u8::try_from(int_cell(npcs, row, "byType")),
            ) {
                by_type.insert(NPC_TEMPLATE_OFFSET + sid, kind);
            }
        }
    }
    by_type
}

/// MAP-560 (Q-2192, Q-2197): what `EVENT_TRIGGER` gives talk. Only the NPC types its rows name start talk from it;
/// every other type keeps its type's entry event (51r §2.2).
#[derive(Debug)]
pub struct TalkTriggers {
    /// The NPC types (`bNpcType`) the table's rows name.
    pub types: BTreeSet<i32>,
    /// Each NPC template of those types with a held trigger event: its entry event.
    pub entries: BTreeMap<u32, u32>,
}

/// MAP-560 (Q-2192): the entry event of each `K_NPCPOS` NPC placement from `EVENT_TRIGGER`: the row whose `bNpcType`
/// is the placement's template's NPC type and whose `sNpcID` is its `TrapNumber`, when the placement's zone's events
/// hold the row's `nTriggerNum`. A template takes the first such event in spawn order; each of its converted spawns
/// whose event differs (none: 0) gets its own `talk_arg`. Returns the types the table names and the templates' entry
/// events.
fn talk_triggers(
    triggers: &Table,
    npcpos: &Table,
    template_by_type: &BTreeMap<u32, u8>,
    zone_event_ids: &BTreeMap<u16, BTreeSet<u32>>,
    spawns_by_zone: &mut BTreeMap<u16, Vec<SpawnDoc>>,
    report: &mut ZonesReport,
) -> TalkTriggers {
    let mut rows: BTreeMap<(i32, i32), u32> = BTreeMap::new();
    for row in &triggers.rows {
        let key = (
            int_cell(triggers, row, "bNpcType"),
            int_cell(triggers, row, "sNpcID"),
        );
        if let Ok(event) = u32::try_from(int_cell(triggers, row, "nTriggerNum")) {
            rows.entry(key).or_insert(event);
        }
    }
    let types: BTreeSet<i32> = rows.keys().map(|&(kind, _)| kind).collect();
    // Each converted NPC placement of a type the table names, in `K_NPCPOS` order: its converted zone, its index
    // there, its template and its entry event.
    let mut placements = Vec::new();
    let converted: BTreeMap<usize, (u16, usize)> = spawns_by_zone
        .iter()
        .flat_map(|(&zone, spawns)| {
            spawns
                .iter()
                .enumerate()
                .filter_map(move |(index, spawn)| Some((spawn.line?, (zone, index))))
        })
        .collect();
    for row in &npcpos.rows {
        let Some(&(zone, index)) = converted.get(&row.line) else {
            continue;
        };
        let template = spawns_by_zone[&zone][index].template;
        let Some(kind) = template_by_type
            .get(&template)
            .map(|&kind| i32::from(kind))
            .filter(|kind| template >= NPC_TEMPLATE_OFFSET && types.contains(kind))
        else {
            continue;
        };
        let trap = int_cell(npcpos, row, "TrapNumber");
        let stock_zone = u16::try_from(int_cell(npcpos, row, "ZoneID")).unwrap_or_default();
        let event = rows.get(&(kind, trap)).copied();
        let held = event.filter(|event| {
            zone_event_ids
                .get(&stock_zone)
                .is_some_and(|ids| ids.contains(event))
        });
        if let Some(event) = event.filter(|_| held.is_none()) {
            report.warnings.push(ZoneWarning {
                cs_zone: Some(zone),
                file: format!("K_NPCPOS.csv line {}", row.line),
                reason: format!(
                    "MAP-560 (Q-2192): the placement's talk trigger event {event} is not in its zone's events; its \
                     talk runs nothing"
                ),
            });
        }
        placements.push((zone, index, template, held));
    }
    let mut entries = BTreeMap::new();
    for &(_, _, template, held) in &placements {
        if let Some(event) = held {
            entries.entry(template).or_insert(event);
        }
    }
    for (zone, index, template, held) in placements {
        if let Some(&entry) = entries.get(&template)
            && held != Some(entry)
        {
            spawns_by_zone.get_mut(&zone).expect("placed zone")[index].talk_arg = Some(held.unwrap_or(0));
            report.talk_trigger_spawns += 1;
        }
    }
    TalkTriggers { types, entries }
}

/// MAP-553, MAP-256 (Q-1610, Q-1611): each `K_NPC` `sSid` with its looks number (`sPid`).
fn collect_npc_looks(export: &ServerExport) -> BTreeMap<u32, i32> {
    export
        .tables
        .get("K_NPC")
        .map(|npcs| {
            npcs.rows
                .iter()
                .filter_map(|row| {
                    let sid = u32::try_from(int_cell(npcs, row, "sSid")).ok()?;
                    Some((sid, int_cell(npcs, row, "sPid")))
                })
                .collect()
        })
        .unwrap_or_default()
}

/// MAP-553 (Q-1623): an object NPC respawns after 10,000 s, the stock monster program's fixed regeneration time.
const OBJECT_NPC_RESPAWN_S: f32 = 10_000.0;

/// MAP-553 (Q-1610, Q-1623): each record of kind 1, 2, 3, 6, 8 or 9 whose index is a `K_NPC` `sSid` becomes one
/// `[[spawn]]` of template 100,000 + index at the record's point (y from the ground), count 1, `stand`, `respawn`
/// 10,000 s, `always` (placement default), heading π; a record with no paired event id e is reported and skipped.
/// MAP-256 (Q-1611, Q-1623): only these spawns link, to the placed object whose `event_id` = the template's `sPid`;
/// a template whose `sPid` is not e is reported and still links by `sPid`.
/// MAP-255 (Q-2015): with `first_serial`, the serial of the map's first stock object NPC in its `ZONE_INFO` row's
/// place ([`object_npc_serials`]), the spawn of a kind 1–3 record carries its record's serial as `id_index`; every
/// such record takes one, spawned or not. Kinds 6, 8 and 9 carry none.
#[allow(clippy::too_many_arguments)]
fn object_npc_spawns(
    cs_zone: u16,
    smd: &Smd,
    client_zone: &ZoneAsset,
    ground: &ZoneGround,
    npc_looks: &BTreeMap<u32, i32>,
    kept_templates: &BTreeSet<u32>,
    first_serial: Option<u32>,
    warnings: &mut Vec<ZoneWarning>,
) -> Vec<SpawnDoc> {
    let file = format!("zones/{cs_zone}.cszsrv");
    let mut warn = |reason: String| {
        warnings.push(ZoneWarning {
            cs_zone: Some(cs_zone),
            file: file.clone(),
            reason,
        })
    };
    let mut spawns = Vec::new();
    let mut next_serial = first_serial;
    for object in &smd.objects {
        let id_index = if is_stock_object_npc(object) {
            let serial = next_serial;
            next_serial = next_serial.map(|serial| serial + 1);
            serial
        } else {
            None
        };
        let Some(index) = u32::try_from(object.index).ok().filter(|&index| index != 0) else {
            continue;
        };
        if !matches!(object.kind, 1 | 2 | 3 | 6 | 8 | 9) {
            continue;
        }
        let Some(&looks) = npc_looks.get(&index) else {
            continue;
        };
        let template = NPC_TEMPLATE_OFFSET + index;
        if !kept_templates.contains(&template) {
            warn(format!(
                "MAP-553: object NPC template {template} (map object {index}) was not converted; spawn skipped"
            ));
            continue;
        }
        let Some(event_id) = placed_event_id(client_zone, object) else {
            warn(format!(
                "MAP-553: map object {index} (kind {}) has no placed object of its kind with that event id; object NPC skipped",
                object.kind
            ));
            continue;
        };
        // MAP-256 (Q-1623): the link follows `sPid`, when a placed object carries it as its event id.
        let zone_object = u32::try_from(looks)
            .ok()
            .filter(|&id| id != 0 && client_zone.objects.iter().any(|placed| placed.event_id == id));
        if i64::from(looks) != i64::from(event_id) {
            warn(match zone_object {
                Some(linked) => format!(
                    "MAP-256: object NPC template {template} has sPid {looks}, not its record's event id {event_id}; linked to {linked}"
                ),
                None => format!(
                    "MAP-256: object NPC template {template} has sPid {looks}, not its record's event id {event_id}; no placed object has event id {looks}, not linked"
                ),
            });
        }
        let (x, z) = (normalize_zero(object.x), normalize_zero(-object.z));
        let y = ground.ground_height(x, z).map_or_else(
            || {
                warn(format!(
                    "MAP-553: object NPC {template} at ({x}, {z}) is outside the terrain; height 0"
                ));
                0.0
            },
            normalize_zero,
        );
        spawns.push(SpawnDoc {
            template,
            id_index,
            position: Some([x, y, z]),
            count: 1,
            heading: HeadingDoc::Radians(std::f32::consts::PI),
            respawn: Some(OBJECT_NPC_RESPAWN_S),
            movement: "stand",
            path: Vec::new(),
            respawn_mode: "always",
            placement: None,
            confine: None,
            zone_object,
            room: 0,
            area: None,
            marks: BTreeMap::new(),
            war: None,
            objective: None,
            talk_arg: None,
            surface: None,
            places: Vec::new(),
            line: None,
        });
    }
    spawns
}

fn convert_binds(
    cs_zone: u16,
    smd: &Smd,
    client_zone: &ZoneAsset,
    warnings: &mut Vec<ZoneWarning>,
) -> Vec<BindDoc> {
    let mut binds = Vec::new();
    let mut used_ids = BTreeSet::new();
    let file = format!("zones/{cs_zone}.cszsrv");

    for obj in &smd.objects {
        if obj.index <= 0 || obj.index == 5001 || !matches!(obj.kind, 0 | 7) {
            continue;
        }
        // MAP-553 (Q-1574): a kind-7 bind exists only through its object, paired by event id.
        if obj.kind == 7 && placed_event_id(client_zone, obj).is_none() {
            continue;
        }
        let Ok(nation) = u8::try_from(obj.nation) else {
            warnings.push(ZoneWarning {
                cs_zone: Some(cs_zone),
                file: file.clone(),
                reason: format!(
                    "bind object {} has invalid nation {}; skipped",
                    obj.index, obj.nation
                ),
            });
            continue;
        };
        let id = obj.index as u16;
        let position = [
            normalize_zero(obj.x),
            normalize_zero(obj.y),
            normalize_zero(-obj.z),
        ];
        // MAP-144 (Q-1614): nations 0 and 3 (the dungeon binds, which the stock server lets anyone use) make one
        // bind per nation 1 and 2.
        let nations: &[u8] = if matches!(nation, 0 | 3) {
            &[1, 2]
        } else {
            &[nation]
        };
        for &bind_nation in nations {
            if !used_ids.insert((id, bind_nation)) {
                warnings.push(ZoneWarning {
                    cs_zone: Some(cs_zone),
                    file: file.clone(),
                    reason: format!("duplicate bind ID {id} for nation {bind_nation}; skipped"),
                });
                continue;
            }
            binds.push(BindDoc {
                id,
                nation: bind_nation,
                position,
                heading: 0.0,
                radius: BIND_RADIUS_M,
            });
        }
    }
    binds
}

/// KOP-349 and KOP-351: the event zones whose arrivals, without a server map, are their `START_POSITION` row.
const ROOM_EVENT_ZONES: [u16; 2] = [84, 87];

/// KOP-349: the radius of an arrival taken from a `START_POSITION` row.
const START_BIND_RADIUS_M: f32 = 5.0;

/// KOP-349 and KOP-351: the binds of an event zone without a server map: one per nation at that nation's point of
/// the zone's `START_POSITION` row, mirrored as spawns are, at the ground's height, numbered as its respawn rows (zone
/// × 100 + nation). None without a row.
fn start_position_binds(export: &ServerExport, stock_zone: u16, ground: &ZoneGround) -> Vec<BindDoc> {
    let Some(table) = export.tables.get("START_POSITION") else {
        return Vec::new();
    };
    let Some(row) = table.rows.iter().find(|row| {
        matches!(table.cell(row, "ZoneID"), Some(Cell::Integer(zone)) if *zone == i32::from(stock_zone))
    }) else {
        return Vec::new();
    };
    [(1_u8, "sKarusX", "sKarusZ"), (2, "sElmoradX", "sElmoradZ")]
        .into_iter()
        .filter_map(|(nation, x, z)| {
            let (Some(Cell::Integer(x)), Some(Cell::Integer(z))) = (table.cell(row, x), table.cell(row, z))
            else {
                return None;
            };
            let (x, z) = (normalize_zero(*x as f32), normalize_zero(-(*z as f32)));
            let y = normalize_zero(ground.ground_height(x, z).unwrap_or(0.0));
            Some(BindDoc {
                id: stock_zone * 100 + u16::from(nation),
                nation,
                position: [x, y, z],
                heading: 0.0,
                radius: START_BIND_RADIUS_M,
            })
        })
        .collect()
}

fn convert_warp_list(
    cs_zone: u16,
    smd: &Smd,
    client_zone: &ZoneAsset,
    resolve_destination: impl Fn(u16) -> Option<u16>,
    used_warp_ids: &mut BTreeSet<u32>,
    strings: &mut BTreeMap<String, String>,
    report: &mut ZonesReport,
) -> FormatResult<Vec<WarpDoc>> {
    let file = format!("zones/{cs_zone}.cszsrv");
    let mut warps = Vec::new();
    let mut seen_stock_ids = BTreeSet::new();
    let mut group_match_cache: BTreeMap<i16, Option<u32>> = BTreeMap::new();
    let mut dropped_by_group: BTreeMap<i16, usize> = BTreeMap::new();

    for warp in &smd.warps {
        if !seen_stock_ids.insert(warp.id) {
            report.warnings.push(ZoneWarning {
                cs_zone: Some(cs_zone),
                file: file.clone(),
                reason: format!("duplicate warp ID {}; first record kept", warp.id),
            });
            continue;
        }
        let Ok(warp_id) = u32::try_from(warp.id) else {
            report.warnings.push(ZoneWarning {
                cs_zone: Some(cs_zone),
                file: file.clone(),
                reason: format!("negative warp ID {}; skipped", warp.id),
            });
            continue;
        };
        let group = warp.group();
        let event_id = *group_match_cache
            .entry(group)
            .or_insert_with(|| match_warp_group_object(smd, client_zone, group));
        let Some(event_id) = event_id else {
            *dropped_by_group.entry(group).or_default() += 1;
            continue;
        };
        let dest_stock = u16::try_from(warp.destination_zone).ok();
        let Some(to_zone) = dest_stock.and_then(&resolve_destination) else {
            report.warnings.push(ZoneWarning {
                cs_zone: Some(cs_zone),
                file: file.clone(),
                reason: format!(
                    "warp {} destination zone {} was not converted; warp skipped",
                    warp.id, warp.destination_zone
                ),
            });
            continue;
        };
        if warp.radius < 0.0 {
            report.warnings.push(ZoneWarning {
                cs_zone: Some(cs_zone),
                file: file.clone(),
                reason: format!("warp {} has negative spread {}; skipped", warp.id, warp.radius),
            });
            continue;
        }
        let name = format!("ko.warp.{cs_zone}.{warp_id}.name");
        let notice = format!("ko.warp.{cs_zone}.{warp_id}.notice");
        for (id, text) in [(&name, &warp.name), (&notice, &warp.announcement)] {
            let _: StringId = id.parse()?;
            strings.insert(id.clone(), escape_braces(text));
        }
        used_warp_ids.insert(warp_id);
        warps.push(WarpDoc {
            id: warp_id,
            group: u32::try_from(group).unwrap_or(0),
            name: Some(name),
            notice: Some(notice),
            price: warp.price,
            to_zone,
            to_position: [
                normalize_zero(warp.x),
                normalize_zero(warp.y),
                normalize_zero(-warp.z),
            ],
            spread: normalize_zero(warp.radius),
            trigger: Some(WarpTriggerDoc::Object { object: event_id }),
        });
    }

    for (group, warps_dropped) in dropped_by_group {
        report.dropped_warp_groups.push(DroppedWarpGroup {
            cs_zone,
            group,
            warps_dropped,
        });
    }
    Ok(warps)
}

/// MAP-144 (Q-1574): the trigger of a warp group: the lowest index of the zone's kind-5 map objects whose controlled
/// number is the group, among those a placed object carries (MAP-553's id match).
fn match_warp_group_object(smd: &Smd, client_zone: &ZoneAsset, group: i16) -> Option<u32> {
    smd.objects
        .iter()
        .filter(|map_obj| map_obj.kind == 5 && map_obj.controlled_number == group)
        .filter_map(|map_obj| placed_event_id(client_zone, map_obj))
        .min()
}

/// MAP-144, MAP-553 (Q-1574): a map object's event id is its index, kept when the zone has a placed object of the
/// same event kind whose `event_id` equals it. The stock client sends the clicked shape's event id and the stock
/// server finds the record by that index; positions are not compared (the town's records lie up to 4.3 m off).
pub(super) fn placed_event_id(
    client_zone: &ZoneAsset,
    object: &ko_formats::server_maps::smd::MapObject,
) -> Option<u32> {
    let id = u32::try_from(object.index).ok().filter(|&id| id != 0)?;
    client_zone
        .objects
        .iter()
        .any(|placed| placed.event_id == id && i16::try_from(placed.event_kind).ok() == Some(object.kind))
        .then_some(id)
}

fn convert_objects(
    cs_zone: u16,
    smd: &Smd,
    client_zone: &ZoneAsset,
    binds: &[BindDoc],
    warnings: &mut Vec<ZoneWarning>,
) -> Vec<ObjectDoc> {
    let mut objects = BTreeMap::new();
    for object in &smd.objects {
        // MAP-553 (Q-1610): object 5001 makes no `[[object]]`: its object NPC (template 105001, type 24) answers
        // `Interact` with the `ko_anvil` menu.
        if object.index <= 0 || object.index == 5001 || !matches!(object.kind, 0 | 5 | 7) {
            continue;
        }
        let Ok(nation) = u8::try_from(object.nation) else {
            continue;
        };
        let id = object.index as u16;
        let bind = matches!(object.kind, 0 | 7).then_some(id);
        let Some(event_id) = placed_event_id(client_zone, object) else {
            warnings.push(ZoneWarning {
                cs_zone: Some(cs_zone),
                file: format!("zones/{cs_zone}.cszsrv"),
                reason: format!(
                    "MAP-553: map object {} (kind {}) has no placed object of its kind with that event id; service skipped",
                    object.index, object.kind
                ),
            });
            continue;
        };
        if bind.is_some() && !binds.iter().any(|bind| bind.id == id) {
            continue;
        }
        match objects.entry(event_id) {
            std::collections::btree_map::Entry::Vacant(entry) => {
                entry.insert(ObjectDoc {
                    event_id,
                    position: [object.x, object.y, -object.z].map(normalize_zero),
                    service: if bind.is_some() { "bind" } else { "warp" },
                    // MAP-553 (Q-1574): a gate carries its record's nation; the stock server refuses another
                    // nation's gate (NQS-101). A bind of nation 3 is anyone's: 0 (Q-1614).
                    nation: if bind.is_some() && nation == 3 { 0 } else { nation },
                    bind,
                });
            }
            std::collections::btree_map::Entry::Occupied(_) => warnings.push(ZoneWarning {
                cs_zone: Some(cs_zone),
                file: format!("zones/{cs_zone}.cszsrv"),
                reason: format!(
                    "map object {} also matches event {event_id}; first service kept",
                    object.index
                ),
            }),
        }
    }
    objects.into_values().collect()
}

/// MAP-144 PvP tile values (51k §4.5; Q-1604).
const PVP_TILE_VALUES: [i16; 8] = [30, 31, 32, 34, 1002, 1011, 1012, 2002];

/// MAP-144 (ZON-101, WLD-110; Q-1604): the tiles of each PvP tile value v, merged into rectangles as for tile events,
/// become `[[area]]` entries with code 9000 + (v mod 1000) + 100 × (v div 1000). A code that an `AREA` row of the
/// zone's client asset also uses is reported.
fn pvp_tile_areas(
    cs_zone: u16,
    smd: &Smd,
    client_zone: &ZoneAsset,
    warnings: &mut Vec<ZoneWarning>,
) -> Vec<AreaDoc> {
    let mut areas = Vec::new();
    for value in PVP_TILE_VALUES {
        let code = (9000 + value % 1000 + 100 * (value / 1000)) as u16;
        let rects = merge_event_tile_rects(smd, value);
        if !rects.is_empty() && client_zone.areas.iter().any(|area| area.code == code) {
            warnings.push(ZoneWarning {
                cs_zone: Some(cs_zone),
                file: format!("zones/{cs_zone}.cszsrv"),
                reason: format!("MAP-144: PvP tile area code {code} is also a client AREA code"),
            });
        }
        areas.extend(rects.into_iter().map(|rect| AreaDoc { code, rect }));
    }
    areas
}

#[allow(clippy::too_many_arguments)]
fn convert_tile_events(
    cs_zone: u16,
    stock_zone: u16,
    smd: &Smd,
    zone_events: &[EventRow],
    resolve_destination: impl Fn(u16) -> Option<u16>,
    grounds: &BTreeMap<u16, ZoneGround>,
    used_warp_ids: &mut BTreeSet<u32>,
    warps: &mut Vec<WarpDoc>,
    active_events: &mut BTreeSet<i16>,
    report: &mut ZonesReport,
) -> FormatResult<()> {
    let file = format!("zones/{cs_zone}.cszsrv");
    for ev in zone_events {
        let Ok(event_i16) = i16::try_from(ev.event_num) else {
            report.skipped_events.push(SkippedEvent {
                line: ev.line,
                stock_zone: i32::from(stock_zone),
                event_num: ev.event_num,
                reason: "event number out of i16 tile range".into(),
            });
            continue;
        };
        if event_i16 < 2 {
            report.skipped_events.push(SkippedEvent {
                line: ev.line,
                stock_zone: i32::from(stock_zone),
                event_num: ev.event_num,
                reason: "event number must be at least 2".into(),
            });
            continue;
        }
        let dest_stock = u16::try_from(ev.dest_zone).ok();
        let Some(to_zone) = dest_stock.and_then(&resolve_destination) else {
            report.skipped_events.push(SkippedEvent {
                line: ev.line,
                stock_zone: i32::from(stock_zone),
                event_num: ev.event_num,
                reason: format!("destination zone {} was not converted", ev.dest_zone),
            });
            continue;
        };
        let rects = merge_event_tile_rects(smd, event_i16);
        if rects.is_empty() {
            report.skipped_events.push(SkippedEvent {
                line: ev.line,
                stock_zone: i32::from(stock_zone),
                event_num: ev.event_num,
                reason: "no tiles in .smd hold this event number".into(),
            });
            continue;
        }
        active_events.insert(event_i16);

        let dest_x = normalize_zero(ev.dest_x as f32);
        let dest_z = normalize_zero(-(ev.dest_z as f32));
        let dest_y = match grounds
            .get(&to_zone)
            .and_then(|ground| ground.ground_height(dest_x, dest_z))
        {
            Some(y) => normalize_zero(y),
            None => {
                report.warnings.push(ZoneWarning {
                    cs_zone: Some(cs_zone),
                    file: file.clone(),
                    reason: format!(
                        "event {} destination ({dest_x}, {dest_z}) in zone {to_zone} outside client terrain/zone; height defaulted to 0",
                        ev.event_num
                    ),
                });
                0.0
            }
        };

        let chunks: Vec<&[[f32; 4]]> = rects.chunks(MAX_RECTS_PER_WARP).collect();
        let warp_ids = allocate_tile_warp_ids(ev.event_num as u32, chunks.len(), used_warp_ids)?;
        for (warp_id, chunk) in warp_ids.into_iter().zip(chunks) {
            warps.push(WarpDoc {
                id: warp_id,
                group: 0,
                name: None,
                notice: None,
                price: 0,
                to_zone,
                to_position: [dest_x, dest_y, dest_z],
                spread: 0.0,
                trigger: Some(WarpTriggerDoc::Rects {
                    rects: chunk.to_vec(),
                }),
            });
        }
    }
    Ok(())
}

#[allow(clippy::too_many_arguments)]
fn convert_spawns(
    npcpos: &Table,
    stock_to_converted_cs: &BTreeMap<u16, u16>,
    failed_smd_zones: &BTreeSet<u16>,
    unmapped_zones: &BTreeSet<u16>,
    substituted: &BTreeMap<u16, Substituted<'_>>,
    kept_templates: &BTreeSet<u32>,
    still_templates: &BTreeSet<u32>,
    template_by_type: &BTreeMap<u32, u8>,
    id_indexes: Option<&BTreeMap<usize, u32>>,
    grounds: &BTreeMap<u16, ZoneGround>,
    report: &mut ZonesReport,
) -> BTreeMap<u16, Vec<SpawnDoc>> {
    report.spawns_input_rows = npcpos.input_rows;
    report.spawns_dropped_by_export = npcpos.input_rows.saturating_sub(npcpos.rows.len());

    let mut spawns_by_zone: BTreeMap<u16, Vec<SpawnDoc>> = BTreeMap::new();
    // SVD-147: each point in a wall, by zone and position, with its first `K_NPCPOS` line and its number of rows.
    let mut in_walls: BTreeMap<(u16, u32, u32), (usize, usize)> = BTreeMap::new();

    for row in &npcpos.rows {
        let stock_zone_i32 = int_cell(npcpos, row, "ZoneID");
        let npc_id_i32 = int_cell(npcpos, row, "NpcID");
        let act_type = int_cell(npcpos, row, "ActType");
        let regen_type = int_cell(npcpos, row, "RegenType");
        let dungeon_family = int_cell(npcpos, row, "DungeonFamily");
        let room_cell = int_cell(npcpos, row, "Room");
        let special_type = int_cell(npcpos, row, "SpecialType");
        let trap_number = int_cell(npcpos, row, "TrapNumber");
        let mut left_x = int_cell(npcpos, row, "LeftX");
        let mut top_z = int_cell(npcpos, row, "TopZ");
        let mut right_x = int_cell(npcpos, row, "RightX");
        let mut bottom_z = int_cell(npcpos, row, "BottomZ");
        let limit_min_z = int_cell(npcpos, row, "LimitMinZ");
        let limit_min_x = int_cell(npcpos, row, "LimitMinX");
        let limit_max_x = int_cell(npcpos, row, "LimitMaxX");
        let limit_max_z = int_cell(npcpos, row, "LimitMaxZ");
        let num_npc = int_cell(npcpos, row, "NumNPC");
        let reg_time = int_cell(npcpos, row, "RegTime");
        let by_direction = int_cell(npcpos, row, "byDirection");
        let dot_cnt = int_cell(npcpos, row, "DotCnt");
        let path_str = text_cell(npcpos, row, "path");

        let mut skip = |reason: String| {
            report.skipped_spawns.push(SkippedSpawn {
                line: row.line,
                stock_zone: stock_zone_i32,
                npc_id: npc_id_i32,
                reason,
            });
        };

        // SVD-112 (Q-1836, Q-2652): the export reader keeps ActType 4 and 104, for which the stock server has no
        // movement: those spawns stand.
        if !matches!(act_type, 0..=4 | 100..=104) {
            skip(format!("unknown ActType {act_type}"));
            continue;
        }
        let respawn_mode = match regen_type {
            0 => "always",
            1 => "once",
            2 => "never",
            _ => {
                skip(format!("invalid RegenType {regen_type}"));
                continue;
            }
        };
        let Some(count) = u16::try_from(num_npc).ok().filter(|c| (1..=1_000).contains(c)) else {
            skip(format!("invalid NumNPC {num_npc}"));
            continue;
        };
        if !(0..=86_400).contains(&reg_time) {
            skip(format!("invalid RegTime {reg_time}"));
            continue;
        }
        let Some(stock_npc_id) = u32::try_from(npc_id_i32).ok().filter(|&id| id >= 1) else {
            skip(format!("invalid NpcID {npc_id_i32}"));
            continue;
        };
        let is_npc = act_type >= 100;
        let template = if is_npc {
            NPC_TEMPLATE_OFFSET + stock_npc_id
        } else {
            stock_npc_id
        };
        if !kept_templates.contains(&template) {
            skip(format!("template {template} is absent from kept templates"));
            continue;
        }
        let Ok(stock_zone) = u16::try_from(stock_zone_i32) else {
            skip(format!("invalid ZoneID {stock_zone_i32}"));
            continue;
        };
        if failed_smd_zones.contains(&stock_zone) {
            skip(format!("zone {stock_zone} .smd map failed to parse"));
            continue;
        }
        let Some(&cs_zone) = stock_to_converted_cs.get(&stock_zone) else {
            skip(format!("zone {stock_zone} client row was not converted"));
            continue;
        };

        // MAP-900 (Q-2652): the event room, unchanged; above 250 the row is skipped.
        let Some(room) = u16::try_from(room_cell).ok().filter(|&room| room <= 250) else {
            skip(format!("MAP-900: Room {room_cell} is above 250"));
            continue;
        };

        let move_code = act_type % 100;
        // SVD-112 (Q-2652): a move type of 2 or 3 without a valid path stands; the reader warned of it.
        let path = if matches!(move_code, 2 | 3) {
            match parse_spawn_path(dot_cnt, path_str) {
                Ok(points) => points,
                Err(reason) => {
                    // The reader warned of a path that is not 8 × DotCnt digits; a count past 64 is told here.
                    if reason.contains("DotCnt in 1..=64") {
                        report.warnings.push(ZoneWarning {
                            cs_zone: Some(cs_zone),
                            file: format!("zones/{cs_zone}.cszsrv"),
                            reason: format!(
                                "SVD-112 (Q-2652): K_NPCPOS line {}: {reason}; the spawn is placed as stationary",
                                row.line
                            ),
                        });
                    }
                    Vec::new()
                }
            }
        } else {
            Vec::new()
        };
        let movement = match move_code {
            2 | 3 if path.is_empty() => "stand",
            0 | 4 => "stand",
            1 => "wander",
            2 => "path_loop",
            3 => "path_once",
            _ => unreachable!("checked above"),
        };

        // SVD-145 (Q-1995, Q-2662): a spawn placed for another version's map may fall off the substituted map's walk
        // grid. One on a built floor stays where it is; one off both moves to the nearest walkable tile or built floor
        // within 12 m of its area's centre, or is dropped without one. A zone whose grid is left out keeps every row.
        if let Some(taken) = substituted.get(&stock_zone).filter(|taken| taken.grid) {
            let area = [left_x, top_z, right_x, bottom_z];
            if fit::classify(taken.smd, &taken.floors, area) == fit::Fit::Off {
                let Some((dx, dz)) = fit::shift(taken.smd, &taken.floors, area) else {
                    skip(format!(
                        "zone {stock_zone}'s map {}, taken from the other server source (SVD-145), has no walkable tile \
                         or built floor within {} m of the spawn's area",
                        taken.file,
                        fit::MOVE_RADIUS_M
                    ));
                    continue;
                };
                (left_x, right_x, top_z, bottom_z) = (left_x + dx, right_x + dx, top_z + dz, bottom_z + dz);
                report.moved_spawns.push(MovedSpawn {
                    line: row.line,
                    stock_zone,
                    from: area,
                    to: [left_x, top_z, right_x, bottom_z],
                });
            }
        }

        // MAP-255: rect = [LeftX, -TopZ, RightX, -BottomZ], unordered, first corner = (LeftX, -TopZ).
        let x1 = normalize_zero(left_x as f32);
        let z1 = normalize_zero(-(top_z as f32));
        let x2 = normalize_zero(right_x as f32);
        let z2 = normalize_zero(-(bottom_z as f32));
        let area_rect = [x1, z1, x2, z2];
        // MAP-255 (Q-2139): a spawn whose area lies wholly or partly outside the converted terrain (TER-033), as when
        // one era's server data meets an older client's zone, is left out; the rest of the zone converts.
        if grounds
            .get(&cs_zone)
            .is_some_and(|ground| !ground.area_inside(area_rect))
        {
            skip(format!(
                "MAP-255 (Q-2139): zone {cs_zone}'s spawn area {area_rect:?} is not wholly inside the converted \
                 terrain (TER-033)"
            ));
            continue;
        }
        // MAP-255 (Q-2139), read for the path too: a spawn whose walk path leaves the converted terrain is left out the
        // same way, as cs-pack refuses the point (TER-033).
        if let Some(ground) = grounds.get(&cs_zone)
            && let Some(point) = path.iter().find(|&&[x, z]| !ground.area_inside([x, z, x, z]))
        {
            skip(format!(
                "MAP-255 (Q-2139): zone {cs_zone}'s spawn path point {point:?} is not inside the converted terrain \
                 (TER-033)"
            ));
            continue;
        }
        // SVD-147 (Q-2648): in a zone without a server map, a spawn whose area's centre stands in a wall of the
        // converted collision (ZON-050) is reported once per point, and kept.
        if unmapped_zones.contains(&stock_zone)
            && let Some(ground) = grounds.get(&cs_zone)
        {
            let (x, z) = (normalize_zero((x1 + x2) / 2.0), normalize_zero((z1 + z2) / 2.0));
            if ground.in_wall(x, z) {
                let (_, rows) = in_walls
                    .entry((cs_zone, x.to_bits(), z.to_bits()))
                    .or_insert((row.line, 0));
                *rows += 1;
            }
        }

        // MAP-255: placement = random for byType == 0, first for all others (51k §3.9).
        let placement = if template_by_type.get(&template) == Some(&0) {
            "random"
        } else {
            "first"
        };

        // MAP-255: confine when DungeonFamily != 0, omitted if it holds no corner of area (SVD-011). DungeonFamily
        // gives `confine` only (Q-2652).
        let confine = if dungeon_family != 0 {
            let min_x = normalize_zero(limit_min_x.min(limit_max_x) as f32);
            let max_x = normalize_zero(limit_min_x.max(limit_max_x) as f32);
            let min_z = normalize_zero(-(limit_min_z.max(limit_max_z) as f32));
            let max_z = normalize_zero(-(limit_min_z.min(limit_max_z) as f32));
            let rect = [min_x, min_z, max_x, max_z];
            let corners = [[x1, z1], [x1, z2], [x2, z1], [x2, z2]];
            let contains_corner = corners
                .into_iter()
                .any(|[cx, cz]| (min_x..=max_x).contains(&cx) && (min_z..=max_z).contains(&cz));
            if contains_corner {
                Some(rect)
            } else {
                report.omitted_confines.push(OmittedConfine {
                    cs_zone,
                    line: row.line,
                    template,
                    confine: rect,
                    area: area_rect,
                });
                None
            }
        } else {
            None
        };

        // MAP-255: marks = { special, trap } when non-zero.
        let mut marks = BTreeMap::new();
        if special_type != 0 {
            marks.insert("special", special_type);
        }
        if trap_number != 0 {
            marks.insert("trap", trap_number);
            // KOP-351 (Q-2655): in the zone whose bridges come by stages, the number is also the stage that makes the
            // row appear (ROM-024).
            if stock_zone == super::room_events::STAGE_ZONE {
                marks.insert("stage", trap_number);
            }
        }

        spawns_by_zone.entry(cs_zone).or_default().push(SpawnDoc {
            template,
            id_index: id_indexes.and_then(|indexes| indexes.get(&row.line).copied()),
            position: None,
            count,
            heading: spawn_heading(by_direction, still_templates.contains(&template)),
            // KOP-346: the monument of event room 1 stands again a minute after its fall.
            respawn: Some(if (stock_zone, template) == (MONUMENT.0, MONUMENT.1) {
                MONUMENT.2
            } else {
                reg_time as f32
            }),
            movement,
            path,
            respawn_mode,
            placement: Some(placement),
            confine,
            // MAP-256 (Q-1611): `K_NPCPOS` spawns never link; only MAP-553's object NPCs do.
            zone_object: None,
            room,
            area: Some(SpawnAreaDoc { rect: area_rect }),
            marks,
            war: None,
            objective: None,
            talk_arg: None,
            surface: None,
            places: Vec::new(),
            line: Some(row.line),
        });
    }
    for ((cs_zone, x, z), (first, rows)) in in_walls {
        let (x, z) = (f32::from_bits(x), f32::from_bits(z));
        report.warnings.push(ZoneWarning {
            cs_zone: Some(cs_zone),
            file: format!("zones/{cs_zone}.cszsrv"),
            reason: format!(
                "SVD-147 (Q-2648): {rows} spawn(s) from K_NPCPOS line {first} on have their area's centre ({x}, {z}) \
                 in a wall of the converted collision (ZON-050); kept"
            ),
        });
    }

    if super::lua_write::npc_move_declared() {
        gather_places(&mut spawns_by_zone, report);
    }
    spawns_by_zone
}

/// MAP-912 (Q-2708, low confidence): a zone's rows of one NPC with `SpecialType` 7 and two or more `TrapNumber`s
/// become one spawn with `places` in `TrapNumber` order (the first row of each number), `count` 1, and the rest of
/// the first's row, its `respawn` included. More than 16 numbers stay as they are, warned.
fn gather_places(spawns_by_zone: &mut BTreeMap<u16, Vec<SpawnDoc>>, report: &mut ZonesReport) {
    for (&cs_zone, spawns) in spawns_by_zone.iter_mut() {
        let mut groups: BTreeMap<u32, BTreeMap<i32, usize>> = BTreeMap::new();
        for (index, spawn) in spawns.iter().enumerate() {
            if spawn.marks.get("special") == Some(&7)
                && let Some(&trap) = spawn.marks.get("trap")
            {
                groups
                    .entry(spawn.template)
                    .or_default()
                    .entry(trap)
                    .or_insert(index);
            }
        }
        let mut gone = BTreeSet::new();
        for (template, by_trap) in groups {
            if by_trap.len() < 2 {
                continue;
            }
            if by_trap.len() > 16 {
                report.warnings.push(ZoneWarning {
                    cs_zone: Some(cs_zone),
                    file: format!("zones/{cs_zone}.cszsrv"),
                    reason: format!(
                        "MAP-912: NPC template {template} has {} places, more than 16; its rows stay apart",
                        by_trap.len()
                    ),
                });
                continue;
            }
            let indexes: Vec<usize> = by_trap.into_values().collect();
            let places = indexes
                .iter()
                .map(|&index| {
                    let spawn = &spawns[index];
                    SpawnPlaceDoc {
                        position: spawn.position,
                        area: spawn.area.clone(),
                        heading: spawn.heading,
                    }
                })
                .collect();
            let first = &mut spawns[indexes[0]];
            first.places = places;
            first.position = None;
            first.area = None;
            first.count = 1;
            gone.extend(
                spawns
                    .iter()
                    .enumerate()
                    .filter(|(index, spawn)| {
                        *index != indexes[0]
                            && spawn.template == template
                            && spawn.marks.get("special") == Some(&7)
                            && spawn.marks.contains_key("trap")
                    })
                    .map(|(index, _)| index),
            );
            report.spawns_with_places += 1;
        }
        let mut index = 0;
        spawns.retain(|_| {
            index += 1;
            !gone.contains(&(index - 1))
        });
    }
}

/// SVD-145 (Q-1995): whether a spawn area, its stock corners `[LeftX, TopZ, RightX, BottomZ]` in any order, holds a
/// walkable tile of `smd`'s walk grid: the stock tile of a point is (int(x / unit), int(z / unit)) and walkable when
/// non-zero (MAP-257), and a point outside the grid is blocked (SVD-021).
fn area_on_walk_grid(smd: &Smd, [x1, z1, x2, z2]: [i32; 4]) -> bool {
    let n = smd.grid_size;
    let tiles = |a: i32, b: i32| {
        let low = (a.min(b) as f32 / smd.grid_unit).floor().max(0.0);
        let high = (a.max(b) as f32 / smd.grid_unit).floor().min(n as f32 - 1.0);
        (low <= high).then_some(low as usize..=high as usize)
    };
    let (Some(xs), Some(zs)) = (tiles(x1, x2), tiles(z1, z2)) else {
        return false;
    };
    xs.into_iter()
        .any(|tx| zs.clone().any(|tz| smd.tiles[tx * n + tz] != 0))
}

/// MAP-255 (Q-1574, 51k §1.4): a non-zero `byDirection` gives MAP-203's heading of θ = 2 × `byDirection` degrees;
/// otherwise a template whose looks don't turn (`still`) stands at stock yaw 0 (π), since it ignores the client's
/// random facing; otherwise `"random"`.
pub(crate) fn spawn_heading(by_direction: i32, still: bool) -> HeadingDoc {
    if by_direction != 0 {
        // MAP-203 (Q-1040): π − θ, since converted models face +Z.
        let theta = 2.0 * f64::from(by_direction);
        HeadingDoc::Radians((180.0 - theta).rem_euclid(360.0).to_radians() as f32)
    } else if still {
        HeadingDoc::Radians(std::f32::consts::PI)
    } else {
        HeadingDoc::Word("random")
    }
}

/// MAP-255 (Q-1574): the templates whose looks row has `turns` false (MAP-231), from the package's converted
/// `npc_templates` (`look`) and `looks` (`turns`) tables.
pub(crate) fn still_templates(package: &crate::writer::Package) -> FormatResult<BTreeSet<u32>> {
    let id = |row: &toml::Table, key: &str| row.get(key)?.as_integer().and_then(|id| u32::try_from(id).ok());
    let still_looks: BTreeSet<u32> = crate::profile::skill_tables::package_rows(package, "looks")?
        .iter()
        .filter(|row| row.get("turns").and_then(toml::Value::as_bool) == Some(false))
        .filter_map(|row| id(row, "id"))
        .collect();
    Ok(
        crate::profile::skill_tables::package_rows(package, "npc_templates")?
            .iter()
            .filter(|row| id(row, "look").is_some_and(|look| still_looks.contains(&look)))
            .filter_map(|row| id(row, "id"))
            .collect(),
    )
}

/// Parse a `K_NPCPOS` path of `DotCnt` 8-digit `[xxxx][zzzz]` points into CS `[x, -z]` coordinates.
pub(crate) fn parse_spawn_path(dot_cnt: i32, raw: &str) -> Result<Vec<[f32; 2]>, String> {
    let Ok(count) = usize::try_from(dot_cnt) else {
        return Err(format!("negative DotCnt {dot_cnt}"));
    };
    if count == 0 || count > 64 {
        return Err(format!("path move requires DotCnt in 1..=64, got {count}"));
    }
    if matches!(raw, "" | "NULL" | "<NULL>") {
        return Err("path move has missing path".into());
    }
    if raw.len() != 8 * count || !raw.bytes().all(|b| b.is_ascii_digit()) {
        return Err(format!(
            "path move requires {} ASCII digits, got {} bytes",
            8 * count,
            raw.len()
        ));
    }
    let mut points = Vec::with_capacity(count);
    for chunk in raw.as_bytes().as_chunks::<8>().0 {
        let x: u32 = std::str::from_utf8(&chunk[..4])
            .expect("ASCII digits")
            .parse()
            .expect("4 ASCII digits");
        let z: u32 = std::str::from_utf8(&chunk[4..])
            .expect("ASCII digits")
            .parse()
            .expect("4 ASCII digits");
        points.push([normalize_zero(x as f32), normalize_zero(-(z as f32))]);
    }
    Ok(points)
}

/// Check MAP-313 (converted zones with no stock respawn rule) and MAP-312 (arrival points on event tiles).
fn check_respawn_fallbacks_and_arrival_tiles(
    export: &ServerExport,
    converted_zone_rows: &BTreeMap<u16, (ZoneInfoRow, u16)>,
    parsed_smds: &BTreeMap<String, Smd>,
    zone_servers: &BTreeMap<u16, ZoneServer>,
    active_events_by_zone: &BTreeMap<u16, BTreeSet<i16>>,
    report: &mut ZonesReport,
) {
    let respawn_sources = super::tables::RespawnSources::new(&export.tables);

    for (&cs_zone, (zone_row, _)) in converted_zone_rows {
        let stock_zone = zone_row.stock_zone;
        let server = &zone_servers[&cs_zone];
        let active_events = &active_events_by_zone[&cs_zone];

        // MAP-313: check whether MAP-258 defines a respawn point for this stock zone.
        let respawns = [1, 2].map(|nation| respawn_sources.rect(i32::from(stock_zone), nation));
        if respawns.iter().all(Option::is_none) {
            report.respawn_fallback_zones.push(RespawnFallbackZone {
                cs_zone,
                stock_zone,
                start_position: server.start.position,
            });
        }

        // SVD-147 (Q-2648): a zone without a server map has no event tiles.
        let Some(smd) = parsed_smds.get(&zone_row.map_lower) else {
            continue;
        };
        // MAP-312 (1): binds on event tiles.
        for bind in &server.binds {
            if let Some(event_num) =
                active_event_at_point(smd, active_events, bind.position[0], bind.position[2])
            {
                report.arrival_points_on_event_tiles.push(ArrivalOnEventTile {
                    cs_zone,
                    kind: ArrivalKind::Bind,
                    source_zone: cs_zone,
                    id: u32::from(bind.id),
                    event_num,
                    position: bind.position,
                });
            }
        }

        // MAP-312 (2): MAP-258 respawn rows on event tiles.
        for (nation, rect) in [1, 2].into_iter().zip(respawns) {
            let Some([x, z, lx, lz]) = rect else {
                continue;
            };
            let respawn_id = u32::from(cs_zone) * 10 + nation;
            for event_num in active_events_in_stock_rect(smd, active_events, x, z, lx, lz) {
                report.arrival_points_on_event_tiles.push(ArrivalOnEventTile {
                    cs_zone,
                    kind: ArrivalKind::Respawn,
                    source_zone: cs_zone,
                    id: respawn_id,
                    event_num,
                    position: [normalize_zero(x as f32), 0.0, normalize_zero(-(z as f32))],
                });
            }
        }
    }

    // MAP-312 (3): warp destinations (from any converted zone) landing on active event tiles.
    for (&source_zone, server) in zone_servers {
        for warp in &server.warps {
            let dest_zone = warp.to_zone;
            let Some((dest_row, _)) = converted_zone_rows.get(&dest_zone) else {
                continue;
            };
            let Some(dest_smd) = parsed_smds.get(&dest_row.map_lower) else {
                continue;
            };
            let dest_events = &active_events_by_zone[&dest_zone];
            if let Some(event_num) =
                active_event_at_point(dest_smd, dest_events, warp.to_position[0], warp.to_position[2])
            {
                report.arrival_points_on_event_tiles.push(ArrivalOnEventTile {
                    cs_zone: dest_zone,
                    kind: ArrivalKind::WarpDestination,
                    source_zone,
                    id: warp.id,
                    event_num,
                    position: warp.to_position,
                });
            }
        }
    }
}

pub(crate) fn int_cell(table: &Table, row: &Row, column: &str) -> i32 {
    match table.cell(row, column) {
        Some(Cell::Integer(value)) => *value,
        _ => unreachable!("integer column {column}"),
    }
}

pub(crate) fn text_cell<'a>(table: &Table, row: &'a Row, column: &str) -> &'a str {
    match table.cell(row, column) {
        Some(Cell::Text(value)) => value,
        _ => unreachable!("text column {column}"),
    }
}

#[cfg(test)]
mod tests {
    use cs_pack_core::{AssetKind, Role};

    use super::*;

    /// MAP-144 (Q-2099): a war zone uses its 610–640 row when that converts, else its own × 10 row (the 1.298
    /// client); only a war zone on a 610–640 row shadows the ordinary zone of that row.
    #[test]
    fn map_144_war_zones_fall_back_to_their_own_rows_q_2099() {
        let war = [101, 102, 103, 111];
        // 1.298: only the × 10 rows convert.
        let mut numbering = ZoneNumbering::new([10, 610, 620, 1010, 1020, 1030, 1110]);
        numbering.shadow_war_zones(war.into_iter().chain([1, 61]));
        assert_eq!(numbering.resolve_converted(101), Some(610));
        assert_eq!(numbering.resolve_converted(102), Some(620));
        assert_eq!(numbering.resolve_converted(103), Some(1030));
        assert_eq!(numbering.resolve_converted(111), Some(1110));
        assert_eq!(numbering.resolve_converted(61), None, "shadowed by 101");
        assert_eq!(numbering.resolve_converted(1), Some(10));
        // 1534: the 610–640 rows convert, as before.
        let mut numbering = ZoneNumbering::new([610, 620, 630, 640]);
        numbering.shadow_war_zones(war);
        assert_eq!(
            war.map(|zone| numbering.resolve_converted(zone)),
            [610, 620, 630, 640].map(Some)
        );
        // Neither row: not converted.
        assert_eq!(ZoneNumbering::new([10]).resolve_converted(101), None);
    }
    use crate::{asset::ValidatedAsset, writer::Package};

    fn table(rows: &str) -> toml::Table {
        toml::from_str(rows).unwrap()
    }
    /// MAP-912 (Q-2708): a zone's rows of one NPC with `SpecialType` 7 and different `TrapNumber`s become one spawn
    /// with `places` in number order, `count` 1 and the first's `respawn`; a single such row, another type, or
    /// another NPC stays as it is.
    #[test]
    fn map_912_npcs_with_several_places() {
        let spawn = |template, special: i32, trap: i32, x: f32, respawn: f32| SpawnDoc {
            template,
            id_index: None,
            position: None,
            count: 2,
            heading: HeadingDoc::Radians(x / 100.0),
            respawn: Some(respawn),
            movement: "stand",
            path: Vec::new(),
            respawn_mode: "always",
            placement: None,
            confine: None,
            zone_object: None,
            room: 0,
            area: Some(SpawnAreaDoc {
                rect: [x, 0.0, x + 1.0, 1.0],
            }),
            marks: BTreeMap::from([("special", special), ("trap", trap)]),
            war: None,
            objective: None,
            talk_arg: None,
            surface: None,
            places: Vec::new(),
            line: None,
        };
        let mut spawns = BTreeMap::from([(
            21,
            vec![
                spawn(1, 7, 3, 30.0, 300.0),
                spawn(1, 7, 1, 10.0, 100.0),
                spawn(2, 7, 1, 50.0, 100.0),
                spawn(1, 7, 2, 20.0, 200.0),
                spawn(1, 0, 4, 40.0, 100.0),
                spawn(1, 7, 2, 25.0, 200.0),
            ],
        )]);
        let mut report = ZonesReport::default();
        gather_places(&mut spawns, &mut report);
        let spawns = &spawns[&21];
        assert_eq!(report.spawns_with_places, 1);
        assert_eq!(spawns.len(), 3, "NPC 2's single row and the row of type 0 stay");
        let gathered = spawns.iter().find(|spawn| !spawn.places.is_empty()).unwrap();
        assert_eq!(gathered.count, 1);
        assert_eq!(gathered.respawn, Some(100.0), "the first number's row");
        assert!(gathered.area.is_none() && gathered.position.is_none());
        let xs: Vec<f32> = gathered
            .places
            .iter()
            .map(|place| place.area.as_ref().unwrap().rect[0])
            .collect();
        assert_eq!(
            xs,
            [10.0, 20.0, 30.0],
            "number order, the first row of each number"
        );
        assert_eq!(gathered.places[1].heading, HeadingDoc::Radians(0.2));
    }

    /// MAP-255 (Q-2014): a synthetic export read by the export reader, whose `K_NPCPOS` rows are `(ZoneID, NpcID,
    /// ActType, NumNPC)` stand or wander spawns, or `None` for a row with too few cells. Zones 21 to 23 exist,
    /// and monster templates 8 and 9.
    /// MAP-560 (Q-2192): a placement takes the `EVENT_TRIGGER` row of its template's NPC type and its `TrapNumber`
    /// as its entry event when its zone's events hold it. The template takes the first such event in spawn order;
    /// each other placement gets its own `talk_arg`, 0 where it has no row or its zone lacks the row's event. A
    /// template of a type the table does not name keeps its talk.
    #[test]
    fn map_560_q_2192_talk_starts_from_each_placements_trigger() {
        let dir = tempfile::tempdir().unwrap();
        super::super::templates::menu_tests::export(dir.path(), &[], &[]);
        let write =
            |name: &str, text: &str| std::fs::write(dir.path().join(format!("{name}.csv")), text).unwrap();
        write(
            "K_MONSTER",
            "sSid,sPid,sSize,byGroup,byActType,byType,byFamily,sLevel,iExp,iHpPoint,sAc,sHitRate,sEvadeRate,\
             sDamage,sAttackDelay,bySpeed1,bySpeed2,sStandtime,sFireR,sColdR,sLightningR,sPoisonR,sBulk,\
             byAttackRange,bySearchRange,byTracingRange,byDirectAttack\n\
             9,9,100,0,0,0,0,1,0,100,0,0,0,0,1000,0,0,1000,0,0,0,0,100,1,1,1,0\n",
        );
        let placement = |trap: i32| format!("21,9,0,0,0,0,{trap},8,8,12,12,0,0,0,0,1,30,0,\n");
        write(
            "K_NPCPOS",
            &format!(
                "ZoneID,NpcID,ActType,RegenType,DungeonFamily,SpecialType,TrapNumber,LeftX,TopZ,RightX,BottomZ,\
                 LimitMinZ,LimitMinX,LimitMaxX,LimitMaxZ,NumNPC,RegTime,DotCnt,path\n{}",
                [1, 2, 3, 9, 1].map(placement).concat()
            ),
        );
        write("ZONE_INFO", "ZoneNo,strZoneName,InitX,InitZ\n21,a.smd,0,0\n");
        write(
            "EVENT_TRIGGER",
            "nIndex,bNpcType,sNpcID,nTriggerNum\n1,28,1,40001\n2,28,2,40002\n3,28,3,49999\n4,28,2,40009\n",
        );
        std::fs::create_dir_all(dir.path().join("maps")).unwrap();
        std::fs::write(dir.path().join("maps/a.smd"), []).unwrap();
        let options = ko_formats::server_export::OpenOptions { event_trigger: true };
        let (export, _) = ServerExport::open_with_options(dir.path(), None, None, options).unwrap();
        let npcpos = &export.tables["K_NPCPOS"];
        let trigger_npc = NPC_TEMPLATE_OFFSET + 7001;
        let other_npc = NPC_TEMPLATE_OFFSET + 7002;
        let template_by_type = BTreeMap::from([(trigger_npc, 28), (other_npc, 5)]);
        let spawn = |template, line| SpawnDoc {
            template,
            id_index: None,
            position: None,
            count: 1,
            heading: HeadingDoc::Word("random"),
            respawn: None,
            movement: "stand",
            path: Vec::new(),
            respawn_mode: "always",
            placement: None,
            confine: None,
            zone_object: None,
            room: 0,
            area: None,
            marks: BTreeMap::new(),
            war: None,
            objective: None,
            talk_arg: None,
            surface: None,
            places: Vec::new(),
            line: Some(line),
        };
        // Lines 2 to 5 are the trigger NPC's placements; line 6 is another NPC's, with trap 1 too.
        let mut spawns = BTreeMap::from([(
            210,
            vec![
                spawn(trigger_npc, 2),
                spawn(trigger_npc, 3),
                spawn(trigger_npc, 4),
                spawn(trigger_npc, 5),
                spawn(other_npc, 6),
            ],
        )]);
        let zone_events = BTreeMap::from([(21, BTreeSet::from([40001, 40002]))]);
        let mut report = ZonesReport::default();
        let entries = talk_triggers(
            &export.tables["EVENT_TRIGGER"],
            npcpos,
            &template_by_type,
            &zone_events,
            &mut spawns,
            &mut report,
        );
        assert_eq!(entries.types, BTreeSet::from([28]));
        assert_eq!(entries.entries, BTreeMap::from([(trigger_npc, 40001)]));
        let talk: Vec<_> = spawns[&210].iter().map(|spawn| spawn.talk_arg).collect();
        assert_eq!(talk, [None, Some(40002), Some(0), Some(0), None]);
        assert_eq!(report.talk_trigger_spawns, 3);
        let reasons: Vec<_> = report
            .warnings
            .iter()
            .map(|warning| warning.reason.as_str())
            .collect();
        assert_eq!(
            reasons,
            [
                "MAP-560 (Q-2192): the placement's talk trigger event 49999 is not in its zone's events; its talk runs \
              nothing"
            ]
        );
        let doc = toml::to_string(&spawns[&210][1]).unwrap();
        assert!(doc.contains("talk_arg = 40002"), "{doc}");
        assert!(!doc.contains("line"), "{doc}");
    }

    fn npcpos_export(dir: &Path, rows: &[Option<(i32, i32, i32, i32)>]) -> ServerExport {
        super::super::templates::menu_tests::export(dir, &[], &[]);
        let write = |name: &str, header: &str, rows: Vec<String>| {
            let mut text = format!("{header}\n");
            for row in rows {
                text.push_str(&row);
                text.push('\n');
            }
            std::fs::write(dir.join(format!("{name}.csv")), text).unwrap();
        };
        let template = "sSid,sPid,sSize,byGroup,byActType,byType,byFamily,sLevel,iExp,iHpPoint,sAc,sHitRate,sEvadeRate,\
                        sDamage,sAttackDelay,bySpeed1,bySpeed2,sStandtime,sFireR,sColdR,sLightningR,sPoisonR,sBulk,\
                        byAttackRange,bySearchRange,byTracingRange,byDirectAttack";
        let monster =
            |sid: u32| format!("{sid},{sid},100,0,0,0,0,1,0,100,0,0,0,0,1000,0,0,1000,0,0,0,0,100,1,1,1,0");
        write("K_MONSTER", template, vec![monster(8), monster(9)]);
        let rows = rows
            .iter()
            .map(|row| match row {
                Some((zone, npc, act, count)) => {
                    format!("{zone},{npc},{act},0,0,0,0,8,8,12,12,0,0,0,0,{count},30,0,")
                }
                None => "21,9,0".into(),
            })
            .collect();
        write(
            "K_NPCPOS",
            "ZoneID,NpcID,ActType,RegenType,DungeonFamily,SpecialType,TrapNumber,LeftX,TopZ,RightX,BottomZ,\
             LimitMinZ,LimitMinX,LimitMaxX,LimitMaxZ,NumNPC,RegTime,DotCnt,path",
            rows,
        );
        write(
            "ZONE_INFO",
            "ZoneNo,strZoneName,InitX,InitZ",
            ["21,a.smd,0,0", "22,a.smd,0,0", "23,b.smd,0,0"]
                .map(String::from)
                .into(),
        );
        std::fs::create_dir_all(dir.join("maps")).unwrap();
        for map in ["a.smd", "b.smd"] {
            std::fs::write(dir.join("maps").join(map), []).unwrap();
        }
        ServerExport::open(dir, None).unwrap()
    }

    /// MAP-255 (Q-2014): a row's `id_index` is the base plus the `NumNPC` of every row before it in the stored order,
    /// kept or not: rows the export reader leaves out (a zone not in `ZONE_INFO`, a template not in `K_MONSTER`, an
    /// unknown `ActType`), a row of a zone not converted and a row whose template was not kept all count. A row the
    /// reader could not read whole counts nothing and is reported. Declared, the kept rows' spawns carry their indexes,
    /// written after `template`; held, none does.
    #[test]
    fn map_255_id_index_counts_every_row_before_it_q_2014() {
        let dir = tempfile::tempdir().unwrap();
        let export = npcpos_export(
            dir.path(),
            &[
                Some((21, 9, 0, 2)),
                // Zone 23 is not converted.
                Some((23, 9, 0, 3)),
                // Left out by the reader: zone 99 is not in ZONE_INFO, template 7 not in K_MONSTER, ActType 7.
                Some((99, 9, 0, 4)),
                Some((21, 7, 0, 5)),
                Some((21, 9, 7, 6)),
                // Template 8 is not kept.
                Some((21, 8, 1, 7)),
                Some((22, 9, 1, 1)),
                None,
                Some((21, 9, 0, 1)),
            ],
        );
        let table = &export.tables["K_NPCPOS"];
        assert_eq!(
            (table.rows.len(), table.rejected_rows.len()),
            (5, 3),
            "{:?}",
            export.findings
        );
        let mut report = ZonesReport::default();
        let indexes = spawn_id_indexes(table, 12, &mut report).unwrap();
        assert_eq!(
            indexes,
            BTreeMap::from([
                (2, 12),
                (3, 14),
                (4, 17),
                (5, 21),
                (6, 26),
                (7, 32),
                (8, 39),
                (10, 40)
            ])
        );
        assert_eq!(report.id_index_unread_rows, 1);

        let convert = |zones: &BTreeMap<u16, u16>, indexes: Option<&BTreeMap<usize, u32>>| {
            convert_spawns(
                table,
                zones,
                &BTreeSet::new(),
                &BTreeSet::new(),
                &BTreeMap::new(),
                &BTreeSet::from([9]),
                &BTreeSet::new(),
                &BTreeMap::new(),
                indexes,
                &BTreeMap::new(),
                &mut ZonesReport::default(),
            )
        };
        let zones = BTreeMap::from([(21, 210), (22, 220)]);
        let ids = |indexes| {
            convert(&zones, indexes)
                .into_iter()
                .map(|(zone, spawns)| (zone, spawns.into_iter().map(|spawn| spawn.id_index).collect()))
                .collect::<BTreeMap<u16, Vec<_>>>()
        };
        assert_eq!(
            ids(Some(&indexes)),
            BTreeMap::from([(210, vec![Some(12), Some(40)]), (220, vec![Some(39)])])
        );
        assert_eq!(
            ids(None),
            BTreeMap::from([(210, vec![None, None]), (220, vec![None])])
        );
        let spawn = &convert(&BTreeMap::from([(22, 220)]), Some(&indexes))[&220][0];
        let text = toml::to_string(spawn).unwrap();
        assert!(text.starts_with("template = 9\nid_index = 39\n"), "{text}");
    }

    /// MAP-255 (Q-2015): the object-NPC serials walk every `ZONE_INFO` row in stored order, the rows the reader keeps,
    /// drops as duplicates or rejects alike; a row's map counts once per row. A row whose map was not read and a row
    /// the reader could not read whole count nothing and are reported.
    #[test]
    fn map_255_object_npc_serials_walk_every_zone_row_q_2015() {
        let dir = tempfile::tempdir().unwrap();
        npcpos_export(dir.path(), &[]);
        std::fs::write(
            dir.path().join("ZONE_INFO.csv"),
            "ZoneNo,strZoneName,InitX,InitZ\n23,b.smd,0,0\n21,a.smd,0,0\n21,a.smd,0,0\n22,b\n0,b.smd,0,0\n\
             24,c.smd,0,0\n22,a.smd,0,0\n",
        )
        .unwrap();
        let export = ServerExport::open(dir.path(), None).unwrap();
        let table = &export.tables["ZONE_INFO"];
        assert_eq!(
            (
                table.rows.len(),
                table.dropped_rows.len(),
                table.rejected_rows.len()
            ),
            // SVD-147 (Q-2648): the row whose map is found nowhere (line 7) is kept.
            (4, 1, 1),
            "{:?}",
            export.findings
        );
        let counts = BTreeMap::from([("a.smd".to_owned(), 2), ("b.smd".to_owned(), 3)]);
        let mut report = ZonesReport::default();
        let serials = object_npc_serials(table, &BTreeMap::new(), &counts, &mut report).unwrap();
        assert_eq!(serials, BTreeMap::from([(2, 0), (3, 3), (4, 5), (6, 7), (8, 10)]));
        assert_eq!(report.id_index_base, 12);
        assert_eq!(
            (report.id_index_zone_rows, report.id_index_unread_zone_maps),
            (5, 2)
        );
        assert!(report.warnings.is_empty(), "{:?}", report.warnings);
    }

    /// MAP-255 (Q-1574): a template is still when its own looks row (`look`) has `turns` false (MAP-231); a turning
    /// look, a look without a row and a template without a look are not.
    #[test]
    fn map_255_still_templates_follow_their_looks_turns_q_1574() {
        let mut package = Package::default();
        let looks =
            table("row = [{ id = 1, turns = false }, { id = 2, turns = true }, { id = 3, turns = false }]");
        let templates = table(
            "row = [{ id = 100, look = 1 }, { id = 101, look = 2 }, { id = 100301, look = 3 }, \
             { id = 102, look = 9 }, { id = 103 }]",
        );
        package
            .add(vec![
                ValidatedAsset::toml("tables/looks.toml", AssetKind::Table, Role::Both, &looks).unwrap(),
                ValidatedAsset::toml(
                    "tables/npc_templates.toml",
                    AssetKind::Table,
                    Role::Both,
                    &templates,
                )
                .unwrap(),
            ])
            .unwrap();
        assert_eq!(still_templates(&package).unwrap(), BTreeSet::from([100, 100_301]));
        assert!(still_templates(&Package::default()).unwrap().is_empty());
    }

    /// MAP-255 (Q-1574, 51k §1.4): byDirection ≠ 0 → MAP-203 of θ = 2 × byDirection, whatever the looks; else π for
    /// a still template; else random.
    #[test]
    fn map_255_spawn_heading_q_1574() {
        use std::f32::consts::{FRAC_PI_2, PI};
        let radians = |heading| match heading {
            HeadingDoc::Radians(radians) => radians,
            HeadingDoc::Word(word) => panic!("{word}"),
        };
        assert!((radians(spawn_heading(45, false)) - FRAC_PI_2).abs() < 1e-6);
        assert!((radians(spawn_heading(45, true)) - FRAC_PI_2).abs() < 1e-6);
        assert!((radians(spawn_heading(135, false)) - 3.0 * FRAC_PI_2).abs() < 1e-6);
        assert_eq!(spawn_heading(0, true), HeadingDoc::Radians(PI));
        assert_eq!(spawn_heading(0, false), HeadingDoc::Word("random"));
    }
}
