//! CONV-084 (Q-2218): `triage`, our side of the support ZIP (CONV-083). Each ZIP is read as data only, within
//! bounds ([`archive`]); each `unknown`, `damaged` or `failed` inventory entry becomes a key (kind, format signature
//! and the reader's reason). A key the converter's fingerprints know, or that the seen list holds, is counted; each
//! new one gets an issue draft. `--open` alone posts anything ([`http`]). `triage fixture` writes a synthetic file
//! that keeps an entry's signature and layout, every row, string and payload byte generated.

mod archive;
mod http;
#[cfg(test)]
mod tests;

use std::{
    collections::{BTreeMap, BTreeSet},
    fmt::Write as _,
    fs,
    io::Write,
    path::{Path, PathBuf},
};

use clap::{Args, Subcommand};
use ko_formats::tbl::{Column, Container};
use serde::{Deserialize, Serialize};
use serde_json::Value;
use sha2::{Digest, Sha256};

use self::archive::Archive;

/// The statuses that make a key.
const FLAGGED: [&str; 3] = ["unknown", "damaged", "failed"];
/// The most header bytes of a file a draft shows.
const HEADER_BYTES: usize = 64;
/// The bytes of a file that are its signature when it is not a table.
const SIGNATURE_BYTES: usize = 16;
/// Rows a table fixture holds.
const FIXTURE_ROWS: u32 = 4;

#[derive(Args)]
#[command(args_conflicts_with_subcommands = true, subcommand_negates_reqs = true)]
pub(crate) struct TriageArgs {
    #[command(subcommand)]
    command: Option<TriageCommand>,
    /// The support ZIPs.
    #[arg(required = true)]
    zips: Vec<PathBuf>,
    /// The folder `triage.json`, `seen.json` and the `issues/` drafts go to.
    #[arg(long, required = true)]
    out: Option<PathBuf>,
    /// The keys already raised (default `<out>/seen.json`). The updated list is written to `<out>/seen.json`.
    #[arg(long)]
    seen: Option<PathBuf>,
    /// Post each new draft as an issue labelled `support` in the tracker `CS_TRIAGE_URL` names (with
    /// `CS_TRIAGE_TOKEN`), skipping a title already there. Without it, nothing leaves the machine.
    #[arg(long)]
    open: bool,
}

#[derive(Subcommand)]
enum TriageCommand {
    /// Write a synthetic file of an entry's kind, with its signature and layout and every row, string and payload byte
    /// generated, for the test corpus.
    Fixture(FixtureArgs),
}

#[derive(Args)]
struct FixtureArgs {
    /// The support ZIP.
    zip: PathBuf,
    /// The entry: its name in the ZIP (`files/client-1/data/x.tbl`) or its source-id path (`client-1/data/x.tbl`).
    entry: String,
    /// The folder the fixture is written to.
    #[arg(long)]
    out: PathBuf,
}

/// `cs-convert triage`. Exit 0 when every ZIP was triaged or refused with its reason; 1 when the output cannot be
/// written or the tracker refuses.
pub(crate) fn run(args: &TriageArgs, stdout: &mut impl Write) -> super::CommandResult {
    if let Some(TriageCommand::Fixture(fixture_args)) = &args.command {
        let line = fixture(&fixture_args.zip, &fixture_args.entry, &fixture_args.out)
            .map_err(|error| (1, error.into()))?;
        let _ = writeln!(stdout, "{line}");
        return Ok(0);
    }
    let out = args.out.as_deref().expect("clap requires --out");
    let tracker = if args.open {
        let url = std::env::var("CS_TRIAGE_URL").map_err(|_| (1, "--open needs CS_TRIAGE_URL".into()))?;
        Some(
            http::Tracker::new(&url, std::env::var("CS_TRIAGE_TOKEN").ok())
                .map_err(|error| (1, error.into()))?,
        )
    } else {
        None
    };
    let summary =
        triage(&args.zips, out, args.seen.as_deref(), tracker.as_ref()).map_err(|error| (1, error.into()))?;
    for line in summary {
        let _ = writeln!(stdout, "{line}");
    }
    Ok(0)
}

