//! Backups (F21): consistent snapshots of the database plus copies of the
//! issued documents, retention, verification and restore.
//!
//! A backup folder looks like this:
//!
//! ```text
//! <backup folder>/
//!   snapshots/
//!     2026-11-02T215900Z/      one folder per snapshot, named by UTC time
//!       splatno.db             complete database (single file, no -wal)
//!       manifest.json          sizes and SHA-256 hashes, see `manifest`
//!     2026-11-03T080000Z/
//!   documents/                 issued PDFs and ISDOC files, shared by all
//!     20260001.pdf             snapshots and never deleted by Splatno
//! ```
//!
//! The database already contains every issued document (`invoice_documents`),
//! so a snapshot alone is enough to restore. The `documents/` copies are
//! there so the PDFs can be opened without Splatno and as a second, separately
//! hashed copy. A document file is never overwritten: if a name is taken by
//! different content, the new copy gets the hash in its name.
//!
//! Snapshots are made with `VACUUM INTO`, which writes a consistent,
//! compacted copy from one read transaction while other processes keep
//! working (<https://www.sqlite.org/lang_vacuum.html#vacuuminto>). A snapshot
//! is assembled in a `.tmp-*` folder and renamed into place only when it is
//! complete, so a crash never leaves a half-written snapshot under a valid
//! name.
//!
//! Nothing here is available to AI clients; the CLI and the desktop app call
//! it with their own [`Actor`].

pub mod files;
pub mod manifest;
pub mod restore;
pub mod retention;
pub mod verify;

use std::io;
use std::path::{Path, PathBuf};

use chrono::{DateTime, NaiveDateTime, TimeDelta, Utc};
use rusqlite::Connection;
use serde::Serialize;

use crate::db::{self, Database, create_private_dir, create_private_file};
use crate::domain::actor::Actor;
use crate::domain::backup::BackupSettings;
use crate::error::{Error, Result};
use crate::service::require_not_mcp;
use files::UnfinishedDir;
use manifest::{DocumentEntry, FORMAT_VERSION, FileEntry, IssuedInvoice, Manifest};
use retention::{Candidate, KeepReason};

pub use restore::{RestoreReport, restore_snapshot};
pub use verify::{VerifyReport, verify_database, verify_snapshot};

/// Sub-folder of the backup folder that holds the snapshots.
pub const SNAPSHOTS_DIR: &str = "snapshots";
/// Sub-folder of the backup folder that holds document copies.
pub const DOCUMENTS_DIR: &str = "documents";
/// Database file name inside a snapshot.
pub const SNAPSHOT_DB_FILE: &str = "splatno.db";
/// Snapshot folder names: UTC time without `:` (not allowed on Windows).
const NAME_FORMAT: &str = "%Y-%m-%dT%H%M%SZ";

/// Something wrong found while backing up or verifying. `code` is stable and
/// meant for translation; `subject` names the file or invoice concerned.
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub struct BackupProblem {
    pub code: &'static str,
    pub subject: String,
}

impl BackupProblem {
    pub(crate) fn new(code: &'static str, subject: impl Into<String>) -> Self {
        BackupProblem {
            code,
            subject: subject.into(),
        }
    }
}

impl std::fmt::Display for BackupProblem {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        write!(f, "{}: {}", self.code, self.subject)
    }
}

/// A snapshot folder found in a backup folder.
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub struct SnapshotInfo {
    pub name: String,
    pub created_at: DateTime<Utc>,
    pub path: PathBuf,
}

/// Result of [`create_snapshot`].
#[derive(Debug, Clone, Serialize)]
pub struct SnapshotReport {
    pub snapshot: SnapshotInfo,
    pub database_bytes: u64,
    pub issued_invoices: usize,
    pub documents_total: usize,
    /// Document files written to `documents/` by this run (the rest were
    /// already there with the same content).
    pub documents_written: usize,
    /// The backup folder is on the same volume as the database.
    pub same_volume: bool,
    /// Stored documents whose bytes no longer match their recorded hash.
    /// The snapshot is still written (it is the best copy there is), but the
    /// caller must tell the user.
    pub problems: Vec<BackupProblem>,
}

/// Result of [`prune`].
#[derive(Debug, Clone, Default, Serialize)]
pub struct PruneReport {
    pub removed: Vec<String>,
    pub kept: usize,
    /// Snapshots kept only because they hold issued invoices the newest
    /// snapshot lacks.
    pub protected: Vec<String>,
}

/// Result of [`run_backup`]: a new snapshot and the retention pass after it.
#[derive(Debug, Clone, Serialize)]
pub struct BackupOutcome {
    pub snapshot: SnapshotReport,
    pub prune: PruneReport,
}

