//! CONV-050: the import studio's window, on the engine's tool shell (ENG-162), driving the studio model.
//!
//! The window is a set of tabs on the left (sources, index, features, choices, recipe, report, character) and the
//! preview on
//! the right (CONV-056), with a status line along the bottom. Each tab draws itself and returns what the operator
//! asked for as an [`Action`]; the window carries the actions out on the model, so they can also be run without a
//! display.
//!
//! CONV-050 (Q-1829): the window never waits. Its thread only lays out, draws and handles input; everything that
//! reads or writes a file, hashes, parses or converts runs on a worker, and the window takes the results in a later
//! frame:
//! - the system's dialog, on a thread of its own per dialog ([`PickerWorker`]);
//! - making a source's or recipe's paths canonical, and saving and loading recipes, on short threads of their own;
//! - scans on the scan's thread and pool, which also read and save the hash cache and build the catalogue;
//! - a catalogue rebuilt after a source is removed or a recipe loaded, on a thread of its own;
//! - previews on the preview worker, which also opens the converted package and reads its runtime profile; the
//!   engine's viewport then prepares the package (zones table, caches, renderer) and loads the subject on threads of
//!   its own;
//! - builds on a thread of their own;
//! - the Character tab's character data on a worker of its own, each dressing of its choices (with the items'
//!   assets it needs converted and the package opened) on another, and its looks saved and loaded on short threads
//!   of their own (CONV-066, CONV-067); while the tab is selected the preview side shows its dressed character;
//! - the tables' column widths, read when the window opens and written after the operator resizes a column, on short
//!   threads of their own (CONV-051).
//!
//! Each frame's own time (taking results, drawing, carrying out actions) is measured; a frame over
//! [`FRAME_BUDGET`] is logged on standard error. The engine's tool shell also times each whole frame, viewport and
//! drawing included, and logs one over the same budget.

pub(crate) mod character;
mod choices;
mod features;
mod grid;
mod index;
mod preview;
mod recipe;
mod report;
mod sources;
#[cfg(test)]
mod tests;
#[cfg(test)]
mod wait_tests;

use std::{
    collections::BTreeMap,
    io,
    path::{Path, PathBuf},
    sync::{Arc, Mutex},
    thread::JoinHandle,
    time::{Duration, Instant},
};

use cs_tool_shell::{
    Axis, Column, PaneId, PaneTree, Rect, ShellConfig, StatusLevel, StatusLine, Tabs, ToolApp, Ui,
    paint::Align,
};

use super::{
    Index, Layer, OptionValue, Output, Progress, Recipe, ScanError, ScanJob, SourceKind, SourceScan, Studio,
    StudioError, Workspace,
    character::{DataRequest, DataWorker, DressWorker},
    picker::{HostPicker, PickerWorker},
    preview::{Finished, Outcome, PreviewRequest, PreviewWorker},
};
use crate::{
    plugin::Registry,
    sharing::{Gate, cores},
};
pub use character::CharacterAction;

/// The longest a frame's own work may take (T-CONV-11).
pub const FRAME_BUDGET: Duration = Duration::from_millis(100);

const TABS: PaneId = PaneId(1);
const PREVIEW: PaneId = PaneId(2);
const STATUS: PaneId = PaneId(3);

/// The Character tab's place among the tabs.
pub(crate) const CHARACTER_TAB: usize = 6;

/// Opens the studio window on `workspace`, with the sources given on the command line, and runs it until it is
/// closed. The sources given are scanned at once.
pub fn run(
    registry: Registry,
    workspace: Workspace,
    clients: &[PathBuf],
    servers: &[PathBuf],
) -> Result<(), String> {
    let mut window = StudioWindow::new(Studio::open(workspace), Arc::new(registry));
    window.set_picker(Box::new(super::picker::NativePicker));
    // The command line's sources are added before the window opens.
    for (kind, paths) in [(SourceKind::Client, clients), (SourceKind::Server, servers)] {
        for path in paths {
            window
                .studio
                .add_source(kind, path)
                .map_err(|error| format!("{} {}: {error}", kind_flag(kind), path.display()))?;
        }
    }
    if !window.studio.sources().is_empty() {
        window.apply(Action::Scan);
    }
    let mut config = ShellConfig::new("cs-convert studio");
    config.app_id = Some("cs-convert-studio".into());
    // The window opens the dialog itself, on its own worker, so that an action carries out a pick without a button
    // press (a typed path, a test) and each dialog keeps what it was opened for.
    config.picker = None;
    // The shell's frame timer logs a slow frame with its whole time (layout, the window's work, the viewport, drawing)
    // at the window's own budget.
    config.frame_threshold = FRAME_BUDGET;
    cs_tool_shell::run(config, &mut window).map_err(|error| error.to_string())
}

fn kind_flag(kind: SourceKind) -> &'static str {
    match kind {
        SourceKind::Client => "--client",
        SourceKind::Server => "--server",
    }
}

/// What a dialog is opened for.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum PickPurpose {
    /// A client folder, added and scanned at once.
    Client,
    /// A server folder, added and scanned at once.
    ServerFolder,
    /// A server backup file, added and scanned at once.
    ServerBackup,
    /// The recipe's output folder.
    Output,
    /// Where to save the recipe.
    SaveRecipe,
    /// A recipe to load.
    LoadRecipe,
    /// Where to save the Character tab's look (CONV-067).
    SaveLook,
    /// A look to load into the Character tab.
    LoadLook,
    /// Where to export the Character tab's dressed look (CONV-068).
    ExportGlb,
}

/// Whether the dialog's buttons may open it.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum Picking {
    /// No picker was supplied.
    Unavailable,
    Ready,
    /// A dialog is open.
    Open,
}

