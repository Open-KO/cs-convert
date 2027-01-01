use std::{collections::BTreeMap, fs, sync::Arc};

use cs_pack_core::Role;
use sha2::{Digest, Sha256};

use super::*;
use crate::report::Report;

/// `N` replaces engine placeholders and printf conversions with the marker and unescapes `{{`, `}}` and `%%`; a `%`
/// that starts no conversion is literal. The hash is SHA-256 of `N` as UTF-8, case-sensitive.
#[test]
fn normalised_form_and_hash() {
    assert_eq!(
        normalise("{{x}} %% %5.2f %I64d %-08.3lf %*d %hhu {a.b:int:02} {count} % s {9} {"),
        "{x} % \u{FFFC} \u{FFFC} \u{FFFC} \u{FFFC} \u{FFFC} \u{FFFC} \u{FFFC} % s {9} {"
    );
    let marker = Sha256::digest("\u{FFFC}".as_bytes())
        .iter()
        .map(|byte| format!("{byte:02x}"))
        .collect::<String>();
    assert_eq!(hash("%d"), marker);
    assert_eq!(hash("{name}"), marker);
    assert_eq!(
        hash(""),
        "e3b0c44298fc1c149afbf4c8996fb92427ae41e4649b934ca495991b7852b855"
    );
    assert_eq!(
        hash("Synthetic {name}: {done}/{count:int}%"),
        hash("Synthetic %s: %d/%lu%%")
    );
    assert_ne!(hash("Synthetic %s"), hash("synthetic %s"));
    assert_ne!(hash("Synthetic %s"), hash("Synthetic %s "));
}

/// Printf conversions become the table's placeholders by position (keeping the format a conversion maps to unless
/// the placeholder has its own), braces are escaped, and a count mismatch is no match.
#[test]
fn printf_conversions_become_placeholders_by_position() {
    let names = |names: &[&str]| names.iter().map(|name| (*name).to_owned()).collect::<Vec<_>>();
    assert_eq!(
        engine_text("%s took %d of %ld {x} 100%%", &names(&["who", "done", "count"])).as_deref(),
        None
    );
    assert_eq!(
        engine_text("%s took %d of %ld {x 100%%", &names(&["who", "done", "count"])).as_deref(),
        Some("{who} took {done} of {count} {{x 100%")
    );
    assert_eq!(
        engine_text("%02d:%.2f %d", &names(&["hh", "rate", "level:int"])).as_deref(),
        Some("{hh:int:02}:{rate:float:2} {level:int}")
    );
    assert_eq!(engine_text("%d %d", &names(&["one"])), None);
    assert_eq!(engine_text("%d", &names(&["one", "two"])), None);
}

fn write(path: &Path, bytes: &[u8]) {
    fs::create_dir_all(path.parent().unwrap()).unwrap();
    fs::write(path, bytes).unwrap();
}

fn table() -> Vec<Entry> {
    vec![
        test_entry(
            "ko.synthetic.progress",
            Source::Client,
            "Synthetic {name}: {done}/{count}",
            &["name", "done", "count"],
        ),
        test_entry(
            "ko.synthetic.wide",
            Source::Client,
            "Synthetic {wide} {{",
            &["wide"],
        ),
        test_entry("ko.synthetic.korean", Source::Client, "합성 {level}", &["level"]),
        test_entry("ko.synthetic.alternative", Source::Client, "Synthetic first", &[]),
        test_entry(
            "ko.synthetic.alternative",
            Source::Client,
            "Synthetic second",
            &[],
        ),
        test_entry("ko.synthetic.big", Source::Client, "Synthetic big", &[]),
        test_entry("ko.synthetic.library", Source::Client, "Synthetic library", &[]),
        test_entry("ko.synthetic.server_only", Source::Client, "Synthetic world", &[]),
        test_entry("ko.setup.synthetic", Source::Setup, "Synthetic label", &[]),
        test_entry("ko.synthetic.world", Source::Server, "Synthetic world", &[]),
        test_entry("ko.synthetic.nested", Source::Server, "Synthetic nested", &[]),
        test_entry("ko.synthetic.missing", Source::Server, "Synthetic missing", &[]),
    ]
}

