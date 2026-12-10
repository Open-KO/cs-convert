//! Real-export zone acceptance (T-SVD-09). The harness reports missing input as a skip.

use std::{
    collections::{BTreeMap, BTreeSet},
    env, fs,
    path::Path,
    process::Command,
};

use cs_convert::server_zone_test_support::{
    ClientZoneData, ZoneNumbering, ZonesOutput, convert_zones_for_test, kept_template_keys,
    verify::{check_spawns, check_walk_grid},
};
use cs_formats::{
    terrain::{self, Terrain},
    zone::Zone,
};
use ko_formats::{
    server_export::ServerExport,
    server_maps::{Smd, read_smd},
};

fn main() {
    let Some(server_dir) = env::var_os("CS_KO_SERVER_DIR") else {
        println!("SKIPPED: CS_KO_SERVER_DIR unset");
        return;
    };
    let Some(client_dir) = env::var_os("CS_KO_CLIENT_DIR") else {
        println!("SKIPPED: CS_KO_CLIENT_DIR unset");
        return;
    };

    let server_dir = Path::new(&server_dir);
    let client_dir = Path::new(&client_dir);
    let export = ServerExport::open(server_dir, None).expect("real server export opens");

    // Convert stock client zones + terrains into a temporary directory under CARGO_TARGET_DIR.
    let target_root = env::var_os("CARGO_TARGET_DIR")
        .map(std::path::PathBuf::from)
        .expect("set CARGO_TARGET_DIR for the real-export acceptance test");
    fs::create_dir_all(&target_root).unwrap();
    let temp = tempfile::tempdir_in(&target_root).unwrap();
    let kept = kept_template_keys(&export);
    let (numbering, out, placed) = convert_with_jobs(
        &export,
        server_dir,
        client_dir,
        &temp.path().join("one"),
        "1",
        &kept,
    );
    let (_, parallel, _) = convert_with_jobs(
        &export,
        server_dir,
        client_dir,
        &temp.path().join("eight"),
        "8",
        &kept,
    );
    assert_eq!(out.assets.len(), parallel.assets.len());
    for (single, parallel) in out.assets.iter().zip(&parallel.assets) {
        assert_eq!(single.id, parallel.id);
        assert!(
            single.bytes == parallel.bytes,
            "{} differs across job counts",
            single.id
        );
    }
    assert_eq!(out.strings, parallel.strings);
    assert_eq!(
        serde_json::to_value(&out.report).unwrap(),
        serde_json::to_value(&parallel.report).unwrap()
    );

    // T-SVD-09 zone half assertions:
    assert_eq!(out.report.smd_parsed, 19, "19 of 19 map files must parse");
    assert_eq!(out.report.smd_failed, 0);
    assert_eq!(
        out.report.ground_comparisons.len(),
        out.zone_servers.len(),
        "height comparison reported for every converted zone"
    );
    assert_eq!(out.report.spawns_input_rows, 799);
    assert_eq!(out.report.spawns_emitted, 799);
    assert_eq!(out.zone_servers.len(), 22);
    // K_NPCPOS spawns have an `area`; MAP-553's object NPCs (Q-1610) a `position`, after them.
    let row_spawns = |server: &cs_formats::zone_server::ZoneServer| {
        server
            .spawns
            .iter()
            .filter(|spawn| spawn.position.is_none())
            .count()
    };
    let spawn_zones: BTreeSet<_> = out
        .zone_servers
        .iter()
        .filter_map(|(&zone, server)| (row_spawns(server) > 0).then_some(zone))
        .collect();
    assert_eq!(spawn_zones, BTreeSet::from([10, 20, 210]));
    assert_eq!(out.zone_servers.values().map(row_spawns).sum::<usize>(), 799);
    assert_eq!(
        out.assets
            .iter()
            .filter(|asset| asset.id.as_str().ends_with(".cswalk"))
            .count(),
        16
    );

    assert_objects_pair_by_event_id(&export, server_dir, &numbering, &out, &placed);

    // MAP-266 numeric checks across all real maps and spawns.
    let spawn_check = check_spawns(&export, &numbering, &kept, &BTreeSet::new(), &out.zone_servers)
        .expect("MAP-266 spawn mirror check");
    assert_eq!(spawn_check.mismatches, 0);

    for asset in &out.assets {
        if let Some(stem) = asset
            .id
            .as_str()
            .strip_prefix("zones/")
            .and_then(|s| s.strip_suffix(".cswalk"))
        {
            cs_formats::walk::validate(&asset.bytes).expect("real .cswalk validates");
            let smd_path = export
                .maps
                .iter()
                .find(|p| {
                    p.file_name()
                        .and_then(|n| n.to_str())
                        .is_some_and(|n| n.eq_ignore_ascii_case(&format!("{stem}.smd")))
                })
                .expect("matching stock .smd");
            let smd: Smd = read_smd(&fs::read(server_dir.join(smd_path)).unwrap()).unwrap();
            let check = check_walk_grid(&smd, &asset.bytes).expect("MAP-266 walk grid check");
            assert_eq!(check.mismatches, 0, "MAP-266 walk grid mismatch for {stem}");
        }
    }
    println!("PASSED T-SVD-09 zone half");
}

