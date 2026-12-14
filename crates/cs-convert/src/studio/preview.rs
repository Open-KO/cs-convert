//! CONV-056: previews. Selecting an index entry or a feature converts only what it needs, with `convert`'s own code,
//! into a temporary folder package in the workspace; a viewport then shows it. "What it needs" is per entry
//! (Q-1816): the selected file and what it refers to, found by the converter's own reference walk, within `--only`'s
//! kinds. The scope is internal: `convert` has no option for it.
//!
//! S1 previews a layout window, the whole HUD, a model, a character with a clip, and a zone from its start position
//! (CONV-059). Effects and front-end screens come later.

use std::{
    ffi::OsString,
    fmt, fs, io,
    path::{Path, PathBuf},
    sync::Arc,
    thread::JoinHandle,
};

use cs_formats::layout::registry::{self as windows, WindowLayout};
use cs_profile::engine::hud::WindowRole;
use cs_viewer::viewport::{Clip, Look, Subject, ZoneView};
use serde::Deserialize;

use super::{Entry, Source, SourceKind, Studio, Workspace};
use crate::plugin::Registry;

/// The kinds a layout window or HUD preview converts: the layouts, the UI table that registers them, the texts.
const LAYOUT_KINDS: &[&str] = &["uif", "ui_table", "strings"];
/// A character with its skeleton, clips, parts, plugs, meshes and textures.
const CHARACTER_KINDS: &[&str] = &[
    "n3chr", "n3joint", "n3anim", "n3cpart", "n3cskin", "n3cskins", "n3cplug", "n3pmesh", "texture",
];
/// A zone: the zones table and the zones' files, terrain, objects, textures, effects and sounds.
const ZONE_KINDS: &[&str] = &["zones", "gtd", "n3shape", "texture", "fxb", "sound-table"];

/// What a preview shows, before its package exists: what the converted package is then asked for.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum PreviewSubject {
    /// The registry window whose layout is this asset.
    Layout { layout: String },
    /// Every HUD window of the registry.
    Hud,
    /// A mesh, shape or part asset as authored.
    Model { asset: String },
    /// A character as authored, posed by a clip of its clip table (by index), or its default pose.
    Character { character: String, clip: Option<usize> },
    /// A zone of the converted zones table, from its start camera; `None` is the table's first zone.
    Zone { id: Option<u32> },
}

/// Which files a preview converts, within its kinds (Q-1816).
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum PreviewScope {
    /// One file of the client (its client-relative path) and what it refers to.
    Entry(String),
    /// The layouts of the HUD's windows and what they refer to.
    Hud,
    /// Every file of the kinds that the roots reach, as `convert --only` converts them.
    Kinds,
}

/// A preview to convert: a source, the kinds and files it converts, and what to show.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct PreviewRequest {
    /// What the operator sees while it converts, such as "Layout ui_us/login_us.uif".
    pub title: String,
    pub client: Source,
    /// The kinds, as `convert --only` takes them.
    pub only: Vec<&'static str>,
    pub scope: PreviewScope,
    pub subject: PreviewSubject,
}

/// Why something has no preview.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct NoPreview(pub String);

impl fmt::Display for NoPreview {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(&self.0)
    }
}

impl std::error::Error for NoPreview {}

fn no(message: impl Into<String>) -> NoPreview {
    NoPreview(message.into())
}

