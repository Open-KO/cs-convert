# mssql-bak

A read-only reader for SQL Server full database backups (`.bak` files in Microsoft Tape Format) of SQL Server 2000 and
of SQL Server 2008 to 2022. Pure Rust with no dependencies. It reads the system catalog and the rows of user tables
without a server. `cs-convert` uses it to read a server database's backup in place of the CSV export (`--server`).

## Releases

The backup set (the MTF start-of-set block) names the backup software's version, the SQL Server version that wrote
the backup. The reader chooses the release, and with it the catalog flavour, from that version alone. It reads the
boot page (page 1:9) for SQL Server 2000 only, whose database version must be 539; the boot page of later releases is
not read, as no published document gives its layout. The database versions below name the releases:

| Release | Backup software major | Database versions | Catalog flavour |
|---|---|---|---|
| SQL Server 2000 | 8 | 539 | `sql2000` |
| SQL Server 2005 | 9 | 611, 612 | refused |
| SQL Server 2008, 2008 R2 | 10 | 655; 660, 661 | `sql2008` |
| SQL Server 2012 | 11 | 706 | `sql2008` |
| SQL Server 2014 | 12 | 782 | `sql2008` |
| SQL Server 2016 | 13 | 852 | `sql2008` |
| SQL Server 2017 | 14 | 868, 869 | `sql2008` |
| SQL Server 2019 | 15 | 904 | `sql2008` |
| SQL Server 2022 | 16 | 957 | `sql2008` |

Every other release (SQL Server 7.0, SQL Server 2025, pre-release builds) is refused with the release's name.

SQL Server 2005 keeps its catalog in other base tables than later releases (`sys.syshobts`, `sys.syshobtcolumns` and
`sys.sysrowsetcolumns` beside `sys.sysrowsets`). Their columns are published, but not how a rowset is linked to its
heap or B-tree, so its backups are refused with their own refusal (`Refusal::Sql2005`), whose remedy is to restore
the backup on a newer server and back it up again.

## Backup metadata

What a caller reports about a backup comes from the backup's own header, the MTF blocks (`Backup::mtf_info`):

- the SQL Server version that wrote it: the start-of-set block's software major and minor version (10.0 is SQL Server
  2008, 10.50 SQL Server 2008 R2; `version::release_for_software_version` names the release);
- the date it was written and its time zone: the start-of-set block's media write date and time zone;
- the size of its log section: the streams of the `MSTL` blocks.

`RESTORE HEADERONLY` shows that a SQL Server backup also holds the database's name and version, but no published
document gives where; the reader does not read them. `Database::version`, `Database::name` and
`Database::create_version` come from the boot page and are given for SQL Server 2000 databases only.

## Layers

Bottom up:

- `mtf`: the Microsoft Tape Format container. It walks the descriptor blocks and streams, checks their checksums,
  and collects the database data streams (`MQDA` streams in `MSDA` blocks). SQL Server 2019 and 2022 write the
  data file's first 16 pages again in a second `MSDA` block; a page in a later data stream replaces its earlier
  copy, and a page twice in one stream is damage. It also reads the backup set's write
  date and time zone, the backup software's version, the medium's sequence number, and the size of the log
  section (the streams of the `MSTL` blocks).
- `page`: 8 KB pages in the data stream. It handles the page header, the slot array and torn-page bits. From SQL
  Server 2005 on, the header's object id and index id fields name the page's allocation unit (index id field << 48 |
  object id field << 16), and flag bit 0x200 marks a page checksum in the torn-bits field. A block of the data
  stream that is not a page (a header version other than 1, a page type the page anatomy does not name, or a page id
  out of its place within its 8-page extent, as a backup copies whole extents) is skipped and counted with its file
  offset (`Backup::skipped_blocks`), never read; pages are found by their own page ids.
- `record`: data records. It handles the fixed part, the null bitmap, variable-length columns, and forwarding
  stubs.
