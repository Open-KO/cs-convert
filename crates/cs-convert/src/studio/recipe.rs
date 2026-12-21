//! CONV-057: the recipe, a TOML file of the studio's choices that `cs-convert build` converts.
//!
//! ```toml
//! format = 1
//!
//! [[source]]
//! id = "client"
//! kind = "client"
//! path = "/games/knight-online"
//!
//! [[source]]
//! id = "server"
//! kind = "server"
//! path = "/exports/server"
//!
//! [layers]
//! front_end = "client"
//! hud = "client"
//! zones = "client"
//! items = "client"
//! effects = "client"
//! strings = "client"
//! server = "server"
//!
//! [output]
//! dir = "/converted"
//!
//! [options]
//! npc-hostility = "literal"
//! ```
//!
//! Relative paths are relative to the recipe's folder. `[options]` takes every `convert` option but `client`,
//! `server`, `out` and `only`, by its name without the leading `--`: `true` or `false` for a switch, a value for an
//! option that takes one, a list for an option given once per value. Paths among them are relative to the recipe's
//! folder too.

use std::{
    collections::BTreeMap,
    ffi::OsString,
    fmt, fs,
    io::Read,
    path::{Path, PathBuf},
};

use super::{
    choices::{Choices, Layer},
    source::{Source, SourceKind, valid_id},
};
use crate::cli::{RecipeOption, Takes, check_command_line, recipe_options};

const MAX_RECIPE_BYTES: u64 = 1 << 20;

/// A recipe that cannot be read, naming what is wrong.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct RecipeError(pub String);

impl fmt::Display for RecipeError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(&self.0)
    }
}

impl std::error::Error for RecipeError {}

fn error<T>(message: impl Into<String>) -> Result<T, RecipeError> {
    Err(RecipeError(message.into()))
}

/// Where and how a build writes.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Output {
    /// The folder `convert --out` takes.
    pub dir: PathBuf,
    /// For `cs-pack release`: the realm, the channel, and the package as `<name>@<version>`.
    pub realm: Option<String>,
    pub channel: Option<String>,
    pub package: Option<String>,
}

/// One option's value.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum OptionValue {
    Flag(bool),
    Number(u64),
    Text(String),
    List(Vec<String>),
}

/// Why a `convert` option is not a recipe option, when a recipe gives it elsewhere.
fn given_elsewhere(name: &str) -> Option<&'static str> {
    match name {
        "client" | "server" | "front-end-client" | "hud-client" => {
            Some("the recipe's [[source]] and [layers] give it")
        }
        "out" => Some("the recipe's [output] dir gives it"),
        "only" => Some("a build converts everything the recipe chooses"),
        _ => None,
    }
}

/// The recipe option of that name, or why there is none.
fn option<'a>(known: &'a [RecipeOption], name: &str) -> Result<&'a RecipeOption, RecipeError> {
    if let Some(why) = given_elsewhere(name) {
        return error(format!("[options] {name}: not a recipe option: {why}"));
    }
    match known.iter().find(|option| option.name == name) {
        Some(option) => Ok(option),
        None => error(format!("[options]: unknown option {name:?}")),
    }
}

/// What a value of that option must be.
fn describe(takes: Takes) -> &'static str {
    match takes {
        Takes::Switch => "give true or false",
        Takes::Value => "give one value",
        Takes::Values { empty: true } => "give a list",
        Takes::Values { empty: false } => "give a list of at least one value",
    }
}

/// The option as `convert` arguments.
fn arguments(option: &RecipeOption, value: &OptionValue) -> Vec<OsString> {
    let flag = format!("--{}", option.name);
    let with = |value: &str| OsString::from(format!("{flag}={value}"));
    match value {
        OptionValue::Flag(true) if option.takes == Takes::Switch => vec![flag.into()],
        OptionValue::Flag(false) if option.takes == Takes::Switch => Vec::new(),
        OptionValue::Flag(flag) => vec![with(&flag.to_string())],
        OptionValue::Number(number) => vec![with(&number.to_string())],
        OptionValue::Text(text) => vec![with(text)],
        OptionValue::List(items) if items.is_empty() => vec![flag.into()],
        OptionValue::List(items) => items.iter().map(|item| with(item)).collect(),
    }
}

/// The studio's choices, as a build takes them.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Recipe {
    pub sources: Vec<Source>,
    pub layers: Choices,
    pub output: Output,
    /// `convert` options by name, without the leading `--`.
    pub options: BTreeMap<String, OptionValue>,
}

