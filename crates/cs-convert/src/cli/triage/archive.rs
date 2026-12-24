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

#[cfg(test)]
mod tests {
    use super::*;

    fn entry(name: &str, made_on: u8, mode: u32) -> Entry {
        Entry {
            name: name.into(),
            method: 8,
            flags: 0,
            crc: 0,
            compressed: 0,
            size: 0,
            made_on,
            external: mode << 16,
            offset: 0,
        }
    }

    /// A ZIP of a central directory alone, its entries (name, uncompressed size) stored with no data.
    fn directory_only(entries: &[(&str, u32)]) -> Vec<u8> {
        let mut directory = Vec::new();
        for (name, size) in entries {
            directory.extend(DIRECTORY_ENTRY.to_le_bytes());
            directory.extend([20, 3, 20, 0, 0, 0, 0, 0, 0, 0, 0, 0]);
            directory.extend(0_u32.to_le_bytes());
            directory.extend(0_u32.to_le_bytes());
            directory.extend(size.to_le_bytes());
            directory.extend((name.len() as u16).to_le_bytes());
            directory.extend([0; 8]);
            directory.extend((0o100_644_u32 << 16).to_le_bytes());
            directory.extend(0_u32.to_le_bytes());
            directory.extend(name.as_bytes());
        }
        let mut out = directory.clone();
        out.extend(END_OF_DIRECTORY.to_le_bytes());
        out.extend([0; 4]);
        out.extend((entries.len() as u16).to_le_bytes());
        out.extend((entries.len() as u16).to_le_bytes());
        out.extend((directory.len() as u32).to_le_bytes());
        out.extend(0_u32.to_le_bytes());
        out.extend([0; 2]);
        out
    }

    /// CONV-084: an absolute path is refused with a drive or a leading slash alone, and a link only when it was made
    /// on a Unix host with the link file type.
    #[test]
    fn conv_084_absolute_paths_and_links_are_refused() {
        for name in ["/etc/passwd", "\\windows", "C:data"] {
            assert_eq!(
                entry(name, 0, 0).refusal().as_deref(),
                Some("an absolute path"),
                "{name}"
            );
        }
        assert_eq!(
            entry("files/link", 3, 0o120_777).refusal().as_deref(),
            Some("a link")
        );
        assert_eq!(entry("files/plain", 3, 0o100_644).refusal(), None);
        assert_eq!(entry("files/directory", 3, 0o040_755).refusal(), None);
        assert_eq!(entry("files/dos", 0, 0o120_777).refusal(), None);
    }

    /// CONV-084: the bounds are 64 MiB an entry and 2 GiB together. An entry of 1.5 MiB is read, and so is a ZIP of
    /// 24 entries of 63 MiB (1.48 GiB); 33 of them (2.03 GiB) are refused.
    #[test]
    fn conv_084_the_size_bounds_are_64_mib_and_2_gib() {
        assert_eq!((MAX_ENTRY, MAX_TOTAL), (64 << 20, 2 << 30));
        let mut middling = entry("files/middling.bin", 3, 0o100_644);
        middling.size = 3 << 19;
        assert_eq!(middling.refusal(), None);
        let temp = tempfile::tempdir().unwrap();
        let path = temp.path().join("big.zip");
        let names: Vec<String> = (0..33).map(|index| format!("files/{index}.bin")).collect();
        let entries: Vec<(&str, u32)> = names.iter().map(|name| (name.as_str(), 63 << 20)).collect();
        std::fs::write(&path, directory_only(&entries[..24])).unwrap();
        let zip = Archive::open(&path).unwrap();
        assert!(zip.entries.iter().all(|entry| entry.refusal().is_none()));
        std::fs::write(&path, directory_only(&entries)).unwrap();
        let error = Archive::open(&path).err().unwrap();
        assert!(error.starts_with("over 2 GB uncompressed"), "{error}");
        // 32 entries of 64 MiB are exactly 2 GiB, which is still read.
        let names: Vec<String> = (0..32).map(|index| format!("files/{index}.bin")).collect();
        let entries: Vec<(&str, u32)> = names.iter().map(|name| (name.as_str(), 64 << 20)).collect();
        std::fs::write(&path, directory_only(&entries)).unwrap();
        let zip = Archive::open(&path).unwrap();
        assert!(zip.entries.iter().all(|entry| entry.refusal().is_none()));
        let mut exact = entry("files/exact.bin", 3, 0o100_644);
        exact.size = MAX_ENTRY;
        assert_eq!(exact.refusal(), None);
        exact.size += 1;
        assert!(exact.refusal().unwrap().starts_with("over 64 MB"));
    }

    /// One entry written in full: its local header (with `local_extra` bytes of extra field), its data, and its
    /// central-directory record (with `central_extra` bytes of extra field and a comment).
    struct Raw {
        name: String,
        method: u16,
        stored: Vec<u8>,
        size: u32,
        crc: u32,
        mode: u32,
        local_extra: usize,
        central_extra: usize,
    }