/// What [`run_due_backup`] did.
#[derive(Debug, Clone, Serialize)]
#[serde(tag = "result", rename_all = "snake_case")]
pub enum DueBackup {
    /// No backup folder is configured yet.
    NotConfigured,
    /// A snapshot from today (UTC) already exists.
    AlreadyDone {
        snapshot: String,
    },
    Done(Box<BackupOutcome>),
}

/// Formats a snapshot folder name for `time` (second precision).
pub fn snapshot_name(time: DateTime<Utc>) -> String {
    time.format(NAME_FORMAT).to_string()
}

/// Parses a snapshot folder name; `None` for anything else.
pub fn parse_snapshot_name(name: &str) -> Option<DateTime<Utc>> {
    let time = NaiveDateTime::parse_from_str(name, NAME_FORMAT)
        .ok()?
        .and_utc();
    // Only accept the canonical spelling, so a folder that merely parses
    // (different padding) is never mistaken for one of ours.
    (snapshot_name(time) == name).then_some(time)
}

/// Backs up now into `root` and applies retention. This is what the
/// desktop app calls for "Zálohovat teď" and what `splatno backup` runs.
///
/// Snapshot names have whole seconds. If this one is taken (two backups in
/// one second), the snapshot gets the next free second instead of failing.
pub fn run_backup(
    db: &Database,
    actor: Actor,
    root: &Path,
    settings: &BackupSettings,
    now: DateTime<Utc>,
) -> Result<BackupOutcome> {
    require_not_mcp(actor, "backup")?;
    let snapshot = with_free_second(now, "backup_exists", |at| create_snapshot(db, root, at))?;
    let prune = prune(root, settings.keep_daily, settings.keep_monthly, now)?;
    Ok(BackupOutcome { snapshot, prune })
}

/// Runs `attempt` with `now`, and with the seconds after it while it fails
/// with the conflict `taken`: the name made from that second is in use.
pub(crate) fn with_free_second<T>(
    now: DateTime<Utc>,
    taken: &str,
    mut attempt: impl FnMut(DateTime<Utc>) -> Result<T>,
) -> Result<T> {
    // A bound only so that a bug cannot loop for ever.
    for second in 0..60 {
        match attempt(now + TimeDelta::seconds(second)) {
            Err(Error::Conflict(code)) if code == taken => {}
            other => return other,
        }
    }
    attempt(now)
}

/// The daily backup step of `splatno run-due`: backs up to the configured
/// folder unless a snapshot from today (UTC) is already there.
pub fn run_due_backup(db: &Database, actor: Actor, now: DateTime<Utc>) -> Result<DueBackup> {
    let settings = db::backup_settings::get(db.conn())?;
    let Some(root) = settings.target_dir.clone() else {
        return Ok(DueBackup::NotConfigured);
    };
    let today = now.date_naive();
    if let Some(existing) = list_snapshots(&root)?
        .into_iter()
        .rev()
        .find(|s| s.created_at.date_naive() == today)
    {
        return Ok(DueBackup::AlreadyDone {
            snapshot: existing.name,
        });
    }
    let outcome = run_backup(db, actor, &root, &settings, now)?;
    Ok(DueBackup::Done(Box::new(outcome)))
}

