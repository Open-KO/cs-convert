mod common;

use std::{collections::BTreeMap, fs, io::ErrorKind, path::Path, process::Command};

use cs_convert::index::{ClientIndex, FileClass};
use cs_formats::texture;
use serde_json::{Value, json};
use tempfile::tempdir;

use common::{files, invoke, run, write_program};

const FIXTURE: [(&str, &str); 10] = [
    (
        "Data/StArT.demo",
        "1\nref LINK\\child.DEMO\nref DATA\\Broken.demo\nref data\\Absent.demo\nwarn zebra\nwarn alpha\ndeviation\n",
    ),
    ("Link/ChiLD.DEMO", "2\nref DATA\\START.DEMO\ndeviation\n"),
    ("Data/Broken.DEMO", "invalid\n"),
    ("Data/Orphan.demo", "3\nref Deep\\Unrooted.demo\n"),
    ("Deep/Unrooted.DEMO", "4\n"),
    ("Data/Unknown.dat", "5\n"),
    ("Data/Ignore.INI", ""),
    ("Data/Trace.LOG.1", ""),
    ("Data/Ignore.EXE", ""),
    ("Data/Extra.demo", "6\n"),
];

fn report(out: &Path) -> Value {
    serde_json::from_slice(&fs::read(out.join("report.json")).unwrap()).unwrap()
}

fn snapshot(dir: &Path) -> BTreeMap<String, Vec<u8>> {
    fn walk(root: &Path, dir: &Path, tree: &mut BTreeMap<String, Vec<u8>>) {
        for entry in fs::read_dir(dir).unwrap() {
            let entry = entry.unwrap();
            let path = entry.path();
            if entry.file_type().unwrap().is_dir() {
                walk(root, &path, tree);
            } else {
                let key = path
                    .strip_prefix(root)
                    .unwrap()
                    .to_string_lossy()
                    .replace('\\', "/");
                tree.insert(key, fs::read(path).unwrap());
            }
        }
    }

    let mut tree = BTreeMap::new();
    walk(dir, dir, &mut tree);
    tree
}

#[test]
fn t_conv_01_demo_is_byte_identical_with_jobs_1_and_8_and_reverse_creation_order() {
    let temp = tempdir().unwrap();
    let a = temp.path().join("client-a");
    let b = temp.path().join("client-b");
    let out_a = temp.path().join("out-a");
    let out_b = temp.path().join("out-b");
    files(&a, FIXTURE);
    files(&b, FIXTURE.into_iter().rev());
    write_program(&a);
    write_program(&b);
    assert_eq!(invoke(&a, &out_a, &["--jobs", "1"]).0, 1);
    assert_eq!(invoke(&b, &out_b, &["--jobs", "8"]).0, 1);
    let tree = snapshot(&out_a);
    assert_eq!(tree, snapshot(&out_b));
    assert_eq!(
        tree.keys().map(String::as_str).collect::<Vec<_>>(),
        [
            "ko1534.base/data/start.ktx2",
            "ko1534.base/link/child.ktx2",
            "ko1534.base/package.toml",
            "report.json",
        ],
    );
    texture::validate(&tree["ko1534.base/data/start.ktx2"]).unwrap();
}

