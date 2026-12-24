//! 8 KB data file pages: locating them in the backup's data streams and reading their 96-byte header.
//!
//! A full backup copies the allocated extents of each data file. In the `MQDA` stream, after zero padding up to the
//! next 512-byte boundary of the file, the pages follow one another, each self-identified by the file and page
//! number in its header. Pages of an allocated extent that were never formatted are written as zeros and are skipped.
//!
//! Header fields (offsets in bytes): header version 0 (always 1), page type 1, level 3, flag bits 4, index id 6,
//! previous page 8 (page 4 bytes, file 2), fixed record length 14, next page 16, slot count 22, object id 24,
//! free byte count 28, free data offset 30, page id 32 (page 4 bytes, file 2 at 36), torn bits 60. The slot array
//! grows backwards from the end of the page, two bytes per slot.
//!
//! From SQL Server 2005 on, the object id and index id fields name the page's allocation unit rather than its table:
//! the allocation unit id is the index id field shifted left by 48 bits, ORed with the object id field shifted left
//! by 16 (Paul Randal's write-up, see the README). The torn-bits field holds either the torn-page bits (flag bit
//! 0x100) or a page checksum (flag bit 0x200).

use std::collections::HashMap;

use crate::{
    error::{Error, Result},
    mtf::DataStream,
    source::Source,
};

pub(crate) const PAGE_SIZE: usize = 8192;
pub(crate) const HEADER_SIZE: usize = 96;
const SECTOR: usize = 512;
/// Flag bit: torn-page detection has replaced two bits at the end of each 512-byte sector.
const FLAG_TORN_BITS: u16 = 0x100;
/// Flag bit: the torn-bits field holds a page checksum.
const FLAG_CHECKSUM: u16 = 0x200;

/// The page types SQL Server's published page anatomy names (see the README): a block whose header names another
/// type is not a page (SVD-143).
const KNOWN_KINDS: [u8; 16] = [1, 2, 3, 4, 7, 8, 9, 10, 11, 13, 15, 16, 17, 18, 19, 20];
/// Pages per extent: a full backup copies whole extents, so a page keeps its place within its extent.
const EXTENT_PAGES: u64 = 8;

/// Page types this reader names.
pub(crate) mod kind {
    pub const DATA: u8 = 1;
    pub const TEXT_MIX: u8 = 3;
    pub const TEXT_TREE: u8 = 4;
    pub const IAM: u8 = 10;
    pub const PFS: u8 = 11;
    pub const BOOT: u8 = 13;
}

/// A page address: file id and page number in that file.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, PartialOrd, Ord)]
pub struct PageId {
    pub file: u16,
    pub page: u32,
}

impl PageId {
    pub(crate) const NULL: PageId = PageId { file: 0, page: 0 };

    /// Reads a 6-byte page pointer: page (4 bytes) then file (2 bytes).
    pub(crate) fn from_bytes(bytes: &[u8]) -> Self {
        PageId {
            page: u32::from_le_bytes([bytes[0], bytes[1], bytes[2], bytes[3]]),
            file: u16::from_le_bytes([bytes[4], bytes[5]]),
        }
    }

    pub(crate) fn is_null(self) -> bool {
        self.page == 0 && self.file == 0
    }
}

impl std::fmt::Display for PageId {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        write!(f, "({}:{})", self.file, self.page)
    }
}

/// One page's bytes, torn bits restored.
pub(crate) struct Page {
    pub id: PageId,
    bytes: Box<[u8]>,
}

pub(crate) fn le16(bytes: &[u8], at: usize) -> u16 {
    u16::from_le_bytes([bytes[at], bytes[at + 1]])
}

pub(crate) fn le32(bytes: &[u8], at: usize) -> u32 {
    u32::from_le_bytes([bytes[at], bytes[at + 1], bytes[at + 2], bytes[at + 3]])
}

/// The allocation unit id a page header names (SQL Server 2005 and later): index id field << 48 | object id field
/// << 16.
pub(crate) fn header_allocation_unit(header: &[u8]) -> u64 {
    (u64::from(le16(header, 6)) << 48) | (u64::from(le32(header, 24)) << 16)
}