impl Recipe {
    /// Checks the recipe as `parse` would: sources, layers, output and options.
    pub fn check(&self) -> Result<(), RecipeError> {
        check_ids(&self.sources)?;
        let kind_of = |id: &str| {
            self.sources
                .iter()
                .find(|source| source.id == id)
                .map(|source| source.kind)
        };
        self.layers
            .check_kinds(kind_of)
            .and_then(|()| self.layers.complete_client().map(drop))
            .map_err(|choice| RecipeError(format!("[layers]: {choice}")))?;
        if self.output.dir.as_os_str().is_empty() {
            return error("[output]: dir is empty");
        }
        if let Some(realm) = &self.output.realm {
            realm
                .parse::<cs_pack_core::RealmId>()
                .map_err(|reason| RecipeError(format!("[output] realm {realm:?}: {reason}")))?;
        }
        if let Some(channel) = &self.output.channel {
            channel
                .parse::<cs_pack_core::Channel>()
                .map_err(|reason| RecipeError(format!("[output] channel {channel:?}: {reason}")))?;
        }
        if let Some(package) = &self.output.package {
            let Some((name, _)) = package.split_once('@').filter(|(_, version)| !version.is_empty()) else {
                return error(format!("[output] package {package:?}: give <name>@<version>"));
            };
            name.parse::<cs_pack_core::PackageName>()
                .map_err(|reason| RecipeError(format!("[output] package {package:?}: {reason}")))?;
        }
        let known = recipe_options();
        for (name, value) in &self.options {
            let option = option(&known, name)?;
            let fits = match (option.takes, value) {
                (Takes::Switch, OptionValue::Flag(_))
                | (Takes::Value, OptionValue::Flag(_) | OptionValue::Number(_) | OptionValue::Text(_)) => {
                    true
                }
                (Takes::Values { empty }, OptionValue::List(items)) => empty || !items.is_empty(),
                _ => false,
            };
            if !fits {
                return error(format!("[options] {name}: {}", describe(option.takes)));
            }
            // `convert` itself judges the value, as it will when the recipe is built.
            let mut args: Vec<OsString> = ["cs-convert", "convert", "--client", "client", "--out", "out"]
                .map(OsString::from)
                .into();
            if self.layers.server().is_some() {
                args.extend(["--server", "server"].map(OsString::from));
            }
            args.extend(arguments(option, value));
            if let Err(refused) = check_command_line(args) {
                if refused.kind() == clap::error::ErrorKind::MissingRequiredArgument {
                    return error(format!(
                        "[options] {name}: needs a server source in [layers] server"
                    ));
                }
                let text = refused.to_string();
                let reason = text
                    .lines()
                    .next()
                    .unwrap_or_default()
                    .trim_start_matches("error: ");
                return error(format!("[options] {name}: {reason}"));
            }
        }
        Ok(())
    }

    /// Reads and checks a recipe file.
    pub fn load(path: &Path) -> Result<Self, RecipeError> {
        let failed = |reason: String| RecipeError(format!("{}: {reason}", path.display()));
        let mut bytes = Vec::new();
        fs::File::open(path)
            .and_then(|file| file.take(MAX_RECIPE_BYTES + 1).read_to_end(&mut bytes))
            .map_err(|reason| failed(reason.to_string()))?;
        if bytes.len() as u64 > MAX_RECIPE_BYTES {
            return Err(failed(format!("larger than {MAX_RECIPE_BYTES} bytes")));
        }
        let text = String::from_utf8(bytes).map_err(|_| failed("not UTF-8".into()))?;
        let base = path.parent().unwrap_or(Path::new(""));
        Self::parse(&text, base).map_err(|RecipeError(reason)| failed(reason))
    }

