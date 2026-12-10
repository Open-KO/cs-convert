#[path = "common/profile_loader.rs"]
mod profile_loader;
#[path = "common/program.rs"]
mod program;

use std::{collections::BTreeMap, env, fs, path::Path, process::Command};

use cs_convert::index::ClientIndex;
use cs_formats::{
    effect::{self, EmitKind, PartKind, PlugShow},
    mesh::BlendFactor,
    table::{self, NoResolver, SourceOptions, Value},
};
use cs_profile::{FolderSource, Profile, ProfileValue, engine};
use ko_formats::effects::FxTable;
use serde_json::Value as Json;

const CONVERTER: &str = env!("CARGO_BIN_EXE_cs-convert");
const EFFECTS: &str = "tables/effects.toml";

fn convert(client: &Path, out: &Path, jobs: &str, extra: &[&str]) -> i32 {
    Command::new(CONVERTER)
        .arg("convert")
        .arg("--client")
        .arg(client)
        .arg("--out")
        .arg(out)
        .args(["--jobs", jobs])
        .args(extra)
        .status()
        .unwrap()
        .code()
        .unwrap()
}

fn write(root: &Path, name: &str, data: &[u8]) {
    let file = root.join(name);
    fs::create_dir_all(file.parent().unwrap()).unwrap();
    fs::write(file, data).unwrap();
}

fn sized(bytes: &mut Vec<u8>, text: &str) {
    bytes.extend((text.len() as u32).to_le_bytes());
    bytes.extend(text.as_bytes());
}

fn fx_table(rows: &[(u32, &str, i32)]) -> Vec<u8> {
    let mut data: Vec<_> = [5_u32, 6, 7, 7, 5, 2, rows.len() as u32]
        .into_iter()
        .flat_map(u32::to_le_bytes)
        .collect();
    for &(id, path, sound) in rows {
        data.extend(id.to_le_bytes());
        sized(&mut data, "synthetic description");
        sized(&mut data, path);
        data.extend(sound.to_le_bytes());
        data.push(0);
    }
    encrypt(&mut data);
    data
}

fn encrypt(data: &mut [u8]) {
    let mut key = 0x0816_u16;
    for byte in data {
        *byte ^= (key >> 8) as u8;
        key = key
            .wrapping_add(u16::from(*byte))
            .wrapping_mul(0x6081)
            .wrapping_add(0x1608);
    }
}

fn typed_table(types: &[u32], cells: &[(usize, u32)], byte_cells: &[(usize, u8)]) -> Vec<u8> {
    let mut data = Vec::new();
    data.extend((types.len() as u32).to_le_bytes());
    data.extend(types.iter().flat_map(|n| n.to_le_bytes()));
    data.extend(1_u32.to_le_bytes());
    for (index, ty) in types.iter().enumerate() {
        let column = index + 1;
        if *ty == 2 {
            data.push(
                byte_cells
                    .iter()
                    .find(|(n, _)| *n == column)
                    .map_or(0, |(_, v)| *v),
            );
        } else {
            let value = cells.iter().find(|(n, _)| *n == column).map_or(0, |(_, v)| *v);
            data.extend(value.to_le_bytes());
        }
    }
    encrypt(&mut data);
    data
}

/// An `npc_looks.tbl` (51g §2.10: key, 16 strings, 18 i32, 3 u8) of one row naming only an effect plug.
fn looks_table(plug: &str) -> Vec<u8> {
    let mut data = 38_u32.to_le_bytes().to_vec();
    for code in [6_u32].into_iter().chain([7; 16]).chain([5; 18]).chain([2; 3]) {
        data.extend(code.to_le_bytes());
    }
    data.extend(1_u32.to_le_bytes());
    data.extend(301_u32.to_le_bytes());
    for column in 2..=17 {
        sized(&mut data, if column == 17 { plug } else { "" });
    }
    data.extend([0; 18 * 4]);
    data.extend([0, 100, 100]);
    encrypt(&mut data);
    data
}

fn floats(bytes: &mut Vec<u8>, values: &[f32]) {
    bytes.extend(values.iter().flat_map(|n| n.to_le_bytes()));
}

