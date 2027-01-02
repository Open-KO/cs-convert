use std::fs;
use std::sync::atomic::{AtomicUsize, Ordering};

use super::*;

struct Fixture(PathBuf);

impl Fixture {
    fn new() -> Self {
        static SEQUENCE: AtomicUsize = AtomicUsize::new(0);
        let dir = std::env::temp_dir().join(format!(
            "server-export-{}-{}",
            std::process::id(),
            SEQUENCE.fetch_add(1, Ordering::Relaxed)
        ));
        fs::create_dir(&dir).unwrap();
        Self(dir)
    }

    fn minimal() -> Self {
        let fixture = Self::new();
        fixture.write("export.toml", "format = 1\nrow_order = 'database'\n");
        fs::create_dir(fixture.0.join("maps")).unwrap();
        fixture.write("maps/test.SMD", [0xff]);
        for schema in TABLES.iter().filter(|schema| schema.required) {
            fixture.table(schema.name, &[]);
        }
        fixture.table("HOME", &[&[("Nation", "1")], &[("Nation", "2")]]);
        fixture.table("ZONE_INFO", &[&[]]);
        fixture.table("LEVEL_UP", &[&[]]);
        fixture
    }

    fn write(&self, name: &str, content: impl AsRef<[u8]>) {
        fs::write(self.0.join(name), content).unwrap();
    }

    fn table(&self, name: &str, rows: &[&[(&str, &str)]]) {
        let schema = TABLES.iter().find(|schema| schema.name == name).unwrap();
        let columns: Vec<_> = schema
            .columns
            .iter()
            .filter(|column| {
                column.default.is_none()
                    || rows
                        .iter()
                        .copied()
                        .flatten()
                        .any(|(name, _)| column.name == *name)
            })
            .collect();
        let mut csv = columns
            .iter()
            .map(|column| column.name.as_ref())
            .collect::<Vec<_>>()
            .join(",");
        csv.push('\n');
        for row in rows {
            csv.push_str(
                &columns
                    .iter()
                    .map(|column| {
                        row.iter()
                            .find(|(name, _)| column.name == *name)
                            .map(|(_, value)| *value)
                            .unwrap_or_else(|| match column.name.as_ref() {
                                "strZoneName" => "test.smd",
                                "Exec1" | "Exec2" | "Exec3" => "1",
                                "ActType" | "RegenType" | "DotCnt" | "Type" if name != "EVENT" => "0",
                                "path" => "",
                                _ => column.default.unwrap_or("1"),
                            })
                    })
                    .collect::<Vec<_>>()
                    .join(","),
            );
            csv.push('\n');
        }
        self.write(&format!("{name}.csv"), csv);
    }

    fn open(&self) -> Result<ServerExport, ExportError> {
        ServerExport::open(&self.0, None)
    }
}

impl Drop for Fixture {
    fn drop(&mut self) {
        fs::remove_dir_all(&self.0).unwrap();
    }
}

/// SVD-140 (Q-1832): the map folder and file names match ignoring case, and the stock server's `Map/` folder, as
/// copied, holds the map files as `maps/` does.
#[test]
fn svd_140_the_stock_map_folder_is_the_maps_folder() {
    let fixture = Fixture::minimal();
    fs::remove_dir_all(fixture.0.join("maps")).unwrap();
    fs::create_dir(fixture.0.join("Map")).unwrap();
    fixture.write("Map/Test.SMD", [0xff]);
    let export = fixture.open().unwrap();
    let names: Vec<_> = export
        .maps
        .iter()
        .map(|path| path.to_string_lossy().replace('\\', "/"))
        .collect();
    assert_eq!(names, ["Map/Test.SMD"]);
    // Another folder name's files are unknown (SVD-105(2), Q-2163): listed, never opened.
    fs::create_dir(fixture.0.join("Mapz")).unwrap();
    fixture.write("Mapz/other.smd", [0xff]);
    let export = fixture.open().unwrap();
    assert_eq!(export.unknown_files, [Path::new("Mapz/other.smd")]);
}

#[test]
fn t_svd_05_classification_and_header_refusal() {
    let fixture = Fixture::minimal();
    // Directories can be enumerated, but neither dangling link has a readable target.
    #[cfg(unix)]
    {
        use std::os::unix::fs::symlink;
        for name in ["unknown.csv", "maps/unknown.txt"] {
            symlink(fixture.0.join("missing-target"), fixture.0.join(name)).unwrap();
        }
    }
    #[cfg(not(unix))]
    for name in ["unknown.csv", "maps/unknown.txt"] {
        fixture.write(name, [0xff]);
    }
    // SVD-105(2) (Q-2163): listed as unknown, never opened; the run goes on.
    let export = fixture.open().unwrap();
    assert_eq!(
        export.unknown_files,
        [Path::new("maps/unknown.txt"), Path::new("unknown.csv")]
    );
    for name in ["unknown.csv", "maps/unknown.txt"] {
        fs::remove_file(fixture.0.join(name)).unwrap();
    }
    // A map file is only taken directly under maps/: a deeper one is unknown.
    fs::create_dir_all(fixture.0.join("maps/nested")).unwrap();
    fixture.write("maps/nested/deep.smd", [0xff]);
    let export = fixture.open().unwrap();
    assert!(export.maps.iter().all(|map| !map.starts_with("maps/nested")));
    assert_eq!(export.unknown_files, [Path::new("maps/nested/deep.smd")]);
    fs::remove_dir_all(fixture.0.join("maps/nested")).unwrap();
    fixture.write("K_WARPINFO.CSV", [0xff]);
    assert_eq!(
        fixture.open().unwrap().accepted_not_read["K_WARPINFO"],
        Path::new("K_WARPINFO.CSV")
    );
    fixture.write("LEVEL_UP.csv", b"level,Exp,strAccountID\n\xff,\"truncated");
    let error = fixture.open().unwrap_err();
    assert_eq!(error.line, Some(1));
    assert_eq!(error.reason, "forbidden column strAccountID");
    for schema in TABLES {
        for column in schema.columns {
            assert!(!forbidden(&column.name), "{}.{}", schema.name, column.name);
        }
    }
    assert!(forbidden("someCHARacter"));
    assert!(!forbidden("STRNAME"));
}

#[test]
fn start_position_is_optional_and_checks_stored_integer_ranges() {
    let fixture = Fixture::minimal();
    assert!(!fixture.open().unwrap().tables.contains_key("START_POSITION"));
    fixture.write(
        "START_POSITION.csv",
        b"ZoneID,sKarusX,sKarusZ,sElmoradX,sElmoradZ,bRangeX,bRangeZ,sElmoGateZ
\
          255,-32768,32767,0,-1,0,255,\xff
\
          256,1,2,3,4,5,6,ignored
\
          1,-32769,2,3,4,5,6,ignored
\
          2,1,2,3,32768,5,6,ignored
\
          3,1,2,3,4,256,6,\xff
",
    );
    let export = fixture.open().unwrap();
    let table = &export.tables["START_POSITION"];
    assert_eq!(table.input_rows, 5);
    assert_eq!(table.rows.len(), 1);
    assert_eq!(table.cell(&table.rows[0], "ZoneID"), Some(&Cell::Integer(255)));
    assert_eq!(table.cell(&table.rows[0], "sElmoGateZ"), None);
    let gate_findings: Vec<_> = export
        .findings
        .iter()
        .filter(|finding| finding.column.as_deref() == Some("sElmoGateZ"))
        .collect();
    assert_eq!(gate_findings.len(), 1);
    assert_eq!(gate_findings[0].severity, Severity::Warning);
    assert_eq!(gate_findings[0].line, 2);
}

