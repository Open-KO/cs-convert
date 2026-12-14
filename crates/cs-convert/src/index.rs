//! Read-only, case-insensitive access to files under a stock client directory.

use std::{
    collections::{BTreeMap, BTreeSet},
    env,
    fs::{self, File},
    io::{self, ErrorKind, Read, Seek, SeekFrom},
    path::{Path, PathBuf},
    sync::{Arc, OnceLock},
};

use serde::{Deserialize, Serialize};

use crate::version::ClientVersion;

pub(crate) const CURSOR_PROGRAM: &str = "knightonline.exe";
/// The setup tool's program, at the client root: the program-text scan's `setup` source.
pub(crate) const SETUP_PROGRAM: &str = "option.exe";

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum FileClass {
    Data,
    Ignored,
    Executable,
}

#[derive(Debug)]
pub struct ClientFile {
    key: String,
    location: Location,
    class: FileClass,
}

/// Where an indexed file's bytes are.
#[derive(Clone, Debug, PartialEq, Eq)]
pub(crate) enum Location {
    /// A file of its own under the client root.
    Loose(PathBuf),
    /// CONV-016: an entry of a pack, read in place from the pack's `.src` at the entry's offset and size.
    Packed { src: PathBuf, offset: u64, size: u64 },
}

impl ClientFile {
    /// Lowercase path relative to the client root, with forward slashes.
    pub fn key(&self) -> &str {
        &self.key
    }

    pub fn class(&self) -> FileClass {
        self.class
    }

    /// The file's path on disk, as found under the client root; `None` for a pack's entry (CONV-016).
    pub(crate) fn path(&self) -> Option<&Path> {
        match &self.location {
            Location::Loose(path) => Some(path),
            Location::Packed { .. } => None,
        }
    }

    /// Whether the file is an entry of a pack (CONV-016).
    pub fn is_packed(&self) -> bool {
        matches!(self.location, Location::Packed { .. })
    }

    pub(crate) fn location(&self) -> &Location {
        &self.location
    }
}

#[derive(Clone, Copy, Debug, Default, Eq, PartialEq, Serialize)]
pub struct IndexCounts {
    pub indexed: usize,
    pub data: usize,
    pub ignored: usize,
    pub executable_or_library: usize,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub stock_symbol_caches_skipped: Option<usize>,
    /// CONV-016: the files indexed from packs (counted in the totals above too).
    #[serde(skip_serializing_if = "Option::is_none")]
    pub packed: Option<usize>,
    /// Files whose names no client path can name (a `:` or `\` in the name), left out of the index.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub unnameable_skipped: Option<usize>,
}

/// CONV-016: one pack found in the client, and what became of it.
#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct PackReport {
    /// The index file's key, `<folder>/<folder>.hdr`.
    pub index: String,
    /// The index form (`A` or `B`), when the index parsed.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub form: Option<String>,
    /// The entries indexed.
    pub entries: usize,
    /// Why the whole pack failed; its entries are then missing.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub failed: Option<String>,
    /// Entry names that repeat an earlier entry of a pack; the first is kept.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub duplicates: Vec<String>,
    /// Entry names that are also loose files; the loose file wins.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub loose_wins: Vec<String>,
}

/// An opened client data file: the file itself, a pack's entry (CONV-016), or a table rewritten into the 1534 layout
/// (CONV-061).
#[derive(Debug)]
pub struct DataFile(DataInner);

#[derive(Debug)]
enum DataInner {
    Disk(File),
    Memory(io::Cursor<Arc<[u8]>>),
    Window(Window),
}

/// CONV-016: a range of a pack's `.src`, read in place. Every read seeks first, so handles sharing the file's
/// position never disturb each other.
#[derive(Debug)]
struct Window {
    file: File,
    start: u64,
    len: u64,
    position: u64,
}

impl Read for Window {
    fn read(&mut self, buf: &mut [u8]) -> io::Result<usize> {
        let left = self.len.saturating_sub(self.position);
        let wanted = buf.len().min(usize::try_from(left).unwrap_or(usize::MAX));
        if wanted == 0 {
            return Ok(0);
        }
        self.file.seek(SeekFrom::Start(self.start + self.position))?;
        let read = self.file.read(&mut buf[..wanted])?;
        self.position += read as u64;
        Ok(read)
    }
}

