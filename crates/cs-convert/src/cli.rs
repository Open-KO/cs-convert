//! CLI entry point shared by the executable and tests with a synthetic registry.

use std::{
    collections::BTreeSet,
    ffi::OsString,
    fs,
    io::{Read, Write},
    num::{NonZeroU64, NonZeroUsize},
    path::{Path, PathBuf},
};

pub mod audio;
mod bak;
mod character;
pub(crate) mod effects;
mod import;
mod import_state;
mod inventory;
pub(crate) mod pack;
pub mod progress;
mod report_html;
mod scan;
mod server_maps;
pub(crate) mod settings;
#[path = "kinds/sound.rs"]
pub(crate) mod sound;
#[path = "sound_table.rs"]
pub(crate) mod sound_table;
mod summary;
mod support_zip;
mod triage;
mod zones;

use clap::{ArgAction, Args, CommandFactory, Parser, Subcommand, ValueHint, error::ErrorKind};

use crate::{
    index::{ClientIndex, extension, fold, open_data_file},
    pipeline,
    plugin::{FormatResult, Registry},
    report::{Continuance, RunOptions, ScrollResurrection},
    verify, writer,
};

mod terrain;
mod ui;

#[derive(Parser)]
#[command(
    name = "cs-convert",
    version,
    about,
    after_help = "An AI assistant using cs-convert: `cs-convert guide` prints its guide (AGENTS.md)."
)]
struct Cli {
    #[command(subcommand)]
    command: Command,
}

#[derive(Subcommand)]
enum Command {
    /// Convert a read-only client tree to a folder package.
    Convert(Box<ConvertArgs>),
    /// Convert what a recipe chooses: the same output as `convert` with the recipe's folders and options.
    Build(BuildArgs),
    /// Convert the first client with the first server source and pack a release of it, in one run (CONV-080):
    /// `convert/` is exactly what `convert` writes, and `store/` what `cs-pack build` and `cs-pack release` write.
    Import(import::ImportArgs),
    /// Make the support ZIP of an earlier `import`'s output folder (CONV-083): its reports, the backup's schema and
    /// the unknown, damaged and failed files, never a database, settings, log or credentials file. It lists the
    /// contents and asks, unless given `--yes`.
    SupportZip(support_zip::SupportZipArgs),
    /// Say what a folder of mixed files holds (CONV-085): clients, server backups and exports, maps, scripts, programs
    /// and archives, with their versions, how well they fit, and complete commands to run. It only reads: it runs,
    /// changes and unpacks nothing.
    Scan(scan::ScanArgs),
    /// Print the guide for AI assistants using cs-convert (CONV-089): the same text as `AGENTS.md`.
    Guide,
    /// Say what a code in `scan`, `inventory.json`, `report.json` or `summary.json` means (CONV-086).
    Explain(ExplainArgs),
    /// Triage support ZIPs (CONV-084): key each unknown, damaged or failed file by kind, format signature and reason,
    /// and draft an issue for each key not seen before, with at most 64 header bytes of any file. Nothing leaves the
    /// machine without `--open`. `triage fixture` writes a synthetic file of an entry's kind for the test corpus.
    Triage(triage::TriageArgs),
    /// Open the import studio window: add client folders and server sources, scan them, browse the index and the
    /// features, choose a source per layer, preview, and save, load or build a recipe. Nothing is written into a
    /// source.
    Studio(StudioArgs),
    /// Dress a player character from a look saved by the studio's Character tab and export it as a glTF binary
    /// (`.glb`), as the tab's Export does.
    Character(character::CharacterArgs),
    /// Print the parsed contents of one file as JSON.
    Inspect { file: PathBuf },
    /// Verify numeric equivalence against a converted package.
    Verify {
        #[arg(long)]
        client: PathBuf,
        #[arg(long)]
        out: PathBuf,
    },
    /// Translate stock options into a reference-capture settings table.
    Settings(settings::SettingsArgs),
    /// Diagnostic: describe a SQL Server backup from its container and catalog, without decoding any record.
    #[command(subcommand, hide = true)]
    Bak(bak::BakCommand),
}

#[derive(Args)]
struct BuildArgs {
    /// The recipe file (TOML).
    recipe: PathBuf,
    /// Also pack the converted package into a release, as `cs-pack build` and `cs-pack release` do: the realm,
    /// channel and package of the recipe's [output], into the release store `store` in the output folder. Nothing is
    /// packed when a file failed to convert.
    #[arg(long)]
    pack: bool,
    /// The release number, with --pack.
    #[arg(long, requires = "pack", default_value = "1", value_name = "N")]
    number: NonZeroU64,
    /// The release time in RFC 3339, with --pack, for example 2026-12-13T00:00:00Z. Defaults to
    /// SOURCE_DATE_EPOCH (Unix seconds).
    #[arg(long, requires = "pack", value_name = "TIME")]
    created: Option<String>,
}

#[derive(Args)]
struct StudioArgs {
    /// The studio's folder: its scan cache, recipes and temporary previews. Defaults to a folder in your user data
    /// folder.
    #[arg(long, value_name = "DIR")]
    workspace: Option<PathBuf>,
    /// A client folder to add and scan at start. Repeat to add more.
    #[arg(long, value_name = "DIR")]
    client: Vec<PathBuf>,
    /// A server source to add and scan at start: a CSV export folder, or a full database backup (.bak) or the
    /// folder holding one. Repeat to add more.
    #[arg(long, value_name = "DIR|FILE")]
    server: Vec<PathBuf>,
}

