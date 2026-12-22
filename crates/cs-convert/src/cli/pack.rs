//! CONV-057: `cs-convert build --pack`. The converted package is packed into a release in this process, with the
//! engine's packing library (ENG-164): what `cs-pack build` and `cs-pack release` do without flags or configuration.

use std::{
    env, fs,
    io::Write,
    num::{NonZeroU64, NonZeroUsize},
    path::{Path, PathBuf},
    sync::{Arc, Mutex, PoisonError},
};

use cs_pack::{
    BuildOptions, PackError, PackageSpec, ProgressSink, ReleaseOptions, ReleaseReport, build_package,
    compose_release,
    cs_pack_core::{Channel, RealmId},
    time::{OffsetDateTime, UtcOffset, format_description::well_known::Rfc3339},
};

use crate::{
    cli::{Takes, recipe_options},
    studio::{OptionValue, Recipe},
    writer::PACKAGE_NAME,
};

/// The release store's folder, in the output folder.
pub(crate) const STORE: &str = "store";

/// The package every conversion writes: `ko1534.base` at this converter's version.
pub(crate) fn built_package() -> PackageSpec {
    format!("{PACKAGE_NAME}@{}", env!("CARGO_PKG_VERSION"))
        .parse()
        .expect("the package name and version parse")
}

/// The release `--pack` composes.
#[derive(Clone, Debug, PartialEq, Eq)]
pub(crate) struct Release {
    pub(crate) realm: RealmId,
    pub(crate) channel: Channel,
    pub(crate) number: NonZeroU64,
    pub(crate) created: OffsetDateTime,
}

impl Release {
    /// The release of a recipe's `[output]`: its realm and channel, which `--pack` needs, release `number`, created
    /// at `created` (RFC 3339) or else at `SOURCE_DATE_EPOCH`, as `cs-pack release` takes them. A package the recipe
    /// names must be the one the build writes.
    pub(crate) fn from_recipe(
        recipe: &Recipe,
        number: NonZeroU64,
        created: Option<&str>,
    ) -> Result<Self, String> {
        let output = &recipe.output;
        let needed = |key: &str, value: &Option<String>| {
            value
                .clone()
                .ok_or_else(|| format!("--pack needs [output] {key} in the recipe"))
        };
        let realm = needed("realm", &output.realm)?;
        let realm = realm
            .parse()
            .map_err(|reason| format!("[output] realm {realm:?}: {reason}"))?;
        let channel = needed("channel", &output.channel)?;
        let channel = channel
            .parse()
            .map_err(|reason| format!("[output] channel {channel:?}: {reason}"))?;
        if let Some(package) = &output.package {
            let built = built_package();
            if package.parse::<PackageSpec>().ok() != Some(built.clone()) {
                return Err(format!(
                    "[output] package {package:?}: this build writes {built}; give that, or leave package out"
                ));
            }
        }
        Ok(Self {
            realm,
            channel,
            number,
            created: created_time(created)?,
        })
    }

    /// The release store may not hold a source, nor be inside one; nothing is written into a source.
    pub(crate) fn check_store(&self, recipe: &Recipe) -> Result<(), String> {
        let store = resolve(&recipe.output.dir.join(STORE));
        let known = recipe_options();
        let option_paths = recipe.options.iter().filter(|(name, _)| {
            known
                .iter()
                .any(|option| option.name == **name && option.path && option.takes == Takes::Value)
        });
        let inputs = recipe
            .sources
            .iter()
            .map(|source| (format!("the source {:?}", source.id), source.path.clone()))
            .chain(option_paths.filter_map(|(name, value)| match value {
                OptionValue::Text(path) => Some((format!("[options] {name}"), PathBuf::from(path))),
                _ => None,
            }));
        for (what, path) in inputs {
            let path = resolve(&path);
            if store.starts_with(&path) || path.starts_with(&store) {
                return Err(format!(
                    "--pack writes the release store {}, which overlaps {what} ({})",
                    store.display(),
                    path.display()
                ));
            }
        }
        Ok(())
    }

    /// Builds the package folder in `out` into the release store `out/store` and composes the release of it. The
    /// packing library's warnings (ENG-164) are written to `warnings`, one per line, in the order it gives them, as
    /// `cs-pack build` and `cs-pack release` print them; they are written once the packing is done, before any error.
    pub(crate) fn pack(
        &self,
        out: &Path,
        jobs: Option<NonZeroUsize>,
        warnings: &mut dyn Write,
    ) -> Result<ReleaseReport, PackError> {
        self.pack_folder(&out.join(PACKAGE_NAME), &out.join(STORE), jobs, warnings)
    }

