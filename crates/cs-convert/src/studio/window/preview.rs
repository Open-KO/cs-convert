//! CONV-056: the preview side of the window. A converted preview package is shown in the engine's viewport; a failed
//! conversion shows its report lines. Layouts and the HUD are drawn at a chosen resolution, scaled to fit the pane;
//! a character can be posed by each clip of its clip table in turn, and one without clips is shown in its rest pose
//! with a note. An effect plays in a loop, started again each time it ends, as the viewport plays it (ENG-160); the
//! viewport offers no timeline or speed for an effect.
//!
//! Never a silent wait (Q-1854): the status line names the step a preview is at (converting, loading, shown) or why
//! it stopped. A load that has not finished after [`LOAD_NOTE_AFTER`] says what the viewport waits on, and Cancel
//! then cancels the viewport's load: it shows the last subject it had ready, or nothing.

use std::{
    sync::Arc,
    time::{Duration, Instant},
};

use cs_platform::window::PixelSize;
use cs_render::wgpu;
use cs_tool_shell::{
    Button, CameraDrag, Rect, StatusLevel, Ui, ViewportId, ViewportInput, ViewportPane, ViewportTarget,
};
use cs_viewer::{
    EffectVisibility, Look, NothingDrawn, Subject, Viewport, ViewportConfig, ViewportRect, ViewportState,
    viewport::Clip,
};

use super::{Action, Rows, cells, grid::LineList, label, note, right_cells};
use crate::{cli::pack::Warnings, studio::preview::Preview};
use cs_viewer::package::ProgressSink;

/// The longest time one frame advances the subject by, as in the engine's viewer pane.
const MAX_STEP: Duration = Duration::from_millis(250);
/// How long a preview may load before the status line says what it waits on (CONV-056, Q-1854).
pub(crate) const LOAD_NOTE_AFTER: Duration = Duration::from_secs(30);

/// Resolutions a layout or the HUD is laid out at; `None` is the pane's own size.
pub(crate) const RESOLUTIONS: [Option<(u32, u32)>; 6] = [
    Some((1024, 768)),
    Some((1280, 720)),
    Some((1366, 768)),
    Some((1600, 900)),
    Some((1920, 1080)),
    None,
];

enum Inner {
    Empty,
    /// Made on the first rendered frame, on the window's device; it then prepares the package on a thread of its own.
    Waiting(Box<ViewportConfig>, Subject),
    Ready(Box<Viewport>),
    Failed(String),
}

/// A viewport pane showing one preview package at a time, at a chosen resolution or the pane's. The package is prepared
/// and the subject loaded in the background over several frames; meanwhile the pane draws what it showed before.
pub(crate) struct PreviewPane {
    inner: Inner,
    /// The previous package's viewport, drawn while the new package's subject loads. (A new subject of the same
    /// package needs none: the viewport draws its previous subject itself.)
    previous: Option<Box<Viewport>>,
    resolution: Option<PixelSize>,
    drag: CameraDrag,
    last_frame: Option<Instant>,
    error: Option<String>,
    /// The sink of the viewports this pane makes (ENG-164): the warnings of the loads a viewport makes itself, held
    /// for the window's report and never printed.
    warnings: Arc<Warnings>,
}

impl PreviewPane {
    pub(crate) fn new() -> Self {
        Self {
            inner: Inner::Empty,
            previous: None,
            resolution: None,
            drag: CameraDrag::default(),
            last_frame: None,
            error: None,
            warnings: Arc::default(),
        }
    }

    /// The warnings the pane's viewports reported since the last call (ENG-164), oldest first.
    pub(crate) fn take_warnings(&self) -> Vec<String> {
        self.warnings.take()
    }

