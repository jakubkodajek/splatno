//! `splatno` command-line tool.
//!
//! For now it only creates and inspects the database. The `mcp`, `run-due`,
//! `backup` and `export` subcommands from the spec are added by their own
//! milestones. Diagnostics go to stderr; stdout carries only command output
//! (the future `mcp` subcommand needs stdout for the protocol alone).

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
            Database::open(&path).with_context(|| format!("cannot open {}", path.display()))?;
            eprintln!("database ready at {}", path.display());
        }
        Command::Info => {
            let db =
                Database::open(&path).with_context(|| format!("cannot open {}", path.display()))?;
            print_info(&path, db.schema_version()?);
        }
    }
    Ok(())
}

#[allow(clippy::print_stdout)] // printing is this command's purpose
fn print_info(path: &std::path::Path, version: i64) {
    println!("database: {}", path.display());
    println!("schema version: {version} (this build: {LATEST_VERSION})");
}
