//! T-CONV-17 (CONV-084, Q-2218): `triage` on synthetic support ZIPs.

use std::{
    fs,
    io::{BufRead, BufReader, ErrorKind, Read, Write},
    net::TcpListener,
    path::{Path, PathBuf},
    sync::{Arc, Mutex},
};

use ko_formats::tbl::{Cell, Column, Table};
use serde_json::{Value, json};

use super::{archive::MAX_ENTRY, http::Tracker, triage};
use crate::test_support::tbl;

/// A ZIP of `entries` (name, bytes), deflated, as the support ZIP is written.
fn zip(entries: &[(&str, Vec<u8>)]) -> Vec<u8> {
    let mut out = Vec::new();
    let mut directory = Vec::new();
    for (name, data) in entries {
        let mut encoder = flate2::write::DeflateEncoder::new(Vec::new(), flate2::Compression::fast());
        encoder.write_all(data).unwrap();
        let deflated = encoder.finish().unwrap();
        let crc = crc32fast::hash(data);
        let offset = out.len() as u32;
        let mut header = Vec::new();
        header.extend(0x0403_4b50_u32.to_le_bytes());
        header.extend([20, 0, 0, 0, 8, 0, 0, 0, 0, 0]);
        header.extend(crc.to_le_bytes());
        header.extend((deflated.len() as u32).to_le_bytes());
        header.extend((data.len() as u32).to_le_bytes());
        header.extend((name.len() as u16).to_le_bytes());
        header.extend(0_u16.to_le_bytes());
        out.extend(&header);
        out.extend(name.as_bytes());
        out.extend(&deflated);
        directory.extend(0x0201_4b50_u32.to_le_bytes());
        directory.extend([20, 3, 20, 0, 0, 0, 8, 0, 0, 0, 0, 0]);
        directory.extend(crc.to_le_bytes());
        directory.extend((deflated.len() as u32).to_le_bytes());
        directory.extend((data.len() as u32).to_le_bytes());
        directory.extend((name.len() as u16).to_le_bytes());
        directory.extend([0; 8]);
        directory.extend((0o100_644_u32 << 16).to_le_bytes());
        directory.extend(offset.to_le_bytes());
        directory.extend(name.as_bytes());
    }
    let start = out.len() as u32;
    out.extend(&directory);
    out.extend(0x0605_4b50_u32.to_le_bytes());
    out.extend([0; 4]);
    out.extend((entries.len() as u16).to_le_bytes());
    out.extend((entries.len() as u16).to_le_bytes());
    out.extend((directory.len() as u32).to_le_bytes());
    out.extend(start.to_le_bytes());
    out.extend([0; 2]);
    out
}

fn column(code: u32) -> Column {
    match code {
        1 => Column::I8,
        2 => Column::U8,
        3 => Column::I16,
        4 => Column::U16,
        5 => Column::I32,
        6 => Column::U32,
        7 => Column::String,
        8 => Column::F32,
        9 => Column::F64,
        _ => Column::I64,
    }
}

/// One row of `columns`, its key `key`, its strings `text`.
fn row(columns: &[Column], key: u32, text: &str) -> Vec<Cell> {
    columns
        .iter()
        .enumerate()
        .map(|(index, column)| match (index, column) {
            (0, _) => Cell::U32(key),
            (_, Column::I8) => Cell::I8(3),
            (_, Column::U8) => Cell::U8(3),
            (_, Column::I16) => Cell::I16(3),
            (_, Column::U16) => Cell::U16(3),
            (_, Column::I32) => Cell::I32(3),
            (_, Column::U32) => Cell::U32(0xdead_beef),
            (_, Column::String) => Cell::String(text.as_bytes().to_vec()),
            (_, Column::F32) => Cell::F32(3.0),
            (_, Column::F64) => Cell::F64(3.0),
            (_, Column::I64) => Cell::I64(3),
        })
        .collect()
}

