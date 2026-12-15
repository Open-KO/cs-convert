//! CONV-066: the source's character data. The tables the Character tab needs convert whole, once per source, with
//! `convert`'s own code, as CONV-056's previews convert theirs: a run scoped to the player looks table (the bodies'
//! skeletons, clips and default parts) whose tables convert whole. The result is kept in the workspace under a key of
//! the source's last scan, so it is converted again only when the source changed; each chosen item's own files
//! convert on demand.
//!
//! With a server source chosen (CONV-055), the run takes it too, so the item tables hold the server's items as `build`
//! resolves them (MAP-320); those the client has no base row for are marked (Q-1859). The run takes the front-end
//! profile with its tables, so the nation and race names come from the client; a client without one gives a warning,
//! never an error (Q-1859).
//!
//! It runs on a worker of its own, never on the window's thread (CONV-050): the key's hashing, the conversion and the
//! reading of the model all happen there.

use std::{
    fmt::Write as _,
    fs, io,
    path::{Path, PathBuf},
    sync::{
        Arc,
        atomic::{AtomicBool, Ordering},
        mpsc,
    },
    thread::JoinHandle,
    time::{Duration, Instant},
};

use sha2::{Digest, Sha256};

use super::model::CharacterModel;
use crate::{
    plugin::Registry,
    sharing::{Gate, Sharing, limit_beside_preview},
    studio::{Source, SourceScan, Workspace, preview},
};

/// The client files the tables run converts with what they refer to: the player looks table, whose characters
/// (skeleton, clips and default parts) its looks rows need. Every other file converts on demand.
const ENTRIES: [&str; 1] = ["data/upc_defaultlooks.tbl"];

/// A kept folder's marker: the run finished; it holds the exit code.
const DONE: &str = "done";
/// A kept folder's source path, so that a newer key of the same source replaces it.
const SOURCE: &str = "source";
/// The client's item base table (51g §2.6), whose row keys tell the server's own items (MAP-320).
const ITEM_BASE: &str = "data/item_org_us.tbl";
/// The warning of character data without the front-end profile (Q-1859).
pub const NO_FRONT_END: &str = "the client has no front-end profile, so the nation and race names are the converter's \
                                placeholders";

/// The source's converted character data: the folder package, and the run's errors.
#[derive(Debug)]
pub struct CharacterTables {
    /// The folder package; `None` when the run wrote none.
    pub package: Option<PathBuf>,
    /// The run's exit code (CONV-004).
    pub code: u8,
    /// The run's errors, `<file>: <stage>: <reason>`.
    pub report: Vec<String>,
}

/// Converts the character data of the client folder `client`, with the server source `server` when one is given,
/// into `out` (the package and its report). A scoped run without `--only`: its tables convert whole, as `convert`
/// converts them, and of the files only the player looks table and what it refers to, and the front end's own.
pub fn convert_tables(
    registry: &Registry,
    client: &Path,
    server: Option<&Path>,
    out: &Path,
    sharing: Sharing,
) -> CharacterTables {
    let mut args: Vec<std::ffi::OsString> = vec![
        "cs-convert".into(),
        "convert".into(),
        "--client".into(),
        client.into(),
        "--out".into(),
        out.into(),
    ];
    if let Some(server) = server {
        args.extend(["--server".into(), server.into()]);
    }
    // The text tables come as context, for the names, and the effect table (51e §5.1), which resolves the items' effect
    // numbers (51e §4); their references are not followed, so the effect table's bundles convert when a dressing draws
    // them. The front end's own inputs come too (with the UI table for its window registry), so its profile is
    // written (Q-1859).
    let scope = crate::pipeline::Scope {
        entries: ENTRIES.iter().map(|entry| (*entry).to_owned()).collect(),
        hud: false,
        context: vec!["strings", crate::effects_table::KIND],
        files_only: false,
        front: true,
        glows: Default::default(),
    };
    let result = crate::cli::convert_scoped(registry, args, Some(scope), sharing);
    let mut report = preview::report_lines(&out.join("report.json"));
    let code = match result {
        Ok(code) => code,
        Err((code, error)) => {
            report.push(error.to_string());
            code
        }
    };
    let package = out.join(crate::writer::PACKAGE_NAME);
    CharacterTables {
        package: (code != 2 && package.is_dir()).then_some(package),
        code,
        report,
    }
}

