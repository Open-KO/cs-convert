//! CONV-052: scanning a source, read-only, with a hash cache, progress, cancellation and a thread of its own.

use std::{
    collections::BTreeMap,
    fmt, fs,
    io::{self, Read},
    path::{Path, PathBuf},
    sync::{
        Arc,
        atomic::{AtomicBool, Ordering},
    },
    thread::JoinHandle,
    time::UNIX_EPOCH,
};

use rayon::prelude::*;
use serde::{Deserialize, Serialize};
use sha2::{Digest, Sha256};

use super::{
    Index, check, detect,
    record::{FileRecord, Status},
    source::{Source, SourceKind, Version},
};
use crate::{
    index::{ClientIndex, FileClass, Location},
    plugin::Registry,
    sharing::{Gate, Sharing},
};

/// The largest file a scan reads into memory for its reader; a larger one is hashed only.
const MAX_CHECKED_BYTES: u64 = 1 << 30;

/// What one scan found in one source.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct SourceScan {
    pub source: Source,
    /// The settled version (CONV-052).
    pub version: Version,
    /// Why the version is what it is: the fingerprint matched, or the first thing that did not.
    pub version_detail: String,
    /// CONV-060 (Q-1852): a client's own build from its `Server.ini`, shown beside the version as its claim.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub client_says: Option<String>,
    /// Every file, by path.
    pub files: Vec<FileRecord>,
    /// The files this scan opened and read; the others came from the hash cache.
    #[serde(skip)]
    pub files_read: Vec<String>,
    /// Whether this scan ran the export reader over a server source (it does when a file of it changed).
    #[serde(skip)]
    pub export_checked: bool,
    /// For a client source, what the converter's reference walk (CONV-012) found: how many files nothing refers
    /// to, or why the walk could not run.
    #[serde(default)]
    pub reference_walk: String,
    /// For a client source, the language tail its tailed tables are read with (CONV-060, Q-1853); empty for no tail.
    #[serde(default)]
    pub tail: Option<String>,
    /// CONV-054 (Q-2163): for a server source the export reader opened, the `ZONE_INFO` zones whose map it lacks,
    /// ascending; `None` when it was not opened or its `ZONE_INFO` has no zone.
    #[serde(default)]
    pub zones_without_map: Option<Vec<i64>>,
}

impl SourceScan {
    /// CONV-060 (Q-1852): the version as the studio shows it, with a client's own build beside it.
    pub fn version_line(&self) -> String {
        crate::version::version_line(self.version, self.client_says.as_deref())
    }

    pub fn size(&self) -> u64 {
        self.files.iter().map(|file| file.size).sum()
    }

    pub fn file(&self, path: &str) -> Option<&FileRecord> {
        self.files
            .binary_search_by(|file| file.path.as_str().cmp(path))
            .ok()
            .map(|index| &self.files[index])
    }

    /// CONV-060 (Q-1853, Q-2155): a stock table name, `data/<name>_us.tbl`, as the client reads it: under the client's
    /// own language tail when that is another (1.268's `_en`), else the name itself.
    pub fn client_file(&self, path: &str) -> Option<&FileRecord> {
        let tailed = self
            .tail
            .as_deref()
            .filter(|tail| *tail != crate::index::STOCK_TAIL)
            .and_then(|tail| {
                let stem = path.strip_prefix("data/")?.strip_suffix("_us.tbl")?;
                self.file(&format!("data/{stem}{tail}.tbl"))
            });
        tailed.or_else(|| self.file(path))
    }

    /// CONV-065: the formats detection found, each with its file count: packs by index form, textures by version,
    /// layouts by node version and tables by container.
    pub fn formats_found(&self) -> BTreeMap<String, usize> {
        let mut found = BTreeMap::new();
        for label in self.files.iter().filter_map(|file| file.variant.as_ref()) {
            *found.entry(label.clone()).or_default() += 1;
        }
        found
    }
}

