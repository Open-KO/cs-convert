#[path = "common/profile_loader.rs"]
mod profile_loader;
#[path = "common/program.rs"]
mod program;

mod pack_support;
mod zone_fixture;
mod zone_numeric;

use std::{
    collections::{BTreeMap, BTreeSet},
    env,
    ffi::OsStr,
    fs,
    path::{Path, PathBuf},
    process::Command,
};

use cs_convert::{
    index::ClientIndex,
    mesh::{MaterialOwner, map_material},
};
use cs_formats::{
    mesh::ColourOp,
    shape::ShapeAsset,
    table::{self, NoResolver, SourceOptions},
    zone::{CellType, Zone},
};
use cs_pack_core::{BlobStore, Limits, PackageManifest};
use cs_profile::{FolderSource, MemorySource, Origin, Profile, ProfileSource, ProfileValue, engine};
use ko_formats::{
    terrain::gtd,
    zones::{self, Layout, ZonesTable},
};
use serde_json::Value;

const CONVERT: &str = env!("CARGO_BIN_EXE_cs-convert");

#[test]
fn t_conv_01_t_conv_03_t_zon_02_t_kop_08_map_130_to_149_synthetic_zone_pipeline() {
    let temp = tempfile::tempdir().unwrap();
    let client = temp.path().join("client");
    let placement = zone_fixture::placement(Layout::Current);
    let extra = zone_fixture::conversion_extra();
    let flags = zone_fixture::conversion_flags();
    let shape = {
        let placed = zones::ObjectPlacement::from_slice(&placement).unwrap();
        placement[placed.objects[0].shape_bytes.clone()].to_vec()
    };
    for (file, bytes) in [
        ("data/Zones.tbl", zone_fixture::conversion_table()),
        ("data/Sound.tbl", zone_fixture::sound_table(&[5, 6, 8, 9])),
        ("fixture/sample.gtd", zone_fixture::conversion_terrain()),
        ("fixture/sample.opd", placement.clone()),
        ("fixture/sample.opdext", extra.clone()),
        ("fixture/sample.opdsub", zone_fixture::effects(Layout::Current)),
        ("fixture/flame.fxb", zone_fixture::empty_bundle()),
        ("fixture/sample.n3sky", zone_fixture::sky()),
        ("fixture/sample.glo", zone_fixture::lights()),
        ("fixture/sample.ens", zone_fixture::area_sounds(2)),
        ("snd/sample.wav", WAV.to_vec()),
        ("snd/song.wav", WAV.to_vec()),
        (
            "fixture/sample.evtsub",
            zone_fixture::event_areas(Layout::Current),
        ),
        ("fixture/conversion.flag", flags.clone()),
        ("fixture/minimap.dxt", zone_fixture::dxt()),
        ("misc/flag/fabric.dxt", zone_fixture::dxt()),
        ("misc/bird/sample_bird.lst", zone_fixture::BIRD_LIST.to_vec()),
        ("fixture/sample.brd", zone_fixture::BIRD.to_vec()),
        ("fixture/sample.n3shape", shape),
    ] {
        let path = client.join(file);
        fs::create_dir_all(path.parent().unwrap()).unwrap();
        fs::write(path, bytes).unwrap();
    }
    program::write_program(&client);

    let [one, eight] = ["one", "eight"].map(|path| temp.path().join(path));
    convert(&client, &one, "1", true);
    convert(&client, &eight, "8", true);
    assert_eq!(compare_folders(&one, &eight).1, 0);

    // MAP-223: the verifier samples the minimap picture of every converted zone row. This placement stores a
    // 16 m map over a 128 m terrain, so the picture's rectangle (MAP-134) is not the terrain the stock picture
    // covers (51j §11.2) and the check reports it.
    let verified = Command::new(CONVERT)
        .arg("verify")
        .arg("--client")
        .arg(&client)
        .arg("--out")
        .arg(&one)
        .output()
        .unwrap();
    let verified: Value = serde_json::from_slice(&verified.stdout).unwrap();
    assert_eq!(verified["failures"]["MAP-223 minimap sample points"], 1);
    assert_eq!(
        verified["diagnostics"]["MAP-223 minimap sample points"],
        "zone 10: MAP-223 minimap texel differs from the stock rule of 51j §11.2"
    );

    let package = one.join("ko1534.base");
    let profile = profile(&package);
    check_kop_values(&profile);
    let engine_tables = engine::engine_tables().unwrap();
    let engine_columns = engine_tables.get("zones").unwrap().columns();
    let profile_columns = profile.tables().schema("zones").unwrap().columns();
    let (extension, profile_columns) = profile_columns.split_last().unwrap();
    assert_eq!(extension.name, "ko_free_for_all");
    assert_eq!(profile_columns, engine_columns);
    let compiled = compile_table(&package, &profile);
    let table = table::Table::from_bytes(&compiled).unwrap();
    let rows: Vec<_> = table.rows().collect();
    assert_eq!(rows.len(), 4);
    let string = |row: usize, col: &str| rows[row].get(col).unwrap();
    assert_eq!(string(0, "zone"), table::Value::Asset("zones/sample.cszone"));
    assert_eq!(string(1, "zone"), string(0, "zone"));
    assert_eq!(string(2, "zone"), table::Value::Asset("zones/sample.110.cszone"));
    assert_eq!(
        string(0, "environment"),
        table::Value::Asset("fixture/sample.csenv")
    );
    assert_eq!(string(0, "music_town"), table::Value::UInt(6));
    for (row, karus) in [(0, 0), (2, 5)] {
        assert_eq!(
            string(row, "music_battle"),
            table::Value::List([9, karus, 9].map(table::Value::UInt).to_vec())
        );
    }
    assert_eq!(string(0, "ko_free_for_all"), table::Value::Bool(false));
    assert_eq!(string(0, "name"), table::Value::Text("ko.text.11901"));
    assert_eq!(string(0, "label"), string(0, "name"));
    assert_eq!(string(0, "arrival_notice"), table::Value::Bool(false));
    assert_eq!(string(2, "name"), table::Value::Text("ko.text.11600"));
    assert_eq!(string(2, "label"), table::Value::Text("ko.text.11908"));
    // TST-044 (Q-1340): MAP-213's minimap label in 110 is the home zone's name; null elsewhere.
    assert_eq!(string(2, "minimap_label"), table::Value::Text("ko.text.11901"));
    assert_eq!(string(0, "minimap_label"), table::Value::Null);
    assert_eq!(string(2, "arrival_notice"), table::Value::Bool(true));
    assert_eq!(string(0, "view_factor"), table::Value::F32(0.2));
    assert_eq!(string(0, "sun_hour"), table::Value::UInt(1));
    assert_eq!(string(1, "sun_hour"), table::Value::UInt(23));
    assert_eq!(string(2, "sun_hour"), table::Value::Null);
    assert_eq!(string(3, "sun_hour"), table::Value::Null);
    assert_eq!(string(3, "id"), table::Value::UInt(310));
    assert_eq!(string(3, "clock_lock"), table::Value::UInt(55_800));
    assert_eq!(
        string(3, "clock_lock_date"),
        table::Value::List([0, 0, 12].map(table::Value::UInt).to_vec())
    );
    for row in 0..3 {
        assert_eq!(string(row, "clock_lock"), table::Value::Null);
        assert_eq!(string(row, "clock_lock_date"), table::Value::Null);
    }

    let zone = Zone::from_slice(&fs::read(package.join("zones/sample.cszone")).unwrap()).unwrap();
    assert_eq!(zone.grid.cell_types, [CellType::NoCamera]);
    assert_eq!(zone.header.terrain, "zones/sample.csterrain");
    assert_eq!(zone.header.grid_origin, [0.0, -16.0]);
    assert_eq!(zone.grid.lists.list(0, 12), Some([0].as_slice()));
    assert_eq!(zone.grid.lists.list(0, 0), Some([].as_slice()));
    assert!(zone.faces[0].arrival && !zone.faces[0].wall);
    assert_eq!(zone.objects.len(), 2);
    assert_eq!(zone.shapes.len(), 2); // animated shape roots are local to each object
    assert_eq!(zone.objects[0].position, [0.0; 3]);
    assert!(zone.objects[0].flags.movable && zone.objects[0].flags.server_owned);
    assert_eq!(zone.object_effects.len(), 1);
    let effect = &zone.object_effects[0];
    assert_eq!(
        (effect.object, effect.effect.as_str()),
        (1, "fixture/flame.cseffect")
    );
    assert_eq!(effect.offset, [1.0, 3.0, -2.0]);
    assert_eq!(effect.scale, 1.0);
    assert_eq!(effect.rotation, [-0.5, -0.5, 0.5, 0.5]);
    assert_eq!(zone.areas.len(), 1);
    assert_eq!(zone.sound_sets[0].loops[0].interval, 0.5);
    assert_eq!(
        zone.sound_sets[0].loops[0].sound.as_deref(),
        Some("snd/sample.opus")
    );
    assert!(zone.sound_sets[0].points[0].sound.is_none());
    assert_eq!(zone.sound_sets[0].music.as_deref(), Some("snd/song.opus"));
    assert_eq!(zone.sound_areas.len(), 1);
    assert_eq!(zone.sound_areas[0].rect.min, [8.0, -31.0]);
    assert_eq!(zone.sound_areas[0].rect.max, [24.0, -11.0]);
    assert_eq!(zone.birds.len(), 1);
    assert_eq!(zone.flags.len(), 3);
    assert_eq!(
        zone.flags.iter().map(|flag| flag.emblem_slot).collect::<Vec<_>>(),
        [1, 2, 3]
    );
    assert_eq!(zone.flags[0].texture.as_deref(), Some("misc/flag/fabric.ktx2"));
    let report: Value = serde_json::from_slice(&fs::read(one.join("report.json")).unwrap()).unwrap();
    assert_eq!(report["zones"]["assets"], 2);
    assert!(report["warnings"].as_array().unwrap().iter().any(|warn| {
        warn["reason"]
            .as_str()
            .unwrap()
            .contains("normalised event rectangle")
    }));
    for source in ["fixture/flame.fxb", "fixture/sample.opdsub", "fixture/sample.ens"] {
        assert!(
            !report["unused_files"]
                .as_array()
                .unwrap()
                .iter()
                .any(|file| file == source)
        );
    }

    let placement = zones::ObjectPlacement::from_slice(&placement).unwrap();
    let extra = zones::ExtraCollision::from_slice(&extra).unwrap();
    let terrain = gtd::read(&zone_fixture::conversion_terrain())
        .unwrap()
        .data
        .unwrap();
    let numeric = zone_numeric::collision(&zone, &placement, Some(&extra), &terrain, &profile);
    assert!(numeric.high_hits > 0);
    assert!(numeric.arrival_corrections > 0);
    assert_eq!(numeric.mismatches(), 0);
    assert_eq!(numeric.arrival_position_differences, 0);
    let stock_flags = zones::Flags::from_slice(&flags).unwrap();
    for (flag, stock) in zone.flags.iter().zip(&stock_flags.flags) {
        assert_eq!(zone_numeric::cloth(flag, stock), 0);
    }
    let bird = zones::Bird::from_slice(zone_fixture::BIRD).unwrap();
    assert_eq!(zone_numeric::flight(&zone.birds[0], &bird), 0);
}