fn entry(source: &str, path: &str, format: &str, status: &str, why: &str, bytes: &[u8]) -> Value {
    json!({"source": source, "path": path, "format": format, "status": status, "why": why, "size": bytes.len(),
           "sha256": "00"})
}

const NEW_COLUMNS: [Column; 4] = [Column::U32, Column::U32, Column::String, Column::U8];
const SECRET: &str = "SECRETVALUE";

/// The two ZIPs: one whose damaged table has a layout a fingerprint holds, one with a new table layout, a new
/// texture header, a `..` entry and an oversized entry.
fn zips(root: &Path) -> (PathBuf, PathBuf) {
    let fingerprint = crate::studio::detect::fingerprints()
        .iter()
        .find(|fingerprint| fingerprint.version == crate::studio::Version::Ko1534)
        .unwrap();
    let (known_file, codes) = fingerprint.tables.iter().next().unwrap();
    let known_columns: Vec<Column> = codes.iter().map(|code| column(*code)).collect();
    let known_table = tbl(&known_columns, &[row(&known_columns, 1, "a")]);
    let known_inventory = json!({"files": [
        entry("client-1", known_file, "tbl", "damaged", "KOP-010: expected 9 columns, found 10", &known_table),
        {"source": "client-1", "path": "ui/fine.dxt", "status": "converted"},
    ]});
    let known = zip(&[
        (
            "versions.json",
            serde_json::to_vec(&json!({"sources": [
            {"id": "client-1", "version": "ko1534", "client_says": "1534",
             "fingerprint": "the file set and the 85 table layouts of ko1534 match"}]}))
            .unwrap(),
        ),
        ("inventory.json", serde_json::to_vec(&known_inventory).unwrap()),
        (&format!("files/client-1/{known_file}"), known_table),
    ]);
    let new_table = tbl(
        &NEW_COLUMNS,
        &[
            row(&NEW_COLUMNS, 77_001, SECRET),
            row(&NEW_COLUMNS, 77_002, SECRET),
        ],
    );
    let mut texture = b"NTX9".to_vec();
    texture.extend([0x11; 60]);
    texture.extend(SECRET.as_bytes());
    let new_inventory = json!({"files": [
        entry("client-1", "data/new_us.tbl", "tbl", "unknown", "KOP-010: expected 3 columns for new, found 4", &new_table),
        entry("client-1", "ui/new.dxt", "dxt", "unknown", "unknown texture header 4e545839", &texture),
    ]});
    let new = zip(&[
        ("versions.json", serde_json::to_vec(&json!({"sources": [
            {"id": "client-1", "version": "ko2145", "client_says": "2145", "fingerprint": "ko2145 matches"}]})).unwrap()),
        ("inventory.json", serde_json::to_vec(&new_inventory).unwrap()),
        ("files/client-1/data/new_us.tbl", new_table),
        ("files/client-1/ui/new.dxt", texture),
        ("files/../escape.dxt", b"never read".to_vec()),
        ("files/client-1/huge.bin", vec![0; MAX_ENTRY as usize + 1]),
    ]);
    let (known_path, new_path) = (root.join("known.zip"), root.join("new.zip"));
    fs::write(&known_path, known).unwrap();
    fs::write(&new_path, new).unwrap();
    (known_path, new_path)
}

fn read_json(path: &Path) -> Value {
    serde_json::from_slice(&fs::read(path).unwrap()).unwrap()
}

fn drafts(out: &Path) -> Vec<String> {
    let mut names: Vec<String> = fs::read_dir(out.join("issues"))
        .unwrap()
        .map(|entry| entry.unwrap().file_name().into_string().unwrap())
        .collect();
    names.sort();
    names
}