/// Progress of a running scan.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Progress {
    pub source: String,
    /// Files handled in this source so far.
    pub done: usize,
    pub total: usize,
    /// The file being handled.
    pub path: String,
}

/// Cancels a running scan; clones share the flag.
#[derive(Clone, Debug, Default)]
pub struct Cancel(Arc<AtomicBool>);

impl Cancel {
    pub fn cancel(&self) {
        self.0.store(true, Ordering::Relaxed);
    }

    pub fn is_cancelled(&self) -> bool {
        self.0.load(Ordering::Relaxed)
    }
}

#[derive(Debug)]
pub enum ScanError {
    Cancelled,
    /// A source could not be walked.
    Source {
        id: String,
        reason: String,
    },
}

impl fmt::Display for ScanError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::Cancelled => f.write_str("the scan was cancelled"),
            Self::Source { id, reason } => write!(f, "source {id}: {reason}"),
        }
    }
}

impl std::error::Error for ScanError {}

/// The workspace's record of every file last scanned, by source path, so that a rescan reads only what changed.
#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
pub struct HashCache {
    format: u32,
    sources: BTreeMap<PathBuf, SourceScan>,
}

const CACHE_FORMAT: u32 = 3;

impl HashCache {
    /// Reads the cache file; a missing, unreadable or older cache is an empty one.
    pub fn load(path: &Path) -> Self {
        fs::read(path)
            .ok()
            .and_then(|bytes| serde_json::from_slice::<Self>(&bytes).ok())
            .filter(|cache| cache.format == CACHE_FORMAT)
            .unwrap_or_default()
    }

    pub fn save(&self, path: &Path) -> io::Result<()> {
        let cache = Self {
            format: CACHE_FORMAT,
            sources: self.sources.clone(),
        };
        let bytes = serde_json::to_vec(&cache).map_err(io::Error::other)?;
        let temporary = path.with_extension("tmp");
        fs::write(&temporary, bytes)?;
        fs::rename(temporary, path)
    }

    fn get(&self, path: &Path) -> Option<&SourceScan> {
        self.sources.get(path)
    }

    fn insert(&mut self, scan: &SourceScan) {
        self.sources.insert(scan.source.path.clone(), scan.clone());
    }

    /// A cached record still describes a file only when its size and modification time are unchanged.
    pub(crate) fn still_valid(record: &FileRecord, size: u64, modified: Option<(u64, u32)>) -> bool {
        record.size == size && record.modified == modified && modified.is_some()
    }
}

/// Scans `sources` in turn, reusing `cache` and updating it.
pub fn scan(
    sources: &[Source],
    cache: &mut HashCache,
    registry: &Registry,
    progress: &mut dyn FnMut(Progress),
    cancel: &Cancel,
) -> Result<Vec<SourceScan>, ScanError> {
    scan_shared(sources, cache, registry, progress, cancel, None)
}

/// As [`scan`], each step of the scan's pool passing `gate` (CONV-050).
fn scan_shared(
    sources: &[Source],
    cache: &mut HashCache,
    registry: &Registry,
    progress: &mut dyn FnMut(Progress),
    cancel: &Cancel,
    gate: Option<&Arc<Gate>>,
) -> Result<Vec<SourceScan>, ScanError> {
    // CONV-050 (Q-1831): the scan's pool. Its steps (reading and hashing a file) pass the scan's gate.
    let pool = rayon::ThreadPoolBuilder::new()
        .thread_name(|n| format!("cs-convert scan {n}"))
        .build()
        .map_err(|error| ScanError::Source {
            id: String::new(),
            reason: format!("the scan's threads did not start: {error}"),
        })?;
    let mut scans = Vec::new();
    for source in sources {
        let scan = scan_source(
            source,
            cache.get(&source.path),
            registry,
            progress,
            cancel,
            gate,
            &pool,
        )?;
        cache.insert(&scan);
        scans.push(scan);
    }
    Ok(scans)
}

