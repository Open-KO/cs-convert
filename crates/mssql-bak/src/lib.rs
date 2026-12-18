//! Reads tables straight from a SQL Server full database backup (`.bak`) without a database server.
//!
//! The layers: the Microsoft Tape Format container ([`mtf`]), the database's data file pages carried in it, the
//! 8 KB pages and their records, the system catalog, and user tables with typed rows ([`Value`]).
//!
//! Scope: uncompressed, unencrypted full database backups of SQL Server 2000 databases (internal database version
//! 539) and of SQL Server 2008 to 2022 databases (655 to 957). Anything else (a compressed, encrypted, differential
//! or log backup, another database version, a record or value layout this reader does not know) is refused with an
//! [`Error`] of kind [`ErrorKind::Unsupported`]. Every offset is checked before it is used: a malformed file is an
//! error, never a panic or a large allocation.
//!
//! The reader decodes only what it is asked to: [`Database::tables`] lists tables and columns from the catalog, and
//! [`Database::scan`] reads one table's rows ([`Database::scan_columns`] only some of its columns, skipping the others
//! by their stored length). [`Database::read_trace`] names every table whose records a scan
//! started to decode, so a caller can show which tables it read and which it left alone.

mod catalog;
mod error;
/// Synthetic backups for tests; not part of the reader.
#[doc(hidden)]
pub mod fixture;
pub mod mtf;
mod page;
mod record;
mod source;
mod table;
mod value;
pub mod version;

use std::{cell::RefCell, collections::BTreeSet, path::Path};

pub use catalog::{Column, Compression, Flavour, Storage, Table};
pub use error::{Error, ErrorKind, Refusal, Result};
pub use mtf::MtfDate;
pub use page::PageId;
pub use table::{FailedRow, ScanStats};
pub use value::{SqlType, Value};
pub use version::SQL_SERVER_2000_VERSION;

use crate::{mtf::MtfInfo, page::PageStore, source::Source};

/// An opened backup: its container summary and an index of its data file pages.
pub struct Backup {
    mtf: MtfInfo,
    store: PageStore,
}

impl Backup {
    /// Opens a backup file; reads only the container's blocks and the pages' headers.
    pub fn open(path: &Path) -> Result<Self> {
        Self::from_source(Source::open(path)?)
    }

    /// Reads a backup held in memory.
    pub fn from_bytes(bytes: Vec<u8>) -> Result<Self> {
        Self::from_source(Source::Bytes(bytes))
    }

    fn from_source(source: Source) -> Result<Self> {
        let container = mtf::read_container(&source)?;
        let store = PageStore::build(source, container.data_streams)?;
        Ok(Self {
            mtf: container.info,
            store,
        })
    }

    /// The container summary.
    pub fn mtf_info(&self) -> &MtfInfo {
        &self.mtf
    }

    /// The number of data file pages in the backup, and the number written as zeros (never formatted).
    pub fn page_counts(&self) -> (usize, usize) {
        (self.store.page_count(), self.store.empty_pages)
    }

    /// SVD-143, SVD-144: the file offsets of the 8 KB blocks of the database's data that are not pages (they fail
    /// the page checks), skipped and never read.
    pub fn skipped_blocks(&self) -> &[u64] {
        &self.store.skipped_blocks
    }

    /// Reads the catalog, and for SQL Server 2000 the boot page. Refuses releases other than SQL Server 2000 and 2008
    /// to 2022 (SQL Server 2005 with its own refusal), a SQL Server 2000 backup whose database version is not 539,
    /// and a file that lacks the database's first pages (one file of a striped backup).
    pub fn database(&self) -> Result<Database<'_>> {
        let catalog = catalog::open(&self.store, self.mtf.software_version.0)?;
        Ok(Database {
            store: &self.store,
            flavour: catalog.flavour,
            boot: catalog.boot,
            tables: catalog.tables,
            trace: RefCell::new(BTreeSet::new()),
        })
    }
}

