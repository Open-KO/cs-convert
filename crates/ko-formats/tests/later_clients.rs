//! T-CONV-13's local half for the later formats (Q-1846): run against the maintainer's own clients, never committed
//! data. Each test is skipped (passes with a note) when its variable is unset.
//!
//! - `CS_KO_LAUNCHER`: a later client's `Launcher.exe`; `CS_KO_TEXTURE_DIR`: a folder of `.dxt` files from that
//!   client; `CS_KO_PLAIN_DIR` (optional): a 1534 client folder whose same-named textures are compared.
//! - `CS_KO_CLIENTS_DIR`: a folder of client folders, `<version>/client/Data/*.tbl`.

use std::{collections::BTreeMap, env, fs, path::Path};

use ko_formats::{
    later::{self, TEXTURE_KEY_CHECK, TextureKey},
    tbl::Table,
    textures::dxt,
};

fn files(dir: &Path, out: &mut Vec<std::path::PathBuf>) {
    for entry in fs::read_dir(dir).unwrap().flatten() {
        let path = entry.path();
        if path.is_dir() {
            files(&path, out);
        } else {
            out.push(path);
        }
    }
}

#[test]
fn version_7_textures_decrypt_with_the_key_found_in_the_launcher() {
    let (Ok(launcher), Ok(textures)) = (env::var("CS_KO_LAUNCHER"), env::var("CS_KO_TEXTURE_DIR")) else {
        eprintln!("skipped: CS_KO_LAUNCHER and CS_KO_TEXTURE_DIR are unset");
        return;
    };
    let key =
        TextureKey::find(&fs::read(launcher).unwrap(), &TEXTURE_KEY_CHECK).expect("the key in Launcher.exe");
    let mut plain_by_name = BTreeMap::new();
    if let Ok(plain) = env::var("CS_KO_PLAIN_DIR") {
        let mut all = Vec::new();
        files(Path::new(&plain), &mut all);
        for path in all {
            let name = path.file_name().unwrap().to_string_lossy().to_lowercase();
            if name.ends_with(".dxt") {
                plain_by_name.entry(name).or_insert(path);
            }
        }
    }
    let mut all = Vec::new();
    files(Path::new(&textures), &mut all);
    let (mut decrypted, mut failed, mut compared, mut identical) = (0, Vec::new(), 0, 0);
    for path in all {
        let name = path.file_name().unwrap().to_string_lossy().to_lowercase();
        if !name.ends_with(".dxt") {
            continue;
        }
        let bytes = fs::read(&path).unwrap();
        if !later::is_texture_v7(&bytes) {
            continue;
        }
        match later::decrypt_texture(&bytes, &key) {
            Ok(plain) => {
                decrypted += 1;
                let ours = dxt::read(plain.as_slice(), plain.len() as u64).unwrap();
                if let Some(stock) = plain_by_name.get(&name) {
                    let stock = fs::read(stock).unwrap();
                    if let Ok(stock) = dxt::read(stock.as_slice(), stock.len() as u64)
                        && stock.levels.len() == ours.levels.len()
                        && stock
                            .levels
                            .iter()
                            .zip(&ours.levels)
                            .all(|(a, b)| a.bytes.len() == b.bytes.len())
                    {
                        compared += 1;
                        identical += usize::from(
                            stock
                                .levels
                                .iter()
                                .zip(&ours.levels)
                                .all(|(a, b)| a.bytes == b.bytes),
                        );
                    }
                }
            }
            Err(error) => failed.push(format!("{name}: {error}")),
        }
    }
    eprintln!(
        "version 7: {decrypted} decrypted, {} failed; {identical} of {compared} same-size pairs identical",
        failed.len()
    );
    assert!(failed.is_empty(), "{failed:?}");
    assert!(decrypted > 0);
    if compared > 0 {
        assert!(
            identical * 10 >= compared * 8,
            "fewer than 80 % of the same-size pairs are identical"
        );
    }
}

#[test]
fn every_later_client_table_decodes() {
    let Ok(clients) = env::var("CS_KO_CLIENTS_DIR") else {
        eprintln!("skipped: CS_KO_CLIENTS_DIR is unset");
        return;
    };
    let mut report = Vec::new();
    let mut entries: Vec<_> = fs::read_dir(&clients)
        .unwrap()
        .flatten()
        .map(|e| e.path())
        .collect();
    entries.sort();
    for client in entries {
        let Some(data) = ["Data", "data"]
            .iter()
            .map(|d| client.join("client").join(d))
            .find(|p| p.is_dir())
        else {
            continue;
        };
        let (mut ok, mut failed) = (0, Vec::new());
        let mut tables: Vec<_> = fs::read_dir(&data).unwrap().flatten().map(|e| e.path()).collect();
        tables.sort();
        for path in tables {
            let name = path.file_name().unwrap().to_string_lossy().to_lowercase();
            if !name.ends_with(".tbl") {
                continue;
            }
            match Table::read(fs::File::open(&path).unwrap()) {
                Ok(_) => ok += 1,
                Err(_) => failed.push(name),
            }
        }
        let version = client.file_name().unwrap().to_string_lossy().into_owned();
        eprintln!("{version}: {ok} tables decode; failed {failed:?}");
        report.push((version, failed));
    }
    for (version, failed) in report {
        // Only the word list (51g §3) and `modify_*` stay unread (51g §1.5).
        let unexpected: Vec<_> = failed
            .iter()
            .filter(|name| !name.starts_with("slander") && !name.starts_with("modify_"))
            .collect();
        assert!(unexpected.is_empty(), "{version}: {unexpected:?}");
    }
}