#[test]
fn t_svd_06_encodings_and_csv_forms() {
    let fixture = Fixture::minimal();
    for (name, non_utf8, codec) in [
        ("한글", "cp949", encoding_rs::EUC_KR),
        ("café", "windows-1252", encoding_rs::WINDOWS_1252),
    ] {
        fixture.table("K_MONSTER", &[&[("strName", name)]]);
        let path = fixture.0.join("K_MONSTER.csv");
        let baseline = fs::read_to_string(&path).unwrap();
        let expected = fixture.open().unwrap().tables.remove("K_MONSTER").unwrap().rows;
        fs::rename(path, fixture.0.join("k_monster.CSV")).unwrap();
        for (label, encoding, bom, quoted, reverse, newline) in [
            ("utf-8", encoding_rs::UTF_8, false, false, true, "\n"),
            ("utf-8", encoding_rs::UTF_8, true, true, false, "\r\n"),
            (non_utf8, codec, false, true, true, "\r\n"),
            (non_utf8, codec, false, false, false, "\n"),
        ] {
            fixture.write("export.toml", format!("format = 1\nencoding = '{label}'\n"));
            let mut data = if bom { vec![0xef, 0xbb, 0xbf] } else { Vec::new() };
            for line in baseline.lines() {
                let mut fields: Vec<_> = line.split(',').collect();
                if reverse {
                    fields.reverse();
                }
                let line = fields
                    .into_iter()
                    .map(|field| {
                        if quoted {
                            format!("\"{field}\"")
                        } else {
                            field.to_owned()
                        }
                    })
                    .collect::<Vec<_>>()
                    .join(",")
                    + newline;
                let (encoded, _, failed) = encoding.encode(&line);
                assert!(!failed);
                data.extend_from_slice(&encoded);
            }
            fixture.write("k_monster.CSV", data);
            assert_eq!(fixture.open().unwrap().tables["K_MONSTER"].rows, expected);
        }
        fs::remove_file(fixture.0.join("k_monster.CSV")).unwrap();
        fixture.write("export.toml", "format = 1");
    }
    assert_eq!(
        csv::fields(b"\"a,\"\"b\"\"\",").unwrap(),
        [b"a,\"b\"".as_slice(), b""]
    );
}

#[test]
fn t_svd_07_structure() {
    let fixture = Fixture::minimal();
    for (file, bytes, reason) in [
        (
            "export.toml",
            b"format = 2".as_slice(),
            "format must be the integer 1",
        ),
        ("export.toml", b"format = 1\nextra = 4", "unknown key extra"),
        ("LEVEL_UP.csv", b"level", "missing required column Exp"),
        ("LEVEL_UP.csv", b"level,Exp,EXP", "duplicate column EXP"),
        (
            "LEVEL_UP.csv",
            b"level,Exp\n1,\xff",
            "column Exp: cannot decode CSV in the declared encoding",
        ),
    ] {
        let original = fs::read(fixture.0.join(file)).unwrap();
        fixture.write(file, bytes);
        assert_eq!(fixture.open().unwrap_err().reason, reason);
        fixture.write(file, original);
    }
    // SVD-101 (Q-1549): the optional `timer` table holds five integers and nothing else.
    for (timer, reason) in [
        ("timer = 4", "timer must be a table"),
        (
            "timer = { year = 1, month = 2, date = 3, hour = 4 }",
            "timer requires weather",
        ),
        (
            "timer = { month = 2, date = 3, hour = 4, weather = 1 }",
            "timer requires year",
        ),
        (
            "timer = { year = 1, month = '2', date = 3, hour = 4, weather = 1 }",
            "timer.month must be an integer",
        ),
        (
            "timer = { year = -1, month = 2, date = 3, hour = 4, weather = 1 }",
            "timer.year must be from 0 to 4294967295",
        ),
        (
            "timer = { year = 1, month = 13, date = 3, hour = 4, weather = 1 }",
            "timer.month must be from 0 to 12",
        ),
        (
            "timer = { year = 1, month = 2, date = 31, hour = 4, weather = 1 }",
            "timer.date must be from 0 to 30",
        ),
        (
            "timer = { year = 1, month = 2, date = 3, hour = 24, weather = 1 }",
            "timer.hour must be from 0 to 23",
        ),
        (
            "timer = { year = 1, month = 2, date = 3, hour = 4, weather = 1.5 }",
            "timer.weather must be an integer",
        ),
        (
            "timer = { year = 1, month = 2, date = 3, hour = 4, weather = 2147483648 }",
            "timer.weather outside int32",
        ),
        (
            "timer = { year = 1, month = 2, date = 3, hour = 4, weather = 1, minute = 5 }",
            "unknown key timer.minute",
        ),
    ] {
        let original = fs::read(fixture.0.join("export.toml")).unwrap();
        fixture.write("export.toml", format!("format = 1\n{timer}\n"));
        assert_eq!(fixture.open().unwrap_err().reason, reason, "{timer}");
        fixture.write("export.toml", original);
    }
    assert_eq!(fixture.open().unwrap().manifest.timer, None);
    fixture.write(
        "export.toml",
        "format = 1\nrow_order = 'database'\n[timer]\nyear = 1299\nmonth = 12\ndate = 30\nhour = 23\nweather = 2\n",
    );
    assert_eq!(
        fixture.open().unwrap().manifest.timer,
        Some(Timer {
            year: 1299,
            month: 12,
            date: 30,
            hour: 23,
            weather: 2,
        })
    );
    for (file, reason) in [
        ("export.toml", "missing manifest"),
        ("ITEM.csv", "missing required table"),
    ] {
        let path = fixture.0.join(file);
        let original = fs::read(&path).unwrap();
        fs::remove_file(path).unwrap();
        assert_eq!(fixture.open().unwrap_err().reason, reason);
        fixture.write(file, original);
    }
}

/// SVD-112 (Q-1836, Q-2652): from any source, `K_NPCPOS` rows of ActType 4 and 104 are kept, each with a warning, to
/// place stationary spawns; their path is not required. Other unknown act types skip the row.
#[test]
fn svd_112_act_types_4_and_104_stand() {
    use Severity::{Error, Warning};
    let fixture = Fixture::minimal();
    fixture.table("K_MONSTER", &[&[]]);
    fixture.table("K_NPC", &[&[]]);
    fixture.table(
        "K_NPCPOS",
        &[
            &[("ActType", "4")],
            &[("ActType", "104"), ("DotCnt", "1"), ("path", "bad")],
            &[("ActType", "5")],
            &[("ActType", "105")],
            &[("ActType", "1")],
        ],
    );
    let npcpos = |export: &ServerExport| {
        let lines: Vec<usize> = export.tables["K_NPCPOS"]
            .rows
            .iter()
            .map(|row| row.line)
            .collect();
        let findings: Vec<(usize, String, Severity, String)> = export
            .findings
            .iter()
            .filter(|f| f.line > 1 && f.file.file_stem().unwrap() == "K_NPCPOS")
            .map(|f| {
                (
                    f.line,
                    f.column.clone().unwrap_or_default(),
                    f.severity,
                    f.reason.clone(),
                )
            })
            .collect();
        (lines, findings)
    };
    let range = "must be 0–3 or 100–103".to_owned();
    let stationary = validate::STATIONARY_ACT_TYPE.to_owned();
    let act = "ActType".to_owned();

    let export = fixture.open().unwrap();
    let (lines, findings) = npcpos(&export);
    assert_eq!(lines, [2, 3, 6]);
    assert_eq!(
        findings,
        [
            (2, act.clone(), Warning, stationary.clone()),
            (3, act.clone(), Warning, stationary),
            (3, "path".to_owned(), Warning, "invalid path ignored".to_owned()),
            (4, act.clone(), Error, range.clone()),
            (5, act, Error, range),
        ]
    );
}

/// SVD-112 (Q-2652): a move type of 2 or 3 without a valid path is kept, with a warning, to stand; a template's 0 in
/// `sSize`, `sBulk`, `sAttackDelay` or `sStandtime` is a warning and takes 100, 1, 1,000 or 1,000, and below 0 stays an
/// error.
#[test]
fn svd_112_q_2652_pathless_moves_and_zero_template_fields_are_kept() {
    use Severity::{Error, Warning};
    let fixture = Fixture::minimal();
    fixture.table(
        "K_MONSTER",
        &[
            &[
                ("sSize", "0"),
                ("sBulk", "0"),
                ("sAttackDelay", "0"),
                ("sStandtime", "0"),
            ],
            &[("sSid", "2"), ("sBulk", "-1")],
        ],
    );
    fixture.table("K_NPC", &[&[]]);
    fixture.table(
        "K_NPCPOS",
        &[
            &[("ActType", "2"), ("DotCnt", "1"), ("path", "")],
            &[("ActType", "103"), ("DotCnt", "2"), ("path", "12345678")],
        ],
    );
    let export = fixture.open().unwrap();
    let findings = |file: &str| -> Vec<(usize, String, Severity, String)> {
        export
            .findings
            .iter()
            .filter(|f| f.line > 1 && f.file.file_stem().unwrap() == file)
            .map(|f| {
                (
                    f.line,
                    f.column.clone().unwrap_or_default(),
                    f.severity,
                    f.reason.clone(),
                )
            })
            .collect()
    };
    let path = |line| {
        (
            line,
            "path".to_owned(),
            Warning,
            validate::STATIONARY_WITHOUT_PATH.to_owned(),
        )
    };
    assert_eq!(findings("K_NPCPOS"), [path(2), path(3)]);
    let npcpos = &export.tables["K_NPCPOS"];
    assert_eq!(npcpos.rows.iter().map(|row| row.line).collect::<Vec<_>>(), [2, 3]);

    let warning = |column: &str, default| {
        (
            2,
            column.to_owned(),
            Warning,
            format!("0 takes {default} (SVD-112)"),
        )
    };
    assert_eq!(
        findings("K_MONSTER"),
        [
            warning("sSize", 100),
            warning("sBulk", 1),
            warning("sAttackDelay", 1000),
            warning("sStandtime", 1000),
            (
                3,
                "sBulk".to_owned(),
                Error,
                "must be at least 1 (0 takes a default)".to_owned()
            ),
        ]
    );
    let monsters = &export.tables["K_MONSTER"];
    assert_eq!(monsters.rows.len(), 1);
    let row = &monsters.rows[0];
    for (column, value) in [
        ("sSize", 100),
        ("sBulk", 1),
        ("sAttackDelay", 1000),
        ("sStandtime", 1000),
    ] {
        assert_eq!(
            monsters.cell(row, column),
            Some(&Cell::Integer(value)),
            "{column}"
        );
    }
}

