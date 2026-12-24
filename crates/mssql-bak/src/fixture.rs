//! Builds synthetic backups for tests: hand-made MTF blocks, pages, catalog rows and records, following the layouts
//! the reader documents. Not part of the reader's API.
//!
//! A [`DatabaseSpec`] whose version is SQL Server 2000's (539) gets that release's catalog; any later version gets
//! the catalog of SQL Server 2008 to 2022, in which a page header names its allocation unit, laid out as SQL Server
//! 2017, 2019 and 2022 backups show it:
//!
//! - `sys.sysallocunits`, `sys.sysrowsets` and `sys.sysrscols` (objects 7, 5 and 3) have the allocation unit and
//!   rowset id `object << 16` (header ids: object id field `object`, index id field 0); `sys.sysschobjs` and
//!   `sys.syscolpars` (34 and 41) have `1 << 48 | object << 16` (index id field 1);
//! - a user table's units have the index id field 256 and an object id field of the database's own numbering, not
//!   the table's id: here [`TableSpec::unit_object`] for in-row data, one more for LOB data and two more for
//!   row-overflow data, with the rowset id three more (see [`TableSpec::unit_headers`]).
//!
//! Tests write user table pages with SQL Server 2000's header ids (table id; index id 0 for a heap, 1 for a
//! clustered table, 255 for text); for a later release the builder rewrites those to the table's unit ids.

use std::collections::BTreeMap;

use crate::{
    mtf::DB_HEADER_LEN,
    page::{PAGE_SIZE, PageId},
};

/// The word-wise XOR checksum of `words` 16-bit words.
fn xor_words(bytes: &[u8], words: usize) -> u16 {
    (0..words).fold(0, |acc, i| {
        acc ^ u16::from_le_bytes([bytes[2 * i], bytes[2 * i + 1]])
    })
}

fn put16(b: &mut [u8], at: usize, v: u16) {
    b[at..at + 2].copy_from_slice(&v.to_le_bytes());
}

fn put32(b: &mut [u8], at: usize, v: u32) {
    b[at..at + 4].copy_from_slice(&v.to_le_bytes());
}

fn put_page_id(b: &mut [u8], at: usize, id: PageId) {
    put32(b, at, id.page);
    put16(b, at + 4, id.file);
}

/// A page address in file 1.
pub fn pid(page: u32) -> PageId {
    PageId { file: 1, page }
}

/// UTF-16LE bytes of `text`.
pub fn utf16(text: &str) -> Vec<u8> {
    text.encode_utf16().flat_map(u16::to_le_bytes).collect()
}

/// One page under construction.
#[derive(Clone)]
pub struct PageSpec {
    pub id: PageId,
    pub kind: u8,
    pub level: u8,
    pub object: u32,
    pub index: u16,
    pub prev: PageId,
    pub next: PageId,
    /// Records in slot order; `None` leaves the slot empty (offset 0).
    pub records: Vec<Option<Vec<u8>>>,
    /// Apply torn-page bits when building.
    pub torn: bool,
    /// Mark the page as carrying a page checksum (flag bit 0x200, an arbitrary value in the torn-bits field).
    pub checksum: bool,
    /// Keep SQL Server 2000's header ids (object id, index id) in a later release's database, as a database upgraded
    /// from SQL Server 2000 does, instead of the allocation unit's.
    pub upgraded: bool,
}

impl PageSpec {
    pub fn new(id: PageId, kind: u8, object: u32, index: u16) -> Self {
        Self {
            id,
            kind,
            level: 0,
            object,
            index,
            prev: PageId::NULL,
            next: PageId::NULL,
            records: Vec::new(),
            torn: false,
            checksum: false,
            upgraded: false,
        }
    }

    pub fn record(mut self, record: Vec<u8>) -> Self {
        self.records.push(Some(record));
        self
    }

    pub fn build(&self) -> Vec<u8> {
        let mut p = vec![0u8; PAGE_SIZE];
        p[0] = 1;
        p[1] = self.kind;
        p[3] = self.level;
        put16(&mut p, 6, self.index);
        put_page_id(&mut p, 8, self.prev);
        put_page_id(&mut p, 16, self.next);
        put16(&mut p, 22, self.records.len() as u16);
        put32(&mut p, 24, self.object);
        put_page_id(&mut p, 32, self.id);
        let mut at = 96;
        for (slot, record) in self.records.iter().enumerate() {
            let offset = match record {
                Some(r) => {
                    p[at..at + r.len()].copy_from_slice(r);
                    let o = at;
                    at += r.len();
                    o
                }
                None => 0,
            };
            put16(&mut p, PAGE_SIZE - 2 - 2 * slot, offset as u16);
        }
        assert!(
            at <= PAGE_SIZE - 2 * self.records.len(),
            "page {} overfull",
            self.id
        );
        put16(&mut p, 30, at as u16);
        put16(&mut p, 28, (PAGE_SIZE - 2 * self.records.len() - at) as u16);
        if self.torn {
            // Keep the low two bits of the last byte of sectors 1..15, write the pattern 01 there.
            let mut torn = 1u32;
            for sector in 1..16 {
                let i = 512 * sector + 511;
                torn |= u32::from(p[i] & 3) << (2 * sector);
                p[i] = (p[i] & !3) | 1;
            }
            put32(&mut p, 60, torn);
            put16(&mut p, 4, 0x100);
        }
        if self.checksum {
            put32(&mut p, 60, 0x5eed_c0de);
            put16(&mut p, 4, 0x200);
        }
        p
    }
}

/// A data record: `fixed` (the bytes after the 4-byte header), `columns` for the count and null bitmap, the null
/// column indexes (0-based), and the variable-length columns with their complex bit.
pub fn data_record(fixed: &[u8], columns: u16, nulls: &[usize], vars: &[(&[u8], bool)]) -> Vec<u8> {
    record_of_type(0, fixed, columns, nulls, vars)
}

/// As [`data_record`], with the record type (bits 1–3 of the status byte) given.
pub fn record_of_type(
    kind: u8,
    fixed: &[u8],
    columns: u16,
    nulls: &[usize],
    vars: &[(&[u8], bool)],
) -> Vec<u8> {
    let mut r = vec![(kind << 1) | 0x10 | if vars.is_empty() { 0 } else { 0x20 }, 0];
    r.extend_from_slice(&((4 + fixed.len()) as u16).to_le_bytes());
    r.extend_from_slice(fixed);
    r.extend_from_slice(&columns.to_le_bytes());
    let mut bitmap = vec![0u8; usize::from(columns).div_ceil(8)];
    for &n in nulls {
        bitmap[n / 8] |= 1 << (n % 8);
    }
    r.extend_from_slice(&bitmap);
    if !vars.is_empty() {
        r.extend_from_slice(&(vars.len() as u16).to_le_bytes());
        let mut end = r.len() + 2 * vars.len();
        for (data, complex) in vars {
            end += data.len();
            r.extend_from_slice(&((end as u16) | if *complex { 0x8000 } else { 0 }).to_le_bytes());
        }
        for (data, _) in vars {
            r.extend_from_slice(data);
        }
    }
    r
}

