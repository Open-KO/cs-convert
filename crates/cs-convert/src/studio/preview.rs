//! CONV-056: previews. Selecting an index entry or a feature converts only what it needs, with `convert`'s own code,
//! into a temporary folder package in the workspace; a viewport then shows it. "What it needs" is per entry
//! (Q-1816): the selected file and what it refers to, found by the converter's own reference walk, within `--only`'s
//! kinds. The scope is internal: `convert` has no option for it.
//!
//! S1 previews a layout window, the whole HUD, a model, a character with a clip, and a zone from its start position
//! (CONV-059). S2 adds an effect bundle, played in a loop, and the front end's screens (GST-001), each drawn with the
//! windows it shows (GST-010).

use std::{
    ffi::OsString,
    fmt, fs, io,
    path::{Path, PathBuf},
    sync::{
        Arc,
        atomic::{AtomicBool, Ordering},
        mpsc,
    },
    thread::JoinHandle,
    time::{Duration, Instant},
};

use cs_engine::assets::RuntimeProfile;
use cs_render::wgpu;
use cs_viewer::{ViewportConfig, package::ProgressSink};

use cs_formats::layout::registry::{self as windows, WindowLayout};
use cs_profile::engine::{
    front::{FRONT_FILE, LOADING_FILE, SCREENS_FILE, SPLASH_FILE},
    hud::WindowRole,
};
use cs_viewer::viewport::{Clip, Look, Subject, ZoneView};
use serde::Deserialize;

use super::{Entry, Source, SourceKind, Studio, Workspace};

mod clips;
mod part;
use crate::{
    cli::pack::Warnings,
    plugin::Registry,
    sharing::{Gate, Sharing, limit_beside_preview},
};
pub use clips::CharacterClips;

/// The kinds a layout window or HUD preview converts: the layouts, the UI table that registers them, the texts.
const LAYOUT_KINDS: &[&str] = &["uif", "ui_table", "strings"];
/// A character with its skeleton, clips, parts, plugs, meshes and textures.
const CHARACTER_KINDS: &[&str] = &[
    "n3chr", "n3joint", "n3anim", "n3cpart", "n3cskin", "n3cskins", "n3cplug", "n3pmesh", "texture",
];
/// A zone: the zones table and the zones' files, terrain, objects, textures, effects and sounds, and the sky files the
/// zones table names, which give each zone its environment (MAP-130, MAP-180).
const ZONE_KINDS: &[&str] = &[
    "zones",
    "gtd",
    "n3shape",
    "texture",
    "fxb",
    "sound-table",
    "n3sky",
];

/// An effect bundle with the effect shapes, their meshes and the textures its parts draw (51e §1.1). A bundle names
/// no sound: the effect table gives an effect its sound, and an effect previewed alone plays none.
const EFFECT_KINDS: &[&str] = &["fxb", "n3shape", "n3pmesh", "texture"];

/// The client file a front-end preview takes besides the front end's own inputs: the player looks table, whose rows
/// the front-end profile checks (MAP-196). The front end's run is the one the Character tab's data takes (CONV-066):
/// without `--only`, so its tables convert whole and the front-end profile is written.
const FRONT_ENTRIES: [&str; 1] = ["data/upc_defaultlooks.tbl"];

/// The front-end screens (GST-001) that show windows, in the order the client reaches them, each with the window of
/// the registry it shows (GST-010). The start-up and world screens show none.
pub const FRONT_SCREENS: [(&str, &str); 5] = [
    ("splash", "splash"),
    ("login", "login"),
    ("nation_select", "nation_select"),
    ("character_select", "character_select"),
    ("loading", "loading"),
];

