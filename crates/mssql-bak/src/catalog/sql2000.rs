//! The system catalog of a SQL Server 2000 database (internal database version 539).
//!
//! SQL Server 2000 keeps its catalog in system tables that are clustered tables themselves: `sysobjects`
//! (object id 1), `sysindexes` (2) and `syscolumns` (3). In this version a page header's object id and index id are
//! the owning table's. `sysindexes` holds, per table and index, the first leaf page (`first`), the root page, the
//! first IAM page (`FirstIAM`) and the data row count (`rowcnt`): index id 0 is a heap, 1 a clustered index, 255 the
//! table's text and image data. `syscolumns` holds each column's type, length, position in the record (`xoffset`:
//! the byte offset of a fixed-length column, or −n for the n-th variable-length column) and bit position.
//!
//! The reader starts from the leaf pages of `sysindexes` (data pages of object 2, index 0, with no previous page),
//! decoding them with the column offsets this module expects, and accepts the start page only when `sysindexes`
//! names it as its own first page. It then checks these expected offsets against the catalog's own description of
//! `sysobjects`, `sysindexes` and `syscolumns`, and refuses the database if any differs.

use super::{BootInfo, Column, Compression, Owner, Storage, Table, i16_at, i32_at, i64_at, unicode_var};
use crate::{
    error::{Error, Result},
    page::{PageId, PageStore, kind, le16, le32},
    table::walk_leaf_chain,
    value::SqlType,
};

const SYSOBJECTS: i32 = 1;
const SYSINDEXES: i32 = 2;
const SYSCOLUMNS: i32 = 3;
pub(super) const BOOT_PAGE: PageId = PageId { file: 1, page: 9 };

/// A fixed-length catalog column the reader relies on: name, record offset, type id, length.
struct Expected {
    name: &'static str,
    offset: i16,
    xtype: u8,
    length: i16,
}

const fn fixed(name: &'static str, offset: i16, xtype: u8, length: i16) -> Expected {
    Expected {
        name,
        offset,
        xtype,
        length,
    }
}

const SYSOBJECTS_COLUMNS: &[Expected] = &[
    fixed("name", -1, 231, 256),
    fixed("id", 4, 56, 4),
    fixed("xtype", 8, 175, 2),
];
const SYSINDEXES_COLUMNS: &[Expected] = &[
    fixed("id", 4, 56, 4),
    fixed("status", 8, 56, 4),
    fixed("first", 12, 173, 6),
    fixed("indid", 18, 52, 2),
    fixed("root", 20, 173, 6),
    fixed("rowcnt", 44, 127, 8),
    fixed("FirstIAM", 68, 173, 6),
    fixed("name", -2, 231, 256),
];
const SYSCOLUMNS_COLUMNS: &[Expected] = &[
    fixed("name", -1, 231, 256),
    fixed("id", 4, 56, 4),
    fixed("xtype", 8, 48, 1),
    fixed("typestat", 9, 48, 1),
    fixed("length", 12, 52, 2),
    fixed("xprec", 14, 48, 1),
    fixed("xscale", 15, 48, 1),
    fixed("colid", 16, 52, 2),
    fixed("xoffset", 18, 52, 2),
    fixed("bitpos", 20, 48, 1),
    fixed("colstat", 22, 52, 2),
    fixed("collationid", 38, 56, 4),
];

/// Reads the boot page (1:9): its single record holds the database version at record offset 4, the version it
/// was created with at 6, and the database name (UTF-16, padded) at 52.
pub(crate) fn read_boot(store: &PageStore) -> Result<BootInfo> {
    let page = store
        .page(BOOT_PAGE)
        .map_err(|e| Error::malformed(format!("boot page: {}", e.message())))?;
    if page.kind() != kind::BOOT {
        return Err(Error::malformed(format!(
            "page {BOOT_PAGE} is not a boot page (type {})",
            page.kind()
        )));
    }
    let start = page
        .slot(0)?
        .ok_or_else(|| Error::malformed("boot page has no record"))?;
    let bytes = page.bytes();
    if start + 52 + 256 > page.record_limit() {
        return Err(Error::malformed("boot record too short"));
    }
    let version = le16(bytes, start + 4);
    let create_version = le16(bytes, start + 6);
    let units: Vec<u16> = (0..128).map(|i| le16(bytes, start + 52 + 2 * i)).collect();
    let end = units
        .iter()
        .rposition(|&u| !matches!(u, 0 | 0x20 | 0x2020))
        .map_or(0, |i| i + 1);
    let name = String::from_utf16_lossy(&units[..end]);
    Ok(BootInfo {
        version: Some(version),
        create_version: Some(create_version),
        name: Some(name),
    })
}

/// One `sysindexes` row, the fields this reader uses.
#[derive(Debug, Clone)]
pub(crate) struct IndexRow {
    pub id: i32,
    pub indid: i16,
    pub first: PageId,
    pub first_iam: PageId,
    pub row_count: i64,
}

fn read_sysindexes(store: &PageStore, first: PageId) -> Result<Vec<IndexRow>> {
    let mut rows = Vec::new();
    walk_leaf_chain(store, Owner::Object(SYSINDEXES), first, |r| {
        rows.push(IndexRow {
            id: i32_at(r.fixed(4, 4)?),
            indid: i16_at(r.fixed(18, 2)?),
            first: PageId::from_bytes(r.fixed(12, 6)?),
            first_iam: PageId::from_bytes(r.fixed(68, 6)?),
            row_count: i64_at(r.fixed(44, 8)?),
        });
        Ok(())
    })?;
    Ok(rows)
}

