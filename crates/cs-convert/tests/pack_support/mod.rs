use std::{
    env,
    path::{Path, PathBuf},
    process::Command,
};

use serde_json::Value;

pub fn pinned_pack(root: &Path) -> PathBuf {
    let cargo = env::var_os("CARGO").unwrap_or_else(|| "cargo".into());
    let metadata = Command::new(&cargo)
        .current_dir(root)
        .args(["metadata", "--locked", "--format-version", "1"])
        .output()
        .unwrap();
    assert!(metadata.status.success(), "resolve the pinned engine checkout");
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
    assert!(result.status.success(), "build cs-pack from the dependency pin");
    target
        .join("debug")
        .join(format!("cs-pack{}", env::consts::EXE_SUFFIX))
}
