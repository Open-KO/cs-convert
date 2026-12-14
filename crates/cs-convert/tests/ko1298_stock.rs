//! T-CONV-12 (CONV-060 to CONV-064): the 1.298 client in `CS_KO_CLIENT_1298_DIR` converts with no error. Skipped
//! with a notice when the variable is unset. Prints only counts.

mod pack_support;

use std::{
    env, fs,
    path::{Path, PathBuf},
    process::Command,
};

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

#[test]
fn t_conv_12_ko1298_client_converts() {
    let Some(client) = env::var_os("CS_KO_CLIENT_1298_DIR") else {
        println!("SKIPPED T-CONV-12, client half (CS_KO_CLIENT_1298_DIR unset)");
        return;
    };
    let temporary = output_folder();
    let out = temporary.path().join("out");
    let status = Command::new(CONVERT)
        .arg("convert")
        .arg("--client")
        .arg(&client)
        .arg("--out")
        .arg(&out)
        .output()
        .unwrap()
        .status;
    let report: Value = serde_json::from_slice(&fs::read(out.join("report.json")).unwrap()).unwrap();
    let errors = report["errors"].as_array().unwrap();
    let warnings = report["warnings"].as_array().unwrap();
    println!(
        "T-CONV-12: exit {:?}, {} errors, {} warnings, zones {}",
        status.code(),
        errors.len(),
        warnings.len(),
        report["zones"]
    );
    let files: Vec<_> = errors.iter().map(|error| &error["file"]).collect();
    assert!(errors.is_empty(), "files with errors: {files:?}");
    assert_eq!(status.code(), Some(0));

    // CONV-060: detected and recorded.
    assert_eq!(report["versions"]["client"], "ko1298");
    assert_eq!(report["versions"]["client_detected"], "ko1298");
    // CONV-063: the known defects are warnings.
    assert!(
        warnings
            .iter()
            .any(|warning| warning["file"] == "fx/ice_target1_1.fxb" && warning["class"] == "known_defect")
    );
    // CONV-063: of each music pair the sound table names the `.mp3`; the `.wav` is unused.
    let unused = report["unused_files"].as_array().unwrap();
    for stem in ["bgm_co_town", "bgm_el_battle", "bgm_ka_battle"] {
        assert!(
            unused.iter().any(|file| file == &format!("snd/{stem}.wav")),
            "{stem}"
        );
        assert!(
            !unused.iter().any(|file| file == &format!("snd/{stem}.mp3")),
            "{stem}"
        );
    }
    // Zones, the UI table, items, skills and quest talk convert.
    assert!(report["zones"]["emitted_rows"].as_u64().unwrap() > 0);
    for table in [
        "ko/uis",
        "ko/item_org",
        "ko/skill_magic_main",
        "ko/quest_talk",
        "ko/zones",
    ] {
        assert!(
            report["raw_tables"][table]["rows"].as_u64().unwrap() > 0,
            "{table}"
        );
    }
}

/// T-CONV-12's server half: `convert` with the 1.298 server backup, its folder (`CS_KO_SERVER_1298_DIR`) as the
/// stock server's, with its `Map` folder (SVD-140). Prints only counts.
#[test]
fn t_conv_12_ko1298_server_converts() {
    let (Some(client), Some(server)) = (
        env::var_os("CS_KO_CLIENT_1298_DIR"),
        env::var_os("CS_KO_SERVER_1298_DIR"),
    ) else {
        println!("SKIPPED T-CONV-12, server half (CS_KO_CLIENT_1298_DIR or CS_KO_SERVER_1298_DIR unset)");
        return;
    };
    let temporary = output_folder();
    let out = temporary.path().join("out");
    let status = Command::new(CONVERT)
        .arg("convert")
        .arg("--client")
        .arg(&client)
        .arg("--server")
        .arg(&server)
        .arg("--out")
        .arg(&out)
        .output()
        .unwrap()
        .status;
    let report: Value = serde_json::from_slice(&fs::read(out.join("report.json")).unwrap()).unwrap();
    let errors = report["errors"].as_array().unwrap();
    let backup = &report["server_backup"];
    let tables = backup["tables"].as_array().unwrap();
    let table = |name: &str| tables.iter().find(|table| table["name"] == name).unwrap();
    println!(
        "T-CONV-12 server: exit {:?}, {} errors, {} warnings, {} server findings, blocks skipped {}, ITEM upgraded \
         pages {}, K_NPCPOS rows left out {}",
        status.code(),
        errors.len(),
        report["warnings"].as_array().unwrap().len(),
        report["server"]["findings"].as_array().unwrap().len(),
        backup["skipped_blocks"]["count"],
        table("ITEM")["upgraded_pages"],
        table("K_NPCPOS")["rows_failed"],
    );
    let files: Vec<_> = errors.iter().map(|error| &error["file"]).collect();
    assert!(errors.is_empty(), "files with errors: {files:?}");
    assert_eq!(status.code(), Some(0));
    // CONV-060, CONV-064: both sources are ko1298.
    assert_eq!(report["versions"]["client"], "ko1298");
    assert_eq!(report["versions"]["server_detected"], "ko1298");
    // SVD-143, SVD-144: skipped blocks, upgraded pages and rows left out are reported.
    assert!(backup["skipped_blocks"]["count"].as_u64().unwrap() > 0);
    assert!(table("ITEM")["upgraded_pages"].as_u64().unwrap() > 0);
    assert!(table("K_NPCPOS")["rows_read"].as_u64().unwrap() > 0);
    // SVD-142: player tables are listed, never read.
    assert!(tables.iter().any(|table| table["status"] == "personal"));
    assert!(
        tables
            .iter()
            .filter(|table| table["status"] == "personal")
            .all(|table| table["rows_read"].is_null())
    );
}

