//! The import studio's model (CONV-050 to CONV-057): sources and their scans, the index, the feature view, the
//! choices and the recipe. It has no window of its own; a window drives it.
//!
//! Nothing is ever written into a source: the studio writes only to its workspace (the scan cache) and to the recipe
//! path it is given, and refuses either inside a source.

mod catalogue;
pub mod character;
pub(crate) mod check;
mod choices;
pub(crate) mod detect;
pub(crate) mod expand;
mod features;
pub mod picker;
pub mod preview;
mod recipe;
mod record;
mod scan;
mod source;
#[cfg(test)]
pub(crate) mod tests;
pub mod window;

use std::{
    fmt, fs, io,
    path::{Path, PathBuf},
    sync::Arc,
};

pub use catalogue::{Entry, Filter, Index, Location};
pub use choices::{ChoiceError, Choices, Layer, Mismatch, NumberCheck, NumberKind, Severity, number_check};
pub use features::{Completeness, Feature, FeatureState, Features, MissingNeed, Need, Target};
pub use recipe::{OptionValue, Output, Recipe, RecipeError};
pub use record::{EntryKind, FileRecord, NOT_REFERENCED, Status, StatusKind, TableRecord};
pub use scan::{Cancel, HashCache, Progress, ScanError, ScanJob, ScanOutcome, SourceScan, scan};
pub use source::{Source, SourceKind, Version, valid_id};

use crate::plugin::Registry;

/// The studio's folder: the scan cache and the recipes (CONV-050).
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Workspace {
    dir: PathBuf,
}

impl Workspace {
    /// `<user data>/cs-convert/studio/`, where the system has a user data folder.
    pub fn default_dir() -> Option<PathBuf> {
        directories::BaseDirs::new().map(|dirs| dirs.data_dir().join("cs-convert").join("studio"))
    }

    /// Opens the workspace folder, creating it when missing.
    pub fn open(dir: &Path) -> io::Result<Self> {
        fs::create_dir_all(dir)?;
        Ok(Self {
            dir: fs::canonicalize(dir)?,
        })
    }

    pub fn dir(&self) -> &Path {
        &self.dir
    }

    /// The hash cache's file.
    pub fn cache_path(&self) -> PathBuf {
        self.dir.join("scan-cache.json")
    }

    /// The tables' column widths (CONV-051).
    pub fn columns_path(&self) -> PathBuf {
        self.dir.join("columns.toml")
    }

    /// The folder recipes are saved in by default.
    pub fn recipes_dir(&self) -> PathBuf {
        self.dir.join("recipes")
    }

    /// The folder looks are saved in by default (CONV-067).
    pub fn looks_dir(&self) -> PathBuf {
        self.dir.join("looks")
    }

    /// The studio's settings, from `settings.toml` in the workspace; the defaults when it is missing or unreadable.
    pub fn settings(&self) -> Settings {
        Settings::read(&self.dir)
    }

    /// Saves the studio's settings to `settings.toml` in the workspace.
    pub fn save_settings(&self, settings: &Settings) -> io::Result<()> {
        let text =
            toml::to_string(settings).map_err(|error| io::Error::new(io::ErrorKind::InvalidData, error))?;
        fs::write(self.dir.join(SETTINGS), text)
    }
}

/// The studio's settings file in the workspace.
pub const SETTINGS: &str = "settings.toml";

/// The studio's settings.
#[derive(Clone, Debug, Default, PartialEq, Eq, serde::Serialize, serde::Deserialize)]
pub struct Settings {
    /// The Blender program the character export saves its `.blend` with (CONV-068).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub blender: Option<PathBuf>,
}

impl Settings {
    /// The settings of the workspace folder `dir`, without creating it; the defaults when there are none.
    pub fn read(dir: &Path) -> Self {
        fs::read_to_string(dir.join(SETTINGS))
            .ok()
            .and_then(|text| toml::from_str(&text).ok())
            .unwrap_or_default()
    }
}

