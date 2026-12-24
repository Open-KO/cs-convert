//! The system catalog: the tables and columns of a database, and the facts of its boot page.
//!
//! The types here are shared by every catalog flavour. A flavour is the way one family of SQL Server releases keeps
//! its catalog: SQL Server 2000's ([`sql2000`]) and that of SQL Server 2008 to 2022 ([`sql2008`]). Each fills the
//! same [`Table`] and [`Column`] values; the record and table layers below read rows through [`Storage`] and the
//! page owner alone. SQL Server 2005 keeps its catalog in yet other tables (`syshobts`, `syshobtcolumns`) whose
//! links no published document gives, and is refused.

pub(crate) mod sql2000;
pub(crate) mod sql2008;

use crate::{
    error::{Error, Refusal, Result},
    page::{PageId, PageStore, header_allocation_unit, le16, le32},
    record::DataRecord,
    value::SqlType,
    version::{
        SQL_SERVER_2000_SOFTWARE_MAJOR, SQL_SERVER_2000_VERSION, SQL_SERVER_2005_SOFTWARE_MAJOR,
        database_versions_for_software_major, release_for_database_version, release_for_software_major,
    },
};

/// Which catalog flavour a database was read with.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Flavour {
    /// SQL Server 2000 (internal database version 539): `sysobjects`, `sysindexes` and `syscolumns`.
    Sql2000,
    /// SQL Server 2008 to 2022 (internal database versions 655 to 957): `sys.sysschobjs`, `sys.syscolpars`,
    /// `sys.sysrowsets`, `sys.sysallocunits` and `sys.sysrscols`.
    Sql2008,
}

/// How a page header says which table owns the page.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum Owner {
    /// SQL Server 2000: the header's object id is the table's (a heap's pages have index id 0).
    Object(i32),
    /// SQL Server 2005 and later: the header names the allocation unit (the catalog's own tables).
    Unit(u64),
    /// SQL Server 2005 and later, a user table: the header names the allocation unit, or, in a database upgraded from
    /// SQL Server 2000, still names the table's object id and index id as SQL Server 2000 did (SVD-143, Q-1832; Paul
    /// Randal, "Inside the Storage Engine: Anatomy of a page", see the README).
    Table { unit: u64, object: i32 },
}

impl Owner {
    /// Whether a page header names this owner. `heap` asks, for SQL Server 2000, for index id 0 as well.
    pub(crate) fn owns(self, header: &[u8], heap: bool) -> bool {
        match self {
            Owner::Object(id) => le32(header, 24) == id as u32 && (!heap || le16(header, 6) == 0),
            Owner::Unit(unit) => header_allocation_unit(header) == unit,
            Owner::Table { unit, .. } => {
                header_allocation_unit(header) == unit || self.upgraded(header, heap)
            }
        }
    }

    /// Whether a page header names this table only as a database upgraded from SQL Server 2000 does: by the table's
    /// object id (and, asked with `heap`, index id 0), not by its allocation unit.
    pub(crate) fn upgraded(self, header: &[u8], heap: bool) -> bool {
        match self {
            Owner::Table { unit, object } => {
                header_allocation_unit(header) != unit
                    && le32(header, 24) == object as u32
                    && (!heap || le16(header, 6) == 0)
            }
            Owner::Object(_) | Owner::Unit(_) => false,
        }
    }

    /// Whether the owner is of SQL Server 2005 or later.
    pub(crate) fn later(self) -> bool {
        !matches!(self, Owner::Object(_))
    }
}

impl std::fmt::Display for Owner {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            Owner::Object(id) => write!(f, "object {id}"),
            Owner::Unit(unit) | Owner::Table { unit, .. } => write!(f, "allocation unit {unit}"),
        }
    }
}

/// A database's catalog as one flavour reads it.
pub(crate) struct Catalog {
    pub flavour: Flavour,
    pub boot: BootInfo,
    pub tables: Vec<Table>,
}

/// The pages every data file starts with: the file header (page 0), the first PFS page (1) and the boot page (9).
const FIRST_PAGES: [PageId; 3] = [
    PageId { file: 1, page: 0 },
    PageId { file: 1, page: 1 },
    sql2000::BOOT_PAGE,
];

fn release_name(release: Option<&'static str>) -> String {
    release.map_or_else(|| "an unknown release".to_owned(), str::to_owned)
}

