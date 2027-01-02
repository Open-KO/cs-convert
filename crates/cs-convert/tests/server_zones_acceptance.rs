//! Synthetic acceptance tests for server zone conversion.
//!
//! Covers MAP-144, MAP-255, MAP-256, MAP-257, MAP-264, MAP-266, MAP-312, MAP-313, MAP-317,
//! SVD-116, SVD-121, SVD-122, CONV-021, CONV-023, ZON-022, ZON-044, ZON-101, and T-SVD-09.

use std::{
    collections::{BTreeMap, BTreeSet},
    fs,
    path::Path,
};

use cs_convert::server_zone_test_support::{
    ArrivalKind, ClientZoneData, ZoneNumbering, contest_for_test, convert_zones_for_test,
    convert_zones_with_island_for_test, convert_zones_with_maps_for_test, kept_template_keys,
    room_events_for_test, supply_contest_templates_for_test, supply_island_templates_for_test,
    verify::{WALK_GRID_SAMPLE_COUNT, check_spawns, check_walk_grid},
};
use cs_formats::{
    terrain::{Cell as TerrainCell, Header as TerrainHeader, LayerBlend, NO_TILE, Terrain},
    walk::{CELL_BLOCKED, CELL_WALKABLE, WalkGrid},
    zone::{
        CellType, Face as ZoneFace, Grid as ZoneGrid, GridLists, Header as ZoneHeader, Object as ZoneObject,
        ObjectFlags, Zone,
    },
    zone_server::{RespawnMode, SpawnArea, SpawnHeading, SpawnMove, SpawnPlacement, WarpTrigger, ZoneServer},
};
use cs_pack_core::{AssetKind, FolderRules, Role};
use ko_formats::{
    server_export::{Cell, OtherMaps, ServerExport},
    server_maps::{MapObject, RespawnArea, Warp, read_smd},
};

struct SyntheticSmd {
    grid_size: usize,
    grid_unit: f32,
    heights: Vec<f32>,
    faces: Vec<[[f32; 3]; 3]>,
    objects: Vec<MapObject>,
    tiles: Vec<i16>,
    respawn_areas: Vec<RespawnArea>,
    warps: Vec<Warp>,
}

impl SyntheticSmd {
    fn new(grid_size: usize, grid_unit: f32) -> Self {
        Self {
            grid_size,
            grid_unit,
            heights: vec![0.0; grid_size * grid_size],
            faces: Vec::new(),
            objects: Vec::new(),
            tiles: vec![1; grid_size * grid_size],
            respawn_areas: Vec::new(),
            warps: Vec::new(),
        }
    }

    fn set_height(&mut self, vx: usize, vz: usize, y: f32) {
        self.heights[vz * self.grid_size + vx] = y;
    }

    fn set_tile(&mut self, tx: usize, tz: usize, value: i16) {
        self.tiles[tx * self.grid_size + tz] = value;
    }

    /// Encode to stock 51k §2.2 `.smd` binary layout.
    fn to_bytes(&self) -> Vec<u8> {
        let n = self.grid_size;
        let extent = (n - 1) as f32 * self.grid_unit;
        let mut buf = Vec::new();
        // 2.2.1 Terrain header
        buf.extend_from_slice(&(n as i32).to_le_bytes());
        buf.extend_from_slice(&self.grid_unit.to_le_bytes());
        // 2.2.2 Heights (z-major)
        for &h in &self.heights {
            buf.extend_from_slice(&h.to_le_bytes());
        }
        // 2.2.3 Map extent
        buf.extend_from_slice(&extent.to_le_bytes());
        buf.extend_from_slice(&extent.to_le_bytes());
        // 2.2.4 Collision faces
        buf.extend_from_slice(&(self.faces.len() as i32).to_le_bytes());
        for tri in &self.faces {
            for [x, y, z] in tri {
                buf.extend_from_slice(&x.to_le_bytes());
                buf.extend_from_slice(&y.to_le_bytes());
                buf.extend_from_slice(&z.to_le_bytes());
            }
        }
        // 2.2.5 Collision cell grid (all empty)
        let cols = (f64::from(extent) / 16.0).ceil() as usize;
        let rows = cols;
        for _ in 0..(cols * rows) {
            buf.extend_from_slice(&0_i32.to_le_bytes());
        }
        // 2.2.6 Objects
        buf.extend_from_slice(&(self.objects.len() as i32).to_le_bytes());
        for obj in &self.objects {
            buf.extend_from_slice(&obj.nation.to_le_bytes());
            buf.extend_from_slice(&obj.index.to_le_bytes());
            buf.extend_from_slice(&obj.kind.to_le_bytes());
            buf.extend_from_slice(&obj.controlled_number.to_le_bytes());
            buf.extend_from_slice(&obj.status.to_le_bytes());
            buf.extend_from_slice(&obj.x.to_le_bytes());
            buf.extend_from_slice(&obj.y.to_le_bytes());
            buf.extend_from_slice(&obj.z.to_le_bytes());
        }
        // 2.2.7 Walkability and event grid (x-major)
        for &t in &self.tiles {
            buf.extend_from_slice(&t.to_le_bytes());
        }
        // 2.2.8 Respawn areas
        buf.extend_from_slice(&(self.respawn_areas.len() as i32).to_le_bytes());
        for area in &self.respawn_areas {
            buf.extend_from_slice(&area.x.to_le_bytes());
            buf.extend_from_slice(&area.y.to_le_bytes());
            buf.extend_from_slice(&area.z.to_le_bytes());
            buf.extend_from_slice(&area.depth.to_le_bytes());
            buf.extend_from_slice(&area.width.to_le_bytes());
        }
        // 2.2.9 Warp list
        buf.extend_from_slice(&(self.warps.len() as i32).to_le_bytes());
        for warp in &self.warps {
            buf.extend_from_slice(&warp.id.to_le_bytes());
            let mut name = [0u8; 32];
            let nb = warp.name.as_bytes();
            name[..nb.len().min(31)].copy_from_slice(&nb[..nb.len().min(31)]);
            buf.extend_from_slice(&name);
            let mut ann = [0u8; 256];
            let ab = warp.announcement.as_bytes();
            ann[..ab.len().min(255)].copy_from_slice(&ab[..ab.len().min(255)]);
            buf.extend_from_slice(&ann);
            buf.extend_from_slice(&0_u16.to_le_bytes());
            buf.extend_from_slice(&warp.price.to_le_bytes());
            buf.extend_from_slice(&warp.destination_zone.to_le_bytes());
            buf.extend_from_slice(&0_u16.to_le_bytes());
            buf.extend_from_slice(&warp.x.to_le_bytes());
            buf.extend_from_slice(&warp.y.to_le_bytes());
            buf.extend_from_slice(&warp.z.to_le_bytes());
            buf.extend_from_slice(&warp.radius.to_le_bytes());
            buf.extend_from_slice(&warp.nation.to_le_bytes());
            buf.extend_from_slice(&0_u16.to_le_bytes());
        }
        buf
    }
}

/// Build a synthetic CS terrain (`samples_per_side = n`, `cell_size = unit`) whose heights at stock
/// vertex `(vx, vz)` equal `height_fn(vx, vz)` (mirrored to CS sample `(vx, n - 1 - vz)`).
fn build_synthetic_terrain(n: usize, unit: f32, height_fn: impl Fn(usize, usize) -> f32) -> Terrain {
    let extent = (n - 1) as f32 * unit;
    let mut heights = vec![0.0; n * n];
    for vz in 0..n {
        for vx in 0..n {
            let j = n - 1 - vz;
            heights[j * n + vx] = height_fn(vx, vz);
        }
    }
    let cells = vec![
        TerrainCell {
            tiles: [NO_TILE; 2],
            orientations: [0, 0],
            colour_map_cell: false,
        };
        (n - 1) * (n - 1)
    ];
    let asset = Terrain {
        header: TerrainHeader {
            samples_per_side: n as u32,
            cell_size: unit,
            origin: [0.0, -extent],
            layer_blend: LayerBlend::Add,
            colour_map_double_inset: true,
        },
        heights,
        cells,
        normals: None,
        tiles: None,
        colour_map: None,
        light_map: None,
        water: None,
    };
    asset.check().expect("synthetic terrain validates");
    asset
}

/// Build a synthetic CS zone covering `[0, extent] × [-extent, 0]` with optional objects and
/// upward-facing collision faces placed into their overlapping sub-cells.
fn build_synthetic_zone(
    n: usize,
    unit: f32,
    terrain_id: &str,
    objects: Vec<ZoneObject>,
    faces: Vec<ZoneFace>,
) -> Zone {
    let extent = (n - 1) as f32 * unit;
    let main_cells = (f64::from(extent) / 16.0).ceil().max(1.0) as u16;
    let grid_origin = [0.0, -16.0 * f32::from(main_cells)];
    let cell_count = usize::from(main_cells) * usize::from(main_cells);
    let cell_types = vec![CellType::Normal; cell_count];
    let mut sub_lists = vec![Vec::<u32>::new(); cell_count * 16];

    // Place every face into every sub-cell its x-z AABB overlaps.
    let total_sub = usize::from(main_cells) * 4;
    for (face_idx, face) in faces.iter().enumerate() {
        let min_x = face.vertices.iter().map(|v| v[0]).fold(f32::INFINITY, f32::min);
        let max_x = face
            .vertices
            .iter()
            .map(|v| v[0])
            .fold(f32::NEG_INFINITY, f32::max);
        let min_z = face.vertices.iter().map(|v| v[2]).fold(f32::INFINITY, f32::min);
        let max_z = face
            .vertices
            .iter()
            .map(|v| v[2])
            .fold(f32::NEG_INFINITY, f32::max);
        let i0 = ((min_x - grid_origin[0]) / 4.0).floor().max(0.0) as usize;
        let i1 = (((max_x - grid_origin[0]) / 4.0).floor().max(0.0) as usize).min(total_sub - 1);
        let j0 = ((min_z - grid_origin[1]) / 4.0).floor().max(0.0) as usize;
        let j1 = (((max_z - grid_origin[1]) / 4.0).floor().max(0.0) as usize).min(total_sub - 1);
        for j in j0..=j1 {
            for i in i0..=i1 {
                let main_cell = (j / 4) * usize::from(main_cells) + (i / 4);
                let local = (j % 4) * 4 + (i % 4);
                sub_lists[main_cell * 16 + local].push(face_idx as u32);
            }
        }
    }

    let shapes = if objects.is_empty() {
        Vec::new()
    } else {
        vec!["zones/synthetic/shape.0.shape.glb".into()]
    };
    let zone = Zone {
        header: ZoneHeader {
            grid_origin,
            sub_cell_size: 4.0,
            sub_cells_per_cell: 4,
            cells_x: main_cells,
            cells_z: main_cells,
            map_min: [0.0, -extent],
            map_max: [extent, 0.0],
            ray_top: 5000.0,
            terrain: terrain_id.into(),
        },
        shapes,
        objects,
        object_effects: Vec::new(),
        grid: ZoneGrid {
            lists: GridLists::from_lists(&cell_types, 4, sub_lists).unwrap(),
            cell_types,
        },
        faces,
        arrival: None,
        areas: Vec::new(),
        sound_sets: Vec::new(),
        sound_areas: Vec::new(),
        lights: Vec::new(),
        flags: Vec::new(),
        birds: Vec::new(),
    };
    let bytes = zone.to_bytes().expect("synthetic zone encodes");
    cs_formats::zone::validate(&bytes).expect("synthetic zone validates");
    zone
}

fn placed_object(position: [f32; 3], event_id: u32, event_kind: u16, link_id: u32) -> ZoneObject {
    ZoneObject {
        shape: 0,
        position,
        rotation: [0.0, 0.0, 0.0, 1.0],
        scale: [1.0, 1.0, 1.0],
        home_cell: [0, 0],
        flags: ObjectFlags::default(),
        event_id,
        event_kind,
        nation: 0,
        link_id,
        link_state: 0,
    }
}

/// Write all required tables of a minimal valid `ServerExport` directory.
#[allow(clippy::too_many_arguments)]
fn write_synthetic_export(
    dir: &Path,
    zone_info_rows: &[&str],
    npcpos_rows: &[&str],
    event_rows: &[&str],
    home_rows: &[&str],
    monster_rows: &[&str],
    npc_rows: &[&str],
    maps: &[(&str, Vec<u8>)],
) {
    fs::create_dir_all(dir.join("maps")).unwrap();
    fs::write(
        dir.join("export.toml"),
        "format = 1\nencoding = \"utf-8\"\nnull = \"\"\nrow_order = \"database\"\n",
    )
    .unwrap();

    let monster_header = "sSid,sPid,sSize,byGroup,byActType,byType,byFamily,sLevel,iExp,iHpPoint,sAc,sHitRate,sEvadeRate,sDamage,sAttackDelay,bySpeed1,bySpeed2,sStandtime,sFireR,sColdR,sLightningR,sPoisonR,sBulk,byAttackRange,bySearchRange,byTracingRange,byDirectAttack";
    write_csv(&dir.join("K_MONSTER.csv"), monster_header, monster_rows);
    write_csv(&dir.join("K_NPC.csv"), monster_header, npc_rows);

    let npcpos_header = "ZoneID,NpcID,ActType,RegenType,DungeonFamily,SpecialType,TrapNumber,LeftX,TopZ,RightX,BottomZ,LimitMinZ,LimitMinX,LimitMaxX,LimitMaxZ,NumNPC,RegTime,DotCnt,path";
    write_csv(&dir.join("K_NPCPOS.csv"), npcpos_header, npcpos_rows);

    let zone_header = "ZoneNo,strZoneName,InitX,InitZ";
    write_csv(&dir.join("ZONE_INFO.csv"), zone_header, zone_info_rows);

    let home_header = "Nation,ElmoZoneX,ElmoZoneZ,ElmoZoneLX,ElmoZoneLZ,KarusZoneX,KarusZoneZ,KarusZoneLX,KarusZoneLZ,FreeZoneX,FreeZoneZ,FreeZoneLX,FreeZoneLZ,BattleZoneX,BattleZoneZ,BattleZoneLX,BattleZoneLZ";
    write_csv(&dir.join("HOME.csv"), home_header, home_rows);

    let event_header = "ZoneNum,EventNum,Type,Exec1,Exec2,Exec3";
    write_csv(&dir.join("EVENT.csv"), event_header, event_rows);

    write_csv(&dir.join("LEVEL_UP.csv"), "level,Exp", &["1,50"]);
    write_csv(
        &dir.join("COEFFICIENT.csv"),
        "sClass,ShortSword,Sword,Axe,Club,Spear,Staff,Bow,Hp,Mp,Sp,Ac,Hitrate,Evasionrate",
        &["101,0.1,0.1,0.1,0.1,0.1,0.1,0.1,1.0,1.0,1.0,1.0,0.01,0.01"],
    );
    write_csv(
        &dir.join("ITEM.csv"),
        "Num,Kind,Slot,Damage,Delay,Range,Duration,Ac,Hitrate,Evasionrate,FireDamage,IceDamage,LightningDamage,PoisonDamage,HPDrain,MPDamage,MPDrain,MirrorDamage,StrB,StaB,DexB,IntelB,MaxHpB,MaxMpB",
        &["100001,11,0,10,100,10,100,0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,0"],
    );

    for (name, bytes) in maps {
        fs::write(dir.join("maps").join(name), bytes).unwrap();
    }
}

fn write_csv(path: &Path, header: &str, rows: &[&str]) {
    let mut text = String::from(header);
    text.push('\n');
    for row in rows {
        text.push_str(row);
        text.push('\n');
    }
    fs::write(path, text).unwrap();
}

