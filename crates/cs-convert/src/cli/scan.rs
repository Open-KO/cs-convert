//! CONV-085: `scan`, what a folder of mixed files holds. It reads only: it runs nothing it finds, follows no link,
//! opens no archive, looks at most `MAX_DEPTH` folders deep and at `MAX_ENTRIES` entries, and reports a limit it
//! reaches. Its finds, the fit between them, the commands it proposes and what stops a proposal are ordered by path,
//! with no wall-clock time and no row of any table. Names found in the files are printed as data: JSON strings, or
//! quoted in the text form.

use std::{
    collections::{BTreeMap, BTreeSet},
    fs,
    io::Write,
    path::{Path, PathBuf},
};

use clap::Args;
use ko_formats::server_export::{Cell, ServerExport, known_tables, map_file_name};
use serde::Serialize;

use crate::{index::ClientIndex, version::ClientVersion};

/// CONV-086: every code `scan` gives, in its limits, `missing`, `needs` and proposals' `warnings`.
#[cfg(test)]
pub(crate) const CODES: [&str; 16] = [
    "archive_packed",
    "client_unreadable",
    "client_version_unknown",
    "depth_limit",
    "entry_limit",
    "later_client_needs_1534_client",
    "later_client_windows_are_1534",
    "links_skipped",
    "lua_quests_not_read",
    "no_client",
    "no_quest_scripts",
    "no_server_data",
    "quests_outside_server",
    "server_unreadable",
    "versions_differ",
    "zones_without_server_map",
];

/// The output's format.
const FORMAT: u32 = 1;
/// How many folders deep the walk goes below each scanned folder.
const MAX_DEPTH: usize = 8;
/// How many entries (files, folders and links) the walk looks at, over all scanned folders.
const MAX_ENTRIES: usize = 500_000;
/// The output folder every proposal leaves for the owner to choose.
const OUT: &str = "<OUT>";
/// Archive extensions: the owner unpacks these, as the converter opens none.
const ARCHIVES: [&str; 8] = ["zip", "rar", "7z", "tar", "gz", "tgz", "bz2", "xz"];
/// How many table files named after the server tables make a folder a CSV export.
const EXPORT_TABLES: usize = 3;

#[derive(Args)]
pub(crate) struct ScanArgs {
    /// The folders to scan. Nothing in them is changed, run or unpacked.
    #[arg(required = true, value_name = "DIR")]
    dirs: Vec<PathBuf>,
    /// Print the facts as JSON on stdout instead of short text.
    #[arg(long)]
    json: bool,
    /// Read every client found as this version instead of the version its files show (CONV-060), as `convert
    /// --client-version` would; the proposals carry it.
    #[arg(long, value_enum, value_name = "VERSION")]
    client_version: Option<ClientVersion>,
}

#[derive(Debug, Serialize)]
pub(crate) struct Scan {
    format: u32,
    converter: &'static str,
    /// The folders scanned, as given.
    roots: Vec<String>,
    /// The walk's limits reached: the owner may scan a deeper folder on its own.
    limits: Vec<Limit>,
    sources: Vec<Find>,
    fit: Vec<Fit>,
    proposals: Vec<Proposal>,
    needs: Vec<Need>,
}

#[derive(Debug, Serialize)]
struct Limit {
    code: &'static str,
    why: String,
}

/// One thing found.
#[derive(Debug, Serialize)]
struct Find {
    kind: &'static str,
    /// The scanned folder it lies in, by its place in `roots`.
    root: usize,
    /// Its path relative to that folder, with `/`; `.` for the folder itself.
    path: String,
    #[serde(skip_serializing_if = "Option::is_none")]
    version: Option<String>,
    /// What the files themselves say (a client's own build), which decides nothing.
    #[serde(skip_serializing_if = "Option::is_none")]
    claimed: Option<String>,
    /// Why it is this kind and version.
    evidence: Vec<String>,
    /// Codes of what it lacks (`needs` explains each).
    missing: Vec<&'static str>,
    /// Another find holding the same thing (a copy, or a client inside a client's folder).
    #[serde(skip_serializing_if = "Option::is_none")]
    same_as: Option<String>,
    /// `maps`: the map file names; `quest_scripts`: the form and whether it is read.
    #[serde(skip_serializing_if = "Vec::is_empty")]
    maps: Vec<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    form: Option<&'static str>,
    #[serde(skip_serializing_if = "Option::is_none")]
    read: Option<bool>,
}

/// How well two finds go together, counted from names and numbers only: a database with a folder of maps (its own
/// among them), or with a client.
#[derive(Debug, Serialize)]
struct Fit {
    database: String,
    /// The maps folder; the database's own for its own maps.
    #[serde(skip_serializing_if = "Option::is_none")]
    maps: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    client: Option<String>,
    zones: usize,
    /// The database's zones whose map the folder holds by name, or that the client's zone table has.
    zones_found: usize,
    #[serde(skip_serializing_if = "Option::is_none")]
    items: Option<usize>,
    /// The database's items whose client item (the number less its extension, the last three digits) the client has.
    #[serde(skip_serializing_if = "Option::is_none")]
    items_found: Option<usize>,
}

#[derive(Debug, Serialize)]
struct Proposal {
    /// The arguments after `cs-convert`, as it accepts them; `<OUT>` is a new folder of the owner's choice.
    command: Vec<String>,
    why: String,
    expect: Expect,
    warnings: Vec<&'static str>,
}

#[derive(Debug, Default, Serialize)]
struct Expect {
    zones_with_server_map: usize,
    zones_without_server_map: usize,
    /// The zones without a server map, each with the map file its database names (at most [`MISSING_LISTED`]).
    #[serde(skip_serializing_if = "Vec::is_empty")]
    maps_missing: Vec<MissingMap>,
    quests: &'static str,
}

/// The most zones without a server map a proposal lists.
const MISSING_LISTED: usize = 64;

/// A zone without a server map: its number, the map file its database names, and the map files found of the same
/// name with another date (`name_0730.smd` beside `name_1220.smd`): only a hint, never used.
#[derive(Debug, Serialize)]
struct MissingMap {
    zone: u16,
    map: String,
    #[serde(skip_serializing_if = "Vec::is_empty")]
    same_name_other_date: Vec<String>,
}

