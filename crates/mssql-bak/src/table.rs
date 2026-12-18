//! Reading a table's rows: finding its pages (IAM chain and PFS for heaps, the leaf chain for clustered tables),
//! following forwarding stubs, decoding each column, and reading text and image values.
//!
//! An IAM page holds two records: slot 0 the IAM header (the first page of the range it maps at record offset 40,
//! then eight 6-byte single-page slots for pages in mixed extents at 46), slot 1 the extent bitmap (one bit per
//! extent of eight pages from that first page, set when the extent belongs to the allocation). IAM pages chain
//! through the page header's next-page field. A PFS page (page 1, then every 8,088 pages) holds one byte per page in
//! its single record after the 4-byte record header; bit 0x40 marks an allocated page and 0x10 an IAM page.
//!
//! A text pointer (16 bytes, a complex variable-length column) holds an 8-byte value id and the address of the
//! value's root record: page (6 bytes) and slot (2). The root is a blob fragment record: record length at 2, the
//! value id at 4, the structure type at 12; type 0 (a small value) keeps the value's length at 14 and its bytes from
//! 20.
//!
//! A larger value is a tree of text records (SVD-143, Q-1836). Its root is of structure type 5 (`LARGE_ROOT_YUKON`):
//! after the 14-byte header, the maximum and current link counts (2 bytes each), the level (2) and 4 unused bytes,
//! then the links from byte 24, 12 bytes each: a 4-byte size or offset, then the child's address (page 4, file 2,
//! slot 2). An intermediate node is of structure type 2 (`INTERNAL`): the same counts and level, then links from
//! byte 20, 16 bytes each: a 4-byte size or offset, 4 unused bytes and the child's address. The leaves are DATA
//! fragments (type 3); the value is their bytes in link order. Each link's 4-byte field must agree with the data
//! below it, read as the child's size or as the running offset of its end (the published record dumps show both);
//! a node whose fields agree with neither, a child of another structure type, and roots of other structure types
//! fail the value's row.
//!
//! A root of structure type 4 has no published layout. Observed in a real backup's own bytes (SVD-143, Q-1845), it is
//! laid out as the type 5 root, linking straight to DATA fragments, the last link's field the offset of the value's
//! end. It is read so only when the value has exactly that length and every link leads to a text record in the
//! backup; otherwise, and when it links to an intermediate node (not observed), the row fails.
//!
//! From SQL Server 2005 on, a variable-length column moved to row-overflow pages leaves a 24-byte pointer in the row
//! (a complex column): its type in bytes 0–1 (2), its level in byte 2, an update sequence in bytes 4–7 and a value id
//! in bytes 8–11, then one link: the value's size (4 bytes) and the address of its record (page 4, file 2, slot 2).
//! The link leads to a DATA fragment (structure type 3), whose bytes follow its 14-byte header. Other in-row roots,
//! among them the roots of LOB values kept in the row, are refused: no published source this reader uses gives
//! their layout.
//!
//! A scan may decode only some columns (SVD-143, Q-1995): any other column's value is skipped by its stored length
//! (its end in the record's offset array) and never followed, so what it holds matters to neither row nor table.

use std::collections::{BTreeMap, HashSet};

use crate::{
    catalog::{Column, Compression, Owner, Storage, Table},
    error::{Error, Refusal, Result},
    page::{Page, PageId, PageStore, kind, le16, le32},
    record::{DataRecord, RecordType, Rid, forwarding_target, record_type},
    value::{SqlType, Value, decode},
};

const PFS_INTERVAL: u32 = 8088;
const PFS_ALLOCATED: u8 = 0x40;
const PFS_IAM: u8 = 0x10;

/// The PFS pages: page 1, then the first page of every later interval of `PFS_INTERVAL` pages.
fn is_pfs_page(page: u32) -> bool {
    page == 1 || (page >= PFS_INTERVAL && page.is_multiple_of(PFS_INTERVAL))
}
const TEXT_POINTER_LEN: usize = 16;
/// SQL Server 2000's index id of a table's text and image b-tree.
const TEXT_INDEX_2000: u16 = 255;
const SMALL_ROOT: u16 = 0;
/// A blob fragment holding a piece of a value (structure type 3); its bytes follow a 14-byte header.
const DATA_FRAGMENT: u16 = 3;
const DATA_FRAGMENT_HEADER: usize = 14;
/// The root of a text tree (structure type 5, `LARGE_ROOT_YUKON`): a 24-byte header, then 12-byte links.
const LARGE_ROOT: u16 = 5;
const LARGE_ROOT_HEADER: usize = 24;
const LARGE_ROOT_LINK: usize = 12;
/// An intermediate node of a text tree (structure type 2, `INTERNAL`): a 20-byte header, then 16-byte links.
const INTERNAL_NODE: u16 = 2;
const INTERNAL_HEADER: usize = 20;
const INTERNAL_LINK: usize = 16;
/// SVD-143 (Q-1845): a text tree root of structure type 4, whose layout no published write-up gives. It was observed
/// in a real backup's own bytes to be laid out as the type 5 root (a 24-byte header, then 12-byte links), linking
/// straight to DATA records, its link's field the value's length.
const OBSERVED_ROOT: u16 = 4;
/// Upper bound on the nodes from a text tree's root to its data, to stop a cyclic tree.
const MAX_TREE_DEPTH: usize = 16;
/// The row-overflow pointer (SQL Server 2005 and later): 24 bytes, a 12-byte header then one 12-byte link.
const ROW_OVERFLOW_POINTER: usize = 24;
const ROW_OVERFLOW_LINK: usize = 12;
const ROOT_ROW_OVERFLOW: u16 = 2;
/// Upper bound on the leaf pages of one chain, to stop a cyclic chain.
const MAX_CHAIN: usize = 1 << 24;