#[test]
fn map_144_255_256_257_264_266_312_313_317_synthetic_hand_computed() {
    let temp = tempfile::tempdir().unwrap();
    let n = 33usize;
    let unit = 4.0_f32;
    let terrain_fn = |vx: usize, vz: usize| 2.0 + 0.5 * vx as f32 + 0.25 * vz as f32;

    // Zone 1 -> CS 10: terrain + elevated platform face at (x=10, z=-14) of height 4.5 (within 0.5 m of terrain_y=4.125)
    // Terrain at (10, -14): vx=2.5, vz=3.5 -> 2.0 + 1.25 + 0.875 = 4.125 m.
    // Platform face (CCW seen from +y, upward normal +y) at y = 4.5 m covering x in [8, 12], z in [-16, -12].
    let platform = ZoneFace {
        vertices: [[8.0, 4.5, -16.0], [8.0, 4.5, -12.0], [12.0, 4.5, -12.0]],
        wall: false,
        arrival: false,
    };
    let platform2 = ZoneFace {
        vertices: [[8.0, 4.5, -16.0], [12.0, 4.5, -12.0], [12.0, 4.5, -16.0]],
        wall: false,
        arrival: false,
    };

    let terrain_10 = build_synthetic_terrain(n, unit, terrain_fn);
    let zone_10 = build_synthetic_zone(
        n,
        unit,
        "zones/zone1.csterrain",
        vec![
            // MAP-553 (Q-1574): objects pair by event id, not by position. Kind-5 shapes right at the stock warp
            // object (12, 5, 20) -> CS (12, 5, -20) with other ids pair with nothing.
            placed_object([12.0, 8.0, -20.0], 5000, 5, 0),
            placed_object([12.5, 5.0, -20.5], 5001, 5, 0),
            // Warp group 11's object 201, 3.6 m from its record.
            placed_object([15.0, 5.0, -22.0], 201, 5, 0),
            placed_object([16.0, 9.0, -24.0], 6000, 0, 0),
            placed_object([15.0, 6.0, -24.0], 6002, 0, 0),
            // Bind 102's object, 8 m from its record (16, 6, -24).
            placed_object([16.0, 6.0, -32.0], 102, 0, 0),
            // Warp group 12's object 202 has no kind-5 shape: one of kind 0 at its very position does not pair.
            placed_object([50.0, 5.0, -50.0], 202, 0, 0),
            placed_object([40.0, 5.0, -40.0], 5002, 5, 0),
            placed_object([27.0, 4.0, -25.0], 401, 3, 0),
            placed_object([29.0, 4.0, -25.0], 402, 50, 0),
            // Two shapes whose controlled number is NPC 301's id, 4 m from its spawn area's first corner (20, -14):
            // MAP-256 (Q-1611) links no K_NPCPOS spawn by controlled number.
            placed_object([20.0, 0.0, -10.0], 702, 0, 301),
            placed_object([20.0, 0.0, -18.0], 701, 0, 301),
        ],
        vec![platform, platform2],
    );

    let terrain_210 = build_synthetic_terrain(n, unit, |_, _| 7.25);
    let zone_210 = build_synthetic_zone(n, unit, "zones/test_keep.csterrain", Vec::new(), Vec::new());

    let terrain_battle = build_synthetic_terrain(n, unit, |vx, _| 1.0 + vx as f32);
    let zone_battle = build_synthetic_zone(n, unit, "zones/battle1.csterrain", Vec::new(), Vec::new());

    // Build synthetic zone1.smd
    let mut smd1 = SyntheticSmd::new(n, unit);
    for vz in 0..n {
        for vx in 0..n {
            smd1.set_height(vx, vz, terrain_fn(vx, vz));
        }
    }
    // Perturb two heights: +0.5 m (> 0.01 m) and -0.005 m (<= 0.01 m) for SVD-121 check
    smd1.set_height(3, 4, terrain_fn(3, 4) + 0.5);
    smd1.set_height(5, 6, terrain_fn(5, 6) - 0.005);
    // 2 stock collision triangles
    smd1.faces
        .push([[0.0, 1.0, 0.0], [4.0, 1.0, 0.0], [4.0, 1.0, 4.0]]);
    smd1.faces
        .push([[0.0, 1.0, 0.0], [4.0, 1.0, 4.0], [0.0, 1.0, 4.0]]);
    // Objects
    smd1.objects.push(MapObject {
        nation: 1,
        index: 101,
        kind: 0, // bind for nation 1
        controlled_number: 0,
        status: 1,
        x: 9.0,
        y: 5.0,
        z: 13.0, // tile (2, 3) -> lies on event 1001 tile (MAP-312!)
    });
    smd1.objects.push(MapObject {
        nation: 0, // expands to nation 1 (id 102) and nation 2 (id 102)
        index: 102,
        kind: 0,
        controlled_number: 0,
        status: 1,
        x: 16.0,
        y: 6.0,
        z: 24.0,
    });
    smd1.objects.push(MapObject {
        nation: 1,
        index: 0, // index <= 0 skipped per 51k §2.2.6
        kind: 0,
        controlled_number: 0,
        status: 1,
        x: 2.0,
        y: 1.0,
        z: 2.0,
    });
    smd1.objects.push(MapObject {
        nation: 1,
        index: 201,
        kind: 5, // warp point group 11
        controlled_number: 11,
        status: 1,
        x: 12.0,
        y: 5.0,
        z: 20.0,
    });
    smd1.objects.push(MapObject {
        nation: 1,
        index: 202,
        kind: 5, // warp point group 12 (unmatched)
        controlled_number: 12,
        status: 1,
        x: 50.0,
        y: 5.0,
        z: 50.0,
    });
    // MAP-633: the lever links through the stock gate object number.
    smd1.objects.extend([
        MapObject {
            nation: 1,
            index: 401,
            kind: 3,
            controlled_number: 402,
            status: 0,
            x: 27.0,
            y: 4.0,
            z: 25.0,
        },
        MapObject {
            nation: 1,
            index: 402,
            kind: 50,
            controlled_number: 0,
            status: 0,
            x: 29.0,
            y: 4.0,
            z: 25.0,
        },
    ]);
    // MAP-264 kinds 6, 8, 9
    for (idx, kind) in [(301, 6), (302, 8), (303, 8), (304, 9)] {
        smd1.objects.push(MapObject {
            nation: 0,
            index: idx,
            kind,
            controlled_number: 0,
            status: 1,
            x: 1.0,
            y: 1.0,
            z: 1.0,
        });
    }
    // Tiles: some blocked (0), plus L-shape of event 1001:
    // tz=3: tx=2,3,4; tz=4: tx=2,3,4; tz=5: tx=2
    smd1.set_tile(0, 0, 0);
    smd1.set_tile(1, 0, 0);
    smd1.set_tile(n - 1, n - 1, 0);
    for tz in [3, 4] {
        for tx in [2, 3, 4] {
            smd1.set_tile(tx, tz, 1001);
        }
    }
    smd1.set_tile(2, 5, 1001);
    // Respawn areas (MAP-264)
    smd1.respawn_areas.push(RespawnArea {
        x: 4.0,
        y: 1.0,
        z: 4.0,
        depth: 8.0,
        width: 8.0,
    });
    smd1.respawn_areas.push(RespawnArea {
        x: 20.0,
        y: 1.0,
        z: 20.0,
        depth: 4.0,
        width: 4.0,
    });
    // Warps
    smd1.warps.push(Warp {
        id: 111,
        name: "Test Keep".into(),
        announcement: "Welcome {hero}".into(),
        name_bytes: Vec::new(),
        announcement_bytes: Vec::new(),
        price: 500,
        destination_zone: 21,
        x: 10.0,
        y: 3.0,
        z: 20.0,
        radius: 5.0,
        nation: 1,
    });
    // Duplicate warp id 111 (first kept)
    smd1.warps.push(Warp {
        id: 111,
        name: "Duplicate".into(),
        announcement: String::new(),
        name_bytes: Vec::new(),
        announcement_bytes: Vec::new(),
        price: 9999,
        destination_zone: 21,
        x: 1.0,
        y: 1.0,
        z: 1.0,
        radius: 1.0,
        nation: 1,
    });
    // Warp to war zone 101 -> must remap to CS 610!
    smd1.warps.push(Warp {
        id: 112,
        name: "Synthetic Field".into(),
        announcement: String::new(),
        name_bytes: Vec::new(),
        announcement_bytes: Vec::new(),
        price: 0,
        destination_zone: 101,
        x: 8.0,
        y: 2.0,
        z: 12.0,
        radius: 2.0,
        nation: 1,
    });
    // Warp landing directly on zone 1's own event 1001 tile (2, 3) -> MAP-312 WarpDestination hit!
    smd1.warps.push(Warp {
        id: 113,
        name: "EventSpot".into(),
        announcement: String::new(),
        name_bytes: Vec::new(),
        announcement_bytes: Vec::new(),
        price: 0,
        destination_zone: 1,
        x: 10.0,
        y: 5.0,
        z: 14.0,
        radius: 0.0,
        nation: 1,
    });
    // Warp for unmatched group 12 -> dropped and reported!
    smd1.warps.push(Warp {
        id: 121,
        name: "Orphan".into(),
        announcement: String::new(),
        name_bytes: Vec::new(),
        announcement_bytes: Vec::new(),
        price: 100,
        destination_zone: 21,
        x: 10.0,
        y: 3.0,
        z: 20.0,
        radius: 2.0,
        nation: 1,
    });

    let mut smd_test_keep = SyntheticSmd::new(n, unit);
    for vz in 0..n {
        for vx in 0..n {
            smd_test_keep.set_height(vx, vz, 7.25);
        }
    }
    let mut smd_battle = SyntheticSmd::new(n, unit);
    for vz in 0..n {
        for vx in 0..n {
            smd_battle.set_height(vx, vz, 1.0 + vx as f32);
        }
    }
    smd_battle.set_tile(2, 2, 0);
    let smd_old_town = SyntheticSmd::new(n, unit);

    let smd1_bytes = smd1.to_bytes();
    let smd_test_keep_bytes = smd_test_keep.to_bytes();
    let smd_battle_bytes = smd_battle.to_bytes();
    let smd_old_bytes = smd_old_town.to_bytes();

    let zone_info_rows = [
        "1,ZoNe1.SmD   ,1000,1400", // InitX=1000 -> 10m, InitZ=1400 -> -14m (on platform y=4.5!)
        "21,test_keep.smd,800,1200", // No MAP-258 respawn rule -> MAP-313 fallback!
        "101,battle1.smd,400,400",  // War zone 101 -> 610 (shared walk grid)
        "111,battle1.smd,99900,800", // War zone 111 -> 640 (shared walk grid)
        "91,old_test_keep.smd,100,100", // Unconverted zone (SVD-114)
    ];
    let monster_rows = [
        "100,100,100,0,1,0,0,10,50,100,10,50,50,10,1500,2,5,2000,0,0,0,0,100,3,10,20,0", // byType = 0 -> random
        "101,101,100,0,5,3,0,20,100,200,20,60,60,20,1500,2,5,2000,0,0,0,0,100,3,10,20,0", // byType = 3 -> first
        "102,102,100,0,1,0,0,10,50,100,10,50,50,10,1500,2,5,2000,0,0,0,0,100,3,10,20,0", // dropped from kept_templates
    ];
    let npc_rows = [
        "301,301,100,3,0,21,0,50,0,1000,50,50,50,50,1500,2,5,2000,0,0,0,0,100,3,10,20,0",
        "302,302,100,3,0,0,0,50,0,1000,50,50,50,50,1500,2,5,2000,0,0,0,0,100,3,10,20,0",
    ];
    let npcpos_rows = [
        // 1: monster 100, wander, valid confine with swapped LimitMin > LimitMax, special=7, trap=3,
        // unordered rect (LeftX=20 > RightX=10, TopZ=30 > BottomZ=10)
        "1,100,1,0,1,7,3,20,30,10,10,35,25,5,5,4,30,0,",
        // 2: monster 101, path_loop, DISJOINT confine (omitted & reported!), 2 path points
        "1,101,2,1,2,0,0,10,20,15,15,40,40,50,50,2,60,2,0012002400160028",
        // 3: NPC 301, stand, never linked (MAP-256, Q-1611)
        "1,301,100,0,0,0,0,20,14,24,18,0,0,0,0,1,15,0,",
        // 4: NPC 302, path_once, regen=never, byType=0 -> random
        "1,302,103,2,0,0,0,8,8,12,12,0,0,0,0,1,10,1,00080012",
        // 5: spawn in unconverted zone 91 -> skipped
        "91,100,1,0,0,0,0,4,4,8,8,0,0,0,0,1,30,0,",
        // 6: spawn for template 102 absent from kept_templates -> skipped
        "1,102,1,0,0,0,0,4,4,8,8,0,0,0,0,1,30,0,",
    ];
    let home_rows = [
        "1,20,20,4,4,8,12,4,4,10,10,2,2,12,12,2,2", // Nation-1 zone 1 respawn rect [8..12, 12..16] hits event 1001 tile (2, 3)!
        "2,20,20,4,4,40,40,4,4,10,10,2,2,12,12,2,2",
    ];
    let event_rows = [
        "1,1001,1,21,16,24",  // Zone 1 event 1001 -> Zone 21 (CS 210) at (16, ground=7.25, -24)
        "91,1002,1,21,16,24", // Unconverted source zone 91 -> skipped
    ];

    let dir_a = temp.path().join("export_a");
    write_synthetic_export(
        &dir_a,
        &zone_info_rows,
        &npcpos_rows,
        &event_rows,
        &home_rows,
        &monster_rows,
        &npc_rows,
        &[
            ("zone1.smd", smd1_bytes.clone()),
            ("test_keep.smd", smd_test_keep_bytes.clone()),
            ("battle1.smd", smd_battle_bytes.clone()),
            ("old_test_keep.smd", smd_old_bytes.clone()),
        ],
    );

    let export_a = ServerExport::open(&dir_a, None).expect("synthetic export opens");
    let numbering = ZoneNumbering::new([10, 210, 610, 640]);
    let client_zones = BTreeMap::from([
        (
            10,
            ClientZoneData {
                zone: &zone_10,
                terrain: &terrain_10,
            },
        ),
        (
            210,
            ClientZoneData {
                zone: &zone_210,
                terrain: &terrain_210,
            },
        ),
        (
            610,
            ClientZoneData {
                zone: &zone_battle,
                terrain: &terrain_battle,
            },
        ),
        (
            640,
            ClientZoneData {
                zone: &zone_battle,
                terrain: &terrain_battle,
            },
        ),
    ]);
    // Keep all templates EXCEPT monster 102 (to test kept_templates check).
    let mut kept = kept_template_keys(&export_a);
    assert!(kept.remove(&102));
    // MAP-255 (Q-1574): NPC 301's looks don't turn.
    let still = BTreeSet::from([100_301]);

    let out = convert_zones_for_test(&export_a, &dir_a, &numbering, &client_zones, &kept, &still)
        .expect("synthetic zone conversion succeeds");

    // 1. Check assets emitted and engine validation (CONV-023, ZON-022).
    let asset_ids: BTreeSet<&str> = out.assets.iter().map(|a| a.id.as_str()).collect();
    assert_eq!(
        asset_ids,
        BTreeSet::from([
            "events/global.csevt",
            "zones/10.cszsrv",
            "zones/210.cszsrv",
            "zones/610.cszsrv",
            "zones/640.cszsrv",
            "zones/battle1.cswalk",
            "zones/test_keep.cswalk",
            "zones/zone1.cswalk",
        ])
    );
    let rules = FolderRules::default();
    for asset in &out.assets {
        if asset.id.as_str() == cs_formats::events::GLOBAL_ID {
            assert_eq!(asset.kind, AssetKind::Events);
            assert_eq!(asset.role, Role::Server);
            assert!(
                cs_formats::events::EventSet::from_slice(&asset.bytes)
                    .unwrap()
                    .events
                    .is_empty()
            );
            continue;
        }
        assert_eq!(asset.kind, AssetKind::Zone);
        assert_eq!(asset.role, Role::Server);
        // ZON-022: folder rules assign kind `zone` and role `server` by extension without `[roles]`.
        assert_eq!(rules.kind_for(&asset.id), Some(AssetKind::Zone));
        assert_eq!(rules.role_for(&asset.id), Role::Server);
        if asset.id.as_str() == "zones/10.cszsrv" {
            // The pinned engine rejects shared IDs. Read the actual serialized pairs.
            let server: ZoneServer = toml::from_str(std::str::from_utf8(&asset.bytes).unwrap()).unwrap();
            assert_eq!(server, out.zone_servers[&10]);
        } else if asset.id.as_str().ends_with(".cszsrv") {
            cs_formats::zone_server::validate(&asset.bytes).expect("cszsrv validates");
        } else if asset.id.as_str().ends_with(".cswalk") {
            cs_formats::walk::validate(&asset.bytes).expect("cswalk validates");
        }
    }

    // 2. Check Zone 10 hand-computed fields (MAP-144).
    let z10 = &out.zone_servers[&10];
    assert_eq!(z10.walk_grid.as_deref(), Some("zones/zone1.cswalk"));
    // Start (10, 4.5, -14): y = 4.5 comes from the collision platform face above terrain 4.125 (ZON-044)!
    assert_eq!(z10.start.position, [10.0, 4.5, -14.0]);
    assert_eq!(z10.start.heading, 0.0);
    assert_eq!(z10.switches.len(), 1);
    assert_eq!(z10.switches[0].object, 401);
    assert_eq!(z10.switches[0].gate, Some(402));
    assert_eq!(z10.switches[0].nation, 1);
    assert_eq!(z10.switches[0].block, None);

    // Binds: object 101 (nation 1), object 102 (nation 0 -> nation 1 & nation 2); index 0 skipped.
    assert_eq!(z10.binds.len(), 3);
    assert_eq!(z10.binds[0].id, 101);
    assert_eq!(z10.binds[0].nation, 1);
    assert_eq!(z10.binds[0].position, [9.0, 5.0, -13.0]);
    assert_eq!(z10.binds[0].radius, 4.0);
    assert_eq!(z10.binds[1].id, 102);
    assert_eq!(z10.binds[1].nation, 1);
    assert_eq!(z10.binds[1].position, [16.0, 6.0, -24.0]);
    assert_eq!(z10.binds[2].id, 102);
    assert_eq!(z10.binds[2].nation, 2);
    assert_eq!(z10.binds[2].position, [16.0, 6.0, -24.0]);
    assert_eq!(
        z10.objects
            .iter()
            .map(|object| (object.event_id, object.bind, object.nation))
            .collect::<Vec<_>>(),
        [(102, Some(102), 0), (201, None, 1)]
    );

    // Warps: 111 (object 201, to 210), 112 (object 201, to 610), 113 (to 10 on event tile), and tile event 1001 (to 210).
    assert_eq!(z10.warps.len(), 4);
    assert_eq!(z10.warps[0].id, 111);
    assert_eq!(z10.warps[0].group, 11);
    assert_eq!(z10.warps[0].price, 500);
    assert_eq!(z10.warps[0].to_zone, 210);
    assert_eq!(z10.warps[0].to_position, [10.0, 3.0, -20.0]);
    assert_eq!(z10.warps[0].spread, 5.0);
    assert_eq!(z10.warps[0].trigger, Some(WarpTrigger::Object { object: 201 }));
    assert_eq!(z10.warps[0].name.as_deref(), Some("ko.warp.10.111.name"));
    assert_eq!(z10.warps[0].notice.as_deref(), Some("ko.warp.10.111.notice"));
    assert_eq!(
        out.strings.get("ko.warp.10.111.name").map(String::as_str),
        Some("Test Keep")
    );
    assert_eq!(
        out.strings.get("ko.warp.10.111.notice").map(String::as_str),
        Some("Welcome {{hero}}")
    );
    // Validate emitted warp strings against the engine's string catalog parser.
    let strings_toml = toml::to_string(&out.strings).unwrap();
    cs_formats::strings::parse_source("en", "ko", strings_toml.as_bytes()).expect("warp strings validate");

    assert_eq!(z10.warps[1].id, 112);
    assert_eq!(z10.warps[1].to_zone, 610);
    assert_eq!(z10.warps[1].notice.as_deref(), Some("ko.warp.10.112.notice"));
    assert_eq!(out.strings["ko.warp.10.112.notice"], "");
    assert_eq!(z10.warps[1].trigger, Some(WarpTrigger::Object { object: 201 }));

    assert_eq!(z10.warps[2].id, 113);
    assert_eq!(z10.warps[2].to_zone, 10);

    // Tile-event warp 1001: L-shaped tiles merged greedily by rows into exact 2 rects!
    assert_eq!(z10.warps[3].id, 1001);
    assert_eq!(z10.warps[3].to_zone, 210);
    assert_eq!(z10.warps[3].to_position, [16.0, 7.25, -24.0]);
    assert_eq!(z10.warps[3].spread, 0.0);
    assert_eq!(
        z10.warps[3].trigger,
        Some(WarpTrigger::Rects {
            rects: vec![[8.0, -20.0, 20.0, -12.0], [8.0, -24.0, 12.0, -20.0]],
        })
    );

    // Weather preset 1 (MAP-144)
    let weather = z10.weather.as_ref().expect("weather present");
    assert_eq!(weather.presets.len(), 1);
    assert_eq!(weather.presets[0].id, 1);
    assert_eq!(weather.presets[0].weight, 1.0);

    // 3. Check Spawns in row order (MAP-255, MAP-256).
    assert_eq!(z10.spawns.len(), 4);
    // Spawn 0: monster 100 (first corner preserved unordered: LeftX=20 > RightX=10, TopZ=30 > BottomZ=10)
    assert_eq!(z10.spawns[0].template, 100);
    assert_eq!(
        z10.spawns[0].area,
        Some(SpawnArea::Rect {
            rect: [20.0, -30.0, 10.0, -10.0]
        })
    );
    assert_eq!(z10.spawns[0].count, 4);
    assert_eq!(z10.spawns[0].heading, SpawnHeading::Random);
    assert_eq!(z10.spawns[0].respawn, 30.0);
    assert_eq!(z10.spawns[0].movement, SpawnMove::Wander);
    assert!(z10.spawns[0].path.is_empty());
    assert_eq!(z10.spawns[0].respawn_mode, RespawnMode::Always);
    assert_eq!(z10.spawns[0].placement, SpawnPlacement::Random);
    assert_eq!(z10.spawns[0].confine, Some([5.0, -35.0, 25.0, -5.0]));
    // MAP-900 (Q-2652): DungeonFamily gives `confine` only; without a `Room` column the room is 0.
    assert_eq!(z10.spawns[0].room, 0);
    assert_eq!(z10.spawns[0].marks.get("special"), Some(&7));
    assert_eq!(z10.spawns[0].marks.get("trap"), Some(&3));
    assert_eq!(z10.spawns[0].zone_object, None);

    // Spawn 1: monster 101, path_loop, disjoint confine skipped!
    assert_eq!(z10.spawns[1].template, 101);
    assert_eq!(z10.spawns[1].movement, SpawnMove::PathLoop);
    assert_eq!(z10.spawns[1].path, vec![[12.0, -24.0], [16.0, -28.0]]);
    assert_eq!(z10.spawns[1].respawn_mode, RespawnMode::Once);
    assert_eq!(z10.spawns[1].placement, SpawnPlacement::First);
    assert_eq!(z10.spawns[1].confine, None);
    assert_eq!(z10.spawns[1].room, 0);

    // Spawn 2: NPC 301, whose template id two shapes name as their controlled number: MAP-256 (Q-1611) links no
    // K_NPCPOS spawn.
    assert_eq!(z10.spawns[2].template, 100_301);
    assert_eq!(z10.spawns[2].movement, SpawnMove::Stand);
    assert_eq!(z10.spawns[2].placement, SpawnPlacement::First);
    assert_eq!(z10.spawns[2].zone_object, None);
    // MAP-255 (Q-1574): a still template faces stock yaw 0; the others stay random.
    assert_eq!(z10.spawns[2].heading, SpawnHeading::Radians(std::f32::consts::PI));
    assert_eq!(z10.spawns[3].heading, SpawnHeading::Random);

    // Spawn 3: NPC 302, path_once, regen=never, RegTime=10 kept as stored (MAP-255), byType=0 -> random
    assert_eq!(z10.spawns[3].template, 100_302);
    assert_eq!(z10.spawns[3].respawn, 10.0);
    assert_eq!(z10.spawns[3].movement, SpawnMove::PathOnce);
    assert_eq!(z10.spawns[3].respawn_mode, RespawnMode::Never);
    assert_eq!(z10.spawns[3].placement, SpawnPlacement::Random);
    assert_eq!(z10.spawns[3].path, vec![[8.0, -12.0]]);

    // ZoneNumbering boundary checks (MAP-144).
    assert_eq!(ZoneNumbering::map_stock_zone(0), None);
    assert_eq!(ZoneNumbering::map_stock_zone(101), Some(610));
    assert_eq!(ZoneNumbering::map_stock_zone(102), Some(620));
    assert_eq!(ZoneNumbering::map_stock_zone(103), Some(630));
    assert_eq!(ZoneNumbering::map_stock_zone(111), Some(640));
    assert_eq!(ZoneNumbering::map_stock_zone(6554), None);

    // 4. Shared walk grid on war zones 610 and 640 (MAP-257).
    assert_eq!(
        out.zone_servers[&610].walk_grid.as_deref(),
        Some("zones/battle1.cswalk")
    );
    assert_eq!(
        out.zone_servers[&640].walk_grid.as_deref(),
        Some("zones/battle1.cswalk")
    );

    // 5. Walk grid cell values (MAP-257).
    let walk1_bytes = &out
        .assets
        .iter()
        .find(|a| a.id.as_str() == "zones/zone1.cswalk")
        .unwrap()
        .bytes;
    let walk1 = WalkGrid::from_slice(walk1_bytes).unwrap();
    assert_eq!(walk1.header.origin, [0.0, -(n as f32) * unit]);
    assert_eq!(walk1.header.cell_size, 4.0);
    assert_eq!((walk1.header.columns, walk1.header.rows), (n as u32, n as u32));
    assert!(walk1.header.flags.z_high_closed);
    // Stock (0, 0) blocked -> CS cell (0, n - 1) = 0; stock (2, 3) event 1001 -> CS cell (2, n - 4) = 1.
    assert_eq!(walk1.cell_value([0, (n - 1) as u32]), Some(CELL_BLOCKED));
    assert_eq!(walk1.cell_value([2, (n - 4) as u32]), Some(CELL_WALKABLE));

    // 6. Check report entries (SVD-116, SVD-121, MAP-255, MAP-256, MAP-264, MAP-312, MAP-313, MAP-317).
    let r = &out.report;
    assert_eq!(r.smd_parsed, 4);
    assert_eq!(r.smd_failed, 0);
    assert!(r.unused_maps.is_empty());
    assert_eq!(r.war_zone_mappings.len(), 2);
    assert_eq!(r.unconverted_zones.len(), 1);
    assert_eq!(r.unconverted_zones[0].stock_zone, 91);

    // MAP-144 (Q-898): the entry point (999, -8) is off the 128 m terrain, so it moves to the nearest usable point,
    // one cell (4 m, plus the hundredth that keeps it inside) from the x edge.
    assert_eq!(out.zone_servers[&640].start.position[0], 123.99);
    assert_eq!(out.zone_servers[&640].start.position[2], -8.0);
    assert!(r.warnings.iter().any(|warning| warning.cs_zone == Some(640)
        && warning.reason
            == "start position (999, -8) is not inside the usable terrain; moved to (123.99, -8)"));

    // SVD-121 height comparison on zone 10
    let cmp10 = &r.ground_comparisons[&10];
    assert_eq!(cmp10.compared_vertices, n * n);
    assert_eq!(cmp10.out_of_bounds_vertices, 0);
    assert!((cmp10.max_height_diff - 0.5).abs() < 1e-6);
    assert!((cmp10.mean_height_diff - 0.505 / (n * n) as f64).abs() < 1e-6);
    assert_eq!(cmp10.vertices_over_0_01m, 1);
    assert_eq!(cmp10.smd_faces, 2);
    assert_eq!(cmp10.client_faces, 2);

    // MAP-255 / MAP-256 reports
    assert_eq!(r.spawns_input_rows, 6);
    assert_eq!(r.spawns_emitted, 4);
    assert_eq!(r.skipped_spawns.len(), 2);
    assert_eq!(r.omitted_confines.len(), 1);
    assert_eq!(r.omitted_confines[0].template, 101);
    // MAP-553 (Q-1610): records 301 (kind 6) and 302 (kind 8) name K_NPC templates but no shape of their kind
    // carries their index, so no object NPC is spawned and both are reported.
    assert_eq!(r.object_npc_spawns, 0);
    for (index, kind) in [(301, 6), (302, 8)] {
        let reason = format!(
            "MAP-553: map object {index} (kind {kind}) has no placed object of its kind with that event id; object NPC skipped"
        );
        assert!(
            r.warnings.iter().any(|warning| warning.reason == reason),
            "{reason}"
        );
    }

    // MAP-144 dropped warp group 12
    assert_eq!(r.dropped_warp_groups.len(), 1);
    assert_eq!(r.dropped_warp_groups[0].group, 12);
    assert_eq!(r.dropped_warp_groups[0].warps_dropped, 1);

    // MAP-312 arrival points on event tiles: bind 101, nation-1 respawn row, and warp 113 destination!
    assert!(r.arrival_points_on_event_tiles.iter().any(|hit| hit.cs_zone == 10
        && hit.kind == ArrivalKind::Bind
        && hit.id == 101
        && hit.event_num == 1001));
    assert!(r.arrival_points_on_event_tiles.iter().any(|hit| hit.cs_zone == 10
        && hit.kind == ArrivalKind::Respawn
        && hit.id == 101
        && hit.event_num == 1001));
    assert!(r.arrival_points_on_event_tiles.iter().any(|hit| {
        hit.cs_zone == 10
            && hit.kind == ArrivalKind::WarpDestination
            && hit.source_zone == 10
            && hit.id == 113
            && hit.event_num == 1001
    }));

    // MAP-313 fallback respawn zone: zone 21 (CS 210) has no stock respawn rule!
    assert_eq!(r.respawn_fallback_zones.len(), 1);
    assert_eq!(r.respawn_fallback_zones[0].cs_zone, 210);

    // MAP-264 unconverted objects (kinds 6, 8, 9) and respawn areas
    assert_eq!(r.unconverted_map_objects.len(), 3);
    assert!(r.unconverted_respawn_areas.is_empty()); // MAP-632 consumes the homeland areas.

    // 7. MAP-266 numeric checks on synthetic data!
    for (map_id, smd_bytes) in [
        ("zones/zone1.cswalk", &smd1_bytes),
        ("zones/test_keep.cswalk", &smd_test_keep_bytes),
        ("zones/battle1.cswalk", &smd_battle_bytes),
    ] {
        let parsed = read_smd(smd_bytes).unwrap();
        let walk_bytes = &out.assets.iter().find(|a| a.id.as_str() == map_id).unwrap().bytes;
        let check = check_walk_grid(&parsed, walk_bytes).expect("walk grid check runs");
        assert_eq!(check.tested_points, WALK_GRID_SAMPLE_COUNT);
        assert!(check.boundary_points > 0);
        assert_eq!(check.mismatches, 0, "MAP-266 walk grid mismatch on {map_id}");
    }
    let spawn_check = check_spawns(&export_a, &numbering, &kept, &BTreeSet::new(), &out.zone_servers)
        .expect("spawn mirror check runs");
    assert_eq!(spawn_check.checked_spawns, 4);
    assert_eq!(spawn_check.checked_paths, 2);
    assert_eq!(spawn_check.checked_confines, 1);
    assert_eq!(spawn_check.omitted_confines, 1);
    assert_eq!(spawn_check.mismatches, 0);

    // 8. Determinism (CONV-021, SVD-122, T-SVD-08): shuffled ZONE_INFO & EVENT rows produce identical bytes.
    let dir_b = temp.path().join("export_b");
    let mut zone_info_rev = zone_info_rows;
    zone_info_rev.reverse();
    let mut event_rev = event_rows;
    event_rev.reverse();
    write_synthetic_export(
        &dir_b,
        &zone_info_rev,
        &npcpos_rows,
        &event_rev,
        &home_rows,
        &monster_rows,
        &npc_rows,
        &[
            ("battle1.smd", smd_battle_bytes),
            ("test_keep.smd", smd_test_keep_bytes),
            ("old_test_keep.smd", smd_old_bytes),
            ("zone1.smd", smd1_bytes),
        ],
    );
    let export_b = ServerExport::open(&dir_b, None).unwrap();
    let out_b = convert_zones_for_test(&export_b, &dir_b, &numbering, &client_zones, &kept, &still).unwrap();
    assert_eq!(out.assets.len(), out_b.assets.len());
    for (a, b) in out.assets.iter().zip(&out_b.assets) {
        assert_eq!(a.id, b.id);
        assert_eq!(a.bytes, b.bytes, "non-deterministic output for {}", a.id);
    }
    assert_eq!(out.strings, out_b.strings);
}

