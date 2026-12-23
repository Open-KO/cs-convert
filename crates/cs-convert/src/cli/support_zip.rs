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
    if !io::stdin().is_terminal() {
        return false;
    }
    let mut stderr = io::stderr();
    let _ = writeln!(stderr, "The support ZIP would hold:");
    for line in listing {
        let _ = writeln!(stderr, "  {line}");
    }
    let _ = write!(stderr, "Make it, to send to {SUPPORT_ADDRESS}? [y/N] ");
    let _ = stderr.flush();
    let mut answer = String::new();
    io::stdin().lock().read_line(&mut answer).is_ok() && matches!(answer.trim(), "y" | "Y" | "yes" | "Yes")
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
