//! CONV-082: `import`'s `report.html`, for the person who ran it. One static file: no script, nothing loaded from
//! elsewhere and no row of any table; names, paths, counts and sizes only. Built from the inventory (CONV-081) and the
//! features the release carries (CONV-054), with no clock time, so the same input gives the same bytes.

use std::{collections::BTreeMap, fmt::Write};

use super::inventory::{Area, FileEntry, Inventory};
use crate::studio::{Completeness, FeatureState, Features};

/// Where the support ZIP goes (CONV-082).
pub(crate) const SUPPORT_ADDRESS: &str = "support@crescentsiege.com";

/// CONV-082: a support ZIP over this many bytes is said to be too large to mail, with its largest entries listed.
const MAIL_LIMIT: u64 = 25 * 1024 * 1024;

/// The most file paths shown under one reason; the rest are counted.
const PATHS_SHOWN: usize = 20;

/// The support ZIP `report.html` names (CONV-083), when one was made.
pub(crate) struct SupportZip {
    pub(crate) path: String,
    pub(crate) size: u64,
    /// Its largest entries, largest first, with their sizes.
    pub(crate) largest: Vec<(String, u64)>,
}

/// One reason things won't work, with its lines and the one thing to do about it.
struct Reason {
    heading: String,
    lines: Vec<String>,
    action: String,
}

/// The features `client` and `server` carry, by name, in the feature set's order.
pub(crate) fn features(
    scans: &[crate::studio::SourceScan],
    client: Option<&str>,
    server: Option<&str>,
) -> Vec<(String, FeatureState)> {
    let set = Features::stock();
    let names: BTreeMap<&str, &str> = set
        .features
        .iter()
        .map(|feature| (feature.id.as_str(), feature.name.as_str()))
        .collect();
    set.for_choices(scans, client, server)
        .into_iter()
        .map(|state| {
            let name = names
                .get(state.feature.as_str())
                .copied()
                .unwrap_or(&state.feature)
                .to_owned();
            (name, state)
        })
        .collect()
}

/// The report's HTML.
pub(crate) fn render(
    inventory: &Inventory,
    features: &[(String, FeatureState)],
    support: Option<&SupportZip>,
) -> String {
    let mut html = String::new();
    html.push_str(
        "<!DOCTYPE html>\n<html lang=\"en\">\n<head>\n<meta charset=\"utf-8\">\n\
         <title>Crescent Siege import report</title>\n<style>\n\
         body { font-family: sans-serif; max-width: 60em; margin: 2em auto; padding: 0 1em; line-height: 1.4; }\n\
         table { border-collapse: collapse; margin: 0.5em 0 1em; }\n\
         th, td { border: 1px solid #999; padding: 0.2em 0.6em; text-align: left; }\n\
         td.n { text-align: right; }\n\
         code { font-size: 0.95em; }\n\
         </style>\n</head>\n<body>\n<h1>Crescent Siege import report</h1>\n",
    );
    found(&mut html, inventory);
    will_work(&mut html, features);
    let reasons = reasons(inventory, features);
    wont_work(&mut html, &reasons);
    what_to_do(&mut html, &reasons);
    coverage(&mut html, inventory);
    support_section(&mut html, !reasons.is_empty(), support);
    html.push_str("</body>\n</html>\n");
    html
}

/// CONV-052 (Q-2216): a source's version, with the build its client claims beside it when that is another: a 1506
/// client whose fingerprints are 1534's reads "ko1534 (the client says 1505; its data reads as ko1534's)".
fn version_cell(version: &str, says: Option<&str>) -> String {
    match says {
        Some(says) if version == "unknown" => format!("{version} (the client says {says})"),
        Some(says) if version.strip_prefix("ko") != Some(says) => {
            format!("{version} (the client says {says}; its data reads as {version}'s)")
        }
        _ => version.to_owned(),
    }
}

