//! CONV-005 and MAP-460: stock settings translation for capture manifests.

use std::{
    io::{self, Read, Write},
    path::PathBuf,
};

use clap::Args;
use ko_formats::option_ini::{MAX_BYTES, Options};
use toml::{Table, Value};

use crate::{
    index::{open_data_file, open_options_file},
    plugin::FormatResult,
    profile::settings::defaults,
};

#[derive(Args)]
pub(super) struct SettingsArgs {
    #[arg(value_name = "Option.ini")]
    file: PathBuf,
    /// TOML file with the capture's optional [registry] values.
    #[arg(value_name = "registry.toml")]
    registry: Option<PathBuf>,
    /// Apply the stock start-up adjustments for a system below 500 MiB.
    #[arg(long)]
    low_memory: bool,
}

pub(crate) fn read(file: std::fs::File) -> io::Result<Vec<u8>> {
    let mut bytes = Vec::new();
    file.take(MAX_BYTES as u64 + 1).read_to_end(&mut bytes)?;
    if bytes.len() > MAX_BYTES {
        return Err(io::Error::new(
            io::ErrorKind::InvalidData,
            "settings input exceeds 256 KiB",
        ));
    }
    Ok(bytes)
}

pub(super) fn run(args: &SettingsArgs, out: &mut impl Write) -> FormatResult<()> {
    let ini = match open_options_file(&args.file).and_then(read) {
        Ok(bytes) => Options::read(&bytes)?,
        Err(error) if error.kind() == io::ErrorKind::NotFound => Options::default(),
        Err(error) => return Err(error.into()),
    };
    let registry = args
        .registry
        .as_deref()
        .map(|path| -> FormatResult<Table> {
            let bytes = read(open_data_file(path)?)?;
            let doc: Table = toml::from_str(std::str::from_utf8(&bytes)?)?;
            match doc.get("registry").and_then(Value::as_table) {
                Some(registry) if doc.len() == 1 => Ok(registry.clone()),
                _ => Err("expected a single [registry] table".into()),
            }
        })
        .transpose()?
        .unwrap_or_default();
    translate(&ini, &registry, args.low_memory, out)
}

