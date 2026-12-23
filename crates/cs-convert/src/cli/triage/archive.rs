//! CONV-084: a support ZIP read as data only, within bounds. Only the central directory is trusted for what is there;
//! an entry is read when asked for, inflated up to its bound and checked against its CRC. Nothing in it runs, no
//! nested archive is opened, and no entry is written anywhere.

use std::{
    fs::File,
    io::{self, Read, Seek, SeekFrom},
    path::Path,
};

/// The most an entry may hold uncompressed.
pub(crate) const MAX_ENTRY: u64 = 64 * 1024 * 1024;
/// The most entries a ZIP may list.
pub(crate) const MAX_ENTRIES: usize = 100_000;
/// The most a ZIP's entries may hold uncompressed, together.
pub(crate) const MAX_TOTAL: u64 = 2 * 1024 * 1024 * 1024;

/// Extensions of archives, which are listed and never opened.
const ARCHIVES: [&str; 12] = [
    "zip", "rar", "7z", "gz", "tgz", "tar", "bz2", "xz", "cab", "jar", "zst", "lzh",
];

const END_OF_DIRECTORY: u32 = 0x0605_4b50;
const DIRECTORY_ENTRY: u32 = 0x0201_4b50;
const LOCAL_HEADER: u32 = 0x0403_4b50;

/// One entry of the central directory.
#[derive(Clone, Debug)]
pub(crate) struct Entry {
    pub(crate) name: String,
    method: u16,
    flags: u16,
    crc: u32,
    compressed: u64,
    pub(crate) size: u64,
    /// The host system the entry was made on (the high byte of "version made by") and its external attributes.
    made_on: u8,
    external: u32,
    offset: u64,
}

impl Entry {
    /// Why the entry is refused, when it is: an absolute or `..` path, a link, over [`MAX_ENTRY`], encrypted, or
    /// compressed in a way this reader does not read.
    pub(crate) fn refusal(&self) -> Option<String> {
        let name = &self.name;
        if name.starts_with(['/', '\\']) || name.contains(':') {
            return Some("an absolute path".into());
        }
        if name.split(['/', '\\']).any(|part| part == "..") {
            return Some("a `..` path".into());
        }
        // A link made on a Unix host: the file type in the high half of the external attributes.
        if self.made_on == 3 && (self.external >> 16) & 0o170_000 == 0o120_000 {
            return Some("a link".into());
        }
        if self.size > MAX_ENTRY {
            return Some(format!("over 64 MB uncompressed ({} bytes)", self.size));
        }
        if self.flags & 1 != 0 {
            return Some("encrypted".into());
        }
        if !matches!(self.method, 0 | 8) {
            return Some(format!("compression method {} is not read", self.method));
        }
        None
    }

    /// Whether the entry is an archive by its name: listed, never opened.
    pub(crate) fn is_archive(&self) -> bool {
        self.name
            .rsplit_once('.')
            .is_some_and(|(_, extension)| ARCHIVES.contains(&extension.to_ascii_lowercase().as_str()))
    }
}

/// A support ZIP: its file and its central directory.
pub(crate) struct Archive {
    file: File,
    length: u64,
    pub(crate) entries: Vec<Entry>,
}

