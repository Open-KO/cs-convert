//! CONV-083: the support ZIP, made from an `import` output folder: its reports, the backup's schema, and the unknown,
//! damaged and failed files, up to a cap. Database files, files shaped like settings, logs or credentials, and a
//! server source's files outside its game-data folders are never put in: they are listed with their size and hash.
//! Every source folder is written as its source id. The entries carry no clock time, so one folder gives one ZIP.

use std::{
    collections::BTreeMap,
    fs,
    io::{self, BufRead, IsTerminal, Read, Write},
    path::{Path, PathBuf},
};

use serde::Serialize;
use serde_json::{Value, json};
use sha2::{Digest, Sha256};

use super::report_html::{self, SUPPORT_ADDRESS, SupportZip};

/// The support ZIP's name for a date, `YYYY-MM-DD`.
pub(crate) fn file_name(date: &str) -> String {
    format!("crescentsiege-support-{date}.zip")
}

/// Today's date in UTC, `YYYY-MM-DD`.
pub(crate) fn today() -> String {
    let date = cs_pack::time::OffsetDateTime::now_utc().date();
    format!(
        "{:04}-{:02}-{:02}",
        date.year(),
        u8::from(date.month()),
        date.day()
    )
}

/// The most entries `report.html` lists to trim from a ZIP over the mail limit.
const LARGEST_LISTED: usize = 10;

/// Database files: never put in, whatever their status.
const DATABASE: [&str; 5] = ["bak", "mdf", "ldf", "ndf", "trn"];

/// Files shaped like settings, logs, credentials or data exports: they can hold passwords, addresses or rows.
const PRIVATE_SHAPED: [&str; 27] = [
    "ini",
    "log",
    "txt",
    "cfg",
    "conf",
    "config",
    "cnf",
    "env",
    "xml",
    "json",
    "yaml",
    "yml",
    "toml",
    "properties",
    "reg",
    "rdp",
    "udl",
    "dsn",
    "key",
    "pem",
    "pfx",
    "p12",
    "crt",
    "cer",
    "csv",
    "tsv",
    "sql",
];

/// Words that mark a file name as a credentials or account file.
const PRIVATE_WORDS: [&str; 8] = [
    "password",
    "passwd",
    "credential",
    "secret",
    "token",
    "account",
    "login",
    "user",
];

/// A server source's game-data folders below its top folder.
const SERVER_FOLDERS: [&str; 2] = ["maps", "quests"];

enum Body {
    Bytes(Vec<u8>),
    File(PathBuf),
}

struct Entry {
    name: String,
    body: Body,
}

/// A file listed and left out, with why.
#[derive(Serialize)]
struct LeftOut {
    path: String,
    size: u64,
    sha256: String,
    why: &'static str,
}

/// What the ZIP will hold.
pub(crate) struct Plan {
    entries: Vec<Entry>,
    left_out: usize,
    /// The bytes of the files under `files/`.
    files_size: u64,
}

impl Plan {
    /// The contents, one line each, as `import` and `support-zip` list them before asking.
    pub(crate) fn listing(&self) -> Vec<String> {
        let files = self
            .entries
            .iter()
            .filter(|entry| entry.name.starts_with("files/"))
            .count();
        let mut lines: Vec<String> = self
            .entries
            .iter()
            .filter(|entry| !entry.name.starts_with("files/"))
            .map(|entry| entry.name.clone())
            .collect();
        lines.push(format!(
            "files/: {files} unknown, damaged or failed file(s), {} byte(s)",
            self.files_size
        ));
        lines.push(format!(
            "files-over-cap.json: {} file(s) listed with size and hash only",
            self.left_out
        ));
        lines
    }
}

/// One source of the inventory, with the folder its file paths are relative to.
struct Source {
    id: String,
    server: bool,
    given: String,
    folder: PathBuf,
}

fn read_json(path: &Path) -> Result<Value, String> {
    let bytes = fs::read(path).map_err(|error| format!("{}: {error}", path.display()))?;
    serde_json::from_slice(&bytes).map_err(|error| format!("{}: {error}", path.display()))
}

fn pretty(value: &Value) -> Vec<u8> {
    let mut bytes = serde_json::to_vec_pretty(value).expect("JSON serialises");
    bytes.push(b'\n');
    bytes
}

fn sha256_of(path: &Path) -> io::Result<String> {
    let mut file = fs::File::open(path)?;
    let mut hasher = Sha256::new();
    let mut buffer = vec![0; 1 << 16];
    loop {
        let read = file.read(&mut buffer)?;
        if read == 0 {
            break;
        }
        hasher.update(&buffer[..read]);
    }
    Ok(hasher
        .finalize()
        .iter()
        .map(|byte| format!("{byte:02x}"))
        .collect())
}

