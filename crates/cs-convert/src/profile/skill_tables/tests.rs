use super::*;

fn client_effect(kind: i64, columns: &[(usize, i32)]) -> Vec<Table> {
    let mut cells: Vec<_> = (0..29).map(|_| Cell::I32(0)).collect();
    for &(column, value) in columns {
        cells[column - 1] = Cell::I32(value);
    }
    effects::convert(
        102001,
        kind,
        &Detail {
            client: Some(&cells),
            export: None,
        },
        6,
    )
}

fn export_effect(kind: i64, columns: &[(&str, i32)], shifted: bool) -> Vec<Table> {
    let row = server_export::Row {
        line: 2,
        cells: columns
            .iter()
            .map(|&(_, value)| server_export::Cell::Integer(value))
            .collect(),
    };
    let table = server_export::Table {
        file: format!("MAGIC_TYPE{kind}.csv").into(),
        columns: columns
            .iter()
            .map(|&(name, _)| server_export::Column {
                name: name.to_owned().into(),
                storage: server_export::Storage::Int32,
                default: None,
            })
            .collect(),
        rows: vec![row],
        input_rows: 1,
        identical_duplicates: 0,
        distinct_keys: 1,
        magic_type3_shifted: shifted,
        dropped_rows: Vec::new(),
        rejected_rows: Vec::new(),
    };
    effects::convert(
        102001,
        kind,
        &Detail {
            client: None,
            export: Some((&table, &table.rows[0])),
        },
        10,
    )
}

#[test]
fn skill_effect_numeric_mappings() {
    let melee = client_effect(1, &[(2, 1), (3, 80), (4, 120)]);
    assert_eq!(melee[0]["kind"].as_str(), Some("strike"));
    assert_eq!(melee[0]["percent"].as_integer(), Some(120));
    assert_eq!(melee[0]["hit_mode"].as_str(), Some("absolute"));
    let bow = export_effect(2, &[("HitType", 1), ("HitRate", 70), ("AddDamage", 110)], false);
    assert_eq!(bow[0]["ko_hit_kind"].as_integer(), Some(1));
    assert_eq!(bow[0]["amount"].as_integer(), Some(110));
    let pulse = client_effect(3, &[(2, 8), (3, 1), (4, -20), (5, -100), (6, 10), (7, 2)]);
    assert_eq!(pulse[0]["kind"].as_str(), Some("over_time"));
    assert_eq!(pulse[0]["status"].as_integer(), Some(201));
    assert_eq!(pulse[0]["center"].as_str(), Some("caster"));
    let shifted = export_effect(
        3,
        &[
            ("Radius", 8),
            ("Angle", 1),
            ("DirectType", -20),
            ("FirstDamage", -100),
            ("EndDamage", 10),
            ("TimeDamage", 2),
        ],
        true,
    );
    for column in [
        "kind", "status", "amount", "total", "duration", "radius", "element",
    ] {
        assert_eq!(shifted[0][column], pulse[0][column]);
    }
    let buff = client_effect(4, &[(2, 6), (3, 5), (4, 40), (5, 90), (6, 80)]);
    assert_eq!(buff[0]["beneficial"].as_bool(), Some(false));
    assert_eq!(buff[0]["mods"][0]["value"].as_str(), Some("move_speed"));
    assert_eq!(buff[0]["mods"][0]["percent"].as_integer(), Some(80));
    let resurrect = export_effect(5, &[("Type", 3), ("ExpRecover", 30), ("NeedStone", 2)], false);
    assert_eq!(resurrect[0]["target_item_count"].as_integer(), Some(2));
    assert_eq!(resurrect[1]["status"].as_integer(), Some(602));
    // TST-044 (Q-1475): MAP-494 kind 3 gives full hp and blinks 15 s.
    assert_eq!(resurrect[0]["hp_percent"].as_integer(), Some(100));
    assert_eq!(resurrect[0]["mp_percent"].as_integer(), Some(0));
    assert_eq!(resurrect[1]["duration"].as_float(), Some(15.0));
    let form = client_effect(6, &[]);
    assert_eq!(form[0]["duration"].as_float(), Some(-1.0));
    assert_eq!(form[0]["form"].as_integer(), Some(102001));
    assert_eq!(client_effect(7, &[(2, 35)])[0]["radius"].as_float(), Some(35.0));
    let jump = export_effect(8, &[("WarpType", 20), ("Radius", 10000)], false);
    assert_eq!(jump[0]["warp"].as_str(), Some("jump"));
    assert_eq!(jump[0]["radius"].as_float(), Some(10000.0));
    assert_eq!(
        client_effect(9, &[(7, 1), (11, -1)])[0]["status"].as_integer(),
        Some(91)
    );
    assert!(client_effect(9, &[(7, 1)]).is_empty());
    assert!(client_effect(9, &[(6, 12), (7, 3), (11, 10)]).is_empty());
    assert_eq!(effects::extend()["percent"].as_integer(), Some(100));
}

// MAP-493 (Q-1116, Q-1133): buff type 5 changes only attack_speed, type 6 only move_speed (the stock programs
// ignore its AttackSpeed), and the slows 28 and 40 only move_speed.
#[test]
fn map_493_speed_buffs_split_attack_and_move_speed() {
    let mods = |buff: i32| -> Vec<(String, i64)> {
        client_effect(4, &[(2, buff), (5, 90), (6, 80)])[0]["mods"]
            .as_array()
            .unwrap()
            .iter()
            .map(|m| {
                (
                    m["value"].as_str().unwrap().to_owned(),
                    m["percent"].as_integer().unwrap(),
                )
            })
            .collect()
    };
    assert_eq!(mods(5), [("attack_speed".to_owned(), 90)]);
    for buff in [6, 28, 40] {
        assert_eq!(mods(buff), [("move_speed".to_owned(), 80)], "buff type {buff}");
    }
    // Q-1133: only the slows replace the move factor while they hold.
    let overrides = |buff: i32| {
        client_effect(4, &[(2, buff), (6, 80)])[0]["mods"][0]
            .get("override")
            .and_then(toml::Value::as_bool)
    };
    assert_eq!(overrides(6), None);
    assert_eq!(overrides(28), Some(true));
    assert_eq!(overrides(40), Some(true));
}

#[test]
fn catalogs_and_schema_refusals() {
    let dwarf = catalog::status(601).unwrap();
    assert_eq!(dwarf["slot"].as_integer(), Some(3));
    assert_eq!(dwarf["scale"].as_float(), Some(0.5));
    assert_eq!(catalog::status(201).unwrap()["repeat"].as_str(), Some("separate"));
    assert!(catalog::status(0).is_none());
    // TST-044 (Q-1439): MAP-499 gives the speed buff the slow layer 3; other buffs 2, harm over time 1.
    let layer = |id| catalog::status(id).unwrap()["layer"].as_integer();
    assert_eq!(layer(6), Some(3));
    assert_eq!(layer(5), Some(2));
    assert_eq!(layer(601), Some(2));
    assert_eq!(layer(201), Some(1));
    assert_eq!(layer(602), Some(0));
    // MAP-499 (Q-2450): the speed buff, burns and poisons, and the stun act on monsters; nothing else does.
    let on_monsters = |id| catalog::status(id).unwrap()["npc_effect"].as_bool();
    for id in [6, 200, 201, 202, 215, 603] {
        assert_eq!(on_monsters(id), Some(true), "{id}");
    }
    for id in [5, 28, 40, 101, 102, 114, 601, 602] {
        assert_eq!(on_monsters(id), Some(false), "{id}");
    }
    let trees = catalog::trees();
    assert!(
        trees
            .iter()
            .any(|row| row["id"].as_integer() == Some(1064) && row["button"].as_integer() == Some(25))
    );
    assert!(!trees.iter().any(|row| row["id"].as_integer() == Some(1054)));
    assert_eq!(catalog::pages().len(), 4);
    let changes = catalog::changes();
    assert_eq!(changes.len(), 16);
    assert_eq!(changes[0]["level"].as_integer(), Some(10));
    assert_eq!(changes[1]["offered"].as_bool(), Some(false));
    let engine = cs_profile::engine::engine_tables().unwrap();
    let mut report = Report::new(Default::default(), Default::default(), Default::default());
    let skills = engine.get("skills").unwrap();
    let row = Table::from_iter([("id".into(), 101001.into())]);
    assert!(!accepted(skills, "skills", &row, &mut report, MAIN, 101001).unwrap());
    let row = Table::from_iter([
        ("id".into(), 101001.into()),
        ("name".into(), "ko.skill.101001".into()),
        ("cast_time".into(), 61.0.into()),
    ]);
    assert!(!accepted(skills, "skills", &row, &mut report, MAIN, 101001).unwrap());
    assert_eq!(report.warnings.len(), 2);
}

#[test]
fn skill_effect_refusals_name_the_column_or_reference() {
    let forms = BTreeSet::from([8]);
    for (kind, column) in [("status", "status"), ("transform", "form"), ("script", "rule")] {
        let row = Table::from_iter([("kind".into(), kind.into())]);
        assert_eq!(
            effect_refusal(&row, &forms),
            Some(format!("missing required {column}"))
        );
    }
    let row = Table::from_iter([("kind".into(), "transform".into()), ("form".into(), 8.into())]);
    assert_eq!(
        effect_refusal(&row, &forms).as_deref(),
        Some("missing required status")
    );
    for (kind, column, value, expected) in [
        ("status", "status", Value::from(56), "missing status 56"),
        ("transform", "form", Value::from(7), "missing form 7"),
        ("script", "rule", Value::from("Invalid"), "invalid rule Invalid"),
        ("status", "duration", Value::from(-0.5), "invalid duration"),
    ] {
        let row = Table::from_iter([
            ("kind".into(), kind.into()),
            ("status".into(), 1.into()),
            (column.into(), value),
        ]);
        assert_eq!(effect_refusal(&row, &forms).as_deref(), Some(expected));
    }
    let row = Table::from_iter([
        ("kind".into(), "over_time".into()),
        ("total".into(), (-10).into()),
        ("duration".into(), (-1.0).into()),
    ]);
    assert_eq!(effect_refusal(&row, &forms).as_deref(), Some("invalid duration"));
}

#[test]
fn stock_client_skill_tables() {
    let Some(root) = std::env::var_os("CS_KO_CLIENT_DIR") else {
        println!("SKIPPED: CS_KO_CLIENT_DIR unset");
        return;
    };
    let index = crate::index::ClientIndex::build(std::path::Path::new(&root)).unwrap();
    let options = crate::report::RunOptions::default();
    let mut report = Report::new(Default::default(), Default::default(), Default::default());
    let sources = Sources::load(&index, &mut report);
    let context = ConversionContext {
        index: &index,
        parsed: &BTreeMap::new(),
        texture_uses: &BTreeMap::new(),
        options: &options,
        package: None,
        unresolved: None,
    };
    let mut package = Package::default();
    let mut text = BTreeMap::new();
    write(&sources, None, &context, &mut text, &mut report, &mut package).unwrap();
    let rows = package_rows(&package, "skills").unwrap();
    assert!(rows.len() > 1000);
    assert!(rows.iter().any(|row| row["aim"].as_str() == Some("own_status")));
    assert!(!package_rows(&package, "skill_effects").unwrap().is_empty());
}

