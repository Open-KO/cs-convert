#[path = "common/program.rs"]
mod program;
mod skeleton_support;

use std::fs;

use cs_convert::{
    asset::Target,
    skeleton::{
        map_skeleton,
        reference::{Keys, Pose, bind_matrices, sample_quaternions, sample_vectors},
        reference_joints,
    },
};
use cs_formats::character::{Skeleton, Timeline, clips, timeline};
use ko_formats::{
    coordinates,
    n3joint::{Layout, Skeleton as StockSkeleton, Track},
};
use serde_json::Value;
use skeleton_support::{Joint, cli, clip, convert, empty, joint, track, words};

#[test]
fn skeleton_t_conv_01_02_03_map_060_061_062_preorder_bind_runtime_and_deviations() {
    let client = tempfile::tempdir().unwrap();
    let output = tempfile::tempdir().unwrap();
    let source_path = client.path().join("Demo.n3joint");
    let mut bytes = Vec::new();
    let s = std::f32::consts::FRAC_1_SQRT_2;
    let position = track(15.0, &[[0.0, 1.0, 3.0], [6.0, 1.0, 5.0]]);
    let rotation = track(15.0, &[[0.0, 0.0, 0.0, 1.0], [0.0, s, 0.0, s]]);
    let scale = track(30.0, &[[2.0, 3.0, 4.0], [3.0, 4.0, 5.0], [4.0, 5.0, 6.0]]);
    joint(
        &mut bytes,
        Joint {
            name: b"root",
            position: [9.0; 3],
            scale: [1.5; 3],
            children: 2,
            ..Joint::default()
        },
        &[position, rotation, scale.clone(), empty()],
    );
    joint(
        &mut bytes,
        Joint {
            name: b"branch",
            position: [0.0, 3.0, 0.0],
            children: 1,
            ..Joint::default()
        },
        &[empty(), empty(), scale, empty()],
    );
    joint(
        &mut bytes,
        Joint {
            name: b"leaf",
            position: [1.0, 0.0, 0.0],
            rotation: [0.0; 4],
            ..Joint::default()
        },
        &[empty(), empty(), empty(), empty()],
    );
    joint(
        &mut bytes,
        Joint {
            name: b"side",
            scale: [1.0, 2.0, 3.0],
            ..Joint::default()
        },
        &[empty(), empty(), empty(), empty()],
    );
    fs::write(&source_path, &bytes).unwrap();
    let mut clips = Vec::from(1i32.to_le_bytes());
    clip(
        &mut clips,
        [0.0, 2.0, 30.0, 0.0, 0.0, 0.0, 0.0, 0.0],
        0,
        [0.0; 2],
        b"First",
    );
    fs::write(client.path().join("demo.n3anim"), clips).unwrap();
    let mut legacy = Vec::new();
    joint(&mut legacy, Joint::default(), &[empty(), empty(), empty()]);
    let legacy_path = client.path().join("legacy.n3joint");
    fs::write(&legacy_path, &legacy).unwrap();
    assert_eq!(StockSkeleton::from_slice(&legacy).unwrap().layout, Layout::Legacy);
    program::write_program(client.path());

    assert!(convert(client.path(), output.path(), "1", false));
    let package = output.path().join("ko1534.base");
    let skeleton_path = package.join(Target::Skeleton.asset_id("demo.n3joint").unwrap().as_str());
    assert!(!skeleton_path.exists());
    assert!(convert(client.path(), output.path(), "2", true));
    assert!(!package.join("legacy.skel.glb").exists());
    let inspect = cli(&["inspect"], &legacy_path);
    assert!(inspect.status.success());
    let inspect: Value = serde_json::from_slice(&inspect.stdout).unwrap();
    assert_eq!(inspect["layout"], "legacy");
    let report: Value =
        serde_json::from_slice(&fs::read(output.path().join("report.json")).unwrap()).unwrap();
    assert_eq!(report["kinds"]["n3joint"]["converted"], 1);
    assert_eq!(report["kinds"]["n3joint"]["skipped"], 1);
    // The skeleton's warning, and that ko1534 was assumed for the synthetic client (CONV-060).
    let warnings = report["warnings"].as_array().unwrap();
    assert_eq!(warnings.len(), 2, "{warnings:?}");
    assert_eq!(
        warnings
            .iter()
            .filter(|warning| warning["class"] == "version")
            .count(),
        1
    );

    let stock = StockSkeleton::from_slice(&bytes).unwrap();
    let skeleton = Skeleton::from_slice(&fs::read(skeleton_path).unwrap()).unwrap();
    let timeline = Timeline::from_slice(&fs::read(package.join("demo.timeline.glb")).unwrap()).unwrap();
    timeline.check_skeleton(&skeleton).unwrap();
    assert_eq!(
        skeleton
            .joints()
            .iter()
            .map(|joint| joint.parent)
            .collect::<Vec<_>>(),
        [None, Some(0), Some(1), Some(0)]
    );
    assert!(skeleton.joints()[0].scale_in_parent_space);
    assert_eq!(skeleton.joints()[0].rest.translation, [-9.0, 9.0, 9.0]);
    assert_eq!(skeleton.joints()[0].rest.scale, [1.5; 3]);
    assert_eq!(skeleton.joints()[1].rest.scale, [1.0; 3]);
    assert_eq!(skeleton.joints()[2].rest.rotation, [0.0, 0.0, 0.0, 1.0]);
    assert_eq!(timeline.channels().len(), 3);
    assert!(timeline.channels().iter().all(|channel| channel.node == 0));

    let joints = reference_joints(&stock);
    let bind = bind_matrices(&joints).unwrap();
    assert_eq!(bind[2][3], [4.0, 10.0, 3.0, 1.0]);
    assert_eq!(skeleton.joints()[2].inverse_bind[0], 0.25);
    assert_eq!(skeleton.joints()[2].inverse_bind[5], 1.0 / 9.0);
    let mut reference = Pose::new(&joints);
    let clips = clips::parse(&fs::read(package.join("demo.csclips")).unwrap()).unwrap();
    assert!(clips.check_timeline(&timeline).is_empty());
    let clip = clips.get(0).unwrap();
    for frame in [clip.start, (clip.start + clip.end) / 2.0, clip.end, 12.0] {
        reference.sample(frame);
        let pose = timeline::sample_pose(&timeline, &skeleton, frame);
        let matrices = skeleton.pose_matrices(&pose);
        for (actual, expected) in matrices.iter().zip(reference.matrices().unwrap()) {
            assert!(
                actual
                    .iter()
                    .zip(coordinates::model_matrix(expected).as_flattened())
                    .all(|(a, b)| (a - b).abs() < 1e-4)
            );
        }
    }
}