/// What a scan on its own thread gives back.
pub struct ScanOutcome {
    /// The scans, or why there are none.
    pub scans: Result<Vec<SourceScan>, ScanError>,
    /// The hash cache, updated with every source scanned to the end; `None` if the scan's thread stopped
    /// unexpectedly (the cache file is then read again).
    pub cache: Option<HashCache>,
    /// Whether the updated cache was saved to the workspace (only after a finished scan).
    pub saved: io::Result<()>,
    /// The catalogue of the scans (CONV-053), built on the scan's thread.
    pub index: Option<Index>,
}

/// A scan running on its own thread (CONV-050, CONV-052). The thread reads the workspace's hash cache when it is not
/// given one, scans, saves the cache and builds the catalogue, so the caller's thread does none of it. The pool of
/// the scan's reference walk, and the scan's own steps, pass `gate`.
pub struct ScanJob {
    cancel: Cancel,
    handle: JoinHandle<ScanOutcome>,
}

impl ScanJob {
    /// Starts scanning `sources` off the caller's thread. `progress` is called from the scan's thread.
    pub fn start(
        sources: Vec<Source>,
        cache: Option<HashCache>,
        cache_path: PathBuf,
        registry: Arc<Registry>,
        gate: Arc<Gate>,
        mut progress: impl FnMut(Progress) + Send + 'static,
    ) -> Self {
        let cancel = Cancel::default();
        let flag = cancel.clone();
        let handle = std::thread::Builder::new()
            .name("cs-convert scan".into())
            .spawn(move || {
                let mut cache = cache.unwrap_or_else(|| HashCache::load(&cache_path));
                let scans = scan_shared(&sources, &mut cache, &registry, &mut progress, &flag, Some(&gate));
                let (saved, index) = match &scans {
                    Ok(scans) => (cache.save(&cache_path), Some(Index::build(scans))),
                    Err(_) => (Ok(()), None),
                };
                ScanOutcome {
                    scans,
                    cache: Some(cache),
                    saved,
                    index,
                }
            })
            .expect("the scan thread starts");
        Self { cancel, handle }
    }

    pub fn cancel(&self) {
        self.cancel.cancel();
    }

    pub fn is_finished(&self) -> bool {
        self.handle.is_finished()
    }

    /// Waits for the scan.
    pub fn join(self) -> ScanOutcome {
        self.handle.join().unwrap_or_else(|_| ScanOutcome {
            scans: Err(ScanError::Source {
                id: String::new(),
                reason: "the scan stopped unexpectedly".into(),
            }),
            cache: None,
            saved: Ok(()),
            index: None,
        })
    }
}