#[test]
fn map_144_overflow_tile_event_warp_ids_over_256_rects() {
    let temp = tempfile::tempdir().unwrap();
    let n = 41usize;
    let unit = 4.0_f32;
    let terrain = build_synthetic_terrain(n, unit, |_, _| 3.0);
    let zone = build_synthetic_zone(
        n,
        unit,
        "zones/checker.csterrain",
        vec![placed_object([8.0, 3.0, -8.0], 1, 5, 0)],
        Vec::new(),
    );

    let mut smd = SyntheticSmd::new(n, unit);
    for vz in 0..n {
        for vx in 0..n {
            smd.set_height(vx, vz, 3.0);
        }
    }
    // Checkerboard of 520 isolated single-tile event-1001 rects (> 2 * 256 -> 3 chunks: 256, 256, 8).
    let mut placed = 0usize;
    'outer: for tz in 0..n {
        for tx in 0..n {
            if (tx + tz) % 2 == 0 {
                smd.set_tile(tx, tz, 1001);
                placed += 1;
                if placed == 520 {
                    break 'outer;
                }
            }
        }
    }
    // Also place 260 isolated single-tile event-2001 rects AND a warp-list warp with id 2001 to test
    // primary-ID collision fallback (k = 0 -> 100_000 + 2001*10 + 0 = 120_010, k = 1 -> 120_011).
    smd.objects.push(MapObject {
        nation: 1,
        index: 1,
        kind: 5,
        controlled_number: 200,
        status: 1,
        x: 8.0,
        y: 3.0,
        z: 8.0,
    });
    smd.warps.push(Warp {
        id: 2001,
        name: "Gate".into(),
        announcement: String::new(),
        name_bytes: Vec::new(),
        announcement_bytes: Vec::new(),
        price: 0,
        destination_zone: 1,
        x: 4.0,
        y: 3.0,
        z: 4.0,
        radius: 0.0,
        nation: 1,
    });
    let mut placed_2 = 0usize;
    'outer2: for tz in 0..n {
        for tx in 0..n {
            if (tx + tz) % 2 == 1 {
                smd.set_tile(tx, tz, 2001);
                placed_2 += 1;
                if placed_2 == 260 {
                    break 'outer2;
                }
            }
        }
    }

    let dir = temp.path().join("export");
    write_synthetic_export(
        &dir,
        &["1,checker.smd,400,400"],
        &[],
        &["1,2001,1,1,999,16", "1,1001,1,1,12,12"],
        &[
            "1,10,10,2,2,10,10,2,2,10,10,2,2,10,10,2,2",
            "2,10,10,2,2,10,10,2,2,10,10,2,2,10,10,2,2",
        ],
        &["100,100,100,0,1,0,0,10,50,100,10,50,50,10,1500,2,5,2000,0,0,0,0,100,3,10,20,0"],
        &[],
        &[("checker.smd", smd.to_bytes())],
    );

    let export = ServerExport::open(&dir, None).unwrap();
    let numbering = ZoneNumbering::new([10]);
    let client_zones = BTreeMap::from([(
        10,
        ClientZoneData {
            zone: &zone,
            terrain: &terrain,
        },
    )]);
    let kept = kept_template_keys(&export);
    let out =
        convert_zones_for_test(&export, &dir, &numbering, &client_zones, &kept, &BTreeSet::new()).unwrap();

    let z10 = &out.zone_servers[&10];
    assert_eq!(z10.warps[4].to_position, [999.0, 0.0, -16.0]);
    assert!(out.report.warnings.iter().any(|warning| warning.reason.contains(
        "event 2001 destination (999, -16) in zone 10 outside client terrain/zone; height defaulted to 0"
    )));
    // Warp 0: warp-list id 2001; Warps 1..=3: event 1001 (1001, 110_011, 110_012); Warps 4..=5: event 2001 (120_010, 120_011)
    let summary: Vec<(u32, usize)> = z10
        .warps
        .iter()
        .map(|w| {
            let rects = match &w.trigger {
                Some(WarpTrigger::Rects { rects }) => rects.len(),
                _ => 0,
            };
            (w.id, rects)
        })
        .collect();
    assert_eq!(
        summary,
        vec![
            (2001, 0),
            (1001, 256),
            (110_011, 256),
            (110_012, 8),
            (120_010, 256),
            (120_011, 4),
        ]
    );
}

/// SVD-147 (Q-2648): a zone whose map is found nowhere but whose client zone is converted keeps its spawns, with no
/// walk grid and no zone event tiles, and is reported; a zone with neither map nor client zone stays unconverted.
#[test]
fn svd_147_a_zone_without_a_server_map_keeps_its_spawns() {
    let temp = tempfile::tempdir().unwrap();
    let n = 33usize;
    let unit = 4.0_f32;
    let terrain = build_synthetic_terrain(n, unit, |_, _| 1.0);
    let zone = build_synthetic_zone(n, unit, "zones/good.csterrain", Vec::new(), Vec::new());
    let mut good_smd = SyntheticSmd::new(n, unit);
    for vz in 0..n {
        for vx in 0..n {
            good_smd.set_height(vx, vz, 1.0);
        }
    }
    let dir = temp.path().join("export");
    write_synthetic_export(
        &dir,
        &["1,good.smd,400,400", "2,gone.smd,400,400", "3,gone3.smd,400,400"],
        &[
            "1,100,1,0,0,0,0,4,4,8,8,0,0,0,0,1,30,0,",
            "2,100,1,0,0,0,0,4,4,8,8,0,0,0,0,2,30,0,",
            "3,100,1,0,0,0,0,4,4,8,8,0,0,0,0,1,30,0,",
        ],
        &["2,1001,1,1,4,4"],
        &[
            "1,4,4,2,2,4,4,2,2,4,4,2,2,4,4,2,2",
            "2,4,4,2,2,4,4,2,2,4,4,2,2,4,4,2,2",
        ],
        &["100,100,100,0,1,0,0,10,50,100,10,50,50,10,1500,2,5,2000,0,0,0,0,100,3,10,20,0"],
        &[],
        &[("good.smd", good_smd.to_bytes())],
    );

    let export = ServerExport::open(&dir, None).unwrap();
    let kept_rows: Vec<usize> = export.tables["ZONE_INFO"]
        .rows
        .iter()
        .map(|row| row.line)
        .collect();
    assert_eq!(kept_rows, [2, 3, 4]);
    let numbering = ZoneNumbering::new([10, 20]);
    let client = ClientZoneData {
        zone: &zone,
        terrain: &terrain,
    };
    let client_zones = BTreeMap::from([(10, client), (20, client)]);
    let kept = kept_template_keys(&export);
    let out =
        convert_zones_for_test(&export, &dir, &numbering, &client_zones, &kept, &BTreeSet::new()).unwrap();

    assert!(out.zone_servers.contains_key(&10));
    let z20 = &out.zone_servers[&20];
    assert_eq!(z20.spawns.len(), 1);
    assert_eq!(z20.spawns[0].count, 2);
    assert!(z20.warps.is_empty() && z20.binds.is_empty() && z20.objects.is_empty());
    let asset = out
        .assets
        .iter()
        .find(|asset| asset.id.as_str() == "zones/20.cszsrv")
        .expect("zone 20 is written");
    let doc: toml::Table = toml::from_str(std::str::from_utf8(&asset.bytes).unwrap()).unwrap();
    assert!(!doc.contains_key("walk_grid"), "{doc:?}");
    assert!(!out.zone_servers.contains_key(&30));

    let r = &out.report;
    assert_eq!(r.smd_failed, 0);
    assert!(r.failed_maps.is_empty(), "{:?}", r.failed_maps);
    let unmapped: Vec<(u16, u16, &str)> = r
        .no_server_map
        .iter()
        .map(|zone| (zone.stock_zone, zone.cs_zone, zone.map.as_str()))
        .collect();
    assert_eq!(unmapped, [(2, 20, "gone.smd")]);
    assert!(r.warnings.iter().any(|warning| {
        warning.cs_zone == Some(20)
            && warning
                .reason
                .starts_with("SVD-147 (Q-2648): zone 2 has no server map")
    }));
    assert_eq!(
        r.unconverted_zones
            .iter()
            .map(|zone| zone.stock_zone)
            .collect::<Vec<_>>(),
        [3]
    );
    assert!(r.skipped_events.iter().any(|event| event.stock_zone == 2
        && event.event_num == 1001
        && event.reason.starts_with("SVD-147")));
    assert!(r.skipped_spawns.iter().any(|spawn| spawn.stock_zone == 3));
    assert!(!r.ground_comparisons.contains_key(&20));
}

#[test]
fn svd_116_failed_and_unused_map_files() {
    let temp = tempfile::tempdir().unwrap();
    let n = 33usize;
    let unit = 4.0_f32;
    let terrain = build_synthetic_terrain(n, unit, |_, _| 1.0);
    let zone = build_synthetic_zone(n, unit, "zones/good.csterrain", Vec::new(), Vec::new());

    let mut good_smd = SyntheticSmd::new(n, unit);
    for vz in 0..n {
        for vx in 0..n {
            good_smd.set_height(vx, vz, 1.0);
        }
    }
    let bad_smd = vec![0u8; 12]; // truncated corrupt .smd
    let orphan_smd = SyntheticSmd::new(n, unit).to_bytes();

    let dir = temp.path().join("export");
    write_synthetic_export(
        &dir,
        &["1,good.smd,400,400", "2,bad.smd,400,400"],
        &[
            "1,100,1,0,0,0,0,4,4,8,8,0,0,0,0,1,30,0,",
            "2,100,1,0,0,0,0,4,4,8,8,0,0,0,0,1,30,0,",
        ],
        &["2,1001,1,1,4,4"],
        &[
            "1,4,4,2,2,4,4,2,2,4,4,2,2,4,4,2,2",
            "2,4,4,2,2,4,4,2,2,4,4,2,2,4,4,2,2",
        ],
        &["100,100,100,0,1,0,0,10,50,100,10,50,50,10,1500,2,5,2000,0,0,0,0,100,3,10,20,0"],
        &[],
        &[
            ("good.smd", good_smd.to_bytes()),
            ("bad.smd", bad_smd),
            ("orphan.smd", orphan_smd),
            ("broken_orphan.smd", vec![0]),
            ("1.evt", b"EVENT 10\r\n  E RETURN\r\nEND\r\n".to_vec()),
            ("2.evt", b"EVENT 5\r\nEND\r\nEVENT 5\r\nEND\r\n".to_vec()),
            ("999.evt", b"EVENT 1\r\nEND\r\n".to_vec()),
        ],
    );

    let export = ServerExport::open(&dir, None).unwrap();
    let numbering = ZoneNumbering::new([10, 20]);
    let client_zones = BTreeMap::from([
        (
            10,
            ClientZoneData {
                zone: &zone,
                terrain: &terrain,
            },
        ),
        (
            20,
            ClientZoneData {
                zone: &zone,
                terrain: &terrain,
            },
        ),
    ]);
    let kept = kept_template_keys(&export);
    let out =
        convert_zones_for_test(&export, &dir, &numbering, &client_zones, &kept, &BTreeSet::new()).unwrap();

    // Zone 10 emitted, zone 20 gets NO server data (bad.smd failed).
    assert!(out.zone_servers.contains_key(&10));
    assert!(!out.zone_servers.contains_key(&20));
    assert!(!out.assets.iter().any(|a| a.id.as_str() == "zones/bad.cswalk"));
    assert!(!out.assets.iter().any(|a| a.id.as_str() == "zones/20.cszsrv"));

    let r = &out.report;
    assert_eq!(r.smd_parsed, 2);
    assert_eq!(r.smd_failed, 2);
    assert_eq!(r.evt_parsed, 2);
    assert_eq!(r.evt_failed, 1);
    assert_eq!(r.failed_maps.len(), 3);
    assert!(r.failed_maps.iter().any(|failure| {
        failure.file == Path::new("maps/broken_orphan.smd") && failure.affected_zones.is_empty()
    }));
    assert!(
        r.failed_maps
            .iter()
            .any(|f| f.file == Path::new("maps/bad.smd") && f.affected_zones == vec![2])
    );
    assert!(
        r.failed_maps
            .iter()
            .any(|f| f.file == Path::new("maps/2.evt") && f.affected_zones == vec![2])
    );

    assert_eq!(r.unused_maps.len(), 3);
    assert!(
        r.unused_maps
            .contains(&Path::new("maps/orphan.smd").to_path_buf())
    );
    assert!(r.unused_maps.contains(&Path::new("maps/999.evt").to_path_buf()));

    // Spawn and event for zone 2 skipped and reported!
    assert_eq!(r.spawns_emitted, 1);
    assert_eq!(r.skipped_spawns.len(), 1);
    assert_eq!(r.skipped_spawns[0].stock_zone, 2);
    assert_eq!(r.skipped_events.len(), 1);
    assert_eq!(r.skipped_events[0].stock_zone, 2);
}

#[test]
fn map_144_frontier_warps_and_map_257_double_point_tiles() {
    let temp = tempfile::tempdir().unwrap();
    let n = 33;
    let unit = 4.0;
    let terrain = build_synthetic_terrain(n, unit, |_, _| 3.0);
    let zone = build_synthetic_zone(
        n,
        unit,
        "zones/frontier.csterrain",
        vec![placed_object([8.0, 3.0, -8.0], 1, 5, 0)],
        Vec::new(),
    );
    let mut smd = SyntheticSmd::new(n, unit);
    smd.set_tile(2, 3, 40);
    smd.objects.push(MapObject {
        nation: 0,
        index: 1,
        kind: 5,
        controlled_number: 11,
        status: 1,
        x: 8.0,
        y: 3.0,
        z: 8.0,
    });
    smd.warps.push(Warp {
        id: 111,
        name: "Frontier".into(),
        announcement: String::new(),
        name_bytes: Vec::new(),
        announcement_bytes: Vec::new(),
        price: 0,
        destination_zone: 201,
        x: 4.0,
        y: 3.0,
        z: 4.0,
        radius: 0.0,
        nation: 0,
    });

    for (case, separate, client_201, frontier) in [
        ("stock", false, false, 710),
        ("client_only", false, true, 710),
        ("separate", true, true, 2010),
    ] {
        let dir = temp.path().join(case);
        let mut rows = vec!["1,shared.smd,0,0", "71,shared.smd,0,0"];
        if separate {
            rows.push("201,shared.smd,0,0");
        }
        write_synthetic_export(
            &dir,
            &rows,
            &[],
            &["1,40,1,201,8,8"],
            &[
                "1,10,10,2,2,10,10,2,2,10,10,2,2,10,10,2,2",
                "2,10,10,2,2,10,10,2,2,10,10,2,2,10,10,2,2",
            ],
            &[],
            &[],
            &[("shared.smd", smd.to_bytes())],
        );
        let export = ServerExport::open(&dir, None).unwrap();
        let zones = [10, 710].into_iter().chain(client_201.then_some(2010));
        let numbering = ZoneNumbering::new(zones.clone());
        let client_zones = zones
            .map(|id| {
                (
                    id as u16,
                    ClientZoneData {
                        zone: &zone,
                        terrain: &terrain,
                    },
                )
            })
            .collect();
        let out = convert_zones_for_test(
            &export,
            &dir,
            &numbering,
            &client_zones,
            &BTreeSet::new(),
            &BTreeSet::new(),
        )
        .unwrap();
        assert_eq!(out.frontier_zone, Some(frontier));
        let home = &out.zone_servers[&10];
        assert_eq!(home.warps.len(), 2);
        assert_eq!(home.warps[0].to_zone, frontier);
        assert_eq!(home.warps[1].to_zone, frontier);
        assert_eq!(home.warps[1].to_position, [8.0, 3.0, -8.0]);
        assert_eq!(out.zone_servers[&710].warps.len(), 1);
        assert_eq!(
            out.double_point_tiles,
            out.zone_servers
                .keys()
                .map(|&id| [u32::from(id), 2, 3])
                .collect::<Vec<_>>(),
        );
    }
}

/// MAP-144 (ZON-101, WLD-110; Q-1604): each PvP tile value's tiles merge into rectangles as tile events do and become
/// `[[area]]` entries with code 9000 + (v mod 1000) + 100 × (v div 1000), in the value order 30, 31, 32, 34, 1002,
/// 1011, 1012, 2002; a written code that an `AREA` row of the client zone also uses is reported. Read back by the
/// pinned `.cszsrv` reader.
#[test]
fn map_144_pvp_tile_areas_q_1604() {
    use cs_formats::zone::{Area, AreaAction, AreaShape, Rect};

    let temp = tempfile::tempdir().unwrap();
    let n = 33;
    let unit = 4.0;
    let terrain = build_synthetic_terrain(n, unit, |_, _| 3.0);
    let mut zone = build_synthetic_zone(n, unit, "zones/pvp.csterrain", Vec::new(), Vec::new());
    for code in [9102, 9031] {
        zone.areas.push(Area {
            shape: AreaShape::Rectangle(Rect {
                min: [0.0, -8.0],
                max: [8.0, 0.0],
            }),
            action: AreaAction::None,
            code,
            colour: 0,
            timing: [0.0; 3],
            keep_effect: false,
            text: String::new(),
        });
    }
    let mut smd = SyntheticSmd::new(n, unit);
    for (tx, tz) in [(2, 3), (3, 3), (2, 4), (3, 4)] {
        smd.set_tile(tx, tz, 30);
    }
    smd.set_tile(10, 10, 1002);
    smd.set_tile(5, 5, 2002);
    smd.set_tile(7, 5, 2002);
    // Not a PvP tile value.
    smd.set_tile(12, 12, 33);
    let dir = temp.path().join("export");
    write_synthetic_export(
        &dir,
        &["1,pvp.smd,0,0"],
        &[],
        &[],
        &[
            "1,10,10,2,2,10,10,2,2,10,10,2,2,10,10,2,2",
            "2,10,10,2,2,10,10,2,2,10,10,2,2,10,10,2,2",
        ],
        &[],
        &[],
        &[("pvp.smd", smd.to_bytes())],
    );
    let export = ServerExport::open(&dir, None).unwrap();
    let numbering = ZoneNumbering::new([10]);
    let client_zones = BTreeMap::from([(
        10_u16,
        ClientZoneData {
            zone: &zone,
            terrain: &terrain,
        },
    )]);
    let out = convert_zones_for_test(
        &export,
        &dir,
        &numbering,
        &client_zones,
        &BTreeSet::new(),
        &BTreeSet::new(),
    )
    .unwrap();
    let areas: Vec<_> = out.zone_servers[&10]
        .areas
        .iter()
        .map(|area| (area.code, area.rect))
        .collect();
    assert_eq!(
        areas,
        [
            (9030, [8.0, -20.0, 16.0, -12.0]),
            (9102, [40.0, -44.0, 44.0, -40.0]),
            (9202, [20.0, -24.0, 24.0, -20.0]),
            (9202, [28.0, -24.0, 32.0, -20.0]),
        ]
    );
    let reported: Vec<_> = out
        .report
        .warnings
        .iter()
        .filter(|warning| warning.reason.starts_with("MAP-144: PvP tile area code"))
        .map(|warning| (warning.cs_zone, warning.reason.as_str()))
        .collect();
    assert_eq!(
        reported,
        [(
            Some(10),
            "MAP-144: PvP tile area code 9102 is also a client AREA code"
        )]
    );
    // The written `.cszsrv` carries the areas, read back by the pinned reader.
    let asset = out
        .assets
        .iter()
        .find(|asset| asset.id.as_str() == "zones/10.cszsrv")
        .unwrap();
    assert_eq!(
        ZoneServer::from_slice(&asset.bytes).unwrap().areas,
        out.zone_servers[&10].areas
    );
}