#[test]
fn skeleton_51b_track_read_sampling_hold_and_deviation_flags() {
    let mut bytes = Vec::new();
    let unit = [0.0, 0.0, 0.0, 1.0];
    let s = std::f32::consts::FRAC_1_SQRT_2;
    let mut unknown = Vec::from(2i32.to_le_bytes());
    unknown.extend(9u32.to_le_bytes());
    words(&mut unknown, [15.0]);
    joint(
        &mut bytes,
        Joint {
            name: &[0x81, 0x41],
            rotation: [0.0, 0.0, 0.5, 1.0],
            ..Joint::default()
        },
        &[
            unknown,
            track(15.0, &[[s, 0.0, 0.0, s], [0.0; 4]]),
            track(15.0, &[[1.0; 3], [4.0; 3]]),
            track(15.0, &[[0.0, s, 0.0, s], unit]),
        ],
    );
    let stock = StockSkeleton::from_slice(&bytes).unwrap();
    assert_eq!(stock.joints[0].name, "갂");
    assert!(matches!(
        stock.joints[0].position_keys,
        Track::Unusable {
            count: 2,
            kind: 9,
            rate: 15.0
        }
    ));
    assert!(StockSkeleton::from_slice(&bytes[..bytes.len() - 1]).is_err());
    let (_, timeline, notes) = map_skeleton(&stock).unwrap();
    assert_eq!(
        notes
            .iter()
            .map(|note| note.requirement.as_str())
            .collect::<Vec<_>>(),
        ["MAP-090", "MAP-091", "MAP-092"]
    );
    let q = timeline::sample(&timeline, 0, 0.0).rotation.unwrap();
    assert!(
        q.into_iter()
            .zip([0.5, -0.5, 0.5, 0.5])
            .all(|(a, b)| (a - b).abs() < 1e-6)
    );

    let vectors = Keys {
        rate: 15.0,
        values: &[[0.0; 3], [2.0; 3]],
    };
    assert_eq!(sample_vectors(vectors, -1.0), Some([-1.0; 3]));
    assert_eq!(sample_vectors(vectors, -2.0), None);
    assert_eq!(sample_vectors(vectors, 1.0), Some([1.0; 3]));
    assert_eq!(sample_vectors(vectors, 5.0), Some([2.0; 3]));
    assert_eq!(sample_vectors(vectors, 6.0), None);
    let joints = reference_joints(&stock);
    let keys = joints[0].rotation_keys.unwrap();
    assert_eq!(sample_quaternions(keys, 2.0), Some([0.0; 4]));
    assert_ne!(
        sample_quaternions(keys, 1.0),
        timeline::sample(&timeline, 0, 1.0).rotation
    );
    let mut pose = Pose::new(&joints);
    pose.sample(1.0);
    let sampled = pose.local()[0];
    pose.sample(100.0);
    pose.blend(0.0, 100.0, 0.5);
    assert_eq!(pose.local()[0], sampled);
    pose.blend(0.0, 2.0, 0.5);
    assert_eq!(pose.local()[0].scale, [2.5; 3]);
}