#[test]
fn synthetic_skill_package_builds_and_releases() {
    use std::{path::Path, process::Command};

    let Some(pack) = std::env::var_os("CS_C1_PACK_BIN").filter(|path| Path::new(path).is_file()) else {
        println!("SKIPPED: pinned cs-pack binary unavailable");
        return;
    };
    let root = tempfile::tempdir().unwrap();
    let index = crate::index::ClientIndex::build(root.path()).unwrap();
    let options = crate::report::RunOptions::default();
    let context = ConversionContext {
        index: &index,
        parsed: &BTreeMap::new(),
        texture_uses: &BTreeMap::new(),
        options: &options,
        package: None,
        unresolved: None,
    };
    let mut sources = Sources::default();
    let id = 101001u32;
    let mut main: Vec<_> = (0..33).map(|_| Cell::I32(0)).collect();
    main[0] = Cell::U32(id);
    main[2] = Cell::String(b"Synthetic skill".to_vec());
    main[4] = Cell::I32(4);
    main[14] = Cell::U32(7);
    main[16] = Cell::U32(1010);
    main[19] = Cell::U32(9);
    main[26] = Cell::U32(4);
    let detail = vec![
        Cell::U32(id),
        Cell::I32(1),
        Cell::I32(0),
        Cell::I32(20),
        Cell::I32(100),
        Cell::I32(100),
        Cell::I32(0),
        Cell::I32(0),
        Cell::I32(100),
        Cell::I32(100),
        Cell::I32(50),
    ];
    for (name, row) in [("skill_magic_main", main), ("skill_magic_4", detail)] {
        sources.insert_fixture(
            name,
            ko_formats::tbl::Table {
                columns: vec![ko_formats::tbl::Column::I32; row.len()],
                rows: BTreeMap::from([(id, row)]),
                row_order: Vec::new(),
                duplicate_rows: 0,
                trailing_bytes: 0,
            },
        );
    }

    let melee_id = id + 1;
    let mut melee_main: Vec<_> = (0..33).map(|_| Cell::I32(0)).collect();
    melee_main[0] = Cell::U32(melee_id);
    melee_main[2] = Cell::String(b"Synthetic melee".to_vec());
    melee_main[14] = Cell::U32(7);
    melee_main[16] = Cell::U32(1010);
    melee_main[26] = Cell::U32(1);
    let mut melee_detail: Vec<_> = (0..12).map(|_| Cell::I32(0)).collect();
    melee_detail[0] = Cell::U32(melee_id);
    melee_detail[2] = Cell::I32(80);
    melee_detail[3] = Cell::I32(120);
    melee_detail[9] = Cell::I32(33);
    melee_detail[10] = Cell::I32(52);
    sources.insert_fixture(
        "skill_magic_1",
        ko_formats::tbl::Table {
            columns: vec![ko_formats::tbl::Column::I32; melee_detail.len()],
            rows: BTreeMap::from([(melee_id, melee_detail)]),
            row_order: Vec::new(),
            duplicate_rows: 0,
            trailing_bytes: 0,
        },
    );
    sources.insert_fixture_row("skill_magic_main", melee_id, melee_main);

    let zero_buff_id = id + 2;
    let mut zero_buff_main: Vec<_> = (0..33).map(|_| Cell::I32(0)).collect();
    zero_buff_main[0] = Cell::U32(zero_buff_id);
    zero_buff_main[2] = Cell::String(b"Synthetic zero buff".to_vec());
    zero_buff_main[14] = Cell::U32(7);
    zero_buff_main[26] = Cell::U32(4);
    zero_buff_main[27] = Cell::U32(4);
    sources.insert_fixture_row("skill_magic_main", zero_buff_id, zero_buff_main);
    sources.insert_fixture_row(
        "skill_magic_4",
        zero_buff_id,
        (0..11).map(|_| Cell::I32(0)).collect(),
    );

    let mut report = Report::new(Default::default(), Default::default(), Default::default());
    let mut package = Package::default();
    let mut text = BTreeMap::new();
    use server_export::{Cell as ExportCell, Column, Storage};
    let magic = server_export::Table {
        file: "MAGIC.csv".into(),
        columns: vec![
            Column {
                name: "MagicNum".into(),
                storage: Storage::Int32,
                default: None,
            },
            Column {
                name: "EnName".into(),
                storage: Storage::Text,
                default: None,
            },
            Column {
                name: "Msp".into(),
                storage: Storage::Int32,
                default: None,
            },
        ],
        rows: [id, 400001, 400002]
            .into_iter()
            .enumerate()
            .map(|(index, id)| server_export::Row {
                line: index + 2,
                cells: vec![
                    ExportCell::Integer(id as i32),
                    ExportCell::Text(if id == 400002 {
                        String::new()
                    } else {
                        "Synthetic export spell".into()
                    }),
                    ExportCell::Integer(20),
                ],
            })
            .collect(),
        input_rows: 3,
        identical_duplicates: 0,
        distinct_keys: 3,
        magic_type3_shifted: false,
        dropped_rows: Vec::new(),
        rejected_rows: Vec::new(),
    };
    let export = server_export::ServerExport {
        manifest: Default::default(),
        tables: BTreeMap::from([("MAGIC", magic)]),
        maps: Vec::new(),
        quests: Vec::new(),
        unknown_files: Vec::new(),
        accepted_not_read: BTreeMap::new(),
        backup: None,
        findings: Vec::new(),
    };
    let server = ServerData::new(
        root.path().to_owned(),
        export,
        crate::server::NpcHostility::Peaceful,
    );
    write(
        &sources,
        Some(&server),
        &context,
        &mut text,
        &mut report,
        &mut package,
    )
    .unwrap();
    let skills = package_rows(&package, "skills").unwrap();
    assert_eq!(skills.len(), 4);
    assert_eq!(skills[0]["mp_cost"].as_integer(), Some(20));
    assert_eq!(text["ko.skill.101001"], "Synthetic skill");
    assert_eq!(text["ko.skill.400001"], "Synthetic export spell");
    assert!(
        skills[3]["flags"]
            .as_array()
            .unwrap()
            .contains(&Value::from("hidden"))
    );
    assert!(
        report
            .warnings
            .iter()
            .any(|warning| warning.file == "MAGIC.csv:4" && warning.reason.contains("name"))
    );
    assert_eq!(
        package_rows(&package, "skill_effects").unwrap()[0]["mods"][0]["add"].as_integer(),
        Some(50)
    );
    assert!(
        !package_rows(&package, "skill_effects")
            .unwrap()
            .iter()
            .any(|row| { row["skill"].as_integer() == Some(i64::from(zero_buff_id)) })
    );
    let [entry] = report.deviations.as_slice() else {
        panic!("expected one Q-830 report entry for the skill");
    };
    assert_eq!(entry.requirement, "MAP-493/MAP-499");
    assert_eq!(entry.reason, "buff type 0: no effect (Q-830)");
    assert_eq!(
        entry.files,
        BTreeSet::from([format!("data/skill_magic_4.tbl (skill {zero_buff_id})")])
    );
    crate::strings::write(
        &context,
        crate::items::Text {
            ko: text,
            ..Default::default()
        },
        false,
        Default::default(),
        &mut report,
        &mut package,
    )
    .unwrap();
    crate::profile::write(&mut package, false, false, false, Some(&mut report)).unwrap();
    let out = root.path().join("converter");
    crate::writer::write(&out, package, &report).unwrap();
    let store = root.path().join("store");
    let result = Command::new(&pack)
        .arg("build")
        .arg(out.join("ko1534.base"))
        .arg("--out")
        .arg(&store)
        .output()
        .unwrap();
    assert!(
        result.status.success(),
        "{}",
        String::from_utf8_lossy(&result.stderr)
    );
    let result = Command::new(pack)
        .args([
            "release",
            "--realm",
            "c5-test",
            "--channel",
            "c5-test",
            "--number",
            "1",
            "--created",
            "2000-01-01T00:00:00Z",
            "--package",
            concat!("ko1534.base@", env!("CARGO_PKG_VERSION")),
            "--out",
        ])
        .arg(&store)
        .output()
        .unwrap();
    assert!(
        result.status.success(),
        "{}",
        String::from_utf8_lossy(&result.stderr)
    );
}

#[test]
fn map_744_guard_effect_uses_the_template_mapping_and_switch() {
    let mut cells: Vec<_> = (0..11).map(|_| Cell::I32(0)).collect();
    cells[5] = Cell::I32(5152);
    cells[6] = Cell::I32(3);
    cells[10] = Cell::I32(34);
    let detail = Detail {
        client: Some(&cells),
        export: None,
    };
    assert_eq!(guard_template(&cells), Some((5152, 1004)));
    let effect = companion_effect(502001, &detail, true).unwrap();
    assert_eq!(effect["kind"].as_str(), Some("summon"));
    assert_eq!(effect["companion"].as_integer(), Some(1004));
    assert_eq!(effect["duration"].as_float(), Some(34.0));
    assert!(companion_effect(502001, &detail, false).is_none());
}

#[test]
fn map_747_familiar_skill_has_owner_targeting_and_own_cooldown() {
    let mut row = Table::new();
    familiar_skill(&mut row, 301001, |col| match col {
        15 => 33,
        16 => 7,
        17 => 20,
        18 => 15,
        21 => 123000,
        23 => 9,
        31 => 1,
        _ => 0,
    });
    assert_eq!(row["caster"].as_str(), Some("familiar"));
    assert_eq!(row["affects"].as_str(), Some("owner"));
    assert_eq!(row["required"].as_integer(), Some(7));
    assert_eq!(row["mp_cost"].as_integer(), Some(15));
    assert_eq!(row["item"].as_integer(), Some(123000));
    assert_eq!(row["familiar_kinds"], list([2]));
    assert_eq!(row["familiar_auto"].as_bool(), Some(true));
    // KOP-266 (Q-1263): no shared melee group and no 1.3 s floor; the cooldown is main column 23 (MAP-480).
    assert!(!row.contains_key("cooldown_group"));
    assert!(!row.contains_key("cooldown"));
}

#[test]
fn map_748_familiar_summon_and_dismiss_replace_type_nine_status() {
    for (id, item, action) in [(500117, 123000, "summon"), (500118, 456000, "dismiss")] {
        let effect = companion_effect(id, &Detail::default(), true).unwrap();
        assert_eq!(effect["kind"].as_str(), Some("familiar"));
        assert_eq!(effect["familiar_action"].as_str(), Some(action));
        assert!(!effect.contains_key("status"));
        let mut row = Table::new();
        put(&mut row, "require_item", 1000);
        familiar_summon_skill(&mut row, item);
        assert_eq!(row["item"].as_integer(), Some(item));
        assert_eq!(row["cooldown"].as_float(), Some(3.0));
        assert!(!row.contains_key("require_item"));
    }
}

#[test]
fn map_488_q_979_machine_zones_are_cs_zone_ids() {
    assert_eq!(super::machine_zones(450005), &[610, 620, 630]);
    assert_eq!(super::machine_zones(490112), &[610, 620, 630]);
    assert_eq!(super::machine_zones(490118), &[610, 620, 630]);
    assert_eq!(super::machine_zones(120021), &[300]);
    assert_eq!(super::machine_zones(490119), &[300]);
}

#[test]
fn map_835_opening_requires_but_does_not_spend_the_item() {
    let mut skill = Table::from_iter([
        ("item".into(), 381_001_000.into()),
        ("item_count".into(), 1.into()),
    ]);
    use_form_choice(&mut skill, 381_001_000, false);
    assert_eq!(skill["require_item"].as_integer(), Some(381_001_000));
    assert!(!skill.contains_key("item"));
    use_form_choice(&mut skill, 381_001_000, true);
    assert_eq!(skill["item"].as_integer(), Some(381_001_000));
    let effect = form_choice_effect(42, 2, 3);
    assert_eq!(effect["kind"].as_str(), Some("choice"));
    assert_eq!(effect["order"].as_integer(), Some(2));
    assert_eq!(effect["choice_list"].as_integer(), Some(3));
}

fn written_profile(package: &Package, id: &str) -> Table {
    toml::from_slice(&package.asset(&id.parse().unwrap()).unwrap().bytes).unwrap()
}

// MAP-164 and MAP-489 (Q-1105): an instant main cast that is not melee plays no cast clip and no caster effect;
// a main cast with a cast time keeps both.
#[test]
fn map_164_489_instant_main_casts_have_no_clip_or_caster_effect() {
    let root = tempfile::tempdir().unwrap();
    let index = crate::index::ClientIndex::build(root.path()).unwrap();
    let options = crate::report::RunOptions::default();
    let context = ConversionContext {
        index: &index,
        parsed: &BTreeMap::new(),
        texture_uses: &BTreeMap::new(),
        options: &options,
        package: None,
        unresolved: None,
    };
    let mut sources = Sources::default();
    let mut details = BTreeMap::new();
    let mut mains = BTreeMap::new();
    for (id, cast_time) in [(101001u32, 0), (101002, 10)] {
        let mut main: Vec<_> = (0..33).map(|_| Cell::I32(0)).collect();
        main[0] = Cell::U32(id);
        main[2] = Cell::String(b"Synthetic cast".to_vec());
        main[4] = Cell::I32(3);
        main[7] = Cell::I32(50);
        main[14] = Cell::U32(7);
        main[16] = Cell::U32(1010);
        main[21] = Cell::I32(cast_time);
        main[26] = Cell::U32(4);
        mains.insert(id, main);
        let mut detail: Vec<_> = (0..11).map(|_| Cell::I32(0)).collect();
        detail[0] = Cell::U32(id);
        detail[1] = Cell::I32(1);
        detail[8] = Cell::I32(100);
        detail[10] = Cell::I32(50);
        details.insert(id, detail);
    }
    for (name, rows) in [("skill_magic_main", mains), ("skill_magic_4", details)] {
        let columns = vec![ko_formats::tbl::Column::I32; rows.values().next().unwrap().len()];
        sources.insert_fixture(
            name,
            ko_formats::tbl::Table {
                columns,
                rows,
                row_order: Vec::new(),
                duplicate_rows: 0,
                trailing_bytes: 0,
            },
        );
    }
    let mut report = Report::new(Default::default(), Default::default(), Default::default());
    let mut package = Package::default();
    emit(
        &mut package,
        "effects",
        vec![Table::from_iter([("id".into(), 50.into())])],
    )
    .unwrap();
    write(
        &sources,
        None,
        &context,
        &mut BTreeMap::new(),
        &mut report,
        &mut package,
    )
    .unwrap();
    let skills = package_rows(&package, "skills").unwrap();
    let skill = |id: i64| {
        skills
            .iter()
            .find(|row| row["id"].as_integer() == Some(id))
            .unwrap()
    };
    assert!(!skill(101001).contains_key("cast_action"));
    assert!(!skill(101001).contains_key("cast_effect"));
    assert_eq!(skill(101002)["cast_action"].as_str(), Some("ko_clip_3"));
    assert_eq!(skill(101002)["cast_effect"].as_integer(), Some(50));
    let values = written_profile(&package, cs_profile::engine::entities::FILE);
    let named: Vec<_> = values["actions"]
        .as_array()
        .unwrap()
        .iter()
        .filter_map(|row| row["action"].as_str())
        .filter(|action| action.starts_with("ko_"))
        .collect();
    assert_eq!(named, ["ko_clip_3"]);
}