impl Seek for Window {
    fn seek(&mut self, pos: SeekFrom) -> io::Result<u64> {
        let (base, offset) = match pos {
            SeekFrom::Start(position) => {
                self.position = position;
                return Ok(position);
            }
            SeekFrom::End(offset) => (self.len, offset),
            SeekFrom::Current(offset) => (self.position, offset),
        };
        self.position = base.checked_add_signed(offset).ok_or_else(|| {
            io::Error::new(ErrorKind::InvalidInput, "seek before the start of a pack entry")
        })?;
        Ok(self.position)
    }
}
impl DataFile {
    /// The file's length in bytes.
    pub fn len(&self) -> io::Result<u64> {
        match &self.0 {
            DataInner::Disk(file) => Ok(file.metadata()?.len()),
            DataInner::Memory(bytes) => Ok(bytes.get_ref().len() as u64),
            DataInner::Window(window) => Ok(window.len),
        }
    }

    pub fn is_empty(&self) -> io::Result<bool> {
        Ok(self.len()? == 0)
    }

    /// A second handle on the same bytes, positioned at the start.
    pub fn reopen(&self) -> io::Result<Self> {
        Ok(Self(match &self.0 {
            DataInner::Disk(file) => {
                let mut file = file.try_clone()?;
                file.seek(SeekFrom::Start(0))?;
                DataInner::Disk(file)
            }
            DataInner::Memory(bytes) => DataInner::Memory(io::Cursor::new(Arc::clone(bytes.get_ref()))),
            DataInner::Window(window) => DataInner::Window(Window {
                file: window.file.try_clone()?,
                start: window.start,
                len: window.len,
                position: 0,
            }),
        }))
    }

    pub(crate) fn memory(bytes: Arc<[u8]>) -> Self {
        Self(DataInner::Memory(io::Cursor::new(bytes)))
    }
}

impl From<File> for DataFile {
    fn from(file: File) -> Self {
        Self(DataInner::Disk(file))
    }
}

impl Read for DataFile {
    fn read(&mut self, buf: &mut [u8]) -> io::Result<usize> {
        match &mut self.0 {
            DataInner::Disk(file) => file.read(buf),
            DataInner::Memory(bytes) => bytes.read(buf),
            DataInner::Window(window) => window.read(buf),
        }
    }
}

impl Seek for DataFile {
    fn seek(&mut self, pos: SeekFrom) -> io::Result<u64> {
        match &mut self.0 {
            DataInner::Disk(file) => file.seek(pos),
            DataInner::Memory(bytes) => bytes.seek(pos),
            DataInner::Window(window) => window.seek(pos),
        }
    }
}

/// CONV-061: a table of the client's version rewritten into the 1534 layout, or why it could not be.
#[derive(Debug)]
pub(crate) struct AdaptedTable {
    pub(crate) bytes: Result<Arc<[u8]>, String>,
    pub(crate) absent: Vec<usize>,
    pub(crate) derived: Vec<usize>,
}

#[derive(Debug)]
pub struct ClientIndex {
    root: PathBuf,
    root_spellings: [Option<String>; 2],
    files: BTreeMap<String, ClientFile>,
    counts: IndexCounts,
    version: ClientVersion,
    adapted: BTreeMap<String, AdaptedTable>,
    superseded: OnceLock<BTreeSet<String>>,
    packs: Vec<PackReport>,
}

impl ClientIndex {
    /// Index regular files once. Directory and file symlinks are skipped.
    pub fn build(root: &Path) -> io::Result<Self> {
        let supplied = env::current_dir()?.join(root);
        let root = fs::canonicalize(&supplied)?;
        let root_spellings = [&root, &supplied].map(|path| path.to_str().map(fold));
        let mut index = Self {
            root,
            root_spellings,
            files: BTreeMap::new(),
            counts: IndexCounts::default(),
            version: ClientVersion::Ko1534,
            adapted: BTreeMap::new(),
            superseded: OnceLock::new(),
            packs: Vec::new(),
        };

        let mut directories = vec![(index.root.clone(), String::new())];
        while let Some((directory, prefix)) = directories.pop() {
            let mut entries = fs::read_dir(&directory)?.collect::<io::Result<Vec<_>>>()?;
            entries.sort_by_key(fs::DirEntry::file_name);
            for entry in entries {
                let file_type = entry.file_type()?;
                if !file_type.is_dir() && !file_type.is_file() {
                    continue;
                }
                let name = entry.file_name();
                let Some(name) = name.to_str() else {
                    return Err(io::Error::new(
                        ErrorKind::InvalidData,
                        format!("non-portable filename under client root: {name:?}"),
                    ));
                };
                // No client reference can name a file with `:` or `\` in its name (CONV-010; a later
                // client's root holds such files): it is left out and counted.
                if name.contains(['\\', ':']) {
                    *index.counts.unnameable_skipped.get_or_insert(0) += 1;
                    continue;
                }
                let key = format!("{prefix}{}", name.to_lowercase());
                if file_type.is_dir() {
                    directories.push((entry.path(), format!("{key}/")));
                } else {
                    index.insert(key, Location::Loose(entry.path()))?;
                }
            }
        }
        index.add_packs();
        Ok(index)
    }

