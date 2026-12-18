//! The system catalog of SQL Server 2008 to 2022 (internal database versions 655 to 957).
//!
//! These releases keep the catalog in hidden system base tables, each a clustered table (index 1) whose pages name
//! its allocation unit in their headers. As SQL Server 2017, 2019 and 2022 backups show, the bootstrap tables
//! `sys.sysallocunits`, `sys.sysrowsets` and `sys.sysrscols` have the allocation unit and rowset id
//! `object id << 16` (index id field 0 in their page headers); the other catalog tables are found through
//! `sys.sysrowsets` (for `sys.sysschobjs` and `sys.syscolpars` the id is `1 << 48 | object id << 16`). User tables'
//! units carry ids of the database's own numbering (index id field 256), found the same way:
//!
//! - `sys.sysallocunits` (object 7): one row per allocation unit: its id (`auid`), type (1 in-row data, 2 LOB data,
//!   3 row-overflow data), owner (`ownerid`: the rowset), and its first page, root page and first IAM page;
//! - `sys.sysrowsets` (object 5): one row per rowset (a partition of a heap or index): its id, the object
//!   (`idmajor`) and index (`idminor`: 0 a heap, 1 a clustered index) it belongs to, its partition count, row count
//!   and compression level (`cmprlevel`, the `data_compression` of `sys.partitions`);
//! - `sys.sysrscols` (object 3): one row per rowset column, with its record offset (a byte offset for a fixed-length
//!   column, −n for the n-th variable-length column), null bit and bit position; `rscolid` is the table's column
//!   id;
//! - `sys.sysschobjs` (object 34): one row per object: id, name, schema (`nsid`) and type (`U ` a user table);
//! - `sys.syscolpars` (object 41): one row per column: object id, column id, name, type, length (−1 for the `max`
//!   types), precision, scale and collation.
//!
//! The column order of these tables is published; their storage types are published for SQL Server 2005, and the
//! record offsets below follow from them for the columns this reader uses. Before relying on any of them, the reader
//! checks each against `sys.sysrscols`' own description of these five tables (offset, type and null bit), and refuses
//! the database if one differs; in `sys.sysrscols.offset` only the low 16 bits are the offset (a clustered key
//! column has bits set above them). Every catalog chain is found from `sys.sysallocunits`, whose first page is found
//! from the page headers and accepted only when `sys.sysallocunits` names it as its own first page.
//!
//! `sys.sysschobjs` lists two tables of the `sys` schema as user tables (`trace_xe_action_map` and
//! `trace_xe_event_map`) that have no rowset in the database; they are left out.

use super::{Column, Compression, Owner, Storage, Table, i16_at, i32_at, i64_at, unicode_var};
use crate::{
    error::{Error, Result},
    page::{PageId, PageStore, header_allocation_unit, kind},
    table::walk_leaf_chain,
    value::SqlType,
};

const SYSRSCOLS: i32 = 3;
const SYSROWSETS: i32 = 5;
const SYSALLOCUNITS: i32 = 7;
const SYSSCHOBJS: i32 = 34;
const SYSCOLPARS: i32 = 41;
/// The schema id of `sys`.
const SYS_SCHEMA: i32 = 4;

/// Allocation unit types (`sys.allocation_units.type`).
const IN_ROW_DATA: u8 = 1;
const LOB_DATA: u8 = 2;
const ROW_OVERFLOW_DATA: u8 = 3;

/// A catalog column the reader relies on: its column id, name, record offset and type id.
struct Expected {
    colid: u32,
    name: &'static str,
    offset: i16,
    xtype: u8,
}

const fn at(colid: u32, name: &'static str, offset: i16, xtype: u8) -> Expected {
    Expected {
        colid,
        name,
        offset,
        xtype,
    }
}

const BIGINT: u8 = 127;
const INT: u8 = 56;
const SMALLINT: u8 = 52;
const TINYINT: u8 = 48;
const BINARY: u8 = 173;
const CHAR: u8 = 175;
const NVARCHAR: u8 = 231;

