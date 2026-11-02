//! Invoice output (F8): the stored PDF, the editor preview, export to a file
//! and the e-mail text. All read-only, so every actor may use them.

use std::fs::{self, File};
use std::io::Write;
use std::path::{Path, PathBuf};

use chrono::NaiveDate;
use uuid::Uuid;

use crate::db::documents::{self, DocumentKind};
use crate::db::{self, Database};
use crate::domain::language::Language;
use crate::error::{Error, Result};
use crate::output::email::{self, EmailText};
use crate::output::pdf::{self, RenderKind};
use crate::service::issuing;

/// The PDF stored when the invoice was issued, after re-checking its SHA-256.
pub fn issued_pdf(db: &mut Database, invoice_id: Uuid) -> Result<Vec<u8>> {
    db.read(|tx| {
        documents::get_verified(tx, invoice_id, DocumentKind::Pdf)?
            .ok_or_else(|| Error::not_found("invoice pdf", invoice_id))
    })
}

/// Renders a draft as it would look if issued `today`, marked as a preview
/// and without a number. Nothing is stored.
pub fn render_preview(db: &mut Database, invoice_id: Uuid, today: NaiveDate) -> Result<Vec<u8>> {
    let invoice = db.read(|tx| issuing::preview_in(tx, invoice_id, today))?;
    pdf::render(&invoice, RenderKind::Preview)
}

/// Writes the stored PDF to `dest` (after the hash check). Writes
/// `dest.part` first and renames it, so `dest` is never left half-written.
/// `std::fs::rename` replaces an existing file on Unix and Windows
/// (<https://doc.rust-lang.org/std/fs/fn.rename.html>).
pub fn export_pdf(db: &mut Database, invoice_id: Uuid, dest: &Path) -> Result<()> {
    let bytes = issued_pdf(db, invoice_id)?;
    let mut part = dest.as_os_str().to_owned();
    part.push(".part");
    let part = PathBuf::from(part);
    let written = (|| {
        let mut file = File::create(&part)?;
        file.write_all(&bytes)?;
        file.sync_all()?;
        fs::rename(&part, dest)
    })();
    if written.is_err() {
        // Best effort; the original error is what matters.
        let _ = fs::remove_file(&part);
    }
    Ok(written?)
}

/// Ready-to-copy e-mail subject and body for an issued invoice.
pub fn email_text(db: &mut Database, invoice_id: Uuid) -> Result<EmailText> {
    let invoice = db.read(|tx| {
        db::invoices::get(tx, invoice_id)?.ok_or_else(|| Error::not_found("invoice", invoice_id))
    })?;
    if invoice.is_draft() {
        return Err(Error::Conflict("invoice_not_issued"));
    }
    email::email_text(&invoice).ok_or(Error::Conflict("invoice_not_issued"))
}

/// Suggested file name for an exported PDF, e.g. `faktura-20260001.pdf`.
/// Only ASCII letters, digits and `-` survive, so it is safe on every OS.
pub fn pdf_file_name(number: &str, language: Language) -> String {
    let stem = match language {
        Language::Czech => "faktura",
        Language::English => "invoice",
    };
    let safe: String = number
        .chars()
        .map(|c| if c.is_ascii_alphanumeric() { c } else { '-' })
        .collect();
    format!("{stem}-{safe}.pdf")
}
