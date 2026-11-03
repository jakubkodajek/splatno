//! `splatno` command-line tool.
//!
//! For now it creates and inspects the database and exports issued invoices
//! (PDF, e-mail text). The `mcp`, `run-due`,
//! `backup` and `export` subcommands from the spec are added by their own
//! milestones. Diagnostics go to stderr; stdout carries only command output
//! (the future `mcp` subcommand needs stdout for the protocol alone).

use std::path::{Path, PathBuf};

use anyhow::{Context, Result};
use clap::{Parser, Subcommand};
use splatno_core::db::migrations::LATEST_VERSION;
use splatno_core::domain::actor::Actor;
use splatno_core::domain::invoice::Invoice;
use splatno_core::output::email::EmailText;
use splatno_core::{Database, db, service};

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
    /// Write an issued invoice's PDF to a file (after checking its hash).
    ExportPdf {
        /// Invoice number, e.g. 20260001.
        number: String,
        /// Output file. Defaults to faktura-<number>.pdf or invoice-<number>.pdf.
        out: Option<PathBuf>,
        /// Replace the output file if it exists.
        #[arg(long)]
        force: bool,
    },
    /// Print a ready-to-send e-mail subject and body for an issued invoice.
    EmailText {
        /// Invoice number, e.g. 20260001.
        number: String,
    },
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
        Command::ExportPdf { number, out, force } => {
            let mut db = open(&path)?;
            let invoice = find_invoice(&mut db, &number)?;
            let out = out.unwrap_or_else(|| {
                PathBuf::from(service::documents::pdf_file_name(&number, invoice.language))
            });
            service::documents::export_pdf(&mut db, Actor::Cli, invoice.id, &out, force)
                .with_context(|| format!("cannot export invoice {number}"))?;
            eprintln!("wrote {}", out.display());
        }
        Command::EmailText { number } => {
            let mut db = open(&path)?;
            let invoice = find_invoice(&mut db, &number)?;
            let email = service::documents::email_text(&mut db, invoice.id)?;
            print_email(&email);
        }
    }
    Ok(())
}

fn open(path: &Path) -> Result<Database> {
    Database::open(path).with_context(|| format!("cannot open {}", path.display()))
}

fn find_invoice(db: &mut Database, number: &str) -> Result<Invoice> {
    db::invoices::get_by_number(db.conn(), number)?
        .with_context(|| format!("no invoice with number {number}"))
}

#[allow(clippy::print_stdout)] // printing is this command's purpose
fn print_email(email: &EmailText) {
    println!("Subject: {}\n\n{}", email.subject, email.body);
}

#[allow(clippy::print_stdout)] // printing is this command's purpose
fn print_info(path: &std::path::Path, version: i64) {
    println!("database: {}", path.display());
    println!("schema version: {version} (this build: {LATEST_VERSION})");
}