fn bundle(kind: u8, version: u8, blend: u32) -> Vec<u8> {
    let mut bytes = 0_i32.to_le_bytes().to_vec();
    floats(&mut bytes, &[12.0, 3.0]);
    bytes.push(1);
    bytes.extend(u32::from(kind).to_le_bytes());
    floats(&mut bytes, &[0.25]);
    bytes.extend([version, 2]); // Type version and common version.
    floats(&mut bytes, &[11.0]);
    bytes.push(kind);
    floats(&mut bytes, &[1.0, 2.0, 3.0, 4.0, 5.0, 6.0, 7.0, 8.0, 9.0]);
    bytes.push(1);
    floats(&mut bytes, &[10.0, 11.0, 12.0]);
    bytes.extend(u32::from(kind == 2).to_le_bytes());
    floats(&mut bytes, &[16.0]);
    let mut texture = [0; 260];
    texture[..8].copy_from_slice(b"fx/frame");
    bytes.extend(texture);
    bytes.extend(blend.to_le_bytes());
    bytes.extend(9_u32.to_le_bytes());
    floats(&mut bytes, &[0.5, 0.75]);
    bytes.extend(0x1fc7_u32.to_le_bytes()); // Includes an unknown bit.
    match kind {
        1 if version >= 3 => {
            bytes.extend(8_u32.to_le_bytes()); // Pool size.
            floats(&mut bytes, &[0.5, 1.0, 2.0]); // Size and particle life range.
            floats(&mut bytes, &[1.0, 2.0, 3.0, 4.0, 5.0, 6.0, 0.25]); // Box and interval.
            bytes.extend([0; 8]); // Burst and emission kind.
            floats(&mut bytes, &[0.0, 1.0, 2.0, 3.0, 4.0, 5.0, 6.0]);
            bytes.push(1);
            bytes.extend(1_u32.to_le_bytes());
            bytes.extend(0x8012_3456_u32.to_le_bytes());
            bytes.push(0); // Emitter shape absent.
        }
        2 => {
            bytes.extend(1_u32.to_le_bytes());
            floats(&mut bytes, &[2.0, 3.0]);
            bytes.push(1);
            floats(&mut bytes, &[0.5]);
        }
        _ => {}
    }
    bytes.extend(99_u32.to_le_bytes()); // A type word without a payload.
    bytes.extend([0; 6 * 4]);
    bytes.extend(b"synthetic tail");
    bytes
}

fn fixture(client: &Path) {
    write(client, "fx/sample.fxb", &bundle(2, 0, 7));
    write(client, "fx/tail.fxb", &bundle(1, 3, 5));
    write(client, "fx/unsupported.fxb", &bundle(1, 2, 5));
    write(client, "fx/blend.fxb", &bundle(2, 0, 11));
    write(client, "fx/unused.tga", b"unused and deliberately malformed");
    write(client, "fx/unused.fxb", b"unused and deliberately malformed");
    let mut plug = vec![0; 4]; // Empty object name.
    plug.extend(2_i32.to_le_bytes());
    for (path, show) in [("fx/sample.fxb", 2_i32), ("fx/blend.fxb", -1)] {
        plug.extend([0; 4]); // Entry name.
        sized(&mut plug, path);
        plug.extend(9_i32.to_le_bytes());
        floats(&mut plug, &[1.0, 2.0, 3.0, 3.0, 2.0, 1.0, 0.5]);
        plug.extend(show.to_le_bytes());
    }
    write(client, "chr/joint.n3fxplug", &plug);
    program::write_program(client);
    // CONV-012 (Q-1567): effect plugs are rooted at the looks tables' plug column (MAP-327 column 17).
    write(client, "data/npc_looks.tbl", &looks_table("Chr\\Joint.N3FXPlug"));
    write(
        client,
        "data/fx.tbl",
        &fx_table(&[
            (61, "FX\\Sample.FXB ", 3),
            (62, "fx/tail.fxb", 0),
            (63, "fx/blend.fxb", 4),
            (64, "fx/unsupported.fxb", 0),
            (65, "fx/%.fxb", 0),
            (66, "fx/no_extension", 0),
            (10064, "fx/sample.fxb", 0),
            (10201, "fx/sample.fxb", 0),
            (10041, "fx/sample.fxb", 0),
            (10042, "fx/tail.fxb", 0),
        ]),
    );
    write(
        client,
        "data/sound.tbl",
        &typed_table(&[6, 7, 5, 5], &[(1, 3)], &[]),
    );
    let mut base = [6; 26];
    for column in [2, 11, 13] {
        base[column - 1] = 2;
    }
    write(
        client,
        "data/item_org_us.tbl",
        &typed_table(&base, &[(1, 72000)], &[(2, 4), (11, 31), (13, 1)]),
    );
    let mut ext = [6; 25];
    for column in [8, 22, 23, 24, 25] {
        ext[column - 1] = 2;
    }
    write(
        client,
        "data/item_ext_4_us.tbl",
        &typed_table(&ext, &[(1, 1), (5, 61)], &[]),
    );
    let mut skill = [5; 13];
    skill[0] = 6;
    write(
        client,
        "data/skill_magic_main_us.tbl",
        &typed_table(&skill, &[(1, 9000), (8, 61)], &[]),
    );
}

