#[path = "common/program.rs"]
mod program;
use cs_convert::verify::shape as shape_support;

use std::{fs, path::Path};

use cs_convert::{
    collision::CollisionFormat,
    mesh,
    plugin::{ConversionContext, Format, FormatResult, Parsed, Registry},
    shape::{ProgressivePartMeshes, ShapeFormat, write_shape},
    texture::TextureFormat,
};
use cs_formats::{
    mesh::{ColourOp, TextureSource, collision::CollisionKind},
    shape::{FaceAxis, ShapeAsset},
};
use ko_formats::n3shape::Shape;
use serde_json::{Value, json};

fn string(bytes: &mut Vec<u8>, value: &str) {
    bytes.extend((value.len() as i32).to_le_bytes());
    bytes.extend(value.as_bytes());
}

fn floats(bytes: &mut Vec<u8>, values: impl IntoIterator<Item = f32>) {
    bytes.extend(values.into_iter().flat_map(f32::to_le_bytes));
}

fn fixture() -> Vec<u8> {
    let mut bytes = Vec::new();
    string(&mut bytes, "Synthetic shape");
    floats(&mut bytes, [1.0, 2.0, 3.0, 0.0, 1.0, 0.0, 0.0, 2.0, 2.0, 2.0]);
    bytes.extend(31i32.to_le_bytes());
    bytes.extend(0u32.to_le_bytes());
    floats(&mut bytes, [30.0]);
    for i in 0..31 {
        floats(&mut bytes, [i as f32 * 0.1, 1.0, i as f32 * 0.25]);
    }
    bytes.extend(10i32.to_le_bytes());
    bytes.extend(1u32.to_le_bytes());
    floats(&mut bytes, [30.0]);
    for i in 0..10 {
        let angle = i as f32 * 0.15;
        floats(&mut bytes, [0.0, angle.sin(), 0.0, angle.cos()]);
    }
    bytes.extend(0i32.to_le_bytes());
    string(&mut bytes, "Test\\Walls.n3vmesh");
    string(&mut bytes, "Test\\Ladder.n3vmesh");
    bytes.extend(2i32.to_le_bytes());
    for (op, flags) in [(5u32, 8), (99, 0x20)] {
        floats(&mut bytes, [-1.0, 2.0, 3.0]);
        string(&mut bytes, "Different\\Part.n3pmesh");
        floats(&mut bytes, [1.0; 17]);
        bytes.extend([op, 0, 2, flags, 5, 6].into_iter().flat_map(u32::to_le_bytes));
        bytes.extend(3i32.to_le_bytes());
        floats(&mut bytes, [10.0]);
        string(&mut bytes, "Old\\Frame.dxt");
        string(&mut bytes, "");
        string(&mut bytes, "Old\\Missing.dxt");
    }
    bytes.extend(17i32.to_le_bytes());
    bytes
}

struct FixtureResource;

impl Format for FixtureResource {
    type Data = ();
    const KIND: &'static str = "fixture";
    const EXTENSIONS: &'static [&'static str] = &["fixture"];

    fn roots(&self, _: &cs_convert::index::ClientIndex) -> Vec<String> {
        vec!["start.fixture".into()]
    }

    fn read(&self, _: cs_convert::index::DataFile) -> FormatResult<Parsed<()>> {
        Ok(Parsed {
            data: (),
            references: Vec::new(),
            known_defects: Vec::new(),
        })
    }

    fn read_named(&self, source: &str, file: cs_convert::index::DataFile) -> FormatResult<Parsed<()>> {
        let mut parsed = self.read(file)?;
        if source == "start.fixture" {
            parsed.references.push("FX\\Example\\Demo.N3Shape".into());
        }
        Ok(parsed)
    }

    fn convert(
        &self,
        _: &str,
        _: &(),
        _: &ConversionContext<'_>,
    ) -> FormatResult<cs_convert::plugin::Converted> {
        Ok(Default::default())
    }

    fn inspect(&self, _: &()) -> FormatResult<Value> {
        Ok(json!({}))
    }
}