#[test]
fn skeleton_animation_conv_012_resolve_through_registered_owner() {
    use std::io::Read;

    use cs_convert::index::DataFile;

    use cs_convert::{
        animation::AnimationFormat,
        index::ClientIndex,
        plugin::{ConversionContext, Converted, Format, FormatResult, Parsed, Registry},
        skeleton::SkeletonFormat,
    };
    use ko_formats::n3anim::AnimationTable;

    struct Owner;
    impl Format for Owner {
        type Data = Vec<String>;
        const KIND: &'static str = "owner";
        const EXTENSIONS: &'static [&'static str] = &["owner"];

        fn roots(&self, _: &ClientIndex) -> Vec<String> {
            vec!["root.owner".into()]
        }

        fn read(&self, mut file: DataFile) -> FormatResult<Parsed<Self::Data>> {
            let mut paths = String::new();
            file.read_to_string(&mut paths)?;
            let paths: Vec<_> = paths.lines().map(str::to_owned).collect();
            Ok(Parsed {
                references: paths.clone(),
                data: paths,
                known_defects: Vec::new(),
            })
        }

        fn convert(
            &self,
            _: &str,
            paths: &Self::Data,
            context: &ConversionContext<'_>,
        ) -> FormatResult<Converted> {
            assert_eq!(
                context
                    .reference::<StockSkeleton>(&paths[0])
                    .unwrap()
                    .joints
                    .len(),
                1
            );
            assert_eq!(
                context
                    .reference::<AnimationTable>(&paths[1])
                    .unwrap()
                    .clips
                    .len(),
                1
            );
            assert!(context.resolve(&paths[2]).is_none());
            Ok(Converted::default())
        }

        fn inspect(&self, paths: &Self::Data) -> FormatResult<Value> {
            Ok(serde_json::to_value(paths)?)
        }
    }

    let client = tempfile::tempdir().unwrap();
    let out = tempfile::tempdir().unwrap();
    let mut joints = Vec::new();
    joint(
        &mut joints,
        Joint::default(),
        &[empty(), empty(), empty(), empty()],
    );
    fs::create_dir(client.path().join("parts")).unwrap();
    fs::write(client.path().join("parts/rig.n3joint"), joints).unwrap();
    let mut legacy = Vec::new();
    joint(&mut legacy, Joint::default(), &[empty(), empty(), empty()]);
    fs::write(client.path().join("parts/legacy.n3joint"), legacy).unwrap();
    let mut clips = Vec::from(1i32.to_le_bytes());
    clip(&mut clips, [0.0; 8], 0, [0.0; 2], b"Idle");
    fs::write(client.path().join("parts/move.n3anim"), clips).unwrap();
    fs::write(
        client.path().join("root.owner"),
        "Parts\\Rig.N3JOINT\nParts\\Move.N3ANIM\nParts\\Legacy.N3JOINT",
    )
    .unwrap();
    program::write_program(client.path());
    let mut registry = Registry::default();
    registry.register(Owner).unwrap();
    registry.register(SkeletonFormat).unwrap();
    registry.register(AnimationFormat).unwrap();
    let mut stdout = Vec::new();
    let mut stderr = Vec::new();
    let code = cs_convert::cli::run(
        &registry,
        [
            "cs-convert".as_ref(),
            "convert".as_ref(),
            "--client".as_ref(),
            client.path().as_os_str(),
            "--out".as_ref(),
            out.path().as_os_str(),
            "--strict".as_ref(),
        ],
        &mut stdout,
        &mut stderr,
    );
    assert_eq!(code, 0, "{}", String::from_utf8_lossy(&stderr));
    let package = out.path().join("ko1534.base/parts");
    assert!(package.join("rig.skel.glb").exists());
    let timeline = Timeline::from_slice(&fs::read(package.join("rig.timeline.glb")).unwrap()).unwrap();
    assert_eq!(timeline.channels().len(), 1);
    assert_eq!(timeline.length_frames(), 0.0);
    assert!(package.join("move.csclips").exists());
    assert!(!package.join("legacy.skel.glb").exists());
}