fn snapshot(root: &Path) -> BTreeMap<String, Vec<u8>> {
    let mut files = BTreeMap::new();
    let mut directories = vec![root.to_owned()];
    while let Some(directory) = directories.pop() {
        for entry in fs::read_dir(directory).unwrap() {
            let entry = entry.unwrap();
            let path = entry.path();
            if entry.file_type().unwrap().is_dir() {
                directories.push(path);
            } else {
                files.insert(
                    path.strip_prefix(root).unwrap().to_str().unwrap().into(),
                    fs::read(path).unwrap(),
                );
            }
        }
    }
    files
}

fn report(out: &Path) -> Json {
    serde_json::from_slice(&fs::read(out.join("report.json")).unwrap()).unwrap()
}

fn load(package: &Path) -> Profile {
    let profile = profile_loader::load(&FolderSource::new(package), package);
    engine::effects::validate_profile(&profile).expect("T-KOP-08 check effects cross-key constraints");
    profile
}

fn compile(package: &Path) -> table::Table {
    let registry = engine::engine_tables().unwrap();
    let schema = registry.get("effects").unwrap();
    let source = fs::read(package.join(EFFECTS)).expect("T-KOP-02 read output table source");
    let compiled =
        table::compile_with_schema(schema, EFFECTS, &source, &NoResolver, &SourceOptions::default())
            .expect("T-KOP-02 compile against pinned engine schema");
    table::Table::from_bytes_expecting(&compiled.bytes, schema).unwrap()
}