/// What a scan met, for diagnostics and for reports of which features a backup exercises.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct ScanStats {
    pub pages: usize,
    pub rows: u64,
    pub forwarding_stubs: u64,
    pub ghost_records: u64,
    pub lob_values: u64,
    pub null_cells: u64,
    /// Records with more columns than the catalog lists (dropped columns): counted, their extra data ignored.
    pub records_with_dropped_columns: u64,
    /// Variable-length columns past the end of a record's offset array, read as NULL.
    pub omitted_trailing_columns: u64,
    /// Pages of the table's extents that the PFS marks unallocated (left from deleted rows): not read.
    pub pages_skipped: u64,
    /// Values read from row-overflow pages (SQL Server 2005 and later).
    pub off_row_values: u64,
    /// Data pages carrying a page checksum. This reader cannot verify page checksums (no published document gives
    /// the algorithm), so these pages were checked for their structure only.
    pub unverified_checksums: u64,
    /// Data pages that name the table as a database upgraded from SQL Server 2000 does, by object and index id, not
    /// by allocation unit (SVD-143, Q-1832).
    pub upgraded_pages: u64,
    /// Rows not read because a text, ntext or image value of theirs is stored in a structure the reader does not
    /// follow (SVD-143, Q-1832); each was given to the scan's `failed` callback.
    pub rows_failed: u64,
    /// Cells of columns the scan was not asked to decode (SVD-143, Q-1995): skipped by their stored length, never
    /// followed, and given as NULL.
    pub cells_skipped: u64,
}

/// A row the scan could not read whole: its other cells (the unreadable ones NULL) and why.
#[derive(Debug, Clone, PartialEq)]
pub struct FailedRow {
    pub values: Vec<Value>,
    pub reason: String,
}

