//! KOP-080's `chat_filter` and `npc_shouts` tables (MAP-217, MAP-218).

use ko_formats::text::decode_windows1252;

use super::*;
use crate::index::ClientIndex;

const WORD_LIST: &str = "data/slander_us.tbl";
/// HUD-005: `chat_filter.word` is a string of at most 64 bytes.
const WORD_MAX: usize = 64;

/// MAP-217: the stock word list, split and lower-cased as 51g §3.2 reads it, in UTF-8 and without duplicates. A
/// word over 64 bytes is reported and dropped; a missing or unreadable file gives no rows, as in the stock client.
pub(super) fn chat_filter(index: &ClientIndex, report: &mut Report) -> Vec<Table> {
    let words = match index.open(WORD_LIST).and_then(ko_formats::word_filter::read) {
        Ok(words) => {
            report.unused_files.remove(WORD_LIST);
            words
        }
        Err(error) => {
            if error.kind() != std::io::ErrorKind::NotFound {
                issue(
                    report,
                    WORD_LIST,
                    WarningClass::KnownDefect,
                    format!("MAP-217: unreadable word list gives an empty chat_filter: {error}"),
                );
            }
            Vec::new()
        }
    };
    let mut seen = BTreeSet::new();
    let mut rows = Vec::new();
    for (i, word) in words.iter().enumerate() {
        let word = decode_windows1252(word).to_lowercase();
        if word.is_empty() {
            continue;
        }
        if word.len() > WORD_MAX {
            issue(
                report,
                WORD_LIST,
                WarningClass::KnownDefect,
                format!(
                    "MAP-217: dropped word {} of {} bytes (over {WORD_MAX})",
                    i + 1,
                    word.len()
                ),
            );
            continue;
        }
        if seen.insert(word.clone()) {
            rows.push(record([("word", word.into())]));
        }
    }
    rows
}

/// MAP-218: each `NPC_Shout_us.tbl` row (51g §2.27) gives the NPC type's shout as the string
/// `ko.npc_shout.<type>` (KOP-020 doubles its braces). The stock table has no rows.
pub(super) fn npc_shouts(raw: &Sources, strings: &mut Strings, report: &mut Report) -> Vec<Table> {
    let mut shouts = Vec::new();
    for (kind, row) in rows(raw, "npc_shout") {
        // HUD-005: the key is a u8 NPC type.
        if kind > u32::from(u8::MAX) {
            issue(
                report,
                "data/npc_shout_us.tbl",
                WarningClass::KnownDefect,
                format!("MAP-218: dropped the shout of NPC type {kind} (over 255)"),
            );
            continue;
        }
        let key = format!("ko.npc_shout.{kind}");
        let text = match row.get(1) {
            Some(Cell::String(bytes)) => crate::strings::escape_braces(&decode_windows1252(bytes)),
            _ => String::new(),
        };
        strings.insert(key.clone(), text);
        shouts.push(record([("type", i64::from(kind).into()), ("text", key.into())]));
    }
    shouts
}

