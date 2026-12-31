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
/// CONV-015: the program whose bytes hold the version 7 texture key's string, looked at first.
pub(crate) const TEXTURE_KEY_PROGRAM: &str = "launcher.exe";
/// CONV-015: the largest program read while looking for the texture key.
const TEXTURE_KEY_PROGRAM_BYTES: u64 = 64 * 1024 * 1024;
/// 51g §1.1: the stock client's language tail, the one the specs name tailed tables by.
pub const STOCK_TAIL: &str = "_us";

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum FileClass {
    Data,
    Ignored,
    Executable,
}

#[derive(Clone, Debug)]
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

/// CONV-070: what the report names of a table rewritten into the 1534 layout (`ClientIndex::adapted_columns`).
#[derive(Clone, Debug, PartialEq, Eq, serde::Serialize)]
pub struct AdaptedColumns {
    /// The 1534 columns the table lacks, by name: zero for the converter's steps, null in its `ko/` table.
    pub absent: Vec<String>,
    /// The version's columns no 1534 column takes, by number from 1 (CONV-070: those that do not align).
    pub left_out: Vec<usize>,
    /// The version's columns 1534 lacks that the spec names, by name, with their number from 1 (`later_column`).
    pub named: BTreeMap<String, usize>,
}

/// CONV-061: a table of the client's version rewritten into the 1534 layout, or why it could not be.
#[derive(Debug)]
pub(crate) struct AdaptedTable {
    pub(crate) bytes: Result<Arc<[u8]>, String>,
    pub(crate) absent: Vec<usize>,
    pub(crate) derived: Vec<usize>,
    /// CONV-070: the version's columns no 1534 column takes.
    pub(crate) left_out: Vec<usize>,
    /// CONV-070: the version's named columns, each with its number and the value of each row, by key.
    pub(crate) named: BTreeMap<&'static str, (usize, BTreeMap<u32, i64>)>,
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
    texture_key: OnceLock<Option<ko_formats::later::TextureKey>>,
    packs: Vec<PackReport>,
    /// CONV-060 (Q-1853): the language tail tailed tables are read with.
    tail: String,
    /// Whether `tail` was given (`--client-tail`) rather than taken from the client's `UIs` tables.
    tail_given: bool,
    /// CONV-060 (Q-2298): a later client's untailed table stands in for a tailed one it lacks.
    stand_ins: bool,
    /// CONV-076 (Q-2357): a later base's quest set, once [`ClientIndex::set_quests`] has settled where it comes from.
    quests: Option<QuestSet>,
}

/// CONV-076 (Q-2357): the quest tables, read as one set, by stock name.
pub(crate) const QUEST_SET: [&str; 12] = [
    "data/quest_helper_us.tbl",
    "data/quest_guide_us.tbl",
    "data/quest_monster_exchange_us.tbl",
    "data/item_exchange_us.tbl",
    "data/npcmopmap_info_us.tbl",
    "data/npc_shout_us.tbl",
    "data/quest_talk_us.tbl",
    "data/quest_menu_us.tbl",
    "data/quest_npc_desc_us.tbl",
    "data/quest_item_desc_us.tbl",
    "data/quest_image_us.tbl",
    "data/connect_image_us.tbl",
];

/// CONV-076 (Q-2357): a later base's own quest tables, which give its `tables/ko/` copies only, and whether a quest
/// source gives the set in their place.
#[derive(Debug, Default)]
struct QuestSet {
    /// By stock name: the base's file, with the table rewritten into the 1534 layout when it has a later layout.
    own: BTreeMap<String, (ClientFile, Option<AdaptedTable>)>,
    sourced: bool,
    /// CONV-076 (Q-2621): the quest source's base item rows, by key, that the converted quests name and the base lacks.
    items: BTreeMap<u32, Vec<ko_formats::tbl::Cell>>,
}

/// CONV-076 (Q-2357): where the pictures the quest set names were found.
#[derive(Clone, Debug, Default, PartialEq, Eq, serde::Serialize)]
pub struct QuestPictures {
    pub from_source: usize,
    pub from_base: usize,
    /// The pictures neither holds, as the set names them.
    #[serde(skip_serializing_if = "Vec::is_empty")]
    pub missing: Vec<String>,
}