fn scan_source(
    source: &Source,
    cached: Option<&SourceScan>,
    registry: &Registry,
    progress: &mut dyn FnMut(Progress),
    cancel: &Cancel,
    gate: Option<&Arc<Gate>>,
    pool: &rayon::ThreadPool,
) -> Result<SourceScan, ScanError> {
    let failed = |reason: String| ScanError::Source {
        id: source.id.clone(),
        reason,
    };
    let (index, walked) = match source.kind {
        SourceKind::Client => {
            let (index, walked) = walk_client(&source.path).map_err(|error| failed(error.to_string()))?;
            (Some(index), walked)
        }
        SourceKind::Server => (
            None,
            walk_server(&source.path).map_err(|error| failed(error.to_string()))?,
        ),
    };
    // CONV-015: a version 7 texture is checked as the version 3 texture it hides when the client's programs yield
    // its key.
    let texture_key = index.as_ref().and_then(ClientIndex::texture_key);
    let total = walked.len();
    let mut files = Vec::with_capacity(total);
    let mut files_read = Vec::new();
    let mut changed = cached.is_none_or(|cached| cached.files.len() != total);
    // The files are read and hashed on the scan's pool, a batch at a time; each batch's records are taken in walk
    // order, so the scan is the same whatever order its steps finish in.
    for (batch, files_of_batch) in walked.chunks(SCAN_BATCH).enumerate() {
        if cancel.is_cancelled() {
            return Err(ScanError::Cancelled);
        }
        progress(Progress {
            source: source.id.clone(),
            done: batch * SCAN_BATCH,
            total,
            path: files_of_batch[0].key.clone(),
        });
        let steps: Vec<Result<Step, ScanError>> = pool.install(|| {
            files_of_batch
                .par_iter()
                .map(|file| {
                    if cancel.is_cancelled() {
                        return Err(ScanError::Cancelled);
                    }
                    // CONV-050: each step is one of the scan pool's threads at work.
                    let _permit = gate.map(|gate| gate.enter());
                    scan_file(source, file, cached, registry, texture_key.as_ref()).map_err(&failed)
                })
                .collect()
        });
        for step in steps {
            let step = step?;
            changed |= !step.cached;
            files_read.extend(step.read);
            files.push(step.record);
        }
    }
    files.sort_by(|a, b| a.path.cmp(&b.path));
    let mut scan = SourceScan {
        source: source.clone(),
        version: Version::Unknown,
        version_detail: String::new(),
        client_says: None,
        files,
        files_read,
        export_checked: false,
        reference_walk: String::new(),
        tail: index.as_ref().map(|index| index.tail().to_owned()),
        zones_without_map: None,
    };
    if let Some(index) = &index {
        record_packs(&mut scan, index);
    }
    match source.kind {
        SourceKind::Client => {
            detect::client(&mut scan);
            scan.client_says = index.as_ref().and_then(crate::version::client_says);
            match (cached.filter(|_| !changed), index) {
                // Nothing in the source changed: the walk's verdicts, kept in the records, still hold.
                (Some(cached), _) => scan.reference_walk.clone_from(&cached.reference_walk),
                (None, Some(mut index)) => {
                    if cancel.is_cancelled() {
                        return Err(ScanError::Cancelled);
                    }
                    // CONV-061: the walk reads the tables in the settled version's layouts, as `convert` does.
                    if let Some(version) = crate::version::ClientVersion::from_studio(scan.version) {
                        index.set_version(version);
                    }
                    reference_walk(&mut scan, &index, registry, cancel, gate);
                    if cancel.is_cancelled() {
                        return Err(ScanError::Cancelled);
                    }
                }
                (None, None) => {}
            }
        }
        SourceKind::Server => match cached.filter(|_| !changed) {
            // Nothing in the source changed: the export reader's verdict and table rows still hold.
            Some(cached) => {
                scan.version = cached.version;
                scan.version_detail.clone_from(&cached.version_detail);
                scan.zones_without_map.clone_from(&cached.zones_without_map);
            }
            None => {
                scan.export_checked = true;
                detect::server(&mut scan);
            }
        },
    }
    Ok(scan)
}

/// CONV-016: each pack's index records its form, or why the pack failed (its entries are then missing), and the
/// duplicate entries and those a loose file wins over; its `.src` is the pack's data.
fn record_packs(scan: &mut SourceScan, index: &ClientIndex) {
    for pack in index.packs() {
        let src = pack.index.strip_suffix(".hdr").map(|stem| format!("{stem}.src"));
        if let Some(record) = src.and_then(|src| scan.files.iter_mut().find(|file| file.path == src)) {
            record.format = "pack".into();
            record.kind = super::record::EntryKind::Other;
            record.status = Status::Understood;
        }
        let Some(record) = scan.files.iter_mut().find(|file| file.path == pack.index) else {
            continue;
        };
        record.format = "pack".into();
        record.kind = super::record::EntryKind::Other;
        record.variant = pack.form.as_deref().map(crate::formats::pack_label);
        record.status = match (&pack.failed, pack.duplicates.len(), pack.loose_wins.len()) {
            (Some(why), _, _) => Status::Damaged {
                why: format!("the pack fails as a whole (CONV-016): {why}"),
            },
            (None, 0, 0) => Status::Understood,
            (None, duplicates, loose) => Status::Unused {
                why: format!(
                    "{} entries indexed; {duplicates} duplicate names and {loose} names of loose files left out, the \
                     loose file winning (CONV-016)",
                    pack.entries
                ),
            },
        };
    }
}