fn progressive_triangle() -> Vec<u8> {
    let mut bytes = Vec::new();
    string(&mut bytes, "Synthetic triangle");
    bytes.extend([0i32, 0, 3, 3, 3, 3].into_iter().flat_map(i32::to_le_bytes));
    for position in [[0.0, 0.0, 0.0], [1.0, 0.0, 0.0], [0.0, 1.0, 0.0]] {
        floats(&mut bytes, position);
        floats(&mut bytes, [0.0, 0.0, 1.0, 0.0, 0.0]);
    }
    bytes.extend([0u16, 1, 2].into_iter().flat_map(u16::to_le_bytes));
    bytes.extend(0i32.to_le_bytes());
    bytes
}

fn texture_frame() -> Vec<u8> {
    let mut bytes = 0i32.to_le_bytes().to_vec();
    bytes.extend(b"NTF\x03");
    bytes.extend([4i32, 4].into_iter().flat_map(i32::to_le_bytes));
    bytes.extend(b"DXT1");
    bytes.extend(0i32.to_le_bytes());
    bytes.extend([0; 8]);
    bytes.extend([0; 8]); // 2x2 A1R5G5B5 fallback
    bytes
}

fn place(root: &Path, path: &str, bytes: &[u8]) {
    let target = root.join(path);
    fs::create_dir_all(target.parent().unwrap()).unwrap();
    fs::write(target, bytes).unwrap();
}