pub(crate) fn translate(
    ini: &Options,
    registry: &Table,
    low_memory: bool,
    out: &mut impl Write,
) -> FormatResult<()> {
    let mut values = defaults()?
        .into_iter()
        .map(|(key, value)| (key, (value, String::from("ko1534 default"))))
        .collect::<std::collections::BTreeMap<_, _>>();
    let mut set = |key: &str, value: Value, source: String| {
        values.insert(key.to_owned(), (value, source));
    };
    let read = |section: &str, key: &str, default: i64| {
        let value = ini.get(section, key);
        let note = if value.is_some() { "" } else { " (stock default)" };
        (value.unwrap_or(default), format!("{section}.{key}{note}"))
    };

    for (key, suffix, offset) in [
        ("LOD_Chr", "characters", 1),
        ("LOD_Shape", "objects", 0),
        ("LOD_Terrain", "terrain", 0),
    ] {
        let (v, source) = read("Texture", key, 0);
        let quality = if v.saturating_add(offset + i64::from(low_memory)) > 0 {
            "medium"
        } else {
            "high"
        };
        set(&format!("video.texture_quality_{suffix}"), quality.into(), source);
    }
    for (section, key, default, setting) in [
        ("Shadow", "Use", 1, "video.shadows"),
        ("Sound", "Bgm", 1, "audio.music"),
        ("Sound", "Effect", 1, "audio.effects"),
        ("Sound", "Duplicate", 0, "custom.sound_duplicate"),
        ("WeaponEffect", "EffectVisible", 1, "effects.weapon_effects"),
    ] {
        let (v, source) = read(section, key, default);
        set(
            setting,
            (v != 0 && !(low_memory && key == "Duplicate")).into(),
            source,
        );
    }
    for (section, key, setting, min, max, force_low) in [
        ("ViewPort", "Distance", "video.view_distance", 128, 512, false),
        ("Sound", "Distance", "audio.effect_distance", 20, 48, true),
        ("Effect", "Count", "effects.primitive_limit", 1000, 2000, true),
    ] {
        let (v, source) = read(section, key, max);
        let v = if low_memory && force_low {
            min
        } else {
            v.clamp(min, max)
        };
        set(setting, v.into(), source);
    }
    let (width, width_source) = read("ViewPort", "Width", 1024);
    let (height, height_source) = read("ViewPort", "Height", 768);
    let (width, height) = if (640..=16384).contains(&width) && (640..=16384).contains(&height) {
        (width, height)
    } else {
        (1024, 768)
    };
    set(
        "video.resolution",
        Value::Array(vec![width.into(), height.into()]),
        format!("{width_source}, {height_source}"),
    );
    let (_, source) = read("Cursor", "WindowCursor", 1);
    set("interface.cursor", "system".into(), source);
    let (v, source) = read("Screen", "WindowMode", 0);
    set(
        "video.window_mode",
        if v != 0 { "windowed" } else { "fullscreen" }.into(),
        source,
    );

    let mut windows = Table::new();
    for (name, value) in registry {
        let source = format!("registry.{name}");
        match name.to_ascii_lowercase().as_str() {
            "cameramode" => {
                if let Some(view) = registry_int(name, value)?
                    .and_then(|mode| usize::try_from(mode).ok())
                    .and_then(|i| ["behind", "first_person", "front", "orbit"].get(i))
                {
                    set("state.camera_view", (*view).into(), source);
                }
            }
            "wnd_chat" | "wnd_msg" => {
                let chat = name.eq_ignore_ascii_case("Wnd_Chat");
                let Some(record) = registry_bytes::<40>(name, value)? else {
                    continue;
                };
                let mut row = position(&record, 20);
                row.insert("visible".into(), (record[16] != 0).into());
                row.insert("locked".into(), false.into());
                row.insert("w".into(), record_int(&record, 32).into());
                row.insert("h".into(), record_int(&record, 36).into());
                windows.insert(if chat { "chat" } else { "info_box" }.into(), Value::Table(row));
                set(
                    if chat {
                        "interface.chat_view"
                    } else {
                        "interface.info_view"
                    },
                    record_int(&record, 28).clamp(0, 3).into(),
                    source,
                );
            }
            "wnd_hotkey" => {
                let Some(record) = registry_bytes::<28>(name, value)? else {
                    continue;
                };
                let row = position(&record, 16);
                if !row.is_empty() {
                    windows.insert("hotkeys".into(), Value::Table(row));
                }
                set("state.hotkeys_layout", i64::from(record[24] == 0).into(), source);
            }
            "wnd_minimap_alpha" => {
                let a = match value {
                    Value::Float(n) => *n as f32,
                    Value::Integer(n) => *n as f32,
                    _ => {
                        let Some(bytes) = registry_bytes(name, value)? else {
                            continue;
                        };
                        f32::from_le_bytes(bytes)
                    }
                };
                if !a.is_finite() {
                    return Err(format!("{source}: expected a finite opacity").into());
                }
                set(
                    "interface.minimap_alpha",
                    ((a * 10.0 - 3.0).round().clamp(0.0, 7.0) as i64).into(),
                    source,
                );
            }
            "seedoptionhelper" | "seedoptionquesthelper" => {
                if let Some(flag) = registry_int(name, value)? {
                    let key = if name.eq_ignore_ascii_case("SeedOptionHelper") {
                        "helper.mute_messages"
                    } else {
                        "helper.mute_quest_talks"
                    };
                    set(key, (flag != 0).into(), source);
                }
            }
            "selectserver" => {
                if let Some(group) = registry_int(name, value)?.and_then(|group| u8::try_from(group).ok()) {
                    set("state.last_world_group", i64::from(group).into(), source);
                }
            }
            _ => {}
        }
    }
    if !windows.is_empty() {
        set(
            "state.windows",
            Value::Table(windows),
            "registry window records".into(),
        );
    }

    let (depth, source) = read("ViewPort", "ColorDepth", 16);
    let depth = if !low_memory && depth == 32 { 32 } else { 16 };
    let (parts, parts_source) = read("Effect", "PartLoadCount", 10);
    writeln!(out, "[settings]")?;
    writeln!(out, "# {source} = {depth} (MAP-470)")?;
    writeln!(out, "# {parts_source} = {parts} (MAP-478)")?;
    for (key, (value, source)) in values {
        writeln!(out, "\"{key}\" = {value} # {source}")?;
    }
    Ok(())
}