    /// Shows `subject` of a package the preview worker opened, once it has loaded, drawing the preview shown before
    /// until then. Nothing is read here: the package was opened on the worker, and the viewport prepares it on a
    /// thread of its own (CONV-050).
    pub(crate) fn open(&mut self, config: Result<Box<ViewportConfig>, String>, subject: Subject) {
        self.last_frame = None;
        self.error = None;
        // The drawn viewport stays until the new one is ready: the one shown, or the one shown before a load that
        // has not finished.
        self.previous = match std::mem::replace(&mut self.inner, Inner::Empty) {
            Inner::Ready(viewport) if *viewport.state() == ViewportState::Ready => Some(viewport),
            _ => self.previous.take(),
        };
        self.inner = match config {
            Ok(mut config) => {
                config.sink = Some(Arc::clone(&self.warnings) as Arc<dyn ProgressSink>);
                Inner::Waiting(config, subject)
            }
            Err(error) => Inner::Failed(error),
        };
    }

    /// Shows `subject` of `config`, the package the viewport shows with assets added (CONV-066): a viewport already
    /// made takes the new package in place (`Viewport::replace_package`, on its own thread, the camera and the
    /// renderer kept), and the subject after it; else this is [`Self::open`].
    pub(crate) fn replace(&mut self, config: Box<ViewportConfig>, subject: Subject) {
        if let Inner::Ready(viewport) = &mut self.inner
            && let Some(profile) = config.profile.clone()
            && viewport
                .replace_package(Arc::clone(&config.package.resolver), profile)
                .is_ok()
        {
            self.error = None;
            viewport.set_subject(subject);
            return;
        }
        self.open(Ok(config), subject);
    }

    /// Shows another subject of the same package.
    pub(crate) fn set_subject(&mut self, subject: Subject) {
        match &mut self.inner {
            Inner::Waiting(_, waiting) => *waiting = subject,
            Inner::Ready(viewport) => viewport.set_subject(subject),
            Inner::Empty | Inner::Failed(_) => {}
        }
    }

    /// The pane's viewport, once the window's device made it (never in a headless frame).
    pub(crate) fn viewport_mut(&mut self) -> Option<&mut Viewport> {
        match &mut self.inner {
            Inner::Ready(viewport) => Some(viewport),
            _ => None,
        }
    }

    pub(crate) fn clear(&mut self) {
        self.inner = Inner::Empty;
        self.previous = None;
        self.error = None;
    }

    /// Whether the package is still being prepared or the subject loaded (the pane draws the previous one meanwhile).
    pub(crate) fn loading(&self) -> bool {
        match &self.inner {
            Inner::Waiting(..) => true,
            Inner::Ready(viewport) => *viewport.state() == ViewportState::Loading,
            Inner::Empty | Inner::Failed(_) => false,
        }
    }

    pub(crate) fn set_resolution(&mut self, resolution: Option<(u32, u32)>) {
        self.resolution = resolution.map(|(width, height)| PixelSize::new(width, height));
    }

    /// What a preview still loading waits on: the step the window knows of (Q-1854). The engine's viewport tells
    /// no more than whether it is preparing the package or loading the subject.
    pub(crate) fn waiting_on(&self) -> Option<String> {
        match &self.inner {
            // No viewport yet: the window makes it on its next drawn frame.
            Inner::Waiting(..) => Some("the window's next drawn frame, which makes the viewport".to_owned()),
            // The viewport's own step (ENG-160, Q-1855): the package's preparation, an asset or the textures.
            Inner::Ready(viewport) => viewport.waiting_on().map(|step| format!("the viewport {step}")),
            _ => None,
        }
    }

    /// Cancels the load (ENG-160, Q-1855): the viewport returns at once to the last subject it had ready, still drawn,
    /// or to nothing; a viewport not made yet is never made. The subject still shown, if any.
    pub(crate) fn cancel_load(&mut self) -> Option<Subject> {
        self.previous = None;
        self.error = None;
        match &mut self.inner {
            Inner::Ready(viewport) => {
                viewport.cancel_load();
                (*viewport.state() == ViewportState::Ready)
                    .then(|| viewport.subject().cloned())
                    .flatten()
            }
            Inner::Waiting(..) => {
                self.inner = Inner::Empty;
                None
            }
            Inner::Empty | Inner::Failed(_) => None,
        }
    }