/// One ZIP's part of `triage.json`.
#[derive(Serialize)]
struct ZipReport {
    name: String,
    sha256: String,
    #[serde(skip_serializing_if = "Option::is_none")]
    refused: Option<String>,
    versions: Vec<Value>,
    counts: Counts,
    new_keys: Vec<String>,
    refused_entries: Vec<Refused>,
    nested: Vec<String>,
}

#[derive(Default, Serialize)]
struct Counts {
    entries: usize,
    flagged: usize,
    keys: usize,
    known: usize,
    seen: usize,
    new: usize,
}

#[derive(Serialize)]
struct Refused {
    entry: String,
    reason: String,
}

/// The keys raised already (`seen.json`).
#[derive(Default, Deserialize, Serialize)]
struct Seen {
    format: u32,
    keys: BTreeMap<String, String>,
}

/// One flagged file of one ZIP.
struct Flagged {
    zip: usize,
    source: String,
    path: String,
    size: u64,
    sha256: String,
    status: String,
    why: String,
    header: Option<Vec<u8>>,
}

/// A key and the files that carry it.
struct Key {
    kind: String,
    signature: String,
    reason: String,
    known: bool,
    files: Vec<Flagged>,
}

impl Key {
    fn id(&self) -> String {
        let digest = Sha256::digest(format!("{}\n{}\n{}", self.kind, self.signature, self.reason));
        digest.iter().take(6).map(|byte| format!("{byte:02x}")).collect()
    }
}

/// Triage `zips` into `out`. Returns the lines to print.
fn triage(
    zips: &[PathBuf],
    out: &Path,
    seen_path: Option<&Path>,
    tracker: Option<&http::Tracker>,
) -> Result<Vec<String>, String> {
    let written = |error: std::io::Error| format!("{}: {error}", out.display());
    fs::create_dir_all(out.join("issues")).map_err(written)?;
    let seen_path = seen_path.map_or_else(|| out.join("seen.json"), Path::to_path_buf);
    let mut seen: Seen = match fs::read(&seen_path) {
        Ok(bytes) => {
            serde_json::from_slice(&bytes).map_err(|error| format!("{}: {error}", seen_path.display()))?
        }
        Err(error) if error.kind() == std::io::ErrorKind::NotFound => Seen::default(),
        Err(error) => return Err(format!("{}: {error}", seen_path.display())),
    };
    let known_layouts = known_layouts();
    let mut reports = Vec::new();
    let mut keys: BTreeMap<String, Key> = BTreeMap::new();
    let mut zip_names = Vec::new();
    for (index, path) in zips.iter().enumerate() {
        let name = path.file_name().map_or_else(
            || path.display().to_string(),
            |name| name.to_string_lossy().into_owned(),
        );
        let sha256 = file_hash(path).unwrap_or_default();
        zip_names.push((name.clone(), sha256.clone()));
        let mut report = ZipReport {
            name,
            sha256,
            refused: None,
            versions: Vec::new(),
            counts: Counts::default(),
            new_keys: Vec::new(),
            refused_entries: Vec::new(),
            nested: Vec::new(),
        };
        match Archive::open(path) {
            Err(reason) => report.refused = Some(reason),
            Ok(mut zip) => read_zip(index, &mut zip, &mut report, &known_layouts, &mut keys),
        }
        reports.push(report);
    }
    // The ZIPs each key came from, its known and seen state, and the new ones in order.
    let mut new = Vec::new();
    for (id, key) in &keys {
        let zips_of: BTreeSet<usize> = key.files.iter().map(|file| file.zip).collect();
        let state = if key.known {
            "known"
        } else if seen.keys.contains_key(id) {
            "seen"
        } else {
            new.push(id.clone());
            "new"
        };
        for zip in zips_of {
            let counts = &mut reports[zip].counts;
            counts.keys += 1;
            match state {
                "known" => counts.known += 1,
                "seen" => counts.seen += 1,
                _ => {
                    counts.new += 1;
                    reports[zip].new_keys.push(id.clone());
                }
            }
        }
    }
    let versions_of = |key: &Key| -> Vec<String> {
        let mut versions: Vec<String> = key
            .files
            .iter()
            .filter_map(|file| zip_version(&reports[file.zip], &file.source))
            .collect::<BTreeSet<_>>()
            .into_iter()
            .collect();
        if versions.is_empty() {
            versions.push("unknown".into());
        }
        versions
    };
    let mut titles = Vec::new();
    for id in &new {
        let key = &keys[id];
        let title = format!("support: {} {} {id}", versions_of(key).join("/"), key.kind);
        let draft = draft(&title, key, &reports, &zip_names);
        fs::write(out.join("issues").join(format!("{id}.md")), draft).map_err(written)?;
        titles.push((id.clone(), title));
    }
    let mut lines = Vec::new();
    if let Some(tracker) = tracker {
        let existing: BTreeSet<String> = tracker.titles()?.into_iter().collect();
        let label = tracker.support_label()?;
        for (id, title) in &titles {
            if existing.contains(title) {
                lines.push(format!("open: {title}: already in the tracker"));
                continue;
            }
            let body = fs::read_to_string(out.join("issues").join(format!("{id}.md"))).map_err(written)?;
            tracker.open(title, &body, label)?;
            lines.push(format!("open: {title}: opened"));
        }
    }
    for (id, title) in &titles {
        seen.keys.insert(id.clone(), title.clone());
    }
    seen.format = 1;
    let triage_json = serde_json::json!({
        "format": 1,
        "converter": env!("CARGO_PKG_VERSION"),
        "zips": reports,
        "new": titles.iter().map(|(key, title)| serde_json::json!({"key": key, "title": title})).collect::<Vec<_>>(),
    });
    fs::write(out.join("triage.json"), pretty(&triage_json)).map_err(written)?;
    fs::write(
        out.join("seen.json"),
        pretty(&serde_json::to_value(&seen).expect("the seen list serialises")),
    )
    .map_err(written)?;
    for report in &reports {
        lines.push(match &report.refused {
            Some(reason) => format!("{}: refused whole: {reason}", report.name),
            None => format!(
                "{}: {} flagged in {} key(s): {} known, {} seen, {} new; {} entry(ies) refused",
                report.name,
                report.counts.flagged,
                report.counts.keys,
                report.counts.known,
                report.counts.seen,
                report.counts.new,
                report.refused_entries.len()
            ),
        });
    }
    lines.push(format!(
        "drafts: {} in {}",
        titles.len(),
        out.join("issues").display()
    ));
    Ok(lines)
}

