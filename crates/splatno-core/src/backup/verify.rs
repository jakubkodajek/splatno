//! Checking that a snapshot is complete and unchanged, and that the
//! documents in the live database still match their hashes
//! (`splatno backup --verify`, spec: Integrity).

use std::collections::{BTreeSet, HashMap};
use std::path::Path;

use rusqlite::{Connection, ErrorCode, OpenFlags};
use serde::Serialize;

use super::manifest::{FORMAT_VERSION, Manifest};
use super::{BackupProblem, SNAPSHOTS_DIR, files};
use crate::db::migrations::{self, LATEST_VERSION};
use crate::db::{self, Database};
use crate::error::{Error, Result};

/// Result of verifying one snapshot.
#[derive(Debug, Clone, Serialize)]
pub struct VerifyReport {
    pub snapshot: String,
    pub issued_invoices: usize,
    pub documents_checked: usize,
    /// Problems that make the snapshot unusable for a restore.
    pub database_problems: Vec<BackupProblem>,
    /// Problems with the copies in `documents/` only. The database still
    /// holds the documents, so a restore is still possible.
    pub file_problems: Vec<BackupProblem>,
}

impl VerifyReport {
    pub fn is_ok(&self) -> bool {
        self.database_problems.is_empty() && self.file_problems.is_empty()
    }

    pub fn can_restore(&self) -> bool {
        self.database_problems.is_empty()
    }
}

/// Verifies a snapshot folder (`<backup folder>/snapshots/<name>`):
///
/// 1. the manifest is readable and of a known format;
/// 2. the database file has the size and SHA-256 from the manifest;
/// 3. SQLite's `integrity_check` passes and the schema version matches;
/// 4. the issued invoices in the database are exactly those in the manifest;
/// 5. every stored document matches its recorded hash and the manifest;
/// 6. every document file in `documents/` exists and has that hash.
///
/// Only I/O errors reading the folder itself are returned as `Err`; every
/// finding is a problem in the report.
pub fn verify_snapshot(snapshot_dir: &Path) -> Result<VerifyReport> {
    let name = snapshot_dir
        .file_name()
        .map(|n| n.to_string_lossy().into_owned())
        .unwrap_or_default();
    let mut report = VerifyReport {
        snapshot: name.clone(),
        issued_invoices: 0,
        documents_checked: 0,
        database_problems: Vec::new(),
        file_problems: Vec::new(),
    };

    let manifest = match Manifest::read(snapshot_dir) {
        Ok(manifest) => manifest,
        Err(error) => {
            report
                .database_problems
                .push(BackupProblem::new("manifest_unreadable", error.to_string()));
            return Ok(report);
        }
    };
    if manifest.format != FORMAT_VERSION {
        report.database_problems.push(BackupProblem::new(
            "manifest_format_unsupported",
            manifest.format.to_string(),
        ));
        return Ok(report);
    }
    report.issued_invoices = manifest.issued_invoices.len();

    check_database(snapshot_dir, &manifest, &mut report.database_problems)?;

    // Documents are shared by all snapshots, two levels up.
    match snapshot_dir.parent().and_then(Path::parent) {
        Some(root)
            if snapshot_dir.parent().and_then(Path::file_name) == Some(SNAPSHOTS_DIR.as_ref()) =>
        {
            for entry in &manifest.documents {
                report.documents_checked += 1;
                if let Some(problem) = check_document_file(root, &entry.file, &entry.sha256)? {
                    report.file_problems.push(problem);
                }
            }
        }
        _ => report.file_problems.push(BackupProblem::new(
            "documents_folder_unknown",
            snapshot_dir.display().to_string(),
        )),
    }
    Ok(report)
}

/// Steps 2–5 of [`verify_snapshot`].
fn check_database(
    snapshot_dir: &Path,
    manifest: &Manifest,
    problems: &mut Vec<BackupProblem>,
) -> Result<()> {
    let file = Path::new(&manifest.database.file);
    if !files::is_safe_relative(file) {
        problems.push(BackupProblem::new("unsafe_path", &manifest.database.file));
        return Ok(());
    }
    check_database_file(&snapshot_dir.join(file), manifest, problems)
}

/// Checks one database file against `manifest`: hash and size, then
/// [`check_database_contents`]. Restore runs this on its private copy of
/// the snapshot, so the file cannot change between the check and the copy.
pub(crate) fn check_database_file(
    path: &Path,
    manifest: &Manifest,
    problems: &mut Vec<BackupProblem>,
) -> Result<()> {
    let (sha256, bytes) = match files::sha256_file(path) {
        Ok(hash) => hash,
        Err(error) => {
            problems.push(BackupProblem::new("database_missing", error.to_string()));
            return Ok(());
        }
    };
    if sha256 != manifest.database.sha256 || bytes != manifest.database.bytes {
        problems.push(BackupProblem::new(
            "database_hash_mismatch",
            &manifest.database.file,
        ));
        // Keep going: the remaining checks tell how bad it is.
    }
    if manifest.schema_version > LATEST_VERSION {
        problems.push(BackupProblem::new(
            "schema_too_new",
            manifest.schema_version.to_string(),
        ));
        return Ok(());
    }

    // SQL errors here mean a damaged file; report them instead of failing.
    if let Err(error) = check_database_contents(path, manifest, problems) {
        problems.push(BackupProblem::new("database_unreadable", error.to_string()));
    }
    Ok(())
}

