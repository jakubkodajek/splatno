//! Generated documents (issued PDF/A, ISDOC) stored in `invoice_documents`.
//!
//! The rows are write-once (see the triggers in `0001_initial.sql`); this
//! module only reads them. Contents are loaded one row at a time through
//! [`for_each`] so a large archive is never held in memory at once.

use rusqlite::{Connection, Row};
use uuid::Uuid;

use super::sql;
use crate::error::Result;

/// One stored document with its bytes.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Document {
    pub invoice_id: Uuid,
    /// Number of the invoice the document belongs to (always set: documents
    /// exist only for issued invoices).
    pub number: String,
    /// `pdf` or `isdoc`.
    pub kind: String,
    pub content: Vec<u8>,
    /// SHA-256 recorded when the document was stored, lowercase hex.
    pub sha256: String,
}

impl Document {
    /// File extension for this kind of document.
    pub fn extension(&self) -> &'static str {
        match self.kind.as_str() {
            "isdoc" => "isdoc",
            _ => "pdf",
        }
    }
}

/// Calls `f` for every document, ordered by invoice number and kind.
pub fn for_each(conn: &Connection, mut f: impl FnMut(Document) -> Result<()>) -> Result<()> {
    let mut stmt = conn.prepare(
        "SELECT d.invoice_id, i.number, d.kind, d.content, d.sha256
         FROM invoice_documents d JOIN invoices i ON i.id = d.invoice_id
         ORDER BY i.number, d.kind",
    )?;
    let mut rows = stmt.query([])?;
    while let Some(row) = rows.next()? {
        f(from_row(row)?)?;
    }
    Ok(())
}

fn from_row(row: &Row<'_>) -> rusqlite::Result<Document> {
    Ok(Document {
        invoice_id: sql::uuid(row, "invoice_id")?,
        number: row.get("number")?,
        kind: row.get("kind")?,
        content: row.get("content")?,
        sha256: row.get("sha256")?,
    })
}