- `catalog`: the tables and columns, in types shared by both catalog flavours, and the branch that chooses the
  flavour from the versions.
  - `sql2000`: `sysobjects`, `sysindexes` and `syscolumns`. The reader checks the column offsets it relies on against
    `syscolumns`' description of these tables.
  - `sql2008`: `sys.sysallocunits` (object 7), `sys.sysrowsets` (5), `sys.sysrscols` (3), `sys.sysschobjs` (34) and
    `sys.syscolpars` (41). `sys.sysallocunits` is found from the page headers and accepted only when it names its
    own first page. `sys.sysrowsets` and `sys.sysrscols` are found through it by their fixed unit ids (object id
    << 16, as `sys.sysallocunits`' own); `sys.sysschobjs` and `sys.syscolpars` through their clustered rowsets in
    `sys.sysrowsets`. Before relying on any of them, the reader checks the
    offset, type and null bit of every column it reads against `sys.sysrscols`' own description of these five tables,
    and requires `sys.sysschobjs` to list `sysschobjs` and `syscolpars` under their ids. A user table is a
    `sys.sysschobjs` row of type `U ` (the `sys` schema's `trace_xe_action_map` and `trace_xe_event_map`, listed so
    but without a rowset, are left out); its rowset is the `sys.sysrowsets` row with its object id and index 0 (a heap)
    or 1 (a clustered index); its allocation units are the `sys.sysallocunits` rows that rowset owns (type 1
    in-row, 2 LOB, 3 row-overflow); its columns come from `sys.syscolpars`, and their place in the record from
    `sys.sysrscols` (the rowset column whose id is the column id). A column the rowset does not store is computed.
- `version`: SQL Server releases by internal database version and by backup software version.
- `table`: heap scans (IAM chains filtered by PFS allocation, pages in file and page order, with forwarded rows
  followed) and clustered scans (the leaf-page chain); each page's owner is checked (its object id, or from SQL
  Server 2005 on its allocation unit). In a database upgraded from SQL Server 2000, a user table's pages may still
  carry the table's object id and index id as SQL Server 2000 wrote them, not its allocation unit ("for databases
  upgraded from SQL Server 2000, they will still be the actual object ID and index ID", Anatomy of a page): such a
  data page belongs to the table when its object id is the table's (index id 0 for a heap), and such a text page
  when its index id is 255, SQL Server 2000's index id of a table's text b-tree (Text in Row table option). A scan
  counts these data pages (`ScanStats::upgraded_pages`). It reads text, ntext and image values stored in small text
  roots or in text trees (below), and from SQL Server 2008 on values moved to row-overflow pages (behind their
  24-byte row-overflow pointer, `max` values of up to 8,000 bytes included) and `max` values behind a 16-byte text
  pointer to a small root or a text tree.
  `max` values stored in the row are read as any variable-length value. Other in-row roots, among them those of LOB
  values kept in the row, are refused per table.

  A text tree's root is a text record of structure type 5 (`LARGE_ROOT_YUKON`). After the 14-byte text record
  header come its maximum and current link counts (2 bytes each), its level (2) and 4 unused bytes, then its links
  from byte 24, 12 bytes each: a 4-byte size or offset and the child's address (page 4, file 2, slot 2). With five
  links it is 84 bytes long. An intermediate node is of structure type 2 (`INTERNAL`): the same counts and level,
  then links from byte 20, 16 bytes each: a 4-byte size or offset, 4 unused bytes and the child's address. Its length
  follows its current link count. The leaves are DATA records (type 3), whose bytes follow their 14-byte header; the
  value is the leaves' bytes in link order. A child's structure type says whether it is a node or a leaf. Each
  node's link fields must agree with the data below them, read either as each child's size or as the running offset
  of its end (from the node's first byte or the value's): the published dumps show both a size and an offset for
  each child, and none says which the field holds. A tree that does not agree, links that loop or join, a child of
  another structure type and a root of another structure type fail the value's row. A root of structure type 4,
  which no published source lays out, is read by its observed layout (see "Observed, not published" below).
- `value`: typed values. Supported types: integers, bit, char, varchar, nchar, nvarchar, text, ntext, binary,
  varbinary, image, the `max` types, datetime, smalldatetime, float, real, decimal, numeric, money and smallmoney.

`Database::scan` reads one table's rows; nothing else decodes a user table's records. `Database::scan_columns` decodes
only the columns its caller wants: any other column's value is skipped by its stored length (its end in the record's
offset array) and never followed, its cell given as NULL (`ScanStats::cells_skipped`), so a value the reader would
refuse in such a column, or a computed column, fails neither its row nor its table. The catalog flavours decode
records of the system base tables named above and of no other system table. `Database::read_trace` names every table a
scan was asked to read, so a caller can show which tables it read and which it left alone.
`Database::header_slot_count` counts a table's record slots from its data pages' headers without decoding a record.