/// Whether a page header says the page carries a checksum in its torn-bits field.
pub(crate) fn header_has_checksum(header: &[u8]) -> bool {
    le16(header, 4) & FLAG_CHECKSUM != 0
}

impl Page {
    pub fn bytes(&self) -> &[u8] {
        &self.bytes
    }
    pub fn kind(&self) -> u8 {
        self.bytes[1]
    }
    pub fn level(&self) -> u8 {
        self.bytes[3]
    }
    pub fn prev(&self) -> PageId {
        PageId::from_bytes(&self.bytes[8..14])
    }
    pub fn next(&self) -> PageId {
        PageId::from_bytes(&self.bytes[16..22])
    }
    pub fn slot_count(&self) -> usize {
        usize::from(le16(&self.bytes, 22))
    }
    /// The allocation unit the header names (meaningful from SQL Server 2005 on).
    pub fn allocation_unit(&self) -> u64 {
        header_allocation_unit(&self.bytes)
    }
    /// Whether the page carries a checksum, which this reader cannot verify (see the README).
    pub fn has_checksum(&self) -> bool {
        header_has_checksum(&self.bytes)
    }

    /// The byte offset of slot `slot`'s record, or `None` for an empty slot (offset 0).
    pub fn slot(&self, slot: usize) -> Result<Option<usize>> {
        let at = PAGE_SIZE - 2 - 2 * slot;
        let offset = usize::from(le16(&self.bytes, at));
        if offset == 0 {
            return Ok(None);
        }
        if offset < HEADER_SIZE || offset >= self.record_limit() {
            return Err(Error::malformed(format!(
                "page {}: slot {slot} offset {offset} out of range",
                self.id
            )));
        }
        Ok(Some(offset))
    }

    /// The first byte of the slot array: records end before it.
    pub fn record_limit(&self) -> usize {
        PAGE_SIZE - 2 * self.slot_count()
    }

    pub(crate) fn from_raw(id: PageId, mut bytes: Box<[u8]>) -> Result<Self> {
        if bytes[0] != 1 {
            return Err(Error::unsupported(format!(
                "page {id}: header version {}",
                bytes[0]
            )));
        }
        let own = PageId {
            page: le32(&bytes, 32),
            file: le16(&bytes, 36),
        };
        if own != id {
            return Err(Error::malformed(format!(
                "page {id} holds the header of page {own}"
            )));
        }
        if le16(&bytes, 4) & FLAG_TORN_BITS != 0 {
            // Torn-page detection overwrote the low two bits of the last byte of sectors 1 to 15 with a pattern;
            // the original bits are kept in the header's torn-bits word, two bits per sector (sector n at bit 2n).
            let torn = le32(&bytes, 60);
            for sector in 1..PAGE_SIZE / SECTOR {
                let at = SECTOR * sector + SECTOR - 1;
                bytes[at] = (bytes[at] & !3) | ((torn >> (2 * sector)) & 3) as u8;
            }
        }
        let page = Page { id, bytes };
        if 2 * page.slot_count() > PAGE_SIZE - HEADER_SIZE {
            return Err(Error::malformed(format!(
                "page {id}: slot count {}",
                page.slot_count()
            )));
        }
        Ok(page)
    }
}

fn missing(id: PageId) -> Error {
    Error::malformed(format!(
        "page {id} is not in the backup (a damaged backup, or one file of a backup striped over several files)"
    ))
}

/// Where a page lives in the backup.
#[derive(Clone, Copy)]
struct Location {
    stream: usize,
    offset: u64,
}

/// Every page of the backup, by id.
pub(crate) struct PageStore {
    source: Source,
    streams: Vec<DataStream>,
    index: HashMap<PageId, Location>,
    /// Pages written as all zeros (never formatted), counted for diagnostics.
    pub empty_pages: usize,
    /// The file offsets of the 8 KB blocks of the data streams that failed the page checks: skipped, never read.
    pub skipped_blocks: Vec<u64>,
}

