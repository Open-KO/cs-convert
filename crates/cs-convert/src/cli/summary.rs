//! CONV-087: `summary.json`, the last file `import` writes: the outcome in one short file for a script or an
//! assistant, read from what the run left in its folder (`inventory.json` and `convert/report.json`).

use std::{
    collections::BTreeMap,
    fs,
    path::{Path, PathBuf},
};

use serde_json::{Value, json};

/// The file's name, in the output folder.
pub(crate) const SUMMARY: &str = "summary.json";

/// The most problems listed.
const PROBLEMS: usize = 20;

/// What each exit code of `import` means (CONV-080).
fn meaning(code: u8) -> &'static str {
    match code {
        0 => "a release, everything known",
        1 => "a release in which something is unknown, damaged or failed",
        2 => "refused: nothing was converted",
        3 => "packing or the release failed",
        _ => "an unexpected exit",
    }
}

/// Writes the summary of the run that ends with `code` (and `message`, for a refusal or failure) into `out`.
pub(crate) fn write(out: &Path, code: u8, message: Option<&str>) -> std::io::Result<()> {
    let read = |path: PathBuf| {
        fs::read(path)
            .ok()
            .and_then(|bytes| serde_json::from_slice::<Value>(&bytes).ok())
    };
    let report = read(out.join(super::import::CONVERT).join(crate::writer::REPORT));
    let inventory = read(out.join(super::import::INVENTORY));
    let summary = build(out, code, message, report.as_ref(), inventory.as_ref());
    let mut text = serde_json::to_string_pretty(&summary).map_err(std::io::Error::other)?;
    text.push('\n');
    fs::write(out.join(SUMMARY), text)
}

/// The summary, from the run's report and inventory when it wrote them.
fn build(
    out: &Path,
    code: u8,
    message: Option<&str>,
    report: Option<&Value>,
    inventory: Option<&Value>,
) -> Value {
    let version = |role: &str| {
        inventory
            .and_then(|inventory| inventory["sources"].as_array())
            .and_then(|sources| sources.iter().find(|source| source["role"] == role))
            .and_then(|source| source["version"].as_str())
            .map(str::to_owned)
    };
    let mut summary = json!({
        "format": "cs-convert-summary-1",
        "exit": { "code": code, "meaning": meaning(code) },
        "versions": { "client": version("client"), "server": version("server") },
        "counts": report.map(counts),
        "problems": problems(report, inventory),
        "next": next(out, code),
    });
    if let Some(message) = message {
        summary["exit"]["message"] = json!(message);
    }
    summary
}

/// The length of the list at `pointer`, when the report has server zones: the report leaves an empty list out.
fn len(report: &Value, pointer: &str) -> Option<usize> {
    match report.pointer(pointer) {
        Some(value) => value.as_array().map(Vec::len),
        None => report.pointer("/server/zones").map(|_| 0),
    }
}

/// The number at `pointer`, when the report has it.
fn number(report: &Value, pointer: &str) -> Option<u64> {
    report.pointer(pointer).and_then(Value::as_u64)
}

/// The counts the owner asks about first. A count the run has nothing for (no server data) is null.
fn counts(report: &Value) -> Value {
    let zones = "/server/zones";
    let emitted = number(report, &format!("{zones}/spawns_emitted"));
    let input = number(report, &format!("{zones}/spawns_input_rows"));
    let moved = len(report, &format!("{zones}/moved_spawns")).map(|moved| moved as u64);
    json!({
        "zones_with_server_map": len(report, &format!("{zones}/ground_comparisons")).or_else(|| {
            report.pointer(&format!("{zones}/ground_comparisons")).and_then(Value::as_object).map(|zones| zones.len())
        }),
        "zones_without_server_map": len(report, &format!("{zones}/no_server_map")),
        "spawns_kept": emitted.zip(moved).map(|(emitted, moved)| emitted.saturating_sub(moved)),
        "spawns_moved": moved,
        "spawns_dropped": input.zip(emitted).map(|(input, emitted)| input.saturating_sub(emitted)),
        "items": number(report, "/server/counts/ITEM/kept_rows").or_else(|| number(report, "/items/base_rows")),
        "quests": report.pointer("/server/quest_variants").and_then(Value::as_object).map(|quests| quests.len()),
        "scripts": number(report, &format!("{zones}/evt_parsed")),
    })
}

/// CONV-086: the codes the summary gives of its own; the rest are the report's and the inventory's.
#[cfg(test)]
pub(crate) const CODES: [&str; 4] = [
    "conversion_stopped",
    "quest_scripts_other_database",
    "spawns_dropped",
    "zones_without_server_map",
];