## What it refuses

It never guesses. These all give an `Unsupported` error; the deliberate refusals also carry a `Refusal` kind, so a
caller can tell the operator what to do:

- compressed or encrypted backups and streams (`Compressed`, `Encrypted`), and a file that starts with an `MSSQLBAK`
  header in place of the tape format, as SQL Server 2022 writes a compressed or an encrypted backup
  (`CompressedOrEncrypted`; the header is not documented, so the two are not told apart);
- differential and incremental backups (`Differential`), and log backups and any backup with no database data
  stream (`Log`);
- releases other than SQL Server 2000 and 2008 to 2022, and a SQL Server 2000 backup whose database version is not
  539 (`Version`; the message names the release); SQL Server 2005 backups (`Sql2005`);
- a continuation file of a backup spanning several files, and a file that lacks the database's first pages, as one
  file of a backup striped over several files does (`Striped`);
- per table: row, page and columnstore compression (`TableCompression`), a table with more than one partition, a
  computed column the scan decodes, and a column whose type in its rowset differs from the catalog's;
- catalogs whose layout differs from the expected one;
- per row: a text, ntext or image value whose root is of a structure type other than 0 (a small root), 5 (a text
  tree's root) and 4 (a text tree's root of the observed layout, below), and a text tree that cannot be followed
  (`TextTree`): no published source this reader uses gives the layout of those roots.
  `Database::scan_with_failed_rows` gives such a row to its caller with its other cells (the value NULL) and reads
  on, counting it (`ScanStats::rows_failed`); `Database::scan` refuses it;
- per table, in a column the scan decodes: in-row roots other than the 24-byte row-overflow pointer,
  among them the in-row root of a LOB value (`text`, `ntext`, `image` and the `max` types kept in the row), whose
  layout no published source this reader uses gives; row-overflow pointers of a level above 0; and links that lead
  to anything other than a data fragment;
- an off-row value on a page outside the table's row-overflow and LOB allocation units;
- data streams that are not whole pages.

Malformed input gives a `Malformed` error, never a panic. Every read is bounds-checked, page chains and IAM chains
are checked for loops, and nothing is allocated from an unchecked length.

## Known limits

- **Page checksums are not verified.** No published document read for this reader gives the page checksum
  algorithm. Pages that carry a checksum get the same structural checks as every other page, and a scan counts its
  data pages that carry one (`ScanStats::unverified_checksums`), so a caller can report them. A page whose checksum
  fails is therefore not detected unless its structure fails too; a backup made `WITH CHECKSUM` has had every page's
  checksum checked by the server as it wrote the backup.
- SQL Server 2005 databases are refused (see Releases).
- From SQL Server 2008 on, the boot page is not read, so `Database::version`, `Database::name` and
  `Database::create_version` are `None` there. The backup's header holds the database's name and version too, at
  positions no published document gives; they are not read for any release.
- From SQL Server 2008 on, the catalog's nullability bit is not published, so every column is taken as nullable;
  NULL comes from the record's null bitmap alone, and a NULL in a NOT NULL column is not detected.
- Text trees are read from a root of structure type 5 (`LARGE_ROOT_YUKON`, published) or 4 (observed, below). A
  root of another structure type fails its row: no published document read for this reader describes its layout.
- From SQL Server 2008 on, a LOB value whose root stays in its row (an in-row root of 24 to 72 bytes) is refused per
  table: published sources give the root's size but not its layout. Values of `text`, `ntext`, `image` and the `max`
  types are read only when stored in the row as plain bytes (`max` types), on a row-overflow page, or behind a 16-byte
  pointer to a small root.
- Sparse columns and column sets are not recognised: no published document gives the catalog bit that marks them
  or their record layout. A column set has the `xml` type, which is refused when its table is read.
- Striping is recognised by its effect: a file that lacks the data file's first pages (0, 1 and the boot page 9),
  and a page missing from a table's allocation, are refused. No published document names where a backup records
  its stripe count.
- `MSTL` blocks are taken to hold the log section from their name and their place after the data stream; no
  published document describes them.