/// Calls `visit` with each live data record of a clustered table's leaf chain, in order.
pub(crate) fn walk_leaf_chain(
    store: &PageStore,
    owner: Owner,
    first: PageId,
    mut visit: impl FnMut(&DataRecord<'_>) -> Result<()>,
) -> Result<usize> {
    walk_leaf_pages(store, owner, first, |page| {
        for slot in 0..page.slot_count() {
            let Some(offset) = page.slot(slot)? else { continue };
            match record_type(page, offset) {
                RecordType::Primary => visit(&DataRecord::parse(page, offset)?)?,
                RecordType::GhostData | RecordType::GhostVersion => {}
                other => {
                    return Err(Error::unsupported(format!(
                        "page {} slot {slot}: {other:?} record in a clustered table",
                        page.id
                    )));
                }
            }
        }
        Ok(())
    })
}

/// Calls `visit` with each page of a clustered table's leaf chain, in order, checking the chain's links and owner.
fn walk_leaf_pages(
    store: &PageStore,
    owner: Owner,
    first: PageId,
    mut visit: impl FnMut(&Page) -> Result<()>,
) -> Result<usize> {
    let mut id = first;
    let mut pages = 0usize;
    let mut previous = PageId::NULL;
    while !id.is_null() {
        pages += 1;
        if pages > MAX_CHAIN.min(store.page_count() + 1) {
            return Err(Error::malformed(format!("leaf chain of {owner} loops")));
        }
        let page = store.page(id)?;
        if page.kind() != kind::DATA || page.level() != 0 || !owner.owns(page.bytes(), false) {
            return Err(Error::malformed(format!(
                "leaf chain of {owner}: page {id} is type {} level {} of another owner",
                page.kind(),
                page.level(),
            )));
        }
        if page.prev() != previous {
            return Err(Error::malformed(format!(
                "leaf chain of {owner}: page {id} links back wrongly"
            )));
        }
        visit(&page)?;
        previous = id;
        id = page.next();
    }
    Ok(pages)
}

/// Lists a heap allocation's pages, sorted by file and page number: the IAM single-page slots and every page of each
/// mapped extent, keeping only pages the PFS marks allocated, except IAM pages.
pub(crate) fn allocation_pages(
    store: &PageStore,
    owner: Owner,
    first_iam: PageId,
) -> Result<(Vec<PageId>, u64)> {
    let mut pages = Vec::new();
    let mut skipped = 0u64;
    let mut seen_iam = HashSet::new();
    let mut seen_page = HashSet::new();
    let mut pfs_cache: BTreeMap<PageId, Page> = BTreeMap::new();
    let mut iam_id = first_iam;
    while !iam_id.is_null() {
        if !seen_iam.insert(iam_id) {
            return Err(Error::malformed(format!("IAM chain loops at page {iam_id}")));
        }
        let iam = store.page(iam_id)?;
        if iam.kind() != kind::IAM {
            return Err(Error::malformed(format!(
                "page {iam_id} in an IAM chain is type {}",
                iam.kind()
            )));
        }
        // SQL Server 2000's IAM pages are not checked for their owner, as before; later releases' name the unit.
        if owner.later() && !owner.owns(iam.bytes(), true) {
            return Err(Error::malformed(format!(
                "IAM page {iam_id} belongs to another allocation unit than {owner}"
            )));
        }
        let header = iam
            .slot(0)?
            .ok_or_else(|| Error::malformed(format!("IAM page {iam_id} has no header")))?;
        let bitmap = iam
            .slot(1)?
            .ok_or_else(|| Error::malformed(format!("IAM page {iam_id} has no bitmap")))?;
        let bytes = iam.bytes();
        if header + 94 > iam.record_limit() || bitmap + 4 > iam.record_limit() {
            return Err(Error::malformed(format!(
                "IAM page {iam_id}: records out of range"
            )));
        }
        let start = PageId::from_bytes(&bytes[header + 40..header + 46]);
        let mut candidates = Vec::new();
        for i in 0..8 {
            let single = PageId::from_bytes(&bytes[header + 46 + 6 * i..header + 52 + 6 * i]);
            if !single.is_null() {
                candidates.push(single);
            }
        }
        let bitmap_end = bitmap + usize::from(le16(bytes, bitmap + 2));
        if bitmap_end <= bitmap + 4 || bitmap_end > iam.record_limit() {
            return Err(Error::malformed(format!(
                "IAM page {iam_id}: extent bitmap out of range"
            )));
        }
        for (byte_index, &byte) in bytes[bitmap + 4..bitmap_end].iter().enumerate() {
            for bit in 0..8 {
                if byte >> bit & 1 == 1 {
                    let extent = (byte_index * 8 + bit) as u32;
                    let first = start.page.checked_add(extent * 8).ok_or_else(|| {
                        Error::malformed(format!("IAM page {iam_id}: extent past page 2^32"))
                    })?;
                    if first > u32::MAX - 7 {
                        return Err(Error::malformed(format!(
                            "IAM page {iam_id}: extent past page 2^32"
                        )));
                    }
                    candidates.extend((0..8).map(|k| PageId {
                        file: start.file,
                        page: first + k,
                    }));
                }
            }
        }
        for id in candidates {
            // A PFS page sits in the first extent of each PFS interval, and that extent's other pages can be any
            // unit's: the page is the allocation map's own, never the unit's.
            if is_pfs_page(id.page) {
                continue;
            }
            let pfs_id = PageId {
                file: id.file,
                page: if id.page < PFS_INTERVAL {
                    1
                } else {
                    id.page / PFS_INTERVAL * PFS_INTERVAL
                },
            };
            if let std::collections::btree_map::Entry::Vacant(entry) = pfs_cache.entry(pfs_id) {
                let pfs = store.page(pfs_id)?;
                if pfs.kind() != kind::PFS {
                    return Err(Error::malformed(format!("page {pfs_id} is not a PFS page")));
                }
                entry.insert(pfs);
            }
            let pfs = &pfs_cache[&pfs_id];
            let record = pfs
                .slot(0)?
                .ok_or_else(|| Error::malformed(format!("PFS page {pfs_id} has no record")))?;
            let at = record + 4 + (id.page % PFS_INTERVAL) as usize;
            if at >= pfs.record_limit() {
                return Err(Error::malformed(format!(
                    "PFS page {pfs_id} too short for page {id}"
                )));
            }
            let state = pfs.bytes()[at];
            if state & PFS_IAM != 0 {
                continue;
            }
            if state & PFS_ALLOCATED == 0 {
                skipped += 1;
                continue;
            }
            if !seen_page.insert(id) {
                return Err(Error::malformed(format!("page {id} is mapped twice")));
            }
            pages.push(id);
        }
        iam_id = iam.next();
    }
    pages.sort();
    Ok((pages, skipped))
}

/// Reads a text page for `table`'s off-row values: a text page that, from SQL Server 2005 on, belongs to one of the
/// table's row-overflow or LOB allocation units.
fn text_page(store: &PageStore, table: &Table, id: PageId) -> Result<Page> {
    let page = store.page(id)?;
    if page.kind() != kind::TEXT_MIX && page.kind() != kind::TEXT_TREE {
        return Err(Error::malformed(format!(
            "off-row pointer to page {id} of type {}",
            page.kind()
        )));
    }
    // Unsupported rather than damaged: the reader finds a table's LOB unit by taking the rowset id as its partition
    // id, which no published document confirms.
    // SVD-143 (Q-1832): in a database upgraded from SQL Server 2000 a text page may still name the table's object id
    // and index id 255, the index id of a table's text and image b-tree in SQL Server 2000 (Kimberly Tripp, "Text in
    // Row table option", see the README).
    let upgraded = match table.owner {
        Owner::Table { object, .. } => {
            le32(page.bytes(), 24) == object as u32 && le16(page.bytes(), 6) == TEXT_INDEX_2000
        }
        Owner::Object(_) | Owner::Unit(_) => false,
    };
    if table.owner.later() && !upgraded && !table.off_row_units.contains(&page.allocation_unit()) {
        return Err(Error::unsupported(format!(
            "off-row pointer to page {id}, which belongs to another allocation unit than the table's row-overflow \
             and LOB units"
        )));
    }
    Ok(page)
}

/// Reads a small text, ntext or image value from its root record.
fn read_lob(store: &PageStore, table: &Table, pointer: &[u8]) -> Result<Vec<u8>> {
    let rid = Rid::from_bytes(&pointer[8..16]);
    let page = text_page(store, table, rid.page)?;
    if usize::from(rid.slot) >= page.slot_count() {
        return Err(Error::malformed(format!(
            "text pointer to slot {} of page {}",
            rid.slot, rid.page
        )));
    }
    let start = page.slot(usize::from(rid.slot))?.ok_or_else(|| {
        Error::malformed(format!(
            "text pointer to empty slot {} of page {}",
            rid.slot, rid.page
        ))
    })?;
    if record_type(&page, start) != RecordType::BlobFragment {
        return Err(Error::malformed(format!(
            "text pointer to a non-text record on page {}",
            rid.page
        )));
    }
    let bytes = page.bytes();
    if start + 20 > page.record_limit() {
        return Err(Error::malformed(format!(
            "text record on page {} too short",
            rid.page
        )));
    }
    let len = usize::from(le16(bytes, start + 2));
    if bytes[start + 4..start + 12] != pointer[0..8] {
        return Err(Error::malformed(format!(
            "text record on page {} has another value id",
            rid.page
        )));
    }
    let structure = le16(bytes, start + 12);
    if structure == LARGE_ROOT || structure == OBSERVED_ROOT {
        if len < LARGE_ROOT_HEADER || start + len > page.record_limit() {
            return Err(tree_refusal(rid, "its root record has a bad length"));
        }
        let observed = structure == OBSERVED_ROOT;
        let mut tree = Tree {
            store,
            table,
            root: rid,
            observed,
            seen: HashSet::from([rid]),
            value: Vec::new(),
        };
        let fields = tree.node(&page, start, len, ROOT_LINKS, 0)?;
        // SVD-143 (Q-1845): a root of the observed layout is accepted only when the value has the length the root
        // declares, the field of its last link read as the offset of the value's end.
        if observed && fields.last() != Some(&(tree.value.len() as u64)) {
            return Err(tree_refusal(
                rid,
                &format!(
                    "its root (structure type {OBSERVED_ROOT}, an observed layout) declares {} bytes, but its data \
                     holds {}",
                    fields.last().copied().unwrap_or(0),
                    tree.value.len()
                ),
            ));
        }
        return Ok(tree.value);
    }
    if structure != SMALL_ROOT {
        return Err(Error::refused(
            Refusal::TextTree,
            format!(
                "a text or image value stored as a tree whose root is of structure type {structure} (root on page \
                 {}); no published description of that root's layout is known, so the value is not read",
                rid.page
            ),
        ));
    }
    let data_len = usize::from(le16(bytes, start + 14));
    if len < 20 || start + len > page.record_limit() || 20 + data_len > len {
        return Err(Error::malformed(format!(
            "text record on page {} has a bad length",
            rid.page
        )));
    }
    Ok(bytes[start + 20..start + 20 + data_len].to_vec())
}

/// A text tree the reader cannot follow: the value's row fails, not its table (SVD-143).
fn tree_refusal(root: Rid, what: &str) -> Error {
    Error::refused(
        Refusal::TextTree,
        format!(
            "a text or image value stored as a tree (root on page {}, slot {}) that cannot be followed: {what}",
            root.page, root.slot
        ),
    )
}

/// Follows a text tree (SVD-143, Q-1836) from its root down to its DATA fragments, gathering the value.
struct Tree<'a> {
    store: &'a PageStore,
    table: &'a Table,
    root: Rid,
    /// The root is of the observed layout (structure type 4, SVD-143, Q-1845): only DATA records below it are read,
    /// and a link that leads outside the backup's pages fails the row.
    observed: bool,
    /// Every record visited, so that a tree whose links loop or join is refused.
    seen: HashSet<Rid>,
    value: Vec<u8>,
}