    /// As [`Release::pack`], for the package folder `package` into the release store `store` (CONV-080).
    pub(crate) fn pack_folder(
        &self,
        package: &Path,
        store: &Path,
        jobs: Option<NonZeroUsize>,
        warnings: &mut dyn Write,
    ) -> Result<ReleaseReport, PackError> {
        let sink = Arc::new(Warnings::default());
        let result = self.pack_reporting(package, store, jobs, &sink);
        for warning in sink.take() {
            let _ = writeln!(warnings, "{warning}");
        }
        result
    }

    fn pack_reporting(
        &self,
        package: &Path,
        store: &Path,
        jobs: Option<NonZeroUsize>,
        sink: &Arc<Warnings>,
    ) -> Result<ReleaseReport, PackError> {
        let mut build = BuildOptions::new(package, store);
        build.jobs = jobs;
        build.progress = Some(Arc::clone(sink) as Arc<dyn ProgressSink>);
        let built = build_package(&build)?;
        let mut release = ReleaseOptions::new(
            store.to_owned(),
            self.realm.clone(),
            self.channel.clone(),
            self.number,
            self.created,
            vec![built.package],
        );
        release.progress = Some(Arc::clone(sink) as Arc<dyn ProgressSink>);
        compose_release(&release)
    }
}

/// The warnings the engine's packing library reports to its progress sink (ENG-164), held in the order they come.
/// The library drops its warnings without a sink, and a sink must be shareable across threads, so they are held here
/// and written where the caller's own messages go.
#[derive(Default)]
pub(crate) struct Warnings(Mutex<Vec<String>>);

impl Warnings {
    /// The warnings held so far, oldest first; they are no longer held.
    pub(crate) fn take(&self) -> Vec<String> {
        std::mem::take(&mut *self.0.lock().unwrap_or_else(PoisonError::into_inner))
    }
}

impl ProgressSink for Warnings {
    fn diagnostic(&self, message: &str) {
        self.0
            .lock()
            .unwrap_or_else(PoisonError::into_inner)
            .push(message.to_owned());
    }
}

/// The release time from `--created` (RFC 3339), or else from `SOURCE_DATE_EPOCH` (Unix seconds), in UTC: the
/// rule of `cs-pack release`.
pub(crate) fn created_time(explicit: Option<&str>) -> Result<OffsetDateTime, String> {
    match explicit {
        Some(text) => OffsetDateTime::parse(text, &Rfc3339)
            .map_err(|reason| format!("--created {text:?}: {reason}"))?
            .checked_to_offset(UtcOffset::UTC)
            .ok_or_else(|| format!("--created {text:?} is outside the representable UTC range")),
        None => {
            let epoch = env::var("SOURCE_DATE_EPOCH").map_err(|_| {
                "--pack needs --created, the release time, unless SOURCE_DATE_EPOCH is set".to_owned()
            })?;
            let seconds: i64 = epoch
                .parse()
                .map_err(|_| format!("SOURCE_DATE_EPOCH {epoch:?} is not a number of seconds"))?;
            OffsetDateTime::from_unix_timestamp(seconds)
                .map_err(|reason| format!("SOURCE_DATE_EPOCH: {reason}"))
        }
    }
}

