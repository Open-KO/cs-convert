//! CONV-080: `cs-convert import`. One run converts the first client with the first server source exactly as `convert`
//! does, into `<out>/convert/`, and packs that package into a release in `<out>/store/` exactly as `cs-pack build` and
//! `cs-pack release --number 1` do, with the same realm, channel and release time. Every `convert` option is taken
//! unchanged. The run's steps are written to `<out>/import.log`.

use std::{
    collections::BTreeSet,
    ffi::{OsStr, OsString},
    fs,
    io::{IsTerminal, Write},
    num::NonZeroU64,
    path::{Path, PathBuf},
    time::UNIX_EPOCH,
};

use clap::{Args, Parser};
use cs_pack::time::OffsetDateTime;

use super::{
    Cli, Command, CommandResult,
    import_state::{self, Stage, State},
    pack::Release,
};
use crate::{plugin::Registry, writer::PACKAGE_NAME};

/// The options `import` takes itself, each with a value; every other argument is a `convert` option.
const OWN: [&str; 8] = [
    "--client",
    "--server",
    "--out",
    "--realm",
    "--channel",
    "--created",
    "--support-zip",
    "--support-cap",
];

/// The folder of the converted package and its report, in the output folder.
pub(crate) const CONVERT: &str = "convert";
/// The folder of the release store, in the output folder.
pub(crate) const STORE: &str = "store";
/// The run's log, in the output folder.
pub(crate) const LOG: &str = "import.log";
pub(crate) const INVENTORY: &str = "inventory.json";
pub(crate) const REPORT_HTML: &str = "report.html";

/// Whether to make the support ZIP (CONV-083).
#[derive(Clone, Copy, Debug, PartialEq, Eq, clap::ValueEnum)]
pub(crate) enum SupportZip {
    Ask,
    Yes,
    No,
}

#[derive(Args)]
pub(crate) struct ImportArgs {
    /// A client folder. Give it once per client: each is inventoried, and the first is converted.
    #[arg(long = "client", required = true, value_name = "DIR")]
    clients: Vec<PathBuf>,
    /// A server source: the CSV export's folder, a folder holding the database backup, or the backup (`.bak`) itself.
    /// Give it once per source: each is inventoried, and the first is converted.
    #[arg(long = "server", value_name = "DIR or .bak")]
    servers: Vec<PathBuf>,
    /// The output folder: `convert/`, `store/`, `import.log` and the reports go here.
    #[arg(long)]
    out: PathBuf,
    /// The release's realm.
    #[arg(long, default_value = "ko1534")]
    realm: String,
    /// The release's channel.
    #[arg(long, default_value = "live")]
    channel: String,
    /// The release time (RFC 3339). Without it, the newest modification time among the converted sources' files,
    /// so an unchanged input gives a byte-identical release.
    #[arg(long, value_name = "RFC 3339")]
    created: Option<String>,
    /// Whether to make the support ZIP when anything is unknown or failed (CONV-083).
    #[arg(long, value_enum)]
    support_zip: Option<SupportZip>,
    /// The most the support ZIP's files may take, in MB.
    #[arg(long, value_name = "MB", default_value_t = 50)]
    support_cap: u64,
    /// Every `convert` option, unchanged (`--all`, `--server-programs`, `--server-rates` and the rest). They may also
    /// be given among the options above.
    #[arg(last = true, value_name = "CONVERT OPTIONS")]
    convert: Vec<OsString>,
}

/// CONV-080: puts `import`'s own options first and every other argument after `--`, so a `convert` option may come
/// anywhere on the command line. `args` is the whole command line; another command's is returned as it is.
pub(crate) fn split(args: Vec<OsString>) -> Vec<OsString> {
    if args.get(1).map(OsString::as_os_str) != Some(OsStr::new("import")) {
        return args;
    }
    let mut args = args.into_iter();
    let mut own: Vec<OsString> = args.by_ref().take(2).collect();
    let mut rest = Vec::new();
    while let Some(arg) = args.next() {
        let text = arg.to_str().unwrap_or_default();
        if text == "--" {
            rest.extend(args.by_ref());
        } else if OWN.contains(&text) {
            own.push(arg);
            own.extend(args.next());
        } else if OWN.iter().any(|name| {
            text.strip_prefix(name)
                .is_some_and(|value| value.starts_with('='))
        }) || matches!(text, "-h" | "--help")
        {
            own.push(arg);
        } else {
            rest.push(arg);
        }
    }
    own.push("--".into());
    own.extend(rest);
    own
}