/// CONV-060 (Q-1853): the language tail a client source is read with, for the report.
#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize)]
pub struct TailReport {
    /// The tail used, such as `_us`; empty for no tail.
    pub tail: String,
    /// The tails of the client's `UIs` tables (51g §2.4), in name order.
    pub found: Vec<String>,
    /// Whether `--client-tail` gave it.
    #[serde(skip_serializing_if = "std::ops::Not::not")]
    pub given: bool,
    /// Q-2115: each layout file whose name carries another of the client's tails, not converted, with its tail.
    #[serde(skip_serializing_if = "BTreeMap::is_empty")]
    pub layouts_unread: BTreeMap<String, String>,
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
            texture_key: OnceLock::new(),
            packs: Vec::new(),
            tail: STOCK_TAIL.to_owned(),
            tail_given: false,
            stand_ins: false,
            quests: None,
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
        index.tail = own_tail(&index.tails_found()).to_owned();
        Ok(index)
    }

    /// CONV-060 (Q-1853): the tails of the client's `UIs` tables (`data/uis<tail>.tbl`; the empty tail for
    /// `data/uis.tbl`), in name order.
    pub fn tails_found(&self) -> Vec<String> {
        self.files
            .range("data/uis".to_owned().."data/uit".to_owned())
            .filter_map(|(key, _)| {
                let tail = key.strip_prefix("data/uis")?.strip_suffix(".tbl")?;
                let well_formed = tail.is_empty()
                    || tail.strip_prefix('_').is_some_and(|name| {
                        !name.is_empty() && name.bytes().all(|b| b.is_ascii_alphanumeric())
                    });
                well_formed.then(|| tail.to_owned())
            })
            .collect()
    }

    /// CONV-060 (Q-1853): the language tail tailed tables are read with: the client's own (`own_tail`), or the one
    /// `--client-tail` gave.
    pub fn tail(&self) -> &str {
        &self.tail
    }

    /// Reads tailed tables with `tail` (`--client-tail`) instead of the client's own.
    pub fn set_tail(&mut self, tail: &str) {
        tail.clone_into(&mut self.tail);
        self.tail_given = true;
    }

    /// What the report says of the tail.
    pub fn tail_report(&self) -> TailReport {
        TailReport {
            tail: self.tail.clone(),
            found: self.tails_found(),
            given: self.tail_given,
            layouts_unread: self
                .files
                .keys()
                .filter_map(|key| Some((key.clone(), self.other_tail(key)?)))
                .collect(),
        }
    }

    /// Q-2115 (CONV-060): the tail a layout file's name carries, when it is another of the client's tails than the
    /// one read (1.097's `_ch` and `_tw` layouts, read with no tail). Such a file is not converted.
    pub(crate) fn other_tail(&self, key: &str) -> Option<String> {
        let stem = key.strip_suffix(".uif")?;
        self.tails_found()
            .into_iter()
            .filter(|tail| !tail.is_empty() && stem.ends_with(tail.as_str()))
            .max_by_key(String::len)
            .filter(|tail| *tail != self.tail)
    }

    /// The client's file a tailed table's stock name (`data/<name>_us.tbl`) stands for under the tail read; any other
    /// key as it is.
    /// In a later client (`set_later`), a table missing under the tail is the untailed file, when there is one
    /// (Q-2298).
    fn tailed<'a>(&self, key: &'a str) -> std::borrow::Cow<'a, str> {
        let Some(stem) = tailed_stem(key) else {
            return key.into();
        };
        let own: std::borrow::Cow<'a, str> = if self.tail == STOCK_TAIL {
            key.into()
        } else {
            format!("data/{stem}{}.tbl", self.tail).into()
        };
        if self.stand_ins && !self.files.contains_key(own.as_ref()) {
            let untailed = format!("data/{stem}.tbl");
            if self.files.contains_key(&untailed) {
                return untailed.into();
            }
        }
        own
    }

    /// CONV-060 (Q-2298): in a later client, each untailed table that stands in for a tailed one the client lacks,
    /// with the stock name it stands in for. Not every one names a table the converter reads.
    pub(crate) fn stand_ins(&self) -> BTreeMap<String, String> {
        if !self.stand_ins {
            return BTreeMap::new();
        }
        self.files
            .keys()
            .filter_map(|key| Some((key.clone(), self.stand_in_for(key)?)))
            .collect()
    }

    /// The stock name `key` stands in for, when it is an untailed table of a later client whose tailed form is absent.
    fn stand_in_for(&self, key: &str) -> Option<String> {
        if !self.stand_ins {
            return None;
        }
        let stem = key.strip_prefix("data/")?.strip_suffix(".tbl")?;
        let tailed =
            (!self.tail.is_empty() && stem.ends_with(self.tail.as_str())) || stem.ends_with(STOCK_TAIL);
        (!stem.is_empty()
            && !stem.contains('/')
            && !tailed
            && !self.files.contains_key(&format!("data/{stem}{}.tbl", self.tail)))
        .then(|| format!("data/{stem}{STOCK_TAIL}.tbl"))
    }

    /// The stock name (`data/<name>_us.tbl`) of a client file that is a tailed table under the tail read, when that
    /// is not its own key; the format readers know tailed tables by their stock names.
    pub(crate) fn stock_name(&self, key: &str) -> Option<String> {
        if let Some(stock) = self.stand_in_for(key) {
            return Some(stock);
        }
        if self.tail == STOCK_TAIL {
            return None;
        }
        let stem = key
            .strip_prefix("data/")?
            .strip_suffix(".tbl")?
            .strip_suffix(self.tail.as_str())?;
        (!stem.is_empty() && !stem.contains('/')).then(|| format!("data/{stem}{STOCK_TAIL}.tbl"))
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
        self.stand_ins = false;
        self.adapted.clear();
        self.adapt_tables(&version.to_string(), version.tables());
    }

    /// CONV-070 (Q-2295): reads a later client's tables in its layouts: each table of `layouts` is rewritten into the
    /// 1534 layout, as `set_version` rewrites a version's. The client is still read as `ko1534` (CONV-065), and its
    /// untailed tables stand in for tailed ones it lacks (Q-2298).
    pub fn set_later(&mut self, layouts: crate::version::LaterLayouts) {
        self.version = ClientVersion::Ko1534;
        self.stand_ins = true;
        self.adapted.clear();
        self.adapt_tables(&format!("{layouts} client"), layouts.tables());
    }

    fn adapt_tables(&mut self, version: &str, tables: &[crate::version::VersionTable]) {
        for (table, file) in tables
            .iter()
            .flat_map(|table| table.files().into_iter().map(move |file| (table, file)))
        {
            // CONV-060 (Q-1853): the version's table as the client's tail names it.
            let Some(file) = self.files.get(self.tailed(&file).as_ref()) else {
                continue;
            };
            let adaptation = table.adaptation();
            let (absent, derived, left_out) = adaptation
                .as_ref()
                .map(|adaptation| {
                    (
                        adaptation.absent.clone(),
                        adaptation.derived.clone(),
                        adaptation.left_out.clone(),
                    )
                })
                .unwrap_or_default();
            let mut named = BTreeMap::new();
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
                if !adaptation.named.is_empty() {
                    let table =
                        ko_formats::tbl::Table::from_slice(&bytes).map_err(|error| error.to_string())?;
                    for (name, column) in &adaptation.named {
                        let values = table
                            .rows
                            .iter()
                            .filter_map(|(key, row)| Some((*key, integer(&row[*column])?)))
                            .collect();
                        named.insert(*name, (*column, values));
                    }
                }
                ko_formats::tbl::adapt(&bytes, &adaptation.source, &adaptation.target, &adaptation.fill)
                    .map(Arc::from)
                    .map_err(|error| error.to_string())
            });
            // Q-2315: a file with more than one layout keeps the first that matches it.
            if self
                .adapted
                .get(file.key())
                .is_some_and(|table| table.bytes.is_ok())
            {
                continue;
            }
            self.adapted.insert(
                file.key().to_owned(),
                AdaptedTable {
                    bytes,
                    absent,
                    derived,
                    left_out,
                    named,
                },
            );
        }
    }

    /// CONV-070 (Q-2295): whether the client is read as a later version (`set_later`).
    pub(crate) fn later(&self) -> bool {
        self.stand_ins
    }

    /// CONV-076 (Q-2357): settles a later base's quest set. The base's own twelve tables leave the index, kept for their
    /// `tables/ko/` copies ([`Self::own_quest_table`]); a quest source's take their place, read as its own (a 1534
    /// client's). Without one, no table of the set is read.
    pub(crate) fn set_quests(&mut self, source: Option<&ClientIndex>) {
        let mut set = QuestSet {
            sourced: source.is_some(),
            ..QuestSet::default()
        };
        for stock in QUEST_SET {
            if let Some(key) = self.lookup(stock).map(|file| file.key().to_owned())
                && let Some(file) = self.files.remove(&key)
            {
                let adapted = self.adapted.remove(&key);
                set.own.insert(stock.to_owned(), (file, adapted));
            }
            if let Some(file) = source.and_then(|source| source.lookup(stock)) {
                let key = self.tailed(stock).into_owned();
                self.adapted.remove(&key);
                self.files.insert(key, file.clone());
            }
        }
        self.quests = Some(set);
    }

    /// CONV-076 (Q-2357): each picture the quest set names is read from the quest source if it holds it, else from the
    /// base; the counts of both, and those neither holds.
    pub(crate) fn prefer_quest_pictures(
        &mut self,
        source: &ClientIndex,
        pictures: &BTreeSet<String>,
    ) -> QuestPictures {
        let mut found = QuestPictures::default();
        for picture in pictures {
            let key = relative_key(&fold(picture));
            match (source.lookup(picture), key) {
                (Some(file), Some(key)) => {
                    self.files.insert(key, file.clone());
                    found.from_source += 1;
                }
                _ if self.lookup(picture).is_some() => found.from_base += 1,
                _ => found.missing.push(picture.clone()),
            }
        }
        found
    }

    /// CONV-076 (Q-2621): takes the quest source's item rows the base lacks into the base, with their icons, read from
    /// the quest source; returns the icons the source does not hold.
    pub(crate) fn take_quest_items(
        &mut self,
        source: &ClientIndex,
        rows: BTreeMap<u32, Vec<ko_formats::tbl::Cell>>,
        icons: &BTreeSet<String>,
    ) -> Vec<String> {
        let mut missing = Vec::new();
        for icon in icons {
            match (source.lookup(icon), relative_key(&fold(icon))) {
                (Some(file), Some(key)) => {
                    self.files.insert(key, file.clone());
                }
                _ => missing.push(icon.clone()),
            }
        }
        if let Some(set) = self.quests.as_mut() {
            set.items = rows;
        }
        missing
    }

    /// CONV-076 (Q-2621): the quest source's base item rows taken into the base (`take_quest_items`).
    pub(crate) fn quest_items(&self) -> Option<&BTreeMap<u32, Vec<ko_formats::tbl::Cell>>> {
        self.quests
            .as_ref()
            .map(|set| &set.items)
            .filter(|items| !items.is_empty())
    }

    /// CONV-076 (Q-2357): whether the base's quest set was settled, and if so whether a quest source gives it.
    pub(crate) fn quest_source(&self) -> Option<bool> {
        self.quests.as_ref().map(|set| set.sourced)
    }

    /// CONV-076 (Q-2357): a later base's own table of the quest set, by stock name, as its `tables/ko/` copy reads it
    /// (in the 1534 layout when it has a later one); `None` when the base's own tables were not set apart.
    pub(crate) fn own_quest_table(&self, stock: &str) -> Option<io::Result<DataFile>> {
        let (file, adapted) = self.quests.as_ref()?.own.get(&fold(stock))?;
        Some(match adapted.as_ref().map(|adapted| &adapted.bytes) {
            Some(Ok(bytes)) => Ok(DataFile::memory(Arc::clone(bytes))),
            Some(Err(reason)) => Err(io::Error::new(ErrorKind::InvalidData, reason.clone())),
            None => self.open_stored(file),
        })
    }

    /// CONV-076 (Q-2357): the 1534 columns a later base's own quest table lacks, null in its `tables/ko/` copy.
    pub(crate) fn own_quest_absent(&self, stock: &str) -> Vec<usize> {
        self.quests
            .as_ref()
            .and_then(|set| set.own.get(&fold(stock))?.1.as_ref())
            .map(|adapted| adapted.absent.clone())
            .unwrap_or_default()
    }

    /// CONV-070: the values, by row key, of a later table's column that 1534 lacks and the spec names (such as
    /// `version::SKELETAL_PLUG` in `Item_Org`), when `set_later` read the table in a layout that has it.
    pub fn later_column(&self, reference: &str, name: &str) -> Option<&BTreeMap<u32, i64>> {
        self.adapted(reference)?.named.get(name).map(|(_, values)| values)
    }

    /// CONV-063: the audio files another file of the same asset ID supersedes. Of the `.mp3`, `.wav` and `.ogg` of
    /// one stem, the one the sound table names (51g §7.2) is converted and the others are superseded. When the
    /// table names none or several: with an `.ogg` among them, the `.ogg` is converted (Q-2326); else none is
    /// superseded, and all fail as CONV-020 says.
    pub(crate) fn superseded(&self) -> &BTreeSet<String> {
        self.superseded.get_or_init(|| {
            let mut stems = BTreeMap::<&str, Vec<&str>>::new();
            for key in self.files.keys() {
                if let Some((stem, "mp3" | "wav" | "ogg")) = key.rsplit_once('.') {
                    stems.entry(stem).or_default().push(key);
                }
            }
            stems.retain(|_, keys| keys.len() > 1);
            if stems.is_empty() {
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
            let mut superseded = BTreeSet::new();
            for keys in stems.into_values() {
                let mut chosen = keys.iter().filter(|key| named.contains(**key));
                let winner = match (chosen.next(), chosen.next()) {
                    (Some(&only), None) => Some(only),
                    _ => keys.iter().copied().find(|key| key.ends_with(".ogg")),
                };
                if let Some(winner) = winner {
                    superseded.extend(keys.into_iter().filter(|&key| key != winner).map(str::to_owned));
                }
            }
            superseded
        })
    }

    /// CONV-070: per table `set_version` or `set_later` rewrote, what the report names: the 1534 columns it lacks,
    /// by name, and the version's own columns no 1534 column takes, by number from 1.
    pub fn adapted_columns(&self) -> BTreeMap<String, AdaptedColumns> {
        self.adapted
            .iter()
            .map(|(key, adapted)| {
                let names = self
                    .stock_name(key)
                    .and_then(|stock| crate::raw_table::column_names(&stock))
                    .or_else(|| crate::raw_table::column_names(key))
                    .unwrap_or_default();
                let absent = adapted
                    .absent
                    .iter()
                    .map(|column| {
                        names
                            .get(*column)
                            .cloned()
                            .unwrap_or_else(|| format!("column {}", column + 1))
                    })
                    .collect();
                let left_out = adapted.left_out.iter().map(|column| column + 1).collect();
                let named = adapted
                    .named
                    .iter()
                    .map(|(name, (column, _))| ((*name).to_owned(), column + 1))
                    .collect();
                (
                    key.clone(),
                    AdaptedColumns {
                        absent,
                        left_out,
                        named,
                    },
                )
            })
            .collect()
    }

    /// The table `set_version` rewrote for `reference` (a stock name reads the client's tail), if any.
    pub(crate) fn adapted(&self, reference: &str) -> Option<&AdaptedTable> {
        self.adapted.get(self.lookup(reference)?.key())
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
        // CONV-010 (Q-2128): repeated separators inside a path collapse, as Windows file functions do; a path that
        // starts with one (a root or a network share) is absolute.
        let absolute = reference.starts_with(['/', '\\']) || reference.contains([':', '\0']);
        let folded = fold(reference);
        let relative = if absolute {
            self.root_spellings
                .iter()
                .flatten()
                .find_map(|root| folded.strip_prefix(root.trim_end_matches('/'))?.strip_prefix('/'))?
        } else {
            &folded
        };
        // CONV-060 (Q-1853): a tailed table is read with the client's tail.
        self.files.get(self.tailed(&relative_key(relative)?).as_ref())
    }

    /// The client's own key of the file `reference` names (a tailed table's stock name read with the client's tail, as
    /// `data/item_org_st.tbl` for `data/item_org_us.tbl`), so reports and the inventory name the file as it is; the
    /// reference as given when no file matches.
    pub(crate) fn key_of(&self, reference: &str) -> String {
        self.lookup(reference)
            .map_or_else(|| reference.to_owned(), |file| file.key().to_owned())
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
        let data = self.open_stored(file)?;
        if extension(file.key()) == Some("dxt") {
            return self.decrypt_texture(file.key(), data);
        }
        if let Some(extension) = extension(file.key())
            && ko_formats::later::EMBEDDING_EXTENSIONS.contains(&extension)
        {
            return self.decrypt_embedded(data);
        }
        Ok(data)
    }

    /// CONV-015: the version 7 texture key, found once in the client's own programs at its root, `Launcher.exe`
    /// first. The programs are read as bytes only (CONV-011's exception), never run or loaded.
    pub(crate) fn texture_key(&self) -> Option<ko_formats::later::TextureKey> {
        *self.texture_key.get_or_init(|| {
            let mut programs: Vec<&ClientFile> =
                self.programs().filter(|file| !file.key().contains('/')).collect();
            programs.sort_by_key(|file| file.key() != TEXTURE_KEY_PROGRAM);
            programs.into_iter().find_map(|file| {
                let bytes = self
                    .read_program(file, TEXTURE_KEY_PROGRAM_BYTES)
                    .ok()
                    .flatten()?;
                ko_formats::later::TextureKey::find(&bytes, &ko_formats::later::TEXTURE_KEY_CHECK)
            })
        })
    }

    #[cfg(test)]
    pub(crate) fn set_texture_key(&self, key: ko_formats::later::TextureKey) {
        self.texture_key
            .set(Some(key))
            .expect("the texture key is set once");
    }

    /// A file that embeds textures (CONV-015, 51a §1.11), with each embedded version 7 texture decrypted when the
    /// client's programs yield the key; otherwise as opened, and its reader reports what it cannot read.
    fn decrypt_embedded(&self, mut data: DataFile) -> io::Result<DataFile> {
        let Some(texture_key) = self.texture_key() else {
            return Ok(data);
        };
        let mut bytes = Vec::new();
        (&mut data)
            .take(ko_formats::textures::dxt::MAX_FILE_BYTES as u64 + 1)
            .read_to_end(&mut bytes)?;
        match ko_formats::later::decrypt_embedded(&bytes, &texture_key) {
            Some(plain) => Ok(DataFile::memory(Arc::from(plain))),
            None => Ok(DataFile::memory(Arc::from(bytes))),
        }
    }

    /// A `.dxt` that is a version 7 texture (51a §1.11) is returned decrypted, as the version 3 texture it hides;
    /// any other file is returned as opened.
    fn decrypt_texture(&self, key: &str, mut data: DataFile) -> io::Result<DataFile> {
        let mut head = Vec::new();
        (&mut data).take(4 + 255 + 4).read_to_end(&mut head)?;
        data.seek(SeekFrom::Start(0))?;
        if !ko_formats::later::is_texture_v7(&head) {
            return Ok(data);
        }
        let texture_key = self.texture_key().ok_or_else(|| {
            io::Error::new(
                ErrorKind::InvalidData,
                format!(
                    "{key}: {}; its key is not in the client's programs: the client's Launcher.exe is needed \
                     (CONV-015)",
                    ko_formats::textures::dxt::ENCRYPTED
                ),
            )
        })?;
        let mut bytes = Vec::new();
        data.take(ko_formats::textures::dxt::MAX_FILE_BYTES as u64 + 1)
            .read_to_end(&mut bytes)?;
        let plain = ko_formats::later::decrypt_texture(&bytes, &texture_key)
            .map_err(|error| io::Error::new(ErrorKind::InvalidData, format!("{key}: {error}")))?;
        Ok(DataFile::memory(Arc::from(plain)))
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

/// CONV-060 (Q-1853), 51g §1.1: the tail a client source is read with, from its `UIs` tables' tails: `_us` if
/// present, else the only tail present, else (with several) `_en`, then no tail, then the first in name order. A
/// client with no `UIs` table keeps the stock tail.
pub fn own_tail(found: &[String]) -> &str {
    let has = |tail: &str| found.iter().any(|found| found == tail);
    match found {
        [] => STOCK_TAIL,
        [only] => only,
        _ if has(STOCK_TAIL) => STOCK_TAIL,
        _ if has("_en") => "_en",
        _ if has("") => "",
        [first, ..] => first,
    }
}

/// The `<name>` of a tailed table's stock name, `data/<name>_us.tbl`.
/// An integer cell's value.
fn integer(cell: &ko_formats::tbl::Cell) -> Option<i64> {
    use ko_formats::tbl::Cell;
    Some(match *cell {
        Cell::I8(value) => value.into(),
        Cell::U8(value) => value.into(),
        Cell::I16(value) => value.into(),
        Cell::U16(value) => value.into(),
        Cell::I32(value) => value.into(),
        Cell::U32(value) => value.into(),
        Cell::I64(value) => value,
        Cell::String(_) | Cell::F32(_) | Cell::F64(_) => return None,
    })
}

fn tailed_stem(key: &str) -> Option<&str> {
    let stem = key
        .strip_prefix("data/")?
        .strip_suffix(".tbl")?
        .strip_suffix(STOCK_TAIL)?;
    (!stem.is_empty() && !stem.contains('/')).then_some(stem)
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
    #[test]
    fn a_version_7_texture_opens_decrypted_and_without_its_key_is_refused() {
        use ko_formats::later::TextureKey;
        let key = TextureKey::derive(b"synthetic texture passphrase");
        let level: Vec<u8> = (0..4 * 2 * 4).map(|i| i as u8).collect();
        let mut v3 = 0i32.to_le_bytes().to_vec();
        v3.extend_from_slice(b"NTF\x03");
        for value in [4u32, 2, 21, 0] {
            v3.extend_from_slice(&value.to_le_bytes());
        }
        v3.extend_from_slice(&level);
        // Encrypt the two 16-byte rows as the client stores them (decryption is its own inverse).
        let mut v7 = v3.clone();
        v7[7] = 7;
        let encrypted = ko_formats::later::decrypt_texture(&v7, &key).unwrap();
        let mut stored = encrypted.clone();
        stored[7] = 7;

        let dir = tempfile_dir("v7");
        fs::create_dir_all(dir.join("UI")).unwrap();
        fs::write(dir.join("UI/plate.dxt"), &stored).unwrap();
        fs::write(dir.join("UI/plain.dxt"), &v3).unwrap();
        let index = ClientIndex::build(&dir).unwrap();
        let mut plain = Vec::new();
        index
            .open("UI\\plain.dxt")
            .unwrap()
            .read_to_end(&mut plain)
            .unwrap();
        assert_eq!(plain, v3, "a version 3 texture opens as stored");
        let error = index.open("UI\\plate.dxt").unwrap_err();
        assert!(error.to_string().contains("CONV-015"), "{error}");

        let index = ClientIndex::build(&dir).unwrap();
        index.set_texture_key(key);
        let mut opened = Vec::new();
        index
            .open("UI\\plate.dxt")
            .unwrap()
            .read_to_end(&mut opened)
            .unwrap();
        assert_eq!(opened, v3, "the hidden version 3 texture");
        fs::remove_dir_all(dir).unwrap();
    }

    fn tempfile_dir(tag: &str) -> PathBuf {
        let dir = env::temp_dir().join(format!("cs-convert-index-{tag}-{}", std::process::id()));
        let _ = fs::remove_dir_all(&dir);
        dir
    }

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

    // CONV-060 (Q-2298): in a later client an untailed table stands in for a tailed one it lacks, under the stock tail
    // and another; where both exist the tailed one is read, and another client never reads a stand-in.
    #[test]
    fn q_2298_a_later_client_s_untailed_table_stands_in() {
        for (tail, quest) in [
            ("_us", "Data/Quest_image_us.tbl"),
            ("_st", "Data/Quest_image_st.tbl"),
        ] {
            let temp = tempfile::tempdir().unwrap();
            files(
                temp.path(),
                &[
                    (&format!("Data/UIs{tail}.tbl"), "uis"),
                    ("Data/Connect_image.tbl", "untailed portraits"),
                    ("Data/Quest_image.tbl", "untailed pictures"),
                    (quest, "tailed pictures"),
                    ("Data/Zones.tbl", "zones"),
                ],
            );
            let mut index = ClientIndex::build(temp.path()).unwrap();
            assert_eq!(index.tail(), tail);
            assert!(index.lookup("data/connect_image_us.tbl").is_none(), "{tail}");
            assert!(index.stand_ins().is_empty());
            assert_eq!(index.stock_name("data/connect_image.tbl"), None);
            index.set_later(crate::version::LaterLayouts::Ko2613);
            assert_eq!(
                read(index.open("data/connect_image_us.tbl").unwrap()),
                "untailed portraits"
            );
            assert_eq!(
                read(index.open("data/quest_image_us.tbl").unwrap()),
                "tailed pictures"
            );
            assert_eq!(index.lookup("data/zones.tbl").unwrap().key(), "data/zones.tbl");
            assert_eq!(
                index.stock_name("data/connect_image.tbl").as_deref(),
                Some("data/connect_image_us.tbl")
            );
            assert_eq!(index.stock_name("data/quest_image.tbl"), None);
            let stand_ins = index.stand_ins();
            assert_eq!(
                stand_ins.get("data/connect_image.tbl").map(String::as_str),
                Some("data/connect_image_us.tbl")
            );
            assert!(!stand_ins.contains_key("data/quest_image.tbl"), "{stand_ins:?}");
            assert!(
                !stand_ins.keys().any(|key| key.ends_with(&format!("{tail}.tbl"))),
                "{stand_ins:?}"
            );
            index.set_version(ClientVersion::Ko1534);
            assert!(index.lookup("data/connect_image_us.tbl").is_none());
        }
    }

    // CONV-060 (Q-1853), 51g §1.1: the tail is the client's own, from its `UIs` tables, with CONV-060's precedence
    // when there are several; a tailed table's stock name reads the file of that tail, and only that one.
    #[test]
    fn conv_060_tailed_tables_read_the_client_s_own_tail() {
        let tails = |found: &[&str]| found.iter().map(|tail| (*tail).to_owned()).collect::<Vec<_>>();
        assert_eq!(own_tail(&tails(&[])), "_us");
        assert_eq!(own_tail(&tails(&["_en"])), "_en");
        assert_eq!(own_tail(&tails(&["_st"])), "_st");
        assert_eq!(own_tail(&tails(&[""])), "");
        assert_eq!(own_tail(&tails(&["_en", "_us"])), "_us");
        assert_eq!(own_tail(&tails(&["", "_ch", "_en"])), "_en");
        assert_eq!(own_tail(&tails(&["", "_ch", "_tw"])), "");
        assert_eq!(own_tail(&tails(&["_ch", "_tw"])), "_ch");

        let temp = tempfile::tempdir().unwrap();
        files(
            temp.path(),
            &[
                ("Data/UIs.tbl", "untailed"),
                ("Data/UIs_ch.tbl", "ch"),
                ("Data/UIs_tw.tbl", "tw"),
                ("Data/Texts_ch.tbl", "texts ch"),
                ("Data/Zones.tbl", "zones"),
                ("UI_us/co_a_us.uif", "layout"),
            ],
        );
        let mut index = ClientIndex::build(temp.path()).unwrap();
        assert_eq!(index.tails_found(), ["", "_ch", "_tw"]);
        assert_eq!(index.tail(), "");
        assert_eq!(read(index.open(r"data\UIs_us.tbl").unwrap()), "untailed");
        assert!(index.lookup("data/texts_us.tbl").is_none());
        assert_eq!(read(index.open("data/zones.tbl").unwrap()), "zones");
        // Only tables in `Data` take the tail.
        assert_eq!(read(index.open("ui_us/co_a_us.uif").unwrap()), "layout");
        assert_eq!(
            index.stock_name("data/uis.tbl").as_deref(),
            Some("data/uis_us.tbl")
        );
        assert_eq!(
            index.tail_report(),
            TailReport {
                tail: String::new(),
                found: vec![String::new(), "_ch".into(), "_tw".into()],
                given: false,
                layouts_unread: BTreeMap::new(),
            }
        );

        index.set_tail("_ch");
        assert_eq!(read(index.open("data/uis_us.tbl").unwrap()), "ch");
        assert_eq!(read(index.open("data/texts_us.tbl").unwrap()), "texts ch");
        assert_eq!(
            index.stock_name("data/texts_ch.tbl").as_deref(),
            Some("data/texts_us.tbl")
        );
        assert_eq!(index.stock_name("data/zones.tbl"), None);
        assert!(index.tail_report().given);
    }

    // CONV-060 (Q-2115): a layout file whose name carries another of the client's tails than the one read is not
    // converted, and the tail report lists it with its tail; a layout of the tail read, or of no tail the client
    // has, converts.
    #[test]
    fn conv_060_layouts_of_another_tail_are_unread() {
        let temp = tempfile::tempdir().unwrap();
        files(
            temp.path(),
            &[
                ("Data/UIs.tbl", "untailed"),
                ("Data/UIs_ch.tbl", "ch"),
                ("Data/UIs_tw.tbl", "tw"),
                ("UI/ka_cmd.uif", "layout"),
                ("UI/ka_cmd_tw.uif", "layout"),
                ("UI_CH/ka_cmd_ch.uif", "layout"),
                ("UI/co_bar_us.uif", "layout"),
            ],
        );
        let mut index = ClientIndex::build(temp.path()).unwrap();
        assert_eq!(index.other_tail("ui/ka_cmd_tw.uif").as_deref(), Some("_tw"));
        assert_eq!(index.other_tail("ui_ch/ka_cmd_ch.uif").as_deref(), Some("_ch"));
        assert_eq!(index.other_tail("ui/ka_cmd.uif"), None);
        assert_eq!(index.other_tail("ui/co_bar_us.uif"), None);
        assert_eq!(index.other_tail("data/uis_ch.tbl"), None);
        assert_eq!(
            index.tail_report().layouts_unread,
            BTreeMap::from([
                ("ui/ka_cmd_tw.uif".to_owned(), "_tw".to_owned()),
                ("ui_ch/ka_cmd_ch.uif".to_owned(), "_ch".to_owned()),
            ])
        );
        index.set_tail("_ch");
        assert_eq!(index.other_tail("ui_ch/ka_cmd_ch.uif"), None);
        assert_eq!(index.other_tail("ui/ka_cmd_tw.uif").as_deref(), Some("_tw"));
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
        // Q-2128: repeated separators inside a path collapse; a leading pair is a network share, never the root.
        assert_eq!(
            index.lookup(r"ui\\Co_Login.uif").unwrap().key(),
            "ui/co_login.uif"
        );
        assert_eq!(
            index.lookup("data//item_org.tbl").unwrap().key(),
            "data/item_org.tbl"
        );
        assert!(index.lookup(r"\\server\Data\Item_Org.tbl").is_none());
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
        // Windows takes `:` in a filename as a stream name (NTFS), so a file named like this exists only where the
        // file system allows it.
        let unnameable = cfg!(not(windows));
        if unnameable {
            files(root, &[("Odd:name", "unnameable")]);
        }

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
        assert_eq!(counts.unnameable_skipped, unnameable.then_some(1));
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