    /// CONV-016: every pack's entries join the index at `<folder>/<entry name>`, after the loose files. A pack whose
    /// index fails is reported and adds nothing; a duplicate entry, or one that is also a loose file, is reported and
    /// the earlier entry or the loose file wins.
    fn add_packs(&mut self) {
        let indexes: Vec<(String, String, PathBuf)> = self
            .files
            .iter()
            .filter_map(|(key, file)| {
                let (folder, name) = key.split_once('/')?;
                let path = file.path()?;
                (name.strip_suffix(".hdr") == Some(folder))
                    .then(|| (key.clone(), folder.to_owned(), path.to_owned()))
            })
            .collect();
        for (key, folder, hdr) in indexes {
            let mut report = PackReport {
                index: key,
                ..PackReport::default()
            };
            match self.read_pack(&folder, &hdr) {
                Err(reason) => report.failed = Some(reason),
                Ok((form, src, entries)) => {
                    report.form = Some(form.as_str().to_owned());
                    for entry in entries {
                        let key = format!("{folder}/{}", fold(&entry.name));
                        match self.files.get(&key) {
                            Some(file) if file.is_packed() => report.duplicates.push(key),
                            Some(_) => report.loose_wins.push(key),
                            None => {
                                let location = Location::Packed {
                                    src: src.clone(),
                                    offset: entry.offset,
                                    size: entry.size,
                                };
                                // Not ambiguous: the key is new.
                                let _ = self.insert(key, location);
                                *self.counts.packed.get_or_insert(0) += 1;
                                report.entries += 1;
                            }
                        }
                    }
                }
            }
            self.packs.push(report);
        }
    }

    /// A pack's index, read and checked against its `.src`, with the `.src`'s path.
    fn read_pack(
        &self,
        folder: &str,
        hdr: &Path,
    ) -> Result<(ko_formats::pack::Form, PathBuf, Vec<ko_formats::pack::Entry>), String> {
        let src = self
            .files
            .get(&format!("{folder}/{folder}.src"))
            .and_then(ClientFile::path)
            .ok_or("no .src beside the index")?
            .to_owned();
        let size = |path: &Path| {
            fs::metadata(path)
                .map(|metadata| metadata.len())
                .map_err(|error| error.to_string())
        };
        if size(hdr)? > ko_formats::pack::MAX_INDEX_BYTES {
            return Err(format!(
                "the index is over {} bytes",
                ko_formats::pack::MAX_INDEX_BYTES
            ));
        }
        let bytes = fs::read(hdr).map_err(|error| error.to_string())?;
        let pack = ko_formats::pack::read_index(&bytes, size(&src)?).map_err(|error| error.to_string())?;
        Ok((pack.form, src, pack.entries))
    }

    fn insert(&mut self, key: String, location: Location) -> io::Result<()> {
        let class = classify(&key);
        let file = ClientFile {
            key: key.clone(),
            location,
            class,
        };
        if self.files.insert(key.clone(), file).is_some() {
            return Err(io::Error::new(
                ErrorKind::InvalidData,
                format!("ambiguous case-insensitive client path {key:?}"),
            ));
        }
        self.counts.indexed += 1;
        if crate::server::clans::is_symbol_cache(&key) {
            *self.counts.stock_symbol_caches_skipped.get_or_insert(0) += 1;
        }
        match class {
            FileClass::Data => self.counts.data += 1,
            FileClass::Ignored => self.counts.ignored += 1,
            FileClass::Executable => self.counts.executable_or_library += 1,
        }
        Ok(())
    }

    pub fn root(&self) -> &Path {
        &self.root
    }

    /// The client version whose table layouts the readers read (CONV-061); `ko1534` until set.
    pub fn version(&self) -> ClientVersion {
        self.version
    }

