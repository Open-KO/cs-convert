//! CONV-080: `import-state.json`, the record of `import`'s finished stages (convert, scan, pack and release) with
//! their inputs' sizes, times and hashes. A rerun keeps each stage whose inputs and outputs are as recorded, and
//! redoes everything from the first stage whose inputs changed.

use std::{
    ffi::OsString,
    fs, io,
    path::{Path, PathBuf},
    time::UNIX_EPOCH,
};

use serde::{Deserialize, Serialize};
use sha2::{Digest, Sha256};

/// The state's file, in the output folder.
pub(crate) const STATE: &str = "import-state.json";

/// One folder's (or file's) files, summed: their count, bytes, newest modification time, and a hash of every
/// file's path, size and time.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub(crate) struct Listing {
    pub(crate) path: String,
    pub(crate) files: u64,
    pub(crate) bytes: u64,
    /// Seconds and nanoseconds since 1970.
    pub(crate) newest: (u64, u32),
    pub(crate) sha256: String,
}

fn hex(bytes: &[u8]) -> String {
    bytes.iter().map(|byte| format!("{byte:02x}")).collect()
}

/// The listing of `path`, a folder (walked, symbolic links not followed) or a file.
pub(crate) fn listing(path: &Path) -> io::Result<Listing> {
    let mut files = Vec::new();
    let mut pending = vec![PathBuf::new()];
    if path.is_file() {
        let metadata = fs::metadata(path)?;
        files.push((String::new(), metadata));
        pending.clear();
    }
    while let Some(relative) = pending.pop() {
        for entry in fs::read_dir(path.join(&relative))? {
            let entry = entry?;
            let kind = entry.file_type()?;
            let name = relative.join(entry.file_name());
            if kind.is_dir() {
                pending.push(name);
            } else if kind.is_file() {
                files.push((name.to_string_lossy().replace('\\', "/"), entry.metadata()?));
            }
        }
    }
    files.sort_by(|a, b| a.0.cmp(&b.0));
    let mut hasher = Sha256::new();
    let (mut bytes, mut newest) = (0u64, (0u64, 0u32));
    for (name, metadata) in &files {
        let time = metadata
            .modified()?
            .duration_since(UNIX_EPOCH)
            .map_or((0, 0), |since| (since.as_secs(), since.subsec_nanos()));
        bytes += metadata.len();
        newest = newest.max(time);
        hasher.update(format!("{name}\0{}\0{}.{:09}\n", metadata.len(), time.0, time.1).as_bytes());
    }
    Ok(Listing {
        path: path.to_string_lossy().into_owned(),
        files: files.len() as u64,
        bytes,
        newest,
        sha256: hex(&hasher.finalize()),
    })
}

/// The SHA-256 of `bytes`, in hex.
pub(crate) fn listing_hash(bytes: &[u8]) -> String {
    hex(&Sha256::digest(bytes))
}

/// The listings of the paths among `args` that exist (a `convert` option naming a folder or file: another layer's
/// client, the server's maps and the like), so a change to any of them redoes the conversion.
pub(crate) fn option_listings(args: &[OsString]) -> io::Result<Vec<Listing>> {
    args.iter()
        .map(PathBuf::from)
        .filter(|path| path.exists())
        .map(|path| listing(&fs::canonicalize(&path)?))
        .collect()
}

/// One finished stage.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub(crate) struct Stage {
    pub(crate) stage: String,
    /// The hash of everything below and of the stage before.
    pub(crate) key: String,
    /// What the stage read.
    pub(crate) inputs: Vec<Listing>,
    /// The conversion's exit code (convert only).
    #[serde(default)]
    pub(crate) code: u8,
    /// Whether the conversion wrote a package (convert only).
    #[serde(default)]
    pub(crate) wrote_package: bool,
}

#[derive(Debug, Default, Serialize, Deserialize)]
pub(crate) struct State {
    format: u32,
    converter: String,
    stages: Vec<Stage>,
}

/// A stage's key: its name, the converter's version, the key of the stage before, its other inputs as text, and its
/// listings.
pub(crate) fn key(stage: &str, before: &str, text: &[String], inputs: &[Listing]) -> String {
    let mut hasher = Sha256::new();
    hasher.update(format!("{stage}\0{}\0{before}\0", env!("CARGO_PKG_VERSION")).as_bytes());
    for line in text {
        hasher.update(line.as_bytes());
        hasher.update(b"\0");
    }
    for input in inputs {
        hasher.update(serde_json::to_vec(input).expect("a listing serialises"));
    }
    hex(&hasher.finalize())
}

impl State {
    /// The state in `out`, or none when it is missing, unreadable or of another converter version.
    pub(crate) fn load(out: &Path) -> Self {
        fs::read(out.join(STATE))
            .ok()
            .and_then(|bytes| serde_json::from_slice::<State>(&bytes).ok())
            .filter(|state| state.format == 1 && state.converter == env!("CARGO_PKG_VERSION"))
            .unwrap_or_default()
    }

    /// The recorded stage `name` when its key is `key`.
    pub(crate) fn kept(&self, name: &str, key: &str) -> Option<&Stage> {
        self.stages
            .iter()
            .find(|stage| stage.stage == name && stage.key == key)
    }

    /// Records `stage` as finished, dropping it and every stage after it from the record first, and writes the state.
    pub(crate) fn finish(&mut self, out: &Path, stage: Stage) {
        if let Some(at) = self.stages.iter().position(|old| old.stage == stage.stage) {
            self.stages.truncate(at);
        }
        self.stages.push(stage);
        self.format = 1;
        self.converter = env!("CARGO_PKG_VERSION").into();
        let mut bytes = serde_json::to_vec_pretty(self).expect("the state serialises");
        bytes.push(b'\n');
        let _ = fs::write(out.join(STATE), bytes);
    }

    /// Forgets `name` and every stage after it, as when that stage is redone.
    pub(crate) fn redo(&mut self, out: &Path, name: &str) {
        if let Some(at) = self.stages.iter().position(|old| old.stage == name) {
            self.stages.truncate(at);
            let mut bytes = serde_json::to_vec_pretty(self).expect("the state serialises");
            bytes.push(b'\n');
            let _ = fs::write(out.join(STATE), bytes);
        }
    }
}