/// T-CONV-17: the known ZIP is counted; the new one gives exactly two drafts and its two bad entries are refused by
/// name; a second run with the same seen list drafts none; a draft holds at most 64 bytes of any file; and without
/// `--open` no connection is made.
#[test]
fn t_conv_17_triage_counts_drafts_and_refuses() {
    let temp = tempfile::tempdir().unwrap();
    let (known, new) = zips(temp.path());
    let listener = TcpListener::bind("127.0.0.1:0").unwrap();
    listener.set_nonblocking(true).unwrap();
    let out = temp.path().join("out");
    let args = ["cs-convert", "triage"]
        .map(std::ffi::OsString::from)
        .into_iter()
        .chain([
            known.clone().into(),
            new.clone().into(),
            "--out".into(),
            out.clone().into(),
        ]);
    let (mut stdout, mut stderr) = (Vec::new(), Vec::new());
    let code = crate::cli::run(&crate::test_support::registry(), args, &mut stdout, &mut stderr);
    assert_eq!(code, 0, "{}", String::from_utf8_lossy(&stderr));
    assert_eq!(
        listener.accept().map(|_| ()).unwrap_err().kind(),
        ErrorKind::WouldBlock
    );

    let report = read_json(&out.join("triage.json"));
    let zips = report["zips"].as_array().unwrap();
    assert_eq!(zips[0]["counts"]["flagged"], 1);
    assert_eq!(
        (&zips[0]["counts"]["known"], &zips[0]["counts"]["new"]),
        (&json!(1), &json!(0))
    );
    assert_eq!(
        (&zips[1]["counts"]["new"], &zips[1]["counts"]["keys"]),
        (&json!(2), &json!(2))
    );
    let refused: Vec<&str> = zips[1]["refused_entries"]
        .as_array()
        .unwrap()
        .iter()
        .map(|refused| refused["entry"].as_str().unwrap())
        .collect();
    assert_eq!(refused, ["files/../escape.dxt", "files/client-1/huge.bin"]);
    let names = drafts(&out);
    assert_eq!(names.len(), 2, "{names:?}");
    let titles: Vec<&str> = report["new"]
        .as_array()
        .unwrap()
        .iter()
        .map(|new| new["title"].as_str().unwrap())
        .collect();
    assert!(
        titles
            .iter()
            .any(|title| title.starts_with("support: ko2145 tbl ")),
        "{titles:?}"
    );
    assert!(
        titles
            .iter()
            .any(|title| title.starts_with("support: ko2145 dxt ")),
        "{titles:?}"
    );
    for name in &names {
        let draft = fs::read_to_string(out.join("issues").join(name)).unwrap();
        assert!(
            draft.contains("Claimed builds:** 2145") && draft.contains("`new.zip`"),
            "{draft}"
        );
        // At most 64 bytes of a file, in hex: the texture's marker past them never shows.
        assert!(
            !draft.contains(SECRET) && !draft.contains(&super::hex(SECRET.as_bytes())),
            "{draft}"
        );
    }

    // A second run with the same seen list drafts none and counts the two as seen.
    let again = temp.path().join("again");
    let seen = out.join("seen.json");
    let lines = triage(&[known, new], &again, Some(&seen), None).unwrap();
    assert!(drafts(&again).is_empty(), "{lines:?}");
    assert_eq!(
        read_json(&again.join("triage.json"))["zips"][1]["counts"]["seen"],
        2
    );
}