const WAV: &[u8] = include_bytes!("../../ko-formats/fuzz/seeds/wav_read/pcm16-stereo.wav");

fn check_kop_values(profile: &Profile) {
    // KOP-040, including MAP-149, MAP-165 and MAP-172.
    //
    // Keeping this map current: it lists every profile key the converter writes for the synthetic zone input, and
    // the loop below it requires every other schema key to come from the engine default. When the converter starts
    // writing a key, the run fails on that key with origin `File(..)` against `Default`: confirm in the converter
    // source and its requirement that writing it is intended, then add it here with the required value, next to
    // its neighbours and with its requirement and Q number. Any other failure is not fixed here.
    // `env -u CS_KO_CLIENT_DIR cargo test -q -p cs-convert --test zone_conversion` runs the synthetic test alone.
    let mut expected = BTreeMap::<_, ProfileValue>::from([
        ("areas.notice_colour", 0xff00_ffff_u32.into()),
        ("areas.stop_effect", 30_011.into()),
        ("arrival.angle_step", (-std::f64::consts::FRAC_PI_6).into()),
        ("audio.bird_sound", 1000.into()),
        ("audio.blow_sound", 100.into()),
        ("audio.defaults.effect_distance", 48.into()),
        ("audio.max_distance", 200.0.into()),
        ("audio.music_first_use_full_volume", true.into()),
        // TST-044 (Q-1213).
        ("audio.battle_on_others_casts", true.into()),
        ("audio.pan", "linear".into()),
        ("audio.rain_sound", 201.into()),
        ("audio.rear_gain", 0.75.into()),
        (
            "audio.story_tracks",
            vec![120001, 120002, 120003, 120004, 20034].into(),
        ),
        ("audio.town_suppressors", vec![1, 20004, 2, 20005].into()),
        // KOP-040 (Q-1523).
        ("audio.ui_channel_gain", 0.812.into()),
        ("audio.wind_sound", 200.into()),
        ("collision.step_up", "0.5".into()),
        // KOP-040 (Q-1385).
        ("cull.shape_sphere_scale", "y".into()),
        ("effects.damage_numbers", false.into()),
        ("effects.empty_frame", "untextured".into()),
        ("effects.events.hit.choice", "random".into()),
        ("effects.events.hit.ids", vec![10002, 10048].into()),
        ("effects.events.level_up.choice", "nation".into()),
        ("effects.events.level_up.ids", vec![30401, 30402].into()),
        // MAP-163 (Q-1247).
        ("effects.events.level_up.joint", (-1).into()),
        ("effects.events.move_marker.choice", "first".into()),
        ("effects.events.move_marker.ids", vec![30001].into()),
        ("effects.events.respawn.choice", "nation".into()),
        ("effects.events.respawn.ids", vec![10020, 10019].into()),
        ("effects.events.respawn.joint", (-1).into()),
        // MAP-165 (Q-1251): homing projectiles aim at joint 0.
        ("effects.homing_joint", 0.into()),
        ("effects.mesh_grow_clock", true.into()),
        ("effects.pull_forward", "look_at".into()),
        ("effects.random_steps", 100.into()),
        ("effects.shared_transparent_pass", true.into()),
        ("effects.spread_roll_unit", 1.0.into()),
        // MAP-165 (Q-1250): strikes land at the weapon.
        ("effects.strike_point", "weapon".into()),
        ("effects.sweep_side", (-25.0).into()),
        // MAP-165 (Q-1245): target effects start at the caster's joint 0.
        ("effects.target_source_joint", 0.into()),
        ("effects.turn_degenerate", "negate".into()),
        ("effects.turn_quantum", 0.0001.into()),
        ("effects.upright_double_roll", true.into()),
        ("flags.pass", "objects".into()),
        ("looks.face_slot", "face".into()),
        ("looks.hair_slot", "hair".into()),
        (
            "looks.part_slots",
            vec![
                "upper", "lower", "face", "hands", "feet", "hair", "extra1", "extra2", "extra3", "extra4",
            ]
            .into(),
        ),
        (
            "objects.cell_range",
            vec!["exclusive_high", "exclusive_low"].into(),
        ),
        // WRN-052, MAP-149 (Q-1989).
        ("objects.effect_clock", "drawn".into()),
        ("render.alpha_test", "greater 0".into()),
        ("render.filter", "linear".into()),
        ("render.lod_bias", (-1.0).into()),
        ("render.mip_filter", "linear".into()),
        ("render.normalize_normals", false.into()),
        (
            "render.pass_order",
            vec!["opaque", "water", "effects", "transparent", "weather"].into(),
        ),
        ("render.pixel_center_offset", 0.5.into()),
        ("render.transparent_max", 2000.into()),
        ("npc.cast_min", 0.0.into()),
        ("npc.heal_notice_range", 10.0.into()),
        ("skills.range_margin", 2.0.into()),
        ("skills.range_caster_radius", true.into()),
        ("skills.range_margin_ground", 1.0.into()),
        ("skills.area_skip_protected", true.into()),
        ("skills.miss_resets_cooldown", false.into()),
        ("skills.cooldown_tolerance", 0.1.into()),
        ("skills.over_time_max", 40.into()),
        ("skills.stun_status", "ko_stun".into()),
        ("skills.auto_attack_gap", 0.15.into()),
        ("skills.stealth_despawn_delay", 2.0.into()),
        // TST-044 (Q-1261, Q-1293).
        ("skills.busy_through_action", true.into()),
        ("skills.auto_attack_on_fail", "continue".into()),
        (
            "skills.auto_attack",
            cs_profile::ProfileValue::List(
                // MAP-506 (Q-1131): a bow or long bow in the left hand, a crossbow in the right.
                [102, 107, 108, 202, 207, 208]
                    .into_iter()
                    .flat_map(|class| [(class, vec![70, 80], "left"), (class, vec![71], "right")])
                    .map(|(class, kinds, hand)| {
                        cs_profile::ProfileValue::Record(BTreeMap::from([
                            ("weapon_kinds".into(), kinds.into()),
                            ("classes".into(), vec![class].into()),
                            ("skill".into(), (class * 1000 + 3).into()),
                            ("hand".into(), hand.into()),
                        ]))
                    })
                    .collect(),
            ),
        ),
        // KOP-040, MAP-149 (Q-1306).
        ("sky.cloud_changes", "by_set".into()),
        ("sky.panel_axis_quirk", true.into()),
        ("sky.star_size", 1.0.into()),
        ("sky.sun_cull_square", true.into()),
        ("terrain.lightmap_radius", 1.into()),
        // KOP-040, MAP-021 (Q-1210).
        ("textures.reduce_min_side", 16.into()),
        ("time.day_length", 86_400.into()),
        ("time.day_max", 30.into()),
        ("time.initial", 36_000.into()),
        ("time.month_max", 12.into()),
        ("time.scale", 10.0.into()),
        (
            "time.start",
            cs_profile::ProfileValue::Record(
                [("year", 1), ("month", 1), ("day", 1), ("hour", 0)]
                    .into_iter()
                    .map(|(key, value)| (key.to_owned(), value.into()))
                    .collect(),
            ),
        ),
        ("ui.copy_reverses_children", true.into()),
        ("ui.ime_inline", false.into()),
        ("ui.slider_classic_offset", true.into()),
        ("ui.text.wrap", "carry".into()),
        // TST-044 (Q-1369, Q-1371).
        ("ui.markup.unknown", "hide".into()),
        ("ui.text.shadow_multiline_regular", true.into()),
        ("water.pond_warmup_visible_only", true.into()),
        ("weather.fog", true.into()),
        ("weather.schedule_lookup", "ahead".into()),
        ("weather.scope", "world".into()),
        // KOP-040, MAP-149 (Q-1307).
        ("weather.time_set_skips", false.into()),
        ("weather.timing", "game_hour".into()),
        ("weather.transitions", "strict".into()),
        ("zone.arrival_notice_clock", "zone_change".into()),
        ("zone.arrival_notice_colour", 0xff00_ffff_u32.into()),
    ]);
    let schema = engine::profile_schema().unwrap();
    // API 1.8 registers the KOP-040 skill values, including nested UI records.
    let skill_values: toml::Value = toml::from_str(include_str!("../src/profile/skills.toml")).unwrap();
    for entry in schema.entries() {
        let key = entry.name.as_str();
        // The zone-only fixture has no skill icon texture.
        if key == "skills.window.unknown_icon" {
            continue;
        }
        let value = key
            .split('.')
            .try_fold(&skill_values, |value, key| value.get(key));
        if let Some(value) = value {
            expected.insert(key, entry.ty.from_toml(value).unwrap());
        }
    }
    // KOP-040 (Q-1086): the stock hide-all restore set.
    let restore: toml::Table = toml::from_str(
        r#"restore = [
            { window = "hp_bar" }, { window = "task_bar" }, { window = "buff_bar" }, { window = "hotkeys" },
            { window = "chat" }, { window = "info_box" }, { window = "party", when = ["party_min:2"] },
            { window = "event_strip_premium" }, { window = "event_strip_quest" }, { window = "event_strip_notice" },
            { window = "top_notice" }, { window = "durability" }, { window = "war_timer" },
            { window = "target_bar", when = ["target"] }, { window = "familiar_vitals", when = ["familiar"] },
            { window = "familiar_bar", when = ["familiar"] }, { window = "quest_tracker" },
        ]"#,
    )
    .unwrap();
    expected.insert(
        "ui.hide_all.restore",
        schema
            .entry("ui.hide_all.restore")
            .unwrap()
            .ty
            .from_toml(&restore["restore"])
            .unwrap(),
    );
    for (key, value) in &expected {
        assert_eq!(profile.get(key), Some(value), "{key}");
        let file = schema.entry(key).unwrap().file();
        assert_eq!(profile.origin(key), Some(&Origin::File(file)), "{key}");
    }

    // Review newly registered keys against KOP-040 when the engine pin changes.
    let defaults: Vec<_> = schema
        .entries()
        .filter(|entry| !expected.contains_key(entry.name.as_str()))
        .map(|entry| {
            assert_eq!(
                profile.origin(&entry.name),
                Some(&Origin::Default),
                "{}",
                entry.name
            );
            entry.name.as_str()
        })
        .collect();
    // Every engine key the converter does not write comes from its default (checked above). The exact list grows
    // with each engine release, so it is not pinned here.
    assert!(defaults.contains(&"anim.bindings"), "{defaults:?}");
    // MAP-172 (Q-1216): no event-to-sound map; the commander cries are not carried (MAP-174).
    assert!(defaults.contains(&"audio.events.names"), "{defaults:?}");
    assert_eq!(profile.float("audio.slot_fill_range"), Some(16.0));
    assert_eq!(profile.float("audio.slot_empty_range"), Some(32.0));
}