/// Why a file is never put in by its name alone, if it is not: a database file, or one shaped like settings, a log,
/// credentials or a data export. CONV-084's fixtures refuse the same files.
pub(super) fn private_by_name(path: &str) -> Option<&'static str> {
    let name = path.rsplit('/').next().unwrap_or(path).to_ascii_lowercase();
    let extension = name
        .rsplit_once('.')
        .map(|(_, extension)| extension)
        .unwrap_or_default();
    if DATABASE.contains(&extension) {
        return Some("a database file");
    }
    if PRIVATE_SHAPED.contains(&extension) || PRIVATE_WORDS.iter().any(|word| name.contains(word)) {
        return Some("shaped like settings, a log, credentials or a data export");
    }
    None
}

/// Why a file is never put in, if it is not.
fn never_included(source: &Source, path: &str) -> Option<&'static str> {
    if let Some(reason) = private_by_name(path) {
        return Some(reason);
    }
    if source.server
        && let Some((folder, _)) = path.split_once('/')
        && !SERVER_FOLDERS.contains(&folder.to_ascii_lowercase().as_str())
    {
        return Some("outside the server source's top folder, maps/ and quests/");
    }
    None
}

/// The file `path` names in `folder`. The scan keeps paths in lower case (CONV-052), so each component that is not
/// there as written is matched to the folder's entry of the same name in any case, an exact match first.
fn on_disk(folder: &Path, path: &str) -> PathBuf {
    let mut full = folder.to_path_buf();
    for component in path.split('/') {
        let exact = full.join(component);
        if exact.exists() {
            full = exact;
            continue;
        }
        let found = fs::read_dir(&full).ok().and_then(|entries| {
            let mut names: Vec<_> = entries
                .filter_map(|entry| entry.ok().map(|entry| entry.file_name()))
                .filter(|name| name.to_string_lossy().eq_ignore_ascii_case(component))
                .collect();
            names.sort();
            names.into_iter().next()
        });
        full = match found {
            Some(name) => full.join(name),
            None => exact,
        };
    }
    full
}

/// Replaces every source folder (as given and in full) with its source id, and the output folder with `<out>`.
fn scrubber(sources: &[Source], out: &Path) -> impl Fn(&str) -> String {
    let mut pairs: Vec<(String, String)> = Vec::new();
    for source in sources {
        let given = PathBuf::from(&source.given);
        let mut paths = vec![source.folder.clone()];
        paths.extend(fs::canonicalize(&given).ok());
        if given.is_absolute() {
            paths.push(given);
        }
        for path in paths {
            let text = path.to_string_lossy().into_owned();
            pairs.push((report_html::escape(&text), source.id.clone()));
            pairs.push((text, source.id.clone()));
        }
        // The report's own cell of the folder as given.
        pairs.push((
            format!("<td><code>{}</code></td>", report_html::escape(&source.given)),
            format!("<td><code>{}</code></td>", source.id),
        ));
    }
    let out = out.to_string_lossy().into_owned();
    pairs.push((report_html::escape(&out), "<out>".into()));
    pairs.push((out, "<out>".into()));
    pairs.retain(|(from, _)| from.len() > 1);
    pairs.sort_by(|a, b| b.0.len().cmp(&a.0.len()).then_with(|| a.0.cmp(&b.0)));
    pairs.dedup_by(|a, b| a.0 == b.0);
    move |text: &str| {
        let mut text = text.to_owned();
        for (from, to) in &pairs {
            text = text.replace(from.as_str(), to);
        }
        text
    }
}

const README: &str = "Crescent Siege support ZIP
==========================

Send this file to {address}, with a line on what you were doing. It was made by `cs-convert` from the folder an
`import` wrote; nothing was sent anywhere.

What is in it
-------------
- inventory.json: every file of every source and every table of a database backup, with what became of it.
- report.html: the report `import` wrote.
- versions.json: the converter's version and each source's detected version.
- import.log: the steps of the run.
- schema/: for each database backup, its tables' names, columns, types and row counts. No row of any table.
- files/<source id>/: the files the converter did not know, could not read or could not convert, up to {cap} MB.
- files-over-cap.json: every such file left out, with its size and SHA-256 hash, and why.

Each source folder is written as its source id (client-1, server-1 and so on) in every path.

What is never in it
-------------------
- Any database file (.bak, .mdf, .ldf and the like), whatever its status.
- Any file named or shaped like settings, a log, credentials or a data export (.ini, .log, .txt, .cfg, .csv and the
  like): they can hold passwords and addresses.