/// What the operator asked for in a frame.
#[derive(Clone, Debug, PartialEq)]
pub enum Action {
    /// Opens the system's dialog for this purpose, off the window's thread.
    Pick(PickPurpose),
    /// Adds a source by path (typed and confirmed, or chosen in the dialog). The path is checked off the window's
    /// thread; a source found to exist is added and scanned a few frames later, a missing one is refused.
    AddSource(SourceKind, PathBuf),
    RemoveSource(String),
    Scan,
    CancelScan,
    Choose(Layer, String),
    ClearChoice(Layer),
    ChooseClient(String),
    /// CONV-055 (Q-2219): where the chosen server's missing maps come from.
    MapsFrom(crate::studio::MapsFrom),
    /// Preview the index entry at this position of the catalogue.
    PreviewEntry(usize),
    PreviewFeature(String),
    /// Cancels the preview converting, or the viewport's load of the one converted (CONV-056, Q-1854).
    CancelPreview,
    /// The preview side's status line: the step a preview is at, or why it stopped (CONV-056, Q-1854).
    PreviewStatus(StatusLevel, String),
    SaveRecipe(PathBuf),
    LoadRecipe(PathBuf),
    Build,
    /// The Character tab's choices (CONV-066 to CONV-068).
    Character(CharacterAction),
}

/// A source's scan state (CONV-051).
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum ScanState {
    NotScanned,
    Scanning { done: usize, total: usize },
    Scanned,
    Cancelled,
    Failed(String),
}

impl ScanState {
    pub fn label(&self) -> String {
        match self {
            Self::NotScanned => "not scanned".into(),
            Self::Scanning { done, total } => format!("scanning {done} / {total}"),
            Self::Scanned => "scanned".into(),
            Self::Cancelled => "cancelled".into(),
            Self::Failed(why) => format!("failed: {why}"),
        }
    }
}

struct RunningScan {
    job: ScanJob,
    progress: Arc<Mutex<Option<Progress>>>,
}

/// A source path being checked and made canonical off the window's thread; the source is then added and scanned.
struct Adding {
    kind: SourceKind,
    path: PathBuf,
    handle: JoinHandle<io::Result<PathBuf>>,
}

/// A recipe saved or loaded off the window's thread.
enum RecipeIo {
    Saved(PathBuf, Result<(), StudioError>),
    Loaded(PathBuf, Result<Recipe, StudioError>),
}

/// T-CONV-11: drops `value` on another thread, so a large catalogue or set of scans that is replaced does not take
/// the frame's time.
pub(crate) fn drop_elsewhere<T: Send + 'static>(value: T) {
    std::thread::spawn(move || drop(value));
}

/// The times of the frames drawn so far: each frame's own work on the window's thread.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct FrameTimes {
    pub frames: usize,
    pub worst: Duration,
    /// Frames over [`FRAME_BUDGET`].
    pub over_budget: usize,
    pub last: Duration,
}

impl FrameTimes {
    /// Records a frame: `polled` taking the workers' results, `drawn` drawing, `applied` carrying out the actions.
    fn record(&mut self, polled: Duration, drawn: Duration, applied: Duration) {
        let took = polled + drawn + applied;
        self.frames += 1;
        self.last = took;
        self.worst = self.worst.max(took);
        if took > FRAME_BUDGET {
            self.over_budget += 1;
            eprintln!(
                "cs-convert studio: a frame took {} ms (the budget is {} ms): results {} ms, drawing {} ms, \
                 actions {} ms",
                took.as_millis(),
                FRAME_BUDGET.as_millis(),
                polled.as_millis(),
                drawn.as_millis(),
                applied.as_millis()
            );
        }
    }
}

/// CONV-051 (Q-1852): the tables' column widths kept in the workspace, read and written off the window's thread.
struct ColumnWidths {
    path: PathBuf,
    widths: grid::Widths,
    reading: Option<JoinHandle<Result<grid::Widths, String>>>,
    writing: Option<JoinHandle<Result<(), String>>>,
    /// Widths changed since they were last written.
    changed: bool,
}

impl ColumnWidths {
    fn open(workspace: &Workspace) -> Self {
        let path = workspace.columns_path();
        let reading = path.clone();
        Self {
            path,
            widths: grid::Widths::default(),
            reading: Some(std::thread::spawn(move || grid::Widths::read(&reading))),
            writing: None,
            changed: false,
        }
    }

    fn busy(&self) -> bool {
        self.reading.is_some() || self.writing.is_some() || self.changed
    }
}

/// A build on its own thread: the recipe's output folder and the exit code, or why it stopped.
struct RunningBuild {
    output: PathBuf,
    handle: JoinHandle<Result<u8, String>>,
}

/// What the last build did.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct BuildResult {
    pub output: PathBuf,
    pub result: Result<u8, String>,
}

/// The studio window's state.
pub struct StudioWindow {
    pub(crate) studio: Studio,
    registry: Arc<Registry>,
    panes: PaneTree,
    pub(crate) tabs: Tabs,
    pub(crate) status: StatusLine,
    pub(crate) sources: sources::SourcesTab,
    pub(crate) index: index::IndexTab,
    pub(crate) features: features::FeaturesTab,
    pub(crate) choices: choices::ChoicesTab,
    pub(crate) recipe: recipe::RecipeTab,
    pub(crate) report: report::ReportTab,
    pub(crate) preview: preview::PreviewTab,
    pub(crate) character: character::CharacterTab,
    /// The Character tab's worker: the chosen client's character data (CONV-066).
    character_worker: DataWorker,
    /// The source and scan whose character data was asked for last.
    character_requested: Option<(String, Arc<SourceScan>, Option<Arc<SourceScan>>)>,
    /// The Character tab's dressing worker: each dressing of its choices, items' assets converted on demand (CONV-066).
    dress_worker: DressWorker,
    /// The catalogue of the last scan.
    pub(crate) catalogue: Index,
    pub(crate) scan_states: BTreeMap<String, ScanState>,
    scan: Option<RunningScan>,
    /// A source was added while a scan ran: scan again when it ends.
    scan_again: bool,
    /// The scan pool's gate (CONV-050): as many threads as the machine has, two fewer while a preview converts.
    scan_gate: Arc<Gate>,
    build: Option<RunningBuild>,
    pub(crate) last_build: Option<BuildResult>,
    preview_worker: PreviewWorker,
    /// How long the last preview took to convert on the preview worker.
    pub(crate) last_preview_time: Option<Duration>,
    /// Since when the newest preview converts, and whether the status line said what the worker is at (Q-1854).
    pub(crate) converting_since: Option<(Instant, bool)>,
    picker: Option<PickerWorker<PickPurpose>>,
    adding: Vec<Adding>,
    recipe_io: Option<JoinHandle<RecipeIo>>,
    /// A catalogue rebuilt off the window's thread.
    /// T-CONV-11: the catalogue and its index rows, made off the window's thread.
    indexing: Option<JoinHandle<index::Prepared>>,
    pub(crate) frame_times: FrameTimes,
    column_widths: ColumnWidths,
}