/// The character data the tab works from (CONV-066).
#[derive(Debug)]
pub struct CharacterData {
    /// The client source it was converted from.
    pub source: Source,
    /// The server source converted with it, if one was chosen.
    pub server: Option<Source>,
    /// The key of the source's scan it was converted for (see [`data_key`]).
    pub key: String,
    /// The folder package in the workspace.
    pub package: PathBuf,
    pub model: CharacterModel,
    /// The run's exit code and errors. The run converts no front end, so a front-end error is expected there.
    pub code: u8,
    pub report: Vec<String>,
    /// What the tab says beside the data: [`NO_FRONT_END`] when the package has no front-end profile.
    pub warnings: Vec<String>,
    /// Whether the data was kept in the workspace from an earlier run.
    pub reused: bool,
    /// The data opened for dressing ([`super::DressBase`]), when the Character tab's data worker opened it with the
    /// data; a dresser opens it itself otherwise.
    pub dressing: Option<Arc<super::DressBase>>,
}

/// The workspace's folder of kept character data.
pub fn character_dir(workspace: &Workspace) -> PathBuf {
    workspace.dir().join("character")
}

/// The key of a source's character data: the converter's version, then for the client source and the server source
/// (when one is chosen) its path, version and language tail, and every file's path, size, time and hash as its last
/// scan recorded them. Any change to either source, or another server, gives a new key.
pub fn data_key(scan: &SourceScan, server: Option<&SourceScan>) -> String {
    let mut hasher = Sha256::new();
    let mut line = |text: &str| {
        hasher.update(text.as_bytes());
        hasher.update(b"\n");
    };
    line(concat!("cs-convert character data 3 ", env!("CARGO_PKG_VERSION")));
    for scan in std::iter::once(scan).chain(server) {
        line(&scan.source.path.to_string_lossy());
        line(scan.version.as_str());
        line(scan.tail.as_deref().unwrap_or("-"));
        for file in &scan.files {
            let mut text = String::new();
            let _ = write!(
                text,
                "{} {} {:?} {}",
                file.path,
                file.size,
                file.modified,
                file.sha256.as_deref().unwrap_or("-")
            );
            line(&text);
        }
    }
    let digest: [u8; 32] = hasher.finalize().into();
    digest.iter().map(|byte| format!("{byte:02x}")).collect()
}

/// Why the data is not there.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum DataError {
    Cancelled,
    Failed(String),
}

impl std::fmt::Display for DataError {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            Self::Cancelled => f.write_str("cancelled"),
            Self::Failed(why) => f.write_str(why),
        }
    }
}