#[test]
fn t_conv_01_t_conv_02_t_kop_02_t_kop_08_synthetic_effects() {
    let temp = tempfile::tempdir().unwrap();
    let client = temp.path().join("client");
    fixture(&client);
    let [one, eight] = ["one", "eight"].map(|name| temp.path().join(name));
    for (out, jobs) in [(&one, "1"), (&eight, "8")] {
        assert_eq!(convert(&client, out, jobs, &[]), 1);
    }
    assert_eq!(snapshot(&one), snapshot(&eight));
    let report = report(&one);
    assert_eq!(
        report["kinds"]["fxb"],
        serde_json::json!({"found": 5, "converted": 2, "skipped": 1, "failed": 2})
    );
    assert_eq!(
        report["effects"],
        serde_json::json!({"rows": 10, "null_effects": 4, "null_sounds": 9, "glows": 2, "skipped_glows": 0, "glow_conflicts": 1})
    );
    for reason in [
        "unsupported blend factor 11",
        "unsupported effect part type version",
    ] {
        assert!(
            report["errors"]
                .as_array()
                .unwrap()
                .iter()
                .any(|e| e["reason"].as_str().unwrap().contains(reason))
        );
    }
    for reason in [
        "trailing bundle bytes",
        "unknown type",
        "dropped render bits",
        "both a glow and an ordinary effect",
        "no matching sound row",
    ] {
        assert!(
            report["warnings"]
                .as_array()
                .unwrap()
                .iter()
                .any(|e| e["reason"].as_str().unwrap().contains(reason))
        );
    }
    for path in ["fx/unused.fxb", "fx/unused.tga"] {
        assert!(
            report["unused_files"]
                .as_array()
                .unwrap()
                .iter()
                .any(|file| file == path)
        );
    }
    assert!(
        report["missing_references"]
            .as_array()
            .unwrap()
            .iter()
            .any(|entry| entry["reference"] == "fx/frame0000.dxt")
    );
    assert!(
        report["missing_references"]
            .as_array()
            .unwrap()
            .iter()
            .any(|entry| entry["file"] == "chr/joint.n3fxplug" && entry["reason"] == "failed_to_convert")
    );

    let package = one.join("ko1534.base");
    let derive = fs::read_to_string(package.join("profile/rules/derive_stats.luau")).unwrap();
    let constants: toml::Table =
        toml::from_str(&fs::read_to_string(package.join("tables/ko/constants.toml")).unwrap()).unwrap();
    // Read when the rule runs, not when the chunk loads (cs-pack checks chunks before tables are compiled).
    assert!(derive.contains("return tables[\"ko/constants\"]:get(name).value"));
    for (name, value) in [
        ("slot.right_hand", 5.0),
        ("slot.left_hand", 7.0),
        ("unarmed_reach", 0.0),
    ] {
        assert!(derive.contains(&format!("constant(\"{name}\")")));
        assert!(
            constants["row"]
                .as_array()
                .unwrap()
                .iter()
                .any(|row| { row["name"].as_str() == Some(name) && row["value"].as_float() == Some(value) })
        );
    }
    let manifest: toml::Value =
        toml::from_str(&fs::read_to_string(package.join("profile/profile.toml")).unwrap()).unwrap();
    assert!(
        manifest["parts"]["tables"]
            .as_array()
            .unwrap()
            .contains(&toml::Value::from("ko/constants"))
    );
    let manifest_rules = manifest["parts"]["rules"].as_array().unwrap();
    let waiting_rules = report["profile"]["rules_waiting"].as_array().unwrap();
    for name in [
        "derive_stats",
        "hit_chance",
        "attack_result",
        "damage",
        "regen",
        "experience",
        "level_rewards",
        "death_penalty",
        "respawn_redirect",
        "respawn_vitals",
        "retarget",
        "npc_action",
        "npc_heal",
        "warp_allowed",
        "can_equip",
        "can_use",
        "auto_equip_slot",
        "carry_capacity",
        "wear_amount",
        "buy_price",
        "shop_tax",
        "sell_price",
        "repair_price",
        "storage_open",
        "trade_allowed",
        "loot_owner",
        "drop_money",
        "drop_rate",
        "party_money_share",
        "produce_item",
        "tooltip_extra",
        "service_outcome",
    ] {
        let registered = cs_profile::rules::engine_rule(name).is_some();
        assert_eq!(
            package.join(format!("profile/rules/{name}.luau")).is_file(),
            registered,
            "{name}"
        );
        assert_eq!(
            manifest_rules.iter().any(|rule| rule.as_str() == Some(name)),
            registered,
            "{name}"
        );
        assert_eq!(
            waiting_rules.iter().any(|rule| rule.as_str() == Some(name)),
            !registered,
            "{name}"
        );
    }
    for name in ["skill_damage", "skill_tooltip", "skill_client_check"] {
        let registered = cs_profile::rules::engine_rule(name).is_some();
        assert_eq!(
            package.join(format!("profile/rules/{name}.luau")).is_file(),
            registered
        );
        assert_eq!(
            manifest_rules.iter().any(|rule| rule.as_str() == Some(name)),
            registered
        );
        assert_eq!(
            waiting_rules.iter().any(|rule| rule.as_str() == Some(name)),
            !registered
        );
    }
    let schema = cs_profile::engine::profile_schema().unwrap();
    let waiting_keys = report["profile"]["keys_waiting"].as_object().unwrap();
    if schema.entry("skills.over_time_max").is_none() {
        assert_eq!(waiting_keys["skills.over_time_max"], 40);
    } else {
        let skills: toml::Table =
            toml::from_str(&fs::read_to_string(package.join("profile/skills.toml")).unwrap()).unwrap();
        assert_eq!(skills["over_time_max"].as_integer(), Some(40));
        assert!(!waiting_keys.contains_key("skills.over_time_max"));
    }
    assert!(
        report["profile"]["rules_using_defaults"]
            .as_array()
            .unwrap()
            .iter()
            .any(|rule| rule == "class_change_allowed")
    );
    let profile_schema = cs_profile::engine::profile_schema().unwrap();
    for (key, value) in [
        ("inventory.money_max", serde_json::json!(2100000000)),
        ("ground.party_range", serde_json::json!(50.0)),
        (
            "repair.cannot_when",
            serde_json::json!("durability_max = 1 | kind = 255 | ko_stack != 0"),
        ),
        ("ko.production.unknown", serde_json::json!("redraw")),
    ] {
        if profile_schema.entry(key).is_none() {
            assert_eq!(waiting_keys.get(key), Some(&value));
        } else {
            assert!(!waiting_keys.contains_key(key));
        }
    }
    let default_rules = report["profile"]["rules_using_defaults"].as_array().unwrap();
    for name in [
        "use_item",
        "party_loot_receiver",
        "shop_entries",
        "service_text_check",
    ] {
        assert!(default_rules.contains(&serde_json::json!(name)));
        assert!(!package.join(format!("profile/rules/{name}.luau")).exists());
    }
    #[derive(serde::Deserialize, Default)]
    #[serde(default)]
    struct Descriptor {
        kinds: cs_pack_core::folder::FolderRuleTable,
        roles: cs_pack_core::folder::FolderRuleTable,
    }
    let descriptor: Descriptor =
        toml::from_str(&fs::read_to_string(package.join("package.toml")).unwrap()).unwrap();
    let folder_rules = cs_pack_core::folder::FolderRules::new(descriptor.kinds, descriptor.roles).unwrap();
    assert_eq!(
        folder_rules.role_for(&"tables/ko/constants.toml".parse().unwrap()),
        cs_pack_core::Role::Both
    );
    assert_eq!(
        folder_rules.role_for(&"profile/rules/derive_stats.luau".parse().unwrap()),
        cs_pack_core::Role::Server
    );

    let read = |name: &str| fs::read(package.join(name)).unwrap();
    let skin = effect::read(&read("fx/sample.cseffect")).unwrap();
    assert_eq!(
        (skin.life, skin.speed, skin.forward, skin.flags),
        (10.0, 3.0, -1, 1)
    );
    let [part] = skin.parts.as_slice() else {
        panic!("expected a single billboard")
    };
    assert!(matches!(part.kind, PartKind::Billboard(_)));
    assert_eq!(part.common.src_factor, BlendFactor::DstAlpha);
    assert_eq!(part.common.dst_factor, BlendFactor::DstColour);
    assert_eq!(part.common.spin, [7.0, 8.0, 9.0]);
    assert_eq!(part.common.offset, [10.0, 11.0, -12.0]);
    assert_eq!(part.common.life, 10.0);
    assert_eq!(part.common.frames, [None]);
    let tail = effect::read(&read("fx/tail.cseffect")).unwrap();
    let PartKind::Particle(particle) = &tail.parts[0].kind else {
        panic!("expected particles")
    };
    assert_eq!((particle.emit_kind, particle.burst), (EmitKind::None, 0));
    assert_eq!(particle.box_min, [1.0, 2.0, -3.0]);
    assert_eq!(particle.box_max, [4.0, 5.0, -6.0]);
    assert_eq!(particle.particle_spin, -5.0);
    assert_eq!(particle.keys.len(), 100);
    assert_eq!(particle.keys[0], [0x12, 0x34, 0x56, 0x80]);
    assert!(particle.keys[1..].iter().all(|key| *key == [255; 4]));
    let plug = effect::plug::parse("test plug", &read("chr/joint.csfxplug")).unwrap();
    assert_eq!(plug.entry.len(), 1);
    let entry = &plug.entry[0];
    assert_eq!(
        (entry.joint, entry.show, entry.period),
        (9, PlugShow::Periodic, 6.0)
    );
    assert_eq!(entry.offset, [-1.0, 2.0, 3.0]);
    assert_eq!(entry.direction, [-3.0, 2.0, 1.0]);
    let glow = effect::glow::parse("test glow", &read("fx/glow/61.csglow")).unwrap();
    assert_eq!(glow.effect, "fx/sample.cseffect");
    assert_eq!(glow.tail.effect.as_deref(), Some("fx/tail.cseffect"));
    assert_eq!(glow.tail.region_start, [0.75, 0.25, 0.25]);
    assert_eq!(glow.tail.region_step, [-0.01, 0.01, 0.01]);
    assert_eq!((glow.layer[1].push, glow.layer[1].frame_offset), (1, 1));
    assert_eq!(glow.layer[1].yaw, std::f32::consts::PI / 36.0);
    assert_eq!(glow.layer[2].yaw, -glow.layer[1].yaw);
    assert_eq!(glow.tail.count, 2);
    // MAP-162 (Q-1254): the clan-rank glow 10041 has no tail, even with a row 10042.
    let rank = effect::glow::parse("rank glow", &read("fx/glow/10041.csglow")).unwrap();
    assert_eq!(rank.effect, "fx/sample.cseffect");
    assert_eq!((rank.tail.effect.as_deref(), rank.tail.count), (None, 0));

    let table = compile(&package);
    assert_eq!(table.len(), 10);
    assert_eq!(
        table.get(10041_u32).unwrap().get("effect"),
        Some(Value::Asset("fx/glow/10041.csglow"))
    );
    let first = table.get(61_u32).unwrap();
    assert_eq!(first.get("label"), Some(Value::Str("Sample")));
    assert_eq!(first.get("effect"), Some(Value::Asset("fx/glow/61.csglow")));
    assert_eq!(first.get("sound"), Some(Value::UInt(3)));
    assert_eq!(first.get("preload"), Some(Value::Bool(true)));
    for id in 63_u32..=66 {
        let row = table.get(id).unwrap();
        assert_eq!(row.get("effect"), Some(Value::Null));
        assert_eq!(row.get("sound"), Some(Value::Null));
    }
    // MAP-161 (Q-1256): rows 10064 and 10201 carry the line trail.
    for id in [10064_u32, 10201] {
        let row = table.get(id).unwrap();
        assert_eq!(row.get("line_length"), Some(Value::F32(6.0)), "{id}");
    }
    assert_ne!(
        table.get(10041_u32).unwrap().get("line_length"),
        Some(Value::F32(6.0))
    );
    let profile = load(&package);
    for (key, value) in [
        ("effects.turn_quantum", 0.0001.into()),
        ("effects.turn_degenerate", "negate".into()),
        ("effects.random_steps", 100_i64.into()),
        ("effects.spread_roll_unit", 1.0.into()),
        ("effects.empty_frame", "untextured".into()),
        ("effects.upright_double_roll", true.into()),
        ("effects.pull_forward", "look_at".into()),
        ("effects.mesh_grow_clock", true.into()),
        ("effects.shared_transparent_pass", true.into()),
        ("effects.damage_numbers", false.into()),
        ("effects.sweep_side", (-25.0).into()),
        ("effects.events.hit.choice", "random".into()),
        ("render.transparent_max", 2000_i64.into()),
    ] {
        assert_eq!(profile.get(key), Some(&value), "{key}");
    }
    // MAP-163 (Q-1253): no effect is bound to a motion.
    assert_eq!(
        profile.origin("effects.motion"),
        Some(&cs_profile::Origin::Default)
    );
    let stages = profile.list("render.pass_order").unwrap();
    assert_eq!(
        stages[2..4],
        [ProfileValue::from("effects"), ProfileValue::from("transparent")]
    );
}

