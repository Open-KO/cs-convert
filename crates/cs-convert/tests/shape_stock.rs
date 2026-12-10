use cs_convert::verify::shape as shape_support;

use std::{
    collections::BTreeMap,
    env, fs,
    path::{Path, PathBuf},
    process::Command,
};

use cs_convert::{asset::Target, collision, index::ClientIndex};
use cs_formats::{mesh::collision::CollisionAsset, shape::ShapeAsset};
use ko_formats::{n3shape::Shape, n3vmesh::CollisionMesh};

fn outputs(root: &Path, prefix: &Path, files: &mut BTreeMap<PathBuf, Vec<u8>>) {
    for entry in fs::read_dir(root.join(prefix)).unwrap() {
        let entry = entry.unwrap();
        let path = prefix.join(entry.file_name());
        if entry.file_type().unwrap().is_dir() {
            outputs(root, &path, files);
        } else {
            files.insert(path, fs::read(entry.path()).unwrap());
        }
    }
}

#[test]
fn shape_and_collision_stock_readers_and_t_conv_01_map_101() {
    let Some(client) = env::var_os("CS_KO_CLIENT_DIR") else {
        println!("SKIPPED stock shape and collision acceptance (CS_KO_CLIENT_DIR unset)");
        return;
    };
    let client = Path::new(&client);
    let index = ClientIndex::build(client).unwrap();
    let mut shapes = Vec::new();
    let mut collisions = Vec::new();
    for file in index.files() {
        let key = file.key();
        if key.ends_with(".n3shape") {
            shapes.push((
                key,
                Shape::read(index.open(key).unwrap()).expect("stock shape reader rejected an input"),
            ));
        } else if key.ends_with(".n3vmesh") {
            CollisionMesh::read(index.open(key).unwrap()).expect("stock collision reader rejected an input");
            collisions.push(key);
        }
    }
    assert!(!shapes.is_empty());
    assert!(!collisions.is_empty());
    println!(
        "PASSED stock readers ({} shapes, {} collision meshes)",
        shapes.len(),
        collisions.len()
    );

    let out = tempfile::tempdir().unwrap();
    let convert = |jobs| {
        let result = Command::new(env!("CARGO_BIN_EXE_cs-convert"))
            .args(["convert", "--client"])
            .arg(client)
            .arg("--out")
            .arg(out.path())
            .args(["--jobs", jobs, "--all", "--only", "n3shape,n3vmesh"])
            .output()
            .unwrap();
        assert!(result.status.success(), "stock conversion returned a failure");
        let mut files = BTreeMap::new();
        outputs(out.path(), Path::new(""), &mut files);
        files
    };
    let first = convert("1");
    let second = convert("4");
    assert!(first == second, "stock output changed with the worker count");
    let report: serde_json::Value = serde_json::from_slice(&first[Path::new("report.json")]).unwrap();
    for (kind, expected) in [("n3shape", shapes.len()), ("n3vmesh", collisions.len())] {
        let counts = &report["kinds"][kind];
        assert_eq!(counts["found"], expected);
        assert_eq!(counts["converted"], expected);
        assert_eq!(counts["skipped"], 0);
        assert_eq!(counts["failed"], 0);
    }
    let package = Path::new("ko1534.base");
    let bytes_for = |source, target: Target| {
        let asset = target
            .asset_id(source)
            .expect("stock source name cannot produce an asset ID");
        first
            .get(&package.join(asset.as_str()))
            .expect("stock asset was not written")
    };
    for key in &collisions {
        let id = collision::asset_id(&index, key).unwrap();
        CollisionAsset::from_slice(&first[&package.join(id.as_str())])
            .expect("stock collision output failed validation");
    }
    println!(
        "PASSED {} stock collision meshes, byte-identical across runs",
        collisions.len()
    );
    let mut passed = 0;
    let mut progressive_parts = 0;
    for (key, shape) in &shapes {
        let output = ShapeAsset::from_slice(bytes_for(key, Target::Shape))
            .expect("stock shape output failed validation");
        progressive_parts += output
            .parts()
            .iter()
            .filter(|part| {
                output.mesh_asset().meshes()[part.mesh]
                    .primitives
                    .iter()
                    .any(|primitive| primitive.progressive.is_some())
            })
            .count();
        if shape_support::matrix_check(shape, &output) {
            passed += 1;
        }
    }
    assert!(
        progressive_parts > 0,
        "no progressive geometry reached stock shape assets"
    );
    assert_eq!(passed, shapes.len(), "number of shapes passing MAP-101");
    println!(
        "PASSED {} stock shapes validated and passed MAP-101, byte-identical across runs",
        shapes.len()
    );
}