/// A map file's name without its extension and a trailing `_<digits>` (its date).
fn map_base(name: &str) -> &str {
    let stem = name.rsplit_once('.').map_or(name, |(stem, _)| stem);
    match stem.rsplit_once('_') {
        Some((base, date))
            if !base.is_empty() && !date.is_empty() && date.bytes().all(|byte| byte.is_ascii_digit()) =>
        {
            base
        }
        _ => stem,
    }
}

#[derive(Debug, Serialize)]
struct Need {
    code: &'static str,
    why: String,
    /// What would satisfy it.
    fix: String,
    paths: Vec<String>,
}

/// One folder met by the walk: its files and subfolders by name, and where it is.
struct Folder {
    root: usize,
    rel: PathBuf,
    files: Vec<String>,
    dirs: Vec<String>,
}

impl Folder {
    fn with_extension(&self, extension: &str) -> impl Iterator<Item = &String> {
        self.files.iter().filter(move |name| {
            Path::new(name)
                .extension()
                .is_some_and(|found| found.eq_ignore_ascii_case(extension))
        })
    }

    fn has_file(&self, name: &str) -> bool {
        self.files.iter().any(|file| file.eq_ignore_ascii_case(name))
    }

    fn has_dir(&self, name: &str) -> bool {
        self.dirs.iter().any(|dir| dir.eq_ignore_ascii_case(name))
    }
}

/// A server source opened: its zones and their maps, for the fit and the proposals.
struct Database {
    key: String,
    /// The folder to name in a command.
    path: PathBuf,
    quests: bool,
    version: ClientVersion,
    /// Each zone number with its map file name as `ZONE_INFO` gives it, folded.
    zones: BTreeMap<u16, String>,
    /// Its own map files, folded.
    own_maps: BTreeSet<String>,
    /// Its items' numbers.
    items: Vec<i64>,
}

pub(crate) fn run(args: &ScanArgs, stdout: &mut impl Write) -> super::CommandResult {
    for dir in &args.dirs {
        if !dir.is_dir() {
            return Err((2, format!("{}: not a folder", dir.display()).into()));
        }
    }
    let scan = scan(&args.dirs, args.client_version);
    let code = if scan.proposals.is_empty() { 1 } else { 0 };
    let text = if args.json {
        serde_json::to_string_pretty(&scan).map_err(|error| (2, error.into()))? + "\n"
    } else {
        text(&scan)
    };
    stdout
        .write_all(text.as_bytes())
        .map_err(|error| (2, error.into()))?;
    Ok(code)
}

