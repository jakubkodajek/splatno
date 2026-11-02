//! Restoring a snapshot into the live database (`splatno backup --restore`).
//!
//! Steps:
//!
//! 1. Verify the snapshot's database (hash, integrity, documents). File
//!    copies in `documents/` do not matter here: the database holds them.
//! 2. Open the live database (it is created if missing). If it already has
//!    data, refuse unless `replace_existing` is set.
//! 3. Write a safety copy of the current data next to it
//!    (`splatno.db.before-restore-<time>`) with `VACUUM INTO`.
//! 4. Copy the snapshot into the live file with SQLite's online backup API
//!    (<https://www.sqlite.org/backup.html>). It takes the proper locks, so
//!    another open Splatno process sees either the old or the new data,
//!    never a mix, and the file is never renamed underneath it (which
//!    Windows would not allow anyway).
//! 5. Reopen, which migrates an older snapshot to the current schema, and
//!    append a `restore` entry to the restored audit log.

use std::path::{Path, PathBuf};

use chrono::{DateTime, Utc};
use rusqlite::MAIN_DB;
use serde::Serialize;
use serde_json::json;

use super::manifest::Manifest;
use super::{snapshot_name, verify};
use crate::db::{self, Database};
use crate::domain::actor::Actor;
use crate::error::{Error, Result};
use crate::service::require_not_mcp;

/// Result of [`restore_snapshot`].
#[derive(Debug, Clone, Serialize)]
pub struct RestoreReport {
    pub snapshot: String,
    /// Where the data that was replaced went, if there was any.
    pub safety_copy: Option<PathBuf>,
    pub issued_invoices: usize,
    /// Schema version after migration.
    pub schema_version: i64,
}

/// Replaces the database at `db_path` with the snapshot in `snapshot_dir`.
pub fn restore_snapshot(
    db_path: &Path,
    snapshot_dir: &Path,
    actor: Actor,
    replace_existing: bool,
    now: DateTime<Utc>,
) -> Result<RestoreReport> {
    require_not_mcp(actor, "restore")?;

    let report = verify::verify_snapshot(snapshot_dir)?;
    if !report.can_restore() {
        return Err(Error::BackupInvalid(report.database_problems));
    }
    let manifest = Manifest::read(snapshot_dir)?;
    // verify_snapshot checked that this is a safe relative path.
    let snapshot_db = snapshot_dir.join(&manifest.database.file);

    let mut live = Database::open(db_path)?;
    let safety_copy = if has_data(&live)? {
        if !replace_existing {
            return Err(Error::Conflict("restore_target_not_empty"));
        }
        Some(write_safety_copy(&live, db_path, now)?)
    } else {
        None
    };

    live.conn_mut().restore(
        MAIN_DB,
        &snapshot_db,
        None::<fn(rusqlite::backup::Progress)>,
    )?;
    drop(live);

    let mut restored = Database::open(db_path)?;
    let schema_version = restored.schema_version()?;
    restored.write(|tx| {
        db::audit::record(
            tx,
            actor,
            "database",
            &report.snapshot,
            "restore",
            &json!({
                "snapshot": report.snapshot,
                "snapshot_created_at": manifest.created_at,
                "safety_copy": safety_copy.as_ref().map(|p| p.display().to_string()),
            }),
        )
    })?;

    Ok(RestoreReport {
        snapshot: report.snapshot,
        safety_copy,
        issued_invoices: manifest.issued_invoices.len(),
        schema_version,
    })
}

/// True if the database holds a profile, a contact or an invoice.
fn has_data(db: &Database) -> Result<bool> {
    Ok(db.conn().query_row(
        "SELECT EXISTS (SELECT 1 FROM profile)
             OR EXISTS (SELECT 1 FROM contacts)
             OR EXISTS (SELECT 1 FROM invoices)",
        [],
        |row| row.get(0),
    )?)
}

/// Copies the current data to `<db>.before-restore-<time>` in the same
/// folder and returns that path.
fn write_safety_copy(db: &Database, db_path: &Path, now: DateTime<Utc>) -> Result<PathBuf> {
    let mut name = db_path.file_name().unwrap_or_default().to_os_string();
    name.push(format!(".before-restore-{}", snapshot_name(now)));
    let path = db_path.with_file_name(name);
    if path.exists() {
        return Err(Error::Conflict("safety_copy_exists"));
    }
    let text = path.to_str().ok_or_else(|| {
        std::io::Error::new(
            std::io::ErrorKind::InvalidInput,
            "database path is not valid UTF-8",
        )
    })?;
    db::create_private_file(&path)?;
    db.conn().execute("VACUUM INTO ?1", [text])?;
    Ok(path)
}
