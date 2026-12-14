//! CONV-056: the preview side of the window. A converted preview package is shown in the engine's viewport; a failed
//! conversion shows its report lines. Layouts and the HUD are drawn at a chosen resolution, scaled to fit the pane;
//! a character can be posed by each clip of its clip table in turn.

use std::time::{Duration, Instant};

use cs_platform::window::PixelSize;
use cs_render::wgpu;
use cs_tool_shell::{
    Button, CameraDrag, List, Rect, Ui, ViewportId, ViewportInput, ViewportPane, ViewportTarget,
};
use cs_viewer::{Look, Subject, Viewport, ViewportConfig, ViewportRect, ViewportState, viewport::Clip};

use super::{Action, Rows, cells, label, note, right_cells};
use crate::studio::preview::Preview;

/// The longest time one frame advances the subject by, as in the engine's viewer pane.
const MAX_STEP: Duration = Duration::from_millis(250);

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
        }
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
            Ok(config) => Inner::Waiting(config, subject),
            Err(error) => Inner::Failed(error),
        };
    }

    /// Shows another subject of the same package.
    pub(crate) fn set_subject(&mut self, subject: Subject) {
        match &mut self.inner {
            Inner::Waiting(_, waiting) => *waiting = subject,
            Inner::Ready(viewport) => viewport.set_subject(subject),
            Inner::Empty | Inner::Failed(_) => {}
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
        *inner = match Viewport::new(target.gpu, *config) {
            Ok(mut viewport) => {
                viewport.set_subject(subject);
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
        let advanced = viewport.update(step);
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
    default_pose: Button,
    cancel: Button,
    report: List,
}

enum Pending {
    Open(Result<Box<ViewportConfig>, String>, Subject),
    Subject(Subject),
    Clear,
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
            default_pose: Button::new("Default pose"),
            cancel: Button::new("Cancel"),
            report: List::new(Vec::new()),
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
    }

    /// The lines listed when a preview shows nothing: why, then the conversion's report lines.
    #[cfg(test)]
    pub(crate) fn report_lines(&self) -> &[String] {
        &self.report.items
    }

    pub(crate) fn converting(&mut self, title: &str) {
        self.converting = Some(title.to_owned());
    }

    /// Takes a finished conversion: its package, opened on the preview worker as `config`, goes to the viewport, or
    /// its report lines are listed.
    pub(crate) fn show(&mut self, preview: Preview, config: Option<Result<Box<ViewportConfig>, String>>) {
        self.converting = None;
        self.clip = None;
        self.report.items = preview.report.clone();
        if let Err(why) = &preview.subject {
            self.report.items.insert(0, why.clone());
        }
        self.report.selected = None;
        self.pending = Some(match (config, &preview.subject) {
            (Some(config), Ok(subject)) if preview.package.is_some() => {
                Pending::Open(config, subject.clone())
            }
            _ => Pending::Clear,
        });
        self.current = Some(preview);
    }

    /// The subject shown, with the chosen clip and resolution applied.
    pub(crate) fn subject(&self) -> Option<Subject> {
        let subject = self.current.as_ref()?.subject.as_ref().ok()?.clone();
        Some(match subject {
            Subject::Character(look) => Subject::Character(Look {
                clip: self.clip.map(Clip::Index),
                ..look
            }),
            other => other,
        })
    }

    fn is_layout(&self) -> bool {
        matches!(
            self.subject(),
            Some(Subject::LayoutWindow { .. } | Subject::HudSet { .. })
        )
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
        // A preview converting can be cancelled; another request replaces it anyway (CONV-050).
        let title_row = if self.converting.is_some() {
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
            let [resolution, _] = cells(ui, rows.next(), [220.0, 0.0]);
            if self.resolution_button.show(ui, resolution) {
                self.resolution = (self.resolution + 1) % RESOLUTIONS.len();
                self.relabel();
            }
        } else if self.is_character() {
            let [next, default, clip] = cells(ui, rows.next(), [110.0, 120.0, 0.0]);
            if self.next_clip.show(ui, next) {
                self.clip = Some(self.clip.map_or(0, |clip| clip + 1));
                subject_changed = true;
            }
            self.default_pose.enabled = self.clip.is_some();
            if self.default_pose.show(ui, default) {
                self.clip = None;
                subject_changed = true;
            }
            let text = self
                .clip
                .map_or_else(|| "the default pose".into(), |clip| format!("clip {clip}"));
            note(ui, clip, &text);
        }
        if subject_changed && let Some(subject) = self.subject() {
            self.pending = Some(Pending::Subject(subject));
        }

        let id = *self
            .viewport
            .get_or_insert_with(|| ui.viewports().add(Box::new(PreviewPane::new())));
        let resolution = if self.is_layout() { self.resolution() } else { None };
        let mut problem = None;
        let mut loading = false;
        if let Some(pane) = ui.viewports().get_mut::<PreviewPane>(id) {
            match self.pending.take() {
                Some(Pending::Open(config, subject)) => pane.open(config, subject),
                Some(Pending::Subject(subject)) => pane.set_subject(subject),
                Some(Pending::Clear) => pane.clear(),
                None => {}
            }
            pane.set_resolution(resolution);
            problem = pane.problem();
            loading = pane.loading();
        }
        let title = match (&self.converting, &self.current) {
            (Some(title), _) => format!("Converting the preview: {title}..."),
            (None, Some(preview)) if loading && preview.shown() => {
                format!("Loading the preview: {}...", preview.title)
            }
            (None, Some(preview)) => format!("Preview: {}", preview.title),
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
                "Select an index entry or a feature and choose Preview. Effects and front-end screens come later.",
            );
        }
    }
}
