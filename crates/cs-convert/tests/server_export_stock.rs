//! T-SVD-09 package acceptance for an operator's read-only export.

mod pack_support;

use std::{
    collections::{BTreeMap, BTreeSet},
    env, fs,
    path::{Path, PathBuf},
    process::Command,
};

/// T-SVD-09 (Q-1623): the MAP-553 object-NPC spawns, counted apart from the 799 `K_NPCPOS` spawns: 91 on the
/// stock data.
const OBJECT_NPC_SPAWNS: u64 = 91;

fn main() {
    let Some(server) = env::var_os("CS_KO_SERVER_DIR") else {
        println!("SKIPPED: CS_KO_SERVER_DIR unset");
        return;
    };
    let client = env::var_os("CS_KO_CLIENT_DIR").expect("T-SVD-09 needs the stock client");
    let has_program = cs_convert::index::ClientIndex::build(Path::new(&client))
        .unwrap()
        .lookup("knightonline.exe")
        .is_some();
    let temp = match env::var_os("CS_CONVERT_TEST_OUTPUT") {
        Some(root) => tempfile::tempdir_in(root),
        None => tempfile::tempdir(),
    }
    .unwrap();
    let run = |jobs: &str, out: &Path| {
        let converted = Command::new(env!("CARGO_BIN_EXE_cs-convert"))
            .args(["convert", "--client"])
            .arg(&client)
            .arg("--server")
            .arg(&server)
            .arg("--out")
            .arg(out)
            .args(["--jobs", jobs])
            .output()
            .unwrap();
        let report = fs::read(out.join("report.json")).unwrap_or_else(|error| {
            panic!(
                "no conversion report ({error}): {}",
                String::from_utf8_lossy(&converted.stderr)
            )
        });
        let parsed: serde_json::Value = serde_json::from_slice(&report).unwrap();
        let errors = parsed["errors"].as_array().unwrap();
        // As in `c1_stock`'s T-CONV-04: with the stock cursor program present the conversion must succeed; a client
        // copy without it may fail on that one file only (MAP-129).
        if has_program {
            assert!(
                converted.status.success(),
                "conversion failed with {}",
                converted.status
            );
            assert!(errors.is_empty(), "conversion reported errors");
        } else {
            assert_eq!(
                converted.status.code(),
                Some(1),
                "missing program is a file failure"
            );
            assert_eq!(errors.len(), 1, "only the missing cursor program is allowed");
            assert_eq!(errors[0]["file"], "knightonline.exe");
            assert_eq!(errors[0]["stage"], "read");
            assert_eq!(errors[0]["reason"], "MAP-129: stock cursor program missing");
        }
        report
    };
    let one = temp.path().join("one");
    let eight = temp.path().join("eight");
    let report = run("1", &one);
    assert!(
        report == run("8", &eight),
        "conversion reports differ by job count"
    );
    let report: serde_json::Value = serde_json::from_slice(&report).unwrap();
    println!("helper rows by table: {}", report["helper_rows"]);
    // MAP-330 (server half) and MAP-334: every export item number and NPC weapon is resolved and the unknown ones
    // listed; client and server values are compared for information. Ids and counts only.
    // MAP-322 (Q-1527): shop group 231 is never bought. The report counts the export's group-231 numbers and the
    // converted base items flagged for them (none of the stock group's items is in the client's base table).
    let group = report["items"]["unsellable_group_export_items"].as_u64().unwrap();
    let flagged = report["items"]["unsellable_group_items"].as_u64().unwrap();
    println!("MAP-322 group 231: {group} export items, {flagged} converted base items no_sell");
    assert_eq!(group, 4491, "MAP-322 group 231 export items (Q-1527)");
    assert!(flagged <= group);
    let resolution = &report["server"]["item_resolution"];
    let item_rows = report["server"]["counts"]["ITEM"]["kept_rows"].as_u64().unwrap();
    assert_eq!(
        resolution["read"]["ITEM.Num"].as_u64(),
        Some(item_rows),
        "MAP-330 every ITEM number"
    );
    for (source, read) in resolution["read"].as_object().unwrap() {
        let unknown = resolution["unknown"][source].as_array().map_or(0, Vec::len);
        println!(
            "MAP-330 {source}: {read} numbers read, {unknown} unknown {}",
            resolution["unknown_reasons"][source]
        );
    }
    for (field, comparison) in resolution["client_server"].as_object().unwrap() {
        println!(
            "MAP-334 {field}: {} compared, {} differ (information only)",
            comparison["compared"],
            comparison["differing"].as_array().unwrap().len()
        );
    }
    for (label, records, field) in [
        ("converter", &report["warnings"], "class"),
        ("server export", &report["server"]["findings"], "severity"),
    ] {
        let mut counts = BTreeMap::new();
        for warning in records.as_array().into_iter().flatten() {
            if let Some(class) = warning[field].as_str() {
                *counts.entry(class).or_insert(0) += 1;
            }
        }
        println!("{label} counts by class: {counts:?}");
    }
    let counts = &report["server"]["counts"];
    assert_eq!(counts["K_MONSTER"]["input_rows"], 1426);
    assert_eq!(counts["K_MONSTER"]["kept_rows"], 732);
    assert_eq!(counts["K_NPC"]["kept_rows"], 536);
    assert_eq!(counts["ZONE_INFO"]["input_rows"], 30);
    let zones = &report["server"]["zones"];
    assert_eq!(zones["smd_parsed"], 19);
    assert_eq!(zones["smd_failed"], 0);
    assert_eq!(zones["spawns_input_rows"], 799);
    // T-SVD-09 (Q-1623): 799 `K_NPCPOS` spawns; the object NPCs are counted apart.
    assert_eq!(zones["spawns_emitted"], 799);
    assert_eq!(zones["object_npc_spawns"], OBJECT_NPC_SPAWNS);
    assert_eq!(zones["ground_comparisons"].as_object().unwrap().len(), 22);
    assert_eq!(
        counts["K_MONSTER"]["input_rows"].as_u64().unwrap()
            - counts["K_MONSTER"]["kept_rows"].as_u64().unwrap(),
        694
    );
    let differing_ids: BTreeSet<_> = report["server"]["findings"]
        .as_array()
        .unwrap()
        .iter()
        .filter(|finding| {
            Path::new(finding["file"].as_str().unwrap())
                .file_stem()
                .is_some_and(|stem| stem.eq_ignore_ascii_case("K_MONSTER"))
        })
        .filter_map(|finding| {
            let (key, detail) = finding["reason"]
                .as_str()?
                .strip_prefix("duplicate key ")?
                .split_once(':')?;
            detail.contains("differing columns:").then_some(key)
        })
        .collect();
    // T-SVD-09 (Q-896): 694 ids have two rows and 609 of them differ.
    assert_eq!(differing_ids.len(), 609);

    let one_pack = one.join("ko1534.base");
    assert_kop_values(&one_pack);
    assert_still_spawn_headings(&one_pack);
    assert_no_war_extras(&one_pack);
    assert_war_map_show(&one_pack);
    let descriptor: toml::Table =
        toml::from_str(&fs::read_to_string(one_pack.join("package.toml")).unwrap()).unwrap();
    for (role, file) in [
        ("both", "profile/quests_party.toml"),
        ("server", "profile/world/quests_party.toml"),
    ] {
        assert!(one_pack.join(file).is_file());
        assert!(
            descriptor["roles"][role]
                .as_array()
                .unwrap()
                .iter()
                .any(|path| path.as_str() == Some(file))
        );
    }
    for name in [
        "shops",
        "shop_items",
        "drop_tables",
        "drop_entries",
        "service_recipes",
        "npc_menus",
        "item_services",
        "inventory_areas",
        "form_choices",
    ] {
        assert!(one_pack.join(format!("tables/{name}.toml")).is_file(), "{name}");
    }
    assert_recipe_branches(&one_pack);
    for name in ["npc_menus", "item_services", "service_recipes"] {
        assert!(report["server"]["tables_waiting"].get(name).is_none(), "{name}");
    }
    for (table, count) in [
        ("npc_templates", 1268),
        ("npc_combat", 1268),
        ("ko/server_zone", 22),
        ("respawn_points", 40), // Q-377: two per converted zone other than 30 with a START_POSITION row
        ("levels", 80),
        ("ko/coefficient", 24),
        ("ko/item_combat", 216_637),
        ("ko/monster_item", 225),
    ] {
        let path = one_pack.join(format!("tables/{table}.toml"));
        let data: toml::Table = toml::from_str(&fs::read_to_string(path).unwrap()).unwrap();
        let rows = data["row"].as_array().unwrap();
        assert_eq!(rows.len(), count, "{table}");
        if table == "levels" {
            // T-SVD-09 (MAP-259, Q-1331): the client's 1534 curve. Level 1 needs 50, so a new character reaches
            // level 2 at 50 experience; level 6 needs 929, so its death to an ordinary NPC costs 929 / 20 = 46 by
            // KOP-068; level 80 holds 2,141,236,485.
            let experience = |level: i64| {
                rows.iter()
                    .find(|row| row["level"].as_integer() == Some(level))
                    .and_then(|row| row["experience"].as_integer())
                    .unwrap()
            };
            assert_eq!(experience(1), 50, "level 1");
            assert_eq!(experience(6), 929, "level 6");
            assert_eq!(
                experience(6) / 20,
                46,
                "KOP-068 ordinary NPC death loss at level 6"
            );
            assert_eq!(experience(80), 2_141_236_485, "level 80");
            // The report lists levels 1-69 as differing (MAP-259).
            let differing: Vec<_> = report["server"]["level_curve"]["differing"]
                .as_array()
                .unwrap()
                .iter()
                .map(|row| row["level"].as_i64().unwrap())
                .collect();
            assert_eq!(
                differing,
                (1..=69).collect::<Vec<_>>(),
                "MAP-259 differing levels"
            );
            println!(
                "MAP-259 level curve: {} client levels, {} export levels, {} differing",
                report["server"]["level_curve"]["client_levels"],
                report["server"]["level_curve"]["export_levels"],
                differing.len()
            );
        }
        if table == "ko/server_zone" {
            for row in rows {
                let zone = row["server_zone"].as_integer().unwrap();
                assert!(!matches!(zone, 40..=44 | 85 | 86 | 91), "stock zone {zone}");
            }
        }
        if table == "respawn_points" {
            let actual: BTreeSet<_> = rows
                .iter()
                .map(|row| {
                    (
                        row["zone"].as_integer().unwrap(),
                        row["nation"].as_integer().unwrap(),
                    )
                })
                .collect();
            // Q-377: both nations of each converted zone other than 30 with a START_POSITION row (20 zones).
            let export = ko_formats::server_export::ServerExport::open(Path::new(&server), None).unwrap();
            let starts = &export.tables["START_POSITION"];
            let start_zones: BTreeSet<_> = starts
                .rows
                .iter()
                .map(|row| match starts.cell(row, "ZoneID") {
                    Some(ko_formats::server_export::Cell::Integer(zone)) => i64::from(*zone),
                    other => panic!("START_POSITION ZoneID {other:?}"),
                })
                .collect();
            let server_zones = toml::from_str::<toml::Table>(
                &fs::read_to_string(one_pack.join("tables/ko/server_zone.toml")).unwrap(),
            )
            .unwrap();
            let zones: BTreeSet<_> = server_zones["row"]
                .as_array()
                .unwrap()
                .iter()
                .filter(|row| {
                    let stock = row["server_zone"].as_integer().unwrap();
                    stock != 30 && start_zones.contains(&stock)
                })
                .map(|row| row["zone"].as_integer().unwrap())
                .collect();
            assert_eq!(zones.len(), 20);
            let expected: BTreeSet<_> = zones
                .into_iter()
                .flat_map(|zone| [(zone, 1), (zone, 2)])
                .collect();
            assert_eq!(actual, expected);
        }
    }
    // MAP-480 and MAP-507. This branch is reached only with the real server export.
    assert_eq!(counts["MAGIC_TYPE3"]["kept_rows"], 750);
    let skills: toml::Table =
        toml::from_str(&fs::read_to_string(one_pack.join("tables/skills.toml")).unwrap()).unwrap();
    assert!(skills["row"].as_array().unwrap().len() > 1000);
    // MAP-488 (Q-1023): the familiar and guard skills stay castable untransformed; siege-machine skills never are.
    for row in skills["row"].as_array().unwrap() {
        let id = row["id"].as_integer().unwrap();
        let no_form = row.get("no_form").and_then(toml::Value::as_bool) == Some(true);
        let forms = row
            .get("forms")
            .and_then(toml::Value::as_array)
            .map_or(0, Vec::len);
        if matches!(id, 500_117 | 500_118 | 502_001) {
            assert!(no_form || forms == 0, "skill {id} is castable untransformed");
        }
        if row.get("zones").is_some() {
            assert!(!no_form, "siege-machine skill {id} needs its machine");
        }
    }
    let effects: toml::Table =
        toml::from_str(&fs::read_to_string(one_pack.join("tables/skill_effects.toml")).unwrap()).unwrap();
    let effects = effects["row"].as_array().unwrap();
    for kind in ["resurrect", "warp"] {
        assert!(effects.iter().any(|row| row["kind"].as_str() == Some(kind)));
    }
    // MAP-740 and T-KOP-73. Check the released-input inventory without logging row contents.
    let c7 = &report["server"]["c7_rows"];
    for (key, count) in [
        ("familiar_kinds", 29),
        ("guard_kinds", 4),
        ("familiar_skills", 30),
        ("guard_summons", 12),
        ("familiar_recipes", 3),
    ] {
        assert_eq!(c7[key].as_u64(), Some(count), "{key}");
        println!("rows {key} {count}");
    }
    // MAP-596/635/722/884 aggregate conversion statistics.
    for name in [
        "clan_cloaks",
        "clan_duties",
        "clan_tiers",
        "rankings",
        "hostility",
        "hostility_areas",
        "nation_homes",
        "clan_cloak_prices",
        "war_objectives",
        "board_sections",
        "timer_kinds",
        "war_waves",
    ] {
        let data: toml::Table =
            toml::from_str(&fs::read_to_string(one_pack.join(format!("tables/{name}.toml"))).unwrap())
                .unwrap();
        println!("rows {name} {}", data["row"].as_array().unwrap().len());
    }
    let mut classes = BTreeMap::new();
    for finding in report["server"]["c6_findings"].as_array().unwrap() {
        if finding["severity"] == "warning" {
            let reason = finding["reason"].as_str().unwrap();
            let class = reason.split_once(':').map_or("other", |(class, _)| {
                if class.starts_with("MAP-") { class } else { "other" }
            });
            *classes.entry(class).or_insert(0) += 1;
        }
    }
    for (class, count) in classes {
        println!("warnings {class} {count}");
    }
    let server = &report["server"];
    let client_tables = server["c6_client_rows"].as_object().unwrap();
    let quests = server["quest_helper_rows"].as_object().unwrap().len();
    let variants: u64 = server["quest_variants"]
        .as_object()
        .unwrap()
        .values()
        .filter_map(serde_json::Value::as_u64)
        .sum();
    let events: u64 = zones["event_counts"]
        .as_object()
        .unwrap()
        .values()
        .filter_map(serde_json::Value::as_u64)
        .sum();
    let warnings = server["findings"]
        .as_array()
        .unwrap()
        .iter()
        .filter(|row| row["severity"] == "warning")
        .fold(BTreeMap::new(), |mut counts, row| {
            let class = row["reason"]
                .as_str()
                .and_then(|reason| reason.split_ascii_whitespace().next())
                .filter(|class| class.starts_with("MAP-"))
                .unwrap_or("export_or_server_other");
            *counts.entry(class).or_insert(0_usize) += 1;
            counts
        });
    let zone_warnings = zones["warnings"].as_array().unwrap().len();
    let other_tables: BTreeMap<_, _> = ["quest_scripts", "schedules", "ko/coupon_serials"]
        .into_iter()
        .map(|name| {
            let table: toml::Table =
                toml::from_slice(&fs::read(one_pack.join(format!("tables/{name}.toml"))).unwrap()).unwrap();
            (name, table["row"].as_array().unwrap().len())
        })
        .collect();
    println!(
        "server counts: quests={quests}, steps={quests}, variants={variants}, events={events}, client_tables={client_tables:?}, other_tables={other_tables:?}, server_warnings={warnings:?}, zone_warnings={zone_warnings}"
    );
    let eight_pack = eight.join("ko1534.base");
    compare_directory(&one_pack, &eight_pack);
    let pack = env::var_os("CS_C1_PACK_BIN")
        .map(PathBuf::from)
        .unwrap_or_else(|| {
            pack_support::pinned_pack(
                &Path::new(env!("CARGO_MANIFEST_DIR"))
                    .join("../..")
                    .canonicalize()
                    .unwrap(),
            )
        });
    let one_store = temp.path().join("store-one");
    let eight_store = temp.path().join("store-eight");
    for (package, store) in [(&one_pack, &one_store), (&eight_pack, &eight_store)] {
        let output = Command::new(&pack)
            .arg("build")
            .arg(package)
            .arg("--out")
            .arg(store)
            .output()
            .unwrap();
        assert!(
            output.status.success(),
            "{}",
            String::from_utf8_lossy(&output.stderr)
        );
    }
    let output = Command::new(pack)
        .args([
            "release",
            "--realm",
            "server-test",
            "--channel",
            "server-test",
            "--number",
            "1",
            "--created",
            "2000-01-01T00:00:00Z",
            "--package",
            concat!("ko1534.base@", env!("CARGO_PKG_VERSION")),
            "--out",
        ])
        .arg(temp.path().join("store-one"))
        .output()
        .unwrap();
    assert!(
        output.status.success(),
        "{}",
        String::from_utf8_lossy(&output.stderr)
    );
    println!("PASSED T-SVD-09 integrated package");
}