/// MAP-144, MAP-553, MAP-255 (Q-1574). Objects pair with their records by event id: a record is paired however far
/// its shape lies (the town's lie 2.8–4.3 m off, a bind 8.5 m), only with a shape of its own kind, and a record whose
/// index no shape carries is reported and skipped. A warp group takes the lowest paired index; a gate carries its
/// record's nation. Spawn heading: byDirection ≠ 0 → MAP-203 of 2 × byDirection, else π for a still template, else
/// random.
#[test]
fn map_144_553_255_objects_pair_by_event_id_and_still_spawns_face_yaw_0_q_1574() {
    use cs_formats::zone_server::ObjectService;
    use std::f32::consts::{FRAC_PI_2, PI};

    let temp = tempfile::tempdir().unwrap();
    let n = 33;
    let unit = 4.0;
    let terrain = build_synthetic_terrain(n, unit, |_, _| 3.0);
    let zone = build_synthetic_zone(
        n,
        unit,
        "zones/town.csterrain",
        vec![
            placed_object([104.26, 3.0, -100.0], 4014, 5, 0),
            placed_object([60.0, 3.0, -63.71], 4013, 5, 0),
            // Another kind carries 4020: no pairing.
            placed_object([24.0, 3.0, -24.0], 4020, 7, 0),
            placed_object([22.78, 3.0, -20.0], 5001, 0, 0),
            placed_object([48.5, 3.0, -40.0], 102, 7, 0),
        ],
        Vec::new(),
    );
    let mut smd = SyntheticSmd::new(n, unit);
    for vz in 0..n {
        for vx in 0..n {
            smd.set_height(vx, vz, 3.0);
        }
    }
    let record = |index: i16, kind: i16, nation: i32, group: i16, [x, z]: [f32; 2]| MapObject {
        nation,
        index,
        kind,
        controlled_number: group,
        status: 1,
        x,
        y: 3.0,
        z,
    };
    smd.objects.extend([
        record(4014, 5, 1, 211, [100.0, 100.0]),
        record(4013, 5, 2, 212, [60.0, 60.0]),
        // Group 211's lower index has no shape: the group keeps 4014.
        record(4012, 5, 1, 211, [90.0, 90.0]),
        record(4020, 5, 1, 213, [24.0, 24.0]),
        record(5001, 0, 0, 0, [20.0, 20.0]),
        record(102, 7, 1, 0, [40.0, 40.0]),
    ]);
    let warp = |id: i16| Warp {
        id,
        name: String::new(),
        announcement: String::new(),
        name_bytes: Vec::new(),
        announcement_bytes: Vec::new(),
        price: 0,
        destination_zone: 1,
        x: 8.0,
        y: 3.0,
        z: 8.0,
        radius: 0.0,
        nation: 0,
    };
    smd.warps.extend([warp(2111), warp(2117), warp(2121), warp(2131)]);

    let dir = temp.path().join("export");
    let monster = |sid: u32| {
        format!("{sid},{sid},100,0,1,0,0,10,50,100,10,50,50,10,1500,2,5,2000,0,0,0,0,100,3,10,20,0")
    };
    write_synthetic_export(
        &dir,
        &["1,town.smd,400,400"],
        &[],
        &[],
        &[
            "1,10,10,2,2,10,10,2,2,10,10,2,2,10,10,2,2",
            "2,10,10,2,2,10,10,2,2,10,10,2,2,10,10,2,2",
        ],
        &[&monster(100), &monster(101)],
        &[&monster(301)],
        &[("town.smd", smd.to_bytes())],
    );
    // The spawn table with its direction byte (51k §1.4 column 18).
    write_csv(
        &dir.join("K_NPCPOS.csv"),
        "ZoneID,NpcID,ActType,RegenType,DungeonFamily,SpecialType,TrapNumber,LeftX,TopZ,RightX,BottomZ,LimitMinZ,LimitMinX,LimitMaxX,LimitMaxZ,NumNPC,RegTime,byDirection,DotCnt,path",
        &[
            "1,100,0,0,0,0,0,4,4,8,8,0,0,0,0,1,30,45,0,",
            "1,100,0,0,0,0,0,4,4,8,8,0,0,0,0,1,30,0,0,",
            "1,101,0,0,0,0,0,4,4,8,8,0,0,0,0,1,30,0,0,",
            "1,301,100,0,0,0,0,4,4,8,8,0,0,0,0,1,30,0,0,",
            "1,301,100,0,0,0,0,4,4,8,8,0,0,0,0,1,30,45,0,",
        ],
    );
    let export = ServerExport::open(&dir, None).unwrap();
    let numbering = ZoneNumbering::new([10]);
    let client_zones = BTreeMap::from([(
        10,
        ClientZoneData {
            zone: &zone,
            terrain: &terrain,
        },
    )]);
    let kept = kept_template_keys(&export);
    let still = BTreeSet::from([101, 100_301]);
    let out = convert_zones_for_test(&export, &dir, &numbering, &client_zones, &kept, &still).unwrap();
    let z10 = &out.zone_servers[&10];

    // Objects: the far records pair by id, the gates with their nation; record 5001 makes no object (MAP-553,
    // Q-1610: its object NPC opens the anvil menu).
    assert_eq!(
        z10.objects
            .iter()
            .map(|object| (object.event_id, object.service, object.nation, object.bind))
            .collect::<Vec<_>>(),
        [
            (102, ObjectService::Bind, 1, Some(102)),
            (4013, ObjectService::Warp, 2, None),
            (4014, ObjectService::Warp, 1, None),
        ]
    );
    assert_eq!(z10.objects[2].position, [100.0, 3.0, -100.0]);
    // The kind-7 record 8.5 m from its shape still makes its bind.
    assert_eq!(
        z10.binds
            .iter()
            .map(|bind| (bind.id, bind.nation))
            .collect::<Vec<_>>(),
        [(102, 1)]
    );
    // Warps: groups 211 and 212 trigger on 4014 and 4013; group 213 (4020 has only a kind-7 shape) is dropped.
    assert_eq!(
        z10.warps
            .iter()
            .map(|warp| (warp.id, warp.trigger.clone()))
            .collect::<Vec<_>>(),
        [
            (2111, Some(WarpTrigger::Object { object: 4014 })),
            (2117, Some(WarpTrigger::Object { object: 4014 })),
            (2121, Some(WarpTrigger::Object { object: 4013 })),
        ]
    );
    let r = &out.report;
    assert_eq!(r.dropped_warp_groups.len(), 1);
    assert_eq!(
        (
            r.dropped_warp_groups[0].group,
            r.dropped_warp_groups[0].warps_dropped
        ),
        (213, 1)
    );
    // A record whose index no shape of its kind carries is reported.
    for (index, kind) in [(4012, 5), (4020, 5)] {
        let reason = format!(
            "MAP-553: map object {index} (kind {kind}) has no placed object of its kind with that event id; service skipped"
        );
        assert!(
            r.warnings.iter().any(|warning| warning.reason == reason),
            "{reason}"
        );
    }

    // Spawn headings in row order.
    let headings: Vec<_> = z10.spawns.iter().map(|spawn| spawn.heading).collect();
    let [direction, random, still_monster, still_npc, still_direction] = headings.as_slice() else {
        panic!("{headings:?}")
    };
    let radians = |heading: &SpawnHeading| match heading {
        SpawnHeading::Radians(radians) => *radians,
        SpawnHeading::Random => panic!("random"),
    };
    assert!((radians(direction) - FRAC_PI_2).abs() < 1e-6);
    assert_eq!(*random, SpawnHeading::Random);
    assert_eq!(*still_monster, SpawnHeading::Radians(PI));
    assert_eq!(*still_npc, SpawnHeading::Radians(PI));
    assert!((radians(still_direction) - FRAC_PI_2).abs() < 1e-6);
}

/// MAP-553, MAP-256, MAP-633, T-CONV-03 (Q-1610, Q-1611, Q-1623). Each record of kind 1, 2, 3, 6, 8 or 9 whose index
/// is a `K_NPC` `sSid` becomes one spawn of template 100,000 + index at the record's point (y from the ground), count
/// 1, `stand`, `respawn` 10,000 s, `always`, placement default, heading π, `zone_object` = its `sPid` (here its paired
/// event id); a record no shape of its kind carries is
/// reported and skipped. Record 5001 makes no `[[object]]`. Gate switches start open. A `K_NPCPOS` spawn whose
/// template id a shape names as its controlled number (211) never links. The stock form (zones 210 and 610) is
/// checked on the converted output.
#[test]
fn map_553_256_633_object_npcs_spawn_and_link_by_event_id_q_1610_q_1611() {
    use std::f32::consts::PI;

    let temp = tempfile::tempdir().unwrap();
    let n = 33;
    let unit = 4.0;
    let terrain = build_synthetic_terrain(n, unit, |_, _| 3.0);
    let zone = build_synthetic_zone(
        n,
        unit,
        "zones/war.csterrain",
        vec![
            placed_object([40.0, 3.0, -40.0], 1300, 1, 0),
            // The lever's shape names its gate 1300 as its controlled number.
            placed_object([44.0, 3.0, -40.0], 2300, 3, 1300),
            placed_object([81.39, 3.0, -60.695], 5001, 9, 0),
            // A shape whose controlled number is the K_NPCPOS template 211.
            placed_object([20.0, 3.0, -20.0], 4000, 5, 211),
        ],
        Vec::new(),
    );
    let mut smd = SyntheticSmd::new(n, unit);
    for vz in 0..n {
        for vx in 0..n {
            smd.set_height(vx, vz, 3.0);
        }
    }
    let record = |index: i16, kind: i16, controlled_number: i16, [x, z]: [f32; 2]| MapObject {
        nation: 0,
        index,
        kind,
        controlled_number,
        status: 1,
        x,
        y: 9.0,
        z,
    };
    smd.objects.extend([
        record(1300, 1, 0, [40.0, 40.0]),
        record(2300, 3, 1300, [44.0, 40.0]),
        record(5001, 9, 0, [81.389, 60.695]),
        // No shape of kind 2 carries 1301: reported and skipped.
        record(1301, 2, 0, [48.0, 40.0]),
        // 1302 is no K_NPC id: no object NPC.
        record(1302, 1, 0, [52.0, 40.0]),
    ]);

    let dir = temp.path().join("export");
    let npc = |sid: u32, kind: u32| {
        format!("{sid},{sid},100,0,0,{kind},0,1,0,100,0,0,0,0,1000,0,0,1000,0,0,0,0,100,1,1,1,0")
    };
    write_synthetic_export(
        &dir,
        &["101,war.smd,400,400"],
        &["101,211,100,0,0,0,0,20,20,24,24,0,0,0,0,1,30,0,"],
        &[],
        &[],
        &[],
        &[
            &npc(211, 21),
            &npc(1300, 50),
            &npc(1301, 51),
            &npc(2300, 0),
            &npc(5001, 24),
        ],
        &[("war.smd", smd.to_bytes())],
    );
    let export = ServerExport::open(&dir, None).unwrap();
    let numbering = ZoneNumbering::new([610]);
    let client_zones = BTreeMap::from([(
        610,
        ClientZoneData {
            zone: &zone,
            terrain: &terrain,
        },
    )]);
    let kept = kept_template_keys(&export);
    let out =
        convert_zones_for_test(&export, &dir, &numbering, &client_zones, &kept, &BTreeSet::new()).unwrap();
    let server = &out.zone_servers[&610];

    // The K_NPCPOS spawn first, unlinked; then the object NPCs in record order, each linked to its own event id
    // (gate 101300 to 1300, never to the lever shape 2300 that names it).
    let spawns: Vec<_> = server
        .spawns
        .iter()
        .map(|spawn| (spawn.template, spawn.zone_object))
        .collect();
    assert_eq!(
        spawns,
        [
            (100_211, None),
            (101_300, Some(1300)),
            (102_300, Some(2300)),
            (105_001, Some(5001)),
        ]
    );
    let anvil = &server.spawns[3];
    assert_eq!(anvil.position, Some([81.389, 3.0, -60.695]));
    assert_eq!(anvil.area, None);
    assert_eq!(anvil.count, 1);
    assert_eq!(anvil.movement, SpawnMove::Stand);
    assert_eq!(anvil.respawn_mode, RespawnMode::Always);
    assert_eq!(anvil.heading, SpawnHeading::Radians(PI));
    // Q-1623: every object NPC respawns after 10,000 s; placement stays default.
    for spawn in &server.spawns[1..] {
        assert_eq!(spawn.respawn, 10_000.0, "{}", spawn.template);
        assert_eq!(spawn.placement, SpawnPlacement::default(), "{}", spawn.template);
    }
    assert_eq!(server.spawns[1].position, Some([40.0, 3.0, -40.0]));
    // No `[[object]]` for 5001; the lever's switch names its gate and starts open (gate NPC type 50).
    assert!(server.objects.iter().all(|object| object.event_id != 5001));
    assert_eq!(server.switches.len(), 1);
    assert_eq!(
        (
            server.switches[0].object,
            server.switches[0].gate,
            server.switches[0].open
        ),
        (2300, Some(1300), true)
    );

    let r = &out.report;
    assert_eq!((r.spawns_emitted, r.object_npc_spawns), (1, 3));
    assert_eq!(
        out.object_npc_templates,
        BTreeSet::from([101_300, 102_300, 105_001])
    );
    let reason = "MAP-553: map object 1301 (kind 2) has no placed object of its kind with that event id; object NPC skipped";
    assert!(r.warnings.iter().any(|warning| warning.reason == reason));

    // MAP-266: the K_NPCPOS spawns still mirror their rows; the object NPCs have none.
    let check = check_spawns(&export, &numbering, &kept, &BTreeSet::new(), &out.zone_servers).unwrap();
    assert_eq!((check.checked_spawns, check.mismatches), (1, 0));
}

/// MAP-553, MAP-256 (Q-1623). An object NPC links by its template's `sPid`, not by its record's index e: template
/// 101,300 (`sPid` 1400) links to the shape with event id 1400 and is reported. Template 101,310 (`sPid` 1500, which
/// no shape carries) is reported and spawns unlinked. Both still respawn after 10,000 s.
#[test]
fn map_553_256_object_npcs_link_by_spid_q_1623() {
    let temp = tempfile::tempdir().unwrap();
    let n = 33;
    let unit = 4.0;
    let terrain = build_synthetic_terrain(n, unit, |_, _| 3.0);
    let zone = build_synthetic_zone(
        n,
        unit,
        "zones/war.csterrain",
        vec![
            placed_object([40.0, 3.0, -40.0], 1300, 1, 0),
            placed_object([60.0, 3.0, -40.0], 1400, 9, 0),
            placed_object([48.0, 3.0, -40.0], 1310, 2, 0),
        ],
        Vec::new(),
    );
    let mut smd = SyntheticSmd::new(n, unit);
    for vz in 0..n {
        for vx in 0..n {
            smd.set_height(vx, vz, 3.0);
        }
    }
    let record = |index: i16, kind: i16, [x, z]: [f32; 2]| MapObject {
        nation: 0,
        index,
        kind,
        controlled_number: 0,
        status: 1,
        x,
        y: 9.0,
        z,
    };
    smd.objects
        .extend([record(1300, 1, [40.0, 40.0]), record(1310, 2, [48.0, 40.0])]);

    let dir = temp.path().join("export");
    let npc = |sid: u32, pid: u32| {
        format!("{sid},{pid},100,0,0,50,0,1,0,100,0,0,0,0,1000,0,0,1000,0,0,0,0,100,1,1,1,0")
    };
    write_synthetic_export(
        &dir,
        &["101,war.smd,400,400"],
        &[],
        &[],
        &[],
        &[],
        &[&npc(1300, 1400), &npc(1310, 1500)],
        &[("war.smd", smd.to_bytes())],
    );
    let export = ServerExport::open(&dir, None).unwrap();
    let numbering = ZoneNumbering::new([610]);
    let client_zones = BTreeMap::from([(
        610,
        ClientZoneData {
            zone: &zone,
            terrain: &terrain,
        },
    )]);
    let kept = kept_template_keys(&export);
    let out =
        convert_zones_for_test(&export, &dir, &numbering, &client_zones, &kept, &BTreeSet::new()).unwrap();
    let server = &out.zone_servers[&610];

    let spawns: Vec<_> = server
        .spawns
        .iter()
        .map(|spawn| (spawn.template, spawn.zone_object, spawn.respawn))
        .collect();
    assert_eq!(
        spawns,
        [(101_300, Some(1400), 10_000.0), (101_310, None, 10_000.0)]
    );
    let r = &out.report;
    assert_eq!((r.spawns_emitted, r.object_npc_spawns), (0, 2));
    let reasons: Vec<_> = r
        .warnings
        .iter()
        .filter(|warning| warning.reason.starts_with("MAP-256"))
        .map(|warning| (warning.cs_zone, warning.reason.as_str()))
        .collect();
    assert_eq!(
        reasons,
        [
            (
                Some(610),
                "MAP-256: object NPC template 101300 has sPid 1400, not its record's event id 1300; linked to 1400"
            ),
            (
                Some(610),
                "MAP-256: object NPC template 101310 has sPid 1500, not its record's event id 1310; no placed object has event id 1500, not linked"
            ),
        ]
    );
}

/// MAP-144, MAP-553, 51r §2.7 (Q-1614). A bind record of nation 3 (the dungeon binds, which the stock server lets
/// anyone use) is converted as nation 0: its `[[object]]` has `nation` 0 and it makes one `[[bind]]` per nation 1
/// and 2, for kind 0 and kind 7 alike. The stock form (zone 320) is checked on the converted output.
#[test]
fn map_144_553_nation_3_binds_are_anyones_q_1614() {
    use cs_formats::zone_server::ObjectService;

    let temp = tempfile::tempdir().unwrap();
    let n = 33;
    let unit = 4.0;
    let terrain = build_synthetic_terrain(n, unit, |_, _| 3.0);
    let zone = build_synthetic_zone(
        n,
        unit,
        "zones/dungeon.csterrain",
        vec![
            placed_object([20.0, 3.0, -20.0], 301, 0, 0),
            placed_object([40.0, 3.0, -40.0], 302, 7, 0),
        ],
        Vec::new(),
    );
    let mut smd = SyntheticSmd::new(n, unit);
    for (index, kind, [x, z]) in [(301, 0, [20.0, 20.0]), (302, 7, [40.0, 40.0])] {
        smd.objects.push(MapObject {
            nation: 3,
            index,
            kind,
            controlled_number: 0,
            status: 1,
            x,
            y: 3.0,
            z,
        });
    }
    let dir = temp.path().join("export");
    write_synthetic_export(
        &dir,
        &["32,dungeon.smd,400,400"],
        &[],
        &[],
        &[],
        &[],
        &[],
        &[("dungeon.smd", smd.to_bytes())],
    );
    let export = ServerExport::open(&dir, None).unwrap();
    let numbering = ZoneNumbering::new([320]);
    let client_zones = BTreeMap::from([(
        320,
        ClientZoneData {
            zone: &zone,
            terrain: &terrain,
        },
    )]);
    let out = convert_zones_for_test(
        &export,
        &dir,
        &numbering,
        &client_zones,
        &BTreeSet::new(),
        &BTreeSet::new(),
    )
    .unwrap();
    let server = &out.zone_servers[&320];
    assert_eq!(
        server
            .objects
            .iter()
            .map(|object| (object.event_id, object.service, object.nation, object.bind))
            .collect::<Vec<_>>(),
        [
            (301, ObjectService::Bind, 0, Some(301)),
            (302, ObjectService::Bind, 0, Some(302)),
        ]
    );
    assert_eq!(
        server
            .binds
            .iter()
            .map(|bind| (bind.id, bind.nation))
            .collect::<Vec<_>>(),
        [(301, 1), (301, 2), (302, 1), (302, 2)]
    );
}

/// SVD-112 (Q-1836, Q-2652): in server data from any source, `K_NPCPOS` rows of ActType 4 (a monster) and 104 (an NPC)
/// place stationary spawns.
#[test]
fn svd_112_move_type_4_spawns_stand_q_1836() {
    let temp = tempfile::tempdir().unwrap();
    let n = 33;
    let unit = 4.0;
    let terrain = build_synthetic_terrain(n, unit, |_, _| 3.0);
    let zone = build_synthetic_zone(n, unit, "zones/stand.csterrain", Vec::new(), Vec::new());
    let dir = temp.path().join("export");
    write_synthetic_export(
        &dir,
        &["1,stand.smd,0,0"],
        &[
            "1,100,4,0,0,0,0,4,4,8,8,0,0,0,0,1,30,0,",
            "1,301,104,0,0,0,0,12,12,16,16,0,0,0,0,2,30,0,",
            "1,100,1,0,0,0,0,20,20,24,24,0,0,0,0,1,30,0,",
        ],
        &[],
        &[
            "1,10,10,2,2,10,10,2,2,10,10,2,2,10,10,2,2",
            "2,10,10,2,2,10,10,2,2,10,10,2,2,10,10,2,2",
        ],
        &["100,100,100,0,1,0,0,10,50,100,10,50,50,10,1500,2,5,2000,0,0,0,0,100,3,10,20,0"],
        &["301,301,100,3,0,21,0,50,0,1000,50,50,50,50,1500,2,5,2000,0,0,0,0,100,3,10,20,0"],
        &[("stand.smd", SyntheticSmd::new(n, unit).to_bytes())],
    );
    let numbering = ZoneNumbering::new([10]);
    let client_zones = BTreeMap::from([(
        10_u16,
        ClientZoneData {
            zone: &zone,
            terrain: &terrain,
        },
    )]);
    let spawns = |export: &ServerExport| {
        let kept = kept_template_keys(export);
        let out =
            convert_zones_for_test(export, &dir, &numbering, &client_zones, &kept, &BTreeSet::new()).unwrap();
        out.zone_servers[&10]
            .spawns
            .iter()
            .map(|spawn| (spawn.template, spawn.movement, spawn.count))
            .collect::<Vec<_>>()
    };

    let export = ServerExport::open(&dir, None).unwrap();
    assert_eq!(
        spawns(&export),
        [
            (100, SpawnMove::Stand, 1),
            (100_301, SpawnMove::Stand, 2),
            (100, SpawnMove::Wander, 1)
        ]
    );
}

/// MAP-900 (Q-2652): `K_NPCPOS.Room` becomes the spawn's `room`, unchanged, whatever `DungeonFamily` holds (which gives
/// `confine` only); above 250 the row is skipped and reported. SVD-112 (Q-2652): a path move without a valid path
/// stands.
#[test]
fn map_900_spawn_rooms_and_pathless_moves_q_2652() {
    let temp = tempfile::tempdir().unwrap();
    let n = 33;
    let unit = 4.0;
    let terrain = build_synthetic_terrain(n, unit, |_, _| 3.0);
    let zone = build_synthetic_zone(n, unit, "zones/rooms.csterrain", Vec::new(), Vec::new());
    let dir = temp.path().join("export");
    write_synthetic_export(
        &dir,
        &["1,rooms.smd,0,0"],
        &[],
        &[],
        &[
            "1,10,10,2,2,10,10,2,2,10,10,2,2,10,10,2,2",
            "2,10,10,2,2,10,10,2,2,10,10,2,2,10,10,2,2",
        ],
        &["100,100,100,0,1,0,0,10,50,100,10,50,50,10,1500,2,5,2000,0,0,0,0,100,3,10,20,0"],
        &[],
        &[("rooms.smd", SyntheticSmd::new(n, unit).to_bytes())],
    );
    write_csv(
        &dir.join("K_NPCPOS.csv"),
        "ZoneID,NpcID,ActType,RegenType,DungeonFamily,SpecialType,TrapNumber,LeftX,TopZ,RightX,BottomZ,LimitMinZ,\
         LimitMinX,LimitMaxX,LimitMaxZ,NumNPC,RegTime,DotCnt,path,Room",
        &[
            "1,100,1,0,0,0,0,4,4,8,8,0,0,0,0,1,30,0,,0",
            "1,100,1,0,3,0,0,12,12,16,16,10,10,20,20,1,30,0,,5",
            "1,100,1,0,0,0,0,20,20,24,24,0,0,0,0,1,30,0,,250",
            "1,100,1,0,0,0,0,20,20,24,24,0,0,0,0,1,30,0,,251",
            "1,100,2,0,0,0,0,20,20,24,24,0,0,0,0,1,30,1,,7",
        ],
    );
    let numbering = ZoneNumbering::new([10]);
    let client_zones = BTreeMap::from([(
        10_u16,
        ClientZoneData {
            zone: &zone,
            terrain: &terrain,
        },
    )]);
    let export = ServerExport::open(&dir, None).unwrap();
    let kept = kept_template_keys(&export);
    let out =
        convert_zones_for_test(&export, &dir, &numbering, &client_zones, &kept, &BTreeSet::new()).unwrap();
    let spawns: Vec<_> = out.zone_servers[&10]
        .spawns
        .iter()
        .map(|spawn| (spawn.room, spawn.movement, spawn.confine.is_some()))
        .collect();
    assert_eq!(
        spawns,
        [
            (0, SpawnMove::Wander, false),
            (5, SpawnMove::Wander, true),
            (250, SpawnMove::Wander, false),
            (7, SpawnMove::Stand, false),
        ]
    );
    let skipped: Vec<_> = out
        .report
        .skipped_spawns
        .iter()
        .map(|spawn| (spawn.line, spawn.reason.as_str()))
        .collect();
    assert_eq!(skipped, [(5, "MAP-900: Room 251 is above 250")]);
}