    /// Why an effect subject that loaded draws nothing over its loop (ENG-160), from the viewport: read only once the
    /// viewport is ready, since while a new subject loads it still describes the one shown before.
    pub(crate) fn nothing_drawn(&self) -> Option<NothingDrawn> {
        match &self.inner {
            Inner::Ready(viewport) if *viewport.state() == ViewportState::Ready => {
                match viewport.effect_visibility() {
                    Some(EffectVisibility::NothingDrawn(why)) => Some(why),
                    Some(EffectVisibility::Visible) | None => None,
                }
            }
            _ => None,
        }
    }

    /// Why nothing of the subject is drawn, if so.
    pub(crate) fn problem(&self) -> Option<String> {
        match &self.inner {
            Inner::Failed(error) => Some(error.clone()),
            Inner::Ready(viewport) => match viewport.state() {
                ViewportState::Failed(error) => Some(error.to_string()),
                _ => self.error.clone(),
            },
            _ => None,
        }
    }
}

/// The pane's viewport, made on the first frame on the window's device. Making it reads nothing: it returns at once and
/// prepares the package on a thread of its own, `Loading` until an update finds it prepared; a package that does not
/// prepare leaves it `Failed`.
fn ready<'a>(inner: &'a mut Inner, target: &ViewportTarget<'_>) -> Option<&'a mut Viewport> {
    if matches!(inner, Inner::Waiting(..)) {
        let Inner::Waiting(mut config, subject) = std::mem::replace(inner, Inner::Empty) else {
            return None;
        };
        config.target_format = target.format;
        eprintln!("cs-convert studio: preview viewport: making it");
        *inner = match Viewport::new(target.gpu, *config) {
            Ok(mut viewport) => {
                viewport.set_subject(subject);
                eprintln!("cs-convert studio: preview viewport: made, loading");
                Inner::Ready(Box::new(viewport))
            }
            Err(error) => Inner::Failed(format!("The viewport could not be made: {error}")),
        };
    }
    match inner {
        Inner::Ready(viewport) => Some(viewport),
        _ => None,
    }
}

/// The pane's note on an effect that draws nothing (ENG-160): the engine's reason is its only source.
pub(crate) fn nothing_drawn_note(why: NothingDrawn) -> String {
    format!("Nothing is drawn: {why}")
}

/// The largest rectangle of `resolution`'s shape that fits a target of `size`, centred.
pub(crate) fn fit(resolution: PixelSize, size: [u32; 2]) -> ViewportRect {
    let [width, height] = size;
    if resolution.width == 0 || resolution.height == 0 {
        return ViewportRect {
            x: 0,
            y: 0,
            width,
            height,
        };
    }
    let scale = (f64::from(width) / f64::from(resolution.width))
        .min(f64::from(height) / f64::from(resolution.height));
    let fitted_width = ((f64::from(resolution.width) * scale).floor() as u32).clamp(1, width.max(1));
    let fitted_height = ((f64::from(resolution.height) * scale).floor() as u32).clamp(1, height.max(1));
    ViewportRect {
        x: (width - fitted_width.min(width)) / 2,
        y: (height - fitted_height.min(height)) / 2,
        width: fitted_width.min(width),
        height: fitted_height.min(height),
    }
}

fn clear(target: &ViewportTarget<'_>) {
    // The viewport submits its own work, so the clear goes first in a submission of its own.
    let mut encoder = target
        .device
        .create_command_encoder(&wgpu::CommandEncoderDescriptor {
            label: Some("studio preview clear"),
        });
    drop(encoder.begin_render_pass(&wgpu::RenderPassDescriptor {
        label: Some("studio preview clear"),
        color_attachments: &[Some(wgpu::RenderPassColorAttachment {
            view: target.view,
            depth_slice: None,
            resolve_target: None,
            ops: wgpu::Operations {
                load: wgpu::LoadOp::Clear(wgpu::Color::BLACK),
                store: wgpu::StoreOp::Store,
            },
        })],
        ..Default::default()
    }));
    target.queue.submit([encoder.finish()]);
}