/// Runs `import`. Exit codes (CONV-080): 0 a release with everything known; 1 a release with unknown or failed parts;
/// 2 refused as `convert` refuses; 3 packing or the release failed.
///
/// CONV-087: `summary.json` is written last, whatever the outcome, once the output folder exists.
pub(crate) fn run(registry: &Registry, args: ImportArgs) -> CommandResult {
    let out = args.out.clone();
    let result = run_stages(registry, args);
    if out.is_dir() {
        let (code, message) = match &result {
            Ok(code) => (*code, None),
            Err((code, error)) => (*code, Some(error.to_string())),
        };
        if let Err(error) = super::summary::write(&out, code, message.as_deref()) {
            return Err((
                3,
                format!("{}: {error}", out.join(super::summary::SUMMARY).display()).into(),
            ));
        }
    }
    result
}

fn run_stages(registry: &Registry, args: ImportArgs) -> CommandResult {
    let mut log = Vec::new();
    let refused = |error: String| (2, error.into());
    fs::create_dir_all(&args.out).map_err(|error| refused(format!("{}: {error}", args.out.display())))?;
    let out =
        fs::canonicalize(&args.out).map_err(|error| refused(format!("{}: {error}", args.out.display())))?;
    for (role, sources) in [("client", &args.clients), ("server", &args.servers)] {
        for (number, source) in sources.iter().enumerate() {
            let source = fs::canonicalize(source)
                .map_err(|error| refused(format!("{}: {error}", source.display())))?;
            let folder = ko_formats::server_export::source_folder(&source);
            crate::writer::check_input_overlap(&out, &folder, role)
                .map_err(|error| refused(error.to_string()))?;
            let taken = if number == 0 { "converted" } else { "inventoried" };
            log.push(format!("{role}-{}: {} ({taken})", number + 1, source.display()));
        }
    }
    let realm = args
        .realm
        .parse()
        .map_err(|reason| refused(format!("--realm {:?}: {reason}", args.realm)))?;
    let channel = args
        .channel
        .parse()
        .map_err(|reason| refused(format!("--channel {:?}: {reason}", args.channel)))?;
    let created = match args.created.as_deref() {
        Some(text) => super::pack::created_time(Some(text)).map_err(refused)?,
        None => newest(args.clients.first().into_iter().chain(args.servers.first()))
            .map_err(|error| refused(format!("the release time: {error}")))?,
    };
    log.push(format!(
        "release: realm {}, channel {}, number 1, created {}",
        args.realm,
        args.channel,
        rfc3339(created)
    ));

    // CONV-080: the stages finished by an earlier run into this folder, kept while their inputs are unchanged.
    let mut state = State::load(&out);
    let folder_listing = |source: &PathBuf| {
        fs::canonicalize(source)
            .and_then(|source| import_state::listing(&ko_formats::server_export::source_folder(&source)))
            .map_err(|error| refused(format!("{}: {error}", source.display())))
    };
    let mut convert_inputs = vec![folder_listing(&args.clients[0])?];
    if let Some(server) = args.servers.first() {
        convert_inputs.push(folder_listing(server)?);
    }
    convert_inputs.extend(
        import_state::option_listings(&args.convert)
            .map_err(|error| refused(format!("a convert option's folder: {error}")))?,
    );
    let convert_text: Vec<String> = args
        .convert
        .iter()
        .map(|arg| arg.to_string_lossy().into_owned())
        .collect();
    let convert_key = import_state::key("convert", "", &convert_text, &convert_inputs);

    // The conversion: `convert` itself, with the first client and server and every `convert` option.
    let converted_out = out.join(CONVERT);
    let kept = state
        .kept("convert", &convert_key)
        .filter(|_| converted_out.join(crate::writer::REPORT).is_file())
        .cloned();
    let converted = match kept {
        Some(stage) => {
            log.push(format!("convert: unchanged since the last run, kept {CONVERT}/"));
            (stage.code, stage.wrote_package)
        }
        None => {
            state.redo(&out, "convert");
            super::progress::stage("convert");
            let converted = convert_stage(registry, &args, &converted_out, &mut log, &out)?;
            state.finish(
                &out,
                Stage {
                    stage: "convert".into(),
                    key: convert_key.clone(),
                    inputs: convert_inputs,
                    code: converted.0,
                    wrote_package: converted.1,
                },
            );
            converted
        }
    };
    let (convert_code, wrote_package) = converted;

    // CONV-081: every source inventoried, with the conversion's outcome for the sources it took.
    let mut scan_inputs = Vec::new();
    for source in args.clients.iter().chain(&args.servers) {
        scan_inputs.push(folder_listing(source)?);
    }
    let report_bytes = fs::read(converted_out.join(crate::writer::REPORT)).unwrap_or_default();
    let scan_key = import_state::key(
        "scan",
        &convert_key,
        &[import_state::listing_hash(&report_bytes)],
        &scan_inputs,
    );
    let not_known = if state.kept("scan", &scan_key).is_some()
        && out.join(INVENTORY).is_file()
        && out.join(REPORT_HTML).is_file()
    {
        log.push(format!(
            "inventory: unchanged since the last run, kept {INVENTORY} and {REPORT_HTML}"
        ));
        not_known_of(&out.join(INVENTORY))
    } else {
        state.redo(&out, "scan");
        super::progress::stage("scan");
        let not_known = scan_stage(registry, &args, &report_bytes, &out, &mut log);
        state.finish(
            &out,
            Stage {
                stage: "scan".into(),
                key: scan_key.clone(),
                inputs: scan_inputs,
                code: 0,
                wrote_package: false,
            },
        );
        not_known
    };
    if !wrote_package {
        log.push(
            "pack: not packed, the conversion stopped before writing a package (see convert/report.json)"
                .into(),
        );
        write_log(&out, &log);
        return Ok(1);
    }

    // The release: `cs-pack build`, then `cs-pack release --number 1`, into an empty store.
    let pack_key = import_state::key(
        "pack",
        &convert_key,
        &[args.realm.clone(), args.channel.clone(), rfc3339(created)],
        &[],
    );
    let store_kept = state.kept("pack", &pack_key).is_some()
        && fs::read_dir(out.join(STORE)).is_ok_and(|mut entries| entries.next().is_some());
    if store_kept {
        log.push(format!("pack: unchanged since the last run, kept {STORE}/"));
    } else {
        state.redo(&out, "pack");
        super::progress::stage("pack");
        let _ = fs::remove_dir_all(out.join(STORE));
    }
    let release = Release {
        realm,
        channel,
        number: NonZeroU64::MIN,
        created,
    };
    let mut warnings = Vec::new();
    let packed = if store_kept {
        None
    } else {
        Some(release.pack_folder(
            &converted_out.join(PACKAGE_NAME),
            &out.join(STORE),
            None,
            &mut warnings,
        ))
    };
    for warning in String::from_utf8_lossy(&warnings).lines() {
        log.push(format!("pack: {warning}"));
    }
    match packed {
        None => {}
        Some(Ok(report)) => {
            // `/` between its parts on every system, as in the rest of the log.
            log.push(format!(
                "pack: release {} into {STORE}/",
                ko_formats::paths::slash(
                    report
                        .release_file
                        .strip_prefix(&out)
                        .unwrap_or(&report.release_file)
                )
            ));
            state.finish(
                &out,
                Stage {
                    stage: "pack".into(),
                    key: pack_key,
                    inputs: Vec::new(),
                    code: 0,
                    wrote_package: false,
                },
            );
        }
        Some(Err(error)) => {
            log.push(format!("pack: failed: {error}"));
            // CONV-065 (Q-2216): a later client's package need not pack: its report names the refusal, and the
            // support ZIP is offered as for any run that misses something; it still exits 3.
            let Some(named) = name_not_packable(&report_bytes, &out, &error.to_string()) else {
                write_log(&out, &log);
                return Err((3, format!("packing: {error}").into()));
            };
            log.push(format!("pack: {named}"));
            offer_support(&args, &out, &mut log);
            write_log(&out, &log);
            return Err((3, format!("packing: {named}").into()));
        }
    }
    let unknown = unknown_parts(&converted_out);
    let code = u8::from(convert_code != 0 || unknown > 0 || !not_known.is_empty());
    log.push(format!("unknown parts: {unknown}"));
    if !not_known.is_empty() {
        log.push(format!(
            "inventory: has {} parts",
            not_known.into_iter().collect::<Vec<_>>().join(", ")
        ));
    }
    log.push(format!("exit {code}"));
    if code != 0 {
        offer_support(&args, &out, &mut log);
    }
    write_log(&out, &log);
    Ok(code)
}