impl PreviewRequest {
    /// The preview of an index entry, from the first client source that holds it.
    pub fn for_entry(studio: &Studio, entry: &Entry) -> Result<Self, NoPreview> {
        let (client, path) = entry
            .locations
            .iter()
            .find_map(|location| {
                let source = studio.source(&location.source)?;
                (source.kind == SourceKind::Client).then(|| (source.clone(), location.path.clone()))
            })
            .ok_or_else(|| no("Only files of a client folder have previews."))?;
        let asset = || {
            entry
                .cs_id
                .clone()
                .ok_or_else(|| no(format!("{} does not convert to an asset of its own.", entry.name)))
        };
        let title = |what: &str| format!("{what} {}", entry.name);
        let request = |title: String, only: &[&'static str], subject| Self {
            title,
            client: client.clone(),
            only: only.to_vec(),
            scope: PreviewScope::Entry(path.clone()),
            subject,
        };
        Ok(match entry.format.as_str() {
            "uif" => request(
                title("Layout"),
                LAYOUT_KINDS,
                PreviewSubject::Layout { layout: asset()? },
            ),
            "ui_table" => Self::hud(client.clone(), title("HUD of")),
            "n3chr" => request(
                title("Character"),
                CHARACTER_KINDS,
                PreviewSubject::Character {
                    character: asset()?,
                    clip: None,
                },
            ),
            "n3shape" => request(
                title("Model"),
                &["n3shape", "n3pmesh", "texture"],
                PreviewSubject::Model { asset: asset()? },
            ),
            "n3cpart" | "n3cplug" => request(
                title("Model"),
                &["n3cpart", "n3cskin", "n3cskins", "n3cplug", "n3pmesh", "texture"],
                PreviewSubject::Model { asset: asset()? },
            ),
            kind @ ("n3pmesh" | "n3mesh" | "n3vmesh") => {
                let kind = match kind {
                    "n3pmesh" => "n3pmesh",
                    "n3mesh" => "n3mesh",
                    _ => "n3vmesh",
                };
                request(
                    title("Model"),
                    &[kind, "texture"],
                    PreviewSubject::Model { asset: asset()? },
                )
            }
            format if format == crate::zone::KIND => Self::zone(client, title("Zones of")),
            "fxb" | "n3fxplug" | "effects" => {
                return Err(no("Effect previews are not available yet."));
            }
            _ => return Err(no(format!("{} has no preview.", entry.name))),
        })
    }

    /// The preview of a feature from the chosen client source: the HUD, or the zones.
    pub fn for_feature(studio: &Studio, feature: &str) -> Result<Self, NoPreview> {
        let client = studio
            .choices()
            .client()
            .ok()
            .flatten()
            .and_then(|id| studio.source(id))
            .cloned()
            .ok_or_else(|| no("Choose a client source first (Choices)."))?;
        let name = studio
            .features()
            .features
            .iter()
            .find(|known| known.id == feature)
            .map_or(feature, |known| known.name.as_str());
        match feature {
            "hud" => Ok(Self::hud(client, format!("Feature {name}"))),
            "zones" => Ok(Self::zone(client, format!("Feature {name}"))),
            "front_end" | "character_creation" => Err(no("Front-end previews are not available yet.")),
            _ => Err(no(format!("{name} has no preview."))),
        }
    }

    /// The HUD: the layouts of its windows, the UI table that registers them and the texts.
    fn hud(client: Source, title: String) -> Self {
        Self {
            title,
            client,
            only: LAYOUT_KINDS.to_vec(),
            scope: PreviewScope::Hud,
            subject: PreviewSubject::Hud,
        }
    }

    /// A zone preview, from the client's own data (S1). The zones table converts its zones together, so a zone
    /// preview takes the zone kinds whole.
    fn zone(client: Source, title: String) -> Self {
        Self {
            title,
            client,
            only: ZONE_KINDS.to_vec(),
            scope: PreviewScope::Kinds,
            subject: PreviewSubject::Zone { id: None },
        }
    }

    /// The converter's internal scope of the preview.
    fn pipeline_scope(&self) -> Option<crate::pipeline::Scope> {
        // A layout reads the UI table, to register its window, and the text tables, without the layouts they name.
        let context = if self.only == LAYOUT_KINDS {
            vec!["ui_table", "strings"]
        } else {
            Vec::new()
        };
        match &self.scope {
            PreviewScope::Kinds => None,
            PreviewScope::Entry(path) => Some(crate::pipeline::Scope {
                entries: [path.clone()].into(),
                hud: false,
                context,
            }),
            PreviewScope::Hud => Some(crate::pipeline::Scope {
                entries: Default::default(),
                hud: true,
                context,
            }),
        }
    }

    /// The `convert` command line of the preview's kinds, writing into `out`; the scope is passed apart.
    pub fn convert_args(&self, out: &Path) -> Vec<OsString> {
        vec![
            "cs-convert".into(),
            "convert".into(),
            "--client".into(),
            self.client.path.clone().into(),
            "--out".into(),
            out.into(),
            "--only".into(),
            self.only.join(",").into(),
        ]
    }
}

/// A converted preview: its package folder, what to show of it, and the report lines of the run.
#[derive(Debug)]
pub struct Preview {
    pub title: String,
    /// The folder package, `<workspace>/previews/<n>/ko1534.base`; `None` when the conversion wrote none.
    pub package: Option<PathBuf>,
    /// What the viewport shows, or why it cannot show anything.
    pub subject: Result<Subject, String>,
    /// The conversion's exit code (CONV-004).
    pub code: u8,
    /// The run's errors from `report.json`, and anything it printed on failure.
    pub report: Vec<String>,
}