/// A synthetic client (a program with CP949 and UTF-16LE literals among junk and nulls, the setup tool with a dialog
/// text, a library and a program over the size bound) and a server-programs folder.
fn scanned() -> (tempfile::TempDir, ProgramTexts) {
    let temp = tempfile::tempdir().unwrap();
    let client = temp.path().join("client");
    let mut program = b"MZ\x90\0\x03\0\0\0\x04\0\xff\xffjunk".to_vec();
    program.extend(b"\0Synthetic %s: %d/%u\0");
    program.extend(b"\x01\x02\xc7\xd5\xbc\xba %d\0\xff\xfe");
    // UTF-16LE literals start at even offsets.
    program.resize(program.len().next_multiple_of(2), 0xff);
    program.extend(b"\x05\0\x06\0");
    program.extend(utf16z("Synthetic %s {"));
    program.extend(b"\0\x03Synthetic second\0\x10\x11");
    program.extend([0xab; 64]);
    write(&client.join("KnightOnLine.exe"), &program);
    let mut dialog = vec![0xff, 0xff, 0x80, 0x00];
    dialog.extend(utf16z("Synthetic label"));
    write(&client.join("Option.exe"), &dialog);
    write(&client.join("Launcher.dll"), b"\0Synthetic library\0");
    write(&client.join("Data/Texts.tbl"), b"\0Synthetic library\0");
    let mut big = b"\0Synthetic big\0".to_vec();
    big.resize(4097, 0);
    write(&client.join("Big.exe"), &big);
    let server = temp.path().join("server");
    write(&server.join("World.bin"), b"\x01Synthetic world\0junk");
    write(&server.join("Nested/Other.bin"), b"\0Synthetic nested\0");
    let index = ClientIndex::build(&client).unwrap();
    let files = server_program_files(&server).unwrap();
    assert_eq!(files, [server.join("World.bin")]);
    let texts = scan_with(&table(), &index, &files, 4096).unwrap();
    (temp, texts)
}

#[test]
fn scan_finds_cp949_and_utf16_literals_by_hash() {
    let (_temp, texts) = scanned();
    assert_eq!(
        texts.text("ko.synthetic.progress"),
        Some("Synthetic {name}: {done}/{count}")
    );
    assert_eq!(texts.text("ko.synthetic.korean"), Some("합성 {level}"));
    assert_eq!(texts.text("ko.synthetic.wide"), Some("Synthetic {wide} {{"));
    assert_eq!(texts.text("ko.synthetic.alternative"), Some("Synthetic second"));
    assert_eq!(texts.text("ko.setup.synthetic"), Some("Synthetic label"));
    assert_eq!(texts.text("ko.synthetic.world"), Some("Synthetic world"));
    // Not read: a library, a data file, a program over the bound, a server folder's subfolder; and a client id is
    // not taken from a server program.
    for id in [
        "ko.synthetic.library",
        "ko.synthetic.big",
        "ko.synthetic.nested",
        "ko.synthetic.server_only",
        "ko.synthetic.missing",
    ] {
        assert_eq!(texts.text(id), None, "{id}");
    }
    let client = &texts.summary[&Source::Client];
    assert_eq!(client.files_scanned, ["knightonline.exe"]);
    assert_eq!(client.files_skipped, ["big.exe: larger than 4096 bytes"]);
    assert_eq!(
        client.found.iter().collect::<Vec<_>>(),
        [
            "ko.synthetic.alternative",
            "ko.synthetic.korean",
            "ko.synthetic.progress",
            "ko.synthetic.wide"
        ]
    );
    assert_eq!(
        client.fallback.iter().collect::<Vec<_>>(),
        [
            "ko.synthetic.big",
            "ko.synthetic.library",
            "ko.synthetic.server_only"
        ]
    );
    assert_eq!(texts.summary[&Source::Setup].files_scanned, ["option.exe"]);
    let server = &texts.summary[&Source::Server];
    assert_eq!(server.files_scanned, ["World.bin"]);
    assert_eq!(
        server.fallback.iter().collect::<Vec<_>>(),
        ["ko.synthetic.missing", "ko.synthetic.nested"]
    );
}

/// CONV-014 (Q-2049): a CP949 literal that data runs into with no null between is found when it starts up to 8 bytes
/// into the run, and not further in.
#[test]
fn conv_014_a_run_suffix_up_to_8_bytes_in_is_found_q_2049() {
    let table = [
        test_entry(
            "ko.synthetic.two",
            Source::Client,
            "Synthetic two {count} %",
            &["count"],
        ),
        test_entry("ko.synthetic.eight", Source::Client, "Synthetic eight", &[]),
        test_entry("ko.synthetic.nine", Source::Client, "Synthetic nine", &[]),
    ];
    let mut program = b"\xff\0@ASynthetic two %d %%\0".to_vec();
    program.extend(b"12345678Synthetic eight\0");
    program.extend(b"123456789Synthetic nine\0");
    let texts = scan_files(&table, vec![(Source::Client, "knightonline.exe", program)]);
    assert_eq!(texts.text("ko.synthetic.two"), Some("Synthetic two {count} %"));
    assert_eq!(texts.text("ko.synthetic.eight"), Some("Synthetic eight"));
    assert_eq!(texts.text("ko.synthetic.nine"), None);
}