/// Chooses the catalog flavour from the backup software's major version and reads the catalog. SQL Server 2000's
/// boot page must hold database version 539; later releases' boot page is not read. Every other release is refused
/// with its name, SQL Server 2005 with its own refusal.
pub(crate) fn open(store: &PageStore, software_major: u8) -> Result<Catalog> {
    let later = database_versions_for_software_major(software_major).is_some();
    if software_major == SQL_SERVER_2005_SOFTWARE_MAJOR {
        return Err(Error::refused(
            Refusal::Sql2005,
            format!(
                "a backup written by SQL Server 2005 (backup software version {software_major}), whose catalog this \
                 version does not read"
            ),
        ));
    }
    if software_major != SQL_SERVER_2000_SOFTWARE_MAJOR && !later {
        let release = release_name(release_for_software_major(software_major));
        return Err(Error::refused(
            Refusal::Version,
            format!("a backup written by {release} (backup software version {software_major})"),
        ));
    }
    if let Some(missing) = FIRST_PAGES.iter().find(|id| !store.contains(**id)) {
        return Err(Error::refused(
            Refusal::Striped,
            format!(
                "the backup lacks the database's page {missing}: the file holds only part of the database, as one \
                 file of a backup striped over several files does"
            ),
        ));
    }
    if later {
        // The boot page of these releases is not read: no published document gives its layout. The release comes
        // from the backup set's software version, which these releases write only for their own databases.
        let tables = sql2008::read_tables(store)?;
        return Ok(Catalog {
            flavour: Flavour::Sql2008,
            boot: BootInfo {
                version: None,
                create_version: None,
                name: None,
            },
            tables,
        });
    }
    let boot = sql2000::read_boot(store)?;
    if boot.version != Some(SQL_SERVER_2000_VERSION) {
        let version = boot.version.unwrap_or(0);
        let release = release_name(release_for_database_version(version));
        return Err(Error::refused(
            Refusal::Version,
            format!("a {release} database (database version {version})"),
        ));
    }
    let tables = sql2000::read_tables(store)?;
    Ok(Catalog {
        flavour: Flavour::Sql2000,
        boot,
        tables,
    })
}

/// One column of a user table.
#[derive(Debug, Clone, PartialEq)]
pub struct Column {
    pub name: String,
    /// The column id (1-based; dropped columns leave gaps).
    pub colid: u16,
    pub sql_type: SqlType,
    /// The stored length in bytes (16 for a text pointer; for `nchar`/`nvarchar` twice the character count).
    pub length: u16,
    pub precision: u8,
    pub scale: u8,
    pub nullable: bool,
    /// Computed columns are not stored in the record.
    pub computed: bool,
    /// The collation id (0 for non-text columns).
    pub collation_id: u32,
    /// A `varchar(max)`, `nvarchar(max)` or `varbinary(max)` column (length −1 in the catalog; `length` is then 0).
    pub is_max: bool,
    /// The record offset of a fixed-length column, or −n for the n-th variable-length column.
    pub(crate) xoffset: i16,
    pub(crate) bitpos: u8,
    /// The column's bit in the record's null bitmap, counted from 1.
    pub(crate) nullbit: u16,
}

/// Collation ids whose code page this reader knows: SQL_Latin1_General_CP1_CI_AS (SQL sort order 52 in the top
/// byte; "CP1" is code page 1252).
const KNOWN_COLLATIONS: &[(u32, u16)] = &[(0x3400_D008, 1252)];

impl Column {
    /// The code page of a `char`, `varchar` or `text` column's collation, when this reader knows the collation.
    /// The bytes are returned as stored either way: a database may hold text in another code page than its
    /// collation names.
    pub fn code_page(&self) -> Option<u16> {
        if !self.sql_type.is_code_page_text() {
            return None;
        }
        KNOWN_COLLATIONS
            .iter()
            .find(|(id, _)| *id == self.collation_id)
            .map(|&(_, cp)| cp)
    }
}

/// How a table's rows are stored.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Storage {
    /// A heap: pages found through the IAM chain starting at `first_iam`.
    Heap { first_iam: PageId },
    /// A clustered index: data pages linked from `first`, in key order.
    Clustered { first: PageId, first_iam: PageId },
}

/// One user table as the catalog describes it.
#[derive(Debug, Clone)]
pub struct Table {
    pub id: i32,
    pub name: String,
    pub columns: Vec<Column>,
    pub storage: Storage,
    /// The data row count the catalog keeps (`sysindexes.rowcnt` for SQL Server 2000, `sys.sysrowsets.rcrows`
    /// later).
    pub catalog_row_count: i64,
    /// The first IAM page of the table's text and image data (SQL Server 2000: `sysindexes` index 255; later: the
    /// LOB allocation unit), when the table has one.
    pub lob_first_iam: Option<PageId>,
    /// The table's data compression. A table using row, page or columnstore compression is refused per table.
    pub compression: Compression,
    /// Whose pages hold the table's rows.
    pub(crate) owner: Owner,
    /// The allocation units whose pages hold the table's off-row values (row-overflow and LOB data), from SQL
    /// Server 2008 on; empty for SQL Server 2000, whose text pages are not checked for their owner.
    pub(crate) off_row_units: Vec<u64>,
    /// Why the table's rows are refused although its catalog entry is listed (a partitioned table, a column whose
    /// storage the catalog describes in a way this reader does not read).
    pub(crate) refusal: Option<String>,
}