/// Writes one snapshot of `db` into `root/snapshots/` and copies documents
/// that are not in `root/documents/` yet.
pub fn create_snapshot(db: &Database, root: &Path, now: DateTime<Utc>) -> Result<SnapshotReport> {
    // The folder itself must exist: if it is on an external disk that is not
    // mounted, creating it would silently put the "off-site" backup on the
    // main disk.
    if !root.is_dir() {
        return Err(Error::Conflict("backup_folder_missing"));
    }
    let placement = check_placement(db, root)?;
    let name = snapshot_name(now);
    let snapshots_dir = root.join(SNAPSHOTS_DIR);
    create_private_dir(&snapshots_dir)?;
    create_private_dir(&root.join(DOCUMENTS_DIR))?;

    let final_dir = snapshots_dir.join(&name);
    if final_dir.exists() {
        return Err(Error::Conflict("backup_exists"));
    }
    // Declared before the connection below, so it is dropped after it:
    // Windows cannot remove a folder with an open file in it.
    let unfinished = UnfinishedDir::create(&snapshots_dir, &name, is_snapshot_tmp)?;
    let tmp_dir = unfinished.path();

    let db_file = tmp_dir.join(SNAPSHOT_DB_FILE);
    let db_file_text = db_file.to_str().ok_or_else(|| {
        io::Error::new(
            io::ErrorKind::InvalidInput,
            "backup folder path is not valid UTF-8",
        )
    })?;
    // VACUUM INTO accepts an existing empty file, so the file is created
    // owner-only first instead of being chmod-ed after the data is in it.
    create_private_file(&db_file)?;
    db.conn().execute("VACUUM INTO ?1", [db_file_text])?;

    let mut problems = Vec::new();
    let mut documents_written = 0;
    let (schema_version, issued_invoices, documents) = {
        let snapshot = Connection::open(&db_file)?;
        db::harden(&snapshot)?;
        // A self-contained single file: no -wal or -shm next to it, and it
        // can later be opened read-only.
        let _: String =
            snapshot.pragma_update_and_check(None, "journal_mode", "DELETE", |row| row.get(0))?;
        let schema_version: i64 =
            snapshot.pragma_query_value(None, "user_version", |row| row.get(0))?;
        let issued = db::invoices::issued_keys(&snapshot)?
            .into_iter()
            .map(|(id, number, issue_date)| IssuedInvoice {
                id,
                number,
                issue_date,
            })
            .collect::<Vec<_>>();
        let mut documents = Vec::new();
        db::documents::for_each(&snapshot, |doc| {
            let (entry, written) = store_document(root, &doc, &mut problems)?;
            documents_written += usize::from(written);
            documents.push(entry);
            Ok(())
        })?;
        (schema_version, issued, documents)
    };

    let (sha256, bytes) = files::sha256_file(&db_file)?;
    let manifest = Manifest {
        format: FORMAT_VERSION,
        created_at: now,
        splatno_version: env!("CARGO_PKG_VERSION").to_owned(),
        schema_version,
        database: FileEntry {
            file: SNAPSHOT_DB_FILE.to_owned(),
            sha256,
            bytes,
        },
        issued_invoices,
        documents,
    };
    manifest.write(tmp_dir)?;
    if !unfinished.finish(&final_dir)? {
        return Err(Error::Conflict("backup_exists"));
    }

    Ok(SnapshotReport {
        snapshot: SnapshotInfo {
            name,
            created_at: now,
            path: final_dir,
        },
        database_bytes: bytes,
        issued_invoices: manifest.issued_invoices.len(),
        documents_total: manifest.documents.len(),
        documents_written,
        same_volume: placement.same_volume,
        problems,
    })
}

/// True for `<snapshot name>` and `<snapshot name>-<anything>`: what follows
/// `.tmp-` in the name of an unfinished snapshot folder.
fn is_snapshot_tmp(name: &str) -> bool {
    let length = "2026-11-02T215900Z".len();
    name.get(..length)
        .is_some_and(|name| parse_snapshot_name(name).is_some())
        && name
            .get(length..)
            .is_none_or(|rest| rest.is_empty() || rest.starts_with('-'))
}

/// Where a backup folder sits relative to the database.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize)]
pub struct Placement {
    /// On the same disk or partition as the database: the backup does not
    /// survive a disk failure. Front ends show a warning.
    pub same_volume: bool,
}

/// Refuses a backup folder inside the database's own folder (it would be
/// backed up into itself and lost with it) and tells whether it is on the
/// same volume. `db_file` is the database file.
pub fn check_target(root: &Path, db_file: &Path) -> Result<Placement> {
    let root = std::fs::canonicalize(root)?;
    let data_dir = std::fs::canonicalize(crate::paths::data_dir_of(db_file))?;
    if root.starts_with(&data_dir) {
        return Err(Error::Conflict("backup_inside_data_dir"));
    }
    Ok(Placement {
        same_volume: same_volume(&root, &data_dir)?,
    })
}

/// [`check_target`] for an open database; in-memory databases (tests) have
/// no folder to compare with.
fn check_placement(db: &Database, root: &Path) -> Result<Placement> {
    match db.conn().path().filter(|p| !p.is_empty()) {
        Some(file) => check_target(root, Path::new(file)),
        None => Ok(Placement { same_volume: false }),
    }
}

/// Device ids on Unix; the drive or share prefix elsewhere.
fn same_volume(a: &Path, b: &Path) -> io::Result<bool> {
    #[cfg(unix)]
    {
        use std::os::unix::fs::MetadataExt;
        Ok(std::fs::metadata(a)?.dev() == std::fs::metadata(b)?.dev())
    }
    #[cfg(not(unix))]
    {
        Ok(a.components().next() == b.components().next())
    }
}