// MAP-352, MAP-353, MAP-354 and MAP-356 (Q-1051, Q-1053, Q-1054, Q-1195): the stock hand rules, the stock idle
// and attack clips, the upper-body flinch, the provoke war cries and the familiar speech clip.
#[test]
fn map_352_to_356_stock_bindings_actions_and_weapon_kinds() {
    let mut package = Package::default();
    let bindings = BTreeSet::from([("ko_clip_17".to_owned(), 17, None, false)]);
    write_bindings(bindings, &BTreeSet::new(), false, &mut package).unwrap();
    let values = written_profile(&package, cs_profile::engine::entities::FILE);
    let schema = cs_profile::engine::profile_schema().unwrap();
    for (key, value) in &values {
        schema
            .entry(&format!("entities.{key}"))
            .or_else(|| {
                // Nested groups (`corpse`, `death_push`) are dotted keys.
                value
                    .as_table()?
                    .keys()
                    .next()
                    .and_then(|field| schema.entry(&format!("entities.{key}.{field}")))
            })
            .unwrap_or_else(|| panic!("entities.{key} is not registered"));
    }
    for key in ["actions", "weapon_kinds", "death_styles"] {
        schema
            .entry(&format!("entities.{key}"))
            .unwrap()
            .ty
            .from_toml(&values[key])
            .unwrap();
    }
    assert!(!values.contains_key("form_sit_effect"));
    // TST-044 (Q-1471): KOP-040's `entities.die_max` 60; the corpse keeps 20 s with a 10 s fade.
    assert_eq!(values["die_max"].as_float(), Some(60.0));
    assert_eq!(values["corpse"]["remain"].as_integer(), Some(20));
    // KOP-040 and KOP §11 (Q-1453, Q-1454, Q-1467, Q-1469, Q-1471 to Q-1473, Q-1482): the death, corpse, arrival,
    // blinking and NPC movement keys, each accepted by the engine's declaration.
    let flat = |key: &str| {
        key.split('.')
            .try_fold(&Value::Table(values.clone()), |value, part| value.get(part))
            .cloned()
            .unwrap_or_else(|| panic!("entities.{key} is not written"))
    };
    for (key, expected) in [
        ("death_wait", Value::Float(3.0)),
        ("death_wait_kinds", list(["npc", "monster"])),
        // MAP-374: the corpse fades over its last 10 s.
        ("corpse.fade", Value::Float(10.0)),
        ("corpse.from_death", true.into()),
        ("corpse.players", true.into()),
        ("respawn_clears_corpses", true.into()),
        ("arrival_effect", true.into()),
        ("protected_flicker", 0.7.into()),
        ("flicker_on", 0.5.into()),
        ("flicker_off", 0.5.into()),
        ("flicker_low", 0.5.into()),
        ("npc_pace", "distance".into()),
        ("npc_attack_while_moving", "whole".into()),
    ] {
        let value = flat(key);
        assert_eq!(value, expected, "{key}");
        schema
            .entry(&format!("entities.{key}"))
            .unwrap_or_else(|| panic!("entities.{key} is not registered"))
            .ty
            .from_toml(&value)
            .unwrap_or_else(|error| panic!("entities.{key}: {error:?}"));
    }

    let weapons: Vec<_> = values["weapon_kinds"]
        .as_array()
        .unwrap()
        .iter()
        .map(|row| row["name"].as_str().unwrap())
        .collect();
    assert_eq!(
        weapons,
        [
            "fist",
            "dual_heavy",
            "dual",
            "dagger",
            "sword_1h_heavy",
            "sword_1h",
            "sword_2h",
            "axe_heavy",
            "axe",
            "blunt_2h",
            "blunt_heavy",
            "blunt",
            "spear",
            "polearm",
            "bow",
            "crossbow",
            "launcher",
            "longbow",
            "shield",
            "staff"
        ]
    );
    let weapon = |name: &str| {
        values["weapon_kinds"]
            .as_array()
            .unwrap()
            .iter()
            .find(|row| row["name"].as_str() == Some(name))
            .unwrap()
            .clone()
    };
    assert_eq!(weapon("blunt_2h")["right"], list([32, 42]));
    assert_eq!(weapon("shield")["right"], list::<i64>([]));
    assert_eq!(weapon("shield")["left"], list([60, 71, 100, 110, 130]));
    assert_eq!(weapon("crossbow")["left"], list::<i64>([]));
    // Q-1051: stance B for one-handed swords and axes of weight 5.0 or more and maces of 8.0 or more.
    for (name, weight) in [
        ("dual_heavy", 50),
        ("sword_1h_heavy", 50),
        ("axe_heavy", 50),
        ("blunt_heavy", 80),
    ] {
        assert_eq!(weapon(name)["min_weight"].as_integer(), Some(weight), "{name}");
    }
    assert!(weapon("sword_1h").get("min_weight").is_none());
    // KOP §11 (Q-1051 to Q-1055, Q-1072, Q-1214).
    for (key, expected) in [
        ("struck_while_moving", "upper_always"),
        ("stance_when", "hostile_target"),
        ("idle_judge", "ended"),
        ("own_swing", "predicted"),
        ("death_effect_source", "viewer"),
        ("move_action", "speed"),
        ("miss_presentation", "hit"),
    ] {
        assert_eq!(values[key].as_str(), Some(expected), "{key}");
    }
    assert_eq!(values["run_threshold"].as_float(), Some(3.53));
    // KOP §11: one-speed catch-up, idle on arrival.
    assert_eq!(values["catch_up"].as_float(), Some(1.0));
    assert_eq!(values["hold_time"].as_float(), Some(0.0));
    let push = &values["death_push"];
    for (key, expected) in [
        ("speed", 5.0),
        ("hold", 0.2),
        ("end", 0.4),
        ("base", 0.3),
        ("radius_factor", 0.7),
    ] {
        assert_eq!(push[key].as_float(), Some(expected), "death_push.{key}");
    }
    let styles = values["death_styles"].as_array().unwrap();
    assert_eq!(styles.len(), 2);
    assert_eq!(styles[0]["variant"].as_integer(), Some(1));
    assert_eq!(styles[0]["weapons"].as_array().unwrap().len(), 9);
    assert_eq!(styles[1]["weapons"], list(["sword_2h", "blunt_2h", "polearm"]));
    assert_eq!(styles[1]["variant"].as_integer(), Some(2));
    // Q-1472: both styles apply only to NPC and monster victims.
    for style in styles {
        assert_eq!(style["victims"], list(["npc", "monster"]));
    }

    let actions = values["actions"].as_array().unwrap();
    let action = |id: i64| {
        actions
            .iter()
            .find(|row| row["id"].as_integer() == Some(id))
            .unwrap()
    };
    for (id, variant) in [(1, 0), (2, 1), (3, 2), (11, 4), (12, 3), (13, 5)] {
        assert_eq!(action(id)["action"].as_str(), Some("emote"));
        assert_eq!(action(id)["variant"].as_integer(), Some(variant), "emote {id}");
    }
    assert_eq!(action(0)["strike"].as_bool(), Some(true));
    assert_eq!(action(20)["action"].as_str(), Some("talk"));
    assert_eq!(action(1020)["action"].as_str(), Some("pet_clip_20"));
    assert_eq!(action(1020)["kinds"], list(["npc", "monster"]));
    let skill = actions
        .iter()
        .find(|row| row["action"].as_str() == Some("ko_clip_17"))
        .unwrap();
    assert!(skill["id"].as_integer().unwrap() >= 2000);
    let ids: BTreeSet<_> = actions
        .iter()
        .map(|row| row["id"].as_integer().unwrap())
        .collect();
    assert_eq!(ids.len(), actions.len());

    let document = written_profile(&package, cs_profile::engine::entities::BINDINGS_FILE);
    let rows = document["binding"].as_array().unwrap();
    let find = |kind: &str, action: &str, weapon: &str| -> Vec<&Table> {
        rows.iter()
            .map(|row| row.as_table().unwrap())
            .filter(|row| {
                row["kind"].as_array().unwrap().contains(&Value::from(kind))
                    && row["action"].as_str() == Some(action)
                    && row["weapon"].as_str() == Some(weapon)
            })
            .collect()
    };
    let clips = |kind: &str, action: &str, weapon: &str| -> Vec<i64> {
        let found = find(kind, action, weapon);
        assert_eq!(found.len(), 1, "{kind} {action} {weapon}");
        found[0]["clips"]
            .as_array()
            .unwrap()
            .iter()
            .map(|clip| clip.as_integer().unwrap())
            .collect()
    };
    assert!(
        rows.iter()
            .filter(|row| row["kind"].as_array().unwrap().contains(&Value::from("player")))
            .filter(|row| row["action"].as_str() == Some("idle"))
            .count()
            == 1
    );
    assert_eq!(clips("player", "idle", "none"), [0]);
    assert_eq!(clips("player", "stance_idle", "sword_1h"), [32]);
    assert_eq!(clips("player", "stance_idle", "fist"), [86]);
    assert_eq!(clips("player", "stance_idle", "none"), [86]);
    assert_eq!(clips("player", "stance_idle", "longbow"), [98]);
    for (weapon, stance) in [
        ("sword_1h_heavy", 35),
        ("dual_heavy", 47),
        ("blunt_heavy", 59),
        ("axe_heavy", 71),
    ] {
        assert_eq!(clips("player", "stance_idle", weapon), [stance], "{weapon}");
        assert_eq!(
            clips("player", "attack", weapon),
            [stance + 1, stance + 2],
            "{weapon}"
        );
        assert_eq!(clips("player", "attack_moving", weapon), [14], "{weapon}");
    }
    assert_eq!(clips("player", "stance_idle", "staff"), [0]);
    assert_eq!(clips("player", "attack", "staff"), [39]);
    assert_eq!(clips("player", "attack", "longbow"), [99, 100]);
    assert_eq!(clips("player", "attack", "fist"), [87, 88]);
    assert_eq!(clips("player", "attack_moving", "staff"), [14]);
    assert_eq!(clips("player", "attack_moving", "shield"), [15]);
    assert_eq!(clips("player", "attack_moving", "bow"), [15]);
    assert_eq!(find("player", "hit", "none")[0]["upper"].as_bool(), Some(true));
    assert_eq!(clips("npc", "pet_clip_20", "none"), [20]);
    // Q-1055: the death variant selects the clip.
    assert_eq!(clips("player", "die", "none"), [8, 9, 10]);
    assert!(!find("player", "die", "none")[0].contains_key("choice"));
    assert_eq!(clips("npc", "die", "none"), [10, 11, 11]);
    assert!(!find("npc", "die", "none")[0].contains_key("choice"));
    // Q-1052: the stock fidget.
    assert_eq!(clips("npc", "idle", "none"), [0, 12, 13, 14, 15]);
    let idle = find("npc", "idle", "none")[0];
    assert_eq!(idle["choice"].as_str(), Some("random"));
    assert_eq!(idle["weights"], list([36, 1, 1, 1, 1]));
    // Q-1056: transformed players use the NPC rows.
    for row in rows
        .iter()
        .filter(|row| row["kind"].as_array().unwrap().contains(&Value::from("npc")))
    {
        assert_eq!(row["kind"], list(["npc", "monster", "form"]), "{row}");
    }
    // Every bound weapon kind is listed (ENT-056) and every custom action is named by entities.actions.
    for row in rows {
        let weapon = row["weapon"].as_str().unwrap();
        assert!(weapon == "none" || weapons.contains(&weapon), "{weapon}");
        let name = row["action"].as_str().unwrap();
        if name.starts_with("ko_") || name == "pet_clip_20" {
            assert!(
                actions
                    .iter()
                    .any(|action| action["action"].as_str() == Some(name))
            );
        }
    }
}

// MAP-353 and MAP-489 (Q-1056, Q-1107): form rows are kind `form`, war-commander looks breathe in 0 and swing 75,
// melee rows follow the skill weapon kinds, and the sitting form effect is written when the effect converts.
#[test]
fn map_353_map_489_form_rows_and_skill_weapon_kinds() {
    let mut package = Package::default();
    let bindings = BTreeSet::from([
        ("ko_clip_17".to_owned(), 17, None, false),
        ("ko_melee_112_113".to_owned(), 112, Some(113), false),
    ]);
    write_bindings(
        bindings,
        &BTreeSet::from([31501, 31502, 40001]),
        true,
        &mut package,
    )
    .unwrap();
    let values = written_profile(&package, cs_profile::engine::entities::FILE);
    assert_eq!(values["form_sit_effect"].as_integer(), Some(13042));
    let document = written_profile(&package, cs_profile::engine::entities::BINDINGS_FILE);
    let rows: Vec<_> = document["binding"]
        .as_array()
        .unwrap()
        .iter()
        .map(|row| row.as_table().unwrap())
        .collect();
    let find = |action: &str, weapon: &str| -> Vec<&Table> {
        rows.iter()
            .copied()
            .filter(|row| row["action"].as_str() == Some(action) && row["weapon"].as_str() == Some(weapon))
            .collect()
    };
    let melee = |weapon: &str| -> Vec<Value> {
        find("ko_melee_112_113", weapon)
            .iter()
            .filter(|row| row["kind"] == list(["player"]))
            .map(|row| row["clips"].clone())
            .collect()
    };
    assert_eq!(melee("two_handed"), [list([113])]);
    assert_eq!(melee("one_handed"), [list([112])]);
    for weapon in ["none", "crossbow", "sword_2h", "sword_1h"] {
        assert!(melee(weapon).is_empty(), "{weapon}");
    }
    for action in ["ko_clip_17", "ko_melee_112_113"] {
        let form: Vec<_> = rows
            .iter()
            .filter(|row| row["action"].as_str() == Some(action) && row.contains_key("looks"))
            .collect();
        assert_eq!(form.len(), 1, "{action}");
        assert_eq!(form[0]["kind"], list(["form"]));
        assert_eq!(form[0]["looks"], list([31501, 31502, 40001]));
        assert_eq!(form[0]["clips"], list([4]));
    }
    for (action, clip) in [("idle", 0), ("attack", 75)] {
        let commander: Vec<_> = find(action, "none")
            .into_iter()
            .filter(|row| row.contains_key("looks"))
            .collect();
        assert_eq!(commander.len(), 1, "{action}");
        assert_eq!(commander[0]["kind"], list(["form"]));
        assert_eq!(commander[0]["looks"], list([31501, 31502]));
        assert_eq!(commander[0]["clips"], list([clip]));
    }
    // `skills.weapon_kinds` names the kinds the melee rows bind (SKC-051).
    let skills: Table = toml::from_str(super::super::rules::SKILL_VALUES_SOURCE).unwrap();
    let kinds = &skills["skills"]["weapon_kinds"];
    cs_profile::engine::profile_schema()
        .unwrap()
        .entry("skills.weapon_kinds")
        .expect("skills.weapon_kinds is registered")
        .ty
        .from_toml(kinds)
        .unwrap();
    let names: BTreeSet<_> = kinds
        .as_array()
        .unwrap()
        .iter()
        .map(|row| row["name"].as_str().unwrap())
        .collect();
    assert_eq!(names, BTreeSet::from(["crossbow", "one_handed", "two_handed"]));
    let rule = |name: &str, hand: &str| -> Vec<Value> {
        kinds
            .as_array()
            .unwrap()
            .iter()
            .filter(|row| row["name"].as_str() == Some(name))
            .filter_map(|row| row.get(hand).cloned())
            .collect()
    };
    assert_eq!(rule("two_handed", "right"), [list([22, 32, 42, 52])]);
    assert_eq!(
        rule("one_handed", "left"),
        [list([11, 12, 21, 31, 41, 43, 52, 110])]
    );
    assert_eq!(rule("crossbow", "right"), [list([71])]);
    assert_eq!(rule("crossbow", "left"), [list([71])]);
}