/// A forwarding stub pointing at `target` slot `slot`.
pub fn forwarding_stub(target: PageId, slot: u16) -> Vec<u8> {
    let mut r = vec![2 << 1, 0, 0, 0, 0, 0, 0, 0, 0];
    put_page_id(&mut r, 1, target);
    put16(&mut r, 7, slot);
    r
}

/// A small text value's root record (blob fragment, structure type 0) with value id `id`.
pub fn small_lob_record(id: u64, data: &[u8], structure: u16) -> Vec<u8> {
    let mut r = vec![0u8; 20 + data.len()];
    r[0] = 4 << 1;
    put16(&mut r, 2, (20 + data.len()) as u16);
    r[4..12].copy_from_slice(&id.to_le_bytes());
    put16(&mut r, 12, structure);
    put16(&mut r, 14, data.len() as u16);
    r[20..].copy_from_slice(data);
    r
}

/// A DATA fragment (blob fragment record, structure type 3) holding `data` after its 14-byte header.
pub fn data_fragment(id: u64, data: &[u8]) -> Vec<u8> {
    let mut r = vec![0u8; 14 + data.len()];
    r[0] = 4 << 1;
    put16(&mut r, 2, (14 + data.len()) as u16);
    r[4..12].copy_from_slice(&id.to_le_bytes());
    put16(&mut r, 12, 3);
    r[14..].copy_from_slice(data);
    r
}

/// A text tree's root record (structure type 5) with value id `id`: room for `max_links` links of 12 bytes after a
/// 24-byte header (link counts, `level`), holding `links` as (size or offset, page, slot).
pub fn large_root(id: u64, level: u16, max_links: u16, links: &[(u32, PageId, u16)]) -> Vec<u8> {
    root_of(5, id, level, max_links, links)
}

/// A text tree's root record of structure type 4, laid out as observed (SVD-143, Q-1845): as [`large_root`].
pub fn observed_root(id: u64, max_links: u16, links: &[(u32, PageId, u16)]) -> Vec<u8> {
    root_of(4, id, 0, max_links, links)
}

fn root_of(structure: u16, id: u64, level: u16, max_links: u16, links: &[(u32, PageId, u16)]) -> Vec<u8> {
    let mut r = tree_node(id, structure, 24, 12, level, max_links, links, 4);
    r.resize(24 + 12 * usize::from(max_links).max(links.len()), 0);
    let len = r.len() as u16;
    put16(&mut r, 2, len);
    r
}

/// An intermediate text tree record (structure type 2) with value id `id`: a 20-byte header (link counts, `level`),
/// then `links` as (size or offset, page, slot), 16 bytes each.
pub fn internal_node(id: u64, level: u16, max_links: u16, links: &[(u32, PageId, u16)]) -> Vec<u8> {
    tree_node(id, 2, 20, 16, level, max_links, links, 8)
}

#[allow(clippy::too_many_arguments)]
fn tree_node(
    id: u64,
    structure: u16,
    header: usize,
    link: usize,
    level: u16,
    max_links: u16,
    links: &[(u32, PageId, u16)],
    address: usize,
) -> Vec<u8> {
    let mut r = vec![0u8; header + link * links.len()];
    r[0] = 4 << 1;
    let len = r.len() as u16;
    put16(&mut r, 2, len);
    r[4..12].copy_from_slice(&id.to_le_bytes());
    put16(&mut r, 12, structure);
    put16(&mut r, 14, max_links);
    put16(&mut r, 16, links.len() as u16);
    put16(&mut r, 18, level);
    for (i, &(field, page, slot)) in links.iter().enumerate() {
        let at = header + i * link;
        put32(&mut r, at, field);
        put_page_id(&mut r, at + address, page);
        put16(&mut r, at + address + 6, slot);
    }
    r
}

/// An in-row root (SQL Server 2005 and later): `kind` (2 a row-overflow pointer), `level`, and its links as (size,
/// page, slot). A row-overflow pointer has one link; other kinds and lengths build roots the reader must refuse.
pub fn inline_root(kind: u16, level: u8, id: u32, links: &[(u32, PageId, u16)]) -> Vec<u8> {
    let mut r = vec![0u8; 12];
    put16(&mut r, 0, kind);
    r[2] = level;
    put32(&mut r, 4, 1);
    put32(&mut r, 8, id);
    for &(size, page, slot) in links {
        let mut link = vec![0u8; 12];
        put32(&mut link, 0, size);
        put_page_id(&mut link, 4, page);
        put16(&mut link, 10, slot);
        r.extend_from_slice(&link);
    }
    r
}

/// A 16-byte text pointer to `page` slot `slot` with value id `id`.
pub fn text_pointer(id: u64, page: PageId, slot: u16) -> Vec<u8> {
    let mut r = vec![0u8; 16];
    r[0..8].copy_from_slice(&id.to_le_bytes());
    put_page_id(&mut r, 8, page);
    put16(&mut r, 14, slot);
    r
}

/// A column definition for the synthetic catalog.
#[derive(Clone)]
pub struct ColumnSpec {
    pub name: String,
    pub xtype: u8,
    pub length: i16,
    pub precision: u8,
    pub scale: u8,
    pub colid: i16,
    pub xoffset: i16,
    pub bitpos: u8,
    pub nullable: bool,
    pub computed: bool,
    pub collation: u32,
}

impl ColumnSpec {
    pub fn new(name: &str, xtype: u8, length: i16, colid: i16, xoffset: i16) -> Self {
        Self {
            name: name.into(),
            xtype,
            length,
            precision: 0,
            scale: 0,
            colid,
            xoffset,
            bitpos: 0,
            nullable: true,
            computed: false,
            collation: 0,
        }
    }
}

fn syscolumns_row(table: i32, c: &ColumnSpec) -> Vec<u8> {
    let mut f = vec![0u8; 42];
    put32(&mut f, 0, table as u32);
    f[4] = c.xtype;
    f[5] = u8::from(!c.nullable);
    put16(&mut f, 6, u16::from(c.xtype));
    put16(&mut f, 8, c.length as u16);
    f[10] = c.precision;
    f[11] = c.scale;
    put16(&mut f, 12, c.colid as u16);
    put16(&mut f, 14, c.xoffset as u16);
    f[16] = c.bitpos;
    put16(&mut f, 18, if c.computed { 4 } else { 0 });
    put32(&mut f, 34, c.collation);
    data_record(&f, 21, &[], &[(&utf16(&c.name), false)])
}

fn sysobjects_row(id: i32, name: &str, kind: &[u8; 2]) -> Vec<u8> {
    let mut f = vec![0u8; 38];
    put32(&mut f, 0, id as u32);
    f[4..6].copy_from_slice(kind);
    data_record(&f, 20, &[], &[(&utf16(name), false)])
}

/// One `sysindexes` row.
pub fn sysindexes_row(id: i32, indid: i16, first: PageId, first_iam: PageId, rows: i64) -> Vec<u8> {
    let mut f = vec![0u8; 78];
    put32(&mut f, 0, id as u32);
    put_page_id(&mut f, 8, first);
    put16(&mut f, 14, indid as u16);
    put_page_id(&mut f, 16, first);
    f[40..48].copy_from_slice(&rows.to_le_bytes());
    put_page_id(&mut f, 64, first_iam);
    data_record(&f, 27, &[], &[(&[], false), (&utf16("ix"), false)])
}