    /// CONV-061: reads the client's tables in `version`'s layouts. Each table whose layout in that version differs
    /// from 1534 is rewritten into the 1534 layout once, here; `open` then gives the rewritten table, or the reason
    /// the file does not have the version's layout.
    pub fn set_version(&mut self, version: ClientVersion) {
        self.version = version;
        self.adapted.clear();
        for table in version.tables() {
            let Some(file) = self.files.get(table.file) else {
                continue;
            };
            let adaptation = table.adaptation();
            let (absent, derived) = adaptation
                .as_ref()
                .map(|adaptation| (adaptation.absent.clone(), adaptation.derived.clone()))
                .unwrap_or_default();
            let bytes = adaptation.and_then(|adaptation| {
                let mut bytes = Vec::new();
                self.open_stored(file)
                    .and_then(|mut opened| opened.read_to_end(&mut bytes))
                    .map_err(|error| error.to_string())?;
                let found = ko_formats::tbl::columns(&bytes).map_err(|error| error.to_string())?;
                if found != adaptation.source {
                    return Err(format!(
                        "KOP-010: expected the {version} layout of {} columns, found {}",
                        adaptation.source.len(),
                        found.len()
                    ));
                }
                ko_formats::tbl::adapt(&bytes, &adaptation.source, &adaptation.target, &adaptation.fill)
                    .map(Arc::from)
                    .map_err(|error| error.to_string())
            });
            self.adapted.insert(
                table.file.to_owned(),
                AdaptedTable {
                    bytes,
                    absent,
                    derived,
                },
            );
        }
    }

    /// CONV-063: the audio files another file of the same asset ID supersedes. Of a `.mp3` and a `.wav` of one
    /// stem, the one the sound table names (51g §7.2) is converted and the other is superseded; when the table names
    /// neither or both, neither is, and both fail as CONV-020 says.
    pub(crate) fn superseded(&self) -> &BTreeSet<String> {
        self.superseded.get_or_init(|| {
            let pairs: Vec<(&str, &str)> = self
                .files
                .keys()
                .filter_map(|key| {
                    let stem = key.strip_suffix(".mp3")?;
                    let wav = self.files.get_key_value(&format!("{stem}.wav"))?.0;
                    Some((key.as_str(), wav.as_str()))
                })
                .collect();
            if pairs.is_empty() {
                return BTreeSet::new();
            }
            let named: BTreeSet<&str> = self
                .open(crate::cli::sound_table::STOCK)
                .and_then(ko_formats::audio::SoundTable::read)
                .map(|table| {
                    table
                        .rows
                        .values()
                        .filter_map(|row| self.lookup(&row.path).map(ClientFile::key))
                        .collect()
                })
                .unwrap_or_default();
            pairs
                .into_iter()
                .filter_map(|(mp3, wav)| match (named.contains(mp3), named.contains(wav)) {
                    (true, false) => Some(wav.to_owned()),
                    (false, true) => Some(mp3.to_owned()),
                    _ => None,
                })
                .collect()
        })
    }

    /// The tables `set_version` rewrote, by key.
    pub(crate) fn adapted(&self) -> &BTreeMap<String, AdaptedTable> {
        &self.adapted
    }

    pub fn counts(&self) -> IndexCounts {
        self.counts
    }

    /// CONV-016: the packs found, in index order, and what became of each.
    pub fn packs(&self) -> &[PackReport] {
        &self.packs
    }

    /// CONV-016: whether `key` is the index or the data of a pack whose index was read: the converter reads the
    /// pack's entries through it.
    pub(crate) fn is_read_pack_file(&self, key: &str) -> bool {
        let index = key
            .strip_suffix(".src")
            .map_or_else(|| key.to_owned(), |stem| format!("{stem}.hdr"));
        self.packs
            .iter()
            .any(|pack| pack.index == index && pack.failed.is_none())
    }

    pub fn files(&self) -> impl Iterator<Item = &ClientFile> {
        self.files.values()
    }

    /// Absolute references can match the indexed root. Other volumes and paths
    /// outside the root have no entry and are never opened.
    pub fn lookup(&self, reference: &str) -> Option<&ClientFile> {
        let absolute = reference.starts_with(['/', '\\'])
            || reference.contains([':', '\0'])
            || reference.contains("//")
            || reference.contains("\\\\");
        let folded = fold(reference);
        let relative = if absolute {
            self.root_spellings
                .iter()
                .flatten()
                .find_map(|root| folded.strip_prefix(root.trim_end_matches('/'))?.strip_prefix('/'))?
        } else {
            &folded
        };
        self.files.get(&relative_key(relative)?)
    }