- There is no log replay. Changes that the transaction log of a backup holds but that were not yet in the data
  pages are not applied.
- `money` is a little-endian 64-bit integer, as the published example shows. `smalldatetime` assumes minutes
  followed by days, each 16-bit little-endian, by analogy with `datetime` (ticks, then days); no published example
  of its stored bytes was found.
- Data compression did not exist in SQL Server 2000, so the `sql2000` flavour marks every table uncompressed.
- The code page of character data is reported from the collation (only `SQL_Latin1_General_CP1_CI_AS` is known).
  The bytes are returned as stored, because a database can hold text in a code page other than the one its
  collation names.
- Transparent data encryption is not recognised as such: its pages do not parse, and the backup is refused as
  malformed or of an unknown layout.

## Sources

The reader was written from these published documents only.

The container, pages and records (all releases):

- *Microsoft Tape Format Specification*, Version 1.00a, document revision 1.8, Seagate Software, Inc. and
  Microsoft Corporation. Copy read at <http://denver.aelfhame.net/~jharvre/MTF_100a.pdf>. It also gives the
  MTF_DATE_TIME layout of the backup set's write date (§4.3), the backup set's time zone field, and the TAPE block's
  media family and sequence number fields.
- A Microsoft Knowledge Base article on the Microsoft Tape Format block types, archived copy.
  <https://helparchive.huntertur.net/document/47180>
- *Pages and extents architecture guide*, Microsoft Learn (from SQL Server 2005 on: a column moved to a
  `ROW_OVERFLOW_DATA` unit leaves a 24-byte pointer in the row; LOB data that does not fit in the row leaves a 16-byte
  pointer to a tree of text/LOB pages). <https://learn.microsoft.com/en-us/sql/relational-databases/pages-and-extents-architecture-guide>
- *Description of logging and data storage algorithms that extend data reliability in SQL Server* (KB 230785),
  Microsoft. <https://learn.microsoft.com/en-us/troubleshoot/sql/database-engine/database-file-operations/logging-data-storage-algorithms>
- Paul S. Randal, *Inside the Storage Engine: Anatomy of a page*, SQLskills (the header fields; from SQL Server 2005
  on, the object and index id fields name the allocation unit; flag bits 0x200 page checksum and 0x100 torn-page
  bits; the torn-bits field holds one or the other).
  <https://www.sqlskills.com/blogs/paul/inside-the-storage-engine-anatomy-of-a-page/>
- Paul S. Randal, *Inside the Storage Engine: How are allocation unit IDs calculated?*, SQLskills (allocation unit
  id = index id field << 48 | object id field << 16).
  <https://www.sqlskills.com/blogs/paul/inside-the-storage-engine-how-are-allocation-unit-ids-calculated/>
- Paul S. Randal, *Inside the Storage Engine: Anatomy of a record*, SQLskills (the record status bits: the record type
  in bits 1–3, 0x10 a null bitmap, 0x20 variable-length columns, 0x40 a versioning tag; the variable-length offset
  array). <https://www.sqlskills.com/blogs/paul/inside-the-storage-engine-anatomy-of-a-record/>
- Nelson Aloor, *SQL Server: understanding the data page structure*, SQLServerCentral (2012).
  <https://www.sqlservercentral.com/blogs/sql-server-understanding-the-data-page-structure>
- jamesxu98918, *Explore file physical structure – variable length row*, SQLServerCentral (2012).
  <https://www.sqlservercentral.com/blogs/explore-file-physical-structure-variable-length-row>

Values:

- Randolph West, *How SQL Server stores data types: integers and decimals*, bornsql.ca.
  <https://bornsql.ca/blog/how-sql-server-stores-data-types-integers-and-decimals/>
- Randolph West, *How SQL Server stores data types: datetime, date, time and datetime2*, bornsql.ca.
  <https://bornsql.ca/blog/how-sql-server-stores-data-types-datetime-date-time-and-datetime2/>
- Randolph West, *How SQL Server stores data types: money*, bornsql.ca (the stored bytes of money, smallmoney and
  decimal). <https://bornsql.ca/blog/how-sql-server-stores-data-types-money/>