impl ViewportPane for PreviewPane {
    fn resize(&mut self, _rect: Rect, _scale: f32) {}

    fn input(&mut self, event: &ViewportInput) -> bool {
        let moved = self.drag.input(event);
        let Inner::Ready(viewport) = &mut self.inner else {
            return false;
        };
        if let Some(moved) = moved {
            moved.apply(viewport);
        }
        moved.is_some() || matches!(event, ViewportInput::Button { .. })
    }

    fn render(&mut self, target: &mut ViewportTarget<'_>) {
        let now = Instant::now();
        let step = self
            .last_frame
            .map_or(Duration::ZERO, |last| now.saturating_duration_since(last))
            .min(MAX_STEP);
        self.last_frame = Some(now);
        clear(target);
        let [width, height] = target.size;
        let chosen = self.resolution;
        let Some(viewport) = ready(&mut self.inner, target) else {
            self.previous = None;
            return;
        };
        let resolution = chosen.unwrap_or_else(|| PixelSize::new(width, height));
        let rect = fit(resolution, target.size);
        if viewport.resolution() != resolution {
            viewport.set_resolution(resolution);
        }
        // Takes the prepared package, starts the subject's load, takes a finished one, or advances the subject shown;
        // the preparation and the load run on the viewport's threads, so it may stay loading for several frames.
        let before = viewport.state().clone();
        let advanced = viewport.update(step);
        if *viewport.state() != before {
            eprintln!("cs-convert studio: preview viewport: {:?}", viewport.state());
        }
        let drawn = match self.previous.as_mut() {
            Some(previous) if *viewport.state() == ViewportState::Loading => {
                if previous.resolution() != resolution {
                    previous.set_resolution(resolution);
                }
                previous
                    .update(step)
                    .and_then(|()| previous.render(target.view, rect))
            }
            _ => {
                self.previous = None;
                viewport.render(target.view, rect)
            }
        };
        self.error = advanced.and(drawn).err().map(|error| error.to_string());
    }
}

/// The preview side: what is shown, its controls, and the report lines of a failed conversion.
pub(crate) struct PreviewTab {
    pub(crate) current: Option<Preview>,
    pub(crate) converting: Option<String>,
    viewport: Option<ViewportId>,
    /// Waiting for the pane: a package and subject to open, or a new subject.
    pending: Option<Pending>,
    pub(crate) resolution: usize,
    resolution_button: Button,
    /// The character's clip: `None` is its default pose.
    pub(crate) clip: Option<usize>,
    next_clip: Button,
    /// A front-end preview's screen, by its place among the preview's screens: `None` is the first.
    pub(crate) screen: Option<usize>,
    next_screen: Button,
    /// CONV-056 (Q-2220): the HUD preview draws every window of the set, not the ones shown on entering the world.
    pub(crate) all_windows: bool,
    all_windows_button: Button,
    default_pose: Button,
    cancel: Button,
    pub(crate) report: LineList,
    /// Since when the viewport loads the preview shown, and whether the status line said what it waits on.
    loading_since: Option<(Instant, bool)>,
    /// Asked to cancel the viewport's load: the pane drops its viewport at the next frame.
    load_cancelled: bool,
    /// Why the effect shown draws nothing, as the pane's viewport says once it has loaded it (ENG-160).
    pub(crate) nothing_drawn: Option<NothingDrawn>,
    /// The subject last handed to the pane, opened with a package or set on the one it has (a test's check).
    #[cfg(test)]
    pub(crate) handed: Option<Subject>,
}

enum Pending {
    Open(Result<Box<ViewportConfig>, String>, Subject),
    Subject(Subject),
    Clear,
    /// Cancel the viewport's load.
    Cancel,
}

