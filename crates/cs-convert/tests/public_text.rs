//! Public-text guard: the repository's files hold no pending-wording placeholder and none of the withdrawn texts.
//!
//! `public_text/withdrawn.txt` lists the withdrawn texts as hashes only, one per line:
//!
//! ```text
//! <first-word key> <offset> <length> <quick check> <sha256>
//! ```
//!
//! all computed over the lower-cased UTF-8 text:
//!
//! - `<first-word key>`: FNV-1a 64 of the text's first word, 16 lower-case hex digits. A word is a maximal run of
//!   Unicode alphanumerics and `_`.
//! - `<offset>`: the number of bytes before that first word.
//! - `<length>`: the text's length in bytes.
//! - `<quick check>`: FNV-1a 64 of the whole text, 16 lower-case hex digits, compared before the SHA-256.
//! - `<sha256>`: SHA-256 of the whole text, 64 lower-case hex digits.
//!
//! The scan reads every tracked file (every file outside `target` and `.git` without a git checkout) except the
//! third-party `.ttf` fonts, decoding invalid UTF-8 lossily. It lower-cases each file, looks up every word start by
//! its key, and compares the hashes of the `<length>` bytes starting `<offset>` bytes before it.
//!
//! Texts that would match unrelated words are not listed: the single dictionary words "OK", "Cancel", "High", "Low",
//! "Strength", "Stamina", "Dexterity", "Intelligence", "Barbarian", "Battlefield" and "Knight" (also part of the
//! client's product name); the three single Korean dictionary words for administrator, knight and helper; the two
//! single place words that equal kept interop identifiers (the control, asset and file IDs that must match the
//! user's data); the scroll-name suffix " Transformation Scroll", an interop match key against the user's own item
//! names (MAP-749); and the common phrases "Window Mode", "Sound Effect", "Clan Notice" and "Magic Power", which
//! the repository's own settings labels, clan strings and stat documentation use.

use std::{
    collections::HashMap,
    fmt::Write as _,
    fs,
    path::{Path, PathBuf},
    process::Command,
};

use sha2::{Digest, Sha256};

const PENDING: &str = concat!("PUBLIC-TEXT", "-PENDING");
const THIS_FILE: &str = "crates/cs-convert/tests/public_text.rs";

struct Withdrawn {
    offset: usize,
    length: usize,
    quick: u64,
    sha256: String,
}

fn is_word(c: char) -> bool {
    c.is_alphanumeric() || c == '_'
}

fn fnv1a64(bytes: &[u8]) -> u64 {
    bytes.iter().fold(0xcbf2_9ce4_8422_2325, |hash, &byte| {
        (hash ^ u64::from(byte)).wrapping_mul(0x0100_0000_01b3)
    })
}

fn sha256_hex(bytes: &[u8]) -> String {
    Sha256::digest(bytes).iter().fold(String::new(), |mut hex, byte| {
        let _ = write!(hex, "{byte:02x}");
        hex
    })
}

fn withdrawn() -> HashMap<u64, Vec<Withdrawn>> {
    let mut index: HashMap<u64, Vec<Withdrawn>> = HashMap::new();
    for (number, line) in include_str!("public_text/withdrawn.txt").lines().enumerate() {
        let fields: Vec<_> = line.split(' ').collect();
        let [key, offset, length, quick, sha256] = fields[..] else {
            panic!("withdrawn.txt line {}: five fields expected", number + 1);
        };
        assert!(
            key.len() == 16 && quick.len() == 16 && sha256.len() == 64,
            "withdrawn.txt line {}",
            number + 1
        );
        index
            .entry(u64::from_str_radix(key, 16).unwrap())
            .or_default()
            .push(Withdrawn {
                offset: offset.parse().unwrap(),
                length: length.parse().unwrap(),
                quick: u64::from_str_radix(quick, 16).unwrap(),
                sha256: sha256.to_owned(),
            });
    }
    index
}

fn repository() -> PathBuf {
    Path::new(env!("CARGO_MANIFEST_DIR")).join("../..")
}

