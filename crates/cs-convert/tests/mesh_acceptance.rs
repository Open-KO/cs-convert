#[path = "common/program.rs"]
mod program;
use cs_convert::verify::progressive as mesh_support;

use std::{fs, path::Path, process::Command};

use cs_convert::{
    mesh::{self, MaterialOwner},
    plugin::{Converted, Format, FormatResult, Parsed, Registry},
};
use cs_formats::mesh::{
    Address, AlphaSource, Blend, BlendFactor, ColourOp, Material, MeshAsset, MipFilter, SortGroup,
    Texture2Mode, Texture2Uv, TextureSource,
};
use ko_formats::meshes::{material::Material as StockMaterial, n3mesh::PlainMesh, n3pmesh::ProgressiveMesh};
use serde_json::{Value, json};

const TRIANGLE: [u16; 3] = [0, 1, 2];

fn put_i32(bytes: &mut Vec<u8>, values: impl IntoIterator<Item = i32>) {
    bytes.extend(values.into_iter().flat_map(i32::to_le_bytes));
}

fn put_f32(bytes: &mut Vec<u8>, values: impl IntoIterator<Item = f32>) {
    bytes.extend(values.into_iter().flat_map(f32::to_le_bytes));
}

fn vertices(bytes: &mut Vec<u8>, count: i32) {
    for n in 0..count {
        let normal = if n == 1 { [0.0; 3] } else { [0.0, 0.0, 0.25] };
        put_f32(
            bytes,
            [n as f32, 2.0, 3.0].into_iter().chain(normal).chain([0.25, 0.75]),
        );
    }
}

fn plain(index_count: i32) -> Vec<u8> {
    let mut bytes = Vec::new();
    put_i32(&mut bytes, [3]);
    vertices(&mut bytes, 3);
    put_i32(&mut bytes, [index_count]);
    for index in TRIANGLE.into_iter().cycle().take(index_count as usize) {
        bytes.extend(index.to_le_bytes());
    }
    bytes
}

fn progressive() -> Vec<u8> {
    let name = b"synthetic";
    let mut bytes = Vec::new();
    put_i32(&mut bytes, [name.len() as i32]);
    bytes.extend(name);
    put_i32(&mut bytes, [3, 3, 7, 12, 3, 3]);
    vertices(&mut bytes, 7);
    bytes.extend(
        [0u16, 1, 2, 0, 2, 1, 0, 2, 1, 0, 1, 2]
            .into_iter()
            .flat_map(u16::to_le_bytes),
    );
    for (fields, must_continue) in [([3, 1, 1, -4, 2], 0), ([3, 1, 2, 1, 1], 73), ([3, 1, 1, 2, 1], 0)] {
        put_i32(&mut bytes, fields);
        bytes.extend([must_continue, 27, 88, 255]);
    }
    put_i32(&mut bytes, [4, 8, 10, 2]);
    put_f32(&mut bytes, [1.0]);
    put_i32(&mut bytes, [7]);
    put_f32(&mut bytes, [5.0]);
    put_i32(&mut bytes, [3]);
    bytes
}

fn run(args: &[&str]) -> std::process::Output {
    Command::new(env!("CARGO_BIN_EXE_cs-convert"))
        .args(args)
        .output()
        .unwrap()
}

fn output_mesh(out: &Path, id: &str) -> MeshAsset {
    MeshAsset::from_slice(&fs::read(out.join("ko1534.base").join(id)).unwrap()).unwrap()
}