/// CONV-065 (Q-2216): how the report names a later client's pack refusals.
pub(crate) const NOT_YET_PACKABLE: &str = "later client, not yet packable (Steam-era milestone)";

/// CONV-065 (Q-2216): `html` with a section naming a later client's pack `refusal`, before its support section (which
/// [`with_support`] rewrites). A report that names it already is kept.
pub(crate) fn with_not_packable(html: &str, refusal: &str) -> String {
    const HEADING: &str = "<h2>Not yet packable</h2>\n";
    if html.contains(HEADING) {
        return html.to_owned();
    }
    let at = html
        .find("<h2>Support</h2>\n")
        .or_else(|| html.find("</body>"))
        .unwrap_or(html.len());
    let section = format!(
        "{HEADING}<p>This client is a {NOT_YET_PACKABLE}: the conversion and this inventory are complete, but the \
         pack refused the converted package: <code>{}</code></p>\n",
        escape(refusal)
    );
    format!("{}{section}{}", &html[..at], &html[at..])
}

/// `html` with its support section rewritten for `support` (CONV-083 names the ZIP once it is made).
pub(crate) fn with_support(html: &str, support: Option<&SupportZip>) -> String {
    const HEADING: &str = "<h2>Support</h2>\n";
    let Some(start) = html.find(HEADING) else {
        return html.to_owned();
    };
    let mut out = html[..start].to_owned();
    let needed = html.contains("<h2>What you can do</h2>\n<ul>");
    support_section(&mut out, needed, support);
    out.push_str("</body>\n</html>\n");
    out
}

pub(crate) fn escape(text: &str) -> String {
    let mut out = String::with_capacity(text.len());
    for c in text.chars() {
        match c {
            '&' => out.push_str("&amp;"),
            '<' => out.push_str("&lt;"),
            '>' => out.push_str("&gt;"),
            '"' => out.push_str("&quot;"),
            '\'' => out.push_str("&#39;"),
            c => out.push(c),
        }
    }
    out
}

/// A byte count as people read it.
fn size(bytes: u64) -> String {
    const UNITS: [&str; 4] = ["KB", "MB", "GB", "TB"];
    if bytes < 1024 {
        return format!("{bytes} bytes");
    }
    let mut value = bytes as f64 / 1024.0;
    let mut unit = 0;
    while value >= 1024.0 && unit + 1 < UNITS.len() {
        value /= 1024.0;
        unit += 1;
    }
    format!("{value:.1} {}", UNITS[unit])
}

fn found(html: &mut String, inventory: &Inventory) {
    html.push_str(
        "<h2>What we found</h2>\n<table>\n<tr><th>Source</th><th>Folder</th><th>Version</th><th>Form</th>\
                   <th>Size</th><th>Files</th><th>Tables</th><th>Personal tables</th></tr>\n",
    );
    for source in &inventory.sources {
        let files: Vec<&FileEntry> = inventory
            .files
            .iter()
            .filter(|file| file.source == source.id)
            .collect();
        let tables = inventory.tables.iter().filter(|table| table.source == source.id);
        let (tables, personal) = tables.fold((0, 0), |(all, personal), table| {
            (all + 1, personal + usize::from(table.status == "personal"))
        });
        let _ = writeln!(
            html,
            "<tr><td>{} ({})</td><td><code>{}</code></td><td>{}</td><td>{}</td><td class=\"n\">{}</td>\
             <td class=\"n\">{}</td><td class=\"n\">{tables}</td><td class=\"n\">{personal}</td></tr>",
            escape(&source.id),
            source.role,
            escape(&source.path),
            escape(&version_cell(source.version, source.client_says.as_deref())),
            source.form.unwrap_or("client"),
            size(files.iter().map(|file| file.size).sum()),
            files.len(),
        );
    }
    html.push_str("</table>\n");
    html.push_str(
        "<p>The first client and the first server are converted; any others are only listed. Personal tables \
         (accounts, characters, clans, mail and logs) are never read: only their names, columns and row counts \
         are listed.</p>\n",
    );
}