/// MAP-255 (Q-1574, 51k §1.4): the stock direction byte is 0 everywhere, so the 15 spawns whose looks don't turn
/// face stock yaw 0 (π): 5 in zone 210 (board, slot machine and statue objects) and 10 in
/// zones 10 and 20 (stationary guard and siege objects). Every other spawn stays random. Counts only.
fn assert_still_spawn_headings(package: &Path) {
    use cs_formats::zone_server::{SpawnHeading, ZoneServer};

    let mut turned = BTreeMap::new();
    for entry in fs::read_dir(package.join("zones")).unwrap() {
        let path = entry.unwrap().path();
        if path.extension().is_none_or(|extension| extension != "cszsrv") {
            continue;
        }
        let zone: u16 = path.file_stem().unwrap().to_str().unwrap().parse().unwrap();
        let server: ZoneServer = toml::from_str(&fs::read_to_string(&path).unwrap()).unwrap();
        // MAP-553's object NPCs (Q-1610) all face π and stand at a `position`; only K_NPCPOS spawns count here.
        for spawn in server.spawns.iter().filter(|spawn| spawn.position.is_none()) {
            if let SpawnHeading::Radians(heading) = spawn.heading {
                assert_eq!(
                    heading,
                    std::f32::consts::PI,
                    "zone {zone} template {}",
                    spawn.template
                );
                *turned.entry(zone).or_insert(0) += 1;
            }
        }
    }
    println!("MAP-255 (Q-1574) spawns at stock yaw 0 by zone: {turned:?}");
    assert_eq!(turned.values().sum::<usize>(), 15, "MAP-255 still spawns");
    assert_eq!(turned.get(&210), Some(&5), "MAP-255 still spawns in zone 210");
    assert_eq!(
        turned.get(&10).unwrap_or(&0) + turned.get(&20).unwrap_or(&0),
        10,
        "MAP-255 still spawns in zones 10 and 20"
    );
}

