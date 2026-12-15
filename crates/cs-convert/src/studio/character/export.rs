//! CONV-068: a dressed look exported as ENG-166's glTF binary, and the `.blend` beside it.
//!
//! The Character tab and `cs-convert character` export the same way: the look is dressed with the shared dresser
//! ([`super::Dresser`]) from the same package, the request is built from the dressing and the clips ([`request`],
//! [`export_clips`]), and the engine writes the bytes ([`cs_viewer::spawn_export`]), so both write the same file.
//! The `.glb` is written where the operator chooses and never inside the client folder it was converted from; it is
//! written whole or not at all. With a Blender program ([`super::blend`]), the `.blend` is saved beside it.

use std::{
    fs, io,
    path::{Path, PathBuf},
    sync::{
        Arc,
        atomic::{AtomicBool, Ordering},
    },
    thread::JoinHandle,
    time::Duration,
};

use cs_viewer::{Dressing, ExportError, ExportPackage, ExportRequest, ViewportError, spawn_export};

use super::blend::{self, BlendFailure};

/// Why an export did not write its file.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum ExportFailure {
    /// The look is invalid or the source cannot dress it: a clip slot the body lacks, a looks row or character the
    /// package lacks, a file name that is not a `.glb` or lies in the source folder. `cs-convert character` exits 2.
    Invalid(String),
    /// The export failed. `cs-convert character` exits 1.
    Failed(String),
    /// The operator cancelled it.
    Cancelled,
}

impl ExportFailure {
    /// `cs-convert character`'s exit code (CONV-068, Q-1859).
    pub fn code(&self) -> u8 {
        match self {
            Self::Invalid(_) => 2,
            Self::Failed(_) | Self::Cancelled => 1,
        }
    }
}

impl std::fmt::Display for ExportFailure {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            Self::Invalid(why) | Self::Failed(why) => f.write_str(why),
            Self::Cancelled => f.write_str("the export was cancelled"),
        }
    }
}

impl From<ExportError> for ExportFailure {
    fn from(error: ExportError) -> Self {
        match error {
            ExportError::UnknownClip(_) | ExportError::Dress(ViewportError::Missing(_)) => {
                Self::Invalid(error.to_string())
            }
            ExportError::Cancelled => Self::Cancelled,
            other => Self::Failed(other.to_string()),
        }
    }
}

/// The clip slots an export writes (CONV-068): every slot the body has with "all clips", else the ticked slots, else
/// the clip shown (none: the rest pose only).
pub fn export_clips(all: bool, ticked: &[String], shown: Option<&str>, slots: &[String]) -> Vec<String> {
    if all {
        slots.to_vec()
    } else if ticked.is_empty() {
        shown.map(str::to_owned).into_iter().collect()
    } else {
        ticked.to_vec()
    }
}

/// ENG-166's request for a dressing and its clips. The dressing's own clip is cleared: the clips list the
/// animations, so a request does not depend on the clip the viewport shows.
pub fn request(dressing: &Dressing, clips: Vec<String>) -> ExportRequest {
    let mut dressing = dressing.clone();
    dressing.clip = None;
    ExportRequest { dressing, clips }
}

/// Checks the file an export writes: a `.glb` that does not lie in the client folder `source` (CONV-068: an export
/// is written only where the operator chooses, never into the source). Reads the file system (the nearest folder
/// that exists, made canonical): off the window's thread.
pub fn check_out(out: &Path, source: &Path) -> Result<PathBuf, ExportFailure> {
    if !out
        .extension()
        .is_some_and(|extension| extension.eq_ignore_ascii_case("glb"))
    {
        return Err(ExportFailure::Invalid(format!(
            "{}: give a file ending in .glb",
            out.display()
        )));
    }
    let out = std::path::absolute(out)
        .map_err(|error| ExportFailure::Failed(format!("{}: {error}", out.display())))?;
    let source = fs::canonicalize(source).unwrap_or_else(|_| source.to_owned());
    // The nearest folder that exists, canonical, with the rest of the path after it.
    let mut existing = out.as_path();
    let mut rest = Vec::new();
    while let Some(parent) = existing.parent() {
        rest.push(existing.file_name().map(ToOwned::to_owned).unwrap_or_default());
        existing = parent;
        if existing.is_dir() {
            break;
        }
    }
    let mut resolved = fs::canonicalize(existing).unwrap_or_else(|_| existing.to_owned());
    resolved.extend(rest.iter().rev());
    if resolved.starts_with(&source) {
        return Err(ExportFailure::Invalid(format!(
            "{}: an export is never written inside the client folder {}",
            out.display(),
            source.display()
        )));
    }
    Ok(resolved)
}