/// An operation the studio refused.
#[derive(Debug)]
pub enum StudioError {
    Io(io::Error),
    /// A path that would put the workspace or a recipe inside a source, or a source inside the workspace.
    InsideSource(String),
    UnknownSource(String),
    DuplicateId(String),
    Choice(ChoiceError),
    Recipe(RecipeError),
    Scan(ScanError),
}

impl fmt::Display for StudioError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::Io(error) => error.fmt(f),
            Self::InsideSource(reason) => f.write_str(reason),
            Self::UnknownSource(id) => write!(f, "no source has the id {id:?}"),
            Self::DuplicateId(id) => write!(f, "a source already has the id {id:?}"),
            Self::Choice(error) => error.fmt(f),
            Self::Recipe(error) => error.fmt(f),
            Self::Scan(error) => error.fmt(f),
        }
    }
}

impl std::error::Error for StudioError {}

impl From<io::Error> for StudioError {
    fn from(error: io::Error) -> Self {
        Self::Io(error)
    }
}

/// The studio's state: its sources, their last scans, and the choices.
pub struct Studio {
    workspace: Workspace,
    sources: Vec<Source>,
    /// Shared, so a catalogue can be rebuilt on another thread without copying them (CONV-050).
    scans: Vec<Arc<SourceScan>>,
    choices: Choices,
    /// CONV-055 (Q-2219): where the chosen server source's missing maps come from.
    maps_from: MapsFrom,
    /// The hash cache; `None` until a scan reads it, and while a scan's thread holds it.
    cache: Option<HashCache>,
    features: Features,
}

/// CONV-055 (Q-2219): the "maps from" choice. By default the first server source that offers the maps the chosen one
/// lacks; the operator may pick another offer or turn it off.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub enum MapsFrom {
    #[default]
    Offered,
    Off,
    Source(String),
}

/// The convert option the "maps from" choice is saved as.
const SERVER_MAPS: &str = "server-maps";

impl Studio {
    /// Opens a studio on `workspace`. Its hash cache is read by the first scan, on the scan's thread (CONV-050).
    pub fn open(workspace: Workspace) -> Self {
        Self {
            workspace,
            sources: Vec::new(),
            scans: Vec::new(),
            choices: Choices::default(),
            maps_from: MapsFrom::default(),
            cache: None,
            features: Features::stock(),
        }
    }

    /// CONV-055 (Q-2219): the server sources that can supply the maps the chosen server source lacks: other scanned
    /// server sources of its version that have a map for every zone, as the feature view's "supplied by" names them.
    /// None when no server is chosen or it lacks no map.
    pub fn maps_from_offers(&self) -> Vec<String> {
        let Some(chosen) = self.choices.server().and_then(|id| self.scan_of(id)) else {
            return Vec::new();
        };
        if chosen.zones_without_map.as_ref().is_none_or(Vec::is_empty) {
            return Vec::new();
        }
        self.scans
            .iter()
            .filter(|scan| {
                scan.source.kind == SourceKind::Server
                    && scan.source.id != chosen.source.id
                    && scan.version == chosen.version
                    && scan.zones_without_map.as_ref().is_some_and(Vec::is_empty)
            })
            .map(|scan| scan.source.id.clone())
            .collect()
    }

    /// The "maps from" choice as it stands.
    pub fn maps_from_choice(&self) -> &MapsFrom {
        &self.maps_from
    }

    /// The source the chosen server's missing maps are taken from, when one is: the choice, if it is still offered.
    pub fn maps_from(&self) -> Option<String> {
        let offers = self.maps_from_offers();
        match &self.maps_from {
            MapsFrom::Off => None,
            MapsFrom::Offered => offers.into_iter().next(),
            MapsFrom::Source(id) => offers.into_iter().find(|offer| offer == id),
        }
    }