/// T-CONV-17: a fixture of the new table has its container and layout, and no source byte past its header.
#[test]
fn t_conv_17_a_fixture_keeps_the_layout_alone() {
    let temp = tempfile::tempdir().unwrap();
    let (_, new) = zips(temp.path());
    let out = temp.path().join("fixtures");
    super::fixture(&new, "client-1/data/new_us.tbl", &out).unwrap();
    let source = Table::from_slice(&tbl(&NEW_COLUMNS, &[row(&NEW_COLUMNS, 77_001, SECRET)])).unwrap();
    let bytes = fs::read(out.join("new_us.tbl")).unwrap();
    let fixture = Table::from_slice(&bytes).unwrap();
    assert_eq!(fixture.columns, source.columns);
    assert!(fixture.rows.values().all(|cells| {
        cells.iter().all(|cell| {
            !matches!(cell, Cell::U32(0xdead_beef)) && cell.string_bytes() != Some(SECRET.as_bytes())
        })
    }));
    assert!(!fixture.rows.contains_key(&77_001) && !fixture.rows.contains_key(&77_002));
    // The texture keeps its 16-byte signature; past it every byte is generated.
    super::fixture(&new, "files/client-1/ui/new.dxt", &out).unwrap();
    let texture = fs::read(out.join("new.dxt")).unwrap();
    assert!(texture.starts_with(b"NTX9"));
    assert!(
        !texture
            .windows(SECRET.len())
            .any(|window| window == SECRET.as_bytes())
    );
    // A settings or database entry is refused, and so is a refused entry.
    let settings = temp.path().join("settings.zip");
    fs::write(
        &settings,
        zip(&[("files/client-1/option.ini", b"[a]\nb=1\n".to_vec())]),
    )
    .unwrap();
    let error = super::fixture(&settings, "files/client-1/option.ini", &out).unwrap_err();
    assert!(error.contains("settings"), "{error}");
    let error = super::fixture(&new, "files/client-1/huge.bin", &out).unwrap_err();
    assert!(error.contains("over 64 MB"), "{error}");
}

/// CONV-084 `--open`, against a mock tracker: each new draft is opened with the `support` label, and a title already
/// there is skipped.
#[test]
fn conv_084_open_posts_new_titles_to_a_mock_tracker() {
    let temp = tempfile::tempdir().unwrap();
    let (known, new) = zips(temp.path());
    let first = temp.path().join("first");
    triage(&[known.clone(), new.clone()], &first, None, None).unwrap();
    let titles: Vec<String> = read_json(&first.join("triage.json"))["new"]
        .as_array()
        .unwrap()
        .iter()
        .map(|new| new["title"].as_str().unwrap().to_owned())
        .collect();
    let existing = titles[0].clone();

    let listener = TcpListener::bind("127.0.0.1:0").unwrap();
    let address = listener.local_addr().unwrap();
    let posted = Arc::new(Mutex::new(Vec::<(String, Value)>::new()));
    let server = {
        let (posted, existing) = (Arc::clone(&posted), existing.clone());
        std::thread::spawn(move || {
            for stream in listener.incoming() {
                let mut stream = stream.unwrap();
                let mut reader = BufReader::new(stream.try_clone().unwrap());
                let mut request = String::new();
                reader.read_line(&mut request).unwrap();
                let (mut length, mut auth) = (0, String::new());
                loop {
                    let mut line = String::new();
                    reader.read_line(&mut line).unwrap();
                    if line == "\r\n" {
                        break;
                    }
                    let lower = line.to_ascii_lowercase();
                    if let Some(value) = lower.strip_prefix("content-length:") {
                        length = value.trim().parse().unwrap();
                    }
                    if lower.starts_with("authorization:") {
                        auth = line.trim().to_owned();
                    }
                }
                let mut body = vec![0; length];
                reader.read_exact(&mut body).unwrap();
                let answer = if request.starts_with("GET /api/v1/repos/o/r/issues?") {
                    json!([{"title": existing}]).to_string()
                } else if request.starts_with("GET /api/v1/repos/o/r/labels") {
                    json!([{"id": 7, "name": "support"}, {"id": 8, "name": "other"}]).to_string()
                } else if request.starts_with("POST /api/v1/repos/o/r/issues ") {
                    posted
                        .lock()
                        .unwrap()
                        .push((auth, serde_json::from_slice(&body).unwrap()));
                    "{}".to_owned()
                } else if request.starts_with("GET /stop") {
                    let _ = stream.write_all(b"HTTP/1.1 200 OK\r\nContent-Length: 0\r\n\r\n");
                    return;
                } else {
                    panic!("unexpected request {request}");
                };
                let _ = write!(
                    stream,
                    "HTTP/1.1 200 OK\r\nContent-Type: application/json\r\nContent-Length: {}\r\n\r\n{answer}",
                    answer.len()
                );
            }
        })
    };
    let tracker = Tracker::new(
        &format!("http://{address}/api/v1/repos/o/r/"),
        Some("secret".into()),
    )
    .unwrap();
    let lines = triage(&[known, new], &temp.path().join("opened"), None, Some(&tracker)).unwrap();
    let _ = std::net::TcpStream::connect(address)
        .and_then(|mut stream| stream.write_all(b"GET /stop HTTP/1.1\r\n\r\n"));
    server.join().unwrap();
    let posted = posted.lock().unwrap();
    assert_eq!(posted.len(), 1, "{lines:?}");
    let (auth, issue) = &posted[0];
    assert_eq!(auth, "Authorization: token secret");
    assert_eq!(issue["title"], titles[1]);
    assert_eq!(issue["labels"], json!([7]));
    assert!(
        issue["body"]
            .as_str()
            .unwrap()
            .starts_with(&format!("# {}", titles[1]))
    );
    assert!(
        lines
            .iter()
            .any(|line| line == &format!("open: {existing}: already in the tracker"))
    );
    assert!(Tracker::new("https://example.invalid/x", None).is_err());
}