pub(crate) fn scan(dirs: &[PathBuf], client_version: Option<ClientVersion>) -> Scan {
    let mut limits = Vec::new();
    let folders = walk(dirs, &mut limits);
    let roots: Vec<String> = dirs.iter().map(|dir| dir.display().to_string()).collect();
    let mut sources = Vec::new();
    let mut claimed: Vec<(usize, PathBuf)> = Vec::new();
    let mut clients: Vec<Client> = Vec::new();
    let mut databases: Vec<Database> = Vec::new();
    let mut server_folders: BTreeSet<(usize, PathBuf)> = BTreeSet::new();
    let fingerprint_files: BTreeSet<String> = crate::studio::detect::fingerprints()
        .iter()
        .flat_map(|fingerprint| fingerprint.files.iter().map(|file| file.to_ascii_lowercase()))
        .collect();
    let inside = |claimed: &[(usize, PathBuf)], folder: &Folder| {
        claimed
            .iter()
            .any(|(root, path)| *root == folder.root && folder.rel.starts_with(path))
    };
    // Clients and earlier outputs first: their folders' contents belong to them.
    for folder in &folders {
        let absolute = dirs[folder.root].join(&folder.rel);
        if folder.has_file("package.toml") || folder.files.iter().any(|name| name.ends_with(".release")) {
            if !inside(&claimed, folder) {
                sources.push(find(
                    "converted",
                    folder,
                    vec!["an earlier conversion's package or release".into()],
                ));
                claimed.push((folder.root, folder.rel.clone()));
            }
            continue;
        }
        let root_file = folder
            .files
            .iter()
            .any(|name| fingerprint_files.contains(&name.to_ascii_lowercase()));
        if !root_file || !folder.has_dir("data") || inside_converted(&sources, folder) {
            continue;
        }
        let mut client = find("client", folder, Vec::new());
        let signature = client_signature(&absolute, &fingerprint_files);
        match ClientIndex::build(&absolute) {
            Ok(index) => {
                client.claimed =
                    crate::version::client_says(&index).map(|says| format!("client says {says}"));
                let detected = crate::version::detect(&index);
                let mut later = None;
                let version = match (client_version, detected) {
                    (Some(given), Ok(found)) => {
                        client
                            .evidence
                            .push(format!("its files show {found}; read as {given}, as asked"));
                        Some(given)
                    }
                    (Some(given), Err(miss)) => {
                        client.evidence.push(format!(
                            "no version fingerprint matches ({miss}); read as {given}, as asked"
                        ));
                        Some(given)
                    }
                    (None, Ok(found)) => {
                        client.evidence.push(format!(
                            "the {found} fingerprint matches its files and table layouts"
                        ));
                        Some(found)
                    }
                    (None, Err(miss)) => match crate::version::detect_later(&index) {
                        Some(found) => {
                            client.evidence.push(format!(
                                "the {found} fingerprint matches: a later client, which converts as ko1534 (CONV-065)"
                            ));
                            later = Some(found.to_string());
                            Some(ClientVersion::Ko1534)
                        }
                        None => {
                            client.evidence.push(format!(
                                "a client's files, but no version fingerprint matches: {miss}"
                            ));
                            client.missing.push("client_version_unknown");
                            None
                        }
                    },
                };
                client.version = Some(later.clone().unwrap_or_else(|| {
                    version.map_or_else(|| "unknown".into(), |version| version.to_string())
                }));
                if let Some(version) = version {
                    let same = clients.iter().find(|other| {
                        other.version == version
                            && other.later == later
                            && signature.is_some()
                            && other.signature == signature
                    });
                    client.same_as = same.map(|other| other.key.clone());
                    let (zones, items) = client_ids(&index);
                    clients.push(Client {
                        key: client.path_key(),
                        path: absolute.clone(),
                        version,
                        signature,
                        copy: client.same_as.is_some(),
                        later,
                        zones,
                        items,
                    });
                }
            }
            Err(error) => {
                client.evidence.push(format!("could not be listed: {error}"));
                client.missing.push("client_unreadable");
            }
        }
        sources.push(client);
        claimed.push((folder.root, folder.rel.clone()));
    }
    // Server sources: a backup file, or a folder of tables named after the server's.
    let table_names: BTreeSet<String> = known_tables()
        .map(|schema| schema.name.to_ascii_lowercase())
        .collect();
    for folder in &folders {
        if inside(&claimed, folder) {
            continue;
        }
        let absolute = dirs[folder.root].join(&folder.rel);
        for backup in folder.with_extension("bak") {
            let mut entry = find("server_backup", folder, vec!["a database backup (.bak)".into()]);
            entry.path = join(&folder.rel, backup);
            databases.extend(open_database(&absolute.join(backup), &mut entry));
            sources.push(entry);
            server_folders.insert((folder.root, folder.rel.clone()));
        }
        let tables = folder
            .with_extension("csv")
            .filter(|name| {
                let stem = Path::new(name)
                    .file_stem()
                    .and_then(|stem| stem.to_str())
                    .unwrap_or_default();
                table_names.contains(&stem.to_ascii_lowercase())
            })
            .count();
        if folder.has_file("export.toml") || tables >= EXPORT_TABLES {
            let mut entry = find(
                "server_export",
                folder,
                vec![format!("{tables} table files named after the server's tables")],
            );
            databases.extend(open_database(&absolute, &mut entry));
            sources.push(entry);
            server_folders.insert((folder.root, folder.rel.clone()));
        }
    }
    // Maps, scripts, programs and archives outside the clients; a server source's own maps and scripts are its own.
    let own = |folder: &Folder| {
        folder
            .rel
            .parent()
            .is_some_and(|parent| server_folders.contains(&(folder.root, parent.to_owned())))
            || server_folders.contains(&(folder.root, folder.rel.clone()))
    };
    let mut maps_finds: Vec<Maps> = Vec::new();
    let mut program_folders: Vec<PathBuf> = Vec::new();
    for folder in &folders {
        if inside(&claimed, folder) {
            continue;
        }
        let absolute = dirs[folder.root].join(&folder.rel);
        let maps: Vec<String> = folder.with_extension("smd").cloned().collect();
        if !maps.is_empty() && !own(folder) {
            let mut entry = find(
                "maps",
                folder,
                vec![format!("{} server map files (.smd)", maps.len())],
            );
            let mut sorted = maps.clone();
            sorted.sort();
            entry.maps = sorted;
            // A server source's maps lie in its `maps/` or `Map/` folder, which `--server-maps` names by its parent.
            let named = folder
                .rel
                .file_name()
                .is_some_and(|name| name.eq_ignore_ascii_case("maps") || name.eq_ignore_ascii_case("map"));
            maps_finds.push(Maps {
                key: entry.path_key(),
                path: if named {
                    absolute.parent().map_or_else(|| absolute.clone(), Path::to_owned)
                } else {
                    absolute.clone()
                },
                names: maps.iter().map(|name| map_file_name(name)).collect(),
            });
            sources.push(entry);
        }
        let lua = folder.with_extension("lua").count();
        if lua > 0 {
            let mut entry = find("quest_scripts", folder, vec![format!("{lua} Lua scripts")]);
            entry.form = Some("lua");
            entry.read = Some(false);
            entry.missing.push("lua_quests_not_read");
            sources.push(entry);
        }
        let evt = folder.with_extension("evt").count();
        // Event scripts outside the server folder, a maps folder's included, are not read there.
        if evt > 0 && !own(folder) {
            let mut entry = find(
                "quest_scripts",
                folder,
                vec![format!("{evt} event scripts (.evt)")],
            );
            entry.form = Some("evt");
            entry.read = Some(true);
            entry.missing.push("quests_outside_server");
            sources.push(entry);
        }
        let programs = folder.with_extension("exe").count();
        if programs > 0 && !own(folder) {
            program_folders.push(absolute.clone());
            sources.push(find(
                "server_programs",
                folder,
                vec![format!(
                    "{programs} program files outside any client, read only for their wording, never run"
                )],
            ));
        }
        for name in &folder.files {
            let extension = Path::new(name)
                .extension()
                .and_then(|extension| extension.to_str())
                .unwrap_or_default();
            if ARCHIVES
                .iter()
                .any(|archive| archive.eq_ignore_ascii_case(extension))
            {
                let mut entry = find(
                    "archive",
                    folder,
                    vec!["an archive, which the converter does not open".into()],
                );
                entry.path = join(&folder.rel, name);
                entry.missing.push("archive_packed");
                sources.push(entry);
            }
        }
    }
    // What is left at the top of each scanned folder.
    for folder in folders.iter().filter(|folder| folder.rel.as_os_str().is_empty()) {
        let covered = |path: &str| {
            sources.iter().any(|source| {
                source.root == folder.root
                    && (source.path == path
                        || source.path.starts_with(&format!("{path}/"))
                        || path.starts_with(&format!("{}/", source.path)))
            })
        };
        let mut unknown = Vec::new();
        for name in folder.dirs.iter().chain(&folder.files) {
            if !covered(name)
                && !sources
                    .iter()
                    .any(|source| source.root == folder.root && source.path == ".")
            {
                unknown.push(name.clone());
            }
        }
        for name in unknown {
            let mut entry = find("unknown", folder, vec!["nothing the converter reads".into()]);
            entry.path = name;
            sources.push(entry);
        }
    }
    sources.sort_by(|a, b| (a.root, &a.path, a.kind).cmp(&(b.root, &b.path, b.kind)));
    let (fit, proposals, needs) = settle(&sources, &databases, &maps_finds, &clients, &program_folders);
    Scan {
        format: FORMAT,
        converter: env!("CARGO_PKG_VERSION"),
        roots,
        limits,
        sources,
        fit,
        proposals,
        needs,
    }
}

/// A client found with a version.
struct Client {
    key: String,
    path: PathBuf,
    version: ClientVersion,
    signature: Option<Vec<(String, u64)>>,
    /// Another find holds the same client: no proposal of its own.
    copy: bool,
    /// A later client (CONV-065), which converts as ko1534: its own version.
    later: Option<String>,
    /// The ids of its zone table and of its item tables.
    zones: BTreeSet<u32>,
    items: BTreeSet<u32>,
}