/// CONV-083: the support ZIP, offered when anything is unknown or failed: asked on a terminal by default.
fn offer_support(args: &ImportArgs, out: &Path, log: &mut Vec<String>) {
    let choice = args.support_zip.unwrap_or(if std::io::stdin().is_terminal() {
        SupportZip::Ask
    } else {
        SupportZip::No
    });
    if choice == SupportZip::No {
        log.push("support: not made (`cs-convert support-zip <out> --yes` makes it)".into());
    } else {
        // The ZIP carries the log as it stands, without its support lines.
        write_log(out, log);
        match super::support_zip::make(out, args.support_cap, choice == SupportZip::Yes) {
            Ok((lines, _)) => log.extend(lines),
            Err(error) => log.push(format!("support: not made: {error}")),
        }
    }
}

/// CONV-065 (Q-2216): when the conversion's `report` detected a later version without rules of its own, the pack's
/// `refusal` named as a later client's, written into the report in `out`; `None` for any other client.
fn name_not_packable(report: &[u8], out: &Path, refusal: &str) -> Option<String> {
    let later = serde_json::from_slice::<serde_json::Value>(report).is_ok_and(|report| {
        report["versions"]["client_detected"]
            .as_str()
            .is_some_and(crate::version::later_without_rules)
    });
    if !later {
        return None;
    }
    let path = out.join(REPORT_HTML);
    if let Ok(html) = fs::read_to_string(&path) {
        let _ = fs::write(&path, super::report_html::with_not_packable(&html, refusal));
    }
    Some(format!("{}: {refusal}", super::report_html::NOT_YET_PACKABLE))
}