impl PreviewTab {
    pub(crate) fn new() -> Self {
        let mut tab = Self {
            current: None,
            converting: None,
            viewport: None,
            pending: None,
            resolution: 0,
            resolution_button: Button::new(""),
            clip: None,
            next_clip: Button::new("Next clip"),
            screen: None,
            next_screen: Button::new("Next screen"),
            all_windows: false,
            all_windows_button: Button::new(""),
            default_pose: Button::new("Default pose"),
            cancel: Button::new("Cancel"),
            report: LineList::new("preview-report", "Report", 640.0, Vec::new()),
            loading_since: None,
            load_cancelled: false,
            nothing_drawn: None,
            #[cfg(test)]
            handed: None,
        };
        tab.relabel();
        tab
    }

    pub(crate) fn resolution(&self) -> Option<(u32, u32)> {
        RESOLUTIONS[self.resolution]
    }

    fn relabel(&mut self) {
        self.resolution_button.label = match self.resolution() {
            Some((width, height)) => format!("Resolution: {width} x {height}"),
            None => "Resolution: the pane's".into(),
        };
        self.all_windows_button.label = if self.all_windows {
            "All windows: on".into()
        } else {
            "All windows: off".into()
        };
    }

    /// CONV-056 (Q-2220): turns the HUD preview's "All windows" on or off. The same package's subject is handed to
    /// the pane again, without converting again.
    pub(crate) fn toggle_all_windows(&mut self) {
        self.all_windows = !self.all_windows;
        self.relabel();
        if let Some(subject @ Subject::HudSet { .. }) = self.subject() {
            self.pending = Some(Pending::Subject(subject));
            self.loading_since = Some((Instant::now(), false));
        }
    }

    /// The lines listed when a preview shows nothing: why, then the conversion's report lines, then the warnings its
    /// package's load gave.
    #[cfg(test)]
    pub(crate) fn report_lines(&self) -> &[String] {
        &self.report.items
    }

    pub(crate) fn converting(&mut self, title: &str) {
        self.converting = Some(title.to_owned());
    }

    /// Whether the viewport is loading the preview converted last.
    #[cfg(test)]
    pub(crate) fn loading(&self) -> bool {
        self.loading_since.is_some()
    }

    /// Cancels the viewport's load of the preview converted last, at the pane's next frame: the viewport shows the
    /// last subject it had ready (a clip changed), or nothing (a new preview). The status line's text, or `None` when
    /// nothing was loading.
    pub(crate) fn cancel_load(&mut self) -> Option<String> {
        self.loading_since.take()?;
        self.pending = Some(Pending::Cancel);
        let title = self
            .current
            .as_ref()
            .map(|preview| preview.title.as_str())
            .unwrap_or_default();
        Some(format!("The preview's load was cancelled: {title}."))
    }

    /// Starts the load's clock again as if it had begun `ago` before now (a test's long load).
    #[cfg(test)]
    pub(crate) fn loading_for(&mut self, ago: Duration) {
        if let Some((since, _)) = &mut self.loading_since {
            *since = Instant::now().checked_sub(ago).unwrap_or(*since);
        }
    }

    /// A character's clip count, when the preview shows a character.
    fn clip_count(&self) -> Option<usize> {
        self.current.as_ref()?.clips.as_ref().map(|clips| clips.count)
    }

    /// The note shown with the loaded preview: a layout shown alone (Q-1853), a part shown on a character, a
    /// character without clips or a subject with nothing to draw (Q-1854), then the warnings its package's load gave
    /// (ENG-164).
    pub(crate) fn preview_note(&self) -> Option<String> {
        let preview = self.current.as_ref()?;
        let mut notes = Vec::new();
        notes.extend(self.nothing_drawn.map(nothing_drawn_note));
        if let Some(why) = preview.alone() {
            notes.push(format!(
                "The layout is shown alone, as the conversion wrote no window registry ({why})"
            ));
        } else {
            notes.extend(preview.worn_by.as_deref().map(|character| {
                format!(
                    "Shown alone on {character}, the first character file that wears it (its other parts hidden)"
                )
            }));
            notes.extend(self.clips_note().map(str::to_owned));
        }
        notes.extend(preview.load_note());
        (!notes.is_empty()).then(|| notes.join(". "))
    }