/// The tracked files, or every file outside `target` and `.git` when the tree is not a git checkout.
fn files(root: &Path) -> Vec<String> {
    if let Ok(output) = Command::new("git")
        .arg("-C")
        .arg(root)
        .args(["ls-files", "-z"])
        .output()
        && output.status.success()
    {
        return output
            .stdout
            .split(|&byte| byte == 0)
            .filter(|path| !path.is_empty())
            .map(|path| String::from_utf8(path.to_vec()).unwrap())
            .collect();
    }
    let mut found = Vec::new();
    let mut folders = vec![PathBuf::new()];
    while let Some(folder) = folders.pop() {
        for entry in fs::read_dir(root.join(&folder)).unwrap() {
            let entry = entry.unwrap();
            let path = folder.join(entry.file_name());
            if entry.file_type().unwrap().is_dir() {
                if !matches!(entry.file_name().to_str(), Some("target" | ".git")) {
                    folders.push(path);
                }
            } else {
                found.push(path.to_string_lossy().replace('\\', "/"));
            }
        }
    }
    found
}

/// Lists in `failures` each pending placeholder (outside this file) and each withdrawn text that `text` holds.
fn scan(path: &str, text: &str, index: &HashMap<u64, Vec<Withdrawn>>, failures: &mut Vec<String>) {
    if path != THIS_FILE && text.contains(PENDING) {
        for (number, line) in text.lines().enumerate() {
            if line.contains(PENDING) {
                failures.push(format!("{path}:{}: pending wording", number + 1));
            }
        }
    }
    let lower = text.to_lowercase();
    let bytes = lower.as_bytes();
    let mut at = 0;
    let mut word_start = None;
    while at <= bytes.len() {
        // ASCII bytes stand for themselves; any other character is decoded where it starts.
        let (word, width) = match bytes.get(at) {
            None => (false, 1),
            Some(&byte) if byte.is_ascii() => (byte.is_ascii_alphanumeric() || byte == b'_', 1),
            Some(_) => {
                let c = lower[at..].chars().next().unwrap();
                (is_word(c), c.len_utf8())
            }
        };
        if word {
            word_start.get_or_insert(at);
        } else if let Some(start) = word_start.take() {
            for entry in index.get(&fnv1a64(&bytes[start..at])).into_iter().flatten() {
                let Some(from) = start.checked_sub(entry.offset) else {
                    continue;
                };
                let Some(candidate) = bytes.get(from..from + entry.length) else {
                    continue;
                };
                if fnv1a64(candidate) == entry.quick && sha256_hex(candidate) == entry.sha256 {
                    let line = bytes[..from].iter().filter(|&&byte| byte == b'\n').count() + 1;
                    failures.push(format!("{path}:{line}: withdrawn text {}", &entry.sha256[..12]));
                }
            }
        }
        at += width;
    }
}

#[test]
fn no_pending_or_withdrawn_text() {
    let index = withdrawn();
    let root = repository();
    let mut failures = Vec::new();
    for path in files(&root) {
        if path.ends_with(".ttf") {
            continue;
        }
        // A tracked file deleted from the working tree has nothing to scan.
        let Ok(bytes) = fs::read(root.join(&path)) else {
            continue;
        };
        scan(&path, &String::from_utf8_lossy(&bytes), &index, &mut failures);
    }
    assert!(failures.is_empty(), "{}", failures.join("\n"));
}

/// The scan on synthetic text: a listed text is found, whatever its case, only where its first word starts a word;
/// a placeholder is found by line.
#[test]
fn scan_finds_listed_text_at_word_starts_and_placeholders() {
    assert_eq!(
        sha256_hex(b"abc"),
        "ba7816bf8f01cfea414140de5dae2223b00361a396177a9cb410ff61f20015ad"
    );
    assert_eq!(fnv1a64(b"a"), 0xaf63_dc4c_8601_ec8c);
    let listed = "[synthetic] phrase é";
    let index = HashMap::from([(
        fnv1a64(b"synthetic"),
        vec![Withdrawn {
            offset: 1,
            length: listed.len(),
            quick: fnv1a64(listed.as_bytes()),
            sha256: sha256_hex(listed.as_bytes()),
        }],
    )]);
    let mut failures = Vec::new();
    let text = format!("ok\nx [Synthetic] PHRASE É y\nx [xsynthetic] phrase é\n{PENDING}:z");
    scan("synthetic.txt", &text, &index, &mut failures);
    assert_eq!(
        failures,
        [
            "synthetic.txt:4: pending wording".to_owned(),
            format!(
                "synthetic.txt:2: withdrawn text {}",
                &sha256_hex(listed.as_bytes())[..12]
            ),
        ]
    );
}