    /// Open the configuration file allowed by MAP-201.
    pub(crate) fn open_server_version(&self) -> io::Result<File> {
        self.open_named_file("server.ini")
    }

    /// Open the configuration file allowed by MAP-460.
    pub(crate) fn open_stock_options(&self) -> io::Result<File> {
        self.open_named_file("option.ini")
    }

    /// CONV-013 permits opening this one root file for its cursor resources.
    pub(crate) fn read_program_cursors(&self) -> io::Result<ko_formats::cursors::Groups> {
        ko_formats::cursors::read(self.open_named_file(CURSOR_PROGRAM)?)
    }

    /// The client's programs for the program-text scan: the indexed executables with the `.exe` extension, as loose
    /// files (never a pack's entry).
    pub(crate) fn programs(&self) -> impl Iterator<Item = &ClientFile> {
        self.files.values().filter(|file| {
            file.class == FileClass::Executable && extension(&file.key) == Some("exe") && !file.is_packed()
        })
    }

    /// CONV-011 exception for the program-text scan (`program_text`): an indexed `.exe` file's bytes, read as data
    /// to look for the game's own wording, at most `limit` of them (`None` when the file is larger). The file is
    /// never executed or loaded. Every other executable, and every other way of opening one, stays refused.
    pub(crate) fn read_program(&self, file: &ClientFile, limit: u64) -> io::Result<Option<Vec<u8>>> {
        let Some(path) = file.path() else {
            return Err(refused(&file.key));
        };
        if file.class != FileClass::Executable || extension(&file.key) != Some("exe") {
            return Err(refused(&file.key));
        }
        if fs::canonicalize(path)? != path {
            return Err(refused(&file.key));
        }
        crate::program_text::read_bounded(path, limit)
    }

    fn open_named_file(&self, path: &str) -> io::Result<File> {
        let file = self
            .lookup(path)
            .ok_or_else(|| io::Error::new(ErrorKind::NotFound, path.to_owned()))?;
        let Some(on_disk) = file.path() else {
            return Err(refused(path));
        };
        if fs::canonicalize(on_disk)? != on_disk || !fs::symlink_metadata(on_disk)?.is_file() {
            return Err(refused(path));
        }
        File::open(on_disk)
    }

    /// Open an indexed data file. Executable, library, and ignored entries
    /// are refused before a filesystem open.
    pub fn open(&self, reference: &str) -> io::Result<DataFile> {
        let file = self
            .lookup(reference)
            .ok_or_else(|| io::Error::new(ErrorKind::NotFound, format!("client file {reference:?}")))?;
        if file.class != FileClass::Data {
            return Err(refused(file.key()));
        }
        if let Location::Loose(path) | Location::Packed { src: path, .. } = &file.location
            && fs::canonicalize(path)? != *path
        {
            return Err(refused(file.key()));
        }
        if let Some(adapted) = self.adapted.get(file.key()) {
            return match &adapted.bytes {
                Ok(bytes) => Ok(DataFile::memory(Arc::clone(bytes))),
                Err(reason) => Err(io::Error::new(ErrorKind::InvalidData, reason.clone())),
            };
        }
        self.open_stored(file)
    }

    /// Opens an indexed data file's bytes as stored, never a rewritten table: the loose file, or the pack's entry read
    /// in place from its `.src` (CONV-016). Executable, library and ignored entries are refused before a filesystem
    /// open.
    pub(crate) fn open_stored(&self, file: &ClientFile) -> io::Result<DataFile> {
        if file.class != FileClass::Data {
            return Err(refused(file.key()));
        }
        open_location(&file.location).map_err(|error| match error.kind() {
            ErrorKind::PermissionDenied => refused(file.key()),
            _ => error,
        })
    }
}

pub(crate) fn fold(path: &str) -> String {
    path.replace('\\', "/").to_lowercase()
}

pub(crate) fn relative_key(path: &str) -> Option<String> {
    if path.starts_with('/') || path.contains([':', '\0']) {
        return None;
    }
    let mut segments = Vec::new();
    for segment in path.split('/') {
        match segment {
            "" | "." => {}
            ".." => {
                segments.pop()?;
            }
            name => segments.push(name),
        }
    }
    (!segments.is_empty()).then(|| segments.join("/"))
}

/// Classify a path by the same name rules used by the index and file opener.
pub fn classify_path(path: &str) -> FileClass {
    classify(&fold(path))
}

