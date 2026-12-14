//! CONV-050: the import studio's window, on the engine's tool shell (ENG-162), driving the studio model.
//!
//! The window is a set of tabs on the left (sources, index, features, choices, recipe, report) and the preview on
//! the right (CONV-056), with a status line along the bottom. Each tab draws itself and returns what the operator
//! asked for as an [`Action`]; the window carries the actions out on the model, so they can also be run without a
//! display.

mod choices;
mod features;
mod index;
mod preview;
mod recipe;
mod report;
mod sources;
#[cfg(test)]
mod tests;

use std::{
    collections::BTreeMap,
    path::{Path, PathBuf},
    sync::{Arc, Mutex},
    thread::JoinHandle,
};

use cs_tool_shell::{
    Axis, Column, PaneId, PaneTree, Rect, ShellConfig, StatusLevel, StatusLine, Tabs, ToolApp, Ui,
    paint::Align,
};

use super::{
    Index, Layer, OptionValue, Output, Progress, Recipe, ScanError, ScanJob, SourceKind, Studio, StudioError,
    Workspace,
    preview::{Preview, PreviewJob, PreviewRequest},
};
use crate::plugin::Registry;

const TABS: PaneId = PaneId(1);
const PREVIEW: PaneId = PaneId(2);
const STATUS: PaneId = PaneId(3);

/// Opens the studio window on `workspace`, with the sources given on the command line, and runs it until it is
/// closed. The sources given are scanned at once.
pub fn run(
    registry: Registry,
    workspace: Workspace,
    clients: &[PathBuf],
    servers: &[PathBuf],
) -> Result<(), String> {
    let mut window = StudioWindow::new(Studio::open(workspace), Arc::new(registry));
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
    config.picker = Some(Box::new(super::picker::NativePicker));
    cs_tool_shell::run(config, &mut window).map_err(|error| error.to_string())
}

fn kind_flag(kind: SourceKind) -> &'static str {
    match kind {
        SourceKind::Client => "--client",
        SourceKind::Server => "--server",
    }
}

/// What the operator asked for in a frame.
#[derive(Clone, Debug, PartialEq)]
pub enum Action {
    AddSource(SourceKind, PathBuf),
    RemoveSource(String),
    Scan,
    CancelScan,
    Choose(Layer, String),
    ClearChoice(Layer),
    ChooseClient(String),
    /// Preview the index entry at this position of the catalogue.
    PreviewEntry(usize),
    PreviewFeature(String),
    SaveRecipe(PathBuf),
    LoadRecipe(PathBuf),
    Build,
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
    tabs: Tabs,
    pub(crate) status: StatusLine,
    pub(crate) sources: sources::SourcesTab,
    pub(crate) index: index::IndexTab,
    pub(crate) features: features::FeaturesTab,
    pub(crate) choices: choices::ChoicesTab,
    pub(crate) recipe: recipe::RecipeTab,
    pub(crate) report: report::ReportTab,
    pub(crate) preview: preview::PreviewTab,
    /// The catalogue of the last scan.
    pub(crate) catalogue: Index,
    pub(crate) scan_states: BTreeMap<String, ScanState>,
    scan: Option<RunningScan>,
    build: Option<RunningBuild>,
    pub(crate) last_build: Option<BuildResult>,
    preview_job: Option<PreviewJob>,
}

impl StudioWindow {
    pub fn new(studio: Studio, registry: Arc<Registry>) -> Self {
        // Previews are temporary: a new window starts without the last one's.
        let _ = super::preview::clear_previews(studio.workspace(), None);
        let mut panes = PaneTree::new(TABS);
        panes.split(TABS, Axis::Horizontal, 0.55, PREVIEW);
        panes.split(TABS, Axis::Vertical, 0.96, STATUS);
        let recipe = recipe::RecipeTab::new(&studio);
        Self {
            studio,
            registry,
            panes,
            tabs: Tabs::new(
                ["Sources", "Index", "Features", "Choices", "Recipe", "Report"]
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
            catalogue: Index::default(),
            scan_states: BTreeMap::new(),
            scan: None,
            build: None,
            last_build: None,
            preview_job: None,
        }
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
        self.preview_job.is_some()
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
            Action::AddSource(kind, path) => match self.studio.add_source(kind, &path) {
                Ok(id) => {
                    self.scan_states.insert(id.clone(), ScanState::NotScanned);
                    self.info(format!(
                        "Added {kind} source {id}: {}. Scan to index it.",
                        path.display()
                    ));
                }
                Err(error) => self.error(format!("Cannot add {}: {error}", path.display())),
            },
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
            Action::SaveRecipe(path) => match self.recipe.output() {
                Ok(output) => {
                    let options = self.recipe.options();
                    match self.studio.save_recipe(&path, output, options) {
                        Ok(_) => self.info(format!("Saved the recipe {}.", path.display())),
                        Err(error) => self.error(format!("Not saved: {error}")),
                    }
                }
                Err(error) => self.error(error),
            },
            Action::LoadRecipe(path) => match Recipe::load(&path) {
                Ok(recipe) => match self.studio.load_recipe(&recipe) {
                    Ok(()) => {
                        self.scan_states.retain(|id, _| self.studio.source(id).is_some());
                        for source in self.studio.sources() {
                            let state = if self.studio.scan_of(&source.id).is_some() {
                                ScanState::Scanned
                            } else {
                                ScanState::NotScanned
                            };
                            self.scan_states.entry(source.id.clone()).or_insert(state);
                        }
                        self.recipe.take(&recipe);
                        self.refresh();
                        self.info(format!(
                            "Loaded the recipe {}. Scan its sources to see their index.",
                            path.display()
                        ));
                    }
                    Err(error) => self.error(format!("Not loaded: {error}")),
                },
                Err(error) => self.error(format!("Not loaded: {error}")),
            },
            Action::Build => self.start_build(),
        }
    }