- *money and smallmoney (Transact-SQL)* and *smalldatetime (Transact-SQL)*, Microsoft Learn (sizes and ranges).
  <https://learn.microsoft.com/en-us/sql/t-sql/data-types/money-and-smallmoney-transact-sql>,
  <https://learn.microsoft.com/en-us/sql/t-sql/data-types/smalldatetime-transact-sql>
- *SQL Server Collation Name (Transact-SQL)*, Microsoft Learn.
  <https://learn.microsoft.com/en-us/sql/t-sql/statements/sql-server-collation-name-transact-sql>

Off-row values (SQL Server 2008 and later):

- *sp_tableoption (Transact-SQL)*, Microsoft Learn: `varchar(max)`, `nvarchar(max)` and `varbinary(max)` values are
  stored in the data row up to 8,000 bytes when they fit, otherwise behind a pointer; with `large value types out of
  row` on, behind a 16-byte pointer to the root.
  <https://learn.microsoft.com/en-us/sql/relational-databases/system-stored-procedures/sp-tableoption-transact-sql>
- Dmitri Korotkevitch, *SQL Server Storage Engine: LOB Storage*, aboutsqlserver.com (2013): the 24-byte row-overflow
  pointer ends in the 8-byte address of its row; a `max` value of up to 8,000 bytes that does not fit in the row goes
  to row-overflow pages, a larger one to LOB pages behind a 16-byte pointer to a `LARGE_ROOT_YUKON` root; the data
  records are of type 3 (DATA). <https://aboutsqlserver.com/2013/11/05/sql-server-storage-engine-lob-storage/>
- Sebastian Meine, *Hey, where is my BLOB?*, sqlity.net: a LOB value's in-row pointer takes 24 to 72 bytes (no
  layout given). <https://sqlity.net/en/2534/inline-lob/>
- Sebastian Meine, *Blob and Row Overflow Storage Internals – Row-Overflow Data*, sqlity.net: a row-overflow
  pointer's DBCC PAGE output (level, update sequence, value id, one link of a size and a row id) with the record's
  bytes, which show its type as 2; and a row-overflow data record of the data's length plus 14 bytes.
  <https://sqlity.net/en/1051/blob-and-row-overflow-storage-internals-row-overflow-data/>
- kazamiya, *MSSQL forensics (4) – LOB data structure*, kazamiya.net (2020): the text page record header (record
  length at 2, value id at 4, structure type at 12), the DATA record (type 3) with its data after 14 bytes, and links
  as a size followed by a row id (page, file, slot). Its section "LOB Structure" gives, in tables, the root record of
  type 5 (`LARGE_ROOT_YUKON`: maximum and current link counts, level, 4 unused bytes; links of a 4-byte "Size
  (Offset)" field, page, file and slot) and the intermediate record of type 2 (`INTERNAL`: the counts and level;
  links of the same field, 4 unused bytes, page, file and slot), a root linking to an intermediate record that links
  to DATA records. <https://www.kazamiya.net/en/mssql_4n6-04>

Text trees (all releases that write them):

- Dmitri Korotkevitch, *SQL Server Storage Engine: LOB Storage*, aboutsqlserver.com (2013): a `LARGE_ROOT_YUKON`
  root's dump, "Length: 84", "Level: 0 MaxLinks: 5 CurLinks: 2", its two children as DATA records with a size and an
  offset each (8,040 and 8,040; 7,960 and 16,000), which gives the root's 24-byte header and 12-byte links; under
  32 KB the root links to the DATA records, above it intermediate levels are added.
  <https://aboutsqlserver.com/2013/11/05/sql-server-storage-engine-lob-storage/>
- 桦仔 (lyhabc), *SQLSERVER中的LOB页面简单研究* ("A simple study of LOB pages in SQL Server"), cnblogs (2013): the dump
  of page 408, an `INTERNAL` record of "Length: 196" with "Level: 0 MaxLinks: 501 CurLinks: 11" and eleven DATA
  children, each with a size and a running offset (the last "Size: 312 Offset: 80712"), which gives the intermediate
  record's 20-byte header and 16-byte links and shows that its length follows its current link count; and the dump
  of page 409, a DATA record of "Length: 8054" holding 8,040 bytes, with the same value id.
  <https://www.cnblogs.com/lyhabc/p/3268823.html>