#[derive(Args)]
struct ConvertArgs {
    /// A studio preview's per-entry scope (CONV-056); not on the command line.
    #[arg(skip)]
    scope: Option<crate::pipeline::Scope>,
    /// A studio preview's cancel flag (CONV-050); not on the command line.
    #[arg(skip)]
    sharing: crate::sharing::Sharing,
    #[arg(long)]
    client: PathBuf,
    #[arg(long)]
    server: Option<PathBuf>,
    #[arg(long, requires = "server")]
    server_choices: Option<PathBuf>,
    /// Read the client as this version instead of the version its files show (CONV-060).
    #[arg(long, value_enum, value_name = "VERSION")]
    client_version: Option<crate::version::ClientVersion>,
    /// Read the client's tailed tables with this language tail (such as `_en`, or `none` for no tail) instead of
    /// the tail of its `UIs` table (CONV-060).
    #[arg(long, value_parser = parse_tail, value_name = "TAIL")]
    client_tail: Option<String>,
    /// Take the front end's windows from this client instead (its look, CONV-072): a ko1298 client over a ko1534
    /// base, or a ko1534 client under a later (26xx) base.
    #[arg(long, value_name = "DIR", conflicts_with = "only")]
    front_end_client: Option<PathBuf>,
    /// Take the HUD's and every other window from this client instead (its look, CONV-072): a ko1298 client over a
    /// ko1534 base, or a ko1534 client under a later (26xx) base, for the windows that keep the 1534 layout.
    #[arg(long, value_name = "DIR", conflicts_with = "only")]
    hud_client: Option<PathBuf>,
    /// Read the quest tables, as one set, from this ko1534 client (CONV-076), or from none (`none`), when the base is
    /// a later client over ko1534 server data. By default they are read from the `--hud-client` folder when that is
    /// a ko1534 client.
    #[arg(long, value_name = "DIR|none", conflicts_with = "only")]
    quest_client: Option<PathBuf>,
    /// Read the server data as this version instead of the version its schema shows (CONV-060).
    #[arg(long, value_enum, requires = "server", value_name = "VERSION")]
    server_version: Option<crate::version::ClientVersion>,
    /// The realm owner's rates file (SVD-117): experience per template, replacing MAP-252's.
    #[arg(long, requires = "server")]
    server_rates: Option<PathBuf>,
    /// Another server source of the same client version (an export or backup folder with its maps and `ZONE_INFO`)
    /// to take the maps the server source lacks from (SVD-145).
    #[arg(long, requires = "server", value_name = "DIR")]
    server_maps: Option<PathBuf>,
    /// A folder of Lua quest scripts, one per NPC (MAP-909): read and evaluated, never run.
    #[arg(long, requires = "server", value_name = "DIR")]
    quest_scripts: Option<PathBuf>,
    #[arg(long, value_enum, default_value = "peaceful")]
    npc_hostility: crate::server::NpcHostility,
    /// Convert random journal rewards to a choice, or omit them.
    #[arg(long, value_enum, default_value = "pick")]
    quest_random_rewards: crate::server::quests::RandomRewards,
    /// Use entry 1100 for councillors spawned in the three war zones.
    #[arg(long, requires = "server")]
    councillor_entry: bool,
    /// Forbid PvP in the neutral town (MAP-631).
    #[arg(long, requires = "server")]
    ko_neutral_town: bool,
    /// Enable familiar and guard systems (KOP-260).
    #[arg(long, requires = "server", default_value_t = true, action = clap::ArgAction::Set)]
    ko_familiars_enabled: bool,
    /// Select the stock guard-command window presentation when supported.
    #[arg(long, requires = "server")]
    ko_familiars_stock_command_window: bool,
    /// Stock or converted NPC template IDs that open the preview (KOP-312).
    #[arg(long, requires = "server", value_delimiter = ',')]
    ko_preview_npcs: Vec<u32>,
    /// Stock or converted NPC template IDs that open the fortune draw (KOP-317).
    #[arg(long, requires = "server", value_delimiter = ',', num_args = 0..=1, default_value = "19005")]
    ko_fortune_npcs: Vec<u32>,
    /// Charge a disguise opener before showing its form choices (KOP-310).
    #[arg(long, requires = "server")]
    ko_disguise_consume_opener: bool,
    /// Category-shop rental lifetime in hours (KOP-283).
    #[arg(long, requires = "server", default_value_t = 24, value_parser = clap::value_parser!(u16).range(1..=8760))]
    ko_rental_beginner_hours: u16,
    #[arg(long)]
    out: PathBuf,
    #[arg(long)]
    jobs: Option<NonZeroUsize>,
    /// Emit assets for these stock kinds, separated by commas.
    #[arg(long, value_delimiter = ',')]
    only: Vec<String>,
    /// Read every registered data file, including files unreachable from roots.
    #[arg(long)]
    all: bool,
    /// Stop on the first file failure and publish only the report.
    #[arg(long)]
    strict: bool,
    /// Write no effect row for the resurrection scrolls, as the stock server (MAP-515).
    #[arg(long, value_enum)]
    ko_scroll_resurrection: Option<ScrollResurrection>,
    /// Write the continuance skills without their extension (MAP-537).
    #[arg(long, value_enum)]
    ko_continuance: Option<Continuance>,
    #[arg(long)]
    ko_pvp_everywhere: bool,
    /// The realm owner's blocked character-name words: `[[row]]` tables, each with one `word`.
    #[arg(long, value_name = "FILE")]
    name_filter: Option<PathBuf>,
    /// A folder holding the user's server programs, read for the game's own wording of the server's texts.
    #[arg(long, value_name = "DIR")]
    server_programs: Option<PathBuf>,
}

/// The `convert` options a recipe gives in its own sections, not in `[options]` (CONV-057).
const RECIPE_SECTIONS: [&str; 6] = [
    "client",
    "server",
    "out",
    "only",
    "front-end-client",
    "hud-client",
];

/// What a `convert` option takes on the command line.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum Takes {
    /// Nothing: given or not.
    Switch,
    /// One value.
    Value,
    /// A value each time it is given; `empty` when it may be given with none.
    Values { empty: bool },
}

/// One `convert` option a recipe's `[options]` may name (CONV-057).
#[derive(Clone, Debug, PartialEq, Eq)]
pub(crate) struct RecipeOption {
    /// The option's name without the leading `--`.
    pub(crate) name: String,
    pub(crate) takes: Takes,
    /// Whether its values are paths, which a recipe gives relative to its own folder.
    pub(crate) path: bool,
}

/// CONV-057: every `convert` option but `--client`, `--server`, `--out` and `--only`, read from `convert`'s own
/// definition so that a recipe takes exactly what `convert` takes.
pub(crate) fn recipe_options() -> Vec<RecipeOption> {
    let mut command = Cli::command();
    command.build();
    let convert = command.find_subcommand("convert").expect("convert is a command");
    convert
        .get_arguments()
        .filter(|arg| {
            matches!(
                arg.get_action(),
                ArgAction::Set | ArgAction::Append | ArgAction::SetTrue
            )
        })
        .filter_map(|arg| {
            let name = arg.get_long()?;
            (!RECIPE_SECTIONS.contains(&name)).then(|| RecipeOption {
                name: name.to_owned(),
                takes: match arg.get_action() {
                    ArgAction::SetTrue => Takes::Switch,
                    ArgAction::Append => Takes::Values {
                        empty: arg.get_num_args().is_some_and(|range| range.min_values() == 0),
                    },
                    _ => Takes::Value,
                },
                path: matches!(
                    arg.get_value_hint(),
                    ValueHint::AnyPath | ValueHint::FilePath | ValueHint::DirPath
                ),
            })
        })
        .collect()
}

/// Parses a `convert` command line as `cs-convert` would, without running it: why it is refused, or nothing.
pub(crate) fn check_command_line(args: Vec<OsString>) -> Result<(), clap::Error> {
    Cli::try_parse_from(args).map(drop)
}

/// The longest blocked word the engine accepts (STR-032), in bytes.
pub(crate) const MAX_NAME_FILTER_WORD: usize = 64;
const MAX_NAME_FILTER_BYTES: u64 = 1 << 20;

/// Reads a `--name-filter` file: TOML whose only key is `row`, an array of tables each holding exactly one `word`,
/// a string of 1 to 64 bytes. Anything else is refused with its row number.
fn read_name_filter(path: &Path) -> Result<Vec<String>, String> {
    use std::io::Read;

    let mut bytes = Vec::new();
    fs::File::open(path)
        .and_then(|file| file.take(MAX_NAME_FILTER_BYTES + 1).read_to_end(&mut bytes))
        .map_err(|error| format!("{}: {error}", path.display()))?;
    if bytes.len() as u64 > MAX_NAME_FILTER_BYTES {
        return Err(format!(
            "{}: larger than {MAX_NAME_FILTER_BYTES} bytes",
            path.display()
        ));
    }
    let invalid = |reason: String| format!("{}: {reason}", path.display());
    let text = std::str::from_utf8(&bytes).map_err(|_| invalid("not UTF-8".into()))?;
    let document: toml::Table = toml::from_str(text).map_err(|error| invalid(error.message().to_owned()))?;
    if let Some(key) = document.keys().find(|key| *key != "row") {
        return Err(invalid(format!("unknown key {key}")));
    }
    let Some(rows) = document.get("row") else {
        return Ok(Vec::new());
    };
    let rows = rows
        .as_array()
        .ok_or_else(|| invalid("row must be an array of tables".into()))?;
    rows.iter()
        .enumerate()
        .map(|(index, row)| {
            let bad = |reason: &str| invalid(format!("row {}: {reason}", index + 1));
            let row = row.as_table().ok_or_else(|| bad("not a table"))?;
            if let Some(key) = row.keys().find(|key| *key != "word") {
                return Err(bad(&format!("unknown key {key}")));
            }
            let word = row
                .get("word")
                .ok_or_else(|| bad("missing word"))?
                .as_str()
                .ok_or_else(|| bad("word must be a string"))?;
            if word.is_empty() || word.len() > MAX_NAME_FILTER_WORD {
                return Err(bad(&format!("word must be 1 to {MAX_NAME_FILTER_WORD} bytes")));
            }
            Ok(word.to_owned())
        })
        .collect()
}

