//! MAP-583 (Q-2622): with `CS_OLDER_TEXT_PACKAGES` naming a folder that holds three converted packages (`ko1534`,
//! `ko1264` and `ko1298`, each a package folder with its `strings/`), every string of the 1.264 and the 1.298 package,
//! under whatever key, is compared with the 1534 package's of the same key by its words. Each that differs, is empty
//! where 1534's isn't, is still Korean, or has no 1534 key to compare with must be in `older_texts/kept.txt` with a
//! reason; one that isn't fails the test, and so does a kept entry the packages no longer give.
//!
//! `kept.txt` holds keys and reasons only, never a client's text: one entry per line,
//! `<client> <key> <finding> <reason>`, `#` starting a comment. The findings are `differs`, `empty`, `korean` and
//! `no_1534`; the reasons are the codes the file's head explains. A key ending in `.*` covers every key under it with
//! that finding, for a whole table of the edition's own rows; a key listed by itself goes before such an entry.

use std::{
    collections::{BTreeMap, BTreeSet},
    fs,
    path::Path,
};

const KEPT: &str = include_str!("older_texts/kept.txt");

/// Every string of a package's `strings/en/*.toml`, by key.
fn strings(package: &Path) -> BTreeMap<String, String> {
    let mut strings = BTreeMap::new();
    let folder = package.join("strings/en");
    for entry in fs::read_dir(&folder).unwrap_or_else(|error| panic!("{}: {error}", folder.display())) {
        let path = entry.unwrap().path();
        if path.extension().is_none_or(|extension| extension != "toml") {
            continue;
        }
        let table: toml::Table = toml::from_str(&fs::read_to_string(&path).unwrap()).unwrap();
        for (key, value) in table {
            if let Some(text) = value.as_str() {
                strings.insert(key, text.to_owned());
            }
        }
    }
    strings
}

/// A text's words: its runs of letters and digits, lower-cased.
fn words(text: &str) -> Vec<String> {
    text.split(|c: char| !c.is_alphanumeric())
        .filter(|word| !word.is_empty())
        .map(str::to_lowercase)
        .collect()
}

/// Whether a text read from a Korean row is still Korean: its Windows-1252 bytes hold a pair of the common Hangul
/// syllables (lead 0xB0 to 0xC8, trail 0xA1 to 0xFE). A typographic quote before a letter reads as a CP949 pair as
/// well, but never as one of these.
fn korean(text: &str) -> bool {
    ko_formats::text::encode_windows1252(text).is_some_and(|bytes| {
        let mut at = 0;
        while at + 1 < bytes.len() {
            if bytes[at] < 0x80 {
                at += 1;
            } else if (0xB0..=0xC8).contains(&bytes[at]) && (0xA1..=0xFE).contains(&bytes[at + 1]) {
                return true;
            } else {
                at += 2;
            }
        }
        false
    })
}

/// Each finding of `client`'s package against 1534's: (client, key, finding).
fn findings(
    client: &str,
    older: &BTreeMap<String, String>,
    base: &BTreeMap<String, String>,
) -> BTreeSet<(String, String, String)> {
    let mut found = BTreeSet::new();
    for (key, text) in older {
        let finding = match base.get(key) {
            _ if korean(text) => "korean",
            None => "no_1534",
            Some(theirs) if text.trim().is_empty() && !theirs.trim().is_empty() => "empty",
            Some(theirs) if words(text) != words(theirs) => "differs",
            Some(_) => continue,
        };
        found.insert((client.to_owned(), key.clone(), finding.to_owned()));
    }
    found
}

/// `kept.txt`'s entries: (client, key, finding), each with its reason.
fn kept() -> BTreeMap<(String, String, String), String> {
    let mut kept = BTreeMap::new();
    for (number, line) in KEPT.lines().enumerate() {
        let line = line.trim();
        if line.is_empty() || line.starts_with('#') {
            continue;
        }
        let mut fields = line.splitn(4, ' ');
        let (Some(client), Some(key), Some(finding), Some(reason)) =
            (fields.next(), fields.next(), fields.next(), fields.next())
        else {
            panic!(
                "kept.txt line {}: needs a client, key, finding and reason",
                number + 1
            );
        };
        assert!(
            ["differs", "empty", "korean", "no_1534"].contains(&finding),
            "kept.txt line {}: unknown finding",
            number + 1
        );
        assert!(
            [
                "converter-words",
                "edition",
                "feature",
                "no-translation",
                "own-wording",
                "zone-name"
            ]
            .contains(&reason.split_whitespace().next().unwrap_or_default()),
            "kept.txt line {}: unknown reason",
            number + 1
        );
        let previous = kept.insert(
            (client.to_owned(), key.to_owned(), finding.to_owned()),
            reason.to_owned(),
        );
        assert!(previous.is_none(), "kept.txt line {}: listed twice", number + 1);
    }
    kept
}