/// CONV-084: a layout's runs of one type are counted (`u32 2×s 17×i32`), and every type has its short name.
#[test]
fn conv_084_layouts_count_runs_and_name_every_type() {
    let columns: Vec<Column> = [Column::U32, Column::String, Column::String]
        .into_iter()
        .chain([Column::I32; 17])
        .collect();
    assert_eq!(super::layout(&columns), "u32 2×s 17×i32");
    assert_eq!(
        super::layout(&[Column::U32, Column::U32, Column::String, Column::U32]),
        "2×u32 s u32"
    );
    let all = (1..=10).map(column).collect::<Vec<_>>();
    assert_eq!(super::layout(&all), "i8 u8 i16 u16 i32 u32 s f32 f64 i64");
}

/// CONV-084: a reason's numbers become `#`, one for each run of digits, so files that fail alike share a key.
#[test]
fn conv_084_reasons_lose_their_numbers() {
    assert_eq!(
        super::normalised("KOP-010: expected 9 columns, found 10"),
        "KOP-#: expected # columns, found #"
    );
    assert_eq!(super::normalised("a1b22c"), "a#b#c");
    assert_eq!(super::normalised("no digits"), "no digits");
}

/// CONV-084: a table's stem drops a two-letter tail (`_us`, `_st`) whatever its case, and nothing else.
#[test]
fn conv_084_a_table_stem_drops_a_two_letter_tail() {
    for (path, stem) in [
        ("Data/Item_Org_ST.tbl", "data/item_org"),
        ("data/zones_us.tbl", "data/zones"),
        ("data/zones.tbl", "data/zones"),
        ("data/skill_abc.tbl", "data/skill_abc"),
        ("data/item_1x.tbl", "data/item_1x"),
        ("data/item_x.tbl", "data/item_x"),
        ("data/readme", "data/readme"),
    ] {
        assert_eq!(super::table_stem(path), stem, "{path}");
    }
}

/// CONV-084: a ZIP's hash is the SHA-256 of all of it, read in 64 KiB pieces.
#[test]
fn conv_084_a_file_hash_covers_every_byte() {
    use sha2::{Digest, Sha256};
    let temp = tempfile::tempdir().unwrap();
    let path = temp.path().join("file");
    for bytes in [
        Vec::new(),
        b"abc".to_vec(),
        (0..200_000_u32).map(|n| n as u8).collect(),
    ] {
        fs::write(&path, &bytes).unwrap();
        assert_eq!(
            super::file_hash(&path).unwrap(),
            super::hex(&Sha256::digest(&bytes))
        );
    }
}