/// SVD-102: a text value ends at its first NUL, as a NUL-terminated string in a fixed-width field does; whatever
/// follows the terminator, NULs or other bytes, is not part of it, and its trailing spaces go as before.
#[test]
fn svd_102_text_ends_at_its_first_nul() {
    let fixture = Fixture::minimal();
    fixture.table(
        "K_MONSTER",
        &[
            &[("sSid", "1"), ("strName", "ab\0\0\0")],
            &[("sSid", "2"), ("strName", "cd \0x\0y")],
            &[("sSid", "3"), ("strName", "\0z")],
        ],
    );
    let export = fixture.open().unwrap();
    assert!(
        !export.findings.iter().any(|f| f.severity == Severity::Error),
        "{:?}",
        export.findings
    );
    let monster = &export.tables["K_MONSTER"];
    let names: Vec<_> = monster
        .rows
        .iter()
        .map(|row| monster.cell(row, "strName").cloned())
        .collect();
    assert_eq!(names, ["ab", "cd", ""].map(|name| Some(Cell::Text(name.into()))));
}

/// SVD-102 (Q-1836, Q-1845): in a CSV export, every text value loses its trailing spaces before any check; a value
/// of spaces alone is the empty string, not NULL.
#[test]
fn svd_102_trailing_spaces_are_removed() {
    let fixture = Fixture::minimal();
    fixture.table(
        "EVENT",
        &[&[
            ("Exec1", "1   "),
            ("Exec2", "1 "),
            ("Exec3", "1  "),
            ("Cond1", "0   "),
            ("Cond2", "   "),
        ]],
    );
    fixture.table("K_MONSTER", &[&[("strName", "ab  ")]]);
    let export = fixture.open().unwrap();
    assert!(
        !export.findings.iter().any(|f| f.severity == Severity::Error),
        "{:?}",
        export.findings
    );
    let event = &export.tables["EVENT"];
    for (column, value) in [
        ("Exec1", "1"),
        ("Exec2", "1"),
        ("Exec3", "1"),
        ("Cond1", "0"),
        ("Cond2", ""),
    ] {
        assert_eq!(
            event.cell(&event.rows[0], column),
            Some(&Cell::Text(value.into()))
        );
    }
    let monster = &export.tables["K_MONSTER"];
    assert_eq!(
        monster.cell(&monster.rows[0], "strName"),
        Some(&Cell::Text("ab".into()))
    );
}

#[test]
fn t_svd_07_row_validation() {
    use Severity::{Error, Warning};
    let fixture = Fixture::minimal();
    fixture.table(
        "K_MONSTER",
        &[
            &[],
            &[
                ("sSid", "0"),
                ("iHpPoint", "0"),
                ("sSize", "0"),
                ("sBulk", "0"),
                ("sAttackDelay", "0"),
                ("sStandtime", "0"),
            ],
            &[("sSid", "2"), ("bySpeed1", "-1"), ("bySearchRange", "256")],
            &[("sSid", "3"), ("byActType", "9"), ("sItem", "6")],
            &[("sSid", "4"), ("iWeapon1", "99")],
            &[("sSid", "5"), ("sPid", "32768"), ("iHpPoint", "2147483648")],
            &[("sSid", "6"), ("sPid", "")],
        ],
    );
    fixture.table(
        "K_NPCPOS",
        &[
            &[
                ("ActType", "104"),
                ("RegenType", "3"),
                ("NumNPC", "0"),
                ("RegTime", "-1"),
            ],
            &[("ActType", "2"), ("path", "<NULL>")],
            &[("path", "bad")],
            &[("NpcID", "99"), ("ZoneID", "99"), ("ActType", "100")],
            &[("ActType", "103"), ("DotCnt", "1"), ("path", "00010002")],
        ],
    );
    fixture.table("K_NPC", &[&[]]);
    fixture.table("K_MONSTER_ITEM", &[&[("sIndex", "9")]]);
    fixture.table("ZONE_INFO", &[&[], &[("ZoneNo", "65536")]]);
    fixture.table("HOME", &[&[]]);
    fixture.table(
        "EVENT",
        &[
            &[("Type", "2")],
            &[("Exec1", "x"), ("Exec2", "x"), ("Exec3", "x")],
            &[("ZoneNum", "111"), ("Exec1", "202")],
            &[],
        ],
    );
    fixture.table(
        "LEVEL_UP",
        &[
            &[],
            &[("level", "2"), ("Exp", "0")],
            &[("level", "3")],
            &[("level", "0")],
        ],
    );
    fixture.table("COEFFICIENT", &[&[("Hp", "-1")], &[("Mp", "NaN")], &[]]);
    let oversized_text = "x".repeat(4097);
    fixture.table(
        "ITEM",
        &[
            &[("Num", "0")],
            &[("Num", "2"), ("strName", &oversized_text)],
            &[],
        ],
    );
    let export = fixture.open().unwrap();
    let mut actual: Vec<_> = export
        .findings
        .iter()
        .filter(|f| f.line > 1 || f.severity == Error)
        .map(|f| {
            (
                f.file.file_stem().unwrap().to_str().unwrap(),
                f.line,
                f.column.as_deref().unwrap(),
                f.severity,
                f.reason.as_str(),
            )
        })
        .collect();
    let mut expected = vec![
        ("COEFFICIENT", 2, "Hp", Error, "must be nonnegative"),
        ("COEFFICIENT", 3, "Mp", Error, "invalid Float64 value"),
        ("EVENT", 2, "Type", Warning, "unsupported event type; row skipped"),
        ("EVENT", 3, "Exec1", Error, "must be a decimal integer"),
        ("EVENT", 3, "Exec2", Error, "must be a decimal integer"),
        ("EVENT", 3, "Exec3", Error, "must be a decimal integer"),
        (
            "EVENT",
            4,
            "ZoneNum",
            Warning,
            "event zone is absent from ZONE_INFO; row skipped",
        ),
        (
            "EVENT",
            4,
            "Exec1",
            Warning,
            "destination is absent from ZONE_INFO; row skipped",
        ),
        ("HOME", 1, "Nation", Error, "missing nation 2"),
        ("ITEM", 2, "Num", Error, "must be at least 1"),
        ("ITEM", 3, "strName", Error, "invalid Text value"),
        ("K_MONSTER", 4, "bySpeed1", Error, "invalid Uint8 value"),
        ("K_MONSTER", 4, "bySearchRange", Error, "invalid Uint8 value"),
        (
            "K_MONSTER",
            5,
            "byActType",
            Warning,
            "unknown act type is aggressive",
        ),
        (
            "K_MONSTER",
            5,
            "sItem",
            Warning,
            "drop row is absent from K_MONSTER_ITEM",
        ),
        (
            "K_MONSTER",
            6,
            "iWeapon1",
            Warning,
            "weapon is absent from ITEM; template and weapon number kept",
        ),
        ("K_MONSTER", 7, "sPid", Error, "invalid Int16 value"),
        ("K_MONSTER", 7, "iHpPoint", Error, "invalid Int32 value"),
        ("K_MONSTER", 8, "sPid", Error, "NULL in required numeric column"),
        (
            "K_MONSTER_ITEM",
            2,
            "sIndex",
            Warning,
            "drop row is unused by templates",
        ),
        ("K_NPCPOS", 2, "ActType", Warning, validate::STATIONARY_ACT_TYPE),
        ("K_NPCPOS", 2, "RegenType", Error, "must be 0–2"),
        ("K_NPCPOS", 2, "NumNPC", Error, "must be at least 1"),
        ("K_NPCPOS", 2, "RegTime", Error, "must be nonnegative"),
        ("K_NPCPOS", 3, "path", Warning, validate::STATIONARY_WITHOUT_PATH),
        ("K_NPCPOS", 4, "path", Warning, "invalid path ignored"),
        ("K_NPCPOS", 5, "NpcID", Error, "template is absent from K_NPC"),
        ("K_NPCPOS", 5, "ZoneID", Error, "zone is absent from ZONE_INFO"),
        (
            "LEVEL_UP",
            2,
            "Exp",
            Warning,
            "1 level row(s) ask 1 experience or no more than the level before (levels 1); the table may be edited",
        ),
        ("LEVEL_UP", 3, "Exp", Error, "must be at least 1"),
        ("LEVEL_UP", 4, "level", Error, "missing preceding level 2"),
        ("LEVEL_UP", 5, "level", Error, "must be at least 1"),
        ("ZONE_INFO", 3, "ZoneNo", Error, "must be 1–65535"),
    ];
    for column in ["sSid", "iHpPoint"] {
        expected.push(("K_MONSTER", 3, column, Error, "must be at least 1"));
    }
    // SVD-112 (Q-2652): the row's zeros take their defaults, with a warning each.
    for (column, reason) in [
        ("sSize", "0 takes 100 (SVD-112)"),
        ("sBulk", "0 takes 1 (SVD-112)"),
        ("sAttackDelay", "0 takes 1000 (SVD-112)"),
        ("sStandtime", "0 takes 1000 (SVD-112)"),
    ] {
        expected.push(("K_MONSTER", 3, column, Warning, reason));
    }
    let sort_key =
        |entry: &(&str, usize, &str, Severity, &str)| (entry.0.to_owned(), entry.1, entry.2.to_owned());
    actual.sort_by_key(sort_key);
    expected.sort_by_key(sort_key);
    assert_eq!(actual, expected);
    for (name, kept) in [
        ("COEFFICIENT", &[4][..]),
        ("EVENT", &[5]),
        ("HOME", &[2]),
        ("ITEM", &[4]),
        ("K_MONSTER", &[2, 5, 6]),
        ("K_MONSTER_ITEM", &[2]),
        ("K_NPC", &[2]),
        // SVD-112 (Q-2652): line 3, a path move without a valid path, stands.
        ("K_NPCPOS", &[3, 4, 6]),
        ("LEVEL_UP", &[2]),
        ("ZONE_INFO", &[2]),
    ] {
        assert_eq!(
            export.tables[name]
                .rows
                .iter()
                .map(|row| row.line)
                .collect::<Vec<_>>(),
            kept,
            "{name}"
        );
    }
}

