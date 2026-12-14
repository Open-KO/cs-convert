//! A hidden diagnostic: what a SQL Server backup (`.bak`) holds, from its container and catalog alone.
//!
//! `bak info` lists the backup's container blocks, the database version and name, and every user table with its
//! columns, its row count from the catalog, its slot count from the data pages' headers, and how a conversion marks
//! it (SVD-144). It decodes no record of any table. Conversion reads a backup through `convert --server` (SVD-140).

use std::{io::Write, path::PathBuf};

use clap::Subcommand;
use ko_formats::server_export::{TableStatus, table_status, type_text};
use mssql_bak::{Backup, Storage};

use crate::plugin::FormatResult;

#[derive(Subcommand)]
pub(super) enum BakCommand {
    /// The backup's container, database version and name, and each user table's columns and counts.
    Info { file: PathBuf },
}

pub(super) fn run(command: &BakCommand, out: &mut impl Write) -> FormatResult<()> {
    match command {
        BakCommand::Info { file } => info(file, out),
    }
}

fn info(file: &std::path::Path, out: &mut impl Write) -> FormatResult<()> {
    let backup = Backup::open(file)?;
    let mtf = backup.mtf_info();
    let blocks: Vec<String> = mtf
        .blocks
        .iter()
        .map(|(kind, count)| format!("{}×{count}", String::from_utf8_lossy(kind)))
        .collect();
    writeln!(out, "container blocks: {}", blocks.join(" "))?;
    writeln!(
        out,
        "backup software version: {}.{}",
        mtf.software_version.0, mtf.software_version.1
    )?;
    match mtf.written {
        Some(date) => writeln!(out, "written: {date}")?,
        None => writeln!(out, "written: unknown")?,
    }
    writeln!(out, "log: {} bytes (not replayed)", mtf.log_bytes)?;
    let (pages, empty) = backup.page_counts();
    writeln!(out, "pages: {pages} ({empty} never formatted)")?;
    // SVD-143, SVD-144: blocks of the data that are not pages, skipped; their offsets, never their content.
    let skipped = backup.skipped_blocks();
    if !skipped.is_empty() {
        let offsets: Vec<String> = skipped.iter().map(u64::to_string).collect();
        writeln!(
            out,
            "blocks skipped as not pages: {} (at {})",
            skipped.len(),
            offsets.join(", ")
        )?;
    }
    let database = backup.database()?;
    let release =
        mssql_bak::version::release_for_software_version(mtf.software_version.0, mtf.software_version.1)
            .unwrap_or("an unknown release");
    writeln!(out, "release: {release} (from the backup set)")?;
    // The boot page is read for SQL Server 2000 databases only.
    match (database.version(), database.create_version()) {
        (Some(version), Some(created)) => writeln!(
            out,
            "database version: {version} (boot page; created at {created})"
        )?,
        (Some(version), None) => writeln!(out, "database version: {version} (boot page)")?,
        _ => writeln!(out, "database version: not read for this release")?,
    }
    writeln!(
        out,
        "database name: {}",
        database.name().unwrap_or("not read for this release")
    )?;
    writeln!(out, "tables: {}", database.tables().len())?;
    for table in database.tables() {
        let storage = match table.storage {
            Storage::Heap { .. } => "heap",
            Storage::Clustered { .. } => "clustered",
        };
        // A table whose pages cannot be counted (a page missing or damaged) is still listed, with the reason.
        let slots = match database.header_slot_count(table) {
            Ok(slots) => format!("{slots} slots by page headers"),
            Err(error) => format!("slots not counted: {}", error.message()),
        };
        let status = match table_status(&table.name, table.columns.iter().map(|c| c.name.as_str())) {
            TableStatus::Read => "read by a conversion",
            TableStatus::Personal => "personal: never read",
            TableStatus::Unknown => "unknown: never read",
        };
        writeln!(
            out,
            "\n{} ({storage}{}; rows {} by the catalog, {slots}) [{status}]",
            table.name,
            if table.lob_first_iam.is_some() {
                ", text/image data"
            } else {
                ""
            },
            table.catalog_row_count,
        )?;
        for column in &table.columns {
            let code_page = match column.code_page() {
                Some(cp) => format!(" collation code page {cp}"),
                None if column.sql_type.is_code_page_text() => {
                    format!(" collation {:#x} (code page unknown)", column.collation_id)
                }
                None => String::new(),
            };
            writeln!(
                out,
                "  {} {} {}{}{}",
                column.name,
                type_text(column),
                if column.nullable { "NULL" } else { "NOT NULL" },
                if column.computed { " computed" } else { "" },
                code_page
            )?;
        }
    }
    Ok(())
}