/// The system tables' self-description: the columns the reader checks.
fn system_columns() -> Vec<(i32, ColumnSpec)> {
    let c = |table, name: &str, xtype, length, colid, xoffset| {
        let mut spec = ColumnSpec::new(name, xtype, length, colid, xoffset);
        spec.nullable = false;
        (table, spec)
    };
    vec![
        c(1, "name", 231, 256, 1, -1),
        c(1, "id", 56, 4, 2, 4),
        c(1, "xtype", 175, 2, 3, 8),
        c(2, "id", 56, 4, 1, 4),
        c(2, "status", 56, 4, 2, 8),
        c(2, "first", 173, 6, 3, 12),
        c(2, "indid", 52, 2, 4, 18),
        c(2, "root", 173, 6, 5, 20),
        c(2, "rowcnt", 127, 8, 12, 44),
        c(2, "FirstIAM", 173, 6, 21, 68),
        c(2, "name", 231, 256, 26, -2),
        c(3, "name", 231, 256, 1, -1),
        c(3, "id", 56, 4, 2, 4),
        c(3, "xtype", 48, 1, 3, 8),
        c(3, "typestat", 48, 1, 4, 9),
        c(3, "length", 52, 2, 6, 12),
        c(3, "xprec", 48, 1, 7, 14),
        c(3, "xscale", 48, 1, 8, 15),
        c(3, "colid", 52, 2, 9, 16),
        c(3, "xoffset", 52, 2, 10, 18),
        c(3, "bitpos", 48, 1, 11, 20),
        c(3, "colstat", 52, 2, 13, 22),
        c(3, "collationid", 56, 4, 20, 38),
    ]
}