/// A folder of server maps outside any server source.
struct Maps {
    key: String,
    path: PathBuf,
    names: BTreeSet<String>,
}

/// The fit between the finds, the commands they allow, best first, and what stops the others.
fn settle(
    sources: &[Find],
    databases: &[Database],
    maps: &[Maps],
    clients: &[Client],
    programs: &[PathBuf],
) -> (Vec<Fit>, Vec<Proposal>, Vec<Need>) {
    let mut fit = Vec::new();
    for database in databases {
        let count = |names: &BTreeSet<String>| {
            database
                .zones
                .values()
                .filter(|name| names.contains(*name))
                .count()
        };
        let maps_fit = |key: &str, names: &BTreeSet<String>| Fit {
            database: database.key.clone(),
            maps: Some(key.to_owned()),
            client: None,
            zones: database.zones.len(),
            zones_found: count(names),
            items: None,
            items_found: None,
        };
        fit.push(maps_fit(&database.key, &database.own_maps));
        for folder in maps {
            fit.push(maps_fit(&folder.key, &folder.names));
        }
        for client in clients.iter().filter(|client| !client.copy) {
            fit.push(Fit {
                database: database.key.clone(),
                maps: None,
                client: Some(client.key.clone()),
                zones: database.zones.len(),
                zones_found: database
                    .zones
                    .keys()
                    .filter(|zone| client_has_zone(&client.zones, **zone))
                    .count(),
                items: Some(database.items.len()),
                items_found: Some(
                    database
                        .items
                        .iter()
                        .filter(|number| {
                            u32::try_from(**number / 1000 * 1000)
                                .is_ok_and(|base| client.items.contains(&base))
                        })
                        .count(),
                ),
            });
        }
    }
    let mut needs: BTreeMap<&'static str, Need> = BTreeMap::new();
    let mut need = |code: &'static str, why: String, fix: &str, path: &str| {
        needs
            .entry(code)
            .or_insert_with(|| Need {
                code,
                why,
                fix: fix.into(),
                paths: Vec::new(),
            })
            .paths
            .push(path.into());
    };
    let argument = |path: &Path| path.display().to_string();
    // One proposal: a base client, an optional look client for both layers (CONV-072), and a database.
    let propose = |base: &Client, look: Option<&Client>, database: &Database, rank: u8| {
        let own = database
            .zones
            .values()
            .filter(|name| database.own_maps.contains(*name))
            .count();
        let best = maps
            .iter()
            .map(|folder| {
                let found = database
                    .zones
                    .values()
                    .filter(|name| database.own_maps.contains(*name) || folder.names.contains(*name))
                    .count();
                (found, folder)
            })
            .filter(|(found, _)| *found > own)
            .max_by_key(|(found, folder)| (*found, std::cmp::Reverse(folder.key.clone())));
        let mut command = vec![
            "import".into(),
            "--client".into(),
            argument(&base.path),
            "--server".into(),
            argument(&database.path),
        ];
        let with_maps = best.map_or(own, |(found, _)| found);
        let held = |name: &String| {
            database.own_maps.contains(name) || best.is_some_and(|(_, folder)| folder.names.contains(name))
        };
        let maps_missing = database
            .zones
            .iter()
            .filter(|(_, name)| !held(name))
            .take(MISSING_LISTED)
            .map(|(&zone, name)| {
                let mut same: Vec<String> = maps
                    .iter()
                    .flat_map(|folder| folder.names.iter())
                    .chain(database.own_maps.iter())
                    .filter(|other| *other != name && map_base(other) == map_base(name))
                    .cloned()
                    .collect();
                same.sort();
                same.dedup();
                MissingMap {
                    zone,
                    map: name.clone(),
                    same_name_other_date: same,
                }
            })
            .collect();
        if let Some((_, folder)) = best {
            command.extend(["--server-maps".into(), argument(&folder.path)]);
        }
        if let Some(programs) = programs.first() {
            command.extend(["--server-programs".into(), argument(programs)]);
        }
        if let Some(look) = look {
            command.extend([
                "--front-end-client".into(),
                argument(&look.path),
                "--hud-client".into(),
                argument(&look.path),
            ]);
        }
        command.extend(["--out".into(), OUT.into()]);
        let mut warnings = Vec::new();
        if with_maps < database.zones.len() {
            warnings.push("zones_without_server_map");
        }
        if !database.quests {
            warnings.push("no_quest_scripts");
        }
        if base.later.is_some() {
            warnings.push("later_client_windows_are_1534");
        }
        let what = match look {
            None => format!("the {} client", base.shown()),
            Some(look) => format!(
                "the {} client's data with the {} client's look (CONV-072)",
                base.shown(),
                look.shown()
            ),
        };
        // The base's fit with the database breaks ties: more of its zones, then more of its items.
        let zones = database
            .zones
            .keys()
            .filter(|zone| client_has_zone(&base.zones, **zone))
            .count();
        let items = database
            .items
            .iter()
            .filter(|number| {
                u32::try_from(**number / 1000 * 1000).is_ok_and(|item| base.items.contains(&item))
            })
            .count();
        (
            (rank, std::cmp::Reverse((with_maps, zones, items))),
            Proposal {
                command,
                why: format!(
                    "{what} with the {} server data{}",
                    database.version,
                    if best.is_some() {
                        ", taking the maps it lacks from the maps folder"
                    } else {
                        ""
                    }
                ),
                expect: Expect {
                    zones_with_server_map: with_maps,
                    zones_without_server_map: database.zones.len() - with_maps,
                    maps_missing,
                    quests: if database.quests { "read" } else { "none" },
                },
                warnings,
            },
        )
    };
    let own: Vec<&Client> = clients.iter().filter(|client| !client.copy).collect();
    let plain_1534: Vec<&Client> = own
        .iter()
        .copied()
        .filter(|client| client.version == ClientVersion::Ko1534 && client.later.is_none())
        .collect();
    let mut ranked = Vec::new();
    for client in &own {
        if databases.is_empty() {
            if client.later.is_some() {
                continue;
            }
            let mut command = vec!["import".into(), "--client".into(), argument(&client.path)];
            command.extend(["--out".into(), OUT.into()]);
            ranked.push((
                (3, std::cmp::Reverse((0, client.zones.len(), client.items.len()))),
                Proposal {
                    command,
                    why: format!(
                        "the {} client alone: its world and items, with no server data",
                        client.shown()
                    ),
                    expect: Expect {
                        quests: "none",
                        ..Expect::default()
                    },
                    warnings: vec!["no_server_data"],
                },
            ));
            continue;
        }
        for database in databases {
            // CONV-072: a 1.298 look over a 1534 base, and a 1534 look over a later base (the stopgap).
            let looks = database.version == ClientVersion::Ko1534 && !plain_1534.is_empty();
            if client.later.is_some() {
                if looks {
                    for base in &plain_1534 {
                        // The stopgap (Q-2300) ranks after a look of the base's own era.
                        ranked.push(propose(client, Some(base), database, 2));
                    }
                } else {
                    need(
                        "later_client_needs_1534_client",
                        format!(
                            "the later client {} converts only with 1534 server data and a 1534 client's windows",
                            client.key
                        ),
                        "add a 1534 client: its windows serve as the look (CONV-072)",
                        &client.key,
                    );
                }
                continue;
            }
            if database.version == client.version {
                ranked.push(propose(client, None, database, 0));
            } else if client.version == ClientVersion::Ko1298 && looks {
                for base in &plain_1534 {
                    ranked.push(propose(base, Some(client), database, 1));
                }
            } else {
                need(
                    "versions_differ",
                    format!(
                        "the client {} is {} and the server data {} is {}",
                        client.key, client.version, database.key, database.version
                    ),
                    "a client and server data of one version; mixed versions convert only as CONV-072 to CONV-076 allow",
                    &database.key,
                );
            }
        }
    }
    ranked.sort_by(|(a_rank, a), (b_rank, b)| (a_rank, &a.command).cmp(&(b_rank, &b.command)));
    let proposals: Vec<Proposal> = ranked.into_iter().map(|(_, proposal)| proposal).collect();
    if clients.is_empty() {
        need(
            "no_client",
            "no game client was found".into(),
            "add the game client's folder (the one holding its program and its data folder) and scan again",
            ".",
        );
    }
    for source in sources {
        let path = source.path_key();
        for code in &source.missing {
            match *code {
                "archive_packed" => need(
                    code,
                    "an archive the converter does not open".into(),
                    "unpack it into a new folder beside it and scan again",
                    &path,
                ),
                "lua_quests_not_read" => need(
                    code,
                    "quest scripts in Lua, which the converter does not read yet".into(),
                    "none yet: the conversion goes ahead without them",
                    &path,
                ),
                "quests_outside_server" => need(
                    code,
                    "zone event scripts outside a server source's folder are not read".into(),
                    "a copy in the server source's own folder, under quests/, is read",
                    &path,
                ),
                "client_version_unknown" => need(
                    code,
                    "a client whose version no fingerprint settles".into(),
                    "scan again with --client-version naming the version it is",
                    &path,
                ),
                "client_unreadable" | "server_unreadable" => need(
                    code,
                    "a find the converter cannot read".into(),
                    "check that the folder is complete and readable; its evidence says what failed",
                    &path,
                ),
                _ => {}
            }
        }
    }
    (fit, proposals, needs.into_values().collect())
}