/// SVD-145 (Q-1995): a zone whose map the export lacks takes the other source's map of the same name, else the map the
/// other `ZONE_INFO` gives for its zone number, else none. Each taken map is read from the other folder, becomes the
/// zone's walk grid, and only its spawns must fall on it: one with no walkable tile in its area (blocked or outside the
/// grid), nor any within 12 m (Q-2662), is dropped and reported, while the own map's spawns are not checked, as before. The other folder's unused
/// maps are not reported. Without the other source, the same export reports no map sources, and its zones without a
/// map convert without one (SVD-147).
#[test]
fn svd_145_maps_from_another_source_and_spawns_off_their_walk_grid() {
    let temp = tempfile::tempdir().unwrap();
    let n = 33usize;
    let unit = 4.0_f32;
    let terrain = build_synthetic_terrain(n, unit, |_, _| 1.0);
    let zone = build_synthetic_zone(n, unit, "zones/flat.csterrain", Vec::new(), Vec::new());

    // The own map is blocked everywhere; its spawn stays (own maps are not checked).
    let mut own_smd = SyntheticSmd::new(n, unit);
    own_smd.tiles.fill(0);
    let named_smd = SyntheticSmd::new(n, unit);
    // The map taken by zone number is walkable only from tile x 16 on.
    let mut zone_smd = SyntheticSmd::new(n, unit);
    for tx in 0..16 {
        for tz in 0..n {
            zone_smd.set_tile(tx, tz, 0);
        }
    }

    let dir = temp.path().join("export");
    write_synthetic_export(
        &dir,
        &[
            "1,own.smd,400,400",
            "2,Named.smd,400,400",
            "3,old3.smd,400,400",
            "4,gone.smd,400,400",
        ],
        &[
            "1,100,1,0,0,0,0,4,4,8,8,0,0,0,0,1,30,0,",
            "2,100,1,0,0,0,0,4,4,8,8,0,0,0,0,1,30,0,",
            // Blocked tiles of the taken map.
            "3,100,1,0,0,0,0,4,4,8,8,0,0,0,0,1,30,0,",
            // Walkable tiles of the taken map.
            "3,100,1,0,0,0,0,100,4,104,8,0,0,0,0,1,30,0,",
            // Outside the taken map's grid.
            "3,100,1,0,0,0,0,1000,1000,1004,1004,0,0,0,0,1,30,0,",
            // Overlapping its first walkable column.
            "3,100,1,0,0,0,0,60,4,64,8,0,0,0,0,1,30,0,",
            "4,100,1,0,0,0,0,4,4,8,8,0,0,0,0,1,30,0,",
        ],
        &[],
        &[
            "1,4,4,2,2,4,4,2,2,4,4,2,2,4,4,2,2",
            "2,4,4,2,2,4,4,2,2,4,4,2,2,4,4,2,2",
        ],
        &["100,100,100,0,1,0,0,10,50,100,10,50,50,10,1500,2,5,2000,0,0,0,0,100,3,10,20,0"],
        &[],
        &[("own.smd", own_smd.to_bytes())],
    );
    // The other source: maps and ZONE_INFO, and a table that cannot be read, which is never opened.
    let other_dir = temp.path().join("other");
    fs::create_dir_all(other_dir.join("maps")).unwrap();
    fs::write(
        other_dir.join("export.toml"),
        "format = 1\nencoding = \"utf-8\"\nnull = \"\"\nrow_order = \"database\"\n",
    )
    .unwrap();
    write_csv(
        &other_dir.join("ZONE_INFO.csv"),
        "ZoneNo,strZoneName,InitX,InitZ",
        &["3,new3.smd,400,400", "9,named.smd,400,400"],
    );
    fs::write(other_dir.join("K_MONSTER.csv"), [0xff]).unwrap();
    for (name, smd) in [
        ("named.smd", &named_smd),
        ("new3.smd", &zone_smd),
        ("unused.smd", &named_smd),
    ] {
        fs::write(other_dir.join("maps").join(name), smd.to_bytes()).unwrap();
    }

    let numbering = ZoneNumbering::new([10, 20, 30, 40]);
    let client_zones: BTreeMap<u16, ClientZoneData<'_>> = [10, 20, 30, 40]
        .into_iter()
        .map(|id| {
            (
                id,
                ClientZoneData {
                    zone: &zone,
                    terrain: &terrain,
                },
            )
        })
        .collect();

    // Without the other source: only the own map's zone has a walk grid; the others convert without a server map
    // (SVD-147).
    let plain = ServerExport::open(&dir, None).unwrap();
    let kept = kept_template_keys(&plain);
    let before =
        convert_zones_for_test(&plain, &dir, &numbering, &client_zones, &kept, &BTreeSet::new()).unwrap();
    assert_eq!(
        before.zone_servers.keys().copied().collect::<Vec<_>>(),
        [10, 20, 30, 40]
    );
    let unmapped: Vec<u16> = before
        .report
        .no_server_map
        .iter()
        .map(|zone| zone.stock_zone)
        .collect();
    assert_eq!(unmapped, [2, 3, 4]);
    assert!(before.zone_servers[&20].walk_grid.is_none());
    assert!(before.report.zone_maps.is_empty());
    let json = serde_json::to_value(&before.report).unwrap();
    assert!(json.get("zone_maps").is_none());

    let other = OtherMaps::open(&other_dir).unwrap();
    let (export, maps) = ServerExport::open_with_maps(&dir, None, Some(other)).unwrap();
    let maps = maps.unwrap();
    let out = convert_zones_with_maps_for_test(
        &export,
        &dir,
        Some(&maps),
        &numbering,
        &client_zones,
        &kept,
        &BTreeSet::new(),
    )
    .unwrap();

    // Zone 4's map is found nowhere: it converts without one (SVD-147).
    assert_eq!(
        out.zone_servers.keys().copied().collect::<Vec<_>>(),
        [10, 20, 30, 40]
    );
    assert!(out.zone_servers[&40].walk_grid.is_none());
    let unmapped: Vec<u16> = out
        .report
        .no_server_map
        .iter()
        .map(|zone| zone.stock_zone)
        .collect();
    assert_eq!(unmapped, [4]);
    let ids: BTreeSet<&str> = out.assets.iter().map(|asset| asset.id.as_str()).collect();
    for id in ["zones/own.cswalk", "zones/named.cswalk", "zones/new3.cswalk"] {
        assert!(ids.contains(id), "{id}: {ids:?}");
    }
    assert!(!ids.contains("zones/unused.cswalk"));
    assert_eq!(
        out.zone_servers[&20].walk_grid.as_deref(),
        Some("zones/named.cswalk")
    );
    assert_eq!(
        out.zone_servers[&30].walk_grid.as_deref(),
        Some("zones/new3.cswalk")
    );

    let r = &out.report;
    assert_eq!(
        serde_json::to_value(&r.zone_maps).unwrap(),
        serde_json::json!([
            { "stock_zone": 1, "map": "own.smd", "source": "own", "file": "maps/own.smd" },
            { "stock_zone": 2, "map": "Named.smd", "source": "other_by_name", "file": "maps/named.smd" },
            { "stock_zone": 3, "map": "old3.smd", "source": "other_by_zone", "file": "maps/new3.smd" },
            { "stock_zone": 4, "map": "gone.smd", "source": "none" },
        ])
    );
    assert!(r.unused_maps.is_empty(), "{:?}", r.unused_maps);
    assert!(r.failed_maps.is_empty(), "{:?}", r.failed_maps);
    assert_eq!(r.smd_parsed, 3);

    let spawns = |cs_zone: u16| out.zone_servers[&cs_zone].spawns.len();
    assert_eq!((spawns(10), spawns(20), spawns(30)), (1, 1, 2));
    let off: Vec<usize> = r
        .skipped_spawns
        .iter()
        .filter(|spawn| {
            spawn
                .reason
                .contains("has no walkable tile or built floor within 12 m of the spawn's area")
        })
        .map(|spawn| {
            assert_eq!(spawn.stock_zone, 3);
            assert!(spawn.reason.contains("maps/new3.smd"), "{}", spawn.reason);
            spawn.line
        })
        .collect();
    assert_eq!(off, [4, 6]);
}

/// SVD-145 (Q-2656, Q-2660, Q-2662): a map taken from the other source must fit its zone. Each spawn row is on the
/// map's grid, on a built floor (a near-level collision face under a point of its area), or off both:
/// - zone 3's map, found by zone number, has 6 of its 7 rows off both, zone 7's, taken by name, 5 of its 5, and zone 4's
///   grid has no walkable tile: each is given back, and the zone converts without a server map (SVD-147), keeping its
///   spawns;
/// - zone 5's map has 5 of its 50 rows off both (10 %, not more) and zone 6's 4 of its 4 (fewer than 5): both keep
///   theirs, and the rows with no walkable tile or floor within 12 m are dropped;
/// - zone 8's rows stand on a flat face where the grid is blocked, 5 of 6: the map stays without its walk grid and
///   keeps every row;
/// - zone 9's map keeps its grid, and its 2 rows off both move 9 m onto it. A face 250 m wide and a steep face over
///   them are no floor.
#[test]
fn svd_145_q_2662_a_taken_map_must_fit() {
    let temp = tempfile::tempdir().unwrap();
    let n = 33usize;
    let unit = 4.0_f32;
    let terrain = build_synthetic_terrain(n, unit, |_, _| 1.0);
    let zone = build_synthetic_zone(n, unit, "zones/flat.csterrain", Vec::new(), Vec::new());
    // Walkable only from tile x 16 on (x 64 m).
    let mut half = SyntheticSmd::new(n, unit);
    for tx in 0..16 {
        for tz in 0..n {
            half.set_tile(tx, tz, 0);
        }
    }
    let mut empty = SyntheticSmd::new(n, unit);
    empty.tiles.fill(0);
    let mut floor = SyntheticSmd::new(n, unit);
    floor.tiles.clone_from(&half.tiles);
    floor.faces = vec![
        [[0.0, 0.0, 0.0], [20.0, 0.0, 0.0], [0.0, 0.0, 20.0]],
        [[20.0, 0.0, 0.0], [20.0, 0.0, 20.0], [0.0, 0.0, 20.0]],
    ];
    let mut moved = SyntheticSmd::new(n, unit);
    moved.tiles.clone_from(&half.tiles);
    moved.faces = vec![
        [[-50.0, 0.0, -50.0], [200.0, 0.0, -50.0], [-50.0, 0.0, 200.0]],
        [[50.0, 0.0, 0.0], [60.0, 0.0, 0.0], [50.0, 30.0, 12.0]],
    ];
    let off = "100,1,0,0,0,0,4,4,8,8,0,0,0,0,1,30,0,";
    let on = "100,1,0,0,0,0,100,4,104,8,0,0,0,0,1,30,0,";
    let near = "100,1,0,0,0,0,54,4,56,8,0,0,0,0,1,30,0,";
    let mut rows: Vec<String> = Vec::new();
    rows.extend((0..6).map(|_| format!("3,{off}")));
    rows.push(format!("3,{on}"));
    rows.push(format!("4,{on}"));
    rows.extend((0..5).map(|_| format!("5,{off}")));
    rows.extend((0..45).map(|_| format!("5,{on}")));
    rows.extend((0..4).map(|_| format!("6,{off}")));
    rows.extend((0..5).map(|_| format!("7,{off}")));
    rows.extend((0..5).map(|_| format!("8,{off}")));
    rows.push(format!("8,{on}"));
    rows.extend((0..20).map(|_| format!("9,{on}")));
    rows.extend((0..2).map(|_| format!("9,{near}")));
    let rows: Vec<&str> = rows.iter().map(String::as_str).collect();
    let dir = temp.path().join("export");
    write_synthetic_export(
        &dir,
        &[
            "3,old3.smd,400,400",
            "4,empty4.smd,400,400",
            "5,old5.smd,400,400",
            "6,old6.smd,400,400",
            "7,name7.smd,400,400",
            "8,floor8.smd,400,400",
            "9,move9.smd,400,400",
        ],
        &rows,
        &[],
        &[
            "1,4,4,2,2,4,4,2,2,4,4,2,2,4,4,2,2",
            "2,4,4,2,2,4,4,2,2,4,4,2,2,4,4,2,2",
        ],
        &["100,100,100,0,1,0,0,10,50,100,10,50,50,10,1500,2,5,2000,0,0,0,0,100,3,10,20,0"],
        &[],
        &[],
    );
    let other_dir = temp.path().join("other");
    fs::create_dir_all(other_dir.join("maps")).unwrap();
    fs::write(
        other_dir.join("export.toml"),
        "format = 1\nencoding = \"utf-8\"\nnull = \"\"\nrow_order = \"database\"\n",
    )
    .unwrap();
    write_csv(
        &other_dir.join("ZONE_INFO.csv"),
        "ZoneNo,strZoneName,InitX,InitZ",
        &["3,new3.smd,400,400", "5,new5.smd,400,400", "6,new6.smd,400,400"],
    );
    for (name, map) in [
        ("new3.smd", &half),
        ("new5.smd", &half),
        ("new6.smd", &half),
        ("name7.smd", &half),
        ("empty4.smd", &empty),
        ("floor8.smd", &floor),
        ("move9.smd", &moved),
    ] {
        fs::write(other_dir.join("maps").join(name), map.to_bytes()).unwrap();
    }
    let ids: [u16; 7] = [30, 40, 50, 60, 70, 80, 90];
    let numbering = ZoneNumbering::new(ids.map(u32::from));
    let client_zones: BTreeMap<u16, ClientZoneData<'_>> = ids
        .into_iter()
        .map(|id| {
            (
                id,
                ClientZoneData {
                    zone: &zone,
                    terrain: &terrain,
                },
            )
        })
        .collect();
    let other = OtherMaps::open(&other_dir).unwrap();
    let (export, maps) = ServerExport::open_with_maps(&dir, None, Some(other)).unwrap();
    let maps = maps.unwrap();
    let kept = kept_template_keys(&export);
    let out = convert_zones_with_maps_for_test(
        &export,
        &dir,
        Some(&maps),
        &numbering,
        &client_zones,
        &kept,
        &BTreeSet::new(),
    )
    .unwrap();

    let r = &out.report;
    let fit = |zone: u16, map: &str, counts: [usize; 3], verdict: &str| {
        serde_json::json!({
            "stock_zone": zone, "map": map, "spawn_rows": counts.iter().sum::<usize>(),
            "on_grid": counts[0], "on_floor": counts[1], "off_both": counts[2], "verdict": verdict,
        })
    };
    assert_eq!(
        serde_json::to_value(&r.map_fits).unwrap(),
        serde_json::json!([
            fit(3, "maps/new3.smd", [1, 0, 6], "given_back"),
            fit(4, "maps/empty4.smd", [0, 0, 1], "given_back"),
            fit(5, "maps/new5.smd", [45, 0, 5], "kept"),
            fit(6, "maps/new6.smd", [0, 0, 4], "kept"),
            fit(7, "maps/name7.smd", [0, 0, 5], "given_back"),
            fit(8, "maps/floor8.smd", [1, 5, 0], "grid_left_out"),
            fit(9, "maps/move9.smd", [20, 0, 2], "kept"),
        ])
    );
    for (start, zone) in [
        (
            "SVD-145 (Q-2662): zone 3's map maps/new3.smd, taken from the other server source, is given back",
            30,
        ),
        (
            "SVD-145 (Q-2662): zone 4's map maps/empty4.smd, taken from the other server source, is given back: its grid has no walkable tile",
            40,
        ),
        (
            "SVD-145 (Q-2662): zone 8's map maps/floor8.smd, taken from the other server source, keeps all but its walk grid",
            80,
        ),
    ] {
        assert!(
            r.warnings
                .iter()
                .any(|warning| warning.cs_zone == Some(zone) && warning.reason.starts_with(start)),
            "{start}: {:?}",
            r.warnings
        );
    }
    let unmapped: Vec<u16> = r.no_server_map.iter().map(|zone| zone.stock_zone).collect();
    assert_eq!(unmapped, [3, 4, 7]);
    let sources: Vec<(u16, &str)> = r
        .zone_maps
        .iter()
        .map(|map| (map.stock_zone, map.source))
        .collect();
    assert_eq!(
        sources,
        [
            (3, "none"),
            (4, "none"),
            (5, "other_by_zone"),
            (6, "other_by_zone"),
            (7, "none"),
            (8, "other_by_name"),
            (9, "other_by_name"),
        ]
    );
    assert_eq!(out.zone_servers[&70].spawns.len(), 5);
    assert!(out.zone_servers[&30].walk_grid.is_none());
    assert_eq!(out.zone_servers[&30].spawns.len(), 7);
    assert_eq!(out.zone_servers[&40].spawns.len(), 1);
    assert_eq!(
        out.zone_servers[&50].walk_grid.as_deref(),
        Some("zones/new5.cswalk")
    );
    assert_eq!(out.zone_servers[&50].spawns.len(), 45);
    assert_eq!(
        out.zone_servers[&60].walk_grid.as_deref(),
        Some("zones/new6.cswalk")
    );
    assert!(out.zone_servers[&60].spawns.is_empty());
    assert!(out.zone_servers[&80].walk_grid.is_none());
    assert_eq!(out.zone_servers[&80].spawns.len(), 6);
    assert_eq!(
        out.zone_servers[&90].walk_grid.as_deref(),
        Some("zones/move9.cswalk")
    );
    assert_eq!(out.zone_servers[&90].spawns.len(), 22);
    let moves: Vec<(u16, [i32; 4], [i32; 4])> = r
        .moved_spawns
        .iter()
        .map(|moved| (moved.stock_zone, moved.from, moved.to))
        .collect();
    assert_eq!(moves, [(9, [54, 4, 56, 8], [63, 4, 65, 8]); 2]);
    let ids: BTreeSet<&str> = out.assets.iter().map(|asset| asset.id.as_str()).collect();
    assert!(!ids.contains("zones/new3.cswalk"), "{ids:?}");
    assert!(!ids.contains("zones/floor8.cswalk"), "{ids:?}");
}

/// KOP-349 and KOP-351: event zones 84 and 87 without a server map arrive at their `START_POSITION` row: one bind per
/// nation at that nation's point, mirrored, at the ground's height, radius 5 m, numbered zone × 100 + nation. Zone 85,
/// no event zone, gets no bind from its row.
#[test]
fn kop_349_event_zones_without_a_map_arrive_at_their_start_rows() {
    let temp = tempfile::tempdir().unwrap();
    let n = 33usize;
    let unit = 4.0_f32;
    let terrain = build_synthetic_terrain(n, unit, |_, _| 1.0);
    let zone = build_synthetic_zone(n, unit, "zones/flat.csterrain", Vec::new(), Vec::new());
    let dir = temp.path().join("export");
    write_synthetic_export(
        &dir,
        &[
            "84,gone84.smd,400,400",
            "85,gone85.smd,400,400",
            "87,gone87.smd,400,400",
        ],
        &[
            "84,100,1,0,0,0,0,4,4,8,8,0,0,0,0,1,30,0,",
            "85,100,1,0,0,0,0,4,4,8,8,0,0,0,0,1,30,0,",
            "87,100,1,0,0,0,0,4,4,8,8,0,0,0,0,1,30,0,",
        ],
        &[],
        &["1,4,4,2,2,4,4,2,2,4,4,2,2,4,4,2,2"],
        &["100,100,100,0,1,0,0,10,50,100,10,50,50,10,1500,2,5,2000,0,0,0,0,100,3,10,20,0"],
        &[],
        &[],
    );
    std::fs::write(
        dir.join("START_POSITION.csv"),
        "ZoneID,sKarusX,sKarusZ,sElmoradX,sElmoradZ,bRangeX,bRangeZ\n\
         84,51,58,101,107,0,0\n\
         85,20,20,30,30,0,0\n\
         87,24,72,99,49,0,0\n",
    )
    .unwrap();
    let export = ServerExport::open(&dir, None).unwrap();
    let numbering = ZoneNumbering::new([840, 850, 870]);
    let client = ClientZoneData {
        zone: &zone,
        terrain: &terrain,
    };
    let client_zones = BTreeMap::from([(840, client), (850, client), (870, client)]);
    let kept = kept_template_keys(&export);
    let out =
        convert_zones_for_test(&export, &dir, &numbering, &client_zones, &kept, &BTreeSet::new()).unwrap();

    let binds = |zone: u16| -> Vec<(u16, u8, [f32; 3], f32)> {
        out.zone_servers[&zone]
            .binds
            .iter()
            .map(|bind| (bind.id, bind.nation, bind.position, bind.radius))
            .collect()
    };
    assert_eq!(
        binds(840),
        [
            (8401, 1, [51.0, 1.0, -58.0], 5.0),
            (8402, 2, [101.0, 1.0, -107.0], 5.0)
        ]
    );
    assert_eq!(
        binds(870),
        [
            (8701, 1, [24.0, 1.0, -72.0], 5.0),
            (8702, 2, [99.0, 1.0, -49.0], 5.0)
        ]
    );
    assert!(binds(850).is_empty());
}