#[test]
fn t_conv_01_t_conv_03_t_zon_02_stock_zones_convert_validate_and_release() {
    let Some(client) = env::var_os("CS_KO_CLIENT_DIR") else {
        println!("SKIPPED T-CONV-01, T-CONV-03 and T-ZON-02 stock zones (CS_KO_CLIENT_DIR unset)");
        return;
    };
    let client = Path::new(&client);
    let root = workspace();
    let target =
        env::var_os("CS_CONVERT_TEST_OUTPUT").map_or_else(|| root.join("target"), std::path::PathBuf::from);
    fs::create_dir_all(&target).unwrap();
    let temp = tempfile::tempdir_in(target).unwrap();
    let [one, eight] = ["one", "eight"].map(|name| temp.path().join(name));
    convert(client, &one, "1", false);
    convert(client, &eight, "8", false);
    let (files, differences) = compare_folders(&one, &eight);
    assert_eq!(differences, 0, "T-CONV-01 files differ");
    println!("T-CONV-01 compared {files} output files");

    let package = one.join("ko1534.base");
    let profile = profile(&package);
    let compiled = compile_table(&package, &profile);
    let table = table::Table::from_bytes(&compiled).expect("compiled zones table validates");
    let (numerics, motion_mismatches) = check_stock_zones(&package, client, &profile, &compiled);

    let pack = env::var_os("CS_C1_PACK_BIN").map_or_else(|| pack_support::pinned_pack(&root), PathBuf::from);
    let store = temp.path().join("pack");
    let run_pack = |verb: &str, args: &[&OsStr]| {
        let output = Command::new(&pack)
            .arg(verb)
            .args(args)
            .arg("--out")
            .arg(&store)
            .output()
            .unwrap();
        assert!(
            output.status.success(),
            "pinned cs-pack {verb} failed ({}): {}",
            output.status,
            String::from_utf8_lossy(&output.stderr)
        );
    };
    run_pack("build", &[package.as_os_str()]);
    run_pack(
        "release",
        &[
            "--realm",
            "zones-validation",
            "--channel",
            "zones-validation",
            "--number",
            "1",
            "--created",
            "2000-01-01T00:00:00Z",
            "--package",
            concat!("ko1534.base@", env!("CARGO_PKG_VERSION")),
        ]
        .map(OsStr::new),
    );
    let hash = fs::read_to_string(store.join(concat!(
        "packages/ko1534.base/",
        env!("CARGO_PKG_VERSION"),
        ".manifest"
    )))
    .unwrap();
    let blob = BlobStore::new(&store, Limits::default());
    let manifest = PackageManifest::read(&blob, hash.trim().parse().unwrap()).unwrap();
    let compiled_asset = manifest
        .assets()
        .iter()
        .find(|asset| asset.id.as_str() == "tables/zones.cstbl")
        .unwrap();
    assert_eq!(blob.read_asset(compiled_asset).unwrap(), compiled);
    println!(
        "T-ZON-02 packaged {} rows among {} assets",
        table.len(),
        manifest.assets().len()
    );
    assert_eq!(motion_mismatches, 0);
    assert_eq!(numerics.mismatches(), 0);
    // The stock reference visits sub-cells in file order. The engine uses segment
    // entry order (ZON-042), so count exact position disagreement separately.
    assert!(
        numerics.arrival_position_differences <= 1,
        "stock arrival position comparison regressed"
    );
}

