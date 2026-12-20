//! Stock-client acceptance using the production CLI and the pinned engine's packaging tool.

mod item_stock;
mod looks_support;
mod pack_support;
mod sky_stock;
mod terrain_package;

use std::{
    collections::BTreeSet,
    env, fs,
    io::{self, Write},
    path::{Path, PathBuf},
    process::{Command, Output},
};

use cs_convert::{asset::Target, index::ClientIndex};
use cs_formats::{
    character::{Skeleton, Timeline, clips, cloak::CloakModel, descriptor, part, plug},
    table::Table as CompiledTable,
    texture,
};
use cs_pack_core::{AssetKind, BlobStore, Limits, PackageManifest};
use cs_world::looks::LooksTable;
use ko_formats::{
    tbl::{Cell, Table},
    text::decode_cp949,
};
use serde_json::Value;

const CONVERT: &str = env!("CARGO_BIN_EXE_cs-convert");
const CURSOR_PROGRAM: &str = "knightonline.exe";

#[test]
fn c1_stock_t_conv_01_02_03_t_kop_01_04_convert_package_and_verify() {
    let Some(client) = env::var_os("CS_KO_CLIENT_DIR") else {
        println!(
            "SKIPPED T-CONV-01 to T-CONV-03, MAP-067, MAP-103, MAP-110 to MAP-118, MAP-180 through MAP-185, MAP-205, MAP-232, MAP-327, MAP-330, MAP-332, MAP-333, MAP-335, MAP-463, T-KOP-01, T-KOP-02, T-KOP-04, T-KOP-15, T-KOP-99 and T-KOP-100 (CS_KO_CLIENT_DIR unset)"
        );
        return;
    };
    let temporary = stock_output();
    let one = temporary.path().join("one");
    let eight = temporary.path().join("eight");
    let client = Path::new(&client);
    let conversions = [(&one, "1"), (&eight, "8")].map(|(out, jobs)| {
        converter("convert", client, out)
            .args(["--jobs", jobs])
            .output()
            .unwrap()
    });

    let files = files_under(&one);
    assert!(files == files_under(&eight), "T-CONV-01 output paths differ");
    let differences = files
        .iter()
        .filter(|file| fs::read(one.join(file)).unwrap() != fs::read(eight.join(file)).unwrap())
        .count();
    assert_eq!(differences, 0, "T-CONV-01 output bytes differ");
    println!("T-CONV-01 compared {} files byte for byte", files.len());

    let report = json_file(&one.join("report.json"));
    assert_eq!(report["full_client"], true);
    let package = one.join("ko1534.base");
    kop_078_loading_texts_found(&report);
    map_502_hotkeys(&package);
    map_487_weapon_families(&package);
    map_414_416_item_strings(&package);
    map_408_status_page(&package);
    map_410_tooltip_rows(&package);
    map_203_and_map_352_slots_and_bindings(&package);
    map_122_passes_escape(&package);
    let has_program = ClientIndex::build(client)
        .unwrap()
        .lookup(CURSOR_PROGRAM)
        .is_some();
    for conversion in conversions {
        assert_stock_conversion(conversion, &report, has_program);
    }
    let pack = env::var_os("CS_C1_PACK_BIN").unwrap_or_else(|| {
        let root = Path::new(env!("CARGO_MANIFEST_DIR")).join("../..");
        pack_support::pinned_pack(&root.canonicalize().unwrap()).into_os_string()
    });
    let store = temporary.path().join("store");
    let (profile, bytes) = looks_support::pack_looks(&pack, &package, &store, true);
    check_followups(&package, &store, &profile, &report, has_program);
    assert_eq!(profile.get("terrain.lightmap_radius"), Some(&1.into()));
    t_kop_04_select_scene_lights(client, &package, &profile);
    println!("PASSED T-KOP-04 profile release load");
    let table = LooksTable::open(profile.tables(), &bytes).unwrap();
    let compiled = CompiledTable::from_bytes(&bytes).unwrap();
    check_looks(client, &package, &report, &files, &table, compiled.len());
    item_stock::t_kop_02_t_kop_15_map_330_map_332_map_335(
        client, &package, &store, &report, &profile, &table,
    );
    println!("PASSED MAP-327 and T-KOP-01 (full-client package build, release and profile load)");
    sky_stock::t_conv_01_map_180_185_environments_in_release(client, &package, &store, &report);

    let unused_terrains = terrain_package::UnusedTerrains::new(client, &report);
    let terrain_textures = terrain_package::t_conv_01_stock_terrain_assets(
        &package,
        &temporary.path().join("store"),
        &files,
        &report,
        unused_terrains,
    );
    let (unused_effects, unused_defects) =
        check_unused_effect_inputs(client, &package, &report, &temporary.path().join("all"));
    let front_omitted = front_omissions(&report);
    let unused = unused_effects
        .union(&front_omitted)
        .copied()
        .chain(helper_omissions(&report))
        .chain(left_out(&report))
        .collect();
    let unused_characters = unused_characters_without_descriptor(client, &unused);
    check_report(
        &report,
        &files,
        terrain_textures,
        &unused,
        &unused_defects,
        unused_characters,
    );
    println!("PASSED T-CONV-02 (51a/51b source counts and known defects)");

    let output = converter("verify", client, &one).output().unwrap();
    let verification: Value = serde_json::from_slice(&output.stdout).unwrap_or_else(|error| {
        panic!(
            "verify returned no report ({error}): {}",
            String::from_utf8_lossy(&output.stderr)
        )
    });
    assert!(
        output.status.success(),
        "CONV-003 verify failed with {}: {}",
        output.status,
        verification["failures"]
    );
    let counts = &verification["counts"];
    terrain_package::check_verification(&verification, unused_terrains);
    for (check, expected) in [
        (
            "MAP-100 progressive meshes",
            5047 - unused_count(&unused, "n3pmesh"),
        ),
        ("MAP-101 shapes", 484 - unused_count(&unused, "n3shape")),
        (
            "MAP-102 standalone skeletons",
            211 - unused_count(&unused, "n3joint") + 11,
        ),
        (
            "MAP-102 standalone parts and collision skins",
            2266 - unused_count(&unused, "n3cpart") - unused_count(&unused, "n3cskin"),
        ),
        ("unexplained joint matrix mismatches", 0),
        ("unexplained skinned vertex mismatches", 0),
        ("MAP-205 camera paths", 14),
        ("MAP-205 select clips", 21),
        ("MAP-205 layout bounds", 16),
        ("MAP-205 creation rows", 15),
        // KOP-073 (Q-1719) adds the stock logout countdown text to MAP-205's 103.
        ("MAP-205 front-end texts", 104),
        ("MAP-200 message box roles", 7),
        ("T-KOP-04 absent optional controls", 80),
        ("MAP-333 dressed creation appearances", 180),
        ("MAP-463 settings layouts", 5),
        ("MAP-463 settings texts", 7),
    ] {
        assert_eq!(counts[check], expected, "{check}");
    }
    assert!(counts["skinned vertices within tolerance"].as_u64().unwrap() > 0);
    let environments = report["kinds"]["n3sky"]["converted"].as_u64().unwrap();
    assert_eq!(counts["MAP-182 environment schedules"], environments);
    assert_eq!(counts["51d §16 sky samples"], environments * 1_441);
    assert_eq!(counts["MAP-105 set-time samples"], environments * 1_440);
    let settings_source = if ClientIndex::build(client).unwrap().lookup("option.ini").is_some() {
        "MAP-463 stock Option.ini settings"
    } else {
        "MAP-463 51l settings values (stock Option.ini absent)"
    };
    assert_eq!(counts[settings_source], 13);
    println!("PASSED T-CONV-03 ({counts})");
    println!("PASSED T-CONV-01 (full conversion, engine package build and release)");
    check_cloak_plugs(&package, &store, &report);
}