fn convert_with_jobs(
    export: &ServerExport,
    server_dir: &Path,
    client_dir: &Path,
    client_out: &Path,
    jobs: &str,
    kept: &BTreeSet<u32>,
) -> (ZoneNumbering, ZonesOutput, Placed) {
    let status = Command::new(env!("CARGO_BIN_EXE_cs-convert"))
        .arg("convert")
        .arg("--client")
        .arg(client_dir)
        .arg("--out")
        .arg(client_out)
        .args(["--jobs", jobs])
        .args(["--only", "zones,gtd,n3shape,texture,fxb,sound-table"])
        .status()
        .expect("cs-convert client zones runs");
    assert!(status.success(), "client zone conversion failed: {status}");

    let pkg = client_out.join("ko1534.base");
    let zones_toml: toml::Value =
        toml::from_str(&fs::read_to_string(pkg.join("tables/zones.toml")).unwrap()).unwrap();
    let zone_rows = zones_toml["row"].as_array().unwrap();

    let mut zone_assets: BTreeMap<String, Zone> = BTreeMap::new();
    let mut terrain_assets: BTreeMap<String, Terrain> = BTreeMap::new();
    let mut zone_id_to_assets: BTreeMap<u16, (String, String)> = BTreeMap::new();
    for row in zone_rows {
        let id = row["id"].as_integer().unwrap() as u16;
        let zone_asset_id = row["zone"].as_str().unwrap().to_owned();
        if !zone_assets.contains_key(&zone_asset_id) {
            let bytes = fs::read(pkg.join(&zone_asset_id)).unwrap();
            let parsed = Zone::from_slice(&bytes).unwrap();
            let terrain_id = parsed.header.terrain.clone();
            terrain_assets.entry(terrain_id).or_insert_with_key(|id| {
                let bytes = fs::read(pkg.join(id)).unwrap();
                terrain::read(&bytes).unwrap()
            });
            zone_assets.insert(zone_asset_id.clone(), parsed);
        }
        let terrain_id = zone_assets[&zone_asset_id].header.terrain.clone();
        zone_id_to_assets.insert(id, (zone_asset_id, terrain_id));
    }

    let numbering = ZoneNumbering::new(zone_id_to_assets.keys().map(|&id| u32::from(id)));
    let client_zones: BTreeMap<u16, ClientZoneData<'_>> = zone_id_to_assets
        .iter()
        .map(|(&id, (z_id, t_id))| {
            (
                id,
                ClientZoneData {
                    zone: &zone_assets[z_id],
                    terrain: &terrain_assets[t_id],
                },
            )
        })
        .collect();
    let placed = client_zones
        .iter()
        .map(|(&id, data)| {
            let objects = data.zone.objects.iter();
            (
                id,
                objects
                    .map(|object| (object.event_id, object.event_kind))
                    .collect(),
            )
        })
        .collect();
    // MAP-255's still templates need the converted looks and templates: server_export_stock checks the headings.
    let out = convert_zones_for_test(
        export,
        server_dir,
        &numbering,
        &client_zones,
        kept,
        &BTreeSet::new(),
    )
    .expect("real server zone conversion succeeds");
    (numbering, out, placed)
}