impl Archive {
    /// Reads the central directory of the ZIP at `path`. An error is the reason the whole ZIP is refused.
    pub(crate) fn open(path: &Path) -> Result<Self, String> {
        let mut file = File::open(path).map_err(|error| error.to_string())?;
        let length = file.metadata().map_err(|error| error.to_string())?.len();
        let tail_length = length.min(22 + 65_535);
        let mut tail = vec![0; usize::try_from(tail_length).map_err(|_| "too large")?];
        file.seek(SeekFrom::Start(length - tail_length))
            .and_then(|_| file.read_exact(&mut tail))
            .map_err(|error| error.to_string())?;
        let end = (0..tail.len().saturating_sub(21))
            .rev()
            .find(|&at| u32_at(&tail, at) == Some(END_OF_DIRECTORY))
            .ok_or("not a ZIP: no end of central directory")?;
        let record = &tail[end..];
        let field16 = |at| u16_at(record, at).ok_or("truncated end of central directory");
        let field32 = |at| u32_at(record, at).ok_or("truncated end of central directory");
        if field16(4)? != 0 || field16(6)? != 0 {
            return Err("a ZIP split over several files is not read".into());
        }
        let count = field16(10)?;
        let (size, start) = (field32(12)?, field32(16)?);
        if count == u16::MAX || size == u32::MAX || start == u32::MAX {
            return Err("a ZIP64 archive is not read".into());
        }
        let count = usize::from(count);
        if count > MAX_ENTRIES {
            return Err(format!("over {MAX_ENTRIES} entries ({count})"));
        }
        if u64::from(start) + u64::from(size) > length {
            return Err("the central directory lies outside the file".into());
        }
        let mut directory = vec![0; size as usize];
        file.seek(SeekFrom::Start(u64::from(start)))
            .and_then(|_| file.read_exact(&mut directory))
            .map_err(|error| error.to_string())?;
        let mut entries = Vec::with_capacity(count);
        let mut at = 0;
        for _ in 0..count {
            let field16 = |offset| u16_at(&directory, at + offset).ok_or("truncated central directory");
            let field32 = |offset| u32_at(&directory, at + offset).ok_or("truncated central directory");
            if field32(0)? != DIRECTORY_ENTRY {
                return Err("a damaged central directory".into());
            }
            let (name_length, extra, comment) = (
                usize::from(field16(28)?),
                usize::from(field16(30)?),
                usize::from(field16(32)?),
            );
            let name = directory
                .get(at + 46..at + 46 + name_length)
                .ok_or("truncated central directory")?;
            entries.push(Entry {
                name: String::from_utf8_lossy(name).into_owned(),
                method: field16(10)?,
                flags: field16(8)?,
                crc: field32(16)?,
                compressed: u64::from(field32(20)?),
                size: u64::from(field32(24)?),
                made_on: (field16(4)? >> 8) as u8,
                external: field32(38)?,
                offset: u64::from(field32(42)?),
            });
            at += 46 + name_length + extra + comment;
        }
        let total: u64 = entries.iter().map(|entry| entry.size).sum();
        if total > MAX_TOTAL {
            return Err(format!("over 2 GB uncompressed ({total} bytes)"));
        }
        Ok(Self {
            file,
            length,
            entries,
        })
    }

    /// The entry named `name`, when there is one.
    pub(crate) fn entry(&self, name: &str) -> Option<&Entry> {
        self.entries.iter().find(|entry| entry.name == name)
    }

    /// The bytes of `entry`, inflated within its bound and checked against its CRC. A refused or nested entry is never
    /// read.
    pub(crate) fn read(&mut self, entry: &Entry) -> Result<Vec<u8>, String> {
        if let Some(refusal) = entry.refusal() {
            return Err(refusal);
        }
        if entry.is_archive() {
            return Err("a nested archive: listed, never opened".into());
        }
        let mut header = [0; 30];
        self.file
            .seek(SeekFrom::Start(entry.offset))
            .and_then(|_| self.file.read_exact(&mut header))
            .map_err(|error| format!("{}: {error}", entry.name))?;
        if u32_at(&header, 0) != Some(LOCAL_HEADER) {
            return Err(format!("{}: no local header", entry.name));
        }
        let skip = u64::from(u16_at(&header, 26).unwrap_or(0)) + u64::from(u16_at(&header, 28).unwrap_or(0));
        let data = entry.offset + 30 + skip;
        if data + entry.compressed > self.length {
            return Err(format!("{}: its data lies outside the file", entry.name));
        }
        self.file
            .seek(SeekFrom::Start(data))
            .map_err(|error| format!("{}: {error}", entry.name))?;
        let stored = (&mut self.file).take(entry.compressed);
        let mut bytes = Vec::new();
        let read = if entry.method == 8 {
            flate2::read::DeflateDecoder::new(stored)
                .take(MAX_ENTRY + 1)
                .read_to_end(&mut bytes)
        } else {
            stored.take(MAX_ENTRY + 1).read_to_end(&mut bytes)
        };
        read.map_err(|error: io::Error| format!("{}: {error}", entry.name))?;
        if bytes.len() as u64 > MAX_ENTRY {
            return Err("over 64 MB uncompressed".into());
        }
        if bytes.len() as u64 != entry.size || crc32fast::hash(&bytes) != entry.crc {
            return Err(format!(
                "{}: damaged (its size or CRC does not match)",
                entry.name
            ));
        }
        Ok(bytes)
    }
}

fn u16_at(bytes: &[u8], at: usize) -> Option<u16> {
    Some(u16::from_le_bytes(bytes.get(at..at + 2)?.try_into().ok()?))
}

fn u32_at(bytes: &[u8], at: usize) -> Option<u32> {
    Some(u32::from_le_bytes(bytes.get(at..at + 4)?.try_into().ok()?))
}
