mod character_fixture;
#[path = "common/program.rs"]
mod program;
mod skeleton_support;
use ko_eval::skinning;

use std::{fs, path::Path, process::Command};

use cs_formats::{
    character::{
        Timeline, clips,
        cloak::CloakModel,
        descriptor::{self, CharacterSet},
        part::{self, IDENTITY},
        plug::{self, JointRef},
        skeleton::{Skeleton, mat4_mul, transform_point},
        timeline,
    },
    mesh::{MeshAsset, TextureSource},
};
use ko_formats::{characters::n3cskin::Skin, coordinates};
use serde_json::{Value, json};

use character_fixture as fixture;

fn args<'a>(client: &'a Path, out: &'a Path) -> [&'a str; 6] {
    [
        "cs-convert",
        "convert",
        "--client",
        client.to_str().unwrap(),
        "--out",
        out.to_str().unwrap(),
    ]
}

fn asset(out: &Path, id: &str) -> Vec<u8> {
    fs::read(out.join("ko1534.base").join(id)).unwrap()
}

fn report(out: &Path) -> Value {
    serde_json::from_slice(&fs::read(out.join("report.json")).unwrap()).unwrap()
}

fn inspect(client: &Path, name: &str) -> Value {
    let result = Command::new(env!("CARGO_BIN_EXE_cs-convert"))
        .arg("inspect")
        .arg(client.join(name))
        .output()
        .unwrap();
    assert!(
        result.status.success(),
        "{}",
        String::from_utf8_lossy(&result.stderr)
    );
    serde_json::from_slice(&result.stdout).unwrap()
}

fn stock(rows: [f32; 16]) -> skinning::Matrix {
    coordinates::model_matrix(rows.as_chunks::<4>().0.try_into().unwrap())
}