const SYSALLOCUNITS_COLUMNS: &[Expected] = &[
    at(1, "auid", 4, BIGINT),
    at(2, "type", 12, TINYINT),
    at(3, "ownerid", 13, BIGINT),
    at(6, "pgfirst", 27, BINARY),
    at(8, "pgfirstiam", 39, BINARY),
];
const SYSROWSETS_COLUMNS: &[Expected] = &[
    at(1, "rowsetid", 4, BIGINT),
    at(3, "idmajor", 13, INT),
    at(4, "idminor", 17, INT),
    at(5, "numpart", 21, INT),
    at(8, "rcrows", 31, BIGINT),
    at(9, "cmprlevel", 39, TINYINT),
];
const SYSRSCOLS_COLUMNS: &[Expected] = &[
    at(1, "rsid", 4, BIGINT),
    at(2, "rscolid", 12, INT),
    at(5, "ti", 28, INT),
    at(10, "offset", 44, INT),
    at(11, "nullbit", 48, INT),
    at(12, "bitpos", 52, SMALLINT),
];
const SYSSCHOBJS_COLUMNS: &[Expected] = &[
    at(1, "id", 4, INT),
    at(2, "name", -1, NVARCHAR),
    at(3, "nsid", 8, INT),
    at(6, "type", 17, CHAR),
];
const SYSCOLPARS_COLUMNS: &[Expected] = &[
    at(1, "id", 4, INT),
    at(2, "number", 8, SMALLINT),
    at(3, "colid", 10, INT),
    at(4, "name", -1, NVARCHAR),
    at(5, "xtype", 14, TINYINT),
    at(7, "length", 19, SMALLINT),
    at(8, "prec", 21, TINYINT),
    at(9, "scale", 22, TINYINT),
    at(10, "collationid", 23, INT),
];

fn u64_at(b: &[u8]) -> u64 {
    i64_at(b) as u64
}

/// One `sys.sysallocunits` row.
#[derive(Debug, Clone)]
struct Unit {
    id: u64,
    kind: u8,
    owner: u64,
    first: PageId,
    first_iam: PageId,
}

/// One `sys.sysrowsets` row.
#[derive(Debug, Clone)]
struct Rowset {
    id: u64,
    object: i32,
    index: i32,
    partitions: i32,
    rows: i64,
    compression: u8,
}

/// One `sys.sysrscols` row: the low 16 bits of `offset` and `nullbit` and the low byte of `bitpos` and `ti` (the type
/// id) describe the leaf-level record.
#[derive(Debug, Clone)]
struct RowsetColumn {
    rowset: u64,
    colid: u32,
    xtype: u8,
    offset: i16,
    nullbit: u16,
    bitpos: u8,
}

/// One `sys.syscolpars` row.
#[derive(Debug, Clone)]
struct ColumnRow {
    object: i32,
    number: i16,
    colid: u32,
    /// Absent when the row's name is NULL: a record leaves out a trailing NULL variable-length column.
    name: Option<String>,
    xtype: u8,
    length: i16,
    precision: u8,
    scale: u8,
    collation: u32,
}

fn read_units(store: &PageStore, unit: u64, first: PageId) -> Result<Vec<Unit>> {
    let mut rows = Vec::new();
    walk_leaf_chain(store, Owner::Unit(unit), first, |r| {
        rows.push(Unit {
            id: u64_at(r.fixed(4, 8)?),
            kind: r.fixed(12, 1)?[0],
            owner: u64_at(r.fixed(13, 8)?),
            first: PageId::from_bytes(r.fixed(27, 6)?),
            first_iam: PageId::from_bytes(r.fixed(39, 6)?),
        });
        Ok(())
    })?;
    Ok(rows)
}

/// Finds `sys.sysallocunits` from the page headers: the first page of a leaf chain of its allocation unit, accepted
/// when the rows read from it name that page as the unit's first page.
fn find_units(store: &PageStore) -> Result<Vec<Unit>> {
    let unit = bootstrap_unit(SYSALLOCUNITS);
    let mut found = None;
    for id in store.ids() {
        let h = store.header(id)?;
        let candidate = h[1] == kind::DATA
            && h[3] == 0
            && header_allocation_unit(&h) == unit
            && PageId::from_bytes(&h[8..14]).is_null();
        if !candidate {
            continue;
        }
        let Ok(rows) = read_units(store, unit, id) else {
            continue;
        };
        if rows
            .iter()
            .any(|r| r.id == unit && r.kind == IN_ROW_DATA && r.first == id)
        {
            if found.is_some() {
                return Err(Error::malformed(
                    "two page chains both claim to be sys.sysallocunits",
                ));
            }
            found = Some(rows);
        }
    }
    found.ok_or_else(|| Error::unsupported("sys.sysallocunits not found where this reader expects it"))
}