impl StudioWindow {
    pub fn new(studio: Studio, registry: Arc<Registry>) -> Self {
        Self::with_cores(studio, registry, cores())
    }

    /// A window whose scan pool counts `cores` threads (the machine's, outside tests).
    pub(crate) fn with_cores(studio: Studio, registry: Arc<Registry>, cores: usize) -> Self {
        let scan_gate = Arc::new(Gate::new(cores));
        // Previews are temporary: the worker starts by removing the last window's.
        let preview_worker = PreviewWorker::start(
            Arc::clone(&registry),
            studio.workspace().clone(),
            Arc::clone(&scan_gate),
            cores,
        );
        let mut panes = PaneTree::new(TABS);
        panes.split(TABS, Axis::Horizontal, 0.55, PREVIEW);
        panes.split(TABS, Axis::Vertical, 0.96, STATUS);
        let recipe = recipe::RecipeTab::new(&studio);
        let character = character::CharacterTab::new(&studio);
        let character_worker = DataWorker::start(
            Arc::clone(&registry),
            studio.workspace().clone(),
            Arc::clone(&scan_gate),
            cores,
        );
        let dress_worker = DressWorker::start(Arc::clone(&registry), Arc::clone(&scan_gate), cores);
        let column_widths = ColumnWidths::open(studio.workspace());
        Self {
            studio,
            registry,
            panes,
            tabs: Tabs::new(
                [
                    "Sources",
                    "Index",
                    "Features",
                    "Choices",
                    "Recipe",
                    "Report",
                    "Character",
                ]
                .map(str::to_owned)
                .into(),
            ),
            status: StatusLine::new(),
            sources: sources::SourcesTab::new(),
            index: index::IndexTab::new(),
            features: features::FeaturesTab::new(),
            choices: choices::ChoicesTab::new(),
            recipe,
            report: report::ReportTab::new(),
            preview: preview::PreviewTab::new(),
            character,
            character_worker,
            character_requested: None,
            dress_worker,
            catalogue: Index::default(),
            scan_states: BTreeMap::new(),
            scan: None,
            scan_again: false,
            scan_gate,
            build: None,
            last_build: None,
            preview_worker,
            last_preview_time: None,
            converting_since: None,
            picker: None,
            adding: Vec::new(),
            recipe_io: None,
            indexing: None,
            frame_times: FrameTimes::default(),
            column_widths,
        }
    }

    /// Supplies the system's dialog; it runs on a thread of its own.
    pub fn set_picker(&mut self, picker: HostPicker) {
        self.picker = Some(PickerWorker::new(picker));
    }

    /// The times of the frames drawn so far.
    pub fn frame_times(&self) -> &FrameTimes {
        &self.frame_times
    }

    /// The scan pool's gate.
    pub fn scan_gate(&self) -> &Arc<Gate> {
        &self.scan_gate
    }

    fn picking(&self) -> Picking {
        match &self.picker {
            None => Picking::Unavailable,
            Some(picker) if picker.is_open() => Picking::Open,
            Some(picker) if picker.ready() => Picking::Ready,
            Some(_) => Picking::Unavailable,
        }
    }

    /// Whether the system's dialog is open.
    pub fn picker_open(&self) -> bool {
        self.picking() == Picking::Open
    }

    pub fn studio(&self) -> &Studio {
        &self.studio
    }

    pub fn scanning(&self) -> bool {
        self.scan.is_some()
    }

    pub fn building(&self) -> bool {
        self.build.is_some()
    }

    pub fn previewing(&self) -> bool {
        self.preview_worker.busy()
    }

    /// Whether a source path, a recipe, a catalogue or the column widths are still being handled off the window's
    /// thread.
    pub fn busy(&self) -> bool {
        !self.adding.is_empty()
            || self.recipe_io.is_some()
            || self.indexing.is_some()
            || self.column_widths.busy()
            || self.character.io.is_some()
    }

    /// Whether the Character tab's data or dressing is still being converted or read.
    pub fn character_busy(&self) -> bool {
        self.character_worker.busy() || self.dress_worker.busy() || self.character.exporting()
    }

    /// Every table of the window (CONV-051).
    fn grids(&mut self) -> [&mut grid::Grid; 12] {
        let [slots, items, variants, clips, used] = self.character.grids();
        [
            &mut self.sources.table,
            &mut self.index.table,
            &mut self.features.table,
            &mut self.features.missing.grid,
            &mut self.choices.check.grid,
            &mut self.report.list.grid,
            &mut self.preview.report.grid,
            slots,
            items,
            variants,
            clips,
            used,
        ]
    }

    /// CONV-051: takes the widths the operator changed, and reads and writes the kept widths off the window's thread.
    fn keep_column_widths(&mut self) {
        let mut resized = Vec::new();
        for grid in self.grids() {
            if grid.take_resized() {
                resized.push((grid.name, grid.widths()));
            }
        }
        for (name, widths) in resized {
            self.column_widths.widths.set(name, widths);
            self.column_widths.changed = true;
        }
        if self
            .column_widths
            .reading
            .as_ref()
            .is_some_and(JoinHandle::is_finished)
            && let Some(handle) = self.column_widths.reading.take()
        {
            match handle.join() {
                Ok(Ok(read)) => {
                    for grid in self.grids() {
                        if let Some(widths) = read.table(grid.name) {
                            grid.restore(widths);
                        }
                    }
                    // Widths the operator changed meanwhile win over those read.
                    self.column_widths.widths.fill_from(read);
                }
                Ok(Err(error)) => self.status.set(
                    StatusLevel::Warning,
                    format!(
                        "The column widths in {} were not read: {error}",
                        self.column_widths.path.display()
                    ),
                ),
                Err(_) => self.error("Reading the column widths stopped unexpectedly."),
            }
        }
        if self
            .column_widths
            .writing
            .as_ref()
            .is_some_and(JoinHandle::is_finished)
            && let Some(handle) = self.column_widths.writing.take()
        {
            match handle.join() {
                Ok(Ok(())) => {}
                Ok(Err(error)) => self.status.set(
                    StatusLevel::Warning,
                    format!("The column widths were not kept: {error}"),
                ),
                Err(_) => self.error("Writing the column widths stopped unexpectedly."),
            }
        }
        // Written once the kept widths were read, so none of them is lost, one write at a time.
        if self.column_widths.changed
            && self.column_widths.reading.is_none()
            && self.column_widths.writing.is_none()
        {
            self.column_widths.changed = false;
            let path = self.column_widths.path.clone();
            let text = self.column_widths.widths.to_toml();
            self.column_widths.writing = Some(std::thread::spawn(move || grid::Widths::write(&path, &text)));
        }
    }