    /// Parses a recipe, resolving relative paths against `base`.
    pub fn parse(text: &str, base: &Path) -> Result<Self, RecipeError> {
        let document: toml::Table =
            toml::from_str(text).map_err(|reason| RecipeError(reason.message().to_owned()))?;
        only_keys(
            "the recipe",
            &document,
            &["format", "source", "layers", "output", "options"],
        )?;
        match document.get("format") {
            Some(toml::Value::Integer(1)) => {}
            Some(other) => return error(format!("format {other} is not supported: use format = 1")),
            None => return error("missing format = 1"),
        }
        let path = |value: &str| base.join(value);
        let mut sources = Vec::new();
        for (index, source) in array(&document, "source")?.iter().enumerate() {
            let what = format!("[[source]] {}", index + 1);
            let source = source
                .as_table()
                .ok_or_else(|| RecipeError(format!("{what}: not a table")))?;
            only_keys(&what, source, &["id", "kind", "path"])?;
            let kind = match text_of(source, "kind", &what)? {
                "client" => SourceKind::Client,
                "server" => SourceKind::Server,
                other => return error(format!("{what}: kind {other:?}: use client or server")),
            };
            sources.push(Source {
                id: text_of(source, "id", &what)?.to_owned(),
                kind,
                path: path(text_of(source, "path", &what)?),
            });
        }
        check_ids(&sources)?;
        let mut layers = Choices::default();
        if let Some(table) = table(&document, "layers")? {
            for (name, value) in table {
                let layer: Layer = name
                    .parse()
                    .map_err(|reason| RecipeError(format!("[layers]: {reason}")))?;
                let id = value
                    .as_str()
                    .ok_or_else(|| RecipeError(format!("[layers] {name}: give a source id")))?;
                if !sources.iter().any(|source| source.id == id) {
                    return error(format!("[layers] {name}: no source has the id {id:?}"));
                }
                layers.set(layer, id);
            }
        }
        let Some(output_table) = table(&document, "output")? else {
            return error("missing [output]");
        };
        only_keys("[output]", output_table, &["dir", "realm", "channel", "package"])?;
        let optional = |key: &str| -> Result<Option<String>, RecipeError> {
            output_table
                .get(key)
                .map(|value| {
                    value
                        .as_str()
                        .map(str::to_owned)
                        .ok_or_else(|| RecipeError(format!("[output] {key}: give text")))
                })
                .transpose()
        };
        let output = Output {
            dir: path(text_of(output_table, "dir", "[output]")?),
            realm: optional("realm")?,
            channel: optional("channel")?,
            package: optional("package")?,
        };
        let mut options = BTreeMap::new();
        if let Some(table) = table(&document, "options")? {
            let known = recipe_options();
            for (name, value) in table {
                let option = option(&known, name)?;
                let bad = || RecipeError(format!("[options] {name}: {}", describe(option.takes)));
                let text = |value: &str| {
                    if option.path {
                        path(value).to_string_lossy().into_owned()
                    } else {
                        value.to_owned()
                    }
                };
                let value = match (option.takes, value) {
                    (Takes::Switch | Takes::Value, toml::Value::Boolean(flag)) => OptionValue::Flag(*flag),
                    (Takes::Value, toml::Value::Integer(number)) => {
                        OptionValue::Number(u64::try_from(*number).map_err(|_| bad())?)
                    }
                    (Takes::Value, toml::Value::String(value)) => OptionValue::Text(text(value)),
                    (Takes::Values { .. }, toml::Value::Array(items)) => OptionValue::List(
                        items
                            .iter()
                            .map(|item| match item {
                                toml::Value::String(value) => Ok(text(value)),
                                toml::Value::Integer(number) if *number >= 0 => Ok(number.to_string()),
                                _ => Err(bad()),
                            })
                            .collect::<Result<_, _>>()?,
                    ),
                    _ => return Err(bad()),
                };
                options.insert(name.clone(), value);
            }
        }
        let recipe = Self {
            sources,
            layers,
            output,
            options,
        };
        recipe.check()?;
        Ok(recipe)
    }