/// The conversion stage: `convert` into an emptied `converted_out`. Returns its exit code and whether it wrote a
/// package.
fn convert_stage(
    registry: &Registry,
    args: &ImportArgs,
    converted_out: &Path,
    log: &mut Vec<String>,
    out: &Path,
) -> Result<(u8, bool), super::CommandError> {
    let refused = |error: String| (2, error.into());
    let _ = fs::remove_dir_all(converted_out);
    let converted_out = converted_out.to_path_buf();
    let mut convert: Vec<OsString> = vec!["cs-convert".into(), "convert".into(), "--client".into()];
    convert.push(args.clients[0].clone().into());
    if let Some(server) = args.servers.first() {
        convert.extend(["--server".into(), server.clone().into()]);
    }
    convert.extend(["--out".into(), converted_out.clone().into()]);
    convert.extend(args.convert.iter().cloned());
    let Command::Convert(convert_args) = Cli::try_parse_from(convert)
        .map_err(|error| refused(error.to_string()))?
        .command
    else {
        unreachable!("the arguments name the convert command");
    };
    let converted = match super::convert_package(registry, *convert_args) {
        Ok(converted) => converted,
        Err(error) => {
            log.push(format!("convert: refused or stopped: {}", error.1));
            write_log(out, log);
            return Err(error);
        }
    };
    log.push(format!("convert: exit {} into {CONVERT}/", converted.code));
    Ok((converted.code, converted.wrote_package))
}