/// Where a node's links are: the first at `header` bytes into the record, `size` bytes each, the child's address
/// `address` bytes into a link.
#[derive(Clone, Copy)]
struct Links {
    header: usize,
    size: usize,
    address: usize,
}

const ROOT_LINKS: Links = Links {
    header: LARGE_ROOT_HEADER,
    size: LARGE_ROOT_LINK,
    address: 4,
};
const INTERNAL_LINKS: Links = Links {
    header: INTERNAL_HEADER,
    size: INTERNAL_LINK,
    address: 8,
};

impl Tree<'_> {
    /// Reads the root or intermediate node at `start` of `page` (`len` bytes) and appends the data below it.
    /// Gives the links' 4-byte fields.
    fn node(
        &mut self,
        page: &Page,
        start: usize,
        len: usize,
        links: Links,
        depth: usize,
    ) -> Result<Vec<u64>> {
        let bytes = page.bytes();
        let maximum = usize::from(le16(bytes, start + 14));
        let current = usize::from(le16(bytes, start + 16));
        if current == 0 || current > maximum || links.header + current * links.size > len {
            return Err(tree_refusal(
                self.root,
                &format!(
                    "a node on page {} holds {current} of at most {maximum} links in {len} bytes",
                    page.id
                ),
            ));
        }
        let base = self.value.len();
        let mut fields = Vec::with_capacity(current);
        let mut ends = Vec::with_capacity(current);
        for i in 0..current {
            let at = start + links.header + i * links.size;
            fields.push(u64::from(le32(bytes, at)));
            let child = Rid::from_bytes(&bytes[at + links.address..at + links.address + 8]);
            self.child(child, depth + 1)?;
            ends.push(self.value.len() - base);
        }
        // Each link's field is the child's size or the running offset of its end, counted from this node's first
        // byte or from the value's; the published dumps show a size and an offset per child.
        let sizes = ends.iter().scan(0, |previous, &end| {
            let size = end - *previous;
            *previous = end;
            Some(size as u64)
        });
        let readings = [
            sizes.collect::<Vec<_>>(),
            ends.iter().map(|&end| end as u64).collect(),
            ends.iter().map(|&end| (base + end) as u64).collect(),
        ];
        if !readings.contains(&fields) {
            return Err(tree_refusal(
                self.root,
                &format!(
                    "the links of the node on page {} do not match the {} bytes of data below them",
                    page.id,
                    self.value.len() - base
                ),
            ));
        }
        Ok(fields)
    }

    /// Reads the record at `rid`: an intermediate node (structure type 2) or a DATA fragment (type 3).
    fn child(&mut self, rid: Rid, depth: usize) -> Result<()> {
        if depth > MAX_TREE_DEPTH {
            return Err(tree_refusal(
                self.root,
                &format!("more than {MAX_TREE_DEPTH} levels"),
            ));
        }
        if !self.seen.insert(rid) {
            return Err(tree_refusal(
                self.root,
                &format!("two links lead to slot {} of page {}", rid.slot, rid.page),
            ));
        }
        let page = match text_page(self.store, self.table, rid.page) {
            // SVD-143 (Q-1845): an observed layout's links must stay inside the backup's pages, else the row fails.
            Err(error) if self.observed && error.kind() != crate::ErrorKind::Io => {
                return Err(tree_refusal(
                    self.root,
                    &format!(
                        "a link to page {}, which it cannot read: {}",
                        rid.page,
                        error.message()
                    ),
                ));
            }
            page => page?,
        };
        let start = (usize::from(rid.slot) < page.slot_count())
            .then(|| page.slot(usize::from(rid.slot)))
            .transpose()?
            .flatten()
            .filter(|&start| record_type(&page, start) == RecordType::BlobFragment)
            .filter(|&start| start + DATA_FRAGMENT_HEADER <= page.record_limit())
            .ok_or_else(|| {
                tree_refusal(
                    self.root,
                    &format!(
                        "a link to slot {} of page {}, which holds no text record",
                        rid.slot, rid.page
                    ),
                )
            })?;
        let bytes = page.bytes();
        let len = usize::from(le16(bytes, start + 2));
        if len < DATA_FRAGMENT_HEADER || start + len > page.record_limit() {
            return Err(tree_refusal(
                self.root,
                &format!(
                    "the text record at slot {} of page {} has a bad length",
                    rid.slot, rid.page
                ),
            ));
        }
        match le16(bytes, start + 12) {
            DATA_FRAGMENT => {
                self.value
                    .extend_from_slice(&bytes[start + DATA_FRAGMENT_HEADER..start + len]);
                Ok(())
            }
            INTERNAL_NODE if len >= INTERNAL_HEADER && !self.observed => {
                self.node(&page, start, len, INTERNAL_LINKS, depth).map(drop)
            }
            structure => Err(tree_refusal(
                self.root,
                &format!(
                    "a link to a text record of structure type {structure} (slot {} of page {})",
                    rid.slot, rid.page
                ),
            )),
        }
    }
}