/// The character data of `source` as `scan` recorded it, with the server source `server` as its scan recorded it when
/// one is chosen: the data kept in the workspace under its key, or converted now and kept. Older data of the same
/// client source is removed once the new data is kept.
pub fn load_or_convert(
    registry: &Registry,
    workspace: &Workspace,
    source: &Source,
    scan: &SourceScan,
    server: Option<&SourceScan>,
    sharing: Sharing,
) -> Result<CharacterData, DataError> {
    let failed = |why: String| DataError::Failed(why);
    let key = data_key(scan, server);
    let read = |package: &Path| -> Result<(CharacterModel, Vec<String>), DataError> {
        let mut model = CharacterModel::read(package).map_err(|error| failed(error.to_string()))?;
        if server.is_some()
            && let Some(rows) = scan.file(ITEM_BASE).and_then(|file| file.rows.as_deref())
        {
            model.mark_server_items(rows);
        }
        let front = package.join(cs_profile::engine::front::FRONT_FILE);
        let warnings = if front.is_file() {
            Vec::new()
        } else {
            vec![NO_FRONT_END.to_owned()]
        };
        Ok((model, warnings))
    };
    let root = character_dir(workspace);
    let dir = root.join(&key);
    let package = dir.join(crate::writer::PACKAGE_NAME);
    let done = fs::read_to_string(dir.join(DONE))
        .ok()
        .and_then(|code| code.trim().parse::<u8>().ok());
    if let Some(code) = done
        && package.is_dir()
    {
        let (model, warnings) = read(&package)?;
        return Ok(CharacterData {
            source: source.clone(),
            server: server.map(|server| server.source.clone()),
            key,
            package,
            model,
            code,
            report: preview::report_lines(&dir.join("report.json")),
            warnings,
            reused: true,
            dressing: None,
        });
    }
    // A folder a stopped run left is converted again.
    remove(&dir).map_err(|error| failed(format!("cannot clear {}: {error}", dir.display())))?;
    fs::create_dir_all(&dir).map_err(|error| failed(format!("cannot make {}: {error}", dir.display())))?;
    let cancel = sharing.cancel.clone();
    let tables = convert_tables(
        registry,
        &source.path,
        server.map(|server| server.source.path.as_path()),
        &dir,
        sharing,
    );
    if cancel.is_some_and(|cancel| cancel.load(Ordering::Relaxed)) {
        let _ = remove(&dir);
        return Err(DataError::Cancelled);
    }
    let Some(package) = tables.package else {
        let _ = remove(&dir);
        let first = tables.report.first().map_or("see its report", String::as_str);
        return Err(failed(format!("the character data did not convert: {first}")));
    };
    let (model, warnings) = read(&package)?;
    let kept = fs::write(dir.join(SOURCE), source.path.to_string_lossy().as_bytes())
        .and_then(|()| fs::write(dir.join(DONE), tables.code.to_string()));
    kept.map_err(|error| failed(format!("cannot keep the character data: {error}")))?;
    remove_older(&root, &key, &source.path);
    Ok(CharacterData {
        source: source.clone(),
        server: server.map(|server| server.source.clone()),
        key,
        package,
        model,
        code: tables.code,
        report: tables.report,
        warnings,
        reused: false,
        dressing: None,
    })
}

fn remove(dir: &Path) -> io::Result<()> {
    match fs::remove_dir_all(dir) {
        Err(error) if error.kind() != io::ErrorKind::NotFound => Err(error),
        _ => Ok(()),
    }
}

/// Removes the kept data of `source` under other keys.
fn remove_older(root: &Path, key: &str, source: &Path) {
    let Ok(entries) = fs::read_dir(root) else {
        return;
    };
    let source = source.to_string_lossy();
    for entry in entries.flatten() {
        let path = entry.path();
        if path.file_name().is_some_and(|name| name == key) {
            continue;
        }
        if fs::read_to_string(path.join(SOURCE)).is_ok_and(|kept| kept == source) {
            let _ = remove(&path);
        }
    }
}

/// What the Character tab asks the worker for: a client source's data as its last scan saw it, with the chosen
/// server source's as its last scan saw it.
#[derive(Clone, Debug)]
pub struct DataRequest {
    pub source: Source,
    pub scan: Arc<SourceScan>,
    pub server: Option<Arc<SourceScan>>,
}

/// The worker's answer to a request.
#[derive(Debug)]
pub struct DataFinished {
    pub id: u64,
    pub outcome: Result<Arc<CharacterData>, DataError>,
    /// How long the worker took.
    pub took: Duration,
}

struct Job {
    id: u64,
    request: DataRequest,
    cancel: Arc<AtomicBool>,
}