    /// Sets the "maps from" choice.
    pub fn set_maps_from(&mut self, choice: MapsFrom) {
        self.maps_from = choice;
    }

    pub fn workspace(&self) -> &Workspace {
        &self.workspace
    }

    pub fn sources(&self) -> &[Source] {
        &self.sources
    }

    /// Adds a source under a new id (`client-1`, `server-1`, …). A source may not hold the workspace, nor the
    /// workspace the source.
    pub fn add_source(&mut self, kind: SourceKind, path: &Path) -> Result<String, StudioError> {
        let id = self.new_id(kind);
        self.add_source_with_id(&id, kind, path)?;
        Ok(id)
    }

    /// As [`Self::add_source`], for a path already made canonical by [`resolve_source_path`] on another thread.
    pub fn add_resolved(&mut self, kind: SourceKind, path: PathBuf) -> Result<String, StudioError> {
        let id = self.new_id(kind);
        self.add_resolved_source(&id, kind, path)?;
        Ok(id)
    }

    fn new_id(&self, kind: SourceKind) -> String {
        (1..)
            .map(|n| format!("{kind}-{n}"))
            .find(|id| self.source(id).is_none())
            .expect("an unused id")
    }

    fn check_new_id(&self, id: &str) -> Result<(), StudioError> {
        if !valid_id(id) {
            return Err(StudioError::Recipe(RecipeError(format!(
                "source id {id:?}: use 1 to 64 lower-case letters, digits, - or _"
            ))));
        }
        if self.source(id).is_some() {
            return Err(StudioError::DuplicateId(id.to_owned()));
        }
        Ok(())
    }

    pub fn add_source_with_id(&mut self, id: &str, kind: SourceKind, path: &Path) -> Result<(), StudioError> {
        self.check_new_id(id)?;
        let path = fs::canonicalize(path)?;
        self.add_resolved_source(id, kind, path)
    }

    /// Adds a source whose path is already canonical (from [`resolve_source_path`], on another thread): no file is
    /// read (CONV-050).
    pub fn add_resolved_source(
        &mut self,
        id: &str,
        kind: SourceKind,
        path: PathBuf,
    ) -> Result<(), StudioError> {
        self.check_new_id(id)?;
        let workspace = self.workspace.dir();
        if workspace.starts_with(&path) || path.starts_with(workspace) {
            return Err(StudioError::InsideSource(format!(
                "{}: the studio's workspace {} may not be inside a source, nor a source inside it",
                path.display(),
                workspace.display()
            )));
        }
        self.sources.push(Source {
            id: id.to_owned(),
            kind,
            path,
        });
        Ok(())
    }

    /// Removes a source with its scan and every choice of it.
    pub fn remove_source(&mut self, id: &str) -> bool {
        let before = self.sources.len();
        self.sources.retain(|source| source.id != id);
        self.scans.retain(|scan| scan.source.id != id);
        self.choices.forget(id);
        self.sources.len() != before
    }

    pub fn source(&self, id: &str) -> Option<&Source> {
        self.sources.iter().find(|source| source.id == id)
    }

    /// Scans every source on the caller's thread, then saves the hash cache.
    pub fn scan(
        &mut self,
        registry: &Registry,
        progress: &mut dyn FnMut(Progress),
        cancel: &Cancel,
    ) -> Result<(), StudioError> {
        let cache = self
            .cache
            .get_or_insert_with(|| HashCache::load(&self.workspace.cache_path()));
        let scans = scan(&self.sources, cache, registry, progress, cancel).map_err(StudioError::Scan)?;
        self.scans = scans.into_iter().map(Arc::new).collect();
        cache.save(&self.workspace.cache_path())?;
        Ok(())
    }