/// A found original replaces its string where the string namespaces are written; a miss keeps the fallback and is
/// reported by string id and source, and the report holds no text.
#[test]
fn found_texts_are_placed_and_misses_reported_without_text() {
    let (_temp, texts) = scanned();
    let texts = Arc::new(texts);
    let mut report = Report::new(
        crate::report::RunOptions {
            program_texts: Arc::clone(&texts),
            ..Default::default()
        },
        Default::default(),
        BTreeMap::new(),
    );
    texts.record(&mut report);
    let entries: BTreeMap<String, String> = [
        ("ko.synthetic.progress", "Fallback {name} {done} {count}"),
        ("ko.synthetic.missing", "Fallback kept"),
        ("ko.synthetic.other", "Not in the table"),
    ]
    .into_iter()
    .map(|(id, text)| (id.to_owned(), text.to_owned()))
    .collect();
    let asset = crate::strings::namespace("ko", Role::Client, &entries, &mut report).unwrap();
    let written: BTreeMap<String, String> = toml::from_slice(&asset.asset().bytes).unwrap();
    assert_eq!(
        written["ko.synthetic.progress"],
        "Synthetic {name}: {done}/{count}"
    );
    assert_eq!(written["ko.synthetic.missing"], "Fallback kept");
    assert_eq!(written["ko.synthetic.other"], "Not in the table");
    let json = serde_json::to_string(&report).unwrap();
    assert!(
        json.contains("program text ko.synthetic.missing (server) not found"),
        "{json}"
    );
    assert!(
        json.contains("program text ko.synthetic.big (client) not found"),
        "{json}"
    );
    assert!(
        !json.contains("ko.synthetic.progress (client) not found"),
        "{json}"
    );
    for text in ["Synthetic", "합성", "Fallback"] {
        assert!(!json.contains(text), "{text}: {json}");
    }
    // A source with no program read lists its ids as fallen back, without a warning each.
    let only_client = scan_files(&table(), vec![(Source::Client, "only.exe", b"\0".to_vec())]);
    let mut quiet = Report::new(Default::default(), Default::default(), BTreeMap::new());
    only_client.record(&mut quiet);
    assert!(
        quiet
            .warnings
            .iter()
            .all(|warning| warning.file == "client programs")
    );
    assert_eq!(quiet.warnings.len(), 7);
    assert!(
        quiet.program_text[&Source::Server]
            .fallback
            .contains("ko.synthetic.world")
    );
    let summary: serde_json::Value = serde_json::from_str(&json).unwrap();
    assert_eq!(
        summary["program_text"]["client"]["files_scanned"],
        serde_json::json!(["knightonline.exe"])
    );
    assert_eq!(
        summary["program_text"]["server"]["found"],
        serde_json::json!(["ko.synthetic.world"])
    );
}

/// `--server-programs` must name a readable folder outside the output; it is checked before anything is converted
/// (exit code 2).
#[test]
fn server_programs_option_is_validated() {
    let temp = tempfile::tempdir().unwrap();
    let client = temp.path().join("client");
    let server = temp.path().join("server");
    crate::test_support::write_program(&client);
    fs::create_dir_all(&server).unwrap();
    write(&temp.path().join("file"), b"");
    let registry = crate::plugin::Registry::default();
    let run = |programs: &Path, out: &Path| {
        let (mut stdout, mut stderr) = (Vec::new(), Vec::new());
        let code = crate::cli::run(
            &registry,
            [
                "cs-convert".as_ref(),
                "convert".as_ref(),
                "--client".as_ref(),
                client.as_os_str(),
                "--out".as_ref(),
                out.as_os_str(),
                "--server-programs".as_ref(),
                programs.as_os_str(),
            ],
            &mut stdout,
            &mut stderr,
        );
        (code, String::from_utf8(stderr).unwrap())
    };
    let out = temp.path().join("out");
    for programs in [temp.path().join("absent"), temp.path().join("file")] {
        let (code, stderr) = run(&programs, &out);
        assert_eq!(code, 2, "{stderr}");
        assert!(stderr.contains("--server-programs"), "{stderr}");
        assert!(!out.exists());
    }
    let (code, stderr) = run(&server, &server.join("out"));
    assert_eq!(code, 2, "{stderr}");
    assert!(stderr.contains("server programs"), "{stderr}");
    assert!(!server.join("out").exists());
    let (code, stderr) = run(&server, &out);
    assert_eq!(code, 0, "{stderr}");
}

