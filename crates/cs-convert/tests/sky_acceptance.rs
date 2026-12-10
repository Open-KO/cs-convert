//! MAP-180 through MAP-185 through the production converter and numeric verifier.

#[path = "common/profile_loader.rs"]
mod profile_loader;
#[path = "common/program.rs"]
mod program;

mod zone_fixture;

use std::{fs, path::Path, process::Command};

use cs_formats::{
    environment::{self, ChangeKind, Colour, ScheduleTime, Target},
    texture,
};
use cs_profile::{FolderSource, Origin, ProfileValue};
use ko_formats::{
    tbl::Column,
    zones::{PETAL_TEXTURES, SNOW_TEXTURE, ZONE_COLUMNS},
};
use serde_json::Value;

const CONVERTER: &str = env!("CARGO_BIN_EXE_cs-convert");
const SKY: &str = "misc/sky/sample.n3sky";
const ORPHAN: &str = "misc/sky/orphan.n3sky";
const ENV: &str = "misc/sky/sample.csenv";
const TEXTURES: [&str; 10] = [
    "sample/disc.bmp",
    "sample/glow.bmp",
    "sample/flare.bmp",
    "sample/cloud-a.tga",
    "sample/cloud-b.tga",
    "sample/cloud-c.tga",
    "sample/cloud-d.tga",
    "sample/cloud-e.tga",
    "sample/cloud-f.tga",
    "sample/moon.tga",
];

fn string(bytes: &mut Vec<u8>, text: &str) {
    bytes.extend((text.len() as u32).to_le_bytes());
    bytes.extend(text.bytes());
}

fn zone_table() -> Vec<u8> {
    let mut bytes = Vec::new();
    bytes.extend((ZONE_COLUMNS.len() as u32).to_le_bytes());
    bytes.extend(
        ZONE_COLUMNS
            .map(|column| column as u32)
            .into_iter()
            .flat_map(u32::to_le_bytes),
    );
    bytes.extend(2_u32.to_le_bytes());
    for (row, sky) in [
        (0_u32, ORPHAN.to_owned()),
        (10, format!("{} ", SKY.to_uppercase().replace('/', "\\"))),
    ] {
        for (i, column) in ZONE_COLUMNS.into_iter().enumerate() {
            match (i, column) {
                (0, Column::U32) => bytes.extend(row.to_le_bytes()),
                (8, Column::String) => string(&mut bytes, &sky),
                (_, Column::String) => string(&mut bytes, ""),
                (_, Column::U32 | Column::I32 | Column::F32) => bytes.extend([0; 4]),
                _ => unreachable!(),
            }
        }
    }
    let mut key = 0x0816_u16;
    for byte in &mut bytes {
        *byte ^= (key >> 8) as u8;
        key = key
            .wrapping_add(u16::from(*byte))
            .wrapping_mul(0x6081)
            .wrapping_add(0x1608);
    }
    bytes
}

fn sky() -> Vec<u8> {
    let mut bytes = Vec::new();
    for path in TEXTURES {
        string(&mut bytes, path);
    }
    let changes: [(u32, u32, u32, u32, f32); 14] = [
        (3, 70_000, 99, 0, 0.0),
        (0, 1_000, 0x7150_3020, 0, 9.0),
        (1, 1_000, 0xdd10_30f0, 0, 4.0),
        (2, 1_000, u32::MAX, 0, 0.0),
        (4, 1_000, 0xfe60_542a, 212, 4.0),
        (5, 1_000, 0xff74_3220, 330, 5.0),
        (6, 1_000, 0xff23_4567, 123, 6.0),
        (7, 1_000, 0xffd0_e0f0, 0, 8.0),
        (8, 1_000, 0xb0d0_e0f0, 0, 8.0),
        (9, 1_000, 5, 4, 20.0),
        (10, 1_000, 0xff1f_2f3f, 0xff90_a0b0, 6.0),
        (11, 1_000, 0xffaf_9f8f, 0xff60_5040, 6.0),
        (12, 1_000, 0xffee_1110, 0xff22_3344, 6.0),
        (0, 22_000, 0x71a0_9360, 0, 10.0),
    ];
    bytes.extend((changes.len() as u32).to_le_bytes());
    for (index, (kind, when, p1, p2, duration)) in changes.into_iter().enumerate() {
        string(&mut bytes, &format!("synthetic {index}"));
        bytes.extend([kind, when, p1, p2].into_iter().flat_map(u32::to_le_bytes));
        bytes.extend(duration.to_le_bytes());
    }
    bytes
}

fn write(root: &Path, id: &str, bytes: &[u8]) {
    let path = root.join(id);
    fs::create_dir_all(path.parent().unwrap()).unwrap();
    fs::write(path, bytes).unwrap();
}