/// Exports `request` from `package` on ENG-166's job thread and writes the bytes to `out`, whole (a part file renamed
/// into place) or not at all. Cancelling stops the job at its next piece. Returns the number of bytes written.
pub fn write_glb(
    package: ExportPackage,
    request: ExportRequest,
    out: &Path,
    cancel: &AtomicBool,
) -> Result<usize, ExportFailure> {
    let mut job = spawn_export(package, request)?;
    let bytes = loop {
        if cancel.load(Ordering::Relaxed) {
            job.cancel();
        }
        if let Some(result) = job.poll() {
            break result?;
        }
        std::thread::sleep(Duration::from_millis(5));
    };
    if cancel.load(Ordering::Relaxed) {
        return Err(ExportFailure::Cancelled);
    }
    let written = || -> io::Result<()> {
        if let Some(parent) = out.parent() {
            fs::create_dir_all(parent)?;
        }
        let mut part = out.as_os_str().to_owned();
        part.push(".part");
        let part = PathBuf::from(part);
        fs::write(&part, &bytes)?;
        fs::rename(&part, out).inspect_err(|_| {
            let _ = fs::remove_file(&part);
        })
    };
    written().map_err(|error| ExportFailure::Failed(format!("cannot write {}: {error}", out.display())))?;
    Ok(bytes.len())
}

/// What an export wrote.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Exported {
    pub glb: PathBuf,
    pub bytes: usize,
    /// The `.blend`, when a Blender program was asked for: its path, or why it was not saved (the `.glb` is kept).
    pub blend: Option<Result<PathBuf, BlendFailure>>,
}

/// Where and how to export.
#[derive(Clone, Debug)]
pub struct ExportJobSpec {
    pub package: ExportPackage,
    pub request: ExportRequest,
    /// The `.glb` to write.
    pub out: PathBuf,
    /// The client folder the package was converted from: never written into.
    pub source: PathBuf,
    /// The Blender program for the `.blend`, if one is to be saved; `None` writes the `.glb` only, unless
    /// `search_path` is set.
    pub blender: Option<PathBuf>,
    /// Without `blender`, look for `blender` on the search path (on the export's thread) and save the `.blend` with it
    /// when it is there.
    pub search_path: bool,
    /// How long Blender may run (CONV-068: 120 s).
    pub blender_timeout: Duration,
}

/// Runs an export: checks the file, writes the `.glb` and, with a Blender program, the `.blend` beside it.
pub fn run(spec: ExportJobSpec, cancel: &AtomicBool) -> Result<Exported, ExportFailure> {
    let out = check_out(&spec.out, &spec.source)?;
    let bytes = write_glb(spec.package, spec.request, &out, cancel)?;
    let blender = spec.blender.or_else(|| {
        let path_var = std::env::var_os("PATH");
        spec.search_path
            .then(|| blend::find_blender(None, None, path_var.as_deref()))
            .flatten()
    });
    let blend = blender.map(|blender| blend::run_blender(&blender, &out, spec.blender_timeout, cancel));
    Ok(Exported {
        glb: out,
        bytes,
        blend,
    })
}

/// CONV-050: an export running on a thread of its own, polled by the window each frame and cancelled at its
/// operator's word.
pub struct ExportTask {
    cancel: Arc<AtomicBool>,
    handle: Option<JoinHandle<Result<Exported, ExportFailure>>>,
}

impl ExportTask {
    pub fn start(spec: ExportJobSpec) -> Self {
        let cancel = Arc::new(AtomicBool::new(false));
        let flag = Arc::clone(&cancel);
        let handle = std::thread::Builder::new()
            .name("cs-convert character export".into())
            .spawn(move || run(spec, &flag))
            .ok();
        Self { cancel, handle }
    }

    /// Asks the export to stop: the engine's job at its next piece, Blender at once.
    pub fn cancel(&self) {
        self.cancel.store(true, Ordering::Relaxed);
    }

    /// The export's result once it has ended, else `None`.
    pub fn poll(&mut self) -> Option<Result<Exported, ExportFailure>> {
        let finished = self.handle.as_ref().is_none_or(JoinHandle::is_finished);
        if !finished {
            return None;
        }
        Some(match self.handle.take().map(JoinHandle::join) {
            Some(Ok(result)) => result,
            Some(Err(_)) => Err(ExportFailure::Failed("the export stopped unexpectedly".into())),
            None => Err(ExportFailure::Failed("the export thread did not start".into())),
        })
    }

    /// Waits for the export (for callers without frames).
    pub fn wait(mut self) -> Result<Exported, ExportFailure> {
        loop {
            if let Some(result) = self.poll() {
                return result;
            }
            std::thread::sleep(Duration::from_millis(5));
        }
    }
}

impl Drop for ExportTask {
    fn drop(&mut self) {
        self.cancel();
        if let Some(handle) = self.handle.take() {
            let _ = handle.join();
        }
    }
}