/// What a preview shows, before its package exists: what the converted package is then asked for.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum PreviewSubject {
    /// The registry window whose layout is this asset.
    Layout { layout: String },
    /// Every HUD window of the registry.
    Hud,
    /// A mesh or shape asset as authored.
    Model { asset: String },
    /// A part or plug asset, shown alone on a character that wears it (its file is `character`, found on the preview
    /// worker; the engine's viewport draws a part or plug only on a character).
    Part {
        asset: String,
        character: Option<String>,
    },
    /// A character as authored, posed by a clip of its clip table (by index), or its default pose.
    Character { character: String, clip: Option<usize> },
    /// A zone of the converted zones table, from its start camera; `None` is the table's first zone.
    Zone { id: Option<u32> },
    /// An effect bundle asset, started again each time it ends.
    Effect { asset: String },
    /// A front-end screen (GST-001) of the converted front end, by its ID; `None` is the first screen its profile
    /// names.
    FrontScreen { screen: Option<String> },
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
    /// The front end's own inputs (its select scenes, sounds and windows' layouts) and the player looks table, with
    /// the UI table and the texts as context, and the tables whole: what the front-end profile is written from.
    Front,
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
                title("Part"),
                CHARACTER_KINDS,
                PreviewSubject::Part {
                    asset: asset()?,
                    character: None,
                },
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
            "fxb" => request(
                title("Effect"),
                EFFECT_KINDS,
                PreviewSubject::Effect { asset: asset()? },
            ),
            // The viewport plays an effect bundle at a point; a plug places bundles on a character's joints.
            "n3fxplug" => {
                return Err(no(format!(
                    "{} places effects on a character's joints and has no preview of its own: preview an effect \
                     bundle (.fxb) it names.",
                    entry.name
                )));
            }
            "effects" => {
                return Err(no(format!(
                    "{} is the effect table and has no preview of its own: preview an effect bundle (.fxb) it names.",
                    entry.name
                )));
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
            "front_end" => Ok(Self::front(client, format!("Feature {name}"))),
            // GST-001 names character creation an overlay of the character select screen, not a screen.
            "character_creation" => Err(no(format!(
                "{name} has no preview of its own: GST-001 makes character creation an overlay of the \
                 character_select screen, not a front-end screen, and a front-end screen's preview shows no overlays \
                 (GST-010). Preview the front end for its character_select screen, or the create window's layout \
                 from the index."
            ))),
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

    /// The front end: converted as its profile is written, then shown screen by screen (CONV-056, CONV-059 S2).
    fn front(client: Source, title: String) -> Self {
        Self {
            title,
            client,
            only: Vec::new(),
            scope: PreviewScope::Front,
            subject: PreviewSubject::FrontScreen { screen: None },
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
                files_only: false,
                front: false,
                glows: Default::default(),
            }),
            PreviewScope::Hud => Some(crate::pipeline::Scope {
                entries: Default::default(),
                hud: true,
                context,
                files_only: false,
                front: false,
                glows: Default::default(),
            }),
            // The texts come as context, for the windows' strings; the front end adds its own inputs and the UI table.
            PreviewScope::Front => Some(crate::pipeline::Scope {
                entries: FRONT_ENTRIES.iter().map(|entry| (*entry).to_owned()).collect(),
                hud: false,
                context: vec!["strings"],
                files_only: false,
                front: true,
                glows: Default::default(),
            }),
        }
    }

    /// The `convert` command line of the preview's kinds, writing into `out`; the scope is passed apart. A preview
    /// without kinds (the front end) has no `--only`.
    pub fn convert_args(&self, out: &Path) -> Vec<OsString> {
        let mut args: Vec<OsString> = vec![
            "cs-convert".into(),
            "convert".into(),
            "--client".into(),
            self.client.path.clone().into(),
            "--out".into(),
            out.into(),
        ];
        if !self.only.is_empty() {
            args.extend(["--only".into(), self.only.join(",").into()]);
        }
        args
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
    /// The run's errors from `report.json`, and anything it printed on failure. When the subject is not shown, also
    /// its warnings and missing references, those of the preview's own files first (see `not_shown`).
    pub report: Vec<String>,
    /// The warnings the engine gave as it opened the package for the viewport (ENG-164), in its order and wording;
    /// a missing required string, for one. They are listed with the report lines, noted on the status line when they
    /// matter to what is shown ([`Preview::noted_load_warnings`]), and never printed.
    pub load_warnings: Vec<String>,
    /// A character's clips, and why it has none (Q-1854); `None` for other subjects.
    pub clips: Option<CharacterClips>,
    /// A layout shown alone, through a preview-only one-window registry (Q-1853); [`Preview::alone`] says why.
    pub shown_alone: bool,
    /// For a part or plug, the character file it is shown on.
    pub worn_by: Option<String>,
    /// For a front-end preview, the screens (GST-001) its converted profile names, in the order the client reaches
    /// them; the pane goes through them without converting again.
    pub screens: Vec<String>,
}

impl Preview {
    /// For a layout shown alone (Q-1853), why the conversion wrote no window registry: the report's line, or a pointer
    /// to the report.
    pub fn alone(&self) -> Option<&str> {
        self.shown_alone.then(|| no_registry_reason(&self.report))
    }

    /// Whether the preview has something to show.
    pub fn shown(&self) -> bool {
        self.package.is_some() && self.subject.is_ok()
    }