fn fixture(client: &Path) {
    write(client, "data/zones.tbl", &zone_table());
    write(client, SKY, &sky());
    write(client, ORPHAN, b"malformed unreferenced sky");
    for (&id, bytes) in TEXTURES.iter().zip(
        std::iter::repeat_with(zone_fixture::bmp)
            .take(3)
            .chain(std::iter::repeat_with(zone_fixture::tga)),
    ) {
        write(client, id, &bytes);
    }
    write(client, SNOW_TEXTURE, &zone_fixture::tga());
    for id in PETAL_TEXTURES {
        write(client, id, &zone_fixture::dxt());
    }
    program::write_program(client);
}

fn json(path: &Path) -> Value {
    serde_json::from_slice(&fs::read(path).unwrap()).unwrap()
}

#[test]
fn t_conv_03_map_180_185_t_kop_08_synthetic_environment_and_weather() {
    let root = tempfile::tempdir().unwrap();
    let client = root.path().join("client");
    fixture(&client);
    let out = root.path().join("out");
    let output = Command::new(CONVERTER)
        .arg("convert")
        .arg("--client")
        .arg(&client)
        .arg("--out")
        .arg(&out)
        .args(["--jobs", "2"])
        .output()
        .unwrap();
    assert!(
        output.status.success(),
        "{}",
        String::from_utf8_lossy(&output.stderr)
    );
    let report = json(&out.join("report.json"));
    assert_eq!(
        report["kinds"]["n3sky"],
        serde_json::json!({"found": 2, "converted": 1, "skipped": 1, "failed": 0})
    );
    assert!(
        report["unused_files"]
            .as_array()
            .unwrap()
            .iter()
            .any(|id| id == ORPHAN)
    );
    assert!(report["deviations"].as_array().unwrap().iter().any(|note| {
        note["requirement"] == "MAP-184" && note["files"] == serde_json::json!([SNOW_TEXTURE])
    }));

    let package = out.join("ko1534.base");
    let bytes = fs::read(package.join(ENV)).unwrap();
    let env = environment::parse(ENV, &bytes, environment::DEFAULT_DAY_LENGTH).unwrap();
    assert_eq!(env.to_toml().unwrap().as_bytes(), bytes);
    assert_eq!(
        [
            env.sky.sun_disc.as_str(),
            &env.sky.sun_glow,
            &env.sky.sun_flare,
            &env.sky.moon
        ],
        [
            "sample/disc.ktx2",
            "sample/glow.ktx2",
            "sample/flare.ktx2",
            "sample/moon.ktx2"
        ]
    );
    assert_eq!(
        env.sky.clouds,
        ["a", "b", "c", "d", "e", "f"].map(|n| format!("sample/cloud-{n}.ktx2"))
    );
    assert_eq!(env.sky.moon_grid, [6, 4]);
    assert_eq!(env.sky.moon_offset, std::f32::consts::PI);
    let written: toml::Value = toml::from_str(std::str::from_utf8(&bytes).unwrap()).unwrap();
    assert_eq!(
        written["sky"]["moon_offset"].as_float().unwrap() as f32,
        std::f32::consts::PI
    );
    assert_eq!(env.initial.sky_colour, Colour([8, 16, 33, 255]));
    assert_eq!(env.initial.cloud_textures, [0, 1]);
    assert_eq!(env.initial.moon_phase, 10);
    assert_eq!(env.lights.camera_range, 128.0);
    assert_eq!(env.lights.camera_attenuation, [0.5, 0.015625, 0.000_488_281_25]);
    assert_eq!(env.lights.ambient, Colour::BLACK);
    assert_eq!(env.fog.measure, environment::FogMeasure::Range);
    assert_eq!(env.changes.len(), 14);
    for (change, index) in env.changes.iter().zip((1..14).chain([0])) {
        assert_eq!(
            change.label.as_deref(),
            Some(format!("synthetic {index}").as_str())
        );
    }
    assert_eq!(env.changes[0].at, ScheduleTime::Seconds(1_000));
    assert_eq!(
        env.changes[0].target,
        Target::SkyColour {
            colour: Colour([0x50, 0x30, 0x20, 0x71])
        }
    );
    assert_eq!(env.changes[2].target, Target::Stars { count: 200 });
    assert_eq!(env.changes[8].target, Target::CloudTextures { textures: [5, 4] });
    assert_eq!(
        env.changes[9].target,
        Target::LightSun {
            colour: Colour([0x1f, 0x2f, 0x3f, 0xff]),
            ambient: Colour([0x90, 0xa0, 0xb0, 0xff]),
        }
    );
    assert_eq!(env.changes[13].target.kind(), ChangeKind::MoonPhase);

    // MAP-184 (Q-1308): the stock restore returns the seven colour kinds and the three sky lights, each once.
    assert_eq!(
        env.weather.restore,
        [
            ChangeKind::SkyColour,
            ChangeKind::FogColour,
            ChangeKind::SunDisc,
            ChangeKind::SunGlow,
            ChangeKind::SunFlare,
            ChangeKind::CloudColour1,
            ChangeKind::CloudColour2,
            ChangeKind::LightSun,
            ChangeKind::LightSupport,
            ChangeKind::LightCamera
        ]
    );
    assert_eq!(env.weather.restore, environment::DEFAULT_RESTORE);
    assert_eq!(env.weather.snow_address, environment::SnowAddress::Border);
    assert_eq!(env.weather.snow_texture, "misc/snow.ktx2");
    assert_eq!(env.weather.petal_textures.len(), 3);
    assert_eq!(
        env.weather
            .clouds
            .iter()
            .map(|cloud| cloud.above)
            .collect::<Vec<_>>(),
        [80.0, 60.0, 40.0, -1.0]
    );
    let [fine, rain, snow, clear_petals, wet_petals] = env.weather.presets.as_slice() else {
        panic!("MAP-185 requires five weather presets");
    };
    assert_eq!(
        env.weather
            .presets
            .iter()
            .map(|preset| preset.id)
            .collect::<Vec<_>>(),
        [1, 2, 3, 4, 5]
    );
    assert_eq!(fine.role, environment::Role::Base);
    assert_eq!(fine.intensity, [20.0, 100.0]);
    assert_eq!(rain.rain.unwrap().fall, [10.0, 8.0]);
    assert_eq!(snow.snow.unwrap().drift, [0.0, 3.0]);
    assert_eq!(clear_petals.role, environment::Role::Clear);
    assert_eq!(clear_petals.petals, wet_petals.petals);
    assert_eq!(wet_petals.rain, rain.rain);
    assert_eq!(wet_petals.scale, 0.004);
    for id in env.sky.clouds.iter().chain(&env.weather.petal_textures).chain([
        &env.sky.sun_disc,
        &env.sky.sun_glow,
        &env.sky.sun_flare,
        &env.sky.moon,
        &env.weather.snow_texture,
    ]) {
        texture::validate(&fs::read(package.join(id)).unwrap()).unwrap();
    }

    check_profile(&package);
    let result = Command::new(CONVERTER)
        .arg("verify")
        .arg("--client")
        .arg(&client)
        .arg("--out")
        .arg(&out)
        .output()
        .unwrap();
    assert!(
        result.status.success(),
        "{}",
        String::from_utf8_lossy(&result.stdout)
    );
    let verified: Value = serde_json::from_slice(&result.stdout).unwrap();
    assert_eq!(verified["counts"]["MAP-182 environment schedules"], 1);
    assert_eq!(verified["counts"]["51d §16 sky samples"], 1_441);
    assert_eq!(verified["counts"]["MAP-105 set-time samples"], 1_440);
}