/// CONV-050: the Character tab's worker thread. The newest request wins: an older one still converting is cancelled
/// at its next batch, and one not yet started never starts. While it converts, the scan pool's gate is lowered as a
/// preview lowers it.
pub struct DataWorker {
    jobs: Option<mpsc::Sender<Job>>,
    results: mpsc::Receiver<DataFinished>,
    current: Option<(u64, Arc<AtomicBool>)>,
    next: u64,
    handle: Option<JoinHandle<()>>,
}

impl DataWorker {
    pub fn start(registry: Arc<Registry>, workspace: Workspace, scan_gate: Arc<Gate>, cores: usize) -> Self {
        let (jobs, inbox) = mpsc::channel::<Job>();
        let (outbox, results) = mpsc::channel();
        let handle = std::thread::Builder::new()
            .name("cs-convert character data".into())
            .spawn(move || {
                while let Ok(mut job) = inbox.recv() {
                    while let Ok(newer) = inbox.try_recv() {
                        let _ = outbox.send(DataFinished {
                            id: job.id,
                            outcome: Err(DataError::Cancelled),
                            took: Duration::ZERO,
                        });
                        job = newer;
                    }
                    let started = Instant::now();
                    let outcome = if job.cancel.load(Ordering::Relaxed) {
                        Err(DataError::Cancelled)
                    } else {
                        scan_gate.set_limit(limit_beside_preview(cores));
                        let sharing = Sharing {
                            gate: None,
                            cancel: Some(Arc::clone(&job.cancel)),
                        };
                        // A request that panics is answered as failed, and the worker goes on: the window never
                        // waits for an answer that cannot come.
                        let outcome = std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| {
                            let mut data = load_or_convert(
                                &registry,
                                &workspace,
                                &job.request.source,
                                &job.request.scan,
                                job.request.server.as_deref(),
                                sharing,
                            )?;
                            // CONV-066: the data is opened for dressing here, once, so that the first dressing need
                            // not; a failure is left for the dressing to say.
                            if !job.cancel.load(Ordering::Relaxed) {
                                data.dressing =
                                    super::DressBase::open(&data.package, &super::dress_dir(&data))
                                        .ok()
                                        .map(Arc::new);
                            }
                            Ok(data)
                        }))
                        .unwrap_or_else(|_| {
                            Err(DataError::Failed("the character data worker stopped".into()))
                        });
                        scan_gate.set_limit(cores);
                        outcome
                    };
                    let finished = DataFinished {
                        id: job.id,
                        outcome: outcome.map(Arc::new),
                        took: started.elapsed(),
                    };
                    if outbox.send(finished).is_err() {
                        break;
                    }
                }
            })
            .expect("the character data thread starts");
        Self {
            jobs: Some(jobs),
            results,
            current: None,
            next: 0,
            handle: Some(handle),
        }
    }

    /// Asks for a source's data; a request still running is cancelled. Returns the request's number.
    pub fn request(&mut self, request: DataRequest) -> u64 {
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

    /// Cancels the newest request.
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
    pub fn poll(&mut self) -> Option<DataFinished> {
        while let Ok(finished) = self.results.try_recv() {
            if let Some(answer) = self.take(finished) {
                return Some(answer);
            }
        }
        None
    }

    /// Waits for the newest request's answer (for callers without frames).
    pub fn wait(&mut self) -> Option<DataFinished> {
        while self.current.is_some() {
            let finished = self.results.recv().ok()?;
            if let Some(answer) = self.take(finished) {
                return Some(answer);
            }
        }
        None
    }

    fn take(&mut self, finished: DataFinished) -> Option<DataFinished> {
        let newest = self.current.as_ref().is_some_and(|(id, _)| *id == finished.id);
        newest.then(|| {
            self.current = None;
            finished
        })
    }
}

impl Drop for DataWorker {
    fn drop(&mut self) {
        self.cancel();
        self.jobs = None;
        if let Some(handle) = self.handle.take() {
            let _ = handle.join();
        }
    }
}