    /// Whether the viewport draws text for this preview: a layout, the HUD or a front-end screen. Only these show a
    /// missing string.
    fn draws_text(&self) -> bool {
        matches!(
            self.subject,
            Ok(Subject::LayoutWindow { .. } | Subject::HudSet { .. } | Subject::FrontScreen { .. })
        )
    }

    /// The warnings the package's load gave (ENG-164) that matter to what is shown. A preview package carries only
    /// its subject, so it never has the client's strings: a missing required string is listed in the report but
    /// noted only for a preview that draws text.
    pub fn noted_load_warnings(&self) -> impl Iterator<Item = &str> {
        let draws_text = self.draws_text();
        self.load_warnings
            .iter()
            .map(String::as_str)
            .filter(move |warning| draws_text || !warning.contains(": missing string "))
    }

    /// The note on the warnings the package's load gave (ENG-164) that matter to what is shown: how many, and the
    /// first.
    pub fn load_note(&self) -> Option<String> {
        let mut noted = self.noted_load_warnings();
        let first = noted.next()?;
        let first = first.strip_prefix("warning: ").unwrap_or(first);
        Some(match 1 + noted.count() {
            1 => format!("Opening the package gave a warning: {first}"),
            count => format!("Opening the package gave {count} warnings, the first: {first}"),
        })
    }
}

#[cfg(test)]
mod load_note_tests {
    use super::*;

    fn preview(subject: Result<Subject, String>, load_warnings: &[&str]) -> Preview {
        Preview {
            title: "t".into(),
            package: None,
            subject,
            code: 0,
            report: Vec::new(),
            load_warnings: load_warnings.iter().map(|line| (*line).to_owned()).collect(),
            clips: None,
            shown_alone: false,
            worn_by: None,
            screens: Vec::new(),
        }
    }

    const MISSING: &str =
        "warning: strings/ui.toml: missing string ui.ok (STR-001): the client shows [ui.ok]";
    const OTHER: &str = "warning: textures/a.toml: something else";

    #[test]
    fn eng_164_a_missing_string_is_noted_only_where_text_is_drawn() {
        let hud = Subject::HudSet {
            set: None,
            ui_scale: None,
            all_windows: false,
        };
        let noted = preview(Ok(hud), &[MISSING]);
        assert_eq!(
            noted.load_note().as_deref(),
            Some(
                "Opening the package gave a warning: strings/ui.toml: missing string ui.ok (STR-001): the client shows [ui.ok]"
            )
        );
        let not_shown = preview(Err("none".into()), &[MISSING]);
        assert_eq!(not_shown.load_note(), None);
        let other = preview(Err("none".into()), &[MISSING, OTHER, OTHER]);
        assert_eq!(
            other.load_note().as_deref(),
            Some("Opening the package gave 2 warnings, the first: textures/a.toml: something else")
        );
    }
}

#[cfg(test)]
mod not_shown_tests {
    use super::*;

    fn summary(warnings: &[&str], missing: &[&str]) -> ReportSummary {
        let lines = |lines: &[&str]| lines.iter().map(|line| (*line).to_owned()).collect();
        ReportSummary {
            warnings: lines(warnings),
            missing_references: lines(missing),
            ..ReportSummary::default()
        }
    }

    const WHY: &str = "The conversion did not write demo/a.cschr: see its report lines.";