fn will_work(html: &mut String, features: &[(String, FeatureState)]) {
    html.push_str("<h2>What will work</h2>\n");
    let working: Vec<_> = features
        .iter()
        .filter(|(_, state)| state.state != Completeness::Absent)
        .collect();
    if working.is_empty() {
        html.push_str("<p>None of the game's features has everything it needs.</p>\n");
        return;
    }
    html.push_str("<ul>\n");
    for (name, state) in working {
        let partly = if state.state == Completeness::Partial {
            " (in part: see below)"
        } else {
            ""
        };
        let _ = writeln!(html, "<li>{}{partly}</li>", escape(name));
    }
    html.push_str("</ul>\n");
}

/// Why a file has its status, when the inventory gives no reason of its own.
fn default_why(status: &str) -> &'static str {
    match status {
        "unknown" => "not a kind of file the converter reads",
        "damaged" => "its reader refused it",
        _ => "its conversion stopped",
    }
}

fn action_for(status: &str, why: &str) -> String {
    match status {
        "unknown" if why.contains("SVD-105") => {
            "These files are in the server folder but are not part of the server export, so they were not read. \
             Move them out of the folder, or leave them: the release does not need them."
                .into()
        }
        "unknown" => "The release works without these files. If they matter to your game, send the support ZIP so \
                      the converter can learn to read them."
            .into(),
        "damaged" => "Compare these files with a fresh copy of the game: they may be cut short or changed. If the \
                      copy is good, send the support ZIP."
            .into(),
        _ => "The converter read these files but could not convert them. That is the converter's fault: send the \
              support ZIP."
            .into(),
    }
}

fn reasons(inventory: &Inventory, features: &[(String, FeatureState)]) -> Vec<Reason> {
    let mut grouped: BTreeMap<(&str, String), Vec<String>> = BTreeMap::new();
    for file in &inventory.files {
        if matches!(file.status, "unknown" | "damaged" | "failed") {
            let why = file
                .why
                .clone()
                .unwrap_or_else(|| default_why(file.status).to_owned());
            grouped
                .entry((file.status, why))
                .or_default()
                .push(format!("{}/{}", file.source, file.path));
        }
    }
    for table in &inventory.tables {
        if table.status == "unknown" {
            let why = table
                .why
                .clone()
                .unwrap_or_else(|| "a database table the conversion could not read".into());
            grouped
                .entry(("unknown", why))
                .or_default()
                .push(format!("{}/{}: {}", table.source, table.file, table.name));
        }
    }
    let label = |status: &str| match status {
        "unknown" => "Unknown",
        "damaged" => "Damaged",
        _ => "Failed",
    };
    let mut reasons: Vec<Reason> = grouped
        .into_iter()
        .map(|((status, why), lines)| Reason {
            heading: format!("{}: {why} ({})", label(status), lines.len()),
            action: action_for(status, &why),
            lines,
        })
        .collect();
    for (name, state) in features {
        if state.state == Completeness::Complete {
            continue;
        }
        let lines: Vec<String> = state
            .missing
            .iter()
            .map(|missing| {
                if missing.suppliers.is_empty() {
                    format!("needs {}", missing.need)
                } else {
                    format!("needs {} ({} has it)", missing.need, missing.suppliers.join(", "))
                }
            })
            .collect();
        let suppliers: Vec<&str> = state
            .missing
            .iter()
            .flat_map(|missing| missing.suppliers.iter().map(String::as_str))
            .collect();
        let action = if suppliers.is_empty() {
            format!("To have {name}, add a client or server folder that has what it needs.")
        } else {
            format!(
                "To have {name}, run the import with {} as the first source of its kind.",
                suppliers.join(" or ")
            )
        };
        let state = if state.state == Completeness::Absent {
            "missing"
        } else {
            "in part"
        };
        reasons.push(Reason {
            heading: format!("{name}: {state}"),
            lines,
            action,
        });
    }
    reasons
}