/// A database's catalog, ready to read tables.
pub struct Database<'a> {
    store: &'a PageStore,
    flavour: Flavour,
    boot: catalog::BootInfo,
    tables: Vec<Table>,
    /// The names of the tables whose records a scan started to decode.
    trace: RefCell<BTreeSet<String>>,
}

impl Database<'_> {
    /// The catalog flavour the database was read with.
    pub fn flavour(&self) -> Flavour {
        self.flavour
    }

    /// The internal database version from the boot page, for SQL Server 2000 databases (539). The boot page of later
    /// releases is not read; their release is the backup set's ([`mtf::MtfInfo::software_version`]).
    pub fn version(&self) -> Option<u16> {
        self.boot.version
    }

    /// The internal version the database was created with, for SQL Server 2000 databases. Later releases' boot
    /// page keeps it at an offset no published document gives, so it is not read.
    pub fn create_version(&self) -> Option<u16> {
        self.boot.create_version
    }

    /// The database name from the boot page, for SQL Server 2000 databases. Later releases' boot page keeps it at an
    /// offset no published document gives, so it is not read.
    pub fn name(&self) -> Option<&str> {
        self.boot.name.as_deref()
    }

    /// Every user table, sorted by name (ignoring ASCII case).
    pub fn tables(&self) -> &[Table] {
        &self.tables
    }

    /// Finds a user table by name, ignoring ASCII case.
    pub fn table(&self, name: &str) -> Result<&Table> {
        self.tables
            .iter()
            .find(|t| t.name.eq_ignore_ascii_case(name))
            .ok_or_else(|| Error::not_found(format!("no table named {name}")))
    }

    /// Calls `visit` with each row of `table` in storage order; the values follow `table.columns`. The table's name
    /// enters the read trace before any record is decoded.
    pub fn scan(&self, table: &Table, visit: impl FnMut(Vec<Value>) -> Result<()>) -> Result<ScanStats> {
        self.trace.borrow_mut().insert(table.name.clone());
        table::scan(self.store, table, &|_| true, visit, |row| {
            Err(Error::refused(Refusal::TextTree, row.reason))
        })
    }

    /// As [`Database::scan`], except that a row with a text, ntext or image value stored as a text tree the reader
    /// cannot follow goes to `failed` with its other cells (the value NULL) and the scan goes on (SVD-143, Q-1832,
    /// Q-1836).
    pub fn scan_with_failed_rows(
        &self,
        table: &Table,
        visit: impl FnMut(Vec<Value>) -> Result<()>,
        failed: impl FnMut(FailedRow) -> Result<()>,
    ) -> Result<ScanStats> {
        self.scan_columns(table, |_| true, visit, failed)
    }

    /// As [`Database::scan_with_failed_rows`], decoding only the columns `wanted` accepts (SVD-143, Q-1995). Every
    /// other column's value is skipped by its stored length and never followed, so a structure the reader cannot
    /// read in such a column fails neither its row nor the table; its cell comes back as [`Value::Null`], and the
    /// values still follow `table.columns`. A computed column is refused only when it is wanted.
    pub fn scan_columns(
        &self,
        table: &Table,
        wanted: impl Fn(&Column) -> bool,
        visit: impl FnMut(Vec<Value>) -> Result<()>,
        failed: impl FnMut(FailedRow) -> Result<()>,
    ) -> Result<ScanStats> {
        self.trace.borrow_mut().insert(table.name.clone());
        table::scan(self.store, table, &wanted, visit, failed)
    }

    /// The read trace: the names of the tables whose records [`Database::scan`] was asked to decode, sorted. The
    /// catalog's own system tables are not listed; header counts ([`Database::header_slot_count`]) decode no
    /// record and are not listed either.
    pub fn read_trace(&self) -> Vec<String> {
        self.trace.borrow().iter().cloned().collect()
    }

    /// Counts the table's record slots from its data pages' headers, without reading any record. Ghost records and
    /// forwarding stubs are included.
    pub fn header_slot_count(&self, table: &Table) -> Result<u64> {
        table::header_slot_count(self.store, table)
    }
}