fn pretty(value: &Value) -> String {
    let mut text = serde_json::to_string_pretty(value).expect("JSON serialises");
    text.push('\n');
    text
}

/// One ZIP's versions, refusals and flagged files.
fn read_zip(
    index: usize,
    zip: &mut Archive,
    report: &mut ZipReport,
    known_layouts: &BTreeMap<String, BTreeSet<Vec<u32>>>,
    keys: &mut BTreeMap<String, Key>,
) {
    report.counts.entries = zip.entries.len();
    for entry in &zip.entries {
        if let Some(reason) = entry.refusal() {
            report.refused_entries.push(Refused {
                entry: entry.name.clone(),
                reason,
            });
        } else if entry.is_archive() {
            report.nested.push(entry.name.clone());
        }
    }
    let json_of = |zip: &mut Archive, name: &str| -> Option<Value> {
        let entry = zip.entry(name)?.clone();
        serde_json::from_slice(&zip.read(&entry).ok()?).ok()
    };
    if let Some(versions) = json_of(zip, "versions.json") {
        report.versions = versions["sources"].as_array().cloned().unwrap_or_default();
    }
    let Some(inventory) = json_of(zip, "inventory.json") else {
        report.refused = Some("no readable inventory.json".into());
        return;
    };
    for file in inventory["files"].as_array().into_iter().flatten() {
        let status = file["status"].as_str().unwrap_or_default();
        if !FLAGGED.contains(&status) {
            continue;
        }
        report.counts.flagged += 1;
        let text = |field: &str| file[field].as_str().unwrap_or_default().to_owned();
        let (source, path) = (text("source"), text("path"));
        let copy = zip
            .entry(&format!("files/{source}/{path}"))
            .filter(|entry| entry.refusal().is_none() && !entry.is_archive())
            .cloned()
            .and_then(|entry| zip.read(&entry).ok());
        let kind = Some(text("format"))
            .filter(|kind| !kind.is_empty())
            .or_else(|| {
                path.rsplit_once('.')
                    .map(|(_, extension)| extension.to_ascii_lowercase())
            })
            .unwrap_or_else(|| "file".into());
        let (signature, layout) = signature(&kind, copy.as_deref(), file["variant"].as_str());
        let known = layout.is_some_and(|layout| {
            known_layouts
                .get(&table_stem(&path))
                .is_some_and(|layouts| layouts.contains(&layout))
        });
        let why = text("why");
        let key = Key {
            reason: normalised(&why),
            kind,
            signature,
            known,
            files: Vec::new(),
        };
        let id = key.id();
        keys.entry(id).or_insert(key).files.push(Flagged {
            zip: index,
            source,
            path,
            size: file["size"].as_u64().unwrap_or_default(),
            sha256: text("sha256"),
            status: status.into(),
            why,
            header: copy.map(|bytes| bytes[..bytes.len().min(HEADER_BYTES)].to_vec()),
        });
    }
}

