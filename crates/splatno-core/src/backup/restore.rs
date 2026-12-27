//! Restoring a snapshot into the live database (`splatno backup --restore`).
//!
//! Steps:
//!
//! 1. Verify the snapshot's database (hash, integrity, schema, documents),
//!    then copy it to a private file next to the live database and verify
//!    that copy again, so what is restored is exactly what was checked.
//!    File copies in `documents/` do not matter here: the database holds
//!    them.
//! 2. Open the live database (it is created if missing). If it already has
//!    data, refuse unless `replace_existing` is set.
//! 3. Write a safety copy of the current data next to it
//!    (`splatno.db.before-restore-<time>`) with `VACUUM INTO`.
//! 4. Copy the snapshot into the live file with SQLite's online backup API
//!    (<https://www.sqlite.org/backup.html>). It takes the proper locks, so
//!    another open Splatno process sees either the old or the new data,
//!    never a mix, and the file is never renamed underneath it (which
//!    Windows would not allow anyway).
//! 5. If the live file is damaged, or was written by a newer Splatno, steps
//!    2 to 4 cannot work. With `replace_existing` it is then renamed to
//!    `splatno.db.damaged-<time>` (never deleted: something may still be
//!    recovered from it) and the checked copy takes its place. Unlike step 4
//!    this is not safe under a program that has the file open: on Unix it
//!    would go on writing to the renamed file. So it is refused with
//!    `restore_target_in_use` when SQLite's locks show such a program.
//! 6. Reopen, which migrates an older snapshot to the current schema, and
//!    append a `restore` entry to the restored audit log.

use std::path::{Path, PathBuf};

use chrono::{DateTime, Utc};
use rusqlite::{Connection, ErrorCode, MAIN_DB, OpenFlags, config::DbConfig};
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
    /// Where the previous database file went if it could not be opened: the
    /// file itself, renamed, with its `-wal` next to it.
    pub damaged_copy: Option<PathBuf>,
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

    // Work on a private copy, checked again, so the file restored is exactly
    // the file verified even if the backup folder changes meanwhile.
    let staging = Staging::copy_from(&snapshot_db, db_path, now)?;
    let mut problems = Vec::new();
    verify::check_database_file(&staging.path, &manifest, &mut problems)?;
    if !problems.is_empty() {
        return Err(Error::BackupInvalid(problems));
    }

    let (safety_copy, damaged_copy) =
        match restore_in_place(db_path, &staging.path, replace_existing, now) {
            Ok(safety_copy) => (safety_copy, None),
            Err(error) if is_unusable(&error) || is_hidden_damage(&error, db_path) => {
                if !replace_existing {
                    return Err(Error::Conflict("restore_target_damaged"));
                }
                refuse_if_in_use(db_path)?;
                let aside = swap_files(db_path, &staging.path, now)?;
                (None, Some(aside))
            }
            Err(error) => return Err(error),
        };
    drop(staging);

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
                "damaged_copy": damaged_copy.as_ref().map(|p| p.display().to_string()),
            }),
        )
    })?;

    Ok(RestoreReport {
        snapshot: report.snapshot,
        safety_copy,
        damaged_copy,
        issued_invoices: manifest.issued_invoices.len(),
        schema_version,
    })
}

/// Steps 2 to 4: keeps a safety copy of the data in the live database, if it
/// has any, and copies the checked snapshot into it. Returns the safety copy.
fn restore_in_place(
    db_path: &Path,
    snapshot: &Path,
    replace_existing: bool,
    now: DateTime<Utc>,
) -> Result<Option<PathBuf>> {
    let mut live = Database::open(db_path)?;
    let safety_copy = if has_data(&live)? {
        if !replace_existing {
            return Err(Error::Conflict("restore_target_not_empty"));
        }
        Some(write_safety_copy(&live, db_path, now)?)
    } else {
        None
    };
    live.conn_mut()
        .restore(MAIN_DB, snapshot, None::<fn(rusqlite::backup::Progress)>)?;
    Ok(safety_copy)
}