    /// Starts scanning every source on a thread of its own, with a pool as wide as the machine; give the result to
    /// `finish_scan`.
    pub fn start_scan(
        &mut self,
        registry: Arc<Registry>,
        progress: impl FnMut(Progress) + Send + 'static,
    ) -> ScanJob {
        let gate = Arc::new(crate::sharing::Gate::new(crate::sharing::cores()));
        self.start_scan_gated(registry, gate, progress)
    }

    /// As [`Self::start_scan`], each step of the scan's pool passing `gate` (CONV-050). The scan's thread takes the
    /// hash cache until `finish_scan`.
    pub fn start_scan_gated(
        &mut self,
        registry: Arc<Registry>,
        gate: Arc<crate::sharing::Gate>,
        progress: impl FnMut(Progress) + Send + 'static,
    ) -> ScanJob {
        ScanJob::start(
            self.sources.clone(),
            self.cache.take(),
            self.workspace.cache_path(),
            registry,
            gate,
            progress,
        )
    }

    /// Takes a finished scan's result (sources removed meanwhile are dropped). The scan's thread saved the hash cache
    /// and built the catalogue: the catalogue is returned when it still describes the scans kept, else `None`
    /// (build it with [`Self::index`]).
    pub fn finish_scan(&mut self, job: ScanJob) -> Result<Option<Index>, StudioError> {
        self.finish_scan_outcome(job.join())
    }

    /// As [`Self::finish_scan`], with the outcome of a joined scan.
    pub fn finish_scan_outcome(&mut self, outcome: ScanOutcome) -> Result<Option<Index>, StudioError> {
        self.cache = outcome.cache;
        let scans = outcome.scans.map_err(StudioError::Scan)?;
        let scanned = scans.len();
        let scans = scans
            .into_iter()
            .filter(|scan| self.sources.contains(&scan.source))
            .map(Arc::new)
            .collect();
        // T-CONV-11: the scans replaced are dropped off the window's thread.
        let replaced = std::mem::replace(&mut self.scans, scans);
        std::thread::spawn(move || drop(replaced));
        outcome.saved?;
        Ok(outcome.index.filter(|_| self.scans.len() == scanned))
    }

    /// The last scans, in source order.
    pub fn scans(&self) -> &[Arc<SourceScan>] {
        &self.scans
    }

    pub fn scan_of(&self, id: &str) -> Option<&SourceScan> {
        self.scans
            .iter()
            .find(|scan| scan.source.id == id)
            .map(AsRef::as_ref)
    }

    /// The catalogue of every scanned source (CONV-053).
    pub fn index(&self) -> Index {
        Index::build(self.scans.iter().map(AsRef::as_ref))
    }

    pub fn features(&self) -> &Features {
        &self.features
    }

    /// Each feature's state from one source (CONV-054).
    pub fn features_for_source(&self, id: &str) -> Vec<FeatureState> {
        self.features.for_source(&self.scans, id)
    }

    /// Each feature's state from the current choices (CONV-054, CONV-055).
    pub fn features_for_choices(&self) -> Result<Vec<FeatureState>, StudioError> {
        let client = self.choices.client().map_err(StudioError::Choice)?;
        Ok(self
            .features
            .for_choices(&self.scans, client, self.choices.server()))
    }

    pub fn choices(&self) -> &Choices {
        &self.choices
    }

    /// Chooses `source` for `layer`. A choice that mixes client sources is kept, and reported by
    /// `features_for_choices`, `number_check` and `recipe` as not yet supported.
    pub fn choose(&mut self, layer: Layer, source: &str) -> Result<(), StudioError> {
        let kind = self
            .source(source)
            .map(|source| source.kind)
            .ok_or_else(|| StudioError::UnknownSource(source.to_owned()))?;
        if kind != layer.source_kind() {
            return Err(StudioError::Choice(ChoiceError::WrongKind {
                layer,
                source: source.to_owned(),
                kind,
            }));
        }
        self.choices.set(layer, source);
        Ok(())
    }

    /// Clears the choice of `layer`.
    pub fn clear_choice(&mut self, layer: Layer) {
        self.choices.clear(layer);
    }