#[test]
fn shape_map_040_map_050_through_054_map_101_and_t_conv_01_and_03() {
    let client = tempfile::tempdir().unwrap();
    let out = tempfile::tempdir().unwrap();
    let bytes = fixture();
    place(client.path(), "FX/Example/Demo.N3Shape", &bytes);
    place(client.path(), "FX/Example/Part.n3pmesh", &progressive_triangle());
    place(client.path(), "FX/Example/Frame.dxt", &texture_frame());
    place(client.path(), "FX/Unused/Unused.n3shape", &[]);
    place(client.path(), "start.fixture", &[]);
    let mut collision = vec![0; 4];
    collision.extend(3i32.to_le_bytes());
    floats(&mut collision, [0.0, 0.0, 0.0, 1.0, 0.0, 0.0, 0.0, 1.0, 0.0]);
    collision.extend(0i32.to_le_bytes());
    place(client.path(), "Test/Walls.n3vmesh", &collision);
    place(client.path(), "Test/Ladder.n3vmesh", &collision);
    program::write_program(client.path());
    let mut registry = Registry::default();
    registry
        .register(ShapeFormat::with_part_meshes(ProgressivePartMeshes))
        .unwrap();
    registry.register(CollisionFormat).unwrap();
    registry.register(FixtureResource).unwrap();
    registry.register(TextureFormat).unwrap();
    mesh::register(&mut registry).unwrap();
    let run = |args: Vec<&str>| {
        let mut stdout = Vec::new();
        let mut stderr = Vec::new();
        assert_eq!(
            cs_convert::cli::run(&registry, args, &mut stdout, &mut stderr),
            0,
            "{}",
            String::from_utf8_lossy(&stderr)
        );
        stdout
    };
    let input = client.path().join("FX/Example/Demo.N3Shape");
    let inspection = run(vec!["cs-convert", "inspect", input.to_str().unwrap()]);
    let inspection: Value = serde_json::from_slice(&inspection).unwrap();
    assert_eq!(inspection["placement"]["affiliation"], 17);
    assert_eq!(inspection["placement"]["event_type"], 0);
    assert_eq!(inspection["parts"][0]["textures"][0], "Old\\Frame.dxt");
    let output = out.path().join("ko1534.base/fx/example/demo.shape.glb");
    let report = out.path().join("report.json");
    let convert = |jobs| {
        run(vec![
            "cs-convert",
            "convert",
            "--client",
            client.path().to_str().unwrap(),
            "--out",
            out.path().to_str().unwrap(),
            "--jobs",
            jobs,
        ]);
        (fs::read(&output).unwrap(), fs::read(&report).unwrap())
    };
    let (first, report) = convert("1");
    assert_eq!((first.clone(), report.clone()), convert("3"));
    let report: Value = serde_json::from_slice(&report).unwrap();
    assert_eq!(report["kinds"]["n3shape"]["converted"], 1);
    assert_eq!(report["kinds"]["n3vmesh"]["converted"], 2);
    assert_eq!(report["warnings"][0]["class"], "known_defect");
    assert!(report["deviations"].as_array().unwrap().iter().any(|note| {
        note["requirement"] == "MAP-040"
            && note["reason"]
                .as_str()
                .unwrap()
                .contains("unsupported material colour operation")
    }));
    assert_eq!(
        report["missing_references"][0]["reference"],
        "fx/example/Missing.dxt"
    );
    assert!(
        report["unused_files"]
            .as_array()
            .unwrap()
            .contains(&json!("fx/unused/unused.n3shape"))
    );
    let converted = ShapeAsset::from_slice(&first).unwrap();
    assert_eq!(
        converted.bind_transform().rotation,
        ko_formats::coordinates::MODEL_HALF_TURN
    );
    assert!(converted.collision(CollisionKind::Solid).is_some());
    assert!(converted.collision(CollisionKind::Climb).is_some());
    assert_eq!(converted.parts()[0].pivot, [1.0, 2.0, 3.0]);
    let mesh_asset = converted.mesh_asset();
    // MAP-052 (Q-1388): each collision node hangs off the root with no pivot and, like the parts, takes the
    // model-frame (X) mirror: the stock (1, 0, 0) corner lands at x = -1 in the shape frame.
    for kind in [CollisionKind::Solid, CollisionKind::Climb] {
        let node = converted.collision(kind).unwrap();
        let local = node.local_matrix();
        assert_eq!(local.transform_point([0.0; 3]), [0.0; 3]);
        let corners: Vec<_> = mesh_asset.meshes()[node.mesh].primitives[0]
            .positions
            .iter()
            .map(|p| local.transform_point(p.map(f64::from)).map(|v| v + 0.0))
            .collect();
        assert_eq!(corners, [[0.0, 0.0, 0.0], [-1.0, 0.0, 0.0], [0.0, 1.0, 0.0]]);
    }
    assert_eq!(mesh_asset.materials()[0].colour_op, ColourOp::Modulate2x);
    assert_eq!(mesh_asset.materials()[1].colour_op, ColourOp::Modulate);
    for (part_index, part) in converted.parts().iter().enumerate() {
        let primitive = &mesh_asset.meshes()[part.mesh].primitives[0];
        assert!(primitive.progressive.is_some());
        assert_eq!(primitive.material, Some(part_index));
        assert_eq!(
            mesh_asset.materials()[part_index].texture,
            TextureSource::Frames {
                fps: 10.0,
                frames: vec![Some("fx/example/frame.ktx2".into()), None, None]
            },
        );
    }
    assert!(shape_support::matrix_check(
        &Shape::from_slice(&bytes).unwrap(),
        &converted
    ));

    let verify = vec![
        "cs-convert",
        "verify",
        "--client",
        client.path().to_str().unwrap(),
        "--out",
        out.path().to_str().unwrap(),
    ];
    let verified: Value = serde_json::from_slice(&run(verify.clone())).unwrap();
    assert_eq!(verified["counts"]["MAP-051 face-camera parts"], 1);
    // MAP-051 (Q-1050): a face-camera part written with the default `plus_z` axis is a counted verify failure,
    // and its matrices differ (MAP-101).
    let marker = br#""face_axis":"minus_z""#;
    let at = first
        .windows(marker.len())
        .position(|window| window == marker)
        .unwrap();
    let mut plus_z = first.clone();
    plus_z[at..at + marker.len()].copy_from_slice(br#""face_axis":"plus_z" "#);
    let plus_z_asset = ShapeAsset::from_slice(&plus_z).unwrap();
    assert_eq!(shape_support::face_axis_check(&plus_z_asset), (1, 1));
    fs::write(&output, &plus_z).unwrap();
    let mut stdout = Vec::new();
    assert_eq!(
        cs_convert::cli::run(&registry, verify.clone(), &mut stdout, &mut Vec::new()),
        1
    );
    let verification: Value = serde_json::from_slice(&stdout).unwrap();
    assert_eq!(
        verification["failures"]["MAP-051 face-camera parts without face_axis minus_z"],
        1
    );
    assert_eq!(verification["failures"]["MAP-101 part matrices differ"], 1);

    let mut shape = Shape::from_slice(&bytes).unwrap();
    shape.parts[0].pivot[0] += 0.25;
    let wrong = write_shape(&shape, None, None, |_, _| Ok(None)).unwrap();
    ShapeAsset::from_slice(&wrong).unwrap();
    fs::write(&output, &wrong).unwrap();
    let mut stdout = Vec::new();
    assert_eq!(
        cs_convert::cli::run(&registry, verify, &mut stdout, &mut Vec::new()),
        1
    );
    let verification: Value = serde_json::from_slice(&stdout).unwrap();
    assert_eq!(verification["failures"]["MAP-101 part matrices differ"], 1);
    assert_eq!(fs::read(output).unwrap(), wrong);
}

// MAP-051 (Q-1050): a flag-0x8 part is written with `face_camera_y` and `face_axis` = `minus_z`; the flag-0x20 part
// does not face the camera.
#[test]
fn shape_map_051_face_camera_part_is_written_minus_z() {
    let shape = Shape::from_slice(&fixture()).unwrap();
    let converted =
        ShapeAsset::from_slice(&write_shape(&shape, None, None, |_, _| Ok(None)).unwrap()).unwrap();
    let parts = converted.parts();
    assert!(parts[0].behavior.face_camera_y);
    assert_eq!(parts[0].face_axis, FaceAxis::MinusZ);
    assert!(!parts[1].behavior.face_camera_y);
    assert!(parts[1].behavior.sway.is_some());
    assert_eq!(parts[1].face_axis, FaceAxis::PlusZ);
    assert_eq!(shape_support::face_axis_check(&converted), (1, 0));
    assert!(shape_support::matrix_check(&shape, &converted));
}

#[test]
fn shape_conv_032_accepts_legacy_trailers_and_missing_part_meshes() {
    let mut bytes = fixture();
    bytes.truncate(bytes.len() - 4);
    let shape = Shape::from_slice(&bytes).unwrap();
    assert_eq!(shape.placement.fields_present, 0);
    let written = write_shape(&shape, None, None, |_, _| Ok(None)).unwrap();
    let converted = ShapeAsset::from_slice(&written).unwrap();
    assert!(shape_support::matrix_check(&shape, &converted));
    bytes.push(1);
    assert!(Shape::from_slice(&bytes).is_err());
}

#[test]
fn shape_map_101_preserves_scale_and_non_default_track_rates() {
    let mut shape = Shape::from_slice(&fixture()).unwrap();
    let transform = &mut shape.transform;
    transform.position_track.as_mut().unwrap().keys_per_second = 15.0;
    transform.rotation_track = None;
    transform.scale_track = Some(ko_formats::n3shape::Track {
        keys_per_second: 60.0,
        keys: vec![[2.0; 3], [3.0; 3], [4.0; 3]],
    });
    shape.parts[0].material.render_flags = 0;
    let written = write_shape(&shape, None, None, |_, _| Ok(None)).unwrap();
    let converted = ShapeAsset::from_slice(&written).unwrap();
    assert!(shape_support::matrix_check(&shape, &converted));
}

/// Roots the synthetic mesh-part bundle, as the effect table does in a full conversion.
struct BundleRoot;

impl Format for BundleRoot {
    type Data = ();
    const KIND: &'static str = "bundle-root";
    const EXTENSIONS: &'static [&'static str] = &["bundleroot"];

    fn roots(&self, _: &cs_convert::index::ClientIndex) -> Vec<String> {
        vec!["start.bundleroot".into()]
    }

    fn read(&self, _: cs_convert::index::DataFile) -> FormatResult<Parsed<()>> {
        Ok(Parsed {
            data: (),
            references: vec!["FX\\Mesh.fxb".into()],
            known_defects: Vec::new(),
        })
    }

    fn convert(
        &self,
        _: &str,
        _: &(),
        _: &ConversionContext<'_>,
    ) -> FormatResult<cs_convert::plugin::Converted> {
        Ok(Default::default())
    }

    fn inspect(&self, _: &()) -> FormatResult<Value> {
        Ok(json!({}))
    }
}