/// The detected version of `source` in a ZIP's `versions.json`.
fn zip_version(report: &ZipReport, source: &str) -> Option<String> {
    report
        .versions
        .iter()
        .find(|version| version["id"] == source)
        .and_then(|version| version["version"].as_str())
        .map(str::to_owned)
}

/// A file's format signature: a table's container and column layout (with the layout's codes), another file's first
/// 16 bytes in hex.
fn signature(kind: &str, bytes: Option<&[u8]>, variant: Option<&str>) -> (String, Option<Vec<u32>>) {
    let Some(bytes) = bytes else {
        return (format!("{}: not in the ZIP", variant.unwrap_or(kind)), None);
    };
    if kind == "tbl" {
        let container = Container::of(bytes);
        return match ko_formats::tbl::columns(bytes) {
            Ok(columns) => {
                let codes: Vec<u32> = columns.iter().map(|column| code(*column)).collect();
                (
                    format!("table container {}: {}", container.as_str(), layout(&columns)),
                    Some(codes),
                )
            }
            Err(_) => (
                format!("table container {}: columns not read", container.as_str()),
                None,
            ),
        };
    }
    (hex(&bytes[..bytes.len().min(SIGNATURE_BYTES)]), None)
}

/// The column layout in short form: `u32 2×s 17×i32`.
fn layout(columns: &[Column]) -> String {
    let mut parts: Vec<(usize, &str)> = Vec::new();
    for column in columns {
        let name = column_name(*column);
        match parts.last_mut() {
            Some((count, last)) if *last == name => *count += 1,
            _ => parts.push((1, name)),
        }
    }
    parts
        .iter()
        .map(|(count, name)| {
            if *count == 1 {
                (*name).to_owned()
            } else {
                format!("{count}×{name}")
            }
        })
        .collect::<Vec<_>>()
        .join(" ")
}

fn column_name(column: Column) -> &'static str {
    match column {
        Column::I8 => "i8",
        Column::U8 => "u8",
        Column::I16 => "i16",
        Column::U16 => "u16",
        Column::I32 => "i32",
        Column::U32 => "u32",
        Column::String => "s",
        Column::F32 => "f32",
        Column::F64 => "f64",
        Column::I64 => "i64",
    }
}

/// 51g §1.1's code of a column type.
fn code(column: Column) -> u32 {
    match column {
        Column::I8 => 1,
        Column::U8 => 2,
        Column::I16 => 3,
        Column::U16 => 4,
        Column::I32 => 5,
        Column::U32 => 6,
        Column::String => 7,
        Column::F32 => 8,
        Column::F64 => 9,
        Column::I64 => 10,
    }
}