/// How many files a scan hands its pool at a time, between progress reports and cancel checks.
pub(crate) const SCAN_BATCH: usize = 64;

/// One file's step of a scan.
struct Step {
    record: FileRecord,
    /// Whether the cached record still holds.
    cached: bool,
    /// The file's key when the step opened and read it (programs, logs and settings are never opened).
    read: Option<String>,
}

/// Records one file: its cached record when its size and modification time are unchanged, else read, hashed and
/// checked.
fn scan_file(
    source: &Source,
    file: &Walked,
    cached: Option<&SourceScan>,
    registry: &Registry,
    texture_key: Option<&ko_formats::later::TextureKey>,
) -> Result<Step, String> {
    // A pack's entry has its own size and the `.src`'s modification time (CONV-016).
    let metadata =
        fs::symlink_metadata(file.disk_path()).map_err(|error| format!("{}: {error}", file.key))?;
    let size = match &file.location {
        Location::Loose(_) => metadata.len(),
        Location::Packed { size, .. } => *size,
    };
    let modified = metadata
        .modified()
        .ok()
        .and_then(|time| time.duration_since(UNIX_EPOCH).ok())
        .map(|time| (time.as_secs(), time.subsec_nanos()));
    if let Some(record) = cached
        .and_then(|cached| cached.file(&file.key))
        .filter(|record| HashCache::still_valid(record, size, modified))
    {
        return Ok(Step {
            record: record.clone(),
            cached: true,
            read: None,
        });
    }
    let mut read = Vec::new();
    let record = match source.kind {
        SourceKind::Client => client_record(file, size, modified, registry, texture_key, &mut read),
        SourceKind::Server => server_record(file, size, modified, &mut read),
    };
    Ok(Step {
        record,
        cached: false,
        read: read.pop(),
    })
}

/// A file of a source, before it is read.
struct Walked {
    key: String,
    location: Location,
    class: FileClass,
    /// The stock name of a client's tailed table under the client's language tail (CONV-060, Q-1853).
    stock: Option<String>,
}

impl Walked {
    /// The file on disk: the file itself, or for a pack's entry the pack's `.src`.
    fn disk_path(&self) -> &Path {
        match &self.location {
            Location::Loose(path) | Location::Packed { src: path, .. } => path,
        }
    }
}

/// A client folder, walked by the converter's own index (CONV-010): every regular file with its class.
fn walk_client(root: &Path) -> io::Result<(ClientIndex, Vec<Walked>)> {
    let index = ClientIndex::build(root)?;
    let walked = index
        .files()
        .map(|file| Walked {
            key: file.key().to_owned(),
            location: file.location().clone(),
            class: file.class(),
            stock: index.stock_name(file.key()),
        })
        .collect();
    Ok((index, walked))
}

/// CONV-052: the converter's own reference walk (CONV-012) over a client source, as a default `convert` without a
/// server export walks it. An understood file it does not reach is understood but unused (not referenced); other
/// statuses keep their own reason. It runs again whenever a file of the source changed, as references span files.
fn reference_walk(
    scan: &mut SourceScan,
    index: &ClientIndex,
    registry: &Registry,
    cancel: &Cancel,
    gate: Option<&Arc<Gate>>,
) {
    for record in &mut scan.files {
        if record.status.is_not_referenced() {
            record.status = Status::Understood;
        }
    }
    let sharing = Sharing {
        gate: gate.cloned(),
        cancel: Some(Arc::clone(&cancel.0)),
    };
    match crate::pipeline::unreferenced(index, registry, None, sharing) {
        Ok(unreferenced) => {
            let mut count = 0;
            for record in &mut scan.files {
                if record.status == Status::Understood && unreferenced.contains(&record.path) {
                    record.status = Status::not_referenced();
                    count += 1;
                }
            }
            let files = if count == 1 { "file is" } else { "files are" };
            scan.reference_walk = format!("{count} understood {files} not referenced");
        }
        Err(error) => scan.reference_walk = format!("the reference walk failed: {error}"),
    }
}