/// `path` made absolute, through the real path of its longest existing part.
fn resolve(path: &Path) -> PathBuf {
    let path = std::path::absolute(path).unwrap_or_else(|_| path.to_owned());
    let mut missing = Vec::new();
    let mut current = path.as_path();
    loop {
        if let Ok(found) = fs::canonicalize(current) {
            return missing.iter().rev().fold(found, |found, part| found.join(part));
        }
        match (current.parent(), current.file_name()) {
            (Some(parent), Some(name)) => {
                missing.push(name.to_owned());
                current = parent;
            }
            _ => return path,
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::studio::{Choices, Layer, Output, Source, SourceKind};

    fn recipe(dir: &Path, output: Output) -> Recipe {
        let mut layers = Choices::default();
        for layer in Layer::ALL.into_iter().filter(|layer| *layer != Layer::Server) {
            layers.set(layer, "client");
        }
        Recipe {
            sources: vec![Source {
                id: "client".into(),
                kind: SourceKind::Client,
                path: dir.join("client"),
            }],
            layers,
            output: Output {
                dir: dir.join("out"),
                ..output
            },
            options: Default::default(),
        }
    }

    fn with(realm: Option<&str>, channel: Option<&str>, package: Option<&str>) -> Output {
        Output {
            dir: PathBuf::new(),
            realm: realm.map(str::to_owned),
            channel: channel.map(str::to_owned),
            package: package.map(str::to_owned),
        }
    }

    /// CONV-057: `--pack` takes the realm and channel of the recipe's `[output]`, and its package only when it is the
    /// one the build writes; the release time follows `cs-pack release`'s rule.
    #[test]
    fn conv_057_pack_reads_the_recipe_output() {
        let dir = Path::new("/recipes");
        let one = NonZeroU64::MIN;
        let at = Some("2026-01-02T03:04:05+01:00");
        let built = built_package().to_string();
        let release =
            Release::from_recipe(&recipe(dir, with(Some("my-realm"), Some("live"), None)), one, at).unwrap();
        assert_eq!(release.realm.to_string(), "my-realm");
        assert_eq!(release.channel.to_string(), "live");
        assert_eq!(release.created.unix_timestamp(), 1_767_319_445);
        assert_eq!(release.created.offset(), UtcOffset::UTC);
        assert!(
            Release::from_recipe(
                &recipe(dir, with(Some("my-realm"), Some("live"), Some(&built))),
                one,
                at
            )
            .is_ok()
        );
        for (output, named) in [
            (with(None, Some("live"), None), "--pack needs [output] realm"),
            (
                with(Some("my-realm"), None, None),
                "--pack needs [output] channel",
            ),
            (
                with(Some("my-realm"), Some("live"), Some("ko1534.base@0.0.1")),
                "this build writes ko1534.base@",
            ),
            (
                with(Some("my-realm"), Some("live"), Some("other@0.1.0")),
                "[output] package \"other@0.1.0\"",
            ),
        ] {
            let error = Release::from_recipe(&recipe(dir, output), one, at).unwrap_err();
            assert!(error.contains(named), "{error}");
        }
        let error = Release::from_recipe(
            &recipe(dir, with(Some("my-realm"), Some("live"), None)),
            one,
            Some("yesterday"),
        )
        .unwrap_err();
        assert!(error.starts_with("--created \"yesterday\""), "{error}");
    }

    /// ENG-164: the packing library drops its warnings without a sink; `--pack` gives it one, and writes what it
    /// reports to the command's standard error, in the library's order and wording. A string whose text uses a
    /// placeholder it does not declare (STR-005A) is one such warning.
    #[test]
    fn eng_164_the_packing_warnings_go_to_the_commands_stderr() {
        let dir = tempfile::tempdir().unwrap();
        let out = dir.path().join("out");
        let folder = out.join(PACKAGE_NAME);
        fs::create_dir_all(folder.join("strings/en")).unwrap();
        fs::write(
            folder.join("package.toml"),
            format!("name = '{PACKAGE_NAME}'\nversion = '1.0.0'\n"),
        )
        .unwrap();
        fs::write(
            folder.join("strings/en/demo.toml"),
            "demo.met = { text = \"{one} met {two}\", args = [\"one\"] }\n",
        )
        .unwrap();
        let release = Release {
            realm: "my-realm".parse().unwrap(),
            channel: "live".parse().unwrap(),
            number: NonZeroU64::MIN,
            created: OffsetDateTime::UNIX_EPOCH,
        };
        let mut stderr = Vec::new();
        release.pack(&out, None, &mut stderr).unwrap();
        let stderr = String::from_utf8(stderr).unwrap();
        assert!(
            stderr.lines().any(|line| line
                .contains("string demo.met (en): placeholder {two} is not among its declared args")),
            "{stderr}"
        );

        // The lines are those the library reports to a sink of its own, in its order.
        let reference = Arc::new(Warnings::default());
        let store = dir.path().join("reference-store");
        let mut build = BuildOptions::new(&folder, &store);
        build.progress = Some(Arc::clone(&reference) as Arc<dyn ProgressSink>);
        let built = build_package(&build).unwrap();
        let mut options = ReleaseOptions::new(
            &store,
            release.realm.clone(),
            release.channel.clone(),
            release.number,
            release.created,
            vec![built.package],
        );
        options.progress = Some(Arc::clone(&reference) as Arc<dyn ProgressSink>);
        compose_release(&options).unwrap();
        assert_eq!(stderr.lines().collect::<Vec<_>>(), reference.take());
    }

    /// The release store may not overlap a source.
    #[test]
    fn conv_057_the_store_stays_out_of_the_sources() {
        let dir = tempfile::tempdir().unwrap();
        let mut recipe = recipe(dir.path(), with(Some("my-realm"), Some("live"), None));
        fs::create_dir_all(&recipe.sources[0].path).unwrap();
        let release = Release {
            realm: "my-realm".parse().unwrap(),
            channel: "live".parse().unwrap(),
            number: NonZeroU64::MIN,
            created: OffsetDateTime::UNIX_EPOCH,
        };
        release.check_store(&recipe).unwrap();
        recipe.sources[0].path = dir.path().join("out").join(STORE).join("client");
        let error = release.check_store(&recipe).unwrap_err();
        assert!(error.contains("overlaps the source \"client\""), "{error}");
        recipe.sources[0].path = dir.path().join("client");
        recipe.output.dir = dir.path().join("client").join("out");
        assert!(release.check_store(&recipe).is_err());
    }
}