#[test]
fn t_svd_08_duplicate_selection() {
    let fixture = Fixture::minimal();
    fixture.write("export.toml", "format = 1");
    fixture.table(
        "LEVEL_UP",
        &[
            &[],
            &[],
            &[("Exp", "5")],
            &[("Exp", "7")],
            &[("level", "3")],
            &[("level", "2")],
        ],
    );
    fixture.table("EVENT", &[&[], &[("Exec2", "2"), ("Exec3", "3")]]);
    let first = fixture.open().unwrap();
    let levels = &first.tables["LEVEL_UP"];
    assert_eq!(levels.identical_duplicates, 1);
    assert_eq!(
        levels.rows.iter().map(|row| row.line).collect::<Vec<_>>(),
        [2, 6, 7]
    );
    let duplicate_findings: Vec<_> = first
        .findings
        .iter()
        .filter(|finding| finding.reason.starts_with("duplicate key"))
        .map(|finding| (finding.line, finding.reason.as_str()))
        .collect();
    assert_eq!(
        duplicate_findings,
        [
            (
                3,
                "duplicate key [1, 1]: kept line 2, dropped line 3; differing columns: Exec2, Exec3"
            ),
            (2, "duplicate key [1, 1]: choice may differ from the stock server"),
            (
                4,
                "duplicate key [1]: kept line 2, dropped line 4; differing columns: Exp"
            ),
            (
                5,
                "duplicate key [1]: kept line 2, dropped line 5; differing columns: Exp"
            ),
            (2, "duplicate key [1]: choice may differ from the stock server"),
        ]
    );

    let choices_dir = Fixture::new();
    let path = choices_dir.0.join("duplicates.toml");
    choices_dir.write(
        "duplicates.toml",
        "[[choices]]\ntable='level_up'\nkey=1\nline=4\n[[choices]]\ntable='EVENT'\nkey=[1,1]\nline=3\n",
    );
    let selected = ServerExport::open(&fixture.0, Some(&path)).unwrap();
    assert_eq!(selected.tables["LEVEL_UP"].rows[0].cells[1], Cell::Integer(5));
    assert_eq!(selected.tables["EVENT"].rows[0].line, 3);
    choices_dir.write(
        "duplicates.toml",
        "[[choices]]\ntable='LEVEL_UP'\nkey=2\nline=7\n",
    );
    assert!(
        ServerExport::open(&fixture.0, Some(&path))
            .unwrap_err()
            .reason
            .contains("names no duplicate")
    );

    fixture.table(
        "LEVEL_UP",
        &[
            &[],
            &[("level", "2")],
            &[],
            &[("Exp", "5")],
            &[("level", "3")],
            &[("Exp", "7")],
        ],
    );
    let shuffled = fixture.open().unwrap();
    let set = |table: &Table| {
        table
            .rows
            .iter()
            .map(|row| (validate_key(row, 0), validate_key(row, 1)))
            .collect::<BTreeSet<_>>()
    };
    assert_eq!(set(levels), set(&shuffled.tables["LEVEL_UP"]));
}

fn validate_key(row: &Row, index: usize) -> i32 {
    match row.cells[index] {
        Cell::Integer(value) => value,
        _ => panic!("expected integer"),
    }
}

#[test]
fn optional_nulls_and_production_key() {
    let fixture = Fixture::minimal();
    fixture.write("export.toml", "format = 1\nnull = '<NULL>'");
    fixture.table("K_MONSTER", &[&[("strName", "<NULL>"), ("iWeapon1", "<NULL>")]]);
    fixture.write(
        "MAKE_ITEM_LARECODE.csv",
        "sGereralItem,byLevelGrade,sUpgradeItem,sMagicItem,sLareItem\n20,1,text,5,1\n20,1,other,5,1\n",
    );
    let export = fixture.open().unwrap();
    let monsters = &export.tables["K_MONSTER"];
    assert_eq!(
        monsters.cell(&monsters.rows[0], "iWeapon1"),
        Some(&Cell::Integer(0))
    );
    assert_eq!(
        monsters.cell(&monsters.rows[0], "strName"),
        Some(&Cell::Text(String::new()))
    );
    assert_eq!(
        export
            .findings
            .iter()
            .filter(|finding| finding.file == monsters.file
                && finding.reason.starts_with("optional columns defaulted"))
            .count(),
        1
    );

    let production = &export.tables["MAKE_ITEM_LARECODE"];
    assert_eq!(production.columns[0].name, "byLevelGrade");
    assert_eq!(production.rows.len(), 1);
    assert_eq!(production.identical_duplicates, 1);
    assert_eq!(
        production.cell(&production.rows[0], "byLevelGrade"),
        Some(&Cell::Integer(1))
    );
    assert!(export.findings.contains(&Finding {
        severity: Severity::Warning,
        file: production.file.clone(),
        line: 1,
        column: Some("sUpgradeItem".into()),
        reason: "unrecognized column ignored".into(),
    }));
}