/// The scan stage (CONV-081, CONV-082): every source scanned and inventoried with the conversion's `report`, into
/// `inventory.json` and `report.html`. Returns the statuses that make the exit code 1.
fn scan_stage(
    registry: &Registry,
    args: &ImportArgs,
    report: &[u8],
    out: &Path,
    log: &mut Vec<String>,
) -> BTreeSet<&'static str> {
    let report = serde_json::from_slice::<serde_json::Value>(report).ok();
    match super::inventory::build(registry, &args.clients, &args.servers, report.as_ref()) {
        Ok((inventory, scans)) => {
            let written = fs::write(out.join(INVENTORY), inventory.to_json());
            log.push(match written {
                Ok(()) => format!(
                    "inventory: {} source(s), {} file(s), {} table(s) into {INVENTORY}",
                    inventory.sources.len(),
                    inventory.files.len(),
                    inventory.tables.len()
                ),
                Err(error) => format!("inventory: not written: {error}"),
            });
            // CONV-082: the report for people, from the inventory and the features the converted sources carry.
            let features = super::report_html::features(
                &scans,
                Some("client-1"),
                (!args.servers.is_empty()).then_some("server-1"),
            );
            let html = super::report_html::render(&inventory, &features, None);
            log.push(match fs::write(out.join(REPORT_HTML), html) {
                Ok(()) => format!("report: {REPORT_HTML}"),
                Err(error) => format!("report: not written: {error}"),
            });
            inventory.not_known()
        }
        Err(error) => {
            log.push(format!("inventory: the scan stopped: {error}"));
            Default::default()
        }
    }
}

/// The statuses of an earlier run's `inventory.json` that make the exit code 1.
fn not_known_of(path: &Path) -> BTreeSet<&'static str> {
    let Ok(inventory) = fs::read(path).map(|bytes| serde_json::from_slice::<serde_json::Value>(&bytes))
    else {
        return BTreeSet::new();
    };
    let Ok(inventory) = inventory else {
        return BTreeSet::new();
    };
    ["files", "tables"]
        .into_iter()
        .flat_map(|list| inventory[list].as_array().cloned().unwrap_or_default())
        .filter_map(|entry| match entry["status"].as_str() {
            Some("unknown") => Some("unknown"),
            Some("damaged") => Some("damaged"),
            Some("failed") => Some("failed"),
            _ => None,
        })
        .collect()
}

/// The files the conversion's report lists as unknown: a later client's refused files (CONV-065) and the server
/// source's unlisted files (SVD-105).
fn unknown_parts(converted: &Path) -> usize {
    let Ok(bytes) = fs::read(converted.join(crate::writer::REPORT)) else {
        return 0;
    };
    let Ok(report) = serde_json::from_slice::<serde_json::Value>(&bytes) else {
        return 0;
    };
    let count = |list: &serde_json::Value| list.as_array().map_or(0, Vec::len);
    count(&report["unknown_files"]) + count(&report["server"]["unknown_files"])
}

/// CONV-080: the newest modification time among the regular files of `sources` (a server source named as its backup
/// file is its folder), in whole seconds; symbolic links are not followed.
fn newest<'a>(sources: impl Iterator<Item = &'a PathBuf>) -> std::io::Result<OffsetDateTime> {
    let mut newest = UNIX_EPOCH;
    let mut pending: Vec<PathBuf> = sources
        .map(|source| ko_formats::server_export::source_folder(source))
        .collect();
    while let Some(dir) = pending.pop() {
        for entry in fs::read_dir(&dir)? {
            let entry = entry?;
            let kind = entry.file_type()?;
            if kind.is_dir() {
                pending.push(entry.path());
            } else if kind.is_file() {
                newest = newest.max(entry.metadata()?.modified()?);
            }
        }
    }
    let seconds = newest
        .duration_since(UNIX_EPOCH)
        .map_or(0, |since| since.as_secs());
    OffsetDateTime::from_unix_timestamp(i64::try_from(seconds).unwrap_or(i64::MAX))
        .map_err(std::io::Error::other)
}

fn rfc3339(time: OffsetDateTime) -> String {
    time.format(&cs_pack::time::format_description::well_known::Rfc3339)
        .unwrap_or_default()
}