/// The allocation unit and rowset id of the bootstrap tables `sys.sysallocunits`, `sys.sysrowsets` and
/// `sys.sysrscols`: their object id shifted left by 16 bits, with index id 0 in their page headers (seen in SQL
/// Server 2017, 2019 and 2022 backups). Every other catalog table's unit is found through `sys.sysrowsets`.
fn bootstrap_unit(object: i32) -> u64 {
    (object as u64) << 16
}

/// Checks a catalog table's in-row unit against its first page's header.
fn checked_unit<'a>(store: &PageStore, unit: &'a Unit, name: &str) -> Result<&'a Unit> {
    let h = store.header(unit.first)?;
    if h[1] != kind::DATA || header_allocation_unit(&h) != unit.id {
        return Err(Error::unsupported(format!(
            "sys.{name}: page {} is not its first data page",
            unit.first
        )));
    }
    Ok(unit)
}

/// The in-row allocation unit of a bootstrap table, by its fixed id.
fn bootstrap_table_unit<'a>(
    store: &PageStore,
    units: &'a [Unit],
    object: i32,
    name: &str,
) -> Result<&'a Unit> {
    let id = bootstrap_unit(object);
    let unit = units
        .iter()
        .find(|u| u.id == id && u.kind == IN_ROW_DATA)
        .ok_or_else(|| {
            Error::unsupported(format!(
                "sys.{name} has no allocation unit where this reader expects it"
            ))
        })?;
    checked_unit(store, unit, name)
}

/// The in-row allocation unit of a catalog table's clustered index (index 1), found through `sys.sysrowsets`.
fn catalog_table_unit<'a>(
    store: &PageStore,
    units: &'a [Unit],
    rowsets: &[Rowset],
    object: i32,
    name: &str,
) -> Result<&'a Unit> {
    let rowset = match rowsets
        .iter()
        .filter(|r| r.object == object && r.index == 1)
        .collect::<Vec<_>>()
        .as_slice()
    {
        [rowset] => *rowset,
        _ => {
            return Err(Error::unsupported(format!(
                "sys.sysrowsets does not list one clustered rowset for sys.{name}"
            )));
        }
    };
    let unit = match units
        .iter()
        .filter(|u| u.owner == rowset.id && u.kind == IN_ROW_DATA)
        .collect::<Vec<_>>()
        .as_slice()
    {
        [unit] => *unit,
        _ => {
            return Err(Error::unsupported(format!(
                "sys.{name} has no allocation unit where this reader expects it"
            )));
        }
    };
    checked_unit(store, unit, name)
}

fn read_rowsets(store: &PageStore, unit: &Unit) -> Result<Vec<Rowset>> {
    let mut rows = Vec::new();
    walk_leaf_chain(store, Owner::Unit(unit.id), unit.first, |r| {
        rows.push(Rowset {
            id: u64_at(r.fixed(4, 8)?),
            object: i32_at(r.fixed(13, 4)?),
            index: i32_at(r.fixed(17, 4)?),
            partitions: i32_at(r.fixed(21, 4)?),
            rows: i64_at(r.fixed(31, 8)?),
            compression: r.fixed(39, 1)?[0],
        });
        Ok(())
    })?;
    Ok(rows)
}

fn read_rowset_columns(store: &PageStore, unit: &Unit) -> Result<Vec<RowsetColumn>> {
    let mut rows = Vec::new();
    walk_leaf_chain(store, Owner::Unit(unit.id), unit.first, |r| {
        rows.push(RowsetColumn {
            rowset: u64_at(r.fixed(4, 8)?),
            colid: i32_at(r.fixed(12, 4)?) as u32,
            xtype: r.fixed(28, 1)?[0],
            offset: i16_at(r.fixed(44, 2)?),
            nullbit: i16_at(r.fixed(48, 2)?) as u16,
            bitpos: r.fixed(52, 1)?[0],
        });
        Ok(())
    })?;
    Ok(rows)
}

/// One `sys.sysschobjs` row.
struct Object {
    id: i32,
    name: String,
    schema: i32,
    kind: [u8; 2],
}