fn t_kop_04_select_scene_lights(client: &Path, package: &Path, profile: &cs_profile::Profile) {
    use cs_profile::engine::front::{FRONT_FILE, SCENES_PREFIX};
    use ko_formats::light::{Light, LightType};
    use toml::Value as Toml;

    let index = ClientIndex::build(client).unwrap();
    let mut file_lights = 0;
    for nation in ["ka", "el"] {
        let scene = profile
            .structured_file(&format!("{SCENES_PREFIX}{nation}.toml"))
            .unwrap();
        assert_eq!(scene["environment_lights"].as_bool(), Some(false), "KOP-076");
        let lights = scene["lights"].as_array().unwrap();
        for (light, (y, diffuse, ambient)) in lights.iter().take(2).zip([(-1, 0.8, 0.56), (1, 0.5, 0.35)]) {
            assert_eq!(light["kind"].as_str(), Some("directional"));
            assert_eq!(light["direction"], Toml::try_from([0, y, 0]).unwrap());
            assert_eq!(
                light["diffuse"],
                Toml::try_from([diffuse, diffuse, diffuse, 1.0]).unwrap()
            );
            assert_eq!(
                light["ambient"],
                Toml::try_from([ambient, ambient, ambient, 1.0]).unwrap()
            );
        }
        let mut next = 2;
        for slot in 0..2 {
            let source = format!("chrselect/{nation}_light_{slot}.n3light");
            let light = Light::read(index.open(&source).unwrap()).unwrap();
            if light.enabled == 0 {
                continue;
            }
            let kind = match light.light_type {
                LightType::Point => "point",
                LightType::Directional => "directional",
                LightType::Spot => "spot",
            };
            let converted = &lights[next];
            let [x, y, z] = light.direction;
            assert_eq!(converted["kind"].as_str(), Some(kind));
            assert_eq!(converted["direction"], Toml::try_from([x, y, -z]).unwrap());
            assert_eq!(converted["diffuse"], Toml::try_from(light.diffuse).unwrap());
            assert_eq!(converted["ambient"], Toml::try_from(light.ambient).unwrap());
            next += 1;
            file_lights += 1;
        }
        assert_eq!(
            lights.len(),
            next,
            "MAP-193: enabled file lights follow the defaults"
        );
    }
    println!("PASSED T-KOP-04 KOP-076 (2 scenes, 4 default lights, {file_lights} file lights)");

    let front: toml::Table = toml::from_slice(&fs::read(package.join(FRONT_FILE)).unwrap()).unwrap();
    assert!(
        front["create"].get("slide").is_none(),
        "GST-116: use the engine slide defaults"
    );
}

/// MAP-414, MAP-416 and MAP-423: the repair, trade and item-window strings are bound, and each uses only the
/// arguments the engine supplies (IWN-100). Keys and placeholder names only; no text is printed.
fn map_414_416_item_strings(package: &Path) {
    use cs_profile::engine::items_ui::ItemString;
    let strings: toml::Table =
        toml::from_slice(&fs::read(package.join("strings/en/items.toml")).unwrap()).unwrap();
    // A string with declared arguments is written as a table of `text` and `args`; the others as the text alone.
    fn text(value: &toml::Value) -> Option<&str> {
        value.as_str().or_else(|| value.get("text")?.as_str())
    }
    let lookup = |key: &str| -> Option<&str> {
        if let Some(value) = strings.get(key) {
            return text(value);
        }
        let mut parts = key.split('.');
        let mut value = strings.get(parts.next()?)?;
        for part in parts {
            value = value.get(part)?;
        }
        text(value)
    };
    let mut bound = 0;
    for string in ItemString::ALL {
        let descriptor = string.descriptor();
        let id = descriptor.id;
        // MAP-423: the general refusal codes, the destroy refusal, the durability and expiry lines.
        let map_423 = matches!(
            id,
            "items.code.too_heavy"
                | "items.code.not_enough_money"
                | "items.code.stack_limit"
                | "items.code.no_space"
                | "items.code.requirements"
                | "items.cannot_destroy"
                | "items.worn_out"
                | "items.broken"
                | "items.expired"
        );
        if !(id.starts_with("items.repair.")
            || id.starts_with("items.trade.")
            || id.starts_with("items.loot.")
            || id.starts_with("items.shop.")
            || map_423)
            || id.starts_with("items.trade.block.")
        {
            continue;
        }
        // The pinned engine declares `{item}` on the three condition notices too (IWN-100).
        let declared = descriptor.placeholders;
        let expected = !matches!(
            id,
            "items.trade.blocked" | "items.trade.too_far" | "items.trade.not_allowed" | "items.trade.done"
        );
        let Some(text) = lookup(id) else {
            assert!(!expected, "{id} is not bound");
            continue;
        };
        bound += 1;
        let mut rest = text;
        while let Some(start) = rest.find('{') {
            let end = rest[start..].find('}').map_or(rest.len(), |end| start + end);
            let name = rest[start + 1..end].split(':').next().unwrap();
            assert!(
                declared.contains(&name),
                "{id} uses an undeclared argument {name:?}"
            );
            rest = &rest[end..];
        }
    }
    assert_eq!(
        bound, 35,
        "MAP-406, MAP-414, MAP-416 and MAP-423 bind 7 repair, 11 trade (with Q-1621's asking line), 3 loot, 5 shop, \
         5 code (with Q-1579's requirements), the destroy refusal and 3 durability and expiry strings"
    );
    // MAP-423 (Q-1413): the loot lines fill the receiver and item, the money line the player's own credit.
    for (key, names) in [
        ("items.loot.notice", &["{receiver", "{item"][..]),
        ("items.loot.notice_money", &["{count"]),
        // MAP-423 (Q-1412, Q-1413): the player's own loot line and the sale question name the item.
        ("items.loot.self", &["{item"]),
        ("items.shop.sell_confirm", &["{item"]),
        // MAP-423: the worn-out, broken and expired lines name the item; the shop lines the price and the page.
        ("items.worn_out", &["{item"]),
        ("items.broken", &["{item"]),
        ("items.expired", &["{item"]),
        ("items.shop.bought", &["{price"]),
        ("items.shop.sold", &["{price"]),
        ("items.shop.page", &["{page"]),
        // MAP-423 (IWN-097, Q-1932): the money lines name the change.
        ("items.money.gained", &["{amount"]),
        ("items.money.lost", &["{amount"]),
    ] {
        let text = lookup(key).unwrap();
        for name in names {
            assert!(text.contains(name), "{key} does not use {name}}}");
        }
    }
    // KOP-124 and MAP-423 (Q-1031, Q-1032): refusal texts by window or request.
    for key in [
        "items.code.storage.not_allowed",
        "items.code.storage.not_enough_money",
        "items.code.storage.no_space",
        "items.code.storage",
        "items.code.repair",
        "items.code.loot_take.no_space",
        "items.code.loot_take.too_heavy",
        // MAP-423 (Q-1422).
        "items.shop.too_many",
    ] {
        assert!(lookup(key).is_some(), "{key} is not bound");
    }
    // MAP-416 (Q-1031): default, nation-2 and friend rows, in that order.
    let profile: toml::Table =
        toml::from_slice(&fs::read(package.join("profile/iwn.toml")).unwrap()).unwrap();
    let colours = profile["trade"]["name_colours"].as_array().unwrap();
    let whens: Vec<_> = colours.iter().map(|row| row["when"].as_str().unwrap()).collect();
    assert_eq!(whens, ["true", "own_nation:2", "friend"]);
    // MAP-171 and MAP-502 (Q-1033): the hotkey ready sound is the extra row after the largest stock id.
    let skills: toml::Table =
        toml::from_slice(&fs::read(package.join("profile/skills.toml")).unwrap()).unwrap();
    let ready = skills["hotkeys"]["cooldown"]["ready_sound"].as_integer().unwrap();
    let sounds: toml::Table =
        toml::from_slice(&fs::read(package.join("tables/sound.toml")).unwrap()).unwrap();
    let rows = sounds["row"].as_array().unwrap();
    let last = rows
        .iter()
        .map(|row| row["id"].as_integer().unwrap())
        .max()
        .unwrap();
    assert_eq!(ready, last, "ready_sound is the last sound row");
    let row = rows
        .iter()
        .find(|row| row["id"].as_integer() == Some(ready))
        .unwrap();
    assert_eq!(row["kind"].as_str(), Some("ui"));
    assert!(row["asset"].as_str().unwrap().starts_with("snd/ui_button1."));
}