    fn raw(name: &str, data: &[u8]) -> Raw {
        Raw {
            name: name.into(),
            method: 0,
            stored: data.to_vec(),
            size: data.len() as u32,
            crc: crc32fast::hash(data),
            mode: 0o100_644,
            local_extra: 0,
            central_extra: 0,
        }
    }

    fn deflated(name: &str, data: &[u8]) -> Raw {
        use std::io::Write;
        let mut encoder = flate2::write::DeflateEncoder::new(Vec::new(), flate2::Compression::fast());
        encoder.write_all(data).unwrap();
        Raw {
            name: name.into(),
            method: 8,
            stored: encoder.finish().unwrap(),
            size: data.len() as u32,
            crc: crc32fast::hash(data),
            mode: 0o100_644,
            local_extra: 0,
            central_extra: 0,
        }
    }

    fn build(entries: &[Raw]) -> Vec<u8> {
        let (mut out, mut directory) = (Vec::new(), Vec::new());
        for entry in entries {
            let offset = out.len() as u32;
            out.extend(LOCAL_HEADER.to_le_bytes());
            out.extend([20, 0, 0, 0]);
            out.extend(entry.method.to_le_bytes());
            out.extend([0; 4]);
            out.extend(entry.crc.to_le_bytes());
            out.extend((entry.stored.len() as u32).to_le_bytes());
            out.extend(entry.size.to_le_bytes());
            out.extend((entry.name.len() as u16).to_le_bytes());
            out.extend((entry.local_extra as u16).to_le_bytes());
            out.extend(entry.name.as_bytes());
            out.extend(vec![0xEE; entry.local_extra]);
            out.extend(&entry.stored);
            directory.extend(DIRECTORY_ENTRY.to_le_bytes());
            directory.extend([20, 3, 20, 0, 0, 0]);
            directory.extend(entry.method.to_le_bytes());
            directory.extend([0; 4]);
            directory.extend(entry.crc.to_le_bytes());
            directory.extend((entry.stored.len() as u32).to_le_bytes());
            directory.extend(entry.size.to_le_bytes());
            directory.extend((entry.name.len() as u16).to_le_bytes());
            directory.extend((entry.central_extra as u16).to_le_bytes());
            directory.extend(3_u16.to_le_bytes());
            directory.extend([0; 4]);
            directory.extend((entry.mode << 16).to_le_bytes());
            directory.extend(offset.to_le_bytes());
            directory.extend(entry.name.as_bytes());
            directory.extend(vec![0xDD; entry.central_extra]);
            directory.extend(b"why");
        }
        let start = out.len() as u32;
        out.extend(&directory);
        out.extend(end_record(entries.len() as u16, directory.len() as u32, start));
        out
    }

    fn end_record(count: u16, size: u32, start: u32) -> Vec<u8> {
        let mut out = END_OF_DIRECTORY.to_le_bytes().to_vec();
        out.extend([0; 4]);
        out.extend(count.to_le_bytes());
        out.extend(count.to_le_bytes());
        out.extend(size.to_le_bytes());
        out.extend(start.to_le_bytes());
        out.extend([0; 2]);
        out
    }

    fn opened(bytes: &[u8]) -> (tempfile::TempDir, Result<Archive, String>) {
        let temp = tempfile::tempdir().unwrap();
        let path = temp.path().join("support.zip");
        std::fs::write(&path, bytes).unwrap();
        let archive = Archive::open(&path);
        (temp, archive)
    }

    fn read_one(raw: Raw) -> Result<Vec<u8>, String> {
        let (_temp, archive) = opened(&build(&[raw]));
        let mut archive = archive.unwrap();
        let entry = archive.entries[0].clone();
        archive.read(&entry)
    }

    /// CONV-084: the end record is looked for in the last 64 KiB and 22 bytes only, so a ZIP with more after it is not
    /// read; a split ZIP or a ZIP64 is refused by any one of their markers; and the central directory must lie inside
    /// the file, though it may end at its very end.
    #[test]
    fn conv_084_the_end_record_is_checked_field_by_field() {
        let good = build(&[raw("files/a.txt", b"alpha")]);
        let mut trailing = good.clone();
        trailing.extend(vec![0; 70_000]);
        let error = opened(&trailing).1.err().unwrap();
        assert!(error.starts_with("not a ZIP"), "{error}");
        let end = good.len() - 22;
        let patched = |offset: usize, bytes: &[u8]| {
            let mut patched = good.clone();
            patched[end + offset..end + offset + bytes.len()].copy_from_slice(bytes);
            opened(&patched).1.err().unwrap()
        };
        assert!(patched(4, &[1, 0]).starts_with("a ZIP split"));
        assert!(patched(6, &[1, 0]).starts_with("a ZIP split"));
        assert!(patched(10, &[0xFF, 0xFF]).starts_with("a ZIP64"));
        assert!(patched(12, &[0xFF; 4]).starts_with("a ZIP64"));
        assert!(patched(16, &[0xFF; 4]).starts_with("a ZIP64"));
        let length = good.len() as u32;
        let start = u32::from_le_bytes(good[end + 16..end + 20].try_into().unwrap());
        let error = patched(12, &(length - start + 1).to_le_bytes());
        assert!(error.starts_with("the central directory lies outside"), "{error}");
        // A directory of no entries that is the end record itself ends where the file does.
        let archive = opened(&end_record(0, 22, 0)).1.unwrap();
        assert!(archive.entries.is_empty());
    }