fn read_objects(store: &PageStore, unit: &Unit) -> Result<Vec<Object>> {
    let mut rows = Vec::new();
    walk_leaf_chain(store, Owner::Unit(unit.id), unit.first, |r| {
        let kind = r.fixed(17, 2)?;
        rows.push(Object {
            id: i32_at(r.fixed(4, 4)?),
            name: unicode_var(r, 1, "object name")?,
            schema: i32_at(r.fixed(8, 4)?),
            kind: [kind[0], kind[1]],
        });
        Ok(())
    })?;
    Ok(rows)
}

fn read_columns(store: &PageStore, unit: &Unit) -> Result<Vec<ColumnRow>> {
    let mut rows = Vec::new();
    walk_leaf_chain(store, Owner::Unit(unit.id), unit.first, |r| {
        rows.push(ColumnRow {
            object: i32_at(r.fixed(4, 4)?),
            number: i16_at(r.fixed(8, 2)?),
            colid: i32_at(r.fixed(10, 4)?) as u32,
            name: r
                .var(1)
                .is_some()
                .then(|| unicode_var(r, 1, "column name"))
                .transpose()?,
            xtype: r.fixed(14, 1)?[0],
            length: i16_at(r.fixed(19, 2)?),
            precision: r.fixed(21, 1)?[0],
            scale: r.fixed(22, 1)?[0],
            collation: i32_at(r.fixed(23, 4)?) as u32,
        });
        Ok(())
    })?;
    Ok(rows)
}

/// Checks the expected offsets of a system base table against `sys.sysrscols`' description of its rowset.
fn check_layout(
    rowsets: &[Rowset],
    rowset_columns: &[RowsetColumn],
    unit: &Unit,
    object: i32,
    name: &str,
    expected: &[Expected],
) -> Result<()> {
    let rowset = rowsets.iter().find(|r| r.id == unit.owner).ok_or_else(|| {
        Error::unsupported(format!("sys.{name} has no rowset where this reader expects it"))
    })?;
    if rowset.object != object || rowset.index != 1 {
        return Err(Error::unsupported(format!(
            "sys.{name}: its rowset belongs to object {} index {}",
            rowset.object, rowset.index
        )));
    }
    for e in expected {
        let ok = rowset_columns.iter().any(|c| {
            c.rowset == rowset.id
                && c.colid == e.colid
                && c.offset == e.offset
                && c.xtype == e.xtype
                && u32::from(c.nullbit) == e.colid
        });
        if !ok {
            return Err(Error::unsupported(format!(
                "sys.{name}.{} is not stored where SQL Server 2008 to 2022 keep it",
                e.name
            )));
        }
    }
    Ok(())
}

fn compression(level: u8) -> Compression {
    match level {
        0 => Compression::None,
        1 => Compression::Row,
        2 => Compression::Page,
        other => Compression::Other(other),
    }
}

/// The catalog: every user table and its columns.
pub(crate) fn read_tables(store: &PageStore) -> Result<Vec<Table>> {
    let units = find_units(store)?;
    let allocunits_unit = bootstrap_table_unit(store, &units, SYSALLOCUNITS, "sysallocunits")?;
    let rowsets_unit = bootstrap_table_unit(store, &units, SYSROWSETS, "sysrowsets")?;
    let rscols_unit = bootstrap_table_unit(store, &units, SYSRSCOLS, "sysrscols")?;
    let rowsets = read_rowsets(store, rowsets_unit)?;
    let schobjs_unit = catalog_table_unit(store, &units, &rowsets, SYSSCHOBJS, "sysschobjs")?;
    let colpars_unit = catalog_table_unit(store, &units, &rowsets, SYSCOLPARS, "syscolpars")?;
    let rowset_columns = read_rowset_columns(store, rscols_unit)?;
    for (unit, object, name, expected) in [
        (
            allocunits_unit,
            SYSALLOCUNITS,
            "sysallocunits",
            SYSALLOCUNITS_COLUMNS,
        ),
        (rowsets_unit, SYSROWSETS, "sysrowsets", SYSROWSETS_COLUMNS),
        (rscols_unit, SYSRSCOLS, "sysrscols", SYSRSCOLS_COLUMNS),
        (schobjs_unit, SYSSCHOBJS, "sysschobjs", SYSSCHOBJS_COLUMNS),
        (colpars_unit, SYSCOLPARS, "syscolpars", SYSCOLPARS_COLUMNS),
    ] {
        check_layout(&rowsets, &rowset_columns, unit, object, name, expected)?;
    }
    let objects = read_objects(store, schobjs_unit)?;
    for (object, name) in [(SYSSCHOBJS, "sysschobjs"), (SYSCOLPARS, "syscolpars")] {
        if !objects
            .iter()
            .any(|o| o.id == object && o.name == name && &o.kind == b"S ")
        {
            return Err(Error::unsupported(format!(
                "sys.sysschobjs does not list sys.{name} as object {object}"
            )));
        }
    }
    let mut columns = read_columns(store, colpars_unit)?;
    columns.sort_by_key(|c| (c.object, c.colid));

    let mut tables = Vec::new();
    for object in objects.iter().filter(|o| &o.kind == b"U ") {
        // Tables of the `sys` schema listed as user tables (`trace_xe_action_map` and `trace_xe_event_map`) keep
        // no rows in the database: they have no rowset.
        if object.schema == SYS_SCHEMA && !rowsets.iter().any(|r| r.object == object.id) {
            continue;
        }
        tables.push(user_table(
            object.id,
            &object.name,
            &units,
            &rowsets,
            &rowset_columns,
            &columns,
        )?);
    }
    tables.sort_by_key(|t| t.name.to_ascii_lowercase());
    Ok(tables)
}