/// Each converted zone's placed objects as (event id, event kind).
type Placed = BTreeMap<u16, BTreeSet<(u32, u16)>>;

/// MAP-144, MAP-553 (Q-1574): objects pair with their records by event id. Ids and counts only.
fn assert_objects_pair_by_event_id(
    export: &ServerExport,
    server_dir: &Path,
    numbering: &ZoneNumbering,
    out: &ZonesOutput,
    placed: &Placed,
) {
    use cs_formats::zone_server::{ObjectService, WarpTrigger};

    // The town: both gates (warp, with their nation) and the anvil (service).
    let town = &out.zone_servers[&210];
    let object = |id: u32| {
        town.objects
            .iter()
            .find(|object| object.event_id == id)
            .unwrap_or_else(|| panic!("zone 210 object {id}"))
    };
    for gate in [4013, 4014] {
        assert_eq!(object(gate).service, ObjectService::Warp, "{gate}");
        assert_ne!(object(gate).nation, 0, "gate {gate} carries its nation");
    }
    // MAP-553 (Q-1610): record 5001 makes no object; its object NPC (the anvil) opens the anvil menu.
    assert!(town.objects.iter().all(|object| object.event_id != 5001));
    // The stock warp list has six destinations per gate in these ranges (no 2112 or 2122): every one of them is
    // kept and triggers its gate.
    for (ids, gate) in [(2111..=2117, 4014), (2121..=2127, 4013)] {
        let warps: Vec<_> = town.warps.iter().filter(|warp| ids.contains(&warp.id)).collect();
        assert_eq!(warps.len(), 6, "zone 210 warps {ids:?}");
        for warp in warps {
            assert_eq!(
                warp.trigger,
                Some(WarpTrigger::Object { object: gate }),
                "warp {}",
                warp.id
            );
        }
    }
    assert!(
        out.zone_servers[&10].binds.iter().any(|bind| bind.id == 102),
        "zone 10 bind 102"
    );

    // Every record of kind 0, 5 or 7 (but 5001) whose index a placed object of its kind carries yields an object.
    let zone_info = &export.tables["ZONE_INFO"];
    let mut paired = 0;
    for row in &zone_info.rows {
        let int = |column| match zone_info.cell(row, column) {
            Some(ko_formats::server_export::Cell::Integer(value)) => *value,
            _ => panic!("{column}"),
        };
        let name = match zone_info.cell(row, "strZoneName") {
            Some(ko_formats::server_export::Cell::Text(name)) => {
                ko_formats::server_export::map_file_name(name)
            }
            _ => panic!("strZoneName"),
        };
        let Some(zone) = u16::try_from(int("ZoneNo"))
            .ok()
            .and_then(|stock| numbering.resolve_converted(stock))
        else {
            continue;
        };
        let Some(server) = out.zone_servers.get(&zone) else {
            continue;
        };
        let path = export
            .maps
            .iter()
            .find(|path| {
                path.file_name()
                    .and_then(|name| name.to_str())
                    .is_some_and(|file| file.eq_ignore_ascii_case(&name))
            })
            .unwrap_or_else(|| panic!("map {name}"));
        let smd = read_smd(&fs::read(server_dir.join(path)).unwrap()).unwrap();
        for record in &smd.objects {
            let (Ok(id), Ok(kind)) = (u32::try_from(record.index), u16::try_from(record.kind)) else {
                continue;
            };
            if id == 0 || id == 5001 || !matches!(kind, 0 | 5 | 7) || !placed[&zone].contains(&(id, kind)) {
                continue;
            }
            assert!(
                server.objects.iter().any(|object| object.event_id == id),
                "zone {zone} record {id} (kind {kind}) has no object"
            );
            paired += 1;
        }
    }
    println!("MAP-553 (Q-1574): {paired} records paired by event id");
}