    /// CONV-056: a subject that is not shown lists every entry of the report, warnings and missing references
    /// included, its own file's first, and its reason names the first of them.
    #[test]
    fn conv_056_a_subject_not_shown_lists_the_report_its_own_entries_first() {
        let summary = summary(
            &["demo/b.n3pmesh: known defect: b", "Demo/A.n3chr: known defect: a"],
            &["demo/a.n3chr: Demo\\A.N3Joint: not indexed"],
        );
        let errors = ["demo/c.dxt: read: c".to_owned()];
        let (why, lines) = not_shown(WHY.into(), &errors, &summary, &["demo/a.n3chr".into()]);
        assert_eq!(
            why,
            "The conversion did not write demo/a.cschr (Demo/A.n3chr: known defect: a): see its report lines."
        );
        assert_eq!(
            lines,
            [
                "Demo/A.n3chr: known defect: a",
                "demo/a.n3chr: Demo\\A.N3Joint: not indexed",
                "demo/c.dxt: read: c",
                "demo/b.n3pmesh: known defect: b",
            ]
        );
        // No entry of its own file: every entry is listed, and the reason points to them.
        let (why, lines) = not_shown(WHY.into(), &errors, &summary, &["demo/d.n3chr".into()]);
        assert_eq!(why, WHY);
        assert_eq!(lines.len(), 4);
        // A file whose name only begins with the entry's is not the entry's.
        let (why, _) = not_shown(WHY.into(), &[], &summary, &["demo/a.n3".into()]);
        assert_eq!(why, WHY);
        // A report with no entry says so.
        let (why, lines) = not_shown(WHY.into(), &[], &ReportSummary::default(), &[]);
        assert_eq!(
            why,
            "The conversion did not write demo/a.cschr: its report has no entry."
        );
        assert!(lines.is_empty());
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
    convert_shared(registry, workspace, request, Sharing::default())
}

/// As [`convert`], sharing the machine as `sharing` says: a set cancel flag stops the conversion at its next batch.
pub(crate) fn convert_shared(
    registry: &Registry,
    workspace: &Workspace,
    request: &PreviewRequest,
    sharing: Sharing,
) -> Preview {
    let failed = |line: String| Preview {
        title: request.title.clone(),
        package: None,
        subject: Err(line.clone()),
        code: 1,
        report: vec![line],
        load_warnings: Vec::new(),
        clips: None,
        shown_alone: false,
        worn_by: None,
        screens: Vec::new(),
    };
    // The client files the preview is of: its entry, and the character a part is worn by.
    let mut own_files: Vec<String> = match &request.scope {
        PreviewScope::Entry(entry) => vec![entry.clone()],
        // The front-end profile's own error is filed under its front file.
        PreviewScope::Front => vec![FRONT_FILE.to_owned()],
        _ => Vec::new(),
    };
    // A part or plug converts with a character that wears it, and is shown alone on it.
    let mut worn_by = None;
    let worn;
    let request = match &request.subject {
        PreviewSubject::Part {
            asset,
            character: None,
        } => {
            let PreviewScope::Entry(entry) = &request.scope else {
                return failed("a part preview converts one entry".to_owned());
            };
            let wearer = match part::wearer(&request.client.path, entry) {
                Ok(wearer) => wearer,
                Err(why) => return failed(why),
            };
            worn = PreviewRequest {
                scope: PreviewScope::Entry(wearer.path.clone()),
                subject: PreviewSubject::Part {
                    asset: asset.clone(),
                    character: Some(wearer.character),
                },
                ..request.clone()
            };
            own_files.push(wearer.path.clone());
            worn_by = Some(wearer.path);
            &worn
        }
        _ => request,
    };
    let out = match new_folder(workspace) {
        Ok(out) => out,
        Err(error) => return failed(format!("cannot make a preview folder: {error}")),
    };
    let result = crate::cli::convert_scoped(
        registry,
        request.convert_args(&out),
        request.pipeline_scope(),
        sharing,
    );
    let summary = read_report(&out.join("report.json")).unwrap_or_default();
    let mut report = summary.errors.clone();
    let code = match result {
        Ok(code) => code,
        Err((code, error)) => {
            report.push(error.to_string());
            code
        }
    };
    let package = out.join(crate::writer::PACKAGE_NAME);
    let package = package.is_dir().then_some(package);
    let mut shown_alone = false;
    let subject = match &package {
        Some(package) if code != 2 && !package.join(windows::ASSET_ID).is_file() => {
            // CONV-056 (Q-1853): without a window registry a layout is shown alone, and the HUD fails; both name the
            // report's reason.
            let why = no_registry_reason(&report);
            match &request.subject {
                PreviewSubject::Layout { layout } => {
                    let shown = show_alone(package, layout).and_then(|()| resolve(package, &request.subject));
                    shown_alone = shown.is_ok();
                    shown
                }
                PreviewSubject::Hud => Err(format!("The conversion wrote no window registry: {why}")),
                subject => resolve(package, subject),
            }
        }
        Some(package) if code != 2 => resolve(package, &request.subject),
        _ => Err("The conversion wrote no package: see its report lines.".to_owned()),
    };
    // A front end whose profile was not written and whose report names no error of it: the run found no front end.
    let subject = match subject {
        Err(_)
            if request.scope == PreviewScope::Front
                && package
                    .as_ref()
                    .is_some_and(|package| !package.join(FRONT_FILE).is_file())
                && !report.iter().any(|line| line.starts_with(FRONT_FILE)) =>
        {
            Err(NO_FRONT_END.to_owned())
        }
        subject => subject,
    };
    let subject = subject.map_err(|why| {
        let (why, lines) = not_shown(why, &report, &summary, &own_files);
        report = lines;
        why
    });
    let clips = match (&package, &subject) {
        (Some(package), Ok(Subject::Character(look))) => Some(
            clips::read(package, look.character.as_str(), &summary.warnings).unwrap_or_else(|why| {
                CharacterClips {
                    count: 0,
                    note: Some(format!("The character's clips do not read: {why}")),
                }
            }),
        ),
        _ => None,
    };
    let screens = match (&package, &subject) {
        (Some(package), Ok(Subject::FrontScreen { .. })) => front_screens(package).unwrap_or_default(),
        _ => Vec::new(),
    };
    Preview {
        title: request.title.clone(),
        package,
        subject,
        code,
        report,
        load_warnings: Vec::new(),
        clips,
        shown_alone,
        worn_by,
        screens,
    }
}

/// Why a front-end preview shows nothing when its run wrote no front-end profile and reported no error of it.
const NO_FRONT_END: &str = "The conversion wrote no front-end profile and reported no error of it: the client has \
                            none of the select scene's files the front end is converted from (MAP-190), so it has no \
                            front-end screens to show.";

/// CONV-056 (Q-1853): the report line that says why a run wrote no window registry, or a pointer to the report.
fn no_registry_reason(report: &[String]) -> &str {
    report
        .iter()
        .find(|line| line.contains(crate::layout::NO_REGISTRY))
        .map_or("see its report lines", String::as_str)
}

/// The tail of a reason that leaves the cause to the report lines.
const SEE_REPORT: &str = ": see its report lines.";

/// CONV-056: what a preview whose subject is not shown says, and the report lines it lists. A preview converts its
/// subject and what that refers to, so every entry of its report (errors, then warnings, then missing references,
/// after `errors`'s other lines) concerns them, and all are listed: the cause is never left in `report.json` alone.
/// The entries of the preview's own files (`own_files`, client-relative) come first, and the first of them is named in
/// the reason. A report with no entry at all is said to have none.
fn not_shown(
    why: String,
    errors: &[String],
    summary: &ReportSummary,
    own_files: &[String],
) -> (String, Vec<String>) {
    let own = |line: &str| {
        own_files.iter().any(|file| {
            line.get(..file.len())
                .is_some_and(|head| head.eq_ignore_ascii_case(file))
                && line[file.len()..].starts_with(": ")
        })
    };
    let mut lines: Vec<String> = errors
        .iter()
        .chain(&summary.warnings)
        .chain(&summary.missing_references)
        .cloned()
        .collect();
    lines.sort_by_key(|line| !own(line));
    let Some(head) = why.strip_suffix(SEE_REPORT) else {
        return (why, lines);
    };
    let why = match lines.first() {
        Some(first) if own(first) => format!("{head} ({first}){SEE_REPORT}"),
        Some(_) => why,
        None => format!("{head}: its report has no entry."),
    };
    (why, lines)
}

/// CONV-056 (Q-1853): gives a preview package that has no window registry a preview-only one: one window, named after
/// `layout`, that shows it with no role and the default placement.
fn show_alone(package: &Path, layout: &str) -> Result<(), String> {
    if !package.join(layout).is_file() {
        return Err(format!(
            "The conversion did not write {layout}: see its report lines."
        ));
    }
    let name = layout
        .rsplit('/')
        .next()
        .and_then(|file| file.split('.').next())
        .filter(|name| !name.is_empty())
        .unwrap_or(layout);
    let mut window = toml::Table::new();
    window.insert("layout".into(), layout.into());
    let registry = toml::Table::from_iter([(name.to_owned(), toml::Value::Table(window))]);
    let path = package.join(windows::ASSET_ID);
    let written = toml::to_string(&registry)
        .map_err(|error| error.to_string())
        .and_then(|text| {
            fs::create_dir_all(path.parent().unwrap_or(package))
                .and_then(|()| fs::write(&path, text))
                .map_err(|error| error.to_string())
        });
    written.map_err(|error| format!("cannot write the preview's window registry: {error}"))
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
            // CONV-056 (Q-2220): the HUD as on entering the world; the preview tab's "All windows" switch draws the
            // whole set.
            Subject::HudSet {
                set: None,
                ui_scale: None,
                all_windows: false,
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
        PreviewSubject::Part {
            asset,
            character: Some(character),
        } => part::look(package, character, asset)?,
        PreviewSubject::Part { character: None, .. } => {
            return Err("No character to show the part on was found.".to_owned());
        }
        PreviewSubject::Effect { asset: id } => {
            if !package.join(id).is_file() {
                return Err(format!(
                    "The conversion did not write {id}: see its report lines."
                ));
            }
            Subject::Effect(asset(id)?)
        }
        PreviewSubject::FrontScreen { screen } => {
            let screens = front_screens(package)?;
            let screen = match screen {
                Some(screen) if screens.contains(screen) => screen.clone(),
                Some(screen) => return Err(format!("The converted front end has no screen {screen}.")),
                None => screens[0].clone(),
            };
            Subject::FrontScreen {
                screen,
                set: None,
                ui_scale: None,
            }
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

/// The front-end screens (GST-001) a converted front-end profile names, in [`FRONT_SCREENS`]' order: each screen
/// whose window the registry gives a layout, the splash only with the profile's splash file (GST-001), the others
/// only where the profile's screen bindings name their window (GST-012; a client of another version may lack one,
/// CONV-062), and the loading screen also by the windows its variants name (KOP-078). Never empty.
pub fn front_screens(package: &Path) -> Result<Vec<String>, String> {
    if !package.join(FRONT_FILE).is_file() {
        return Err("The conversion wrote no front-end profile: see its report lines.".to_owned());
    }
    let registry = window_registry(package)?;
    let shows = |window: &str| {
        registry
            .get(window)
            .is_some_and(|entry| !entry.template && entry.layout.is_some())
    };
    let read = |file: &str| -> Result<Option<toml::Table>, String> {
        match fs::read_to_string(package.join(file)) {
            Ok(text) => toml::from_str(&text)
                .map(Some)
                .map_err(|error| format!("{file}: {error}")),
            Err(error) if error.kind() == io::ErrorKind::NotFound => Ok(None),
            Err(error) => Err(format!("{file}: {error}")),
        }
    };
    let bound = read(SCREENS_FILE)?.unwrap_or_default();
    let loading = read(LOADING_FILE)?.unwrap_or_default();
    let variants: Vec<&str> = loading
        .get("variants")
        .and_then(toml::Value::as_array)
        .into_iter()
        .flatten()
        .filter_map(|variant| variant.get("window")?.as_str())
        .collect();
    let splash = package.join(SPLASH_FILE).is_file();
    let screens: Vec<String> = FRONT_SCREENS
        .iter()
        .filter(|(screen, window)| match *screen {
            "splash" => splash && shows(window),
            "loading" => shows(window) || variants.iter().any(|window| shows(window)),
            _ => bound.contains_key(*window) && shows(window),
        })
        .map(|(screen, _)| (*screen).to_owned())
        .collect();
    if screens.is_empty() {
        return Err(
            "The converted front-end profile names no screen whose window has a layout: see its report lines."
                .to_owned(),
        );
    }
    Ok(screens)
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

/// What the preview worker gives back for a request.
#[derive(Debug)]
pub enum Outcome {
    /// The preview converted (or failed to); with a package, `config` is the package opened for the viewport, or why
    /// it does not open.
    Converted {
        preview: Box<Preview>,
        config: Option<Result<Box<ViewportConfig>, String>>,
    },
    /// The request was cancelled, or a newer one replaced it before it finished.
    Cancelled,
}

/// A request's answer from the preview worker.
#[derive(Debug)]
pub struct Finished {
    /// The request's number, from [`PreviewWorker::request`].
    pub id: u64,
    pub outcome: Outcome,
    /// How long the conversion took on the worker.
    pub converted_in: Duration,
}

/// A test's hook on the preview worker.
pub(crate) type JobHook = Arc<dyn Fn(u64) + Send + Sync>;

struct Job {
    id: u64,
    request: PreviewRequest,
    cancel: Arc<AtomicBool>,
}

/// CONV-050 (Q-1829): previews' own worker thread, separate from the scan's pool. A request starts converting at once,
/// scan or no scan; the newest request wins (an older one still converting is cancelled at its next batch, and one
/// not yet started never starts). While a preview converts, the scan pool's gate keeps at most (cores − 2) threads at
/// work, at least 1. The worker also opens the converted package for the viewport and reads its runtime profile, and
/// removes older preview folders, so the window's thread reads no file.
pub struct PreviewWorker {
    jobs: Option<mpsc::Sender<Job>>,
    results: mpsc::Receiver<Finished>,
    /// The newest request and its cancel flag, until its answer is taken.
    current: Option<(u64, Arc<AtomicBool>)>,
    next: u64,
    handle: Option<JoinHandle<()>>,
    /// The step the worker is at, for the window's status line (CONV-056, Q-1854).
    step: Arc<std::sync::Mutex<&'static str>>,
}

/// The worker's steps, as the status line names them.
const IDLE: &str = "waiting for a request";
const CONVERTING: &str = "converting the files";
const OPENING: &str = "opening the converted package for the viewport";
const CLEARING: &str = "removing older preview folders";

impl PreviewWorker {
    /// Starts the worker on `workspace`. Preview folders a previous window left are removed first. While a preview
    /// converts, `scan_gate` (the scan pool's gate) is lowered to [`limit_beside_preview`] of `cores`.
    pub fn start(registry: Arc<Registry>, workspace: Workspace, scan_gate: Arc<Gate>, cores: usize) -> Self {
        Self::start_with_hook(registry, workspace, scan_gate, cores, None)
    }

    /// As [`Self::start`]; `hook` is called on the worker with each request's number once the scan's gate is lowered,
    /// before the request converts (a test's slow start).
    pub(crate) fn start_with_hook(
        registry: Arc<Registry>,
        workspace: Workspace,
        scan_gate: Arc<Gate>,
        cores: usize,
        hook: Option<JobHook>,
    ) -> Self {
        let (jobs, inbox) = mpsc::channel::<Job>();
        let (outbox, results) = mpsc::channel();
        let step = Arc::new(std::sync::Mutex::new(IDLE));
        let worker_step = Arc::clone(&step);
        let handle = std::thread::Builder::new()
            .name("cs-convert preview".into())
            .spawn(move || {
                let _ = clear_previews(&workspace, None);
                // The package last answered, which the window may be showing.
                let mut shown = None;
                while let Ok(mut job) = inbox.recv() {
                    // The newest request wins: older ones waiting are answered as cancelled, unstarted.
                    while let Ok(newer) = inbox.try_recv() {
                        let _ = outbox.send(Finished {
                            id: job.id,
                            outcome: Outcome::Cancelled,
                            converted_in: Duration::ZERO,
                        });
                        job = newer;
                    }
                    // A request that panics on the worker is answered as failed, and the worker goes on: the window
                    // never waits for an answer that cannot come.
                    let (id, title) = (job.id, job.request.title.clone());
                    let started = Instant::now();
                    let set_step = |step| {
                        if let Ok(mut current) = worker_step.lock() {
                            *current = step;
                        }
                    };
                    let finished = std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| {
                        run_job(
                            (&registry, &workspace, &scan_gate, cores),
                            job,
                            hook.as_ref(),
                            &mut shown,
                            &set_step,
                        )
                    }))
                    .unwrap_or_else(|panic| {
                        scan_gate.set_limit(cores);
                        let why = panic
                            .downcast_ref::<&str>()
                            .copied()
                            .or_else(|| panic.downcast_ref::<String>().map(String::as_str))
                            .unwrap_or("a panic");
                        let line = format!("The preview worker stopped on this preview: {why}");
                        Finished {
                            id,
                            outcome: Outcome::Converted {
                                preview: Box::new(Preview {
                                    title,
                                    package: None,
                                    subject: Err(line.clone()),
                                    code: 1,
                                    report: vec![line],
                                    load_warnings: Vec::new(),
                                    clips: None,
                                    shown_alone: false,
                                    worn_by: None,
                                    screens: Vec::new(),
                                }),
                                config: None,
                            },
                            converted_in: started.elapsed(),
                        }
                    });
                    set_step(IDLE);
                    if outbox.send(finished).is_err() {
                        break;
                    }
                }
            })
            .expect("the preview thread starts");
        Self {
            jobs: Some(jobs),
            results,
            current: None,
            next: 0,
            handle: Some(handle),
            step,
        }
    }

    /// The step the worker is at: converting, opening the package, or waiting for a request.
    pub fn step(&self) -> &'static str {
        self.step.lock().map_or(IDLE, |step| *step)
    }

    /// Asks for a preview; a request still converting is cancelled. Returns the request's number.
    pub fn request(&mut self, request: PreviewRequest) -> u64 {
        self.cancel();
        self.next += 1;
        let cancel = Arc::new(AtomicBool::new(false));
        self.current = Some((self.next, Arc::clone(&cancel)));
        if let Some(jobs) = &self.jobs {
            let _ = jobs.send(Job {
                id: self.next,
                request,
                cancel,
            });
        }
        self.next
    }

    /// Cancels the newest request; its answer comes back as [`Outcome::Cancelled`] unless it had already finished.
    pub fn cancel(&self) {
        if let Some((_, cancel)) = &self.current {
            cancel.store(true, Ordering::Relaxed);
        }
    }

    /// Whether the newest request is still waiting for its answer.
    pub fn busy(&self) -> bool {
        self.current.is_some()
    }

    /// The newest request's answer, once it is there; older answers are dropped. Never waits.
    pub fn poll(&mut self) -> Option<Finished> {
        while let Ok(finished) = self.results.try_recv() {
            if let Some(answer) = self.take(finished) {
                return Some(answer);
            }
        }
        None
    }

    /// Waits for the newest request's answer (for callers without frames); `None` when nothing is asked.
    pub fn wait(&mut self) -> Option<Finished> {
        while self.current.is_some() {
            let finished = self.results.recv().ok()?;
            if let Some(answer) = self.take(finished) {
                return Some(answer);
            }
        }
        None
    }

    fn take(&mut self, finished: Finished) -> Option<Finished> {
        let newest = self.current.as_ref().is_some_and(|(id, _)| *id == finished.id);
        newest.then(|| {
            self.current = None;
            finished
        })
    }
}

impl Drop for PreviewWorker {
    fn drop(&mut self) {
        self.cancel();
        self.jobs = None;
        if let Some(handle) = self.handle.take() {
            let _ = handle.join();
        }
    }
}

/// One request on the worker: converts with the scan's gate lowered, then opens the package. Every preview folder but
/// the one answered last (`shown`) is removed.
fn run_job(
    (registry, workspace, scan_gate, cores): (&Registry, &Workspace, &Gate, usize),
    job: Job,
    hook: Option<&JobHook>,
    shown: &mut Option<PathBuf>,
    step: &dyn Fn(&'static str),
) -> Finished {
    let cancelled = |converted_in| Finished {
        id: job.id,
        outcome: Outcome::Cancelled,
        converted_in,
    };
    scan_gate.set_limit(limit_beside_preview(cores));
    if let Some(hook) = hook {
        hook(job.id);
    }
    // A request cancelled before it started never converts.
    if job.cancel.load(Ordering::Relaxed) {
        scan_gate.set_limit(cores);
        let _ = clear_previews(workspace, shown.as_deref());
        return cancelled(Duration::ZERO);
    }
    let started = Instant::now();
    let sharing = Sharing {
        gate: None,
        cancel: Some(Arc::clone(&job.cancel)),
    };
    step(CONVERTING);
    let mut preview = convert_shared(registry, workspace, &job.request, sharing);
    let converted_in = started.elapsed();
    scan_gate.set_limit(cores);
    if job.cancel.load(Ordering::Relaxed) {
        let _ = clear_previews(workspace, shown.as_deref());
        return cancelled(converted_in);
    }
    step(OPENING);
    let config = match (&preview.package, &preview.subject) {
        (Some(package), Ok(_)) => Some(open_package(package, &mut preview.load_warnings).map(Box::new)),
        _ => None,
    };
    step(CLEARING);
    let _ = clear_previews(workspace, preview.package.as_deref());
    shown.clone_from(&preview.package);
    Finished {
        id: job.id,
        outcome: Outcome::Converted {
            preview: Box::new(preview),
            config,
        },
        converted_in,
    }
}

/// The viewport configuration of a folder package, read as the viewer reads one in developer mode, with its runtime
/// profile loaded (so the viewport's creation reads no profile). The warnings the package's build and its profile's
/// load give (ENG-164: a missing string, a quest without a step 1) are added to `warnings` as `warning: <message>`, in
/// the engine's order; nothing is printed, also when the package or its profile does not open.
pub fn open_package(package: &Path, warnings: &mut Vec<String>) -> Result<ViewportConfig, String> {
    let sink = Arc::new(Warnings::default());
    let opened = cs_viewer::package::open_folder_with(
        package,
        cs_pack::cs_pack_core::Limits::default(),
        Some(Arc::clone(&sink) as Arc<dyn ProgressSink>),
    );
    warnings.extend(sink.take());
    let opened = opened.map_err(|error| format!("The preview package does not open: {error}"))?;
    let mut config = ViewportConfig::new(opened, wgpu::TextureFormat::Rgba8UnormSrgb)
        .map_err(|error| format!("The viewport settings do not load: {error}"))?;
    let (profile, loaded) = cs_profile::collect_warnings(|| {
        RuntimeProfile::load(&config.package.resolver, &config.profile_overrides)
    });
    warnings.extend(loaded.iter().map(|warning| format!("warning: {warning}")));
    let profile = profile.map_err(|error| format!("The preview package's profile does not load: {error}"))?;
    config.profile = Some(profile);
    // The viewport's own loads (a reload) report to a sink too; the pane that shows it gives its own.
    config.sink = Some(sink);
    Ok(config)
}