/// A column of a later release's system base table: name, type id, and fixed size in bytes (−1 for a
/// variable-length column).
type BaseColumn = (&'static str, u8, i16);

const SYSALLOCUNITS_DEF: &[BaseColumn] = &[
    ("auid", 127, 8),
    ("type", 48, 1),
    ("ownerid", 127, 8),
    ("status", 56, 4),
    ("fgid", 52, 2),
    ("pgfirst", 173, 6),
    ("pgroot", 173, 6),
    ("pgfirstiam", 173, 6),
    ("pcused", 127, 8),
    ("pcdata", 127, 8),
    ("pcreserved", 127, 8),
];
const SYSROWSETS_DEF: &[BaseColumn] = &[
    ("rowsetid", 127, 8),
    ("ownertype", 48, 1),
    ("idmajor", 56, 4),
    ("idminor", 56, 4),
    ("numpart", 56, 4),
    ("status", 56, 4),
    ("fgidfs", 52, 2),
    ("rcrows", 127, 8),
    ("cmprlevel", 48, 1),
    ("fillfact", 48, 1),
    ("maxnullbit", 52, 2),
    ("maxleaf", 56, 4),
    ("maxint", 52, 2),
    ("minleaf", 52, 2),
    ("minint", 52, 2),
    ("rsguid", 165, -1),
    ("lockres", 165, -1),
    ("scope_id", 56, 4),
];
const SYSRSCOLS_DEF: &[BaseColumn] = &[
    ("rsid", 127, 8),
    ("rscolid", 56, 4),
    ("hbcolid", 56, 4),
    ("rcmodified", 127, 8),
    ("ti", 56, 4),
    ("cid", 56, 4),
    ("ordkey", 52, 2),
    ("maxinrowlen", 52, 2),
    ("status", 56, 4),
    ("offset", 56, 4),
    ("nullbit", 56, 4),
    ("bitpos", 52, 2),
    ("colguid", 165, -1),
];
const SYSSCHOBJS_DEF: &[BaseColumn] = &[
    ("id", 56, 4),
    ("name", 231, -1),
    ("nsid", 56, 4),
    ("nsclass", 48, 1),
    ("status", 56, 4),
    ("type", 175, 2),
    ("pid", 56, 4),
    ("pclass", 48, 1),
    ("intprop", 56, 4),
    ("created", 61, 8),
    ("modified", 61, 8),
];
const SYSCOLPARS_DEF: &[BaseColumn] = &[
    ("id", 56, 4),
    ("number", 52, 2),
    ("colid", 56, 4),
    ("name", 231, -1),
    ("xtype", 48, 1),
    ("utype", 56, 4),
    ("length", 52, 2),
    ("prec", 48, 1),
    ("scale", 48, 1),
    ("collationid", 56, 4),
    ("status", 56, 4),
    ("maxinrow", 52, 2),
    ("xmlns", 56, 4),
    ("dflt", 56, 4),
    ("chk", 56, 4),
    ("idtval", 165, -1),
];

/// Record offsets of a base table's columns: fixed-length columns from offset 4 in column order, −n for the n-th
/// variable-length column.
fn base_offsets(def: &[BaseColumn]) -> Vec<i16> {
    let (mut fixed, mut var) = (4i16, 0i16);
    def.iter()
        .map(|&(_, _, size)| {
            if size < 0 {
                var += 1;
                -var
            } else {
                let at = fixed;
                fixed += size;
                at
            }
        })
        .collect()
}

/// A base table row from named values: each fixed column's bytes (zeros when not given) and each variable column's
/// bytes (trailing absent ones left out of the record, as NULL).
fn base_row(def: &[BaseColumn], values: &[(&str, &[u8])]) -> Vec<u8> {
    let offsets = base_offsets(def);
    let fixed_len: i16 = def.iter().map(|c| c.2.max(0)).sum();
    let mut fixed = vec![0u8; fixed_len as usize];
    let mut vars: Vec<Option<&[u8]>> = Vec::new();
    for (column, offset) in def.iter().zip(&offsets) {
        let value = values.iter().find(|(n, _)| *n == column.0).map(|(_, v)| *v);
        if *offset > 0 {
            if let Some(v) = value {
                assert_eq!(v.len(), column.2 as usize, "{}", column.0);
                let at = (*offset - 4) as usize;
                fixed[at..at + v.len()].copy_from_slice(v);
            }
        } else {
            vars.push(value);
        }
    }
    let last = vars.iter().rposition(Option::is_some).map_or(0, |i| i + 1);
    let nulls: Vec<usize> = def
        .iter()
        .zip(&offsets)
        .enumerate()
        .filter(|(_, (_, o))| **o < 0 && vars[(-**o - 1) as usize].is_none())
        .map(|(i, _)| i)
        .collect();
    let present: Vec<(&[u8], bool)> = vars[..last].iter().map(|v| (v.unwrap_or(&[]), false)).collect();
    data_record(&fixed, def.len() as u16, &nulls, &present)
}

fn page_bytes(id: PageId) -> [u8; 6] {
    let mut b = [0u8; 6];
    put_page_id(&mut b, 0, id);
    b
}

/// One `sys.sysallocunits` row: unit `id` of type `kind`, owned by rowset `owner`.
pub fn unit_row(id: u64, kind: u8, owner: u64, first: PageId, first_iam: PageId) -> Vec<u8> {
    base_row(
        SYSALLOCUNITS_DEF,
        &[
            ("auid", &id.to_le_bytes()),
            ("type", &[kind]),
            ("ownerid", &owner.to_le_bytes()),
            ("pgfirst", &page_bytes(first)),
            ("pgroot", &page_bytes(first)),
            ("pgfirstiam", &page_bytes(first_iam)),
        ],
    )
}

fn rowset_row(id: u64, object: i32, index: i32, partitions: i32, rows: i64, compression: u8) -> Vec<u8> {
    base_row(
        SYSROWSETS_DEF,
        &[
            ("rowsetid", &id.to_le_bytes()),
            ("ownertype", &[1]),
            ("idmajor", &object.to_le_bytes()),
            ("idminor", &index.to_le_bytes()),
            ("numpart", &partitions.to_le_bytes()),
            ("rcrows", &rows.to_le_bytes()),
            ("cmprlevel", &[compression]),
        ],
    )
}

/// A `sys.sysrscols` row. `ti` carries the type id in its low byte and, for character and binary types, the length
/// above it (as the backups show); the reader reads the low byte only. `offset` may carry bits above its low 16.
fn rscol_row(
    rowset: u64,
    colid: u32,
    xtype: u8,
    length: i16,
    offset: i32,
    nullbit: u32,
    bitpos: u8,
) -> Vec<u8> {
    let sized = matches!(xtype, 165 | 167 | 173 | 175 | 231 | 239);
    let length = if sized && length > 0 { length as u32 } else { 0 };
    let ti = u32::from(xtype) | (length << 8);
    base_row(
        SYSRSCOLS_DEF,
        &[
            ("rsid", &rowset.to_le_bytes()),
            ("rscolid", &colid.to_le_bytes()),
            ("hbcolid", &colid.to_le_bytes()),
            ("ti", &ti.to_le_bytes()),
            ("offset", &offset.to_le_bytes()),
            ("nullbit", &nullbit.to_le_bytes()),
            ("bitpos", &u16::from(bitpos).to_le_bytes()),
        ],
    )
}

/// Schema ids: `dbo` and `sys`.
const DBO_SCHEMA: i32 = 1;
const SYS_SCHEMA: i32 = 4;

fn schobj_row(id: i32, name: &str, schema: i32, kind: &[u8; 2]) -> Vec<u8> {
    base_row(
        SYSSCHOBJS_DEF,
        &[
            ("id", &id.to_le_bytes()),
            ("name", &utf16(name)),
            ("nsid", &schema.to_le_bytes()),
            ("type", kind),
        ],
    )
}

#[allow(clippy::too_many_arguments)]
fn colpar_row(
    object: i32,
    colid: u32,
    name: &str,
    xtype: u8,
    length: i16,
    precision: u8,
    scale: u8,
    collation: u32,
) -> Vec<u8> {
    base_row(
        SYSCOLPARS_DEF,
        &[
            ("id", &object.to_le_bytes()),
            ("number", &0i16.to_le_bytes()),
            ("colid", &colid.to_le_bytes()),
            ("name", &utf16(name)),
            ("xtype", &[xtype]),
            ("utype", &u32::from(xtype).to_le_bytes()),
            ("length", &length.to_le_bytes()),
            ("prec", &[precision]),
            ("scale", &[scale]),
            ("collationid", &collation.to_le_bytes()),
        ],
    )
}

/// A `sys.syscolpars` row of a procedure's parameter whose name is NULL: no variable-length column is written.
fn nameless_parameter_row(object: i32, colid: u32) -> Vec<u8> {
    base_row(
        SYSCOLPARS_DEF,
        &[
            ("id", &object.to_le_bytes()),
            ("number", &1i16.to_le_bytes()),
            ("colid", &colid.to_le_bytes()),
            ("xtype", &[56]),
            ("utype", &56u32.to_le_bytes()),
            ("length", &4i16.to_le_bytes()),
        ],
    )
}

/// How a synthetic table stores its rows.
pub enum TableStorage {
    /// A heap whose IAM page is `iam`, mapping `pages` (single-page slots, at most 8) and `extents` (bit numbers).
    Heap {
        iam: PageId,
        singles: Vec<PageId>,
        extents: Vec<u32>,
    },
    /// A clustered table whose leaf chain starts at `first`.
    Clustered { first: PageId },
}

/// A user table of the synthetic database.
pub struct TableSpec {
    pub id: i32,
    pub name: String,
    pub columns: Vec<ColumnSpec>,
    pub storage: TableStorage,
    pub row_count: i64,
    pub lob_iam: Option<PageId>,
    /// Later releases: the first IAM page of a row-overflow allocation unit, when the table has one.
    pub overflow_iam: Option<PageId>,
    /// Later releases: the object id field of the in-row unit's page headers (see the module documentation).
    pub unit_object: u32,
    /// Later releases: `sys.sysrowsets.cmprlevel` (0 none, 1 row, 2 page).
    pub compression: u8,
    /// Later releases: `sys.sysrowsets.numpart`.
    pub partitions: i32,
    /// Later releases: a second heap or clustered rowset, as a table has one per partition.
    pub second_rowset: bool,
}

impl TableSpec {
    pub fn new(id: i32, name: &str, columns: Vec<ColumnSpec>, storage: TableStorage, row_count: i64) -> Self {
        Self {
            id,
            name: name.into(),
            columns,
            storage,
            row_count,
            lob_iam: None,
            overflow_iam: None,
            // A number of the database's own, distinct per table and from the table ids tests use.
            unit_object: 0x4000_0000 | ((id as u32) << 2),
            compression: 0,
            partitions: 1,
            second_rowset: false,
        }
    }

    /// Later releases: the header ids (object id field, index id field) of the table's in-row, LOB and row-overflow
    /// units' pages.
    pub fn unit_headers(&self) -> [(u32, u16); 3] {
        [
            (self.unit_object, USER_UNIT_INDEX),
            (self.unit_object + 1, USER_UNIT_INDEX),
            (self.unit_object + 2, USER_UNIT_INDEX),
        ]
    }

    /// Later releases: the table's rowset id.
    pub fn rowset_id(&self) -> u64 {
        allocation_unit(self.unit_object + 3, USER_UNIT_INDEX)
    }

    /// Later releases: the unit header ids for a page written with SQL Server 2000's header ids, if they are this
    /// table's (index id 0 or 1: in-row data; 255: text).
    fn translate(&self, object: u32, index: u16) -> Option<(u32, u16)> {
        if object != self.id as u32 {
            return None;
        }
        let [in_row, lob, _] = self.unit_headers();
        match index {
            0 | 1 => Some(in_row),
            255 => Some(lob),
            _ => None,
        }
    }
}

/// The index id field of a user table's unit pages in SQL Server 2017 to 2022 backups.
pub const USER_UNIT_INDEX: u16 = 256;

/// The allocation unit id of pages whose header holds these ids.
pub fn allocation_unit(object: u32, index: u16) -> u64 {
    (u64::from(index) << 48) | (u64::from(object) << 16)
}

/// The backup software major version that writes databases of `version`: 8 for SQL Server 2000, 10 to 16 for SQL
/// Server 2008 to 2022.
pub fn software_major_for(version: u16) -> u8 {
    match version {
        539 => 8,
        655 | 660 | 661 => 10,
        706 => 11,
        782 => 12,
        852 => 13,
        868 | 869 => 14,
        904 => 15,
        957 => 16,
        other => panic!("no release for database version {other}"),
    }
}

/// A synthetic database: its version, name, tables and their pages.
pub struct DatabaseSpec {
    pub version: u16,
    pub name: String,
    pub tables: Vec<TableSpec>,
    /// Data, text and IAM pages of the user tables.
    pub pages: Vec<PageSpec>,
    /// Pages to mark unallocated in the PFS although present.
    pub unallocated: Vec<PageId>,
    /// `sys.syscolpars` rows with a NULL name (object, parameter id), as a procedure's return value has: the record
    /// carries no variable-length column. SQL Server 2008 and later only.
    pub nameless_parameters: Vec<(i32, u32)>,
}

/// A later release's catalog base table: object id, the index id field of its unit's page headers, name, columns
/// and first pages.
type BaseTable = (i32, u16, &'static str, &'static [BaseColumn], &'static [u32]);

// SQL Server 2008 to 2022: the catalog's first pages.
const SYSALLOCUNITS_PAGE: u32 = 16;
const SYSROWSETS_PAGE: u32 = 17;
const SYSRSCOLS_PAGES: [u32; 2] = [18, 19];
const SYSSCHOBJS_PAGE: u32 = 20;
const SYSCOLPARS_PAGES: [u32; 2] = [21, 22];

pub const SYSOBJECTS_PAGE: u32 = 16;
pub const SYSINDEXES_PAGE: u32 = 17;
pub const SYSCOLUMNS_PAGE: u32 = 18;
pub const SYSCOLUMNS_PAGE_2: u32 = 19;
/// Where catalog pages beyond the first ones go; tables built by [`DatabaseSpec::add_heap`] stay below it.
pub const CATALOG_OVERFLOW_PAGE: u32 = 7000;

/// A clustered leaf chain of `object` holding `rows` in order: the pages in `ids` first (each gets at least an even
/// share of the rows), then pages from `overflow` on as needed.
fn leaf_chain(
    ids: &[PageId],
    (object, index): (u32, u16),
    rows: Vec<Vec<u8>>,
    overflow: &mut u32,
) -> Vec<PageSpec> {
    let share = rows.len().div_ceil(ids.len()).max(1);
    let mut groups: Vec<Vec<Vec<u8>>> = vec![Vec::new()];
    let mut used = 96;
    for row in rows {
        let group = groups.last().expect("a group");
        let full = used + row.len() + 2 * (group.len() + 1) > PAGE_SIZE
            || (groups.len() < ids.len() && group.len() >= share);
        if full {
            groups.push(Vec::new());
            used = 96;
        }
        used += row.len();
        groups.last_mut().expect("a group").push(row);
    }
    while groups.len() < ids.len() {
        groups.push(Vec::new());
    }
    let mut page_ids: Vec<PageId> = ids.to_vec();
    while page_ids.len() < groups.len() {
        page_ids.push(pid(*overflow));
        *overflow += 1;
    }
    groups
        .into_iter()
        .enumerate()
        .map(|(i, records)| {
            let mut page = PageSpec::new(page_ids[i], 1, object, index);
            page.prev = if i == 0 { PageId::NULL } else { page_ids[i - 1] };
            page.next = page_ids.get(i + 1).copied().unwrap_or(PageId::NULL);
            page.records = records.into_iter().map(Some).collect();
            page
        })
        .collect()
}

impl DatabaseSpec {
    pub fn new(name: &str) -> Self {
        Self {
            version: 539,
            name: name.into(),
            tables: Vec::new(),
            pages: Vec::new(),
            unallocated: Vec::new(),
            nameless_parameters: Vec::new(),
        }
    }

    /// IAM page records for a heap.
    pub fn iam_page(id: PageId, object: u32, index: u16, singles: &[PageId], extents: &[u32]) -> PageSpec {
        let mut header = vec![0u8; 94];
        put16(&mut header, 2, 94);
        put_page_id(&mut header, 40, PageId { file: 1, page: 0 });
        for (i, &s) in singles.iter().enumerate() {
            put_page_id(&mut header, 46 + 6 * i, s);
        }
        // At least 64 bytes, and as many as the highest extent needs (a real IAM's bitmap maps 64000 extents).
        let bytes = extents
            .iter()
            .map(|&e| e as usize / 8 + 1)
            .max()
            .unwrap_or(0)
            .max(64);
        let mut bitmap = vec![0u8; 4 + bytes];
        let len = bitmap.len() as u16;
        put16(&mut bitmap, 2, len);
        for &e in extents {
            bitmap[4 + e as usize / 8] |= 1 << (e % 8);
        }
        PageSpec::new(id, 10, object, index).record(header).record(bitmap)
    }

    /// All pages: file header, PFS, boot, catalog and the tables' pages.
    pub fn build_pages(&self) -> Vec<Vec<u8>> {
        let mut pages: Vec<PageSpec> = Vec::new();
        pages.push(PageSpec::new(pid(0), 15, 99, 0).record(vec![0; 8]));
        let mut boot = vec![0u8; 52 + 256 + 4];
        let len = boot.len() as u16;
        put16(&mut boot, 2, len);
        put16(&mut boot, 4, self.version);
        put16(&mut boot, 6, self.version);
        let mut name = utf16(&self.name);
        while name.len() < 256 {
            name.push(0x20);
        }
        boot[52..52 + 256].copy_from_slice(&name[..256]);
        pages.push(PageSpec::new(pid(9), 13, 99, 0).record(boot));
        if self.version == 539 {
            self.catalog_2000(&mut pages);
        } else {
            self.catalog_2008(&mut pages);
        }
        pages.extend(self.pages.iter().map(|page| {
            let mut page = page.clone();
            if self.version != 539
                && !page.upgraded
                && let Some((object, index)) = self
                    .tables
                    .iter()
                    .find_map(|t| t.translate(page.object, page.index))
            {
                (page.object, page.index) = (object, index);
            }
            page
        }));

        // PFS: one page per interval of 8088 pages that holds pages (page 1, then 8088, 16176, ...); every present
        // page allocated, IAM pages flagged, and each PFS page allocated in its own entry.
        let mut intervals: BTreeMap<u32, Vec<u8>> = BTreeMap::new();
        let entry = |page: u32| -> (u32, usize) { (page / 8088, 4 + (page % 8088) as usize) };
        for p in &pages {
            let (interval, at) = entry(p.id.page);
            let pfs = intervals.entry(interval).or_insert_with(|| vec![0u8; 4 + 8088]);
            pfs[at] = if p.kind == 10 { 0x50 } else { 0x40 };
        }
        for u in &self.unallocated {
            let (interval, at) = entry(u.page);
            if let Some(pfs) = intervals.get_mut(&interval) {
                pfs[at] = 0;
            }
        }
        for (interval, mut pfs) in intervals {
            let len = pfs.len() as u16;
            put16(&mut pfs, 2, len);
            let page = if interval == 0 { 1 } else { interval * 8088 };
            pfs[4 + (page % 8088) as usize] = 0x40;
            pages.push(PageSpec::new(pid(page), 11, 99, 0).record(pfs));
        }
        pages.sort_by_key(|p| p.id);
        pages.iter().map(PageSpec::build).collect()
    }

    /// SQL Server 2000's catalog: `sysobjects`, `sysindexes` and `syscolumns`.
    fn catalog_2000(&self, pages: &mut Vec<PageSpec>) {
        // Catalog pages past the first ones a chain needs take numbers from CATALOG_OVERFLOW_PAGE on.
        let mut overflow = CATALOG_OVERFLOW_PAGE;
        let mut objects = vec![
            sysobjects_row(1, "sysobjects", b"S "),
            sysobjects_row(2, "sysindexes", b"S "),
            sysobjects_row(3, "syscolumns", b"S "),
        ];
        objects.extend(self.tables.iter().map(|t| sysobjects_row(t.id, &t.name, b"U ")));
        pages.extend(leaf_chain(
            &[pid(SYSOBJECTS_PAGE)],
            (1, 0),
            objects,
            &mut overflow,
        ));

        let mut indexes = vec![
            sysindexes_row(1, 1, pid(SYSOBJECTS_PAGE), PageId::NULL, 0),
            sysindexes_row(2, 1, pid(SYSINDEXES_PAGE), PageId::NULL, 0),
            sysindexes_row(3, 1, pid(SYSCOLUMNS_PAGE), PageId::NULL, 0),
        ];
        for t in &self.tables {
            indexes.push(match &t.storage {
                TableStorage::Heap { iam, .. } => sysindexes_row(t.id, 0, PageId::NULL, *iam, t.row_count),
                TableStorage::Clustered { first } => {
                    sysindexes_row(t.id, 1, *first, PageId::NULL, t.row_count)
                }
            });
            if let Some(lob) = t.lob_iam {
                indexes.push(sysindexes_row(t.id, 255, PageId::NULL, lob, 0));
            }
        }
        pages.extend(leaf_chain(
            &[pid(SYSINDEXES_PAGE)],
            (2, 0),
            indexes,
            &mut overflow,
        ));

        // syscolumns over at least two linked pages, to exercise the leaf chain.
        let mut rows: Vec<Vec<u8>> = system_columns()
            .iter()
            .map(|(t, c)| syscolumns_row(*t, c))
            .collect();
        for t in &self.tables {
            rows.extend(t.columns.iter().map(|c| syscolumns_row(t.id, c)));
        }
        pages.extend(leaf_chain(
            &[pid(SYSCOLUMNS_PAGE), pid(SYSCOLUMNS_PAGE_2)],
            (3, 0),
            rows,
            &mut overflow,
        ));
    }

    /// The catalog of SQL Server 2008 to 2022: `sys.sysallocunits`, `sys.sysrowsets`, `sys.sysrscols`,
    /// `sys.sysschobjs` and `sys.syscolpars`, each describing itself in `sys.sysrscols`.
    fn catalog_2008(&self, pages: &mut Vec<PageSpec>) {
        let mut overflow = CATALOG_OVERFLOW_PAGE;
        // The header ids of each base table's unit: index id field 0 for the bootstrap tables, 1 for the others.
        let bases: [BaseTable; 5] = [
            (7, 0, "sysallocunits", SYSALLOCUNITS_DEF, &[SYSALLOCUNITS_PAGE]),
            (5, 0, "sysrowsets", SYSROWSETS_DEF, &[SYSROWSETS_PAGE]),
            (3, 0, "sysrscols", SYSRSCOLS_DEF, &SYSRSCOLS_PAGES),
            (34, 1, "sysschobjs", SYSSCHOBJS_DEF, &[SYSSCHOBJS_PAGE]),
            (41, 1, "syscolpars", SYSCOLPARS_DEF, &SYSCOLPARS_PAGES),
        ];

        let mut units = Vec::new();
        let mut rowsets = Vec::new();
        let mut rscols = Vec::new();
        let mut objects = Vec::new();
        let mut colpars = Vec::new();
        for &(object, index, name, def, first) in &bases {
            let id = allocation_unit(object as u32, index);
            units.push(unit_row(id, 1, id, pid(first[0]), PageId::NULL));
            rowsets.push(rowset_row(id, object, 1, 1, 0, 0));
            for (i, (column, offset)) in def.iter().zip(base_offsets(def)).enumerate() {
                let colid = i as u32 + 1;
                // The clustered key (the first column here) has bits above the low 16 of its offset set.
                let offset = i32::from(offset) | if colid == 1 { 1 << 16 } else { 0 };
                rscols.push(rscol_row(id, colid, column.1, column.2, offset, colid, 0));
                colpars.push(colpar_row(object, colid, column.0, column.1, column.2, 0, 0, 0));
            }
            objects.push(schobj_row(object, name, SYS_SCHEMA, b"S "));
        }
        // Tables of the sys schema listed as user tables, with no rowset in the database.
        objects.push(schobj_row(-463_397_375, "trace_xe_action_map", SYS_SCHEMA, b"U "));
        objects.push(schobj_row(-319_884_821, "trace_xe_event_map", SYS_SCHEMA, b"U "));
        for t in &self.tables {
            let rowset = t.rowset_id();
            let [in_row, lob, row_overflow] = t.unit_headers();
            let (index, first, first_iam) = match &t.storage {
                TableStorage::Heap { iam, singles, .. } => {
                    (0, singles.first().copied().unwrap_or(PageId::NULL), *iam)
                }
                TableStorage::Clustered { first } => (1, *first, PageId::NULL),
            };
            units.push(unit_row(
                allocation_unit(in_row.0, in_row.1),
                1,
                rowset,
                first,
                first_iam,
            ));
            if let Some(iam) = t.lob_iam {
                units.push(unit_row(
                    allocation_unit(lob.0, lob.1),
                    2,
                    rowset,
                    PageId::NULL,
                    iam,
                ));
            }
            if let Some(iam) = t.overflow_iam {
                units.push(unit_row(
                    allocation_unit(row_overflow.0, row_overflow.1),
                    3,
                    rowset,
                    PageId::NULL,
                    iam,
                ));
            }
            rowsets.push(rowset_row(
                rowset,
                t.id,
                index,
                t.partitions,
                t.row_count,
                t.compression,
            ));
            if t.second_rowset {
                rowsets.push(rowset_row(rowset + 1, t.id, index, 1, 0, 0));
            }
            for c in &t.columns {
                if !c.computed {
                    rscols.push(rscol_row(
                        rowset,
                        c.colid as u32,
                        c.xtype,
                        c.length,
                        i32::from(c.xoffset),
                        c.colid as u32,
                        c.bitpos,
                    ));
                }
                colpars.push(colpar_row(
                    t.id,
                    c.colid as u32,
                    &c.name,
                    c.xtype,
                    c.length,
                    c.precision,
                    c.scale,
                    c.collation,
                ));
            }
            objects.push(schobj_row(t.id, &t.name, DBO_SCHEMA, b"U "));
        }
        colpars.extend(
            self.nameless_parameters
                .iter()
                .map(|&(object, colid)| nameless_parameter_row(object, colid)),
        );
        for (rows, (object, index, _, _, first)) in
            [units, rowsets, rscols, objects, colpars].into_iter().zip(bases)
        {
            let ids: Vec<PageId> = first.iter().map(|&p| pid(p)).collect();
            pages.extend(leaf_chain(&ids, (object as u32, index), rows, &mut overflow));
        }
    }

    /// The data file as the backup stream carries it: [`stream_of`] the built pages, then two never-formatted pages.
    pub fn data_stream(&self) -> Vec<u8> {
        let mut out = stream_of(&self.build_pages());
        // Two never-formatted pages, as a backup writes them.
        out.extend(std::iter::repeat_n(0u8, 2 * PAGE_SIZE));
        out
    }
}

/// Pages as a backup's data stream carries them: the extents that hold pages, in page order, each whole (zero pages
/// for the gaps inside an extent), so every page keeps its place within its extent (SVD-143). `pages` are in page
/// order.
pub fn stream_of(pages: &[Vec<u8>]) -> Vec<u8> {
    let mut out = Vec::new();
    let mut extent = None;
    let mut next = 0;
    for p in pages {
        let id = u32::from_le_bytes([p[32], p[33], p[34], p[35]]);
        if extent != Some(id / 8) {
            // Close the previous extent, then start this page's.
            while extent.is_some() && next % 8 != 0 {
                out.extend(std::iter::repeat_n(0u8, PAGE_SIZE));
                next += 1;
            }
            extent = Some(id / 8);
            next = id / 8 * 8;
        }
        while next < id {
            out.extend(std::iter::repeat_n(0u8, PAGE_SIZE));
            next += 1;
        }
        out.extend_from_slice(p);
        next += 1;
    }
    while next % 8 != 0 {
        out.extend(std::iter::repeat_n(0u8, PAGE_SIZE));
        next += 1;
    }
    out
}

/// Options for the container.
#[derive(Clone, Copy, Default)]
pub struct ContainerOptions {
    pub set_attributes: Option<u32>,
    pub block_attributes: u32,
    pub stream_media_attributes: u16,
    pub omit_data: bool,
    pub software_compression: u16,
    /// The SSET's backup software major version; 8 (SQL Server 2000) when `None`.
    pub software_major: Option<u8>,
    /// The TAPE block's media sequence number; 1 when `None`.
    pub media_sequence: Option<u16>,
    /// Bytes of log stream in the `MSTL` block.
    pub log_bytes: usize,
    /// The `MSCI` block's offset to its first stream; 56 when `None`.
    pub info_first_event: Option<u16>,
    /// Writes the data file in one stream that is not variable-length, in place of two pieces.
    pub whole_data_stream: bool,
}

/// The media write date the fixture's SSET carries: 2003-04-05 06:07:08, as MTF_DATE_TIME.
pub const WRITTEN: [u8; 5] = {
    let v: u64 = (2003 << 26) | (4 << 22) | (5 << 17) | (6 << 12) | (7 << 6) | 8;
    [
        (v >> 32) as u8,
        (v >> 24) as u8,
        (v >> 16) as u8,
        (v >> 8) as u8,
        v as u8,
    ]
};

fn dblk(kind: &[u8; 4], attributes: u32, fixed: &[u8], first_event: u16, string_type: u8) -> Vec<u8> {
    let mut b = vec![0u8; usize::from(first_event).max(DB_HEADER_LEN + fixed.len())];
    b[0..4].copy_from_slice(kind);
    put32(&mut b, 4, attributes);
    put16(&mut b, 8, first_event);
    b[48] = string_type;
    b[52..52 + fixed.len()].copy_from_slice(fixed);
    let sum = xor_words(&b, 25);
    put16(&mut b, 50, sum);
    b
}

fn stream(id: &[u8; 4], media: u16, data: &[u8]) -> Vec<u8> {
    let mut h = vec![0u8; 22];
    h[0..4].copy_from_slice(id);
    put16(&mut h, 6, media);
    h[8..16].copy_from_slice(&(data.len() as u64).to_le_bytes());
    let sum = xor_words(&h, 10);
    put16(&mut h, 20, sum);
    h.extend_from_slice(data);
    while !h.len().is_multiple_of(4) {
        h.push(0);
    }
    h
}

/// Appends a SPAD stream that brings `out` to a multiple of 1024 bytes.
fn spad(out: &mut Vec<u8>) {
    let after_header = out.len() + 22;
    let target = after_header.next_multiple_of(1024);
    out.extend(stream(b"SPAD", 0, &vec![0u8; target - after_header]));
}

/// Wraps a data file stream in an MTF container shaped like a SQL Server 2000 full backup.
pub fn container(data: &[u8], options: ContainerOptions) -> Vec<u8> {
    let mut out = Vec::new();
    // TAPE: soft filemark size 1 (512 bytes), format logical block 1024, MTF major 1.
    let mut tape = vec![0u8; 42];
    put32(&mut tape, 4, 1);
    put16(&mut tape, 8, options.media_sequence.unwrap_or(1));
    put16(&mut tape, 12, 1);
    put16(&mut tape, 32, 1024);
    tape[41] = 1;
    out.extend(dblk(b"TAPE", options.block_attributes, &tape, 96, 2));
    spad(&mut out);
    out.extend(dblk(b"SFMB", 0, &[0; 8], 512, 0));
    let mut sset = vec![0u8; 46];
    put32(&mut sset, 0, options.set_attributes.unwrap_or(1 << 2));
    put16(&mut sset, 6, options.software_compression);
    sset[36..41].copy_from_slice(&WRITTEN);
    sset[41] = options.software_major.unwrap_or(8);
    sset[43] = 127;
    out.extend(dblk(b"SSET", 0, &sset, 100, 2));
    spad(&mut out);
    out.extend(dblk(b"MSCI", 0, &[], options.info_first_event.unwrap_or(56), 0));
    out.extend(stream(b"MQCI", 0, &[0; 16]));
    spad(&mut out);
    if !options.omit_data {
        out.extend(dblk(b"MSDA", 0, &[0, 0, 0, 0, 0, 0, 1, 0], 60, 0));
        let header_end = out.len() + 22;
        let pad = (512 - header_end % 512) % 512;
        let mut payload = vec![0u8; pad];
        payload.extend_from_slice(data);
        if options.whole_data_stream {
            out.extend(stream(b"MQDA", options.stream_media_attributes, &payload));
        } else {
            out.extend(stream(b"MQDA", 0x2 | options.stream_media_attributes, &payload));
            out.extend(stream(b"MQDA", 0x6, &[]));
        }
        spad(&mut out);
        // SQL Server 2019 and 2022 write the data file's first 16 pages again in a second data block.
        if options.software_major.is_some_and(|major| major >= 15) {
            out.extend(dblk(b"MSDA", 0, &[0, 0, 0, 0, 0, 0, 1, 0], 60, 0));
            let header_end = out.len() + 22;
            let pad = (512 - header_end % 512) % 512;
            let mut payload = vec![0u8; pad];
            payload.extend_from_slice(&data[..data.len().min(16 * PAGE_SIZE)]);
            out.extend(stream(b"MQDA", 0x2, &payload));
            out.extend(stream(b"MQDA", 0x6, &[]));
            spad(&mut out);
        }
    }
    out.extend(dblk(b"MSTL", 0, &[], 128, 0));
    if options.log_bytes > 0 {
        out.extend(stream(b"MQTL", 0, &vec![0u8; options.log_bytes]));
    }
    spad(&mut out);
    out.extend(dblk(b"ESET", 0, &[], 88, 0));
    spad(&mut out);
    out.extend(dblk(b"SFMB", 0, &[0; 8], 512, 0));
    out
}

/// A column of a table built by [`DatabaseSpec::add_heap`]: name, type id, stored length, scale, whether it is
/// fixed-length, and whether its variable-length values carry the complex bit (an in-row root or text pointer).
#[derive(Clone)]
pub struct HeapColumn {
    pub name: String,
    pub xtype: u8,
    pub length: i16,
    pub precision: u8,
    pub scale: u8,
    pub fixed: bool,
    pub complex: bool,
}

impl HeapColumn {
    fn new(name: &str, xtype: u8, length: i16, fixed: bool) -> Self {
        Self {
            name: name.into(),
            xtype,
            length,
            precision: 0,
            scale: 0,
            fixed,
            complex: false,
        }
    }
    pub fn tinyint(name: &str) -> Self {
        Self::new(name, 48, 1, true)
    }
    pub fn smallint(name: &str) -> Self {
        Self::new(name, 52, 2, true)
    }
    pub fn int(name: &str) -> Self {
        Self::new(name, 56, 4, true)
    }
    pub fn real(name: &str) -> Self {
        Self::new(name, 59, 4, true)
    }
    pub fn float(name: &str) -> Self {
        Self::new(name, 62, 8, true)
    }
    pub fn money(name: &str) -> Self {
        Self::new(name, 60, 8, true)
    }
    pub fn char(name: &str, length: i16) -> Self {
        Self::new(name, 175, length, true)
    }
    pub fn varchar(name: &str, length: i16) -> Self {
        Self::new(name, 167, length, false)
    }
    pub fn nvarchar(name: &str, characters: i16) -> Self {
        Self::new(name, 231, 2 * characters, false)
    }
    pub fn decimal(name: &str, precision: u8, scale: u8, length: i16) -> Self {
        let mut c = Self::new(name, 106, length, true);
        c.precision = precision;
        c.scale = scale;
        c
    }
}

impl DatabaseSpec {
    /// Adds a heap table `name` with object id `id`: its records (cells as stored bytes, `None` for NULL; trailing
    /// NULL variable-length columns are left out of the record, as SQL Server writes them) packed into pages from
    /// `first_page` on, mapped by an IAM page (single-page slots up to eight pages, whole extents beyond).
    /// Returns the next free page number.
    pub fn add_heap(
        &mut self,
        id: i32,
        name: &str,
        columns: &[HeapColumn],
        rows: &[Vec<Option<Vec<u8>>>],
        first_page: u32,
    ) -> u32 {
        let mut specs = Vec::new();
        let (mut fixed_at, mut var_index) = (4i16, 0i16);
        for (i, c) in columns.iter().enumerate() {
            let xoffset = if c.fixed {
                let at = fixed_at;
                fixed_at += c.length;
                at
            } else {
                var_index += 1;
                -var_index
            };
            let mut spec = ColumnSpec::new(&c.name, c.xtype, c.length, i as i16 + 1, xoffset);
            spec.precision = c.precision;
            spec.scale = c.scale;
            if matches!(c.xtype, 167 | 175 | 35) {
                spec.collation = 0x3400_D008;
            }
            specs.push(spec);
        }
        let records: Vec<Vec<u8>> = rows
            .iter()
            .map(|row| {
                assert_eq!(row.len(), columns.len(), "{name}: row width");
                let mut fixed = Vec::new();
                let mut vars: Vec<(&[u8], bool)> = Vec::new();
                let mut nulls = Vec::new();
                let mut last_var = 0;
                for (i, (c, cell)) in columns.iter().zip(row).enumerate() {
                    if cell.is_none() {
                        nulls.push(i);
                    }
                    if c.fixed {
                        let len = c.length as usize;
                        match cell {
                            Some(bytes) => {
                                assert_eq!(bytes.len(), len, "{name}.{}: fixed width", c.name);
                                fixed.extend_from_slice(bytes);
                            }
                            None => fixed.extend(std::iter::repeat_n(0, len)),
                        }
                    } else {
                        vars.push((cell.as_deref().unwrap_or(&[]), c.complex));
                        if cell.is_some() {
                            last_var = vars.len();
                        }
                    }
                }
                data_record(&fixed, columns.len() as u16, &nulls, &vars[..last_var])
            })
            .collect();
        // Pack the records into pages.
        let mut pages: Vec<Vec<Vec<u8>>> = vec![Vec::new()];
        let mut used = 96;
        for record in records {
            if used + record.len() + 2 * (pages.last().map_or(0, Vec::len) + 1) > PAGE_SIZE {
                pages.push(Vec::new());
                used = 96;
            }
            used += record.len();
            pages.last_mut().expect("a page").push(record);
        }
        let iam = pid(first_page);
        let mut next = first_page + 1;
        // A PFS page keeps its place (page 1, then every 8088th page): data pages go around it.
        let data_pages = |from: u32| -> Vec<PageId> {
            (from..)
                .filter(|&page| page != 1 && (page < 8088 || !page.is_multiple_of(8088)))
                .take(pages.len())
                .map(pid)
                .collect()
        };
        let (singles, extents, data_ids): (Vec<PageId>, Vec<u32>, Vec<PageId>) = if pages.len() <= 8 {
            let ids = data_pages(next);
            next = ids.last().map_or(next, |id| id.page + 1);
            (ids.clone(), Vec::new(), ids)
        } else {
            let start = next.next_multiple_of(8);
            let ids = data_pages(start);
            let end = ids.last().map_or(start, |id| id.page + 1);
            let extents = (start / 8..end.div_ceil(8)).collect();
            next = end.next_multiple_of(8);
            (Vec::new(), extents, ids)
        };
        assert!(
            next < CATALOG_OVERFLOW_PAGE || first_page >= CATALOG_OVERFLOW_PAGE + 1000,
            "tables stay below the catalog's overflow pages, or well past them"
        );
        self.pages
            .push(DatabaseSpec::iam_page(iam, id as u32, 0, &singles, &extents));
        for (page_id, records) in data_ids.iter().zip(pages) {
            let mut page = PageSpec::new(*page_id, 1, id as u32, 0);
            page.records = records.into_iter().map(Some).collect();
            self.pages.push(page);
        }
        self.tables.push(TableSpec::new(
            id,
            name,
            specs,
            TableStorage::Heap {
                iam,
                singles,
                extents,
            },
            rows.len() as i64,
        ));
        next
    }
}