/// KOP-078, CONV-014 (Q-2049): every loading phase with a text takes the stock client program's own wording; none
/// falls back.
fn kop_078_loading_texts_found(report: &Value) {
    let found: BTreeSet<_> = report["program_text"]["client"]["found"]
        .as_array()
        .unwrap()
        .iter()
        .filter_map(|id| id.as_str()?.strip_prefix("ko.front.loading."))
        .collect();
    let phases = [
        "start",
        "effects",
        "terrain_alloc",
        "terrain_patches",
        "grass",
        "terrain_tiles",
        "terrain_lightmap",
        "water",
        "colour_map",
        "objects",
        "object_effects",
        "characters",
        "world_data",
    ];
    assert_eq!(found, BTreeSet::from(phases));
}

/// MAP-487: a weapon family selects the converted item kinds k with k ÷ 10 = f. Skills 108600 and 108615 have family 1
/// in the stock main table, so both list only family-1 kinds. Every family row lists some kind: the kinds come from the
/// compiled items table, the only form the package holds.
fn map_487_weapon_families(package: &Path) {
    let skills =
        toml::from_slice::<toml::Table>(&fs::read(package.join("tables/skills.toml")).unwrap()).unwrap();
    let rows = skills["row"].as_array().unwrap();
    let weapon = |id: i64| {
        let row = rows
            .iter()
            .find(|row| row["id"].as_integer() == Some(id))
            .unwrap();
        row["weapon"]
            .as_array()
            .unwrap()
            .iter()
            .map(|kind| kind.as_integer().unwrap())
            .collect::<Vec<_>>()
    };
    for id in [108600, 108615] {
        let kinds = weapon(id);
        assert!(
            !kinds.is_empty() && kinds.iter().all(|kind| kind / 10 == 1),
            "{id}: {kinds:?}"
        );
    }
    let empty: Vec<_> = rows
        .iter()
        .filter(|row| {
            row.get("weapon")
                .and_then(toml::Value::as_array)
                .is_some_and(Vec::is_empty)
        })
        .filter_map(|row| row["id"].as_integer())
        .collect();
    assert!(empty.is_empty(), "skills with an empty weapon list: {empty:?}");
}

fn map_502_hotkeys(package: &Path) {
    let read = |file| toml::from_slice::<toml::Table>(&fs::read(package.join(file)).unwrap()).unwrap();
    let items = read("profile/hotkeys.toml");
    let skills = read("profile/skills.toml");
    let hotkeys = &skills["hotkeys"];
    let window = &hotkeys["window"];
    let layouts = &items["window"]["layouts"];
    let schema = cs_profile::engine::profile_schema().unwrap();
    let check = |key: &str, value| {
        schema.entry(key).unwrap().ty.from_toml(value).unwrap();
    };
    check("hotkeys.window.layouts", layouts);
    let rows = layouts.as_array().unwrap();
    assert_eq!(rows.len(), 2);
    for (row, (group, slot, name, count, page)) in rows.iter().zip([
        ("Hotkey_Vertical", 0, 10, 0, "strpage0"),
        ("HotKey_Horizontal", 10, 30, 20, "strpage1"),
    ]) {
        let ids = |prefix: &str, start| {
            (start..start + 8)
                .map(|n| format!("{prefix}{n}"))
                .collect::<Vec<_>>()
        };
        assert_eq!(row["group"].as_str(), Some(group));
        assert_eq!(row["slots"], ids("", slot).into());
        assert_eq!(row["icons"], ids("img", slot).into());
        assert_eq!(row["names"], ids("", name).into());
        assert_eq!(row["counts"], ids("", count).into());
        assert_eq!(row["page"].as_str(), Some(page));
    }
    for (key, expected) in [
        ("layout_button", toml::Value::from("btn_change")),
        ("page_up", "btn_up".into()),
        ("page_down", "btn_down".into()),
        ("start_layout", 1.into()),
    ] {
        assert_eq!(window[key], expected);
        check(&format!("hotkeys.window.{key}"), &window[key]);
    }
    let cooldown = hotkeys["cooldown"].as_table().unwrap();
    for (key, value) in cooldown {
        check(&format!("hotkeys.cooldown.{key}"), value);
    }
    for key in ["mouse_frames", "mouse_frame_time", "mouse_alpha"] {
        check(&format!("hotkeys.{key}"), &hotkeys[key]);
    }
    let mouse = (0..12)
        .map(|n| format!("misc/recastobject/skill_up_fx_{n:04}.ktx2"))
        .collect::<Vec<_>>();
    let flash = (0..3)
        .map(|n| format!("misc/recastobject/64shot{n:04}.ktx2"))
        .chain(mouse.iter().cloned())
        .collect::<Vec<_>>();
    assert!(flash.iter().all(|id| package.join(id).is_file()));
    assert_eq!(hotkeys["mouse_frames"], mouse.into());
    assert_eq!(cooldown["flash_frames"], flash.into());
}

fn quest_popup_controls(bytes: &[u8]) {
    let layout = cs_formats::layout::read(bytes).unwrap();
    for id in ["img_npc", "txt_talk", "txt_talk_ext", "btn_0", "btn_1"] {
        assert!(layout.root.find_child(id).is_some(), "quest_popup: {id}");
    }
}