#[test]
fn svd_110_decodes_cells_independently() {
    let fixture = Fixture::minimal();
    for (encoding, bad) in [("utf-8", 0xff), ("cp949", 0x81), ("windows-1252", 0x81)] {
        fixture.write("export.toml", format!("format = 1\nencoding = '{encoding}'\n"));
        let file = "LEVEL_UP.csv";
        let write = |prefix: &[u8], suffix: &[u8]| {
            fixture.write(file, [prefix, &[bad], suffix].concat());
        };

        write(b"level,Exp\r\n1,10\r\n2,", b"\r\n");
        let error = fixture.open().unwrap_err();
        assert_eq!(error.file, Path::new(file));
        assert_eq!(error.line, Some(3));
        assert_eq!(error.reason, format!("column Exp: {}", csv::DECODE_ERROR));

        write(b"level,Exp\r\n1,10\r\n2,\"first\r\n", b"\"\"last\"\r\n");
        let error = fixture.open().unwrap_err();
        assert_eq!(error.line, Some(3));
        assert_eq!(error.reason, format!("column Exp: {}", csv::DECODE_ERROR));

        fixture.write(
            file,
            [
                b"level,Unread,Exp\r\n1,\"first\r\n".as_slice(),
                &[bad],
                b"\"\"last\",10\r\n2,",
                &[bad],
                b",20\r\n",
            ]
            .concat(),
        );
        let export = fixture.open().unwrap();
        let rows = &export.tables["LEVEL_UP"].rows;
        assert_eq!(rows.len(), 2);
        assert_eq!(rows[0].cells, [Cell::Integer(1), Cell::Integer(10)]);
        assert_eq!(rows[1].line, 4);
        let warnings = |export: &ServerExport| {
            export
                .findings
                .iter()
                .filter(|finding| {
                    finding.file == Path::new(file) && finding.reason == csv::UNREAD_DECODE_WARNING
                })
                .map(|finding| (finding.line, finding.column.clone().unwrap()))
                .collect::<Vec<_>>()
        };
        assert_eq!(warnings(&export), [(2, "Unread".into())]);

        write(b"level,\"Exp", b"\"\r\n1,10\r\n");
        let error = fixture.open().unwrap_err();
        assert_eq!(error.line, Some(1));
        assert_eq!(error.reason, format!("column #2 (Exp): {}", csv::DECODE_ERROR));

        let zone = "ZONE_INFO.csv";
        fixture.write(
            zone,
            [
                b"InitZ,ZoneNo,strZoneName,InitX,bz".as_slice(),
                &[bad],
                b"\n1,1,test.smd,1,\n",
            ]
            .concat(),
        );
        let error = fixture.open().unwrap_err();
        assert_eq!(error.file, Path::new(zone));
        assert_eq!(error.line, Some(1));
        assert_eq!(error.reason, format!("column #5 (bz): {}", csv::DECODE_ERROR));
        fixture.table("ZONE_INFO", &[&[]]);

        fixture.write(
            file,
            [
                b"level,Unread".as_slice(),
                &[bad],
                b",Exp\r\n1,",
                &[bad],
                b",10\r\n",
            ]
            .concat(),
        );
        let error = fixture.open().unwrap_err();
        assert_eq!(error.line, Some(1));
        assert_eq!(error.reason, format!("column #2: {}", csv::DECODE_ERROR));

        write(b"level,Exp\n", b",10\n");
        let error = fixture.open().unwrap_err();
        assert_eq!(error.line, Some(2));
        assert_eq!(error.reason, format!("column level: {}", csv::DECODE_ERROR));

        fixture.write(file, b"level,Exp\n1,10\n");
        let monster = "K_MONSTER.csv";
        fixture.table(
            "K_MONSTER",
            &[
                &[("sSid", "1"), ("strName", "~")],
                &[("sSid", "2"), ("strName", "~")],
            ],
        );
        let bytes = fs::read(fixture.0.join(monster)).unwrap();
        fixture.write(
            monster,
            bytes
                .into_iter()
                .map(|byte| if byte == b'~' { bad } else { byte })
                .collect::<Vec<_>>(),
        );
        let export = fixture.open().unwrap();
        let table = &export.tables["K_MONSTER"];
        assert_eq!(table.rows.len(), 2);
        for row in &table.rows {
            assert_eq!(table.cell(row, "strName"), Some(&Cell::Text(String::new())));
        }
        let text_warnings: Vec<_> = export
            .findings
            .iter()
            .filter(|finding| finding.reason == TEXT_DECODE_WARNING)
            .map(|finding| {
                (
                    finding.severity,
                    finding.file.as_path(),
                    finding.line,
                    finding.column.as_deref(),
                )
            })
            .collect();
        assert_eq!(
            text_warnings,
            [
                (Severity::Warning, Path::new(monster), 2, Some("strName")),
                (Severity::Warning, Path::new(monster), 3, Some("strName")),
            ]
        );

        write(b"level,Exp,strAccountID", b"\n1,10,\"truncated");
        let error = fixture.open().unwrap_err();
        assert_eq!(error.line, Some(1));
        assert_eq!(error.reason, "column #3: forbidden column");
    }
}

#[test]
fn parser_bounds_and_truncation() {
    let mut row = b"A\n".to_vec();
    row.extend(std::iter::repeat_n(b'x', MAX_ROW_BYTES + 1));
    assert!(check_csv(&row, Encoding::Utf8).unwrap_err().contains("64 KiB"));
    row.remove(1);
    assert!(check_csv(&row, Encoding::Utf8).unwrap_err().contains("64 KiB"));
    assert_eq!(
        check_csv(b"A\n\"truncated", Encoding::Utf8).unwrap_err(),
        "line 2: unterminated quoted field"
    );
    assert!(Manifest::parse(b"format =").is_err());
    assert!(manifest::parse_choices(b"[[choices]").is_err());

    let fixture = Fixture::minimal();
    for name in ["export.toml", "LEVEL_UP.csv"] {
        let path = fixture.0.join(name);
        let original = fs::read(&path).unwrap();
        File::options()
            .write(true)
            .open(&path)
            .unwrap()
            .set_len(MAX_FILE_BYTES + 1)
            .unwrap();
        assert!(fixture.open().unwrap_err().reason.contains("1 GiB"));
        fixture.write(name, original);
    }

    let column = Column {
        name: "synthetic".into(),
        storage: Storage::Int8,
        default: None,
    };
    assert_eq!(column.parse("-128"), Some(Cell::Integer(-128)));
    assert_eq!(column.parse("+127"), Some(Cell::Integer(127)));
    assert_eq!(column.parse("-129"), None);
    assert_eq!(column.parse("128"), None);
}

#[test]
fn stock_server_export() {
    let Some(path) = std::env::var_os("CS_KO_SERVER_DIR") else {
        println!("SKIPPED: CS_KO_SERVER_DIR unset");
        return;
    };
    let export = ServerExport::open(Path::new(&path), None).unwrap();
    assert_eq!(export.tables["K_MONSTER"].input_rows, 1426);
    assert_eq!(export.tables["K_MONSTER"].distinct_keys, 732);
    assert_eq!(export.tables["K_NPC"].input_rows, 536);
    assert_eq!(export.tables["K_NPCPOS"].input_rows, 799);
}

/// SVD-147 (Q-2648): a zone row whose map is found nowhere is kept, with a warning, and so are its spawns.
#[test]
fn svd_147_a_zone_row_without_a_map_is_kept() {
    let fixture = Fixture::minimal();
    fixture.write(
        "ZONE_INFO.csv",
        "ZoneNo,strZoneName,InitX,InitZ\n1,absent.smd,0,0\n2,test.smd,0,0\n",
    );
    let export = fixture.open().unwrap();
    let lines: Vec<usize> = export.tables["ZONE_INFO"]
        .rows
        .iter()
        .map(|row| row.line)
        .collect();
    assert_eq!(lines, [2, 3]);
    assert!(export.findings.contains(&Finding {
        severity: Severity::Warning,
        file: "ZONE_INFO.csv".into(),
        line: 2,
        column: Some("strZoneName".into()),
        reason: NO_SERVER_MAP.into(),
    }));
    assert!(
        !export
            .findings
            .iter()
            .any(|finding| finding.severity == Severity::Error
                && finding.file.as_path() == Path::new("ZONE_INFO.csv"))
    );
}

#[test]
fn svd_102_multiline_records_and_svd_115_physical_lines() {
    let fixture = Fixture::minimal();
    let text = "한글\"\nsecond\r\nthird";
    for (label, encoding, codec) in [
        ("utf-8", Encoding::Utf8, encoding_rs::UTF_8),
        ("cp949", Encoding::Cp949, encoding_rs::EUC_KR),
    ] {
        fixture.write("export.toml", format!("format = 1\nencoding = '{label}'\n"));
        let first = format!("\"{}\"", text.replace('"', "\"\""));
        fixture.table("K_MONSTER", &[&[("strName", &first)], &[("strName", "other")]]);
        let path = fixture.0.join("K_MONSTER.csv");
        let csv = fs::read_to_string(path).unwrap();
        let (bytes, _, failed) = codec.encode(&csv);
        assert!(!failed);
        check_csv(&bytes, encoding).unwrap();
        fixture.write("K_MONSTER.csv", &bytes);
        let export = fixture.open().unwrap();
        let table = &export.tables["K_MONSTER"];
        assert_eq!(table.rows[0].line, 2);
        assert_eq!(
            table.cell(&table.rows[0], "strName"),
            Some(&Cell::Text(text.into()))
        );
        assert!(
            export.findings.iter().any(|finding| {
                finding.file == table.file && finding.line == 5 && finding.reason.contains("line 2")
            }),
            "{:?}",
            export.findings
        );

        fixture.write(
            "K_MONSTER.csv",
            [bytes.as_ref(), b"\"unfinished\r\ncell"].concat(),
        );
        let error = fixture.open().unwrap_err();
        assert_eq!(error.line, Some(6));
        assert_eq!(error.reason, "unterminated quoted field");
    }
}