/// Whether the live file itself is the problem, so that only putting another
/// file in its place helps. A locked file, a full disk or another program's
/// database (`not_a_splatno_database`) is not.
fn is_unusable(error: &Error) -> bool {
    match error {
        Error::SchemaTooNew { .. } => true,
        Error::Database(error) => matches!(
            error.sqlite_error_code(),
            Some(ErrorCode::NotADatabase | ErrorCode::DatabaseCorrupt)
        ),
        _ => false,
    }
}

/// Whether a failure with any other SQLite code comes from damage after all.
/// `VACUUM INTO` answers "database or disk is full" for some damaged pages,
/// for example, so the code alone does not tell; the integrity check does. A
/// healthy file passes it, whatever the failure was, and a locked one is
/// never judged.
fn is_hidden_damage(error: &Error, db_path: &Path) -> bool {
    let Error::Database(error) = error else {
        return false;
    };
    if is_locked(error) {
        return false;
    }
    let check = || -> Result<String> {
        let conn = Connection::open_with_flags(db_path, OpenFlags::SQLITE_OPEN_READ_WRITE)?;
        db::harden(&conn)?;
        conn.busy_timeout(db::BUSY_TIMEOUT)?;
        Ok(conn.query_row("PRAGMA integrity_check(1)", [], |row| row.get(0))?)
    };
    match check() {
        Ok(answer) => answer != "ok",
        Err(error) => is_unusable(&error),
    }
}

fn is_locked(error: &rusqlite::Error) -> bool {
    matches!(
        error.sqlite_error_code(),
        Some(ErrorCode::DatabaseBusy | ErrorCode::DatabaseLocked)
    )
}

/// Fails if another program has the database open. A connection in WAL mode
/// keeps a shared lock on the file for as long as it is open, so nobody else
/// can get the exclusive one (<https://www.sqlite.org/wal.html#noshm>); this
/// works on every system and changes nothing in the file. It cannot see every
/// program: not one that opens the file right after this, nor one that has
/// written nothing yet (an empty `-wal`) when the damage is in the header. So
/// the messages ask to close the programs first in any case.
fn refuse_if_in_use(db_path: &Path) -> Result<()> {
    let probe = || -> rusqlite::Result<()> {
        let conn = Connection::open_with_flags(db_path, OpenFlags::SQLITE_OPEN_READ_WRITE)?;
        // The damaged file and its `-wal` are kept as they are.
        conn.set_db_config(DbConfig::SQLITE_DBCONFIG_NO_CKPT_ON_CLOSE, true)?;
        conn.pragma_update_and_check(None, "locking_mode", "EXCLUSIVE", |_| Ok(()))?;
        conn.execute_batch("BEGIN EXCLUSIVE; ROLLBACK;")
    };
    match probe() {
        Err(error) if is_locked(&error) => Err(Error::Conflict("restore_target_in_use")),
        // Any other error is the damage this restore is about.
        _ => Ok(()),
    }
}

/// Renames the unusable database to `<db>.damaged-<time>` and `snapshot` to
/// `db_path`; returns the new name of the old file. If a step fails, the old
/// files get their names back.
///
/// The side files move first: SQLite would play a `-wal` or `-journal` left
/// behind into the new database.
fn swap_files(db_path: &Path, snapshot: &Path, now: DateTime<Utc>) -> Result<PathBuf> {
    let aside = free_sibling(db_path, "damaged", now);
    let mut moved: Vec<(PathBuf, PathBuf)> = Vec::new();
    let mut swap = || {
        for suffix in ["-wal", "-shm", "-journal", ""] {
            let (from, to) = (with_suffix(db_path, suffix), with_suffix(&aside, suffix));
            if suffix.is_empty() || from.exists() {
                std::fs::rename(&from, &to)?;
                moved.push((from, to));
            }
        }
        std::fs::rename(snapshot, db_path)
    };
    if let Err(error) = swap() {
        for (from, to) in moved.iter().rev() {
            let _ = std::fs::rename(to, from);
        }
        // ERROR_SHARING_VIOLATION: Windows does not rename a file another
        // program has open.
        if cfg!(windows) && error.raw_os_error() == Some(32) {
            return Err(Error::Conflict("restore_target_in_use"));
        }
        return Err(error.into());
    }
    Ok(aside)
}