/// Run one invocation and return the CONV-004 exit code.
pub fn run<I, T>(registry: &Registry, args: I, stdout: &mut impl Write, stderr: &mut impl Write) -> u8
where
    I: IntoIterator<Item = T>,
    T: Into<OsString> + Clone,
{
    // CONV-080: a `convert` option may come anywhere in an `import` command line.
    let args = import::split(args.into_iter().map(Into::into).collect());
    let cli = match Cli::try_parse_from(args) {
        Ok(cli) => cli,
        Err(error) if matches!(error.kind(), ErrorKind::DisplayHelp | ErrorKind::DisplayVersion) => {
            return u8::from(write!(stdout, "{error}").is_err());
        }
        Err(error) => {
            let _ = write!(stderr, "{error}");
            return 2;
        }
    };
    let result = match cli.command {
        Command::Convert(args) => convert(registry, *args),
        Command::Build(args) => build(registry, &args, stderr),
        Command::Import(args) => import::run(registry, args),
        Command::SupportZip(args) => support_zip::run(&args, stdout),
        Command::Scan(args) => scan::run(&args, stdout),
        Command::Explain(args) => explain(&args, stdout),
        Command::Guide => stdout
            .write_all(GUIDE.as_bytes())
            .map(|()| 0)
            .map_err(|error| (1, error.into())),
        Command::Triage(args) => triage::run(&args, stdout),
        Command::Studio(args) => studio(args),
        Command::Character(args) => character::run(registry, &args, stdout, stderr),
        Command::Inspect { file } => inspect(registry, &file, stdout)
            .map(|()| 0)
            .map_err(|error| (1, error)),
        Command::Verify { client, out } => verify_output(&client, &out, stdout),
        Command::Settings(args) => settings::run(&args, stdout)
            .map(|()| 0)
            .map_err(|error| (1, error)),
        Command::Bak(command) => bak::run(&command, stdout).map(|()| 0).map_err(|error| (1, error)),
    };
    match result {
        Ok(code) => code,
        Err((code, error)) => {
            let _ = writeln!(stderr, "cs-convert: {error}");
            code
        }
    }
}

type CommandError = (u8, Box<dyn std::error::Error + Send + Sync>);

/// A conversion's error with its exit code: 3 for a front end with no way in (CONV-062, Q-2194), else 1.
fn conversion_error(error: Box<dyn std::error::Error + Send + Sync>) -> CommandError {
    let code = if crate::profile::front::no_way_in(&*error) {
        3
    } else {
        1
    };
    (code, error)
}
type CommandResult = Result<u8, CommandError>;

/// `explain`'s options.
#[derive(Debug, clap::Args)]
struct ExplainArgs {
    /// The code; without one, every code.
    code: Option<String>,
    /// Print JSON: the one code's explanation, or the list of all.
    #[arg(long)]
    json: bool,
}

/// CONV-086: what a code means, whether it matters in the game and what to do. Exit 0, or 1 for no such code.
fn explain(args: &ExplainArgs, stdout: &mut impl Write) -> CommandResult {
    let written = |result: std::io::Result<()>| result.map_err(|error| (1, error.into()));
    let explanations: Vec<&crate::codes::Explanation> = match &args.code {
        Some(code) => match crate::codes::explain(code) {
            Some(explanation) => vec![explanation],
            None => {
                return Err((
                    1,
                    format!("{code:?} is not a code; `cs-convert explain` lists them all").into(),
                ));
            }
        },
        None => crate::codes::EXPLANATIONS.iter().collect(),
    };
    if args.json {
        let text = if args.code.is_some() {
            serde_json::to_string_pretty(explanations[0])
        } else {
            serde_json::to_string_pretty(&explanations)
        }
        .map_err(|error| (1, error.into()))?;
        written(writeln!(stdout, "{text}"))?;
    } else {
        for explanation in explanations {
            written(writeln!(
                stdout,
                "{}\n  What it means: {}\n  In the game: {}\n  What to do: {}",
                explanation.code, explanation.means, explanation.in_game, explanation.to_do
            ))?;
        }
    }
    Ok(0)
}

/// CONV-086: the codes `summary.json` gives of its own, for the test that every code is explained.
#[cfg(test)]
pub(crate) fn summary_codes() -> Vec<&'static str> {
    summary::CODES.to_vec()
}

/// CONV-086: the codes `scan` gives, for the test that every code is explained.
#[cfg(test)]
pub(crate) fn scan_codes() -> Vec<&'static str> {
    scan::CODES.to_vec()
}

/// CONV-089: the guide for AI assistants using the converter, printed by `guide`.
pub(crate) const GUIDE: &str = include_str!("../../../AGENTS.md");

/// A studio preview's conversion (CONV-056): `convert` with these arguments, within `scope`, sharing the machine as
/// `sharing` says (CONV-050). Returns the exit code.
pub(crate) fn convert_scoped<I, T>(
    registry: &Registry,
    args: I,
    scope: Option<crate::pipeline::Scope>,
    sharing: crate::sharing::Sharing,
) -> Result<u8, CommandError>
where
    I: IntoIterator<Item = T>,
    T: Into<OsString> + Clone,
{
    let cli =
        Cli::try_parse_from(args).map_err(|error| (2, error.to_string().trim_end().to_owned().into()))?;
    let Command::Convert(mut args) = cli.command else {
        return Err((2, "not a conversion".into()));
    };
    args.scope = scope;
    args.sharing = sharing;
    convert_package(registry, *args).map(|converted| converted.code)
}

/// Opens the studio window and waits until it is closed.
fn studio(args: StudioArgs) -> CommandResult {
    let dir = args
        .workspace
        .or_else(crate::studio::Workspace::default_dir)
        .ok_or_else(|| -> CommandError { (2, "no user data folder: give --workspace".into()) })?;
    let workspace = crate::studio::Workspace::open(&dir)
        .map_err(|error| -> CommandError { (1, format!("workspace {}: {error}", dir.display()).into()) })?;
    // The window keeps a registry of its own for its scans, previews and builds.
    let registry =
        crate::stock_registry().map_err(|error| -> CommandError { (1, error.to_string().into()) })?;
    crate::studio::window::run(registry, workspace, &args.client, &args.server)
        .map(|()| 0)
        .map_err(|error| (1, error.into()))
}

fn convert(registry: &Registry, args: ConvertArgs) -> CommandResult {
    convert_package(registry, args).map(|converted| converted.code)
}

/// `--client-tail`: a language tail (51g §1.1), with or without its `_`, or `none` for no tail.
fn parse_tail(value: &str) -> Result<String, String> {
    let name = value.strip_prefix('_').unwrap_or(value).to_ascii_lowercase();
    if name == "none" {
        return Ok(String::new());
    }
    if name.is_empty() || !name.bytes().all(|byte| byte.is_ascii_alphanumeric()) {
        return Err("expected a language tail such as _us or _en, or none".into());
    }
    Ok(format!("_{name}"))
}

/// What one `convert` run did.
struct Converted {
    /// The exit code.
    code: u8,
    /// The output folder, resolved.
    out: PathBuf,
    /// Whether the run wrote a package (a run that `--strict` stopped writes only its report).
    wrote_package: bool,
}