/// KOP-080: writes the two tables. One without rows is not written, which leaves the engine's table empty.
pub(super) fn write_tables(
    index: &ClientIndex,
    raw: &Sources,
    strings: &mut Strings,
    report: &mut Report,
    package: &mut Package,
) -> FormatResult<()> {
    for (name, role, rows) in [
        ("chat_filter", Role::Both, chat_filter(index, report)),
        ("npc_shouts", Role::Client, npc_shouts(raw, strings, report)),
    ] {
        report.helper_rows.insert(name, rows.len());
        if !rows.is_empty() {
            package.add(vec![ValidatedAsset::toml(
                &format!("tables/{name}.toml"),
                AssetKind::Table,
                role,
                &record([("row", array(rows))]),
            )?])?;
        }
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::profile::helper::tests::report;

    /// 51g §1: column count, column types, row count and rows under the table obfuscation.
    fn stock_table(rows: &[(u32, &[u8])]) -> Vec<u8> {
        let mut bytes: Vec<_> = [2_u32, 6, 7, rows.len() as u32]
            .into_iter()
            .flat_map(u32::to_le_bytes)
            .collect();
        for (id, text) in rows {
            bytes.extend(id.to_le_bytes());
            bytes.extend((text.len() as u32).to_le_bytes());
            bytes.extend(*text);
        }
        let mut key = 0x0816_u16;
        for byte in &mut bytes {
            *byte ^= (key >> 8) as u8;
            key = key
                .wrapping_add(u16::from(*byte))
                .wrapping_mul(0x6081)
                .wrapping_add(0x1608);
        }
        bytes
    }

    fn client(files: &[(&str, Vec<u8>)]) -> (tempfile::TempDir, ClientIndex) {
        let directory = tempfile::tempdir().unwrap();
        std::fs::create_dir(directory.path().join("data")).unwrap();
        for (name, bytes) in files {
            std::fs::write(directory.path().join(name), bytes).unwrap();
        }
        let index = ClientIndex::build(directory.path()).unwrap();
        (directory, index)
    }

    /// The written source table compiled with the pinned engine's schema and opened by its reader.
    fn engine_rows(package: &Package, name: &str) -> usize {
        let path = format!("tables/{name}.toml");
        let tables = cs_profile::engine::engine_tables().unwrap();
        let compiled = cs_formats::table::compile_with_schema(
            tables.get(name).unwrap(),
            &path,
            &package.asset(&path.parse().unwrap()).unwrap().bytes,
            &cs_formats::table::NoResolver,
            &cs_formats::table::SourceOptions::default(),
        )
        .unwrap();
        cs_profile::EffectiveTables::engine_only(&tables)
            .open(name, &compiled.bytes)
            .unwrap()
            .len()
    }

    #[test]
    fn kop_080_map_217_chat_filter_from_the_stock_word_list() {
        let long = "x".repeat(65);
        // 0xC9 is `É` in Windows-1252; "ab cd" loses the space and the character after it.
        let text = [
            b"Alpha\r\n\r\nab cd\nALPHA\r".as_slice(),
            long.as_bytes(),
            b"\n\xC9t\xE9\n",
            "y".repeat(64).as_bytes(),
        ]
        .concat();
        let (_directory, index) = client(&[("data/slander_us.tbl", ko_formats::word_filter::encode(&text))]);
        let mut report = report();
        report.unused_files.insert("data/slander_us.tbl".into());
        let mut package = Package::default();
        write_tables(
            &index,
            &Sources::default(),
            &mut Strings::new(),
            &mut report,
            &mut package,
        )
        .unwrap();
        let asset = package
            .asset(&"tables/chat_filter.toml".parse().unwrap())
            .unwrap();
        assert_eq!(asset.role, Role::Both);
        let source: Table = toml::from_str(std::str::from_utf8(&asset.bytes).unwrap()).unwrap();
        let words: Vec<_> = source["row"]
            .as_array()
            .unwrap()
            .iter()
            .map(|row| row["word"].as_str().unwrap())
            .collect();
        assert_eq!(words, ["alpha", "abd", "été", &"y".repeat(64)]);
        assert_eq!(engine_rows(&package, "chat_filter"), 4);
        assert_eq!(report.helper_rows["chat_filter"], 4);
        assert!(report.unused_files.is_empty());
        let dropped: Vec<_> = report
            .warnings
            .iter()
            .filter(|warning| warning.reason.starts_with("MAP-217"))
            .collect();
        assert_eq!(dropped.len(), 1);
        assert!(dropped[0].reason.contains("65 bytes"));
        // The stock table of shouts is absent here: no table and no string.
        assert!(
            package
                .asset(&"tables/npc_shouts.toml".parse().unwrap())
                .is_none()
        );
    }

    #[test]
    fn map_217_plain_and_missing_word_lists() {
        let words = |files: &[(&str, Vec<u8>)]| {
            let (_directory, index) = client(files);
            let mut report = report();
            let rows = chat_filter(&index, &mut report);
            assert!(report.warnings.is_empty());
            rows.iter()
                .map(|row| row["word"].as_str().unwrap().to_owned())
                .collect::<Vec<_>>()
        };
        // A file whose checksum does not match is plain text from byte 0.
        assert_eq!(
            words(&[("data/slander_us.tbl", b"One\ntwo".to_vec())]),
            ["one", "two"]
        );
        assert!(words(&[]).is_empty());
    }

    #[test]
    fn kop_080_map_218_npc_shouts_with_catalog_strings() {
        let (_directory, index) = client(&[(
            "data/npc_shout_us.tbl",
            stock_table(&[(300, b"too high"), (7, b"Fresh {bread}\x85"), (0, b"Hello")]),
        )]);
        let mut report = report();
        let raw = Sources::load(&index, &mut report);
        assert!(report.errors.is_empty());
        let mut strings = Strings::new();
        let mut package = Package::default();
        write_tables(&index, &raw, &mut strings, &mut report, &mut package).unwrap();
        let asset = package.asset(&"tables/npc_shouts.toml".parse().unwrap()).unwrap();
        assert_eq!(asset.role, Role::Client);
        let source: Table = toml::from_str(std::str::from_utf8(&asset.bytes).unwrap()).unwrap();
        let rows: Vec<_> = source["row"]
            .as_array()
            .unwrap()
            .iter()
            .map(|row| (row["type"].as_integer().unwrap(), row["text"].as_str().unwrap()))
            .collect();
        assert_eq!(rows, [(0, "ko.npc_shout.0"), (7, "ko.npc_shout.7")]);
        assert_eq!(
            strings,
            Strings::from([
                ("ko.npc_shout.0".into(), "Hello".into()),
                ("ko.npc_shout.7".into(), "Fresh {{bread}}…".into()),
            ])
        );
        assert_eq!(engine_rows(&package, "npc_shouts"), 2);
        assert_eq!(report.helper_rows["npc_shouts"], 2);
        assert!(
            report
                .warnings
                .iter()
                .any(|warning| warning.reason.contains("NPC type 300"))
        );
        // No word list: no chat_filter table.
        assert!(
            package
                .asset(&"tables/chat_filter.toml".parse().unwrap())
                .is_none()
        );
    }

    /// MAP-218: the stock table has no rows, which writes nothing.
    #[test]
    fn map_218_empty_stock_table_writes_no_shouts() {
        let (_directory, index) = client(&[("data/npc_shout_us.tbl", stock_table(&[]))]);
        let mut report = report();
        let raw = Sources::load(&index, &mut report);
        let mut strings = Strings::new();
        assert!(npc_shouts(&raw, &mut strings, &mut report).is_empty());
        assert!(strings.is_empty());
        assert!(report.warnings.is_empty());
    }
}