fn with_suffix(path: &Path, suffix: &str) -> PathBuf {
    let mut name = path.file_name().unwrap_or_default().to_os_string();
    name.push(suffix);
    path.with_file_name(name)
}

/// `<db>.<label>-<time>`, or with `-2`, `-3`, ... after it if that name is
/// taken (two restores in one second).
fn free_sibling(db_path: &Path, label: &str, now: DateTime<Utc>) -> PathBuf {
    let first = with_suffix(db_path, &format!(".{label}-{}", snapshot_name(now)));
    let mut path = first.clone();
    let mut number = 2;
    while path.exists() {
        path = with_suffix(&first, &format!("-{number}"));
        number += 1;
    }
    path
}

/// A private copy of the snapshot database next to the live one, removed
/// when dropped.
struct Staging {
    path: PathBuf,
}

impl Staging {
    fn copy_from(snapshot_db: &Path, db_path: &Path, now: DateTime<Utc>) -> Result<Staging> {
        if let Some(parent) = db_path.parent().filter(|p| !p.as_os_str().is_empty()) {
            db::create_private_dir(parent)?;
        }
        // The random part keeps two restores in one second apart.
        let id = uuid::Uuid::new_v4().simple();
        let path = with_suffix(db_path, &format!(".restoring-{}-{id}", snapshot_name(now)));
        let mut source = std::fs::File::open(snapshot_db)?;
        let staging = Staging { path };
        db::create_private_file(&staging.path)?;
        let mut target = std::fs::OpenOptions::new()
            .write(true)
            .open(&staging.path)?;
        std::io::copy(&mut source, &mut target)?;
        target.sync_all()?;
        Ok(staging)
    }
}

impl Drop for Staging {
    fn drop(&mut self) {
        // Best effort: a leftover copy holds the same data as the backup.
        let _ = std::fs::remove_file(&self.path);
    }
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
    let path = free_sibling(db_path, "before-restore", now);
    let text = path.to_str().ok_or_else(|| {
        std::io::Error::new(
            std::io::ErrorKind::InvalidInput,
            "database path is not valid UTF-8",
        )
    })?;
    db::create_private_file(&path)?;
    if let Err(error) = db.conn().execute("VACUUM INTO ?1", [text]) {
        // Half a copy must not look like a safety copy.
        let _ = std::fs::remove_file(&path);
        return Err(error.into());
    }
    Ok(path)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn failure(code: i32) -> Error {
        rusqlite::Error::SqliteFailure(rusqlite::ffi::Error::new(code), None).into()
    }

    /// The disk may really be full, and a lock says nothing about the file.
    #[test]
    fn a_healthy_or_locked_database_is_not_damaged() {
        let dir = tempfile::tempdir().expect("tempdir");
        let path = dir.path().join("splatno.db");
        let open = Database::open(&path).expect("open");
        let full = failure(rusqlite::ffi::SQLITE_FULL);
        assert!(!is_unusable(&full) && !is_hidden_damage(&full, &path));
        open.conn().execute_batch("BEGIN IMMEDIATE").expect("lock");
        assert!(!is_hidden_damage(&full, &path));
        drop(open);

        std::fs::write(&path, b"garbage ".repeat(1000)).expect("write");
        assert!(is_hidden_damage(&full, &path));
        for code in [rusqlite::ffi::SQLITE_BUSY, rusqlite::ffi::SQLITE_LOCKED] {
            assert!(!is_unusable(&failure(code)));
            assert!(!is_hidden_damage(&failure(code), &path));
        }
        let denied = std::io::Error::from(std::io::ErrorKind::PermissionDenied);
        assert!(!is_hidden_damage(&denied.into(), &path));
    }
}