- From a server source, any file outside its top folder, maps/ and quests/.
- Any row of any table: accounts, characters, clans, mail and logs are never read.
These are listed in files-over-cap.json with their size and hash only.
";

/// Plans the ZIP of the `import` output folder `out`, with at most `cap` bytes of files.
pub(crate) fn plan(out: &Path, cap: u64) -> Result<Plan, String> {
    let mut inventory = read_json(&out.join("inventory.json"))?;
    let sources: Vec<Source> = inventory["sources"]
        .as_array()
        .into_iter()
        .flatten()
        .map(|source| {
            let given = source["path"].as_str().unwrap_or_default().to_owned();
            let full = fs::canonicalize(&given).unwrap_or_else(|_| PathBuf::from(&given));
            Source {
                id: source["id"].as_str().unwrap_or_default().to_owned(),
                server: source["role"] == "server",
                folder: ko_formats::server_export::source_folder(&full),
                given,
            }
        })
        .collect();
    let scrub = scrubber(&sources, out);
    let by_id: BTreeMap<&str, &Source> = sources
        .iter()
        .map(|source| (source.id.as_str(), source))
        .collect();

    let mut entries = vec![Entry {
        name: "README.txt".into(),
        body: Body::Bytes(
            README
                .replace("{address}", SUPPORT_ADDRESS)
                .replace("{cap}", &(cap / (1024 * 1024)).to_string())
                .into_bytes(),
        ),
    }];
    let versions = json!({
        "format": 1,
        "converter": env!("CARGO_PKG_VERSION"),
        "sources": inventory["sources"].as_array().into_iter().flatten().map(|source| {
            let mut source = source.clone();
            if let Some(map) = source.as_object_mut() {
                map.remove("path");
            }
            source
        }).collect::<Vec<_>>(),
    });
    let mut schemas: BTreeMap<String, Vec<Value>> = BTreeMap::new();
    for table in inventory["tables"].as_array().into_iter().flatten() {
        let name = format!(
            "schema/{}/{}.json",
            table["source"].as_str().unwrap_or_default(),
            table["file"].as_str().unwrap_or_default()
        );
        let mut table = table.clone();
        if let Some(map) = table.as_object_mut() {
            map.remove("source");
            map.remove("file");
        }
        schemas.entry(name).or_default().push(table);
    }
    if let Some(list) = inventory["sources"].as_array_mut() {
        for source in list {
            source["path"] = source["id"].clone();
        }
    }
    entries.push(Entry {
        name: "inventory.json".into(),
        body: Body::Bytes(scrub(&String::from_utf8_lossy(&pretty(&inventory))).into_bytes()),
    });
    for name in ["report.html", super::import::LOG] {
        if let Ok(mut text) = fs::read_to_string(out.join(name)) {
            if name == "report.html" {
                // As `import` wrote it, before naming this ZIP, so a second ZIP of the folder is the same.
                text = report_html::with_support(&text, None);
            } else {
                // The run's steps, without the lines on this ZIP, for the same reason.
                text = text
                    .lines()
                    .filter(|line| !line.starts_with("support:"))
                    .flat_map(|line| [line, "\n"])
                    .collect();
            }
            entries.push(Entry {
                name: name.into(),
                body: Body::Bytes(scrub(&text).into_bytes()),
            });
        }
    }
    entries.push(Entry {
        name: "versions.json".into(),
        body: Body::Bytes(pretty(&versions)),
    });
    for (name, tables) in schemas {
        entries.push(Entry {
            name,
            body: Body::Bytes(pretty(&json!({ "tables": tables }))),
        });
    }

    let mut left_out = Vec::new();
    let mut files = Vec::new();
    let mut files_size = 0u64;
    for file in inventory["files"].as_array().into_iter().flatten() {
        if !matches!(file["status"].as_str(), Some("unknown" | "damaged" | "failed")) {
            continue;
        }
        let (Some(id), Some(path)) = (file["source"].as_str(), file["path"].as_str()) else {
            continue;
        };
        let Some(source) = by_id.get(id) else {
            continue;
        };
        let full = on_disk(&source.folder, path);
        let shown = format!("{id}/{path}");
        let size = fs::metadata(&full).map_or(0, |metadata| metadata.len());
        let why = never_included(source, path).or_else(|| match fs::metadata(&full) {
            Ok(metadata) if !metadata.is_file() => Some("not a regular file"),
            Err(_) => Some("gone since the import"),
            Ok(_) if files_size + size > cap => Some("over the cap"),
            Ok(_) => None,
        });
        match why {
            Some(why) => left_out.push(LeftOut {
                sha256: file["sha256"]
                    .as_str()
                    .map(str::to_owned)
                    .or_else(|| sha256_of(&full).ok())
                    .unwrap_or_default(),
                path: shown,
                size,
                why,
            }),
            None => {
                files_size += size;
                files.push(Entry {
                    name: format!("files/{shown}"),
                    body: Body::File(full),
                });
            }
        }
    }
    let count = left_out.len();
    entries.push(Entry {
        name: "files-over-cap.json".into(),
        body: Body::Bytes(pretty(&serde_json::to_value(&left_out).expect("JSON serialises"))),
    });
    files.sort_by(|a, b| a.name.cmp(&b.name));
    entries.extend(files);
    Ok(Plan {
        entries,
        left_out: count,
        files_size,
    })
}

