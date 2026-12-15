//! CONV-068: the `.blend` beside an exported `.glb`, saved by a Blender program the operator has. The converter
//! never installs or downloads one: it is the one given (`--blender`), the studio's setting of the same name, or
//! `blender` on the search path ([`find_blender`]).
//!
//! Blender runs in the background with factory settings, no add-ons and no network ([`arguments`]), with this
//! converter's own script (`blend.py`): it imports the `.glb` with Blender's own glTF importer, applies the notes it
//! can (a material's `extras` note `"cs_blend"`, never its name, with its `"cs_blend_factors"`: `"add"` becomes an
//! emission shader with additive blending, weighted by alpha for a `src_alpha` source, `"alpha"` is alpha-blended or,
//! for a multiplying pair of factors, a tinted Transparent BSDF, and `"none"`, no note or an unknown value, logged,
//! leaves it as imported; a flipbook noted `"cs_texture_frames"` or `"cs_texture_sequence"` becomes an image
//! sequence, its frames written as numbered PNGs in `<name>_frames/` beside the `.blend` (Q-1865); the `fx:` nodes
//! stay empties) and saves the `.blend` beside the `.glb`. It runs off the window's thread; it is stopped
//! after [`TIMEOUT`] or when cancelled, and a failure keeps the `.glb` and gives Blender's last lines.

use std::{
    ffi::{OsStr, OsString},
    fs,
    path::{Path, PathBuf},
    process::{Command, Stdio},
    sync::atomic::{AtomicBool, Ordering},
    time::{Duration, Instant},
};

/// How long Blender may run (CONV-068).
pub const TIMEOUT: Duration = Duration::from_secs(120);
/// The script Blender runs: `blend.py <glb> <blend>` after `--`.
pub const SCRIPT: &str = include_str!("blend.py");
/// How many of Blender's last lines a failure shows.
const LAST_LINES: usize = 12;

/// Why the `.blend` was not saved; the `.glb` is kept.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct BlendFailure {
    pub why: String,
    /// Blender's last lines of output.
    pub last_lines: Vec<String>,
}

impl std::fmt::Display for BlendFailure {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str(&self.why)?;
        if !self.last_lines.is_empty() {
            write!(f, "; Blender's last lines: {}", self.last_lines.join(" | "))?;
        }
        Ok(())
    }
}

/// The Blender program to run: the one given, else the setting, else `blender` (or `blender.exe`) in a folder of the
/// search path `path_var`. `None` when none is found; nothing is installed.
pub fn find_blender(
    given: Option<&Path>,
    setting: Option<&Path>,
    path_var: Option<&OsStr>,
) -> Option<PathBuf> {
    if let Some(given) = given.or(setting) {
        return Some(given.to_owned());
    }
    let names: &[&str] = if cfg!(windows) {
        &["blender.exe"]
    } else {
        &["blender"]
    };
    std::env::split_paths(path_var?)
        .flat_map(|folder| names.iter().map(move |name| folder.join(name)))
        .find(|candidate| candidate.is_file())
}

/// The `.blend` saved beside a `.glb`.
pub fn blend_path(glb: &Path) -> PathBuf {
    glb.with_extension("blend")
}

/// Blender's command line: in the background, with factory settings (no add-ons of the user's), offline, failing
/// when the script fails, running `script` with the `.glb` and `.blend` after `--`.
pub fn arguments(script: &Path, glb: &Path, blend: &Path) -> Vec<OsString> {
    let mut arguments: Vec<OsString> = [
        "-b",
        "--factory-startup",
        "--offline-mode",
        "--python-exit-code",
        "1",
        "--python",
    ]
    .map(OsString::from)
    .into();
    arguments.push(script.into());
    arguments.push("--".into());
    arguments.push(glb.into());
    arguments.push(blend.into());
    arguments
}

/// Runs `blender` on `glb`, saving the `.blend` beside it; stops it after `timeout` or when `cancel` is set. The
/// script and Blender's output go to a temporary folder, which also stands in for the user's scripts, extensions and
/// settings folders, so none of the user's add-ons load.
pub fn run_blender(
    blender: &Path,
    glb: &Path,
    timeout: Duration,
    cancel: &AtomicBool,
) -> Result<PathBuf, BlendFailure> {
    let failed = |why: String| BlendFailure {
        why,
        last_lines: Vec::new(),
    };
    let temp = tempfile::Builder::new()
        .prefix("cs-convert-blend-")
        .tempdir()
        .map_err(|error| failed(format!("cannot make a temporary folder: {error}")))?;
    let script = temp.path().join("blend.py");
    let log = temp.path().join("blender.log");
    let empty = temp.path().join("user");
    fs::write(&script, SCRIPT).map_err(|error| failed(format!("cannot write the script: {error}")))?;
    fs::create_dir_all(&empty)
        .map_err(|error| failed(format!("cannot make {}: {error}", empty.display())))?;
    let output = fs::File::create(&log).map_err(|error| failed(format!("cannot make the log: {error}")))?;
    let errors = output
        .try_clone()
        .map_err(|error| failed(format!("cannot share the log: {error}")))?;
    let blend = blend_path(glb);
    let _ = fs::remove_file(&blend);
    let mut child = Command::new(blender)
        .args(arguments(&script, glb, &blend))
        .env("BLENDER_USER_SCRIPTS", &empty)
        .env("BLENDER_USER_EXTENSIONS", &empty)
        .env("BLENDER_USER_CONFIG", &empty)
        .stdin(Stdio::null())
        .stdout(output)
        .stderr(errors)
        .spawn()
        .map_err(|error| failed(format!("{} did not start: {error}", blender.display())))?;
    let started = Instant::now();
    let status = loop {
        match child.try_wait() {
            Ok(Some(status)) => break Ok(status),
            Ok(None) => {}
            Err(error) => break Err(format!("cannot wait for Blender: {error}")),
        }
        let stop = if cancel.load(Ordering::Relaxed) {
            Some("the .blend was cancelled".to_owned())
        } else if started.elapsed() >= timeout {
            Some(format!("Blender was stopped after {} s", timeout.as_secs_f32()))
        } else {
            None
        };
        if let Some(why) = stop {
            // The child alone, by its own handle.
            let _ = child.kill();
            let _ = child.wait();
            break Err(why);
        }
        std::thread::sleep(Duration::from_millis(20));
    };
    let last_lines = || {
        let text = fs::read(&log).unwrap_or_default();
        let text = String::from_utf8_lossy(&text);
        let lines: Vec<String> = text.lines().map(str::to_owned).collect();
        lines[lines.len().saturating_sub(LAST_LINES)..].to_vec()
    };
    let failure = match status {
        Ok(status) if status.success() && blend.is_file() => return Ok(blend),
        Ok(status) if status.success() => "Blender ended without saving the .blend".to_owned(),
        Ok(status) => format!("Blender failed ({status})"),
        Err(why) => why,
    };
    let _ = fs::remove_file(&blend);
    Err(BlendFailure {
        why: failure,
        last_lines: last_lines(),
    })
}
