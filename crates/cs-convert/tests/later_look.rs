//! CONV-072 (Q-2300), the stock half: the 2613 client in `CS_KO_CLIENTS_DIR/2613/client` with the 1534 client in
//! `CS_KO_CLIENT_DIR` as its front end and HUD. The 2613 base registers no windows of its own, so every window is the
//! look's, and the steps that read the window registry (controls, settings, the front end, the cursors) write their
//! profile as they do for the 1534 client. Skipped with a notice when either variable is unset. Prints only counts.

use std::{
    collections::BTreeSet,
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
fn q_2300_a_ko1534_look_over_the_2613_client() {
    let (Some(clients), Some(look)) = (env::var_os("CS_KO_CLIENTS_DIR"), env::var_os("CS_KO_CLIENT_DIR"))
    else {
        println!("SKIPPED Q-2300, stock half (CS_KO_CLIENTS_DIR or CS_KO_CLIENT_DIR unset)");
        return;
    };
    let base = Path::new(&clients).join("2613/client");
    if !base.is_dir() {
        println!("SKIPPED Q-2300, stock half (no 2613 client)");
        return;
    }
    let temporary = output_folder();
    let (alone, out) = (temporary.path().join("alone"), temporary.path().join("merged"));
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
        .arg(&out)
        .status()
        .unwrap();
    assert!(status.code().is_some_and(|code| code < 2), "{status:?}");
    let report: Value = serde_json::from_slice(&fs::read(out.join("report.json")).unwrap()).unwrap();
    assert_eq!(
        report["versions"]["look"],
        serde_json::json!({ "front_end": "ko1534", "hud": "ko1534", "stopgap": true })
    );
    let windows = report["look"]["windows"].as_object().unwrap();
    assert!(windows.len() > 100, "{} windows", windows.len());
    assert!(windows.values().all(|source| source == "look"));
    assert_eq!(report["look"]["cursors"], "look");
    let package = out.join("ko1534.base");
    for file in [
        "profile/ui/windows.toml",
        "profile/ui/cursors.toml",
        "profile/ui/settings.toml",
        "profile/controls/controls.toml",
        "profile/controls/bindings.toml",
        "profile/front/front.toml",
        "profile/ui/screens.toml",
    ] {
        assert!(package.join(file).is_file(), "{file}");
    }
    // MAP-180 (Q-2310): no zones row names an asset the package lacks.
    let dangling = report["dangling_references"]
        .as_array()
        .map_or(&[][..], Vec::as_slice);
    assert!(
        dangling
            .iter()
            .all(|reference| reference["named_by"] != "tables/zones.toml"),
        "{} zones rows dangle",
        dangling
            .iter()
            .filter(|reference| reference["named_by"] == "tables/zones.toml")
            .count()
    );
    // Nothing skipped itself for want of a window registry.
    assert!(
        report.get("skipped_without_registry").is_none(),
        "{}",
        report["skipped_without_registry"]
    );
    // Every profile and table file a 1534 conversion holds, but for those a later client's tables leave out.
    let missing: BTreeSet<String> = files(&alone.join("ko1534.base"))
        .difference(&files(&package))
        .cloned()
        .collect();
    let expected: BTreeSet<String> = LEFT_OUT
        .iter()
        .map(|(file, reason)| {
            assert!(!reason.is_empty());
            (*file).to_owned()
        })
        .collect();
    assert_eq!(missing, expected, "{} missing", missing.len());
    let errors = report["errors"].as_array().unwrap();
    assert!(
        errors.iter().all(|error| error["file"]
            .as_str()
            .is_none_or(|file| !file.starts_with("profile/"))),
        "{} profile errors",
        errors
            .iter()
            .filter(|error| error["file"]
                .as_str()
                .is_some_and(|file| file.starts_with("profile/")))
            .count()
    );
}

/// The files under `profile/` and `tables/` of a converted package, by path.
fn files(package: &Path) -> BTreeSet<String> {
    let mut found = BTreeSet::new();
    let mut pending: Vec<PathBuf> = ["profile", "tables"].map(|top| package.join(top)).into();
    while let Some(dir) = pending.pop() {
        for entry in fs::read_dir(&dir).into_iter().flatten().flatten() {
            let path = entry.path();
            if path.is_dir() {
                pending.push(path);
            } else {
                found.insert(
                    path.strip_prefix(package)
                        .unwrap()
                        .to_string_lossy()
                        .replace('\\', "/"),
                );
            }
        }
    }
    found
}

/// A table a later client holds in a layout the spec has not settled (Q-2295): unknown, so not converted.
const UNSETTLED: &str = "the 2613 table's layout is not settled (Q-2295)";
/// A table the 2613 client does not have.
const ABSENT: &str = "the 2613 client has no such table";
/// Written from a later client's quest tables, which are converted as `tables/ko/` only (Q-2315).
const QUESTS: &str = "written from the quest tables, tables/ko only in 2613 (Q-2315)";

/// The profile and table files a 1534 conversion holds and the 2613 one with the 1534 look does not, each with why.
const LEFT_OUT: [(&str, &str); 7] = [
    ("profile/tables/ko/exchange_quest.schema.toml", ABSENT),
    ("profile/tables/ko/quest_content.schema.toml", ABSENT),
    ("profile/tables/ko/uis.schema.toml", UNSETTLED),
    ("tables/ko/exchange_quest.toml", ABSENT),
    ("tables/ko/quest_content.toml", ABSENT),
    ("tables/ko/uis.toml", UNSETTLED),
    ("tables/world_map_finds.toml", QUESTS),
];