fn check_followups(
    package: &Path,
    store: &Path,
    profile: &cs_profile::Profile,
    report: &Value,
    has_program: bool,
) {
    use cs_formats::strings::player::NameUse;
    use cs_profile::engine::{fonts, ui};

    let hash = fs::read_to_string(store.join(concat!(
        "packages/ko1534.base/",
        env!("CARGO_PKG_VERSION"),
        ".manifest"
    )))
    .unwrap()
    .trim()
    .parse()
    .unwrap();
    let store = BlobStore::new(store, Limits::default());
    let manifest = PackageManifest::read(&store, hash).unwrap();
    println!(
        "Pinned cs-pack built and released {} assets",
        manifest.assets().len()
    );
    let read_asset = |id: &str| {
        let asset = manifest
            .assets()
            .iter()
            .find(|asset| asset.id.as_str() == id)
            .unwrap();
        store.read_asset(asset).unwrap()
    };
    quest_popup_controls(&read_asset("ui_us/co_quest_seed_us.cslayout"));
    assert_eq!(profile.str(ui::TEXT_WRAP), Some("carry"), "KOP-040");
    assert_eq!(
        profile.bool(ui::COPY_REVERSES_CHILDREN),
        Some(true),
        "KOP-040, UIS-028"
    );
    let nations = read_asset("tables/nations.cstbl");
    let nations = CompiledTable::from_bytes(&nations).unwrap();
    assert_eq!(nations.len(), 2, "KOP-071");
    assert!(
        nations
            .rows()
            .all(|row| matches!(row.get("create_text"), Some(cs_formats::table::Value::Null)))
    );
    for role in ["slot_used", "name_taken", "not_allowed", "refused"] {
        let (_, title) = cs_profile::engine::front::message_ids(profile, &format!("create.{role}")).unwrap();
        assert_eq!(title, Some("ko.text.1901"), "KOP-073: {role}");
    }
    // STR-032: without `--name-filter` the blocked-word table is empty, so no name is blocked.
    let names = read_asset("tables/name_filter.cstbl");
    let names = CompiledTable::from_bytes(&names).unwrap();
    assert_eq!(names.len(), 0, "blocked word count");
    let filter = fonts::name_filter(profile, Some(&names), None);
    assert!(!filter.is_blocked(NameUse::Character, "Synthetic7"));
    assert_eq!(profile.bool("strings.name_filter.chat"), Some(false));
    let front: toml::Table =
        toml::from_slice(&fs::read(package.join(cs_profile::engine::front::FRONT_FILE)).unwrap()).unwrap();
    assert!(
        !front["create"]["checks"]
            .as_array()
            .unwrap()
            .iter()
            .any(|check| check.as_str() == Some("name_blocked"))
    );
    println!("PASSED T-KOP-99 converter profile ({} words)", names.len());

    let forms = read_asset("tables/forms.cstbl");
    let forms = CompiledTable::from_bytes(&forms).unwrap();
    let nulls = forms
        .rows()
        .filter(|row| matches!(row.get("look"), Some(cs_formats::table::Value::Null)))
        .count();
    assert_eq!(nulls, 2, "MAP-232 null form looks");
    assert_eq!(
        known_defect_files(report, "MAP-232: form").count(),
        2,
        "MAP-232 warnings"
    );
    println!("PASSED MAP-232 ({} forms, {nulls} null looks)", forms.len());

    assert!(
        !ui::has_cursor_layout(profile),
        "T-KOP-100 image cursor unavailable"
    );
    let file = fs::read(package.join(ui::CURSORS_FILE)).unwrap();
    let doc: toml::Table = toml::from_slice(&file).unwrap();
    let shared = doc["shared"].as_table().unwrap();
    let nation = doc["nations"]["2"].as_table().unwrap();
    assert_eq!(doc["nations"].as_table().unwrap().len(), 1);
    let states = [
        (&shared["normal"], 4, [0, 0]),
        (&shared["click"], 2, [0, 0]),
        (&shared["attack"], 1, [3, 6]),
        (&shared["repair"], 7, [6, 17]),
        (&shared["repairing"], 6, [7, 25]),
        (&shared["skill_target"], 122, [0, 0]),
        (&nation["normal"], 5, [0, 0]),
        (&nation["click"], 3, [0, 0]),
    ];
    assert_eq!(nation.len(), 2);
    if !has_program {
        assert_eq!(shared.len(), 6);
        for (entry, _, _) in states {
            assert_eq!(entry.as_table().unwrap().len(), 1);
            assert_eq!(entry["shape"].as_str(), Some("default"));
        }
        assert!(!package.join("program/cursors").exists());
        println!("PASSED T-KOP-100 missing-program fallback");
        println!("SKIPPED T-KOP-100 stock cursor images (client program absent)");
        return;
    }
    let check_image = |entry: &toml::Value, group, hotspot: [i64; 2]| {
        let id = format!("program/cursors/{group}.ktx2");
        assert_eq!(entry["image"].as_str(), Some(id.as_str()));
        let actual: Vec<_> = entry["hotspot"]
            .as_array()
            .unwrap()
            .iter()
            .map(|x| x.as_integer().unwrap())
            .collect();
        assert_eq!(actual, hotspot);
    };
    assert_eq!(shared.len(), 7);
    for (entry, group, hotspot) in states {
        assert_eq!(entry["shape"].as_str(), Some("default"));
        check_image(entry, group, hotspot);
    }
    let animation = &shared["skill_picked"];
    assert_eq!(animation["shape"].as_str(), Some("default"));
    let frames = animation["frames"].as_array().unwrap();
    assert_eq!(frames.len(), 3);
    for (frame, (group, time)) in frames.iter().zip([(123, 0.05), (124, 0.05), (122, 0.033)]) {
        check_image(frame, group, [0, 0]);
        assert_eq!(frame["time"].as_float(), Some(time));
    }
    for (group, transparent) in [
        (1, 766),
        (2, 563),
        (3, 563),
        (4, 563),
        (5, 563),
        (6, 589),
        (7, 560),
        (122, 394),
        (123, 448),
        (124, 422),
    ] {
        let bytes = fs::read(package.join(format!("program/cursors/{group}.ktx2"))).unwrap();
        let image = texture::read(&bytes).unwrap();
        let info = image.info();
        assert_eq!((info.width, info.height), (32, 32));
        assert_eq!(
            info.payload,
            texture::Payload::Native(texture::PixelFormat::Rgba8)
        );
        assert_eq!(info.color_space, texture::ColorSpace::Srgb);
        assert_eq!(info.metadata.alpha, Some(texture::AlphaHint::Mask));
        let [level] = image.levels() else {
            panic!("expected one cursor texture level");
        };
        let actual = level
            .stored_bytes
            .as_chunks::<4>()
            .0
            .iter()
            .filter(|pixel| **pixel == [0, 0, 0, 0])
            .count();
        assert_eq!(actual, transparent, "T-KOP-100 transparent pixel count");
    }
    println!("PASSED T-KOP-100 cursor map and 10 stock textures");
}

fn check_cloak_plugs(package: &Path, store: &Path, report: &Value) {
    let hash = fs::read_to_string(store.join(concat!(
        "packages/ko1534.base/",
        env!("CARGO_PKG_VERSION"),
        ".manifest"
    )))
    .unwrap()
    .trim()
    .parse()
    .unwrap();
    let manifest = PackageManifest::read(&BlobStore::new(store, Limits::default()), hash).unwrap();
    for entry in manifest.assets() {
        // MESH-020, MESH-045: the pinned engine writes mesh and part format 3 (engine 2e5dd651).
        if matches!(entry.kind, AssetKind::Mesh | AssetKind::Part) {
            assert_eq!(entry.format, 3, "MESH-020 package mesh or part format");
        }
    }
    let (mut plugs, mut simple, mut cloth) = (0, 0, 0);
    for entry in manifest
        .assets()
        .iter()
        .filter(|entry| entry.kind == AssetKind::Plug)
    {
        plugs += 1;
        assert_eq!(entry.format, 3, "MAP-067 package plug format");
        let bytes = fs::read(package.join(entry.id.as_str()))
            .unwrap_or_else(|_| panic!("MAP-067 read converted plug"));
        let info = plug::validate(&bytes).unwrap_or_else(|_| panic!("MAP-067 plug validator"));
        assert_eq!(info.format_version, entry.format);
        if info.cloak {
            let parsed = plug::parse(&bytes).unwrap_or_else(|_| panic!("MAP-067 parse cloak plug"));
            match parsed.cloak.unwrap().model {
                CloakModel::Simple => simple += 1,
                CloakModel::Cloth(model) => {
                    assert_eq!(model.cloth_lods, [0, 1]);
                    cloth += 1;
                }
            }
        }
    }
    assert_eq!(report["source_formats"]["n3cplug"]["converted"], plugs);
    assert_eq!((simple, cloth), (7, 7), "MAP-067 cloak counts by model");
    writeln!(
        io::stdout().lock(),
        "PASSED MESH-020 and MAP-067 (mesh/part format 3 and plug format 3, {simple} simple and {cloth} cloth cloak plugs)"
    )
    .unwrap();
}

fn stock_output() -> tempfile::TempDir {
    let target = env::var_os("CS_CONVERT_TEST_OUTPUT").map_or_else(
        || Path::new(env!("CARGO_MANIFEST_DIR")).join("../../target"),
        std::path::PathBuf::from,
    );
    fs::create_dir_all(&target).unwrap();
    tempfile::tempdir_in(target).unwrap()
}