/// CONV-072: the look source and the layers it supplies. In 0.2.1 one client supplies both layers it is named for.
fn look_source(
    registry: &Registry,
    front_end: Option<&Path>,
    hud: Option<&Path>,
    out: &Path,
) -> Result<Option<(PathBuf, crate::look::Layers)>, CommandError> {
    let Some(named) = front_end.or(hud) else {
        return Ok(None);
    };
    if !registry.cover_all_by_default {
        return Err((2, "a look (CONV-072) needs the stock profile".into()));
    }
    let root =
        fs::canonicalize(named).map_err(|error| (2, format!("{}: {error}", named.display()).into()))?;
    for other in [front_end, hud].into_iter().flatten() {
        let other =
            fs::canonicalize(other).map_err(|error| (2, format!("{}: {error}", other.display()).into()))?;
        if other != root {
            return Err((
                2,
                "a front end and a HUD from two different look sources are not yet supported (CONV-072)"
                    .into(),
            ));
        }
    }
    writer::check_input_overlap(out, &root, "look").map_err(|error| (2, error))?;
    Ok(Some((
        root,
        crate::look::Layers {
            front_end: front_end.is_some(),
            hud: hud.is_some(),
        },
    )))
}

/// CONV-076 (Q-2357): settles a later base's quest set: read from `--quest-client`, else from the `hud` look's source
/// when that is a ko1534 client, and only over ko1534 server data; otherwise from none. A named source that is not a
/// ko1534 client is refused.
fn quest_source(
    index: &mut ClientIndex,
    named: Option<&Path>,
    hud: Option<&Path>,
    server_1534: bool,
    out: &Path,
) -> Result<crate::version::QuestReport, CommandError> {
    use crate::version::{ClientVersion, QuestReport};
    let none = |index: &mut ClientIndex, reason: &str| {
        index.set_quests(None);
        QuestReport {
            source: "none",
            reason: Some(reason.to_owned()),
            tables: None,
            pictures: None,
            items: Vec::new(),
            items_refused: None,
        }
    };
    let (root, source) = match named {
        Some(named) if named == Path::new("none") => return Ok(none(index, "--quest-client none")),
        Some(named) => (named, "quest client"),
        None => match hud {
            Some(hud) => (hud, "hud client"),
            None => return Ok(none(index, "no --quest-client and no --hud-client")),
        },
    };
    if !server_1534 {
        return Ok(none(index, "the server data is not ko1534's"));
    }
    let mut quests = client_index(root)?;
    let versions = crate::version::settle(&mut quests, None, None, None);
    let detected = versions
        .as_ref()
        .map_or("ko1534".to_owned(), |versions| versions.client_detected.clone());
    let version = versions
        .as_ref()
        .map_or(ClientVersion::Ko1534, |versions| versions.client);
    if crate::version::converted_as_assumed(&detected) || version != ClientVersion::Ko1534 {
        if named.is_some() {
            return Err((
                2,
                format!(
                    "--quest-client {}: a quest source is a ko1534 client, and this one is {detected} (CONV-076)",
                    root.display()
                )
                .into(),
            ));
        }
        return Ok(none(index, &format!("the hud client is {detected}, not ko1534")));
    }
    writer::check_input_overlap(out, quests.root(), "quest source").map_err(|error| (2, error))?;
    index.set_quests(Some(&quests));
    let tables = crate::index::QUEST_SET
        .iter()
        .filter(|stock| quests.lookup(stock).is_some())
        .count();
    let pictures = crate::profile::npc::quest_set_pictures(index).map_err(|error| (2, error))?;
    let pictures = index.prefer_quest_pictures(&quests, &pictures);
    // Q-2621: the items the converted quests name that the base lacks and the source holds come from the source.
    let (items, items_refused) =
        match crate::raw_table::take_quest_items(index, &quests).map_err(|error| (2, error))? {
            Ok(items) => (items, None),
            Err(reason) => (Vec::new(), Some(reason)),
        };
    Ok(QuestReport {
        source,
        reason: None,
        tables: Some(tables),
        pictures: Some(pictures),
        items,
        items_refused,
    })
}

/// CONV-072 to CONV-075: converts the look source alone. Only a ko1298 look over a ko1534 base is offered, and a
/// ko1534 look over a base detected as a later version (Q-2300); a look of unknown version is refused, any other mix
/// is not yet supported. `base` is the base's versions, as the run settles them.
fn convert_look(
    registry: &Registry,
    jobs: Option<NonZeroUsize>,
    root: &Path,
    layers: crate::look::Layers,
    base: Option<&crate::version::VersionReport>,
) -> Result<crate::look::Seed, CommandError> {
    use crate::version::ClientVersion;
    let base_version = base.map_or(ClientVersion::Ko1534, |versions| versions.client);
    let mut index = client_index(root)?;
    let versions = crate::version::settle(&mut index, None, None, None);
    let detected = versions
        .as_ref()
        .map_or("ko1534".to_owned(), |versions| versions.client_detected.clone());
    let version = versions
        .as_ref()
        .map_or(ClientVersion::Ko1534, |versions| versions.client);
    if crate::version::converted_as_assumed(&detected) {
        return Err((
            2,
            format!(
                "{}: a look source of {} version is refused (CONV-072)",
                root.display(),
                detected
            )
            .into(),
        ));
    }
    // Q-2300: until later clients have layouts of their own, a ko1534 look dresses a base detected as a later
    // version, so that its zones can be walked in.
    let stopgap = version == ClientVersion::Ko1534
        && base.is_some_and(crate::version::VersionReport::later_without_rules);
    if (base_version, version) != (ClientVersion::Ko1534, ClientVersion::Ko1298) && !stopgap {
        return Err((
            2,
            format!("a {version} look over a {base_version} base is not yet supported (CONV-072)").into(),
        ));
    }
    let options = RunOptions {
        versions,
        ..RunOptions::default()
    };
    let (look, look_report) =
        pipeline::run(&index, registry, jobs, options, None).map_err(conversion_error)?;
    if !look_report.errors.is_empty() {
        return Err((
            1,
            format!(
                "{}: the look source's own conversion has {} errors; convert it alone to see them (CONV-073)",
                root.display(),
                look_report.errors.len()
            )
            .into(),
        ));
    }
    Ok(crate::look::Seed {
        package: look,
        report: look_report,
        version,
        layers,
        stopgap,
        front: crate::profile::front::windows().map_err(|error| (1, error))?,
    })
}

/// CONV-072 to CONV-075: merges the converted look's windows into the base's package, unless the run already did
/// (Q-2300's later base), and applies the look's front-end and HUD entries. The base's version stays the package's.
fn apply_look(
    seed: &crate::look::Seed,
    package: &mut writer::Package,
    report: &mut crate::report::Report,
) -> Result<(), CommandError> {
    use crate::version::ClientVersion;
    let crate::look::Seed {
        package: look,
        report: look_report,
        version,
        layers,
        stopgap,
        front,
    } = seed;
    let (version, layers, stopgap) = (*version, *layers, *stopgap);
    let base = report
        .versions
        .as_ref()
        .map_or(ClientVersion::Ko1534, |versions| versions.client);
    let mut merged = match report.look.take() {
        Some(merged) if stopgap => merged,
        _ => crate::look::merge(package, look, version, layers, front).map_err(|error| (1, error))?,
    };
    // The look's own entries are recorded in the report's versions section, beside the version each layer took.
    report
        .versions
        .get_or_insert_with(|| crate::version::VersionReport {
            client: base,
            client_detected: base.as_str().to_owned(),
            ..Default::default()
        });
    if layers.front_end {
        crate::profile::front::apply_look(package, report, version).map_err(conversion_error)?;
    } else if stopgap {
        crate::profile::front::check_look_controls(package, report).map_err(conversion_error)?;
    }
    // The cursors follow the HUD layer: a look whose cursors stand in for its program's says so (Q-2058).
    if merged.cursors == crate::look::Source::Look {
        for warning in look_report
            .warnings
            .iter()
            .filter(|warning| warning.file == crate::index::CURSOR_PROGRAM)
        {
            report.warnings.insert(crate::report::Warning {
                file: warning.file.clone(),
                class: crate::report::WarningClass::Absent,
                reason: format!("the {version} look's cursors: {}", warning.reason),
            });
        }
    }
    if layers.hud {
        let ours = merged
            .windows
            .iter()
            .filter(|(window, source)| **source == crate::look::Source::Look && !front.contains(*window))
            .map(|(window, _)| window.clone())
            .collect();
        merged.hud = Some(
            crate::profile::older_hud::apply_look(package, report, version, &ours)
                .map_err(|error| (1, error))?,
        );
    }
    let versions = report
        .versions
        .get_or_insert_with(|| crate::version::VersionReport {
            client: base,
            client_detected: base.as_str().to_owned(),
            ..Default::default()
        });
    versions.look = Some(crate::version::LookVersions {
        front_end: if layers.front_end { version } else { base },
        hud: if layers.hud { version } else { base },
        stopgap,
    });
    // MAP-198E (Q-2362): a later base's layout strings the later layouts leave empty take the look's text; the
    // warning that one was written empty no longer holds.
    if stopgap {
        merged.strings_from_look =
            crate::look::fill_layout_strings(package, look).map_err(|error| (1, error))?;
        report.warnings.retain(|warning| {
            !merged.strings_from_look.iter().any(|id| {
                warning
                    .reason
                    .starts_with(&format!("MAP-499A: {id} written empty"))
            })
        });
    }
    report.look = Some(merged);
    Ok(())
}