    /// The note shown beside a character without clips.
    pub(crate) fn clips_note(&self) -> Option<&str> {
        self.current.as_ref()?.clips.as_ref()?.note.as_deref()
    }

    /// Takes a finished conversion: its package, opened on the preview worker as `config`, goes to the viewport, or
    /// its report lines are listed.
    pub(crate) fn show(&mut self, preview: Preview, config: Option<Result<Box<ViewportConfig>, String>>) {
        self.converting = None;
        self.clip = None;
        self.screen = None;
        self.nothing_drawn = None;
        self.report.items = preview.report.clone();
        self.report.items.extend(preview.load_warnings.iter().cloned());
        if let Err(why) = &preview.subject {
            self.report.items.insert(0, why.clone());
        }
        self.report.grid.selected = None;
        self.pending = Some(match (config, &preview.subject) {
            (Some(config), Ok(subject)) if preview.package.is_some() => {
                Pending::Open(config, subject.clone())
            }
            _ => Pending::Clear,
        });
        self.loading_since = matches!(self.pending, Some(Pending::Open(..))).then(|| (Instant::now(), false));
        self.load_cancelled = false;
        self.current = Some(preview);
    }

    /// The subject shown, with the chosen clip or front-end screen applied.
    pub(crate) fn subject(&self) -> Option<Subject> {
        let preview = self.current.as_ref()?;
        let subject = preview.subject.as_ref().ok()?.clone();
        Some(match subject {
            Subject::Character(look) => Subject::Character(Look {
                clip: self.clip.map(Clip::Index),
                ..look
            }),
            Subject::FrontScreen {
                screen,
                set,
                ui_scale,
            } => Subject::FrontScreen {
                screen: self
                    .screen
                    .and_then(|chosen| preview.screens.get(chosen).cloned())
                    .unwrap_or(screen),
                set,
                ui_scale,
            },
            // CONV-056 (Q-2220): the HUD as on entering the world, or every window with "All windows".
            Subject::HudSet { set, ui_scale, .. } => Subject::HudSet {
                set,
                ui_scale,
                all_windows: self.all_windows,
            },
            other => other,
        })
    }

    /// Whether the subject is laid out at a resolution: a layout, the HUD or a front-end screen.
    fn is_layout(&self) -> bool {
        matches!(
            self.subject(),
            Some(Subject::LayoutWindow { .. } | Subject::HudSet { .. } | Subject::FrontScreen { .. })
        )
    }

    /// A front-end preview's screens, when the preview shows a front-end screen.
    fn screens(&self) -> Option<&[String]> {
        let preview = self.current.as_ref()?;
        matches!(preview.subject, Ok(Subject::FrontScreen { .. })).then_some(preview.screens.as_slice())
    }

    /// Shows the next screen of a front-end preview, from the same package (GST-001's order, going round).
    pub(crate) fn next_screen(&mut self) {
        let Some(count) = self.screens().map(<[String]>::len) else {
            return;
        };
        self.screen = Some(self.screen.map_or(1, |screen| screen + 1) % count.max(1));
        if let Some(subject) = self.subject() {
            self.pending = Some(Pending::Subject(subject));
            self.loading_since = Some((Instant::now(), false));
        }
    }

    fn is_character(&self) -> bool {
        matches!(self.subject(), Some(Subject::Character(_)))
    }