impl Preview {
    /// Whether the preview has something to show.
    pub fn shown(&self) -> bool {
        self.package.is_some() && self.subject.is_ok()
    }
}

/// The workspace's preview folders.
pub fn previews_dir(workspace: &Workspace) -> PathBuf {
    workspace.dir().join("previews")
}

/// Removes every preview folder of the workspace but `keep`.
pub fn clear_previews(workspace: &Workspace, keep: Option<&Path>) -> io::Result<()> {
    let dir = previews_dir(workspace);
    let entries = match fs::read_dir(&dir) {
        Ok(entries) => entries,
        Err(error) if error.kind() == io::ErrorKind::NotFound => return Ok(()),
        Err(error) => return Err(error),
    };
    for entry in entries {
        let path = entry?.path();
        if keep.is_some_and(|keep| keep.starts_with(&path)) {
            continue;
        }
        if path.is_dir() {
            fs::remove_dir_all(&path)?;
        } else {
            fs::remove_file(&path)?;
        }
    }
    Ok(())
}

/// A new, empty preview folder in the workspace.
fn new_folder(workspace: &Workspace) -> io::Result<PathBuf> {
    let dir = previews_dir(workspace);
    fs::create_dir_all(&dir)?;
    Ok(tempfile::Builder::new()
        .prefix("preview-")
        .tempdir_in(dir)?
        .keep())
}

/// Converts `request` into a new preview folder of `workspace` with `convert`'s own code, and settles what to show.
pub fn convert(registry: &Registry, workspace: &Workspace, request: &PreviewRequest) -> Preview {
    let failed = |line: String| Preview {
        title: request.title.clone(),
        package: None,
        subject: Err(line.clone()),
        code: 1,
        report: vec![line],
    };
    let out = match new_folder(workspace) {
        Ok(out) => out,
        Err(error) => return failed(format!("cannot make a preview folder: {error}")),
    };
    let result = crate::cli::convert_scoped(registry, request.convert_args(&out), request.pipeline_scope());
    let mut report = report_lines(&out.join("report.json"));
    let code = match result {
        Ok(code) => code,
        Err((code, error)) => {
            report.push(error.to_string());
            code
        }
    };
    let package = out.join(crate::writer::PACKAGE_NAME);
    let package = package.is_dir().then_some(package);
    let subject = match &package {
        Some(package) if code != 2 => resolve(package, &request.subject),
        _ => Err("The conversion wrote no package: see its report lines.".to_owned()),
    };
    Preview {
        title: request.title.clone(),
        package,
        subject,
        code,
        report,
    }
}

/// A report's errors as lines, `<file>: <stage>: <reason>`; nothing when it cannot be read.
pub fn report_lines(path: &Path) -> Vec<String> {
    read_report(path).map(|report| report.errors).unwrap_or_default()
}

/// What the studio shows of a run's `report.json`.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct ReportSummary {
    /// `<file>: <stage>: <reason>`.
    pub errors: Vec<String>,
    /// `<file>: <class>: <reason>`.
    pub warnings: Vec<String>,
    /// `<file>: <reference>: <reason>`.
    pub missing_references: Vec<String>,
    pub stopped_early: bool,
}

/// Reads a run's `report.json`; `None` when it is missing or does not read.
pub fn read_report(path: &Path) -> Option<ReportSummary> {
    #[derive(Deserialize)]
    struct Report {
        #[serde(default)]
        errors: Vec<Line>,
        #[serde(default)]
        warnings: Vec<Line>,
        #[serde(default)]
        missing_references: Vec<Missing>,
        #[serde(default)]
        stopped_early: bool,
    }
    #[derive(Deserialize)]
    struct Line {
        file: String,
        #[serde(alias = "class")]
        stage: String,
        reason: String,
    }
    #[derive(Deserialize)]
    struct Missing {
        file: Option<String>,
        reference: String,
        reason: String,
    }
    let report: Report = serde_json::from_slice(&fs::read(path).ok()?).ok()?;
    let lines = |lines: Vec<Line>| -> Vec<String> {
        lines
            .into_iter()
            .map(|line| format!("{}: {}: {}", line.file, line.stage.replace('_', " "), line.reason))
            .collect()
    };
    Some(ReportSummary {
        errors: lines(report.errors),
        warnings: lines(report.warnings),
        missing_references: report
            .missing_references
            .into_iter()
            .map(|missing| {
                format!(
                    "{}: {}: {}",
                    missing.file.as_deref().unwrap_or("(root)"),
                    missing.reference,
                    missing.reason.replace('_', " ")
                )
            })
            .collect(),
        stopped_early: report.stopped_early,
    })
}