fn convert_package(registry: &Registry, args: ConvertArgs) -> Result<Converted, CommandError> {
    let only: BTreeSet<_> = args.only.into_iter().collect();
    if let Some(kind) = only.iter().find(|kind| {
        !(registry.has_kind(kind) || registry.cover_all_by_default && *kind == crate::zone::KIND)
    }) {
        return Err((2, format!("unknown stock format kind {kind:?}").into()));
    }
    let name_filter = args
        .name_filter
        .as_deref()
        .map(read_name_filter)
        .transpose()
        .map_err(|error| (2, error.into()))?;
    let server_programs = args
        .server_programs
        .as_deref()
        .map(|dir| {
            let root = fs::canonicalize(dir)?;
            let files = crate::program_text::server_program_files(&root)?;
            Ok::<_, std::io::Error>((root, files))
        })
        .transpose()
        .map_err(|error| {
            let dir = args.server_programs.as_deref().unwrap_or(Path::new("")).display();
            (2, format!("--server-programs {dir}: {error}").into())
        })?;
    let mut index = client_index(&args.client)?;
    if let Some(tail) = &args.client_tail {
        index.set_tail(tail);
    }
    let out = writer::output_path(&args.out, index.root()).map_err(|error| (2, error))?;
    if let Some((root, _)) = &server_programs {
        writer::check_input_overlap(&out, root, "server programs").map_err(|error| (2, error))?;
    }
    // The game's own wording, from the user's programs: for the stock profile, when the strings are written.
    // CONV-066: a run of the scope's own files only writes no strings.
    let files_only = args.scope.as_ref().is_some_and(|scope| scope.files_only);
    let program_texts =
        if registry.cover_all_by_default && (only.is_empty() || args.server.is_some()) && !files_only {
            let files = server_programs.map(|(_, files)| files).unwrap_or_default();
            crate::program_text::scan(&index, &files).map_err(|error| (1, error))?
        } else {
            Default::default()
        };
    let program_texts = std::sync::Arc::new(program_texts);
    let server_supplied = args.server.is_some();
    // Custom format registries exercise the generic converter without stock data tables.
    let server = args
        .server
        .filter(|_| registry.cover_all_by_default)
        .map(|dir| {
            let root = fs::canonicalize(dir)?;
            // SVD-140 (Q-2163): a backup file named as the source is read from its folder, as its maps are.
            let folder = ko_formats::server_export::source_folder(&root);
            writer::check_input_overlap(&out, &folder, "server")?;
            // SVD-145 (Q-1995): the other source is read for its maps and `ZONE_INFO` alone.
            let other_maps = args
                .server_maps
                .as_deref()
                .map(|dir| -> Result<_, Box<dyn std::error::Error + Send + Sync>> {
                    let named = || format!("--server-maps {}", dir.display());
                    let root = fs::canonicalize(dir).map_err(|error| format!("{}: {error}", named()))?;
                    writer::check_input_overlap(&out, &root, "server maps")?;
                    Ok(ko_formats::server_export::OtherMaps::open(&root)
                        .map_err(|error| format!("{}: {error}", named()))?)
                })
                .transpose()?;
            // SVD-103 (MAP-560, Q-2192): a client without `Quest_Helper` starts talk from the server's
            // `EVENT_TRIGGER`, so that table is read.
            let options = ko_formats::server_export::OpenOptions {
                event_trigger: index.lookup(crate::server::quests::QUEST_HELPER).is_none(),
            };
            let (export, maps) = ko_formats::server_export::ServerExport::open_with_options(
                &root,
                args.server_choices.as_deref(),
                other_maps,
                options,
            )?;
            // SVD-117: without the option no rates file is read.
            let rates = args
                .server_rates
                .as_deref()
                .map(|path| export.read_rates(path))
                .transpose()?;
            let mut server = crate::server::ServerData::new(folder, export, args.npc_hostility);
            server.rates = rates;
            // MAP-909: the scripts' bytes in name order, each read to one byte past the reader's bound.
            if let Some(dir) = args.quest_scripts.as_deref() {
                let named = || format!("--quest-scripts {}", dir.display());
                let root = fs::canonicalize(dir).map_err(|error| format!("{}: {error}", named()))?;
                writer::check_input_overlap(&out, &root, "quest scripts")?;
                let mut files: Vec<PathBuf> = fs::read_dir(&root)
                    .map_err(|error| format!("{}: {error}", named()))?
                    .filter_map(Result::ok)
                    .map(|entry| entry.path())
                    .filter(|path| {
                        path.is_file()
                            && path
                                .extension()
                                .is_some_and(|extension| extension.eq_ignore_ascii_case("lua"))
                    })
                    .collect();
                files.sort();
                for path in files {
                    let mut bytes = Vec::new();
                    std::io::Read::read_to_end(
                        &mut std::io::Read::take(
                            fs::File::open(&path)?,
                            ko_formats::lua_quest::MAX_BYTES as u64 + 1,
                        ),
                        &mut bytes,
                    )?;
                    let name = path
                        .file_name()
                        .map_or_else(String::new, |name| name.to_string_lossy().into_owned());
                    server.quest_scripts.push((name, bytes));
                }
            }
            server.maps = maps;
            server.quest_random_rewards = args.quest_random_rewards;
            server.councillor_entry = args.councillor_entry;
            server.neutral_town = args.ko_neutral_town;
            server.familiars_enabled = args.ko_familiars_enabled;
            server.stock_command_window = args.ko_familiars_stock_command_window;
            server.preview_npcs = args.ko_preview_npcs.iter().copied().collect();
            server.fortune_npcs = args.ko_fortune_npcs.iter().copied().collect();
            server.disguise_consume_opener = args.ko_disguise_consume_opener;
            server.rental_beginner_hours = args.ko_rental_beginner_hours;
            server.program_texts = std::sync::Arc::clone(&program_texts);
            Ok::<_, Box<dyn std::error::Error + Send + Sync>>(server)
        })
        .transpose()
        .map_err(|error| (2, error))?;
    // CONV-060: the stock profile reads the client in its version's table layouts, and the report names the server
    // data's version by its schema.
    let versions = if registry.cover_all_by_default {
        let server_detected = server
            .as_ref()
            .map(|server| detected_server_version(server.export.backup.as_ref()));
        crate::version::settle(
            &mut index,
            args.client_version,
            args.server_version,
            server_detected,
        )
    } else {
        None
    };
    // CONV-070 (Q-2295): a client detected as a later version, with no version given by hand, has every table with
    // a settled later layout read in that layout; the rest of the conversion follows `ko1534` (CONV-065).
    let versions = match versions {
        Some(mut versions)
            if args.client_version.is_none()
                && crate::version::converted_as_assumed(&versions.client_detected) =>
        {
            if let Some(layouts) = crate::version::LaterLayouts::detect(&index) {
                index.set_later(layouts);
                versions.later = Some(crate::version::LaterReport {
                    layouts,
                    tables: index.adapted_columns(),
                    stand_ins: index
                        .stand_ins()
                        .into_iter()
                        .filter(|(_, stock)| {
                            registry.for_file(stock).is_some()
                                || crate::raw_table::column_names(stock).is_some()
                        })
                        .collect(),
                    quests: None,
                });
            }
            Some(versions)
        }
        versions => versions,
    };
    // CONV-076 (Q-2357): a later base's quest set comes from a ko1534 quest source, or from none.
    let versions = match versions {
        Some(mut versions) if versions.later.is_some() => {
            let server_1534 = server.is_some()
                && versions
                    .server
                    .is_none_or(|version| version == crate::version::ClientVersion::Ko1534);
            let quests = quest_source(
                &mut index,
                args.quest_client.as_deref(),
                args.hud_client.as_deref(),
                server_1534,
                &out,
            )?;
            if let Some(later) = versions.later.as_mut() {
                later.quests = Some(quests);
            }
            Some(versions)
        }
        versions => versions,
    };
    let mut options = RunOptions {
        all: args.all,
        strict: args.strict,
        only,
        server_supplied,
        ko_scroll_resurrection: args.ko_scroll_resurrection,
        ko_continuance: args.ko_continuance,
        ko_pvp_everywhere: args.ko_pvp_everywhere,
        name_filter,
        program_texts,
        scope: args.scope,
        versions,
        sharing: args.sharing,
        look_seed: None,
    };
    let look = look_source(
        registry,
        args.front_end_client.as_deref(),
        args.hud_client.as_deref(),
        &out,
    )?
    .map(|(root, layers)| convert_look(registry, args.jobs, &root, layers, options.versions.as_ref()))
    .transpose()?
    .map(std::sync::Arc::new);
    // Q-2300: a base detected as a later version registers no windows of its own; the run takes the look's before
    // the steps that read them.
    options.look_seed = look.clone().filter(|seed| seed.stopgap);
    let (mut package, mut report) =
        pipeline::run(&index, registry, args.jobs, options, server).map_err(conversion_error)?;
    if let Some(seed) = look {
        apply_look(&seed, &mut package, &mut report)?;
    }
    writer::write(&out, package, &report).map_err(|error| (1, error))?;
    Ok(Converted {
        code: u8::from(
            !report.errors.is_empty()
                || report.options.strict && report.server.as_ref().is_some_and(|server| server.has_errors()),
        ),
        out,
        wrote_package: !report.stopped_early,
    })
}