impl Client {
    /// Its version as the owner knows it: a later client's own.
    fn shown(&self) -> String {
        self.later.clone().unwrap_or_else(|| self.version.to_string())
    }
}

impl Find {
    fn path_key(&self) -> String {
        format!("{}:{}", self.root, self.path)
    }
}

fn find(kind: &'static str, folder: &Folder, evidence: Vec<String>) -> Find {
    Find {
        kind,
        root: folder.root,
        path: slash(&folder.rel),
        version: None,
        claimed: None,
        evidence,
        missing: Vec::new(),
        same_as: None,
        maps: Vec::new(),
        form: None,
        read: None,
    }
}

fn inside_converted(sources: &[Find], folder: &Folder) -> bool {
    let path = slash(&folder.rel);
    sources.iter().any(|source| {
        source.kind == "converted"
            && source.root == folder.root
            && (source.path == "." || path == source.path || path.starts_with(&format!("{}/", source.path)))
    })
}

fn slash(path: &Path) -> String {
    let text = path
        .components()
        .map(|component| component.as_os_str().to_string_lossy().into_owned())
        .collect::<Vec<_>>()
        .join("/");
    if text.is_empty() { ".".into() } else { text }
}

fn join(folder: &Path, name: &str) -> String {
    slash(&folder.join(name))
}

/// Whether the client's zone table has the row a server zone converts with: its number × 10, or the war zones' own
/// rows (MAP-144), as the conversion pairs them.
fn client_has_zone(zones: &BTreeSet<u32>, zone: u16) -> bool {
    use crate::server::zones::ZoneNumbering;
    let own = zone.checked_mul(10).map(u32::from);
    ZoneNumbering::map_stock_zone(zone).is_some_and(|id| zones.contains(&u32::from(id)))
        || (ZoneNumbering::is_war_zone_remap(zone) && own.is_some_and(|id| zones.contains(&id)))
}

/// The ids of a client's zone table and item tables: each table's first column, in any version's layout.
fn client_ids(index: &ClientIndex) -> (BTreeSet<u32>, BTreeSet<u32>) {
    let ids = |file: &crate::index::ClientFile| -> BTreeSet<u32> {
        let mut bytes = Vec::new();
        index
            .open_stored(file)
            .and_then(|mut opened| std::io::Read::read_to_end(&mut opened, &mut bytes))
            .ok()
            .and_then(|_| ko_formats::tbl::Table::from_slice(&bytes).ok())
            .map(|table| table.rows.into_keys().collect())
            .unwrap_or_default()
    };
    let zones = index
        .lookup(crate::terrain::ZONE_TABLE)
        .map(ids)
        .unwrap_or_default();
    let (items_prefix, _) = crate::studio::check::ITEM_TABLES;
    let items = index
        .files()
        .filter(|file| file.key().starts_with(items_prefix) && file.key().ends_with(".tbl"))
        .flat_map(ids)
        .collect();
    (zones, items)
}

