#[path = "common/program.rs"]
mod program;
use std::{fs, path::Path};

use cs_convert::{collision::CollisionFormat, plugin::Registry};
use cs_formats::mesh::collision::{CollisionAsset, CollisionKind};
use ko_formats::n3vmesh::CollisionMesh;
use serde_json::Value;

fn fixture(indices: &[u16]) -> Vec<u8> {
    let mut bytes = Vec::from(0i32.to_le_bytes());
    bytes.extend(3i32.to_le_bytes());
    bytes.extend(
        [0.0f32, 0.0, 2.0, 1.0, 0.0, 2.0, 0.0, 1.0, 2.0]
            .into_iter()
            .flat_map(f32::to_le_bytes),
    );
    bytes.extend((indices.len() as i32).to_le_bytes());
    bytes.extend(indices.iter().copied().flat_map(u16::to_le_bytes));
    bytes
}

#[test]
fn collision_t_conv_01_and_conv_002_both_triangle_encodings_validate() {
    let client = tempfile::tempdir().unwrap();
    let out = tempfile::tempdir().unwrap();
    let mut registry = Registry::default();
    registry.register(CollisionFormat).unwrap();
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
    for (file, indices) in [("explicit", &[2, 0, 1][..]), ("implicit", &[][..])] {
        let input = client.path().join(format!("{file}.n3vmesh"));
        fs::write(&input, fixture(indices)).unwrap();
        let stdout = run(vec!["cs-convert", "inspect", input.to_str().unwrap()]);
        let inspection: Value = serde_json::from_slice(&stdout).unwrap();
        assert_eq!(inspection["positions"][0][2], 2.0);
        assert_eq!(inspection["index_count"], indices.len());
    }
    program::write_program(client.path());
    let args = vec![
        "cs-convert",
        "convert",
        "--client",
        client.path().to_str().unwrap(),
        "--out",
        out.path().to_str().unwrap(),
    ];
    run(args.clone());
    let package = out.path().join("ko1534.base");
    assert!(!package.join("implicit.glb").exists());
    run(args.into_iter().chain(["--all", "--only", "n3vmesh"]).collect());
    assert_mesh(&package, "implicit", &[0, 2, 1]);
    assert_mesh(&package, "explicit", &[2, 1, 0]);
}

fn assert_mesh(package: &Path, file: &str, expected: &[u32]) {
    let output = fs::read(package.join(format!("{file}.glb"))).unwrap();
    let collision = CollisionAsset::from_slice(&output).unwrap();
    let mesh = collision.meshes().next().unwrap();
    assert_eq!(mesh.kind, CollisionKind::Solid);
    assert_eq!(mesh.geometry.primitives[0].indices.to_u32(), expected);
    assert_eq!(mesh.geometry.primitives[0].positions[0], [0.0, 0.0, -2.0]);
}

#[test]
fn collision_arch_121_rejects_truncation_and_invalid_indices() {
    let bytes = fixture(&[0, 1, 2]);
    for end in 0..bytes.len() {
        assert!(CollisionMesh::from_slice(&bytes[..end]).is_err());
    }
    assert!(CollisionMesh::from_slice(&fixture(&[0, 1, 3])).is_err());
    assert!(CollisionMesh::from_slice(&fixture(&[0, 1])).is_err());
    let mut oversized = bytes;
    oversized[..4].copy_from_slice(&256i32.to_le_bytes());
    assert!(CollisionMesh::from_slice(&oversized).unwrap().oversized_name);
}