// MAP-489 (Q-1106, Q-1261, Q-2390): `ko/cast_strike` holds, for each player and form look, the hit-0 fraction (1
// without a hit-0 event), the span in seconds and the blend time in seconds of every clip a `ko_clip_*` or `ko_melee_*` row binds (28 for archery, 4 for
// form rows) that the look's clip table has.
#[test]
fn map_489_cast_strike_fractions() {
    use cs_formats::character::{Clip, ClipEvent, ClipTable, EventKind, descriptor::Character};
    let mut package = Package::default();
    let mut assets = Vec::new();
    for (name, clips) in [
        // Clip 4 strikes at 40 % of 10..20 at 20 frames/s (0.5 s), clip 17 at 25 % of 0..8; the melee clips 5 and
        // 6 and clip 28 have no hit-0 event.
        (
            "form",
            vec![(4, 10.0, 20.0, Some(14.0)), (17, 0.0, 8.0, Some(2.0))],
        ),
        ("other", vec![(17, 0.0, 8.0, Some(4.0))]),
    ] {
        let mut table: Vec<_> = (0..30)
            .map(|index| Clip::new(format!("clip_{index}"), 0.0, 1.0))
            .collect();
        for (index, start, end, hit) in clips {
            let clip = &mut table[index];
            clip.start = start;
            clip.end = end;
            if index == 4 {
                clip.rate = 20.0;
                clip.blend_time = 0.2;
            }
            if index == 17 {
                clip.blend_time = 0.15;
            }
            clip.events = hit
                .map(|frame| ClipEvent {
                    kind: EventKind::Hit0,
                    frame,
                })
                .into_iter()
                .collect();
        }
        let character = Character::new(
            format!("chr/{name}.skel.glb"),
            format!("chr/{name}.timeline.glb"),
            format!("chr/{name}.csclips"),
        );
        for (id, kind, bytes) in [
            (
                format!("chr/{name}.csclips"),
                AssetKind::Animation,
                ClipTable::new(table).unwrap().to_toml().into_bytes(),
            ),
            (
                format!("chr/{name}.cschr"),
                AssetKind::Character,
                character.to_toml().into_bytes(),
            ),
        ] {
            assets.push(
                ValidatedAsset::new(crate::asset::Asset {
                    id: id.parse().unwrap(),
                    kind,
                    role: Role::Client,
                    bytes,
                })
                .unwrap(),
            );
        }
    }
    assets.push(
        ValidatedAsset::toml(
            "tables/looks.toml",
            AssetKind::Table,
            Role::Both,
            &Table::from_iter([(
                "row".into(),
                list([
                    Table::from_iter([
                        ("id".into(), 40001.into()),
                        ("character".into(), "chr/form.cschr".into()),
                    ]),
                    Table::from_iter([
                        ("id".into(), 2.into()),
                        ("character".into(), "chr/other.cschr".into()),
                    ]),
                ]),
            )]),
        )
        .unwrap(),
    );
    package.add(assets).unwrap();
    let bindings = BTreeSet::from([
        ("ko_clip_17".to_owned(), 17, None, true),
        ("ko_melee_5_6".to_owned(), 5, Some(6), false),
    ]);
    write_cast_strike(
        &Sources::default(),
        &bindings,
        &BTreeSet::from([40001]),
        true,
        &mut package,
    )
    .unwrap();
    let rows: Vec<_> = package_rows(&package, CAST_STRIKE)
        .unwrap()
        .iter()
        .map(|row| {
            (
                row["look"].as_integer().unwrap(),
                row["clip"].as_integer().unwrap(),
                row["fraction"].as_float().unwrap(),
                row["span"].as_float().unwrap(),
                (row["blend"].as_float().unwrap() * 1000.0).round() / 1000.0,
            )
        })
        .collect();
    // Look 2 is neither a player look nor a form look; the melee clips 5 (one-handed) and 6 (two-handed) count.
    let rate = f64::from(cs_formats::character::clips::DEFAULT_RATE);
    assert_eq!(
        rows,
        [
            (40001, 4, 0.4, 0.5, 0.2),
            (40001, 5, 1.0, 1.0 / rate, 0.0),
            (40001, 6, 1.0, 1.0 / rate, 0.0),
            (40001, 17, 0.25, 8.0 / rate, 0.15),
            (40001, 28, 1.0, 1.0 / rate, 0.0),
        ]
    );
    let schema: Table = toml::from_slice(
        &package
            .asset(&cs_profile::schema_file_id(CAST_STRIKE).parse().unwrap())
            .unwrap()
            .bytes,
    )
    .unwrap();
    assert_eq!(schema["key"], list(["look", "clip"]));
}

/// MAP-358: checks 1 to 7 on synthetic clip tables that pass and that fail each of them. The player looks table
/// goes through the stock table reader, the clip tables and descriptors through the cs-formats writers and readers.
#[test]
fn map_358_clip_checks_pass_and_fail() {
    use cs_formats::character::{Clip, ClipEvent, ClipTable, EventKind, descriptor::Character};

    // `data/upc_defaultlooks.tbl` (51g §1) with the player looks row 1: 38 u32 columns.
    let mut bytes: Vec<u8> = 38_u32.to_le_bytes().into();
    for _ in 0..38 {
        bytes.extend((ko_formats::tbl::Column::U32 as u32).to_le_bytes());
    }
    bytes.extend(1_u32.to_le_bytes());
    bytes.extend(1_u32.to_le_bytes());
    bytes.extend([0; 37 * 4]);
    let mut key = 0x0816_u16;
    for byte in &mut bytes {
        *byte ^= (key >> 8) as u8;
        key = key
            .wrapping_add(u16::from(*byte))
            .wrapping_mul(0x6081)
            .wrapping_add(0x1608);
    }
    let directory = tempfile::tempdir().unwrap();
    std::fs::create_dir(directory.path().join("data")).unwrap();
    std::fs::write(directory.path().join("data/upc_defaultlooks.tbl"), bytes).unwrap();
    let index = crate::index::ClientIndex::build(directory.path()).unwrap();
    let new_report = || Report::new(Default::default(), Default::default(), BTreeMap::new());
    let sources = Sources::load(&index, &mut new_report());

    // Every clip runs 0..30 at 30 frames a second (1 s) with all four events inside it.
    let table = |count: usize| -> Vec<Clip> {
        (0..count)
            .map(|index| {
                let mut clip = Clip::new(format!("clip_{index}"), 0.0, 30.0);
                clip.rate = 30.0;
                clip.events = [EventKind::Sound0, EventKind::Sound1, EventKind::Hit0]
                    .into_iter()
                    .map(|kind| ClipEvent { kind, frame: 10.0 })
                    .collect();
                clip
            })
            .collect()
    };
    let run = |player: Vec<Clip>, npc: Vec<Clip>, npc_death_effect: i64| {
        let mut assets = Vec::new();
        for (name, clips) in [("player", player), ("npc", npc)] {
            let character = Character::new(
                format!("chr/{name}.skel.glb"),
                format!("chr/{name}.timeline.glb"),
                format!("chr/{name}.csclips"),
            );
            for (id, kind, bytes) in [
                (
                    format!("chr/{name}.csclips"),
                    AssetKind::Animation,
                    ClipTable::new(clips).unwrap().to_toml().into_bytes(),
                ),
                (
                    format!("chr/{name}.cschr"),
                    AssetKind::Character,
                    character.to_toml().into_bytes(),
                ),
            ] {
                assets.push(
                    ValidatedAsset::new(crate::asset::Asset {
                        id: id.parse().unwrap(),
                        kind,
                        role: Role::Client,
                        bytes,
                    })
                    .unwrap(),
                );
            }
        }
        let rows = |rows: Vec<Table>| Table::from_iter([("row".into(), list(rows))]);
        for (file, table) in [
            (
                "tables/looks.toml",
                rows(vec![
                    Table::from_iter([
                        ("id".into(), 1.into()),
                        ("character".into(), "chr/player.cschr".into()),
                        ("death_effect".into(), 7.into()),
                    ]),
                    Table::from_iter([
                        ("id".into(), 2.into()),
                        ("character".into(), "chr/npc.cschr".into()),
                        ("death_effect".into(), npc_death_effect.into()),
                    ]),
                ]),
            ),
            (
                "tables/effects.toml",
                rows(vec![Table::from_iter([("id".into(), 7.into())])]),
            ),
        ] {
            assets.push(ValidatedAsset::toml(file, AssetKind::Table, Role::Both, &table).unwrap());
        }
        let mut package = Package::default();
        package.add(assets).unwrap();
        let mut report = new_report();
        let bindings = BTreeSet::from([("ko_clip_17".to_owned(), 17, None, false)]);
        check_clips(&sources, &bindings, &mut report, &package).unwrap();
        let warnings: Vec<_> = report
            .warnings
            .iter()
            .map(|warning| (warning.file.clone(), warning.reason.clone()))
            .collect();
        (warnings, report.death_clip_seconds.clone())
    };

    // Passing tables: every slot, event and name as the stock ones; nothing is reported, and the five bound death
    // clips (players 8, 9, 10; NPCs 10, 11) last 1 s.
    let (warnings, seconds) = run(table(112), table(18), 7);
    assert_eq!(warnings, []);
    assert_eq!(seconds, BTreeMap::from([(1, 5)]));

    // Failing tables.
    let mut player = table(110);
    player[33].events.clear();
    player[14].events = vec![ClipEvent {
        kind: EventKind::Hit0,
        frame: 31.0,
    }];
    player[36].events.retain(|event| event.kind != EventKind::Hit0);
    player[9].end = 1830.0;
    player[1].events.retain(|event| event.kind != EventKind::Sound1);
    player[32].events.retain(|event| event.kind != EventKind::Sound0);
    player[35].events.retain(|event| event.kind != EventKind::Sound0);
    player[2].name = "moved".into();
    player[17].events.clear();
    let mut npc = table(16);
    // Q-1554: NPC slot 5 is bound to no attack action, so check 2 does not list it; slot 4 (`attack`) is.
    npc[5].events.clear();
    npc[4].events.clear();
    npc[0].events.clear();
    npc[11].rate = 0.25;
    npc[4].name = "swing".into();
    let (warnings, seconds) = run(player, npc, 9);
    let player = |reason: &str| ("chr/player.csclips".to_owned(), reason.to_owned());
    let npc = |reason: &str| ("chr/npc.csclips".to_owned(), reason.to_owned());
    assert_eq!(
        warnings,
        [
            npc(
                "MAP-358 check 1: npc slots absent, with the actions left to the fallback (ENT-056): 16 \
                 (cast_start), 17 (cast_release, shoot)"
            ),
            npc(
                "MAP-358 check 2: npc attack clips without a hit-0 event inside the clip (they strike at arrival, \
                 ENT-061): 4"
            ),
            npc(
                "MAP-358 check 3: npc death clips above 60 s (entities.die_max would cut them): 11 (120.0 s)"
            ),
            npc("MAP-358 check 4: npc clips without their sound events: 0 (sound0)"),
            npc("MAP-358 check 6: npc binding clips that are not the stock slot (MAP-063): 4 (swing)"),
            player(
                "MAP-358 check 1: player slots absent, with the actions left to the fallback (ENT-056): 110 \
                 (emote), 111 (emote)"
            ),
            player(
                "MAP-358 check 2: player attack clips without a hit-0 event inside the clip (they strike at \
                 arrival, ENT-061): 14, 33, 36"
            ),
            player(
                "MAP-358 check 3: player death clips above 60 s (entities.die_max would cut them): 9 (61.0 s)"
            ),
            player("MAP-358 check 4: player clips without their sound events: 1 (sound1), 32 (sound0)"),
            player("MAP-358 check 6: player binding clips that are not the stock slot (MAP-063): 2 (moved)"),
            player("MAP-489: ko_clip_17 clip 17 has no hit-0 event"),
            (
                "tables/looks.toml".to_owned(),
                "MAP-358 check 5: looks row 2 death_effect 9 is not in the effects table".to_owned()
            ),
        ]
    );
    // Players 8 and 10 and NPC 10 last 1 s, player 9 61 s and NPC 11 120 s.
    assert_eq!(seconds, BTreeMap::from([(1, 3), (61, 1), (120, 1)]));
}

/// Synthetic main rows (id, first type, second type, main column 5, main column 15) with one detail row per type
/// (detail column 7, a type-3 row's attribute, = `attribute`), written by the skill table writer.
fn flag_skills(rows: &[(u32, u32, u32, i32, u32)], attribute: i32) -> Package {
    flag_skills_of(rows, attribute, Default::default()).0
}

