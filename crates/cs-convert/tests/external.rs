mod common;
mod zone_stock;

use std::{env, fs, path::Path, process::Command};

use cs_convert::index::ClientIndex;

const WORKSPACE_LOCK: &str = include_str!("../../../Cargo.lock");

fn main() {
    zone_stock::t_conv_02_51d_stock_files_and_verification();
    match env::var_os("CS_KO_CLIENT_DIR") {
        Some(root) => conv_010_real_client_index_reports_counts(Path::new(&root)),
        None => println!("SKIPPED conv_010_real_client_index_reports_counts (CS_KO_CLIENT_DIR unset)"),
    }
    match env::var_os("CS_CONVERT_TEST_ENGINE") {
        Some(engine) => t_conv_01_pinned_cs_pack_build_accepts_demo(Path::new(&engine)),
        None => {
            println!("SKIPPED t_conv_01_pinned_cs_pack_build_accepts_demo (CS_CONVERT_TEST_ENGINE unset)")
        }
    }
}

fn conv_010_real_client_index_reports_counts(root: &Path) {
    let index = ClientIndex::build(root).unwrap();
    let counts = index.counts();
    assert!(counts.data > 0);
    assert_eq!(
        counts.indexed,
        counts.data + counts.ignored + counts.executable_or_library
    );
    println!(
        "PASSED conv_010_real_client_index_reports_counts ({} indexed, {} data, {} ignored, {} executable/library)",
        counts.indexed, counts.data, counts.ignored, counts.executable_or_library,
    );
}

fn t_conv_01_pinned_cs_pack_build_accepts_demo(engine: &Path) {
    // The commit `Cargo.lock` resolved for the engine dependency (pinned by tag or revision).
    let lock: toml::Value = toml::from_str(WORKSPACE_LOCK).unwrap();
    let pinned = lock["package"]
        .as_array()
        .unwrap()
        .iter()
        .find(|package| package["name"].as_str() == Some("cs-pack-core"))
        .and_then(|package| package["source"].as_str())
        .and_then(|source| source.rsplit_once('#'))
        .map(|(_, commit)| commit)
        .expect("Cargo.lock names the engine commit");
    let engine = engine.canonicalize().unwrap();
    let rev = Command::new("git")
        .args(["rev-parse", "HEAD"])
        .current_dir(&engine)
        .output()
        .unwrap();
    assert!(rev.status.success());
    if env::var_os("CS_C1_PACK_BIN").is_some() {
        // An integration packer may include packaging fixes on top of the library pin.
        assert!(
            Command::new("git")
                .args(["merge-base", "--is-ancestor", pinned, "HEAD"])
                .current_dir(&engine)
                .status()
                .unwrap()
                .success()
        );
    } else {
        assert_eq!(String::from_utf8_lossy(&rev.stdout).trim(), pinned);
    }
    let temp = tempfile::tempdir().unwrap();
    let client = temp.path().join("client");
    let out = temp.path().join("out");
    common::files(
        &client,
        [
            ("DATA/Start.demo", "21\ncustom\nref Data\\Child.demo"),
            ("DATA/Child.demo", "22"),
        ],
    );
    common::write_program(&client);
    let (code, _, error) = common::invoke(&client, &out, &["--jobs", "8"]);
    assert_eq!(code, 0, "{error}");

    let mut command = if let Some(pack) = env::var_os("CS_C1_PACK_BIN") {
        Command::new(pack)
    } else {
        let cargo = env::var_os("CARGO").unwrap_or_else(|| "cargo".into());
        let mut command = Command::new(cargo);
        command
            .current_dir(&engine)
            .args(["run", "--locked", "--manifest-path"])
            .arg(engine.join("Cargo.toml"))
            .args(["-p", "cs-pack", "--"]);
        command
    };
    let packed = temp.path().join("packed");
    let result = command
        .arg("build")
        .arg(out.join("ko1534.base"))
        .arg("--out")
        .arg(&packed)
        .output()
        .unwrap();
    assert!(
        result.status.success(),
        "cs-pack build failed: {}",
        String::from_utf8_lossy(&result.stderr)
    );
    let hash = String::from_utf8_lossy(&result.stdout);
    assert!(hash.trim().len() == 64 && hash.trim().bytes().all(|byte| byte.is_ascii_hexdigit()));
    let descriptor = fs::read_to_string(out.join("ko1534.base/package.toml")).unwrap();
    let descriptor: toml::Value = toml::from_str(&descriptor).unwrap();
    assert_eq!(descriptor["name"].as_str(), Some("ko1534.base"));
    assert_eq!(
        descriptor["kinds"]["texture"][0].as_str(),
        Some("extra/custom.demo-asset")
    );
    assert_eq!(descriptor["roles"]["client"][0].as_str(), Some("data/child.ktx2"));
    println!("PASSED t_conv_01_pinned_cs_pack_build_accepts_demo");
}