/// T-CONV-12's package check (CONV-062, Q-1836): the 1.298 client and server convert into a package that packs and
/// passes the engine's content check (`cs-server check-content`, TST-041) with no error. Needs the `cs-server` of the
/// engine the converter is pinned to in `CS_CONVERT_TEST_CS_SERVER`; packs with the pinned `cs-pack`
/// (`CS_C1_PACK_BIN`, else `pack_support::pinned_pack`). Prints only counts.
#[test]
fn t_conv_12_ko1298_package_passes_the_content_check() {
    let (Some(client), Some(server), Some(check)) = (
        env::var_os("CS_KO_CLIENT_1298_DIR"),
        env::var_os("CS_KO_SERVER_1298_DIR"),
        env::var_os("CS_CONVERT_TEST_CS_SERVER").filter(|value| !value.is_empty()),
    ) else {
        println!(
            "SKIPPED T-CONV-12, content check (CS_KO_CLIENT_1298_DIR, CS_KO_SERVER_1298_DIR or CS_CONVERT_TEST_CS_SERVER \
             unset)"
        );
        return;
    };
    let temporary = output_folder();
    let out = temporary.path().join("out");
    let status = Command::new(CONVERT)
        .arg("convert")
        .arg("--client")
        .arg(&client)
        .arg("--server")
        .arg(&server)
        .arg("--all")
        .arg("--out")
        .arg(&out)
        .output()
        .unwrap()
        .status;
    assert_eq!(status.code(), Some(0));
    let report: Value = serde_json::from_slice(&fs::read(out.join("report.json")).unwrap()).unwrap();
    // CONV-062: the HUD changes are listed in the report.
    let versions = &report["versions"];
    for list in [
        "windows_absent",
        "controls_off",
        "features_off",
        "effects_dropped",
    ] {
        assert!(!versions[list].is_null(), "{list}");
    }

    let pack = env::var_os("CS_C1_PACK_BIN").map_or_else(
        || {
            pack_support::pinned_pack(
                &Path::new(env!("CARGO_MANIFEST_DIR"))
                    .join("../..")
                    .canonicalize()
                    .unwrap(),
            )
        },
        PathBuf::from,
    );
    let store = temporary.path().join("store");
    let run = |command: &mut Command| {
        let output = command.output().unwrap();
        assert!(
            output.status.success(),
            "{}",
            String::from_utf8_lossy(&output.stderr)
        );
        output
    };
    run(Command::new(&pack)
        .arg("build")
        .arg(out.join("ko1534.base"))
        .arg("--out")
        .arg(&store));
    run(Command::new(&pack)
        .args([
            "release",
            "--realm",
            "ko1534",
            "--channel",
            "live",
            "--number",
            "1",
            "--created",
            "2000-01-01T00:00:00Z",
            "--package",
            concat!("ko1534.base@", env!("CARGO_PKG_VERSION")),
            "--out",
        ])
        .arg(&store));
    let output = Command::new(check)
        .arg("check-content")
        .arg("--path")
        .arg(&store)
        .args(["--realm", "ko1534", "--channel", "live"])
        .output()
        .unwrap();
    let printed = String::from_utf8_lossy(&output.stdout);
    let count = |prefix: &str| printed.lines().filter(|line| line.starts_with(prefix)).count();
    println!(
        "T-CONV-12 content check: exit {:?}, {} errors, {} warnings, {} windows left out",
        output.status.code(),
        count("ERROR"),
        count("WARN"),
        versions["windows_absent"].as_array().map_or(0, Vec::len),
    );
    assert_eq!(count("ERROR"), 0);
    assert!(output.status.success());
}