fn flag_skills_of(
    rows: &[(u32, u32, u32, i32, u32)],
    attribute: i32,
    version: crate::version::ClientVersion,
) -> (Package, Report) {
    let root = tempfile::tempdir().unwrap();
    let mut index = crate::index::ClientIndex::build(root.path()).unwrap();
    index.set_version(version);
    let options = crate::report::RunOptions::default();
    let context = ConversionContext {
        index: &index,
        parsed: &BTreeMap::new(),
        texture_uses: &BTreeMap::new(),
        options: &options,
        package: None,
        unresolved: None,
    };
    let mut sources = Sources::default();
    let mut mains = BTreeMap::new();
    let mut details: BTreeMap<u32, BTreeMap<u32, Vec<Cell>>> = BTreeMap::new();
    for &(id, first, second, column_5, column_15) in rows {
        let mut main: Vec<_> = (0..33).map(|_| Cell::I32(0)).collect();
        main[0] = Cell::U32(id);
        main[2] = Cell::String(b"Synthetic skill".to_vec());
        main[4] = Cell::I32(column_5);
        main[14] = Cell::U32(column_15);
        main[16] = Cell::U32(1010);
        main[26] = Cell::U32(first);
        main[27] = Cell::U32(second);
        mains.insert(id, main);
        for kind in [first, second].into_iter().filter(|&kind| kind != 0) {
            let mut detail: Vec<_> = (0..11).map(|_| Cell::I32(0)).collect();
            detail[0] = Cell::U32(id);
            detail[1] = Cell::I32(1);
            detail[6] = Cell::I32(attribute);
            details.entry(kind).or_default().insert(id, detail);
        }
    }
    let mut tables = vec![("skill_magic_main", mains)];
    tables.extend(details.into_iter().map(|(kind, rows)| {
        let name = match kind {
            1 => "skill_magic_1",
            2 => "skill_magic_2",
            3 => "skill_magic_3",
            _ => "skill_magic_4",
        };
        (name, rows)
    }));
    for (name, rows) in tables {
        let columns = vec![ko_formats::tbl::Column::I32; rows.values().next().unwrap().len()];
        sources.insert_fixture(
            name,
            ko_formats::tbl::Table {
                columns,
                rows,
                row_order: Vec::new(),
                duplicate_rows: 0,
                trailing_bytes: 0,
            },
        );
    }
    let mut report = Report::new(Default::default(), Default::default(), Default::default());
    let mut package = Package::default();
    write(
        &sources,
        None,
        &context,
        &mut BTreeMap::new(),
        &mut report,
        &mut package,
    )
    .unwrap();
    (package, report)
}

// CONV-062 (Q-1836): a ko1298 skill aimed at the ground whose stat effect has no area keeps its rules and loses the
// effect, with a warning; a ko1534 client keeps it (the 1534 output is unchanged).
#[test]
fn conv_062_an_effect_with_no_target_is_dropped_for_another_version() {
    use crate::version::ClientVersion;
    // Skill 101006: type 4 (buff type 1, a max-HP modifier) with no radius, moral 12 (aimed at the ground).
    // Skill 101007: the same aimed at a target (moral 7), which reaches one.
    let rows = [(101006, 4, 0, 0, 12), (101007, 4, 0, 0, 7)];
    let effects = |version| {
        let (package, report) = flag_skills_of(&rows, 0, version);
        let skills: Vec<i64> = package_rows(&package, "skill_effects")
            .unwrap_or_default()
            .iter()
            .filter_map(|row| row["skill"].as_integer())
            .collect();
        let warned = report.warnings.iter().any(|warning| {
            warning.reason.contains("skill 101006 effect omitted") && warning.reason.contains("CONV-062")
        });
        (skills, warned)
    };
    assert_eq!(effects(ClientVersion::Ko1534), (vec![101006, 101007], false));
    assert_eq!(effects(ClientVersion::Ko1298), (vec![101007], true));
}

// MAP-482 (Q-1214): every skill whose first type is 1 carries `melee_strike`. TST-044 (Q-1262): `locks_background`
// goes to the skills with main column 5 = −1, main column 15 = 1 and first type 3.
#[test]
fn map_482_melee_strike_and_locks_background_flags() {
    let package = flag_skills(
        &[
            (101001, 1, 0, 3, 7),
            (101002, 4, 0, 3, 7),
            (101003, 3, 0, -1, 1),
            (101004, 3, 0, -1, 7),
            (101005, 3, 0, 3, 1),
        ],
        0,
    );
    let skills = package_rows(&package, "skills").unwrap();
    let flags = |id: i64| -> Vec<String> {
        skills
            .iter()
            .find(|row| row["id"].as_integer() == Some(id))
            .unwrap()
            .get("flags")
            .and_then(Value::as_array)
            .into_iter()
            .flatten()
            .filter_map(|flag| flag.as_str().map(str::to_owned))
            .collect()
    };
    assert!(flags(101001).contains(&"melee_strike".to_owned()));
    assert!(!flags(101002).contains(&"melee_strike".to_owned()));
    let locks = |id| flags(id).contains(&"locks_background".to_owned());
    assert!(locks(101003));
    assert!(!locks(101001) && !locks(101002) && !locks(101004) && !locks(101005));
}

// MAP-482 `flags`, MAP-525 (SKS-035, Q-1605): `interrupts_casts` goes to skills whose first or second type is 2, or
// whose first or second type is 3 with a type-3 row of attribute 3 (the stock arrow and lightning hits). Read back
// from the written table compiled with the pinned `skills` schema and opened by its reader.
#[test]
fn map_482_525_interrupts_casts_flag_q_1605() {
    let tables = cs_profile::engine::engine_tables().unwrap();
    let interrupts = |rows: &[(u32, u32, u32, i32, u32)], attribute: i32| {
        let package = flag_skills(rows, attribute);
        let path = "tables/skills.toml";
        let compiled = cs_formats::table::compile_with_schema(
            tables.get("skills").unwrap(),
            path,
            &package.asset(&path.parse().unwrap()).unwrap().bytes,
            &cs_formats::table::NoResolver,
            &cs_formats::table::SourceOptions::default(),
        )
        .unwrap();
        let table = cs_profile::EffectiveTables::engine_only(&tables)
            .open("skills", &compiled.bytes)
            .unwrap();
        rows.iter()
            .map(|&(id, ..)| {
                let Some(cs_formats::table::Value::Flags(flags)) = table.get(id).unwrap().get("flags") else {
                    panic!("{id}: flags");
                };
                (id, flags.contains("interrupts_casts"))
            })
            .collect::<BTreeMap<_, _>>()
    };
    // Attribute 3 (lightning) on every type-3 row.
    assert_eq!(
        interrupts(
            &[
                (101001, 2, 0, 3, 7),
                (101002, 1, 2, 3, 7),
                (101003, 3, 0, 3, 7),
                (101004, 1, 3, 3, 7),
                (101005, 1, 0, 3, 7),
                (101006, 4, 0, 3, 7),
            ],
            3,
        ),
        BTreeMap::from([
            (101001, true),
            (101002, true),
            (101003, true),
            (101004, true),
            (101005, false),
            (101006, false),
        ])
    );
    // Another attribute: type 3 alone does not interrupt; type 2 still does.
    assert_eq!(
        interrupts(
            &[(101001, 2, 0, 3, 7), (101003, 3, 0, 3, 7), (101004, 1, 3, 3, 7)],
            1
        ),
        BTreeMap::from([(101001, true), (101003, false), (101004, false)])
    );
}

// MAP-164 (Q-1251): skills 490043, 490077, 490083, 490099 and 490100 fly straight to a point (move kind 0); other
// non-archery projectiles home.
#[test]
fn map_164_listed_skills_fly_to_a_point() {
    let root = tempfile::tempdir().unwrap();
    let index = crate::index::ClientIndex::build(root.path()).unwrap();
    let options = crate::report::RunOptions::default();
    let context = ConversionContext {
        index: &index,
        parsed: &BTreeMap::new(),
        texture_uses: &BTreeMap::new(),
        options: &options,
        package: None,
        unresolved: None,
    };
    let ids = [490043u32, 490077, 490083, 490099, 490100, 490044];
    let mut sources = Sources::default();
    let mut mains = BTreeMap::new();
    let mut details = BTreeMap::new();
    for id in ids {
        let mut main: Vec<_> = (0..33).map(|_| Cell::I32(0)).collect();
        main[0] = Cell::U32(id);
        main[2] = Cell::String(b"Synthetic skill".to_vec());
        main[4] = Cell::I32(-1);
        main[14] = Cell::U32(7);
        main[16] = Cell::U32(1010);
        main[26] = Cell::U32(4);
        mains.insert(id, main);
        let mut detail: Vec<_> = (0..11).map(|_| Cell::I32(0)).collect();
        detail[0] = Cell::U32(id);
        detail[1] = Cell::I32(1);
        details.insert(id, detail);
    }
    for (name, rows) in [("skill_magic_main", mains), ("skill_magic_4", details)] {
        let columns = vec![ko_formats::tbl::Column::I32; rows.values().next().unwrap().len()];
        sources.insert_fixture(
            name,
            ko_formats::tbl::Table {
                columns,
                rows,
                row_order: Vec::new(),
                duplicate_rows: 0,
                trailing_bytes: 0,
            },
        );
    }
    let mut report = Report::new(Default::default(), Default::default(), Default::default());
    let mut package = Package::default();
    write(
        &sources,
        None,
        &context,
        &mut BTreeMap::new(),
        &mut report,
        &mut package,
    )
    .unwrap();
    let skills = package_rows(&package, "skills").unwrap();
    let motion = |id: u32| {
        skills
            .iter()
            .find(|row| row["id"].as_integer() == Some(i64::from(id)))
            .unwrap()["projectile_motion"]
            .as_str()
            .unwrap()
            .to_owned()
    };
    for id in &ids[..5] {
        assert_eq!(motion(*id), "point", "{id}");
    }
    assert_eq!(motion(490044), "homing");
}

// KOP-040 (Q-1260): `skills.repeat_statuses` names the attack-speed and move-speed buffs (5, 6) and the kind-0 heal
// over time (100), as the status catalog names them.
#[test]
fn q_1260_repeat_statuses_name_converted_statuses() {
    let skills: toml::Table = toml::from_str(include_str!("../skills.toml")).unwrap();
    let names: Vec<_> = skills["skills"]["repeat_statuses"]
        .as_array()
        .unwrap()
        .iter()
        .map(|name| name.as_str().unwrap().to_owned())
        .collect();
    let catalog: Vec<_> = [5, 6, 100]
        .map(|id| catalog::status(id).unwrap()["key"].as_str().unwrap().to_owned())
        .into();
    assert_eq!(names, catalog);
}

/// Runs the skill writer over a continuance skill (500039, moral 240), a resurrection scroll (101010, type 5
/// kind 4) and a stone resurrection (101011, type 5 kind 3), with the given switches. The continuance item's
/// `use_consume` is the items' own (`kinds::items` tests).
fn stock_switch_rows(options: &crate::report::RunOptions) -> (Vec<Table>, Vec<Table>) {
    use server_export::{Cell as ExportCell, Column, Storage};

    let root = tempfile::tempdir().unwrap();
    let index = crate::index::ClientIndex::build(root.path()).unwrap();
    let context = ConversionContext {
        index: &index,
        parsed: &BTreeMap::new(),
        texture_uses: &BTreeMap::new(),
        options,
        package: None,
        unresolved: None,
    };
    let mut mains = BTreeMap::new();
    for (id, column_15, first) in [(500039u32, 240, 0), (101010, 25, 5), (101011, 25, 5)] {
        let mut main: Vec<_> = (0..33).map(|_| Cell::I32(0)).collect();
        main[0] = Cell::U32(id);
        main[2] = Cell::String(b"Synthetic skill".to_vec());
        main[14] = Cell::U32(column_15);
        main[16] = Cell::U32(1010);
        main[26] = Cell::U32(first);
        mains.insert(id, main);
    }
    let mut sources = Sources::default();
    sources.insert_fixture(
        "skill_magic_main",
        ko_formats::tbl::Table {
            columns: vec![ko_formats::tbl::Column::I32; 33],
            rows: mains,
            row_order: Vec::new(),
            duplicate_rows: 0,
            trailing_bytes: 0,
        },
    );
    let type_5 = server_export::Table {
        file: "MAGIC_TYPE5.csv".into(),
        columns: ["iNum", "Type", "ExpRecover", "NeedStone"]
            .into_iter()
            .map(|name| Column {
                name: name.into(),
                storage: Storage::Int32,
                default: None,
            })
            .collect(),
        rows: [(101010, 4), (101011, 3)]
            .into_iter()
            .enumerate()
            .map(|(index, (id, kind))| server_export::Row {
                line: index + 2,
                cells: [id, kind, 30, 2].map(ExportCell::Integer).to_vec(),
            })
            .collect(),
        input_rows: 2,
        identical_duplicates: 0,
        distinct_keys: 2,
        magic_type3_shifted: false,
        dropped_rows: Vec::new(),
        rejected_rows: Vec::new(),
    };
    let export = server_export::ServerExport {
        manifest: Default::default(),
        tables: BTreeMap::from([("MAGIC_TYPE5", type_5)]),
        maps: Vec::new(),
        quests: Vec::new(),
        unknown_files: Vec::new(),
        accepted_not_read: BTreeMap::new(),
        backup: None,
        findings: Vec::new(),
    };
    let server = ServerData::new(
        root.path().to_owned(),
        export,
        crate::server::NpcHostility::Peaceful,
    );
    let mut report = Report::new(Default::default(), Default::default(), Default::default());
    let mut package = Package::default();
    write(
        &sources,
        Some(&server),
        &context,
        &mut BTreeMap::new(),
        &mut report,
        &mut package,
    )
    .unwrap();
    (
        package_rows(&package, "skills").unwrap(),
        package_rows(&package, "skill_effects").unwrap(),
    )
}

fn row_of(rows: &[Table], key: &str, id: i64) -> Vec<Table> {
    rows.iter()
        .filter(|row| row[key].as_integer() == Some(id))
        .cloned()
        .collect()
}

fn has_flag(skill: &Table, flag: &str) -> bool {
    skill
        .get("flags")
        .and_then(Value::as_array)
        .is_some_and(|flags| flags.contains(&Value::from(flag)))
}