/// CONV-064: the version a server source's schema shows: a backup's from its catalog's tables and columns, a CSV
/// export's `ko1534`.
fn detected_server_version(
    backup: Option<&ko_formats::server_export::BackupInventory>,
) -> crate::version::ClientVersion {
    backup.map_or(crate::version::ClientVersion::Ko1534, |backup| {
        crate::version::server_version(backup.tables.iter().map(|table| {
            (
                table.name.as_str(),
                table.columns.iter().map(|(name, _)| name.as_str()),
            )
        }))
    })
}

/// CONV-057: a recipe stands for one `convert` command line, which runs as `convert` itself would run it; with
/// `--pack`, the package it writes is then packed into a release, and the packing's warnings go to `stderr`.
fn build(registry: &Registry, args: &BuildArgs, stderr: &mut impl Write) -> CommandResult {
    let recipe = crate::studio::Recipe::load(&args.recipe).map_err(|error| (2, error.into()))?;
    let pack = args
        .pack
        .then(|| pack::Release::from_recipe(&recipe, args.number, args.created.as_deref()))
        .transpose()
        .map_err(|error| (2, error.into()))?;
    build_recipe(registry, &recipe, pack.as_ref(), stderr)
}

/// CONV-057: builds a recipe as `cs-convert build` does, and with `pack` packs the package into a release; the
/// packing's warnings (ENG-164) are written to `warnings`. The studio's build calls this too, so both write the same
/// bytes.
pub(crate) fn build_recipe(
    registry: &Registry,
    recipe: &crate::studio::Recipe,
    pack: Option<&pack::Release>,
    warnings: &mut dyn Write,
) -> CommandResult {
    let args = recipe.convert_args().map_err(|error| (2, error.into()))?;
    if let Some(pack) = pack {
        pack.check_store(recipe).map_err(|error| (2, error.into()))?;
    }
    let cli =
        Cli::try_parse_from(args).map_err(|error| (2, error.to_string().trim_end().to_owned().into()))?;
    let Command::Convert(args) = cli.command else {
        return Err((2, "the recipe did not give a conversion".into()));
    };
    let jobs = args.jobs;
    let converted = convert_package(registry, *args)?;
    let Some(pack) = pack else {
        return Ok(converted.code);
    };
    if !converted.wrote_package {
        return Err((
            converted.code.max(1),
            "not packed: the conversion stopped before writing a package (see report.json)".into(),
        ));
    }
    // CONV-057 (Q-1815): a release with failed files would reach players without them.
    if converted.code != 0 {
        return Err((
            converted.code,
            "not packed: some files failed to convert (see report.json). The package folder and report.json are \
             written as convert writes them; fix the failures and build again to pack"
                .into(),
        ));
    }
    pack.pack(&converted.out, jobs, warnings)
        .map_err(|error| (1, format!("packing: {error}").into()))?;
    Ok(converted.code)
}

fn inspect(registry: &Registry, path: &Path, stdout: &mut impl Write) -> FormatResult<()> {
    let name = path
        .file_name()
        .and_then(|name| name.to_str())
        .ok_or("invalid inspection filename")?;
    let key = stock_table_name(&fold(name));
    if let Some(kind @ ("gtd" | "tct" | "tlt")) = extension(&key) {
        return terrain::inspect(kind, open_data_file(path)?, stdout);
    }
    // CONV-061, CONV-070: a table in another known version's layout reads in the 1534 layout; one of the tables the
    // later layouts cover in no known layout stops, naming the column that cannot be settled.
    let adapted = if extension(&key) == Some("tbl") {
        let mut bytes = Vec::new();
        open_data_file(path)?
            .take(TABLE_INSPECTION_LIMIT)
            .read_to_end(&mut bytes)?;
        let stock = format!("data/{key}");
        if let Some(why) = ko_formats::tbl::columns(&bytes)
            .ok()
            .and_then(|found| crate::version::unsettled(&stock, &found))
        {
            return Err(why.into());
        }
        crate::version::adapt_known(&stock, &bytes)
    } else {
        None
    };
    let bytes = adapted.as_ref().map(|adapted| adapted.bytes.as_slice());
    let mut value = if let Some(value) = ui::inspect(&key, path, bytes)? {
        value
    } else if let Some(value) = effects::inspect(&key, path, bytes)? {
        value
    } else if let Some(value) = zones::inspect(&key, path)? {
        value
    } else if let Some(value) = audio::inspect(&key, path)? {
        value
    } else if let Some(value) = server_maps::inspect(&key, path)? {
        value
    } else {
        let format = registry
            .for_inspection(&key)
            .ok_or("no stock format registered for this file")?;
        format.inspect(&key, open_data_file(path)?.into())?
    };
    // CONV-070: an adapted table names the layout it was read in, the 1534 columns it lacks and its own columns left
    // out, by number from 1.
    if let (Some(adapted), Some(object)) = (&adapted, value.as_object_mut()) {
        let numbers = |columns: &[usize]| columns.iter().map(|column| column + 1).collect::<Vec<_>>();
        object.insert(
            "layout".into(),
            serde_json::json!({
                "version": adapted.layout,
                "columns_absent": numbers(&adapted.adaptation.absent),
                "columns_left_out": numbers(&adapted.adaptation.left_out),
                "columns_named": adapted
                    .adaptation
                    .named
                    .iter()
                    .map(|(name, column)| (name.to_string(), column + 1))
                    .collect::<std::collections::BTreeMap<_, _>>(),
            }),
        );
    }
    serde_json::to_writer_pretty(&mut *stdout, &value)?;
    writeln!(stdout)?;
    Ok(())
}