/// A client's copies are the same when their fingerprint root files have the same sizes.
fn client_signature(dir: &Path, fingerprint_files: &BTreeSet<String>) -> Option<Vec<(String, u64)>> {
    let mut found: Vec<(String, u64)> = fs::read_dir(dir)
        .ok()?
        .filter_map(Result::ok)
        .filter_map(|entry| {
            let name = entry.file_name().to_str()?.to_ascii_lowercase();
            let metadata = entry.metadata().ok()?;
            (metadata.is_file() && fingerprint_files.contains(&name)).then_some((name, metadata.len()))
        })
        .collect();
    found.sort();
    (!found.is_empty()).then_some(found)
}

/// Opens a server source as `convert` would and keeps its zones and maps; an error is the find's evidence.
fn open_database(path: &Path, entry: &mut Find) -> Option<Database> {
    match ServerExport::open(path, None) {
        Ok(export) => {
            let version = export.backup.as_ref().map_or(ClientVersion::Ko1534, |backup| {
                crate::version::server_version(backup.tables.iter().map(|table| {
                    (
                        table.name.as_str(),
                        table.columns.iter().map(|(name, _)| name.as_str()),
                    )
                }))
            });
            entry.version = Some(version.to_string());
            entry.evidence.push(match &export.backup {
                Some(_) => format!("its catalog has the shape of the {version} database"),
                None => "a CSV export reads as ko1534".into(),
            });
            let zones: BTreeMap<u16, String> = export
                .tables
                .get("ZONE_INFO")
                .map(|table| {
                    table
                        .rows
                        .iter()
                        .filter_map(|row| {
                            let zone = match table.cell(row, "ZoneNo") {
                                Some(Cell::Integer(zone)) => u16::try_from(*zone).ok()?,
                                _ => return None,
                            };
                            let name = match table.cell(row, "strZoneName") {
                                Some(Cell::Text(name)) => map_file_name(name),
                                _ => String::new(),
                            };
                            Some((zone, name))
                        })
                        .collect()
                })
                .unwrap_or_default();
            let own_maps: BTreeSet<String> = export
                .maps
                .iter()
                .filter_map(|map| map.file_name()?.to_str().map(map_file_name))
                .collect();
            entry.evidence.push(format!(
                "{} zones; its own folder holds {} of their maps",
                zones.len(),
                zones.values().filter(|name| own_maps.contains(*name)).count()
            ));
            if export.quests.is_empty() {
                entry.missing.push("no_quest_scripts");
            }
            let items = export
                .tables
                .get("ITEM")
                .map(|table| {
                    table
                        .rows
                        .iter()
                        .filter_map(|row| match table.cell(row, "Num") {
                            Some(Cell::Integer(number)) => Some(i64::from(*number)),
                            _ => None,
                        })
                        .collect()
                })
                .unwrap_or_default();
            Some(Database {
                items,
                key: entry.path_key(),
                path: path.to_owned(),
                quests: !export.quests.is_empty(),
                version,
                zones,
                own_maps,
            })
        }
        Err(error) => {
            entry
                .evidence
                .push(format!("the converter does not read it: {error}"));
            entry.missing.push("server_unreadable");
            None
        }
    }
}

/// The folders under each scanned folder, breadth first per folder and sorted by name, within the limits. Links are
/// never followed.
fn walk(dirs: &[PathBuf], limits: &mut Vec<Limit>) -> Vec<Folder> {
    let mut folders = Vec::new();
    let mut entries = 0usize;
    let mut deep = BTreeSet::new();
    let mut links = 0usize;
    for (root, dir) in dirs.iter().enumerate() {
        let mut pending = vec![(PathBuf::new(), 0usize)];
        while let Some((rel, depth)) = pending.pop() {
            let Ok(read) = fs::read_dir(dir.join(&rel)) else {
                continue;
            };
            let mut folder = Folder {
                root,
                rel: rel.clone(),
                files: Vec::new(),
                dirs: Vec::new(),
            };
            let mut names: Vec<_> = read.filter_map(Result::ok).collect();
            names.sort_by_key(|entry| entry.file_name());
            for entry in names {
                if entries >= MAX_ENTRIES {
                    break;
                }
                entries += 1;
                let Some(name) = entry.file_name().to_str().map(str::to_owned) else {
                    continue;
                };
                let Ok(kind) = entry.file_type() else {
                    continue;
                };
                if kind.is_symlink() {
                    links += 1;
                } else if kind.is_dir() {
                    folder.dirs.push(name.clone());
                    if depth < MAX_DEPTH {
                        pending.push((rel.join(&name), depth + 1));
                    } else {
                        deep.insert(format!("{root}:{}", slash(&rel.join(&name))));
                    }
                } else if kind.is_file() {
                    folder.files.push(name);
                }
            }
            folders.push(folder);
        }
    }
    if entries >= MAX_ENTRIES {
        limits.push(Limit {
            code: "entry_limit",
            why: format!("the walk stopped at {MAX_ENTRIES} entries; scan a smaller folder to see the rest"),
        });
    }
    if !deep.is_empty() {
        limits.push(Limit {
            code: "depth_limit",
            why: format!(
                "{} folders lie more than {MAX_DEPTH} folders deep and were not looked into; scan them on their own",
                deep.len()
            ),
        });
    }
    if links > 0 {
        limits.push(Limit {
            code: "links_skipped",
            why: format!("{links} links were not followed"),
        });
    }
    folders.sort_by(|a, b| (a.root, &a.rel).cmp(&(b.root, &b.rel)));
    folders
}