fn check_stock_zones(
    package: &Path,
    client: &Path,
    profile: &Profile,
    compiled: &[u8],
) -> (zone_numeric::Counts, usize) {
    let table = table::Table::from_bytes(compiled).expect("compiled zones table validates");
    let engine_rows =
        cs_world::zone::Zones::open(profile.tables(), compiled, 86400).expect("engine opens compiled table");
    assert_eq!(table.len(), 40, "eligible zone table rows");
    let index = ClientIndex::build(client).unwrap();
    let stock_rows = ZonesTable::from_slice(&stock(&index, "data/zones.tbl")).unwrap();
    let by_id: BTreeMap<_, _> = stock_rows
        .rows
        .iter()
        .map(|row| (row.full_zone_id, row))
        .collect();
    let mut unique = BTreeMap::new();
    for row in table.rows() {
        let table::KeyRef::U32(id) = row.key() else {
            panic!("zone table ID type")
        };
        let Some(table::Value::Asset(asset)) = row.get("zone") else {
            panic!("zone table asset type")
        };
        let holds = engine_rows.get(id).expect("engine zone row").environment_holds();
        let sun_hour = by_id[&id].fixed_sun_hour;
        assert!(holds.sun_hour == (sun_hour > 0).then(|| f64::from(sun_hour)));
        assert!(holds.clock_lock.is_some() == (id == 310));
        assert!(holds.clock_lock_date.is_some() == (id == 310));
        unique.entry(asset).or_insert(by_id[&id]);
    }
    assert_eq!(unique.len(), 25, "distinct zone assets");
    let mut numerics = zone_numeric::Counts::default();
    let mut colour_ops = ColourOperations::default();
    let (mut objects, mut effects, mut flags, mut birds, mut motion_mismatches) = (0, 0, 0, 0, 0);
    for (asset, row) in &unique {
        let output = fs::read(package.join(asset)).expect("zone asset exists");
        let zone = Zone::from_slice(&output).expect("converted zone passes engine validation");
        objects += zone.objects.len();
        effects += zone.object_effects.len();
        flags += zone.flags.len();
        birds += zone.birds.len();
        let placement = zones::ObjectPlacement::from_slice(&stock(&index, &row.placement_file)).unwrap();
        assert_eq!(
            zone.objects.len(),
            placement.objects.len(),
            "placed object count differs"
        );
        let placement_file = index.lookup(row.placement_file.trim_end_matches(' ')).unwrap();
        colour_ops.check(package, placement_file.key(), &zone, &placement);
        if index
            .lookup(row.object_effect_file.trim_end_matches(' '))
            .is_some()
        {
            let input =
                zones::ObjectEffects::read_layout(&stock(&index, &row.object_effect_file), Layout::Current)
                    .unwrap();
            assert_eq!(zone.object_effects.len(), input.entries.iter().flatten().count());
            for effect in &zone.object_effects {
                let entry = input.entries[effect.object as usize].as_ref().unwrap();
                let asset = cs_convert::asset::Target::Effect
                    .asset_id(entry.effect_file.trim_end_matches(' '))
                    .unwrap();
                assert!(
                    effect.effect == asset.as_str() && package.join(asset.as_str()).is_file(),
                    "MAP-135 object effect asset"
                );
                assert_eq!(effect.offset, ko_formats::coordinates::point(entry.offset));
                let expected =
                    glam::Quat::from_array(ko_formats::coordinates::quaternion(entry.rotation)).normalize();
                assert!(
                    glam::Quat::from_array(effect.rotation).abs_diff_eq(expected, 1e-6),
                    "MAP-135 decoded object effect rotation"
                );
                assert_eq!(effect.scale, entry.scale);
            }
        }
        let extra = (row.extra_collision_file != "Reserved" && !row.extra_collision_file.is_empty())
            .then(|| zones::ExtraCollision::from_slice(&stock(&index, &row.extra_collision_file)).unwrap());
        let terrain = gtd::read(&stock(&index, &row.terrain_file))
            .unwrap()
            .data
            .unwrap();
        zone_numeric::check_layout(&zone, &placement, extra.as_ref());
        numerics.add(zone_numeric::collision(
            &zone,
            &placement,
            extra.as_ref(),
            &terrain,
            profile,
        ));

        if row.flag_file != "Later" && !row.flag_file.is_empty() {
            let stock_flags = zones::Flags::from_slice(&stock(&index, &row.flag_file)).unwrap();
            let stock_flags: Vec<_> = stock_flags
                .flags
                .iter()
                .filter(|flag| ko_eval::zone_motion::Cloth::from_type(flag.cloth_type).is_some())
                .collect();
            assert_eq!(zone.flags.len(), stock_flags.len(), "flag count differs");
            for (flag, stock) in zone.flags.iter().zip(stock_flags) {
                motion_mismatches += zone_numeric::cloth(flag, stock);
            }
        }
        let stem = Path::new(&row.terrain_file.replace('\\', "/"))
            .file_stem()
            .unwrap()
            .to_owned();
        let list = format!("misc/bird/{}_bird.lst", stem.to_string_lossy());
        if index.lookup(&list).is_some() {
            let stock_birds = zones::BirdList::from_slice(&stock(&index, &list)).unwrap();
            assert_eq!(zone.birds.len(), stock_birds.0.len(), "bird count differs");
            for (bird, stock_bird) in zone.birds.iter().zip(stock_birds.0) {
                let original = zones::Bird::from_slice(&stock(&index, &stock_bird)).unwrap();
                motion_mismatches += zone_numeric::flight(bird, &original);
            }
        }
    }
    println!(
        "T-CONV-03 checked {} zones, {objects} objects, {effects} object effects, {flags} flags, {birds} birds",
        unique.len()
    );
    println!("T-CONV-03 {numerics:?} and {motion_mismatches} motion mismatches");
    println!(
        "MAP-040 stock zone placement part counts by opcode: {:?}",
        colour_ops.stock
    );
    println!(
        "MAP-040 converted zone placement part counts by colour operation: {:?}",
        colour_ops.placed
    );
    println!(
        "MAP-040 converted zone shape part counts by colour operation: {:?}",
        colour_ops.converted
    );

    (numerics, motion_mismatches)
}

