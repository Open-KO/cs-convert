use std::{collections::BTreeMap, env, fs, path::Path, process::Command};

use cs_convert::index::{ClientIndex, FileClass};
use cs_formats::texture;
use serde_json::Value;

#[test]
fn texture_t_conv_01_02_all_stock_textures_validate_and_repeat_byte_for_byte() {
    let Some(root) = env::var_os("CS_KO_CLIENT_DIR") else {
        println!(
            "SKIPPED texture_t_conv_01_02_all_stock_textures_validate_and_repeat_byte_for_byte (CS_KO_CLIENT_DIR unset)"
        );
        return;
    };
    let root = Path::new(&root);
    let index = ClientIndex::build(root).expect("stock client indexes");
    let mut inputs: BTreeMap<&str, usize> = BTreeMap::new();
    for file in index.files().filter(|file| file.class() == FileClass::Data) {
        if let Some((_, ext @ ("dxt" | "gtt" | "bmp" | "tga"))) = file.key().rsplit_once('.') {
            *inputs.entry(ext).or_default() += 1;
        }
    }

    let temp = tempfile::tempdir().expect("temporary texture output");
    let first = temp.path().join("one-job");
    let second = temp.path().join("eight-jobs");
    let report = run(root, &first, "1");
    let repeated_report = run(root, &second, "8");
    assert!(report == repeated_report, "stock texture reports differ");

    let data: Value = serde_json::from_slice(&report).expect("stock texture report JSON");
    let counts = &data["kinds"]["texture"];
    let warnings = data["warnings"].as_array().unwrap();
    let errors = data["errors"].as_array().unwrap();
    assert!(errors.is_empty(), "{} stock texture failures", errors.len());
    assert!(
        warnings.iter().all(|warning| {
            warning["class"] == "known_defect"
                && warning["reason"]
                    .as_str()
                    .is_some_and(|reason| reason.starts_with("MAP-024:"))
        }),
        "unexpected warnings in stock texture report"
    );
    assert!(!warnings.is_empty(), "stock texture defects were not reported");
    let found = inputs.values().sum::<usize>();
    let omitted = data["helper_omitted"]
        .as_array()
        .unwrap()
        .iter()
        .filter_map(Value::as_str)
        .filter(|path| path.ends_with(".dxt"))
        .collect::<Vec<_>>();
    assert_eq!(omitted.len(), 1, "MAP-700 omits CmdList_dxt_us");
    assert!(omitted[0].ends_with("/cmdlist_dxt_us.dxt"));
    let skipped = warnings.len() + omitted.len();
    assert_eq!(counts["found"], found);
    assert_eq!(counts["converted"], found - skipped);
    assert_eq!(counts["skipped"], skipped);
    assert_eq!(counts["failed"], 0);
    let validated = compare_packages(&first.join("ko1534.base"), &second.join("ko1534.base"));
    assert!(validated >= found - skipped);
    let naming_deviations: usize = data["deviations"]
        .as_array()
        .unwrap()
        .iter()
        .filter(|deviation| deviation["requirement"] == "MAP-001")
        .map(|deviation| deviation["files"].as_array().unwrap().len())
        .sum();

    println!(
        "PASSED stock texture acceptance ({inputs:?}, {found} sources, {} converted, {} skipped,          {} failed, {validated} validated KTX2 assets, {naming_deviations} naming deviations, byte-identical across jobs)",
        counts["converted"], counts["skipped"], counts["failed"],
    );
}

fn run(client: &Path, out: &Path, jobs: &str) -> Vec<u8> {
    let result = Command::new(env!("CARGO_BIN_EXE_cs-convert"))
        .args(["convert", "--client"])
        .arg(client)
        .arg("--out")
        .arg(out)
        .args(["--all", "--only", "texture", "--jobs", jobs])
        .output()
        .expect("run stock texture converter");
    // Keep paths and source details out of test output, including on failure.
    let report = fs::read(out.join("report.json")).expect("stock texture report written");
    if !result.status.success() {
        let data: Value = serde_json::from_slice(&report).expect("stock texture report JSON");
        panic!(
            "stock texture conversion failed with counts {}",
            data["kinds"]["texture"]
        );
    }
    report
}

fn compare_packages(first: &Path, second: &Path) -> usize {
    let mut pending = vec![(first.to_path_buf(), second.to_path_buf())];
    let mut validated = 0;
    while let Some((left, right)) = pending.pop() {
        let entries = fs::read_dir(&left).expect("read first texture output");
        assert_eq!(
            entries.count(),
            fs::read_dir(&right).expect("read second texture output").count()
        );
        for entry in fs::read_dir(&left).unwrap() {
            let entry = entry.expect("read texture output entry");
            let path = entry.path();
            let other = right.join(entry.file_name());
            if entry.file_type().unwrap().is_dir() {
                pending.push((path, other));
                continue;
            }
            let data = fs::read(&path).expect("read first asset");
            let repeated_data = fs::read(&other).expect("read second asset");
            assert!(data == repeated_data, "stock package bytes differ");
            if path.extension().is_some_and(|extension| extension == "ktx2") {
                assert!(texture::validate(&data).is_ok(), "stock KTX2 validation failed");
                validated += 1;
                // T-CONV-05 (MAP-020, Q-1211): the converted X8R8G8B8 and R8G8B8 textures, B8G8R8A8 marked
                // opaque, have alpha 255 in every texel of every level.
                let parsed = texture::read(&data).expect("stock KTX2 reads");
                let info = parsed.info();
                if info.payload == texture::Payload::Native(texture::PixelFormat::Bgra8)
                    && info.metadata.alpha == Some(texture::AlphaHint::Opaque)
                {
                    assert!(
                        parsed.levels().iter().all(|level| level
                            .stored_bytes
                            .as_chunks::<4>()
                            .0
                            .iter()
                            .all(|texel| texel[3] == 255)),
                        "an opaque B8G8R8A8 texture has alpha below 255"
                    );
                }
            }
        }
    }
    validated
}