fn assert_kop_values(package: &Path) {
    let source = cs_convert::verify::authoring_source(package).unwrap();
    let items = cs_convert::verify::load_authoring_item_profile(&source, package).unwrap();
    let profile = items.profile();
    let schema = cs_profile::engine::profile_schema().unwrap();
    let expected: toml::Table = toml::from_str(
        r#"
"ui.slider_classic_offset" = true
"ui.ime_inline" = false
"characters.start" = [
  { nation = 1, zone = 210, position = [817, -511] },
  { nation = 2, zone = 210, position = [817, -511] },
]
"characters.delete" = false
"hud.target.marker" = "misc/co_targetsymbol.shape.glb"
"entities.fade_in" = 0
"entities.fade_out" = 0
"entities.load_fade" = 0
"entities.die_max" = 60
"entities.corpse.remain" = 20
"lod.thresholds" = [[6, 18, 32, 128], [4, 12, 21, 85], [2.66, 8, 14.21, 56.8], [1.77, 5.33, 9.48, 37.9]]
"lod.crowding" = [30, 60, 100]
"emote.allowed" = [1, 2, 3, 11, 12, 13]
"iwn.status.tabs" = [
  { control = "Btn_State", active = "Btn_State_active", window = "status_page" },
  { control = "Btn_Friends", active = "Btn_Friends_active", window = "friends" },
]
"npc.move_on_failed_chase" = true
"npc.reserve_chase_slots" = true
"level.single_step" = true
"level.cap_at_row" = true
"level.skip_pending_rewards" = true
"clan_battle.zones" = [480]
"clan_battle.mode" = "move"
"points.min" = 0
"points.max" = 4294967295
"duel.mode" = "move"
"arena.rooms" = 16
"arena.group_size" = 16
"report.charge_max" = 30
"report.consents" = 3
"report.flag_days" = 7
"wkc.strip.styles" = ["premium", "quest", "notice"]
"wkc.strip.foldable" = ["notice"]
"wkc.strip.fold_carriers" = ["quest"]
"wkc.titles" = []
"iwn.menu.detail_box" = true
"sale_board.enabled" = false
"sale_board.anywhere" = false
"sale_board.posts" = 500
"sale_board.title_max" = 20
"sale_board.memo_max" = 40
"sale_board.price_max" = 99999999
"sale_board.per_character" = 0
"sale_board.gm_level" = 2
"sale_board.lifetime" = 36000
"sale_board.sweep" = 300
"blc.board.select_colour" = 0xff00ff00
"blc.board.refresh_interval" = 3
"blc.board.price_digits" = 8
"blc.board.fail_colour" = 0xffff0000
"blc.board.wait" = 10
"wkc.cloak.turn_step" = 10
"wkc.cloak.turn_start" = -20
"ixc.preview.start_angle" = -40
"hud.plate.clan_min_grade" = 1
"clans.line_needs_symbol" = false
"menu.open_when" = "!hostile"
"nqp.party.recruit_at" = 2
"quests.npc_list_done" = false
"quests.offer_requires" = { quest = 500, status = "done" }
"wkc.cloak.select_colour" = 0xff00ff00
"clans.invite_timeout" = 30
"clans.list_interval" = 2
"clans.chat_scope" = "world"
"clans.donate_interval" = 5
"clans.method_interval" = 5
"clans.points.line_colour" = 0xffffffff
"clans.points.list_colour" = 0xff00ff00
"clans.donations_all" = false
"mail.capacity" = 20
"mail.money_max" = 100000000
"mail.cross_nation" = true
"mail.dead_can_send" = false
"mail.daily_max" = 50
"mail.interval" = 5
"mail.unread_days" = 7
"mail.read_extends" = false
"mail.returned_days" = 7
"mail.system_days" = 30
"mail.system_over_capacity" = true
"mail.delete_when_empty" = true
"mail.delete_with_contents" = false
"#,
    )
    .unwrap();
    for (key, value) in expected {
        let entry = schema
            .entry(&key)
            .unwrap_or_else(|| panic!("missing schema for {key}"));
        assert!(
            matches!(profile.origin(&key), Some(cs_profile::Origin::File(_))),
            "{key}"
        );
        assert_eq!(
            profile.get(&key),
            Some(&entry.ty.from_toml(&value).unwrap()),
            "{key}"
        );
    }
}