/// Writes the planned ZIP to `path`: deflated entries (stored when deflating does not help), UTF-8 names and the
/// earliest ZIP time, so one plan gives the same bytes. Returns what `report.html` names.
pub(crate) fn write(plan: &Plan, path: &Path) -> Result<SupportZip, String> {
    let failed = |error: io::Error| format!("{}: {error}", path.display());
    let mut zip = Vec::new();
    let mut central = Vec::new();
    let mut sizes = Vec::new();
    for entry in &plan.entries {
        let data = match &entry.body {
            Body::Bytes(bytes) => bytes.clone(),
            Body::File(file) => fs::read(file).map_err(|error| format!("{}: {error}", file.display()))?,
        };
        let crc = crc32fast::hash(&data);
        let mut encoder = flate2::write::DeflateEncoder::new(Vec::new(), flate2::Compression::default());
        encoder.write_all(&data).map_err(failed)?;
        let deflated = encoder.finish().map_err(failed)?;
        let (method, stored) = if deflated.len() < data.len() {
            (8u16, deflated)
        } else {
            (0u16, data.clone())
        };
        let too_large = || {
            format!(
                "{}: {} is too large for a ZIP without ZIP64",
                path.display(),
                entry.name
            )
        };
        let offset = u32::try_from(zip.len()).map_err(|_| too_large())?;
        let packed = u32::try_from(stored.len()).map_err(|_| too_large())?;
        let size = u32::try_from(data.len()).map_err(|_| too_large())?;
        let name = entry.name.as_bytes();
        let name_len = u16::try_from(name.len()).map_err(|_| too_large())?;
        // Version 2.0, UTF-8 names, the method, 1980-01-01 00:00, the CRC and the sizes.
        let fields = |out: &mut Vec<u8>| {
            out.extend_from_slice(&20u16.to_le_bytes());
            out.extend_from_slice(&0x0800u16.to_le_bytes());
            out.extend_from_slice(&method.to_le_bytes());
            out.extend_from_slice(&0u16.to_le_bytes());
            out.extend_from_slice(&0x0021u16.to_le_bytes());
            out.extend_from_slice(&crc.to_le_bytes());
            out.extend_from_slice(&packed.to_le_bytes());
            out.extend_from_slice(&size.to_le_bytes());
            out.extend_from_slice(&name_len.to_le_bytes());
            out.extend_from_slice(&0u16.to_le_bytes());
        };
        zip.extend_from_slice(&0x0403_4b50u32.to_le_bytes());
        fields(&mut zip);
        zip.extend_from_slice(name);
        zip.extend_from_slice(&stored);
        central.extend_from_slice(&0x0201_4b50u32.to_le_bytes());
        central.extend_from_slice(&20u16.to_le_bytes());
        fields(&mut central);
        // No comment, disk 0, no internal attributes; then no external attributes.
        central.extend_from_slice(&[0; 6]);
        central.extend_from_slice(&0u32.to_le_bytes());
        central.extend_from_slice(&offset.to_le_bytes());
        central.extend_from_slice(name);
        sizes.push((entry.name.clone(), u64::from(packed)));
    }
    let count =
        u16::try_from(plan.entries.len()).map_err(|_| format!("{}: too many entries", path.display()))?;
    let start = u32::try_from(zip.len()).map_err(|_| format!("{}: too large", path.display()))?;
    let central_len = u32::try_from(central.len()).map_err(|_| format!("{}: too large", path.display()))?;
    zip.extend_from_slice(&central);
    zip.extend_from_slice(&0x0605_4b50u32.to_le_bytes());
    zip.extend_from_slice(&[0; 4]);
    zip.extend_from_slice(&count.to_le_bytes());
    zip.extend_from_slice(&count.to_le_bytes());
    zip.extend_from_slice(&central_len.to_le_bytes());
    zip.extend_from_slice(&start.to_le_bytes());
    zip.extend_from_slice(&0u16.to_le_bytes());
    fs::write(path, &zip).map_err(failed)?;
    sizes.sort_by(|a, b| b.1.cmp(&a.1).then_with(|| a.0.cmp(&b.0)));
    sizes.truncate(LARGEST_LISTED);
    Ok(SupportZip {
        path: path
            .file_name()
            .map_or_else(String::new, |name| name.to_string_lossy().into_owned()),
        size: zip.len() as u64,
        largest: sizes,
    })
}