/// Reads the bytes of a DATA fragment record (structure type 3) at `rid`.
fn read_fragment(store: &PageStore, table: &Table, rid: Rid) -> Result<Vec<u8>> {
    let page = text_page(store, table, rid.page)?;
    if usize::from(rid.slot) >= page.slot_count() {
        return Err(Error::malformed(format!(
            "off-row link to slot {} of page {}",
            rid.slot, rid.page
        )));
    }
    let start = page.slot(usize::from(rid.slot))?.ok_or_else(|| {
        Error::malformed(format!(
            "off-row link to empty slot {} of page {}",
            rid.slot, rid.page
        ))
    })?;
    if record_type(&page, start) != RecordType::BlobFragment {
        return Err(Error::malformed(format!(
            "off-row link to a record on page {} that is not a value fragment",
            rid.page
        )));
    }
    let bytes = page.bytes();
    if start + DATA_FRAGMENT_HEADER > page.record_limit() {
        return Err(Error::malformed(format!(
            "value fragment on page {} too short",
            rid.page
        )));
    }
    let len = usize::from(le16(bytes, start + 2));
    let structure = le16(bytes, start + 12);
    if structure != DATA_FRAGMENT {
        return Err(Error::unsupported(format!(
            "an off-row value whose link leads to structure type {structure} on page {}; only links to data \
             fragments are read",
            rid.page
        )));
    }
    if len < DATA_FRAGMENT_HEADER || start + len > page.record_limit() {
        return Err(Error::malformed(format!(
            "value fragment on page {} has a bad length",
            rid.page
        )));
    }
    Ok(bytes[start + DATA_FRAGMENT_HEADER..start + len].to_vec())
}