- Kalen Delaney et al., *Microsoft SQL Server 2012 Internals* (Microsoft Press), chapter 8 "Special storage", section
  "Unrestricted-length large object data", the publisher's sample chapter: a value under 32 KB has an 84-byte root
  that links to its blocks of data; above 32 KB intermediate nodes are built between them, on pages not shared
  with other values. <https://www.microsoftpressstore.com/articles/article.aspx?p=2225060> (archived copy:
  <http://web.archive.org/web/20250316165100/https://www.microsoftpressstore.com/articles/article.aspx?p=2225060>)
- Paul S. Randal, *Why LOB data makes shrink run slooooowly*, SQLskills: the text pointer holds the address of the
  tree's top record and a timestamp that the record it points to holds too.
  <https://www.sqlskills.com/blogs/paul/why-lob-data-makes-shrink-run-slooooowly-t-sql-tuesday-006/>

The SQL Server 2000 catalog:

- *sys.sysindexes (Transact-SQL)*, Microsoft Learn (read only through search-result excerpts).
  <https://learn.microsoft.com/en-us/sql/relational-databases/system-compatibility-views/sys-sysindexes-transact-sql>

The catalog of SQL Server 2008 to 2022:

- *JSON_ARRAYAGG (Transact-SQL)* and *JSON_OBJECTAGG (Transact-SQL)*, Microsoft Learn: their examples list the columns
  of objects 3, 5, 6, 7 and 8 from `sys.columns` with their column ids, which gives the names and order of the columns
  of `sys.sysrscols` (3), `sys.sysrowsets` (5) and `sys.sysallocunits` (7).
  <https://learn.microsoft.com/en-us/sql/t-sql/functions/json-arrayagg-transact-sql>,
  <https://learn.microsoft.com/en-us/sql/t-sql/functions/json-objectagg-transact-sql>
- *SQL 2005 System Base Tables*, Database Chronicles (2008): the columns and storage types of the base tables of SQL
  Server 2005, among them `sysallocunits`, `sysrowsets`, `sysrowsetcolumns`, `sysschobjs`, `syscolpars`, `syshobts`
  and `syshobtcolumns`. <https://databasechronicles.wordpress.com/2008/03/08/sql-2005-system-base-tables/>
- Paul S. Randal, *How are default column values stored?*, SQLskills: a query of `sys.sysrscols` with its columns
  and example rows (record offsets 4, 8 and 12, null bits 1 to 3, `ti` 56 for an `int` column).
  <https://www.sqlskills.com/blogs/paul/how-are-default-column-values-stored/>
- *Identify Tables With Dropped Columns*, SQLServerCentral: the storage view's
  `partition_column_id` joined to `sys.columns.column_id`, and a dropped column's id changed to 67108865.
  <https://www.sqlservercentral.com/articles/identify-tables-with-dropped-columns>
- Paul S. Randal, *Disaster recovery 101: fixing metadata corruption without a backup*, SQLskills (`sysobjects` is
  `sys.sysschobjs`, `syscolumns` is `sys.syscolpars`).
  <https://www.sqlskills.com/blogs/paul/disaster-recovery-101-fixing-metadata-corruption-without-a-backup/>
- DBCC CHECKDB output quoted on SQLServerCentral, naming `sys.sysschobjs` (object ID 34) and `sys.syscolpars`
  (object ID 41). <https://www.sqlservercentral.com/forums/topic/table-error-table-sys-sysschobjs-corrupt>,
  <https://www.sqlservercentral.com/forums/topic/5-consistency-errors-in-table-sys-syscolpars>
- *sys.allocation_units*, *sys.partitions*, *sys.columns* and *sys.objects (Transact-SQL)*, Microsoft Learn: the
  allocation unit types (1 in-row, 2 LOB, 3 row-overflow) and their containers (the hobt for types 1 and 3, the
  partition for type 2); index id 0 a heap and 1 a clustered index; `data_compression` (0 none, 1 row, 2 page, 3 and
  4 columnstore); `max_length` −1 for the `max` types; object types `S` (system base table) and `U` (user table).
  <https://learn.microsoft.com/en-us/sql/relational-databases/system-catalog-views/sys-allocation-units-transact-sql>,
  <https://learn.microsoft.com/en-us/sql/relational-databases/system-catalog-views/sys-partitions-transact-sql>,
  <https://learn.microsoft.com/en-us/sql/relational-databases/system-catalog-views/sys-columns-transact-sql>,
  <https://learn.microsoft.com/en-us/sql/relational-databases/system-catalog-views/sys-objects-transact-sql>