fn classify(path: &str) -> FileClass {
    if crate::server::clans::is_symbol_cache(path) {
        return FileClass::Ignored;
    }
    let name = path
        .rsplit('/')
        .next()
        .unwrap_or(path)
        .trim_end_matches(['.', ' ']);
    match name.rsplit_once('.').map(|(_, extension)| extension) {
        Some(
            "exe" | "dll" | "asi" | "com" | "scr" | "ocx" | "cpl" | "drv" | "sys" | "efi" | "msi" | "msp"
            | "pif" | "bat" | "cmd" | "ps1" | "vbs" | "js" | "jse" | "wsf" | "hta" | "sh" | "elf" | "bin"
            | "so" | "dylib" | "bundle" | "lib" | "a" | "o" | "obj",
        ) => FileClass::Executable,
        _ if name.contains(".so.") => FileClass::Executable,
        Some("ini" | "log") => FileClass::Ignored,
        _ if name.contains(".log.") => FileClass::Ignored,
        _ => FileClass::Data,
    }
}

fn refused(path: &str) -> io::Error {
    io::Error::new(ErrorKind::PermissionDenied, format!("refusing to open {path:?}"))
}

/// Opens a data file's bytes where they are: a loose file, or a pack's entry read in place (CONV-016). A path that is
/// no longer the one indexed (a link put in its place) is refused.
pub(crate) fn open_location(location: &Location) -> io::Result<DataFile> {
    let path = match location {
        Location::Loose(path) | Location::Packed { src: path, .. } => path,
    };
    if fs::canonicalize(path)? != *path {
        return Err(refused(&path.to_string_lossy()));
    }
    let file = open_data_file(path)?;
    Ok(DataFile(match location {
        Location::Loose(_) => DataInner::Disk(file),
        Location::Packed { offset, size, .. } => DataInner::Window(Window {
            file,
            start: *offset,
            len: *size,
            position: 0,
        }),
    }))
}

/// Shared by indexed conversion and single-file inspection.
pub(crate) fn open_data_file(path: &Path) -> io::Result<File> {
    open_checked(path, |name| classify_path(name) == FileClass::Data)
}

pub(crate) fn open_options_file(path: &Path) -> io::Result<File> {
    open_checked(path, |name| {
        classify_path(name) == FileClass::Data || extension(&fold(name)) == Some("ini")
    })
}

fn open_checked(path: &Path, allowed: impl FnOnce(&str) -> bool) -> io::Result<File> {
    let name = path.file_name().and_then(|name| name.to_str());
    if !name.is_some_and(|name| !name.contains([':', '\\']) && allowed(name))
        || !fs::symlink_metadata(path)?.file_type().is_file()
    {
        return Err(refused(&path.to_string_lossy()));
    }
    File::open(path)
}

pub(crate) fn extension(path: &str) -> Option<&str> {
    path.rsplit('/')
        .next()?
        .rsplit_once('.')
        .map(|(_, extension)| extension)
}

#[cfg(test)]
mod tests {
    use std::io::Read;

    use super::*;

    fn files(root: &Path, paths: &[(&str, &str)]) {
        for (path, text) in paths {
            let path = root.join(path);
            fs::create_dir_all(path.parent().unwrap()).unwrap();
            fs::write(path, text).unwrap();
        }
    }

    fn read(mut file: impl Read) -> String {
        let mut text = String::new();
        file.read_to_string(&mut text).unwrap();
        text
    }