/// KOP-346 to KOP-353 (Q-2658, Q-2659): the event rooms whose zones have spawns are written as waiting profile keys,
/// each with its converted zone; event 2's bridges as six stages, each lowering a bridge at a kill count or at the latest after its time, whose respawn points are mirrored at the ground's
/// height; the others left out with a warning. The schedule is empty, the damage check skips the converted zones of 81
/// to 84 and 87, and the monument of event 1 stands again 60 s after its fall. A boss the zone does not spawn is a
/// warning. In zone 87 a row's `TrapNumber` is also its `marks.stage`; elsewhere it is `trap` alone.
/// The captains that are spawned, and whose events are written, get their dialogues (KOP-354).
#[test]
fn kop_346_353_event_rooms_are_written_with_their_values() {
    let temp = tempfile::tempdir().unwrap();
    let n = 257usize;
    let unit = 4.0_f32;
    let terrain = build_synthetic_terrain(n, unit, |_, _| 1.0);
    let zone = build_synthetic_zone(n, unit, "zones/flat.csterrain", Vec::new(), Vec::new());
    let dir = temp.path().join("export");
    let monster =
        |id: u32| format!("{id},{id},100,0,1,0,0,10,50,100,10,50,50,10,1500,2,5,2000,0,0,0,0,100,3,10,20,0");
    let monsters: Vec<String> = [100, 4061, 7001, 8106].map(monster).to_vec();
    let monsters: Vec<&str> = monsters.iter().map(String::as_str).collect();
    let npcs: Vec<String> = [19001, 24438, 13009].map(monster).to_vec();
    let npcs: Vec<&str> = npcs.iter().map(String::as_str).collect();
    write_synthetic_export(
        &dir,
        &[
            "81,gone81.smd,400,400",
            "82,gone82.smd,400,400",
            "84,gone84.smd,400,400",
            "87,gone87.smd,400,400",
        ],
        &[
            "81,7001,1,0,0,0,0,4,4,8,8,0,0,0,0,1,30,0,",
            "84,4061,1,0,0,0,0,4,4,8,8,0,0,0,0,1,3600,0,",
            "84,100,1,0,0,0,3,4,4,8,8,0,0,0,0,1,3600,0,",
            "87,8106,1,0,0,0,0,4,4,8,8,0,0,0,0,1,30,0,",
            "87,100,1,0,0,0,2,4,4,8,8,0,0,0,0,1,30,0,",
            "84,19001,100,0,0,0,0,4,4,8,8,0,0,0,0,1,30,0,",
            "87,24438,100,0,0,0,0,4,4,8,8,0,0,0,0,1,30,0,",
            "81,13009,100,0,0,0,0,4,4,8,8,0,0,0,0,1,30,0,",
        ],
        &[],
        &["1,4,4,2,2,4,4,2,2,4,4,2,2,4,4,2,2"],
        &monsters,
        &npcs,
        &[],
    );
    let export = ServerExport::open(&dir, None).unwrap();
    let numbering = ZoneNumbering::new([810, 820, 840, 870]);
    let client = ClientZoneData {
        zone: &zone,
        terrain: &terrain,
    };
    let client_zones = BTreeMap::from([(810, client), (820, client), (840, client), (870, client)]);
    let kept = kept_template_keys(&export);
    let out =
        convert_zones_for_test(&export, &dir, &numbering, &client_zones, &kept, &BTreeSet::new()).unwrap();
    let respawns: Vec<(u32, f32)> = out.zone_servers[&840]
        .spawns
        .iter()
        .map(|spawn| (spawn.template, spawn.respawn))
        .collect();
    assert_eq!(respawns[..2], [(4061, 60.0), (100, 3600.0)]);
    let marks = |zone: u16| -> Vec<Vec<(String, i32)>> {
        out.zone_servers[&zone]
            .spawns
            .iter()
            .map(|spawn| spawn.marks.clone().into_iter().collect())
            .collect()
    };
    assert_eq!(marks(840)[1], [("trap".to_owned(), 3)]);
    assert_eq!(
        marks(870)[..2],
        [vec![], vec![("stage".to_owned(), 2), ("trap".to_owned(), 2)]]
    );

    let (waiting, reasons) = room_events_for_test(&numbering, &out, &[]).unwrap();
    let events: Vec<toml::Table> = waiting["room_events.room_event"]
        .as_array()
        .unwrap()
        .iter()
        .map(|event| event.as_table().unwrap().clone())
        .collect();
    let ids: Vec<(i64, i64)> = events
        .iter()
        .map(|event| {
            (
                event["id"].as_integer().unwrap(),
                event["zone"].as_integer().unwrap(),
            )
        })
        .collect();
    assert_eq!(ids, [(1, 840), (2, 870), (3, 810)]);
    let first_event: toml::Table = toml::from_str(
        r#"id = 1
zone = 840
name = "ko.text.7450"
style = "teams"
nations = [1, 2]
brackets = [[35, 45], [46, 59], [60, 69]]
team_min = 3
team_max = 8
minutes = 30
sign_up_seconds = 300
decide = ["score"]
kill_score = 1
npc_score = [{ template = 4061, score = 10 }]"#,
    )
    .unwrap();
    assert_eq!(events[0], first_event);
    let stages = events[1]["stages"].as_array().unwrap();
    assert_eq!(stages.len(), 6);
    let first: toml::Table = toml::from_str(
        "opens = 1\nafter = 1200\nteam_kills = { nation = 1, count = 4 }\nrespawn = { nation = 1, position = [224.0, 1.0, -671.0], spread = 3.0 }",
    )
    .unwrap();
    assert_eq!(stages[0].as_table().unwrap(), &first);
    let last: toml::Table = toml::from_str(
        "opens = 6\nafter = 2400\nteam_kills = { nation = 2, count = 12 }\nrespawn = { nation = 2, position = [511.0, 1.0, -281.0], spread = 3.0 }",
    )
    .unwrap();
    assert_eq!(stages[5].as_table().unwrap(), &last);
    assert_eq!(
        events[1]["boss"].as_array().unwrap(),
        &[toml::Value::Integer(8106)]
    );
    assert_eq!(events[1]["cost_percent"]["won"].as_integer(), Some(1));
    assert_eq!(events[1]["name"].as_str(), Some("ko.quest_guide.989.title"));
    assert_eq!(events[2]["name"].as_str(), Some("ko.text.7448"));
    assert_eq!(events[2]["style"].as_str(), Some("squad"));
    assert_eq!(events[2]["party_only"].as_bool(), Some(false));
    assert_eq!(events[2]["team_min"].as_integer(), Some(4));
    assert_eq!(events[2]["always_open"].as_bool(), Some(true));
    assert_eq!(waiting["room_events.schedule"], toml::Value::Array(Vec::new()));
    let skipped: Vec<i64> = waiting["check.damage_skip_zones"]
        .as_array()
        .unwrap()
        .iter()
        .map(|zone| zone.as_integer().unwrap())
        .collect();
    assert_eq!(skipped, [810, 820, 840, 870]);
    // KOP-354 (Q-2665, Q-2667): the dialogues of the captains that are spawned and join written events, numbered in
    // turn; the captains without a spawn, or joining event 4, are left out.
    let dialogues = waiting["room_event_dialogue"].as_array().unwrap();
    let first: toml::Table = toml::from_str(
        r#"template = 119001
zone = 840
talk = "event"
talk_arg = 4000001000
events = [
    { id = 4000001000, do = [{ op = "menu", style = "menu", text = "ko.quest_talk.1231", choices = [
        { label = "ko.quest_menu.6003", event = 4000001001 }, { label = "ko.quest_menu.6004" }] }] },
    { id = 4000001001, do = [{ op = "room_event_join", room_event = 1 }] },
]"#,
    )
    .unwrap();
    assert_eq!(dialogues[0].as_table().unwrap(), &first);
    let summary: Vec<(i64, i64, i64, usize)> = dialogues
        .iter()
        .map(|dialogue| {
            (
                dialogue["template"].as_integer().unwrap(),
                dialogue["zone"].as_integer().unwrap(),
                dialogue["talk_arg"].as_integer().unwrap(),
                dialogue["events"].as_array().unwrap().len(),
            )
        })
        .collect();
    assert_eq!(
        summary,
        [
            (119001, 840, 4_000_001_000, 2),
            (124438, 870, 4_000_001_002, 4),
            (113009, 810, 4_000_001_006, 4),
        ]
    );
    let squad = dialogues[2]["events"].as_array().unwrap();
    let choices = |index: usize| -> Vec<Option<i64>> {
        squad[index]["do"][0]["choices"]
            .as_array()
            .unwrap()
            .iter()
            .map(|choice| choice.get("event").and_then(toml::Value::as_integer))
            .collect()
    };
    // Without exchange rows its "hand in" only closes (Q-2668).
    assert_eq!(choices(0), [Some(4_000_001_007), None]);
    assert_eq!(choices(2), [Some(4_000_001_009), None]);
    assert_eq!(squad[3]["do"][0]["op"].as_str(), Some("room_event_join"));
    let mut reasons = reasons;
    reasons.sort();
    assert_eq!(
        reasons,
        [
            "KOP-346: event room 3 names template 7003, which zone 81 does not spawn",
            "KOP-346: event room 4 is left out: the server data places no spawns in zone 82",
            "KOP-346: event room 5 is left out: the server data places no spawns in zone 83",
            "KOP-354: NPC 13009's hand-in for event room 3 only closes: the export has none of exchanges 86",
            "KOP-354: NPC 14438's dialogue is left out: no zone spawns it",
            "KOP-354: NPC 29001's dialogue is left out: no zone spawns it",
        ]
    );
}

/// KOP-354 (Q-2668): a squad captain's "hand in" offers its exchange to a character holding everything it takes (its
/// `else` the refusal), and the exchange runs the row's event; event 4's runs one row per base class, and rows 94 and
/// 95 offer one choice per reward, each that reward alone. A row the export lacks is left out with a warning.
#[test]
fn kop_354_q_2668_the_hand_in_offers_its_exchange() {
    let temp = tempfile::tempdir().unwrap();
    let n = 257usize;
    let unit = 4.0_f32;
    let terrain = build_synthetic_terrain(n, unit, |_, _| 1.0);
    let zone = build_synthetic_zone(n, unit, "zones/flat.csterrain", Vec::new(), Vec::new());
    let dir = temp.path().join("export");
    let monster =
        |id: u32| format!("{id},{id},100,0,1,0,0,10,50,100,10,50,50,10,1500,2,5,2000,0,0,0,0,100,3,10,20,0");
    let monsters: Vec<String> = [7001].map(monster).to_vec();
    let monsters: Vec<&str> = monsters.iter().map(String::as_str).collect();
    let npcs: Vec<String> = [13009, 11510].map(monster).to_vec();
    let npcs: Vec<&str> = npcs.iter().map(String::as_str).collect();
    write_synthetic_export(
        &dir,
        &[
            "81,gone81.smd,400,400",
            "82,gone82.smd,400,400",
            "83,gone83.smd,400,400",
        ],
        &[
            "81,7001,1,0,0,0,0,4,4,8,8,0,0,0,0,1,30,0,",
            "82,7001,1,0,0,0,0,4,4,8,8,0,0,0,0,1,30,0,",
            "83,7001,1,0,0,0,0,4,4,8,8,0,0,0,0,1,30,0,",
            "81,13009,100,0,0,0,0,4,4,8,8,0,0,0,0,1,30,0,",
            "82,11510,100,0,0,0,0,4,4,8,8,0,0,0,0,1,30,0,",
        ],
        &[],
        &["1,4,4,2,2,4,4,2,2,4,4,2,2,4,4,2,2"],
        &monsters,
        &npcs,
        &[],
    );
    let export = ServerExport::open(&dir, None).unwrap();
    let numbering = ZoneNumbering::new([810, 820, 830]);
    let client = ClientZoneData {
        zone: &zone,
        terrain: &terrain,
    };
    let client_zones = BTreeMap::from([(810, client), (820, client), (830, client)]);
    let kept = kept_template_keys(&export);
    let out =
        convert_zones_for_test(&export, &dir, &numbering, &client_zones, &kept, &BTreeSet::new()).unwrap();
    let none = (0, 0);
    let exchanges = [
        (
            86,
            [(910_117_000, 1), none, none, none, none],
            [(900_000_001, 1), none, none, none, none],
        ),
        (
            94,
            [(910_135_000, 1), (910_138_000, 3), none, none, none],
            [(900_000_002, 1), (900_000_003, 1), none, none, none],
        ),
        (
            96,
            [(910_135_000, 1), none, none, none, none],
            [(900_000_004, 1), none, none, none, none],
        ),
        (
            97,
            [(910_135_000, 1), none, none, none, none],
            [(900_000_005, 1), none, none, none, none],
        ),
        (
            98,
            [(910_136_000, 1), none, none, none, none],
            [(900_000_006, 1), none, none, none, none],
        ),
    ];
    let (waiting, reasons) = room_events_for_test(&numbering, &out, &exchanges).unwrap();
    assert!(
        reasons.contains(
            &"KOP-354: NPC 11510's hand-in for event room 4 leaves out exchange 95: the export has no such row".to_owned()
        ),
        "{reasons:?}"
    );
    let dialogues = waiting["room_event_dialogue"].as_array().unwrap();
    let dialogue = |template: i64| {
        dialogues
            .iter()
            .find(|dialogue| dialogue["template"].as_integer() == Some(template))
            .unwrap()
    };
    let events = |template: i64| -> BTreeMap<i64, toml::Table> {
        dialogue(template)["events"]
            .as_array()
            .unwrap()
            .iter()
            .map(|event| {
                (
                    event["id"].as_integer().unwrap(),
                    event.as_table().unwrap().clone(),
                )
            })
            .collect()
    };
    let choice_events = |event: &toml::Table| -> Vec<(String, Option<i64>)> {
        event["do"][0]["choices"]
            .as_array()
            .unwrap()
            .iter()
            .map(|choice| {
                (
                    choice["label"].as_str().unwrap().to_owned(),
                    choice.get("event").and_then(toml::Value::as_integer),
                )
            })
            .collect()
    };
    let exchange_event = |row: i64| (1_i64 << 31) + 8 * row;

    // Event 3: the offer, its refusal, and the exchange running row 86's event.
    let squad = events(113_009);
    let opening = &squad[&dialogue(113_009)["talk_arg"].as_integer().unwrap()];
    let hand_in = choice_events(opening)[1].1.unwrap();
    let offer = &squad[&hand_in];
    assert_eq!(
        offer["when"],
        toml::Value::try_from(vec![toml::toml! { op = "item" item = 910117000 min = 1 }]).unwrap()
    );
    assert_eq!(offer["do"][0]["text"].as_str(), Some("ko.quest_talk.6012"));
    let offered = choice_events(offer);
    assert_eq!(offered[0].0, "ko.quest_menu.4006");
    assert_eq!(offered[1], ("ko.quest_menu.27".to_owned(), None));
    let refusal = &squad[&offer["else"].as_integer().unwrap()];
    assert_eq!(refusal["do"][0]["text"].as_str(), Some("ko.quest_talk.6011"));
    assert_eq!(choice_events(refusal), [("ko.quest_menu.10".to_owned(), None)]);
    let exchange = &squad[&offered[0].1.unwrap()];
    assert!(exchange.get("when").is_none());
    assert_eq!(exchange["do"][0]["event"].as_integer(), Some(exchange_event(86)));
    assert_eq!(dialogue(113_009)["exchanges"].as_array().unwrap().len(), 1);

    // Events 4 and 5 at one captain: event 4's exchange by class, warrior first, picking from row 94's two rewards.
    let captain = events(111_510);
    assert_eq!(
        dialogue(111_510)["exchanges"]
            .as_array()
            .unwrap()
            .iter()
            .filter_map(toml::Value::as_integer)
            .collect::<Vec<_>>(),
        [96, 97, 98]
    );
    let opening = &captain[&dialogue(111_510)["talk_arg"].as_integer().unwrap()];
    let fourth = &captain[&choice_events(opening)[0].1.unwrap()];
    assert_eq!(fourth["do"][0]["text"].as_str(), Some("ko.quest_talk.6041"));
    let offer = &captain[&choice_events(fourth)[1].1.unwrap()];
    assert_eq!(offer["do"][0]["text"].as_str(), Some("ko.quest_talk.6049"));
    assert_eq!(offer["when"].as_array().unwrap().len(), 2);
    let warrior = &captain[&choice_events(offer)[0].1.unwrap()];
    assert_eq!(
        warrior["when"][0]["in"]
            .as_array()
            .unwrap()
            .iter()
            .filter_map(toml::Value::as_integer)
            .collect::<Vec<_>>(),
        [101, 105, 106, 201, 205, 206]
    );
    let pick = &captain[&warrior["do"][0]["event"].as_integer().unwrap()];
    let picks = choice_events(pick);
    assert_eq!(
        picks.iter().map(|(label, _)| label.as_str()).collect::<Vec<_>>(),
        ["ko.item.900000002.name", "ko.item.900000003.name"]
    );
    let given = &captain[&picks[1].1.unwrap()];
    let gives: Vec<i64> = given["do"]
        .as_array()
        .unwrap()
        .iter()
        .filter(|action| action["op"].as_str() == Some("give_item"))
        .map(|action| action["item"].as_integer().unwrap())
        .collect();
    assert_eq!(gives, [900_000_003]);
    let takes = given["do"]
        .as_array()
        .unwrap()
        .iter()
        .filter(|action| action["op"].as_str() == Some("take_item"))
        .count();
    assert_eq!(takes, 2);
    // The next branch, rogue's row 95, is left out; mage's runs row 96.
    let mage = &captain[&warrior["else"].as_integer().unwrap()];
    assert_eq!(mage["when"][0]["in"][0].as_integer(), Some(103));
    assert_eq!(mage["do"][0]["event"].as_integer(), Some(exchange_event(96)));
    let priest = &captain[&mage["else"].as_integer().unwrap()];
    assert_eq!(priest["do"][0]["event"].as_integer(), Some(exchange_event(97)));
    assert!(priest.get("else").is_none());
}

/// SVD-145 (Q-1997): a zone that takes its map from the other source also takes that folder's event script for its
/// zone number (event areas go with their map), in place of its own; the taken map's tile event area becomes a warp.
/// A zone that keeps its own map, a zone with no map and a zone the source does not have take no script from the
/// other folder.
#[test]
fn svd_145_a_taken_map_brings_its_zone_event_script_q_1997() {
    let temp = tempfile::tempdir().unwrap();
    let n = 33usize;
    let unit = 4.0_f32;
    let terrain = build_synthetic_terrain(n, unit, |_, _| 1.0);
    let zone = build_synthetic_zone(n, unit, "zones/flat.csterrain", Vec::new(), Vec::new());
    let own_smd = SyntheticSmd::new(n, unit);
    // The taken map's event area: tiles of event 1001, which EVENT makes a warp to zone 1.
    let mut named_smd = SyntheticSmd::new(n, unit);
    for tx in [2, 3] {
        named_smd.set_tile(tx, 3, 1001);
    }
    let script = |events: &[u32]| -> Vec<u8> {
        events
            .iter()
            .flat_map(|id| format!("EVENT {id}\r\n  E RETURN\r\nEND\r\n").into_bytes())
            .collect()
    };

    let dir = temp.path().join("export");
    write_synthetic_export(
        &dir,
        &["1,own.smd,400,400", "2,named.smd,400,400", "4,gone.smd,400,400"],
        &[],
        &["2,1001,1,1,40,40"],
        &[
            "1,4,4,2,2,4,4,2,2,4,4,2,2,4,4,2,2",
            "2,4,4,2,2,4,4,2,2,4,4,2,2,4,4,2,2",
        ],
        &["100,100,100,0,1,0,0,10,50,100,10,50,50,10,1500,2,5,2000,0,0,0,0,100,3,10,20,0"],
        &[],
        &[
            ("own.smd", own_smd.to_bytes()),
            // Replaced by the other folder's script of zone 2.
            ("2.evt", script(&[10])),
        ],
    );
    let other_dir = temp.path().join("other");
    fs::create_dir_all(other_dir.join("maps")).unwrap();
    fs::write(
        other_dir.join("export.toml"),
        "format = 1\nencoding = \"utf-8\"\nnull = \"\"\nrow_order = \"database\"\n",
    )
    .unwrap();
    write_csv(
        &other_dir.join("ZONE_INFO.csv"),
        "ZoneNo,strZoneName,InitX,InitZ",
        &["9,named.smd,400,400"],
    );
    fs::write(other_dir.join("maps/named.smd"), named_smd.to_bytes()).unwrap();
    for (name, events) in [
        ("1.evt", &[30, 31, 32][..]),
        ("2.evt", &[20, 21][..]),
        ("9.evt", &[90][..]),
    ] {
        fs::write(other_dir.join("maps").join(name), script(events)).unwrap();
    }
    // Zone 4 has no map in either folder, so its script is not taken.
    fs::write(other_dir.join("maps/4.evt"), script(&[40])).unwrap();

    let numbering = ZoneNumbering::new([10, 20, 40, 90]);
    let client_zones: BTreeMap<u16, ClientZoneData<'_>> = [10, 20, 40, 90]
        .into_iter()
        .map(|id| {
            (
                id,
                ClientZoneData {
                    zone: &zone,
                    terrain: &terrain,
                },
            )
        })
        .collect();
    let other = OtherMaps::open(&other_dir).unwrap();
    let (export, maps) = ServerExport::open_with_maps(&dir, None, Some(other)).unwrap();
    let maps = maps.unwrap();
    let kept = kept_template_keys(&export);
    let out = convert_zones_with_maps_for_test(
        &export,
        &dir,
        Some(&maps),
        &numbering,
        &client_zones,
        &kept,
        &BTreeSet::new(),
    )
    .unwrap();

    let r = &out.report;
    assert_eq!(
        serde_json::to_value(&r.zone_maps).unwrap(),
        serde_json::json!([
            { "stock_zone": 1, "map": "own.smd", "source": "own", "file": "maps/own.smd" },
            {
                "stock_zone": 2,
                "map": "named.smd",
                "source": "other_by_name",
                "file": "maps/named.smd",
                "events": "maps/2.evt",
            },
            { "stock_zone": 4, "map": "gone.smd", "source": "none" },
        ])
    );
    // Zone 2 converts the other folder's script (two events), not its own (one); zones 1, 4 and 9 get none.
    assert_eq!(r.event_counts, BTreeMap::from([(2, 2)]));
    assert_eq!(r.evt_parsed, 1);
    assert_eq!(r.unused_maps, [Path::new("maps/2.evt")]);
    let ids: BTreeSet<&str> = out.assets.iter().map(|asset| asset.id.as_str()).collect();
    assert!(ids.contains("events/20.csevt"), "{ids:?}");
    for id in ["events/10.csevt", "events/40.csevt", "events/90.csevt"] {
        assert!(!ids.contains(id), "{id}");
    }
    // Zone 4, with no map, converts without one (SVD-147).
    assert_eq!(out.zone_servers.keys().copied().collect::<Vec<_>>(), [10, 20, 40]);
    assert_eq!(out.zone_servers[&40].events, None);
    assert_eq!(out.zone_servers[&20].events.as_deref(), Some("events/20.csevt"));
    assert_eq!(out.zone_servers[&10].events, None);
    // The taken map's event area is a warp of zone 2.
    let warps = &out.zone_servers[&20].warps;
    assert_eq!(warps.len(), 1, "{warps:?}");
    assert!(matches!(warps[0].trigger, Some(WarpTrigger::Rects { .. })));
    // The warning names the script taken with the map.
    assert!(export.findings.iter().any(|finding| {
        finding.line == 3
            && finding.reason
                == "SVD-145: map maps/named.smd and events maps/2.evt taken from the other server source by name"
    }));
}