fn check_looks(
    client: &Path,
    package: &Path,
    report: &Value,
    files: &[PathBuf],
    looks: &LooksTable,
    compiled_rows: usize,
) {
    let index = ClientIndex::build(client).unwrap_or_else(|_| panic!("index stock looks inputs"));
    let [sounds, effects] = ["data/sound.tbl", "data/fx.tbl"]
        .map(|source| Table::read(index.open(source).unwrap()).unwrap().rows);
    let mut paths = BTreeSet::new();
    let mut whole_characters = 0;
    let mut omitted = 0;
    for source in [r"Data\UPC_DefaultLooks.tbl", r"Data\NPC_Looks.tbl"] {
        let file = index
            .open(source)
            .unwrap_or_else(|_| panic!("open stock looks table"));
        let table = Table::read(file).unwrap_or_else(|_| panic!("parse stock looks table"));
        for (id, cells) in table.rows {
            let whole = cells.get(15).and_then(Cell::string_bytes).unwrap();
            let character = if whole.is_empty() {
                // MAP-327: a row whose skeleton column does not name a joint file gets no
                // descriptor and is reported.
                let rig = cells.get(2).and_then(Cell::string_bytes).unwrap_or_default();
                if rig.to_ascii_lowercase().ends_with(b".n3joint") {
                    let character = format!("looks/{id}.cschr");
                    paths.insert(PathBuf::from(&character));
                    Some(character)
                } else {
                    None
                }
            } else {
                whole_characters += 1;
                let path = decode_cp949(whole).unwrap_or_else(|_| panic!("decode whole-character path"));
                let asset = Target::Character
                    .asset_id(&path)
                    .unwrap_or_else(|_| panic!("map whole-character path"));
                package.join(asset.as_str()).is_file().then(|| asset.to_string())
            };
            let row = looks.get(id);
            let Some(character) = character else {
                assert!(row.is_none(), "MAP-327 expected omitted row");
                omitted += 1;
                continue;
            };
            let row = row.expect("MAP-327 expected a looks row");
            assert!(row.character == character, "MAP-327 character link differs");
            let plug = decode_cp949(cells[16].string_bytes().unwrap()).unwrap();
            let plug = Target::EffectPlug
                .asset_id(&plug)
                .ok()
                .filter(|id| package.join(id.as_str()).is_file());
            assert!(
                row.effect_plug == plug.as_ref().map(|id| id.as_str()),
                "MAP-327 effect plug"
            );
            for (column, actual, table) in [
                (23, row.sound_move, &sounds),
                (24, row.sound_attack, &sounds),
                (26, row.sound_struck, &sounds),
                (28, row.sound_death_a, &sounds),
                (29, row.sound_death_b, &sounds),
                (30, row.sound_breathe, &sounds),
                (34, row.death_effect, &effects),
            ] {
                let Cell::I32(key) = cells[column - 1] else {
                    panic!("MAP-327 reference column type");
                };
                let expected = u32::try_from(key)
                    .ok()
                    .filter(|id| *id != 0 && table.contains_key(id));
                assert!(actual == expected, "MAP-327 reference differs in column {column}");
            }
        }
    }
    let actual: BTreeSet<_> = files
        .iter()
        .filter_map(|path| {
            let path = path.strip_prefix("ko1534.base").ok()?;
            (path.starts_with("looks") && path.extension().is_some_and(|ext| ext == "cschr"))
                .then(|| path.to_owned())
        })
        .collect();
    assert!(
        !paths.is_empty() && paths == actual,
        "MAP-327 descriptor inventory differs"
    );
    let counts = &report["looks"];
    assert_eq!(report["looks"]["generated"], paths.len());
    assert_eq!(report["looks"]["whole_character"], whole_characters);
    assert_eq!(counts["skipped_no_descriptor"], omitted);
    assert_eq!(counts["emitted"], compiled_rows);
    assert_eq!(counts["rows"], compiled_rows + omitted);

    let mut failures = std::collections::BTreeMap::new();
    for path in &paths {
        if let Err(reason) = check_looks_descriptor(package, path) {
            *failures.entry(reason).or_insert(0) += 1;
        }
    }
    assert!(
        failures.is_empty(),
        "MAP-327 validator failures by check {failures:?}"
    );
    println!(
        "MAP-327 validated {compiled_rows} compiled rows, {} generated characters and {whole_characters} whole-character sources. {omitted} rows omitted.",
        paths.len(),
    );
}

fn check_looks_descriptor(package: &Path, path: &Path) -> Result<(), &'static str> {
    let read = |path: &Path| fs::read(package.join(path)).map_err(|_| "missing looks asset");
    let character = descriptor::parse(&read(path)?).map_err(|_| "character descriptor")?;
    let skeleton =
        Skeleton::from_slice(&read(Path::new(&character.skeleton))?).map_err(|_| "skeleton validator")?;
    let timeline =
        Timeline::from_slice(&read(Path::new(&character.timeline))?).map_err(|_| "timeline validator")?;
    timeline
        .check_skeleton(&skeleton)
        .map_err(|_| "timeline joint references")?;
    clips::validate(&read(Path::new(&character.clips))?).map_err(|_| "clip table validator")?;
    let parts = character
        .parts
        .iter()
        .map(|(slot, id)| (slot.as_str(), id))
        .chain(character.collision.iter().map(|id| ("collision", id)))
        .map(|(slot, id)| {
            let data = part::read(&read(Path::new(id))?).map_err(|_| "part validator")?;
            Ok((slot, data))
        })
        .collect::<Result<Vec<_>, &'static str>>()?;
    let mut set = descriptor::CharacterSet::new(&character, &skeleton);
    for (slot, data) in &parts {
        set = set.with_part(slot, data);
    }
    if !set.check().is_ok() {
        return Err("CharacterSet joint references");
    }
    Ok(())
}

/// Returns the unused effect inputs, and the unused files `--all` reads but leaves unconverted as MAP-024 defects.
fn check_unused_effect_inputs<'a>(
    client: &Path,
    package: &Path,
    report: &'a Value,
    all: &Path,
) -> (BTreeSet<&'a str>, BTreeSet<String>) {
    let unused: BTreeSet<_> = report["unused_files"]
        .as_array()
        .unwrap()
        .iter()
        .map(|entry| entry.as_str().unwrap())
        .filter(|source| source.starts_with("fx/"))
        .collect();
    let front_omitted = front_omissions(report);
    let output = converter("convert", client, all)
        .args([
            "--jobs",
            "8",
            "--all",
            "--only",
            "texture,n3vmesh,n3pmesh,n3shape",
        ])
        .output()
        .unwrap();
    assert_success(output, "MAP-150 --all conversion");
    let all_report = json_file(&all.join("report.json"));
    let helper_omitted = helper_omissions(&all_report);
    assert_eq!(
        unused_count(&helper_omitted, "dxt"),
        1,
        "MAP-700 omits CmdList_dxt_us"
    );
    assert!(
        helper_omitted
            .iter()
            .any(|path| path.ends_with("/cmdlist_dxt_us.dxt"))
    );
    // CONV-012: `--all` converts every unused file except MAP-700's omissions and the MAP-024 defects it skips.
    let left_out_files = left_out(report);
    let unused_defects: BTreeSet<String> = known_defect_files(&all_report, "MAP-024:")
        .filter(|file| left_out_files.contains(file))
        .map(str::to_owned)
        .collect();
    let converted_with_all: BTreeSet<&str> = left_out_files
        .union(&front_omitted)
        .copied()
        .filter(|file| !helper_omitted.contains(file) && !unused_defects.contains(*file))
        .collect();
    for kind in ["dxt", "tga", "n3vmesh", "n3pmesh", "n3shape"] {
        let default = &report["source_formats"][kind];
        let counts = &all_report["source_formats"][kind];
        let omitted = unused_count(&converted_with_all, kind) as u64;
        assert_eq!(
            counts["found"], default["found"],
            "{kind} source inventory with --all"
        );
        assert_eq!(
            counts["parsed"].as_u64().unwrap(),
            counts["found"].as_u64().unwrap() - unused_count(&helper_omitted, kind) as u64,
            "{kind} parsed with --all"
        );
        assert_eq!(
            counts["converted"],
            default["converted"].as_u64().unwrap() + omitted,
            "{kind} converted with --all"
        );
    }
    // CONV-012: a known defect is reported for the files the default run reads, every one with `--all`.
    for (reason, count) in [
        ("4 negative progressive positions_start fields", 1),
        ("TGA 2.0 image and is unreadable", 4),
        ("missing legacy shape placement fields", 7),
    ] {
        let affected: Vec<_> = known_defect_files(&all_report, reason).collect();
        assert_eq!(affected.len(), count, "known defect {reason:?} with --all");
        assert!(
            known_defect_files(report, reason)
                .eq(affected.into_iter().filter(|file| !left_out_files.contains(file))),
            "known defect {reason:?} warnings must follow the default selection"
        );
    }
    println!(
        "CONV-012 {} unused files are MAP-024 defects --all leaves unconverted",
        unused_defects.len()
    );

    // KTX2 provenance identifies the stock input even when its asset ID had
    // to be escaped or disambiguated.
    let all_package = all.join("ko1534.base");
    let mut added_textures = BTreeSet::new();
    for file in files_under(&all_package).into_iter().filter(|file| {
        file.starts_with("fx")
            && file.extension().is_some_and(|ext| ext == "ktx2")
            && !package.join(file).is_file()
    }) {
        let bytes = fs::read(all_package.join(file)).unwrap();
        let converted = texture::read(&bytes).unwrap();
        let source = converted.info().metadata.source.unwrap();
        let source = source.strip_prefix("cs-convert: ").unwrap();
        assert!(
            added_textures.insert(source.to_owned()),
            "duplicate effect texture source"
        );
    }
    let reported_textures: BTreeSet<_> = unused
        .iter()
        .copied()
        .filter(|source| {
            Path::new(source)
                .extension()
                .is_some_and(|ext| ext == "dxt" || ext == "tga")
        })
        .collect();
    assert!(
        !reported_textures.is_empty(),
        "MAP-150 expected unused effect textures"
    );
    assert!(
        added_textures.iter().map(String::as_str).eq(reported_textures),
        "CONV-012 effect textures added by --all must match the unused list"
    );
    println!(
        "MAP-150 reported and converted {} unused effect textures with --all",
        added_textures.len()
    );

    let output = converter("verify", client, all).output().unwrap();
    let verification: Value = serde_json::from_slice(&output.stdout).unwrap();
    assert_success(output, "CONV-003 verify --all conversion");
    for (check, kind) in [
        ("MAP-100 progressive meshes", "n3pmesh"),
        ("MAP-101 shapes", "n3shape"),
    ] {
        assert_eq!(
            verification["counts"][check],
            all_report["source_formats"][kind]["found"]
        );
    }
    (unused, unused_defects)
}

