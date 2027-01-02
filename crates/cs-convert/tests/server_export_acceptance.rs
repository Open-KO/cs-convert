mod pack_support;
#[path = "common/program.rs"]
mod program;
mod zone_fixture;

use std::{
    collections::{BTreeMap, BTreeSet},
    env, fs,
    path::{Path, PathBuf},
    process::{Command, Output},
};

use ko_formats::zones::{Layout, PETAL_TEXTURES, SNOW_TEXTURE};
use serde_json::{Value, json};
use toml::Table;

const CONVERT: &str = env!("CARGO_BIN_EXE_cs-convert");

type Csv = (&'static str, &'static str, &'static [&'static str]);
const EXPORT: &[Csv] = &[
    (
        "K_MONSTER",
        "sSid,sPid,sSize,byGroup,byActType,byType,byFamily,sLevel,iExp,iHpPoint,sAc,sHitRate,sEvadeRate,sDamage,sAttackDelay,bySpeed1,bySpeed2,sStandtime,sFireR,sColdR,sLightningR,sPoisonR,sBulk,byAttackRange,bySearchRange,byTracingRange,byDirectAttack,strName,sMpPoint,iMagic1,iWeapon1",
        &[
            "9,6200,125,3,4,3,6,12,123,100,-2,28,29,30,1250,0,5,3200,13,14,15,16,120,3,4,5,2,한글,-5,1123,12345",
            "10,7,100,3,0,0,0,1,5,20,1,4,4,4,1000,2,5,1000,0,0,0,0,100,2,3,4,0,표본,10,0,0",
        ],
    ),
    (
        "K_NPC",
        "sSid,sPid,sSize,byGroup,byActType,byType,byFamily,sLevel,iExp,iHpPoint,sAc,sHitRate,sEvadeRate,sDamage,sAttackDelay,bySpeed1,bySpeed2,sStandtime,sFireR,sColdR,sLightningR,sPoisonR,sBulk,byAttackRange,bySearchRange,byTracingRange,byDirectAttack",
        &[
            "9,7,100,3,4,11,0,1,0,20,1,4,4,4,1000,2,5,1000,0,0,0,0,100,2,3,4,1",
            "11,7,100,3,4,10,0,1,0,20,1,4,4,4,1000,2,5,1000,0,0,0,0,100,2,3,4,1",
        ],
    ),
    (
        "K_NPCPOS",
        "ZoneID,NpcID,ActType,RegenType,DungeonFamily,LeftX,TopZ,RightX,BottomZ,LimitMinZ,LimitMinX,LimitMaxX,LimitMaxZ,NumNPC,RegTime,DotCnt,path",
        &["1,9,1,0,0,8,8,12,12,0,0,0,0,1,15,0,"],
    ),
    (
        "ZONE_INFO",
        "ZoneNo,strZoneName,InitX,InitZ",
        &[
            "1,SaMpLe.SmD   ,750,850",
            "2,sample.smd,400,500",
            "30,sample.smd,400,500",
            "11,sample.smd,400,500",
            "12,sample.smd,400,500",
            "102,sample.smd,400,500",
            "62,sample.smd,100,200", // Ordinary mapping collides with war zone 102.
        ],
    ),
    (
        "START_POSITION",
        "ZoneID,sKarusX,sKarusZ,sElmoradX,sElmoradZ,bRangeX,bRangeZ,sKarusGateX,sKarusGateZ,sElmoGateX,sElmoGateZ",
        &[
            "11,50,60,70,80,3,4,ignored,ignored,ignored,ignored",
            "30,5,6,7,8,3,4,,,,",
        ],
    ),
    (
        "HOME",
        "Nation,ElmoZoneX,ElmoZoneZ,ElmoZoneLX,ElmoZoneLZ,KarusZoneX,KarusZoneZ,KarusZoneLX,KarusZoneLZ,FreeZoneX,FreeZoneZ,FreeZoneLX,FreeZoneLZ,BattleZoneX,BattleZoneZ,BattleZoneLX,BattleZoneLZ",
        &[
            "1,10,11,2,3,12,13,4,5,14,15,6,7,16,17,8,9",
            "2,20,21,2,3,22,23,4,5,24,25,6,7,26,27,8,9",
        ],
    ),
    ("EVENT", "ZoneNum,EventNum,Type,Exec1,Exec2,Exec3", &[]),
    ("LEVEL_UP", "level,Exp", &["1,123", "2,321"]),
    (
        "COEFFICIENT",
        "sClass,ShortSword,Sword,Axe,Club,Spear,Staff,Bow,Hp,Mp,Sp,Ac,Hitrate,Evasionrate",
        &["101,0.1,0.2,0.3,0.4,0.5,0.6,0.7,0.8,0.9,1.0,1.1,1.2,1.3"],
    ),
    (
        "ITEM",
        "Num,Kind,Slot,Damage,Delay,Range,Duration,Ac,Hitrate,Evasionrate,FireDamage,IceDamage,LightningDamage,PoisonDamage,HPDrain,MPDamage,MPDrain,MirrorDamage,StrB,StaB,DexB,IntelB,MaxHpB,MaxMpB",
        &["12345,11,5,8,2,3,4,9,10,15,1,2,3,4,5,6,7,8,11,12,13,14,19,20"],
    ),
    (
        "K_MONSTER_ITEM",
        "sIndex,iItem01,iItem02,iItem03,iItem04,iItem05,sPersent01,sPersent02,sPersent03,sPersent04,sPersent05",
        &["1,12345,0,0,0,0,10000,0,0,0,0"],
    ),
];

const C5_EXPORT: &[Csv] = &[
    (
        "MAKE_ITEM_GRADECODE",
        "byItemIndex,byGrade_1,byGrade_2,byGrade_3,byGrade_4,byGrade_5,byGrade_6,byGrade_7,byGrade_8,byGrade_9",
        &["2,-1,2,3,4,5,6,7,8,9"],
    ),
    (
        "MAKE_WEAPON",
        "byLevel,sClass_1,sClass_2,sClass_3,sClass_4,sClass_5,sClass_6,sClass_7,sClass_8,sClass_9,sClass_10,sClass_11,sClass_12",
        &["3,-1,2,3,4,5,6,7,8,9,10,11,12"],
    ),
    (
        "MAKE_DEFENSIVE",
        "byLevel,sClass_1,sClass_2,sClass_3,sClass_4,sClass_5,sClass_6,sClass_7",
        &["4,-1,2,3,4,5,6,7"],
    ),
    (
        "MAKE_ITEM_LARECODE",
        "byLevelGrade,sLareItem,sMagicItem,sGereralItem,sUpgradeItem",
        &["5,-1,2,3,ignored"],
    ),
    (
        "MAGIC",
        "MagicNum,EnName,KrName,Description,BeforeAction,TargetAction,SelfEffect,FlyingEffect,TargetEffect,Moral,SkillLevel,Skill,Msp,HP,ItemGroup,UseItem,CastTime,ReCastTime,SuccessRate,Type1,Type2,Range,Etc",
        &["101,Sample,Local,Detail,-5,6,7,8,9,10,11,12,13,14,15,16,17,18,19,20,21,22,23"],
    ),
    (
        "MAGIC_TYPE1",
        "iNum,Name,Description,Type,HitRate,Hit,AddDamage,Delay,ComboType,ComboCount,ComboDamage,Range",
        &["101,Sample,Detail,4,5,6,-7,8,9,10,11,12"],
    ),
    (
        "MAGIC_TYPE2",
        "iNum,Name,Description,HitType,HitRate,AddDamage,AddRange,NeedArrow",
        &["101,Sample,Detail,4,5,-6,7,8"],
    ),
    (
        "MAGIC_TYPE3",
        "iNum,Radius,Angle,DirectType,FirstDamage,EndDamage,TimeDamage,Duration,Attribute",
        &["101,2,33,4,-5,66,-7,8,9"],
    ),
    (
        "MAGIC_TYPE4",
        "iNum,BuffType,Radius,Duration,AttackSpeed,Speed,AC,Attack,MaxHP,HitRate,AvoidRate,Str,Sta,Dex,Intel,Cha,FireR,ColdR,LightningR,MagicR,DiseaseR,PoisonR",
        &["101,2,3,4,5,6,-7,8,9,10,11,-12,13,14,15,16,17,18,19,20,21,22"],
    ),
    (
        "MAGIC_TYPE5",
        "iNum,Name,Description,Type,ExpRecover,NeedStone",
        &["101,Sample,Detail,4,5,6"],
    ),
    (
        "MAGIC_TYPE8",
        "iNum,Name,Description,Target,Radius,WarpType,ExpRecover",
        &["101,Sample,Detail,4,5,6,7"],
    ),
];

const C5_UNREAD: &[&str] = &[
    "MAKE_ITEM",
    "ITEM_GROUP",
    "K_NPC_ITEM",
    "MAGIC_TYPE6",
    "MAGIC_TYPE7",
    "MAGIC_TYPE9",
];

fn fixture() -> tempfile::TempDir {
    let base = env::temp_dir();
    tempfile::tempdir_in(base).unwrap()
}

fn write(path: &Path, bytes: impl AsRef<[u8]>) {
    fs::create_dir_all(path.parent().unwrap()).unwrap();
    fs::write(path, bytes).unwrap();
}

fn names(id: i32, name: &[u8], extra_columns: usize) -> Vec<u8> {
    let mut bytes: Vec<_> = [2 + extra_columns as i32, 6, 7]
        .into_iter()
        .chain(std::iter::repeat_n(6, extra_columns))
        .chain([1, id, name.len() as i32])
        .flat_map(i32::to_le_bytes)
        .chain(name.iter().copied())
        .chain(std::iter::repeat_n(0, extra_columns * 4))
        .collect();
    encipher(&mut bytes);
    bytes
}

fn encipher(bytes: &mut [u8]) {
    let mut key = 0x0816_u16;
    for byte in bytes {
        *byte ^= (key >> 8) as u8;
        key = key
            .wrapping_add(u16::from(*byte))
            .wrapping_mul(0x6081)
            .wrapping_add(0x1608);
    }
}

fn client(root: &Path) {
    let zones = zone_fixture::conversion_table_with_ids(20, (300, 0), 620);
    let placement = zone_fixture::placement_with_event_kind(Layout::Current, 5);
    let objects = ko_formats::zones::ObjectPlacement::from_slice(&placement).unwrap();
    let shape = placement[objects.objects[0].shape_bytes.clone()].to_vec();
    for (file, bytes) in [
        ("data/Zones.tbl", zones),
        // 51g §1: `_us` tables are Windows-1252; 0xF1 is "ñ".
        ("data/Mob_us.tbl", names(9, b"Se\xf1or", 2)),
        ("data/NPC_us.tbl", names(9, b"Guard", 5)),
        ("data/Sound.tbl", zone_fixture::sound_table(&[5, 6, 8, 9])),
        ("fixture/sample.gtd", zone_fixture::conversion_terrain()),
        ("fixture/sample.opd", placement),
        ("fixture/sample.opdext", zone_fixture::conversion_extra()),
        ("fixture/sample.opdsub", zone_fixture::effects(Layout::Current)),
        ("fixture/flame.fxb", zone_fixture::empty_bundle()),
        ("fixture/sample.n3sky", zone_fixture::sky()),
        ("fixture/sample.glo", zone_fixture::lights()),
        ("fixture/sample.n3shape", shape),
        ("fixture/minimap.dxt", zone_fixture::dxt()),
    ] {
        write(&root.join(file), bytes);
    }
    for path in [SNOW_TEXTURE].into_iter().chain(PETAL_TEXTURES) {
        write(&root.join(path), zone_fixture::dxt());
    }
    for i in 0..10 {
        write(
            &root.join(format!("fixture/texture-{i}.tga")),
            zone_fixture::tga(),
        );
    }
    program::write_program(root);
}

fn export(root: &Path, cp949: bool, quote: bool, reverse: bool, shuffle: bool, extra: &[Csv]) {
    let encoding = if cp949 { "cp949" } else { "utf-8" };
    write(
        &root.join("export.toml"),
        format!("format = 1\nencoding = '{encoding}'\nexported = 'synthetic tool'\n"),
    );
    let mut map = Vec::new();
    map.extend(33_i32.to_le_bytes());
    map.extend(4_f32.to_le_bytes());
    map.resize(8 + 33 * 33 * 4, 0);
    map.extend(128_f32.to_le_bytes());
    map.extend(128_f32.to_le_bytes());
    // No faces, 8 × 8 absent collision cells, and one warp point (group 11). Its index is 15, the event id of the
    // client placement's kind-5 object: MAP-553 pairs them by id (Q-1574).
    map.resize(map.len() + (1 + 8 * 8) * 4, 0);
    map.extend(1_i32.to_le_bytes());
    map.extend(0_i32.to_le_bytes());
    for value in [15_i16, 5, 11, 0] {
        map.extend(value.to_le_bytes());
    }
    for value in [1_f32, 2.0, 3.0] {
        map.extend(value.to_le_bytes());
    }
    for index in 0..33 * 33 {
        let value: i16 = if index == 2 * 33 + 3 { 40 } else { 1 };
        map.extend(value.to_le_bytes());
    }
    // No respawn areas. One warp from group 11 to stock zone 102.
    map.extend(0_i32.to_le_bytes());
    map.extend(1_i32.to_le_bytes());
    map.extend(111_i16.to_le_bytes());
    for (text, size) in [(b"War gate".as_slice(), 32), (b"Entering {war}".as_slice(), 256)] {
        map.extend(text);
        map.resize(map.len() + size - text.len(), 0);
    }
    map.extend(0_u16.to_le_bytes()); // Padding
    map.extend(0_u32.to_le_bytes()); // Price
    map.extend(102_i16.to_le_bytes());
    map.extend(0_u16.to_le_bytes()); // Padding
    for value in [8_f32, 0.0, 8.0, 1.0] {
        map.extend(value.to_le_bytes());
    }
    map.extend([0; 4]); // Nation and padding
    write(&root.join("maps/sample.smd"), map);
    write(&root.join("K_WARPINFO.csv"), [0xff]);
    for &(name, header, rows) in EXPORT.iter().chain(extra) {
        let coefficients: Vec<_>;
        let mut rows = if name == "COEFFICIENT" {
            // KOP-062 requires one coefficient row for every emitted class.
            let factors = rows[0].split_once(',').unwrap().1;
            coefficients = (101..=112)
                .chain(201..=212)
                .map(|class| format!("{class},{factors}"))
                .collect();
            coefficients.iter().map(String::as_str).collect()
        } else {
            rows.to_vec()
        };
        if shuffle {
            rows.reverse();
        }
        rows.insert(0, header);
        let mut csv = String::new();
        for row in rows {
            let mut cells: Vec<_> = row
                .split(',')
                .map(|cell| {
                    if quote {
                        format!("\"{cell}\"")
                    } else {
                        cell.to_owned()
                    }
                })
                .collect();
            if reverse {
                cells.reverse();
            }
            csv.push_str(&cells.join(","));
            csv.push_str(if quote { "\r\n" } else { "\n" });
        }
        let bytes = if cp949 {
            csv.replace("한글", "\u{c7}\u{d1}\u{b1}\u{db}")
                .replace("표본", "\u{c7}\u{a5}\u{ba}\u{bb}")
                .chars()
                .map(|ch| u8::try_from(u32::from(ch)).unwrap())
                .collect()
        } else {
            csv.into_bytes()
        };
        write(&root.join(format!("{name}.csv")), bytes);
    }
}

fn convert(client: &Path, server: Option<&Path>, out: &Path, args: &[&str]) -> Output {
    let mut cmd = Command::new(CONVERT);
    cmd.arg("convert")
        .arg("--client")
        .arg(client)
        .arg("--out")
        .arg(out);
    if let Some(server) = server {
        cmd.arg("--server").arg(server);
    }
    let mut result = cmd.args(args).output().unwrap();
    if !result.status.success()
        && result.stderr.is_empty()
        && !args.contains(&"--strict")
        && let Ok(bytes) = fs::read(out.join("report.json"))
    {
        let report: Value = serde_json::from_slice(&bytes).unwrap();
        result.stderr = report["errors"].to_string().into_bytes();
    }
    result
}

fn check(output: Output, code: i32) {
    assert_eq!(
        output.status.code(),
        Some(code),
        "{}",
        String::from_utf8_lossy(&output.stderr)
    );
}

fn output_files(path: &Path) -> BTreeMap<PathBuf, Vec<u8>> {
    fn visit(root: &Path, path: &Path, files: &mut BTreeMap<PathBuf, Vec<u8>>) {
        for child in fs::read_dir(path).unwrap() {
            let path = child.unwrap().path();
            if path.is_dir() {
                visit(root, &path, files);
            } else {
                files.insert(
                    path.strip_prefix(root).unwrap().to_owned(),
                    fs::read(path).unwrap(),
                );
            }
        }
    }
    let mut files = BTreeMap::new();
    visit(path, path, &mut files);
    files
}

fn report(out: &Path) -> Value {
    serde_json::from_slice(&fs::read(out.join("report.json")).unwrap()).unwrap()
}

fn rows(out: &Path, name: &str) -> Vec<Table> {
    let table: Table =
        toml::from_str(&fs::read_to_string(out.join(format!("ko1534.base/tables/{name}.toml"))).unwrap())
            .unwrap();
    table["row"]
        .as_array()
        .unwrap()
        .iter()
        .map(|row| row.as_table().unwrap().clone())
        .collect()
}