#[test]
fn svd_102_multiline_record_size_limit() {
    for terminator in ["", "\n", "\r\n"] {
        let payload = "x".repeat(MAX_ROW_BYTES - 6);
        let record = format!("A\n\"{payload}\"\"\r\n\"{terminator}");
        check_csv(record.as_bytes(), Encoding::Utf8).unwrap();
        let oversized = format!("A\n\"x{payload}\"\"\r\n\"{terminator}");
        assert_eq!(
            check_csv(oversized.as_bytes(), Encoding::Utf8).unwrap_err(),
            "line 2: row exceeds 64 KiB"
        );
    }

    // Force every quote and CR LF pair to cross buffer boundaries.
    let reader = BufReader::with_capacity(1, b"\"a\"\"\r\nb\rc\"\r\nnext".as_slice());
    let mut records = csv::Records::new(reader, 2);
    let mut row = Vec::new();
    assert!(records.next(&mut row).unwrap());
    assert_eq!(csv::fields(&row).unwrap(), [b"a\"\r\nb\rc".as_slice()]);
    assert_eq!(records.line, 3);
    assert!(records.next(&mut row).unwrap());
    assert_eq!(row, b"next");
    assert_eq!(records.line, 4);
    assert!(!records.next(&mut row).unwrap());
}

#[test]
fn svd_111_stock_storage_ranges() {
    let fixture = Fixture::minimal();
    for (name, byte_columns, short_columns) in [
        (
            "K_MONSTER_ITEM",
            vec![],
            ["sIndex".into()]
                .into_iter()
                .chain((1..=5).map(|i| format!("sPersent{i:02}")))
                .collect(),
        ),
        (
            "MAKE_ITEM_GRADECODE",
            vec!["byItemIndex"],
            (1..=9).map(|i| format!("byGrade_{i}")).collect(),
        ),
        (
            "MAKE_WEAPON",
            vec!["byLevel"],
            (1..=12).map(|i| format!("sClass_{i}")).collect(),
        ),
        (
            "MAKE_DEFENSIVE",
            vec!["byLevel"],
            (1..=7).map(|i| format!("sClass_{i}")).collect(),
        ),
        (
            "MAKE_ITEM_LARECODE",
            vec!["byLevelGrade"],
            ["sLareItem", "sMagicItem", "sGereralItem"]
                .map(String::from)
                .to_vec(),
        ),
        (
            "MONSTER_CHALLENGE",
            vec!["bLevelMin", "bLevelMax"],
            vec!["sIndex".into()],
        ),
        (
            "MONSTER_CHALLENGE_SUMMON_LIST",
            vec!["bLevel", "bStage", "bRange"],
            ["sIndex", "sTime", "sSid", "sCount", "sPosX", "sPosZ"]
                .map(String::from)
                .to_vec(),
        ),
    ] {
        let file = PathBuf::from(format!("{name}.csv"));
        let invalid: Vec<_> = byte_columns
            .iter()
            .map(|&column| {
                let value = if column == "bLevelMin" { "-1" } else { "256" };
                (column, value, Storage::Uint8)
            })
            .chain(
                short_columns
                    .iter()
                    .map(|column| (column.as_str(), "40000", Storage::Int16)),
            )
            .collect();
        let mut rows = vec![vec![]];
        rows.extend(invalid.iter().map(|&(column, value, _)| vec![(column, value)]));
        let rows: Vec<_> = rows.iter().map(Vec::as_slice).collect();
        fixture.table(name, &rows);
        let export = fixture.open().unwrap();
        assert_eq!(export.tables[name].rows.len(), 1, "{name}");
        for (index, &(column, _, storage)) in invalid.iter().enumerate() {
            assert!(
                export.findings.contains(&Finding {
                    severity: Severity::Error,
                    file: file.clone(),
                    line: index + 3,
                    column: Some(column.into()),
                    reason: format!("invalid {storage:?} value"),
                }),
                "{name}.{column}"
            );
        }
    }
}

#[test]
fn svd_103_challenge_columns_left_unread() {
    let fixture = Fixture::minimal();
    fixture.write(
        "MONSTER_CHALLENGE.csv",
        "sIndex,bStartTime1,bStartTime2,bStartTime3,bLevelMin,bLevelMax\n1,10,25,40,1,80\n",
    );
    fixture.write("MONSTER_CHALLENGE_SUMMON_LIST.csv", "sIndex,bLevel,bStage,bStageLevel,sTime,sSid,sCount,sPosX,sPosZ,bRange\n1,2,1,ignored,310,100,1,126,126,45\n");
    let export = fixture.open().unwrap();
    for name in ["MONSTER_CHALLENGE", "MONSTER_CHALLENGE_SUMMON_LIST"] {
        assert_eq!(export.tables[name].rows.len(), 1);
    }
}

#[test]
fn svd_112_zone_map_names_ignore_case_and_trailing_spaces() {
    let fixture = Fixture::minimal();
    fixture.write("maps/karus.smd", [0xff]);
    fixture.write(
        "ZONE_INFO.csv",
        "ZoneNo,strZoneName,InitX,InitZ\n1,\"Karus.smd   \",0,0\n2,KARUS.SMD,0,0\n3,\" karus.smd\",0,0\n4,\"karus.smd   \",0,0\n5,Karus,0,0\n",
    );
    let export = fixture.open().unwrap();
    let table = &export.tables["ZONE_INFO"];
    // A leading space (line 4) and a bare name without its extension (line 6) name no file (SVD-112: the stored
    // name is a file name, e.g. 51k §2's `karus_0730.smd`; only trailing spaces are removed).
    // Their rows are kept without a map (SVD-147).
    let unnamed: Vec<usize> = export
        .findings
        .iter()
        .filter(|finding| finding.reason == NO_SERVER_MAP)
        .map(|finding| {
            assert_eq!(
                (finding.severity, &finding.file, finding.column.as_deref()),
                (Severity::Warning, &table.file, Some("strZoneName"))
            );
            finding.line
        })
        .collect();
    assert_eq!(unnamed, [4, 6]);
    assert_eq!(table.rows.len(), 5);
}

#[test]
fn magic_type3_detection_includes_dropped_duplicates() {
    let fixture = Fixture::minimal();
    fixture.write(
        "MAGIC_TYPE3.csv",
        "iNum,Radius,DirectType,FirstDamage,TimeDamage,Duration,Attribute\n101,2,4,-5,-7,0,0\n101,2,4,-5,-7,0,9\n",
    );
    let export = fixture.open().unwrap();
    let table = &export.tables["MAGIC_TYPE3"];
    assert_eq!(table.rows.len(), 1);
    assert_eq!(table.rows[0].line, 2);
    assert!(!table.magic_type3_shifted);
    assert!(export.findings.iter().any(|finding| {
        finding.file == table.file && finding.reason.contains("real reading; 1 of 2 valid rows")
    }));
}

// SVD-112 (Q-1127): one warning names the level rows that ask 1 experience or do not rise.
#[test]
fn svd_112_level_rows_that_do_not_rise_warn_once() {
    let fixture = Fixture::minimal();
    fixture.table(
        "LEVEL_UP",
        &[
            &[("level", "1"), ("Exp", "10")],
            &[("level", "2"), ("Exp", "1")],
            &[("level", "3"), ("Exp", "30")],
            &[("level", "4"), ("Exp", "30")],
            &[("level", "5"), ("Exp", "50")],
        ],
    );
    let export = fixture.open().unwrap();
    let warnings: Vec<_> = export
        .findings
        .iter()
        .filter(|f| f.file.file_stem().is_some_and(|stem| stem == "LEVEL_UP"))
        .map(|f| (f.severity, f.line, f.reason.as_str()))
        .collect();
    assert_eq!(
        warnings,
        [(
            Severity::Warning,
            3,
            "2 level row(s) ask 1 experience or no more than the level before (levels 2, 4); the table may be edited"
        )]
    );
    assert_eq!(export.tables["LEVEL_UP"].rows.len(), 5);
}