/// A server source: a folder walked whole, or one backup file.
fn walk_server(root: &Path) -> io::Result<Vec<Walked>> {
    let metadata = fs::metadata(root)?;
    if metadata.is_file() {
        let name = root
            .file_name()
            .and_then(|name| name.to_str())
            .ok_or_else(|| io::Error::other("the file name is not valid text"))?;
        return Ok(vec![Walked {
            key: name.to_lowercase(),
            location: Location::Loose(root.to_owned()),
            class: FileClass::Data,
            stock: None,
        }]);
    }
    let mut files = Vec::new();
    let mut directories = vec![(root.to_owned(), String::new())];
    while let Some((directory, prefix)) = directories.pop() {
        for entry in fs::read_dir(&directory)? {
            let entry = entry?;
            let file_type = entry.file_type()?;
            let name = entry.file_name();
            let name = name
                .to_str()
                .ok_or_else(|| io::Error::other(format!("{prefix}: the file name is not valid text")))?;
            let key = format!("{prefix}{}", name.to_lowercase());
            if file_type.is_dir() {
                directories.push((entry.path(), format!("{key}/")));
            } else if file_type.is_file() {
                files.push(Walked {
                    key,
                    location: Location::Loose(entry.path()),
                    class: FileClass::Data,
                    stock: None,
                });
            }
        }
    }
    files.sort_by(|a, b| a.key.cmp(&b.key));
    Ok(files)
}

fn client_record(
    file: &Walked,
    size: u64,
    modified: Option<(u64, u32)>,
    registry: &Registry,
    texture_key: Option<&ko_formats::later::TextureKey>,
    files_read: &mut Vec<String>,
) -> FileRecord {
    let mut record = FileRecord {
        path: file.key.clone(),
        size,
        modified,
        sha256: None,
        format: String::new(),
        kind: super::record::EntryKind::Other,
        status: Status::Understood,
        layout: None,
        rows: None,
        looks: None,
        tables: Vec::new(),
        variant: None,
    };
    // CONV-011: programs, libraries, logs and settings files are never opened by a scan.
    match file.class {
        FileClass::Executable => {
            record.format = "program".into();
            record.status = Status::Unused {
                why: "a program or library: never read as data (CONV-011)".into(),
            };
            return record;
        }
        FileClass::Ignored => {
            let symbol = crate::server::clans::is_symbol_cache(&file.key);
            record.format = if symbol { "symbol cache" } else { "settings or log" }.into();
            record.status = Status::Unused {
                why: if symbol {
                    "a cached clan symbol the client wrote: not game data"
                } else {
                    "a log or settings file: not read as data (CONV-011)"
                }
                .into(),
            };
            return record;
        }
        FileClass::Data => {}
    }
    files_read.push(file.key.clone());
    // CONV-016: a pack's data is hashed only; its entries are records of their own.
    let pack_data = is_pack_data(&file.key);
    let opened = crate::index::open_location(&file.location).and_then(|mut opened| {
        let bytes = read_hashed(&mut opened, if pack_data { u64::MAX } else { size })?;
        Ok((opened, bytes))
    });
    let (opened, (sha256, bytes)) = match opened {
        Ok(opened) => opened,
        Err(error) => {
            record.format = "unknown".into();
            record.kind = super::record::EntryKind::Unknown;
            record.status = Status::Damaged {
                why: format!("cannot be read: {error}"),
            };
            return record;
        }
    };
    record.sha256 = Some(sha256);
    if pack_data {
        record.format = "pack".into();
        return record;
    }
    let Some(bytes) = bytes else {
        record.format = "unknown".into();
        record.kind = super::record::EntryKind::Unknown;
        record.status = Status::Unused {
            why: format!("larger than {MAX_CHECKED_BYTES} bytes: hashed, not checked"),
        };
        return record;
    };
    // CONV-015: the hash is of the stored bytes; the check reads version 7 textures decrypted when their key is
    // known, alone or embedded.
    let embeds = crate::index::extension(&file.key)
        .is_some_and(|extension| ko_formats::later::EMBEDDING_EXTENSIONS.contains(&extension));
    let plain = texture_key.and_then(|key| {
        if embeds {
            ko_formats::later::decrypt_embedded(&bytes, key)
        } else if ko_formats::later::is_texture_v7(&bytes) {
            ko_formats::later::decrypt_texture(&bytes, key).ok()
        } else {
            None
        }
    });
    let (bytes, mut opened) = match plain {
        Some(plain) => {
            let plain: std::sync::Arc<[u8]> = plain.into();
            (plain.to_vec(), crate::index::DataFile::memory(plain))
        }
        None => (bytes, opened),
    };
    // CONV-060 (Q-1853): a tailed table of the client's tail is checked as the stock table it stands for.
    let name = file
        .stock
        .as_deref()
        .filter(|stock| registry.for_file(&file.key).is_none() && registry.for_file(stock).is_some())
        .unwrap_or(&file.key);
    let checked = check::client_data(name, &bytes, &mut opened, registry);
    record.format = checked.format;
    record.kind = checked.kind;
    record.status = checked.status;
    record.layout = checked.layout;
    record.rows = checked.rows;
    record.variant = crate::formats::label(&file.key, &bytes);
    record
}