fn check_profile(package: &Path) {
    let profile = profile_loader::load(&FolderSource::new(package), package);
    for (key, expected) in [
        ("sky.panel_axis_quirk", true.into()),
        ("sky.sun_cull_square", true.into()),
        ("sky.star_size", 1.0.into()),
        // KOP-040, MAP-149 (Q-1306).
        ("sky.cloud_changes", "by_set".into()),
        ("time.day_length", ProfileValue::from(86_400_i64)),
        ("time.scale", 10.0.into()),
        ("time.day_max", 30_i64.into()),
        ("time.month_max", 12_i64.into()),
        ("time.initial", 36_000_i64.into()),
        ("weather.transitions", "strict".into()),
        ("weather.fog", true.into()),
        // KOP-040, MAP-149 (Q-1307).
        ("weather.time_set_skips", false.into()),
        ("weather.schedule_lookup", "ahead".into()),
        ("weather.scope", "world".into()),
        ("weather.timing", "game_hour".into()),
    ] {
        assert_eq!(profile.get(key), Some(&expected), "{key}");
        let section = key.split_once('.').unwrap().0;
        assert_eq!(
            profile.origin(key),
            Some(&Origin::File(format!("profile/{section}.toml"))),
            "{key}"
        );
    }
}

#[test]
fn t_conv_02_map_180_missing_sky_texture_is_reported() {
    let root = tempfile::tempdir().unwrap();
    let client = root.path().join("client");
    fixture(&client);
    fs::remove_file(client.join(TEXTURES[0])).unwrap();
    let out = root.path().join("out");
    let result = Command::new(CONVERTER)
        .arg("convert")
        .arg("--client")
        .arg(&client)
        .arg("--out")
        .arg(&out)
        .args(["--only", "n3sky,texture"])
        .output()
        .unwrap();
    assert_eq!(result.status.code(), Some(1));
    let report = json(&out.join("report.json"));
    assert_eq!(report["kinds"]["n3sky"]["failed"], 1);
    assert!(
        report["missing_references"]
            .as_array()
            .unwrap()
            .iter()
            .any(|reference| { reference["file"] == SKY && reference["reference"] == TEXTURES[0] })
    );
    assert!(!out.join("ko1534.base").join(ENV).exists());
}