    fn info(&mut self, text: impl Into<String>) {
        self.status.set(StatusLevel::Info, text);
    }

    fn error(&mut self, text: impl Into<String>) {
        self.status.set(StatusLevel::Error, text);
    }

    /// Carries out one action on the model.
    pub fn apply(&mut self, action: Action) {
        match action {
            Action::Pick(purpose) => self.open_picker(purpose),
            Action::AddSource(kind, path) => self.start_adding(kind, path),
            Action::RemoveSource(id) => {
                if self.scan.is_some() {
                    self.error("Wait for the scan to finish, or cancel it, before removing a source.");
                } else if self.studio.remove_source(&id) {
                    self.scan_states.remove(&id);
                    self.refresh();
                    self.info(format!("Removed source {id}. Nothing in it was changed."));
                }
            }
            Action::Scan => self.start_scan(),
            Action::CancelScan => {
                if let Some(scan) = &self.scan {
                    scan.job.cancel();
                    self.info("Cancelling the scan...");
                }
            }
            Action::Choose(layer, source) => match self.studio.choose(layer, &source) {
                Ok(()) => self.choices_changed(),
                Err(error) => self.error(error.to_string()),
            },
            Action::ClearChoice(layer) => {
                self.studio.clear_choice(layer);
                self.choices_changed();
            }
            Action::ChooseClient(source) => match self.studio.choose_client(&source) {
                Ok(()) => self.choices_changed(),
                Err(error) => self.error(error.to_string()),
            },
            Action::MapsFrom(choice) => {
                self.studio.set_maps_from(choice);
                self.choices_changed();
            }
            Action::PreviewEntry(position) => {
                let Some(entry) = self.catalogue.entries().get(position) else {
                    return;
                };
                let request = PreviewRequest::for_entry(&self.studio, entry);
                self.start_preview(request);
            }
            Action::PreviewFeature(feature) => {
                let request = PreviewRequest::for_feature(&self.studio, &feature);
                self.start_preview(request);
            }
            Action::CancelPreview => {
                if self.preview_worker.busy() {
                    self.preview_worker.cancel();
                    self.info("Cancelling the preview...");
                } else if let Some(line) = self.preview.cancel_load() {
                    self.status.set(StatusLevel::Warning, line);
                }
            }
            Action::PreviewStatus(level, text) => self.status.set(level, text),
            Action::SaveRecipe(path) => self.start_saving(path),
            Action::LoadRecipe(path) => self.start_loading(path),
            Action::Build => self.start_build(),
            Action::Character(action) => {
                if let Some((level, text)) = self.character.apply(action) {
                    self.status.set(level, text);
                }
            }
        }
    }

    /// Opens the system's dialog on its own thread; its path is taken by `poll` once it closes.
    fn open_picker(&mut self, purpose: PickPurpose) {
        let Some((kind, request)) = sources::SourcesTab::request(purpose)
            .or_else(|| self.recipe.request(purpose))
            .or_else(|| self.character.request(purpose))
        else {
            return;
        };
        match self
            .picker
            .as_mut()
            .map(|picker| picker.open(purpose, kind, request))
        {
            Some(true) => {}
            Some(false) => self.error("The system's dialog is already open."),
            None => self.error("No system dialog is available: type the path instead."),
        }
    }

    /// Takes a path chosen in the system's dialog.
    fn picked(&mut self, purpose: PickPurpose, path: Option<PathBuf>) {
        let Some(path) = path else {
            return;
        };
        match purpose {
            PickPurpose::Client => self.start_adding(SourceKind::Client, path),
            PickPurpose::ServerFolder | PickPurpose::ServerBackup => {
                self.start_adding(SourceKind::Server, path);
            }
            PickPurpose::Output | PickPurpose::SaveRecipe | PickPurpose::LoadRecipe => {
                let mut actions = Vec::new();
                self.recipe.picked(purpose, path, &mut actions);
                for action in actions {
                    self.apply(action);
                }
            }
            PickPurpose::SaveLook | PickPurpose::LoadLook | PickPurpose::ExportGlb => {
                let mut actions = Vec::new();
                self.character.picked(purpose, path, &mut actions);
                for action in actions {
                    self.apply(action);
                }
            }
        }
    }

    /// Makes a source's path canonical off the window's thread; `poll` adds the source.
    fn start_adding(&mut self, kind: SourceKind, path: PathBuf) {
        let resolving = path.clone();
        let handle = std::thread::spawn(move || super::resolve_source_path(&resolving));
        self.adding.push(Adding { kind, path, handle });
    }

    fn finish_adding(&mut self, adding: Adding) {
        let Adding { kind, path, handle } = adding;
        let resolved = match handle.join() {
            Ok(Ok(resolved)) => resolved,
            Ok(Err(error)) if error.kind() == io::ErrorKind::NotFound => {
                return self.error(format!(
                    "Not added: {} does not exist. Check the path and try again.",
                    path.display()
                ));
            }
            Ok(Err(error)) => return self.error(format!("Cannot add {}: {error}", path.display())),
            Err(_) => return self.error(format!("Cannot add {}: the path check stopped.", path.display())),
        };
        match self.studio.add_resolved(kind, resolved) {
            Ok(id) => {
                self.scan_states.insert(id.clone(), ScanState::NotScanned);
                self.info(format!("Added {kind} source {id}: {}.", path.display()));
                // CONV-050 (Q-1831): a source found to exist is scanned at once, after a scan still running.
                if self.scan.is_some() {
                    self.scan_again = true;
                } else {
                    self.start_scan();
                }
            }
            Err(error) => self.error(format!("Cannot add {}: {error}", path.display())),
        }
    }