/// Q-1192 and Q-1193: no map vote and no war loading variant are written.
fn assert_no_war_extras(package: &Path) {
    let read =
        |file: &str| -> toml::Table { toml::from_slice(&fs::read(package.join(file)).unwrap()).unwrap() };
    let loading = read("profile/front/loading.toml");
    assert!(
        loading["variants"]
            .as_array()
            .unwrap()
            .iter()
            .all(|variant| variant.get("when").is_none()),
        "MAP-640 war loading variant"
    );
    let war = read("profile/war.toml");
    assert!(
        war.get("ruler").and_then(|ruler| ruler.get("map_vote")).is_none(),
        "KOP-235 map vote"
    );
}

/// MAP-639 (Q-1913): the minimap war row shows the settled controls, and every war row's `show` names each hidden
/// control on the way to its `full_view`, `group`, `toggle`, `totals` and `scores` controls in every converted layout
/// of its window (the client itself shows `totals`, `scores` and the minimap's `full_view`). Each of those paths
/// resolves in every layout (Q-1916, Q-1917). Prints windows, control paths and counts only.
fn assert_war_map_show(package: &Path) {
    let read =
        |file: &str| -> toml::Table { toml::from_slice(&fs::read(package.join(file)).unwrap()).unwrap() };
    let wkc = read("profile/wkc.toml");
    let registry = read(cs_formats::layout::registry::ASSET_ID);
    let rows = wkc["wkc"]["war_map"].as_array().unwrap();
    let strings = |value: Option<&toml::Value>| -> Vec<String> {
        match value {
            Some(toml::Value::String(path)) => vec![path.clone()],
            Some(toml::Value::Table(paths)) => paths
                .values()
                .filter_map(|v| v.as_str().map(str::to_owned))
                .collect(),
            Some(toml::Value::Array(paths)) => paths
                .iter()
                .filter_map(|v| v.as_str().map(str::to_owned))
                .collect(),
            _ => Vec::new(),
        }
    };
    let minimap = rows
        .iter()
        .find(|row| row["window"].as_str() == Some("minimap"))
        .expect("MAP-639 minimap war row");
    assert_eq!(
        strings(minimap.get("show")),
        ["Group_MiniMap/Group_WarMap", "Group_Toggle", "Btn_WarMap"],
        "MAP-639 minimap show (Q-1913)"
    );
    for row in rows {
        let window = row["window"].as_str().unwrap();
        let show: Vec<String> = strings(row.get("show"))
            .iter()
            .map(|name| name.to_lowercase())
            .collect();
        let entry = &registry[window];
        let mut layouts = strings(entry.get("layout"));
        for variant in entry
            .get("place")
            .and_then(|place| place.get("by_width"))
            .and_then(toml::Value::as_array)
            .into_iter()
            .flatten()
        {
            layouts.extend(strings(variant.get("layout")));
        }
        assert!(!layouts.is_empty(), "{window} has converted layouts");
        let (mut checked, mut unresolved) = (0, 0);
        for id in &layouts {
            let layout = cs_formats::layout::read(&fs::read(package.join(id)).unwrap()).unwrap();
            for key in ["full_view", "group", "toggle", "totals", "scores"] {
                let shown_by_client =
                    matches!(key, "totals" | "scores") || (key == "full_view" && window == "minimap");
                for path in strings(row.get(key)) {
                    let ids: Vec<&str> = path.split('/').collect();
                    // The controls on the way, from the root's child down; a path the layout lacks has nothing to show.
                    let mut nodes = Vec::new();
                    let mut node = &layout.root;
                    for id in &ids {
                        let Some(child) = node.find_child(id) else { break };
                        nodes.push(child);
                        node = child;
                    }
                    if nodes.len() < ids.len() {
                        unresolved += 1;
                        continue;
                    }
                    for (depth, node) in nodes.iter().enumerate() {
                        let itself = depth + 1 == ids.len();
                        if node.hidden && !(itself && shown_by_client) {
                            let prefix = ids[..=depth].join("/");
                            assert!(
                                show.contains(&prefix.to_lowercase()),
                                "{window} {id}: hidden {prefix} on the way to {key} {path} is not in show"
                            );
                            checked += 1;
                        }
                    }
                }
            }
        }
        println!(
            "MAP-639 {window}: {} layouts, {} show entries, {checked} hidden controls checked, {unresolved} paths not in a layout",
            layouts.len(),
            show.len()
        );
        // Q-1916, Q-1917: every row's paths name controls the converted layouts have.
        assert_eq!(unresolved, 0, "MAP-639 {window}: paths not in a layout");
        // Q-1918: every row starts its objectives on nation 2's picture.
        assert_eq!(
            row.get("default_owner").and_then(toml::Value::as_integer),
            Some(2),
            "MAP-639 {window} default_owner"
        );
    }
}