// CONV-001, MAP-515 (Q-158): the scroll resurrection is aimed at and affects the caster and stays usable when
// dead in both modes; `--ko-scroll-resurrection stock` writes no effect row for kind 4 and changes nothing else.
#[test]
fn conv_001_map_515_scroll_resurrection_switch() {
    use crate::report::{RunOptions, ScrollResurrection};

    let default = stock_switch_rows(&RunOptions::default());
    let stock = stock_switch_rows(&RunOptions {
        ko_scroll_resurrection: Some(ScrollResurrection::Stock),
        ..RunOptions::default()
    });
    for (skills, _) in [&default, &stock] {
        let [scroll] = row_of(skills, "id", 101010).try_into().unwrap();
        assert_eq!(scroll["aim"].as_str(), Some("self"));
        assert_eq!(scroll["affects"].as_str(), Some("self"));
        assert!(has_flag(&scroll, "usable_dead"));
        // MAP-485: kind 3 keeps moral 25's row and is not usable when dead.
        let [stones] = row_of(skills, "id", 101011).try_into().unwrap();
        assert_eq!(stones["aim"].as_str(), Some("target"));
        assert_eq!(stones["affects"].as_str(), Some("dead_friends"));
        assert!(!has_flag(&stones, "usable_dead"));
    }
    let effects = row_of(&default.1, "skill", 101010);
    assert_eq!(effects.len(), 2);
    assert_eq!(effects[0]["kind"].as_str(), Some("resurrect"));
    assert_eq!(effects[0]["order"].as_integer(), Some(0));
    assert_eq!(effects[0]["affects"].as_str(), Some("self"));
    assert_eq!(effects[0]["experience_percent"].as_integer(), Some(30));
    assert!(!effects[0].contains_key("target_item"));
    assert!(!effects[0].contains_key("target_item_count"));
    assert_eq!(effects[1]["status"].as_integer(), Some(602));
    assert!(row_of(&stock.1, "skill", 101010).is_empty());
    // The switch leaves kind 3 and the continuance skill as they are.
    assert_eq!(
        row_of(&stock.1, "skill", 101011),
        row_of(&default.1, "skill", 101011)
    );
    assert_eq!(
        row_of(&stock.1, "skill", 101011)[0]["target_item_count"].as_integer(),
        Some(2)
    );
    assert_eq!(
        row_of(&stock.1, "skill", 500039),
        row_of(&default.1, "skill", 500039)
    );
    assert_eq!(stock.0, default.0);
}

// CONV-001, MAP-537, KOP-300 (Q-197): by default the moral-240 skill has its `extend` row (MAP-508);
// `--ko-continuance stock` writes the skill without the row and changes nothing else. The item's `use_consume` is
// tested with the items (`kinds::items`).
#[test]
fn conv_001_map_537_kop_300_continuance_switch() {
    use crate::report::{Continuance, RunOptions};

    let default = stock_switch_rows(&RunOptions::default());
    let stock = stock_switch_rows(&RunOptions {
        ko_continuance: Some(Continuance::Stock),
        ..RunOptions::default()
    });
    for (skills, _) in [&default, &stock] {
        let [skill] = row_of(skills, "id", 500039).try_into().unwrap();
        assert_eq!(skill["aim"].as_str(), Some("own_status"));
        assert_eq!(skill["affects"].as_str(), Some("self"));
    }
    let [extend] = row_of(&default.1, "skill", 500039).try_into().unwrap();
    assert_eq!(extend["kind"].as_str(), Some("extend"));
    assert_eq!(extend["percent"].as_integer(), Some(100));
    assert_eq!(extend["order"].as_integer(), Some(0));
    assert!(row_of(&stock.1, "skill", 500039).is_empty());
    // The switch leaves the skill rows and the resurrection rows as they are.
    assert_eq!(stock.0, default.0);
    assert_eq!(
        row_of(&stock.1, "skill", 101010),
        row_of(&default.1, "skill", 101010)
    );
    assert_eq!(
        row_of(&stock.1, "skill", 101011),
        row_of(&default.1, "skill", 101011)
    );
}

// KOP-040 (ENT-114, REN-030; Q-1380 to Q-1384): the stock character shadow keys, read back through the pinned
// loader. `fold_keep` and `large_raster` equal the engine's defaults and are written as the spec lists them.
#[test]
fn kop_040_entity_shadow_keys_read_back_q_1380_to_q_1384() {
    use cs_profile::ProfileValue;

    let mut package = Package::default();
    let bindings = BTreeSet::from([("ko_clip_17".to_owned(), 17, None, false)]);
    write_bindings(bindings, &BTreeSet::new(), false, &mut package).unwrap();
    let files = [
        cs_profile::engine::entities::FILE,
        cs_profile::engine::entities::BINDINGS_FILE,
    ]
    .map(|file| {
        let bytes = package.asset(&file.parse().unwrap()).unwrap().bytes.clone();
        (file.to_owned(), bytes)
    });
    let profile = crate::profile::load_written(&["entities"], &files);
    assert_eq!(profile.int("entities.shadow.lod_max"), Some(3));
    assert_eq!(profile.str("entities.shadow.angle_rule"), Some("fold"));
    assert_eq!(
        profile.list("entities.shadow.fold_keep"),
        Some([ProfileValue::Float(4.0), ProfileValue::Float(6.1)].as_slice())
    );
    assert_eq!(profile.str("entities.shadow.mask_frame"), Some("split"));
    assert_eq!(profile.float("entities.shadow.large_raster"), Some(2.2));
    assert_eq!(profile.str("entities.shadow.mask_fill"), Some("vertices"));
    assert_eq!(profile.str("entities.shadow.pass"), Some("after_character"));
    for key in ["fold_keep", "large_raster"] {
        assert!(crate::profile::is_written(
            &profile,
            &format!("entities.shadow.{key}")
        ));
    }
}

// KOP-040 (ENT-114, ENT-081; Q-1589, Q-1590): `entities.shadow.fade` and `entities.plug_looks_opacity` are false,
// read back through the pinned loader and its typed settings (both default true).
#[test]
fn kop_040_shadow_fade_and_plug_looks_opacity_off_q_1589_q_1590() {
    use cs_profile::engine::entities::{EntitySettings, ShadowSettings};

    let mut package = Package::default();
    let bindings = BTreeSet::from([("ko_clip_17".to_owned(), 17, None, false)]);
    write_bindings(bindings, &BTreeSet::new(), false, &mut package).unwrap();
    let files = [
        cs_profile::engine::entities::FILE,
        cs_profile::engine::entities::BINDINGS_FILE,
    ]
    .map(|file| {
        let bytes = package.asset(&file.parse().unwrap()).unwrap().bytes.clone();
        (file.to_owned(), bytes)
    });
    let profile = crate::profile::load_written(&["entities"], &files);
    for key in ["entities.shadow.fade", "entities.plug_looks_opacity"] {
        assert_eq!(profile.bool(key), Some(false), "{key}");
        assert!(crate::profile::is_written(&profile, key), "{key}");
    }
    let shadow = ShadowSettings::from_profile(&profile);
    assert!(!shadow.fade);
    // The stock shadow keeps its alpha at any opacity above 0 and is not drawn at 0.
    assert_eq!(shadow.caster_opacity(0.3), Some(1.0));
    assert_eq!(shadow.caster_opacity(0.0), None);
    assert!(!EntitySettings::from_profile(&profile).plug_looks_opacity);
}

// KOP §11 (ENT-034, Q-1560): `entities.face` `travel`, read back through the pinned loader (default `reported`).
#[test]
fn kop_11_entities_face_travel_reads_back_q_1560() {
    let mut package = Package::default();
    let bindings = BTreeSet::from([("ko_clip_17".to_owned(), 17, None, false)]);
    write_bindings(bindings, &BTreeSet::new(), false, &mut package).unwrap();
    let files = [
        cs_profile::engine::entities::FILE,
        cs_profile::engine::entities::BINDINGS_FILE,
    ]
    .map(|file| {
        let bytes = package.asset(&file.parse().unwrap()).unwrap().bytes.clone();
        (file.to_owned(), bytes)
    });
    let profile = crate::profile::load_written(&["entities"], &files);
    assert_eq!(profile.str("entities.face"), Some("travel"));
    assert!(crate::profile::is_written(&profile, "entities.face"));
}

// MAP-357 (KOP-111): the stock LOD distances and crowding steps; MAP-371 (KOP-110): characters pop in, with no
// placeholder, no load fade and no spawn or removal fades. Read back through the pinned loader.
#[test]
fn map_357_371_lod_tables_and_no_load_placeholder_or_fades() {
    use cs_profile::ProfileValue;

    let mut package = Package::default();
    write_bindings(BTreeSet::new(), &BTreeSet::new(), false, &mut package).unwrap();
    crate::profile::write(&mut package, false, false, false, None).unwrap();
    let files: Vec<_> = [cs_profile::engine::entities::FILE, "profile/lod.toml"]
        .into_iter()
        .map(|file| {
            let bytes = package.asset(&file.parse().unwrap()).unwrap().bytes.clone();
            (file.to_owned(), bytes)
        })
        .collect();
    let profile = crate::profile::load_written(&["entities", "lod"], &files);
    assert_eq!(
        cs_profile::engine::entities::lod_crowding(&profile),
        [30, 60, 100]
    );
    let floats = |value: &ProfileValue| -> Vec<f64> {
        let ProfileValue::List(values) = value else {
            panic!("{value:?}")
        };
        values
            .iter()
            .map(|value| match value {
                ProfileValue::Float(value) => *value,
                ProfileValue::Int(value) => *value as f64,
                other => panic!("{other:?}"),
            })
            .collect()
    };
    let rows: Vec<_> = profile
        .list("lod.thresholds")
        .unwrap()
        .iter()
        .map(floats)
        .collect();
    assert_eq!(
        rows,
        [
            vec![6.0, 18.0, 32.0, 128.0],
            vec![4.0, 12.0, 21.0, 85.0],
            vec![2.66, 8.0, 14.21, 56.8],
            vec![1.77, 5.33, 9.48, 37.9],
        ]
    );
    for key in ["entities.fade_in", "entities.fade_out", "entities.load_fade"] {
        assert_eq!(profile.float(key), Some(0.0), "{key}");
        assert!(crate::profile::is_written(&profile, key), "{key}");
    }
    assert_eq!(profile.str("entities.placeholder"), Some("none"));
}

/// MAP-219: a skill's icon is the texture converted from `UI\skillicon_AA_B.dxt`, AA = the icon number mod 100 as two
/// digits and B = the icon number / 100.
#[test]
fn map_219_skill_icon_files() {
    assert_eq!(icon_asset(5), "ui/skillicon_05_0.ktx2");
    assert_eq!(icon_asset(1234), "ui/skillicon_34_12.ktx2");
    assert_eq!(icon_asset(700), "ui/skillicon_00_7.ktx2");
}

/// One synthetic client skill row (51g §2.12): 33 columns, the given 1-based columns set, the name in column 3.
fn main_row(id: u32, columns: &[(usize, i64)]) -> Vec<Cell> {
    let mut row: Vec<_> = (0..33).map(|_| Cell::I32(0)).collect();
    row[0] = Cell::U32(id);
    row[2] = Cell::String(b"Synthetic skill".to_vec());
    for &(column, value) in columns {
        row[column - 1] = Cell::I32(i32::try_from(value).unwrap());
    }
    row
}

/// One synthetic detail row of `len` columns, the given 1-based columns set.
fn detail_row(id: u32, len: usize, columns: &[(usize, i32)]) -> Vec<Cell> {
    let mut row: Vec<_> = (0..len).map(|_| Cell::I32(0)).collect();
    row[0] = Cell::U32(id);
    for &(column, value) in columns {
        row[column - 1] = Cell::I32(value);
    }
    row
}

fn fixture(rows: BTreeMap<u32, Vec<Cell>>) -> ko_formats::tbl::Table {
    ko_formats::tbl::Table {
        columns: vec![ko_formats::tbl::Column::I32; rows.values().next().unwrap().len()],
        rows,
        row_order: Vec::new(),
        duplicate_rows: 0,
        trailing_bytes: 0,
    }
}