    /// Saves the recipe of the current choices off the window's thread.
    fn start_saving(&mut self, path: PathBuf) {
        if self.recipe_io.is_some() {
            return self.error("A recipe is still being saved or loaded.");
        }
        let output = match self.recipe.output() {
            Ok(output) => output,
            Err(error) => return self.error(error),
        };
        let text = self
            .studio
            .recipe(output, self.recipe.options())
            .and_then(|recipe| recipe.to_toml().map_err(StudioError::Recipe));
        let text = match text {
            Ok(text) => text,
            Err(error) => return self.error(format!("Not saved: {error}")),
        };
        let sources = self.studio.sources().to_vec();
        self.recipe_io = Some(std::thread::spawn(move || {
            let saved = super::write_recipe(&path, &text, &sources);
            RecipeIo::Saved(path, saved)
        }));
    }

    /// Reads a recipe off the window's thread.
    fn start_loading(&mut self, path: PathBuf) {
        if self.recipe_io.is_some() {
            return self.error("A recipe is still being saved or loaded.");
        }
        self.recipe_io = Some(std::thread::spawn(move || {
            let loaded = super::resolve_recipe(&path);
            RecipeIo::Loaded(path, loaded)
        }));
    }

    fn finish_recipe_io(&mut self, io: RecipeIo) {
        match io {
            RecipeIo::Saved(path, Ok(())) => self.info(format!("Saved the recipe {}.", path.display())),
            RecipeIo::Saved(_, Err(error)) => self.error(format!("Not saved: {error}")),
            RecipeIo::Loaded(path, loaded) => {
                match loaded.and_then(|recipe| self.studio.load_resolved_recipe(&recipe).map(|()| recipe)) {
                    Ok(recipe) => {
                        // Each loaded source's state is its own: a recipe's source may reuse the id of a source
                        // it replaces.
                        self.scan_states.clear();
                        for source in self.studio.sources() {
                            let state = if self.studio.scan_of(&source.id).is_some() {
                                ScanState::Scanned
                            } else {
                                ScanState::NotScanned
                            };
                            self.scan_states.insert(source.id.clone(), state);
                        }
                        self.recipe.take(&recipe);
                        self.refresh();
                        self.info(format!(
                            "Loaded the recipe {}. Scan its sources to see their index.",
                            path.display()
                        ));
                    }
                    Err(error) => self.error(format!("Not loaded: {error}")),
                }
            }
        }
    }

    fn choices_changed(&mut self) {
        self.choices.refresh(&self.studio);
        self.features.refresh(&self.studio);
    }

    /// Rebuilds everything derived from the scans and the choices; the catalogue is rebuilt off the window's thread
    /// and shown once it is done.
    fn refresh(&mut self) {
        // The scans are shared, not copied.
        let scans: Vec<Arc<SourceScan>> = self.studio.scans().to_vec();
        let query = self.index.query();
        self.indexing = Some(std::thread::spawn(move || {
            index::Prepared::new(Index::build(scans.iter().map(AsRef::as_ref)), query)
        }));
        self.choices_changed();
    }

    /// Shows a prepared catalogue: the index tab and the report. T-CONV-11: the rows were made off the window's thread,
    /// and the catalogue it replaces is dropped off it too.
    fn show_catalogue(&mut self, prepared: index::Prepared) {
        let catalogue = self.index.take(prepared, &self.studio);
        drop_elsewhere(std::mem::replace(&mut self.catalogue, catalogue));
        self.report
            .refresh(&self.studio, &self.catalogue, self.last_build.as_ref());
    }

    fn start_scan(&mut self) {
        if self.scan.is_some() {
            return;
        }
        if self.studio.sources().is_empty() {
            self.error("Add a client folder or a server source first.");
            return;
        }
        let progress = Arc::new(Mutex::new(None));
        let shared = Arc::clone(&progress);
        let job = self.studio.start_scan_gated(
            Arc::clone(&self.registry),
            Arc::clone(&self.scan_gate),
            move |step| {
                if let Ok(mut slot) = shared.lock() {
                    *slot = Some(step);
                }
            },
        );
        for source in self.studio.sources() {
            self.scan_states
                .insert(source.id.clone(), ScanState::Scanning { done: 0, total: 0 });
        }
        self.scan = Some(RunningScan { job, progress });
        self.info("Scanning. Nothing is written into the sources.");
    }

    /// Takes what finished since the last frame: a dialog's path, sources and recipes, scan progress and results, a
    /// catalogue, a build, a preview. Never waits.
    pub fn poll(&mut self) {
        if let Some((purpose, path)) = self.picker.as_mut().and_then(PickerWorker::poll) {
            self.picked(purpose, path);
        }
        // Sources are added in the order they were asked for, whichever path check finishes first.
        while self
            .adding
            .first()
            .is_some_and(|adding| adding.handle.is_finished())
        {
            let adding = self.adding.remove(0);
            self.finish_adding(adding);
        }
        if self.recipe_io.as_ref().is_some_and(JoinHandle::is_finished)
            && let Some(handle) = self.recipe_io.take()
        {
            match handle.join() {
                Ok(io) => self.finish_recipe_io(io),
                Err(_) => self.error("Saving or loading the recipe stopped unexpectedly."),
            }
        }
        if self.indexing.as_ref().is_some_and(JoinHandle::is_finished)
            && let Some(handle) = self.indexing.take()
        {
            match handle.join() {
                Ok(catalogue) => self.show_catalogue(catalogue),
                Err(_) => self.error("Building the index stopped unexpectedly."),
            }
        }
        if let Some(scan) = &self.scan {
            if let Some(step) = scan.progress.lock().ok().and_then(|slot| slot.clone()) {
                let mut before = true;
                for source in self.studio.sources() {
                    let state = if source.id == step.source {
                        before = false;
                        ScanState::Scanning {
                            done: step.done,
                            total: step.total,
                        }
                    } else if before {
                        ScanState::Scanned
                    } else {
                        ScanState::Scanning { done: 0, total: 0 }
                    };
                    self.scan_states.insert(source.id.clone(), state);
                }
            }
            if scan.job.is_finished() {
                self.finish_scan();
            }
        }
        if self
            .build
            .as_ref()
            .is_some_and(|build| build.handle.is_finished())
        {
            self.finish_build();
        }
        if let Some(finished) = self.preview_worker.poll() {
            self.finish_preview(finished);
        } else if let Some((since, false)) = self.converting_since
            && since.elapsed() >= preview::LOAD_NOTE_AFTER
        {
            // CONV-056 (Q-1854): a conversion is never a silent wait either: past 30 s the status line says what the
            // preview worker is at.
            self.converting_since = Some((since, true));
            let title = self.preview.converting.clone().unwrap_or_default();
            self.status.set(
                StatusLevel::Warning,
                format!(
                    "Still converting the preview after {} s: {title}, the preview worker is {}. Cancel stops it.",
                    preview::LOAD_NOTE_AFTER.as_secs(),
                    self.preview_worker.step()
                ),
            );
        }
        self.poll_character();
        self.keep_column_widths();
    }