fn check_database_contents(
    path: &Path,
    manifest: &Manifest,
    problems: &mut Vec<BackupProblem>,
) -> Result<()> {
    let conn = Connection::open_with_flags(path, OpenFlags::SQLITE_OPEN_READ_ONLY)?;
    db::harden(&conn)?;
    let integrity: String = conn.query_row("PRAGMA integrity_check", [], |row| row.get(0))?;
    if integrity != "ok" {
        problems.push(BackupProblem::new("database_corrupt", integrity));
        return Ok(());
    }
    let version: i64 = conn.pragma_query_value(None, "user_version", |row| row.get(0))?;
    if version != manifest.schema_version {
        problems.push(BackupProblem::new(
            "schema_version_mismatch",
            version.to_string(),
        ));
    }
    // The manifest hash only shows the file is not damaged: whoever can
    // write the folder can also rewrite the manifest. So the schema itself
    // must be exactly what this build creates for that version; a dropped
    // integrity trigger or an added one would otherwise be restored as is.
    if version > LATEST_VERSION {
        problems.push(BackupProblem::new("schema_too_new", version.to_string()));
        return Ok(());
    }
    let actual = migrations::schema_of(&conn)?;
    let expected = migrations::expected_schema(version)?;
    if actual != expected {
        let differing = actual
            .iter()
            .filter(|o| !expected.contains(o))
            .chain(expected.iter().filter(|o| !actual.contains(o)))
            .map(|(kind, name, _, _)| format!("{kind} {name}"))
            .collect::<BTreeSet<_>>();
        problems.push(BackupProblem::new(
            "schema_mismatch",
            differing.into_iter().collect::<Vec<_>>().join(", "),
        ));
        return Ok(());
    }

    let in_db: BTreeSet<_> = db::invoices::issued_keys(&conn)?
        .into_iter()
        .map(|(id, _, _)| id)
        .collect();
    let in_manifest: BTreeSet<_> = manifest.issued_invoices.iter().map(|i| i.id).collect();
    for id in in_manifest.symmetric_difference(&in_db) {
        problems.push(BackupProblem::new(
            "issued_invoices_mismatch",
            id.to_string(),
        ));
    }

    let mut expected: HashMap<(uuid::Uuid, String), &str> = manifest
        .documents
        .iter()
        .map(|d| ((d.invoice_id, d.kind.clone()), d.sha256.as_str()))
        .collect();
    db::documents::for_each(&conn, |doc| {
        let actual = files::sha256_hex(&doc.content);
        let subject = format!("{} ({})", doc.number, doc.kind);
        if actual != doc.sha256 {
            problems.push(BackupProblem::new(
                "document_hash_mismatch",
                subject.clone(),
            ));
        }
        match expected.remove(&(doc.invoice_id, doc.kind.clone())) {
            Some(listed) if listed == actual => {}
            _ => problems.push(BackupProblem::new("manifest_document_mismatch", subject)),
        }
        Ok(())
    })?;
    for (invoice_id, kind) in expected.keys() {
        problems.push(BackupProblem::new(
            "manifest_document_mismatch",
            format!("{invoice_id} ({kind})"),
        ));
    }
    Ok(())
}

/// Step 6: one document copy in `documents/`.
fn check_document_file(root: &Path, file: &str, sha256: &str) -> Result<Option<BackupProblem>> {
    let relative = Path::new(file);
    if !files::is_safe_relative(relative) {
        return Ok(Some(BackupProblem::new("unsafe_path", file)));
    }
    match files::sha256_file(&root.join(relative)) {
        Ok((actual, _)) if actual == sha256 => Ok(None),
        Ok(_) => Ok(Some(BackupProblem::new(
            "document_file_hash_mismatch",
            file,
        ))),
        Err(error) if error.kind() == std::io::ErrorKind::NotFound => {
            Ok(Some(BackupProblem::new("document_file_missing", file)))
        }
        Err(error) => Err(error.into()),
    }
}

/// Checks the live database: SQLite's `integrity_check` and the hash of
/// every stored document. Damage that stops the reading is a problem in the
/// list too; `Err` is left for what says nothing about the data, such as a
/// locked file.
pub fn verify_database(db: &Database) -> Result<Vec<BackupProblem>> {
    let mut problems = Vec::new();
    match check_live(db, &mut problems) {
        Err(error) if !problems.is_empty() || is_damage(&error) => {
            problems.push(BackupProblem::new("database_unreadable", error.to_string()));
        }
        other => other?,
    }
    Ok(problems)
}

/// Whether reading failed because of what is in the file: SQLite says so, or
/// a value is not of the type its column holds.
fn is_damage(error: &Error) -> bool {
    match error {
        Error::Database(error) => matches!(
            error.sqlite_error_code(),
            None | Some(ErrorCode::DatabaseCorrupt | ErrorCode::NotADatabase)
        ),
        _ => false,
    }
}

fn check_live(db: &Database, problems: &mut Vec<BackupProblem>) -> Result<()> {
    let integrity: String = db
        .conn()
        .query_row("PRAGMA integrity_check", [], |row| row.get(0))?;
    if integrity != "ok" {
        problems.push(BackupProblem::new("database_corrupt", integrity));
    }
    db::documents::for_each(db.conn(), |doc| {
        if files::sha256_hex(&doc.content) != doc.sha256 {
            problems.push(BackupProblem::new(
                "document_hash_mismatch",
                format!("{} ({})", doc.number, doc.kind),
            ));
        }
        Ok(())
    })
}
