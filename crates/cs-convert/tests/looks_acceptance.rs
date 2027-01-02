#[allow(dead_code)]
mod character_fixture;
mod looks_support;
#[path = "common/program.rs"]
mod program;
mod skeleton_support;
mod zone_fixture;

use std::{collections::BTreeMap, env, fs, path::Path, process::Command};

use cs_formats::{
    character::descriptor,
    table::{self, NoResolver, SourceOptions},
};
use cs_profile::FolderSource;
use cs_world::looks::LooksTable;
use serde_json::{Value, json};

use character_fixture as fixture;

const CONVERT: &str = env!("CARGO_BIN_EXE_cs-convert");

fn convert(client: &Path, out: &Path) -> std::process::Output {
    Command::new(CONVERT)
        .arg("convert")
        .arg("--client")
        .arg(client)
        .arg("--out")
        .arg(out)
        .output()
        .unwrap()
}

fn asset(out: &Path, id: &str) -> Vec<u8> {
    fs::read(out.join("ko1534.base").join(id)).unwrap()
}

fn report(out: &Path) -> Value {
    serde_json::from_slice(&fs::read(out.join("report.json")).unwrap()).unwrap()
}

struct StockRow<'a> {
    id: u32,
    strings: [&'a [u8]; 16],
    ints: [i32; 18],
    bytes: [u8; 3],
}