    /// CONV-066: takes the Character tab's data and looks, and once the tab was shown, asks the worker for the chosen
    /// client's data whenever the choice or its scan changed. Never waits.
    fn poll_character(&mut self) {
        if self.character.io.as_ref().is_some_and(JoinHandle::is_finished)
            && let Some(handle) = self.character.io.take()
        {
            match handle.join() {
                Ok(io) => {
                    let (level, text) = self.character.finish_io(io);
                    self.status.set(level, text);
                }
                Err(_) => self.error("Saving or loading the look stopped unexpectedly."),
            }
        }
        if let Some(finished) = self.character_worker.poll() {
            let source = self
                .character_requested
                .as_ref()
                .map(|(id, _, _)| id.clone())
                .unwrap_or_default();
            eprintln!(
                "cs-convert studio: character data of {source}: answered after {} ms",
                finished.took.as_millis()
            );
            match character::finished_state(&source, finished.outcome) {
                Some(character::DataState::Ready(data)) => {
                    let reused = data.reused;
                    let warning = data.warnings.first().cloned();
                    self.character.take_data(data);
                    let ready = if reused {
                        format!("The character data of {source} is ready (kept in the workspace).")
                    } else {
                        format!("The character data of {source} is converted and ready.")
                    };
                    match warning {
                        // A missing front-end profile is a warning, never an error (Q-1859).
                        Some(warning) => self
                            .status
                            .set(StatusLevel::Warning, format!("{ready} Warning: {warning}.")),
                        None => self.info(ready),
                    }
                }
                Some(state) => {
                    if let character::DataState::Failed(_, why) = &state {
                        self.error(format!("The character data of {source} did not convert: {why}"));
                    }
                    self.character.data = state;
                    self.character.refresh();
                }
                None => {}
            }
        }
        if let Some((level, text)) = self.character.poll_export() {
            self.status.set(level, text);
        }
        if let Some(finished) = self.dress_worker.poll() {
            eprintln!(
                "cs-convert studio: character dressing: answered after {} ms",
                finished.took.as_millis()
            );
            if let Some((level, text)) = self.character.take_dressed(finished.outcome) {
                self.status.set(level, text);
            }
        }
        if !self.character.opened {
            return;
        }
        if let Some(request) = self.character.dress_request() {
            self.dress_worker.request(request);
        }
        let wanted = self.studio.choices().client().ok().flatten().and_then(|id| {
            let source = self.studio.source(id)?.clone();
            let scan = self
                .studio
                .scans()
                .iter()
                .find(|scan| scan.source.id == id)
                .cloned()?;
            Some((source, scan))
        });
        // A chosen server source's items come with the data (Q-1859), once its scan is there.
        let server = self.studio.choices().server().and_then(|id| {
            self.studio
                .scans()
                .iter()
                .find(|scan| scan.source.id == id)
                .cloned()
        });
        let Some((source, scan)) = wanted else {
            if self.character_requested.take().is_some() {
                self.character_worker.cancel();
                self.character.data = character::DataState::None;
                self.character.refresh();
            }
            return;
        };
        let asked = self
            .character_requested
            .as_ref()
            .is_some_and(|(id, known, known_server)| {
                *id == source.id
                    && Arc::ptr_eq(known, &scan)
                    && match (known_server, &server) {
                        (None, None) => true,
                        (Some(known), Some(server)) => Arc::ptr_eq(known, server),
                        _ => false,
                    }
            });
        if asked {
            return;
        }
        self.character_requested = Some((source.id.clone(), Arc::clone(&scan), server.clone()));
        // Data of the same source stays shown while its new scan's data is read.
        let shown = self
            .character
            .ready()
            .is_some_and(|data| data.source.id == source.id);
        if !shown {
            self.character.data = character::DataState::Converting(source.id.clone());
            self.character.refresh();
        }
        self.character_worker
            .request(DataRequest { source, scan, server });
    }

    /// Waits for the Character tab's data and looks (for callers without frames).
    pub fn wait_for_character(&mut self) {
        self.poll();
        while self.character_worker.busy()
            || self.dress_worker.busy()
            || self.character.io.is_some()
            || self.character.exporting()
        {
            std::thread::sleep(Duration::from_millis(5));
            self.poll();
        }
    }

    fn finish_scan(&mut self) {
        let Some(scan) = self.scan.take() else {
            return;
        };
        match self.studio.finish_scan(scan.job) {
            Ok(catalogue) => {
                // A source added while the scan ran is not in it: it waits for its own scan.
                for source in self.studio.sources() {
                    let state = if self.studio.scan_of(&source.id).is_some() {
                        ScanState::Scanned
                    } else {
                        ScanState::NotScanned
                    };
                    self.scan_states.insert(source.id.clone(), state);
                }
                let entries = catalogue
                    .as_ref()
                    .map_or(self.catalogue.entries().len(), |catalogue| {
                        catalogue.entries().len()
                    });
                match catalogue {
                    // The scan's thread built the catalogue; one still building from older scans is dropped. Its
                    // rows are made off the window's thread (T-CONV-11).
                    Some(catalogue) => {
                        let query = self.index.query();
                        self.indexing =
                            Some(std::thread::spawn(move || index::Prepared::new(catalogue, query)));
                        self.choices_changed();
                    }
                    None => self.refresh(),
                }
                self.info(format!(
                    "Scan finished: {}.",
                    crate::studio::counted(entries, "index entry", "index entries")
                ));
            }
            Err(error) => {
                // A failed or cancelled scan keeps the last finished scans: a source that has one stays scanned.
                let failed = match &error {
                    StudioError::Scan(ScanError::Source { id, .. }) => Some(id.clone()),
                    _ => None,
                };
                for source in self.studio.sources() {
                    let state = if failed.as_deref() == Some(source.id.as_str()) {
                        ScanState::Failed(error.to_string())
                    } else if self.studio.scan_of(&source.id).is_some() {
                        ScanState::Scanned
                    } else if matches!(error, StudioError::Scan(ScanError::Cancelled)) {
                        ScanState::Cancelled
                    } else {
                        ScanState::NotScanned
                    };
                    self.scan_states.insert(source.id.clone(), state);
                }
                match error {
                    StudioError::Scan(ScanError::Cancelled) => {
                        self.info("Scan cancelled. The last finished scan is kept.");
                    }
                    other => self.error(format!("Scan failed: {other}")),
                }
            }
        }
        if std::mem::take(&mut self.scan_again) {
            self.start_scan();
        }
    }