fn record_int(record: &[u8], offset: usize) -> i32 {
    record
        .get(offset..)
        .and_then(<[u8]>::first_chunk::<4>)
        .copied()
        .map_or(0, i32::from_le_bytes)
}

fn position(record: &[u8], offset: usize) -> Table {
    let x = record_int(record, offset);
    let y = record_int(record, offset + 4);
    if (x, y) == (0, 0) {
        Table::new()
    } else {
        Table::from_iter([("x".into(), x.into()), ("y".into(), y.into())])
    }
}

fn registry_int(name: &str, value: &Value) -> FormatResult<Option<i64>> {
    match value {
        Value::Integer(n) => Ok(Some(*n)),
        _ => Ok(registry_bytes(name, value)?
            .map(i32::from_le_bytes)
            .map(i64::from)),
    }
}

fn registry_bytes<const N: usize>(name: &str, value: &Value) -> FormatResult<Option<[u8; N]>> {
    let Some(hex) = value.as_str() else {
        return Err(format!("registry.{name}: expected a hex string").into());
    };
    let mut bytes = [0; N];
    let mut digits = hex
        .trim()
        .strip_prefix("0x")
        .unwrap_or(hex.trim())
        .bytes()
        .filter(|byte| !byte.is_ascii_whitespace());
    for byte in &mut bytes {
        let Some(high) = digits.next() else {
            return Ok(Some(bytes));
        };
        let low = digits.next().and_then(|n| char::from(n).to_digit(16));
        let high = char::from(high).to_digit(16);
        *byte = high
            .zip(low)
            .map(|(high, low)| ((high << 4) | low) as u8)
            .ok_or_else(|| format!("registry.{name}: malformed hex string"))?;
    }
    if digits.next().is_some() {
        return Ok(None);
    }
    Ok(Some(bytes))
}

#[cfg(test)]
mod tests {
    use super::*;

    fn document(ini: &str, registry: &Table, low_memory: bool) -> Table {
        let mut out = Vec::new();
        translate(
            &Options::read(ini.as_bytes()).unwrap(),
            registry,
            low_memory,
            &mut out,
        )
        .unwrap();
        let output = std::str::from_utf8(&out).unwrap();
        assert!(output.starts_with("[settings]\n"));
        assert!(output.contains("ViewPort.ColorDepth"));
        assert!(output.contains("Effect.PartLoadCount"));
        let mut document: Table = toml::from_str(output).unwrap();
        document.remove("settings").unwrap().try_into().unwrap()
    }

    #[test]
    fn t_kop_29_ini_clamps_ignored_keys_and_low_memory() {
        let ini = "
            [texture]
            lod_chr = -1 ; comment
            LOD_Shape = -2
            LOD_Terrain = +18
            [shadow]
            use = 0
            [ViewPort]
            Width = 1600
            Height = 900
            Distance = -1
            ColorDepth = 32
            [Sound]
            Distance = 700
            Bgm = -1
            Effect = 0
            Duplicate = 1
            Talk = 1
            [Effect]
            Count = 2563
            PartLoadCount = -1
            [Cursor]
            WindowCursor = 0
            [Screen]
            WindowMode = +1 foo
            [WeaponEffect]
            EffectVisible = 0
            [Movie]
            MovieVisible = 0
            [PetOption]
            PetBalloon = 0
            PetCountLoot = 0
            PetLootMoney = 4
            PetAlpha = 2
            [BufferLine]
            BuffLine = 10
        ";
        let normal = document(ini, &Table::new(), false);
        let low = document(ini, &Table::new(), true);
        for (key, expected) in [
            ("video.texture_quality_characters", "high".into()),
            ("video.texture_quality_objects", "high".into()),
            ("video.texture_quality_terrain", "medium".into()),
            ("video.shadows", false.into()),
            ("video.resolution", Value::Array(vec![1600.into(), 900.into()])),
            ("video.view_distance", 128.into()),
            ("audio.effect_distance", 48.into()),
            ("audio.music", true.into()),
            ("audio.effects", false.into()),
            ("custom.sound_duplicate", true.into()),
            ("effects.primitive_limit", 2000.into()),
            ("interface.cursor", "system".into()),
            ("video.window_mode", "windowed".into()),
            ("effects.weapon_effects", false.into()),
            ("custom.play_movies", true.into()),
            ("familiar.hide_balloons", true.into()),
            ("familiar.loot_stackable", true.into()),
            ("familiar.loot_min_value", 1000.into()),
            ("custom.pet_alpha", 80.into()),
            ("interface.buffs_per_row", 0.into()),
            ("interface.damage_numbers", false.into()),
        ] {
            assert_eq!(normal.get(key), Some(&expected), "{key}");
        }
        assert_eq!(low["video.texture_quality_characters"], Value::from("medium"));
        assert_eq!(low["video.texture_quality_objects"], Value::from("high"));
        assert_eq!(low["audio.effect_distance"], Value::from(20));
        assert_eq!(low["effects.primitive_limit"], Value::from(1000));
        assert_eq!(low["custom.sound_duplicate"], Value::from(false));

        let inverse = document(
            "[Texture]\nLOD_Shape=0\nLOD_Terrain=-1\nLOD_Chr=-2\n[Effect]\nCount=50\n[ViewPort]\nWidth=-1\nDistance=900\n[Sound]\nDistance=-900\n",
            &Table::new(),
            true,
        );
        assert_eq!(inverse["video.texture_quality_objects"], Value::from("medium"));
        assert_eq!(inverse["video.texture_quality_terrain"], Value::from("high"));
        assert_eq!(inverse["video.texture_quality_characters"], Value::from("high"));
        assert_eq!(
            inverse["video.resolution"],
            Value::Array(vec![1024.into(), 768.into()])
        );
        assert_eq!(inverse["video.view_distance"], Value::from(512));
        assert_eq!(inverse["effects.primitive_limit"], Value::from(1000));
        assert_eq!(inverse["audio.effect_distance"], Value::from(20));
    }