#[test]
fn t_conv_02_report_schema_order_and_all_mode() {
    let temp = tempdir().unwrap();
    let client = temp.path().join("client");
    let out = temp.path().join("out");
    files(&client, FIXTURE);
    write_program(&client);
    let args = [
        "--only",
        "demo",
        "--ko-scroll-resurrection",
        "stock",
        "--ko-pvp-everywhere",
        "--server",
        "unused",
    ];
    assert_eq!(invoke(&client, &out, &args).0, 1);
    let expected = json!({
        "schema_version": 1,
        "options": {
            "all": false, "strict": false, "only": ["demo"], "server_supplied": true,
            "ko_scroll_resurrection": "stock", "ko_continuance": null, "ko_pvp_everywhere": true
        },
        "input": { "indexed": 11, "data": 7, "ignored": 2, "executable_or_library": 2 },
        "client_tail": { "tail": "_us", "found": [] },
        "kinds": { "demo": { "found": 6, "converted": 2, "skipped": 3, "failed": 1 } },
        "warnings": [
            { "file": "data/start.demo", "class": "known_defect", "code": "stock_defect", "reason": "alpha" },
            { "file": "data/start.demo", "class": "known_defect", "code": "stock_defect", "reason": "zebra" }
        ],
        "errors": [{ "file": "data/broken.demo", "stage": "read", "code": "file_read_failed", "reason": "invalid demo color" }],
        "missing_references": [
            { "file": "data/start.demo", "reference": r"DATA\Broken.demo", "reason": "failed_to_read", "code": "reference_failed_to_read" },
            { "file": "data/start.demo", "reference": r"data\Absent.demo", "reason": "not_indexed", "code": "reference_not_indexed" }
        ],
        "unused_files": ["data/extra.demo", "data/orphan.demo", "data/unknown.dat", "deep/unrooted.demo"],
        "deviations": [{ "requirement": "DEMO-001", "reason": "synthetic deviation", "files": ["data/start.demo", "link/child.demo"] }],
        "stopped_early": false
    });
    assert_eq!(report(&out), expected);
    assert_eq!(invoke(&client, &out, &["--all"]).0, 1);
    let all = report(&out);
    assert_eq!(all["options"]["all"], true);
    assert_eq!(all["unused_files"], expected["unused_files"]);
    assert_eq!(
        all["kinds"]["demo"],
        json!({"found": 6, "converted": 5, "skipped": 0, "failed": 1})
    );
    assert!(out.join("ko1534.base/deep/unrooted.ktx2").is_file());
    assert_eq!(invoke(&client, &out, &[]).0, 1);
    assert!(!out.join("ko1534.base/deep/unrooted.ktx2").exists());
}

#[test]
fn t_conv_04_index_refuses_to_open_executables_libraries_and_ignored_files() {
    let temp = tempdir().unwrap();
    files(
        temp.path(),
        [
            ("Nested/Mix.DEMO", "7"),
            ("Game.EXE", ""),
            ("Game.DLL", ""),
            ("Game.ASI", ""),
            ("lib.synthetic.SO.1", ""),
            ("trace.Log", ""),
            ("options.iNi", ""),
        ],
    );
    let index = ClientIndex::build(temp.path()).unwrap();
    let candidates = ["game.exe", "GAME.DLL", "GaMe.AsI", "lib.synthetic.so.1"];
    for candidate in candidates {
        assert_eq!(index.lookup(candidate).unwrap().class(), FileClass::Executable);
        assert_eq!(
            index.open(candidate).unwrap_err().kind(),
            ErrorKind::PermissionDenied
        );
    }
    for ignored in ["TRACE.log", "options.ini"] {
        assert_eq!(index.lookup(ignored).unwrap().class(), FileClass::Ignored);
        assert_eq!(
            index.open(ignored).unwrap_err().kind(),
            ErrorKind::PermissionDenied
        );
    }
    assert!(index.open(r"NeSTed\mIx.demo").is_ok());
    let absolute = format!("{}/NESTED/mix.demo", temp.path().display());
    assert!(index.open(&absolute).is_ok());
    assert!(index.lookup(r"X:\Outside\Mix.DEMO").is_none());
    assert!(index.lookup("../nested/mix.demo").is_none());
}

#[cfg(unix)]
#[test]
fn conv_010_index_excludes_symlinks_and_refuses_replaced_paths() {
    use std::os::unix::fs::symlink;

    let temp = tempdir().unwrap();
    let client = temp.path().join("client");
    files(
        temp.path(),
        [("client/data/file.demo", "1"), ("outside.demo", "2")],
    );
    symlink(temp.path().join("outside.demo"), client.join("initial.demo")).unwrap();
    let index = ClientIndex::build(&client).unwrap();
    assert!(index.lookup("initial.demo").is_none());
    fs::rename(client.join("data"), client.join("old")).unwrap();
    symlink(client.join("old"), client.join("data")).unwrap();
    assert_eq!(
        index.open(r"data\file.demo").unwrap_err().kind(),
        ErrorKind::PermissionDenied
    );
}

