//! T-CONV-16 (CONV-072 to CONV-075), the stock half: the 1534 client in `CS_KO_CLIENT_DIR` with the 1.298 client in
//! `CS_KO_CLIENT_1298_DIR` as its front end and HUD converts with no error; every window the 1.298-only conversion
//! registers is the look's, every other is 1534's, and the report lists both and every prefixed ID. Skipped with a
//! notice when either variable is unset. Prints only counts.

use std::{collections::BTreeSet, env, fs, path::Path, process::Command};

use serde_json::Value;

const CONVERT: &str = env!("CARGO_BIN_EXE_cs-convert");

fn output_folder() -> tempfile::TempDir {
    let target = env::var_os("CS_CONVERT_TEST_OUTPUT").map_or_else(
        || Path::new(env!("CARGO_MANIFEST_DIR")).join("../../target"),
        std::path::PathBuf::from,
    );
    fs::create_dir_all(&target).unwrap();
    tempfile::tempdir_in(target).unwrap()
}

fn windows(out: &Path) -> BTreeSet<String> {
    let text = fs::read_to_string(out.join("ko1534.base/profile/ui/windows.toml")).unwrap();
    let registry: toml::Table = toml::from_str(&text).unwrap();
    registry.keys().cloned().collect()
}

#[test]
fn t_conv_16_a_ko1298_look_over_the_ko1534_client() {
    let (Some(base), Some(look)) = (
        env::var_os("CS_KO_CLIENT_DIR"),
        env::var_os("CS_KO_CLIENT_1298_DIR"),
    ) else {
        println!("SKIPPED T-CONV-16, stock half (CS_KO_CLIENT_DIR or CS_KO_CLIENT_1298_DIR unset)");
        return;
    };
    let temporary = output_folder();
    let (alone, merged) = (temporary.path().join("alone"), temporary.path().join("merged"));
    let status = Command::new(CONVERT)
        .args(["convert", "--client"])
        .arg(&look)
        .arg("--out")
        .arg(&alone)
        .status()
        .unwrap();
    assert!(status.code().is_some_and(|code| code < 2), "{status:?}");
    let status = Command::new(CONVERT)
        .args(["convert", "--client"])
        .arg(&base)
        .arg("--front-end-client")
        .arg(&look)
        .arg("--hud-client")
        .arg(&look)
        .arg("--out")
        .arg(&merged)
        .status()
        .unwrap();
    let report: Value = serde_json::from_slice(&fs::read(merged.join("report.json")).unwrap()).unwrap();
    let errors = report["errors"].as_array().unwrap();
    let section = &report["look"];
    let sources = section["windows"].as_object().unwrap();
    let prefixed = section["prefixed"].as_object().map_or(0, serde_json::Map::len);
    println!(
        "T-CONV-16: exit {:?}, {} errors, {} windows ({} the look's), {prefixed} prefixed",
        status.code(),
        errors.len(),
        sources.len(),
        sources.values().filter(|source| *source == "look").count()
    );
    let files: Vec<_> = errors.iter().map(|error| &error["file"]).collect();
    assert!(errors.is_empty(), "files with errors: {files:?}");
    assert_eq!(status.code(), Some(0));

    // CONV-075: the versions each layer took, the base's staying the package's.
    assert_eq!(report["versions"]["client"], "ko1534");
    assert_eq!(report["versions"]["look"]["front_end"], "ko1298");
    assert_eq!(report["versions"]["look"]["hud"], "ko1298");
    // CONV-073: each window the 1.298-only conversion registers is the look's; every other is the base's.
    let look_windows = windows(&alone);
    assert_eq!(windows(&merged), sources.keys().cloned().collect());
    for (window, source) in sources {
        let expected = if look_windows.contains(window) {
            "look"
        } else {
            "base"
        };
        assert_eq!(source, expected, "{window}");
    }
    // Every prefixed ID is in the package, under `ko1298/`, and names the look's ID it stands for.
    for (id, original) in section["prefixed"].as_object().into_iter().flatten() {
        assert_eq!(id.strip_prefix("ko1298/"), original.as_str(), "{id}");
        assert!(merged.join("ko1534.base").join(id).is_file(), "{id}");
    }
}