    /// Waits for a running scan, a scan it queued, and the scans of sources still being checked (for callers without
    /// frames).
    pub fn wait_for_scan(&mut self) {
        self.wait_for_work();
        while let Some(scan) = &self.scan {
            while !scan.job.is_finished() {
                std::thread::sleep(Duration::from_millis(5));
            }
            self.poll();
        }
        self.wait_for_work();
    }

    /// Waits for source paths, recipes and catalogues handled off the window's thread (for callers without frames).
    pub fn wait_for_work(&mut self) {
        while self.busy() {
            std::thread::sleep(Duration::from_millis(2));
            self.poll();
        }
    }

    fn start_build(&mut self) {
        if self.build.is_some() {
            return;
        }
        let output = match self.recipe.output() {
            Ok(output) => output,
            Err(error) => return self.error(error),
        };
        let recipe = match self.studio.recipe(output, self.recipe.options()) {
            Ok(recipe) => recipe,
            Err(error) => return self.error(format!("Not built: {error}")),
        };
        let pack = match self.recipe.pack_release(&recipe) {
            Ok(pack) => pack,
            Err(error) => return self.error(format!("Not built: {error}")),
        };
        let registry = Arc::clone(&self.registry);
        let output = recipe.output.dir.clone();
        // The packing's warnings go to standard error, as `cs-convert build --pack` prints them.
        let handle = std::thread::spawn(move || {
            crate::cli::build_recipe(&registry, &recipe, pack.as_ref(), &mut std::io::stderr())
                .map_err(|(_, error)| error.to_string())
        });
        self.build = Some(RunningBuild { output, handle });
        self.info("Building...");
    }

    fn finish_build(&mut self) {
        let Some(build) = self.build.take() else {
            return;
        };
        let result = build
            .handle
            .join()
            .unwrap_or_else(|_| Err("the build stopped unexpectedly".into()));
        match &result {
            Ok(0) => self.info(format!("Built into {}.", build.output.display())),
            Ok(code) => self.status.set(
                StatusLevel::Warning,
                format!(
                    "Built into {} with errors (exit code {code}): see the Report tab.",
                    build.output.display()
                ),
            ),
            Err(error) => self.error(format!("Build failed: {error}")),
        }
        self.last_build = Some(BuildResult {
            output: build.output,
            result,
        });
        self.report
            .refresh(&self.studio, &self.catalogue, self.last_build.as_ref());
    }

    /// Waits for a running build (for callers without frames).
    pub fn wait_for_build(&mut self) {
        if let Some(build) = &self.build {
            while !build.handle.is_finished() {
                std::thread::sleep(std::time::Duration::from_millis(5));
            }
        }
        self.poll();
    }

    /// Sends a preview to the preview worker, at once; a preview still converting is cancelled (the newest wins).
    fn start_preview(&mut self, request: Result<PreviewRequest, super::preview::NoPreview>) {
        let request = match request {
            Ok(request) => request,
            Err(why) => return self.status.set(StatusLevel::Warning, why.to_string()),
        };
        self.info(format!("Converting the preview: {}...", request.title));
        self.preview.converting(&request.title);
        let id = self.preview_worker.request(request);
        self.converting_since = Some((Instant::now(), false));
        eprintln!("cs-convert studio: preview {id}: converting");
    }

    fn finish_preview(&mut self, finished: Finished) {
        self.last_preview_time = Some(finished.converted_in);
        self.converting_since = None;
        // The hand-off's steps go to standard error, so that a preview that stops can be told apart: the worker's
        // answer, then the viewport's load (the pane logs it).
        eprintln!(
            "cs-convert studio: preview {}: answered after {} ms: {}",
            finished.id,
            finished.converted_in.as_millis(),
            match &finished.outcome {
                Outcome::Cancelled => "cancelled".to_owned(),
                Outcome::Converted { preview, config } => match (&preview.subject, config) {
                    (Ok(_), Some(Ok(_))) => "converted, the package opens".to_owned(),
                    (Ok(_), Some(Err(why))) => format!("converted, the package does not open: {why}"),
                    (Ok(_), None) => "converted, no package".to_owned(),
                    (Err(why), _) => format!("not shown: {why}"),
                },
            }
        );
        let (preview, config) = match finished.outcome {
            Outcome::Converted { preview, config } => (*preview, config),
            Outcome::Cancelled => {
                self.preview.converting = None;
                return self.info("Preview cancelled.");
            }
        };
        if preview.shown() {
            // The conversion is done; the viewport loads the package next (CONV-056, Q-1854). A layout without a
            // window registry is shown alone, and says so now and once it has loaded (Q-1853).
            match preview.alone() {
                Some(why) => self.status.set(
                    StatusLevel::Warning,
                    format!(
                        "Converted; loading the preview: {}... The layout is shown alone, as the conversion wrote \
                         no window registry ({why})",
                        preview.title
                    ),
                ),
                None => self.info(format!("Converted; loading the preview: {}...", preview.title)),
            }
        } else {
            self.error(format!(
                "The preview failed: {}",
                preview.subject.as_ref().err().map_or("", String::as_str)
            ));
        }
        self.preview.show(preview, config);
    }

    /// Waits for the newest preview (for callers without frames).
    pub fn wait_for_preview(&mut self) {
        if let Some(finished) = self.preview_worker.wait() {
            self.finish_preview(finished);
        }
        self.poll();
    }