fn compare_directory(one: &Path, eight: &Path) {
    let entries = |path: &Path| {
        let mut names: Vec<_> = fs::read_dir(path)
            .unwrap()
            .map(|entry| entry.unwrap().file_name())
            .collect();
        names.sort();
        names
    };
    let names = entries(one);
    assert_eq!(names, entries(eight), "{}", one.display());
    for name in names {
        let one = one.join(&name);
        let eight = eight.join(&name);
        if one.is_dir() {
            compare_directory(&one, &eight);
        } else {
            assert!(
                fs::read(&one).unwrap() == fs::read(&eight).unwrap(),
                "{}",
                one.display()
            );
        }
    }
}

/// ISV-082: every recipe branch names one of its service's outcomes (never 0), sets only a defined state, consumes
/// only the service's roles and grants only a drop table, as the server checks at start-up.
fn assert_recipe_branches(pack: &std::path::Path) {
    let table = |name: &str| -> Vec<toml::Table> {
        let data: toml::Table =
            toml::from_str(&fs::read_to_string(pack.join(format!("tables/{name}.toml"))).unwrap()).unwrap();
        data["row"]
            .as_array()
            .unwrap()
            .iter()
            .map(|row| row.as_table().unwrap().clone())
            .collect()
    };
    let ids = |rows: &[toml::Table]| -> std::collections::BTreeSet<i64> {
        rows.iter().map(|row| row["id"].as_integer().unwrap()).collect()
    };
    let services = table("item_services");
    let states = if pack.join("tables/item_states.toml").is_file() {
        ids(&table("item_states"))
    } else {
        Default::default()
    };
    let drops = ids(&table("drop_tables"));
    for recipe in table("service_recipes") {
        let service = services
            .iter()
            .find(|row| row["id"] == recipe["service"])
            .expect("recipe service");
        let field = |row: &toml::Table, key: &str| -> std::collections::BTreeSet<i64> {
            row.get(key)
                .and_then(toml::Value::as_array)
                .into_iter()
                .flatten()
                .map(|entry| {
                    entry[if key == "outcomes" { "id" } else { "role" }]
                        .as_integer()
                        .unwrap()
                })
                .collect()
        };
        let (outcomes, roles) = (field(service, "outcomes"), field(service, "inputs"));
        for name in ["success", "failure"] {
            let branch = recipe[name].as_table().unwrap();
            let at = format!("recipe ({}, {}) {name}", recipe["service"], recipe["id"]);
            assert!(
                outcomes.contains(&branch["outcome"].as_integer().unwrap()),
                "{at}: outcome"
            );
            if let Some(state) = branch.get("set_state").and_then(toml::Value::as_integer) {
                assert!(state == 0 || states.contains(&state), "{at}: set_state");
            }
            for role in branch["consume"].as_array().unwrap() {
                assert!(roles.contains(&role.as_integer().unwrap()), "{at}: consume");
            }
            if let Some(grant) = branch.get("grant_table").and_then(toml::Value::as_integer) {
                assert!(drops.contains(&grant), "{at}: grant_table");
            }
        }
    }
}