- Paul S. Randal, *Search Engine Q&A #20: Boot pages, and boot page corruption*, SQLskills, and Sebastian Meine,
  *The Secret of the Database Boot Page*, sqlity.net: the boot page is page 1:9, of type 13, and holds the database
  version (`dbi_version`). <https://www.sqlskills.com/blogs/paul/search-engine-qa-20-boot-pages-and-boot-page-corruption/>,
  <https://sqlity.net/en/2422/boot-page/>

Backup metadata:

- The MTF specification above: the start-of-set block's software major and minor version (offsets 93 and 94), media
  write date (88) and time zone (95), and its data set name, description and user name; the volume block's device,
  volume and machine names.
- *RESTORE HEADERONLY (Transact-SQL)*, Microsoft Learn: the columns of a SQL Server backup set's header
  (`SoftwareVersionMajor` and `SoftwareVersionMinor`, the server's version; `DatabaseName`, `DatabaseVersion`,
  `BackupStartDate` and others, without their positions in the file).
  <https://learn.microsoft.com/en-us/sql/t-sql/statements/restore-statements-headeronly-transact-sql>
- *Latest updates and version history for SQL Server*, Microsoft Support: SQL Server 2000 is version 8.00, 2005
  9.00, 2008 10.0, 2008 R2 10.50, 2012 11.0, 2014 12.0, 2016 13.0, 2017 14.0, 2019 15.0 and 2022 16.0.
  <https://support.microsoft.com/servicing/sql/kb321185-download-and-install-latest-updates>

Versions:

- *Microsoft SQL Server Internal Database Versions and Compatibility Levels*, SQL Server Builds (the internal
  database version of each release). <https://sqlserverbuilds.blogspot.com/2014/01/sql-server-internal-database-versions.html>

## Points not confirmed by a source

Some details are not in these documents. For SQL Server 2000 they were established from the internal consistency of
a real backup. For SQL Server 2008 to 2022, those the T-SVD-17 fixtures exercise are confirmed against SQL Server
2017, 2019 and 2022 backups (Developer edition 14.0.3580.5, 15.0.4520.7 and 16.0.4295.3) of a synthetic database
that `tools/bak-fixtures` makes; the rest are still inferred. The code marks them where they are used.

SQL Server 2000, established from a real backup:

- how the data stream is padded to a 512-byte boundary;
- the page-header offsets (object and index id in the header);
- the torn-page bit layout;
- the IAM header and bitmap record offsets, and the PFS record offset;
- the boot-page record fields;
- the catalog column offsets (cross-checked against `syscolumns`' description of itself);
- the small text root layout.

A variable-length column past the end of a record's offset array is read as NULL. This matched an export made by
the server itself.

SQL Server 2008 to 2022, confirmed against SQL Server 2017/2019/2022 backups (each converts byte-identically with
the CSV export of the same rows):

- The data stream's padding to a 512-byte boundary, the page header's offsets (page id, type, level, previous and
  next page, slot count) and the allocation unit in its object id and index id fields; every page read is checked
  against its unit in the catalog. Pages carry flag bit 0x200 (a page checksum).
- The IAM header and bitmap and the PFS record, as in SQL Server 2000, for heaps.
- A backup written by one of these releases holds a database of that release: the software version alone chooses
  the catalog flavour.
- The catalog tables' unit and rowset ids: `object id << 16` for `sys.sysallocunits`, `sys.sysrowsets` and
  `sys.sysrscols` (index id field 0 in their page headers), `1 << 48 | object id << 16` for `sys.sysschobjs` and
  `sys.syscolpars`; each is the clustered rowset (index 1) of its object in `sys.sysrowsets`. A user table's unit
  and rowset ids are of the database's own numbering, with index id field 256. (Earlier versions of this reader
  took every catalog table's unit to be `object id << 16`, which is wrong for `sys.sysschobjs` and
  `sys.syscolpars`.)
- The base tables' record offsets for every column this reader uses (each matched `sys.sysrscols`).
- `sys.sysrscols`: the low byte of `ti` is the type id, with the length above it for character and binary types;
  the low 16 bits of `offset` are the record offset, −n for the n-th variable-length column (a clustered key
  column has bits set above them); `nullbit` is the column id; `rscolid` is the table's column id.