fn front_omissions(report: &Value) -> BTreeSet<&str> {
    report["front_omitted"]
        .as_array()
        .unwrap()
        .iter()
        .map(|file| file.as_str().unwrap())
        .collect()
}

/// CONV-012: the unused files a default run leaves out: every unused file.
fn left_out(report: &Value) -> BTreeSet<&str> {
    report["unused_files"]
        .as_array()
        .unwrap()
        .iter()
        .map(|file| file.as_str().unwrap())
        .collect()
}

fn helper_omissions(report: &Value) -> BTreeSet<&str> {
    report["helper_omitted"]
        .as_array()
        .unwrap()
        .iter()
        .map(|file| file.as_str().unwrap())
        .collect()
}

fn unused_count(unused: &BTreeSet<&str>, kind: &str) -> usize {
    unused
        .iter()
        .filter(|source| Path::new(source).extension().is_some_and(|ext| ext == kind))
        .count()
}

fn known_defect_files<'a>(report: &'a Value, reason: &'a str) -> impl Iterator<Item = &'a str> {
    report["warnings"]
        .as_array()
        .unwrap()
        .iter()
        .filter(move |warning| {
            warning["class"] == "known_defect" && warning["reason"].as_str().unwrap().contains(reason)
        })
        .map(|warning| warning["file"].as_str().unwrap())
}

/// CONV-012 (Q-1567): the unused characters that would emit no descriptor (MAP-068): those that do not read, and
/// those whose skeleton is absent, does not read or is a legacy one (51b §2.2). Characters are rooted at the looks
/// tables, so the ones nothing names are unused, defective or not. A front-end omission's skeleton (MAP-202) is
/// itself left out, not defective: such a character is counted among the emitting sources it would be without the
/// omission, as before CONV-012.
fn unused_characters_without_descriptor(client: &Path, unused: &BTreeSet<&str>) -> usize {
    use ko_formats::{
        characters::n3chr::Character,
        n3joint::{Layout, Skeleton},
    };
    let index = ClientIndex::build(client).unwrap();
    unused
        .iter()
        .filter(|key| Path::new(key).extension().is_some_and(|ext| ext == "n3chr"))
        .filter(|key| {
            let Some(character) = index.open(key).ok().and_then(|file| Character::read(file).ok()) else {
                return true;
            };
            let Some(skeleton) = index.lookup(&character.skeleton) else {
                return true;
            };
            index
                .open(skeleton.key())
                .ok()
                .and_then(|file| Skeleton::read(file).ok())
                .is_none_or(|skeleton| skeleton.layout == Layout::Legacy)
        })
        .count()
}

fn check_report(
    report: &Value,
    files: &[PathBuf],
    terrain_textures: usize,
    unused: &BTreeSet<&str>,
    unused_defects: &BTreeSet<String>,
    unused_characters: usize,
) {
    // MAP-585 excludes the 67 cached player clan symbols before reading any texture.
    let caches = report["input"]["stock_symbol_caches_skipped"].as_u64().unwrap() as usize;
    assert_eq!(caches, 67);
    for (suffix, found, emitted) in [
        ("dxt", 9872 - caches, 9868 - caches),
        ("gtt", 356, 356),
        ("n3mesh", 14, 14),
        ("n3vmesh", 82, 82),
        ("n3pmesh", 5047, 5047),
        ("n3shape", 484, 484),
        ("n3chr", 216, 206),
        ("n3joint", 222, 211),
        ("n3anim", 194, 194),
        ("n3cpart", 2110, 2110),
        ("n3cskins", 1689, 0),
        ("n3cskin", 156, 156),
        ("n3cplug", 284, 284),
        ("wav", 307, 307),
        ("mp3", 11, 11),
    ] {
        let counts = &report["source_formats"][suffix];
        let omitted = unused_count(unused, suffix);
        let omitted_defects = match suffix {
            // CONV-012 (Q-1567): the unused characters that would emit nothing (formerly one front-end omission).
            "n3chr" => unused_characters,
            "n3joint" => 11,
            "n3cskins" => omitted,
            // CONV-012: unused MAP-024 defects are neither read nor among the emitting sources.
            suffix => unused_defects
                .iter()
                .filter(|file| Path::new(file).extension().is_some_and(|ext| ext == suffix))
                .count(),
        };
        assert_eq!(counts["found"], found, "{suffix} source count");
        assert_eq!(
            counts["parsed"],
            found - omitted,
            "{suffix} parsed or recognized stock defect count"
        );
        assert_eq!(
            counts["converted"],
            emitted - (omitted - omitted_defects),
            "{suffix} emitting source count"
        );
    }
    let formats = &report["source_formats"];
    assert_eq!(
        report["sound"],
        serde_json::json!({"rows": 577, "missing_files": 275, "null_assets": 277}),
        "T-CONV-02 and T-KOP-02 sound table counts"
    );
    assert_eq!(
        files
            .iter()
            .filter(|file| file.extension().is_some_and(|ext| ext == "wav"))
            .count(),
        318 - unused_count(unused, "wav") - unused_count(unused, "mp3"),
        "T-CONV-02 PCM WAV source count"
    );
    assert_eq!(
        formats["bmp"]["converted"].as_u64().unwrap(),
        formats["bmp"]["found"].as_u64().unwrap() - unused_count(unused, "bmp") as u64
    );
    let selected_tga = formats["tga"]["found"].as_u64().unwrap() - unused_count(unused, "tga") as u64;
    assert_eq!(formats["tga"]["parsed"], selected_tga);
    assert_eq!(formats["tga"]["converted"], selected_tga);
    let direct = ["bmp", "tga"]
        .iter()
        .map(|suffix| formats[suffix]["converted"].as_u64().unwrap())
        .sum::<u64>();
    let ktx = files
        .iter()
        .filter(|file| {
            file.extension().is_some_and(|ext| ext == "ktx2")
                && !file.starts_with("ko1534.base/program/cursors")
        })
        .count();
    assert_eq!(
        ktx as u64,
        formats["dxt"]["converted"].as_u64().unwrap()
            + formats["gtt"]["converted"].as_u64().unwrap() * 8
            + direct
            + terrain_textures as u64,
        "texture record count"
    );

    let known = |reason| known_defect_files(report, reason).count();
    assert_eq!(known("bytes past the character"), 0);
    assert_eq!(known("legacy skeleton"), 0);
    // MAP-068: ten stock characters have no available skeleton (216 found, 206 emitting); CONV-012 (Q-1567): the
    // unused ones are not converted, so they do not warn.
    assert_eq!(
        known("character requires an available skeleton"),
        10 - unused_characters
    );
}