#[derive(Default)]
struct ColourOperations {
    placements: BTreeSet<String>,
    shapes: BTreeMap<String, Vec<Option<ColourOp>>>,
    stock: BTreeMap<u32, usize>,
    placed: BTreeMap<&'static str, usize>,
    converted: BTreeMap<&'static str, usize>,
}

impl ColourOperations {
    fn check(&mut self, package: &Path, file: &str, zone: &Zone, placement: &zones::ObjectPlacement) {
        let count_stock = self.placements.insert(file.to_owned());
        for (object, stock) in zone.objects.iter().zip(&placement.objects) {
            let id = &zone.shapes[object.shape as usize];
            let operations = self.shapes.entry(id.clone()).or_insert_with(|| {
                let bytes = fs::read(package.join(id)).expect("MAP-040 zone shape exists");
                let shape = ShapeAsset::from_slice(&bytes).expect("MAP-040 zone shape validates");
                let mesh = shape.mesh_asset();
                shape
                    .parts()
                    .iter()
                    .map(|part| {
                        // An unavailable mesh is represented by a zero-area, non-progressive placeholder.
                        mesh.meshes()[part.mesh].primitives[0].progressive.as_ref()?;
                        let op = mesh.materials()[part.material].colour_op;
                        *self.converted.entry(op.as_str()).or_default() += 1;
                        Some(op)
                    })
                    .collect()
            });
            assert_eq!(operations.len(), stock.shape.parts.len());
            for (&actual, part) in operations.iter().zip(&stock.shape.parts) {
                if count_stock {
                    *self.stock.entry(part.material.colour_op).or_default() += 1;
                }
                if let Some(actual) = actual {
                    if count_stock {
                        *self.placed.entry(actual.as_str()).or_default() += 1;
                    }
                    let expected = map_material(&part.material, MaterialOwner::ShapePart, &[], 0.0)
                        .expect("MAP-040 stock material translates");
                    assert_eq!(actual, expected.colour_op, "MAP-040 zone shape colour operation");
                }
            }
        }
    }
}