/// An `npc_looks.tbl` (51g §2.10: key, 16 strings, 18 i32, 3 u8) whose rows name whole characters in column 16,
/// the roots of the character kind (CONV-012, Q-1567).
fn looks_table(characters: &[&str]) -> Vec<u8> {
    let mut bytes = 38_u32.to_le_bytes().to_vec();
    for code in [6_u32].into_iter().chain([7; 16]).chain([5; 18]).chain([2; 3]) {
        bytes.extend(code.to_le_bytes());
    }
    bytes.extend((characters.len() as u32).to_le_bytes());
    for (id, character) in (301_u32..).zip(characters) {
        bytes.extend(id.to_le_bytes());
        for column in 2..=17 {
            let text = if column == 16 { character } else { "" };
            bytes.extend((text.len() as u32).to_le_bytes());
            bytes.extend(text.as_bytes());
        }
        bytes.extend([0_u8; 18 * 4]);
        bytes.extend([0, 100, 100]);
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

fn close(a: [f32; 3], b: [f32; 3]) {
    for (a, b) in a.into_iter().zip(b) {
        assert!((a - b).abs() < 1e-4, "{a} differs from {b}");
    }
}

#[test]
fn character_map_063_064_065_066_068_conv_012_032_040_assembles_and_matches_stock_matrices() {
    let temp = tempfile::tempdir().unwrap();
    let client = temp.path().join("client");
    let out = temp.path().join("out");
    fixture::write(
        &client,
        "Demo/Animated.N3Chr",
        fixture::character("Demo\\Moves.N3Anim"),
    );
    fixture::write(
        &client,
        "Demo/Static.N3Chr",
        fixture::character_with_unread_tail(),
    );
    fixture::write(
        &client,
        "Demo/Empty.N3Chr",
        fixture::character("Demo\\Empty.N3Anim"),
    );
    fixture::write(&client, "Demo/Empty.N3Anim", skeleton_support::empty());
    fixture::write(
        &client,
        "Demo/Overrun.N3Chr",
        fixture::character("Demo\\Overrun.N3Anim"),
    );
    let mut rig = Vec::new();
    for (name, position, children) in [
        (&b"root"[..], [0.0; 3], 2),
        (&b"first"[..], [1.0, 0.0, 2.0], 0),
        (&b"second"[..], [2.0, 0.5, -1.0], 0),
    ] {
        skeleton_support::joint(
            &mut rig,
            skeleton_support::Joint {
                name,
                position,
                children,
                ..Default::default()
            },
            &[
                skeleton_support::track(30.0, &[position, [0.0; 3]]),
                skeleton_support::empty(),
                skeleton_support::empty(),
                skeleton_support::empty(),
            ],
        );
    }
    fixture::write(&client, "Demo/Rig.N3Joint", rig);
    let mut moves = 1i32.to_le_bytes().to_vec();
    skeleton_support::clip(
        &mut moves,
        [0.0, 1.0, 30.0, 0.0, 0.0, 0.0, 0.0, 0.0],
        0,
        [0.0; 2],
        b"pose",
    );
    fixture::write(&client, "Demo/Moves.N3Anim", moves);
    let mut overrun = 2i32.to_le_bytes().to_vec();
    for (start, end) in [(0.0, 3.0), (2.0, 1.0)] {
        skeleton_support::clip(
            &mut overrun,
            [start, end, 30.0, 0.0, 0.0, 0.0, 0.0, 0.0],
            0,
            [0.0; 2],
            b"",
        );
    }
    fixture::write(&client, "Demo/Overrun.N3Anim", overrun);
    fixture::write(&client, "Demo/Body.N3CPart", fixture::part());
    fixture::write(&client, "Demo/Body.N3CSkins", fixture::skins());
    fixture::write(&client, "Demo/Hull.N3CSkin", fixture::skin(false));
    fixture::write(
        &client,
        "Demo/Grip.N3CPlug",
        fixture::plug("Demo\\Held.N3PMesh", true),
    );
    fixture::write(&client, "Demo/Held.N3PMesh", fixture::progressive());
    fixture::write(&client, "Demo/Base.DXT", fixture::dxt());
    fixture::write(&client, "Demo/Alternate.DXT", fixture::dxt());
    fixture::write(&client, "Demo/Unreferenced.N3CPart", fixture::part());
    // CONV-012 (Q-1567): characters are rooted at the looks tables.
    fixture::write(
        &client,
        "Data/NPC_Looks.tbl",
        looks_table(&[
            "Demo\\Animated.N3Chr",
            "Demo\\Static.N3Chr",
            "Demo\\Empty.N3Chr",
            "Demo\\Overrun.N3Chr",
        ]),
    );
    program::write_program(&client);

    let run = Command::new(env!("CARGO_BIN_EXE_cs-convert"))
        .args(&args(&client, &out)[1..])
        .args([
            "--only",
            "n3chr,n3joint,n3anim,n3cpart,n3cskin,n3cskins,n3cplug,n3pmesh,texture",
        ])
        .output()
        .unwrap();
    let report = report(&out);
    assert!(
        run.status.success(),
        "{} {}",
        String::from_utf8_lossy(&run.stderr),
        report["errors"]
    );
    assert_eq!(report["errors"], json!([]));
    assert_eq!(report["kinds"]["n3chr"]["converted"], 4);
    assert_eq!(report["kinds"]["n3cpart"]["converted"], 1);
    assert_eq!(report["kinds"]["texture"]["converted"], 2);
    assert_eq!(report["kinds"]["n3cskins"]["skipped"], 1);
    assert_eq!(
        report["warnings"]
            .as_array()
            .unwrap()
            .iter()
            .filter(|warning| warning["file"] == "demo/static.n3chr")
            .count(),
        1
    );
    assert_eq!(
        report["warnings"]
            .as_array()
            .unwrap()
            .iter()
            .filter(|warning| warning["reason"].as_str().unwrap().contains("non-finite normals"))
            .count(),
        3
    );
    assert_eq!(report["missing_references"].as_array().unwrap().len(), 4);
    assert_eq!(report["kinds"]["n3chr"]["skipped"], 0);
    let empty = descriptor::parse(&asset(&out, "demo/empty.cschr")).unwrap();
    assert_eq!(empty.clips, "demo/empty.csclips");
    assert!(
        clips::parse(&asset(&out, &empty.clips))
            .unwrap()
            .clips()
            .is_empty()
    );
    assert!(!out.join("ko1534.base/demo/empty.static.csclips").exists());

    let character = descriptor::parse(&asset(&out, "demo/animated.cschr")).unwrap();
    let part = part::read(&asset(&out, "demo/body.part.glb")).unwrap();
    let collision = part::read(&asset(&out, "demo/hull.part.glb")).unwrap();
    let plug = plug::parse(&asset(&out, "demo/grip.csplug")).unwrap();
    assert_eq!(character.skeleton, "demo/rig.skel.glb");
    assert_eq!(character.timeline, "demo/rig.timeline.glb");
    assert_eq!(character.clips, "demo/moves.csclips");
    assert_eq!(character.parts.keys().collect::<Vec<_>>(), ["part_00"]);
    assert_eq!(character.plugs.keys().collect::<Vec<_>>(), ["plug_01"]);
    assert_eq!(character.collision.as_deref(), Some("demo/hull.part.glb"));
    assert_eq!(character.lod.as_ref().unwrap().lod(0, 6.0), Some(1));
    // MAP-068 (Q-1561): no `.n3anim`: an empty clip table, a rigid character (ENT-056).
    let stat = descriptor::parse(&asset(&out, "demo/static.cschr")).unwrap();
    assert_eq!(stat.clips, "demo/static.static.csclips");
    assert!(
        clips::parse(&asset(&out, &stat.clips))
            .unwrap()
            .clips()
            .is_empty()
    );

    let skeleton = Skeleton::from_slice(&asset(&out, &character.skeleton)).unwrap();
    let timeline = Timeline::from_slice(&asset(&out, &character.timeline)).unwrap();
    timeline.check_skeleton(&skeleton).unwrap();
    let table = clips::parse(&asset(&out, &character.clips)).unwrap();
    assert!(table.check_timeline(&timeline).is_empty());
    assert_eq!(table.clips()[0].name, "clip_0");
    let overrun = descriptor::parse(&asset(&out, "demo/overrun.cschr")).unwrap();
    assert_eq!(overrun.timeline, character.timeline);
    let overrun = clips::parse(&asset(&out, &overrun.clips)).unwrap();
    let ranges: Vec<_> = overrun
        .check_timeline(&timeline)
        .into_iter()
        .map(|(index, clip)| (index, clip.start, clip.end, clip.label.as_deref()))
        .collect();
    assert_eq!(ranges, [(0, 0.0, 3.0, Some("")), (1, 2.0, 1.0, Some(""))]);
    assert_eq!(
        timeline::sample_pose(&timeline, &skeleton, 3.0),
        timeline::sample_pose(&timeline, &skeleton, 1.0)
    );
    let overruns: Vec<_> = report["warnings"]
        .as_array()
        .unwrap()
        .iter()
        .filter_map(|warning| {
            let reason = warning["reason"].as_str()?;
            reason.contains("exceeds timeline length").then(|| {
                assert_eq!(warning["file"], "demo/overrun.n3chr");
                reason
            })
        })
        .collect();
    assert_eq!(
        overruns,
        [
            "clip clip_0 range 0 to 3 exceeds timeline length 1. Sampling holds the last key",
            "clip clip_1 range 2 to 1 exceeds timeline length 1. Sampling holds the last key",
        ]
    );
    let set = CharacterSet::new(&character, &skeleton)
        .with_part("part_00", &part)
        .with_part("collision", &collision)
        .with_plug("plug_01", &plug)
        .check();
    assert!(set.is_ok(), "{:?}", set.issues);
    assert_eq!(set.lower, Some(1..=1));
    assert_eq!(set.upper, Some(2..=2));
    assert_eq!(set.plug_joints["plug_01"], 2);

    assert!(part.static_normals && collision.static_normals);
    assert_eq!(
        part.lods.each_ref().map(|lod| lod.is_some()),
        [true, false, false, true]
    );
    assert_eq!(
        collision.lods.each_ref().map(|lod| lod.is_some()),
        [true, false, false, false]
    );
    let part_material = &part.materials[0];
    assert_eq!(
        part_material.texture,
        TextureSource::Single("demo/alternate.ktx2".into())
    );
    assert_eq!(
        part_material.texture2.as_ref().unwrap().texture,
        "demo/alternate.ktx2"
    );
    assert_eq!(part_material.emissive, [0.0, 0.0, 0.0, 0.8]);
    let prim = &part.lods[0].as_ref().unwrap()[0];
    assert_eq!(prim.indices.to_u32(), [0, 2, 1, 2, 3, 1]);
    assert_eq!(prim.positions.len(), 4);
    assert_eq!(prim.normals.as_ref().unwrap()[0], [0.0, 0.0, 1.0]);
    assert_eq!(prim.normal_scales.as_ref().unwrap(), &[2.0, 0.0, 1.0, 2.0]);
    assert_eq!(prim.uv0.as_ref().unwrap()[3], [1.5, 0.5]);
    assert_eq!(prim.joints[0][0], [1, 2, 1, 2]);
    assert_eq!(prim.weights[0][0], [0.28, 0.25, 0.0, 0.07]);
    assert_eq!(prim.joints[1][0], [0; 4]);
    assert_eq!(prim.weights[1][0], [0.2, 0.0, 0.0, 0.0]);
    assert_eq!(prim.positions[0], [-4.0, 5.0, 6.0]);
    assert_eq!(prim.positions[1], [-1.0, 3.0, 7.0]);
    assert_eq!(
        collision.lods[0].as_ref().unwrap()[0].uv0.as_ref().unwrap(),
        &[[0.0; 2]; 3]
    );

    let raw = Skin::from_slice(&fixture::skin(true)).unwrap();
    let inverse_binds: Vec<_> = skeleton.joints().iter().map(|j| stock(j.inverse_bind)).collect();
    for offset in [0.0, 0.5, 2.0] {
        let mut pose = skeleton.rest_pose();
        pose[0].translation = [2.0, offset, -0.75];
        pose[1].rotation = [0.0, 0.0, 1.0, 0.0];
        pose[2].translation[2] += offset;
        let current = skeleton.pose_matrices(&pose);
        let current_stock: Vec<_> = current.iter().copied().map(stock).collect();
        let skin_matrices = skeleton.skin_matrices(&current);
        for (index, raw_index) in [0usize, 1, 2, 0].into_iter().enumerate() {
            let vertex = &raw.vertices[raw_index];
            let expected = skinning::skin_position(
                vertex.position,
                vertex.bind_position,
                vertex.influences.iter().map(|i| (i.joint, i.weight)),
                &inverse_binds,
                &current_stock,
            )
            .unwrap();
            let mut weighted = [0.0; 3];
            for (joint, weight) in prim.influences(index) {
                let p = transform_point(&skin_matrices[usize::from(joint)], prim.positions[index]);
                for (component, value) in weighted.iter_mut().zip(p) {
                    *component += value * weight;
                }
            }
            let actual = if prim.weight_sum(index) == 0.0 {
                prim.positions[index]
            } else {
                weighted
            };
            close(actual, coordinates::model_point(expected));
        }

        let mut placement = IDENTITY;
        placement[12..15].copy_from_slice(&[2.0, -1.0, 3.0]);
        let local = skinning::plug_matrix(fixture::OFFSET, &fixture::ORIENTATION, fixture::SCALE);
        let world = skinning::plug_world_matrix(&local, &current_stock[2], &stock(placement));
        let cs_world = mat4_mul(&placement, &mat4_mul(&current[2], &plug.matrix()));
        for point in [[0.0; 3], [0.0, 1.25, 0.0], [3.0, 4.0, 5.0]] {
            close(
                transform_point(&cs_world, coordinates::model_point(point)),
                coordinates::model_point(skinning::transform_point(point, &world)),
            );
        }
    }

    assert_eq!(plug.joint, JointRef::Index(2));
    assert_eq!(plug.mesh.as_deref(), Some("demo/held.glb"));
    let trail = plug.trail.unwrap();
    assert_eq!(
        (trail.steps, trail.point_a, trail.point_b, trail.colour),
        (3, 1.25, 0.25, [0x12, 0x34, 0x56, 0xAB])
    );
    assert_eq!(plug.effect_mesh.as_deref(), Some("demo/grip.effect.glb"));
    MeshAsset::from_slice(&asset(&out, "demo/grip.effect.glb")).unwrap();

    assert_eq!(
        inspect(&client, "Demo/Animated.N3Chr")["skeleton"],
        "Demo\\Rig.N3Joint"
    );
    assert_eq!(inspect(&client, "Demo/Static.N3Chr")["unread_tail_bytes"], 8);
    assert_eq!(inspect(&client, "Demo/Body.N3CPart")["flags"], 1);
    assert_eq!(
        inspect(&client, "Demo/Body.N3CSkins")["lods"][0]["vertices"][0]["bind_position"],
        json!([4.0, 5.0, 6.0])
    );
    assert_eq!(inspect(&client, "Demo/Hull.N3CSkin")["uv_count"], 0);
    assert_eq!(
        inspect(&client, "Demo/Grip.N3CPlug")["effect_mesh"]["indices"],
        json!([0, 1, 2])
    );
}

#[test]
fn plug_map_067_round_trips_simple_and_cloth_cloaks() {
    #[allow(clippy::approx_constant, reason = "51b §9 specifies the rounded decimal")]
    const RUN_ANGLE_SCALE: f32 = -1.0472;

    let temp = tempfile::tempdir().unwrap();
    let client = temp.path().join("client");
    let out = temp.path().join("out");
    let sources = [
        ("Demo/Cape.N3CPlug", "demo/cape.csplug", false),
        ("ItEm/ClOaK_142.N3CPlug", "item/cloak_142.csplug", true),
    ];
    for (source, _, _) in sources {
        fixture::write(&client, source, fixture::plug("Demo\\Grid.N3Mesh", false));
    }
    fixture::write(&client, "Demo/Grid.N3Mesh", fixture::grid());
    program::write_program(&client);
    let run = Command::new(env!("CARGO_BIN_EXE_cs-convert"))
        .args(&args(&client, &out)[1..])
        .arg("--all")
        .output()
        .unwrap();
    assert!(run.status.success(), "{}", String::from_utf8_lossy(&run.stderr));
    for (_, id, uses_cloth) in sources {
        let bytes = asset(&out, id);
        let info = plug::validate(&bytes).unwrap();
        assert_eq!(info.format_version, 3);
        assert!(info.cloak);

        let plug = plug::parse(&bytes).unwrap();
        assert_eq!(plug::parse(plug.to_toml().as_bytes()).unwrap(), plug);
        assert!(plug.mesh.is_none());
        let cloak = plug.cloak.unwrap();
        assert_eq!(cloak.grid, "demo/grid.glb");
        assert_eq!(
            (cloak.columns, cloak.rows, cloak.fixed_rows, cloak.anchor_row),
            (5, 9, 2, 2)
        );
        assert_eq!(cloak.lod_grids[0], cloak.lod_grids[1]);
        assert_eq!(cloak.lod_grids[2].as_ref().unwrap().rows, [0, 1, 2, 5, 8]);
        assert_eq!(cloak.lod_grids[2].as_ref().unwrap().columns, [0, 2, 4]);
        assert!(cloak.lod_grids[3].is_none());
        // MAP-067 (Q-2625): two cells below the two fixed rows, on the upper back.
        assert_eq!(cloak.emblem_cells, [[1, 4], [2, 4], [1, 5], [2, 5]]);
        // MAP-067 (Q-1057): CHR-043's lights, the stock world directions after MAP-010's Z mirror, white.
        let lights = cloak.render.lights.unwrap();
        assert_eq!(lights[0].direction, [0.0, 0.0, 1.0]);
        // The spec states the rounded value, not 1/sqrt(2).
        #[allow(clippy::approx_constant)]
        let down_back = [0.0, -0.7071, -0.7071];
        assert_eq!(lights[1].direction, down_back);
        assert!(lights.iter().all(|light| light.colour == [1.0; 4]));
        MeshAsset::from_slice(&asset(&out, &cloak.grid)).unwrap();

        let simple = cloak.simple;
        assert_eq!((simple.mass, simple.damping, simple.spring_k), (0.5, 0.97, 0.4));
        assert_eq!((simple.angle_base, simple.angle_step), (0.7, 0.03));
        let states = simple.states;
        assert_eq!(states.stand, states.back);
        assert_eq!(states.stand.gravity, [0.0, -0.0015, 0.0]);
        assert_eq!(states.stand.gravity, states.walk.gravity);
        assert_eq!(states.run.gravity, [0.0, -0.0005, 0.0]);
        assert_eq!(states.back.force, 0.0);
        assert_eq!((states.walk.force, states.walk.angle_scale), (0.0003, -0.31416));
        assert_eq!(
            (states.run.force, states.run.angle_scale),
            (0.001, RUN_ANGLE_SCALE)
        );
        match (uses_cloth, cloak.model) {
            (false, CloakModel::Simple) => {}
            (true, CloakModel::Cloth(cloth)) => {
                assert_eq!(cloth.cloth_lods, [0, 1]);
                assert_eq!(
                    (cloth.max_dt, cloth.damping_base, cloth.link_k),
                    (0.01, 0.5, 1050.0)
                );
                assert_eq!(cloth.gravity, [0.0, -70.0, 0.0]);
                assert_eq!(cloth.locked_x, [25, 29, 30, 34, 35, 39]);
                let states = cloth.states;
                assert_eq!(states.run.z_clamp, [3.5, 70.0]);
                for (_, state) in states.iter() {
                    assert_eq!(state.angle, [-2.5, 2.5]);
                    assert_eq!(state.speed, [10.5, 28.0]);
                }
                assert_eq!(
                    states
                        .iter()
                        .map(|(_, state)| (state.interval, state.z_offset, state.move_rate))
                        .collect::<Vec<_>>(),
                    [
                        (2.0, 7.0, 0.2),
                        (3.0, 35.0, 0.1),
                        (1.0, 70.0, 0.2),
                        (3.0, 1.75, 0.1)
                    ]
                );
            }
            (_, model) => panic!("unexpected cloak model {model:?} for {id}"),
        }
    }
    assert!(report(&out)["deviations"].as_array().unwrap().is_empty());
}

/// The format each plug of the converted folder package `out` is recorded at when the package is compiled (PKG-051).
fn plug_formats(out: &Path) -> Vec<(String, u32)> {
    let compiled = cs_pack::load_folder_with(
        &out.join("ko1534.base"),
        None,
        &cs_pack::cs_pack_core::Limits::default(),
        &cs_viewer::package::supported_formats(),
        Some(std::sync::Arc::new(Silent) as std::sync::Arc<dyn cs_pack::ProgressSink>),
    )
    .unwrap();
    compiled
        .assets_for(cs_pack::cs_pack_core::Role::Both)
        .filter(|asset| asset.entry().kind == cs_pack::cs_pack_core::AssetKind::Plug)
        .map(|asset| (asset.entry().id.to_string(), asset.entry().format))
        .collect()
}

/// A progress sink that keeps nothing.
struct Silent;

impl cs_pack::ProgressSink for Silent {}

/// CHR-035 (51b §5.6): a later client's `.n3chrplug` → a skeletal `.csplug` (`<stem>.skeletal.csplug`, apart from a
/// rigid plug of the stem) carrying its inner `.n3chr` (read through its split ranges, the plug record copy after them
/// not read) on the plug's joint, placed as a rigid plug (offset, rotation, scale), with its trail, its embedded effect
/// mesh and 51b §5.6's clip map from the wearer's clip (0–13, 104–106 and 112–135 → clip 0 looped; 16–25 → clip 5
/// once; the rest → clip 1 once). PKG-051 (Q-1868): the package that holds it records plug 4; one without records
/// plug 3.
#[test]
fn plug_chr_035_a_skeletal_plug_carries_its_character() {
    let temp = tempfile::tempdir().unwrap();
    let write_client = |client: &Path, skeletal: bool| {
        let mut rig = Vec::new();
        for (name, children) in [(&b"root"[..], 2), (&b"first"[..], 0), (&b"second"[..], 0)] {
            skeleton_support::joint(
                &mut rig,
                skeleton_support::Joint {
                    name,
                    children,
                    ..Default::default()
                },
                &[
                    skeleton_support::empty(),
                    skeleton_support::empty(),
                    skeleton_support::empty(),
                    skeleton_support::empty(),
                ],
            );
        }
        fixture::write(client, "Demo/Rig.N3Joint", rig);
        let mut moves = 6i32.to_le_bytes().to_vec();
        for _ in 0..6 {
            skeleton_support::clip(
                &mut moves,
                [0.0, 1.0, 30.0, 0.0, 0.0, 0.0, 0.0, 0.0],
                0,
                [0.0; 2],
                b"pose",
            );
        }
        fixture::write(client, "Demo/Moves.N3Anim", moves);
        fixture::write(client, "Demo/Body.N3CPart", fixture::part());
        fixture::write(client, "Demo/Body.N3CSkins", fixture::skins());
        fixture::write(client, "Demo/Base.DXT", fixture::dxt());
        fixture::write(client, "Demo/Alternate.DXT", fixture::dxt());
        fixture::write(
            client,
            "Demo/Grip.N3CPlug",
            fixture::plug("Demo\\Held.N3PMesh", false),
        );
        fixture::write(client, "Demo/Held.N3PMesh", fixture::progressive());
        if skeletal {
            fixture::write(
                client,
                "Demo/Bow.N3ChrPlug",
                fixture::skeletal_plug("Demo\\Inner.N3Chr", 2),
            );
            fixture::write(
                client,
                "Demo/Inner.N3Chr",
                fixture::inner_character("Demo\\Rig.N3Joint", "Demo\\Body.N3CPart", "Demo\\Moves.N3Anim"),
            );
        }
        program::write_program(client);
    };
    let convert = |client: &Path, out: &Path| {
        let run = Command::new(env!("CARGO_BIN_EXE_cs-convert"))
            .args(&args(client, out)[1..])
            .arg("--all")
            .output()
            .unwrap();
        assert!(run.status.success(), "{}", String::from_utf8_lossy(&run.stderr));
    };
    let client = temp.path().join("client");
    let out = temp.path().join("out");
    write_client(&client, true);
    convert(&client, &out);

    let bytes = asset(&out, "demo/bow.skeletal.csplug");
    let info = plug::validate(&bytes).unwrap();
    assert_eq!((info.format_version, info.skeletal), (4, true));
    let bow = plug::parse(&bytes).unwrap();
    assert_eq!(bow.character.as_deref(), Some("demo/inner.cschr"));
    assert_eq!(bow.mesh, None);
    assert_eq!(bow.joint, JointRef::Index(2));
    assert_eq!(bow.offset, coordinates::model_point(fixture::OFFSET));
    assert_eq!(bow.scale, fixture::SCALE);
    let trail = bow.trail.as_ref().unwrap();
    assert_eq!((trail.steps, trail.colour), (30, [0x80, 0x40, 0x20, 0xFF]));
    assert_eq!(bow.effect_mesh.as_deref(), Some("demo/bow.skeletal.effect.glb"));
    assert!(out.join("ko1534.base/demo/bow.skeletal.effect.glb").is_file());
    let rows: Vec<(u32, u32, plug::PlugClip, bool)> = bow
        .clip_map
        .iter()
        .map(|row| (row.from, row.to, row.slot.clone(), row.once))
        .collect();
    let index = plug::PlugClip::Index;
    assert_eq!(
        rows,
        [
            (0, 13, index(0), false),
            (14, 15, index(1), true),
            (16, 25, index(5), true),
            (26, 103, index(1), true),
            (104, 106, index(0), false),
            (107, 111, index(1), true),
            (112, 135, index(0), false),
            (136, plug::MAX_CLIP_SLOT, index(1), true),
        ]
    );
    // The inner character, its skeleton, clips and part.
    let inner = descriptor::parse(&asset(&out, "demo/inner.cschr")).unwrap();
    assert_eq!(inner.clips, "demo/moves.csclips");
    assert_eq!(inner.parts.values().collect::<Vec<_>>(), ["demo/body.part.glb"]);
    let report = report(&out);
    assert!(
        report
            .to_string()
            .contains("read through the split ranges as a skeletal plug's inner character"),
        "{report}"
    );
    let mut formats = plug_formats(&out);
    formats.sort();
    assert_eq!(
        formats,
        [
            ("demo/bow.skeletal.csplug".to_owned(), 4),
            ("demo/grip.csplug".to_owned(), 4)
        ]
    );

    // The same client without the skeletal plug records plug 3.
    let plain = temp.path().join("plain");
    let plain_out = temp.path().join("plain-out");
    write_client(&plain, false);
    convert(&plain, &plain_out);
    assert_eq!(plug_formats(&plain_out), [("demo/grip.csplug".to_owned(), 3)]);
}
