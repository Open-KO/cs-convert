//! MAP-197 and MAP-198B: no front-end text the profile binds keeps a printf field, for the 1534 client
//! (`CS_KO_CLIENT_DIR`), the 1.298 client (`CS_KO_CLIENT_1298_DIR`) and the 1.264 client (`CS_KO_CLIENTS_DIR`'s
//! `1264/client`). Each client whose variable is unset is skipped with a notice. Prints only counts and string keys.

use std::{
    collections::{BTreeMap, BTreeSet},
    env, fs,
    path::{Path, PathBuf},
    process::Command,
};

const CONVERT: &str = env!("CARGO_BIN_EXE_cs-convert");

fn output_folder() -> tempfile::TempDir {
    let target = env::var_os("CS_CONVERT_TEST_OUTPUT").map_or_else(
        || Path::new(env!("CARGO_MANIFEST_DIR")).join("../../target"),
        PathBuf::from,
    );
    fs::create_dir_all(&target).unwrap();
    tempfile::tempdir_in(target).unwrap()
}

/// The clients to check, by version, from their variables.
fn clients() -> Vec<(&'static str, PathBuf)> {
    let mut clients = Vec::new();
    for (version, client) in [
        ("1534", env::var_os("CS_KO_CLIENT_DIR").map(PathBuf::from)),
        ("1298", env::var_os("CS_KO_CLIENT_1298_DIR").map(PathBuf::from)),
        (
            "1264",
            env::var_os("CS_KO_CLIENTS_DIR").map(|root| PathBuf::from(root).join("1264/client")),
        ),
    ] {
        match client {
            Some(client) => clients.push((version, client)),
            None => println!("SKIPPED the {version} client (its variable is unset)"),
        }
    }
    clients
}

/// Whether `text` holds a printf conversion: `%`, optional flags, width and precision, then a conversion letter.
fn has_printf_field(text: &str) -> bool {
    let bytes = text.as_bytes();
    let mut at = 0;
    while let Some(offset) = text[at..].find('%') {
        let mut next = at + offset + 1;
        while next < bytes.len() && b"-+#0".contains(&bytes[next]) {
            next += 1;
        }
        while next < bytes.len() && bytes[next].is_ascii_digit() {
            next += 1;
        }
        if next < bytes.len() && bytes[next] == b'.' {
            next += 1;
            while next < bytes.len() && bytes[next].is_ascii_digit() {
                next += 1;
            }
        }
        if next < bytes.len() && b"diuxXsSfcl".contains(&bytes[next]) {
            return true;
        }
        at = next;
    }
    false
}

/// Every string value in `value`, recursively.
fn strings<'a>(value: &'a toml::Value, out: &mut Vec<&'a str>) {
    match value {
        toml::Value::String(text) => out.push(text),
        toml::Value::Array(items) => items.iter().for_each(|item| strings(item, out)),
        toml::Value::Table(table) => table.values().for_each(|item| strings(item, out)),
        _ => {}
    }
}

/// Every TOML file under `folder`, recursively.
fn toml_files(folder: &Path, out: &mut Vec<PathBuf>) {
    let Ok(entries) = fs::read_dir(folder) else {
        return;
    };
    for entry in entries {
        let path = entry.unwrap().path();
        if path.is_dir() {
            toml_files(&path, out);
        } else if path.extension().is_some_and(|extension| extension == "toml") {
            out.push(path);
        }
    }
}

#[test]
fn map_198b_bound_front_texts_keep_no_printf_field() {
    let mut failures = Vec::new();
    for (version, client) in clients() {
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
        assert_eq!(status.code(), Some(0), "the {version} client");
        let package = out.join("ko1534.base");
        let mut texts = BTreeMap::new();
        let mut files = Vec::new();
        toml_files(&package.join("strings/en"), &mut files);
        for file in &files {
            // A string file's keys are dotted string IDs; a value may also be a table (a text with forms), whose
            // strings are checked under its ID.
            let table: toml::Table = toml::from_str(&fs::read_to_string(file).unwrap()).unwrap();
            for (key, value) in table {
                let mut values = Vec::new();
                strings(&value, &mut values);
                texts.insert(key, values.join("\n"));
            }
        }
        // Bound: each string key a front-end profile file names, and the front's own `front.*` strings.
        let mut bound = BTreeSet::new();
        let mut files = Vec::new();
        toml_files(&package.join("profile/front"), &mut files);
        for file in &files {
            let value: toml::Value = toml::from_str(&fs::read_to_string(file).unwrap()).unwrap();
            let mut values = Vec::new();
            strings(&value, &mut values);
            bound.extend(
                values
                    .into_iter()
                    .filter(|key| texts.contains_key(*key))
                    .map(str::to_owned),
            );
        }
        bound.extend(texts.keys().filter(|key| key.starts_with("front.")).cloned());
        let kept: Vec<_> = bound
            .iter()
            .filter(|key| has_printf_field(&texts[key.as_str()]))
            .cloned()
            .collect();
        println!(
            "the {version} client: {} bound front-end texts, {} keep a printf field",
            bound.len(),
            kept.len()
        );
        assert!(
            bound.len() > 10,
            "the {version} client binds too few front-end texts to check"
        );
        failures.extend(kept.into_iter().map(|key| format!("{version}: {key}")));
    }
    assert!(
        failures.is_empty(),
        "texts that keep a printf field: {failures:?}"
    );
}

#[test]
fn the_printf_scan_finds_conversions_only() {
    assert!(has_printf_field("Level : %d"));
    assert!(has_printf_field("%-02d"));
    assert!(has_printf_field("%.2f"));
    assert!(has_printf_field("%s"));
    assert!(!has_printf_field("{level} / {class}"));
    assert!(!has_printf_field("50% off"));
    assert!(!has_printf_field("100%"));
}