fn json_file(path: &Path) -> Value {
    serde_json::from_slice(&fs::read(path).unwrap()).unwrap()
}

fn files_under(root: &Path) -> Vec<PathBuf> {
    let mut pending = vec![root.to_owned()];
    let mut files = Vec::new();
    while let Some(directory) = pending.pop() {
        for entry in fs::read_dir(directory).unwrap() {
            let entry = entry.unwrap();
            let path = entry.path();
            if entry.file_type().unwrap().is_dir() {
                pending.push(path);
            } else {
                files.push(path.strip_prefix(root).unwrap().to_owned());
            }
        }
    }
    files.sort_unstable();
    files
}

fn converter(verb: &str, client: &Path, out: &Path) -> Command {
    let mut command = Command::new(CONVERT);
    command
        .arg(verb)
        .arg("--client")
        .arg(client)
        .arg("--out")
        .arg(out);
    command
}

fn assert_success(output: Output, label: &str) {
    assert!(output.status.success(), "{label} failed with {}", output.status);
}

fn assert_stock_conversion(output: Output, report: &Value, has_program: bool) {
    let errors = report["errors"].as_array().unwrap();
    if has_program {
        assert!(errors.is_empty(), "unexpected stock conversion errors");
        assert_success(output, "full conversion");
    } else {
        assert_eq!(output.status.code(), Some(1), "missing program is a file failure");
        assert_eq!(errors.len(), 1, "only the absent program should fail");
        assert_eq!(errors[0]["file"], CURSOR_PROGRAM);
        assert_eq!(errors[0]["stage"], "read");
    }
}

#[cfg(target_os = "linux")]
#[test]
fn c1_stock_t_conv_04_full_conversion_file_access_trace() {
    use cs_convert::index::{ClientIndex, FileClass, classify_path};

    let Some(client) = env::var_os("CS_KO_CLIENT_DIR") else {
        println!("SKIPPED T-CONV-04 (CS_KO_CLIENT_DIR unset)");
        return;
    };
    let temporary = stock_output();
    let cwd = temporary.path().canonicalize().unwrap();
    let trace = cwd.join("trace.log");
    let out = cwd.join("converted");
    let tracer = env::var_os("CS_C1_STRACE").unwrap_or_else(|| "strace".into());
    let trace_command = || {
        let mut command = Command::new(&tracer);
        command
            .args([
                "-f",
                "-qq",
                "-yy",
                "-xx",
                "-s",
                "65535",
                "-e",
                "trace=open,openat,openat2,execve,execveat,chdir,fchdir",
                "-o",
            ])
            .arg(&trace)
            .current_dir(&cwd);
        command
    };
    match trace_command().args([CONVERT, "--version"]).output() {
        Err(error) if error.kind() == std::io::ErrorKind::NotFound => {
            println!("SKIPPED T-CONV-04 (strace unavailable)");
            return;
        }
        Err(error) => panic!("could not start strace probe: {error}"),
        Ok(probe) if !probe.status.success() => {
            let message = String::from_utf8_lossy(&probe.stderr);
            if message.contains("ptrace")
                && (message.contains("Operation not permitted") || message.contains("Permission denied"))
            {
                println!("SKIPPED T-CONV-04 (sandbox denies ptrace)");
                return;
            }
            panic!("strace probe failed: {message}");
        }
        Ok(_) => {}
    }

    let index = ClientIndex::build(Path::new(&client)).unwrap();
    let output = trace_command()
        .args([CONVERT, "convert", "--jobs", "8", "--client"])
        .arg(index.root())
        .arg("--out")
        .arg(&out)
        .output()
        .unwrap();
    let has_program = index.lookup(CURSOR_PROGRAM).is_some();
    assert_stock_conversion(output, &json_file(&out.join("report.json")), has_program);
    let access = fs::read_to_string(trace).unwrap();
    let mut client_data_accesses = 0;
    let mut cursor_opens = 0;
    let mut forbidden = 0;
    for line in access.lines() {
        let Some((_, call)) = line.split_once(char::is_whitespace) else {
            continue;
        };
        let Some((syscall, args)) = call.trim_start().split_once('(') else {
            continue;
        };
        if matches!(syscall, "chdir" | "fchdir") {
            panic!("traced converter changed working directory");
        }
        if !matches!(syscall, "open" | "openat" | "openat2" | "execve" | "execveat") {
            continue;
        }
        let (prefix, quoted) = args.split_once('"').expect("missing traced pathname");
        let (encoded, flags) = quoted.split_once('"').expect("truncated traced pathname");
        let supplied = hex_path(encoded);
        let absolute = if supplied.is_absolute() {
            supplied
        } else {
            let base = prefix.split_once('<').and_then(|(_, name)| name.split_once('>'));
            if matches!(syscall, "openat" | "openat2" | "execveat") && !prefix.starts_with("AT_FDCWD") {
                assert!(base.is_some(), "strace did not resolve a directory descriptor");
            }
            base.map_or_else(|| cwd.clone(), |(name, _)| hex_path(name))
                .join(supplied)
        };
        let canonical = absolute.canonicalize().ok();
        let mut classes = [Some(absolute.as_path()), canonical.as_deref()]
            .into_iter()
            .flatten()
            .filter_map(|path| path.strip_prefix(index.root()).ok())
            .filter_map(|relative| relative.to_str())
            .map(classify_path);
        if let Some(class) = classes.next() {
            let cursor_path = |path: &Path| {
                path.strip_prefix(index.root())
                    .ok()
                    .and_then(Path::to_str)
                    .is_some_and(|relative| relative.eq_ignore_ascii_case(CURSOR_PROGRAM))
            };
            if cursor_path(&absolute)
                && canonical.as_deref().is_some_and(cursor_path)
                && matches!(syscall, "open" | "openat" | "openat2")
                && flags.contains("O_RDONLY")
                && !["O_WRONLY", "O_RDWR", "O_CREAT", "O_TRUNC"]
                    .iter()
                    .any(|flag| flags.contains(flag))
            {
                cursor_opens += 1;
            } else if class == FileClass::Executable
                || classes.any(|class| class == FileClass::Executable)
                || matches!(syscall, "execve" | "execveat")
            {
                forbidden += 1;
            } else {
                client_data_accesses += 1;
            }
        }
    }
    assert!(client_data_accesses > 0, "trace captured no client data opens");
    assert_eq!(
        cursor_opens,
        usize::from(has_program),
        "T-CONV-04 cursor program opens"
    );
    assert_eq!(forbidden, 0, "T-CONV-04 forbidden client file accesses");
    println!(
        "PASSED T-CONV-04 ({client_data_accesses} client data opens, {cursor_opens} read-only cursor program opens, {forbidden} forbidden executable or library accesses)"
    );
}

#[cfg(target_os = "linux")]
fn hex_path(encoded: &str) -> PathBuf {
    use std::{ffi::OsString, os::unix::ffi::OsStringExt};

    let (chunks, rest) = encoded.as_bytes().as_chunks::<4>();
    assert!(rest.is_empty(), "strace pathname hex escape was truncated");
    let bytes = chunks
        .iter()
        .map(|chunk| {
            assert_eq!(&chunk[..2], b"\\x");
            u8::from_str_radix(std::str::from_utf8(&chunk[2..]).unwrap(), 16).unwrap()
        })
        .collect();
    OsString::from_vec(bytes).into()
}

#[cfg(not(target_os = "linux"))]
#[test]
fn c1_stock_t_conv_04_full_conversion_file_access_trace() {
    println!("SKIPPED T-CONV-04 (Linux strace required)");
}

