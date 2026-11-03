//! Stored invoice documents (the issued PDF; ISDOC in v1).
//!
//! Rows are write-once: triggers refuse UPDATE and DELETE, and refuse INSERT
//! while the invoice is still a draft. The SHA-256 is computed here, from the
//! exact bytes stored, and checked again on every read. Backups and exports
//! read every row through [`for_each`], one at a time, so a large archive is
//! never held in memory at once.

use rusqlite::{Connection, OptionalExtension, Row, params};
use sha2::{Digest, Sha256};
use uuid::Uuid;

use super::sql;
use crate::error::{Error, Result};

text_enum! {
    /// Document type; matches the `kind` CHECK in the schema.
    pub enum DocumentKind {
        Pdf => "pdf",
        Isdoc => "isdoc",
    }
}

/// Stores a document and returns its SHA-256 (lower-case hex).
pub fn insert(
    conn: &Connection,
    invoice_id: Uuid,
    kind: DocumentKind,
    content: &[u8],
) -> Result<String> {
    let hash = sha256_hex(content);
    conn.execute(
        "INSERT INTO invoice_documents (invoice_id, kind, content, sha256, created_at)
         VALUES (?1, ?2, ?3, ?4, ?5)",
        params![
            invoice_id.to_string(),
            kind.as_str(),
            content,
            hash,
            sql::now()
        ],
    )?;
    Ok(hash)
}

/// Loads a document and verifies its hash. `Ok(None)` if there is none;
/// [`Error::DocumentCorrupted`] if the bytes no longer match.
pub fn get_verified(
    conn: &Connection,
    invoice_id: Uuid,
    kind: DocumentKind,
) -> Result<Option<Vec<u8>>> {
    let row: Option<(Vec<u8>, String)> = conn
        .query_row(
            "SELECT content, sha256 FROM invoice_documents WHERE invoice_id = ?1 AND kind = ?2",
            params![invoice_id.to_string(), kind.as_str()],
            |row| Ok((row.get("content")?, row.get("sha256")?)),
        )
        .optional()?;
    match row {
        None => Ok(None),
        Some((content, stored)) if sha256_hex(&content) == stored => Ok(Some(content)),
        Some(_) => Err(Error::DocumentCorrupted {
            invoice_id: invoice_id.to_string(),
            kind: kind.as_str(),
        }),
    }
}

/// SHA-256 as 64 lower-case hex characters.
pub fn sha256_hex(bytes: &[u8]) -> String {
    Sha256::digest(bytes)
        .iter()
        .map(|b| format!("{b:02x}"))
        .collect()
}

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

#[cfg(test)]
mod tests {
    #[test]
    fn sha256_of_abc() {
        // FIPS 180-2, appendix B.1.
        assert_eq!(
            super::sha256_hex(b"abc"),
            "ba7816bf8f01cfea414140de5dae2223b00361a396177a9cb410ff61f20015ad"
        );
    }
}