/// Reads a value behind a row-overflow pointer. Any other in-row root is refused; the link's size must equal the
/// length of the data it leads to.
fn read_row_overflow(store: &PageStore, table: &Table, column: &Column, pointer: &[u8]) -> Result<Vec<u8>> {
    let what = |text: &str| format!("column {}: {text}", column.name);
    let kind = (pointer.len() >= 2).then(|| le16(pointer, 0));
    if pointer.len() != ROW_OVERFLOW_POINTER || kind != Some(ROOT_ROW_OVERFLOW) {
        return Err(Error::unsupported(what(&format!(
            "a value behind an in-row root of {} bytes (type {}), not a row-overflow pointer; no published source \
             gives the layout of such roots, so the value is not read",
            pointer.len(),
            kind.map_or_else(|| "unknown".to_owned(), |k| k.to_string())
        ))));
    }
    if pointer[2] != 0 {
        return Err(Error::unsupported(what(&format!(
            "a row-overflow pointer of level {}; only pointers that lead to their data directly are read",
            pointer[2]
        ))));
    }
    let link = &pointer[ROW_OVERFLOW_POINTER - ROW_OVERFLOW_LINK..];
    let size = le32(link, 0) as usize;
    let value = read_fragment(store, table, Rid::from_bytes(&link[4..12]))?;
    if size != value.len() {
        return Err(Error::malformed(what(&format!(
            "its row-overflow pointer gives {size} bytes, but its data holds {}",
            value.len()
        ))));
    }
    Ok(value)
}

/// Decodes one column of a record.
fn column_value(
    store: &PageStore,
    table: &Table,
    record: &DataRecord<'_>,
    column: &Column,
    stats: &mut ScanStats,
) -> Result<Value> {
    let index = usize::from(column.nullbit)
        .checked_sub(1)
        .ok_or_else(|| Error::malformed(format!("column {} has null bit 0", column.name)))?;
    if record.is_null(index)? {
        if !column.nullable {
            return Err(Error::malformed(format!(
                "NULL in NOT NULL column {}",
                column.name
            )));
        }
        stats.null_cells += 1;
        return Ok(Value::Null);
    }
    let ty = column.sql_type;
    if let SqlType::Other(_) = ty {
        return Err(Error::unsupported(format!(
            "column {} has {}",
            column.name,
            ty.name()
        )));
    }
    if column.xoffset > 0 {
        let offset = column.xoffset as usize;
        if ty == SqlType::Bit {
            if column.bitpos > 7 {
                return Err(Error::malformed(format!(
                    "bit column {} at bit {}",
                    column.name, column.bitpos
                )));
            }
            return Ok(Value::Bit(record.fixed(offset, 1)?[0] >> column.bitpos & 1 == 1));
        }
        if matches!(ty, SqlType::VarChar | SqlType::NVarChar | SqlType::VarBinary) || ty.is_lob() {
            return Err(Error::unsupported(format!(
                "variable-length column {} stored as fixed",
                column.name
            )));
        }
        return decode(
            ty,
            column.scale,
            record.fixed(offset, usize::from(column.length))?,
        );
    }
    if column.xoffset == 0 {
        return Err(Error::malformed(format!(
            "column {} has no record position",
            column.name
        )));
    }
    let var_index = usize::from(column.xoffset.unsigned_abs());
    let Some((bytes, complex)) = record.var(var_index) else {
        // A record stores variable-length columns only up to its last non-NULL one; a column past the end of its
        // offset array is NULL even when the null bitmap does not say so (the stock export reads such cells as
        // NULL).
        if !column.nullable {
            return Err(Error::malformed(format!(
                "record has no variable column {var_index} for NOT NULL column {}",
                column.name
            )));
        }
        stats.omitted_trailing_columns += 1;
        stats.null_cells += 1;
        return Ok(Value::Null);
    };
    let later = table.owner.later();
    let variable = matches!(ty, SqlType::VarChar | SqlType::NVarChar | SqlType::VarBinary);
    if complex && bytes.len() == TEXT_POINTER_LEN && (ty.is_lob() || (later && column.is_max)) {
        stats.lob_values += 1;
        return decode(ty, column.scale, &read_lob(store, table, bytes)?);
    }
    if ty.is_lob() && !complex {
        return Err(Error::unsupported(format!(
            "column {}: text stored in the row ({} bytes), not behind a text pointer",
            column.name,
            bytes.len()
        )));
    }
    if complex {
        if ty.is_lob() {
            return Err(Error::unsupported(format!(
                "column {}: a text, ntext or image value behind an in-row root of {} bytes; no published source \
                 gives the layout of such roots, so the value is not read",
                column.name,
                bytes.len()
            )));
        }
        if !later || !variable {
            return Err(Error::unsupported(format!(
                "column {}: complex (off-row) value",
                column.name
            )));
        }
        let value = read_row_overflow(store, table, column, bytes)?;
        if variable && !column.is_max && value.len() > usize::from(column.length) {
            return Err(Error::malformed(format!(
                "column {}: {} bytes, longer than its type",
                column.name,
                value.len()
            )));
        }
        stats.off_row_values += 1;
        return decode(ty, column.scale, &value);
    }
    if !variable {
        return Err(Error::unsupported(format!(
            "fixed-length column {} stored as variable",
            column.name
        )));
    }
    if !column.is_max && bytes.len() > usize::from(column.length) {
        return Err(Error::malformed(format!(
            "column {}: {} bytes, longer than its type",
            column.name,
            bytes.len()
        )));
    }
    decode(ty, column.scale, bytes)
}