    /// CONV-084: entries are walked past their extra fields and comments, and a Unix entry's host and mode come from
    /// "version made by" and the external attributes.
    #[test]
    fn conv_084_the_directory_walk_skips_extras_and_reads_the_host() {
        let mut first = raw("files/first.txt", b"one");
        first.central_extra = 9;
        let mut link = raw("files/link", b"target");
        link.mode = 0o120_777;
        let (_temp, archive) = opened(&build(&[first, link]));
        let archive = archive.unwrap();
        let names: Vec<&str> = archive.entries.iter().map(|entry| entry.name.as_str()).collect();
        assert_eq!(names, ["files/first.txt", "files/link"]);
        assert_eq!(archive.entries[0].refusal(), None);
        assert_eq!(archive.entries[1].refusal().as_deref(), Some("a link"));
        assert!(archive.entries.iter().all(|entry| entry.made_on == 3));
    }

    /// CONV-084: an entry's data starts after its local name and extra field; it must lie inside the file, though it
    /// may end at its very end; a nested archive is never read; and a wrong CRC alone is damage.
    #[test]
    fn conv_084_an_entry_is_read_from_its_own_data() {
        let mut extra = raw("files/extra.txt", b"payload");
        extra.local_extra = 6;
        assert_eq!(read_one(extra).unwrap(), b"payload");
        assert_eq!(
            read_one(deflated("files/deflated.txt", b"payload payload")).unwrap(),
            b"payload payload"
        );
        let error = read_one(raw("files/inner.zip", b"PK")).err().unwrap();
        assert!(error.starts_with("a nested archive"), "{error}");
        let mut crc = raw("files/crc.txt", b"payload");
        crc.crc ^= 1;
        assert!(read_one(crc).err().unwrap().contains("damaged"));
        let mut long = raw("files/long.txt", b"payload");
        long.size += 1;
        assert!(read_one(long).err().unwrap().contains("damaged"));

        // A ZIP whose one entry's data is its own end record, the last 22 bytes of the file.
        let end = |directory: usize| end_record(1, directory as u32, 0);
        let header_at = |directory: &[u8]| directory.len() as u32;
        let record = |crc: u32, compressed: u32, offset: u32| {
            let mut directory = DIRECTORY_ENTRY.to_le_bytes().to_vec();
            directory.extend([20, 3, 20, 0, 0, 0, 0, 0, 0, 0, 0, 0]);
            directory.extend(crc.to_le_bytes());
            directory.extend(compressed.to_le_bytes());
            directory.extend(22_u32.to_le_bytes());
            directory.extend(1_u16.to_le_bytes());
            directory.extend([0; 8]);
            directory.extend((0o100_644_u32 << 16).to_le_bytes());
            directory.extend(offset.to_le_bytes());
            directory.push(b'x');
            directory
        };
        let size = record(0, 0, 0).len();
        let tail = end(size);
        let crc = crc32fast::hash(&tail);
        let file = |compressed: u32| {
            let directory = record(crc, compressed, size as u32);
            let mut out = directory.clone();
            assert_eq!(header_at(&directory), size as u32);
            out.extend(LOCAL_HEADER.to_le_bytes());
            out.extend([20, 0, 0, 0, 0, 0, 0, 0, 0, 0]);
            out.extend(crc.to_le_bytes());
            out.extend(compressed.to_le_bytes());
            out.extend(22_u32.to_le_bytes());
            out.extend(1_u16.to_le_bytes());
            out.extend(0_u16.to_le_bytes());
            out.push(b'x');
            out.extend(&tail);
            out
        };
        let read = |bytes: Vec<u8>| {
            let (_temp, archive) = opened(&bytes);
            let mut archive = archive.unwrap();
            let entry = archive.entries[0].clone();
            archive.read(&entry)
        };
        assert_eq!(read(file(22)).unwrap(), tail);
        let error = read(file(23)).err().unwrap();
        assert!(error.contains("lies outside the file"), "{error}");
    }

    /// CONV-084: an entry is inflated to 64 MiB at most. One of exactly 64 MiB is read; one, stored or deflated, that
    /// gives a byte more than its declared 64 MiB is refused as over the bound, not as damage.
    #[test]
    fn conv_084_an_entry_is_inflated_to_its_bound() {
        let exact = vec![0_u8; MAX_ENTRY as usize];
        assert_eq!(
            read_one(raw("files/exact.bin", &exact)).unwrap().len(),
            exact.len()
        );
        let over = vec![0_u8; MAX_ENTRY as usize + 1];
        for mut entry in [deflated("files/over.bin", &over), raw("files/over.bin", &over)] {
            entry.size = MAX_ENTRY as u32;
            let error = read_one(entry).err().unwrap();
            assert!(error.starts_with("over 64 MB"), "{error}");
        }
    }
}