/// A pack's data file, `<folder>/<folder>.src` (CONV-016).
fn is_pack_data(key: &str) -> bool {
    key.split_once('/')
        .is_some_and(|(folder, name)| name.strip_suffix(".src") == Some(folder))
}

fn server_record(
    file: &Walked,
    size: u64,
    modified: Option<(u64, u32)>,
    files_read: &mut Vec<String>,
) -> FileRecord {
    files_read.push(file.key.clone());
    let backup = !file.key.contains('/') && crate::index::extension(&file.key) == Some("bak");
    let read = fs::File::open(file.disk_path()).and_then(|mut opened| {
        // A backup is hashed only: its tables are listed from its catalog below (SVD-142).
        read_hashed(&mut opened, if backup { u64::MAX } else { size })
    });
    let (sha256, bytes) = match read {
        Ok(read) => read,
        Err(error) => {
            return FileRecord {
                path: file.key.clone(),
                size,
                modified,
                sha256: None,
                format: "unknown".into(),
                kind: super::record::EntryKind::Unknown,
                status: Status::Damaged {
                    why: format!("cannot be read: {error}"),
                },
                layout: None,
                rows: None,
                looks: None,
                tables: Vec::new(),
                variant: None,
            };
        }
    };
    let checked = check::server_file(&file.key, bytes.as_deref());
    let mut record = FileRecord {
        path: file.key.clone(),
        size,
        modified,
        sha256: Some(sha256),
        format: checked.format,
        kind: checked.kind,
        status: checked.status,
        layout: None,
        rows: None,
        looks: None,
        tables: Vec::new(),
        variant: None,
    };
    if backup {
        match check::backup_tables(file.disk_path()) {
            Ok(tables) => record.tables = tables,
            Err(why) => record.status = Status::Damaged { why },
        }
    }
    record
}

/// SHA-256 of the whole file, and its bytes when it is at most `MAX_CHECKED_BYTES` and `size` (the size the walk
/// saw, so a file growing meanwhile is not read without bound).
fn read_hashed(file: &mut impl Read, size: u64) -> io::Result<(String, Option<Vec<u8>>)> {
    let keep = size <= MAX_CHECKED_BYTES;
    let mut hasher = Sha256::new();
    let mut bytes = Vec::new();
    let mut buffer = vec![0; 1 << 16];
    loop {
        let read = file.read(&mut buffer)?;
        if read == 0 {
            break;
        }
        hasher.update(&buffer[..read]);
        if keep {
            bytes.extend_from_slice(&buffer[..read]);
        }
    }
    let digest: [u8; 32] = hasher.finalize().into();
    let hex = digest.iter().map(|byte| format!("{byte:02x}")).collect();
    Ok((hex, keep.then_some(bytes)))
}
