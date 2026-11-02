//! `splatno` command-line tool.
//!
//! Diagnostics go to stderr; stdout carries only command output (the future
//! `mcp` subcommand needs stdout for the protocol alone). A command that
//! finds a problem exits with a non-zero status, so schedulers and scripts
//! notice.

mod backup_cmd;

use std::path::PathBuf;

use anyhow::{Context, Result};
use clap::{Parser, Subcommand};
use splatno_core::Database;
use splatno_core::db::migrations::LATEST_VERSION;

#[derive(Debug, Parser)]
#[command(
    name = "splatno",
    version,
    about = "Local-first invoicing for a Czech sole trader"
)]
struct Cli {
    /// Path to the database file. Defaults to the platform data directory.
    #[arg(long, global = true, value_name = "PATH")]
    db: Option<PathBuf>,

    #[command(subcommand)]
    command: Command,
}

#[derive(Debug, Subcommand)]
enum Command {
    /// Create the database (or migrate it to the current schema).
    Init,
    /// Print the database path and schema version.
    Info,
    /// Back up, list, verify or restore snapshots, or set the backup folder.
    Backup(backup_cmd::BackupArgs),
    /// Export everything (JSON, CSV and documents) into a new folder.
    Export {
        /// Folder to create the export in.
        #[arg(long, value_name = "DIR")]
        to: PathBuf,
    },
    /// Run scheduled work that is due. Meant for cron, launchd or Task
    /// Scheduler; see docs/scheduling.md.
    RunDue,
}

fn main() -> Result<()> {
    let cli = Cli::parse();
    let path = match cli.db {
        Some(path) => path,
        None => splatno_core::paths::default_database_path()
            .context("cannot determine the data directory; pass --db")?,
    };

    match cli.command {
        Command::Init => {
            open(&path)?;
            eprintln!("database ready at {}", path.display());
        }
        Command::Info => {
            let db = open(&path)?;
            print_info(&path, db.schema_version()?);
        }
        Command::Backup(args) => backup_cmd::run(&path, args)?,
        Command::Export { to } => backup_cmd::export(&path, &to)?,
        Command::RunDue => run_due(&path)?,
    }
    Ok(())
}

pub(crate) fn open(path: &std::path::Path) -> Result<Database> {
    Database::open(path).with_context(|| format!("cannot open {}", path.display()))
}

/// Each step runs even if an earlier one failed; the command fails if any
/// step did. Steps for recurring invoices and reminders are added by their
/// milestones; keep the backup last so it includes their changes.
fn run_due(path: &std::path::Path) -> Result<()> {
    let db = open(path)?;
    let mut failed = 0;
    if let Err(error) = backup_cmd::run_due_step(&db) {
        eprintln!("backup: {error:#}");
        failed += 1;
    }
    anyhow::ensure!(failed == 0, "{failed} run-due step(s) failed");
    Ok(())
}

#[allow(clippy::print_stdout)] // printing is this command's purpose
fn print_info(path: &std::path::Path, version: i64) {
    println!("database: {}", path.display());
    println!("schema version: {version} (this build: {LATEST_VERSION})");
}
