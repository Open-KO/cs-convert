use std::{
    env,
    path::{Path, PathBuf},
    process::Command,
};

use serde_json::Value;

/// The engine's `cs-pack` at the converter's engine pin.
///
/// `CS_CONVERT_TEST_CS_PACK` may name a `cs-pack` built beforehand from that same pin (the release workflow does
/// this on Windows, in a step of its own); otherwise the helper builds it here, under `target/pinned-engine/<commit>`.
pub fn pinned_pack(root: &Path) -> PathBuf {
    if let Some(binary) = env::var_os("CS_CONVERT_TEST_CS_PACK").filter(|value| !value.is_empty()) {
        let binary = PathBuf::from(binary);
        assert!(
            binary.is_file(),
            "CS_CONVERT_TEST_CS_PACK names {}, which is not a file",
            binary.display()
        );
        return binary;
    }
    let cargo = env::var_os("CARGO").unwrap_or_else(|| "cargo".into());
    let metadata = Command::new(&cargo)
        .current_dir(root)
        .args(["metadata", "--locked", "--format-version", "1"])
        .output()
        .unwrap();
    assert!(
        metadata.status.success(),
        "resolve the pinned engine checkout: `cargo metadata` {}\n{}",
        metadata.status,
        tail(&metadata.stderr)
    );
    let metadata: Value = serde_json::from_slice(&metadata.stdout).unwrap();
    // The engine is a git dependency (pinned by tag or revision); the locked source ends in `#<commit>`.
    let engine = metadata["packages"]
        .as_array()
        .unwrap()
        .iter()
        .find(|package| {
            package["name"] == "cs-pack-core"
                && package["source"]
                    .as_str()
                    .is_some_and(|source| source.starts_with("git+"))
        })
        .expect("cs-pack-core is a git dependency");
    let revision = engine["source"]
        .as_str()
        .and_then(|source| source.rsplit_once('#'))
        .map(|(_, commit)| commit)
        .expect("the locked engine source names its commit");
    let engine = Path::new(engine["manifest_path"].as_str().unwrap())
        .ancestors()
        .nth(3)
        .unwrap();
    // One target directory per pinned revision: a shared one can keep a stale incremental build.
    let target = root.join("target/pinned-engine").join(revision);
    let result = Command::new(cargo)
        .current_dir(root)
        .args(["build", "--locked", "--target-dir"])
        .arg(&target)
        .arg("--manifest-path")
        .arg(engine.join("Cargo.toml"))
        .args(["-p", "cs-pack"])
        .output()
        .unwrap();
    assert!(
        result.status.success(),
        "build cs-pack from the dependency pin ({}, target {}): `cargo build` {}\n--- stderr (end) ---\n{}\n--- stdout (end) ---\n{}",
        engine.display(),
        target.display(),
        result.status,
        tail(&result.stderr),
        tail(&result.stdout)
    );
    target
        .join("debug")
        .join(format!("cs-pack{}", env::consts::EXE_SUFFIX))
}

/// The last lines of a command's output, enough to show why a build failed.
fn tail(output: &[u8]) -> String {
    let text = String::from_utf8_lossy(output);
    let lines: Vec<&str> = text.lines().collect();
    lines[lines.len().saturating_sub(80)..].join("\n")
}