/// The reader's reason with its numbers made one shape (`#`), so files that fail alike share a key.
fn normalised(why: &str) -> String {
    let mut out = String::with_capacity(why.len());
    let mut in_number = false;
    for character in why.chars() {
        if character.is_ascii_digit() {
            if !in_number {
                out.push('#');
            }
            in_number = true;
        } else {
            in_number = false;
            out.push(character);
        }
    }
    out
}

/// A table's path without its tail (`data/item_org_st.tbl` → `data/item_org`), so a layout is known whatever tail
/// the client reads.
fn table_stem(path: &str) -> String {
    let path = path.to_ascii_lowercase();
    let stem = path.strip_suffix(".tbl").unwrap_or(&path);
    match stem.rsplit_once('_') {
        Some((head, tail)) if tail.len() == 2 && tail.bytes().all(|byte| byte.is_ascii_alphabetic()) => {
            head.to_owned()
        }
        _ => stem.to_owned(),
    }
}

/// The table layouts the converter's fingerprints hold, by table stem.
fn known_layouts() -> BTreeMap<String, BTreeSet<Vec<u32>>> {
    let mut layouts: BTreeMap<String, BTreeSet<Vec<u32>>> = BTreeMap::new();
    for fingerprint in crate::studio::detect::fingerprints() {
        for (file, layout) in &fingerprint.tables {
            layouts
                .entry(table_stem(file))
                .or_default()
                .insert(layout.clone());
        }
    }
    layouts
}

/// A new key's issue draft: no more than [`HEADER_BYTES`] of any file.
fn draft(title: &str, key: &Key, reports: &[ZipReport], zips: &[(String, String)]) -> String {
    let mut text = format!("# {title}\n\n");
    let _ = writeln!(text, "- **Kind:** `{}`", key.kind);
    let _ = writeln!(text, "- **Signature:** `{}`", key.signature);
    let _ = writeln!(text, "- **Reason:** {}", key.reason);
    let builds: BTreeSet<String> = key
        .files
        .iter()
        .filter_map(|file| {
            reports[file.zip]
                .versions
                .iter()
                .find(|version| version["id"] == file.source.as_str())
                .and_then(|version| version["client_says"].as_str())
                .map(str::to_owned)
        })
        .collect();
    let _ = writeln!(
        text,
        "- **Claimed builds:** {}",
        if builds.is_empty() {
            "none given".to_owned()
        } else {
            builds.into_iter().collect::<Vec<_>>().join(", ")
        }
    );
    let from: BTreeSet<usize> = key.files.iter().map(|file| file.zip).collect();
    text.push_str("- **From:**\n");
    for zip in from {
        let (name, hash) = &zips[zip];
        let _ = writeln!(text, "  - `{name}` (SHA-256 `{hash}`)");
    }
    let _ = writeln!(text, "\n## Files ({})\n", key.files.len());
    for file in &key.files {
        let _ = writeln!(
            text,
            "- `{}:{}`, {} bytes, SHA-256 `{}`, {}",
            file.source, file.path, file.size, file.sha256, file.status
        );
        let _ = writeln!(text, "  - The reader: {}", file.why);
        match &file.header {
            Some(header) => {
                let _ = writeln!(text, "  - The first {} bytes: `{}`", header.len(), hex(header));
            }
            None => text.push_str("  - Not in the ZIP.\n"),
        }
    }
    text
}

fn hex(bytes: &[u8]) -> String {
    bytes.iter().map(|byte| format!("{byte:02x}")).collect()
}

fn file_hash(path: &Path) -> std::io::Result<String> {
    use std::io::Read;
    let mut file = fs::File::open(path)?;
    let mut hasher = Sha256::new();
    let mut buffer = vec![0; 1 << 16];
    loop {
        let read = file.read(&mut buffer)?;
        if read == 0 {
            return Ok(hex(&hasher.finalize()));
        }
        hasher.update(&buffer[..read]);
    }
}