/// The kept entry that covers a finding: the key's own, else the longest `.*` entry over it.
fn covering<'a>(
    kept: &'a BTreeMap<(String, String, String), String>,
    (client, key, finding): &(String, String, String),
) -> Option<&'a (String, String, String)> {
    if let Some((entry, _)) = kept.get_key_value(&(client.clone(), key.clone(), finding.clone())) {
        return Some(entry);
    }
    kept.keys()
        .filter(|(c, k, f)| {
            c == client
                && f == finding
                && k.strip_suffix(".*")
                    .is_some_and(|prefix| key.strip_prefix(prefix).is_some_and(|rest| rest.starts_with('.')))
        })
        .max_by_key(|(_, k, _)| k.len())
}

#[test]
fn map_583_q_2622_every_key_of_the_older_packages_against_1534() {
    let kept = kept();
    let Some(root) = std::env::var_os("CS_OLDER_TEXT_PACKAGES") else {
        eprintln!("SKIPPED: CS_OLDER_TEXT_PACKAGES is not set");
        return;
    };
    let root = Path::new(&root);
    let base = strings(&root.join("ko1534"));
    let mut found = BTreeSet::new();
    for client in ["ko1264", "ko1298"] {
        found.extend(findings(client, &strings(&root.join(client)), &base));
    }
    let mut used = BTreeSet::new();
    let unlisted: Vec<_> = found
        .iter()
        .filter(|entry| match covering(&kept, entry) {
            Some(by) => {
                used.insert(by);
                false
            }
            None => true,
        })
        .collect();
    let stale: Vec<_> = kept.keys().filter(|entry| !used.contains(*entry)).collect();
    let mut counts: BTreeMap<(&str, &str), usize> = BTreeMap::new();
    for (client, _, finding) in &found {
        *counts.entry((client, finding)).or_default() += 1;
    }
    eprintln!("findings by client and kind: {counts:?}");
    assert!(
        unlisted.is_empty() && stale.is_empty(),
        "{} finding(s) not in kept.txt: {unlisted:#?}\n{} kept entr(ies) no longer found: {stale:#?}",
        unlisted.len(),
        stale.len()
    );
}

#[test]
fn map_583_q_2622_words_and_findings() {
    assert_eq!(
        words("Sold at {hour}:{minute}!"),
        ["sold", "at", "hour", "minute"]
    );
    let base = BTreeMap::from([
        ("a".to_owned(), "Same words.".to_owned()),
        ("b".to_owned(), "Other".to_owned()),
        ("c".to_owned(), "Full".to_owned()),
        ("f".to_owned(), "Can't".to_owned()),
    ]);
    let older = BTreeMap::from([
        ("a".to_owned(), "same WORDS".to_owned()),
        ("b".to_owned(), "Different".to_owned()),
        ("c".to_owned(), String::new()),
        ("d".to_owned(), "Only here".to_owned()),
        ("e".to_owned(), "\u{b0}\u{a1}".to_owned()),
        ("f".to_owned(), "Can\u{2019}t".to_owned()),
    ]);
    let found: Vec<_> = findings("ko1298", &older, &base)
        .into_iter()
        .map(|(_, key, finding)| format!("{key} {finding}"))
        .collect();
    assert_eq!(found, ["b differs", "c empty", "d no_1534", "e korean"]);
}

#[test]
fn map_583_q_2622_a_table_entry_covers_the_keys_under_it() {
    let entry =
        |client: &str, key: &str, finding: &str| (client.to_owned(), key.to_owned(), finding.to_owned());
    let kept = BTreeMap::from([
        (entry("ko1264", "ko.skill.*", "differs"), "edition".to_owned()),
        (entry("ko1264", "ko.skill.7", "differs"), "own-wording".to_owned()),
    ]);
    let by =
        |key: &str, finding: &str| covering(&kept, &entry("ko1264", key, finding)).map(|(_, k, _)| k.clone());
    assert_eq!(by("ko.skill.7", "differs").as_deref(), Some("ko.skill.7"));
    assert_eq!(by("ko.skill.8", "differs").as_deref(), Some("ko.skill.*"));
    assert_eq!(by("ko.skill.8", "empty"), None);
    assert_eq!(by("ko.skills.8", "differs"), None);
    assert_eq!(covering(&kept, &entry("ko1298", "ko.skill.8", "differs")), None);
}