- `sys.sysschobjs.nsid` is the schema id (4 for `sys`, 1 for `dbo`); the `sys` schema's `trace_xe_action_map` and
  `trace_xe_event_map` are type `U ` without a rowset.
- `sys.sysrowsets.cmprlevel` is the `data_compression` of `sys.partitions`: a table rebuilt with page compression
  has 2 and is refused.
- `sys.syscolpars` rows of a table have `number` 0.
- SQL Server 2019 and 2022 write a second `MSDA` block holding the data file's first 16 pages again; its pages
  equal the first copy's except the boot page's. SQL Server 2017 writes one.
- A SQL Server 2022 backup made `WITH COMPRESSION` or `WITH ENCRYPTION` starts with an 8-byte `MSSQLBAK` signature in
  place of the TAPE block. A differential backup sets the start-of-set block's differential bit; a log backup has no
  `MSDA` block.

SQL Server 2008 to 2022, still inferred (the fixtures do not exercise them):

- SQL Server 2008 to 2016 backups: no real backup of those releases has been read. Their catalog is taken to be laid
  out as in 2017 to 2022; the layout check catches a difference in the columns it reads.
- The torn-page bits (the fixtures' pages carry checksums) and the small text root, taken to be as in SQL Server
  2000.
- Clustered user tables (the fixtures' tables are heaps), `bit` columns (`sys.sysrscols.bitpos`), and the types the
  fixtures do not hold (they hold `smallint`, `int`, `float` and `varchar`).
- The types of the `sys.sysrowsets` and `sys.sysrscols` columns that SQL Server 2005 did not have (`cmprlevel`
  tinyint; `ti`, `offset` and `nullbit` int; `bitpos` smallint) are confirmed by `sys.sysrscols` for the columns read,
  but not by a source.
- A table's LOB unit is owned by its rowset's id, taken to be its partition id as well as its hobt id. An off-row
  value on a page of another unit is refused, not read.
- The row-overflow pointer: its type 2 and the field order (level, update sequence, value id, then one link of a
  size and a row id) come from one published record dump; the row id's layout (page 4 bytes, file 2, slot 2) from a
  forensic write-up and from the 8-byte address that ends the pointer. The link's size must equal the length of the
  data read.
- A `max` column's 16-byte complex value is a text pointer (large value types stored out of row); its root must
  be a small root or a text tree's root.
- Text trees (all releases): which value a link's 4-byte field holds (the child's size, or the running offset of
  its end from the node's or the value's first byte), so any of these is accepted when it agrees with the data
  read. The node's level is not used: a child's own structure type tells a node from a leaf. Only the root's value
  id is checked against the text pointer; no source says whether the nodes and leaves below carry it too. No text
  tree with a root of type 5 has been read from a real backup.

Observed, not published: the text tree root of structure type 4. No published write-up lays it out. Its layout was
inferred from a real backup's own bytes: the roots of one game-data table's text values (41 roots, in a database
upgraded from SQL Server 2000 and backed up by SQL Server 2008 R2). Each was 84 bytes long and laid out as the
published type 5 root: after the 14-byte text record header, a maximum link count of 5, a current link count of 1,
level 0 and 4 zero bytes, then from byte 24 one 12-byte link (a 4-byte field, the value's length, then the address
of a DATA record: page 4, file 2, slot 2); the room for the other four links held leftover bytes. The reader reads
such a root as it reads a type 5 root, and accepts the value only when:

- every link leads to a text record in the backup (a link outside it fails the row, not the table);
- every child is a DATA record (an intermediate node below a type 4 root was not observed, and fails the row);
- the links' fields agree with the data, as for type 5, and the last link's field, read as the offset of the
  value's end, equals the length of the value read.

A type 4 root of any other shape fails its row.
- Compressed and encrypted backups of SQL Server 2008 to 2019, and the tape format's own compression and encryption
  bits: no fixture has them; the bits are refused when set.

The synthetic tests build their backups from these layouts. They contain no bytes from real backups; the T-SVD-17
fixtures under `crates/cs-convert/tests/fixtures/bak/` are real backups of a synthetic database.