/// At most [`PROBLEMS`], most important first: what stopped or failed, then files not known, zones without their
/// server map, spawns dropped, server rows refused, missing references and warnings; by count within each. Each is
/// one code (CONV-086) and rule, with how many and one example.
fn problems(report: Option<&Value>, inventory: Option<&Value>) -> Vec<Value> {
    let mut groups: BTreeMap<(u8, String, String), (usize, String)> = BTreeMap::new();
    let mut add = |rank: u8, entry: Option<&Value>, code: &str, example: String| {
        let code = entry
            .and_then(|entry| entry["code"].as_str())
            .unwrap_or(code)
            .to_owned();
        let rule = entry
            .and_then(|entry| entry["rule"].as_str())
            .unwrap_or_default()
            .to_owned();
        groups.entry((rank, code, rule)).or_insert((0, example)).0 += 1;
    };
    let text = |value: &Value| {
        value
            .as_str()
            .map(str::to_owned)
            .unwrap_or_else(|| value.to_string())
    };
    let list = |value: Option<&Value>| value.and_then(Value::as_array).cloned().unwrap_or_default();
    if let Some(report) = report {
        if report["stopped_early"].as_bool() == Some(true) {
            add(
                0,
                None,
                "conversion_stopped",
                "the conversion stopped before writing a package".into(),
            );
        }
        for error in list(report.get("errors")) {
            add(
                0,
                Some(&error),
                "file_convert_failed",
                format!("{}: {}", text(&error["file"]), text(&error["reason"])),
            );
        }
        for zone in list(report.pointer("/server/zones/no_server_map")) {
            add(
                2,
                None,
                "zones_without_server_map",
                format!("zone {}", text(&zone["cs_zone"])),
            );
        }
        // MAP-909: more than a tenth of the scripts' `SaveEvent` calls with no helper row.
        let scripts = |key: &str| number(report, &format!("/server/lua_scripts/{key}")).unwrap_or(0);
        let (calls, without) = (scripts("save_event_calls"), scripts("save_event_without_row"));
        if without * 10 > calls {
            add(
                3,
                None,
                "quest_scripts_other_database",
                format!("{without} of {calls} SaveEvent calls name a helper row the database doesn't have"),
            );
        }
        for spawn in list(report.pointer("/server/zones/skipped_spawns")) {
            add(3, None, "spawns_dropped", text(&spawn["reason"]));
        }
        for finding in list(report.pointer("/server/findings")) {
            if finding["severity"] == "error" {
                add(4, Some(&finding), "server_row_refused", text(&finding["reason"]));
            }
        }
        for missing in list(report.get("missing_references")) {
            add(
                5,
                Some(&missing),
                "reference_not_indexed",
                text(&missing["reference"]),
            );
        }
        for warning in list(report.get("warnings")) {
            add(
                6,
                Some(&warning),
                "stock_defect",
                format!("{}: {}", text(&warning["file"]), text(&warning["reason"])),
            );
        }
    }
    for file in list(inventory.and_then(|inventory| inventory.get("files"))) {
        if matches!(file["status"].as_str(), Some("unknown" | "damaged" | "failed")) {
            add(1, Some(&file), "file_failed", text(&file["path"]));
        }
    }
    let mut problems: Vec<_> = groups.into_iter().collect();
    problems.sort_by(
        |((a_rank, a_code, a_rule), (a_count, _)), ((b_rank, b_code, b_rule), (b_count, _))| {
            (a_rank, b_count, a_code, a_rule).cmp(&(b_rank, a_count, b_code, b_rule))
        },
    );
    problems
        .into_iter()
        .take(PROBLEMS)
        .map(|((_, code, rule), (count, example))| {
            let mut problem = json!({ "code": code, "count": count, "example": example });
            if !rule.is_empty() {
                problem["rule"] = json!(rule);
            }
            problem
        })
        .collect()
}

/// The exact commands that host the release and open the report, when the run made them.
fn next(out: &Path, code: u8) -> Vec<Value> {
    let mut next = Vec::new();
    let store = out.join(super::import::STORE);
    if code <= 1 && store.is_dir() {
        next.push(json!({
            "what": "host the release on this computer and start the game client against it",
            "command": ["cs-playtest", "--package-store", store.display().to_string()],
        }));
    }
    let report = out.join(super::import::REPORT_HTML);
    if report.is_file() {
        let open: Vec<String> = if cfg!(windows) {
            vec!["explorer".into(), report.display().to_string()]
        } else if cfg!(target_os = "macos") {
            vec!["open".into(), report.display().to_string()]
        } else {
            vec!["xdg-open".into(), report.display().to_string()]
        };
        next.push(json!({ "what": "open the report for the owner", "command": open }));
    }
    next
}

#[cfg(test)]
mod tests {
    use serde_json::json;