impl<'a> StockRow<'a> {
    fn new(id: u32, strings: [&'a str; 16]) -> Self {
        Self {
            id,
            strings: strings.map(str::as_bytes),
            ints: [0; 18],
            bytes: [0, 100, 100],
        }
    }

    fn int(&mut self, column: usize, value: i32) {
        self.ints[column - 18] = value;
    }
}

fn looks_table(rows: &[StockRow<'_>]) -> Vec<u8> {
    let mut bytes = 38_i32.to_le_bytes().to_vec();
    for code in [6_u32].into_iter().chain([7; 16]).chain([5; 18]).chain([2; 3]) {
        bytes.extend(code.to_le_bytes());
    }
    bytes.extend((rows.len() as i32).to_le_bytes());
    for row in rows {
        bytes.extend(row.id.to_le_bytes());
        for path in row.strings {
            bytes.extend((path.len() as i32).to_le_bytes());
            bytes.extend(path);
        }
        bytes.extend(row.ints.into_iter().flat_map(i32::to_le_bytes));
        bytes.extend(row.bytes);
    }
    let mut key = 0x0816_u32;
    for byte in &mut bytes {
        *byte ^= (key >> 8) as u8;
        key = ((u32::from(*byte) + key) * 0x6081 + 0x1608) & 0xffff;
    }
    bytes
}

#[test]
fn map_327_itm_050_t_itm_02_t_kop_01_looks_table_and_profile() {
    let temp = tempfile::tempdir().unwrap();
    let client = temp.path().join("client");
    let out = temp.path().join("out");
    let paths = [
        "synthetic looks", // Column 2
        "DEMO\\Rig.N3Joint",
        "Demo\\Moves.N3Anim",
        "Demo\\Body.N3CPart",
        "Demo\\Lower.N3CPart",
        "Demo\\Face.N3CPart",
        "Demo\\Hands.N3CPart",
        "Demo\\Feet.N3CPart",
        "Demo\\Hair.N3CPart",
        "Demo\\Extra1.N3CPart",
        "Demo\\Extra2.N3CPart",
        "Demo\\Extra3.N3CPart",
        "Demo\\Extra4.N3CPart",
        "Demo\\Hull.N3CSkin",
        "",
        "",
    ];
    let mut whole = [""; 16];
    whole[1] = "Demo\\Unused.N3Joint";
    whole[14] = "Demo\\Complete.N3Chr";
    let mut player_paths = paths;
    let mut bad_rig = paths;
    bad_rig[1] = "DEMO\\Rig.N3Chr";
    player_paths[4] = "Demo\\Missing.N3CPart";
    player_paths[5] = "Demo\\FacePattern.N3CPart";
    player_paths[8] = "Demo\\HairPattern.N3CPart";
    player_paths[15] = "Demo\\Glow.N3FXPlug";
    let mut player = StockRow::new(5, player_paths);
    let label = [b'x'; 60]
        .into_iter()
        .chain([0xb0, 0xa1, 0xb0, 0xa1])
        .collect::<Vec<_>>();
    player.strings[0] = &label;
    for (column, value) in [
        (18, 6),
        (19, 4),
        (20, -8),
        (21, 3),
        (23, 101),
        (24, 102),
        (26, 103),
        (28, 104),
        (29, 105),
        (30, 106),
        (34, 201),
        (35, 1),
    ] {
        player.int(column, value);
    }
    player.bytes = [1, 80, 75];
    let mut player_without_hair = StockRow::new(41, player_paths);
    player_without_hair.strings[8] = b"";
    player_without_hair.strings[13] = b"";
    player_without_hair.int(33, 2);
    // MAP-327 (Q-2633): an effect column naming a character file, not an effect plug.
    let mut npc_paths = paths;
    npc_paths[15] = "Demo\\Complete.N3Chr";
    let mut npc = StockRow::new(112, npc_paths);
    npc.int(19, 1);
    npc.int(33, 2);
    npc.bytes = [1, 0, 40];
    let mut whole_character = StockRow::new(137, whole);
    whole_character.int(33, 1);
    whole_character.bytes = [0, 50, 101];
    let mut missing_character = whole;
    missing_character[14] = "Demo\\Missing.N3Chr";
    fixture::write(
        &client,
        "Data/UPC_DefaultLooks.TBL",
        looks_table(&[player_without_hair, player]),
    );
    fixture::write(
        &client,
        "DATA/NPC_Looks.tbl",
        looks_table(&[
            whole_character,
            npc,
            StockRow::new(113, bad_rig),
            StockRow::new(138, missing_character),
        ]),
    );
    fixture::write(&client, "Data/Unrelated.tbl", b"unrelated stock kind");
    let mut rig = Vec::new();
    let empty_tracks: [_; 4] = std::array::from_fn(|_| skeleton_support::empty());
    for (name, children) in [(b"root".as_slice(), 2), (b"first", 0), (b"second", 0)] {
        skeleton_support::joint(
            &mut rig,
            skeleton_support::Joint {
                name,
                children,
                ..Default::default()
            },
            &empty_tracks,
        );
    }
    fixture::write(&client, "Demo/Rig.N3Joint", rig);
    fixture::write(&client, "Demo/Moves.N3Anim", skeleton_support::empty());
    fixture::write(&client, "Demo/Body.N3CPart", fixture::part());
    for name in [
        "Lower", "Face", "Hands", "Feet", "Hair", "Extra1", "Extra2", "Extra3", "Extra4",
    ] {
        fixture::write(&client, &format!("Demo/{name}.N3CPart"), fixture::part());
    }
    fixture::write(&client, "Demo/Body.N3CSkins", fixture::skins());
    fixture::write(&client, "Demo/Hull.N3CSkin", fixture::skin(true));
    fixture::write(&client, "Demo/Complete.N3Chr", fixture::character(paths[2]));
    fixture::write(
        &client,
        "data/sound.tbl",
        zone_fixture::sound_table(&[101, 102, 103, 104, 106]),
    );
    let bundle = "fx/vanish.fxb";
    fixture::write(&client, bundle, zone_fixture::empty_bundle());
    fixture::write(&client, "data/fx.tbl", zone_fixture::effect_table(201, bundle));
    fixture::write(&client, "demo/glow.n3fxplug", zone_fixture::effect_plug(bundle));
    program::write_program(&client);

    let run = convert(&client, &out);
    assert!(run.status.success(), "{}", String::from_utf8_lossy(&run.stderr));

    let original = descriptor::parse(&asset(&out, "demo/complete.cschr")).unwrap();
    // Row 113 names a character file in its skeleton column: no descriptor (reported).
    assert!(!out.join("ko1534.base/looks/113.cschr").exists());
    for (id, player) in [(5, true), (112, false)] {
        let row = descriptor::parse(&asset(&out, &format!("looks/{id}.cschr"))).unwrap();
        assert_eq!(row.skeleton, original.skeleton);
        assert_eq!(row.timeline, original.timeline);
        assert_eq!(row.clips, original.clips);
        assert_eq!(row.collision, original.collision);
        assert_eq!(row.scale, [1.0; 3]);
        assert!(row.plugs.is_empty() && row.layers.lower.is_none() && row.layers.upper.is_none());
        let expected: BTreeMap<_, _> = [
            ("upper", "demo/body.part.glb"),
            ("lower", "demo/lower.part.glb"),
            ("face", "demo/face.part.glb"),
            ("hands", "demo/hands.part.glb"),
            ("feet", "demo/feet.part.glb"),
            ("hair", "demo/hair.part.glb"),
            ("extra1", "demo/extra1.part.glb"),
            ("extra2", "demo/extra2.part.glb"),
            ("extra3", "demo/extra3.part.glb"),
            ("extra4", "demo/extra4.part.glb"),
        ]
        .into_iter()
        .filter(|(slot, _)| !(player && matches!(*slot, "lower" | "face" | "hair")))
        .map(|(slot, asset)| (slot.to_owned(), asset.to_owned()))
        .collect();
        assert_eq!(row.parts, expected);
        assert_eq!(row.parts["upper"], original.parts["part_00"]);
    }
    let package = out.join("ko1534.base");
    assert_eq!(fs::read_dir(package.join("looks")).unwrap().count(), 3);
    let profile = looks_support::load_profile(&FolderSource::new(&package), &package);
    let compiled = table::compile_with_schema(
        profile.tables().schema("looks").unwrap(),
        "tables/looks.toml",
        &asset(&out, "tables/looks.toml"),
        &NoResolver,
        &SourceOptions::default(),
    )
    .unwrap();
    assert_eq!(compiled.rows, 4);
    assert_rows(&LooksTable::open(profile.tables(), &compiled.bytes).unwrap());

    if let Some(pack) = env::var_os("CS_C1_PACK_BIN") {
        let (profile, bytes) = looks_support::pack_looks(&pack, &package, &temp.path().join("store"), false);
        assert_eq!(bytes, compiled.bytes);
        assert_rows(&LooksTable::open(profile.tables(), &bytes).unwrap());
    } else {
        println!("SKIPPED pinned cs-pack portion of T-ITM-02 and T-KOP-01 (CS_C1_PACK_BIN unset)");
    }

    let report = report(&out);
    assert_eq!(
        report["looks"],
        json!({ "rows": 6, "generated": 3, "whole_character": 2, "emitted": 4, "skipped_no_descriptor": 2 })
    );
    assert_eq!(report["source_formats"]["tbl"]["found"], 4);
    let missing = report["missing_references"].as_array().unwrap();
    for (file, reference) in [
        ("data/upc_defaultlooks.tbl", player_paths[4]),
        ("data/npc_looks.tbl", bad_rig[1]),
    ] {
        assert!(missing.contains(&json!({
            "file": file,
            "reference": reference,
            "reason": "not_indexed",
            "code": "reference_not_indexed"
        })));
    }
    assert!(report["warnings"].as_array().unwrap().iter().any(|entry| {
        entry["reason"]
            .as_str()
            .unwrap()
            .contains("looks row 113 has no available skeleton")
    }));
    let warnings = report["warnings"].as_array().unwrap();
    assert_eq!(
        warnings
            .iter()
            .filter(|warning| warning["reason"].as_str().unwrap().contains("invalid opacity"))
            .count(),
        2
    );
    assert!(warnings.iter().any(|warning| {
        warning["reason"]
            .as_str()
            .unwrap()
            .contains("looks row 138 omitted")
    }));
    // MAP-327 (Q-2633): an effect column naming a file that isn't an effect plug is a warning, with nothing attached,
    // and no missing reference.
    assert!(warnings.iter().any(|warning| {
        warning["reason"].as_str().unwrap().starts_with(
            "MAP-327 (Q-2633): looks row 112: the effect column names a file that isn't an effect plug",
        )
    }));
    for ignored in [
        whole[1],
        player_paths[5],
        player_paths[8],
        player_paths[15],
        npc_paths[15],
    ] {
        assert!(!missing.iter().any(|entry| entry["reference"] == ignored));
    }
    assert_eq!(
        report["references"]["sound_death_b"],
        json!({"resolved": 0, "nulled": 4})
    );
}

fn assert_rows(table: &LooksTable) {
    let player = table.get(5).unwrap();
    assert_eq!((player.id, player.body), (5, 4));
    assert_eq!(player.label, format!("{}가", "x".repeat(60)));
    assert_eq!(player.character, "looks/5.cschr");
    assert_eq!(player.face_pattern, Some("demo/facepattern{nn}.part.glb"));
    assert_eq!(player.hair_pattern, Some("demo/hairpattern{nn}.part.glb"));
    assert_eq!(
        [
            player.joint_right,
            player.joint_left,
            player.joint_right_shield,
            player.joint_left_shield,
            player.joint_back,
            player.joint_flag
        ],
        [4, -1, -1, 3, -1, 6]
    );
    assert_eq!(player.plug_scale, 1); // by_height
    assert_eq!(player.opacity, 0.6);
    assert!(player.selectable && player.turns);
    assert!(!player.name_always && !player.remove_on_death && !player.walk_on);

    let other_player = table.get(41).unwrap();
    assert_eq!(other_player.body, 41);
    assert!(other_player.hair_pattern.is_none() && !other_player.selectable && !other_player.walk_on);

    let npc = table.get(112).unwrap();
    assert_eq!(
        (npc.body, npc.character, npc.opacity),
        (0, "looks/112.cschr", 0.4)
    );
    assert_eq!((npc.joint_right, npc.joint_right_shield), (1, -1));
    assert!(npc.face_pattern.is_none() && npc.hair_pattern.is_none());
    assert!(npc.name_always && npc.walk_on);
    assert!(!npc.selectable && !npc.turns && !npc.remove_on_death);

    let whole = table.get(137).unwrap();
    assert_eq!((whole.character, whole.opacity), ("demo/complete.cschr", 0.5));
    assert!(whole.remove_on_death && whole.selectable && !whole.walk_on);
    assert!(table.get(113).is_none() && table.get(138).is_none());

    assert_eq!(player.death_effect, Some(201));
    assert_eq!(
        [
            player.sound_move,
            player.sound_attack,
            player.sound_struck,
            player.sound_death_a,
            player.sound_death_b,
            player.sound_breathe
        ],
        [Some(101), Some(102), Some(103), Some(104), None, Some(106)]
    );
    assert_eq!(player.effect_plug, Some("demo/glow.csfxplug"));
    assert_eq!(other_player.effect_plug, player.effect_plug);
    for row in [player, other_player, npc, whole] {
        assert!(row.radius.is_none() && row.height.is_none());
    }
    for row in [other_player, npc, whole] {
        assert_eq!(
            [
                row.death_effect,
                row.sound_move,
                row.sound_attack,
                row.sound_struck,
                row.sound_death_a,
                row.sound_death_b,
                row.sound_breathe,
            ],
            [None; 7]
        );
    }
}

#[test]
fn map_327_id_collision_between_tables_stops_conversion() {
    let temp = tempfile::tempdir().unwrap();
    let client = temp.path().join("client");
    let out = temp.path().join("out");
    let mut whole = [""; 16];
    whole[14] = "Demo\\Complete.N3Chr";
    fixture::write(
        &client,
        "Data/UPC_DefaultLooks.tbl",
        looks_table(&[StockRow::new(91, whole)]),
    );
    fixture::write(
        &client,
        "Data/NPC_Looks.tbl",
        looks_table(&[StockRow::new(91, [""; 16])]),
    );
    program::write_program(&client);

    let run = convert(&client, &out);
    assert_eq!(run.status.code(), Some(1));
    assert!(!out.join("ko1534.base").exists());
    let report = report(&out);
    assert_eq!(report["stopped_early"], true);
    assert_eq!(
        report["errors"][0]["reason"],
        "looks ID 91 occurs in both looks tables"
    );
}