/// Decodes a record's columns. A value stored as a text tree the reader cannot follow (SVD-143, Q-1832) does not fail
/// the scan: its cell is NULL and the row comes back with the reason, to be skipped by the caller. A column `wanted`
/// leaves out (SVD-143, Q-1995) is not decoded: its cell is NULL whatever the record holds.
fn decode_row(
    store: &PageStore,
    table: &Table,
    wanted: &[bool],
    record: &DataRecord<'_>,
    stats: &mut ScanStats,
) -> Result<(Vec<Value>, Option<String>)> {
    let max_nullbit = table
        .columns
        .iter()
        .map(|c| usize::from(c.nullbit))
        .max()
        .unwrap_or(0);
    if record.column_count() > max_nullbit {
        stats.records_with_dropped_columns += 1;
    }
    let mut failure = None;
    let mut values = Vec::with_capacity(table.columns.len());
    for (column, &wanted) in table.columns.iter().zip(wanted) {
        if !wanted {
            stats.cells_skipped += 1;
            values.push(Value::Null);
            continue;
        }
        match column_value(store, table, record, column, stats) {
            Ok(value) => values.push(value),
            Err(error) if error.refusal() == Some(Refusal::TextTree) => {
                failure.get_or_insert_with(|| format!("column {}: {}", column.name, error.message()));
                values.push(Value::Null);
            }
            Err(error) => return Err(error),
        }
    }
    Ok((values, failure))
}

/// Hands a decoded row to `visit`, or a row with an unreadable value to `failed`.
fn deliver(
    (values, failure): (Vec<Value>, Option<String>),
    stats: &mut ScanStats,
    visit: &mut impl FnMut(Vec<Value>) -> Result<()>,
    failed: &mut impl FnMut(FailedRow) -> Result<()>,
) -> Result<()> {
    match failure {
        None => {
            stats.rows += 1;
            visit(values)
        }
        Some(reason) => {
            stats.rows_failed += 1;
            failed(FailedRow { values, reason })
        }
    }
}

