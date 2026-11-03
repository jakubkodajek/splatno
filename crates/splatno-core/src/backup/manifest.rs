//! `manifest.json`: what a snapshot contains and the hashes to check it by.
//!
//! Example:
//!
//! ```json
//! {
//!   "format": 1,
//!   "created_at": "2026-11-02T21:59:00Z",
//!   "splatno_version": "0.1.0",
//!   "schema_version": 2,
//!   "database": { "file": "splatno.db", "sha256": "…", "bytes": 69632 },
//!   "issued_invoices": [
//!     { "id": "…", "number": "20260001", "issue_date": "2026-11-02" }
//!   ],
//!   "documents": [
//!     { "invoice_id": "…", "number": "20260001", "kind": "pdf",
//!       "file": "documents/20260001.pdf", "sha256": "…" }
//!   ]
//! }
//! ```
//!
//! `database.file` is relative to the snapshot folder; `documents[].file` is
//! relative to the backup folder, because documents are shared by all
//! snapshots.

use std::path::Path;

use chrono::{DateTime, NaiveDate, Utc};
use serde::{Deserialize, Serialize};
use uuid::Uuid;

use super::files;
use crate::error::Result;

/// File name of the manifest inside a snapshot folder.
pub const MANIFEST_FILE: &str = "manifest.json";
/// Manifest layout version this build writes and reads.
pub const FORMAT_VERSION: u32 = 1;

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct Manifest {
    pub format: u32,
    pub created_at: DateTime<Utc>,
    pub splatno_version: String,
    /// `PRAGMA user_version` of the snapshot database.
    pub schema_version: i64,
    pub database: FileEntry,
    pub issued_invoices: Vec<IssuedInvoice>,
    pub documents: Vec<DocumentEntry>,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct FileEntry {
    pub file: String,
    pub sha256: String,
    pub bytes: u64,
}

/// An invoice that is past draft in this snapshot. Retention uses this list
/// to make sure no issued invoice disappears from the backups.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct IssuedInvoice {
    pub id: Uuid,
    pub number: String,
    pub issue_date: NaiveDate,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct DocumentEntry {
    pub invoice_id: Uuid,
    pub number: String,
    pub kind: String,
    pub file: String,
    pub sha256: String,
}

impl Manifest {
    pub fn read(snapshot_dir: &Path) -> Result<Manifest> {
        let bytes = std::fs::read(snapshot_dir.join(MANIFEST_FILE))?;
        Ok(serde_json::from_slice(&bytes)?)
    }

    pub fn write(&self, snapshot_dir: &Path) -> Result<()> {
        let mut json = serde_json::to_vec_pretty(self)?;
        json.push(b'\n');
        files::write_atomic(&snapshot_dir.join(MANIFEST_FILE), &json)?;
        Ok(())
    }
}