fn wont_work(html: &mut String, reasons: &[Reason]) {
    html.push_str("<h2>What won't work, and why</h2>\n");
    if reasons.is_empty() {
        html.push_str(
            "<p>Nothing: every file was converted or is not needed, and every feature is complete.</p>\n",
        );
        return;
    }
    for reason in reasons {
        let _ = writeln!(html, "<h3>{}</h3>\n<ul>", escape(&reason.heading));
        for line in reason.lines.iter().take(PATHS_SHOWN) {
            let _ = writeln!(html, "<li><code>{}</code></li>", escape(line));
        }
        if reason.lines.len() > PATHS_SHOWN {
            let _ = writeln!(html, "<li>and {} more</li>", reason.lines.len() - PATHS_SHOWN);
        }
        html.push_str("</ul>\n");
    }
}

fn what_to_do(html: &mut String, reasons: &[Reason]) {
    html.push_str("<h2>What you can do</h2>\n");
    if reasons.is_empty() {
        html.push_str("<p>Nothing is needed: host the release in <code>store/</code>.</p>\n");
        return;
    }
    html.push_str("<ul>\n");
    for reason in reasons {
        let _ = writeln!(
            html,
            "<li><strong>{}</strong>: {}</li>",
            escape(&reason.heading),
            escape(&reason.action)
        );
    }
    html.push_str("</ul>\n");
}

fn coverage(html: &mut String, inventory: &Inventory) {
    const COLUMNS: [&str; 5] = ["converted", "unused", "unknown", "damaged", "failed"];
    let mut counts: BTreeMap<Area, [usize; 5]> = BTreeMap::new();
    let mut count = |area: Area, status: &str| {
        // A personal table is understood and left unread: it counts as unused.
        let status = if status == "personal" { "unused" } else { status };
        if let Some(column) = COLUMNS.iter().position(|name| *name == status) {
            counts.entry(area).or_default()[column] += 1;
        }
    };
    for file in &inventory.files {
        count(file.area, file.status);
    }
    for table in &inventory.tables {
        count(Area::ServerData, table.status);
    }
    html.push_str("<h2>Coverage by area</h2>\n<table>\n<tr><th>Area</th>");
    for column in COLUMNS {
        let mut heading = column.to_owned();
        heading[..1].make_ascii_uppercase();
        let _ = write!(html, "<th>{heading}</th>");
    }
    html.push_str("</tr>\n");
    for area in Area::ALL {
        let Some(row) = counts.get(&area) else {
            continue;
        };
        let _ = write!(html, "<tr><td>{}</td>", area.name());
        for value in row {
            let _ = write!(html, "<td class=\"n\">{value}</td>");
        }
        html.push_str("</tr>\n");
    }
    html.push_str("</table>\n<p>Files and database tables, counted once each.</p>\n");
}

fn support_section(html: &mut String, needed: bool, support: Option<&SupportZip>) {
    html.push_str("<h2>Support</h2>\n");
    let _ = writeln!(
        html,
        "<p>Questions and reports go to <code>{SUPPORT_ADDRESS}</code>.</p>"
    );
    match support {
        Some(zip) => {
            let _ = writeln!(
                html,
                "<p>The support ZIP is <code>{}</code> ({}). It holds no database file and no settings, log or \
                 password file.</p>",
                escape(&zip.path),
                size(zip.size)
            );
            if zip.size > MAIL_LIMIT {
                let _ = writeln!(
                    html,
                    "<p>It is over {}, more than most mail services take. Take out its largest entries:</p>\n<ul>",
                    size(MAIL_LIMIT)
                );
                for (entry, bytes) in &zip.largest {
                    let _ = writeln!(html, "<li><code>{}</code> ({})</li>", escape(entry), size(*bytes));
                }
                html.push_str("</ul>\n");
            }
        }
        None if needed => html.push_str(
            "<p>No support ZIP was made. Run <code>cs-convert support-zip</code> on this folder to make one.</p>\n",
        ),
        None => html.push_str("<p>Nothing is unknown or failed, so no support ZIP is needed.</p>\n"),
    }
}