// MAP-480 to MAP-487, MAP-499, MAP-507, MAP-512, MAP-516, MAP-523, MAP-524, MAP-527, MAP-532 and MAP-533: a synthetic
// client skill table with its detail tables, the converted forms and items, through the skill table writer. Main
// columns: 15 moral, 16 required level, 17 class and page, 19 hp cost, 20 weapon family, 21 item, 27 and 28 types.
#[test]
fn map_480_to_527_synthetic_skill_rows() {
    let root = tempfile::tempdir().unwrap();
    let index = crate::index::ClientIndex::build(root.path()).unwrap();
    let options = crate::report::RunOptions::default();
    let context = ConversionContext {
        index: &index,
        parsed: &BTreeMap::new(),
        texture_uses: &BTreeMap::new(),
        options: &options,
        package: None,
        unresolved: None,
    };
    let mut mains = BTreeMap::new();
    let mut add = |id: u32, columns: &[(usize, i64)]| {
        mains.insert(id, main_row(id, columns));
    };
    // MAP-483 page 0 (MAP-523: the class family), MAP-485 moral 1, MAP-487 family 0, MAP-524 hp below 10000.
    add(
        101001,
        &[(15, 1), (16, 5), (17, 1010), (19, 50), (20, 0), (27, 4)],
    );
    // Moral 7, family 9 (no weapon), hp 10001 (MAP-524: 0).
    add(
        101002,
        &[(15, 7), (16, 7), (17, 1010), (19, 10001), (20, 9), (27, 4)],
    );
    // MAP-486 type 2 with NeedArrow 3: item and count; MAP-487 archery: left hand first.
    add(
        101003,
        &[(15, 7), (17, 1010), (20, 9), (21, 391_010_000), (27, 2)],
    );
    // MAP-486 type 3: the item.
    add(
        101004,
        &[(15, 7), (17, 1010), (20, 9), (21, 389_010_000), (27, 3)],
    );
    // MAP-486 type 1: required only; MAP-487 family 7: the bow kinds, left hand first.
    add(
        101005,
        &[(15, 7), (17, 1010), (20, 7), (21, 389_020_000), (27, 1)],
    );
    // MAP-527: a type-4 skill without its detail row; MAP-486: the resurrection stone is no item.
    add(
        101006,
        &[(15, 7), (17, 1010), (20, 9), (21, 379_006_000), (27, 4)],
    );
    // MAP-487 families 21 to 24: none, reported. MAP-484: a skill of class 101 listed for 102, reported.
    add(101007, &[(15, 7), (17, 1020), (20, 22), (27, 4)]);
    // MAP-483 page 5; MAP-516 moral 24 affects only the caster.
    add(105501, &[(15, 24), (16, 10), (17, 1055), (20, 9), (27, 4)]);
    // MAP-512: page 9 is page 0 with no requirement, in the war-commander forms.
    add(106901, &[(15, 7), (16, 60), (17, 1069), (20, 9), (27, 4)]);
    // MAP-483: class 100 is every class of nation 1; class 99 is no class, hidden and reported.
    add(100001, &[(15, 7), (17, 1000), (20, 9), (27, 4)]);
    add(99001, &[(15, 7), (17, 990), (20, 9), (27, 4)]);
    // MAP-532: a skill of 300101 and above is allowed in every form whose type-6 column 23 is 0, and untransformed.
    add(300110, &[(15, 7), (17, 0), (20, 9), (27, 4)]);
    let mut buffs = BTreeMap::new();
    for id in [101001, 101002, 101007, 105501, 106901, 100001, 99001, 300110] {
        buffs.insert(id, detail_row(id, 11, &[(2, 1), (4, 10)]));
    }
    let mut sources = Sources::default();
    sources.insert_fixture("skill_magic_main", fixture(mains));
    sources.insert_fixture("skill_magic_4", fixture(buffs));
    sources.insert_fixture(
        "skill_magic_1",
        fixture(BTreeMap::from([(101005, detail_row(101005, 12, &[]))])),
    );
    sources.insert_fixture(
        "skill_magic_2",
        fixture(BTreeMap::from([(101003, detail_row(101003, 12, &[(6, 3)]))])),
    );
    sources.insert_fixture(
        "skill_magic_3",
        fixture(BTreeMap::from([(
            101004,
            detail_row(101004, 12, &[(3, 1), (4, 100)]),
        )])),
    );
    // Forms (type-6 rows): 400101 a war-commander look, 400102 a form listing skills (column 23 = 0).
    sources.insert_fixture(
        "skill_magic_6",
        fixture(BTreeMap::from([
            (400101, detail_row(400101, 29, &[(5, 31501), (23, 1)])),
            (400102, detail_row(400102, 29, &[(5, 12345), (23, 0)])),
        ])),
    );
    let mut report = Report::new(Default::default(), Default::default(), Default::default());
    let mut package = Package::default();
    emit(
        &mut package,
        "forms",
        [400101, 400102]
            .map(|id| Table::from_iter([("id".into(), id.into())]))
            .into(),
    )
    .unwrap();
    // Items as a converted package holds them: compiled, with no `tables/items.toml`.
    compiled_items(
        &mut package,
        &[(110_000_000, 11), (170_000_000, 70), (171_000_000, 71)],
    );
    let mut text = BTreeMap::new();
    write(&sources, None, &context, &mut text, &mut report, &mut package).unwrap();
    // MAP-482 and MAP-500: names as `ko.skill.<id>`; two of the fixed native-language messages in English.
    assert_eq!(text["ko.skill.101001"], "Synthetic skill");
    assert_eq!(text["ko.extra.frozen"], "You are frozen.");
    assert_eq!(text["ko.extra.petrified"], "You are petrified.");
    let skills = package_rows(&package, "skills").unwrap();
    let skill = |id: i64| {
        skills
            .iter()
            .find(|row| row["id"].as_integer() == Some(id))
            .unwrap_or_else(|| panic!("skill {id}"))
            .clone()
    };
    let ints = |value: &Value| -> Vec<i64> {
        value
            .as_array()
            .unwrap()
            .iter()
            .map(|value| value.as_integer().unwrap())
            .collect()
    };
    let warned = |text: &str| report.warnings.iter().any(|warning| warning.reason == text);

    // MAP-483 and MAP-523: page 0 belongs to the class family; pages 5 to 8 to the class; classes 100 and 99.
    let base = skill(101001);
    assert_eq!(base["name"].as_str(), Some("ko.skill.101001"));
    assert_eq!(ints(&base["classes"]), [101, 105, 106]);
    assert_eq!(base["page"].as_integer(), Some(0));
    assert_eq!(base["required"].as_integer(), Some(5));
    let specialty = skill(105501);
    assert_eq!(ints(&specialty["classes"]), [105]);
    assert_eq!(specialty["page"].as_integer(), Some(5));
    assert_eq!(specialty["required"].as_integer(), Some(10));
    assert_eq!(ints(&skill(100001)["classes"]), (101..=112).collect::<Vec<_>>());
    assert!(ints(&skill(99001)["classes"]).is_empty());
    assert!(has_flag(&skill(99001), "hidden"));
    assert!(warned(
        "MAP-483: skill 99001 has unsupported class/page or pet moral"
    ));
    // MAP-512: page 9 is cast in the war-commander forms, at page 0 with no requirement.
    let commander = skill(106901);
    assert_eq!(ints(&commander["classes"]), [106]);
    assert_eq!(commander["page"].as_integer(), Some(0));
    assert_eq!(commander["required"].as_integer(), Some(0));
    assert_eq!(ints(&commander["forms"]), [400101]);
    assert!(!has_flag(&commander, "hidden"));

    // MAP-484: trees by id and page, ordered by id within the tree; the owner mismatch is reported.
    assert_eq!(base["tree"].as_integer(), Some(1010));
    assert_eq!(base["order"].as_integer(), Some(0));
    assert_eq!(skill(101002)["order"].as_integer(), Some(1));
    assert_eq!(specialty["tree"].as_integer(), Some(1051));
    assert_eq!(commander["tree"].as_integer(), Some(1060));
    assert!(warned("MAP-484: skill 101007 tree owner differs from class 102"));
    assert_eq!(ints(&skill(101007)["classes"]), [102, 107, 108]);
    // MAP-484 form trees and MAP-532: tree 9003 lists the 300101+ skills, allowed in the listing form and untransformed.
    let form_skill = skill(300110);
    assert_eq!(form_skill["tree"].as_integer(), Some(9003));
    assert_eq!(ints(&form_skill["forms"]), [400102]);
    assert_eq!(form_skill["no_form"].as_bool(), Some(true));
    let trees = package_rows(&package, "skill_trees").unwrap();
    let tree = |id: i64| {
        trees
            .iter()
            .find(|row| row["id"].as_integer() == Some(id))
            .unwrap_or_else(|| panic!("tree {id}"))
            .clone()
    };
    assert_eq!(ints(&tree(9003)["forms"]), [400102]);
    for (id, page, button, label) in [
        (1010, 0, 0, 6035),
        (1060, 0, 0, 6035),
        (1051, 5, 1, 6036),
        (1062, 6, 2, 6037),
        (1064, 8, 25, 6039),
        (2111, 5, 22, 6060),
    ] {
        let row = tree(id);
        assert_eq!(row["page"].as_integer(), Some(page), "tree {id}");
        assert_eq!(row["button"].as_integer(), Some(button), "tree {id}");
        assert_eq!(
            row["label"].as_str(),
            Some(format!("ko.text.{label}").as_str()),
            "tree {id}"
        );
        assert_eq!(ints(&row["classes"]), [id / 10], "tree {id}");
    }
    assert!(trees.iter().all(|row| row["id"].as_integer() != Some(1011)));
    assert!(trees.iter().all(|row| row["id"].as_integer() != Some(1054)));

    // MAP-485 and MAP-516.
    assert_eq!(base["aim"].as_str(), Some("self"));
    assert_eq!(base["affects"].as_str(), Some("self"));
    assert_eq!(skill(101002)["aim"].as_str(), Some("target"));
    assert_eq!(skill(101002)["affects"].as_str(), Some("enemies"));
    assert_eq!(specialty["aim"].as_str(), Some("self"));
    assert_eq!(specialty["affects"].as_str(), Some("self"));

    // MAP-486.
    let archery = skill(101003);
    assert_eq!(archery["item"].as_integer(), Some(391_010_000));
    assert_eq!(archery["item_count"].as_integer(), Some(3));
    assert_eq!(skill(101004)["item"].as_integer(), Some(389_010_000));
    assert!(!skill(101004).contains_key("require_item"));
    let melee = skill(101005);
    assert_eq!(melee["require_item"].as_integer(), Some(389_020_000));
    assert!(!melee.contains_key("item"));
    let missing = skill(101006);
    assert!(!missing.contains_key("item") && !missing.contains_key("require_item"));

    // MAP-487.
    assert_eq!(base["weapon_any"].as_bool(), Some(true));
    assert!(!skill(101002).contains_key("weapon") && !skill(101002).contains_key("weapon_any"));
    assert_eq!(ints(&melee["weapon"]), [70, 71]);
    assert_eq!(melee["weapon_hand"].as_str(), Some("left_first"));
    assert_eq!(archery["weapon_hand"].as_str(), Some("left_first"));
    assert!(!skill(101007).contains_key("weapon"));
    assert!(warned("MAP-487: skill 101007 armour-family requirement omitted"));

    // MAP-524.
    assert_eq!(base["hp_cost"].as_integer(), Some(50));
    assert!(!skill(101002).contains_key("hp_cost"));

    // MAP-527 and MAP-507: a skill without its detail row is kept and has no effect; the report lists it.
    let effects = package_rows(&package, "skill_effects").unwrap();
    assert!(
        effects
            .iter()
            .all(|row| row["skill"].as_integer() != Some(101006))
    );
    assert!(
        effects
            .iter()
            .any(|row| row["skill"].as_integer() == Some(101001))
    );
    assert!(warned("MAP-507: skill 101006 missing type-4 detail"));

    // MAP-480: without the export the report names each absent server table.
    assert!(warned("MAP-480: MAGIC absent; using available client columns"));
    assert!(warned(
        "MAP-480: MAGIC_TYPE3 absent; using available client columns"
    ));

    // MAP-499 and MAP-533: the statuses the effects name, with the defaults; size statuses grow in 1 s.
    let statuses = package_rows(&package, "statuses").unwrap();
    let status = |id: i64| {
        statuses
            .iter()
            .find(|row| row["id"].as_integer() == Some(id))
            .unwrap_or_else(|| panic!("status {id}"))
            .clone()
    };
    let buff = status(1);
    assert_eq!(buff["key"].as_str(), Some("ko_buff_1"));
    assert_eq!(buff["repeat_friendly"].as_str(), Some("refuse"));
    assert_eq!(buff["ends_on"], Value::from(vec!["death", "zone_change"]));
    for (id, scale, rate) in [(3, 2.0, 1.0), (601, 0.5, 0.5)] {
        let row = status(id);
        assert_eq!(row["scale"].as_float(), Some(scale), "{id}");
        assert_eq!(row["scale_rate"].as_float(), Some(rate), "{id}");
    }

    // MAP-503: base class to first specialty at level 10, offered; specialty to master not offered.
    let changes: Vec<_> = package_rows(&package, "class_changes")
        .unwrap()
        .iter()
        .map(|row| {
            (
                row["from"].as_integer().unwrap(),
                row["to"].as_integer().unwrap(),
                row["level"].as_integer().unwrap(),
                row["offered"].as_bool().unwrap(),
            )
        })
        .collect();
    for (from, to) in [
        (101, 105),
        (102, 107),
        (103, 109),
        (104, 111),
        (201, 205),
        (202, 207),
        (203, 209),
        (204, 211),
    ] {
        assert!(changes.contains(&(from, to, 10, true)), "{from}");
        assert!(changes.contains(&(to, to + 1, 0, false)), "{to}");
    }
    assert_eq!(changes.len(), 16);
}