    pub(crate) fn show_pane(&mut self, ui: &mut Ui<'_>, rect: Rect, actions: &mut Vec<Action>) {
        let panel = ui.theme().colours.panel;
        ui.painter().fill(rect, panel);
        let rect = rect.shrink(ui.px(ui.theme().metrics.padding));
        let mut rows = Rows::new(ui, rect);
        let title_row = rows.next();
        // A preview converting can be cancelled, and so can one loading past its note (Q-1854); another request
        // replaces either anyway (CONV-050).
        let cancellable = self.converting.is_some() || self.loading_since.is_some_and(|(_, noted)| noted);
        let title_row = if cancellable {
            let (title, [cancel]) = right_cells(ui, title_row, [90.0]);
            if self.cancel.show(ui, cancel) {
                actions.push(Action::CancelPreview);
            }
            title
        } else {
            title_row
        };

        let mut subject_changed = false;
        if self.is_layout() {
            let [resolution, next, which] = cells(ui, rows.next(), [220.0, 120.0, 0.0]);
            if self.resolution_button.show(ui, resolution) {
                self.resolution = (self.resolution + 1) % RESOLUTIONS.len();
                self.relabel();
            }
            // A front-end preview goes through the screens its profile names (GST-001), in the client's order.
            if let Some(count) = self.screens().map(<[String]>::len) {
                self.next_screen.enabled = count > 1;
                if self.next_screen.show(ui, next) {
                    self.next_screen();
                }
                if let Some(Subject::FrontScreen { screen, .. }) = self.subject() {
                    let at = self.screen.unwrap_or(0) + 1;
                    note(ui, which, &format!("screen {screen}, {at} of {count}"));
                }
            }
            if matches!(self.subject(), Some(Subject::HudSet { .. })) {
                if self.all_windows_button.show(ui, next) {
                    self.toggle_all_windows();
                }
                // Short enough for the studio's default 1280 x 800 window.
                let shown = if self.all_windows {
                    "every HUD window"
                } else {
                    "as on entering the world"
                };
                note(ui, which, shown);
            }
        } else if self.is_character() {
            let [next, default, clip] = cells(ui, rows.next(), [110.0, 120.0, 0.0]);
            // A character without clips has only its rest pose (ENT-056, Q-1854); the clips go round.
            let count = self.clip_count();
            self.next_clip.enabled = count != Some(0);
            if self.next_clip.show(ui, next) {
                let next = self.clip.map_or(0, |clip| clip + 1);
                self.clip = Some(count.map_or(next, |count| next % count.max(1)));
                subject_changed = true;
            }
            self.default_pose.enabled = self.clip.is_some();
            if self.default_pose.show(ui, default) {
                self.clip = None;
                subject_changed = true;
            }
            let text = match (self.clip, count) {
                (_, Some(0)) => "the rest pose: no clips".to_owned(),
                (None, _) => "the default pose".to_owned(),
                (Some(clip), Some(count)) => format!("clip {clip} of {count}"),
                (Some(clip), None) => format!("clip {clip}"),
            };
            note(ui, clip, &text);
            if let Some(why) = self.clips_note() {
                let row = rows.next();
                note(ui, row, why);
            }
        }
        if subject_changed && let Some(subject) = self.subject() {
            self.pending = Some(Pending::Subject(subject));
            self.loading_since = Some((Instant::now(), false));
        }

        let id = *self
            .viewport
            .get_or_insert_with(|| ui.viewports().add(Box::new(PreviewPane::new())));
        let resolution = if self.is_layout() { self.resolution() } else { None };
        let mut problem = None;
        let mut loading = false;
        let mut waiting_on = None;
        if let Some(pane) = ui.viewports().get_mut::<PreviewPane>(id) {
            // ENG-164: what the viewport's own loads warned of goes to the preview's report.
            self.report.items.extend(pane.take_warnings());
            match self.pending.take() {
                Some(Pending::Open(config, subject)) => {
                    #[cfg(test)]
                    {
                        self.handed = Some(subject.clone());
                    }
                    pane.open(config, subject);
                }
                Some(Pending::Subject(subject)) => {
                    #[cfg(test)]
                    {
                        self.handed = Some(subject.clone());
                    }
                    pane.set_subject(subject);
                }
                Some(Pending::Clear) => pane.clear(),
                Some(Pending::Cancel) => match pane.cancel_load() {
                    // A changed clip's load cancelled: the clip shown before stays.
                    Some(Subject::Character(look)) => {
                        self.clip = match look.clip {
                            Some(Clip::Index(index)) => Some(index),
                            _ => None,
                        };
                    }
                    // A changed screen's load cancelled: the screen shown before stays.
                    Some(Subject::FrontScreen { screen, .. }) => {
                        self.screen = self
                            .current
                            .as_ref()
                            .and_then(|preview| preview.screens.iter().position(|known| *known == screen));
                    }
                    Some(_) => {}
                    None => {
                        self.current = None;
                        self.load_cancelled = true;
                    }
                },
                None => {}
            }
            pane.set_resolution(resolution);
            problem = pane.problem();
            self.nothing_drawn = pane.nothing_drawn();
            loading = pane.loading();
            waiting_on = pane.waiting_on();
        }
        if let Some(status) = self.load_status(loading, waiting_on.as_deref(), problem.as_deref()) {
            actions.push(Action::PreviewStatus(status.0, status.1));
        }
        let title = match (&self.converting, &self.current) {
            (Some(title), _) => format!("Converting the preview: {title}..."),
            (None, Some(preview)) if loading && preview.shown() => match (self.loading_since, waiting_on) {
                (Some((_, true)), Some(waiting_on)) => {
                    format!(
                        "Still loading the preview: {} (waiting on {waiting_on})",
                        preview.title
                    )
                }
                _ => format!("Loading the preview: {}...", preview.title),
            },
            (None, Some(preview)) => format!("Preview: {}", preview.title),
            (None, None) if self.load_cancelled => "Preview: the load was cancelled".into(),
            (None, None) => "Preview".into(),
        };
        label(ui, title_row, &title);
        // The preview shown stays while the next one converts and loads.
        let shown = self.current.as_ref().is_some_and(Preview::shown);
        let rest = rows.rest();
        if shown {
            let (view, below) = match &problem {
                Some(_) => rest.split_top((rest.h - ui.px(ui.theme().metrics.row_height)).max(0.0)),
                None => (rest, Rect::from_size(0.0, 0.0)),
            };
            ui.viewport(id, view);
            if let Some(problem) = problem {
                label(ui, below, &format!("Not drawn: {problem}"));
            }
        } else if self.current.is_some() {
            self.report.show(ui, rest);
        } else {
            note(
                ui,
                rows.next(),
                "Select an index entry or a feature and choose Preview.",
            );
        }
    }