/// The scan as short text: the same facts, a line each.
fn text(scan: &Scan) -> String {
    let mut out = String::new();
    for (index, root) in scan.roots.iter().enumerate() {
        out.push_str(&format!("scanned {index}: {root:?}\n"));
    }
    for source in &scan.sources {
        out.push_str(&format!(
            "{} {:?}{}{}\n",
            source.kind,
            source.path_key(),
            source
                .version
                .as_ref()
                .map(|version| format!(" {version}"))
                .unwrap_or_default(),
            source
                .claimed
                .as_ref()
                .map(|claimed| format!(" ({claimed})"))
                .unwrap_or_default()
        ));
        for line in &source.evidence {
            out.push_str(&format!("  {line}\n"));
        }
    }
    for fit in &scan.fit {
        match (&fit.maps, &fit.client, fit.items, fit.items_found) {
            (Some(maps), _, _, _) => out.push_str(&format!(
                "fit {:?} with the maps of {maps:?}: {} of {} zones\n",
                fit.database, fit.zones_found, fit.zones
            )),
            (_, Some(client), Some(items), Some(found)) => out.push_str(&format!(
                "fit {:?} with client {client:?}: {} of {} zones, {found} of {items} items\n",
                fit.database, fit.zones_found, fit.zones
            )),
            _ => {}
        }
    }
    for proposal in &scan.proposals {
        let command: Vec<String> = proposal
            .command
            .iter()
            .map(|argument| format!("{argument:?}"))
            .collect();
        out.push_str(&format!(
            "propose: cs-convert {}\n  {}\n",
            command.join(" "),
            proposal.why
        ));
        out.push_str(&format!(
            "  expect {} zones with a server map, {} without; quests {}\n",
            proposal.expect.zones_with_server_map,
            proposal.expect.zones_without_server_map,
            proposal.expect.quests
        ));
        for missing in &proposal.expect.maps_missing {
            out.push_str(&format!(
                "  without a server map: zone {} ({:?})",
                missing.zone, missing.map
            ));
            if !missing.same_name_other_date.is_empty() {
                out.push_str(&format!(
                    "; of the same name with another date: {:?}",
                    missing.same_name_other_date
                ));
            }
            out.push('\n');
        }
        if !proposal.warnings.is_empty() {
            out.push_str(&format!("  warnings: {}\n", proposal.warnings.join(", ")));
        }
    }
    for need in &scan.needs {
        out.push_str(&format!(
            "need {}: {} ({})\n  {}\n",
            need.code,
            need.why,
            need.paths.join(", "),
            need.fix
        ));
    }
    for limit in &scan.limits {
        out.push_str(&format!("limit {}: {}\n", limit.code, limit.why));
    }
    out
}

#[cfg(test)]
mod tests {
    use std::fs;

    use super::{MAX_DEPTH, scan};

    fn write(path: &std::path::Path) {
        fs::create_dir_all(path.parent().unwrap()).unwrap();
        fs::write(path, b"synthetic").unwrap();
    }

    fn kinds(scan: &super::Scan) -> Vec<(&str, &str)> {
        scan.sources
            .iter()
            .map(|source| (source.kind, source.path.as_str()))
            .collect()
    }

    /// CONV-085: a folder with no client: each kind found by name and extension alone, nothing opened, the needs that
    /// stop a proposal, and exit 1. An earlier output claims everything under it.
    #[test]
    fn conv_085_a_folder_without_a_client_lists_its_finds_and_needs() {
        let directory = tempfile::tempdir().unwrap();
        let root = directory.path();
        for file in [
            "bundle.zip",
            "notes.txt",
            "maps/a.smd",
            "maps/b.smd",
            "maps/101.evt",
            "scripts/quest.lua",
            "events/21.evt",
            "tools/tool.exe",
            "old/out/package.toml",
            "old/out/zones/c.smd",
        ] {
            write(&root.join(file));
        }
        let first = scan(&[root.to_owned()], None);
        assert_eq!(
            kinds(&first),
            [
                ("archive", "bundle.zip"),
                ("quest_scripts", "events"),
                ("maps", "maps"),
                ("quest_scripts", "maps"),
                ("unknown", "notes.txt"),
                ("converted", "old/out"),
                ("quest_scripts", "scripts"),
                ("server_programs", "tools"),
            ]
        );
        // The event scripts in a maps folder are reported, as they are anywhere outside the server folder.
        let outside = first
            .needs
            .iter()
            .find(|need| need.code == "quests_outside_server")
            .unwrap();
        assert_eq!(outside.paths, ["0:events", "0:maps"]);
        let maps = first.sources.iter().find(|source| source.kind == "maps").unwrap();
        assert_eq!(maps.maps, ["a.smd", "b.smd"]);
        let lua = first
            .sources
            .iter()
            .find(|source| source.path == "scripts")
            .unwrap();
        assert_eq!((lua.form, lua.read), (Some("lua"), Some(false)));
        let needs: Vec<&str> = first.needs.iter().map(|need| need.code).collect();
        assert_eq!(
            needs,
            [
                "archive_packed",
                "lua_quests_not_read",
                "no_client",
                "quests_outside_server"
            ]
        );
        assert!(first.proposals.is_empty());
        for code in first.needs.iter().map(|need| need.code).chain(
            first
                .sources
                .iter()
                .flat_map(|source| source.missing.iter().copied()),
        ) {
            assert!(super::CODES.contains(&code), "{code} is not listed");
        }
        let json = |scan: &super::Scan| serde_json::to_string(scan).unwrap();
        assert_eq!(
            json(&first),
            json(&scan(&[root.to_owned()], None)),
            "the same input gives the same bytes"
        );
        let mut out = Vec::new();
        let args = super::ScanArgs {
            dirs: vec![root.to_owned()],
            json: true,
            client_version: None,
        };
        assert_eq!(super::run(&args, &mut out).unwrap(), 1, "no proposal");
        let parsed: serde_json::Value = serde_json::from_slice(&out).unwrap();
        assert_eq!(parsed["needs"][2]["code"], "no_client");
    }

    /// CONV-085, CONV-089A: a stock client alone gives one proposal, a client-only import, and its command parses with
    /// the program's own parser.
    #[test]
    fn conv_085_a_client_alone_gives_a_command_the_program_accepts() {
        let Some(client) = std::env::var_os("CS_KO_CLIENT_DIR") else {
            println!("SKIPPED CONV-085 stock client scan (CS_KO_CLIENT_DIR unset)");
            return;
        };
        let found = scan(&[client.clone().into()], None);
        let clients: Vec<_> = found
            .sources
            .iter()
            .filter(|source| source.kind == "client")
            .collect();
        assert_eq!(clients.len(), 1);
        assert_eq!(clients[0].version.as_deref(), Some("ko1534"));
        assert_eq!(found.proposals.len(), 1);
        let proposal = &found.proposals[0];
        assert_eq!(proposal.warnings, ["no_server_data"]);
        let mut args: Vec<std::ffi::OsString> = vec!["cs-convert".into()];
        args.extend(proposal.command.iter().map(|argument| {
            if argument == super::OUT {
                "/tmp/out".into()
            } else {
                argument.into()
            }
        }));
        let args = super::super::import::split(args);
        assert!(
            matches!(
                <super::super::Cli as clap::Parser>::try_parse_from(args).map(|cli| cli.command),
                Ok(super::super::Command::Import(_))
            ),
            "the proposal parses as an import"
        );
    }