#[test]
fn conv_004_exit_codes_strict_and_validation_failures() {
    let temp = tempdir().unwrap();
    let client = temp.path().join("client");
    let out = temp.path().join("out");
    files(&client, [("Data/Start.demo", "5\nwarn test warning\n")]);
    write_program(&client);
    assert_eq!(invoke(&client, &out, &[]).0, 0);
    let old = fs::read(out.join("ko1534.base/data/start.ktx2")).unwrap();

    files(&client, [("Data/Start.demo", "7\ninvalid-output\n")]);
    assert_eq!(invoke(&client, &out, &["--strict"]).0, 1);
    let strict = report(&out);
    assert_eq!(strict["stopped_early"], true);
    assert_eq!(strict["errors"][0]["stage"], "validate");
    assert_eq!(strict["kinds"]["demo"]["converted"], 0);
    assert_eq!(fs::read(out.join("ko1534.base/data/start.ktx2")).unwrap(), old);

    assert_eq!(invoke(&client, &out, &[]).0, 1);
    assert!(!out.join("ko1534.base/data/start.ktx2").exists());
    assert_eq!(report(&out)["stopped_early"], false);

    files(&client, [("Data/Start.demo", "wrong")]);
    let new_out = temp.path().join("strict-first-run");
    assert_eq!(invoke(&client, &new_out, &["--strict"]).0, 1);
    assert_eq!(report(&new_out)["errors"][0]["stage"], "read");
    assert!(!new_out.join("ko1534.base").exists());

    assert_eq!(invoke(&client, &out, &["--jobs", "0"]).0, 2);
    assert_eq!(invoke(&client, &out, &["--only", "unknown"]).0, 2);
    assert_eq!(invoke(&temp.path().join("missing"), &out, &[]).0, 2);
    let unsafe_out = client.join("new-output");
    assert_eq!(invoke(&client, &unsafe_out, &[]).0, 2);
    assert!(!unsafe_out.exists());
}

#[test]
fn conv_002_inspect_loads_the_registered_reader_and_prints_json() {
    let temp = tempdir().unwrap();
    files(temp.path(), [("Input.DEMO", "9\nref Any\\File.demo\n")]);
    let path = temp.path().join("Input.DEMO");
    let (code, stdout, stderr) = run(["cs-convert".as_ref(), "inspect".as_ref(), path.as_os_str()]);
    assert_eq!(code, 0, "{stderr}");
    assert_eq!(
        serde_json::from_str::<Value>(&stdout).unwrap(),
        json!({ "color": 9, "references": [r"Any\File.demo"] }),
    );
}

#[test]
fn conv_001_and_003_binary_uses_registered_kinds_and_verifies_empty_selection() {
    let temp = tempdir().unwrap();
    let client = temp.path().join("client");
    let out = temp.path().join("out");
    files(&client, [("Data/Start.demo", "5")]);
    write_program(&client);
    let registered = ["n3mesh", "n3pmesh", "texture"];
    let code = Command::new(env!("CARGO_BIN_EXE_cs-convert"))
        .args(["convert", "--client"])
        .arg(&client)
        .arg("--out")
        .arg(&out)
        .args(["--only", &registered.join(",")])
        .output()
        .unwrap();
    assert_eq!(code.status.code(), Some(0));
    let report = report(&out);
    let kinds = report["kinds"].as_object().unwrap();
    assert_eq!(kinds.len(), registered.len());
    for kind in registered {
        assert_eq!(
            kinds.get(kind),
            Some(&json!({ "found": 0, "converted": 0, "skipped": 0, "failed": 0 }))
        );
    }
    assert_eq!(report["unused_files"], json!(["data/start.demo"]));
    assert!(!out.join("ko1534.base/data/start.ktx2").exists());
    let verify = Command::new(env!("CARGO_BIN_EXE_cs-convert"))
        .args(["verify", "--client"])
        .arg(&client)
        .arg("--out")
        .arg(&out)
        .output()
        .unwrap();
    assert_eq!(verify.status.code(), Some(0));
    let summary: Value = serde_json::from_slice(&verify.stdout).unwrap();
    assert_eq!(summary["failures"], json!({}));
}