/// What the viewport shows of a converted folder package.
pub fn resolve(package: &Path, subject: &PreviewSubject) -> Result<Subject, String> {
    let asset = |id: &str| id.parse().map_err(|error| format!("{id}: {error}"));
    Ok(match subject {
        PreviewSubject::Layout { layout } => Subject::LayoutWindow {
            window: window_of(package, layout)?,
            set: None,
            ui_scale: None,
        },
        PreviewSubject::Hud => {
            let registry = window_registry(package)?;
            let hud = WindowRole::ALL.iter().any(|role| {
                registry
                    .get(role.name())
                    .is_some_and(|window| !window.template && window.layout.is_some())
            });
            if !hud {
                return Err(
                    "The converted window registry has no HUD window: see its report lines.".to_owned(),
                );
            }
            Subject::HudSet {
                set: None,
                ui_scale: None,
            }
        }
        PreviewSubject::Model { asset: id } => {
            if !package.join(id).is_file() {
                return Err(format!(
                    "The conversion did not write {id}: see its report lines."
                ));
            }
            Subject::Model(asset(id)?)
        }
        PreviewSubject::Character { character, clip } => {
            if !package.join(character).is_file() {
                return Err(format!(
                    "The conversion did not write {character}: see its report lines."
                ));
            }
            Subject::Character(Look {
                clip: clip.map(Clip::Index),
                ..Look::new(asset(character)?)
            })
        }
        PreviewSubject::Zone { id } => {
            let zones = zone_ids(package)?;
            let id = match id {
                Some(id) if zones.contains(id) => *id,
                Some(id) => return Err(format!("The zones table has no zone {id}.")),
                None => *zones
                    .first()
                    .ok_or_else(|| "The zones table has no zone.".to_owned())?,
            };
            Subject::Zone {
                id,
                view: ZoneView::Default,
            }
        }
    })
}

/// The package's window registry.
fn window_registry(package: &Path) -> Result<windows::WindowRegistry, String> {
    let bytes = fs::read(package.join(windows::ASSET_ID))
        .map_err(|_| "The conversion wrote no window registry: see its report lines.".to_owned())?;
    windows::read(&bytes).map_err(|error| format!("{}: {error}", windows::ASSET_ID))
}

/// The registry window, not a template, whose layout (shared or for any nation) is `layout`.
fn window_of(package: &Path, layout: &str) -> Result<String, String> {
    window_registry(package)?
        .iter()
        .filter(|(_, window)| !window.template)
        .find(|(_, window)| match &window.layout {
            Some(WindowLayout::Shared(id)) => id == layout,
            Some(WindowLayout::ByNation(nations)) => nations.values().any(|id| id == layout),
            None => false,
        })
        .map(|(name, _)| name.clone())
        .ok_or_else(|| format!("No window of the registry shows {layout}."))
}

/// The zone IDs of the package's zones table, in table order.
pub fn zone_ids(package: &Path) -> Result<Vec<u32>, String> {
    #[derive(Deserialize)]
    struct Zones {
        #[serde(default)]
        row: Vec<Row>,
    }
    #[derive(Deserialize)]
    struct Row {
        id: u32,
    }
    let text = fs::read_to_string(package.join("tables/zones.toml"))
        .map_err(|_| "The conversion wrote no zones table: see its report lines.".to_owned())?;
    let zones: Zones = toml::from_str(&text).map_err(|error| format!("tables/zones.toml: {error}"))?;
    Ok(zones.row.into_iter().map(|row| row.id).collect())
}

/// A preview converting on a thread of its own.
pub struct PreviewJob {
    handle: JoinHandle<Preview>,
}

impl PreviewJob {
    pub fn start(registry: Arc<Registry>, workspace: Workspace, request: PreviewRequest) -> Self {
        Self {
            handle: std::thread::spawn(move || convert(&registry, &workspace, &request)),
        }
    }

    pub fn is_finished(&self) -> bool {
        self.handle.is_finished()
    }

    /// Waits for the conversion.
    pub fn join(self) -> Preview {
        self.handle.join().unwrap_or_else(|_| Preview {
            title: String::new(),
            package: None,
            subject: Err("The preview stopped unexpectedly.".into()),
            code: 1,
            report: vec!["The preview stopped unexpectedly.".into()],
        })
    }
}