// SVD-115, MAP-252 (Q-1332): duplicate selection keeps the dropped rows, in file order, for the experience rule.
#[test]
fn svd_115_keeps_dropped_rows_for_map_252() {
    let fixture = Fixture::minimal();
    fixture.table(
        "K_MONSTER",
        &[
            &[("sSid", "100"), ("iExp", "29000")],
            &[("sSid", "101"), ("iExp", "5")],
            &[("sSid", "100"), ("iExp", "2900")],
            &[("sSid", "100"), ("iExp", "2900")],
        ],
    );
    let export = fixture.open().unwrap();
    let table = &export.tables["K_MONSTER"];
    let exp = |row: &Row| table.cell(row, "iExp").cloned();
    assert_eq!(table.rows.iter().map(|row| row.line).collect::<Vec<_>>(), [2, 3]);
    assert_eq!(
        table.rows.iter().map(exp).collect::<Vec<_>>(),
        [Some(Cell::Integer(29000)), Some(Cell::Integer(5))]
    );
    assert_eq!(
        table.dropped_rows.iter().map(|row| row.line).collect::<Vec<_>>(),
        [4, 5]
    );
    assert!(
        table
            .dropped_rows
            .iter()
            .all(|row| exp(row) == Some(Cell::Integer(2900)))
    );
}

// SVD-117 (Q-1332): every rates entry must name a template of its table; files are read only when named.
#[test]
fn svd_117_rates_keys_must_exist_in_their_table() {
    let fixture = Fixture::minimal();
    fixture.table("K_MONSTER", &[&[("sSid", "100")]]);
    fixture.table("K_NPC", &[&[("sSid", "7")]]);
    let export = fixture.open().unwrap();
    let rates_dir = Fixture::new();
    let path = rates_dir.0.join("rates.toml");
    rates_dir.write(
        "rates.toml",
        "format = 1\nexperience = [{ table = 'K_MONSTER', key = 100, value = 725 }, { table = 'K_NPC', key = 7, value = 3 }]\n",
    );
    let rates = export.read_rates(&path).unwrap();
    assert_eq!(rates.experience(RateTable::Monster, 100), Some(725));
    assert_eq!(rates.experience(RateTable::Npc, 7), Some(3));
    for (entry, reason) in [
        (
            "{ table = 'K_MONSTER', key = 7, value = 1 }",
            "K_MONSTER key 7 is not in its table",
        ),
        (
            "{ table = 'K_NPC', key = 100, value = 1 }",
            "K_NPC key 100 is not in its table",
        ),
    ] {
        rates_dir.write("rates.toml", format!("format = 1\nexperience = [{entry}]\n"));
        let error = export.read_rates(&path).unwrap_err();
        assert_eq!(error.reason, reason);
        assert_eq!(error.file, path);
    }
    rates_dir.write(
        "rates.toml",
        "format = 1\nexperience = [{ table = 'K_NPC', key = 7, value = 1 }, { table = 'K_NPC', key = 7, value = 1 }]\n",
    );
    assert_eq!(
        export.read_rates(&path).unwrap_err().reason,
        "K_NPC key 7: a second entry for the same table and key"
    );
    // An oversized file is refused after reading at most one byte past the limit.
    let oversized = vec![b' '; MAX_RATES_BYTES as usize + 1];
    rates_dir.write("rates.toml", oversized);
    assert_eq!(
        export.read_rates(&path).unwrap_err().reason,
        "rates file exceeds 16 MiB"
    );
    assert!(export.read_rates(&rates_dir.0.join("absent.toml")).is_err());
}

/// The public format document (`docs/server-export.md`) lists every table and column of the schema, with its type,
/// default, key and whether it is required, and lists no column that the schema lacks or that the reader refuses.
#[test]
fn format_document_matches_the_schema() {
    const DOCUMENT: &str = include_str!("../../../../docs/server-export.md");
    let sections: BTreeMap<&str, &str> = DOCUMENT
        .split("\n### `")
        .skip(1)
        .map(|section| {
            let (name, body) = section.split_once('`').expect("section heading");
            (name, body.split("\n#").next().unwrap_or(body))
        })
        .collect();
    for schema in TABLES {
        let body = sections
            .get(schema.name)
            .unwrap_or_else(|| panic!("no section for {}", schema.name));
        let required = if schema.required {
            "**Required.**"
        } else {
            "**Optional.**"
        };
        assert!(body.contains(required), "{}: {required}", schema.name);
        let key = if schema.key.is_empty() {
            "Key: none.".to_owned()
        } else {
            let names: Vec<_> = schema.key.iter().map(|name| format!("`{name}`")).collect();
            format!("Key: {}.", names.join(", "))
        };
        assert!(body.contains(&key), "{}: {key}", schema.name);
        let mut listed = Vec::new();
        for line in body.lines() {
            if let Some(name) = line
                .strip_prefix("| `")
                .and_then(|rest| rest.split_once('`'))
                .map(|(name, _)| name)
            {
                assert!(!forbidden(name), "{}.{name} is refused", schema.name);
                listed.push(name);
            }
        }
        let columns: Vec<_> = schema.columns.iter().map(|column| column.name.as_ref()).collect();
        assert_eq!(listed, columns, "{} columns", schema.name);
        for column in schema.columns {
            let kind = match column.storage {
                Storage::Uint8 => "u8",
                Storage::Int8 => "i8",
                Storage::Int16 => "i16",
                Storage::Int32 => "i32",
                Storage::Float64 => "f64",
                Storage::Text => "text",
            };
            let default = match column.default {
                None => "required".to_owned(),
                Some("") => "empty".to_owned(),
                Some(value) => format!("`{value}`"),
            };
            let row = format!("| `{}` | {kind} | {default} |", column.name);
            assert!(body.contains(&row), "{}: {row}", schema.name);
        }
    }
}

/// SVD-145 (Q-1995): with another source's maps, each `ZONE_INFO` row takes its own folder's map, else the other
/// folder's map of the same name, else the map the other `ZONE_INFO` gives for the same zone number, else none (a row
/// kept without a map, SVD-147). A map by zone number whose name this source's folder holds is a different map and is not taken.
/// Only the other folder's `ZONE_INFO` is read: its unreadable `K_MONSTER` file is never opened.
#[test]
fn svd_145_maps_from_another_source() {
    let own = Fixture::minimal();
    own.table(
        "ZONE_INFO",
        &[
            &[("ZoneNo", "1")],
            &[("ZoneNo", "2"), ("strZoneName", "Named.SMD  ")],
            &[("ZoneNo", "3"), ("strZoneName", "old3.smd")],
            &[("ZoneNo", "4"), ("strZoneName", "gone.smd")],
            &[("ZoneNo", "5"), ("strZoneName", "old5.smd")],
        ],
    );
    let other = Fixture::new();
    other.write("export.toml", "format = 1\n");
    fs::create_dir(other.0.join("maps")).unwrap();
    // Q-1997: a zone taking a map takes the folder's event script for its number; zones 1 (own map), 4 (none) and 9
    // (not a zone of this source) take none.
    for name in [
        "named.smd",
        "New3.smd",
        "test.smd",
        "1.evt",
        "03.evt",
        "4.evt",
        "9.evt",
    ] {
        other.write(&format!("maps/{name}"), [0xff]);
    }
    other.table(
        "ZONE_INFO",
        &[
            &[("ZoneNo", "3"), ("strZoneName", "new3.smd")],
            &[("ZoneNo", "4"), ("strZoneName", "absent.smd")],
            &[("ZoneNo", "5"), ("strZoneName", "test.smd")],
        ],
    );
    other.write("K_MONSTER.csv", [0xff]);

    // Without the other source the rows whose map is missing are kept without a map (SVD-147).
    let plain = own.open().unwrap();
    assert_eq!(plain.tables["ZONE_INFO"].rows.len(), 5);
    let missing = |export: &ServerExport| -> Vec<usize> {
        export
            .findings
            .iter()
            .filter(|f| f.reason == NO_SERVER_MAP)
            .map(|f| f.line)
            .collect()
    };
    assert_eq!(missing(&plain), [3, 4, 5, 6]);
    assert!(!plain.findings.iter().any(|f| f.reason.contains("SVD-145")));
    let (same, none) = ServerExport::open_with_maps(&own.0, None, None).unwrap();
    assert!(none.is_none());
    assert_eq!(same.findings, plain.findings);

    let maps = OtherMaps::open(&other.0).unwrap();
    assert_eq!(maps.zone_map(3), Some("new3.smd"));
    assert_eq!(maps.zone_map(4), None);
    assert_eq!(maps.file("NAMED.smd"), Some(Path::new("maps/named.smd")));
    assert_eq!(maps.zone_events(3), Some(Path::new("maps/03.evt")));
    assert_eq!(maps.zone_events(2), None);
    let (export, substitution) = ServerExport::open_with_maps(&own.0, None, Some(maps)).unwrap();
    let substitution = substitution.unwrap();
    let lines: Vec<usize> = export.tables["ZONE_INFO"]
        .rows
        .iter()
        .map(|row| row.line)
        .collect();
    assert_eq!(lines, [2, 3, 4, 5, 6]);
    assert_eq!(missing(&export), [5, 6]);
    let zone = |zone: u16, line, name: &str, source, file: Option<&str>| ZoneMap {
        zone,
        line,
        name: name.into(),
        source,
        file: file.map(PathBuf::from),
        events: (zone == 3).then(|| PathBuf::from("maps/03.evt")),
    };
    assert_eq!(
        substitution.zones,
        [
            zone(1, 2, "test.smd", MapSource::Own, Some("maps/test.SMD")),
            zone(2, 3, "Named.SMD", MapSource::OtherByName, Some("maps/named.smd")),
            zone(3, 4, "old3.smd", MapSource::OtherByZone, Some("maps/New3.smd")),
            zone(4, 5, "gone.smd", MapSource::None, None),
            zone(5, 6, "old5.smd", MapSource::None, None),
        ]
    );
    let warnings: Vec<(usize, &str)> = export
        .findings
        .iter()
        .filter(|f| f.reason.starts_with("SVD-145"))
        .map(|f| {
            assert_eq!(
                (f.severity, f.file.as_path(), f.column.as_deref()),
                (Severity::Warning, Path::new("ZONE_INFO.csv"), Some("strZoneName"))
            );
            (f.line, f.reason.as_str())
        })
        .collect();
    assert_eq!(
        warnings,
        [
            (
                3,
                "SVD-145: map maps/named.smd taken from the other server source by name"
            ),
            (
                4,
                "SVD-145: map maps/New3.smd and events maps/03.evt taken from the other server source, whose ZONE_INFO \
                 gives the map for zone 3"
            ),
            (
                6,
                "SVD-145: the other server source's map for zone 5, maps/test.smd, not taken: this source has a \
                 different map of that name"
            ),
        ]
    );
}