/// A table file to inspect: `adapted`, the file rewritten into the 1534 layout, when there is one, else the file.
fn open_table<'a>(path: &Path, adapted: Option<&'a [u8]>) -> std::io::Result<Box<dyn Read + 'a>> {
    Ok(match adapted {
        Some(bytes) => Box::new(bytes),
        None => Box::new(open_data_file(path)?),
    })
}

/// The most of a table file `inspect` reads: the table reader's own limit, and one byte to tell a longer file.
const TABLE_INSPECTION_LIMIT: u64 = 16 * 1024 * 1024 + 1;

/// CONV-060 (Q-1853): the stock name (`<name>_us.tbl`) of a table file named with another tail (`Item_Org_st.tbl`),
/// when the 1534 client has a table of that name; any other name as it is.
fn stock_table_name(key: &str) -> String {
    let stock = key.strip_suffix(".tbl").and_then(|stem| {
        let (name, tail) = stem.rsplit_once('_')?;
        let tail_like = (2..=3).contains(&tail.len()) && tail.bytes().all(|byte| byte.is_ascii_lowercase());
        let stock = format!("{name}{}.tbl", crate::index::STOCK_TAIL);
        // The later clients' extension tables 43 and 44 (CONV-070) have no 1534 counterpart.
        let known = name.starts_with("item_ext_")
            || crate::studio::detect::fingerprints()
                .iter()
                .filter(|fingerprint| fingerprint.version == crate::studio::Version::Ko1534)
                .any(|fingerprint| fingerprint.tables.contains_key(&format!("data/{stock}")));
        (tail_like && known).then_some(stock)
    });
    stock.unwrap_or_else(|| key.to_owned())
}

/// `--client` takes the client folder only: the one that holds `KnightOnLine.exe` and the game's data folders. An
/// archive or installer file, or a folder without the program, is refused with exit code 2 and a plain message.
fn client_index(client: &Path) -> Result<ClientIndex, (u8, Box<dyn std::error::Error + Send + Sync>)> {
    const FOLDER: &str = "Give the folder that holds KnightOnLine.exe and the game's data folders";
    if client.is_file() {
        return Err((
            2,
            format!(
                "--client {}: this is a file, not a folder. {FOLDER}. If you have an installer, install the game \
                 first and give the install folder; if you have an archive, extract it first (for example with \
                 7-Zip) and give the extracted folder.",
                client.display()
            )
            .into(),
        ));
    }
    let index = ClientIndex::build(client)
        .map_err(|error| (2, format!("--client {}: {error}", client.display()).into()))?;
    if index.lookup(crate::index::CURSOR_PROGRAM).is_none() {
        let below = index
            .files()
            .filter(|file| {
                file.key().matches('/').count() == 1
                    && file
                        .key()
                        .ends_with(&format!("/{}", crate::index::CURSOR_PROGRAM))
            })
            .filter_map(|file| file.path())
            .map(|path| path.parent().unwrap_or(path).display().to_string())
            .collect::<Vec<_>>();
        let hint = match below.as_slice() {
            [folder] => format!(" It is in {folder}: give that folder."),
            _ => String::new(),
        };
        return Err((
            2,
            format!(
                "--client {}: this folder has no KnightOnLine.exe. {FOLDER}; if the game is still an installer or \
                 an archive, install or extract it first.{hint}",
                client.display()
            )
            .into(),
        ));
    }
    Ok(index)
}

fn verify_output(client: &Path, out: &Path, stdout: &mut impl Write) -> CommandResult {
    let index = client_index(client)?;
    let out = fs::canonicalize(out).map_err(|error| (2, error.into()))?;
    verify::run(&index, &out, stdout)
        .map(|passed| u8::from(!passed))
        .map_err(|error| (1, error))
}

#[cfg(test)]
mod c7_tests {
    use super::*;

    /// CONV-060 (Q-1853): `--client-tail` takes a tail with or without its `_`, or `none`.
    #[test]
    fn client_tail_option_is_a_tail_or_none() {
        assert_eq!(parse_tail("_en").unwrap(), "_en");
        assert_eq!(parse_tail("ST").unwrap(), "_st");
        assert_eq!(parse_tail("none").unwrap(), "");
        for bad in ["", "_", "e/n", "_e n"] {
            assert!(parse_tail(bad).is_err(), "{bad}");
        }
    }

    /// `--name-filter`: the realm owner's `[[row]]` words are read in order; unknown keys and bad rows are refused,
    /// and the CLI exits with code 2 before converting.
    #[test]
    fn name_filter_file_is_read_and_validated() {
        let directory = tempfile::tempdir().unwrap();
        let file = directory.path().join("names.toml");
        let read = |source: &str| {
            fs::write(&file, source).unwrap();
            read_name_filter(&file)
        };
        assert_eq!(
            read("[[row]]\nword = \"Synthetic\"\n\n[[row]]\nword = \"Wörd\"\n").unwrap(),
            ["Synthetic", "Wörd"]
        );
        assert_eq!(read("row = []").unwrap(), Vec::<String>::new());
        assert_eq!(read("").unwrap(), Vec::<String>::new());
        for (source, reason) in [
            ("words = []", "unknown key words"),
            ("row = 3", "row must be an array of tables"),
            ("row = [3]", "row 1: not a table"),
            (
                "[[row]]\nword = \"a\"\n[[row]]\nname = \"b\"",
                "row 2: unknown key name",
            ),
            ("[[row]]\n", "row 1: missing word"),
            ("[[row]]\nword = 7", "row 1: word must be a string"),
            ("[[row]]\nword = \"\"", "row 1: word must be 1 to 64 bytes"),
            (
                &format!("[[row]]\nword = \"{}\"", "x".repeat(65)),
                "row 1: word must be 1 to 64 bytes",
            ),
            ("[[row]", "invalid"),
        ] {
            let error = read(source).unwrap_err();
            assert!(error.contains(reason) || reason == "invalid", "{source}: {error}");
        }
        fs::write(&file, "[[row]]\nword = 1").unwrap();
        crate::test_support::write_program(directory.path());
        let registry = Registry::default();
        let (mut stdout, mut stderr) = (Vec::new(), Vec::new());
        let code = run(
            &registry,
            [
                "cs-convert".as_ref(),
                "convert".as_ref(),
                "--client".as_ref(),
                directory.path().as_os_str(),
                "--out".as_ref(),
                directory.path().join("out").as_os_str(),
                "--name-filter".as_ref(),
                file.as_os_str(),
            ],
            &mut stdout,
            &mut stderr,
        );
        assert_eq!(code, 2);
        assert!(
            String::from_utf8(stderr)
                .unwrap()
                .contains("row 1: word must be a string")
        );
        assert!(!directory.path().join("out").exists());
    }

    #[test]
    fn kop_283_312_317_item_extra_options() {
        let cli = Cli::try_parse_from([
            "cs-convert",
            "convert",
            "--client",
            "client",
            "--server",
            "server",
            "--out",
            "out",
            "--ko-preview-npcs",
            "42,43",
            "--ko-fortune-npcs",
            "--ko-rental-beginner-hours",
            "12",
        ])
        .unwrap();
        let Command::Convert(args) = cli.command else {
            panic!("expected convert command");
        };
        assert_eq!(args.ko_preview_npcs, [42, 43]);
        assert!(args.ko_fortune_npcs.is_empty());
        assert_eq!(args.ko_rental_beginner_hours, 12);
    }