/// Whether the person running it said yes, on a terminal, after the listing.
fn asked(listing: &[String]) -> bool {
    asked_on(
        io::stdin().is_terminal(),
        &mut io::stdin().lock(),
        &mut io::stderr(),
        listing,
    )
}

/// [`asked`] with its terminal given: on a `terminal`, the listing and the question go to `prompt` and the answer is
/// read from `answers`; off one, nothing is asked and the answer is no.
fn asked_on(terminal: bool, answers: &mut impl BufRead, prompt: &mut impl Write, listing: &[String]) -> bool {
    if !terminal {
        return false;
    }
    let _ = writeln!(prompt, "The support ZIP would hold:");
    for line in listing {
        let _ = writeln!(prompt, "  {line}");
    }
    let _ = write!(prompt, "Make it, to send to {SUPPORT_ADDRESS}? [y/N] ");
    let _ = prompt.flush();
    let mut answer = String::new();
    answers.read_line(&mut answer).is_ok() && matches!(answer.trim(), "y" | "Y" | "yes" | "Yes")
}

/// Makes the ZIP of `out` when `yes`, or when asked and answered yes; then names it in `out/report.html`. Returns the
/// log lines and, when made, the ZIP.
pub(crate) fn make(out: &Path, cap_mb: u64, yes: bool) -> Result<(Vec<String>, Option<SupportZip>), String> {
    let plan = plan(out, cap_mb.saturating_mul(1024 * 1024))?;
    let listing = plan.listing();
    let mut log: Vec<String> = listing
        .iter()
        .map(|line| format!("support: would hold {line}"))
        .collect();
    if !(yes || asked(&listing)) {
        log.push("support: no support ZIP made (`cs-convert support-zip <out> --yes` makes it)".into());
        return Ok((log, None));
    }
    let zip = write(&plan, &out.join(file_name(&today())))?;
    log.push(format!("support: {} ({} bytes)", zip.path, zip.size));
    let report = out.join("report.html");
    if let Ok(html) = fs::read_to_string(&report) {
        let _ = fs::write(&report, report_html::with_support(&html, Some(&zip)));
    }
    Ok((log, Some(zip)))
}

#[derive(clap::Args)]
pub(crate) struct SupportZipArgs {
    /// The folder an `import` wrote.
    out: PathBuf,
    /// Make it without asking.
    #[arg(long)]
    yes: bool,
    /// The most the ZIP's files may take, in MB.
    #[arg(long, value_name = "MB", default_value_t = 50)]
    support_cap: u64,
}

/// `cs-convert support-zip`: makes the support ZIP of an earlier `import`. Exit 0 whether made or not; 1 when it
/// cannot be planned or written.
pub(crate) fn run(args: &SupportZipArgs, stdout: &mut impl Write) -> super::CommandResult {
    let (log, _) = make(&args.out, args.support_cap, args.yes).map_err(|error| (1, error.into()))?;
    for line in log {
        let _ = writeln!(stdout, "{line}");
    }
    Ok(0)
}

#[cfg(test)]
mod tests {
    use super::*;

    const ID_ONE: &str = "client-1";

    fn put(path: &Path, bytes: &[u8]) {
        fs::create_dir_all(path.parent().unwrap()).unwrap();
        fs::write(path, bytes).unwrap();
    }

    /// The SHA-256 of `bytes` in hex.
    fn hash(bytes: &[u8]) -> String {
        Sha256::digest(bytes)
            .iter()
            .map(|byte| format!("{byte:02x}"))
            .collect()
    }