    #[test]
    fn t_kop_29_registry_remembered_settings() {
        use std::fmt::Write as _;
        fn hex(bytes: &[u8]) -> Value {
            let mut hex = String::new();
            for byte in bytes {
                write!(hex, "{byte:02x} ").unwrap();
            }
            hex.into()
        }
        let mut chat = [0; 40];
        chat[16] = 1;
        for (field, val) in [(20, 13i32), (24, -5), (28, 8), (32, 416), (36, 205)] {
            chat[field..field + 4].copy_from_slice(&val.to_le_bytes());
        }
        let msg = [0; 26];
        let mut hotkey = [0; 28];
        hotkey[16..20].copy_from_slice(&41i32.to_le_bytes());
        hotkey[24] = 1;
        let settings = document(
            "",
            &Table::from_iter([
                ("CameraMode".into(), 2.into()),
                ("Wnd_Chat".into(), hex(&chat)),
                ("Wnd_Msg".into(), hex(&msg)),
                ("Wnd_Hotkey".into(), hex(&hotkey)),
                ("Wnd_Minimap_Alpha".into(), hex(&0.53f32.to_le_bytes())),
                ("SelectServer".into(), hex(&17i32.to_le_bytes())),
                ("SeedOptionHelper".into(), 1.into()),
                ("SeedOptionQuestHelper".into(), 0.into()),
                ("Count".into(), 12.into()),
                ("Data0".into(), "ignored".into()),
            ]),
            false,
        );
        assert_eq!(settings["state.camera_view"], Value::from("front"));
        assert_eq!(settings["interface.minimap_alpha"], Value::from(2));
        assert_eq!(settings["interface.chat_view"], Value::from(3));
        assert_eq!(settings["interface.info_view"], Value::from(0));
        assert_eq!(settings["state.last_world_group"], Value::from(17));
        assert_eq!(settings["state.hotkeys_layout"], Value::from(0));
        assert_eq!(settings["helper.mute_messages"], Value::from(true));
        assert_eq!(settings["helper.mute_quest_talks"], Value::from(false));
        let windows = settings["state.windows"].as_table().unwrap();
        assert_eq!(windows["chat"]["x"], Value::from(13));
        assert_eq!(windows["chat"]["y"], Value::from(-5));
        assert_eq!(windows["chat"]["w"], Value::from(416));
        assert_eq!(windows["chat"]["h"], Value::from(205));
        assert_eq!(windows["chat"]["visible"], Value::from(true));
        assert!(windows["info_box"].get("x").is_none());
        assert!(windows["info_box"].get("y").is_none());
        assert_eq!(windows["hotkeys"]["x"], Value::from(41));
        assert_eq!(windows["hotkeys"]["y"], Value::from(0));
        assert_eq!(windows.len(), 3);
    }