#[test]
fn mesh_t_conv_01_conv_002_plain_and_progressive_convert_and_inspect() {
    let temp = tempfile::tempdir().unwrap();
    let client = temp.path().join("client");
    let out = temp.path().join("out");
    fs::create_dir_all(client.join("Demo")).unwrap();
    let plain_path = client.join("Demo/Plane.N3Mesh");
    let progressive_path = client.join("Demo/Steps.N3PMesh");
    fs::write(&plain_path, plain(32_769)).unwrap();
    fs::write(&progressive_path, progressive()).unwrap();
    program::write_program(&client);

    let args = [
        "convert",
        "--client",
        client.to_str().unwrap(),
        "--out",
        out.to_str().unwrap(),
    ];
    let result = run(&[args.as_slice(), &["--all"]].concat());
    assert!(
        result.status.success(),
        "{}",
        String::from_utf8_lossy(&result.stderr)
    );

    let plain_asset = output_mesh(&out, "demo/plane.glb");
    let plain = mesh_support::primitive(&plain_asset);
    assert_eq!(plain.positions[0], [0.0, 2.0, 3.0]);
    assert_eq!(
        plain.normals.as_ref().unwrap()[..2],
        [[0.0, 0.0, 1.0], [0.0, 1.0, 0.0]]
    );
    assert_eq!(plain.normal_scales.as_ref().unwrap()[..2], [0.25, 0.0]);
    assert_eq!(plain.uv0.as_ref().unwrap()[0], [0.25, 0.75]);
    assert_eq!(plain.indices.to_u32()[..3], [0, 2, 1]);
    assert_eq!(plain.material, Some(0));
    assert_eq!(plain_asset.materials(), &[Material::default()]);
    assert!(plain.progressive.is_none());

    let progressive_asset = output_mesh(&out, "demo/steps.glb");
    let primitive = mesh_support::primitive(&progressive_asset);
    let details = primitive.progressive.as_ref().unwrap();
    assert_eq!(details.positions(), &[5, 7, 11]);
    assert_eq!(details.steps()[0].positions_start, 0);
    assert_eq!(details.steps()[1].vertices_added, 2);
    assert!(details.steps()[1].must_continue);
    assert_eq!(primitive.positions[6], [-6.0, 2.0, 3.0]);
    assert_eq!(details.lod()[1].vertex_count, 3);
    assert_eq!(details.lod()[1].distance_value, 5.0);
    let mut state = details.lowest();
    state.go_to(details, 4);
    assert_eq!(state.vertex_count(), 6);
    assert_eq!(state.active_indices(), &[0, 2, 1, 0, 1, 3, 0, 5, 2]);
    assert_eq!(progressive_asset.materials(), &[Material::default()]);

    let report: Value = serde_json::from_slice(&fs::read(out.join("report.json")).unwrap()).unwrap();
    // The synthetic program holds none of the game's own wording: every client program text falls back, each with
    // a warning naming the client programs. The two others are the meshes'; the synthetic client matches no version's
    // fingerprint, so a third says ko1534 was assumed (CONV-060). The `front.` message roles the client has no text
    // for are fallbacks too, listed without a warning (KOP-073, Q-1717, Q-1719). The client has no stock text table, so
    // the texts the profiles name are written empty under one line naming it (MAP-499A, Q-2120).
    let warnings = report["warnings"].as_array().unwrap();
    assert!(warnings.iter().any(|warning| warning["file"] == "data/texts_us.tbl"
        && warning["reason"]
            == "MAP-197, MAP-499A (Q-2120): the client has no stock text table under any tail; every text it binds is \
                empty"));
    let (program, meshes): (Vec<_>, Vec<_>) = warnings
        .iter()
        .filter(|warning| warning["class"] != "version" && warning["file"] != "data/texts_us.tbl")
        .partition(|warning| warning["file"] == "client programs");
    assert_eq!(report["versions"]["client_detected"], "unknown");
    assert_eq!(meshes.len(), 2, "{meshes:?}");
    assert_eq!(
        report["program_text"]["client"]["files_scanned"],
        json!(["knightonline.exe"])
    );
    let (front, programs): (Vec<_>, Vec<_>) = report["program_text"]["client"]["fallback"]
        .as_array()
        .unwrap()
        .iter()
        .map(|id| id.as_str().unwrap())
        .partition(|id| id.starts_with("front."));
    assert_eq!(program.len(), programs.len());
    // Q-1719: the logout countdown is bound to its stock text, so eight roles fall back.
    assert_eq!(front.len(), 8, "{front:?}");
    assert!(!front.contains(&"front.logout.countdown"), "{front:?}");
    assert_eq!(report["errors"], json!([]));
    assert_eq!(
        report["unused_files"],
        json!(["demo/plane.n3mesh", "demo/steps.n3pmesh"])
    );

    let result = run(&["inspect", plain_path.to_str().unwrap()]);
    assert!(result.status.success());
    let plain_json: Value = serde_json::from_slice(&result.stdout).unwrap();
    assert_eq!(plain_json["kind"], "n3mesh");
    assert_eq!(plain_json["vertices"][0]["position"], json!([0.0, 2.0, 3.0]));
    let result = run(&["inspect", progressive_path.to_str().unwrap()]);
    assert!(result.status.success());
    let progressive_json: Value = serde_json::from_slice(&result.stdout).unwrap();
    assert_eq!(progressive_json["kind"], "n3pmesh");
    assert_eq!(progressive_json["name"], "synthetic");
    assert_eq!(progressive_json["indices"][1], 1);
    assert_eq!(progressive_json["records"][0]["positions_start"], 0);
    assert_eq!(progressive_json["lod_table"][0]["vertex_count"], 7);

    let result = run(&[args.as_slice(), &["--only", "n3mesh,n3pmesh"]].concat());
    assert!(result.status.success());
    assert!(!out.join("ko1534.base/demo/plane.glb").exists());
    assert!(!out.join("ko1534.base/demo/steps.glb").exists());
}