    /// Takes a recipe's sources and choices (CONV-057): sources the recipe does not list are removed with their
    /// scans, and the recipe's are added under its ids. A source whose folder or file is missing is refused, and
    /// the studio is left as it was.
    pub fn load_recipe(&mut self, recipe: &Recipe) -> Result<(), StudioError> {
        self.load_recipe_with(recipe, |loaded, id, kind, path| {
            loaded.add_source_with_id(id, kind, path)
        })
    }

    /// As [`Self::load_recipe`], for a recipe whose source paths are already canonical (from
    /// [`resolve_recipe`], on another thread): no file is read (CONV-050).
    pub fn load_resolved_recipe(&mut self, recipe: &Recipe) -> Result<(), StudioError> {
        self.load_recipe_with(recipe, |loaded, id, kind, path| {
            loaded.add_resolved_source(id, kind, path.to_owned())
        })
    }

    fn load_recipe_with(
        &mut self,
        recipe: &Recipe,
        add: impl Fn(&mut Self, &str, SourceKind, &Path) -> Result<(), StudioError>,
    ) -> Result<(), StudioError> {
        let mut loaded = Self {
            workspace: self.workspace.clone(),
            sources: Vec::new(),
            scans: Vec::new(),
            choices: Choices::default(),
            // Q-2219: a loaded recipe's maps come from the source its `server-maps` names, or from none.
            maps_from: MapsFrom::Off,
            cache: None,
            features: self.features.clone(),
        };
        // CONV-057 (Q-2219): every listed source is kept, one no layer chooses (named only by an option) included.
        for source in &recipe.sources {
            add(&mut loaded, &source.id, source.kind, &source.path)?;
        }
        if let Some(OptionValue::Text(path)) = recipe.options.get(SERVER_MAPS)
            && let Some(source) = loaded
                .sources
                .iter()
                .find(|source| source.kind == SourceKind::Server && source.path == Path::new(path))
        {
            loaded.maps_from = MapsFrom::Source(source.id.clone());
        }
        for (layer, source) in recipe.layers.iter() {
            loaded.choose(layer, source)?;
        }
        loaded.scans = self
            .scans
            .iter()
            .filter(|scan| loaded.sources.contains(&scan.source))
            .cloned()
            .collect();
        loaded.cache = self.cache.take();
        // T-CONV-11: the studio replaced, with its scans, is dropped off the window's thread.
        let replaced = std::mem::replace(self, loaded);
        std::thread::spawn(move || drop(replaced));
        Ok(())
    }

    /// Chooses `source` for every client layer.
    pub fn choose_client(&mut self, source: &str) -> Result<(), StudioError> {
        for layer in Layer::ALL.into_iter().filter(|layer| *layer != Layer::Server) {
            self.choose(layer, source)?;
        }
        Ok(())
    }

    /// The item, monster and NPC number check between the chosen client and server, both ways (CONV-055).
    pub fn number_check(&self) -> Result<NumberCheck, StudioError> {
        let client = self.choices.complete_client().map_err(StudioError::Choice)?;
        let server = self
            .choices
            .server()
            .ok_or(StudioError::Choice(ChoiceError::MissingServer))?;
        let scanned = |id: &str| {
            self.scan_of(id)
                .ok_or_else(|| StudioError::UnknownSource(format!("{id} (not scanned yet)")))
        };
        Ok(number_check(scanned(client)?, scanned(server)?))
    }