/// A version 0 bundle (eight slots) whose first two slots are version 8 mesh parts of the synthetic shape, the
/// first with face_camera set and the second without (51e §1.9).
fn mesh_bundle() -> Vec<u8> {
    let mut bytes = 0i32.to_le_bytes().to_vec();
    floats(&mut bytes, [12.0, 3.0]); // Life and speed.
    bytes.push(0);
    for face_camera in [1u8, 0] {
        bytes.extend(3i32.to_le_bytes()); // Slot type: mesh part.
        floats(&mut bytes, [0.25]);
        bytes.extend([8, 2]); // Type version and common version.
        floats(&mut bytes, [11.0]);
        bytes.push(3);
        floats(&mut bytes, [0.0; 9]); // Velocity, acceleration and spin.
        bytes.push(0);
        floats(&mut bytes, [0.0; 3]);
        bytes.extend(0u32.to_le_bytes()); // No frame textures.
        floats(&mut bytes, [16.0]);
        bytes.extend([0; 260]);
        bytes.extend([5u32, 6].into_iter().flat_map(u32::to_le_bytes));
        floats(&mut bytes, [0.5, 0.75]);
        bytes.extend(0xc7u32.to_le_bytes());
        let mut shape = [0; 260];
        let name = b"FX\\Example\\Demo.N3Shape";
        shape[..name.len()].copy_from_slice(name);
        bytes.extend(shape);
        bytes.push(0); // uv_scroll.
        floats(&mut bytes, [0.0; 5]); // Scroll and grow rate.
        bytes.push(1); // loop_frames.
        floats(&mut bytes, [0.0; 3]);
        floats(&mut bytes, [30.0]); // shape_fps.
        floats(&mut bytes, [1.0; 3]); // base_scale.
        bytes.extend([1, face_camera, 0]); // loop_shape, face_camera, blink_fade.
    }
    bytes.extend([0; 6 * 4]);
    bytes
}