impl PageStore {
    pub fn build(source: Source, streams: Vec<DataStream>) -> Result<Self> {
        let mut index = HashMap::new();
        let mut empty_pages = 0;
        let mut skipped_blocks = Vec::new();
        for (stream_index, stream) in streams.iter().enumerate() {
            let start = stream.start().unwrap_or(0);
            let pad = (SECTOR as u64 - start % SECTOR as u64) % SECTOR as u64;
            let total = stream.len();
            if pad > total {
                return Err(Error::malformed("data stream shorter than its alignment padding"));
            }
            let mut padding = vec![0u8; pad as usize];
            stream.read_at(&source, 0, &mut padding)?;
            if padding.iter().any(|&b| b != 0) {
                return Err(Error::unsupported(
                    "data stream does not start with zero padding to a 512-byte boundary",
                ));
            }
            let body = total - pad;
            if !body.is_multiple_of(PAGE_SIZE as u64) {
                return Err(Error::unsupported(format!(
                    "data stream of {body} bytes is not a whole number of 8 KB pages \
                     (a compressed or encrypted backup, or an unknown layout)"
                )));
            }
            let mut header = [0u8; HEADER_SIZE];
            for n in 0..body / PAGE_SIZE as u64 {
                let offset = pad + n * PAGE_SIZE as u64;
                stream.read_at(&source, offset, &mut header)?;
                if header.iter().all(|&b| b == 0) {
                    let mut page = vec![0u8; PAGE_SIZE];
                    stream.read_at(&source, offset, &mut page)?;
                    if page.iter().all(|&b| b == 0) {
                        empty_pages += 1;
                        continue;
                    }
                }
                let id = PageId {
                    page: le32(&header, 32),
                    file: le16(&header, 36),
                };
                // SVD-143 (Q-1830): a block that is not a page (wrong header version, a page type no published
                // source names, or a page id out of its place in its extent) is skipped and counted, never read.
                if header[0] != 1
                    || !KNOWN_KINDS.contains(&header[1])
                    || u64::from(id.page) % EXTENT_PAGES != n % EXTENT_PAGES
                {
                    skipped_blocks.push(stream.file_offset(offset));
                    continue;
                }
                let location = Location {
                    stream: stream_index,
                    offset,
                };
                // A later data stream may copy pages again (SQL Server 2019 and 2022 repeat the data file's first
                // 16 pages after the rest); its copy is the later one and replaces the earlier. Within one stream
                // each page appears once.
                if let Some(earlier) = index.insert(id, location)
                    && earlier.stream == stream_index
                {
                    return Err(Error::malformed(format!(
                        "page {id} appears twice in one data stream of the backup"
                    )));
                }
            }
        }
        Ok(Self {
            source,
            streams,
            index,
            empty_pages,
            skipped_blocks,
        })
    }

    /// Whether the backup holds page `id`.
    pub fn contains(&self, id: PageId) -> bool {
        self.index.contains_key(&id)
    }

    pub fn page_count(&self) -> usize {
        self.index.len()
    }

    /// All page ids, sorted.
    pub fn ids(&self) -> Vec<PageId> {
        let mut ids: Vec<_> = self.index.keys().copied().collect();
        ids.sort();
        ids
    }

    pub fn page(&self, id: PageId) -> Result<Page> {
        let location = self.index.get(&id).ok_or_else(|| missing(id))?;
        let mut bytes = vec![0u8; PAGE_SIZE].into_boxed_slice();
        self.streams[location.stream].read_at(&self.source, location.offset, &mut bytes)?;
        Page::from_raw(id, bytes)
    }