/// A table's data compression, as its catalog records it.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Compression {
    None,
    Row,
    Page,
    /// A columnstore (`data_compression` 3 or 4), or a compression level no published document names.
    Other(u8),
}

impl Table {
    /// Finds a column by name, ignoring ASCII case.
    pub fn column(&self, name: &str) -> Option<&Column> {
        self.columns.iter().find(|c| c.name.eq_ignore_ascii_case(name))
    }
}

/// The database-wide facts read from the boot page.
#[derive(Debug, Clone)]
pub struct BootInfo {
    /// The database version, read for SQL Server 2000 (the boot page of later releases is not read).
    pub version: Option<u16>,
    /// The version the database was created with, where the boot page's layout for it is known (SQL Server 2000).
    pub create_version: Option<u16>,
    /// The database name, where the boot page's layout for it is known (SQL Server 2000).
    pub name: Option<String>,
}

pub(super) fn i16_at(b: &[u8]) -> i16 {
    i16::from_le_bytes([b[0], b[1]])
}

pub(super) fn i32_at(b: &[u8]) -> i32 {
    i32::from_le_bytes([b[0], b[1], b[2], b[3]])
}

pub(super) fn i64_at(b: &[u8]) -> i64 {
    let mut bytes = [0u8; 8];
    bytes.copy_from_slice(&b[..8]);
    i64::from_le_bytes(bytes)
}

/// A catalog row's variable-length column `index` (1-based) as UTF-16 text.
pub(super) fn unicode_var(record: &DataRecord<'_>, index: usize, what: &str) -> Result<String> {
    let (bytes, complex) = record
        .var(index)
        .ok_or_else(|| Error::malformed(format!("catalog row without its {what}")))?;
    if complex || !bytes.len().is_multiple_of(2) {
        return Err(Error::malformed(format!("catalog {what} is not UTF-16 text")));
    }
    let units: Vec<u16> = bytes
        .as_chunks::<2>()
        .0
        .iter()
        .map(|c| u16::from_le_bytes(*c))
        .collect();
    String::from_utf16(&units).map_err(|_| Error::malformed(format!("catalog {what} is not UTF-16 text")))
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::{
        fixture::{PageSpec, data_record, pid, utf16},
        page::Page,
    };

    /// A page header naming object `object` and index id `index` (in a later release: the allocation unit they make).
    fn header(object: u32, index: u16) -> Vec<u8> {
        PageSpec::new(pid(30), 1, object, index).build()[..96].to_vec()
    }

    #[test]
    fn a_sql_server_2000_owner_is_its_object_and_for_a_heap_index_id_0() {
        let owner = Owner::Object(77);
        assert!(owner.owns(&header(77, 0), true));
        assert!(owner.owns(&header(77, 1), false));
        assert!(!owner.owns(&header(77, 1), true));
        assert!(!owner.owns(&header(78, 0), false));
        assert!(!owner.owns(&header(78, 0), true));
        assert_eq!(owner.to_string(), "object 77");
        assert!(!owner.later());
    }

    #[test]
    fn a_later_table_owns_its_unit_s_pages_and_an_upgraded_database_s() {
        let unit = header_allocation_unit(&header(500, 256));
        let owner = Owner::Table { unit, object: 77 };
        assert!(owner.owns(&header(500, 256), true));
        assert!(!owner.upgraded(&header(500, 256), true));
        // Pages naming the table as SQL Server 2000 did.
        assert!(owner.upgraded(&header(77, 0), true));
        assert!(owner.upgraded(&header(77, 1), false));
        assert!(!owner.upgraded(&header(77, 1), true));
        assert!(!owner.upgraded(&header(78, 0), false));
        assert!(owner.owns(&header(77, 1), false));
        assert!(!owner.owns(&header(78, 0), false));
        assert_eq!(owner.to_string(), format!("allocation unit {unit}"));
        assert_eq!(Owner::Unit(5 << 16).to_string(), "allocation unit 327680");
        assert!(owner.later());
    }

    #[test]
    fn a_catalog_name_is_utf_16_text_held_in_row() {
        let name = |data: &[u8], complex: bool| {
            let page = PageSpec::new(pid(30), 1, 3, 0)
                .record(data_record(&[], 1, &[], &[(data, complex)]))
                .build();
            let page = Page::from_raw(pid(30), page.into_boxed_slice()).unwrap();
            let start = page.slot(0).unwrap().unwrap();
            let record = DataRecord::parse(&page, start).unwrap();
            unicode_var(&record, 1, "name").map_err(|e| e.message().to_string())
        };
        assert_eq!(name(&utf16("sysrscols"), false).unwrap(), "sysrscols");
        let refused = Err("catalog name is not UTF-16 text".to_string());
        assert_eq!(name(&utf16("sysrscols"), true), refused);
        assert_eq!(name(b"odd", false), refused);
    }
}