#[test]
fn map_740_map_760_companions_follow_server_inputs_and_switches() {
    let root = fixture();
    let client_root = root.path().join("client");
    let server = root.path().join("server");
    client(&client_root);
    export(&server, false, false, false, false, C5_EXPORT);
    for (label, args, enabled) in [
        ("enabled", &[][..], true),
        ("disabled", &["--ko-familiars-enabled", "false"][..], false),
    ] {
        let out = root.path().join(label);
        check(convert(&client_root, Some(&server), &out, args), 0);
        assert!(rows(&out, "companion_kinds").is_empty());
        assert_eq!(report(&out)["server"]["c7_rows"]["familiar_kinds"], 0);
        let package = out.join("ko1534.base");
        let shared: Table =
            toml::from_str(&fs::read_to_string(package.join("profile/companions.toml")).unwrap()).unwrap();
        let world: Table =
            toml::from_str(&fs::read_to_string(package.join("profile/world/companions.toml")).unwrap())
                .unwrap();
        let mut shared_familiar: Table = toml::from_str(r#"loot_supply = "kind = 170""#).unwrap();
        if enabled {
            shared_familiar.insert("slot".into(), 13.into());
        }
        assert_eq!(
            shared,
            Table::from_iter([("familiars".into(), shared_familiar.into())])
        );
        let expected_world: Table = toml::from_str(
            r#"
            [familiars]
            satiety_start = 10000
            satiety_decay = 50
            hungry_refuses = true
            experience_percent = 10
            death_loss = 5
            revive_hp = 10
            revive_delay = 30.0
            dismiss_on_owner_death = true
            follow_zone = true
            summon_at_login = false
            zones = []
            loot_range = 50.0
            owner_range = 100.0
            loot_interval = 1.0
            loot_consumes = 0
            loot_fallback = "protect"
            name_max = 16
            name_chars = "ascii"
            unique_names = true
            max_per_character = 5
            entity_name = "template"

            [guards]
            max = 1
            dismiss_on_owner_death = false

            [companions]
            command_range = 100.0
            leash = 40.0
            speech_interval = 5.0
            monsters_search = false
            "#,
        )
        .unwrap();
        assert_eq!(world, expected_world);
        let manifest: Table =
            toml::from_str(&fs::read_to_string(package.join("profile/profile.toml")).unwrap()).unwrap();
        let groups = manifest["parts"]["values"].as_array().unwrap();
        for group in ["companions", "companions_world"] {
            assert!(groups.iter().any(|value| value.as_str() == Some(group)));
        }
        assert_eq!(
            rows(&out, "item_services")
                .iter()
                .any(|row| row["key"].as_str() == Some("familiar")),
            enabled
        );
    }
}

#[test]
fn t_svd_06_byte_identical_exports_and_client_only_regression() {
    let root = fixture();
    let client_root = root.path().join("client");
    let server = root.path().join("server");
    client(&client_root);
    let mut baseline = None;
    for (i, (cp949, quote, reverse, shuffle)) in [
        // Repeat the same export at jobs 8 before varying the input representation.
        (false, false, false, false),
        (false, false, false, false),
        (false, true, true, false),
        (true, false, true, false),
        (true, true, false, false),
        (false, false, false, true),
    ]
    .into_iter()
    .enumerate()
    {
        export(&server, cp949, quote, reverse, shuffle, C5_EXPORT);
        let out = root.path().join(format!("out{i}"));
        check(
            convert(
                &client_root,
                Some(&server),
                &out,
                &["--jobs", if i == 0 { "1" } else { "8" }],
            ),
            0,
        );
        let mut files = output_files(&out);
        // Shuffling rows moves source-line findings. Compare every package byte.
        let report = files.remove(Path::new("report.json")).unwrap();
        let (expected, expected_report) = baseline.get_or_insert_with(|| (files.clone(), report.clone()));
        assert_eq!(
            files.keys().collect::<Vec<_>>(),
            expected.keys().collect::<Vec<_>>()
        );
        for (name, bytes) in files {
            assert!(bytes == expected[&name], "{}", name.display());
        }
        if !shuffle {
            assert_eq!(report, *expected_report);
        }
    }
    let home = rows(&root.path().join("out0"), "ko/skill_home");
    assert_eq!(home.len(), 2);
    for (row, expected) in home.iter().zip([[1, 16, 17, 14, 15], [2, 26, 27, 24, 25]]) {
        for (column, value) in ["nation", "battle_x", "battle_z", "free_x", "free_z"]
            .into_iter()
            .zip(expected)
        {
            assert_eq!(row[column].as_integer(), Some(value));
        }
    }

    let out = root.path().join("client-only");
    check(convert(&client_root, None, &out, &[]), 0);
    assert!(report(&out).get("server").is_none());
    for table in [
        "npc_templates",
        "npc_combat",
        "levels",
        "respawn_points",
        "ko/item_combat",
        "ko/skill_home",
    ] {
        assert!(!out.join(format!("ko1534.base/tables/{table}.toml")).exists());
    }
    let path = server.join("COEFFICIENT.csv");
    let csv = fs::read_to_string(&path).unwrap();
    let without_promotion = csv
        .lines()
        .filter(|line| !line.starts_with("112,"))
        .collect::<Vec<_>>()
        .join("\n");
    write(&path, without_promotion);
    let invalid = convert(
        &client_root,
        Some(&server),
        &root.path().join("missing-coefficient"),
        &[],
    );
    assert!(!invalid.status.success());
    assert!(String::from_utf8_lossy(&invalid.stderr).contains("ko/coefficient lacks rows for classes [112]"));

    let options = root.path().join("client-only-literal");
    check(
        convert(&client_root, None, &options, &["--npc-hostility", "literal"]),
        0,
    );
    assert_eq!(output_files(&out), output_files(&options));
    if let Some(previous) = env::var_os("CS_C4_PREVIOUS_CONVERTER") {
        let baseline = root.path().join("client-only-baseline");
        check(
            Command::new(previous)
                .arg("convert")
                .arg("--client")
                .arg(&client_root)
                .arg("--out")
                .arg(&baseline)
                .output()
                .unwrap(),
            0,
        );
        assert_eq!(output_files(&out), output_files(&baseline));
    }
}

fn inverse_combat(
    row: &Table,
    source: &ko_formats::server_export::Table,
    stock: &ko_formats::server_export::Row,
) {
    use ko_formats::server_export::Cell;
    for (column, field) in [
        ("hp_max", "iHpPoint"),
        ("mp_max", "sMpPoint"),
        ("attack", "sDamage"),
        ("defence", "sAc"),
        ("accuracy", "sHitRate"),
        ("evasion", "sEvadeRate"),
        ("attack_interval", "sAttackDelay"),
        ("idle_time", "sStandtime"),
        ("attack_range", "byAttackRange"),
        ("search_range", "bySearchRange"),
        ("chase_range", "byTracingRange"),
        ("experience", "iExp"),
        ("family", "byFamily"),
        ("ko_act_type", "byActType"),
        ("res_fire", "sFireR"),
        ("res_cold", "sColdR"),
        ("res_lightning", "sLightningR"),
        ("res_magic", "sMagicR"),
        ("res_curse", "sDiseaseR"),
        ("res_poison", "sPoisonR"),
        ("res_light", "sLightR"),
        ("special_attack", "byMagicAttack"),
        ("spell1", "iMagic1"),
        ("spell2", "iMagic2"),
        ("spell3", "iMagic3"),
        ("drop_row", "sItem"),
        ("money", "iMoney"),
        ("loyalty", "iLoyalty"),
        ("rank", "byRank"),
        ("ko_title", "byTitle"),
        ("shop_group", "iSellingGroup"),
    ] {
        let Some(Cell::Integer(raw)) = source.cell(stock, field) else {
            panic!("{field}");
        };
        let expected = match field {
            "sMpPoint" => (*raw).max(0),
            // MAP-266 (Q-1332): experience follows MAP-252's own rule, the smallest `iExp` of the template's rows.
            "iExp" => {
                let sid = source.cell(stock, "sSid");
                source
                    .rows
                    .iter()
                    .chain(&source.dropped_rows)
                    .filter(|other| source.cell(other, "sSid") == sid)
                    .map(|other| match source.cell(other, field) {
                        Some(Cell::Integer(value)) => *value,
                        other => panic!("{field} {other:?}"),
                    })
                    .min()
                    .unwrap()
            }
            _ => *raw,
        };
        let actual = row[column].as_integer().unwrap_or_else(|| {
            let value = row[column].as_float().unwrap() as f32;
            if matches!(column, "attack_interval" | "idle_time") {
                (value * 1000.0).round() as i64
            } else {
                value as i64
            }
        });
        assert_eq!(actual, i64::from(expected), "{column}");
    }
}

fn numeric_tbl(types: &[u32], rows: &[Vec<i32>]) -> Vec<u8> {
    let mut bytes = (types.len() as u32).to_le_bytes().to_vec();
    for ty in types {
        bytes.extend(ty.to_le_bytes());
    }
    bytes.extend((rows.len() as u32).to_le_bytes());
    for row in rows {
        assert_eq!(types.len(), row.len());
        for (&ty, &value) in types.iter().zip(row) {
            match ty {
                1 | 2 => bytes.push(value as u8),
                3 | 4 => bytes.extend((value as i16).to_le_bytes()),
                5..=7 => bytes.extend(value.to_le_bytes()),
                _ => unreachable!(),
            }
        }
    }
    encrypt_tbl(bytes)
}

fn encrypt_tbl(mut bytes: Vec<u8>) -> Vec<u8> {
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

/// A stock-layout `npc_looks.tbl` (51g §2.10: key, 16 strings, 18 i32, 3 u8) whose rows name only a joint file
/// (column 3).
fn joint_looks_table(rows: &[(u32, &str)]) -> Vec<u8> {
    let mut bytes = 38_u32.to_le_bytes().to_vec();
    for code in [6_u32].into_iter().chain([7; 16]).chain([5; 18]).chain([2; 3]) {
        bytes.extend(code.to_le_bytes());
    }
    bytes.extend((rows.len() as u32).to_le_bytes());
    for &(id, joint) in rows {
        bytes.extend(id.to_le_bytes());
        for column in 2..=17 {
            let text = if column == 3 { joint } else { "" };
            bytes.extend((text.len() as u32).to_le_bytes());
            bytes.extend(text.as_bytes());
        }
        bytes.extend([0_u8; 18 * 4]);
        bytes.extend([0, 100, 100]);
    }
    encrypt_tbl(bytes)
}

/// A current-layout `.n3joint` chain: each joint the only child of the previous one, without keys.
fn joint_chain(positions: &[[f32; 3]]) -> Vec<u8> {
    let mut bytes = Vec::new();
    for (i, position) in positions.iter().enumerate() {
        let name = format!("joint{i}");
        bytes.extend((name.len() as i32).to_le_bytes());
        bytes.extend(name.as_bytes());
        for value in position.iter().chain(&[0.0, 0.0, 0.0, 1.0]).chain(&[1.0; 3]) {
            bytes.extend(value.to_le_bytes());
        }
        // Position, rotation, scale and orientation tracks: no keys.
        bytes.extend([0_u8; 16]);
        bytes.extend(i32::from(i + 1 < positions.len()).to_le_bytes());
    }
    bytes
}

/// MAP-251 (Q-1561): `reach_radius` is the stock model radius of the template's own looks row × `sSize` / 100, 1 m
/// without a model, clamped to 4G's 0–100 m and counted; the written table reads back through the pinned loader.
#[test]
fn map_251_q_1561_reach_radius_reads_back_through_the_pinned_loader() {
    let root = fixture();
    let [client_root, server, out] = ["client", "server", "out"].map(|name| root.path().join(name));
    client(&client_root);
    write(
        &client_root.join("data/npc_looks.tbl"),
        joint_looks_table(&[(7, "Chr\\Rig.N3Joint"), (8, "Chr\\Tall.N3Joint")]),
    );
    // Box x [0, 0.1] → [−0.25, 0.35], y [0, 1.8], z → [−0.25, 0.25] (51b §2).
    write(
        &client_root.join("chr/rig.n3joint"),
        joint_chain(&[[0.0, 0.0, 0.0], [0.1, 1.0, 0.0], [0.0, 0.8, 0.0]]),
    );
    // Box 0.5 × 10 × 0.5.
    write(
        &client_root.join("chr/tall.n3joint"),
        joint_chain(&[[0.0, 0.0, 0.0], [0.0, 10.0, 0.0]]),
    );
    const MONSTERS: &[Csv] = &[(
        "K_MONSTER",
        "sSid,sPid,sSize,byGroup,byActType,byType,byFamily,sLevel,iExp,iHpPoint,sAc,sHitRate,sEvadeRate,sDamage,sAttackDelay,bySpeed1,bySpeed2,sStandtime,sFireR,sColdR,sLightningR,sPoisonR,sBulk,byAttackRange,bySearchRange,byTracingRange,byDirectAttack",
        &[
            // Looks 7 at 150 %.
            "9,7,150,3,0,0,0,1,5,20,1,4,4,4,1000,2,5,1000,0,0,0,0,100,2,3,4,0",
            // Looks 8 at 5000 %: 10.025 / 2 × 50 = 250.6 m, clamped to 100 m.
            "10,8,5000,3,0,0,0,1,5,20,1,4,4,4,1000,2,5,1000,0,0,0,0,100,2,3,4,0",
            // Looks 999 is absent: the template is drawn with the first look (7), but the stock client has no
            // model for it, so 1 m.
            "12,999,300,3,0,0,0,1,5,20,1,4,4,4,1000,2,5,1000,0,0,0,0,100,2,3,4,0",
        ],
    )];
    export(&server, false, false, false, false, MONSTERS);
    check(convert(&client_root, Some(&server), &out, &[]), 0);

    let source = fs::read(out.join("ko1534.base/tables/npc_templates.toml")).unwrap();
    let engine = cs_profile::engine::engine_tables().unwrap();
    let schema = engine.get("npc_templates").unwrap();
    let compiled = cs_formats::table::compile_with_schema(
        schema,
        "tables/npc_templates.toml",
        &source,
        &cs_formats::table::NoResolver,
        &cs_formats::table::SourceOptions::default(),
    )
    .unwrap();
    let table = cs_formats::table::Table::from_bytes_expecting(&compiled.bytes, schema).unwrap();
    let reach = |id: u32| match table.get(id).unwrap().get("reach_radius") {
        Some(cs_formats::table::Value::F32(value)) => value,
        other => panic!("template {id}: reach_radius is {other:?}"),
    };
    let stock = ((0.6_f32).powi(2) + 1.8_f32.powi(2) + 0.5_f32.powi(2)).sqrt() / 2.0;
    assert!((reach(9) - stock * 1.5).abs() < 1e-4, "{}", reach(9));
    assert_eq!(reach(10), 100.0);
    assert_eq!(reach(12), 1.0);
    assert_eq!(
        table.get(12_u32).unwrap().get("look"),
        Some(cs_formats::table::Value::UInt(7))
    );
    // The NPC templates use looks 7 at 100 %.
    for id in [100_009, 100_011] {
        assert!((reach(id) - stock).abs() < 1e-4, "{id}: {}", reach(id));
    }

    let server_log = &report(&out)["server"];
    assert_eq!(server_log["clamped_reach_templates"], json!([10]));
    let findings = server_log["findings"].as_array().unwrap();
    assert!(
        findings.iter().any(|finding| finding["column"] == "sSize"
            && finding["reason"]
                .as_str()
                .is_some_and(|reason| reason.contains("template 10: reach_radius")
                    && reason.contains("clamped to 100"))),
        "{findings:?}"
    );
}

fn disguise_fixture() -> Vec<u8> {
    let mut bytes = Vec::new();
    for value in [7_u32, 6, 7, 5, 6, 6, 2, 7, 4] {
        bytes.extend(value.to_le_bytes());
    }
    for (id, item, skill, note) in [
        (9_u32, 999_001_000_u32, 101_u32, "Extra"),
        (10, 379_093_000, 101, ""),
        (11, 999_000_000, 101, ""),
        (12, 381_001_000, 999, ""),
    ] {
        bytes.extend(id.to_le_bytes());
        bytes.extend(4_u32.to_le_bytes());
        bytes.extend(b"Form");
        bytes.extend(20_i32.to_le_bytes());
        bytes.extend(skill.to_le_bytes());
        bytes.extend(item.to_le_bytes());
        bytes.push(3);
        bytes.extend((note.len() as u32).to_le_bytes());
        bytes.extend(note.as_bytes());
    }
    encrypt_tbl(bytes)
}

fn item_fixture(client: &Path, server: &Path) {
    let base_types = [
        6, 2, 7, 7, 6, 2, 6, 6, 6, 6, 2, 2, 2, 2, 2, 3, 3, 3, 3, 3, 5, 5, 3, 2, 6, 6, 1, 1, 2, 2, 2, 2, 2, 2,
        2, 2, 2, 5, 3,
    ];
    let base = |id, group, slot, price, kind, filter, set| {
        let mut row = vec![0; 39];
        for (column, value) in [
            (1, id),
            (25, if id == 100_100_000 { 101 } else { 0 }),
            (26, if id == 100_100_000 { 253 } else { 0 }),
            (2, set),
            (6, filter),
            (11, kind),
            (13, 25),
            (20, 100),
            (21, 500),
            (36, group),
            (38, price),
            (39, slot),
        ] {
            row[column - 1] = value;
        }
        row
    };
    write(
        &client.join("data/item_org_us.tbl"),
        numeric_tbl(
            &base_types,
            &[
                base(100_100_000, 249, 101, 100, 11, 0, 0),
                base(100_101_000, 249, 101, 200, 21, 6, 0),
                base(100_102_000, 249, 102, -50, 1, 0, 0),
                base(100_103_000, 249, 125, 200, 1, 0, 0),
                base(100_104_000, 249, 103, 200, 1, 1, 0),
                base(100_105_000, 249, 104, 200, 1, 0, 43),
                base(100_106_000, 101, 101, 200, 1, 0, 0),
                base(391_010_000, 101, 1224, 0, 1, 0, 0),
                base(200_100_000, 249, 0, 0, 210, 0, 0),
            ],
        ),
    );
    let extension_types = [
        6, 7, 6, 7, 6, 6, 6, 2, 3, 3, 3, 3, 3, 3, 3, 3, 3, 3, 3, 3, 3, 2, 2, 2, 2, 2, 2, 2, 2, 2, 3, 3, 3, 3,
        3, 3, 3, 3, 3, 3, 3, 3, 3, 6, 6, 3, 3, 3, 3, 3, 3, 3, 3,
    ];
    let mut extension = vec![0; 53];
    extension[9] = 100;
    extension[13] = 2;
    write(
        &client.join("data/item_ext_0_us.tbl"),
        numeric_tbl(
            &extension_types,
            &[extension.clone(), {
                extension[0] = 1;
                extension
            }],
        ),
    );
    write(
        &client.join("data/piece_exchange_us.tbl"),
        numeric_tbl(
            &[6, 6],
            &[
                vec![0, 1],
                vec![1, 100_100_000],
                vec![101, 3],
                vec![10001, 100_101_000],
                vec![10003, 999_999_000],
            ],
        ),
    );
    write(&client.join("data/disguisering_us.tbl"), disguise_fixture());
    let magic = server.join("MAGIC.csv");
    let source = fs::read_to_string(&magic).unwrap();
    let (header, row) = source.split_once('\n').unwrap();
    let mut fields: Vec<_> = row.trim_end().split(',').collect();
    fields[19] = "5";
    write(&magic, format!("{header}\n{}\n", fields.join(",")));
    let path = server.join("K_NPC.csv");
    let source = fs::read_to_string(&path).unwrap();
    let mut lines = source.lines();
    let header = lines.next().unwrap();
    let mut npcs = format!("{header},iSellingGroup,sItem,iMoney\n");
    for (index, line) in lines.enumerate() {
        let mut fields: Vec<_> = line.split(',').collect();
        fields[5] = if index == 0 { "21" } else { "162" };
        let (shop, drop, money) = if index == 0 {
            (101000, 1, 25)
        } else {
            (101001, 9, 40)
        };
        npcs.push_str(&format!("{},{shop},{drop},{money}\n", fields.join(",")));
        if index == 1 {
            for (sid, kind, shop, money) in [
                ("12", "22", 0, 0),
                ("13", "31", 0, 0),
                ("14", "24", 0, 0),
                ("15", "21", 0, -1),
                ("16", "21", -1, 0),
            ] {
                fields[0] = sid;
                fields[5] = kind;
                npcs.push_str(&format!("{},{shop},0,{money}\n", fields.join(",")));
            }
        }
    }
    write(&path, npcs);
    write(
        &server.join("K_MONSTER_ITEM.csv"),
        concat!(
            "sIndex,iItem01,iItem02,iItem03,iItem04,iItem05,sPersent01,sPersent02,sPersent03,sPersent04,sPersent05\n",
            "1,6,0,391010000,100101000,999999000,10001,500,-2,175,1\n",
            "2,70000,0,0,0,-1,5,0,0,0,1\n",
            "-1,0,0,0,0,0,0,0,0,0,0\n",
        ),
    );
    write(
        &server.join("ITEM_UPGRADE.csv"),
        concat!(
            "nIndex,nOriginType,nOriginItem,nReqItem1,nReqItem2,nReqItem3,nReqItem4,nReqItem5,nReqItem6,nReqItem7,nReqItem8,nReqNoah,nGenRate,nGiveItem\n",
            "100000,0,0,100101000,0,0,0,0,0,0,0,10,75,1\n",
            "100001,0,0,999999000,0,0,0,0,0,0,0,10,75,1\n",
            "100002,99,0,0,0,0,0,0,0,0,0,10,75,1\n",
            "100003,0,0,0,0,0,0,0,0,0,0,-10,75,1\n",
            "100004,0,0,0,0,0,0,0,0,0,0,10,10001,1\n",
            "300000,21,3,100100000,0,0,0,0,0,0,0,25,80,2\n",
        ),
    );
}

fn check_item_tables(out: &Path) {
    use cs_formats::table::{Table as CompiledTable, Value as Cell};
    let items = fs::read(out.join("ko1534.base/tables/items.cstbl")).unwrap();
    let items = CompiledTable::from_bytes(&items).unwrap();
    let bag = items.get(100_100_000u32).unwrap();
    assert_eq!(bag.get("capacity"), Some(Cell::UInt(12)));
    assert_eq!(bag.get("durability_max"), Some(Cell::UInt(100)));
    assert_eq!(bag.get("use_skill"), Some(Cell::UInt(101)));
    assert_eq!(bag.get("use_dead"), Some(Cell::Bool(true)));
    assert!(matches!(bag.get("wear"), Some(Cell::Enum { name: "none", .. })));
    let shops = rows(out, "shops");
    let shop = |id| {
        shops
            .iter()
            .find(|row| row["id"].as_integer() == Some(id))
            .unwrap()
    };
    assert_eq!(shop(249000)["currency"].as_integer(), Some(1));
    assert_eq!(shop(249000)["buys"].as_bool(), Some(true));
    assert_eq!(shop(249000)["pages"].as_integer(), Some(12));
    assert_eq!(shop(249000)["page_size"].as_integer(), Some(24));
    assert_eq!(shop(900001)["grant_lifetime"].as_integer(), Some(86_400));
    assert_eq!(shop(900001)["grant_state"].as_integer(), Some(2));
    assert_eq!(shop(900001)["buys"].as_bool(), Some(false));
    let entries = rows(out, "shop_items");
    let coordinates =
        |row: &Table| ["shop", "page", "place", "item"].map(|key| row[key].as_integer().unwrap());
    assert_eq!(
        entries.iter().map(coordinates).collect::<Vec<_>>(),
        [
            [101000, 0, 0, 100_106_000],
            [101000, 11, 23, 391_010_000],
            [101001, 0, 0, 100_106_001],
            [101001, 11, 23, 391_010_001],
            [249000, 0, 0, 100_101_000],
            [900001, 0, 0, 100_101_000],
            [900002, 0, 0, 200_100_000],
            [900003, 0, 0, 100_100_000],
        ]
    );
    assert_eq!(entries[4]["price"].as_integer(), Some(400));
    assert!(!entries[0].contains_key("price"));
    let combat = rows(out, "npc_combat");
    assert_eq!(combat[2]["shop"].as_integer(), Some(101000));
    assert_eq!(combat[2]["menu"].as_integer(), Some(1));
    assert_eq!(combat[2]["drop_table"].as_integer(), Some(1));
    assert_eq!(combat[2]["repair_percent"].as_integer(), Some(100));
    assert_eq!(combat[2]["money_min"].as_integer(), Some(25));
    assert_eq!(combat[2]["money_max"].as_integer(), Some(25));
    assert_eq!(combat[3]["service"].as_integer(), Some(4));
    assert!(!combat[3].contains_key("drop_table"));
    assert_eq!(combat[3]["money_max"].as_integer(), Some(40));
    assert_eq!(combat.len(), 7);
    for (row, menu) in combat[4..].iter().zip(2..=4) {
        assert_eq!(row["menu"].as_integer(), Some(menu));
        assert!(!row.contains_key("shop"));
    }
    let drops = rows(out, "drop_tables");
    assert_eq!(drops[0]["mode"].as_str(), Some("each"));
    assert_eq!(drops[0]["rolls"].as_integer(), Some(1));
    assert_eq!(drops[2]["mode"].as_str(), Some("one_of"));
    let entries = rows(out, "drop_entries");
    let details = |row: &Table| {
        ["table", "index", "value", "count_min", "count_max", "chance"]
            .map(|key| row[key].as_integer().unwrap())
    };
    assert_eq!(
        entries.iter().map(details).collect::<Vec<_>>(),
        [
            [1, 0, 6, 1, 1, 1_000_000],
            [1, 1, 391_010_000, 20, 20, 0],
            [1, 2, 100_101_000, 1, 1, 17_500],
            [0x8000_0001, 0, 100_101_000, 1, 1, 1],
        ]
    );
    assert_eq!(entries[0]["kind"].as_str(), Some("produce"));
    assert_eq!(entries[1]["kind"].as_str(), Some("item"));
    assert_eq!(entries[3]["tier"].as_integer(), Some(1));
    let inspected = Command::new(CONVERT)
        .arg("inspect")
        .arg(out.join("ko1534.base/tables/drop_entries.toml"))
        .output()
        .unwrap();
    assert!(
        inspected.status.success(),
        "{}",
        String::from_utf8_lossy(&inspected.stderr)
    );
    let inspected: Value = serde_json::from_slice(&inspected.stdout).unwrap();
    assert_eq!(inspected["row_count"], 4);
    assert_eq!(inspected["rows"][1]["count_max"], 20);
    assert_recipe_branches(&out.join("ko1534.base"));
    let recipes = rows(out, "service_recipes");
    let recipe_keys = |row: &Table| {
        [
            row["service"].as_integer().unwrap(),
            row["id"].as_integer().unwrap(),
        ]
    };
    assert_eq!(
        recipes.iter().map(recipe_keys).collect::<Vec<_>>(),
        // Q-2629: key 100001's material is no item, so it makes no recipe.
        [[1, 100000], [2, 300000], [3, 1], [3, 2], [4, 1]]
    );
    assert_eq!(
        recipes[0]["match"][0]["condition"].as_str(),
        Some("variant = 0 & ko_family = 1 & kind = 11")
    );
    assert_eq!(recipes[0]["materials"][0]["item"].as_integer(), Some(100_101_000));
    assert_eq!(recipes[0]["chance"].as_integer(), Some(7500));
    assert_eq!(recipes[0]["success"]["change_delta"].as_integer(), Some(1));
    assert_eq!(recipes[0]["failure"]["target"].as_str(), Some("remove"));
    assert_eq!(
        recipes[1]["match"][0]["condition"].as_str(),
        Some("variant = 3 & kind = 94")
    );
    assert_eq!(
        recipes[1]["success"]["consume"].as_array().unwrap(),
        &[toml::Value::Integer(1), toml::Value::Integer(2)]
    );
    assert_eq!(recipes[2]["cost"].as_integer(), Some(1_000_000));
    assert_eq!(recipes[3]["success"]["set_state"].as_integer(), Some(0));
    assert_eq!(
        recipes[4]["success"]["grant_table"].as_integer(),
        Some(0x8000_0001)
    );

    let menus = rows(out, "npc_menus");
    let menu = |id: i64| {
        menus
            .iter()
            .find(|row| row["id"].as_integer() == Some(id))
            .unwrap_or_else(|| panic!("npc_menus row {id}"))
    };
    // MAP-755 (Q-960): NPC 113016 has no menu.
    assert!(menus.iter().all(|row| row["id"].as_integer() != Some(6)));
    assert_eq!(menu(1)["title"].as_str(), Some("ko.text.3302"));
    assert_eq!(
        menu(1)["choices"][1]["label_control"].as_str(),
        Some("Text_Repair")
    );
    assert_eq!(menu(1)["choices"][1]["shown"].as_bool(), Some(false));
    assert_eq!(menu(3)["choices"][1]["arg"].as_integer(), Some(3));
    let mall = menu(3)["choices"]
        .as_array()
        .unwrap()
        .iter()
        .find(|choice| choice["control"].as_str() == Some("btn_sale"))
        .unwrap();
    assert_eq!(mall["action"].as_str(), Some("mall"));
    assert!(mall.get("shown").is_none());
    assert_eq!(menu(5)["choices"][0]["action"].as_str(), Some("stat_reset"));
    assert_eq!(menu(7)["choices"][1]["arg"].as_integer(), Some(8));
    assert_eq!(menu(12)["choices"][1]["arg"].as_integer(), Some(900008));

    let services = rows(out, "item_services");
    assert_eq!(services[0]["inputs"][1]["slots"].as_integer(), Some(9));
    assert_eq!(services[1]["inputs"][2]["required"].as_integer(), Some(2));
    assert_eq!(services[2]["unseal_state"].as_integer(), Some(4));
    assert_eq!(services[4]["key"].as_str(), Some("familiar"));

    let areas = rows(out, "inventory_areas");
    assert_eq!(areas[4]["enabled_by"]["index"].as_integer(), Some(1));
    assert_eq!(areas[5]["size"].as_integer(), Some(192));
    assert_eq!(areas[6]["place_accept"][2].as_str(), Some("ko_wear = 23"));
    assert_eq!(areas[6]["distinct"].as_str(), Some("kind"));
    let forms = rows(out, "form_choices");
    let form_keys =
        |row: &Table| ["id", "list", "group", "skill", "tag"].map(|key| row[key].as_integer().unwrap());
    assert_eq!(
        forms.iter().map(form_keys).collect::<Vec<_>>(),
        [[9, 5, 20, 101, 3], [10, 2, 20, 101, 3], [11, 4, 20, 101, 3]]
    );
    assert_eq!(forms[0]["note"].as_str(), Some("ko.form_choice.9.note"));
    assert!(!forms[1].contains_key("note"));

    let log = report(out);
    assert_eq!(log["server"]["tables_waiting"]["shops.key"], "MAP-413");
    for name in [
        "npc_menus",
        "npc_menus.key",
        "item_services",
        "service_recipes",
        "iwn.services.familiar",
    ] {
        assert!(log["server"]["tables_waiting"].get(name).is_none(), "{name}");
    }
    let findings = log["server"]["findings"].as_array().unwrap();
    for (file, key, reason) in [
        ("K_NPC.csv", "key 15", "mapped value"),
        ("K_NPC.csv", "key 16", "mapped value"),
        ("K_MONSTER_ITEM.csv", "key -1", "negative"),
        ("K_MONSTER_ITEM.csv", "key 2", "outside u16"),
        (
            "K_MONSTER_ITEM.csv",
            "key 1",
            "does not resolve under the item profile",
        ),
        ("data/item_org_us.tbl", "key 100102000", "price is negative"),
        (
            "ITEM_UPGRADE.csv",
            "material 999999000 is no item",
            "make no recipe: 1",
        ),
        ("ITEM_UPGRADE.csv", "key 100002", "unsupported nOriginType"),
        ("ITEM_UPGRADE.csv", "key 100003", "cost is negative"),
        ("ITEM_UPGRADE.csv", "key 100004", "after scaling"),
        ("data/piece_exchange_us.tbl", "key 10003", "missing item"),
    ] {
        assert!(
            findings.iter().any(|finding| {
                finding["file"] == file
                    && finding["reason"]
                        .as_str()
                        .is_some_and(|message| message.contains(key) && message.contains(reason))
            }),
            "{file} {key} {reason}: {findings:?}"
        );
    }
}

#[test]
fn map_266_numeric_equivalence_and_pinned_package_build_and_release() {
    let root = fixture();
    let [client_root, server, out] = ["client", "server", "out"].map(|name| root.path().join(name));
    client(&client_root);
    export(&server, false, false, false, false, C5_EXPORT);
    check(convert(&client_root, Some(&server), &out, &[]), 0);
    let opened = ko_formats::server_export::ServerExport::open(&server, None).unwrap();
    let combat = rows(&out, "npc_combat");
    let templates = rows(&out, "npc_templates");
    assert_eq!(combat.len(), 4);
    for (i, row) in combat.iter().enumerate() {
        let table = &opened.tables[if i < 2 { "K_MONSTER" } else { "K_NPC" }];
        inverse_combat(row, table, &table.rows[i % 2]);
    }
    assert_eq!(combat[0]["aggression"].as_str(), Some("passive_family"));
    assert_eq!(
        combat[0]["flags"].as_array().unwrap(),
        &[
            "boss".into(),
            "fight_in_range".into(),
            "ranged_in_outer_range".into()
        ]
    );
    assert_eq!(templates[0]["name"].as_str(), Some("ko.mob.9"));
    assert_eq!(templates[0]["marker_class"].as_integer(), Some(1));
    // MAP-251 (Q-1561): this client has no looks table, so no template has a stock model: 1 m whatever the size.
    for template in &templates {
        assert_eq!(template["reach_radius"].as_float(), Some(1.0), "{template:?}");
    }
    assert_eq!(templates[0]["weapon_right"].as_integer(), Some(12345));
    assert_eq!(templates[2]["name"].as_str(), Some("ko.npc.9"));
    assert_eq!(combat[2]["aggression"].as_str(), Some("aggressive"));
    assert!(
        combat[2]["flags"]
            .as_array()
            .unwrap()
            .contains(&"ignore_players".into())
    );
    assert_eq!(templates[2]["attackable"].as_bool(), Some(false));
    assert_eq!(combat[3]["aggression"].as_str(), Some("peaceful"));
    let strings = fs::read_to_string(out.join("ko1534.base/strings/en/ko.toml")).unwrap();
    let strings: Table = toml::from_str(&strings).unwrap();
    assert_eq!(strings["ko.mob.9"].as_str(), Some("Señor"));
    assert_eq!(strings["ko.npc.9"].as_str(), Some("Guard"));
    assert_eq!(strings["ko.warp.10.111.name"].as_str(), Some("War gate"));
    assert_eq!(
        strings["ko.warp.10.111.notice"].as_str(),
        Some("Entering {{war}}")
    );
    let server_log = &report(&out)["server"];
    assert_eq!(server_log["overlapping_ids"], json!([9]));
    assert_eq!(server_log["immobile_templates"], json!([9]));
    assert_eq!(server_log["unused_templates"], json!([10, 100009, 100011]));
    assert_eq!(server_log["exported"], "synthetic tool");
    assert_eq!(server_log["accepted_not_read"]["K_WARPINFO"], "K_WARPINFO.csv");
    assert!(server_log["missing_profile_keys"]["level.max"].is_null());
    let level: Table =
        toml::from_str(&fs::read_to_string(out.join("ko1534.base/profile/level.toml")).unwrap()).unwrap();
    assert_eq!(level["max"].as_integer(), Some(80));
    assert_respawn_rows(
        &out,
        [
            (101, [12.0, -13.0, 16.0, -18.0]),
            (102, [22.0, -23.0, 26.0, -28.0]),
            (201, [10.0, -11.0, 12.0, -14.0]),
            (202, [20.0, -21.0, 22.0, -24.0]),
            (1101, [50.0, -60.0, 53.0, -64.0]),
            (1102, [70.0, -80.0, 73.0, -84.0]),
            (6201, [14.0, -15.0, 20.0, -22.0]),
            (6202, [24.0, -25.0, 30.0, -32.0]),
        ],
    );
    let zones = rows(&out, "ko/server_zone");
    assert_eq!(
        zones
            .iter()
            .map(|row| row["zone"].as_integer().unwrap())
            .collect::<Vec<_>>(),
        [10, 20, 110, 300, 620]
    );
    assert_eq!(zones[4]["server_zone"].as_integer(), Some(102));
    assert_eq!(
        zones[0]["entry"].as_array().unwrap(),
        &[7.5.into(), (-8.5).into()]
    );
    let tiles = rows(&out, "ko/double_point_tiles");
    assert_eq!(tiles.len(), zones.len());
    for (tile, zone) in tiles.iter().zip(&zones) {
        assert_eq!(tile["zone"], zone["zone"]);
        assert_eq!(tile["tx"].as_integer(), Some(2));
        assert_eq!(tile["tz"].as_integer(), Some(3));
    }
    let package = out.join("ko1534.base");
    let zone_ids: Vec<_> = zones
        .iter()
        .map(|row| row["zone"].as_integer().unwrap())
        .collect();
    let mut server_ids = Vec::new();
    for row in rows(&out, "zones") {
        let id = row["id"].as_integer().unwrap();
        if let Some(path) = row.get("server").and_then(toml::Value::as_str) {
            assert_eq!(path, format!("zones/{id}.cszsrv"));
            let server =
                cs_formats::zone_server::ZoneServer::from_slice(&fs::read(package.join(path)).unwrap())
                    .unwrap();
            assert_eq!(server.walk_grid.as_deref(), Some("zones/sample.cswalk"));
            if id == 10 {
                assert_eq!(server.spawns.len(), 1);
                assert_eq!(server.spawns[0].template, 9);
                assert_eq!(server.warps[0].to_zone, 620);
            }
            server_ids.push(id);
        }
    }
    assert_eq!(server_ids, zone_ids);
    assert_eq!(
        server_log["zones"]["respawn_fallback_zones"]
            .as_array()
            .unwrap()
            .len(),
        1
    );
    assert_eq!(server_log["zones"]["respawn_fallback_zones"][0]["stock_zone"], 30);
    assert_eq!(server_log["zones"]["smd_parsed"], 1);
    assert_eq!(server_log["zones"]["spawns_emitted"], 1);
    // MAP-553 (Q-1623): object-NPC spawns are written to the report, counted apart from the K_NPCPOS ones.
    assert_eq!(server_log["zones"]["object_npc_spawns"], 0);
    // MAP-255 (Q-2014, Q-2015): the map's one object is a warp point, so the spawn's `id_index` would be 0. Every one of
    // the seven `ZONE_INFO` rows' maps is counted, converted or not. An engine that does not declare the field gets
    // none, and the report says it waits.
    assert_eq!(server_log["zones"]["id_index_base"], 0);
    assert_eq!(server_log["zones"]["id_index_zone_rows"], 7);
    assert_eq!(server_log["zones"]["id_index_unread_zone_maps"], 0);
    assert_eq!(server_log["zones"]["id_index_object_npc_spawns"], 0);
    if cs_convert::server_zone_test_support::id_index_declared() {
        assert_eq!(server_log["zones"]["id_index_spawns"], 1);
        assert!(server_log["tables_waiting"].get("spawn.id_index").is_none());
    } else {
        assert_eq!(server_log["zones"]["id_index_spawns"], 0);
        assert_eq!(server_log["tables_waiting"]["spawn.id_index"], "MAP-255 (Q-2014)");
    }
    let profile: Table =
        toml::from_str(&fs::read_to_string(package.join("profile/profile.toml")).unwrap()).unwrap();
    assert_eq!(
        profile["profile_api"].as_str(),
        Some(cs_convert::PROFILE_API_TARGET.to_string().as_str())
    );
    let time: Table =
        toml::from_str(&fs::read_to_string(package.join("profile/time.toml")).unwrap()).unwrap();
    for (field, value) in [("year", 1), ("month", 1), ("day", 1), ("hour", 0)] {
        assert_eq!(time["start"][field].as_integer(), Some(value));
    }

    fs::remove_file(server.join("START_POSITION.csv")).unwrap();
    let literal = root.path().join("literal");
    check(
        convert(
            &client_root,
            Some(&server),
            &literal,
            &["--npc-hostility", "literal"],
        ),
        0,
    );
    assert_eq!(
        rows(&literal, "npc_templates")[2]["attackable"].as_bool(),
        Some(true)
    );
    assert_eq!(
        rows(&literal, "npc_combat")[2]["aggression"].as_str(),
        Some("passive_family")
    );

    assert_respawn_rows(
        &literal,
        [
            (101, [12.0, -13.0, 16.0, -18.0]),
            (102, [22.0, -23.0, 26.0, -28.0]),
            (201, [10.0, -11.0, 12.0, -14.0]),
            (202, [20.0, -21.0, 22.0, -24.0]),
            (1101, [527.0, -543.0, 537.0, -553.0]),
            (1102, [527.0, -543.0, 537.0, -553.0]),
            (6201, [14.0, -15.0, 20.0, -22.0]),
            (6202, [24.0, -25.0, 30.0, -32.0]),
        ],
    );
    // MAP-552 "The coupon rule" (Q-2068): no set calls it, so none is written.
    assert!(!out.join("ko1534.base/profile/rules/ko_coupon.luau").exists());

    build_and_release(root.path(), &out);
}

#[test]
fn c5_item_tables_build_and_release() {
    let root = fixture();
    let [client_root, server, out] = ["client", "server", "out"].map(|name| root.path().join(name));
    client(&client_root);
    export(&server, false, false, false, false, C5_EXPORT);
    item_fixture(&client_root, &server);
    check(convert(&client_root, Some(&server), &out, &[]), 0);
    check_item_tables(&out);
    let authored = out.join("ko1534.base");
    let source = cs_convert::verify::authoring_source(&authored).expect("authoring source");
    let items = cs_convert::verify::load_authoring_item_profile(&source, &out.join("../out/ko1534.base"))
        .expect("authoring profile loads through a noncanonical package path");
    assert_eq!(
        items.profile().rule_bindings()["auto_equip_slot"],
        "profile/rules/auto_equip_slot.luau"
    );
    build_and_release(root.path(), &out);
}

/// A client-only conversion (no `--server`) of the synthetic client, its item tables and a one-row text table (51g §1: columns u32
/// and string) packs and releases with the pinned `cs-pack`, with no string of `WRITTEN_NAMESPACES` missing: the
/// item extras' and C7 strings (MAP-845) come from the user's client texts with or without server data, and the
/// `front.` fallbacks and server notices are written in every conversion.
#[test]
fn client_only_build_and_release_write_the_engine_strings() {
    let root = fixture();
    let [client_root, unused_server, out] = ["client", "server", "out"].map(|name| root.path().join(name));
    client(&client_root);
    // The item fixture's client tables; its server export is written but never given to the conversion.
    export(&unused_server, false, false, false, false, C5_EXPORT);
    item_fixture(&client_root, &unused_server);
    let mut texts: Vec<u8> = [2_u32, 6, 7, 1, 1]
        .into_iter()
        .flat_map(u32::to_le_bytes)
        .collect();
    texts.extend(9_u32.to_le_bytes());
    texts.extend(b"Synthetic");
    write(&client_root.join("data/Texts_us.tbl"), encrypt_tbl(texts));
    check(convert(&client_root, None, &out, &[]), 0);
    for namespace in ["ixc", "items", "front", "server", "report"] {
        assert!(
            out.join(format!("ko1534.base/strings/en/{namespace}.toml"))
                .is_file(),
            "{namespace}"
        );
    }
    build_and_release(root.path(), &out);
}

/// The string namespaces a conversion writes whole for the engine's fixed IDs: `ixc` (IXC-080's catalogue, MAP-845),
/// `items` (IWN-100's and the C7 strings, with the item tables), OPS-030A's server notices (`server`, `report`) and
/// `front`, the default strings of the GST-013 message roles the front-end profile leaves unbound (KOP-073's
/// fallbacks, Q-1717; `bound_front_role`). The synthetic client lacks the stock texts and layouts the other
/// namespaces' strings come from, so their IDs are not checked here.
const WRITTEN_NAMESPACES: &[&str] = &["ixc", "items", "server", "report", "front"];

/// Whether the converter's front-end profile (`profile/front/messages.toml`, KOP-073) binds the GST-013 message role
/// whose default string is `id` (`front.<role>`): a conversion that writes the front end shows the bound text instead.
/// The synthetic client has no front end, so its package shows every role's default string; only those of the roles
/// the profile leaves unbound must be written.
fn bound_front_role(id: &str) -> bool {
    let messages =
        toml::Value::Table(toml::from_str(include_str!("../src/profile/front/messages.toml")).unwrap());
    id.strip_prefix("front.").is_some_and(|role| {
        role.split('.')
            .try_fold(&messages, |value, segment| value.get(segment))
            .is_some_and(|value| value.is_str() || value.get("text").is_some_and(toml::Value::is_str))
    })
}

/// The string IDs a `cs-pack` run reported missing (STR-004, OPS-030A): its `missing string <id>` warnings.
fn missing_strings(output: &Output) -> Vec<String> {
    [&output.stdout, &output.stderr]
        .into_iter()
        .flat_map(|bytes| {
            String::from_utf8_lossy(bytes)
                .lines()
                .filter_map(|line| {
                    line.split_once("missing string ")?
                        .1
                        .split(' ')
                        .next()
                        .map(str::to_owned)
                })
                .collect::<Vec<_>>()
        })
        .collect()
}

/// Packs and releases the converted package with the pinned `cs-pack`. Both must succeed, and neither may report a
/// string of `WRITTEN_NAMESPACES` missing: the strings the pinned `cs-pack` requires (STR-004's catalogue IDs,
/// GST-013's message roles and OPS-030A's server notices) are those of that version, so a key a later pin adds there
/// fails here.
/// Builds and releases the package with the pinned packer; returns the build's output, both streams.
fn build_and_release(root: &Path, out: &Path) -> String {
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
    let store = root.join("packed");
    let packed = Command::new(&pack)
        .arg("build")
        .arg(out.join("ko1534.base"))
        .arg("--out")
        .arg(&store)
        .output()
        .unwrap();
    let mut missing = missing_strings(&packed);
    let build_output = format!(
        "{}{}",
        String::from_utf8_lossy(&packed.stdout),
        String::from_utf8_lossy(&packed.stderr)
    );
    check(packed, 0);
    let released = Command::new(pack)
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
        .arg(&store)
        .output()
        .unwrap();
    missing.extend(missing_strings(&released));
    check(released, 0);
    missing.retain(|id| {
        WRITTEN_NAMESPACES.contains(&id.split('.').next().unwrap_or_default()) && !bound_front_role(id)
    });
    assert_eq!(
        missing,
        Vec::<String>::new(),
        "strings the pinned cs-pack reports missing"
    );
    build_output
}

fn assert_respawn_rows(out: &Path, expected: [(i64, [f64; 4]); 8]) {
    let actual = rows(out, "respawn_points");
    assert_eq!(actual.len(), expected.len());
    for (row, (id, area)) in actual.iter().zip(expected) {
        assert_eq!(row["id"].as_integer(), Some(id));
        assert_eq!(row["zone"].as_integer(), Some(id / 10));
        assert_eq!(row["nation"].as_integer(), Some(id % 10));
        assert_eq!(row["area"].as_array().unwrap(), &area.map(toml::Value::Float));
        assert_eq!(row["whole_metres"].as_bool(), Some(true));
        assert!(!row.contains_key("heading"));
        assert!(!row.contains_key("to_zone"));
    }
}

#[test]
fn svd_116_corrupt_map_is_reported_and_produces_no_server_zone_data() {
    let root = fixture();
    let [client_root, server, out, strict] =
        ["client", "server", "out", "strict"].map(|name| root.path().join(name));
    client(&client_root);
    export(&server, false, false, false, false, &[]);
    write(&server.join("maps/sample.smd"), [0; 4]);
    check(convert(&client_root, Some(&server), &out, &[]), 0);
    let log = report(&out);
    assert_eq!(log["server"]["zones"]["smd_failed"], 1);
    assert_eq!(
        log["server"]["zones"]["failed_maps"][0]["file"],
        "maps/sample.smd"
    );
    assert_eq!(log["server"]["zones"]["spawns_emitted"], 0);
    assert!(rows(&out, "respawn_points").is_empty());
    assert!(rows(&out, "ko/server_zone").is_empty());
    assert!(rows(&out, "zones").iter().all(|row| !row.contains_key("server")));
    check(convert(&client_root, Some(&server), &strict, &["--strict"]), 1);
    assert!(!strict.join("ko1534.base").exists());
}

/// SVD-145 (Q-1995): a server source without its map folder takes its maps from another source with
/// `--server-maps`, which is read for its maps and `ZONE_INFO` alone. The package is the one the source with its own
/// maps gives; the report lists every zone's map and warns about each one taken. Without the option the source
/// converts as before and the report has no map list.
#[test]
fn svd_145_server_maps_supply_a_source_without_maps() {
    let root = fixture();
    let [client_root, server, bare, other, full, plain, taken, refused] = [
        "client", "server", "bare", "other", "full", "plain", "taken", "refused",
    ]
    .map(|name| root.path().join(name));
    client(&client_root);
    export(&server, false, false, false, false, &[]);
    export(&bare, false, false, false, false, &[]);
    fs::remove_dir_all(bare.join("maps")).unwrap();
    write(&other.join("export.toml"), "format = 1\nencoding = 'utf-8'\n");
    write(
        &other.join("ZONE_INFO.csv"),
        fs::read(server.join("ZONE_INFO.csv")).unwrap(),
    );
    write(
        &other.join("maps/sample.smd"),
        fs::read(server.join("maps/sample.smd")).unwrap(),
    );
    // A table the other source is never read for.
    write(&other.join("K_MONSTER.csv"), [0xff]);

    check(convert(&client_root, Some(&server), &full, &[]), 0);
    let log = report(&full);
    assert!(log["server"]["zones"].get("zone_maps").is_none());

    check(convert(&client_root, Some(&bare), &plain, &[]), 0);
    let log = report(&plain);
    assert!(log["server"]["zones"].get("zone_maps").is_none());
    // SVD-147 (Q-2648): without the option the fixture's five zones with a client zone convert without a server map,
    // keeping their spawn.
    assert_eq!(log["server"]["zones"]["spawns_emitted"], 1);
    assert_eq!(
        log["server"]["zones"]["no_server_map"].as_array().map(Vec::len),
        Some(5)
    );

    let other_arg = other.to_str().unwrap();
    check(
        convert(&client_root, Some(&bare), &taken, &["--server-maps", other_arg]),
        0,
    );
    let package = |out: &Path| {
        let mut files = output_files(out);
        files.remove(Path::new("report.json"));
        files
    };
    let (taken_files, full_files) = (package(&taken), package(&full));
    assert_eq!(
        taken_files.keys().collect::<Vec<_>>(),
        full_files.keys().collect::<Vec<_>>()
    );
    let differing: Vec<_> = taken_files
        .iter()
        .filter(|(path, bytes)| full_files[*path] != **bytes)
        .map(|(path, _)| path)
        .collect();
    assert!(differing.is_empty(), "{differing:?}");
    let log = report(&taken);
    let zones: Vec<(i64, &str, &str, &str)> = log["server"]["zones"]["zone_maps"]
        .as_array()
        .unwrap()
        .iter()
        .map(|zone| {
            (
                zone["stock_zone"].as_i64().unwrap(),
                zone["map"].as_str().unwrap(),
                zone["source"].as_str().unwrap(),
                zone["file"].as_str().unwrap(),
            )
        })
        .collect();
    let by_name = |zone, map| (zone, map, "other_by_name", "maps/sample.smd");
    assert_eq!(
        zones,
        [
            by_name(1, "SaMpLe.SmD"),
            by_name(2, "sample.smd"),
            by_name(11, "sample.smd"),
            by_name(12, "sample.smd"),
            by_name(30, "sample.smd"),
            by_name(62, "sample.smd"),
            by_name(102, "sample.smd"),
        ]
    );
    let warnings = log["server"]["findings"]
        .as_array()
        .unwrap()
        .iter()
        .filter(|finding| {
            finding["severity"] == "warning"
                && finding["file"] == "ZONE_INFO.csv"
                && finding["reason"]
                    == "SVD-145: map maps/sample.smd taken from the other server source by name"
        })
        .count();
    assert_eq!(warnings, zones.len());

    // The option needs --server; an unreadable or refused folder stops the run with exit code 2.
    let output = Command::new(CONVERT)
        .args(["convert", "--client"])
        .arg(&client_root)
        .arg("--out")
        .arg(&refused)
        .args(["--server-maps", other_arg])
        .output()
        .unwrap();
    check(output, 2);
    let missing = root.path().join("missing");
    let output = convert(
        &client_root,
        Some(&bare),
        &refused,
        &["--server-maps", missing.to_str().unwrap()],
    );
    assert!(String::from_utf8_lossy(&output.stderr).contains("--server-maps"));
    check(output, 2);
    // SVD-105(2) (Q-2163): the other source's unlisted file is never opened, and the run goes on.
    write(&other.join("notes.txt"), "unit");
    let output = convert(&client_root, Some(&bare), &refused, &["--server-maps", other_arg]);
    check(output, 0);
}

#[test]
fn t_svd_07_row_errors_and_structural_refusals() {
    let root = fixture();
    let [client, server, out, strict] =
        ["client", "server", "out", "strict"].map(|name| root.path().join(name));
    program::write_program(&client);
    export(&server, false, false, false, false, &[]);
    write(
        &server.join("LEVEL_UP.csv"),
        "level,Exp\n1,100\n2,no\n3,300\n4,0\n0,50\n",
    );
    let append = |file: &str, rows: &str| {
        let path = server.join(format!("{file}.csv"));
        let mut csv = fs::read_to_string(&path).unwrap();
        csv.push_str(rows);
        write(&path, csv);
    };
    append("ZONE_INFO", "91,absent.smd,0,0\n65536,sample.smd,0,0\n");
    append(
        "K_NPCPOS",
        "1,9,2,0,0,1,1,2,2,0,0,0,0,1,15,0,\n99,99,100,0,0,1,1,2,2,0,0,0,0,1,15,0,\n1,9,104,3,0,1,1,2,2,0,0,0,0,0,-1,0,\n1,9,0,0,0,1,1,2,2,0,0,0,0,1,15,0,invalid\n",
    );
    append(
        "COEFFICIENT",
        "301,0,0,0,0,0,0,0,-1,1,0,0,0,0\n302,0,0,0,0,0,0,0,1,NaN,0,0,0,0\n",
    );
    append(
        "ITEM",
        "0,11,5,8,2,3,4,9,10,15,1,2,3,4,5,6,7,8,11,12,13,14,19,20\n",
    );
    let home = server.join("HOME.csv");
    let csv = fs::read_to_string(&home).unwrap();
    write(&home, csv.lines().take(2).collect::<Vec<_>>().join("\n"));
    append(
        "K_MONSTER",
        concat!(
            "0,7,0,3,0,0,0,1,5,0,1,4,4,4,0,2,5,0,0,0,0,0,0,2,3,4,0,invalid,10,0,0\n",
            "15,7,100,3,0,0,0,1,5,20,1,4,4,4,1000,256,5,1000,0,0,0,0,100,2,3,4,0,invalid,10,0,0\n",
            "16,,100,3,0,0,0,1,5,20,1,4,4,4,1000,2,5,1000,0,0,0,0,100,2,3,4,0,invalid,10,0,0\n",
            "17,32768,100,3,0,0,0,1,2147483648,20,1,4,4,4,1000,2,5,1000,0,0,0,0,100,2,3,4,0,invalid,10,0,0\n",
            "18,7,100,3,0,0,0,1,5,20,1,4,4,4,1000,2,5,1000,0,0,0,0,100,2,3,4,0,invalid,10,0,99999\n",
            "19,7,100,3,9,0,0,1,5,20,1,4,4,4,1000,2,5,1000,0,0,0,0,100,2,3,4,0,unknown,10,0,0\n",
            "truncated,row\n",
        ),
    );
    append(
        "K_MONSTER",
        &format!(
            "20,7,100,3,0,0,0,1,5,20,1,4,4,4,1000,2,5,1000,0,0,0,0,100,2,3,4,0,{},10,0,0\n",
            "x".repeat(4097)
        ),
    );
    let monsters = server.join("K_MONSTER.csv");
    let csv = fs::read_to_string(&monsters).unwrap();
    let mut with_drops = String::new();
    for (i, row) in csv.lines().enumerate() {
        with_drops.push_str(row);
        with_drops.push_str(match i {
            0 => ",sItem\n",
            8 => ",99\n",
            _ => ",0\n",
        });
    }
    write(&monsters, with_drops);
    write(
        &server.join("EVENT.csv"),
        "ZoneNum,EventNum,Type,Exec1,Exec2,Exec3\n1,1,1,11,hi,0\n1,2,2,11,0,0\n1,3,1,7,0,0\n7,4,1,11,0,0\n1,5,1,invalid,0,invalid\n",
    );
    check(convert(&client, Some(&server), &out, &[]), 0);
    assert_eq!(rows(&out, "levels").len(), 1);
    // MAP-255 (Q-2015): the row the reader rejects for its zone number still has its map counted; the row whose map
    // is absent counts nothing and is reported.
    let zones_log = &report(&out)["server"]["zones"];
    assert_eq!(zones_log["id_index_zone_rows"], 8);
    assert_eq!(zones_log["id_index_unread_zone_maps"], 1);
    let findings = report(&out)["server"]["findings"].as_array().unwrap().clone();
    for (file, line, column, severity, reason) in [
        ("EVENT.csv", 2, "Exec2", "error", "must be a decimal integer"),
        (
            "EVENT.csv",
            3,
            "Type",
            "warning",
            "unsupported event type; row skipped",
        ),
        (
            "EVENT.csv",
            4,
            "Exec1",
            "warning",
            "destination is absent from ZONE_INFO; row skipped",
        ),
        (
            "K_MONSTER.csv",
            2,
            "iWeapon1",
            "warning",
            "weapon 12345 is absent from client item tables; output keeps its id, with client item fallback",
        ),
        ("LEVEL_UP.csv", 3, "Exp", "error", "invalid Int32 value"),
        ("LEVEL_UP.csv", 4, "level", "error", "missing preceding level 2"),
        (
            "ZONE_INFO.csv",
            7,
            "ZoneNo",
            "warning",
            "client zone 620 was not converted; server zone, spawns, events and respawns are skipped",
        ),
    ] {
        assert!(
            findings.contains(&finding(file, line, Some(column), severity, reason)),
            "{findings:?}"
        );
    }
    // The converter publishes every reader finding with its original coordinates.
    // SVD-103 (Q-2192): the fixture client has no `Quest_Helper`, so the conversion asks for `EVENT_TRIGGER`.
    let options = ko_formats::server_export::OpenOptions { event_trigger: true };
    let (export, _) =
        ko_formats::server_export::ServerExport::open_with_options(&server, None, None, options).unwrap();
    // Missing looks and names, two weapons, eight zones (zone 91's row, kept without a map by SVD-147, among them) and
    // three NPC spells, including the outer-range cast. Line 8's
    // template is kept although its weapon is absent from ITEM (SVD-113, Q-896), so it adds a look and a
    // client-weapon warning. This client has no name tables, so each template is named from its server row's
    // `strName` (MAP-254, Q-1962): the four kept monsters are named, and the two NPCs, whose table has no `strName`
    // column, are reported.
    let name_findings: Vec<_> = findings
        .iter()
        .filter(|finding| {
            finding["reason"]
                .as_str()
                .is_some_and(|reason| reason.contains("no server name") || reason.contains("no client name"))
        })
        .map(|finding| {
            (
                finding["file"].as_str().unwrap(),
                finding["reason"].as_str().unwrap(),
            )
        })
        .collect();
    assert_eq!(
        name_findings,
        [
            (
                "K_NPC.csv",
                "template 100009 has no server name and the client has no name tables; output name is null (MAP-254, Q-1962)"
            ),
            (
                "K_NPC.csv",
                "template 100011 has no server name and the client has no name tables; output name is null (MAP-254, Q-1962)"
            ),
        ]
    );
    let strings = fs::read_to_string(out.join("ko1534.base/strings/en/ko.toml")).unwrap();
    let strings: Table = toml::from_str(&strings).unwrap();
    assert_eq!(strings["ko.mob.9"].as_str(), Some("한글"));
    assert_eq!(strings["ko.mob.19"].as_str(), Some("unknown"));
    assert!(!strings.contains_key("ko.npc.9"));
    assert!(findings.contains(&finding(
        "K_MONSTER.csv",
        8,
        Some("iWeapon1"),
        "warning",
        "weapon is absent from ITEM; template and weapon number kept"
    )));
    let c6_missing_assets = findings
        .iter()
        .filter(|finding| {
            // KOP-189 (Q-1902): one warning names the eight missing class pictures.
            (finding["file"] == "npc images"
                && finding["reason"].as_str().is_some_and(|reason| {
                    reason == "missing picture"
                        || reason.starts_with("KOP-189 missing class icon pictures ui/class_0.dxt, ")
                }))
                || (finding["file"] == "Quest_Talk"
                    && finding["reason"]
                        .as_str()
                        .is_some_and(|reason| reason.starts_with("MAP-499A ")))
        })
        .count();
    assert_eq!(c6_missing_assets, 13);
    let c7_missing_npcs = findings
        .iter()
        .filter(|finding| {
            finding["reason"]
                .as_str()
                .is_some_and(|reason| reason.starts_with("MAP-840: NPC template"))
        })
        .count();
    assert_eq!(c7_missing_npcs, 1);
    // KOP-183 (Q-1504) and NQS-048 (Q-1946): the fixture has no quest menu table, so the four choice labels (texts
    // 4230, 4160, 22 and 23) are reported absent.
    let quest_labels = findings
        .iter()
        .filter(|finding| {
            finding["file"] == "data/Quest_Menu_us.tbl"
                && finding["reason"]
                    .as_str()
                    .is_some_and(|reason| reason.starts_with("MAP-499A missing text ko.quest_menu."))
        })
        .count();
    assert_eq!(quest_labels, 4);
    // MAP-846: the fixture converts no sound table, so `ixc.seal.sound` is reported as not written.
    let seal_sound = findings
        .iter()
        .filter(|finding| {
            finding["file"] == "data/sound.tbl"
                && finding["reason"] == "MAP-846: ixc.seal.sound is not written: no sound table was converted"
        })
        .count();
    assert_eq!(seal_sound, 1);
    // MAP-422 (Q-1615): the fixture converts no effects table, so `ko_upgrade`'s two `npc_effect`s are reported
    // omitted.
    let anvil_effects: Vec<_> = findings
        .iter()
        .filter(|finding| finding["file"] == "data/fx.tbl")
        .map(|finding| finding["reason"].as_str().unwrap())
        .collect();
    assert_eq!(
        anvil_effects,
        [
            "MAP-422: ko_upgrade outcome 1 npc_effect 10101 is not a converted effect; omitted",
            "MAP-422: ko_upgrade outcome 2 npc_effect 10100 is not a converted effect; omitted",
        ]
    );
    // MAP-899A (Q-2301): the fixture has none of the ID change NPC's power-up quests, so each is reported (sorted).
    let power_ups: Vec<_> = findings
        .iter()
        .filter_map(|finding| {
            finding["reason"]
                .as_str()
                .filter(|reason| reason.starts_with("MAP-899A"))
        })
        .collect();
    assert_eq!(
        power_ups,
        [427, 450, 451].map(|quest| format!("MAP-899A: no quest {quest}; it keeps the built-in offer"))
    );
    // KOP-346: the fixture spawns nothing in the event zones, so each event room is left out with a warning, and the
    // captains' dialogues with it.
    let event_rooms = findings
        .iter()
        .filter(|finding| {
            finding["reason"]
                .as_str()
                .is_some_and(|reason| reason.starts_with("KOP-346: event room "))
        })
        .count();
    assert_eq!(event_rooms, 5);
    assert!(!findings.iter().any(|finding| {
        finding["reason"]
            .as_str()
            .is_some_and(|reason| reason.starts_with("KOP-354"))
    }));
    assert_eq!(
        findings.len(),
        export.findings.len()
            + power_ups.len()
            + event_rooms
            + 6
            + name_findings.len()
            + 2
            + 8
            + 3
            + c6_missing_assets
            + c7_missing_npcs
            + quest_labels
            + seal_sound
            + anvil_effects.len(),
        "{findings:?}"
    );
    for entry in export.findings {
        let severity = match entry.severity {
            ko_formats::server_export::Severity::Error => "error",
            ko_formats::server_export::Severity::Warning => "warning",
        };
        assert!(findings.contains(&finding(
            &entry.file.to_string_lossy(),
            entry.line,
            entry.column.as_deref(),
            severity,
            &entry.reason,
        )));
    }
    let expected_counts = [
        // Lines 2, 3 and 9, and line 8 with its weapon absent from ITEM (Q-896).
        ("K_MONSTER", 4),
        // SVD-112 (Q-2652): the appended path move without a path is kept to stand.
        ("K_NPCPOS", 3),
        ("HOME", 1),
        // SVD-147 (Q-2648): zone 91's row, whose map is found nowhere, is kept.
        ("ZONE_INFO", 8),
        ("COEFFICIENT", 24),
        ("ITEM", 1),
    ];
    let conversion_report = report(&out);
    for (table, count) in expected_counts {
        assert_eq!(conversion_report["server"]["counts"][table]["kept_rows"], count);
    }
    check(convert(&client, Some(&server), &strict, &["--strict"]), 1);
    assert_eq!(report(&strict)["server"]["findings"], Value::Array(findings));
    assert!(!strict.join("ko1534.base").exists());
    let bad = root.path().join("bad");
    for bytes in [
        b"level,level,Exp\n".as_slice(),
        b"level,Exp\n1,\xff\n",
        b"level\n1\n",
        b"level,Exp,strAccountID\n",
    ] {
        write(&server.join("LEVEL_UP.csv"), bytes);
        check(convert(&client, Some(&server), &bad, &[]), 2);
        assert!(!bad.exists());
    }
    write(&server.join("LEVEL_UP.csv"), "level,Exp\n1,100\n");
    for missing in ["export.toml", "ITEM.csv"] {
        let path = server.join(missing);
        let original = fs::read(&path).unwrap();
        fs::remove_file(&path).unwrap();
        check(convert(&client, Some(&server), &bad, &[]), 2);
        assert!(!bad.exists());
        write(&path, original);
    }
    write(&server.join("export.toml"), "format = 2\n");
    check(convert(&client, Some(&server), &bad, &[]), 2);
    assert!(!bad.exists());
    write(&server.join("export.toml"), "format = 1\n");
    // SVD-105(2) (Q-2163): an unlisted file is never opened; it is listed and the run goes on.
    write(&server.join("unknown.csv"), b"unread");
    check(convert(&client, Some(&server), &bad, &[]), 0);
    assert_eq!(report(&bad)["server"]["unknown_files"], json!(["unknown.csv"]));
}

#[test]
fn t_svd_08_duplicate_report_and_choices() {
    let root = fixture();
    let [client, server, out, alternative] =
        ["client", "server", "out", "alternative"].map(|name| root.path().join(name));
    program::write_program(&client);
    export(&server, false, false, false, false, &[]);
    let path = server.join("K_MONSTER.csv");
    let mut csv = fs::read_to_string(&path).unwrap();
    let first = csv.lines().nth(1).unwrap().to_owned();
    csv.push_str(&format!(
        "{first}\n{}\n",
        first.replacen(",123,100,", ",123,200,", 1)
    ));
    write(&path, csv);
    check(convert(&client, Some(&server), &out, &[]), 0);
    let report = report(&out);
    assert_eq!(report["server"]["counts"]["K_MONSTER"]["identical_duplicates"], 1);
    let findings = report["server"]["findings"].as_array().unwrap();
    assert!(findings.iter().any(|finding| finding["reason"]
        == "duplicate key [9]: kept line 2, dropped line 5; differing columns: iHpPoint"));
    assert!(
        findings
            .iter()
            .any(|finding| finding["reason"] == "duplicate key [9]: choice may differ from the stock server")
    );
    assert_eq!(rows(&out, "npc_combat")[0]["hp_max"].as_integer(), Some(100));

    let choices = root.path().join("duplicates.toml");
    write(&choices, "[[choices]]\ntable = 'K_MONSTER'\nkey = 9\nline = 5\n");
    check(
        convert(
            &client,
            Some(&server),
            &alternative,
            &["--server-choices", choices.to_str().unwrap()],
        ),
        0,
    );
    assert_eq!(
        rows(&alternative, "npc_combat")[0]["hp_max"].as_integer(),
        Some(200)
    );
}

/// T-SVD-08 (SVD-117, MAP-252, Q-1332): two rows of one id with `iExp` 2900 and 29000, in either order, give
/// `experience` 2900 and one warning naming the factor 10; a rates file setting that id to 725 gives 725; an entry
/// naming an absent id, or the same id twice, is an error.
#[test]
fn t_svd_08_map_252_smallest_experience_and_svd_117_rates() {
    let root = fixture();
    let [client, server] = ["client", "server"].map(|name| root.path().join(name));
    program::write_program(&client);
    let path = server.join("K_MONSTER.csv");
    let experience = |out: &Path| {
        rows(out, "npc_combat")
            .iter()
            .find(|row| row["id"].as_integer() == Some(10))
            .unwrap()["experience"]
            .as_integer()
    };
    let warnings = |out: &Path| -> Vec<String> {
        report(out)["server"]["findings"]
            .as_array()
            .unwrap()
            .iter()
            .filter_map(|finding| finding["reason"].as_str())
            .filter(|reason| reason.starts_with("MAP-252"))
            .map(str::to_owned)
            .collect()
    };
    for (order, values) in [
        ("larger first", ["29000", "2900"]),
        ("smaller first", ["2900", "29000"]),
    ] {
        export(&server, false, false, false, false, &[]);
        let csv = fs::read_to_string(&path).unwrap();
        let mut lines: Vec<String> = csv.lines().map(str::to_owned).collect();
        let index = lines.iter().position(|line| line.starts_with("10,")).unwrap();
        let template = lines.remove(index);
        for value in values {
            lines.push(template.replacen(",1,5,20,", &format!(",1,{value},20,"), 1));
        }
        write(&path, lines.join("\n") + "\n");
        let out = root.path().join(format!("out-{order}"));
        check(convert(&client, Some(&server), &out, &[]), 0);
        assert_eq!(experience(&out), Some(2900), "{order}");
        assert_eq!(
            warnings(&out),
            // Findings are sorted by line: the summary (line 1) precedes the template's warning.
            [
                "MAP-252: the export's experience was edited: 1 K_MONSTER template(s) have rows that differ in iExp; \
                 each takes the smallest (51k §1.2, Q-1332)"
                    .to_owned(),
                format!(
                    "MAP-252 template 10: its rows differ in iExp ({}, {}; factor 10); experience 2900 (Q-1332)",
                    values[0], values[1]
                ),
            ],
            "{order}"
        );
        // SVD-117: without the option no rates file is read and the report names none.
        assert!(report(&out)["server"].get("rates_templates").is_none());
    }

    let rates = root.path().join("rates.toml");
    write(
        &rates,
        "format = 1\nexperience = [\n  { table = 'K_MONSTER', key = 10, value = 725 },\n  { table = 'K_NPC', key = 9, value = 3 },\n]\n",
    );
    let out = root.path().join("out-rates");
    check(
        convert(
            &client,
            Some(&server),
            &out,
            &["--server-rates", rates.to_str().unwrap()],
        ),
        0,
    );
    assert_eq!(experience(&out), Some(725));
    let npc = rows(&out, "npc_combat")
        .into_iter()
        .find(|row| row["id"].as_integer() == Some(100_009))
        .unwrap();
    assert_eq!(npc["experience"].as_integer(), Some(3));
    assert_eq!(report(&out)["server"]["rates_templates"], 2);

    let refused = root.path().join("refused");
    for entries in [
        "{ table = 'K_MONSTER', key = 12, value = 1 }",
        "{ table = 'K_NPC', key = 10, value = 1 }",
        "{ table = 'K_MONSTER', key = 10, value = 1 }, { table = 'K_MONSTER', key = 10, value = 2 }",
        "{ table = 'K_MONSTER', key = 10, value = 2147483648 }",
    ] {
        write(&rates, format!("format = 1\nexperience = [{entries}]\n"));
        let output = convert(
            &client,
            Some(&server),
            &refused,
            &["--server-rates", rates.to_str().unwrap()],
        );
        check(output, 2);
        assert!(!refused.exists(), "{entries}");
    }
    write(&rates, "format = 1\nexperience = []\nunknown = 1\n");
    check(
        convert(
            &client,
            Some(&server),
            &refused,
            &["--server-rates", rates.to_str().unwrap()],
        ),
        2,
    );
    // The option requires `--server`.
    check(
        convert(
            &client,
            None,
            &refused,
            &["--server-rates", rates.to_str().unwrap()],
        ),
        2,
    );
}

/// KOP-104 and CHA-002 (Q-1334): no starting money, experience, free points or national points are carried from
/// the export into the profile; `characters.start_money` keeps its default 0.
fn assert_no_start_values(package: &Path) {
    fn visit(path: &Path, found: &mut Vec<String>) {
        for child in fs::read_dir(path).unwrap() {
            let path = child.unwrap().path();
            if path.is_dir() {
                visit(&path, found);
            } else if path.extension().is_some_and(|ext| ext == "toml") {
                let table: Table = toml::from_str(&fs::read_to_string(&path).unwrap()).unwrap();
                keys(&path.display().to_string(), &table, found);
            }
        }
    }
    fn keys(prefix: &str, table: &Table, found: &mut Vec<String>) {
        for (key, value) in table {
            let path = format!("{prefix}:{key}");
            if let Some(table) = value.as_table() {
                keys(&path, table, found);
            }
            found.push(path);
        }
    }
    let mut found = Vec::new();
    visit(&package.join("profile"), &mut found);
    let start_values: Vec<_> = found
        .iter()
        .filter(|key| {
            let key = key.to_ascii_lowercase();
            let leaf = key.rsplit(':').next().unwrap();
            // `characters.*` beyond the creation keys, or any starting money, experience, points or level.
            (key.contains(":characters:") && !["delete", "start", "start_equipment"].contains(&leaf))
                || (leaf.contains("start")
                    && ["money", "exp", "points", "national", "loyalty", "level"]
                        .iter()
                        .any(|word| leaf.contains(word)))
        })
        .collect();
    assert!(
        start_values.is_empty(),
        "starting values carried: {start_values:?}"
    );
    let characters = package.join("profile/characters.toml");
    if characters.exists() {
        let table: Table = toml::from_str(&fs::read_to_string(characters).unwrap()).unwrap();
        for key in table.keys() {
            assert!(
                ["delete", "start", "start_equipment"].contains(&key.as_str()),
                "characters.{key}"
            );
        }
    }
}

/// MAP-259 (Q-1331): `levels` takes column 2 of the client's experience table where it holds a level and
/// `LEVEL_UP` elsewhere; the report lists each differing level with both values, and SVD-112's warning names the
/// levels the client table supplies. Without the client table every level is the export's.
#[test]
fn map_259_level_curve_from_the_client_table_and_kop_104_start_values() {
    let root = fixture();
    let [client, server, out, export_only] =
        ["client", "server", "out", "export-only"].map(|name| root.path().join(name));
    program::write_program(&client);
    export(&server, false, false, false, false, &[]);
    write(&server.join("LEVEL_UP.csv"), "level,Exp\n1,1\n2,1\n3,1\n4,500\n");
    check(convert(&client, Some(&server), &export_only, &[]), 0);
    let curve = |out: &Path| -> Vec<(i64, i64)> {
        rows(out, "levels")
            .iter()
            .map(|row| {
                (
                    row["level"].as_integer().unwrap(),
                    row["experience"].as_integer().unwrap(),
                )
            })
            .collect()
    };
    assert_eq!(curve(&export_only), [(1, 1), (2, 1), (3, 1), (4, 500)]);
    let log = report(&export_only);
    assert_eq!(
        log["server"]["level_curve"],
        json!({
            "client_table": false,
            "client_levels": 0,
            "export_levels": 4,
            "from_export": [1, 2, 3, 4],
            "differing": [],
        })
    );
    let edited = |log: &Value| -> Vec<String> {
        log["server"]["findings"]
            .as_array()
            .unwrap()
            .iter()
            .filter_map(|finding| finding["reason"].as_str())
            .filter(|reason| reason.contains("level row(s)"))
            .map(str::to_owned)
            .collect()
    };
    assert_eq!(
        edited(&log),
        [
            "3 level row(s) ask 1 experience or no more than the level before (levels 1, 2, 3); the table may be edited"
        ]
    );

    // Column 1 the level, column 2 (u32) the experience; level 5 is the client's alone.
    write(
        &client.join("Data/Player_experience.tbl"),
        numeric_tbl(&[6, 6], &[vec![1, 50], vec![2, 100], vec![3, 190], vec![5, 700]]),
    );
    check(convert(&client, Some(&server), &out, &[]), 0);
    assert_eq!(curve(&out), [(1, 50), (2, 100), (3, 190), (4, 500), (5, 700)]);
    let log = report(&out);
    assert_eq!(
        log["server"]["level_curve"],
        json!({
            "client_table": true,
            "client_levels": 4,
            "export_levels": 4,
            "from_export": [4],
            "differing": [
                { "level": 1, "client": 50, "export": 1 },
                { "level": 2, "client": 100, "export": 1 },
                { "level": 3, "client": 190, "export": 1 },
            ],
        })
    );
    assert_eq!(
        edited(&log),
        [
            "3 level row(s) ask 1 experience or no more than the level before (levels 1, 2, 3); the table may be \
             edited; MAP-259 takes the client's experience table for levels 1–3 (Q-1331)"
        ]
    );

    // A gap in the merged curve stops it there, as before.
    write(
        &client.join("Data/Player_experience.tbl"),
        numeric_tbl(&[6, 6], &[vec![1, 50], vec![6, 900]]),
    );
    let gap = root.path().join("gap");
    check(convert(&client, Some(&server), &gap, &[]), 0);
    assert_eq!(curve(&gap), [(1, 50), (2, 1), (3, 1), (4, 500)]);
    assert!(
        report(&gap)["server"]["findings"]
            .as_array()
            .unwrap()
            .iter()
            .any(|finding| {
                finding["file"] == "data/player_experience.tbl"
                    && finding["severity"] == "error"
                    && finding["reason"] == "missing preceding level 5"
            })
    );

    for package in [&out, &export_only] {
        assert_no_start_values(&package.join("ko1534.base"));
    }
}

#[test]
fn c5_server_profile_tables() {
    let root = fixture();
    let [client_root, server, real, shifted, absent] =
        ["client", "server", "real", "shifted", "absent"].map(|name| root.path().join(name));
    client(&client_root);
    export(&server, false, false, false, false, C5_EXPORT);
    for name in C5_UNREAD {
        write(&server.join(format!("{name}.csv")), [0xff]);
    }
    // In reversed column order the two rows still share the named production key.
    write(
        &server.join("MAKE_ITEM_LARECODE.csv"),
        "sGereralItem,sMagicItem,sLareItem,byLevelGrade\n3,2,-1,5\n30,20,-10,5\n",
    );
    check(convert(&client_root, Some(&server), &real, &[]), 0);

    let package = real.join("ko1534.base");
    let descriptor: Table =
        toml::from_str(&fs::read_to_string(package.join("package.toml")).unwrap()).unwrap();
    let engine_rules = cs_pack_core::FolderRules::default();
    for &(stock, header, fixture_rows) in C5_EXPORT {
        let name = format!(
            "ko/{}",
            match stock {
                "MAKE_ITEM_GRADECODE" => "make_grade".into(),
                "MAKE_ITEM_LARECODE" => "make_code".into(),
                _ => stock.to_ascii_lowercase(),
            }
        );
        let id = format!("tables/{name}.toml");
        let role = descriptor
            .get("roles")
            .and_then(|roles| roles.as_table())
            .and_then(|roles| {
                roles.iter().find(|(_, paths)| {
                    paths
                        .as_array()
                        .unwrap()
                        .iter()
                        .any(|path| path.as_str() == Some(&id))
                })
            })
            .map(|(role, _)| role.as_str());
        assert_eq!(
            role.unwrap_or_else(|| engine_rules.role_for(&id.parse().unwrap()).as_str()),
            "server",
            "{id}"
        );

        let fields: Vec<String> = match stock {
            "MAKE_ITEM_GRADECODE" => std::iter::once("code".into())
                .chain((1..=9).map(|i| format!("grade_{i}")))
                .collect(),
            "MAKE_WEAPON" | "MAKE_DEFENSIVE" => std::iter::once("band".into())
                .chain((1..=12).map(|i| format!("class_{i}")))
                .collect(),
            "MAKE_ITEM_LARECODE" => ["band", "rare", "magic", "general"].map(String::from).to_vec(),
            _ => header.split(',').map(str::to_ascii_lowercase).collect(),
        };
        let mut cells = fixture_rows[0].split(',').chain(std::iter::repeat("0"));
        let expected: Table = fields
            .iter()
            .map(|field| {
                let raw = cells.next().unwrap();
                let value = match field.as_str() {
                    "angle" | "enddamage" => 0.into(),
                    "name" | "enname" | "krname" | "description" => raw.into(),
                    _ => raw.parse::<i64>().unwrap().into(),
                };
                (field.clone(), value)
            })
            // Q-1997: the skills tables' `Description` is not read, so the copy has no such column.
            .filter(|(field, _)| field != "description")
            .collect();
        assert_eq!(rows(&real, &name), std::slice::from_ref(&expected), "{name}");
        let fields: Vec<String> = fields
            .into_iter()
            .filter(|field| field != "description")
            .collect();
        let schema: Table =
            toml::from_str(&fs::read_to_string(package.join(cs_profile::schema_file_id(&name))).unwrap())
                .unwrap();
        let columns = schema["column"].as_array().unwrap();
        assert_eq!(columns.len(), fields.len());
        for (i, (column, field)) in columns.iter().zip(fields).enumerate() {
            assert_eq!(column["name"].as_str(), Some(field.as_str()));
            assert_eq!(
                column.get("key").and_then(toml::Value::as_bool),
                (i == 0).then_some(true)
            );
            let ty = if i == 0 && stock.starts_with("MAKE_") {
                assert_eq!(column["min"].as_integer(), Some(0));
                assert_eq!(column["max"].as_integer(), Some(255));
                "u32"
            } else if expected[&field].is_str() {
                "string"
            } else {
                "i32"
            };
            assert_eq!(column["type"].as_str(), Some(ty), "{name}.{field}");
        }
    }

    let report_real = report(&real);
    let findings = report_real["server"]["findings"].as_array().unwrap();
    assert!(findings.iter().any(|f| {
        f["reason"]
            .as_str()
            .unwrap()
            .contains("real reading; 1 of 1 valid rows")
    }));
    assert!(findings.iter().any(|f| {
        f["file"] == "MAKE_ITEM_LARECODE.csv"
            && f["reason"]
                .as_str()
                .unwrap()
                .contains("kept line 2, dropped line 3")
    }));
    for name in C5_UNREAD {
        assert_eq!(
            report_real["server"]["accepted_not_read"][name],
            format!("{name}.csv")
        );
    }
    let not_converted = report_real["server"]["not_converted"].as_object().unwrap();
    assert!(!not_converted.contains_key("production tables"));
    assert!(!not_converted.contains_key("MAGIC and MAGIC_TYPE1–8"));

    write(
        &server.join("MAGIC_TYPE3.csv"),
        "iNum,Radius,Angle,DirectType,FirstDamage,EndDamage,TimeDamage,Duration,Attribute\n101,2,4,-5,-7,8,9,0,0\n",
    );
    check(convert(&client_root, Some(&server), &shifted, &[]), 0);
    assert_eq!(output_files(&package), output_files(&shifted.join("ko1534.base")));
    let report_shifted = report(&shifted);
    assert!(
        report_shifted["server"]["findings"]
            .as_array()
            .unwrap()
            .iter()
            .any(|f| {
                f["reason"]
                    .as_str()
                    .unwrap()
                    .contains("shifted reading; 0 of 1 valid rows")
            })
    );

    for &(stock, _, _) in C5_EXPORT
        .iter()
        .filter(|(stock, _, _)| stock.starts_with("MAGIC"))
    {
        fs::remove_file(server.join(format!("{stock}.csv"))).unwrap();
    }
    check(convert(&client_root, Some(&server), &absent, &[]), 0);
    let report_absent = report(&absent);
    for (stock, evidence) in [
        ("MAGIC", "Type1=27, Type2=28"),
        ("MAGIC_TYPE1", "HitRate=3, Hit=4"),
        ("MAGIC_TYPE2", "AddRange=5, NeedArrow=6"),
        ("MAGIC_TYPE3", "Duration=6, Attribute=7"),
        ("MAGIC_TYPE4", "DiseaseR=24, PoisonR=25"),
        ("MAGIC_TYPE5", "no client detail table"),
        ("MAGIC_TYPE8", "no client detail table"),
    ] {
        let file = json!(format!("{stock}.csv"));
        assert!(
            report_absent["server"]["absent_optional_tables"]
                .as_array()
                .unwrap()
                .contains(&file)
        );
        assert!(
            report_absent["server"]["findings"]
                .as_array()
                .unwrap()
                .iter()
                .any(|f| { f["file"] == file && f["reason"].as_str().unwrap().contains(evidence) })
        );
        assert!(
            !absent
                .join(format!(
                    "ko1534.base/tables/ko/{}.toml",
                    stock.to_ascii_lowercase()
                ))
                .exists()
        );
    }
}

#[test]
fn map_586_map_632_map_635_map_722_map_883_map_884_c6_package() {
    let root = fixture();
    let [client_root, server, out] = ["client", "server", "out"].map(|name| root.path().join(name));
    client(&client_root);
    write(
        &client_root.join("data/Zones.tbl"),
        zone_fixture::conversion_table_with_ids(20, (210, 0), 550),
    );
    let mut cloak = Vec::new();
    for word in [7_i32, 6, 7, 6, 6, 6, 6, 6, 2] {
        cloak.extend(word.to_le_bytes());
    }
    for (id, name, price, grade, points, tier) in [
        (0_i32, "fixture A", 500_i32, 2_i32, 600_i32, 8_i32),
        (101, "fixture B", 0, 3, 700, 2),
    ] {
        cloak.extend(id.to_le_bytes());
        cloak.extend((name.len() as i32).to_le_bytes());
        cloak.extend(name.as_bytes());
        for number in [price, 0, grade, points, tier] {
            cloak.extend(number.to_le_bytes());
        }
    }
    write(&client_root.join("data/Cloak.tbl"), encrypt_tbl(cloak));
    // MAP-585, KOP-216 (Q-1162): the king's symbol.
    write(&client_root.join("Symbol_US/S_0_4_0.DXT"), zone_fixture::dxt());

    export(
        &server,
        false,
        false,
        false,
        false,
        &[
            (
                "MONSTER_CHALLENGE",
                "sIndex,bLevelMin,bLevelMax",
                &["1,20,39", "2,40,80"],
            ),
            (
                "MONSTER_CHALLENGE_SUMMON_LIST",
                "sIndex,bLevel,bStage,bStageLevel,sTime,sSid,sCount,sPosX,sPosZ,bRange",
                &[
                    "13,2,1,,310,9,8,81,93,20",
                    "14,3,2,,31,9,3,73,88,4",
                    "15,1,1,,99,9,2,42,47,2",
                ],
            ),
        ],
    );
    let path = server.join("ZONE_INFO.csv");
    let mut zones = fs::read_to_string(&path).unwrap();
    zones.push_str("21,sample.smd,400,500\n55,sample.smd,400,500\n");
    write(&path, zones);

    check(
        convert(&client_root, Some(&server), &out, &["--ko-neutral-town"]),
        0,
    );
    assert_eq!(rows(&out, "clan_duties").len(), 11);
    assert_eq!(rows(&out, "clan_tiers").len(), 12);
    assert_eq!(rows(&out, "rankings").len(), 5);
    let homes = rows(&out, "nation_homes");
    assert_eq!(
        homes[0]["area"].as_array().unwrap(),
        &[12.0, -18.0, 16.0, -13.0].map(toml::Value::Float)
    );
    assert_eq!(
        homes[1]["area"].as_array().unwrap(),
        &[20.0, -24.0, 22.0, -21.0].map(toml::Value::Float)
    );
    let zones = rows(&out, "zones");
    let town = zones
        .iter()
        .find(|row| row["id"].as_integer() == Some(210))
        .unwrap();
    assert_eq!(town["hostility"].as_integer(), Some(0));
    assert_eq!(town["trade_other_nations"].as_bool(), Some(true));
    let profile_dir = out.join("ko1534.base/profile");
    let profile: Table =
        toml::from_str(&fs::read_to_string(profile_dir.join("profile.toml")).unwrap()).unwrap();
    assert!(
        profile["parts"]["values"]
            .as_array()
            .unwrap()
            .contains(&"helper_world".into())
    );
    let helper: Table =
        toml::from_str(&fs::read_to_string(profile_dir.join("world/helper.toml")).unwrap()).unwrap();
    let expected: Table = toml::from_str(
        r#"
[town]
enabled = true
cooldown = 0
server_checks = true
refuse_zones = [840]
min_hp_percent = 50
hp_exempt_zones = [550]
sources = ["table", "start"]
points = [{ zone = 550, nation = 0, to_zone = 210, area = [306, -352, 306, -352], whole_metres = true }]
[recommend]
cooldown = 10
"#,
    )
    .unwrap();
    assert_eq!(helper, expected);
    let report = report(&out);
    for key in [
        "town.points / town.sources",
        "town.enabled / town.cooldown / town.server_checks",
        "town.refuse_zones / town.min_hp_percent / town.hp_exempt_zones",
        "recommend.cooldown",
    ] {
        assert!(
            report["server"]["tables_waiting"]
                .as_object()
                .unwrap()
                .get(key)
                .is_none()
        );
    }

    let social: Table =
        toml::from_str(&fs::read_to_string(profile_dir.join("social.toml")).unwrap()).unwrap();
    // KOP-216 (CSC-012, Q-1667): the beginner-helper mark on entity state bit 16, a row the pinned engine's type takes.
    let expected: Table =
        toml::from_str(r#"title_symbols = [{ state_bit = 16, texture = "ko/symbol/title_1.ktx2" }]"#)
            .unwrap();
    assert_eq!(social["clans"]["title_symbols"], expected["title_symbols"]);
    cs_profile::engine::profile_schema()
        .unwrap()
        .entry("clans.title_symbols")
        .unwrap()
        .ty
        .from_toml(&social["clans"]["title_symbols"])
        .unwrap();

    let designs = rows(&out, "clan_cloaks");
    assert_eq!(designs[0]["id"].as_integer(), Some(10_000));
    let prices = rows(&out, "clan_cloak_prices");
    assert_eq!(prices[0]["listed"].as_bool(), Some(false));
    assert_eq!(prices[1]["clan_points"].as_integer(), Some(700));
    let waves = rows(&out, "war_waves");
    assert_eq!(waves.len(), 2);
    assert_eq!(waves[0]["war"].as_integer(), Some(5));
    assert_eq!(waves[1]["war"].as_integer(), Some(6));
    assert_eq!(waves[1]["at"].as_integer(), Some(31));
    assert_eq!(waves[1]["z"].as_float(), Some(-88.0));
    assert_pkg_034_world_files(&out.join("ko1534.base"));
    build_and_release(root.path(), &out);
}

/// Converts the synthetic client with `UI\class_N.dxt` for each N in `pictures` and the synthetic server export,
/// and returns the written `profile/ui/quests_party.toml` as TOML and as the pinned loader reads it, with the
/// report's NPC picture warnings.
fn class_icon_profile(pictures: impl IntoIterator<Item = u32>) -> (Table, cs_profile::Profile, Vec<String>) {
    let root = fixture();
    let [client_root, server, out] = ["client", "server", "out"].map(|name| root.path().join(name));
    client(&client_root);
    for number in pictures {
        write(
            &client_root.join(format!("UI/class_{number}.dxt")),
            zone_fixture::dxt(),
        );
    }
    export(&server, false, false, false, false, &[]);
    check(convert(&client_root, Some(&server), &out, &[]), 0);
    let file = "profile/ui/quests_party.toml";
    let bytes = fs::read(out.join("ko1534.base").join(file)).unwrap();
    let manifest = format!(
        "name = 'fixture'\nversion = '1.0.0'\nprofile_api = '{}'\n[parts]\nvalues = ['quests_party_ui']",
        cs_profile::PROFILE_API
    );
    let source = cs_profile::MemorySource::new()
        .with_deferred_references()
        .with(cs_profile::MANIFEST_ID, manifest)
        .with(file, bytes.clone());
    let profile = cs_profile::Profile::load(
        &source,
        &cs_profile::engine::profile_schema().unwrap(),
        &cs_profile::engine::engine_tables().unwrap(),
    )
    .unwrap();
    let warnings = report(&out)["server"]["findings"]
        .as_array()
        .unwrap()
        .iter()
        .filter(|finding| finding["file"] == "npc images" && finding["severity"] == "warning")
        .map(|finding| finding["reason"].as_str().unwrap().to_owned())
        .collect();
    (toml::from_slice(&bytes).unwrap(), profile, warnings)
}

/// The party icon the engine draws for a member: the first `nqp.party.class_icons` row whose `classes` and
/// `nations` both hold the member's, an empty list holding any.
fn party_icon(profile: &cs_profile::Profile, class: i64, nation: i64) -> Option<String> {
    class_icon(profile, "nqp.party.class_icons", |row| {
        matches_id(row, "classes", class) && matches_id(row, "nations", nation)
    })
}

/// The board icon the engine draws for a `board.class_lines` group: the first `nqp.board.class_icons` row of that
/// group whose `nations` holds the entry's.
fn board_icon(profile: &cs_profile::Profile, group: i64, nation: i64) -> Option<String> {
    class_icon(profile, "nqp.board.class_icons", |row| {
        row.get("group") == Some(&cs_profile::ProfileValue::Int(group)) && matches_id(row, "nations", nation)
    })
}

fn class_icon(
    profile: &cs_profile::Profile,
    key: &str,
    matches: impl Fn(&BTreeMap<String, cs_profile::ProfileValue>) -> bool,
) -> Option<String> {
    use cs_profile::ProfileValue;
    profile.list(key).unwrap().iter().find_map(|row| {
        let ProfileValue::Record(row) = row else {
            panic!("{key} row {row:?}");
        };
        match row.get("image") {
            Some(ProfileValue::Str(image)) if matches(row) => Some(image.clone()),
            _ => None,
        }
    })
}

fn matches_id(row: &BTreeMap<String, cs_profile::ProfileValue>, key: &str, id: i64) -> bool {
    match row.get(key) {
        Some(cs_profile::ProfileValue::List(ids)) => {
            ids.is_empty() || ids.contains(&cs_profile::ProfileValue::Int(id))
        }
        _ => true,
    }
}

/// KOP-189, KOP-190 (51o §4.6.2): the party icon rows list the base and master classes of the warrior, rogue and
/// mage, nation 2's rows first and the others for any nation, each nation's priest row last for every other class;
/// the board's rows go by group in the same order. Read back through the pinned loader, the engine's first match
/// gives every class of every nation its picture.
#[test]
fn kop_189_kop_190_class_icons_for_every_class() {
    let (written, profile, _) = class_icon_profile(0..8);
    let nqp = &written["nqp"];
    let picture = |number: i64| format!("ui/class_{number}.ktx2");
    let lists = [
        vec![101, 105, 106, 201, 205, 206],
        vec![102, 107, 108, 202, 207, 208],
        vec![103, 109, 110, 203, 209, 210],
        vec![],
    ];
    let mut party = Vec::new();
    let mut board = Vec::new();
    for (start, nations) in [(0, vec![2]), (4, vec![])] {
        for (group, classes) in (0_i64..).zip(&lists) {
            party.push(toml::Value::Table(Table::from_iter([
                ("image".to_owned(), picture(start + group).into()),
                ("classes".to_owned(), classes.clone().into()),
                ("nations".to_owned(), nations.clone().into()),
            ])));
            board.push(toml::Value::Table(Table::from_iter([
                ("image".to_owned(), picture(start + group).into()),
                ("group".to_owned(), group.into()),
                ("nations".to_owned(), nations.clone().into()),
            ])));
        }
    }
    assert_eq!(nqp["party"]["class_icons"].as_array().unwrap(), &party);
    assert_eq!(nqp["board"]["class_icons"].as_array().unwrap(), &board);

    for (class, nation, number) in [
        (112, 1, 7),
        (212, 2, 3),
        (105, 2, 0),
        (207, 1, 5),
        (110, 1, 6),
        (101, 3, 4),
    ] {
        assert_eq!(
            party_icon(&profile, class, nation),
            Some(picture(number)),
            "class {class} nation {nation}"
        );
    }
    for nation in [1, 2, 3] {
        let start = if nation == 2 { 0 } else { 4 };
        for class in (101..=112).chain(201..=212) {
            let group = match class % 100 {
                1 | 5 | 6 => 0,
                2 | 7 | 8 => 1,
                3 | 9 | 10 => 2,
                _ => 3,
            };
            assert_eq!(
                party_icon(&profile, class, nation),
                Some(picture(start + group)),
                "class {class} nation {nation}"
            );
        }
        for group in 0..4 {
            assert_eq!(
                board_icon(&profile, group, nation),
                Some(picture(start + group)),
                "group {group} nation {nation}"
            );
        }
    }
}

/// KOP-189 (Q-1902): with any of the eight class pictures missing, neither the party nor the board gets class icon
/// rows, so no member shows another group's icon, and one warning names every missing picture.
#[test]
fn kop_189_q_1902_missing_class_picture_writes_no_rows() {
    let (_, _, complete) = class_icon_profile(0..8);
    for missing in [&[3][..], &[0, 7]] {
        let (written, profile, warnings) =
            class_icon_profile((0..8).filter(|number| !missing.contains(number)));
        for (section, key) in [
            ("party", "nqp.party.class_icons"),
            ("board", "nqp.board.class_icons"),
        ] {
            assert_eq!(
                written["nqp"][section].get("class_icons"),
                None,
                "{key} with {missing:?} missing"
            );
            assert_eq!(profile.list(key), Some(&[][..]), "{key} with {missing:?} missing");
        }
        // The warnings this run adds to those of the run with every picture.
        let mut added = warnings;
        for warning in &complete {
            let index = added.iter().position(|added| added == warning).unwrap();
            added.remove(index);
        }
        assert_eq!(added.len(), 1, "{added:?}");
        for number in 0..8 {
            assert_eq!(
                added[0].contains(&format!("ui/class_{number}.dxt")),
                missing.contains(&number),
                "{added:?}"
            );
        }
    }
}

/// TST-044 (Q-1532, PKG-034, BLS-050, Q-1530): every `profile/world/` file is role server, the sale board's server
/// keys and KOP-192's world weather are there, and no server-marked board or war wave key is in a `both` file.
fn assert_pkg_034_world_files(package: &Path) {
    let descriptor: Table =
        toml::from_str(&fs::read_to_string(package.join("package.toml")).unwrap()).unwrap();
    let rules = cs_pack_core::FolderRules::default();
    let mut world = Vec::new();
    let profile = package.join("profile/world");
    for entry in fs::read_dir(&profile).unwrap() {
        let id = format!("profile/world/{}", entry.unwrap().file_name().to_str().unwrap());
        let declared = descriptor
            .get("roles")
            .and_then(toml::Value::as_table)
            .and_then(|roles| {
                roles.iter().find(|(_, paths)| {
                    paths
                        .as_array()
                        .unwrap()
                        .iter()
                        .any(|path| path.as_str() == Some(&id))
                })
            })
            .map(|(role, _)| role.clone());
        let role = declared.unwrap_or_else(|| rules.role_for(&id.parse().unwrap()).as_str().to_owned());
        assert_eq!(role, "server", "{id}");
        world.push(id);
    }
    for id in ["profile/world/boards.toml", "profile/world/weather.toml"] {
        assert!(world.iter().any(|file| file == id), "{id} missing: {world:?}");
    }
    let read =
        |id: &str| -> Table { toml::from_str(&fs::read_to_string(package.join(id)).unwrap()).unwrap() };
    let boards = read("profile/boards.toml");
    let world_boards = read("profile/world/boards.toml");
    for key in ["anywhere", "posts", "per_character", "lifetime", "sweep"] {
        assert!(boards["sale_board"].get(key).is_none(), "sale_board.{key}");
        assert!(world_boards["sale_board"].get(key).is_some(), "sale_board.{key}");
    }
    let war = read("profile/war.toml");
    for key in ["waves_alive_max", "waves_per_tick"] {
        assert!(war.get(key).is_none(), "war.{key}");
    }
    let weather = read("profile/world/weather.toml");
    assert!(weather["weather"].get("interval").is_none());
    assert_eq!(weather["weather"]["presets"].as_array().unwrap().len(), 3);
}

#[test]
fn t_map_552_nqs_020_kop_184_events_and_coupon_pack() {
    let root = fixture();
    let [client_root, server, out] = ["client", "server", "out"].map(|name| root.path().join(name));
    client(&client_root);
    export(
        &server,
        false,
        false,
        false,
        false,
        &[(
            "COUPON_SERIAL_LIST",
            "strSerialNum",
            &["Example", "example", "Example", "123456789012345678901"],
        )],
    );
    write(
        &server.join("maps/1.evt"),
        b"EVENT 1100\nA CHECK_EDITBOX\nE RETURN",
    );
    write(&server.join("maps/2.evt"), b"EVENT 1\nEVENT 2\n");
    check(convert(&client_root, Some(&server), &out, &[]), 0);
    let package = out.join("ko1534.base");
    let load = |name| fs::read(package.join(name)).unwrap();
    let zone = cs_formats::zone_server::ZoneServer::from_slice(&load("zones/10.cszsrv")).unwrap();
    assert_eq!(zone.events.as_deref(), Some("events/10.csevt"));
    let global = cs_formats::events::EventSet::from_slice(&load("events/global.csevt")).unwrap();
    // KOP-216 (Q-1720): the export has no quest 50, so the conversion writes its own hidden quest 50, and the global
    // set holds only the beginner helper's graduation (`events.on_level`) and login (`events.on_login`) events.
    assert_eq!(
        global.events.iter().map(|event| event.id).collect::<Vec<_>>(),
        [4_000_000_018, 4_000_000_019]
    );
    let quests = rows(&out, "quests");
    let expected: Table = toml::from_str("id = 50\ntitle = 'ko.quest.untitled'\nlist = 'hidden'").unwrap();
    assert_eq!(quests, [expected]);
    let schema = cs_profile::engine::profile_schema().unwrap();
    for (key, event) in [("on_level", 4_000_000_018), ("on_login", 4_000_000_019)] {
        let file = schema.entry(&format!("events.{key}")).unwrap().file();
        let file: Table = toml::from_slice(&fs::read(package.join(file)).unwrap()).unwrap();
        assert_eq!(file["events"][key].as_integer(), Some(event), "events.{key}");
    }
    let rejected = cs_formats::events::EventSet::from_slice(&load("events/20.csevt")).unwrap();
    assert!(rejected.events.is_empty());
    let set = cs_formats::events::EventSet::from_slice(&load("events/10.csevt")).unwrap();
    assert_eq!(set.events[0].id, 1100);
    assert_eq!(
        set.events[0].conditions[0]["name"].as_str(),
        Some("ko_coupon_unlisted")
    );
    let coupons: Table = toml::from_slice(&load("tables/ko/coupon_serials.toml")).unwrap();
    let serials: Vec<_> = coupons["row"]
        .as_array()
        .unwrap()
        .iter()
        .map(|row| row["serial"].as_str().unwrap())
        .collect();
    assert_eq!(serials, ["Example", "example"]);
    // MAP-552 "The coupon rule" (Q-2068): the set calls it, so the package holds it, with the list's serials.
    let rule = String::from_utf8(load("profile/rules/ko_coupon.luau")).unwrap();
    assert!(rule.contains("[\"Example\"] = true") && rule.contains("[\"example\"] = true"));
    assert!(rule.contains("ko_coupon_unlisted = function"));
    let built = build_and_release(root.path(), &out);
    assert!(!built.contains("undefined rule"), "{built}");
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

// SVD-140 to SVD-144: the same synthetic export as a SQL Server 2000 backup, and as a backup of a later release.

/// Marker text in the synthetic backup's personal and unknown tables: it must never reach an output, the report or
/// the log (T-SVD-16).
const MARKER: &str = "synthetic-personal-marker-5c1e";

/// A column type for the synthetic backup, chosen from the CSV cells it holds.
fn backup_column(name: &str, cells: &[&[u8]]) -> mssql_bak::fixture::HeapColumn {
    use mssql_bak::fixture::HeapColumn;
    let texts: Option<Vec<&str>> = cells
        .iter()
        .filter(|cell| !cell.is_empty())
        .map(|cell| std::str::from_utf8(cell).ok())
        .collect();
    match texts {
        Some(texts) if !texts.is_empty() && texts.iter().all(|t| t.parse::<i16>().is_ok()) => {
            HeapColumn::smallint(name)
        }
        Some(texts) if !texts.is_empty() && texts.iter().all(|t| t.parse::<i32>().is_ok()) => {
            HeapColumn::int(name)
        }
        Some(texts)
            if !texts.is_empty() && texts.iter().all(|t| t.parse::<f64>().is_ok() && t.contains('.')) =>
        {
            HeapColumn::float(name)
        }
        _ => {
            let width = cells.iter().map(|cell| cell.len()).max().unwrap_or(1).max(1);
            HeapColumn::varchar(name, width as i16)
        }
    }
}

/// A cell's stored bytes for its column; an empty CSV cell is NULL (the export's `null` text is empty).
fn backup_cell(column: &mssql_bak::fixture::HeapColumn, cell: &[u8]) -> Option<Vec<u8>> {
    if cell.is_empty() {
        return None;
    }
    let text = || std::str::from_utf8(cell).unwrap();
    Some(match column.xtype {
        52 => text().parse::<i16>().unwrap().to_le_bytes().to_vec(),
        56 => text().parse::<i32>().unwrap().to_le_bytes().to_vec(),
        62 => text().parse::<f64>().unwrap().to_le_bytes().to_vec(),
        _ => cell.to_vec(),
    })
}

/// One table of the synthetic game database: object id, name, columns, and cells as stored bytes (`None` for NULL).
type SyntheticTable = (
    i32,
    String,
    Vec<mssql_bak::fixture::HeapColumn>,
    Vec<Vec<Option<Vec<u8>>>>,
);

/// A table of `varchar(64)` columns.
fn text_table(id: i32, name: &str, columns: &[&str], rows: &[&[&str]]) -> SyntheticTable {
    let columns = columns
        .iter()
        .map(|c| mssql_bak::fixture::HeapColumn::varchar(c, 64))
        .collect();
    let rows = rows
        .iter()
        .map(|row| row.iter().map(|cell| Some(cell.as_bytes().to_vec())).collect())
        .collect();
    (id, name.to_owned(), columns, rows)
}

/// The synthetic game database of the (unquoted, cp949) export in `export`: every CSV table, with column types chosen
/// from its cells, plus personal and unknown tables holding [`MARKER`]. Both the hand-built backups and the SQL
/// script of the T-SVD-17 fixture maker hold exactly these tables.
fn synthetic_tables(export: &Path) -> Vec<SyntheticTable> {
    let mut tables = Vec::new();
    let mut id = 1000;
    let mut csvs: Vec<_> = fs::read_dir(export)
        .unwrap()
        .map(|entry| entry.unwrap().path())
        .filter(|path| path.extension().is_some_and(|e| e == "csv"))
        .collect();
    csvs.sort();
    for path in csvs {
        let name = path.file_stem().unwrap().to_str().unwrap().to_owned();
        id += 1;
        if name == "K_WARPINFO" {
            // An accepted table (SVD-104): decoded for the report, never converted.
            tables.push(text_table(id, &name, &["nIndex"], &[&["1"]]));
            continue;
        }
        let bytes = fs::read(&path).unwrap();
        let lines: Vec<&[u8]> = bytes.split(|&b| b == b'\n').filter(|l| !l.is_empty()).collect();
        let header: Vec<&str> = std::str::from_utf8(lines[0]).unwrap().split(',').collect();
        let rows: Vec<Vec<&[u8]>> = lines[1..]
            .iter()
            .map(|l| l.split(|&b| b == b',').collect())
            .collect();
        let columns: Vec<_> = header
            .iter()
            .enumerate()
            .map(|(i, column)| {
                let cells: Vec<&[u8]> = rows.iter().map(|row| row[i]).collect();
                backup_column(column, &cells)
            })
            .collect();
        let cells: Vec<Vec<Option<Vec<u8>>>> = rows
            .iter()
            .map(|row| {
                columns
                    .iter()
                    .zip(row)
                    .map(|(c, cell)| backup_cell(c, cell))
                    .collect()
            })
            .collect();
        tables.push((id, name, columns, cells));
    }
    tables.push(text_table(
        2001,
        "TB_USER",
        &["strAccountID", "strPasswd"],
        &[&[MARKER, MARKER]],
    ));
    tables.push(text_table(
        2002,
        "USERDATA",
        &["strUserID", "Nation"],
        &[&[MARKER, "1"], &["second", MARKER]],
    ));
    tables.push(text_table(2003, "SERVER_NOTES", &["strText"], &[&[MARKER]]));
    tables
}

/// Writes `game.bak`, a SQL Server 2000 backup holding [`synthetic_tables`].
fn backup_from_export(export: &Path, options: mssql_bak::fixture::ContainerOptions) -> Vec<u8> {
    backup_from_export_at(export, 539, &[], options)
}

/// As [`backup_from_export`], for a database of `version`, with the tables named in `page_compressed` marked as
/// page-compressed (a later release's catalog only). The container names the release that writes `version` unless
/// `options` names another.
fn backup_from_export_at(
    export: &Path,
    version: u16,
    page_compressed: &[&str],
    options: mssql_bak::fixture::ContainerOptions,
) -> Vec<u8> {
    use mssql_bak::fixture::{DatabaseSpec, container, software_major_for};
    let mut db = DatabaseSpec::new("synthetic_game");
    db.version = version;
    let mut page = 64;
    for (id, name, columns, cells) in synthetic_tables(export) {
        page = db.add_heap(id, &name, &columns, &cells, page);
    }
    for table in &mut db.tables {
        if page_compressed.contains(&table.name.as_str()) {
            table.compression = 2;
        }
    }
    let options = mssql_bak::fixture::ContainerOptions {
        software_major: options
            .software_major
            .or_else(|| Some(software_major_for(version))),
        ..options
    };
    container(&db.data_stream(), options)
}

/// A second backup: an account database with only personal tables.
fn account_backup() -> Vec<u8> {
    use mssql_bak::fixture::{ContainerOptions, DatabaseSpec, container};
    let mut db = DatabaseSpec::new("synthetic_account");
    let (id, name, columns, cells) = text_table(3001, "TB_USER", &["strAccountID"], &[&[MARKER]]);
    db.add_heap(id, &name, &columns, &cells, 64);
    container(&db.data_stream(), ContainerOptions::default())
}

/// A `--server` folder holding `backup` as `game.bak` and the export's maps.
fn backup_folder(export: &Path, folder: &Path, backup: &[u8]) {
    let _ = fs::remove_dir_all(folder);
    write(&folder.join("game.bak"), backup);
    for entry in fs::read_dir(export.join("maps")).unwrap() {
        let entry = entry.unwrap();
        write(
            &folder.join("maps").join(entry.file_name()),
            fs::read(entry.path()).unwrap(),
        );
    }
}

fn contains_marker(bytes: &[u8]) -> bool {
    bytes.windows(MARKER.len()).any(|w| w == MARKER.as_bytes())
}

/// T-SVD-16 (SVD-142, SVD-144), with the synthetic counterpart of T-SVD-14 (SVD-140, SVD-143): a backup of the
/// same tables as a CSV export converts to the same package, its personal tables are never decoded, and their
/// marker text reaches no output, report or log.
#[test]
fn t_svd_14_t_svd_16_synthetic_backup_converts_like_its_export_and_keeps_personal_data() {
    for (version, release, sql_server_version) in [
        (539, "SQL Server 2000", "8.0"),
        (904, "SQL Server 2019", "15.0"),
        (957, "SQL Server 2022", "16.0"),
    ] {
        synthetic_backup_converts_like_its_export(version, release, sql_server_version);
    }
}

fn synthetic_backup_converts_like_its_export(version: u16, release: &str, sql_server_version: &str) {
    let root = fixture();
    let client_root = root.path().join("client");
    let csv = root.path().join("server-csv");
    client(&client_root);
    export(&csv, true, false, false, false, C5_EXPORT);
    let out_csv = root.path().join("out-csv");
    check(convert(&client_root, Some(&csv), &out_csv, &[]), 0);

    let bak = root.path().join("server-bak");
    backup_folder(
        &csv,
        &bak,
        &backup_from_export_at(
            &csv,
            version,
            &[],
            mssql_bak::fixture::ContainerOptions {
                log_bytes: 4096,
                ..Default::default()
            },
        ),
    );
    write(&bak.join("account.bak"), account_backup());
    let out_bak = root.path().join("out-bak");
    let output = convert(&client_root, Some(&bak), &out_bak, &[]);
    assert!(!contains_marker(&output.stdout) && !contains_marker(&output.stderr));
    check(output, 0);

    let mut csv_files = output_files(&out_csv);
    let mut bak_files = output_files(&out_bak);
    csv_files.remove(Path::new("report.json"));
    let report_bytes = bak_files.remove(Path::new("report.json")).unwrap();
    assert_eq!(
        csv_files.keys().collect::<Vec<_>>(),
        bak_files.keys().collect::<Vec<_>>()
    );
    for (name, bytes) in &csv_files {
        assert!(*bytes == bak_files[name], "{} differs", name.display());
    }
    assert!(!contains_marker(&report_bytes));
    for (name, bytes) in &bak_files {
        assert!(!contains_marker(bytes), "{}", name.display());
    }

    let report = report(&out_bak);
    let backup = &report["server_backup"];
    assert_eq!(backup["file"], "game.bak");
    assert_eq!(backup["release"], release);
    assert_eq!(backup["sql_server_version"], sql_server_version);
    assert_eq!(backup["backup_date"], "2003-04-05 06:07:08");
    assert_eq!(backup["log_bytes"], 4096);
    // SVD-144 (Q-1798): the metadata comes from the backup's header, which keeps the database's name and version
    // where no published document says; they are left out.
    assert!(backup.get("database_name").is_none() && backup.get("database_version").is_none());
    assert_eq!(backup["other_backups"], json!([{ "file": "account.bak" }]));
    let tables = backup["tables"].as_array().unwrap();
    let table = |name: &str| tables.iter().find(|t| t["name"] == name).unwrap().clone();
    assert_eq!(table("TB_USER")["status"], "personal");
    assert_eq!(table("USERDATA")["status"], "personal");
    assert_eq!(table("USERDATA")["catalog_rows"], 2);
    assert_eq!(table("USERDATA")["slots"], 2);
    assert!(table("USERDATA").get("rows_read").is_none());
    assert_eq!(
        table("USERDATA")["columns"],
        json!([{ "name": "strUserID", "type": "varchar(64)" }, { "name": "Nation", "type": "varchar(64)" }])
    );
    assert_eq!(table("SERVER_NOTES")["status"], "unknown");
    let monsters = table("K_MONSTER");
    assert_eq!(monsters["status"], "read");
    assert_eq!(monsters["rows_read"], 2);
    assert_eq!(monsters["pages_skipped"], 0);
    assert_eq!(table("K_WARPINFO")["rows_read"], 1);
    // SVD-143 (Q-1995): the columns of a read table that were not decoded, with the reason; none for a table whose
    // every column is read.
    let skipped = table("START_POSITION")["skipped_columns"]
        .as_array()
        .unwrap()
        .clone();
    assert_eq!(skipped.len(), 4, "{skipped:?}");
    for column in &skipped {
        assert!(column["name"].as_str().unwrap().contains("Gate"), "{column}");
        assert_eq!(column["reason"], "not a column SVD-103 reads for this table");
    }
    assert_eq!(
        table("K_WARPINFO")["skipped_columns"],
        json!([{ "name": "nIndex", "reason": "the table is accepted but not read (SVD-104)" }])
    );
    assert!(monsters.get("skipped_columns").is_none());
    assert_eq!(backup["refused"], json!([]));
    let trace: Vec<&str> = backup["read_trace"]
        .as_array()
        .unwrap()
        .iter()
        .map(|t| t.as_str().unwrap())
        .collect();
    assert!(
        trace.contains(&"K_MONSTER") && trace.contains(&"K_WARPINFO"),
        "{trace:?}"
    );
    for unread in ["TB_USER", "USERDATA", "SERVER_NOTES"] {
        assert!(!trace.contains(&unread), "{unread} decoded: {trace:?}");
    }
    for name in trace {
        assert_eq!(table(name)["status"], "read", "{name}");
    }
    assert!(report["server"].get("unknown_files").is_none());

    // SVD-140 (Q-2163): `--server` naming the backup file converts as its folder does; the folder's other files, the
    // other backup and a stray file among them, are neither read nor listed.
    if version == 957 {
        write(&bak.join("SHA256SUMS"), "unit");
        write(&bak.join("notes.txt"), "unit");
        let out_file = root.path().join("out-bak-file");
        check(
            convert(&client_root, Some(&bak.join("game.bak")), &out_file, &[]),
            0,
        );
        let mut file_files = output_files(&out_file);
        let file_report = file_files.remove(Path::new("report.json")).unwrap();
        assert_eq!(file_files, bak_files);
        let file_report: serde_json::Value = serde_json::from_slice(&file_report).unwrap();
        assert!(file_report["server_backup"].get("other_backups").is_none());
        assert!(file_report["server"].get("unknown_files").is_none());
        // SVD-105(2) (Q-2163): given the folder, the stray file is listed as unknown, never opened, and the run goes on;
        // the checksum list beside it is not part of the export, so not unknown (Q-2217).
        let out_folder = root.path().join("out-bak-folder");
        check(convert(&client_root, Some(&bak), &out_folder, &[]), 0);
        assert_eq!(
            self::report(&out_folder)["server"]["unknown_files"],
            json!(["notes.txt"])
        );
    }
}

/// T-SVD-15 (SVD-140, SVD-141): each refused backup stops the run with exit code 2 and a message that names what
/// was found and what to do; so do folders with both CSV tables and a backup, and with two game databases.
#[test]
fn t_svd_15_refused_backups_stop_with_their_messages() {
    use mssql_bak::fixture::ContainerOptions;
    let root = fixture();
    let client_root = root.path().join("client");
    let csv = root.path().join("server-csv");
    client(&client_root);
    export(&csv, true, false, false, false, &[]);
    let good = backup_from_export(&csv, ContainerOptions::default());
    let folder = root.path().join("server-bak");
    let refused = |backup: Vec<u8>, expected: &[&str]| {
        backup_folder(&csv, &folder, &backup);
        let output = convert(&client_root, Some(&folder), &root.path().join("out"), &[]);
        let message = String::from_utf8_lossy(&output.stderr).into_owned();
        assert_eq!(output.status.code(), Some(2), "{message}");
        for part in expected {
            assert!(message.contains(part), "{part:?} not in {message}");
        }
        assert!(!contains_marker(&output.stderr) && !contains_marker(&output.stdout));
        assert!(!root.path().join("out/report.json").exists());
    };
    let with = |options: ContainerOptions| backup_from_export(&csv, options);
    let advice =
        "reads backups of SQL Server 2000 databases (database version 539) and of SQL Server 2008 to 2022";
    for (major, release) in [(7, "an unknown release"), (17, "an unknown release")] {
        refused(
            with(ContainerOptions {
                software_major: Some(major),
                ..Default::default()
            }),
            &[
                "game.bak: unsupported backup",
                &format!("a backup written by {release} (backup software version {major})"),
                advice,
                "make the CSV export instead",
            ],
        );
    }
    // SQL Server 2005 (SVD-141, Q-1798): restore it on a newer server and back it up again.
    refused(
        with(ContainerOptions {
            software_major: Some(9),
            ..Default::default()
        }),
        &[
            "game.bak: unsupported backup",
            "a backup written by SQL Server 2005 (backup software version 9)",
            "restore the backup on a server running SQL Server 2008 to 2022 and make a new full backup there",
        ],
    );
    // A page-compressed table that SVD-103 requires (refused per table, SVD-141).
    for version in [904, 957] {
        refused(
            backup_from_export_at(&csv, version, &["K_NPCPOS"], ContainerOptions::default()),
            &[
                "game.bak:K_NPCPOS: table K_NPCPOS uses page compression",
                "rebuild the table without compression",
            ],
        );
    }
    refused(
        with(ContainerOptions {
            block_attributes: 1 << 2,
            ..Default::default()
        }),
        &["compressed backup", "make an uncompressed full backup"],
    );
    refused(
        with(ContainerOptions {
            software_compression: 1,
            ..Default::default()
        }),
        &["compressed backup", "make an uncompressed full backup"],
    );
    refused(
        with(ContainerOptions {
            stream_media_attributes: 1 << 3,
            ..Default::default()
        }),
        &["encrypted stream", "make an unencrypted full backup"],
    );
    refused(
        with(ContainerOptions {
            set_attributes: Some(1 << 3),
            ..Default::default()
        }),
        &[
            "differential or incremental backup",
            "make a full database backup",
        ],
    );
    refused(
        with(ContainerOptions {
            omit_data: true,
            ..Default::default()
        }),
        &[
            "no database data stream",
            "transaction log backup",
            "make a full database backup",
        ],
    );
    refused(
        with(ContainerOptions {
            media_sequence: Some(2),
            ..Default::default()
        }),
        &[
            "medium 2 of a backup spanning several files",
            "make the full backup to a single file",
        ],
    );
    // One stripe of a backup striped over two files: the boot page went to the other file.
    let mut stripe = good.clone();
    let boot_header = {
        let mut h = vec![1u8, 13];
        h.resize(32, 0);
        h.extend_from_slice(&9u32.to_le_bytes());
        h.extend_from_slice(&1u16.to_le_bytes());
        h
    };
    let at = stripe
        .windows(boot_header.len())
        .position(|w| w[..2] == boot_header[..2] && w[32..38] == boot_header[32..38])
        .unwrap();
    stripe[at..at + 8192].fill(0);
    refused(
        stripe,
        &[
            "lacks the database's page (1:9)",
            "striped over several files",
            "make the full backup to a single file",
        ],
    );

    // Both kinds of input, and two game databases.
    backup_folder(&csv, &folder, &good);
    fs::copy(csv.join("K_MONSTER.csv"), folder.join("K_MONSTER.csv")).unwrap();
    let output = convert(&client_root, Some(&folder), &root.path().join("out"), &[]);
    assert_eq!(output.status.code(), Some(2));
    let message = String::from_utf8_lossy(&output.stderr);
    assert!(
        message.contains("both CSV tables (K_MONSTER.csv) and a database backup (game.bak)"),
        "{message}"
    );
    backup_folder(&csv, &folder, &good);
    write(&folder.join("second.bak"), &good);
    let output = convert(&client_root, Some(&folder), &root.path().join("out"), &[]);
    assert_eq!(output.status.code(), Some(2));
    let message = String::from_utf8_lossy(&output.stderr);
    assert!(
        message
            .contains("more than one backup holds a game database (a table K_MONSTER): game.bak, second.bak"),
        "{message}"
    );
}

// T-SVD-17 (SVD-141, SVD-143): backups that real SQL Server releases made of the synthetic game database.

/// T-SVD-17's fixtures: `export/`, the synthetic database's CSV export (the reference), the backups `*.bak` made from
/// the same rows by `tools/bak-fixtures`, and under `refused/` the backups each SVD-141 refusal stops.
fn bak_fixtures() -> PathBuf {
    Path::new(env!("CARGO_MANIFEST_DIR")).join("tests/fixtures/bak")
}

fn backups_in(dir: &Path) -> Vec<PathBuf> {
    let Ok(entries) = fs::read_dir(dir) else {
        return Vec::new();
    };
    let mut backups: Vec<PathBuf> = entries
        .map(|entry| entry.unwrap().path())
        .filter(|path| path.extension().is_some_and(|e| e.eq_ignore_ascii_case("bak")))
        .collect();
    backups.sort();
    backups
}

/// What each refusal fixture's message must name, by file name.
const REFUSED_FIXTURES: &[(&str, &[&str])] = &[
    (
        "page-compressed",
        &["uses page compression", "rebuild the table without compression"],
    ),
    (
        "compressed",
        &[
            "a compressed or encrypted backup",
            "MSSQLBAK",
            "without compression or encryption",
        ],
    ),
    (
        "encrypted",
        &[
            "a compressed or encrypted backup",
            "MSSQLBAK",
            "without compression or encryption",
        ],
    ),
    ("differential", &["differential", "make a full database backup"]),
    ("log", &["no database data stream", "transaction log backup"]),
];

/// T-SVD-17: each backup under [`bak_fixtures`] converts to output byte-identical with its CSV export's, decodes no
/// personal table, and each refusal fixture stops with exit code 2 and its message. Skips, with a note, while the
/// folder holds no backup.
#[test]
fn t_svd_17_real_backups_convert_like_their_export() {
    let dir = bak_fixtures();
    if check_backup_fixtures(&dir) == 0 {
        eprintln!(
            "T-SVD-17: no backups under {}; nothing to compare (tools/bak-fixtures makes them)",
            dir.display()
        );
    }
}

/// The T-SVD-17 harness itself, on a folder laid out as [`bak_fixtures`] holding synthetic backups of SQL Server
/// 2019 and 2022 and synthetic refusal fixtures.
#[test]
fn t_svd_17_harness_checks_a_fixture_folder() {
    use mssql_bak::fixture::ContainerOptions;
    let root = fixture();
    let dir = root.path().join("bak");
    let export_dir = dir.join("export");
    export(&export_dir, true, false, false, false, C5_EXPORT);
    for (name, version) in [("sql2019.bak", 904), ("sql2022.bak", 957)] {
        write(
            &dir.join(name),
            backup_from_export_at(&export_dir, version, &[], ContainerOptions::default()),
        );
    }
    let refused = |name: &str, compressed: &[&str], options: ContainerOptions| {
        write(
            &dir.join("refused").join(name),
            backup_from_export_at(&export_dir, 957, compressed, options),
        );
    };
    refused("page-compressed.bak", &["K_NPCPOS"], ContainerOptions::default());
    // SQL Server 2022 writes compressed and encrypted backups behind an MSSQLBAK header.
    for name in ["compressed.bak", "encrypted.bak"] {
        let mut wrapped = b"MSSQLBAK".to_vec();
        wrapped.resize(4096, 0);
        write(&dir.join("refused").join(name), wrapped);
    }
    refused(
        "differential.bak",
        &[],
        ContainerOptions {
            set_attributes: Some(1 << 3),
            ..Default::default()
        },
    );
    refused(
        "log.bak",
        &[],
        ContainerOptions {
            omit_data: true,
            ..Default::default()
        },
    );
    assert_eq!(check_backup_fixtures(&dir), 7);
}

/// Checks every backup of a T-SVD-17 fixture folder; returns how many there were.
fn check_backup_fixtures(dir: &Path) -> usize {
    let backups = backups_in(dir);
    let refused = backups_in(&dir.join("refused"));
    if backups.is_empty() && refused.is_empty() {
        return 0;
    }
    let export = dir.join("export");
    assert!(
        export.join("export.toml").is_file(),
        "the backups' CSV export is missing from {}",
        export.display()
    );
    let root = fixture();
    let client_root = root.path().join("client");
    client(&client_root);
    let out_csv = root.path().join("out-csv");
    check(convert(&client_root, Some(&export), &out_csv, &[]), 0);
    let mut csv_files = output_files(&out_csv);
    csv_files.remove(Path::new("report.json"));

    for file in &backups {
        let name = file.file_name().unwrap();
        let folder = root.path().join("server").join(name);
        backup_folder(&export, &folder, &fs::read(file).unwrap());
        let out = root.path().join("out").join(name);
        let output = convert(&client_root, Some(&folder), &out, &[]);
        assert!(!contains_marker(&output.stdout) && !contains_marker(&output.stderr));
        check(output, 0);
        let mut files = output_files(&out);
        for (path, bytes) in &files {
            assert!(!contains_marker(bytes), "{}: {}", file.display(), path.display());
        }
        let report_bytes = files.remove(Path::new("report.json")).unwrap();
        assert!(!contains_marker(&report_bytes), "{}", file.display());
        assert_eq!(
            csv_files.keys().collect::<Vec<_>>(),
            files.keys().collect::<Vec<_>>(),
            "{}",
            file.display()
        );
        for (path, bytes) in &csv_files {
            assert!(
                *bytes == files[path],
                "{}: {} differs",
                file.display(),
                path.display()
            );
        }
        let report = report(&out);
        let backup = &report["server_backup"];
        let release = backup["release"].as_str().unwrap();
        assert!(
            ["SQL Server 2017", "SQL Server 2019", "SQL Server 2022"].contains(&release),
            "{}: {release}",
            file.display()
        );
        let trace: Vec<&str> = backup["read_trace"]
            .as_array()
            .unwrap()
            .iter()
            .map(|t| t.as_str().unwrap())
            .collect();
        for unread in ["TB_USER", "USERDATA", "SERVER_NOTES"] {
            assert!(!trace.contains(&unread), "{}: {unread} decoded", file.display());
        }
        eprintln!(
            "T-SVD-17: {} ({release}, SQL Server version {}) converts like its export",
            file.display(),
            backup["sql_server_version"]
        );
    }

    for file in &refused {
        let stem = file.file_stem().unwrap().to_str().unwrap();
        let (_, expected) = REFUSED_FIXTURES
            .iter()
            .find(|(name, _)| *name == stem)
            .unwrap_or_else(|| panic!("{}: no expected refusal for this name", file.display()));
        let folder = root.path().join("refused").join(stem);
        backup_folder(&export, &folder, &fs::read(file).unwrap());
        let output = convert(&client_root, Some(&folder), &root.path().join("out-refused"), &[]);
        let message = String::from_utf8_lossy(&output.stderr).into_owned();
        assert_eq!(output.status.code(), Some(2), "{}: {message}", file.display());
        for part in *expected {
            assert!(
                message.contains(part),
                "{}: {part:?} not in {message}",
                file.display()
            );
        }
        assert!(!contains_marker(&output.stderr) && !contains_marker(&output.stdout));
        eprintln!("T-SVD-17: {} refused: {}", file.display(), message.trim_end());
    }
    backups.len() + refused.len()
}

/// A SQL literal for a cell of `column`, as [`backup_cell`] stores it.
fn sql_literal(column: &mssql_bak::fixture::HeapColumn, cell: Option<&[u8]>) -> String {
    let Some(bytes) = cell else {
        return "NULL".to_owned();
    };
    match column.xtype {
        52 => i16::from_le_bytes(bytes.try_into().unwrap()).to_string(),
        56 => i32::from_le_bytes(bytes.try_into().unwrap()).to_string(),
        // The shortest text that reads back to the same double, as a float literal.
        62 => format!("{:e}", f64::from_le_bytes(bytes.try_into().unwrap())),
        // The stored bytes exactly, whatever their code page: a binary literal converted to varchar.
        167 => {
            let hex: String = bytes.iter().map(|b| format!("{b:02X}")).collect();
            format!("CONVERT(varchar({}), 0x{hex})", column.length)
        }
        other => panic!("no SQL type for type id {other}"),
    }
}

/// The SQL script that creates [`synthetic_tables`] in the current database: heaps, filled in CSV row order.
fn synthetic_sql(export: &Path) -> String {
    let mut sql = String::from(
        "-- The synthetic game database of T-SVD-17: made-up rows only. Written by the cs-convert test\n\
         -- write_bak_fixture_sources; tools/bak-fixtures runs it.\nSET NOCOUNT ON;\n\
         -- Text cells keep their trailing spaces, as the CSV export does.\nSET ANSI_PADDING ON;\nGO\n",
    );
    for (_, name, columns, rows) in synthetic_tables(export) {
        let definitions: Vec<String> = columns
            .iter()
            .map(|c| {
                let ty = match c.xtype {
                    52 => "smallint".to_owned(),
                    56 => "int".to_owned(),
                    62 => "float".to_owned(),
                    167 => format!("varchar({})", c.length),
                    other => panic!("no SQL type for type id {other}"),
                };
                format!("[{}] {ty} NULL", c.name)
            })
            .collect();
        sql.push_str(&format!(
            "CREATE TABLE [dbo].[{name}] ({});\nGO\n",
            definitions.join(", ")
        ));
        sql.push_str("BEGIN TRANSACTION;\n");
        for row in &rows {
            let values: Vec<String> = columns
                .iter()
                .zip(row)
                .map(|(c, cell)| sql_literal(c, cell.as_deref()))
                .collect();
            sql.push_str(&format!(
                "INSERT INTO [dbo].[{name}] VALUES ({});\n",
                values.join(", ")
            ));
        }
        sql.push_str("COMMIT TRANSACTION;\nGO\n");
    }
    sql
}

/// The sources `tools/bak-fixtures` turns into T-SVD-17's backups, written under `CS_BAK_FIXTURE_SOURCES`:
/// `export/`, the CSV export of the synthetic game database (the reference T-SVD-17 converts), and `create.sql`,
/// the script that creates the same tables with the same rows.
#[test]
#[ignore = "writes the sources of tools/bak-fixtures (CS_BAK_FIXTURE_SOURCES)"]
fn write_bak_fixture_sources() {
    let Some(out) = env::var_os("CS_BAK_FIXTURE_SOURCES") else {
        eprintln!("CS_BAK_FIXTURE_SOURCES is not set; nothing written");
        return;
    };
    let out = PathBuf::from(out);
    let export_dir = out.join("export");
    let _ = fs::remove_dir_all(&export_dir);
    export(&export_dir, true, false, false, false, C5_EXPORT);
    write(&out.join("create.sql"), synthetic_sql(&export_dir));
}

/// The fixture maker's script holds the same tables and rows as the synthetic backups: one CREATE TABLE per table
/// and one INSERT per row, text as its stored bytes.
#[test]
fn the_fixture_script_holds_the_synthetic_rows() {
    let root = fixture();
    let csv = root.path().join("export");
    export(&csv, true, false, false, false, C5_EXPORT);
    let sql = synthetic_sql(&csv);
    let tables = synthetic_tables(&csv);
    assert_eq!(sql.matches("CREATE TABLE").count(), tables.len());
    assert_eq!(
        sql.matches("INSERT INTO").count(),
        tables.iter().map(|t| t.3.len()).sum::<usize>()
    );
    // Made-up rows only: the personal tables hold the marker, as its stored bytes.
    let hex: String = MARKER.bytes().map(|b| format!("{b:02X}")).collect();
    assert!(sql.contains(&format!("CONVERT(varchar(64), 0x{hex})")));
    assert!(sql.contains("CREATE TABLE [dbo].[K_MONSTER] ("));
    // Reals as float literals that read back to the same double.
    assert!(sql.contains("INSERT INTO [dbo].[COEFFICIENT] VALUES (101, 1e-1, 2e-1,"));
    // Trailing spaces of a varchar cell are kept.
    assert!(sql.starts_with("-- ") && sql.contains("SET ANSI_PADDING ON;"));
}

/// T-CONV-09 (CONV-057): a recipe saved by the studio model and built by `cs-convert build` writes byte for byte what
/// `convert` writes with the same client, server and options, the report included.
#[test]
fn t_conv_09_a_studio_recipe_builds_what_convert_writes() {
    use cs_convert::studio::{Layer, OptionValue, Output as RecipeOutput, SourceKind, Studio, Workspace};

    let root = fixture();
    let client_root = root.path().join("client");
    let server = root.path().join("server");
    client(&client_root);
    export(&server, false, false, false, false, C5_EXPORT);
    let converted = root.path().join("converted");
    check(
        convert(
            &client_root,
            Some(&server),
            &converted,
            &["--npc-hostility", "literal", "--ko-neutral-town"],
        ),
        0,
    );

    let mut studio = Studio::open(Workspace::open(&root.path().join("workspace")).unwrap());
    let client_id = studio.add_source(SourceKind::Client, &client_root).unwrap();
    let server_id = studio.add_source(SourceKind::Server, &server).unwrap();
    studio.choose_client(&client_id).unwrap();
    studio.choose(Layer::Server, &server_id).unwrap();
    let built = root.path().join("built");
    let recipe = studio.workspace().recipes_dir().join("realm.toml");
    studio
        .save_recipe(
            &recipe,
            RecipeOutput {
                dir: built.clone(),
                ..RecipeOutput::default()
            },
            vec![
                ("npc-hostility".into(), OptionValue::Text("literal".into())),
                ("ko-neutral-town".into(), OptionValue::Flag(true)),
            ],
        )
        .unwrap();
    let output = Command::new(CONVERT).arg("build").arg(&recipe).output().unwrap();
    check(output, 0);

    let (expected, actual) = (output_files(&converted), output_files(&built));
    assert!(expected.contains_key(Path::new("report.json")));
    assert!(
        expected
            .keys()
            .filter(|name| name.starts_with("ko1534.base"))
            .count()
            > 10
    );
    assert_eq!(
        actual.keys().collect::<Vec<_>>(),
        expected.keys().collect::<Vec<_>>()
    );
    for (name, bytes) in &actual {
        assert!(*bytes == expected[name], "{}", name.display());
    }

    // A recipe naming a source it does not list is refused before anything is written.
    let bad = root.path().join("bad.toml");
    fs::write(
        &bad,
        fs::read_to_string(&recipe)
            .unwrap()
            .replace(&format!("hud = \"{client_id}\""), "hud = \"elsewhere\""),
    )
    .unwrap();
    let output = Command::new(CONVERT).arg("build").arg(&bad).output().unwrap();
    let stderr = String::from_utf8_lossy(&output.stderr).into_owned();
    assert!(stderr.contains("no source has the id \"elsewhere\""), "{stderr}");
    check(output, 2);

    // With `--pack`, the build also packs: the store holds what the engine's packing library makes of `convert`'s
    // package folder with the same realm, channel, release number and time. The `cs-pack` program is a command line
    // over that library with the same defaults (ENG-164, and the engine's own test of those defaults), so this is the
    // store `cs-pack build` and `cs-pack release` write.
    let packed = root.path().join("packed");
    let pack_recipe = studio.workspace().recipes_dir().join("packed.toml");
    let package = concat!("ko1534.base@", env!("CARGO_PKG_VERSION"));
    studio
        .save_recipe(
            &pack_recipe,
            RecipeOutput {
                dir: packed.clone(),
                realm: Some("my-realm".into()),
                channel: Some("live".into()),
                package: Some(package.into()),
            },
            vec![
                ("npc-hostility".into(), OptionValue::Text("literal".into())),
                ("ko-neutral-town".into(), OptionValue::Flag(true)),
            ],
        )
        .unwrap();
    let created = "2026-01-02T03:04:05Z";
    let output = Command::new(CONVERT)
        .args(["build", "--pack", "--number", "3", "--created", created])
        .arg(&pack_recipe)
        .env_remove("SOURCE_DATE_EPOCH")
        .output()
        .unwrap();
    check(output, 0);
    let reference = root.path().join("reference-store");
    let built = cs_pack::build_package(&cs_pack::BuildOptions::new(
        converted.join("ko1534.base"),
        &reference,
    ))
    .unwrap();
    assert_eq!(built.package.to_string(), package);
    cs_pack::compose_release(&cs_pack::ReleaseOptions::new(
        &reference,
        "my-realm".parse().unwrap(),
        "live".parse().unwrap(),
        3.try_into().unwrap(),
        cs_pack::time::OffsetDateTime::parse(
            created,
            &cs_pack::time::format_description::well_known::Rfc3339,
        )
        .unwrap(),
        vec![built.package],
    ))
    .unwrap();
    let mut actual = output_files(&packed);
    let store: BTreeMap<PathBuf, Vec<u8>> = output_files(&packed.join("store"));
    actual.retain(|name, _| !name.starts_with("store"));
    assert_eq!(
        actual.keys().collect::<Vec<_>>(),
        expected.keys().collect::<Vec<_>>()
    );
    for (name, bytes) in &actual {
        assert!(*bytes == expected[name], "{}", name.display());
    }
    let reference = output_files(&reference);
    assert!(reference.contains_key(Path::new("channels/live.release")));
    assert_eq!(
        store.keys().collect::<Vec<_>>(),
        reference.keys().collect::<Vec<_>>()
    );
    for (name, bytes) in &store {
        assert!(*bytes == reference[name], "store/{}", name.display());
    }

    // `--pack` without a realm in the recipe is refused before anything is written.
    let no_realm = root.path().join("no-realm.toml");
    fs::write(
        &no_realm,
        fs::read_to_string(&pack_recipe)
            .unwrap()
            .replace("realm = \"my-realm\"\n", "")
            .replace(
                &packed.display().to_string(),
                &root.path().join("unwritten").display().to_string(),
            ),
    )
    .unwrap();
    let output = Command::new(CONVERT)
        .args(["build", "--pack", "--created", created])
        .arg(&no_realm)
        .output()
        .unwrap();
    let stderr = String::from_utf8_lossy(&output.stderr).into_owned();
    assert!(stderr.contains("--pack needs [output] realm"), "{stderr}");
    check(output, 2);
    assert!(!root.path().join("unwritten").exists());

    // After failed files `--pack` writes the package folder and report as `convert` does but packs nothing, says so
    // and exits 1 (Q-1815). A damaged minimap picture is a failed file.
    fs::write(client_root.join("fixture/minimap.dxt"), b"DXT").unwrap();
    let failed = root.path().join("failed");
    let failed_recipe = root.path().join("failed.toml");
    fs::write(
        &failed_recipe,
        fs::read_to_string(&pack_recipe)
            .unwrap()
            .replace(&packed.display().to_string(), &failed.display().to_string()),
    )
    .unwrap();
    let output = Command::new(CONVERT)
        .args(["build", "--pack", "--created", created])
        .arg(&failed_recipe)
        .output()
        .unwrap();
    let stderr = String::from_utf8_lossy(&output.stderr).into_owned();
    assert!(
        stderr.contains("not packed: some files failed to convert"),
        "{stderr}"
    );
    check(output, 1);
    assert!(failed.join("ko1534.base").is_dir() && failed.join("report.json").is_file());
    assert!(!failed.join("store").exists());
}

/// CONV-080 (Q-2166): `import` writes into `convert/` exactly what `convert` writes, and into `store/` what the
/// engine's packing library (`cs-pack build`, then `cs-pack release --number 1`) makes of that package with the same
/// realm, channel and release time. A `convert` option may come anywhere on the command line. Without `--created`,
/// the release time comes from the sources, so a second run on unchanged input writes the same store.
#[test]
fn conv_080_import_is_convert_then_pack() {
    let root = fixture();
    let client_root = root.path().join("client");
    let csv = root.path().join("server-csv");
    client(&client_root);
    export(&csv, true, false, false, false, C5_EXPORT);
    let separate = root.path().join("separate");
    check(
        convert(&client_root, Some(&csv), &separate, &["--ko-neutral-town"]),
        0,
    );

    let imported = root.path().join("imported");
    let created = "2026-01-02T03:04:05Z";
    let output = Command::new(CONVERT)
        .args(["import", "--client"])
        .arg(&client_root)
        .arg("--ko-neutral-town")
        .arg("--server")
        .arg(&csv)
        .args(["--created", created, "--out"])
        .arg(&imported)
        .env_remove("SOURCE_DATE_EPOCH")
        .output()
        .unwrap();
    check(output, 0);
    let mut expected = output_files(&separate);
    let mut actual = output_files(&imported.join("convert"));
    for files in [&mut expected, &mut actual] {
        files.remove(Path::new("report.json"));
    }
    assert_eq!(
        actual.keys().collect::<Vec<_>>(),
        expected.keys().collect::<Vec<_>>()
    );
    for (name, bytes) in &actual {
        assert!(*bytes == expected[name], "{}", name.display());
    }

    let reference = root.path().join("reference-store");
    let built = cs_pack::build_package(&cs_pack::BuildOptions::new(
        separate.join("ko1534.base"),
        &reference,
    ))
    .unwrap();
    cs_pack::compose_release(&cs_pack::ReleaseOptions::new(
        &reference,
        "ko1534".parse().unwrap(),
        "live".parse().unwrap(),
        1.try_into().unwrap(),
        cs_pack::time::OffsetDateTime::parse(
            created,
            &cs_pack::time::format_description::well_known::Rfc3339,
        )
        .unwrap(),
        vec![built.package],
    ))
    .unwrap();
    let store = output_files(&imported.join("store"));
    let reference = output_files(&reference);
    assert!(reference.contains_key(Path::new("channels/live.release")));
    assert_eq!(
        store.keys().collect::<Vec<_>>(),
        reference.keys().collect::<Vec<_>>()
    );
    for (name, bytes) in &store {
        assert!(*bytes == reference[name], "store/{}", name.display());
    }
    let log = fs::read_to_string(imported.join("import.log")).unwrap();
    assert!(
        log.contains("created 2026-01-02T03:04:05Z") && log.lines().last() == Some("exit 0"),
        "{log}"
    );

    // CONV-081: the inventory lists both sources, every file with one status, the converted files `converted`.
    let inventory: Value =
        serde_json::from_slice(&fs::read(imported.join("inventory.json")).unwrap()).unwrap();
    assert_eq!(inventory["format"], 1);
    let ids: Vec<_> = inventory["sources"]
        .as_array()
        .unwrap()
        .iter()
        .map(|source| {
            (
                source["id"].as_str().unwrap(),
                source["role"].as_str().unwrap(),
                source["form"].as_str(),
            )
        })
        .collect();
    assert_eq!(
        ids,
        [("client-1", "client", None), ("server-1", "server", Some("csv"))]
    );
    let files = inventory["files"].as_array().unwrap();
    let statuses: BTreeSet<_> = files
        .iter()
        .map(|file| file["status"].as_str().unwrap())
        .collect();
    assert!(
        statuses.is_subset(&BTreeSet::from(["converted", "unused"])),
        "{statuses:?}"
    );
    for source in ["client-1", "server-1"] {
        assert!(
            files
                .iter()
                .any(|file| file["source"] == source && file["status"] == "converted"),
            "{source}"
        );
    }
    let order: Vec<_> = files
        .iter()
        .map(|file| (file["source"].as_str().unwrap(), file["path"].as_str().unwrap()))
        .collect();
    assert!(order.is_sorted(), "{order:?}");

    // CONV-082: one static page with every section, no script and nothing loaded from elsewhere.
    let html = fs::read_to_string(imported.join("report.html")).unwrap();
    assert!(html.starts_with("<!DOCTYPE html>"), "{html}");
    for section in [
        "What we found",
        "What will work",
        "What won't work, and why",
        "What you can do",
        "Coverage by area",
        "Support",
    ] {
        assert!(html.contains(&format!("<h2>{section}</h2>")), "{section}");
    }
    for loaded in ["<script", "src=", "href=", "<link", "url(", "@import"] {
        assert!(!html.contains(loaded), "{loaded}");
    }
    assert!(html.contains("support@crescentsiege.com"));
    assert!(html.contains("client-1 (client)") && html.contains("server-1 (server)"));

    // Without --created: two runs on unchanged input write the same store.
    let stores: Vec<_> = ["first", "second"]
        .into_iter()
        .map(|name| {
            let out = root.path().join(name);
            let output = Command::new(CONVERT)
                .args(["import", "--client"])
                .arg(&client_root)
                .arg("--server")
                .arg(&csv)
                .arg("--out")
                .arg(&out)
                .env_remove("SOURCE_DATE_EPOCH")
                .output()
                .unwrap();
            check(output, 0);
            (
                output_files(&out.join("store")),
                fs::read(out.join("inventory.json")).unwrap(),
                fs::read(out.join("report.html")).unwrap(),
            )
        })
        .collect();
    assert!(stores[0] == stores[1]);

    // A second client is inventoried, not converted; a file of no kind read in it is unused, as the release does not
    // need it (Q-2180), so the run exits 0.
    let second = root.path().join("client-two");
    client(&second);
    write(&second.join("notes.xyz"), b"not a client format");
    let out = root.path().join("two-clients");
    let output = Command::new(CONVERT)
        .args(["import", "--client"])
        .arg(&client_root)
        .arg("--client")
        .arg(&second)
        .args(["--created", created, "--out"])
        .arg(&out)
        .output()
        .unwrap();
    check(output, 0);
    let inventory: Value = serde_json::from_slice(&fs::read(out.join("inventory.json")).unwrap()).unwrap();
    let two: Vec<_> = inventory["files"]
        .as_array()
        .unwrap()
        .iter()
        .filter(|file| file["source"] == "client-2")
        .map(|file| (file["path"].as_str().unwrap(), file["status"].as_str().unwrap()))
        .collect();
    assert!(two.contains(&("notes.xyz", "unused")), "{two:?}");
    assert!(two.iter().all(|(_, status)| *status == "unused"), "{two:?}");

    // A file the conversion names as unknown (SVD-105: not a file of the export) stays unknown, so the run exits 1,
    // and the report names it under its reason, with the one thing to do about it.
    write(&csv.join("stray.bin"), b"not a file of the export");
    let out = root.path().join("server-unknown");
    let output = Command::new(CONVERT)
        .args(["import", "--client"])
        .arg(&client_root)
        .arg("--server")
        .arg(&csv)
        .args(["--created", created, "--out"])
        .arg(&out)
        .output()
        .unwrap();
    check(output, 1);
    let html = fs::read_to_string(out.join("report.html")).unwrap();
    assert!(html.contains("<code>server-1/stray.bin</code>"), "{html}");
    assert!(
        html.contains("Unknown: not a file of the export (SVD-105) (1)"),
        "{html}"
    );
    assert!(html.contains("cs-convert support-zip"), "{html}");

    // Refused as convert refuses: no client.
    let output = Command::new(CONVERT)
        .args(["import", "--out"])
        .arg(root.path().join("refused"))
        .output()
        .unwrap();
    check(output, 2);
}

/// The entries of a ZIP the support ZIP's writer made (no ZIP64, deflated or stored), by name, each checked against
/// its CRC.
fn zip_entries(bytes: &[u8]) -> BTreeMap<String, Vec<u8>> {
    let u16_at = |at: usize| u16::from_le_bytes([bytes[at], bytes[at + 1]]) as usize;
    let u32_at = |at: usize| u32::from_le_bytes(bytes[at..at + 4].try_into().unwrap()) as usize;
    let end = bytes.len() - 22;
    assert_eq!(u32_at(end), 0x0605_4b50, "the end record");
    let (count, mut at) = (u16_at(end + 10), u32_at(end + 16));
    let mut entries = BTreeMap::new();
    for _ in 0..count {
        assert_eq!(u32_at(at), 0x0201_4b50, "a central record");
        let (method, crc, packed, size) =
            (u16_at(at + 10), u32_at(at + 16), u32_at(at + 20), u32_at(at + 24));
        let (name_len, extra, comment) = (u16_at(at + 28), u16_at(at + 30), u16_at(at + 32));
        let name = String::from_utf8(bytes[at + 46..at + 46 + name_len].to_vec()).unwrap();
        let local = u32_at(at + 42);
        assert_eq!(u32_at(local), 0x0403_4b50, "{name}: a local record");
        let data_at = local + 30 + u16_at(local + 26) + u16_at(local + 28);
        let stored = &bytes[data_at..data_at + packed];
        let data = match method {
            0 => stored.to_vec(),
            8 => {
                let mut data = Vec::new();
                std::io::Read::read_to_end(&mut flate2::read::DeflateDecoder::new(stored), &mut data)
                    .unwrap();
                data
            }
            other => panic!("{name}: method {other}"),
        };
        assert_eq!(data.len(), size, "{name}");
        assert_eq!(crc32fast::hash(&data) as usize, crc, "{name}");
        entries.insert(name, data);
        at += 46 + name_len + extra + comment;
    }
    entries
}

/// T-CONV CONV-083: the support ZIP holds the reports, the backup's schema and the unknown files, and no entry or
/// row of it holds the marker text of the personal tables, a client and a server settings file, or a log; every
/// source folder is written as its id; `support-zip` later makes the same ZIP.
#[test]
fn conv_083_the_support_zip_never_carries_personal_or_private_text() {
    let root = fixture();
    let client_root = root.path().join("client");
    let csv = root.path().join("server-csv");
    client(&client_root);
    export(&csv, true, false, false, false, C5_EXPORT);
    // Q-2180: a client file of no kind read is unused, so it is never a candidate.
    write(&client_root.join("notes.xyz"), b"not a client format");
    write(
        &client_root.join("Option.ini"),
        format!("[Login]\nPassword={MARKER}\n"),
    );
    write(&client_root.join("crash.log"), format!("{MARKER}\n"));
    // The second server source: a backup whose personal tables hold the marker, inventoried as schema only.
    let backup = root.path().join("server-bak");
    backup_folder(
        &csv,
        &backup,
        &backup_from_export(&csv, mssql_bak::fixture::ContainerOptions::default()),
    );
    // The converted server source names its unlisted files as unknown (SVD-105): the ZIP's candidates.
    let server = &csv;
    write(&server.join("stray.bin"), b"an unknown server file");
    // The scan keeps paths in lower case; the ZIP finds the file in its own case.
    write(&server.join("Mixed.XYZ"), b"another unknown file");
    write(&server.join("server.ini"), format!("[ODBC]\nPWD={MARKER}\n"));
    write(&server.join("logs").join("server.log"), format!("{MARKER}\n"));
    write(&server.join("tools").join("helper.bin"), format!("{MARKER}\n"));

    let out = root.path().join("imported");
    let output = Command::new(CONVERT)
        .args(["import", "--client"])
        .arg(&client_root)
        .arg("--server")
        .arg(server)
        .arg("--server")
        .arg(&backup)
        .args([
            "--created",
            "2026-01-02T03:04:05Z",
            "--support-zip",
            "yes",
            "--out",
        ])
        .arg(&out)
        .output()
        .unwrap();
    assert!(!contains_marker(&output.stdout) && !contains_marker(&output.stderr));
    check(output, 1);
    let zips: Vec<PathBuf> = fs::read_dir(&out)
        .unwrap()
        .map(|entry| entry.unwrap().path())
        .filter(|path| {
            let name = path.file_name().unwrap().to_string_lossy();
            name.starts_with("crescentsiege-support-") && name.ends_with(".zip")
        })
        .collect();
    assert_eq!(zips.len(), 1, "{zips:?}");
    let bytes = fs::read(&zips[0]).unwrap();
    assert!(!contains_marker(&bytes));
    let entries = zip_entries(&bytes);
    let root_text = root.path().to_string_lossy().into_owned();
    for (name, data) in &entries {
        assert!(
            !contains_marker(name.as_bytes()) && !contains_marker(data),
            "{name}"
        );
        assert!(
            !String::from_utf8_lossy(data).contains(&root_text),
            "{name} names a source folder"
        );
    }
    for name in [
        "README.txt",
        "inventory.json",
        "report.html",
        "versions.json",
        "import.log",
        "schema/server-2/game.bak.json",
        "files-over-cap.json",
        "files/server-1/stray.bin",
        "files/server-1/mixed.xyz",
    ] {
        assert!(entries.contains_key(name), "{name}: {:?}", entries.keys());
    }
    assert!(
        entries
            .keys()
            .all(|name| !name.starts_with("files/") || !name.contains(".ini") && !name.contains(".log")),
        "{:?}",
        entries.keys()
    );
    // The personal tables are in the schema as names, columns and counts.
    let schema: Value = serde_json::from_slice(&entries["schema/server-2/game.bak.json"]).unwrap();
    let personal = schema["tables"]
        .as_array()
        .unwrap()
        .iter()
        .find(|table| table["name"] == "TB_USER")
        .unwrap();
    assert_eq!(personal["status"], "personal");
    // Q-2183: a table the conversion never reads is unused with its why; so is a game table of a backup it didn't
    // take (this one is the second server source).
    let table = |name: &str| {
        schema["tables"]
            .as_array()
            .unwrap()
            .iter()
            .find(|table| table["name"] == name)
            .unwrap()
            .clone()
    };
    assert_eq!(table("SERVER_NOTES")["status"], "unused");
    assert!(
        table("SERVER_NOTES")["why"]
            .as_str()
            .unwrap()
            .contains("not a table the converter reads")
    );
    assert_eq!(table("K_MONSTER")["status"], "unused");
    assert!(personal.get("why").is_none());
    assert_eq!(entries["files/server-1/mixed.xyz"], b"another unknown file");
    assert!(!entries.contains_key("files/client-1/notes.xyz"));
    let inventory: Value = serde_json::from_slice(&entries["inventory.json"]).unwrap();
    // Every private file that would have been a candidate is listed with its size and hash instead.
    let left: Value = serde_json::from_slice(&entries["files-over-cap.json"]).unwrap();
    let left: Vec<(&str, &str)> = left
        .as_array()
        .unwrap()
        .iter()
        .map(|file| (file["path"].as_str().unwrap(), file["why"].as_str().unwrap()))
        .collect();
    for path in [
        "client-1/Option.ini",
        "client-1/crash.log",
        "server-1/server.ini",
        "server-1/logs/server.log",
        "server-1/tools/helper.bin",
    ] {
        let (source, file) = path.split_once('/').unwrap();
        let status = inventory["files"]
            .as_array()
            .unwrap()
            .iter()
            .find(|entry| entry["source"] == source && entry["path"] == file)
            .map(|entry| entry["status"].as_str().unwrap());
        // A candidate (unknown, damaged or failed) is listed; anything else was never a candidate.
        let candidate = matches!(status, Some("unknown" | "damaged" | "failed"));
        assert_eq!(
            left.iter().any(|(listed, _)| *listed == path),
            candidate,
            "{path} ({status:?}): {left:?}"
        );
    }
    assert_eq!(inventory["sources"][0]["path"], "client-1");
    // The report on disk names the ZIP.
    let html = fs::read_to_string(out.join("report.html")).unwrap();
    assert!(
        html.contains(&*zips[0].file_name().unwrap().to_string_lossy()),
        "{html}"
    );

    // `support-zip` makes the same ZIP from the folder later.
    fs::remove_file(&zips[0]).unwrap();
    let output = Command::new(CONVERT)
        .arg("support-zip")
        .arg(&out)
        .arg("--yes")
        .output()
        .unwrap();
    check(output, 0);
    assert_eq!(fs::read(&zips[0]).unwrap(), bytes);
}

/// CONV-080: `import-state.json` records each finished stage; a rerun on unchanged input keeps every stage and writes
/// the same output, a changed source redoes everything from the conversion, and a changed release option redoes
/// only the release.
#[test]
fn conv_080_a_rerun_redoes_from_the_first_changed_stage() {
    let root = fixture();
    let client_root = root.path().join("client");
    let csv = root.path().join("server-csv");
    client(&client_root);
    export(&csv, true, false, false, false, C5_EXPORT);
    let out = root.path().join("imported");
    let import = |realm: &str| {
        let output = Command::new(CONVERT)
            .args(["import", "--client"])
            .arg(&client_root)
            .arg("--server")
            .arg(&csv)
            .args(["--created", "2026-01-02T03:04:05Z", "--realm", realm, "--out"])
            .arg(&out)
            .output()
            .unwrap();
        check(output, 0);
        let log = fs::read_to_string(out.join("import.log")).unwrap();
        let kept: Vec<&str> = ["convert", "inventory", "pack"]
            .into_iter()
            .filter(|stage| log.contains(&format!("{stage}: unchanged since the last run")))
            .collect();
        (
            kept,
            output_files(&out.join("convert")),
            output_files(&out.join("store")),
        )
    };
    let first = import("ko1534");
    assert!(first.0.is_empty(), "{:?}", first.0);
    let state: Value = serde_json::from_slice(&fs::read(out.join("import-state.json")).unwrap()).unwrap();
    let stages: Vec<&str> = state["stages"]
        .as_array()
        .unwrap()
        .iter()
        .map(|stage| stage["stage"].as_str().unwrap())
        .collect();
    assert_eq!(stages, ["convert", "scan", "pack"]);
    assert!(
        state["stages"][0]["inputs"][0]["files"].as_u64().unwrap() > 0,
        "{state}"
    );

    let again = import("ko1534");
    assert_eq!(again.0, ["convert", "inventory", "pack"]);
    assert!(again.1 == first.1 && again.2 == first.2);

    // A source file written again (same bytes, a new time) redoes every stage, with the same output.
    let mut pending = vec![client_root.clone()];
    let touched = loop {
        let dir = pending.pop().unwrap();
        let mut entries: Vec<PathBuf> = fs::read_dir(&dir)
            .unwrap()
            .map(|entry| entry.unwrap().path())
            .collect();
        entries.sort();
        if let Some(file) = entries.iter().find(|path| path.is_file()) {
            break file.clone();
        }
        pending.extend(entries);
    };
    let bytes = fs::read(&touched).unwrap();
    std::thread::sleep(std::time::Duration::from_millis(20));
    fs::write(&touched, &bytes).unwrap();
    let changed = import("ko1534");
    assert!(changed.0.is_empty(), "{:?}", changed.0);
    assert!(changed.1 == first.1 && changed.2 == first.2);

    // Another realm redoes only the release.
    let realm = import("other");
    assert_eq!(realm.0, ["convert", "inventory"]);
    assert!(realm.1 == first.1 && realm.2 != first.2);
}

/// A server finding as `report.json` writes it, with its code and rule (CONV-086).
fn finding(file: &str, line: usize, column: Option<&str>, severity: &str, reason: &str) -> Value {
    let mut finding = json!({
        "file": file, "line": line, "column": column, "severity": severity, "reason": reason,
        "code": if severity == "error" { "server_row_refused" } else { "server_row_adjusted" },
    });
    if let Some(rule) = cs_convert::codes::rule(reason) {
        finding["rule"] = json!(rule);
    }
    finding
}