    /// KOP-260 (MAP-760, MAP-764): `ko.familiars.enabled` defaults to true and takes false;
    /// `ko.familiars.stock_command_window` defaults to false. KOP-317 (Q-222): `ko.fortune.npcs` defaults to
    /// [19005].
    #[test]
    fn kop_260_kop_317_familiar_and_fortune_switches() {
        let base = [
            "cs-convert",
            "convert",
            "--client",
            "c",
            "--server",
            "s",
            "--out",
            "o",
        ];
        let parse = |extra: &[&str]| {
            let Command::Convert(args) = Cli::try_parse_from(base.iter().chain(extra)).unwrap().command
            else {
                panic!("expected convert command");
            };
            args
        };
        let args = parse(&[]);
        assert!(args.ko_familiars_enabled);
        assert!(!args.ko_familiars_stock_command_window);
        assert_eq!(args.ko_fortune_npcs, [19005]);
        let args = parse(&[
            "--ko-familiars-enabled",
            "false",
            "--ko-familiars-stock-command-window",
        ]);
        assert!(!args.ko_familiars_enabled);
        assert!(args.ko_familiars_stock_command_window);
    }

    fn convert_args(extra: &[&str]) -> Result<ConvertArgs, clap::Error> {
        let args = ["cs-convert", "convert", "--client", "client", "--out", "out"];
        let cli = Cli::try_parse_from(args.iter().chain(extra))?;
        let Command::Convert(args) = cli.command else {
            panic!("expected convert command");
        };
        Ok(*args)
    }

    // CONV-001: `--ko-scroll-resurrection stock` (MAP-515) and `--ko-continuance stock` (MAP-537) take the one
    // value the spec lists, need no `--server`, and are off by default.
    #[test]
    fn conv_001_stock_switches_parse() {
        let args = convert_args(&[]).unwrap();
        assert!(args.ko_scroll_resurrection.is_none());
        assert!(args.ko_continuance.is_none());
        let args = convert_args(&["--ko-scroll-resurrection", "stock", "--ko-continuance", "stock"]).unwrap();
        assert!(matches!(
            args.ko_scroll_resurrection,
            Some(ScrollResurrection::Stock)
        ));
        assert!(matches!(args.ko_continuance, Some(Continuance::Stock)));
        for option in ["--ko-scroll-resurrection", "--ko-continuance"] {
            assert!(convert_args(&[option]).is_err());
            assert!(convert_args(&[option, "cs"]).is_err());
        }
    }
}

/// `--client` takes the client folder only, for `convert` and `verify`, through the real `run`.
#[cfg(test)]
mod client_folder_tests {
    use std::path::PathBuf;

    use super::*;
    use crate::test_support::write_program;

    /// Runs `command` (`convert` or `verify`) on `client` with `--out`; the exit code, stdout and stderr.
    fn invoke(command: &str, client: &Path, out: &Path) -> (u8, String, String) {
        let (mut stdout, mut stderr) = (Vec::new(), Vec::new());
        let code = run(
            &Registry::default(),
            [
                "cs-convert".as_ref(),
                command.as_ref(),
                "--client".as_ref(),
                client.as_os_str(),
                "--out".as_ref(),
                out.as_os_str(),
            ],
            &mut stdout,
            &mut stderr,
        );
        (
            code,
            String::from_utf8(stdout).unwrap(),
            String::from_utf8(stderr).unwrap(),
        )
    }

    /// Both commands refuse `client` with exit code 2 and a message holding every one of `parts`; `convert`
    /// writes nothing to `--out` and `verify` prints no summary.
    fn refused(client: &Path, parts: &[&str]) -> String {
        let out = tempfile::tempdir().unwrap();
        let new_out = out.path().join("out");
        let mut message = String::new();
        for (command, out) in [("convert", &new_out), ("verify", &out.path().to_path_buf())] {
            let (code, stdout, stderr) = invoke(command, client, out);
            assert_eq!(code, 2, "{command}: {stderr}");
            assert!(stdout.is_empty(), "{command}: {stdout}");
            assert!(
                stderr.starts_with(&format!("cs-convert: --client {}: ", client.display())),
                "{command}: {stderr}"
            );
            for part in parts {
                assert!(stderr.contains(part), "{command}: {part:?} not in {stderr}");
            }
            message = stderr;
        }
        assert!(!new_out.exists());
        assert_eq!(fs::read_dir(out.path()).unwrap().count(), 0);
        message
    }

    /// An archive or installer file is refused: the message names it a file and says to install or extract it.
    #[test]
    fn a_file_is_refused() {
        let temp = tempfile::tempdir().unwrap();
        for name in ["game.zip", "setup.exe"] {
            let file = temp.path().join(name);
            fs::write(&file, b"synthetic test file\0").unwrap();
            refused(
                &file,
                &[
                    "this is a file, not a folder",
                    "Give the folder that holds KnightOnLine.exe",
                    "install the game first and give the install folder",
                    "extract it first (for example with 7-Zip) and give the extracted folder",
                ],
            );
        }
    }

    /// A folder without `KnightOnLine.exe` is refused with the plain message, with no hint when no subfolder (or
    /// more than one) holds the program.
    #[test]
    fn a_folder_without_the_program_is_refused() {
        let temp = tempfile::tempdir().unwrap();
        let client = temp.path().join("client");
        fs::create_dir_all(client.join("Data")).unwrap();
        fs::write(client.join("Data/Synthetic.tbl"), b"synthetic").unwrap();
        fs::write(client.join("Other.exe"), b"synthetic").unwrap();
        let parts = [
            "this folder has no KnightOnLine.exe",
            "Give the folder that holds KnightOnLine.exe and the game's data folders",
            "install or extract it first",
        ];
        let message = refused(&client, &parts);
        assert!(!message.contains("It is in"), "{message}");

        // Two levels down is not a hint, and neither are two candidates.
        write_program(&client.join("Deep/Game"));
        let message = refused(&client, &parts);
        assert!(!message.contains("It is in"), "{message}");
        write_program(&client.join("First"));
        write_program(&client.join("Second"));
        let message = refused(&client, &parts);
        assert!(!message.contains("It is in"), "{message}");
    }

    /// The program one folder down: the message names that subfolder.
    #[test]
    fn the_program_one_level_down_is_named() {
        let temp = tempfile::tempdir().unwrap();
        let client = temp.path().join("download");
        write_program(&client.join("Knight Online"));
        fs::write(client.join("readme.txt"), b"synthetic").unwrap();
        let folder: PathBuf = fs::canonicalize(client.join("Knight Online")).unwrap();
        refused(
            &client,
            &[
                "this folder has no KnightOnLine.exe",
                &format!("It is in {}: give that folder.", folder.display()),
            ],
        );
    }

    /// The program is found in any letter case, and the folder is accepted by both commands.
    #[test]
    fn the_program_in_any_letter_case_is_accepted() {
        for name in ["KnightOnLine.exe", "knightonline.EXE", "KNIGHTONLINE.exe"] {
            let temp = tempfile::tempdir().unwrap();
            let client = temp.path().join("client");
            fs::create_dir_all(&client).unwrap();
            fs::write(client.join(name), b"synthetic test program\0").unwrap();
            let out = temp.path().join("out");
            let (code, _, stderr) = invoke("convert", &client, &out);
            assert_eq!(code, 0, "{name}: {stderr}");
            let report: serde_json::Value =
                serde_json::from_slice(&fs::read(out.join("report.json")).unwrap()).unwrap();
            assert_eq!(report["input"]["executable_or_library"], 1, "{name}");
            let (code, stdout, stderr) = invoke("verify", &client, &out);
            assert_eq!(code, 0, "{name}: {stderr} {stdout}");
            let summary: serde_json::Value = serde_json::from_str(&stdout).unwrap();
            assert_eq!(summary["failures"], serde_json::json!({}), "{name}");
        }
    }
}