/// SVD-145: the other source passes SVD-105 as any server source does, and must hold a `ZONE_INFO`; a file on none of
/// SVD-105's lists is unknown there too, never opened (Q-2163).
#[test]
fn svd_145_the_other_source_is_checked_as_a_source() {
    let other = Fixture::new();
    other.write("export.toml", "format = 1\n");
    fs::create_dir(other.0.join("maps")).unwrap();
    other.write("maps/a.smd", [0xff]);
    let error = OtherMaps::open(&other.0).unwrap_err();
    assert_eq!(error.to_string(), "ZONE_INFO.csv: missing required table");
    other.table("ZONE_INFO", &[&[("strZoneName", "a.smd")]]);
    other.write("accounts.csv", "x\n");
    assert_eq!(OtherMaps::open(&other.0).unwrap().zone_map(1), Some("a.smd"));
    fs::remove_file(other.0.join("accounts.csv")).unwrap();
    assert_eq!(OtherMaps::open(&other.0).unwrap().zone_map(1), Some("a.smd"));
}

/// SVD-145 (Q-2663): a folder of maps alone, with no manifest, table or backup, gives its maps by name only; with a
/// manifest it must hold a `ZONE_INFO` as before, and an empty folder is refused as a source.
#[test]
fn svd_145_q_2663_a_folder_of_maps_alone() {
    let other = Fixture::new();
    fs::create_dir(other.0.join("maps")).unwrap();
    other.write("maps/A.smd", [0xff]);
    other.write("maps/7.evt", [0xff]);
    let maps = OtherMaps::open(&other.0).unwrap();
    assert_eq!(maps.file("a.SMD"), Some(Path::new("maps/A.smd")));
    assert_eq!(maps.zone_map(1), None);
    other.write("export.toml", "format = 1\n");
    let error = OtherMaps::open(&other.0).unwrap_err();
    assert_eq!(error.to_string(), "ZONE_INFO.csv: missing required table");
    let empty = Fixture::new();
    assert!(OtherMaps::open(&empty.0).is_err());
}

/// SVD-103 (MAP-560, Q-2192): `EVENT_TRIGGER` is read, with its four columns, only when the open asks for it;
/// otherwise it stays an accepted table left unread.
#[test]
fn svd_103_q_2192_event_trigger_is_read_only_when_asked() {
    let fixture = Fixture::minimal();
    fixture.table(
        "EVENT_TRIGGER",
        &[&[
            ("nIndex", "1"),
            ("bNpcType", "28"),
            ("sNpcID", "3"),
            ("nTriggerNum", "40001"),
        ]],
    );
    let unread = fixture.open().unwrap();
    assert!(!unread.tables.contains_key("EVENT_TRIGGER"));
    assert!(unread.accepted_not_read.contains_key("EVENT_TRIGGER"));
    let options = OpenOptions { event_trigger: true };
    let (read, _) = ServerExport::open_with_options(&fixture.0, None, None, options).unwrap();
    assert!(!read.accepted_not_read.contains_key("EVENT_TRIGGER"));
    let table = &read.tables["EVENT_TRIGGER"];
    let row = &table.rows[0];
    for (column, value) in [
        ("nIndex", 1),
        ("bNpcType", 28),
        ("sNpcID", 3),
        ("nTriggerNum", 40001),
    ] {
        assert_eq!(table.cell(row, column), Some(&Cell::Integer(value)), "{column}");
    }
}

/// SVD-103 (MAP-552): an `ITEM_EXCHANGE` count is read up to 32 bits, as a row paying 1,500,000 experience or taking
/// 10,000,000 gold has; none is refused for passing 16 bits.
#[test]
fn svd_103_exchange_counts_pass_16_bits() {
    let fixture = Fixture::minimal();
    let mut cells: Vec<(String, String)> =
        vec![("nIndex".into(), "98".into()), ("bRandomFlag".into(), "0".into())];
    for side in ["Origin", "Exchange"] {
        for place in 1..=5 {
            let (item, count) = match (side, place) {
                ("Origin", 1) => ("900000000", "10000000"),
                ("Exchange", 1) => ("900001000", "1500000"),
                _ => ("0", "0"),
            };
            cells.push((format!("n{side}ItemNum{place}"), item.into()));
            cells.push((format!("n{side}ItemCount{place}"), count.into()));
        }
    }
    let row: Vec<(&str, &str)> = cells
        .iter()
        .map(|(column, value)| (column.as_str(), value.as_str()))
        .collect();
    fixture.table("ITEM_EXCHANGE", &[&row]);
    let export = fixture.open().unwrap();
    let table = &export.tables["ITEM_EXCHANGE"];
    assert_eq!(table.rows.len(), 1, "{:?}", export.findings);
    let row = &table.rows[0];
    assert_eq!(
        table.cell(row, "nOriginItemCount1"),
        Some(&Cell::Integer(10_000_000))
    );
    assert_eq!(
        table.cell(row, "nExchangeItemCount1"),
        Some(&Cell::Integer(1_500_000))
    );
}

/// 54 (MAP-909, MAP-911): `QUEST_HELPER` is read with its required columns; the level, experience, exchange and talk
/// columns may be absent and read as 0.
#[test]
fn map_911_the_server_helper_rows() {
    let fixture = Fixture::minimal();
    fixture.table(
        "QUEST_HELPER",
        &[&[
            ("nIndex", "7"),
            ("bClass", "5"),
            ("bNation", "3"),
            ("sNpcId", "9"),
            ("sEventDataIndex", "41"),
            ("bEventStatus", "1"),
            ("nEventTriggerIndex", "100"),
            ("strLuaFilename", "a.lua"),
        ]],
    );
    let export = fixture.open().unwrap();
    let table = &export.tables["QUEST_HELPER"];
    assert_eq!(table.rows.len(), 1, "{:?}", export.findings);
    let row = &table.rows[0];
    assert_eq!(table.cell(row, "nEventTriggerIndex"), Some(&Cell::Integer(100)));
    assert_eq!(
        table.cell(row, "strLuaFilename"),
        Some(&Cell::Text("a.lua".into()))
    );
    assert_eq!(table.cell(row, "nExchangeIndex"), Some(&Cell::Integer(0)));
}