/// `triage fixture`: the synthetic file of `entry`, written into `out`. Returns the line to print.
fn fixture(zip_path: &Path, entry: &str, out: &Path) -> Result<String, String> {
    let mut zip =
        Archive::open(zip_path).map_err(|reason| format!("{}: refused: {reason}", zip_path.display()))?;
    let name = if zip.entry(entry).is_some() {
        entry.to_owned()
    } else {
        format!("files/{entry}")
    };
    let found = zip
        .entry(&name)
        .cloned()
        .ok_or_else(|| format!("{}: no entry {entry}", zip_path.display()))?;
    if let Some(reason) = super::support_zip::private_by_name(&found.name) {
        return Err(format!("{}: {reason}: no fixture is made of it", found.name));
    }
    let bytes = zip
        .read(&found)
        .map_err(|reason| format!("{}: refused: {reason}", found.name))?;
    let file_name = found.name.rsplit('/').next().unwrap_or(&found.name).to_owned();
    let (synthetic, kept) = if file_name.to_ascii_lowercase().ends_with(".tbl") {
        table_fixture(&bytes).map_err(|reason| format!("{}: {reason}", found.name))?
    } else {
        let kept = bytes.len().min(SIGNATURE_BYTES);
        let mut synthetic = bytes[..kept].to_vec();
        synthetic.extend((kept..bytes.len()).map(|at| (at as u8).wrapping_mul(31).wrapping_add(7)));
        (synthetic, format!("its first {kept} bytes"))
    };
    fs::create_dir_all(out).map_err(|error| format!("{}: {error}", out.display()))?;
    let path = out.join(&file_name);
    fs::write(&path, &synthetic).map_err(|error| format!("{}: {error}", path.display()))?;
    Ok(format!(
        "fixture: {} ({} bytes; kept {kept}, the rest generated)",
        path.display(),
        synthetic.len()
    ))
}

/// A table of `bytes`' container and columns with [`FIXTURE_ROWS`] generated rows.
fn table_fixture(bytes: &[u8]) -> Result<(Vec<u8>, String), String> {
    let container = Container::of(bytes);
    let columns =
        ko_formats::tbl::columns(bytes).map_err(|error| format!("its columns do not read: {error}"))?;
    let mut fields = Vec::new();
    fields.extend((columns.len() as i32).to_le_bytes());
    for column in &columns {
        fields.extend(code(*column).to_le_bytes());
    }
    fields.extend((FIXTURE_ROWS as i32).to_le_bytes());
    for row in 0..FIXTURE_ROWS {
        for (index, column) in columns.iter().enumerate() {
            let small = (row * 7 + index as u32) % 100;
            match column {
                Column::I8 | Column::U8 => fields.push(small as u8),
                Column::I16 | Column::U16 => fields.extend((small as u16).to_le_bytes()),
                Column::I32 => fields.extend((small as i32).to_le_bytes()),
                Column::U32 => fields.extend(if index == 0 { row + 1 } else { small }.to_le_bytes()),
                Column::String => {
                    let text = format!("r{row}c{index}");
                    fields.extend((text.len() as i32).to_le_bytes());
                    fields.extend(text.as_bytes());
                }
                Column::F32 => fields.extend((row as f32 + 0.5).to_le_bytes()),
                Column::F64 => fields.extend((f64::from(row) + 0.5).to_le_bytes()),
                Column::I64 => fields.extend(i64::from(small).to_le_bytes()),
            }
        }
    }
    let kept = format!(
        "the table container {} and its {} columns",
        container.as_str(),
        columns.len()
    );
    let synthetic = match container {
        Container::Stock => ko_formats::tbl::obfuscate(fields),
        Container::LaterStream => ko_formats::later::later_stream_encode(&fields),
        Container::Later => {
            // The later container's plain form starts with a header that is not interpreted (51g §1.5): kept.
            let plain = ko_formats::later::unwrap_table(bytes).map_err(str::to_owned)?;
            let mut framed = plain[..ko_formats::later::TABLE_HEADER.min(plain.len())].to_vec();
            framed.extend(fields);
            ko_formats::later::wrap_table(&framed)
        }
        Container::NotDecoded => {
            return Err("its table container is not decoded: no fixture keeps its layout".into());
        }
    };
    Ok((synthetic, kept))
}