fn user_table(
    id: i32,
    name: &str,
    units: &[Unit],
    rowsets: &[Rowset],
    rowset_columns: &[RowsetColumn],
    columns: &[ColumnRow],
) -> Result<Table> {
    let data: Vec<&Rowset> = rowsets
        .iter()
        .filter(|r| r.object == id && (r.index == 0 || r.index == 1))
        .collect();
    let rowset = *data
        .first()
        .ok_or_else(|| Error::malformed(format!("table {name} has no heap or clustered rowset")))?;
    let mut refusal = None;
    if data.len() > 1 || rowset.partitions != 1 {
        refusal = Some(format!(
            "table {name} is partitioned ({} rowsets); only tables with one partition are read",
            data.len().max(rowset.partitions.max(0) as usize)
        ));
    }
    let units_of = |kind: u8| -> Vec<&Unit> {
        units
            .iter()
            .filter(|u| u.owner == rowset.id && u.kind == kind)
            .collect()
    };
    let in_row = match units_of(IN_ROW_DATA).as_slice() {
        [unit] => *unit,
        other => {
            return Err(Error::malformed(format!(
                "table {name} has {} in-row allocation units",
                other.len()
            )));
        }
    };
    let lob = units_of(LOB_DATA);
    let overflow = units_of(ROW_OVERFLOW_DATA);
    let storage = if rowset.index == 0 {
        Storage::Heap {
            first_iam: in_row.first_iam,
        }
    } else {
        Storage::Clustered {
            first: in_row.first,
            first_iam: in_row.first_iam,
        }
    };

    let mut table_columns = Vec::new();
    for c in columns.iter().filter(|c| c.object == id) {
        if c.number != 0 {
            return Err(Error::malformed(format!(
                "table {name}: column row {} with number {}",
                c.colid, c.number
            )));
        }
        let physical = rowset_columns
            .iter()
            .find(|p| p.rowset == rowset.id && p.colid == c.colid);
        let colid = u16::try_from(c.colid)
            .map_err(|_| Error::malformed(format!("table {name}: column id {}", c.colid)))?;
        let column_name = c
            .name
            .clone()
            .ok_or_else(|| Error::malformed(format!("table {name}: column {} has no name", c.colid)))?;
        let mut column = Column {
            name: column_name,
            colid,
            sql_type: SqlType::from_xtype(c.xtype),
            length: if c.length == -1 { 0 } else { c.length as u16 },
            precision: c.precision,
            scale: c.scale,
            // The catalog's nullability bit is not published; NULL is taken from the record's null bitmap alone.
            nullable: true,
            // A column the rowset does not store is computed.
            computed: physical.is_none(),
            collation_id: c.collation,
            is_max: c.length == -1,
            xoffset: 0,
            bitpos: 0,
            nullbit: 0,
        };
        if let Some(p) = physical {
            if p.xtype != c.xtype && refusal.is_none() {
                refusal = Some(format!(
                    "table {name}: column {} is type {} in the catalog but {} in its rowset",
                    column.name, c.xtype, p.xtype
                ));
            }
            if (p.nullbit == 0 || p.offset == 0) && refusal.is_none() {
                refusal = Some(format!(
                    "table {name}: column {} has no record position in its rowset",
                    column.name
                ));
            }
            column.xoffset = p.offset;
            column.bitpos = p.bitpos;
            column.nullbit = p.nullbit;
        }
        if c.length < -1 && refusal.is_none() {
            refusal = Some(format!(
                "table {name}: column {} has length {}",
                column.name, c.length
            ));
        }
        table_columns.push(column);
    }
    if table_columns.is_empty() {
        return Err(Error::malformed(format!("table {name} has no columns")));
    }
    Ok(Table {
        id,
        name: name.to_owned(),
        columns: table_columns,
        storage,
        catalog_row_count: rowset.rows,
        lob_first_iam: lob.iter().map(|u| u.first_iam).find(|p| !p.is_null()),
        compression: compression(rowset.compression),
        owner: Owner::Table {
            unit: in_row.id,
            object: id,
        },
        off_row_units: lob.iter().chain(&overflow).map(|u| u.id).collect(),
        refusal,
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn expected_offsets_follow_the_published_types() {
        // Fixed-length columns follow the 4-byte record header in column order; the published SQL Server 2005
        // storage types give their sizes.
        let sizes = |types: &[(u32, usize)]| {
            let mut offset = 4;
            types
                .iter()
                .map(|&(colid, size)| {
                    let at = offset;
                    offset += size;
                    (colid, at as i16)
                })
                .collect::<Vec<_>>()
        };
        // auid bigint, type tinyint, ownerid bigint, status int, fgid smallint, pgfirst, pgroot, pgfirstiam binary(6).
        let allocunits = sizes(&[(1, 8), (2, 1), (3, 8), (4, 4), (5, 2), (6, 6), (7, 6), (8, 6)]);
        for e in SYSALLOCUNITS_COLUMNS {
            assert!(allocunits.contains(&(e.colid, e.offset)), "{}", e.name);
        }
        // rowsetid bigint, ownertype tinyint, idmajor, idminor, numpart, status int, fgidfs smallint, rcrows bigint,
        // then cmprlevel.
        let rowsets = sizes(&[
            (1, 8),
            (2, 1),
            (3, 4),
            (4, 4),
            (5, 4),
            (6, 4),
            (7, 2),
            (8, 8),
            (9, 1),
        ]);
        for e in SYSROWSETS_COLUMNS {
            assert!(rowsets.contains(&(e.colid, e.offset)), "{}", e.name);
        }
        // id int, nsid int, nsclass tinyint, status int, type char(2): the name is the first variable column.
        let schobjs = sizes(&[(1, 4), (3, 4), (4, 1), (5, 4), (6, 2)]);
        for e in SYSSCHOBJS_COLUMNS.iter().filter(|e| e.offset > 0) {
            assert!(schobjs.contains(&(e.colid, e.offset)), "{}", e.name);
        }
        // id int, number smallint, colid int, xtype tinyint, utype int, length smallint, prec, scale tinyint,
        // collationid int.
        let colpars = sizes(&[
            (1, 4),
            (2, 2),
            (3, 4),
            (5, 1),
            (6, 4),
            (7, 2),
            (8, 1),
            (9, 1),
            (10, 4),
        ]);
        for e in SYSCOLPARS_COLUMNS.iter().filter(|e| e.offset > 0) {
            assert!(colpars.contains(&(e.colid, e.offset)), "{}", e.name);
        }
        // rsid bigint, rscolid int, hbcolid int, rcmodified bigint, ti int, cid int, ordkey smallint, maxinrowlen
        // smallint, status int, offset int, nullbit int, bitpos smallint.
        let rscols = sizes(&[
            (1, 8),
            (2, 4),
            (3, 4),
            (4, 8),
            (5, 4),
            (6, 4),
            (7, 2),
            (8, 2),
            (9, 4),
            (10, 4),
            (11, 4),
            (12, 2),
        ]);
        for e in SYSRSCOLS_COLUMNS {
            assert!(rscols.contains(&(e.colid, e.offset)), "{}", e.name);
        }
    }
}
