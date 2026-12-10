use cs_convert::verify::progressive as mesh_support;

use std::{
    collections::BTreeMap,
    env, fs,
    io::{self, Write},
    path::{Path, PathBuf},
    process::Command,
};

use cs_convert::{asset::Target, index::ClientIndex};
use cs_formats::mesh::MeshAsset;
use ko_formats::meshes::n3pmesh::ProgressiveMesh;
use serde_json::Value;

#[test]
fn mesh_stock_t_conv_01_02_03_convert_validate_repeat_and_compare() {
    let Some(client) = env::var_os("CS_KO_CLIENT_DIR") else {
        writeln!(
            io::stdout().lock(),
            "SKIPPED mesh_stock_t_conv_01_02_03 (CS_KO_CLIENT_DIR unset)"
        )
        .unwrap();
        return;
    };
    let client = Path::new(&client);
    let outputs = tempfile::tempdir().unwrap();
    let first = outputs.path().join("first");
    let second = outputs.path().join("second");
    let first_ok = convert(client, &first, "1");
    let second_ok = convert(client, &second, "8");

    let index = ClientIndex::build(client).unwrap_or_else(|_| panic!("could not index stock assets"));
    let mut counts = BTreeMap::from([("n3mesh", 0usize), ("n3pmesh", 0usize)]);
    let mut failures = BTreeMap::new();
    let mut warnings_expected = 0;
    let mut map_100_passes = 0;
    let mut distance_midpoints = 0;
    let mut distance_meshes_without_intervals = 0;
    let mut distance_meshes = 0;
    for file in index.files() {
        let key = file.key();
        let Some((_, suffix)) = key.rsplit_once('.') else {
            continue;
        };
        let Some(count) = counts.get_mut(suffix) else {
            continue;
        };
        *count += 1;

        let Ok(id) = Target::Mesh.asset_id(key) else {
            *failures
                .entry("stock path could not map to an asset ID")
                .or_insert(0) += 1;
            continue;
        };
        let Ok(bytes) = fs::read(first.join("ko1534.base").join(id.as_str())) else {
            *failures.entry("expected GLB could not be read").or_insert(0) += 1;
            continue;
        };
        let Ok(asset) = MeshAsset::from_slice(&bytes) else {
            *failures
                .entry("engine failed to validate an emitted GLB")
                .or_insert(0) += 1;
            continue;
        };
        if suffix != "n3pmesh" {
            continue;
        }
        let Ok(file) = index.open(key) else {
            *failures
                .entry("progressive source could not be opened")
                .or_insert(0) += 1;
            continue;
        };
        let Ok(source) = ProgressiveMesh::read(file) else {
            *failures.entry("progressive source failed to parse").or_insert(0) += 1;
            continue;
        };
        warnings_expected += usize::from(source.negative_positions_starts != 0);
        match mesh_support::compare(&source, &asset) {
            Ok(()) => map_100_passes += 1,
            Err(reason) => *failures.entry(reason).or_insert(0) += 1,
        }
        let midpoints = source
            .lod
            .array_windows()
            .map(|[lower, upper]| (lower.distance_value + upper.distance_value) / 2.0);
        let midpoint_count = midpoints.len();
        // A mesh with no interval still exercises the distance selector.
        let fallback =
            (midpoint_count == 0).then(|| source.lod.first().map_or(0.0, |entry| entry.distance_value));
        match mesh_support::compare_distances(&source, &asset, midpoints.chain(fallback)) {
            Ok(()) => {
                distance_midpoints += midpoint_count;
                distance_meshes_without_intervals += usize::from(fallback.is_some());
                distance_meshes += 1;
            }
            Err(reason) => *failures.entry(reason).or_insert(0) += 1,
        }
    }

    let report: Value = serde_json::from_slice(&fs::read(first.join("report.json")).unwrap()).unwrap();
    for (kind, count) in &counts {
        assert_eq!(report["kinds"][kind]["found"].as_u64(), Some(*count as u64));
        assert_eq!(report["kinds"][kind]["converted"].as_u64(), Some(*count as u64));
    }
    assert_eq!(report["warnings"].as_array().unwrap().len(), warnings_expected);
    assert!(report["warnings"].as_array().unwrap().iter().all(|warning| {
        warning["class"] == "known_defect"
            && warning["reason"].as_str().is_some_and(|reason| {
                reason.contains("negative progressive positions_start fields set to zero")
            })
    }));
    assert!(first_ok && second_ok, "at least one stock conversion run failed");
    assert!(
        counts.values().all(|&count| count > 0),
        "stock mesh inputs missing"
    );
    assert!(
        failures.is_empty(),
        "stock mesh comparison failures by check kind {failures:?}"
    );

    let first_files = regular_files(&first);
    let second_files = regular_files(&second);
    assert!(
        first_files == second_files,
        "stock output file sets differ across job counts"
    );
    let differing = first_files
        .iter()
        .filter(|path| fs::read(first.join(path)).unwrap() != fs::read(second.join(path)).unwrap())
        .count();
    assert_eq!(
        differing, 0,
        "stock output contains byte differences across job counts"
    );
    assert_eq!(map_100_passes, counts["n3pmesh"]);
    assert_eq!(distance_meshes, counts["n3pmesh"]);
    println!(
        "PASSED mesh_stock_t_conv_01_02_03 ({} plain and {} progressive, {warnings_expected} known-defect files, {map_100_passes} MAP-100 target-count meshes)",
        counts["n3mesh"], counts["n3pmesh"],
    );
    println!(
        "PASSED MAP-100 distance selection and stepping ({distance_midpoints} interval midpoints, {distance_meshes_without_intervals} fallback samples, {distance_meshes} meshes)"
    );
}

fn convert(client: &Path, out: &Path, jobs: &str) -> bool {
    Command::new(env!("CARGO_BIN_EXE_cs-convert"))
        .args(["convert", "--client"])
        .arg(client)
        .arg("--out")
        .arg(out)
        .args(["--only", "n3mesh,n3pmesh", "--all", "--jobs", jobs])
        .output()
        .expect("could not run converter")
        .status
        .success()
}

fn regular_files(root: &Path) -> Vec<PathBuf> {
    let mut dirs = vec![root.to_owned()];
    let mut files = Vec::new();
    while let Some(dir) = dirs.pop() {
        for entry in fs::read_dir(dir).unwrap() {
            let entry = entry.unwrap();
            let path = entry.path();
            if entry.file_type().unwrap().is_dir() {
                dirs.push(path);
            } else {
                files.push(path.strip_prefix(root).unwrap().to_owned());
            }
        }
    }
    files.sort();
    files
}