    /// An `import` output folder over a client and a server source, with every case of the plan: flagged files
    /// that go in (one named in another case on disk, one whose hash the inventory lacks), the cap's edge, a
    /// settings file, a database, a server file outside its folders, a folder, a file gone since the import, and a
    /// converted file that is not flagged. A third source, `x`, is a one-letter relative path, which the scrubber
    /// must not replace.
    fn folder(root: &Path) -> (PathBuf, PathBuf, PathBuf) {
        let (client, server, out) = (root.join("client"), root.join("server"), root.join("out"));
        put(&client.join("data/a.dxt"), &[1; 10]);
        put(&client.join("data/b.dxt"), &[2; 20]);
        put(&client.join("data/c.dxt"), &[3; 1]);
        put(&client.join("UI/Mixed.Case.DXT"), &[]);
        put(&client.join("option.ini"), b"[x]\n");
        fs::create_dir_all(client.join("data/folder.dxt")).unwrap();
        put(&client.join("data/fine.dxt"), &[4; 4]);
        put(&server.join("game.bak"), b"not a backup");
        put(&server.join("maps/z.smd"), &[]);
        put(&server.join("logs/run.dat"), b"x");
        let file = |source: &str, path: &str, status: &str, sha: Option<&str>| {
            let mut file = json!({"source": source, "path": path, "status": status});
            if let Some(sha) = sha {
                file["sha256"] = sha.into();
            }
            file
        };
        let inventory = json!({
            "sources": [
                {"id": ID_ONE, "role": "client", "path": client.to_string_lossy()},
                {"id": "server-1", "role": "server", "path": server.to_string_lossy()},
                {"id": "client-3", "role": "client", "path": "x"},
            ],
            "files": [
                file(ID_ONE, "data/a.dxt", "unknown", Some("aa")),
                file(ID_ONE, "data/b.dxt", "damaged", Some("bb")),
                file(ID_ONE, "data/c.dxt", "failed", None),
                file(ID_ONE, "ui/mixed.case.dxt", "unknown", Some("mm")),
                file(ID_ONE, "option.ini", "unknown", Some("ii")),
                file(ID_ONE, "data/folder.dxt", "unknown", Some("ff")),
                file(ID_ONE, "data/gone.dxt", "unknown", Some("gg")),
                file(ID_ONE, "data/fine.dxt", "converted", Some("ok")),
                file("server-1", "game.bak", "unknown", Some("bk")),
                file("server-1", "maps/z.smd", "unknown", Some("zz")),
                file("server-1", "logs/run.dat", "unknown", Some("rr")),
                {"source": "client-9", "path": "data/a.dxt", "status": "unknown"},
            ],
            "tables": [
                {"source": "server-1", "file": "game.bak", "name": "ITEM", "rows": 3},
                {"source": "server-1", "file": "game.bak", "name": "MAGIC", "rows": 1},
            ],
            "note": "a box of mixed text",
        });
        put(&out.join("inventory.json"), &pretty(&inventory));
        let given = client.to_string_lossy().into_owned();
        put(
            &out.join("report.html"),
            format!(
                "<td><code>{given}</code></td> {given}/data and {}\n",
                out.display()
            )
            .as_bytes(),
        );
        put(
            &out.join(super::super::import::LOG),
            b"convert: exit 0\nsupport: earlier line\nexit 1\n",
        );
        (client, server, out)
    }