/// SVD-146 (Q-2061): a `quests/` folder holds the zone scripts. Each `quests/<zone number>.evt` converts by MAP-552;
/// the `.evt` files under `maps/` (the AI server's room events, in another format) are unused and not read; a map
/// taken from the other source brings no script; a `quests/` file whose stem is no `ZONE_INFO` zone is unused. The
/// report counts each script's verbs MAP-552 has no row for.
#[test]
fn svd_146_quests_folder_holds_the_zone_scripts_q_2061() {
    let temp = tempfile::tempdir().unwrap();
    let n = 33usize;
    let unit = 4.0_f32;
    let terrain = build_synthetic_terrain(n, unit, |_, _| 1.0);
    let zone = build_synthetic_zone(n, unit, "zones/flat.csterrain", Vec::new(), Vec::new());
    let script = |events: &[u32]| -> Vec<u8> {
        events
            .iter()
            .flat_map(|id| format!("EVENT {id}\r\n  E RETURN\r\nEND\r\n").into_bytes())
            .collect()
    };

    let dir = temp.path().join("export");
    write_synthetic_export(
        &dir,
        &["1,own.smd,400,400", "2,named.smd,400,400"],
        &[],
        &[],
        &[
            "1,4,4,2,2,4,4,2,2,4,4,2,2,4,4,2,2",
            "2,4,4,2,2,4,4,2,2,4,4,2,2,4,4,2,2",
        ],
        &["100,100,100,0,1,0,0,10,50,100,10,50,50,10,1500,2,5,2000,0,0,0,0,100,3,10,20,0"],
        &[],
        &[
            ("own.smd", SyntheticSmd::new(n, unit).to_bytes()),
            // A room event file of the AI server: not a script, and never read as one.
            ("1.evt", vec![0xff, 0x00, 0x13]),
        ],
    );
    fs::create_dir_all(dir.join("QUESTS")).unwrap();
    fs::write(
        dir.join("QUESTS/1.evt"),
        "EVENT 7001\r\nA CHECK_LEVEL 1 10\r\nA CHECK_LEVEL 11 20\r\nA CHECK_NATION 1\r\nE SAY 1 2\r\nE RETURN\r\nEND\r\n\
         EVENT 7002\r\nE RETURN\r\nEND\r\n",
    )
    .unwrap();
    // Q-2065: UTF-8 with a byte-order mark; the replacement character after `;` is a comment, the one in the `A` line
    // makes that line unreadable.
    fs::write(
        dir.join("QUESTS/2.evt"),
        "\u{FEFF}EVENT 35001;\u{FFFD}\r\nA CHECK_NATION \u{FFFD}\r\nE RETURN\r\nEND\r\n",
    )
    .unwrap();
    fs::write(dir.join("QUESTS/77.evt"), script(&[1])).unwrap();
    fs::write(dir.join("QUESTS/notes.evt"), script(&[2])).unwrap();

    let other_dir = temp.path().join("other");
    fs::create_dir_all(other_dir.join("maps")).unwrap();
    fs::write(
        other_dir.join("export.toml"),
        "format = 1\nencoding = \"utf-8\"\nnull = \"\"\nrow_order = \"database\"\n",
    )
    .unwrap();
    write_csv(
        &other_dir.join("ZONE_INFO.csv"),
        "ZoneNo,strZoneName,InitX,InitZ",
        &["2,named.smd,400,400"],
    );
    fs::write(
        other_dir.join("maps/named.smd"),
        SyntheticSmd::new(n, unit).to_bytes(),
    )
    .unwrap();
    // Not taken with its map: the source's own `quests/2.evt` stays.
    fs::write(other_dir.join("maps/2.evt"), script(&[20, 21, 22])).unwrap();

    let numbering = ZoneNumbering::new([10, 20]);
    let client_zones: BTreeMap<u16, ClientZoneData<'_>> = [10, 20]
        .into_iter()
        .map(|id| {
            (
                id,
                ClientZoneData {
                    zone: &zone,
                    terrain: &terrain,
                },
            )
        })
        .collect();
    let other = OtherMaps::open(&other_dir).unwrap();
    let (export, maps) = ServerExport::open_with_maps(&dir, None, Some(other)).unwrap();
    let maps = maps.unwrap();
    let kept = kept_template_keys(&export);
    let out = convert_zones_with_maps_for_test(
        &export,
        &dir,
        Some(&maps),
        &numbering,
        &client_zones,
        &kept,
        &BTreeSet::new(),
    )
    .unwrap();

    let r = &out.report;
    assert_eq!(
        serde_json::to_value(&r.zone_maps).unwrap(),
        serde_json::json!([
            { "stock_zone": 1, "map": "own.smd", "source": "own", "file": "maps/own.smd" },
            { "stock_zone": 2, "map": "named.smd", "source": "other_by_name", "file": "maps/named.smd" },
        ])
    );
    assert!(export.findings.iter().any(|finding| {
        finding.reason == "SVD-145: map maps/named.smd taken from the other server source by name"
    }));
    assert_eq!(r.event_counts, BTreeMap::from([(1, 2), (2, 1)]));
    assert_eq!((r.evt_parsed, r.evt_failed), (2, 0));
    assert!(r.failed_maps.is_empty(), "{:?}", r.failed_maps);
    assert_eq!(
        r.unused_maps,
        [
            Path::new("maps/1.evt"),
            Path::new("QUESTS/77.evt"),
            Path::new("QUESTS/notes.evt")
        ]
    );
    assert_eq!(
        serde_json::to_value(&r.unmapped_verbs).unwrap(),
        serde_json::json!({
            "QUESTS/1.evt": {
                "never_conditions": { "CHECK_LEVEL": 2 },
                "dropped_actions": { "SAY": 1 },
            },
        })
    );
    let sets: BTreeMap<&str, Vec<u32>> = out
        .assets
        .iter()
        .filter(|asset| {
            asset.id.as_str().starts_with("events/") && asset.id.as_str() != "events/global.csevt"
        })
        .map(|asset| {
            let set = cs_formats::events::EventSet::from_slice(&asset.bytes).unwrap();
            (
                asset.id.as_str(),
                set.events.iter().map(|event| event.id).collect(),
            )
        })
        .collect();
    assert_eq!(
        sets,
        BTreeMap::from([
            ("events/10.csevt", vec![7001, 7002]),
            ("events/20.csevt", vec![35001])
        ])
    );
    assert_eq!(out.zone_servers[&10].events.as_deref(), Some("events/10.csevt"));
    assert_eq!(out.zone_servers[&20].events.as_deref(), Some("events/20.csevt"));
    // Q-2065: the unreadable condition never holds, and is reported with its file and line.
    let set = out
        .assets
        .iter()
        .find(|asset| asset.id.as_str() == "events/20.csevt")
        .map(|asset| cs_formats::events::EventSet::from_slice(&asset.bytes).unwrap())
        .unwrap();
    assert_eq!(set.events[0].conditions[0]["op"].as_str(), Some("never"));
    assert!(
        r.warnings.iter().any(|warning| warning.file == "QUESTS/2.evt"
            && warning.reason
                == "QUESTS/2.evt:2: unreadable text outside a comment on an A line; the condition never holds"),
        "{:?}",
        r.warnings
    );
}

/// MAP-255 (Q-2014, Q-2015): the first `id_index` is the number of NPCs the stock monster program makes from the map
/// object records of every `ZONE_INFO` row: kinds 1, 2 and 3 with an index above 0, counted once for each row naming
/// the map (zones 21 and 22 share one), the map of an unconverted zone (23) included, and nothing from an unused map.
/// Each `K_NPCPOS` row's `id_index` adds the `NumNPC` of every row before it in stored order, kept or not; the row the
/// reader cannot read counts nothing and is reported. At an engine that does not declare `id_index`, nothing is
/// written and the zones report says the spawns wait.
#[test]
fn map_255_spawn_id_index_follows_object_npcs_and_stored_row_order_q_2014() {
    let temp = tempfile::tempdir().unwrap();
    let n = 33;
    let unit = 4.0;
    let terrain = build_synthetic_terrain(n, unit, |_, _| 0.0);
    let zone = build_synthetic_zone(n, unit, "zones/shared.csterrain", Vec::new(), Vec::new());
    let record = |index: i16, kind: i16| MapObject {
        nation: 0,
        index,
        kind,
        controlled_number: 0,
        status: 1,
        x: 20.0,
        y: 0.0,
        z: 20.0,
    };
    // Three object NPCs: 101, 102 and 103 (not 106, 108 or 109).
    let mut shared = SyntheticSmd::new(n, unit);
    shared.objects = (0..=9).map(|kind| record(100 + kind, kind)).collect();
    shared
        .objects
        .extend([record(0, 1), record(-3, 2), record(-1, 9)]);
    let mut other = SyntheticSmd::new(n, unit);
    other.objects = vec![record(201, 1), record(202, 6)];

    let dir = temp.path().join("export");
    let monster = "9,9,100,0,0,0,0,1,0,100,0,0,0,0,1000,0,0,1000,0,0,0,0,100,1,1,1,0";
    write_synthetic_export(
        &dir,
        &[
            "22,shared.smd,400,400",
            "21,shared.smd,400,400",
            "23,other.smd,400,400",
        ],
        &[
            "21,9,0,0,0,0,0,8,8,12,12,0,0,0,0,2,30,0,",
            // Zone 23 is not converted; zone 99 is not in ZONE_INFO (the reader leaves the row out).
            "23,9,0,0,0,0,0,8,8,12,12,0,0,0,0,3,30,0,",
            "99,9,0,0,0,0,0,8,8,12,12,0,0,0,0,4,30,0,",
            "22,9,1,0,0,0,0,8,8,12,12,0,0,0,0,1,30,0,",
            // Too few cells: unread.
            "21,9,0",
            "21,9,0,0,0,0,0,8,8,12,12,0,0,0,0,1,30,0,",
        ],
        &[],
        &[],
        &[monster],
        &[],
        &[
            ("shared.smd", shared.to_bytes()),
            ("other.smd", other.to_bytes()),
            ("unused.smd", other.to_bytes()),
        ],
    );
    let export = ServerExport::open(&dir, None).unwrap();
    let numbering = ZoneNumbering::new([210, 220]);
    let client_zones = BTreeMap::from([210, 220].map(|id| {
        (
            id,
            ClientZoneData {
                zone: &zone,
                terrain: &terrain,
            },
        )
    }));
    let kept = kept_template_keys(&export);
    let out =
        convert_zones_for_test(&export, &dir, &numbering, &client_zones, &kept, &BTreeSet::new()).unwrap();

    let r = &out.report;
    assert_eq!(r.spawns_emitted, 3);
    assert_eq!((r.id_index_base, r.id_index_unread_rows), (7, 1));
    assert_eq!((r.id_index_zone_rows, r.id_index_unread_zone_maps), (3, 0));
    let json = serde_json::to_value(r).unwrap();
    assert_eq!(json["id_index_base"], 7);
    assert_eq!(json["id_index_unread_rows"], 1);
    assert_eq!(json["id_index_zone_rows"], 3);
    assert_eq!(json["id_index_unread_zone_maps"], 0);
    assert!(json.get("id_index_waiting").is_none());

    let id_indexes = |zone: u16| -> Vec<Option<i64>> {
        let id = format!("zones/{zone}.cszsrv");
        let asset = out.assets.iter().find(|asset| asset.id.as_str() == id).unwrap();
        let text: toml::Table = toml::from_str(std::str::from_utf8(&asset.bytes).unwrap()).unwrap();
        text["spawn"]
            .as_array()
            .unwrap()
            .iter()
            .map(|spawn| spawn.get("id_index").and_then(toml::Value::as_integer))
            .collect()
    };
    if cs_convert::server_zone_test_support::id_index_declared() {
        assert_eq!(id_indexes(210), [Some(7), Some(17)]);
        assert_eq!(id_indexes(220), [Some(16)]);
        assert_eq!(r.id_index_spawns, 3);
        assert!(!r.id_index_waiting);
        assert_id_index_ranges_disjoint(&out.zone_servers);
    } else {
        assert_eq!(id_indexes(210), [None, None]);
        assert_eq!(id_indexes(220), [None]);
        assert_eq!(r.id_index_spawns, 0);
        assert!(r.id_index_waiting);
    }
}

/// SVD-012: no two spawns' copy ranges, `id_index` to `id_index` + `count` − 1, overlap across the zone server files,
/// as `cs-pack build` requires.
fn assert_id_index_ranges_disjoint(servers: &BTreeMap<u16, ZoneServer>) {
    let mut ranges: Vec<(u64, u64, u16, usize)> = servers
        .iter()
        .flat_map(|(&zone, server)| {
            server.spawns.iter().enumerate().filter_map(move |(i, spawn)| {
                let start = u64::from(spawn.id_index?);
                Some((start, start + u64::from(spawn.count) - 1, zone, i))
            })
        })
        .collect();
    ranges.sort_unstable();
    for pair in ranges.windows(2) {
        assert!(pair[0].1 < pair[1].0, "overlapping id_index ranges: {pair:?}");
    }
}

/// MAP-255, MAP-553 (Q-2015): the stock monster program makes an NPC from each map object record of kind 1, 2 or 3
/// with an index above 0, walking every `ZONE_INFO` row in the table's stored order (here zone 22 before zone 21),
/// converted or not (23 and 26, which shares 23's map and counts it again), and giving each the next serial. A
/// row whose map is missing (24) or does not read (25) counts nothing and is reported. Each object-NPC spawn of
/// kind 1–3 carries its record's serial as `id_index`; record 2102, which names no `K_NPC` row and makes no spawn,
/// still takes its serial. Kinds 6, 8 and 9 count nothing and their spawns carry none. The `K_NPCPOS` rows follow
/// from E = 8. The rows name two servers, which is reported, and every row still counts.
#[test]
fn map_255_553_object_npc_serials_follow_zone_info_stored_order_q_2015() {
    let temp = tempfile::tempdir().unwrap();
    let n = 33;
    let unit = 4.0;
    let terrain = build_synthetic_terrain(n, unit, |_, _| 0.0);
    let ids: [(u32, u16); 8] = [
        (2201, 1),
        (2206, 6),
        (2202, 2),
        (2208, 8),
        (2203, 3),
        (2209, 9),
        (2101, 3),
        (2103, 2),
    ];
    let zone = build_synthetic_zone(
        n,
        unit,
        "zones/flat.csterrain",
        ids.iter()
            .map(|&(id, kind)| placed_object([40.0, 0.0, -40.0], id, kind, 0))
            .collect(),
        Vec::new(),
    );
    let record = |index: i16, kind: i16| MapObject {
        nation: 0,
        index,
        kind,
        controlled_number: 0,
        status: 1,
        x: 40.0,
        y: 0.0,
        z: 40.0,
    };
    let mut first = SyntheticSmd::new(n, unit);
    first.objects = vec![
        record(2201, 1),
        record(2206, 6),
        record(0, 1),
        record(2202, 2),
        record(2208, 8),
        record(-5, 3),
        record(2203, 3),
        record(2209, 9),
    ];
    let mut second = SyntheticSmd::new(n, unit);
    second.objects = vec![record(2101, 3), record(2102, 1), record(2103, 2)];
    let mut third = SyntheticSmd::new(n, unit);
    third.objects = vec![record(2301, 1), record(2306, 6)];

    let dir = temp.path().join("export");
    let monster = "9,9,100,0,0,0,0,1,0,100,0,0,0,0,1000,0,0,1000,0,0,0,0,100,1,1,1,0";
    let npcs: Vec<String> = ids
        .iter()
        .map(|&(sid, _)| format!("{sid},{sid},100,0,0,0,0,1,0,100,0,0,0,0,1000,0,0,1000,0,0,0,0,100,1,1,1,0"))
        .collect();
    write_synthetic_export(
        &dir,
        &[],
        &[
            "21,9,0,0,0,0,0,8,8,12,12,0,0,0,0,2,30,0,",
            "22,9,0,0,0,0,0,8,8,12,12,0,0,0,0,1,30,0,",
        ],
        &[],
        &[],
        &[monster],
        &npcs.iter().map(String::as_str).collect::<Vec<_>>(),
        &[
            ("first.smd", first.to_bytes()),
            ("second.smd", second.to_bytes()),
            ("third.smd", third.to_bytes()),
            ("broken.smd", vec![1, 2, 3]),
        ],
    );
    // Stored order: zone 22 first, then 23, 21, 24 (no map file), 26 (23's map again) and 25 (a map that does not
    // read). The rows name servers 1 and 2.
    fs::write(
        dir.join("ZONE_INFO.csv"),
        "ServerNo,ZoneNo,strZoneName,InitX,InitZ\n\
         1,22,first.smd,400,400\n\
         1,23,third.smd,400,400\n\
         2,21,second.smd,400,400\n\
         1,24,missing.smd,400,400\n\
         1,26,third.smd,400,400\n\
         1,25,broken.smd,400,400\n",
    )
    .unwrap();
    let export = ServerExport::open(&dir, None).unwrap();
    let numbering = ZoneNumbering::new([210, 220]);
    let client_zones = BTreeMap::from([210, 220].map(|id| {
        (
            id,
            ClientZoneData {
                zone: &zone,
                terrain: &terrain,
            },
        )
    }));
    let kept = kept_template_keys(&export);
    let out =
        convert_zones_for_test(&export, &dir, &numbering, &client_zones, &kept, &BTreeSet::new()).unwrap();

    let r = &out.report;
    assert_eq!(r.id_index_base, 8);
    assert_eq!((r.id_index_zone_rows, r.id_index_unread_zone_maps), (4, 2));
    assert_eq!((r.spawns_emitted, r.object_npc_spawns), (2, 8));
    let reason = "MAP-255 (Q-2015): ZONE_INFO rows name more than one server (1, 2); the map objects of every row are counted";
    assert!(
        r.warnings.iter().any(|warning| warning.reason == reason),
        "{:?}",
        r.warnings
    );

    let spawns = |zone: u16| -> Vec<(u32, Option<u32>)> {
        out.zone_servers[&zone]
            .spawns
            .iter()
            .map(|spawn| (spawn.template, spawn.id_index))
            .collect()
    };
    if cs_convert::server_zone_test_support::id_index_declared() {
        assert_eq!(
            spawns(220),
            [
                (9, Some(10)),
                (102_201, Some(0)),
                (102_206, None),
                (102_202, Some(1)),
                (102_208, None),
                (102_203, Some(2)),
                (102_209, None),
            ]
        );
        assert_eq!(
            spawns(210),
            [(9, Some(8)), (102_101, Some(4)), (102_103, Some(6))]
        );
        assert_eq!((r.id_index_spawns, r.id_index_object_npc_spawns), (2, 5));
        for server in out.zone_servers.values() {
            for spawn in server.spawns.iter().filter(|spawn| spawn.template > 100_000) {
                assert_eq!(spawn.count, 1, "{}", spawn.template);
            }
        }
        assert_id_index_ranges_disjoint(&out.zone_servers);
    } else {
        assert!(
            out.zone_servers
                .values()
                .flat_map(|server| &server.spawns)
                .all(|spawn| spawn.id_index.is_none())
        );
        assert_eq!((r.id_index_spawns, r.id_index_object_npc_spawns), (0, 0));
    }
}

/// MAP-255 (Q-2139): a spawn whose area lies wholly or partly outside the converted terrain (TER-033, here 128 m with
/// a one-cell margin, so x and -z from 4 to 124), or whose walk path leaves it, is left out with one report line naming
/// the zone and the area or point; the zone's other spawns convert.
#[test]
fn map_255_spawns_outside_the_terrain_are_left_out_q_2139() {
    let temp = tempfile::tempdir().unwrap();
    let n = 33;
    let unit = 4.0;
    let terrain = build_synthetic_terrain(n, unit, |_, _| 3.0);
    let zone = build_synthetic_zone(n, unit, "zones/edge.csterrain", Vec::new(), Vec::new());
    let dir = temp.path().join("export");
    write_synthetic_export(
        &dir,
        &["1,edge.smd,0,0"],
        &[
            "1,100,1,0,0,0,0,20,20,24,24,0,0,0,0,1,30,0,",
            "1,100,1,0,0,0,0,120,20,130,24,0,0,0,0,2,30,0,",
            "1,100,1,0,0,0,0,500,500,510,510,0,0,0,0,3,30,0,",
            "1,100,2,0,0,0,0,20,20,24,24,0,0,0,0,4,30,2,0020002002000020",
        ],
        &[],
        &[
            "1,10,10,2,2,10,10,2,2,10,10,2,2,10,10,2,2",
            "2,10,10,2,2,10,10,2,2,10,10,2,2,10,10,2,2",
        ],
        &["100,100,100,0,1,0,0,10,50,100,10,50,50,10,1500,2,5,2000,0,0,0,0,100,3,10,20,0"],
        &[],
        &[("edge.smd", SyntheticSmd::new(n, unit).to_bytes())],
    );
    let numbering = ZoneNumbering::new([10]);
    let client_zones = BTreeMap::from([(
        10_u16,
        ClientZoneData {
            zone: &zone,
            terrain: &terrain,
        },
    )]);
    let export = ServerExport::open(&dir, None).unwrap();
    let kept = kept_template_keys(&export);
    let out =
        convert_zones_for_test(&export, &dir, &numbering, &client_zones, &kept, &BTreeSet::new()).unwrap();
    let counts: Vec<u16> = out.zone_servers[&10]
        .spawns
        .iter()
        .map(|spawn| spawn.count)
        .collect();
    assert_eq!(counts, [1]);
    let skipped: Vec<&str> = out
        .report
        .skipped_spawns
        .iter()
        .map(|spawn| spawn.reason.as_str())
        .collect();
    assert_eq!(
        skipped,
        [
            "MAP-255 (Q-2139): zone 10's spawn area [120.0, -20.0, 130.0, -24.0] is not wholly inside the converted \
             terrain (TER-033)",
            "MAP-255 (Q-2139): zone 10's spawn area [500.0, -500.0, 510.0, -510.0] is not wholly inside the \
             converted terrain (TER-033)",
            "MAP-255 (Q-2139): zone 10's spawn path point [200.0, -20.0] is not inside the converted terrain \
             (TER-033)",
        ]
    );
}

/// MAP-905's stock places of the seven monuments, and a 40 m area around each as flag 0–6's (MAP-634), in world
/// coordinates.
const ISLAND_POINTS: [[i32; 2]; 7] = [
    [680, 715],
    [226, 468],
    [338, 638],
    [506, 510],
    [667, 384],
    [806, 540],
    [337, 308],
];

fn island_areas() -> Vec<Option<[f32; 4]>> {
    ISLAND_POINTS
        .iter()
        .map(|&[x, z]| {
            let (x, z) = (x as f32, -(z as f32));
            Some([x - 20.0, z - 20.0, x + 20.0, z + 20.0])
        })
        .collect()
}

/// A synthetic export with zone 64 (no server map) and the given NPC and `K_NPCPOS` rows, converted over a flat
/// client zone 640 with the island's flag areas.
fn island_zones(npcs: &[String], npcpos: &[String]) -> cs_convert::server_zone_test_support::ZonesOutput {
    let temp = tempfile::tempdir().unwrap();
    let n = 257usize;
    let unit = 4.0_f32;
    let terrain = build_synthetic_terrain(n, unit, |_, _| 1.0);
    let zone = build_synthetic_zone(n, unit, "zones/flat.csterrain", Vec::new(), Vec::new());
    let dir = temp.path().join("export");
    let monster =
        "7001,7001,100,0,1,0,0,10,50,100,10,50,50,10,1500,2,5,2000,0,0,0,0,100,3,10,20,0".to_owned();
    let npcs: Vec<&str> = npcs.iter().map(String::as_str).collect();
    let npcpos: Vec<&str> = npcpos.iter().map(String::as_str).collect();
    write_synthetic_export(
        &dir,
        &["64,gone64.smd,400,400"],
        &npcpos,
        &[],
        &["1,4,4,2,2,4,4,2,2,4,4,2,2,4,4,2,2"],
        &[monster.as_str()],
        &npcs,
        &[],
    );
    let export = ServerExport::open(&dir, None).unwrap();
    let numbering = ZoneNumbering::new([640]);
    let client = ClientZoneData {
        zone: &zone,
        terrain: &terrain,
    };
    let client_zones = BTreeMap::from([(640, client)]);
    let kept = kept_template_keys(&export);
    convert_zones_with_island_for_test(&export, &dir, &numbering, &client_zones, &kept, &island_areas())
        .unwrap()
}