    /// CONV-087: the counts, the problems by importance and the next commands, from a run's report and inventory.
    #[test]
    fn conv_087_the_summary_counts_ranks_and_says_what_next() {
        let folder = tempfile::tempdir().unwrap();
        std::fs::create_dir_all(folder.path().join("store")).unwrap();
        std::fs::write(folder.path().join("report.html"), "<html></html>").unwrap();
        let report = json!({
            "stopped_early": false,
            "errors": [],
            "warnings": (0..30).map(|number| json!({
                "file": format!("chr/{number}.csclips"), "class": "known_defect",
                "reason": format!("MAP-{} check: something", 300 + number % 25),
                "code": "stock_defect", "rule": format!("MAP-{}", 300 + number % 25),
            })).chain([json!({"file": "a", "class": "absent", "code": "input_absent", "reason": "not there"})]).collect::<Vec<_>>(),
            "missing_references": [{"file": null, "reference": "zones/a.dxt", "reason": "not_indexed", "code": "reference_not_indexed"}],
            "items": {"base_rows": 10},
            "server": {
                "counts": {"ITEM": {"kept_rows": 1200}},
                "quest_variants": {"7": 1, "8": 2},
                "findings": [{"severity": "error", "code": "server_row_refused", "rule": "SVD-103", "reason": "SVD-103 a row refused"}, {"severity": "warning", "reason": "x"}],
                "zones": {
                    "ground_comparisons": {"10": {}, "20": {}},
                    "no_server_map": [{"cs_zone": 810}],
                    "moved_spawns": [{}, {}],
                    "skipped_spawns": [{"reason": "zone 91 client row was not converted"}],
                    "spawns_input_rows": 100, "spawns_emitted": 98, "evt_parsed": 3,
                },
            },
        });
        let inventory = json!({
            "sources": [{"role": "client", "version": "ko1534"}, {"role": "server", "version": "ko1534"}],
            "files": [{"status": "converted", "path": "a"}, {"status": "failed", "code": "file_failed", "path": "data/b.tbl"}],
        });
        let summary = super::build(folder.path(), 1, None, Some(&report), Some(&inventory));
        assert_eq!(summary["exit"]["code"], 1);
        assert_eq!(
            summary["versions"],
            json!({"client": "ko1534", "server": "ko1534"})
        );
        assert_eq!(
            summary["counts"],
            json!({
                "zones_with_server_map": 2, "zones_without_server_map": 1, "spawns_kept": 96, "spawns_moved": 2,
                "spawns_dropped": 2, "items": 1200, "quests": 2, "scripts": 3,
            })
        );
        let problems = summary["problems"].as_array().unwrap();
        assert_eq!(problems.len(), 20, "at most 20");
        let codes: Vec<&str> = problems
            .iter()
            .map(|problem| problem["code"].as_str().unwrap())
            .collect();
        assert_eq!(
            &codes[..6],
            [
                "file_failed",
                "zones_without_server_map",
                "spawns_dropped",
                "server_row_refused",
                "reference_not_indexed",
                "stock_defect"
            ]
        );
        assert_eq!(problems[5]["count"], 2, "two warnings name MAP-300");
        assert_eq!(problems[5]["rule"], "MAP-300");
        assert_eq!(problems[3]["rule"], "SVD-103");
        assert!(problems[0].get("rule").is_none());
        assert_eq!(problems[1]["example"], "zone 810");
        let next = summary["next"].as_array().unwrap();
        assert_eq!(next[0]["command"][0], "cs-playtest");
        assert!(next[0]["command"][2].as_str().unwrap().ends_with("store"));
        assert!(next[1]["command"][1].as_str().unwrap().ends_with("report.html"));
    }

    /// CONV-087: a refused run still says why, and proposes nothing to host.
    #[test]
    fn conv_087_a_refusal_has_its_message_and_no_next_command() {
        let folder = tempfile::tempdir().unwrap();
        let summary = super::build(folder.path(), 2, Some("--realm \"\": empty"), None, None);
        assert_eq!(summary["exit"]["meaning"], "refused: nothing was converted");
        assert_eq!(summary["exit"]["message"], "--realm \"\": empty");
        assert!(summary["counts"].is_null());
        assert_eq!(summary["next"], json!([]));
        assert_eq!(summary["versions"], json!({"client": null, "server": null}));
    }

    /// MAP-909: more than a tenth of the scripts' `SaveEvent` calls with no helper row is a problem; a tenth isn't.
    #[test]
    fn map_909_scripts_of_another_database() {
        let report = |without: u64| json!({"server": {"lua_scripts": {"save_event_calls": 10, "save_event_without_row": without}}});
        let codes = |without| {
            super::problems(Some(&report(without)), None)
                .iter()
                .map(|problem| problem["code"].as_str().unwrap().to_owned())
                .collect::<Vec<_>>()
        };
        assert_eq!(codes(2), ["quest_scripts_other_database"]);
        assert!(codes(1).is_empty());
    }

    /// CONV-087: the report leaves an empty list out; with server zones, that counts 0.
    #[test]
    fn conv_087_a_left_out_list_counts_none() {
        let report = json!({"server": {"zones": {"spawns_input_rows": 5, "spawns_emitted": 5}}});
        let counts = super::counts(&report);
        assert_eq!(counts["spawns_moved"], 0);
        assert_eq!(counts["spawns_kept"], 5);
        assert_eq!(counts["zones_without_server_map"], 0);
        assert!(
            super::counts(&json!({}))["spawns_moved"].is_null(),
            "no server data: nothing to count"
        );
    }
}