struct SyntheticOwner;

impl Format for SyntheticOwner {
    type Data = ();
    const KIND: &'static str = "synthetic_owner";
    const EXTENSIONS: &'static [&'static str] = &["synthetic"];

    fn roots(&self, _: &cs_convert::index::ClientIndex) -> Vec<String> {
        vec!["root.synthetic".into()]
    }

    fn read(&self, _: cs_convert::index::DataFile) -> FormatResult<Parsed<()>> {
        Ok(Parsed {
            data: (),
            references: vec!["demo\\PLANE.n3mesh".into(), "DEMO\\Steps.n3pmesh".into()],
            known_defects: Vec::new(),
        })
    }

    fn convert(
        &self,
        _: &str,
        _: &(),
        context: &cs_convert::plugin::ConversionContext<'_>,
    ) -> FormatResult<Converted> {
        assert!(context.reference::<PlainMesh>("demo/plane.n3mesh").is_some());
        assert!(
            context
                .reference::<ProgressiveMesh>("demo/steps.n3pmesh")
                .is_some()
        );
        Ok(Converted::default())
    }

    fn inspect(&self, _: &()) -> FormatResult<Value> {
        Ok(Value::Null)
    }
}

#[test]
fn mesh_conv_012_reaches_meshes_through_owning_format_references() {
    let temp = tempfile::tempdir().unwrap();
    let client = temp.path().join("client");
    let out = temp.path().join("out");
    fs::create_dir_all(client.join("Demo")).unwrap();
    fs::write(client.join("root.synthetic"), []).unwrap();
    fs::write(client.join("Demo/Plane.N3Mesh"), plain(3)).unwrap();
    fs::write(client.join("Demo/Steps.N3PMesh"), progressive()).unwrap();
    fs::write(client.join("Demo/Unused.N3PMesh"), progressive()).unwrap();
    program::write_program(&client);
    let mut registry = Registry::default();
    registry.register(SyntheticOwner).unwrap();
    mesh::register(&mut registry).unwrap();
    let code = cs_convert::cli::run(
        &registry,
        [
            "cs-convert",
            "convert",
            "--client",
            client.to_str().unwrap(),
            "--out",
            out.to_str().unwrap(),
        ],
        &mut Vec::new(),
        &mut Vec::new(),
    );
    assert_eq!(code, 0);
    assert!(out.join("ko1534.base/demo/plane.glb").is_file());
    assert!(out.join("ko1534.base/demo/steps.glb").is_file());
    assert!(!out.join("ko1534.base/demo/unused.glb").exists());
}