    /// CONV-085: a map file's date, a trailing `_<digits>`, is left out when names are compared for a hint.
    #[test]
    fn conv_085_a_map_name_without_its_date() {
        assert_eq!(super::map_base("field_0730.smd"), "field");
        assert_eq!(super::map_base("field_1220.smd"), "field");
        assert_eq!(super::map_base("cave_a.smd"), "cave_a");
        assert_eq!(super::map_base("town_b.smd"), "town_b");
        assert_eq!(super::map_base("_0730.smd"), "_0730");
        assert_eq!(super::map_base("plain.smd"), "plain");
    }

    /// CONV-085: a server zone finds its client row as the conversion pairs them (MAP-144): × 10, and a war zone its
    /// remapped row or, without one, its own × 10 row.
    #[test]
    fn conv_085_zones_fit_by_the_conversions_numbering() {
        let zones: std::collections::BTreeSet<u32> = [210, 610, 1020].into();
        assert!(super::client_has_zone(&zones, 21));
        assert!(super::client_has_zone(&zones, 101), "war zone 101 is row 610");
        assert!(
            super::client_has_zone(&zones, 102),
            "war zone 102 without row 620 takes its own row 1020"
        );
        assert!(!super::client_has_zone(&zones, 103));
        assert!(!super::client_has_zone(&zones, 0));
    }

    /// CONV-085: the walk stops `MAX_DEPTH` folders deep and follows no link, and says so; a file given in place of a
    /// folder is refused.
    #[test]
    fn conv_085_the_walk_reports_its_limits() {
        let directory = tempfile::tempdir().unwrap();
        let root = directory.path();
        let mut deep = root.to_owned();
        for level in 0..=MAX_DEPTH {
            deep = deep.join(format!("d{level}"));
        }
        write(&deep.join("hidden.zip"));
        #[cfg(unix)]
        std::os::unix::fs::symlink(root.join("d0"), root.join("link")).unwrap();
        let found = scan(&[root.to_owned()], None);
        let codes: Vec<&str> = found.limits.iter().map(|limit| limit.code).collect();
        #[cfg(unix)]
        assert_eq!(codes, ["depth_limit", "links_skipped"]);
        assert!(found.sources.iter().all(|source| source.kind != "archive"));
        let args = super::ScanArgs {
            dirs: vec![root.join("d0").join("missing")],
            json: false,
            client_version: None,
        };
        assert_eq!(super::run(&args, &mut Vec::new()).unwrap_err().0, 2);
    }
}

/// CONV-089, CONV-089A: the guide for assistants is kept true by tests.
#[cfg(test)]
mod guide_tests {
    use std::path::Path;

    fn root() -> &'static Path {
        Path::new(concat!(env!("CARGO_MANIFEST_DIR"), "/../.."))
    }

    /// Splits a command line as a shell would for the guide's commands: spaces, and double quotes around a path.
    fn words(line: &str) -> Vec<String> {
        let mut words = Vec::new();
        let mut word = String::new();
        let mut quoted = false;
        for character in line.chars() {
            match character {
                '"' => quoted = !quoted,
                ' ' if !quoted => {
                    if !word.is_empty() {
                        words.push(std::mem::take(&mut word));
                    }
                }
                other => word.push(other),
            }
        }
        if !word.is_empty() {
            words.push(word);
        }
        words
    }

    /// Every `cs-convert` command the guide gives, in a code block or in backticks, parses with the program's own
    /// parser; a `<placeholder>` stands for a path.
    #[test]
    fn conv_089a_every_command_in_the_guide_parses() {
        let guide = super::super::GUIDE;
        let mut commands = Vec::new();
        for line in guide.lines() {
            let line = line.trim();
            for part in line.split('`') {
                if let Some(rest) = part.strip_prefix("cs-convert ") {
                    commands.push(format!("cs-convert {rest}"));
                }
            }
        }
        assert!(commands.len() >= 8, "{commands:?}");
        for command in commands {
            let mut placeholder = false;
            let args: Vec<std::ffi::OsString> = words(&command)
                .into_iter()
                .map(|word| {
                    if word.starts_with('<') || word.ends_with('>') {
                        placeholder = true;
                        "/tmp/placeholder".into()
                    } else {
                        word.into()
                    }
                })
                .collect();
            let args = super::super::import::split(args);
            let parsed = <super::super::Cli as clap::Parser>::try_parse_from(args);
            assert!(
                parsed.is_ok() || placeholder && command.contains("support-zip"),
                "{command}: {}",
                parsed.err().map(|error| error.to_string()).unwrap_or_default()
            );
        }
    }

    /// Every code the guide's table names is one `scan` gives; the guide stays within 300 lines; the README links it;
    /// `guide` prints it; the other assistants' files import it and hold no rule of their own.
    #[test]
    fn conv_089a_the_guide_names_real_codes_and_is_linked() {
        let guide = std::fs::read_to_string(root().join("AGENTS.md")).unwrap();
        assert_eq!(guide, super::super::GUIDE);
        assert!(guide.lines().count() <= 300);
        let mut named = 0;
        for line in guide.lines().filter(|line| line.starts_with("| `")) {
            let code = line.split('`').nth(1).unwrap();
            assert!(
                super::CODES.contains(&code),
                "the guide names {code}, which scan never gives"
            );
            named += 1;
        }
        assert_eq!(named, 10, "the ten codes owners meet most");
        let readme = std::fs::read_to_string(root().join("README.md")).unwrap();
        assert!(readme.contains("(AGENTS.md)"));
        for file in ["CLAUDE.md", "GEMINI.md"] {
            assert_eq!(
                std::fs::read_to_string(root().join(file)).unwrap(),
                "@AGENTS.md\n",
                "{file}"
            );
        }
        let copilot = std::fs::read_to_string(root().join(".github/copilot-instructions.md")).unwrap();
        assert!(copilot.contains("AGENTS.md"));
    }
}