    // CONV-005: `cs-convert settings <Option.ini> [<registry.toml>] [--low-memory]`, in process, prints the
    // settings fragment for the stock files (the ini through the stock reader, the registry's `[registry]` table)
    // and writes nothing: the folder holding the inputs is unchanged.
    #[test]
    fn conv_005_settings_command_prints_the_fragment_and_writes_nothing() {
        let folder = tempfile::tempdir().unwrap();
        let ini = folder.path().join("Option.ini");
        let registry = folder.path().join("registry.toml");
        std::fs::write(
            &ini,
            "[ViewPort]\nWidth = 1600\nHeight = 900\n[Sound]\nDistance = 700\n",
        )
        .unwrap();
        std::fs::write(&registry, "[registry]\nCameraMode = 2\n").unwrap();
        let listing = || {
            let mut names: Vec<_> = std::fs::read_dir(folder.path())
                .unwrap()
                .map(|entry| entry.unwrap().file_name())
                .collect();
            names.sort();
            names
        };
        let before = listing();
        let run = |extra: &[&std::ffi::OsStr]| {
            let mut args: Vec<std::ffi::OsString> =
                vec!["cs-convert".into(), "settings".into(), ini.clone().into()];
            args.extend(extra.iter().map(|arg| arg.to_os_string()));
            let (mut stdout, mut stderr) = (Vec::new(), Vec::new());
            let code = crate::cli::run(
                &crate::plugin::Registry::default(),
                args,
                &mut stdout,
                &mut stderr,
            );
            assert_eq!(code, 0, "{}", String::from_utf8_lossy(&stderr));
            let text = String::from_utf8(stdout).unwrap();
            let mut document: Table = toml::from_str(&text).unwrap();
            let settings: Table = document.remove("settings").unwrap().try_into().unwrap();
            settings
        };
        let normal = run(&[registry.as_os_str()]);
        assert_eq!(
            normal["video.resolution"],
            Value::Array(vec![1600.into(), 900.into()])
        );
        assert_eq!(normal["audio.effect_distance"], Value::from(48));
        assert_eq!(normal["state.camera_view"], Value::from("front"));
        let low = run(&["--low-memory".as_ref()]);
        assert_eq!(low["audio.effect_distance"], Value::from(20));
        assert!(low.get("state.camera_view").is_none());
        assert_eq!(listing(), before);
        assert_eq!(
            std::fs::read_to_string(&registry).unwrap(),
            "[registry]\nCameraMode = 2\n"
        );
    }

    // MAP-470 and MAP-478: the colour depth and `PartLoadCount` are kept only as comments and the "Talk" switch is
    // dropped; no setting comes from them.
    #[test]
    fn map_470_478_values_not_carried() {
        let ini = "[ViewPort]\nColorDepth = 32\n[Effect]\nPartLoadCount = 7\n[Sound]\nTalk = 1\n";
        let mut out = Vec::new();
        translate(
            &Options::read(ini.as_bytes()).unwrap(),
            &Table::new(),
            false,
            &mut out,
        )
        .unwrap();
        let output = String::from_utf8(out).unwrap();
        let comments: Vec<_> = output.lines().filter(|line| line.starts_with('#')).collect();
        assert_eq!(comments.len(), 2);
        assert!(comments[0].ends_with(" = 32 (MAP-470)"), "{}", comments[0]);
        assert!(comments[1].ends_with(" = 7 (MAP-478)"), "{}", comments[1]);
        for line in output.lines().filter(|line| line.starts_with('"')) {
            let (key, _) = line.split_once(" = ").unwrap();
            for word in ["depth", "colour", "load"] {
                assert!(!key.contains(word), "{line}");
            }
        }
        assert!(!output.contains("Talk"));
        let low = {
            let mut out = Vec::new();
            translate(
                &Options::read(ini.as_bytes()).unwrap(),
                &Table::new(),
                true,
                &mut out,
            )
            .unwrap();
            String::from_utf8(out).unwrap()
        };
        assert!(low.lines().nth(1).unwrap().ends_with(" = 16 (MAP-470)"));
    }
}