/// MAP-408: the character page's lines, titles and raise buttons, with every text they name present.
fn map_408_status_page(package: &Path) {
    // Profile keys are global; the converter writes these rows beside the other MAP-40x values.
    let rows: toml::Table = toml::from_slice(&fs::read(package.join("profile/iwn.toml")).unwrap()).unwrap();
    let status = &rows["status"];
    let ko: toml::Table = toml::from_slice(&fs::read(package.join("strings/en/ko.toml")).unwrap()).unwrap();
    let lines = status["lines"].as_array().unwrap();
    assert_eq!(lines.len(), 21);
    let mut texts = Vec::new();
    for line in lines {
        match &line["text"] {
            toml::Value::String(text) => texts.push(text.as_str()),
            toml::Value::Array(rules) => {
                texts.extend(rules.iter().map(|rule| rule["text"].as_str().unwrap()))
            }
            other => panic!("unexpected status text {other:?}"),
        }
    }
    let titles = status["titles"].as_array().unwrap();
    assert_eq!(titles.len(), 6);
    texts.extend(titles.iter().map(|title| title["tooltip"].as_str().unwrap()));
    for text in texts {
        assert!(ko.contains_key(text), "{text} is not written");
    }
    let raise: Vec<_> = status["raise"]
        .as_array()
        .unwrap()
        .iter()
        .map(|r| r["stat"].as_str().unwrap())
        .collect();
    assert_eq!(raise, ["str", "sta", "dex", "int", "cha"]);
    assert_eq!(
        ko["ko.status.str.raised"].as_str(),
        Some("{stat.str.base}(+{stat.str.bonus})")
    );
}

/// MAP-122 (Q-1034, Q-1087): only the stock hot-key bar, state bar, chat, message, party and familiar hot-key
/// windows pass Escape on; MAP-541's party anchor (Q-1095) and the talk window's centring (Q-1150).
fn map_122_passes_escape(package: &Path) {
    let windows: toml::Table =
        toml::from_slice(&fs::read(package.join("profile/ui/windows.toml")).unwrap()).unwrap();
    let passing: Vec<&str> = windows
        .iter()
        .filter(|(_, window)| {
            window
                .get("styles")
                .and_then(toml::Value::as_array)
                .is_some_and(|styles| styles.iter().any(|style| style.as_str() == Some("passes_escape")))
        })
        .map(|(name, _)| name.as_str())
        .collect();
    assert_eq!(
        passing,
        ["chat", "familiar_bar", "hotkeys", "hp_bar", "info_box", "party"]
    );
    assert_eq!(
        windows["party"]["place"]["anchor"]["edge"].as_str(),
        Some("top-right")
    );
    assert_eq!(windows["npc_dialogue"]["place"].as_str(), Some("centre"));
}

/// MAP-203's π − θ slot headings (Q-1040, KOP-076) and MAP-352/353's base animation bindings.
fn map_203_and_map_352_slots_and_bindings(package: &Path) {
    let scene: toml::Table =
        toml::from_slice(&fs::read(package.join("profile/front/scenes/ka.toml")).unwrap()).unwrap();
    let mut headings = Vec::new();
    let mut create = Vec::new();
    fn walk(value: &toml::Value, headings: &mut Vec<f64>, create: &mut Vec<f64>) {
        match value {
            toml::Value::Table(table) => {
                if let Some(heading) = table.get("heading").and_then(toml::Value::as_float) {
                    headings.push(heading);
                }
                if let Some(heading) = table.get("create_heading").and_then(toml::Value::as_float) {
                    create.push(heading);
                }
                table.values().for_each(|value| walk(value, headings, create));
            }
            toml::Value::Array(values) => values.iter().for_each(|value| walk(value, headings, create)),
            _ => {}
        }
    }
    walk(&toml::Value::Table(scene), &mut headings, &mut create);
    for (actual, expected) in headings.iter().zip([0.0, 1.2217, 5.1487]) {
        assert!((actual - expected).abs() < 1e-3, "heading {actual} != {expected}");
    }
    for (actual, expected) in create.iter().zip([5.7072, 0.6458, 4.4855]) {
        assert!(
            (actual - expected).abs() < 1e-3,
            "create heading {actual} != {expected}"
        );
    }
    assert_eq!((headings.len(), create.len()), (3, 3));

    let bindings: toml::Table =
        toml::from_slice(&fs::read(package.join("profile/entities/bindings.toml")).unwrap()).unwrap();
    let rows = bindings["binding"].as_array().unwrap();
    let find = |kind: &str, action: &str, weapon: &str| {
        rows.iter()
            .find(|row| {
                row["kind"]
                    .as_array()
                    .unwrap()
                    .iter()
                    .any(|k| k.as_str() == Some(kind))
                    && row["action"].as_str() == Some(action)
                    && row.get("weapon").and_then(toml::Value::as_str).unwrap_or("none") == weapon
            })
            .map(|row| {
                row["clips"]
                    .as_array()
                    .unwrap()
                    .iter()
                    .map(|c| c.as_integer().unwrap())
                    .collect::<Vec<_>>()
            })
    };
    assert_eq!(find("player", "walk", "none"), Some(vec![1]));
    assert_eq!(find("player", "run", "none"), Some(vec![2]));
    // Q-1051 (MAP-352): the player stands in clip 0 whatever it holds; the weapon stance is `stance_idle`.
    assert_eq!(find("player", "idle", "none"), Some(vec![0]));
    assert_eq!(find("player", "idle", "sword_1h"), None);
    assert_eq!(find("player", "stance_idle", "sword_1h"), Some(vec![32]));
    assert_eq!(find("player", "attack", "shield"), Some(vec![99, 100]));
    assert_eq!(find("player", "die", "none"), Some(vec![8, 9, 10]));
    assert_eq!(find("npc", "walk", "none"), Some(vec![1]));
    // Q-1055: the death variant selects 10 or the knock-down 11.
    assert_eq!(find("monster", "die", "none"), Some(vec![10, 11, 11]));
    // Q-1051, Q-1052, Q-1056: stance B of heavy swords; transformed players use the NPC fidget.
    assert_eq!(find("player", "stance_idle", "sword_1h_heavy"), Some(vec![35]));
    assert_eq!(find("form", "idle", "none"), Some(vec![0, 12, 13, 14, 15]));
    assert_eq!(find("npc", "talk", "none"), Some(vec![12, 13, 14, 15]));
}

/// MAP-410: the tooltip rows' texts are all written, and the aliases carry the tooltip's field names.
fn map_410_tooltip_rows(package: &Path) {
    let tooltip: toml::Table =
        toml::from_slice(&fs::read(package.join("profile/tooltip.toml")).unwrap()).unwrap();
    let ko: toml::Table = toml::from_slice(&fs::read(package.join("strings/en/ko.toml")).unwrap()).unwrap();
    let lines = tooltip["lines"].as_array().unwrap();
    assert!(lines.len() > 100, "{} tooltip rows", lines.len());
    for line in lines {
        let text = line.get("text").and_then(toml::Value::as_str).unwrap_or_default();
        if text.starts_with("ko.") {
            assert!(ko.contains_key(text), "{text} is not written");
        }
    }
    let defence = ko["ko.tooltip.4526"].as_str().unwrap();
    assert!(
        defence.contains("{defence}") || defence.contains("{defence:int}"),
        "{defence}"
    );
    assert!(
        ko["ko.tooltip.4523"]
            .as_str()
            .unwrap()
            .contains("{buy_price:int:grouped}")
    );
    assert!(
        ko["ko.tooltip.10737"]
            .as_str()
            .unwrap()
            .contains("{expires_in:time}")
    );
    // MAP-410 and KOP-127 (Q-1580): the rule rows are the 51m line parts, in tooltip order; line 34 is not written.
    let parts: Vec<&str> = lines
        .iter()
        .filter(|line| line.get("rule").and_then(toml::Value::as_bool) == Some(true))
        .map(|line| line.get("part").and_then(toml::Value::as_str).unwrap_or_default())
        .collect();
    let expected = [
        6, 7, 9, 10, 11, 14, 15, 16, 17, 19, 20, 21, 22, 23, 24, 25, 28, 35,
    ]
    .map(|n| format!("line{n}"));
    assert_eq!(parts, expected, "tooltip rule parts");
}