/// CONV-084: a table fixture's rows are generated: key `row + 1`, small numbers `(row × 7 + column) mod 100` and
/// floats `row + 0.5`, with the source's columns.
#[test]
fn conv_084_a_table_fixture_generates_its_rows() {
    let columns = [
        Column::U32,
        Column::I32,
        Column::U8,
        Column::I16,
        Column::U32,
        Column::I64,
        Column::F32,
        Column::F64,
    ];
    let source = tbl(&columns, &[row(&columns, 77_001, SECRET)]);
    let (bytes, _) = super::table_fixture(&source).unwrap();
    let table = Table::from_slice(&bytes).unwrap();
    assert_eq!(table.columns, columns);
    assert_eq!(table.row_order, [1, 2, 3, 4]);
    for row in 0..super::FIXTURE_ROWS {
        let small = |index: u32| (row * 7 + index) % 100;
        let cells = &table.rows[&(row + 1)];
        assert_eq!(
            cells[1..6],
            [
                Cell::I32(small(1) as i32),
                Cell::U8(small(2) as u8),
                Cell::I16(small(3) as i16),
                Cell::U32(small(4)),
                Cell::I64(i64::from(small(5))),
            ]
        );
        assert_eq!(cells[6], Cell::F32(row as f32 + 0.5));
        assert_eq!(cells[7], Cell::F64(f64::from(row) + 0.5));
    }
}

/// CONV-084: a flagged file's copy in the ZIP gives its signature (its first 16 bytes); a nested archive is never
/// read, so it has none.
#[test]
fn conv_084_a_nested_archive_is_never_read_for_a_signature() {
    let temp = tempfile::tempdir().unwrap();
    let mut texture = b"NTX9".to_vec();
    texture.extend([0x22; 40]);
    let inner = zip(&[("inner.dxt", texture.clone())]);
    let inventory = json!({"files": [
        entry("client-1", "ui/odd.tex", "dxt", "unknown", "unknown texture header", &texture),
        entry("client-1", "ui/pack.zip", "zip", "unknown", "an archive in the client folder", &inner),
    ]});
    let path = temp.path().join("support.zip");
    fs::write(
        &path,
        zip(&[
            ("inventory.json", serde_json::to_vec(&inventory).unwrap()),
            ("files/client-1/ui/odd.tex", texture.clone()),
            ("files/client-1/ui/pack.zip", inner),
        ]),
    )
    .unwrap();
    let out = temp.path().join("out");
    super::triage(&[path], &out, None, None).unwrap();
    let signatures: Vec<String> = drafts(&out)
        .iter()
        .flat_map(|name| {
            fs::read_to_string(out.join("issues").join(name))
                .unwrap()
                .lines()
                .map(str::to_owned)
                .collect::<Vec<_>>()
        })
        .filter_map(|line| {
            line.strip_prefix("- **Signature:** `")
                .map(|rest| rest.trim_end_matches('`').to_owned())
        })
        .collect();
    assert!(signatures.contains(&super::hex(&texture[..16])), "{signatures:?}");
    assert!(
        signatures.contains(&"zip: not in the ZIP".to_owned()),
        "{signatures:?}"
    );
    // The inventory's format names the kind, whatever the file's extension.
    let report = read_json(&out.join("triage.json"));
    let titles: Vec<&str> = report["new"]
        .as_array()
        .unwrap()
        .iter()
        .map(|new| new["title"].as_str().unwrap())
        .collect();
    assert!(titles.iter().any(|title| title.contains(" dxt ")), "{titles:?}");
    assert!(!titles.iter().any(|title| title.contains(" tex ")), "{titles:?}");
}

/// CONV-084: a seen list that can't be read for any reason but its absence stops the run, naming it.
#[test]
fn conv_084_an_unreadable_seen_list_stops_the_run() {
    let temp = tempfile::tempdir().unwrap();
    let (known, _) = zips(temp.path());
    let seen = temp.path().join("seen-dir");
    fs::create_dir(&seen).unwrap();
    let error = super::triage(
        std::slice::from_ref(&known),
        &temp.path().join("out"),
        Some(&seen),
        None,
    )
    .unwrap_err();
    assert!(error.starts_with(&seen.display().to_string()), "{error}");
    let missing = temp.path().join("missing.json");
    super::triage(&[known], &temp.path().join("out2"), Some(&missing), None).unwrap();
}