/// Copies one document into `root/documents/` unless an identical copy is
/// there. Returns its manifest entry and whether a file was written.
fn store_document(
    root: &Path,
    doc: &db::documents::Document,
    problems: &mut Vec<BackupProblem>,
) -> Result<(DocumentEntry, bool)> {
    let actual = files::sha256_hex(&doc.content);
    if actual != doc.sha256 {
        problems.push(BackupProblem::new(
            "document_hash_mismatch",
            format!("{} ({})", doc.number, doc.kind),
        ));
    }
    let stem = if files::is_portable_file_stem(&doc.number) {
        doc.number.clone()
    } else {
        doc.invoice_id.to_string()
    };
    let ext = doc.extension();
    // Preferred name first; if that is taken by different bytes, a name that
    // includes the hash. Existing files are never replaced.
    let names = [
        format!("{DOCUMENTS_DIR}/{stem}.{ext}"),
        format!("{DOCUMENTS_DIR}/{stem}-{}.{ext}", &actual[..12]),
    ];
    let mut written = false;
    let mut chosen = None;
    for name in names {
        let path = root.join(&name);
        if path.exists() {
            if files::sha256_file(&path)?.0 == actual {
                chosen = Some(name);
                break;
            }
            continue;
        }
        files::write_atomic(&path, &doc.content)?;
        written = true;
        chosen = Some(name);
        break;
    }
    let Some(file) = chosen else {
        // Both names hold other content: someone edited the backup folder.
        return Err(Error::Conflict("backup_document_name_taken"));
    };
    Ok((
        DocumentEntry {
            invoice_id: doc.invoice_id,
            number: doc.number.clone(),
            kind: doc.kind.clone(),
            file,
            sha256: actual,
        },
        written,
    ))
}

/// Snapshots in `root`, oldest first. Folders that do not look like
/// snapshots (including unfinished `.tmp-*` ones) are ignored.
pub fn list_snapshots(root: &Path) -> Result<Vec<SnapshotInfo>> {
    let dir = root.join(SNAPSHOTS_DIR);
    let entries = match std::fs::read_dir(&dir) {
        Ok(entries) => entries,
        Err(error) if error.kind() == io::ErrorKind::NotFound => return Ok(Vec::new()),
        Err(error) => return Err(error.into()),
    };
    let mut snapshots = Vec::new();
    for entry in entries {
        let entry = entry?;
        if !entry.file_type()?.is_dir() {
            continue;
        }
        let Some(name) = entry.file_name().to_str().map(str::to_owned) else {
            continue;
        };
        if let Some(created_at) = parse_snapshot_name(&name) {
            snapshots.push(SnapshotInfo {
                name,
                created_at,
                path: entry.path(),
            });
        }
    }
    snapshots.sort_by_key(|s| s.created_at);
    Ok(snapshots)
}

/// The newest snapshot in `root`.
pub fn latest_snapshot(root: &Path) -> Result<Option<SnapshotInfo>> {
    Ok(list_snapshots(root)?.pop())
}

/// Deletes snapshots that the retention rule does not keep. Only snapshot
/// folders are ever removed; `documents/` is left alone.
pub fn prune(
    root: &Path,
    keep_daily: u32,
    keep_monthly: u32,
    now: DateTime<Utc>,
) -> Result<PruneReport> {
    let snapshots = list_snapshots(root)?;
    let manifests: Vec<Option<Manifest>> = snapshots
        .iter()
        .map(|s| Manifest::read(&s.path).ok())
        .collect();
    let candidates: Vec<Candidate<'_>> = snapshots
        .iter()
        .zip(&manifests)
        .map(|(s, m)| Candidate {
            created_at: s.created_at,
            manifest: m.as_ref(),
        })
        .collect();
    let decisions = retention::plan(&candidates, keep_daily, keep_monthly, now.date_naive());

    let mut report = PruneReport::default();
    for (snapshot, decision) in snapshots.iter().zip(decisions) {
        match decision {
            Some(reason) => {
                report.kept += 1;
                if reason == KeepReason::IssuedInvoices {
                    report.protected.push(snapshot.name.clone());
                }
            }
            None => {
                std::fs::remove_dir_all(&snapshot.path)?;
                report.removed.push(snapshot.name.clone());
            }
        }
    }
    Ok(report)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn snapshot_names_round_trip() {
        let time = parse_snapshot_name("2026-11-02T215900Z").expect("parses");
        assert_eq!(snapshot_name(time), "2026-11-02T215900Z");
        assert!(parse_snapshot_name(".tmp-2026-11-02T215900Z").is_none());
        assert!(parse_snapshot_name("2026-11-02T21:59:00Z").is_none());
        assert!(parse_snapshot_name("notes").is_none());
    }

    #[test]
    fn unfinished_snapshots_are_known_by_name() {
        assert!(is_snapshot_tmp("2026-11-02T215900Z"));
        assert!(is_snapshot_tmp("2026-11-02T215900Z-0a1b"));
        assert!(!is_snapshot_tmp("2026-11-02T215900Zx"));
        assert!(!is_snapshot_tmp("splatno-export-2026-11-02T215900Z"));
        assert!(!is_snapshot_tmp("poznámky"));
    }
}