// MAP-157 (Q-1248): a mesh part with face_camera set is written with `face_camera` = `back`, one without it
// with `none`.
#[test]
fn shape_map_157_face_camera_mesh_part_is_written_back() {
    use cs_formats::effect::{self, FaceCamera, PartKind};

    let client = tempfile::tempdir().unwrap();
    let out = tempfile::tempdir().unwrap();
    place(client.path(), "FX/Example/Demo.N3Shape", &fixture());
    place(client.path(), "FX/Example/Part.n3pmesh", &progressive_triangle());
    place(client.path(), "FX/Example/Frame.dxt", &texture_frame());
    place(client.path(), "FX/Mesh.fxb", &mesh_bundle());
    place(client.path(), "start.bundleroot", &[]);
    program::write_program(client.path());
    let mut registry = Registry::default();
    registry
        .register(ShapeFormat::with_part_meshes(ProgressivePartMeshes))
        .unwrap();
    registry.register(CollisionFormat).unwrap();
    registry.register(TextureFormat).unwrap();
    registry.register(cs_convert::effect::EffectFormat).unwrap();
    registry.register(BundleRoot).unwrap();
    mesh::register(&mut registry).unwrap();
    let mut stderr = Vec::new();
    let args = vec![
        "cs-convert",
        "convert",
        "--client",
        client.path().to_str().unwrap(),
        "--out",
        out.path().to_str().unwrap(),
    ];
    cs_convert::cli::run(&registry, args, &mut Vec::new(), &mut stderr);
    let converted = fs::read(out.path().join("ko1534.base/fx/mesh.cseffect"))
        .unwrap_or_else(|error| panic!("{error}: {}", String::from_utf8_lossy(&stderr)));
    let converted = effect::read(&converted).unwrap();
    let faces: Vec<_> = converted
        .parts
        .iter()
        .map(|part| match &part.kind {
            PartKind::Mesh(mesh) => (mesh.shape.as_str(), mesh.face_camera),
            _ => panic!("expected mesh parts"),
        })
        .collect();
    assert_eq!(
        faces,
        [
            ("fx/example/demo.shape.glb", FaceCamera::Back),
            ("fx/example/demo.shape.glb", FaceCamera::None)
        ]
    );
}