fn stock(index: &ClientIndex, file: &str) -> Vec<u8> {
    use std::io::Read;
    let mut bytes = Vec::new();
    index
        .open(file.trim_end_matches(' '))
        .expect("open indexed stock input")
        .read_to_end(&mut bytes)
        .expect("read indexed stock input");
    bytes
}

fn convert(client: &Path, out: &Path, jobs: &str, filtered: bool) {
    let mut cmd = Command::new(CONVERT);
    cmd.arg("convert")
        .arg("--client")
        .arg(client)
        .arg("--out")
        .arg(out)
        .args(["--jobs", jobs]);
    if filtered {
        cmd.args(["--only", "zones,gtd,n3shape,texture,fxb,sound-table"]);
    }
    let output = cmd.output().unwrap();
    if !filtered
        && ClientIndex::build(client)
            .unwrap()
            .lookup("knightonline.exe")
            .is_none()
    {
        let report: Value = serde_json::from_slice(&fs::read(out.join("report.json")).unwrap()).unwrap();
        assert_eq!(output.status.code(), Some(1));
        assert_eq!(
            report["errors"],
            serde_json::json!([{
                "file": "knightonline.exe", "stage": "read", "code": "file_read_failed", "rule": "MAP-129",
                "reason": "MAP-129: stock cursor program missing"
            }])
        );
        return;
    }
    assert!(
        output.status.success(),
        "zone conversion failed ({})",
        output.status
    );
}