    /// The status line's next text for the viewport's load of the preview converted last (Q-1854): what it waits on
    /// once it has loaded for [`LOAD_NOTE_AFTER`], then shown (with a character's note) or why it did not load.
    fn load_status(
        &mut self,
        loading: bool,
        waiting_on: Option<&str>,
        problem: Option<&str>,
    ) -> Option<(StatusLevel, String)> {
        let (since, noted) = self.loading_since?;
        let title = &self.current.as_ref()?.title;
        if loading {
            if noted || since.elapsed() < LOAD_NOTE_AFTER {
                return None;
            }
            self.loading_since = Some((since, true));
            let waiting_on = waiting_on.unwrap_or("the viewport");
            return Some((
                StatusLevel::Warning,
                format!(
                    "Still loading the preview after {} s: {title}, waiting on {waiting_on}. Cancel stops it.",
                    LOAD_NOTE_AFTER.as_secs()
                ),
            ));
        }
        self.loading_since = None;
        Some(match (problem, self.preview_note()) {
            (Some(problem), _) => (StatusLevel::Error, format!("The preview did not load: {problem}")),
            (None, Some(why)) => (StatusLevel::Warning, format!("Preview: {title}. {why}")),
            (None, None) => (StatusLevel::Info, format!("Preview: {title}")),
        })
    }
}