    fn draw(&mut self, ui: &mut Ui<'_>) -> Vec<Action> {
        let bounds = ui.bounds();
        let background = ui.theme().colours.background;
        ui.painter().fill(bounds, background);
        let layout = self.panes.show(ui, bounds);
        let picking = self.picking();
        let mut actions = Vec::new();
        for (pane, rect) in layout.panes {
            match pane {
                TABS => {
                    let body = self.tabs.show(ui, rect).body;
                    let panel = ui.theme().colours.panel;
                    ui.painter().fill(body, panel);
                    let body = body.shrink(ui.px(ui.theme().metrics.padding));
                    match self.tabs.selected {
                        0 => self.sources.show(
                            ui,
                            body,
                            &self.studio,
                            &self.scan_states,
                            picking,
                            &mut actions,
                        ),
                        1 => self.index.show(ui, body, &self.catalogue, &mut actions),
                        2 => self.features.show(ui, body, &self.studio, &mut actions),
                        3 => self.choices.show(ui, body, &self.studio, &mut actions),
                        4 => self.recipe.show(
                            ui,
                            body,
                            &self.studio,
                            self.build.is_some(),
                            picking,
                            &mut actions,
                        ),
                        CHARACTER_TAB => {
                            self.character.show(ui, body, &self.studio, picking, &mut actions);
                        }
                        _ => self.report.show(ui, body),
                    }
                }
                // CONV-066: while the Character tab is selected, the preview side shows its dressed character.
                PREVIEW if self.tabs.selected == CHARACTER_TAB => {
                    self.character.show_viewport(ui, rect, &mut actions);
                }
                PREVIEW => self.preview.show_pane(ui, rect, &mut actions),
                _ => self.status.show(ui, rect),
            }
        }
        // CONV-051: a shortened cell's whole text, above every pane.
        if let Some(tip) = self.grids().into_iter().find_map(|grid| grid.tip.take()) {
            grid::draw_tip(ui, &tip);
        }
        actions
    }
}

impl ToolApp for StudioWindow {
    /// One frame: take what the workers finished, draw, and carry out what the operator asked for. None of it waits.
    fn frame(&mut self, ui: &mut Ui<'_>) {
        let started = Instant::now();
        self.poll();
        let polled = started.elapsed();
        let actions = self.draw(ui);
        let drawn = started.elapsed() - polled;
        for action in actions {
            self.apply(action);
        }
        self.keep_column_widths();
        let applied = started.elapsed() - polled - drawn;
        self.frame_times.record(polled, drawn, applied);
    }
}

/// Rows of controls, one under the other, inside a rectangle.
pub(crate) struct Rows {
    rest: Rect,
    row: f32,
    gap: f32,
}

impl Rows {
    pub(crate) fn new(ui: &Ui<'_>, rect: Rect) -> Self {
        Self {
            rest: rect,
            row: ui.px(ui.theme().metrics.row_height),
            gap: ui.px(ui.theme().metrics.padding),
        }
    }

    /// The next row.
    pub(crate) fn next(&mut self) -> Rect {
        self.take(self.row)
    }

    /// The next `height` pixels.
    pub(crate) fn take(&mut self, height: f32) -> Rect {
        let (row, rest) = self.rest.split_top(height.min(self.rest.h));
        let (_, rest) = rest.split_top(self.gap.min(rest.h));
        self.rest = rest;
        row
    }

    /// Everything left.
    pub(crate) fn rest(&self) -> Rect {
        self.rest
    }
}

/// Splits a row into cells of the given widths; the last takes what is left.
pub(crate) fn cells<const N: usize>(ui: &Ui<'_>, row: Rect, widths: [f32; N]) -> [Rect; N] {
    let gap = ui.px(ui.theme().metrics.padding);
    let mut rest = row;
    widths.map(|width| {
        if width <= 0.0 {
            let cell = rest;
            rest = Rect::new(rest.right(), rest.y, 0.0, rest.h);
            return cell;
        }
        let (cell, after) = rest.split_left(ui.px(width).min(rest.w));
        let (_, after) = after.split_left(gap.min(after.w));
        rest = after;
        cell
    })
}

/// A field taking what is left of a row, then cells of the given widths on its right.
pub(crate) fn right_cells<const N: usize>(ui: &Ui<'_>, row: Rect, widths: [f32; N]) -> (Rect, [Rect; N]) {
    let gap = ui.px(ui.theme().metrics.padding);
    let mut rest = row;
    let mut cells = [Rect::from_size(0.0, 0.0); N];
    for (cell, width) in cells.iter_mut().zip(widths).rev() {
        let (left, right) = rest.split_right(ui.px(width).min(rest.w));
        *cell = right;
        rest = left.split_right(gap.min(left.w)).0;
    }
    (rest, cells)
}

/// Table columns that do not sort: the rows are rebuilt every frame.
pub(crate) fn columns(spec: &[(&str, f32)]) -> Vec<Column> {
    spec.iter()
        .map(|&(title, width)| Column {
            sortable: false,
            ..Column::new(title, width)
        })
        .collect()
}

/// One line of text.
pub(crate) fn label(ui: &mut Ui<'_>, rect: Rect, text: &str) {
    let colour = ui.theme().colours.text;
    ui.painter().text(rect, text, colour, Align::Left);
}

/// One line of secondary text.
pub(crate) fn note(ui: &mut Ui<'_>, rect: Rect, text: &str) {
    let colour = ui.theme().colours.text_dim;
    ui.painter().text(rect, text, colour, Align::Left);
}

/// A size in bytes for people.
pub(crate) fn size(bytes: u64) -> String {
    const UNITS: [&str; 4] = ["KB", "MB", "GB", "TB"];
    if bytes < 1024 {
        return format!("{bytes} B");
    }
    let mut value = bytes as f64 / 1024.0;
    let mut unit = 0;
    while value >= 1024.0 && unit + 1 < UNITS.len() {
        value /= 1024.0;
        unit += 1;
    }
    format!("{value:.1} {}", UNITS[unit])
}

/// The options a recipe carries, as the studio keeps them.
pub(crate) type Options = Vec<(String, OptionValue)>;

/// The output a recipe names, from the recipe tab's fields.
pub(crate) fn output_of(dir: &str, realm: &str, channel: &str, package: &str) -> Result<Output, String> {
    let optional = |text: &str| (!text.trim().is_empty()).then(|| text.trim().to_owned());
    let dir = dir.trim();
    if dir.is_empty() {
        return Err("Give the output folder.".into());
    }
    Ok(Output {
        dir: Path::new(dir).to_owned(),
        realm: optional(realm),
        channel: optional(channel),
        package: optional(package),
    })
}