fn profile(package: &Path) -> Profile {
    // The test compiles the authored zone table below; compiled references are checked later, by the release step.
    let folder = FolderSource::new(package);
    let mut source = MemorySource::new().with_deferred_references();
    for id in folder.list(cs_profile::PROFILE_PREFIX).unwrap() {
        let bytes = folder.read(&id, cs_profile::MAX_FILE_BYTES).unwrap();
        source.insert(id, bytes);
    }
    profile_loader::load(&source, package)
}

fn compile_table(package: &Path, profile: &Profile) -> Vec<u8> {
    let path = "tables/zones.toml";
    table::source::compile_with_schema(
        profile.tables().schema("zones").unwrap(),
        path,
        &fs::read(package.join(path)).unwrap(),
        &NoResolver,
        &SourceOptions::default(),
    )
    .unwrap_or_else(|errors| panic!("zone table compiler returned {} errors", errors.len()))
    .bytes
}

fn compare_folders(one: &Path, eight: &Path) -> (usize, usize) {
    fn files(root: &Path, path: &Path, result: &mut Vec<PathBuf>) {
        for file in fs::read_dir(path).unwrap() {
            let file = file.unwrap().path();
            if file.is_dir() {
                files(root, &file, result);
            } else {
                result.push(file.strip_prefix(root).unwrap().to_owned());
            }
        }
    }
    let [first, second] = [one, eight].map(|root| {
        let mut result = Vec::new();
        files(root, root, &mut result);
        result.sort();
        result
    });
    assert!(first == second, "T-CONV-01 output paths differ");
    let differences = first
        .iter()
        .filter(|path| fs::read(one.join(path)).unwrap() != fs::read(eight.join(path)).unwrap())
        .count();
    (first.len(), differences)
}

fn workspace() -> PathBuf {
    Path::new(env!("CARGO_MANIFEST_DIR"))
        .join("../..")
        .canonicalize()
        .unwrap()
}