/// Writes the run's log, one step per line; a log that cannot be written is not an error of the run.
fn write_log(out: &Path, log: &[String]) {
    if let Ok(mut file) = fs::File::create(out.join(LOG)) {
        for line in log {
            let _ = writeln!(file, "{line}");
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// CONV-080: `import`'s own options go first and every other argument after `--`, in its order.
    /// CONV-065 (Q-2216): a later client's pack refusal is named "later client, not yet packable (Steam-era
    /// milestone)" in its report, before the support section, once; a 1534 client's is not.
    #[test]
    fn conv_065_q_2216_a_later_clients_pack_refusal_is_named() {
        let out = tempfile::tempdir().unwrap();
        let html = "<h1>Import</h1>\n<h2>Support</h2>\n<p>none</p>\n</body>\n</html>\n";
        let report = |version: &str| format!(r#"{{"versions":{{"client_detected":"{version}"}}}}"#);
        let refusal = "profile not loaded: tables/forms.cstbl: key `5.nation`: unknown nation ID";
        fs::write(out.path().join(REPORT_HTML), html).unwrap();
        assert_eq!(
            name_not_packable(report("ko1534").as_bytes(), out.path(), refusal),
            None
        );
        assert_eq!(fs::read_to_string(out.path().join(REPORT_HTML)).unwrap(), html);
        for _ in 0..2 {
            let named = name_not_packable(report("ko1705").as_bytes(), out.path(), refusal).unwrap();
            assert_eq!(
                named,
                format!("later client, not yet packable (Steam-era milestone): {refusal}")
            );
        }
        let written = fs::read_to_string(out.path().join(REPORT_HTML)).unwrap();
        assert_eq!(
            written.matches("not yet packable (Steam-era milestone)").count(),
            1,
            "{written}"
        );
        let section = written.find("<h2>Not yet packable</h2>").unwrap();
        assert!(section < written.find("<h2>Support</h2>").unwrap(), "{written}");
        assert!(written.contains("<code>profile not loaded: tables/forms.cstbl: key `5.nation`"));
        // The support section, rewritten once the ZIP is made, keeps it.
        let supported = crate::cli::report_html::with_support(&written, None);
        assert!(supported.contains("<h2>Not yet packable</h2>"));
    }

    /// The synthetic sources of an `import`: a bare client (the program alone), a second one that is only
    /// inventoried, and an export (SVD-100); with `stray`, a file in the export that is none of its tables, which
    /// SVD-105 lists as unknown.
    fn sources(root: &Path, stray: bool) -> (PathBuf, PathBuf, PathBuf) {
        let (client, second, server) = (root.join("client"), root.join("second"), root.join("server"));
        crate::test_support::write_program(&client);
        crate::test_support::write_program(&second);
        crate::studio::tests::export(&server, &[], &[], &[]);
        if stray {
            fs::write(server.join("notes.txt"), "not a table").unwrap();
        }
        (client, second, server)
    }

    /// Runs `import` of `client` (then `second`) with `server` into `out`; returns its exit code and log.
    fn import(sources: &(PathBuf, PathBuf, PathBuf), out: &Path, support_zip: &str) -> (u8, String) {
        let (client, second, server) = sources;
        let args = ["cs-convert", "import", "--client"]
            .map(OsString::from)
            .into_iter()
            .chain([
                client.clone().into_os_string(),
                "--client".into(),
                second.clone().into_os_string(),
            ])
            .chain(["--server".into(), server.clone().into_os_string()])
            .chain(["--out".into(), out.as_os_str().to_owned()])
            .chain(["--created", "2026-01-02T03:04:05Z", "--support-zip", support_zip].map(Into::into));
        let (mut stdout, mut stderr) = (Vec::new(), Vec::new());
        let code = crate::cli::run(&crate::test_support::registry(), args, &mut stdout, &mut stderr);
        let log = fs::read_to_string(out.join(LOG)).unwrap_or_default();
        assert!(
            stderr.is_empty() || code != 0,
            "{}",
            String::from_utf8_lossy(&stderr)
        );
        (code, log)
    }

    fn lines(log: &str) -> Vec<&str> {
        log.lines()
            .filter(|line| !line.starts_with("pack: warning"))
            .collect()
    }

    /// CONV-080 to CONV-083: `import` logs each stage. The first client is converted and the second inventoried; the
    /// release time is the one given; convert, scan and pack each run once and are kept while their inputs and outputs
    /// stand, and run again when an output is gone; the exit code is 0 with nothing unknown, and the kept inventory's
    /// statuses decide it on a rerun; no support ZIP is made for a run that misses nothing.
    #[test]
    fn conv_080_import_runs_and_keeps_its_stages() {
        let temp = tempfile::tempdir().unwrap();
        let sources = sources(temp.path(), false);
        let out = temp.path().join("out");
        let (code, log) = import(&sources, &out, "yes");
        let first = lines(&log);
        assert_eq!(code, 0, "{log}");
        assert!(
            first[0].starts_with("client-1: ") && first[0].ends_with(" (converted)"),
            "{log}"
        );
        assert!(
            first[1].starts_with("client-2: ") && first[1].ends_with(" (inventoried)"),
            "{log}"
        );
        assert!(
            first[2].starts_with("server-1: ") && first[2].ends_with(" (converted)"),
            "{log}"
        );
        assert_eq!(
            first[3],
            "release: realm ko1534, channel live, number 1, created 2026-01-02T03:04:05Z"
        );
        assert_eq!(first[4], "convert: exit 0 into convert/");
        assert!(
            first[5].starts_with("inventory: 3 source(s), ") && first[5].ends_with(" into inventory.json")
        );
        assert_eq!(first[6], "report: report.html");
        assert_eq!(first[7], "pack: release store/channels/live.release into store/");
        assert_eq!(first[8..], ["unknown parts: 0", "exit 0"], "{log}");
        for file in [INVENTORY, REPORT_HTML, LOG] {
            assert!(out.join(file).is_file(), "{file}");
        }
        assert!(out.join(CONVERT).join(crate::writer::REPORT).is_file());
        // CONV-087: the summary, written last.
        let summary: serde_json::Value =
            serde_json::from_slice(&fs::read(out.join(super::super::summary::SUMMARY)).unwrap()).unwrap();
        assert_eq!(summary["exit"]["code"], 0);
        assert_eq!(summary["next"][0]["command"][0], "cs-playtest");
        // The report's features are judged with the server source's (CONV-082): the report written is the one the
        // inventory and both sources' features give, which differs from the one without the server's.
        let html = fs::read_to_string(out.join(REPORT_HTML)).unwrap();
        let report: serde_json::Value =
            serde_json::from_slice(&fs::read(out.join(CONVERT).join(crate::writer::REPORT)).unwrap())
                .unwrap();
        let (client, second, server) = &sources;
        let (inventory, scans) = super::super::inventory::build(
            &crate::test_support::registry(),
            &[client.clone(), second.clone()],
            std::slice::from_ref(server),
            Some(&report),
        )
        .unwrap();
        let rendered = |server: Option<&str>| {
            super::super::report_html::render(
                &inventory,
                &super::super::report_html::features(&scans, Some("client-1"), server),
                None,
            )
        };
        assert_ne!(rendered(Some("server-1")), rendered(None));
        assert_eq!(html, rendered(Some("server-1")));
        assert!(
            !fs::read_dir(&out)
                .unwrap()
                .any(|entry| { entry.unwrap().file_name().to_string_lossy().ends_with(".zip") })
        );

        // Unchanged inputs: every stage is kept.
        let (code, log) = import(&sources, &out, "no");
        assert_eq!(code, 0, "{log}");
        let kept = lines(&log);
        assert_eq!(kept[4], "convert: unchanged since the last run, kept convert/");
        assert_eq!(
            kept[5],
            "inventory: unchanged since the last run, kept inventory.json and report.html"
        );
        assert_eq!(kept[6], "pack: unchanged since the last run, kept store/");

        // An output gone: its stage runs again. The store alone, then the report.
        fs::remove_dir_all(out.join(STORE)).unwrap();
        let (_, log) = import(&sources, &out, "no");
        let again = lines(&log);
        assert_eq!(
            again[5],
            "inventory: unchanged since the last run, kept inventory.json and report.html"
        );
        assert_eq!(
            again[6], "pack: release store/channels/live.release into store/",
            "{log}"
        );
        fs::remove_file(out.join(REPORT_HTML)).unwrap();
        let (_, log) = import(&sources, &out, "no");
        let again = lines(&log);
        assert!(again[5].starts_with("inventory: 3 source(s), "), "{log}");

        // A kept inventory whose statuses say a file is unknown, damaged or failed makes the exit code 1 and names them.
        let mut inventory: serde_json::Value =
            serde_json::from_slice(&fs::read(out.join(INVENTORY)).unwrap()).unwrap();
        for (file, status) in inventory["files"]
            .as_array_mut()
            .unwrap()
            .iter_mut()
            .zip(["unknown", "damaged", "failed"])
        {
            file["status"] = status.into();
        }
        fs::write(out.join(INVENTORY), inventory.to_string()).unwrap();
        let (code, log) = import(&sources, &out, "no");
        assert_eq!(code, 1, "{log}");
        assert!(
            lines(&log).contains(&"inventory: has damaged, failed, unknown parts"),
            "{log}"
        );
        assert!(lines(&log).contains(&"support: not made (`cs-convert support-zip <out> --yes` makes it)"));
    }

    /// CONV-080, CONV-083 (SVD-105): a server source's file of no table is an unknown part: the exit code is 1, the
    /// log names it, and with `--support-zip yes` the ZIP is made. A rerun whose kept inventory no longer lists it
    /// still counts the conversion's unknown part.
    #[test]
    fn conv_080_conv_083_an_unknown_part_exits_1_with_the_support_zip() {
        let temp = tempfile::tempdir().unwrap();
        let sources = sources(temp.path(), true);
        let out = temp.path().join("out");
        let (code, log) = import(&sources, &out, "yes");
        assert_eq!(code, 1, "{log}");
        let all = lines(&log);
        assert!(all.contains(&"unknown parts: 1"), "{log}");
        assert!(all.contains(&"inventory: has unknown parts"), "{log}");
        assert!(all.contains(&"exit 1"), "{log}");
        assert!(
            all.iter()
                .any(|line| line.starts_with("support: crescentsiege-support-")),
            "{log}"
        );
        assert!(
            fs::read_dir(&out)
                .unwrap()
                .any(|entry| { entry.unwrap().file_name().to_string_lossy().ends_with(".zip") })
        );

        let mut inventory: serde_json::Value =
            serde_json::from_slice(&fs::read(out.join(INVENTORY)).unwrap()).unwrap();
        for file in inventory["files"].as_array_mut().unwrap() {
            file["status"] = "unused".into();
        }
        fs::write(out.join(INVENTORY), inventory.to_string()).unwrap();
        let (code, log) = import(&sources, &out, "no");
        assert_eq!(code, 1, "{log}");
        assert!(lines(&log).contains(&"unknown parts: 1"), "{log}");
        assert!(!log.contains("inventory: has"), "{log}");
    }

    /// The conversion's unknown parts: its own unknown files and its server source's, added up; none without a report.
    #[test]
    fn conv_080_unknown_parts_count_both_lists() {
        let temp = tempfile::tempdir().unwrap();
        assert_eq!(unknown_parts(temp.path()), 0);
        fs::write(
            temp.path().join(crate::writer::REPORT),
            r#"{"unknown_files": [{"file": "a"}], "server": {"unknown_files": ["b", "c"]}}"#,
        )
        .unwrap();
        assert_eq!(unknown_parts(temp.path()), 3);
    }

    #[test]
    fn conv_080_convert_options_may_come_anywhere() {
        let args = |line: &str| -> Vec<OsString> { line.split(' ').map(Into::into).collect() };
        assert_eq!(
            split(args(
                "cs-convert import --all --client c --server-programs p --server=s --out o --strict"
            )),
            args("cs-convert import --client c --server=s --out o -- --all --server-programs p --strict")
        );
        assert_eq!(
            split(args("cs-convert import --client c -- --out x")),
            args("cs-convert import --client c -- --out x")
        );
        assert_eq!(
            split(args("cs-convert convert --client c")),
            args("cs-convert convert --client c")
        );
    }
}