/// An NPC row of `group` and `kind`.
fn island_npc(id: u32, group: u8, kind: u8) -> String {
    format!("{id},{id},100,{group},1,{kind},0,10,50,100,10,50,50,10,1500,2,5,2000,0,0,0,0,100,3,10,20,0")
}

/// A `K_NPCPOS` row in zone 64 with its area's centre at stock `(x, z)`.
fn island_spawn(npc: u32, [x, z]: [i32; 2]) -> String {
    format!(
        "64,{npc},100,0,0,0,0,{},{},{},{},0,0,0,0,1,120,0,",
        x - 1,
        z - 1,
        x + 1,
        z + 1
    )
}

/// MAP-905: each type-211 spawn in zone 640 is the objective of the flag area holding it; one in no area and a second
/// one in an area stay plain NPCs, reported; a zone with monuments but no arrival points gets them, reported.
#[test]
fn map_905_monuments_are_linked_by_area() {
    let npcs = [
        island_npc(24527, 1, 211),
        island_npc(24528, 2, 211),
        island_npc(24529, 4, 211),
    ];
    let npcpos = [
        island_spawn(24527, ISLAND_POINTS[0]),
        island_spawn(24528, ISLAND_POINTS[1]),
        island_spawn(24529, ISLAND_POINTS[3]),
        island_spawn(24527, [100, 100]),
        island_spawn(24528, [ISLAND_POINTS[0][0] + 5, ISLAND_POINTS[0][1]]),
    ];
    let out = island_zones(&npcs, &npcpos);
    let server = &out.zone_servers[&640];
    let mut linked: Vec<(u32, Option<u32>)> = server
        .spawns
        .iter()
        .map(|spawn| (spawn.template, spawn.objective))
        .collect();
    linked.sort_unstable();
    assert_eq!(
        linked,
        [
            (124_527, None),
            (124_527, Some(30_000)),
            (124_528, None),
            (124_528, Some(30_001)),
            (124_529, Some(30_003)),
        ]
    );
    let reasons: Vec<&str> = out
        .report
        .warnings
        .iter()
        .map(|warning| warning.reason.as_str())
        .filter(|reason| reason.starts_with("MAP-905"))
        .collect();
    assert_eq!(reasons.len(), 3, "{reasons:?}");
    assert!(reasons[0].contains("is in no flag area"), "{reasons:?}");
    assert!(reasons[1].contains("a second type-211 spawn"), "{reasons:?}");
    assert_eq!(
        reasons[2],
        "MAP-905: the zone has monuments but no arrival points; each nation's is supplied"
    );
    let binds: Vec<(u8, [f32; 3])> = server
        .binds
        .iter()
        .map(|bind| (bind.nation, bind.position))
        .collect();
    assert_eq!(binds, [(1, [810.0, 1.0, -780.0]), (2, [236.0, 1.0, -230.0])]);
}

/// MAP-905: a source with the templates but no monuments gets all seven at their places, linked, with the arrival
/// points, each reported.
#[test]
fn map_905_monuments_are_supplied() {
    let npcs = [
        island_npc(24527, 1, 0),
        island_npc(24528, 2, 0),
        island_npc(24529, 0, 0),
    ];
    let out = island_zones(&npcs, &[]);
    let server = &out.zone_servers[&640];
    let mut linked: Vec<(u32, Option<u32>)> = server
        .spawns
        .iter()
        .map(|spawn| (spawn.template, spawn.objective))
        .collect();
    linked.sort_unstable();
    assert_eq!(
        linked,
        [
            (124_527, Some(30_000)),
            (124_527, Some(30_004)),
            (124_527, Some(30_005)),
            (124_528, Some(30_001)),
            (124_528, Some(30_002)),
            (124_528, Some(30_006)),
            (124_529, Some(30_003)),
        ]
    );
    assert!(server.spawns.iter().all(|spawn| spawn.respawn == 120.0));
    let supplied = out
        .report
        .warnings
        .iter()
        .filter(|warning| warning.reason.starts_with("MAP-905: monument supplied"))
        .count();
    assert_eq!(supplied, 7);
    assert!(
        !out.report
            .warnings
            .iter()
            .any(|warning| warning.reason.contains("no arrival points"))
    );
    assert_eq!(server.binds.len(), 2);
}

/// MAP-905: a source with no type-211 NPC gets one per nation, with MAP-905's look, level and hp; delays of a second
/// where 0 would be refused.
#[test]
fn map_905_monument_templates_are_supplied() {
    let temp = tempfile::tempdir().unwrap();
    let dir = temp.path().join("export");
    let monster = "7001,7001,100,0,1,0,0,10,50,100,10,50,50,10,1500,2,5,2000,0,0,0,0,100,3,10,20,0";
    write_synthetic_export(
        &dir,
        &["64,gone64.smd,400,400"],
        &[],
        &[],
        &["1,4,4,2,2,4,4,2,2,4,4,2,2,4,4,2,2"],
        &[monster],
        &[island_npc(16095, 0, 0).as_str()],
        &[],
    );
    let mut export = ServerExport::open(&dir, None).unwrap();
    let reasons = supply_island_templates_for_test(&mut export).unwrap();
    assert_eq!(reasons.len(), 3, "{reasons:?}");
    let npcs = &export.tables["K_NPC"];
    let value = |npc: i32, column: &str| {
        let row = npcs
            .rows
            .iter()
            .find(|row| npcs.cell(row, "sSid") == Some(&Cell::Integer(npc)))
            .unwrap();
        npcs.cell(row, column).cloned()
    };
    for (npc, group, look) in [(24527, 1, 14003), (24528, 2, 14004), (24529, 0, 14006)] {
        assert_eq!(value(npc, "byType"), Some(Cell::Integer(211)));
        assert_eq!(value(npc, "byGroup"), Some(Cell::Integer(group)));
        assert_eq!(value(npc, "sPid"), Some(Cell::Integer(look)));
        assert_eq!(value(npc, "iHpPoint"), Some(Cell::Integer(350_000)));
        assert_eq!(value(npc, "sLevel"), Some(Cell::Integer(80)));
        assert_eq!(value(npc, "sAttackDelay"), Some(Cell::Integer(1000)));
    }
    let again = supply_island_templates_for_test(&mut export).unwrap();
    assert!(again.is_empty(), "a source with type-211 NPCs gets none");
}

/// A synthetic export with zones 71 and 31 (no server maps) and the given `K_NPCPOS` rows, converted over flat client
/// zones at height 1: the contest's zones (KOP-355).
fn contest_zones(
    npcpos: &[&str],
    prize_converts: bool,
) -> (ZoneNumbering, cs_convert::server_zone_test_support::ZonesOutput) {
    let temp = tempfile::tempdir().unwrap();
    let n = 257usize;
    let unit = 4.0_f32;
    let terrain = build_synthetic_terrain(n, unit, |_, _| 1.0);
    let zone = build_synthetic_zone(n, unit, "zones/flat.csterrain", Vec::new(), Vec::new());
    let dir = temp.path().join("export");
    let row =
        |id: u32| format!("{id},{id},100,0,1,0,0,10,50,100,10,50,50,10,1500,2,5,2000,0,0,0,0,100,3,10,20,0");
    let monsters: Vec<String> = [7001].map(row).to_vec();
    let monsters: Vec<&str> = monsters.iter().map(String::as_str).collect();
    let npcs: Vec<String> = [601, 602, 16095].map(row).to_vec();
    let npcs: Vec<&str> = npcs.iter().map(String::as_str).collect();
    write_synthetic_export(
        &dir,
        &["71,gone71.smd,400,400", "31,gone31.smd,400,400"],
        npcpos,
        &[],
        &["1,4,4,2,2,4,4,2,2,4,4,2,2,4,4,2,2"],
        &monsters,
        &npcs,
        &[],
    );
    let export = ServerExport::open(&dir, None).unwrap();
    let converted: Vec<u32> = if prize_converts { vec![710, 310] } else { vec![710] };
    let numbering = ZoneNumbering::new(converted.iter().copied());
    let client = ClientZoneData {
        zone: &zone,
        terrain: &terrain,
    };
    let client_zones: BTreeMap<u16, ClientZoneData<'_>> = converted
        .iter()
        .map(|&id| (u16::try_from(id).unwrap(), client))
        .collect();
    let kept = kept_template_keys(&export);
    let out =
        convert_zones_for_test(&export, &dir, &numbering, &client_zones, &kept, &BTreeSet::new()).unwrap();
    (numbering, out)
}

/// KOP-355, KOP-356, MAP-904: with the monument, the gate and the keeper spawned and exchange 478 in the export, the
/// contest, its schedule, the monument's spawn and both dialogues wait as profile keys, with the notices in strings.
#[test]
fn kop_355_356_the_contest_waits_with_its_dialogues() {
    let (numbering, out) = contest_zones(
        &[
            "71,601,100,0,0,0,0,4,4,8,8,0,0,0,0,1,600,0,",
            "71,602,100,0,0,0,0,12,12,16,16,0,0,0,0,1,60,0,",
            "31,16095,100,0,0,0,0,4,4,8,8,0,0,0,0,1,30,0,",
        ],
        true,
    );
    assert!(
        !out.report
            .warnings
            .iter()
            .any(|warning| warning.reason.contains("MAP-904")),
        "nothing supplied"
    );
    let none = (0, 0);
    let (waiting, reasons, strings) = contest_for_test(
        &numbering,
        &out,
        Some((
            [
                (389_160_000, 1),
                (389_161_000, 1),
                (389_162_000, 1),
                (389_163_000, 1),
                none,
            ],
            [(389_190_000, 1), none, none, none, none],
        )),
    )
    .unwrap();
    assert_eq!(
        reasons,
        [
            "KOP-356: the chamber at stock (940, 186) in zone 31 can also be walked into: neither the server map nor the client's walls close it"
        ]
    );
    let contest = &waiting["contest"][0];
    assert_eq!(contest["id"].as_integer(), Some(1));
    assert_eq!(contest["name"].as_str(), Some("ko.text.12300"));
    assert_eq!(contest["field"].as_integer(), Some(710));
    assert_eq!(contest["prize"].as_integer(), Some(310));
    assert_eq!(contest["exclusive_seconds"].as_integer(), Some(3600));
    assert_eq!(
        contest["arrivals"],
        toml::Value::try_from(vec![
            toml::toml! { nation = 1 position = [78.0, 1.0, -730.0] },
            toml::toml! { nation = 2 position = [245.0, 1.0, -950.0] },
        ])
        .unwrap()
    );
    assert_eq!(contest["timer"]["assault"].as_integer(), Some(4));
    let notices = contest["notices"].as_table().unwrap();
    assert_eq!(notices.len(), 6);
    for id in notices.values() {
        let text = &strings[id.as_str().unwrap()];
        assert!(text.contains("{contest}"), "{text}");
    }
    assert!(strings[notices["won"].as_str().unwrap()].contains("{nation}"));
    let schedule = waiting["war.contest.1"].as_array().unwrap();
    let starts: Vec<&str> = schedule
        .iter()
        .map(|start| start["start"].as_str().unwrap())
        .collect();
    assert_eq!(starts, ["01:00", "05:00", "09:00", "13:00", "17:00", "21:00"]);
    assert_eq!(
        waiting["spawn.contest"],
        toml::Value::try_from(vec![toml::toml! { zone = 710 template = 100601 contest = 1 }]).unwrap()
    );

    let dialogues = waiting["contest_dialogue"].as_array().unwrap();
    let events = |template: i64| -> (i64, BTreeMap<i64, toml::Table>) {
        let dialogue = dialogues
            .iter()
            .find(|dialogue| dialogue["template"].as_integer() == Some(template))
            .unwrap();
        let events = dialogue["events"]
            .as_array()
            .unwrap()
            .iter()
            .map(|event| {
                (
                    event["id"].as_integer().unwrap(),
                    event.as_table().unwrap().clone(),
                )
            })
            .collect();
        (dialogue["talk_arg"].as_integer().unwrap(), events)
    };
    let choice = |event: &toml::Table, index: usize| {
        event["do"][0]["choices"][index]
            .get("event")
            .and_then(toml::Value::as_integer)
    };

    // The gate: "enter" for a character that may enter, else the text that it may not.
    let (first, gate) = events(100_602);
    assert_eq!(gate[&first]["do"][0]["text"].as_str(), Some("ko.quest_talk.4470"));
    let enter = &gate[&choice(&gate[&first], 0).unwrap()];
    assert_eq!(enter["when"][0]["op"].as_str(), Some("contest_entry"));
    assert_eq!(enter["do"][0]["op"].as_str(), Some("contest_enter"));
    assert_eq!(
        gate[&enter["else"].as_integer().unwrap()]["do"][0]["text"].as_str(),
        Some("ko.quest_talk.4471")
    );

    // The keeper: the crystal by exchange 478 after each fragment is checked, and the chamber after the crystal and
    // the three keys, for the party, in zone 310.
    let (first, keeper) = events(116_095);
    assert_eq!(
        keeper[&first]["do"][0]["text"].as_str(),
        Some("ko.quest_talk.4431")
    );
    let follow = |mut id: i64, texts: &[&str]| -> toml::Table {
        for text in texts {
            let event = &keeper[&id];
            assert_eq!(
                keeper[&event["else"].as_integer().unwrap()]["do"][0]["text"].as_str(),
                Some(*text)
            );
            if event["do"][0]["op"].as_str() != Some("run") || text == texts.last().unwrap() {
                return event.clone();
            }
            id = event["do"][0]["event"].as_integer().unwrap();
        }
        unreachable!()
    };
    let crystal = &keeper[&choice(&keeper[&first], 0).unwrap()];
    let made = follow(
        choice(crystal, 0).unwrap(),
        &[
            "ko.quest_talk.4433",
            "ko.quest_talk.4434",
            "ko.quest_talk.4435",
            "ko.quest_talk.4436",
        ],
    );
    assert_eq!(made["do"][0]["event"].as_integer(), Some((1_i64 << 31) + 8 * 478));
    let chamber = &keeper[&choice(&keeper[&first], 1).unwrap()];
    let moved = follow(
        choice(chamber, 0).unwrap(),
        &[
            "ko.quest_talk.4437",
            "ko.quest_talk.4438",
            "ko.quest_talk.4439",
            "ko.quest_talk.4440",
        ],
    );
    let actions = moved["do"].as_array().unwrap();
    let taken: Vec<i64> = actions
        .iter()
        .filter(|action| action["op"].as_str() == Some("take_item"))
        .map(|action| action["item"].as_integer().unwrap())
        .collect();
    assert_eq!(taken, [389_190_000, 389_164_000, 389_165_000, 389_166_000]);
    let teleport = actions.last().unwrap();
    assert_eq!(
        teleport.as_table().unwrap(),
        &toml::toml! { op = "teleport" zone = 310 position = [940.0, 1.0, -186.0] for = "party" for_zones = [310] }
    );
}

/// MAP-904: a source without the monument gets the monument and the gate at their stock places, reported; without
/// exchange 478 the keeper's event makes the crystal itself; without zone 31 there is no contest.
#[test]
fn map_904_the_monument_and_gate_are_supplied() {
    let (numbering, out) = contest_zones(&["31,16095,100,0,0,0,0,4,4,8,8,0,0,0,0,1,30,0,"], true);
    let supplied: Vec<&str> = out
        .report
        .warnings
        .iter()
        .map(|warning| warning.reason.as_str())
        .filter(|reason| reason.starts_with("MAP-904"))
        .collect();
    assert_eq!(
        supplied,
        [
            "MAP-904: NPC 601 supplied at stock (1013, 993): the source places no monument in zone 71",
            "MAP-904: NPC 602 supplied at stock (1027, 1019): the source places no monument in zone 71",
        ]
    );
    let field = &out.zone_servers[&710];
    let monument = field
        .spawns
        .iter()
        .find(|spawn| spawn.template == 100_601)
        .unwrap();
    assert_eq!(monument.count, 1);
    assert_eq!(monument.respawn, 600.0);
    let (waiting, reasons, _) = contest_for_test(&numbering, &out, None).unwrap();
    assert!(waiting.contains_key("contest"));
    assert!(
        reasons
            .iter()
            .any(|reason| reason.starts_with("KOP-356: the export has no exchange 478")),
        "{reasons:?}"
    );
    let keeper = waiting["contest_dialogue"]
        .as_array()
        .unwrap()
        .iter()
        .find(|dialogue| dialogue["template"].as_integer() == Some(116_095))
        .unwrap();
    assert!(keeper.get("exchanges").is_none());
    let gives = keeper["events"]
        .as_array()
        .unwrap()
        .iter()
        .flat_map(|event| event["do"].as_array().unwrap())
        .any(|action| {
            action["op"].as_str() == Some("give_item") && action["item"].as_integer() == Some(389_190_000)
        });
    assert!(gives);

    let (numbering, out) = contest_zones(&[], false);
    assert!(
        !out.report
            .warnings
            .iter()
            .any(|warning| warning.reason.starts_with("MAP-904"))
    );
    let (waiting, reasons, _) = contest_for_test(&numbering, &out, None).unwrap();
    assert!(!waiting.contains_key("contest"));
    assert_eq!(
        reasons,
        ["KOP-355: contest 1 is left out: zones 71 and 31 don't both convert"]
    );
}

/// MAP-904: a source with zones 71 and 31 but no rows for the monument and the gate gets both, with MAP-904's look,
/// level, hp and defence, reported; a source without zone 31 gets none.
#[test]
fn map_904_missing_templates_are_supplied() {
    let write = |zones: &[&str]| {
        let temp = tempfile::tempdir().unwrap();
        let dir = temp.path().join("export");
        let row = |id: u32| {
            format!("{id},{id},100,0,1,0,0,10,50,100,10,50,50,10,1500,2,5,2000,0,0,0,0,100,3,10,20,0")
        };
        let monsters = [row(7001)];
        let npcs = [row(16095)];
        write_synthetic_export(
            &dir,
            zones,
            &[],
            &[],
            &["1,4,4,2,2,4,4,2,2,4,4,2,2,4,4,2,2"],
            &[monsters[0].as_str()],
            &[npcs[0].as_str()],
            &[],
        );
        let export = ServerExport::open(&dir, None).unwrap();
        (temp, export)
    };
    let (_temp, mut export) = write(&["71,gone71.smd,400,400", "31,gone31.smd,400,400"]);
    let reasons = supply_contest_templates_for_test(&mut export).unwrap();
    assert_eq!(
        reasons,
        [
            "MAP-904: template of NPC 601 supplied: the source has zones 71 and 31 but no such row",
            "MAP-904: template of NPC 602 supplied: the source has zones 71 and 31 but no such row",
        ]
    );
    let npcs = &export.tables["K_NPC"];
    let value = |npc: i32, column: &str| {
        let row = npcs
            .rows
            .iter()
            .find(|row| npcs.cell(row, "sSid") == Some(&Cell::Integer(npc)))
            .unwrap();
        npcs.cell(row, column).cloned()
    };
    assert_eq!(value(601, "sPid"), Some(Cell::Integer(30020)));
    assert_eq!(value(601, "iHpPoint"), Some(Cell::Integer(700_000)));
    assert_eq!(value(601, "sAc"), Some(Cell::Integer(15_000)));
    assert_eq!(value(601, "sLevel"), Some(Cell::Integer(100)));
    assert_eq!(value(601, "byGroup"), Some(Cell::Integer(0)));
    assert_eq!(
        value(601, "sAttackDelay"),
        Some(Cell::Integer(1000)),
        "0 is refused"
    );
    assert_eq!(
        value(602, "sStandtime"),
        Some(Cell::Integer(1000)),
        "0 is refused"
    );
    assert_eq!(value(602, "sPid"), Some(Cell::Integer(30100)));
    assert_eq!(value(602, "strName"), Some(Cell::Text(String::new())));
    assert_eq!(npcs.rows.len(), 3);

    let (_temp, mut export) = write(&["71,gone71.smd,400,400"]);
    assert!(supply_contest_templates_for_test(&mut export).unwrap().is_empty());
    assert_eq!(export.tables["K_NPC"].rows.len(), 1);
}

/// MAP-906: in the castle's zone, the server map's kind-9 object of a type-61 template becomes the monument's spawn
/// with the castle's objective, reported; tile events 37 and 33 become the base field's areas (code 9037).
#[test]
fn map_906_the_castle_map_gives_monument_and_base_field() {
    let temp = tempfile::tempdir().unwrap();
    let n = 257usize;
    let unit = 4.0_f32;
    let terrain = build_synthetic_terrain(n, unit, |_, _| 1.0);
    let zone = build_synthetic_zone(n, unit, "zones/flat.csterrain", Vec::new(), Vec::new());
    let mut smd = SyntheticSmd::new(n, unit);
    for tx in 10..20 {
        for tz in 10..20 {
            smd.set_tile(tx, tz, 37);
        }
    }
    for tx in 30..34 {
        for tz in 30..34 {
            smd.set_tile(tx, tz, 33);
            smd.set_tile(tx + 10, tz, 30);
            smd.set_tile(tx + 20, tz, 35);
        }
    }
    smd.objects.push(MapObject {
        nation: 0,
        index: 541,
        kind: 9,
        controlled_number: 0,
        status: 0,
        x: 506.0,
        y: 1.0,
        z: 864.0,
    });
    let dir = temp.path().join("export");
    let monster = "7001,7001,100,0,1,0,0,10,50,100,10,50,50,10,1500,2,5,2000,0,0,0,0,100,3,10,20,0";
    let monument = "541,541,100,0,0,61,0,100,0,1000,50,50,50,50,1500,0,0,2000,0,0,0,0,100,3,10,20,0";
    write_synthetic_export(
        &dir,
        &["30,war.smd,400,400"],
        &[],
        &[],
        &["1,4,4,2,2,4,4,2,2,4,4,2,2,4,4,2,2"],
        &[monster],
        &[monument],
        &[("war.smd", smd.to_bytes())],
    );
    let export = ServerExport::open(&dir, None).unwrap();
    let numbering = ZoneNumbering::new([300]);
    let client = ClientZoneData {
        zone: &zone,
        terrain: &terrain,
    };
    let client_zones = BTreeMap::from([(300, client)]);
    let kept = kept_template_keys(&export);
    let out =
        convert_zones_for_test(&export, &dir, &numbering, &client_zones, &kept, &BTreeSet::new()).unwrap();
    let server = &out.zone_servers[&300];
    let monuments: Vec<(u32, Option<u32>)> = server
        .spawns
        .iter()
        .filter(|spawn| spawn.objective.is_some())
        .map(|spawn| (spawn.template, spawn.objective))
        .collect();
    assert_eq!(monuments, [(100_541, Some(40_000))]);
    let base_areas = server.areas.iter().filter(|area| area.code == 9037).count();
    assert_eq!(base_areas, 2, "one rectangle of 37 and one of 33");
    let reasons: Vec<&str> = out
        .report
        .warnings
        .iter()
        .map(|warning| warning.reason.as_str())
        .filter(|reason| reason.starts_with("MAP-906"))
        .collect();
    assert_eq!(reasons.len(), 2, "{reasons:?}");
    assert!(
        reasons[0].contains("from the server map's object of kind 9"),
        "{reasons:?}"
    );
    assert!(
        reasons[1].contains("where bases may stand (area 9037)"),
        "{reasons:?}"
    );
}