#[test]
fn mesh_map_100_t_conv_03_target_count_and_distance_stepping_match_engine() {
    let source = ProgressiveMesh::from_slice(&progressive()).unwrap();
    let bytes = mesh::write_progressive(&source, &Material::default()).unwrap();
    let asset = MeshAsset::from_slice(&bytes).unwrap();
    mesh_support::compare(&source, &asset).unwrap();

    // At 1.5 the descending interval scales to a delta of -0.5.
    mesh_support::compare_distances(&source, &asset, [0.0, 1.0, 1.5, 3.0, 5.0, 6.0]).unwrap();

    let mut zero_steps = Vec::new();
    put_i32(&mut zero_steps, [-1, 0, 0, 3, 3, 3, 3]);
    vertices(&mut zero_steps, 3);
    zero_steps.extend(TRIANGLE.into_iter().flat_map(u16::to_le_bytes));
    put_i32(&mut zero_steps, [0]);
    let source = ProgressiveMesh::from_slice(&zero_steps).unwrap();
    let asset =
        MeshAsset::from_slice(&mesh::write_progressive(&source, &Material::default()).unwrap()).unwrap();
    mesh_support::compare(&source, &asset).unwrap();
    mesh_support::compare_distances(&source, &asset, [3.0]).unwrap();
}

#[test]
fn mesh_51a_readers_reject_invalid_lengths_counts_and_values() {
    let plain = plain(3);
    for size in 0..plain.len() {
        assert!(PlainMesh::from_slice(&plain[..size]).is_err());
    }
    let progressive = progressive();
    for size in 0..progressive.len() {
        assert!(ProgressiveMesh::from_slice(&progressive[..size]).is_err());
    }
    let changed = |bytes: &[u8], start: usize, value: i32| {
        let mut bytes = bytes.to_vec();
        bytes[start..start + 4].copy_from_slice(&value.to_le_bytes());
        bytes
    };
    assert!(PlainMesh::from_slice(&changed(&plain, 0, i32::MAX)).is_err());
    assert!(PlainMesh::from_slice(&changed(&plain, 0, -1)).is_err());
    assert!(PlainMesh::from_slice(&changed(&plain, 4, f32::NAN.to_bits() as i32)).is_err());
    assert!(PlainMesh::from_slice(&changed(&plain, 4 + 3 * 32, 2)).is_err());
    assert!(ProgressiveMesh::from_slice(&changed(&progressive, 0, 256)).is_err());
    assert!(ProgressiveMesh::from_slice(&changed(&progressive, 13, i32::MAX)).is_err());
    let records_start = 13 + 6 * 4 + 7 * 32 + 12 * 2;
    assert!(ProgressiveMesh::from_slice(&changed(&progressive, records_start + 12, i32::MAX)).is_err());
    assert!(ProgressiveMesh::from_slice(&changed(&progressive, records_start + 16, -1)).is_err());
    assert!(ProgressiveMesh::from_slice(&changed(&progressive, records_start + 3 * 24, 12)).is_err());
    let mut trailing = progressive;
    trailing.push(0);
    assert!(ProgressiveMesh::from_slice(&trailing).is_err());
}