/// Calls `visit` with every row of `table` in storage order: heap pages by file and page number, slots in order, a
/// forwarded row at its stub's place; clustered tables in leaf-chain (key) order. Only the columns `wanted` accepts
/// are decoded; the others are skipped by their stored length and given as NULL (SVD-143, Q-1995). A computed column
/// among the wanted ones is refused.
pub(crate) fn scan(
    store: &PageStore,
    table: &Table,
    wanted: &dyn Fn(&Column) -> bool,
    mut visit: impl FnMut(Vec<Value>) -> Result<()>,
    mut failed: impl FnMut(FailedRow) -> Result<()>,
) -> Result<ScanStats> {
    if let Some(reason) = &table.refusal {
        return Err(Error::unsupported(reason.clone()));
    }
    let compression = match table.compression {
        Compression::None => None,
        Compression::Row => Some("row compression".to_owned()),
        Compression::Page => Some("page compression".to_owned()),
        Compression::Other(level) => Some(format!(
            "compression level {level} (a columnstore or an unknown kind)"
        )),
    };
    if let Some(kind) = compression {
        return Err(Error::refused(
            Refusal::TableCompression,
            format!("table {} uses {kind}; its records are not read", table.name),
        ));
    }
    let wanted: Vec<bool> = table.columns.iter().map(wanted).collect();
    if let Some(c) = table
        .columns
        .iter()
        .zip(&wanted)
        .find_map(|(c, &w)| (w && c.computed).then_some(c))
    {
        return Err(Error::unsupported(format!(
            "table {} has computed column {}",
            table.name, c.name
        )));
    }
    let mut stats = ScanStats::default();
    match table.storage {
        Storage::Clustered { first, .. } => {
            let mut checksums = 0;
            let mut upgraded = 0;
            let pages = walk_leaf_pages(store, table.owner, first, |page| {
                checksums += u64::from(page.has_checksum());
                upgraded += u64::from(table.owner.upgraded(page.bytes(), false));
                for slot in 0..page.slot_count() {
                    let Some(offset) = page.slot(slot)? else { continue };
                    match record_type(page, offset) {
                        RecordType::Primary => {
                            let row = decode_row(
                                store,
                                table,
                                &wanted,
                                &DataRecord::parse(page, offset)?,
                                &mut stats,
                            )?;
                            deliver(row, &mut stats, &mut visit, &mut failed)?;
                        }
                        RecordType::GhostData | RecordType::GhostVersion => stats.ghost_records += 1,
                        other => {
                            return Err(Error::unsupported(format!(
                                "page {} slot {slot}: {other:?} record in a clustered table",
                                page.id
                            )));
                        }
                    }
                }
                Ok(())
            })?;
            stats.pages = pages;
            stats.unverified_checksums = checksums;
            stats.upgraded_pages = upgraded;
        }
        Storage::Heap { first_iam } => {
            let (pages, skipped) = allocation_pages(store, table.owner, first_iam)?;
            stats.pages_skipped = skipped;
            for id in pages {
                let page = store.page(id)?;
                if page.kind() != kind::DATA || !table.owner.owns(page.bytes(), true) {
                    return Err(Error::malformed(format!(
                        "heap {}: allocated page {id} is type {} of another owner",
                        table.name,
                        page.kind(),
                    )));
                }
                stats.pages += 1;
                stats.unverified_checksums += u64::from(page.has_checksum());
                stats.upgraded_pages += u64::from(table.owner.upgraded(page.bytes(), true));
                for slot in 0..page.slot_count() {
                    let Some(offset) = page.slot(slot)? else { continue };
                    match record_type(&page, offset) {
                        RecordType::Primary => {
                            let row = decode_row(
                                store,
                                table,
                                &wanted,
                                &DataRecord::parse(&page, offset)?,
                                &mut stats,
                            )?;
                            deliver(row, &mut stats, &mut visit, &mut failed)?;
                        }
                        RecordType::ForwardingStub => {
                            let target = forwarding_target(&page, offset)?;
                            let forwarded = store.page(target.page)?;
                            if forwarded.kind() != kind::DATA
                                || !table.owner.owns(forwarded.bytes(), true)
                                || usize::from(target.slot) >= forwarded.slot_count()
                            {
                                return Err(Error::malformed(format!(
                                    "forwarding stub on page {id} points away"
                                )));
                            }
                            let at = forwarded.slot(usize::from(target.slot))?.ok_or_else(|| {
                                Error::malformed(format!(
                                    "forwarding stub on page {id} points to an empty slot"
                                ))
                            })?;
                            if record_type(&forwarded, at) != RecordType::Forwarded {
                                return Err(Error::malformed(format!(
                                    "forwarding stub on page {id} points to a record that is not forwarded"
                                )));
                            }
                            stats.forwarding_stubs += 1;
                            let row = decode_row(
                                store,
                                table,
                                &wanted,
                                &DataRecord::parse(&forwarded, at)?,
                                &mut stats,
                            )?;
                            deliver(row, &mut stats, &mut visit, &mut failed)?;
                        }
                        // Reached through their stubs.
                        RecordType::Forwarded => {}
                        RecordType::GhostData | RecordType::GhostVersion => stats.ghost_records += 1,
                        other => {
                            return Err(Error::unsupported(format!(
                                "page {id} slot {slot}: {other:?} record in a heap"
                            )));
                        }
                    }
                }
            }
        }
    }
    Ok(stats)
}

/// Counts a table's slots from page headers alone (the slot count field of each data page), without reading any
/// record. The count includes ghost records and forwarding stubs, so it can exceed the row count.
pub(crate) fn header_slot_count(store: &PageStore, table: &Table) -> Result<u64> {
    let pages = match table.storage {
        Storage::Heap { first_iam } => allocation_pages(store, table.owner, first_iam)?.0,
        Storage::Clustered { first, .. } => {
            let mut pages = Vec::new();
            let mut id = first;
            while !id.is_null() {
                if pages.len() > store.page_count() {
                    return Err(Error::malformed(format!("leaf chain of {} loops", table.name)));
                }
                pages.push(id);
                let h = store.header(id)?;
                id = PageId::from_bytes(&h[16..22]);
            }
            pages
        }
    };
    let mut slots = 0u64;
    for id in pages {
        let h = store.header(id)?;
        if h[1] != kind::DATA || !table.owner.owns(&h, false) {
            return Err(Error::malformed(format!(
                "page {id} of {} is not one of its data pages",
                table.name
            )));
        }
        slots += u64::from(le16(&h, 22));
    }
    Ok(slots)
}