#[cfg(test)]
mod tests {

    /// CONV-052 (Q-2216): the claimed build stands beside a detected version it differs from, with the note that the
    /// data reads as the detected version's; an unknown version names the claim alone.
    #[test]
    fn conv_052_q_2216_the_claimed_build_beside_the_version() {
        assert_eq!(
            version_cell("ko1534", Some("1505")),
            "ko1534 (the client says 1505; its data reads as ko1534's)"
        );
        assert_eq!(version_cell("ko1534", Some("1534")), "ko1534");
        assert_eq!(version_cell("ko1534", None), "ko1534");
        assert_eq!(
            version_cell("unknown", Some("1505")),
            "unknown (the client says 1505)"
        );
    }
    use super::*;
    use crate::studio::{EntryKind, MissingNeed, Need, Target};

    #[test]
    fn conv_082_the_report_escapes_and_groups_by_reason() {
        let inventory = Inventory::of_files(&[
            ("data/<b>.xyz", "unknown", None),
            ("data/two.xyz", "unknown", None),
            ("data/cut.tbl", "damaged", Some("short by 4 bytes")),
            ("data/ok.tbl", "converted", None),
        ]);
        let html = render(&inventory, &[], None);
        assert!(
            html.contains("<code>client-1/data/&lt;b&gt;.xyz</code>"),
            "{html}"
        );
        assert!(!html.contains("<b>"), "{html}");
        assert!(
            html.contains("Unknown: not a kind of file the converter reads (2)"),
            "{html}"
        );
        assert!(html.contains("Damaged: short by 4 bytes (1)"), "{html}");
        assert!(html.contains("cs-convert support-zip"), "{html}");
        assert_eq!(html.matches("<h2>").count(), 6);

        let clean = render(
            &Inventory::of_files(&[("data/ok.tbl", "converted", None)]),
            &[],
            None,
        );
        assert!(clean.contains("no support ZIP is needed"), "{clean}");
    }

    #[test]
    fn conv_082_a_missing_feature_names_who_has_it() {
        let need = Need {
            kind: EntryKind::ClientTable,
            target: Target::File("data/item.tbl".into()),
            rows: Vec::new(),
            versions: Vec::new(),
        };
        let state = FeatureState {
            feature: "items".into(),
            state: Completeness::Absent,
            missing: vec![MissingNeed {
                need,
                suppliers: vec!["client-2".into()],
            }],
        };
        let html = render(&Inventory::of_files(&[]), &[("Items".into(), state)], None);
        assert!(html.contains("Items: missing"), "{html}");
        assert!(
            html.contains("run the import with client-2 as the first source of its kind"),
            "{html}"
        );
        assert!(html.contains("None of the game"), "{html}");
    }

    #[test]
    fn conv_082_a_large_support_zip_lists_what_to_trim() {
        let inventory = Inventory::of_files(&[("data/a.xyz", "unknown", None)]);
        let mut zip = SupportZip {
            path: "out/crescentsiege-support-2026-12-22.zip".into(),
            size: 1024 * 1024,
            largest: vec![("files/client-1/data/a.xyz".into(), 30 * 1024 * 1024)],
        };
        let small = render(&inventory, &[], Some(&zip));
        assert!(
            small.contains("(1.0 MB)") && !small.contains("Take out"),
            "{small}"
        );
        zip.size = 30 * 1024 * 1024;
        let large = render(&inventory, &[], Some(&zip));
        assert!(large.contains("over 25.0 MB"), "{large}");
        assert!(
            large.contains("<code>files/client-1/data/a.xyz</code> (30.0 MB)"),
            "{large}"
        );
        assert_eq!(size(512), "512 bytes");
    }
}