    /// The recipe of the current choices: the chosen sources, `output` and `options`. CONV-055 (Q-2219): the "maps
    /// from" source is kept as a `[[source]]` and named by the `server-maps` option, which replaces one the options
    /// give; with the choice off, an option naming a studio source is dropped.
    pub fn recipe(&self, output: Output, options: Vec<(String, OptionValue)>) -> Result<Recipe, StudioError> {
        let maps_from = self.maps_from();
        let options = self.recipe_options(options);
        let mut chosen: Vec<&str> = self.choices.iter().map(|(_, source)| source).collect();
        if let Some(id) = &maps_from {
            chosen.push(id);
        }
        let recipe = Recipe {
            sources: self
                .sources
                .iter()
                .filter(|source| chosen.contains(&source.id.as_str()))
                .cloned()
                .collect(),
            layers: self.choices.clone(),
            output,
            options: options.into_iter().collect(),
        };
        recipe.check().map_err(StudioError::Recipe)?;
        Ok(recipe)
    }

    /// The options a recipe of the current choices carries, from `options` (the loaded recipe's): CONV-055 (Q-2219)
    /// the "maps from" source named by `server-maps`, which replaces one the options give; with the choice off, an
    /// option naming a studio source is dropped.
    pub fn recipe_options(&self, mut options: Vec<(String, OptionValue)>) -> Vec<(String, OptionValue)> {
        let maps_from = self.maps_from();
        let names_a_source = |value: &OptionValue| {
            matches!(value, OptionValue::Text(path)
                if self.sources.iter().any(|source| source.path == Path::new(path)))
        };
        if maps_from.is_some() || self.maps_from == MapsFrom::Off {
            options.retain(|(name, value)| {
                name != SERVER_MAPS || (maps_from.is_none() && !names_a_source(value))
            });
        }
        if let Some(source) = maps_from.and_then(|id| self.sources.iter().find(|source| source.id == id)) {
            options.push((
                SERVER_MAPS.into(),
                OptionValue::Text(source.path.to_string_lossy().into_owned()),
            ));
        }
        options
    }

    /// Saves the recipe of the current choices at `path` (CONV-057). The path may not be inside a source.
    pub fn save_recipe(
        &self,
        path: &Path,
        output: Output,
        options: Vec<(String, OptionValue)>,
    ) -> Result<Recipe, StudioError> {
        let recipe = self.recipe(output, options)?;
        let text = recipe.to_toml().map_err(StudioError::Recipe)?;
        write_recipe(path, &text, &self.sources)?;
        Ok(recipe)
    }
}

/// A source's path made canonical, for [`Studio::add_resolved_source`]; run off the window's thread (CONV-050).
/// `count` with its noun: `one` for 1, `many` for any other count ("1 file", "2 files"). Every count the studio
/// says goes through it.
pub(crate) fn counted(count: usize, one: &str, many: &str) -> String {
    format!("{count} {}", if count == 1 { one } else { many })
}

pub fn resolve_source_path(path: &Path) -> io::Result<PathBuf> {
    fs::canonicalize(path)
}

/// Reads the recipe at `path` and makes its source paths canonical, for [`Studio::load_resolved_recipe`]; run off
/// the window's thread (CONV-050). A missing source is refused as [`Studio::load_recipe`] refuses it.
pub fn resolve_recipe(path: &Path) -> Result<Recipe, StudioError> {
    let mut recipe = Recipe::load(path).map_err(StudioError::Recipe)?;
    for source in &mut recipe.sources {
        source.path = fs::canonicalize(&source.path)?;
    }
    Ok(recipe)
}

/// Writes a recipe's text at `path`, which may not be inside any of `sources` (CONV-057).
pub fn write_recipe(path: &Path, text: &str, sources: &[Source]) -> Result<(), StudioError> {
    let folder = path
        .parent()
        .filter(|folder| !folder.as_os_str().is_empty())
        .unwrap_or(Path::new("."));
    fs::create_dir_all(folder)?;
    let folder = fs::canonicalize(folder)?;
    if let Some(source) = sources.iter().find(|source| folder.starts_with(&source.path)) {
        return Err(StudioError::InsideSource(format!(
            "{}: a recipe may not be saved inside the source {}",
            path.display(),
            source.id
        )));
    }
    fs::write(path, text)?;
    Ok(())
}