#[test]
fn mesh_map_040_map_041_classic_materials_and_texture_ids_round_trip() {
    let mut bytes = Vec::new();
    put_f32(&mut bytes, [0.25; 17]);
    put_i32(&mut bytes, [2, 2, 0, 0x17d7, 5, 6]);
    assert_eq!(bytes.len(), StockMaterial::BYTE_LEN);
    let mut stock = StockMaterial::from_slice(&bytes).unwrap();
    let paths = [Some("Demo\\First.DXT"), None, Some("Demo/Last.TGA")];
    let shape = mesh::map_material(&stock, MaterialOwner::ShapePart, &paths, 12.0).unwrap();
    assert_eq!(shape.diffuse, [1.0; 4]);
    assert_eq!(shape.ambient, [0.5; 4]);
    assert_eq!(shape.specular, [0.0; 4]);
    assert_eq!(shape.emissive, [0.0; 4]);
    assert_eq!(shape.specular_power, 0.0);
    assert_eq!(shape.colour_op, ColourOp::Modulate);
    assert_eq!(
        shape.blend,
        Blend::Factors {
            src: BlendFactor::SrcAlpha,
            dst: BlendFactor::InvSrcAlpha
        }
    );
    assert!(shape.two_sided && !shape.fog && !shape.lit);
    assert!(!shape.depth_test && !shape.depth_write);
    assert_eq!(shape.sort_group, SortGroup::First);
    assert_eq!(shape.mip_filter, Some(MipFilter::Point));
    assert_eq!(shape.address, Some(Address::Clamp));
    assert_eq!(shape.alpha_source, AlphaSource::VertexTimesTexture);
    assert_eq!(shape.alpha_test, None);
    assert_eq!(
        shape.texture,
        TextureSource::Frames {
            fps: 12.0,
            frames: vec![
                Some("demo/first.ktx2".into()),
                None,
                Some("demo/last.ktx2".into())
            ],
        }
    );
    let geometry = PlainMesh::from_slice(&plain(3)).unwrap();
    let asset = MeshAsset::from_slice(&mesh::write_plain(&geometry, &shape).unwrap()).unwrap();
    assert_eq!(asset.materials(), &[shape]);

    stock.render_flags |= 0x800;
    let part = mesh::map_material(&stock, MaterialOwner::CharacterPartOrPlug, &paths[..1], 0.0).unwrap();
    assert_eq!(part.diffuse, stock.diffuse);
    assert_eq!(part.emissive, [0.0, 0.0, 0.0, stock.diffuse[3]]);
    assert_eq!(part.mip_filter, None);
    assert_eq!(part.address, None);
    assert!(part.depth_test && part.depth_write);
    assert_eq!(part.sort_group, SortGroup::Normal);
    assert_eq!(part.colour_op, ColourOp::Modulate);
    let stage = part.texture2.unwrap();
    assert_eq!(stage.texture, "demo/first.ktx2");
    assert_eq!(stage.mode, Texture2Mode::Modulate2x);
    assert_eq!(stage.uv, Texture2Uv::Reflection);

    stock.render_flags = 0;
    let opaque = mesh::map_material(&stock, MaterialOwner::ShapePart, &paths[..1], 0.0).unwrap();
    assert_eq!(opaque.colour_op, ColourOp::Texture);
    assert_eq!(opaque.emissive, stock.emissive);
    stock.colour_arg1 = 0;
    let opaque = mesh::map_material(&stock, MaterialOwner::ShapePart, &[Some("")], 0.0).unwrap();
    assert_eq!(opaque.colour_op, ColourOp::Diffuse);
    assert_eq!(opaque.texture, TextureSource::None);

    for ([op, arg1, arg2], expected) in [
        ([0, 0, 0], ColourOp::Diffuse),
        ([1, 0, 2], ColourOp::Diffuse),
        ([2, 0, 2], ColourOp::Diffuse),
        ([2, 2, 0], ColourOp::Texture),
        ([3, 0, 2], ColourOp::Texture),
        ([4, 0, 2], ColourOp::Modulate),
        ([4, 1, 2], ColourOp::Modulate),
        ([4, 2, 2], ColourOp::TextureSquared),
        ([4, 3, 2], ColourOp::Texture),
        ([5, 0, 2], ColourOp::Modulate2x),
        ([7, 0, 2], ColourOp::Add),
        ([8, 0, 2], ColourOp::AddSigned),
        ([18, 0, 2], ColourOp::Add),
        ([25, 2, 0], ColourOp::ModulateAdd),
        ([25, 0, 2], ColourOp::Modulate),
        ([4, 2, 0], ColourOp::Modulate),
        ([99, 0, 2], ColourOp::Modulate),
    ] {
        stock.colour_op = op;
        stock.colour_arg1 = arg1;
        stock.colour_arg2 = arg2;
        let material = mesh::map_material(&stock, MaterialOwner::ShapePart, &paths[..1], 0.0).unwrap();
        let asset = MeshAsset::from_slice(&mesh::write_plain(&geometry, &material).unwrap()).unwrap();
        assert_eq!(asset.materials()[0].colour_op, expected, "operation {op}");
    }
}