#[test]
fn t_conv_02_non_billboard_glow_is_reported() {
    let temp = tempfile::tempdir().unwrap();
    let client = temp.path().join("client");
    fixture(&client);
    write(&client, "fx/sample.fxb", &bundle(1, 3, 5));
    let out = temp.path().join("out");
    assert_eq!(convert(&client, &out, "1", &["--only", "effects"]), 1);
    let report = report(&out);
    assert_eq!(report["effects"]["glows"], 0);
    // Glow 61 and the clan-rank glow 10041 (MAP-162) both use the non-billboard bundle.
    assert_eq!(report["effects"]["skipped_glows"], 2);
    assert!(
        report["warnings"]
            .as_array()
            .unwrap()
            .iter()
            .any(|warning| warning["reason"] == "MAP-162: glow 61 part 0 is not a billboard")
    );
    let package = out.join("ko1534.base");
    assert!(!package.join("fx/glow/61.csglow").exists());
    assert_eq!(
        compile(&package).get(61_u32).unwrap().get("effect"),
        Some(Value::Asset("fx/sample.cseffect"))
    );
}

#[test]
fn t_conv_02_t_kop_02_t_kop_08_stock_effect_rows_and_profile() {
    let Some(client) = env::var_os("CS_KO_CLIENT_DIR") else {
        println!("SKIPPED T-CONV-02, T-KOP-02 and T-KOP-08 stock effects (CS_KO_CLIENT_DIR unset)");
        return;
    };
    let client = Path::new(&client);
    let temp = tempfile::tempdir().unwrap();
    let out = temp.path().join("out");
    let status = convert(
        client,
        &out,
        "8",
        &[
            "--all",
            "--only",
            "effects,fxb,n3fxplug,texture,n3shape,sound-table",
        ],
    );
    let report = report(&out);
    assert_eq!(
        status,
        i32::from(!report["errors"].as_array().unwrap().is_empty())
    );
    let package = out.join("ko1534.base");
    load(&package);
    let output = compile(&package);
    let index = ClientIndex::build(client).expect("index stock inputs");
    let stock =
        FxTable::read(index.open("data/fx.tbl").expect("open stock fx rows")).expect("parse stock fx rows");
    let sounds =
        ko_formats::audio::SoundTable::read(index.open("data/sound.tbl").expect("open stock sound rows"))
            .expect("parse stock sound rows");
    assert_eq!(output.len(), stock.rows.len());
    let mut null_effects = 0;
    let mut null_sounds = 0;
    for stock in stock.rows {
        let row = output.get(stock.id).expect("every stock fx key is present");
        match row.get("effect") {
            Some(Value::Asset(asset)) => {
                assert!(package.join(asset).is_file(), "effect asset reference resolves")
            }
            Some(Value::Null) => null_effects += 1,
            _ => panic!("invalid effects column type"),
        }
        let sound = u32::try_from(stock.sound_id)
            .ok()
            .filter(|id| *id != 0 && sounds.rows.contains_key(id));
        null_sounds += usize::from(sound.is_none());
        assert_eq!(
            row.get("sound"),
            Some(sound.map_or(Value::Null, |id| Value::UInt(u64::from(id)))),
            "effect sound reference follows the stock sound table",
        );
    }
    assert_eq!(report["effects"]["rows"], output.len());
    assert_eq!(report["effects"]["null_effects"], null_effects);
    assert_eq!(report["effects"]["null_sounds"], null_sounds);
    assert_eq!(report["kinds"]["n3fxplug"]["converted"], 48);
    assert_eq!(report["kinds"]["fxb"]["found"], 541);
    assert_eq!(report["source_formats"]["fxb"]["parsed"], 541);
    assert!(
        report["warnings"]
            .as_array()
            .unwrap()
            .iter()
            .any(|warning| warning["reason"].as_str().unwrap().contains("MAP-096"))
    );
    assert!(report["warnings"].as_array().unwrap().iter().any(|warning| {
        warning["reason"]
            .as_str()
            .unwrap()
            .contains("trailing bundle bytes")
    }));
}