    /// The recipe as TOML, in the order `parse` reads.
    pub fn to_toml(&self) -> Result<String, RecipeError> {
        self.check()?;
        let text = |path: &Path| -> Result<toml::Value, RecipeError> {
            path.to_str()
                .map(|path| toml::Value::String(path.to_owned()))
                .ok_or_else(|| RecipeError(format!("{}: the path is not valid text", path.display())))
        };
        let mut document = toml::Table::new();
        document.insert("format".into(), toml::Value::Integer(1));
        let mut sources = Vec::new();
        for source in &self.sources {
            let mut table = toml::Table::new();
            table.insert("id".into(), toml::Value::String(source.id.clone()));
            table.insert("kind".into(), toml::Value::String(source.kind.as_str().into()));
            table.insert("path".into(), text(&source.path)?);
            sources.push(toml::Value::Table(table));
        }
        document.insert("source".into(), toml::Value::Array(sources));
        let layers: toml::Table = self
            .layers
            .iter()
            .map(|(layer, source)| (layer.as_str().to_owned(), toml::Value::String(source.to_owned())))
            .collect();
        document.insert("layers".into(), toml::Value::Table(layers));
        let mut output = toml::Table::new();
        output.insert("dir".into(), text(&self.output.dir)?);
        for (key, value) in [
            ("realm", &self.output.realm),
            ("channel", &self.output.channel),
            ("package", &self.output.package),
        ] {
            if let Some(value) = value {
                output.insert(key.into(), toml::Value::String(value.clone()));
            }
        }
        document.insert("output".into(), toml::Value::Table(output));
        if !self.options.is_empty() {
            let options: toml::Table = self
                .options
                .iter()
                .map(|(name, value)| {
                    let value = match value {
                        OptionValue::Flag(flag) => toml::Value::Boolean(*flag),
                        OptionValue::Number(count) => {
                            toml::Value::Integer(i64::try_from(*count).unwrap_or(i64::MAX))
                        }
                        OptionValue::Text(text) => toml::Value::String(text.clone()),
                        OptionValue::List(items) => {
                            toml::Value::Array(items.iter().cloned().map(toml::Value::String).collect())
                        }
                    };
                    (name.clone(), value)
                })
                .collect();
            document.insert("options".into(), toml::Value::Table(options));
        }
        toml::to_string(&document).map_err(|reason| RecipeError(reason.to_string()))
    }

    /// The `convert` command line the recipe stands for: its client and server folders, `--out` and its options.
    pub fn convert_args(&self) -> Result<Vec<OsString>, RecipeError> {
        self.check()?;
        let source = |id: &str| {
            self.sources
                .iter()
                .find(|source| source.id == id)
                .expect("checked")
        };
        let client = source(
            self.layers
                .complete_client()
                .map_err(|choice| RecipeError(choice.to_string()))?,
        );
        let mut args: Vec<OsString> = vec![
            "cs-convert".into(),
            "convert".into(),
            "--client".into(),
            client.path.clone().into(),
            "--out".into(),
            self.output.dir.clone().into(),
        ];
        // CONV-072: a look's source supplies the layers it is chosen for.
        if let Some((look, layers)) = self
            .layers
            .look()
            .map_err(|choice| RecipeError(choice.to_string()))?
        {
            let look = source(look);
            for layer in layers {
                let option = match layer {
                    Layer::FrontEnd => "--front-end-client",
                    _ => "--hud-client",
                };
                args.extend([option.into(), look.path.clone().into()]);
            }
        }
        if let Some(server) = self.layers.server().map(source) {
            if server.path.is_file() {
                return error(format!(
                    "source {:?}: a build takes the folder that holds the backup and its maps, not the backup file",
                    server.id
                ));
            }
            args.extend(["--server".into(), server.path.clone().into()]);
        }
        let known = recipe_options();
        for (name, value) in &self.options {
            args.extend(arguments(option(&known, name)?, value));
        }
        Ok(args)
    }
}

fn check_ids(sources: &[Source]) -> Result<(), RecipeError> {
    let mut ids = Vec::new();
    for source in sources {
        if !valid_id(&source.id) {
            return error(format!(
                "source id {:?}: use 1 to 64 lower-case letters, digits, - or _",
                source.id
            ));
        }
        if ids.contains(&source.id.as_str()) {
            return error(format!("source id {:?} is used twice", source.id));
        }
        ids.push(&source.id);
    }
    Ok(())
}

fn only_keys(what: &str, table: &toml::Table, known: &[&str]) -> Result<(), RecipeError> {
    match table.keys().find(|key| !known.contains(&key.as_str())) {
        Some(key) => error(format!("{what}: unknown key {key:?}")),
        None => Ok(()),
    }
}

fn array<'a>(document: &'a toml::Table, key: &str) -> Result<&'a [toml::Value], RecipeError> {
    match document.get(key) {
        None => Ok(&[]),
        Some(toml::Value::Array(items)) => Ok(items),
        Some(_) => error(format!("{key}: give [[{key}]] tables")),
    }
}

fn table<'a>(document: &'a toml::Table, key: &str) -> Result<Option<&'a toml::Table>, RecipeError> {
    match document.get(key) {
        None => Ok(None),
        Some(toml::Value::Table(table)) => Ok(Some(table)),
        Some(_) => error(format!("{key}: give a [{key}] table")),
    }
}