    // CONV-010: the index is built once at start; references resolve as the stock client resolves them: backslash
    // separators, any case, relative to the client root (an absolute path under the root too). Paths outside the
    // root and symbolic links are not indexed, and a path replaced by a link after the index was built is refused.
    #[cfg(unix)]
    #[test]
    fn conv_010_case_insensitive_index_of_the_client_root() {
        use std::os::unix::fs::symlink;

        let temp = tempfile::tempdir().unwrap();
        let client = temp.path().join("client");
        files(
            temp.path(),
            &[
                ("client/Data/Item_Org.TBL", "item"),
                ("client/UI/Co_Login.uif", "ui"),
                ("outside.dxt", "out"),
            ],
        );
        symlink(temp.path().join("outside.dxt"), client.join("Linked.dxt")).unwrap();
        let index = ClientIndex::build(&client).unwrap();
        assert_eq!(index.counts().indexed, 2);
        assert_eq!(
            index.lookup(r"DATA\item_org.tbl").unwrap().key(),
            "data/item_org.tbl"
        );
        assert_eq!(read(index.open(r"ui\CO_LOGIN.UIF").unwrap()), "ui");
        assert_eq!(read(index.open(r"Data\.\..\Data\Item_Org.tbl").unwrap()), "item");
        let absolute = format!("{}/DATA/ITEM_ORG.TBL", client.display());
        assert_eq!(read(index.open(&absolute).unwrap()), "item");
        assert!(index.lookup("linked.dxt").is_none());
        assert!(index.lookup(r"..\outside.dxt").is_none());
        assert!(index.lookup(r"X:\client\Data\Item_Org.tbl").is_none());
        // Built once: a file added later is not seen.
        files(&client, &[("Data/Later.tbl", "")]);
        assert!(index.lookup("data/later.tbl").is_none());
        // A folder replaced by a link is refused.
        fs::rename(client.join("UI"), client.join("Old")).unwrap();
        symlink(client.join("Old"), client.join("UI")).unwrap();
        assert_eq!(
            index.open(r"UI\Co_Login.uif").unwrap_err().kind(),
            ErrorKind::PermissionDenied
        );
    }

    // CONV-016: both pack index forms join the CONV-010 index at `<folder>/<entry name>`, any case, and each entry
    // is read in place from the `.src` at its range, seekable within it. A duplicate entry and an entry that is also
    // a loose file are reported, the first entry and the loose file winning; a pack whose index fails is reported
    // and adds nothing. Files no client path can name are left out and counted.
    #[test]
    fn conv_016_pack_entries_join_the_index_and_are_read_in_place() {
        use std::io::{Seek, SeekFrom};

        use crate::test_support::{PackForm, pack};

        let temp = tempfile::tempdir().unwrap();
        let root = temp.path();
        files(root, &[("UI/Loose.uif", "loose"), ("Data/Table.tbl", "data")]);
        pack(
            root,
            "UI",
            PackForm::A,
            &[
                ("Co_A.UIF", b"first"),
                ("Sub\\B.dxt", b"second"),
                ("loose.uif", b"packed"),
                ("co_a.uif", b"again"),
            ],
        );
        pack(
            root,
            "Snd",
            PackForm::B,
            &[("Bgm\\Town.mp3", b"tune"), ("Tool.exe", b"program")],
        );
        pack(root, "fx", PackForm::B, &[("a.fxb", b"effect")]);
        // A range past the end of the `.src` fails the whole pack.
        fs::write(root.join("fx/fx.src"), "eff").unwrap();
        // A pack without its `.src` fails too.
        pack(root, "Item", PackForm::A, &[("a.n3cpart", b"part")]);
        fs::remove_file(root.join("Item/Item.src")).unwrap();
        files(root, &[("Odd:name", "unnameable")]);

        let index = ClientIndex::build(root).unwrap();
        assert_eq!(read(index.open(r"ui\co_a.uif").unwrap()), "first");
        assert_eq!(read(index.open(r"UI\SUB\b.DXT").unwrap()), "second");
        assert_eq!(read(index.open(r"ui\loose.uif").unwrap()), "loose");
        assert_eq!(read(index.open(r"snd\bgm\town.mp3").unwrap()), "tune");
        assert!(index.lookup("ui/sub/b.dxt").unwrap().is_packed());
        assert!(index.lookup("ui/sub/b.dxt").unwrap().path().is_none());
        // A packed program is indexed by its class and never opened.
        assert_eq!(
            index.lookup("snd/tool.exe").unwrap().class(),
            FileClass::Executable
        );
        assert_eq!(
            index.open("snd/tool.exe").unwrap_err().kind(),
            ErrorKind::PermissionDenied
        );
        assert_eq!(index.programs().count(), 0);
        // In place: the entry's own length, seeking within it, and two handles that do not disturb each other.
        let mut entry = index.open(r"ui\sub\b.dxt").unwrap();
        assert_eq!(entry.len().unwrap(), 6);
        assert_eq!(entry.seek(SeekFrom::End(-2)).unwrap(), 4);
        let mut other = entry.reopen().unwrap();
        let mut start = [0; 3];
        other.read_exact(&mut start).unwrap();
        assert_eq!(&start, b"sec");
        assert_eq!(read(&mut entry), "nd");
        assert!(entry.seek(SeekFrom::Current(-7)).is_err());
        assert!(index.lookup("fx/a.fxb").is_none());
        assert!(index.lookup("item/a.n3cpart").is_none());
        assert!(index.lookup("odd:name").is_none());

        let packs: BTreeMap<_, _> = index
            .packs()
            .iter()
            .map(|pack| (pack.index.as_str(), pack))
            .collect();
        assert_eq!(packs.len(), 4);
        let ui = packs["ui/ui.hdr"];
        assert_eq!((ui.form.as_deref(), ui.entries), (Some("A"), 2));
        assert_eq!(ui.duplicates, ["ui/co_a.uif"]);
        assert_eq!(ui.loose_wins, ["ui/loose.uif"]);
        assert_eq!(
            (packs["snd/snd.hdr"].form.as_deref(), packs["snd/snd.hdr"].entries),
            (Some("B"), 2)
        );
        assert!(packs["fx/fx.hdr"].failed.as_ref().unwrap().contains("outside"));
        assert_eq!(packs["fx/fx.hdr"].entries, 0);
        assert!(
            packs["item/item.hdr"]
                .failed
                .as_ref()
                .unwrap()
                .contains("no .src")
        );
        let counts = index.counts();
        assert_eq!(counts.packed, Some(4));
        assert_eq!(counts.unnameable_skipped, Some(1));
        // The loose files, each pack's index and data (the `Item` pack's index alone), and four entries.
        assert_eq!(counts.indexed, 2 + 7 + 4);
        assert_eq!(counts.executable_or_library, 1);
    }