    /// Reads a page's header bytes only (for scans over every page).
    pub fn header(&self, id: PageId) -> Result<[u8; HEADER_SIZE]> {
        let location = self.index.get(&id).ok_or_else(|| missing(id))?;
        let mut header = [0u8; HEADER_SIZE];
        self.streams[location.stream].read_at(&self.source, location.offset, &mut header)?;
        Ok(header)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::{
        ErrorKind,
        fixture::{PageSpec, pid},
        mtf::Segment,
    };

    fn raw(spec: &PageSpec) -> Result<Page> {
        Page::from_raw(spec.id, spec.build().into_boxed_slice())
    }

    #[test]
    fn a_page_id_is_null_only_with_file_and_page_zero() {
        assert!(PageId::NULL.is_null());
        assert!(!PageId { file: 1, page: 0 }.is_null());
        assert!(!PageId { file: 0, page: 5 }.is_null());
    }

    #[test]
    fn reads_the_header_fields() {
        let mut spec = PageSpec::new(pid(12), 2, 77, 1);
        spec.level = 2;
        spec.records = vec![
            Some(vec![0x10, 0, 4, 0, 0, 0]),
            None,
            Some(vec![0x10, 0, 4, 0, 0, 0]),
        ];
        let page = raw(&spec).unwrap();
        assert_eq!((page.kind(), page.level(), page.slot_count()), (2, 2, 3));
        assert_eq!(page.record_limit(), 8186);
        assert!(!page.has_checksum());
        assert!(!header_has_checksum(page.bytes()));
        assert_eq!(page.slot(1).unwrap(), None);
        spec.checksum = true;
        let page = raw(&spec).unwrap();
        assert!(page.has_checksum());
    }

    #[test]
    fn restores_the_bits_a_torn_page_check_moved() {
        let mut spec = PageSpec::new(pid(16), 1, 77, 0);
        spec.records = vec![Some((0..8000u32).map(|i| (i * 7 % 256) as u8).collect())];
        let whole = spec.build();
        spec.torn = true;
        let torn = spec.build();
        assert_ne!(torn[96..], whole[96..], "the fixture moves the bits");
        let page = Page::from_raw(spec.id, torn.into_boxed_slice()).unwrap();
        assert_eq!(page.bytes()[96..], whole[96..]);
    }

    #[test]
    fn checks_the_slot_count_against_the_page() {
        let mut bytes = PageSpec::new(pid(8), 1, 77, 0).build();
        bytes[22..24].copy_from_slice(&4048u16.to_le_bytes());
        assert_eq!(
            Page::from_raw(pid(8), bytes.clone().into_boxed_slice())
                .unwrap()
                .record_limit(),
            96
        );
        bytes[22..24].copy_from_slice(&4049u16.to_le_bytes());
        let error = Page::from_raw(pid(8), bytes.into_boxed_slice())
            .err()
            .expect("refused");
        assert_eq!(error.kind(), ErrorKind::Malformed);
        assert!(error.message().contains("slot count 4049"), "{error}");
    }

    fn store(bytes: Vec<u8>, segment: Segment) -> Result<PageStore> {
        PageStore::build(
            Source::Bytes(bytes),
            vec![DataStream {
                segments: vec![segment],
            }],
        )
    }

    #[test]
    fn a_stream_may_be_its_alignment_padding_alone() {
        let empty = store(
            vec![0; 600],
            Segment {
                offset: 100,
                len: 412,
            },
        )
        .unwrap();
        assert_eq!((empty.page_count(), empty.empty_pages), (0, 0));
        let error = store(
            vec![0; 600],
            Segment {
                offset: 100,
                len: 300,
            },
        )
        .err()
        .expect("refused");
        assert!(
            error.message().contains("shorter than its alignment padding"),
            "{error}"
        );
    }

    #[test]
    fn skips_blocks_that_are_not_pages() {
        let page = |id: u32, kind: u8| PageSpec::new(pid(id), kind, 77, 0).build();
        let mut version = page(10, 1);
        version[0] = 2;
        let mut bytes = Vec::new();
        for p in [page(8, 1), page(9, 99), version, page(12, 1)] {
            bytes.extend(p);
        }
        let len = bytes.len() as u64;
        let store = store(bytes, Segment { offset: 0, len }).unwrap();
        assert_eq!(store.ids(), [pid(8)]);
        assert_eq!(store.skipped_blocks, [8192, 16384, 24576]);
    }
}