// MAP-834 and MAP-851: synthetic `DisguiseRing` rows (key, name, group, skill, item, tag, note) through the form
// choice writer. The three stock opening items take lists 1 to 3, another item the next free list (reported); a row
// whose skill is missing is dropped (reported); an empty note is null. Without opener consumption the stackable
// scroll is the chosen form's item cost; with it, no row carries one.
#[test]
fn map_834_851_form_choices() {
    let row = |id: u32, group: i32, skill: u32, item: u32, tag: u8, note: &str| {
        (
            id,
            vec![
                Cell::U32(id),
                Cell::String(format!("Synthetic {id}").into_bytes()),
                Cell::I32(group),
                Cell::U32(skill),
                Cell::U32(item),
                Cell::U8(tag),
                Cell::String(note.as_bytes().to_vec()),
            ],
        )
    };
    let table = ko_formats::tbl::Table {
        columns: vec![
            ko_formats::tbl::Column::U32,
            ko_formats::tbl::Column::String,
            ko_formats::tbl::Column::I32,
            ko_formats::tbl::Column::U32,
            ko_formats::tbl::Column::U32,
            ko_formats::tbl::Column::U8,
            ko_formats::tbl::Column::String,
        ],
        rows: BTreeMap::from([
            row(1, 10, 500, 379_090_000, 1, ""),
            row(2, 11, 501, 379_093_000, 2, "Synthetic note"),
            row(3, 12, 502, 381_001_000, 3, ""),
            row(4, 13, 503, 123_000_000, 4, ""),
            row(5, 14, 999, 379_090_000, 5, ""),
        ]),
        row_order: Vec::new(),
        duplicate_rows: 0,
        trailing_bytes: 0,
    };
    let mut sources = Sources::default();
    sources.insert_fixture("disguisering", table);
    let written = |consume_opener: bool| {
        let mut package = Package::default();
        emit(
            &mut package,
            "skills",
            (500..=503)
                .map(|id| Table::from_iter([("id".into(), Value::Integer(id))]))
                .collect(),
        )
        .unwrap();
        let mut text = BTreeMap::new();
        let mut report = Report::new(Default::default(), Default::default(), Default::default());
        write_form_choices(&sources, consume_opener, &mut text, &mut report, &mut package).unwrap();
        let rows = package_rows(&package, "form_choices").unwrap();
        (rows, text, report)
    };
    let (rows, text, report) = written(false);
    let ids: Vec<_> = rows.iter().map(|row| row["id"].as_integer().unwrap()).collect();
    assert_eq!(ids, [1, 2, 3, 4]);
    for (row, (list, group, skill, tag)) in
        rows.iter()
            .zip([(1, 10, 500, 1), (2, 11, 501, 2), (3, 12, 502, 3), (4, 13, 503, 4)])
    {
        let id = row["id"].as_integer().unwrap();
        assert_eq!(row["list"].as_integer(), Some(list), "{id}");
        assert_eq!(row["group"].as_integer(), Some(group), "{id}");
        assert_eq!(row["skill"].as_integer(), Some(skill), "{id}");
        assert_eq!(row["tag"].as_integer(), Some(tag), "{id}");
        let name = format!("ko.form_choice.{id}.name");
        assert_eq!(row["name"].as_str(), Some(name.as_str()));
        assert_eq!(text[&name], format!("Synthetic {id}"));
        assert_eq!(row.get("note").is_some(), id == 2, "{id}");
        assert_eq!(
            row.get("cast_item").and_then(Value::as_integer),
            (id == 3).then_some(381_001_000),
            "{id}"
        );
    }
    assert_eq!(text["ko.form_choice.2.note"], "Synthetic note");
    let reasons: Vec<_> = report
        .warnings
        .iter()
        .map(|warning| warning.reason.as_str())
        .collect();
    assert!(reasons.contains(&"MAP-834: unknown opening item 123000000 assigned list 4"));
    assert!(reasons.contains(&"MAP-834 key 5: missing skill 999"));
    let (rows, _, _) = written(true);
    assert!(rows.iter().all(|row| row.get("cast_item").is_none()));
}

// KOP-177: no status persists across logout (`persist` stays at its `none` default) and every status ends on death
// and on a change of zone.
#[test]
fn kop_177_statuses_end_on_zone_change_and_never_persist() {
    let ids = (1..=9)
        .chain([20, 21, 22, 23, 26, 28, 32, 34, 40, 91, 92, 300, 601, 602, 603])
        .chain([101, 199, 201, 299]);
    for id in ids {
        let row = catalog::status(id).unwrap();
        assert!(
            row.get("persist")
                .is_none_or(|persist| persist.as_str() == Some("none")),
            "{id}"
        );
        let ends_on: Vec<_> = row["ends_on"]
            .as_array()
            .unwrap()
            .iter()
            .map(|value| value.as_str().unwrap())
            .collect();
        assert!(
            ends_on.contains(&"death") && ends_on.contains(&"zone_change"),
            "{id}"
        );
    }
}

// MAP-499 row 91 (MAP-519, MAP-520; Q-1607): `ko_stealth` ends on death, a zone change, the stealthed player's attack
// or cast, and being struck, read back from a written statuses table compiled with the pinned `statuses` schema.
#[test]
fn map_499_row_91_stealth_ends_when_struck_q_1607() {
    let tables = cs_profile::engine::engine_tables().unwrap();
    let mut document = Table::new();
    document.insert("row".into(), list([catalog::status(91).unwrap()]));
    let compiled = cs_formats::table::compile_with_schema(
        tables.get("statuses").unwrap(),
        "tables/statuses.toml",
        toml::to_string(&document).unwrap().as_bytes(),
        &cs_formats::table::NoResolver,
        &cs_formats::table::SourceOptions::default(),
    )
    .unwrap();
    let table = cs_profile::EffectiveTables::engine_only(&tables)
        .open("statuses", &compiled.bytes)
        .unwrap();
    let Some(cs_formats::table::Value::Flags(ends_on)) = table.get(91u32).unwrap().get("ends_on") else {
        panic!("ends_on");
    };
    assert_eq!(
        ends_on.names().collect::<Vec<_>>(),
        ["death", "zone_change", "attack", "cast", "struck"]
    );
}

// MAP-779: the server-only guard summons 110826 and 210826 are not converted: the skill writer writes no skill row,
// effect or name for them and follows no icon of theirs, while a neighbouring skill converts.
#[test]
fn map_779_server_only_guard_summons_are_not_converted() {
    let root = tempfile::tempdir().unwrap();
    let index = crate::index::ClientIndex::build(root.path()).unwrap();
    let options = crate::report::RunOptions::default();
    let context = ConversionContext {
        index: &index,
        parsed: &BTreeMap::new(),
        texture_uses: &BTreeMap::new(),
        options: &options,
        package: None,
        unresolved: None,
    };
    let mut mains = BTreeMap::new();
    let mut buffs = BTreeMap::new();
    for (id, icon) in [(110826, 826), (210826, 827), (101001, 101)] {
        mains.insert(
            id,
            main_row(id, &[(15, 7), (17, 1010), (20, 9), (27, 4), (33, icon)]),
        );
        buffs.insert(id, detail_row(id, 11, &[(2, 1), (4, 10)]));
    }
    let mut sources = Sources::default();
    sources.insert_fixture("skill_magic_main", fixture(mains));
    sources.insert_fixture("skill_magic_4", fixture(buffs));
    let icons: Vec<_> = icon_references(&sources).collect();
    assert_eq!(icons, [icon_asset(101).replace(".ktx2", ".dxt")]);
    let mut report = Report::new(Default::default(), Default::default(), Default::default());
    let mut package = Package::default();
    let mut text = BTreeMap::new();
    write(&sources, None, &context, &mut text, &mut report, &mut package).unwrap();
    let skills = package_rows(&package, "skills").unwrap();
    let ids: Vec<_> = skills.iter().map(|row| row["id"].as_integer().unwrap()).collect();
    assert_eq!(ids, [101001]);
    for id in ["110826", "210826"] {
        assert!(!text.contains_key(&format!("ko.skill.{id}")), "{id}");
    }
    assert!(
        package_rows(&package, "skill_effects")
            .unwrap()
            .iter()
            .all(|row| !matches!(
                row.get("skill").and_then(Value::as_integer),
                Some(110826 | 210826)
            ))
    );
}

/// Adds `rows` of (id, kind) to `package` as the compiled items table, through the converter's own items compiler.
fn compiled_items(package: &mut Package, rows: &[(u32, u16)]) {
    let schema = Schema::new(vec![
        ColumnDef::scalar("id", ScalarType::int(IntType::U32)).key(),
        ColumnDef::scalar("kind", ScalarType::int(IntType::U16)),
    ])
    .unwrap();
    let rows = rows
        .iter()
        .map(|&(id, kind)| {
            Table::from_iter([
                ("id".into(), i64::from(id).into()),
                ("kind".into(), i64::from(kind).into()),
            ])
        })
        .collect();
    package
        .add(vec![
            crate::items::compile_items("items", Role::Both, &schema, rows).unwrap(),
        ])
        .unwrap();
}

/// A server row of `table` with the integer columns `columns`.
fn export_table(table: &str, columns: &[(&str, i32)]) -> server_export::Table {
    server_export::Table {
        file: format!("{table}.csv").into(),
        columns: columns
            .iter()
            .map(|&(name, _)| server_export::Column {
                name: name.to_owned().into(),
                storage: server_export::Storage::Int32,
                default: None,
            })
            .collect(),
        rows: vec![server_export::Row {
            line: 2,
            cells: columns
                .iter()
                .map(|&(_, value)| server_export::Cell::Integer(value))
                .collect(),
        }],
        input_rows: 1,
        identical_duplicates: 0,
        distinct_keys: 1,
        magic_type3_shifted: false,
        dropped_rows: Vec::new(),
        rejected_rows: Vec::new(),
    }
}

#[test]
fn conv_070_a_later_value_of_unknown_meaning_counts_unless_the_server_gives_it() {
    // CONV-070, 51g §2.35A (Q-2315): main columns 15, 17, 20 and 27 (from 1), and type-4 column 2.
    let mut main: Vec<_> = (0..33).map(|_| Cell::I32(0)).collect();
    main[14] = Cell::I32(37);
    main[16] = Cell::I32(3200);
    main[19] = Cell::I32(254);
    main[26] = Cell::I32(10);
    let mut buff: Vec<_> = (0..26).map(|_| Cell::I32(0)).collect();
    buff[1] = Cell::I32(170);
    assert_eq!(
        later_unknown_values(Some(&main), None, Some((Some(&buff), None))),
        vec![
            ("target_kind", 37),
            ("class_page", 3200),
            ("weapon_family", 254),
            ("first_detail_type", 10),
            ("buff_type", 170),
        ]
    );
    // The server's row gives the moral, the page and the type, whatever their value; the weapon family is the
    // client's alone. A buff type of a skill that uses no type 4 is not looked at.
    let magic = export_table("MAGIC", &[("Moral", 37), ("Skill", 3200), ("Type1", 10)]);
    let magic = Some((&magic, &magic.rows[0]));
    let type4 = export_table("MAGIC_TYPE4", &[("BuffType", 170)]);
    assert_eq!(
        later_unknown_values(
            Some(&main),
            magic,
            Some((Some(&buff), Some((&type4, &type4.rows[0]))))
        ),
        vec![("weapon_family", 254)]
    );
    assert_eq!(
        later_unknown_values(Some(&main), magic, None),
        vec![("weapon_family", 254)]
    );
    // 1534's values are known: 8 is new, 7 is not; 1129 is 1534's last page, 1130 the first new one.
    for (at, known, new) in [(14, 7, 8), (16, 1129, 1130), (19, 9, 254), (26, 9, 10)] {
        let mut row: Vec<_> = (0..33).map(|_| Cell::I32(0)).collect();
        row[at] = Cell::I32(known);
        assert!(
            later_unknown_values(Some(&row), None, None).is_empty(),
            "{at} {known}"
        );
        row[at] = Cell::I32(new);
        assert_eq!(
            later_unknown_values(Some(&row), None, None).len(),
            1,
            "{at} {new}"
        );
    }
    for (value, unknown) in [
        (36, false),
        (37, true),
        (40, false),
        (55, false),
        (161, false),
        (195, true),
    ] {
        assert_eq!(later_value_unknown("buff_type", value), unknown, "{value}");
    }
}

/// MAP-499 (Q-2450): the check lists a damaging or stunning skill whose status does not act on a monster, by status;
/// with MAP-499's statuses no harm over time and no stun is idle there, and a heal over time is not damaging.
#[test]
fn map_499_q2450_damaging_skills_whose_status_is_idle_on_monsters() {
    let effect = |skill: i64, kind: &str, status: i64, beneficial: bool| {
        Table::from_iter([
            ("skill".to_owned(), Value::Integer(skill)),
            ("kind".to_owned(), Value::String(kind.into())),
            ("status".to_owned(), Value::Integer(status)),
            ("beneficial".to_owned(), Value::Boolean(beneficial)),
        ])
    };
    let effects = [
        effect(1, "over_time", 201, false),
        effect(2, "over_time", 101, true),
        effect(3, "status", catalog::STUN, false),
        effect(4, "status", 40, false),
    ];
    let statuses: Vec<Table> = [40, 101, 201, catalog::STUN]
        .into_iter()
        .filter_map(catalog::status)
        .collect();
    assert!(idle_on_monsters(&effects, &statuses).is_empty());
    // A harm over time on a status that stays off monsters is listed, the slow (not damaging) is not.
    let mut idle = statuses.clone();
    for row in &mut idle {
        row.insert("npc_effect".into(), Value::Boolean(false));
    }
    let found = idle_on_monsters(&effects, &idle);
    let keys: Vec<&str> = found.keys().map(String::as_str).collect();
    assert_eq!(keys, ["ko_harm_over_time_1", "ko_stun"]);
    assert_eq!(found["ko_harm_over_time_1"], BTreeSet::from([1]));
}

/// MAP-483: the hidden skills of a known kind are counted into one line per kind; any other keeps its own line.
#[test]
fn map_483_hidden_skills_of_a_known_kind_fold_into_one_line() {
    assert_eq!(HiddenKind::of(301_011, 1, 13), Some(HiddenKind::Pet));
    assert_eq!(HiddenKind::of(301_027, 100, 33), Some(HiddenKind::Pet));
    assert_eq!(HiddenKind::of(113_001, 113, 1), Some(HiddenKind::LaterClass));
    assert_eq!(HiddenKind::of(215_501, 215, 1), Some(HiddenKind::LaterClass));
    assert_eq!(HiddenKind::of(491_001, 320, 1), Some(HiddenKind::Item));
    assert_eq!(HiddenKind::of(106_018, 410, 1), Some(HiddenKind::LaterSystem));
    assert_eq!(HiddenKind::of(99_001, 99, 1), None);
    assert_eq!(HiddenKind::of(116_001, 116, 1), None);
    assert!(
        HiddenKind::Item
            .line(235)
            .starts_with("MAP-483: 235 item skills of class codes 300 to 364 hidden")
    );
    assert_eq!(
        HiddenKind::Commander.line(24),
        "MAP-483: 24 commander skills hidden: the server data has no commander form"
    );
    assert!(
        HiddenKind::ClientOnlyCommander
            .line(69)
            .starts_with("MAP-483: 69 commander skills of the client table alone")
    );
}