    // CONV-011 (CONV-013 and the program-text scan the two exceptions): executables and libraries, logs and `.ini`
    // files are indexed but never opened as data; only the `.ini` files the specs name (`Server.ini`, MAP-201;
    // `Option.ini`, MAP-460) and the program file's cursor resources (CONV-013) are opened, each by its own named
    // entry, and the `.exe` files are read as bytes for the program-text scan only.
    #[test]
    fn conv_011_only_data_files_are_opened() {
        let temp = tempfile::tempdir().unwrap();
        files(
            temp.path(),
            &[
                ("Data/Table.tbl", "data"),
                ("KnightOnLine.exe", "program"),
                ("Launcher.DLL", "library"),
                ("Plugin.asi", "plugin"),
                ("Error.log", "log"),
                ("Server.ini", "[Version]"),
                ("Option.INI", "[Sound]"),
                ("Other.ini", "[Other]"),
            ],
        );
        let index = ClientIndex::build(temp.path()).unwrap();
        assert_eq!(
            (
                index.counts().data,
                index.counts().ignored,
                index.counts().executable_or_library
            ),
            (1, 4, 3)
        );
        assert!(index.open("data/table.tbl").is_ok());
        for refused in [
            "knightonline.exe",
            "launcher.dll",
            "plugin.asi",
            "error.log",
            "server.ini",
            "option.ini",
            "other.ini",
        ] {
            assert_eq!(
                index.open(refused).unwrap_err().kind(),
                ErrorKind::PermissionDenied,
                "{refused}"
            );
        }
        assert_eq!(read(index.open_server_version().unwrap()), "[Version]");
        assert_eq!(read(index.open_stock_options().unwrap()), "[Sound]");
        // CONV-013: the program file is opened only for its cursor resources; it holds none here.
        assert!(index.read_program_cursors().is_err());
        assert!(open_data_file(&temp.path().join("Plugin.asi")).is_err());
        assert!(open_options_file(&temp.path().join("Option.INI")).is_ok());
        assert!(open_options_file(&temp.path().join("Launcher.DLL")).is_err());
        // The program-text scan reads the `.exe` files' bytes, bounded, and nothing else.
        assert_eq!(
            index.programs().map(ClientFile::key).collect::<Vec<_>>(),
            ["knightonline.exe"]
        );
        let program = index.lookup("knightonline.exe").unwrap();
        assert_eq!(index.read_program(program, 7).unwrap().unwrap(), b"program");
        assert!(index.read_program(program, 6).unwrap().is_none());
        assert!(open_data_file(&temp.path().join("KnightOnLine.exe")).is_err());
        assert!(open_options_file(&temp.path().join("KnightOnLine.exe")).is_err());
        for other in ["launcher.dll", "plugin.asi", "data/table.tbl", "option.ini"] {
            assert_eq!(
                index
                    .read_program(index.lookup(other).unwrap(), 1 << 20)
                    .unwrap_err()
                    .kind(),
                ErrorKind::PermissionDenied,
                "{other}"
            );
        }
    }
}