fn text_of<'a>(table: &'a toml::Table, key: &str, what: &str) -> Result<&'a str, RecipeError> {
    match table.get(key) {
        Some(toml::Value::String(text)) => Ok(text),
        Some(_) => error(format!("{what} {key}: give text")),
        None => error(format!("{what}: missing {key}")),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const GOOD: &str = r#"
format = 1

[[source]]
id = "client"
kind = "client"
path = "c"

[[source]]
id = "server"
kind = "server"
path = "/s"

[layers]
front_end = "client"
hud = "client"
zones = "client"
items = "client"
effects = "client"
strings = "client"
server = "server"

[output]
dir = "out"
realm = "my-realm"
channel = "live"
package = "ko1534.base@0.1.5"

[options]
jobs = 2
strict = true
server-programs = "programs"
ko-preview-npcs = [10, 20]
ko-neutral-town = true
npc-hostility = "literal"
ko-continuance = "stock"
"#;

    fn parse(text: &str) -> Result<Recipe, RecipeError> {
        Recipe::parse(text, Path::new("/base"))
    }

    /// A path relative to the recipe's folder, as the platform joins it (Windows joins with `\`).
    fn based(relative: &str) -> String {
        Path::new("/base").join(relative).to_str().unwrap().to_owned()
    }

    /// A recipe reads, resolves relative paths against its folder, writes back unchanged and stands for the
    /// `convert` command line with the same folders and options.
    #[test]
    fn conv_057_recipe_round_trip_and_command_line() {
        let recipe = parse(GOOD).unwrap();
        assert_eq!(recipe.sources[0].path, Path::new("/base/c"));
        assert_eq!(recipe.sources[1].path, Path::new("/s"));
        assert_eq!(recipe.output.dir, Path::new("/base/out"));
        // A path among the options is relative to the recipe's folder too.
        assert_eq!(
            recipe.options["server-programs"],
            OptionValue::Text(based("programs"))
        );
        assert_eq!(parse(&recipe.to_toml().unwrap()).unwrap(), recipe);
        let args: Vec<String> = recipe
            .convert_args()
            .unwrap()
            .into_iter()
            .map(|arg| arg.into_string().unwrap())
            .collect();
        assert_eq!(
            args,
            [
                "cs-convert".to_owned(),
                "convert".into(),
                "--client".into(),
                based("c"),
                "--out".into(),
                based("out"),
                "--server".into(),
                "/s".into(),
                "--jobs=2".into(),
                "--ko-continuance=stock".into(),
                "--ko-neutral-town".into(),
                "--ko-preview-npcs=10".into(),
                "--ko-preview-npcs=20".into(),
                "--npc-hostility=literal".into(),
                format!("--server-programs={}", based("programs")),
                "--strict".into(),
            ]
        );
    }

    /// `[options]` takes every `convert` option but the four a recipe gives in its own sections, read from
    /// `convert`'s own definition.
    #[test]
    fn conv_057_options_are_convert_s_own() {
        let names: Vec<String> = recipe_options().into_iter().map(|option| option.name).collect();
        for name in ["client", "server", "out", "only", "help"] {
            assert!(!names.iter().any(|known| known == name), "{name}");
        }
        for name in [
            "jobs",
            "all",
            "strict",
            "server-choices",
            "server-rates",
            "server-maps",
            "server-programs",
            "name-filter",
            "npc-hostility",
            "quest-random-rewards",
            "ko-familiars-enabled",
            "ko-rental-beginner-hours",
        ] {
            assert!(names.iter().any(|known| known == name), "{name}");
        }
        let known = recipe_options();
        let find = |name: &str| known.iter().find(|option| option.name == name).unwrap();
        assert_eq!(
            (find("server-programs").takes, find("server-programs").path),
            (Takes::Value, true)
        );
        assert_eq!(
            (find("server-maps").takes, find("server-maps").path),
            (Takes::Value, true)
        );
        assert_eq!(
            (find("strict").takes, find("strict").path),
            (Takes::Switch, false)
        );
        assert_eq!(find("ko-preview-npcs").takes, Takes::Values { empty: false });
        assert_eq!(find("ko-fortune-npcs").takes, Takes::Values { empty: true });
        // A value `convert` would refuse is refused here, in `convert`'s words.
        let error = parse(&GOOD.replacen("jobs = 2", "ko-rental-beginner-hours = 9000", 1))
            .unwrap_err()
            .0;
        assert!(
            error.starts_with("[options] ko-rental-beginner-hours: "),
            "{error}"
        );
        assert!(error.contains("9000"), "{error}");
        // A switch that defaults to on is given as a value.
        let off = parse(&GOOD.replacen("jobs = 2", "ko-familiars-enabled = false", 1)).unwrap();
        let args = off.convert_args().unwrap();
        assert!(args.iter().any(|arg| arg == "--ko-familiars-enabled=false"));
    }

    /// Unknown keys, bad source ids and bad values are errors that name them.
    #[test]
    fn conv_057_recipe_errors_name_what_is_wrong() {
        for (from, to, named) in [
            ("format = 1", "format = 2", "format 2"),
            ("format = 1", "format = 1\ncolour = 3", "unknown key \"colour\""),
            (
                "id = \"client\"",
                "id = \"client\"\nlabel = \"x\"",
                "unknown key \"label\"",
            ),
            ("kind = \"client\"", "kind = \"viewer\"", "kind \"viewer\""),
            (
                "hud = \"client\"",
                "hud = \"elsewhere\"",
                "no source has the id \"elsewhere\"",
            ),
            (
                "hud = \"client\"",
                "hud = \"client\"\nsky = \"client\"",
                "unknown layer \"sky\"",
            ),
            (
                "hud = \"client\"",
                "hud = \"server\"",
                "layer hud takes a client source",
            ),
            (
                "server = \"server\"",
                "server = \"client\"",
                "layer server takes a server source",
            ),
            (
                "dir = \"out\"",
                "dir = \"out\"\nformat = \"zip\"",
                "[output]: unknown key \"format\"",
            ),
            (
                "realm = \"my-realm\"",
                "realm = \"My Realm\"",
                "realm \"My Realm\"",
            ),
            (
                "package = \"ko1534.base@0.1.5\"",
                "package = \"ko1534.base\"",
                "<name>@<version>",
            ),
            ("jobs = 2", "jobs = 0", "[options] jobs"),
            ("jobs = 2", "jobs = 2\ncolour = true", "unknown option \"colour\""),
            (
                "npc-hostility = \"literal\"",
                "npc-hostility = \"angry\"",
                "[options] npc-hostility",
            ),
            ("strict = true", "strict = \"yes\"", "[options] strict"),
            (
                "jobs = 2",
                "jobs = 2\nclient = \"/elsewhere\"",
                "[options] client: not a recipe option",
            ),
            (
                "jobs = 2",
                "jobs = 2\nonly = [\"uif\"]",
                "[options] only: not a recipe option",
            ),
            (
                "ko-preview-npcs = [10, 20]",
                "ko-preview-npcs = []",
                "[options] ko-preview-npcs: give a list of at least one value",
            ),
            (
                "[[source]]\nid = \"client\"",
                "[[source]]\nid = \"Client!\"",
                "source id \"Client!\"",
            ),
        ] {
            assert!(GOOD.contains(from), "{from}");
            let error = parse(&GOOD.replacen(from, to, 1)).unwrap_err().0;
            assert!(error.contains(named), "{to}: {error}");
        }
        // S1: one client source for every client layer.
        let mixed = GOOD.replacen(
            "[[source]]\nid = \"server\"",
            "[[source]]\nid = \"other\"\nkind = \"client\"\npath = \"o\"\n\n[[source]]\nid = \"server\"",
            1,
        );
        let error = parse(&mixed.replacen("zones = \"client\"", "zones = \"other\"", 1))
            .unwrap_err()
            .0;
        assert!(error.contains("not yet supported"), "{error}");
        // CONV-072: the HUD from another client source is the look, a build option.
        let look = parse(&mixed.replacen("hud = \"client\"", "hud = \"other\"", 1)).unwrap();
        let args = look.convert_args().unwrap();
        let hud = args.iter().position(|arg| arg == "--hud-client").unwrap();
        assert!(std::path::Path::new(&args[hud + 1]).ends_with("o"), "{args:?}");
        assert!(!args.iter().any(|arg| arg == "--front-end-client"), "{args:?}");
        let error = parse(&GOOD.replacen("zones = \"client\"\n", "", 1))
            .unwrap_err()
            .0;
        assert!(error.contains("no client source chosen for zones"), "{error}");
        // A server-only option needs a server layer.
        let error = parse(&GOOD.replacen("server = \"server\"\n", "", 1))
            .unwrap_err()
            .0;
        assert!(
            error.contains("ko-neutral-town: needs a server source"),
            "{error}"
        );
        assert!(parse("format = 1\n[[source]\n").is_err());
    }
}