/// Finds `sysindexes`' first leaf page from the page headers and checks it against `sysindexes` itself.
fn find_sysindexes(store: &PageStore) -> Result<Vec<IndexRow>> {
    let mut found = None;
    for id in store.ids() {
        let h = store.header(id)?;
        let candidate = h[1] == kind::DATA
            && h[3] == 0
            && le16(&h, 6) == 0
            && le32(&h, 24) == SYSINDEXES as u32
            && PageId::from_bytes(&h[8..14]).is_null();
        if !candidate {
            continue;
        }
        let Ok(rows) = read_sysindexes(store, id) else {
            continue;
        };
        if rows
            .iter()
            .any(|r| r.id == SYSINDEXES && r.indid == 1 && r.first == id)
        {
            if found.is_some() {
                return Err(Error::malformed("two page chains both claim to be sysindexes"));
            }
            found = Some(rows);
        }
    }
    found.ok_or_else(|| Error::malformed("sysindexes not found"))
}

struct RawColumn {
    table: i32,
    column: Column,
}

/// The catalog: every user table and its columns.
pub(crate) fn read_tables(store: &PageStore) -> Result<Vec<Table>> {
    let indexes = find_sysindexes(store)?;
    let first_of = |object: i32| {
        indexes
            .iter()
            .find(|r| r.id == object && r.indid == 1)
            .map(|r| r.first)
            .ok_or_else(|| Error::malformed(format!("sysindexes has no clustered index for object {object}")))
    };

    let mut columns = Vec::new();
    walk_leaf_chain(store, Owner::Object(SYSCOLUMNS), first_of(SYSCOLUMNS)?, |r| {
        let colstat = i16_at(r.fixed(22, 2)?);
        let typestat = r.fixed(9, 1)?[0];
        let colid = i16_at(r.fixed(16, 2)?) as u16;
        columns.push(RawColumn {
            table: i32_at(r.fixed(4, 4)?),
            column: Column {
                name: unicode_var(r, 1, "column name")?,
                colid,
                sql_type: SqlType::from_xtype(r.fixed(8, 1)?[0]),
                length: i16_at(r.fixed(12, 2)?) as u16,
                precision: r.fixed(14, 1)?[0],
                scale: r.fixed(15, 1)?[0],
                nullable: typestat & 1 == 0,
                computed: colstat & 4 != 0,
                collation_id: i32_at(r.fixed(38, 4)?) as u32,
                is_max: false,
                xoffset: i16_at(r.fixed(18, 2)?),
                bitpos: r.fixed(20, 1)?[0],
                // SQL Server 2000 gives each column the null bit of its column id.
                nullbit: colid,
            },
        });
        Ok(())
    })?;
    columns.sort_by_key(|c| (c.table, c.column.colid));

    for (object, table_name, expected) in [
        (SYSOBJECTS, "sysobjects", SYSOBJECTS_COLUMNS),
        (SYSINDEXES, "sysindexes", SYSINDEXES_COLUMNS),
        (SYSCOLUMNS, "syscolumns", SYSCOLUMNS_COLUMNS),
    ] {
        for e in expected {
            let found = columns
                .iter()
                .find(|c| c.table == object && c.column.name == e.name);
            let ok = found.is_some_and(|c| {
                c.column.xoffset == e.offset
                    && SqlType::from_xtype(e.xtype) == c.column.sql_type
                    && c.column.length as i16 == e.length
            });
            if !ok {
                return Err(Error::unsupported(format!(
                    "{table_name}.{} is not stored where SQL Server 2000 keeps it",
                    e.name
                )));
            }
        }
    }

    let mut objects = Vec::new();
    walk_leaf_chain(store, Owner::Object(SYSOBJECTS), first_of(SYSOBJECTS)?, |r| {
        let kind = r.fixed(8, 2)?;
        if kind == b"U " {
            objects.push((i32_at(r.fixed(4, 4)?), unicode_var(r, 1, "object name")?));
        }
        Ok(())
    })?;

    let mut tables = Vec::new();
    for (id, name) in objects {
        let data = indexes
            .iter()
            .find(|r| r.id == id && (r.indid == 0 || r.indid == 1))
            .ok_or_else(|| Error::malformed(format!("table {name} has no heap or clustered index row")))?;
        let storage = if data.indid == 0 {
            Storage::Heap {
                first_iam: data.first_iam,
            }
        } else {
            Storage::Clustered {
                first: data.first,
                first_iam: data.first_iam,
            }
        };
        let lob_first_iam = indexes
            .iter()
            .find(|r| r.id == id && r.indid == 255)
            .map(|r| r.first_iam);
        let table_columns: Vec<Column> = columns
            .iter()
            .filter(|c| c.table == id)
            .map(|c| c.column.clone())
            .collect();
        if table_columns.is_empty() {
            return Err(Error::malformed(format!("table {name} has no columns")));
        }
        tables.push(Table {
            id,
            name,
            columns: table_columns,
            storage,
            catalog_row_count: data.row_count,
            lob_first_iam,
            // SQL Server 2000 has no data compression.
            compression: Compression::None,
            owner: Owner::Object(id),
            off_row_units: Vec::new(),
            refusal: None,
        });
    }
    tables.sort_by_key(|t| t.name.to_ascii_lowercase());
    Ok(tables)
}