    fn choices_changed(&mut self) {
        self.choices.refresh(&self.studio);
        self.features.refresh(&self.studio);
    }

    /// Rebuilds everything derived from the scans and the choices.
    fn refresh(&mut self) {
        self.catalogue = self.studio.index();
        self.index.refresh(&self.catalogue, &self.studio);
        self.choices_changed();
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
        let job = self.studio.start_scan(Arc::clone(&self.registry), move |step| {
            if let Ok(mut slot) = shared.lock() {
                *slot = Some(step);
            }
        });
        for source in self.studio.sources() {
            self.scan_states
                .insert(source.id.clone(), ScanState::Scanning { done: 0, total: 0 });
        }
        self.scan = Some(RunningScan { job, progress });
        self.info("Scanning. Nothing is written into the sources.");
    }

    /// Takes what finished since the last frame: scan progress and results, a build, a preview.
    pub fn poll(&mut self) {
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
        if self.preview_job.as_ref().is_some_and(PreviewJob::is_finished) {
            self.finish_preview();
        }
    }

    fn finish_scan(&mut self) {
        let Some(scan) = self.scan.take() else {
            return;
        };
        match self.studio.finish_scan(scan.job) {
            Ok(()) => {
                for source in self.studio.sources() {
                    self.scan_states.insert(source.id.clone(), ScanState::Scanned);
                }
                self.refresh();
                let entries = self.catalogue.entries().len();
                self.info(format!("Scan finished: {entries} index entries."));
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
    }

    /// Waits for a running scan (for callers without frames).
    pub fn wait_for_scan(&mut self) {
        if let Some(scan) = &self.scan {
            while !scan.job.is_finished() {
                std::thread::sleep(std::time::Duration::from_millis(5));
            }
        }
        self.poll();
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
        let handle = std::thread::spawn(move || {
            crate::cli::build_recipe(&registry, &recipe, pack.as_ref())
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

    fn start_preview(&mut self, request: Result<PreviewRequest, super::preview::NoPreview>) {
        if self.preview_job.is_some() {
            return self.error("A preview is still converting.");
        }
        let request = match request {
            Ok(request) => request,
            Err(why) => return self.status.set(StatusLevel::Warning, why.to_string()),
        };
        self.info(format!("Converting the preview: {}...", request.title));
        self.preview.converting(&request.title);
        self.preview_job = Some(PreviewJob::start(
            Arc::clone(&self.registry),
            self.studio.workspace().clone(),
            request,
        ));
    }

    fn finish_preview(&mut self) {
        let Some(job) = self.preview_job.take() else {
            return;
        };
        let preview: Preview = job.join();
        if preview.shown() {
            self.info(format!("Preview: {}", preview.title));
        } else {
            self.error(format!(
                "The preview failed: {}",
                preview.subject.as_ref().err().map_or("", String::as_str)
            ));
        }
        let keep = preview.package.clone();
        self.preview.show(preview);
        let _ = super::preview::clear_previews(self.studio.workspace(), keep.as_deref());
    }

    /// Waits for a running preview conversion (for callers without frames).
    pub fn wait_for_preview(&mut self) {
        if let Some(job) = &self.preview_job {
            while !job.is_finished() {
                std::thread::sleep(std::time::Duration::from_millis(5));
            }
        }
        self.poll();
    }

    fn draw(&mut self, ui: &mut Ui<'_>) -> Vec<Action> {
        let bounds = ui.bounds();
        let background = ui.theme().colours.background;
        ui.painter().fill(bounds, background);
        let layout = self.panes.show(ui, bounds);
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
                            self.scan.is_some(),
                            &mut actions,
                        ),
                        1 => self.index.show(ui, body, &self.catalogue, &mut actions),
                        2 => self.features.show(ui, body, &self.studio, &mut actions),
                        3 => self.choices.show(ui, body, &self.studio, &mut actions),
                        4 => self.recipe.show(ui, body, self.build.is_some(), &mut actions),
                        _ => self.report.show(ui, body),
                    }
                }
                PREVIEW => self.preview.show_pane(ui, rect),
                _ => self.status.show(ui, rect),
            }
        }
        actions
    }
}

impl ToolApp for StudioWindow {
    fn frame(&mut self, ui: &mut Ui<'_>) {
        self.poll();
        for action in self.draw(ui) {
            self.apply(action);
        }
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