    fn entry<'a>(plan: &'a Plan, name: &str) -> &'a Entry {
        plan.entries
            .iter()
            .find(|entry| entry.name == name)
            .unwrap_or_else(|| panic!("no {name}"))
    }

    fn text(plan: &Plan, name: &str) -> String {
        match &entry(plan, name).body {
            Body::Bytes(bytes) => String::from_utf8(bytes.clone()).unwrap(),
            Body::File(file) => fs::read_to_string(file).unwrap(),
        }
    }

    /// CONV-083: the plan holds the reports with every source folder written as its id, the log without its lines
    /// on a support ZIP, the backup's schema, and each flagged file up to the cap (the cap itself is not over it).
    /// A database, a settings file, a server file outside its folders, a folder and a file gone are left out with
    /// their reason, sizes and hashes (computed when the inventory has none); a converted file is not listed.
    #[test]
    fn conv_083_the_plan_takes_and_leaves_out_by_its_rules() {
        let temp = tempfile::tempdir().unwrap();
        let (_, _, out) = folder(temp.path());
        let plan = plan(&out, 31).unwrap();
        let names: Vec<&str> = plan.entries.iter().map(|entry| entry.name.as_str()).collect();
        assert_eq!(
            names,
            [
                "README.txt",
                "inventory.json",
                "report.html",
                super::super::import::LOG,
                "versions.json",
                "schema/server-1/game.bak.json",
                "files-over-cap.json",
                "files/client-1/data/a.dxt",
                "files/client-1/data/b.dxt",
                "files/client-1/data/c.dxt",
                "files/client-1/ui/mixed.case.dxt",
                "files/server-1/maps/z.smd",
            ],
        );
        assert_eq!(
            plan.listing(),
            [
                "README.txt",
                "inventory.json",
                "report.html",
                super::super::import::LOG,
                "versions.json",
                "schema/server-1/game.bak.json",
                "files-over-cap.json",
                "files/: 5 unknown, damaged or failed file(s), 31 byte(s)",
                "files-over-cap.json: 5 file(s) listed with size and hash only",
            ]
        );
        // The mixed-case file is the one on disk: the same file, however the system spells its name.
        let on_disk = fs::canonicalize(temp.path().join("client/UI/Mixed.Case.DXT")).unwrap();
        assert!(matches!(
            &entry(&plan, "files/client-1/ui/mixed.case.dxt").body,
            Body::File(path) if fs::canonicalize(path).unwrap() == on_disk
        ));
        let left: Value = serde_json::from_str(&text(&plan, "files-over-cap.json")).unwrap();
        let why = |path: &str| {
            left.as_array()
                .unwrap()
                .iter()
                .find(|entry| entry["path"] == path)
                .map(|entry| entry["why"].as_str().unwrap().to_owned())
        };
        assert_eq!(
            why("client-1/option.ini").as_deref(),
            Some("shaped like settings, a log, credentials or a data export")
        );
        assert_eq!(why("server-1/game.bak").as_deref(), Some("a database file"));
        assert_eq!(
            why("server-1/logs/run.dat").as_deref(),
            Some("outside the server source's top folder, maps/ and quests/")
        );
        assert_eq!(
            why("client-1/data/folder.dxt").as_deref(),
            Some("not a regular file")
        );
        assert_eq!(
            why("client-1/data/gone.dxt").as_deref(),
            Some("gone since the import")
        );
        assert_eq!(why("client-1/data/fine.dxt"), None);
        // The reports: each folder as its id, the output folder as `<out>`, and the one-letter path left alone.
        let inventory = text(&plan, "inventory.json");
        assert!(
            !inventory.contains(&temp.path().to_string_lossy().into_owned()),
            "{inventory}"
        );
        assert!(inventory.contains("a box of mixed text"), "{inventory}");
        let inventory: Value = serde_json::from_str(&inventory).unwrap();
        assert_eq!(inventory["sources"][0]["path"], ID_ONE);
        let report = text(&plan, "report.html");
        assert_eq!(report, "<td><code>client-1</code></td> client-1/data and <out>\n");
        assert_eq!(
            text(&plan, super::super::import::LOG),
            "convert: exit 0\nexit 1\n"
        );
        assert!(text(&plan, "README.txt").contains("up to 0 MB"));
        let versions: Value = serde_json::from_str(&text(&plan, "versions.json")).unwrap();
        assert!(versions["sources"][0].get("path").is_none());
        let schema: Value = serde_json::from_str(&text(&plan, "schema/server-1/game.bak.json")).unwrap();
        assert_eq!(schema["tables"].as_array().unwrap().len(), 2);
        assert!(schema["tables"][0].get("source").is_none());

        // One byte less, and the last flagged file is over the cap; its hash is the file's own.
        let plan = super::plan(&out, 30).unwrap();
        let left: Value = serde_json::from_str(&text(&plan, "files-over-cap.json")).unwrap();
        let over = left
            .as_array()
            .unwrap()
            .iter()
            .find(|entry| entry["path"] == "client-1/data/c.dxt")
            .unwrap();
        assert_eq!(over["why"], "over the cap");
        assert_eq!(over["sha256"], hash(&[3]));
        assert!(
            plan.listing()
                .contains(&"files/: 4 unknown, damaged or failed file(s), 30 byte(s)".to_owned())
        );
    }

    /// CONV-083: a file's hash, over every block of it.
    #[test]
    fn conv_083_sha256_of_reads_the_whole_file() {
        let temp = tempfile::tempdir().unwrap();
        let bytes: Vec<u8> = (0..200_000u32).map(|at| (at % 251) as u8).collect();
        put(&temp.path().join("f"), &bytes);
        assert_eq!(sha256_of(&temp.path().join("f")).unwrap(), hash(&bytes));
    }

    /// CONV-083: the ZIP's entries are deflated when that is smaller, stored otherwise, and each reads back as it
    /// went in.
    #[test]
    fn conv_083_write_deflates_or_stores_each_entry() {
        let temp = tempfile::tempdir().unwrap();
        // One byte deflates to more than one, so it is stored.
        let noise = vec![7_u8];
        let plan = Plan {
            entries: vec![
                Entry {
                    name: "text".into(),
                    body: Body::Bytes(vec![b'a'; 4096]),
                },
                Entry {
                    name: "noise".into(),
                    body: Body::Bytes(noise.clone()),
                },
            ],
            left_out: 0,
            files_size: 0,
        };
        let path = temp.path().join("t.zip");
        let zip = write(&plan, &path).unwrap();
        let bytes = fs::read(&path).unwrap();
        assert_eq!(zip.size, bytes.len() as u64);
        // Each local header: the method at byte 8, the stored size at 18, the name length at 26.
        let mut at = 0;
        let mut methods = Vec::new();
        for _ in 0..2 {
            let field = |offset: usize, width: usize| -> usize {
                bytes[at + offset..at + offset + width]
                    .iter()
                    .rev()
                    .fold(0, |value, byte| value << 8 | usize::from(*byte))
            };
            methods.push(field(8, 2));
            at += 30 + field(26, 2) + field(18, 4);
        }
        assert_eq!(methods, [8, 0]);
        assert_eq!(zip.largest[1], ("noise".to_owned(), 1));
    }

    /// CONV-083: without `--yes` and with no terminal to ask on, no ZIP is made; with it, the ZIP is named for today
    /// and the report names it. The cap is in MB: a 1.5 MB file fits a 2 MB cap.
    #[test]
    fn conv_083_make_asks_or_makes() {
        let temp = tempfile::tempdir().unwrap();
        let (client, _, out) = folder(temp.path());
        put(&client.join("data/large.dxt"), &vec![5; 1_572_864]);
        let mut inventory: Value =
            serde_json::from_slice(&fs::read(out.join("inventory.json")).unwrap()).unwrap();
        inventory["files"].as_array_mut().unwrap().insert(
            0,
            json!({"source": ID_ONE, "path": "data/large.dxt", "status": "unknown", "sha256": "ll"}),
        );
        put(&out.join("inventory.json"), &pretty(&inventory));
        put(&out.join("report.html"), b"<h2>Support</h2>\n</body>\n</html>\n");
        let (log, zip) = make(&out, 2, false).unwrap();
        assert!(zip.is_none());
        assert_eq!(
            log.last().map(String::as_str),
            Some("support: no support ZIP made (`cs-convert support-zip <out> --yes` makes it)")
        );
        assert!(
            log.contains(
                &"support: would hold files/: 6 unknown, damaged or failed file(s), 1572895 byte(s)"
                    .to_owned()
            ),
            "{log:?}"
        );
        let (log, zip) = make(&out, 2, true).unwrap();
        let zip = zip.unwrap();
        let date = cs_pack::time::OffsetDateTime::now_utc().date();
        let expected = format!(
            "crescentsiege-support-{:04}-{:02}-{:02}.zip",
            date.year(),
            u8::from(date.month()),
            date.day()
        );
        assert_eq!(zip.path, expected);
        assert!(out.join(&expected).is_file());
        assert_eq!(
            log.last().unwrap(),
            &format!("support: {expected} ({} bytes)", zip.size)
        );
        assert!(
            fs::read_to_string(out.join("report.html"))
                .unwrap()
                .contains(&expected)
        );
    }

    /// CONV-083: a missing or broken inventory stops the plan with its path.
    #[test]
    fn conv_083_the_plan_needs_the_inventory() {
        let temp = tempfile::tempdir().unwrap();
        assert!(plan(temp.path(), 1).err().unwrap().contains("inventory.json"));
        put(&temp.path().join("inventory.json"), b"not json");
        assert!(plan(temp.path(), 1).err().unwrap().contains("inventory.json"));
    }

    /// A reader whose reads fail.
    struct Broken;

    impl io::Read for Broken {
        fn read(&mut self, _: &mut [u8]) -> io::Result<usize> {
            Err(io::Error::other("closed"))
        }
    }

    /// CONV-083: on a terminal the listing is shown and a yes makes the ZIP; any other answer, a failed read, or no
    /// terminal at all (where nothing is shown) is a no.
    #[test]
    fn conv_083_the_prompt_takes_only_a_yes() {
        let listing = vec!["README.txt".to_owned(), "files/: 1 unknown".to_owned()];
        let ask = |terminal: bool, answer: &str| {
            let mut prompt = Vec::new();
            let said = asked_on(terminal, &mut answer.as_bytes(), &mut prompt, &listing);
            (said, String::from_utf8(prompt).unwrap())
        };
        for yes in ["y\n", "Y\n", "yes\n", "Yes\n", " y \n"] {
            let (said, prompt) = ask(true, yes);
            assert!(said, "{yes:?}");
            assert!(prompt.starts_with("The support ZIP would hold:\n  README.txt\n  files/: 1 unknown\n"));
            assert!(prompt.ends_with("? [y/N] "), "{prompt}");
        }
        for no in ["n\n", "\n", "", "yess\n"] {
            assert!(!ask(true, no).0, "{no:?}");
        }
        assert_eq!(ask(false, "y\n"), (false, String::new()));
        let mut prompt = Vec::new();
        assert!(!asked_on(
            true,
            &mut io::BufReader::new(Broken),
            &mut prompt,
            &listing
        ));
    }
}