/// The shipped table: hashes only, each source as the decision gives it, placeholders the engine accepts.
#[test]
fn shipped_table_holds_hashes_ids_and_placeholders() {
    let table = super::table().unwrap();
    let mut seen = std::collections::BTreeSet::new();
    for entry in &table {
        assert!(parse_hash(&entry.hash).is_some(), "{}", entry.id);
        assert!(seen.insert((&entry.id, &entry.hash)), "{} repeated", entry.id);
        let base = entry.id.split('@').next().unwrap();
        // The alliance leader page's count line is the client program's own literal (51o §5.8.1, Q-1837), not the
        // server's.
        let expected = if base.starts_with("ko.setup.") {
            Source::Setup
        } else if base == "ko.social.alliance_total" {
            Source::Client
        } else if base.starts_with("ko.war.")
            || base.starts_with("ko.social.")
            || base.starts_with("name_filter.")
        {
            Source::Server
        } else {
            Source::Client
        };
        assert_eq!(entry.source, expected, "{}", entry.id);
        for name in &entry.placeholders {
            let slot = format!("{{{name}}}");
            assert_eq!(
                engine_placeholder(&slot),
                Some(slot.len()),
                "{}: {name}",
                entry.id
            );
        }
    }
    let ids: std::collections::BTreeSet<_> = table.iter().map(|entry| entry.id.as_str()).collect();
    for id in [
        "ko.front.version",
        "ko.front.stat.mp",
        "quests.progress.kill",
        "ko.seal.slot",
        "ko.extra.no_pet",
        "familiars.none_worn",
        "ko.setup.title",
        "ko.social.alliance_total",
        // Q-2488: the 26xx warp list's levels line.
        "warp.levels",
        // Q-2526: the report list's typed word.
        "ko.cmd.report_list",
        // Q-2679: the event panel's program lines.
        "ko.room_event.completed",
        "ko.room_event.victory.1",
        "ko.war.temple.upcoming",
        "ko.war.notice@wrapper",
        "ko.war.keeper.90@template_inner",
        "ko.war.clock@no_ampm",
        "name_filter.9",
    ] {
        assert!(ids.contains(id), "{id}");
    }
}

/// KOP-078: each loading phase with a text is the client program's own wording. The repository holds no stock text,
/// so the phases are checked against the shipped table: one client entry per phase, with KOP-078's placeholders in
/// order, and a fallback that uses the same ones. `zone` has an empty text and no entry.
#[test]
fn kop_078_loading_phases_are_program_texts() {
    const PHASES: [(&str, &[&str]); 13] = [
        ("start", &[]),
        ("effects", &["percent"]),
        ("terrain_alloc", &[]),
        ("terrain_patches", &["percent"]),
        ("grass", &["percent"]),
        ("terrain_tiles", &["percent"]),
        ("terrain_lightmap", &["percent"]),
        ("water", &[]),
        ("colour_map", &["percent"]),
        ("objects", &["percent"]),
        ("object_effects", &["percent"]),
        ("characters", &["percent"]),
        ("world_data", &["page", "count"]),
    ];
    let table = super::table().unwrap();
    let fallbacks: BTreeMap<String, String> =
        toml::from_str(include_str!("../../profile-source/strings/en/ko.front.toml")).unwrap();
    let loading = |entry: &&Entry| entry.id.starts_with("ko.front.loading.");
    assert_eq!(table.iter().filter(loading).count(), PHASES.len());
    for (phase, placeholders) in PHASES {
        let id = format!("ko.front.loading.{phase}");
        let [entry] = table
            .iter()
            .filter(|entry| entry.id == id)
            .collect::<Vec<_>>()
            .try_into()
            .unwrap();
        assert_eq!(entry.source, Source::Client, "{id}");
        assert_eq!(entry.placeholders, placeholders, "{id}");
        let fallback = &fallbacks[&id];
        let used: Vec<_> = tokens(fallback)
            .filter_map(|token| match token {
                Token::Marker(marker) => Some(marker.trim_matches(['{', '}']).to_owned()),
                Token::Text(_) => None,
            })
            .collect();
        assert_eq!(used, placeholders, "{id} fallback");
    }
    assert_eq!(fallbacks["ko.front.loading.zone"], "");
}
