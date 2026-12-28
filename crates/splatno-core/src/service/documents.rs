//! Invoice output (F8): the stored PDF, the editor preview, export to a file,
//! the ISDOC file and the e-mail text. Reading is open to every actor;
//! writing a file (`export_pdf`, `export_isdoc`) is not offered to the MCP
//! server.

use std::fs::{self, OpenOptions};
use std::io::{self, Write};
use std::path::{Path, PathBuf};

use chrono::NaiveDate;
use uuid::Uuid;

use crate::db::documents::{self, DocumentKind};
use crate::db::{self, Database};
use crate::domain::actor::Actor;
use crate::domain::language::Language;
use crate::domain::received::Billed;
use crate::error::{Error, Result};
use crate::output::email::{self, EmailText};
use crate::output::isdoc;
use crate::output::pdf::{self, RenderKind};
use crate::service::{issuing, require_not_mcp};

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
    let (invoice, design) = db.read(|tx| issuing::preview_in(tx, invoice_id, today))?;
    pdf::render(&invoice, &design, RenderKind::Preview)
}

/// [`render_preview`] as PNG images, one per page, for web views that cannot
/// show a PDF inline. `pixel_per_pt` 2.0 is about 144 dpi.
pub fn render_preview_png(
    db: &mut Database,
    invoice_id: Uuid,
    today: NaiveDate,
    pixel_per_pt: f64,
) -> Result<Vec<Vec<u8>>> {
    let (invoice, design) = db.read(|tx| issuing::preview_in(tx, invoice_id, today))?;
    pdf::render_png(&invoice, &design, RenderKind::Preview, pixel_per_pt)
}

/// Writes the stored PDF to `dest` (after the hash check). Not for the MCP
/// server: AI clients must not choose where files are written.
///
/// - `overwrite == false`: `dest` must not exist. It is created with
///   `create_new`, which fails on any existing file or symlink, so nothing
///   is ever replaced.
/// - `overwrite == true` (the GUI after the OS "replace?" dialog): writes
///   `dest.part` first and renames it over `dest`, so `dest` is never left
///   half-written. `rename` replaces a symlink itself, not its target, on
///   Unix and Windows (<https://doc.rust-lang.org/std/fs/fn.rename.html>).
///
/// New files are readable by the current user only on Unix (mode 0600).
pub fn export_pdf(
    db: &mut Database,
    actor: Actor,
    invoice_id: Uuid,
    dest: &Path,
    overwrite: bool,
) -> Result<()> {
    require_not_mcp(actor, "export_pdf")?;
    let bytes = issued_pdf(db, invoice_id)?;
    write_file(dest, &bytes, overwrite)
}

/// The invoice as ISDOC 6.0.2 XML ([`crate::output::isdoc`]), built from the
/// frozen invoice. Only for issued invoices.
pub fn isdoc(db: &mut Database, invoice_id: Uuid) -> Result<String> {
    let invoice = db.read(|tx| {
        db::invoices::get(tx, invoice_id)?.ok_or_else(|| Error::not_found("invoice", invoice_id))
    })?;
    if invoice.is_draft() {
        return Err(Error::Conflict("invoice_not_issued"));
    }
    isdoc::render(&invoice).ok_or(Error::Conflict("isdoc_not_supported"))
}

/// Writes the ISDOC file to `dest`, with the same rules as [`export_pdf`].
/// Not for the MCP server.
pub fn export_isdoc(
    db: &mut Database,
    actor: Actor,
    invoice_id: Uuid,
    dest: &Path,
    overwrite: bool,
) -> Result<()> {
    require_not_mcp(actor, "export_isdoc")?;
    let xml = isdoc(db, invoice_id)?;
    write_file(dest, xml.as_bytes(), overwrite)
}

/// Writes `bytes` to `dest` as described on [`export_pdf`].
fn write_file(dest: &Path, bytes: &[u8], overwrite: bool) -> Result<()> {
    if !overwrite {
        return match write_new(dest, bytes) {
            Err(err) if err.kind() == io::ErrorKind::AlreadyExists => {
                Err(Error::Conflict("file_exists"))
            }
            other => Ok(other?),
        };
    }

    let mut part = dest.as_os_str().to_owned();
    part.push(".part");
    let part = PathBuf::from(part);
    // A stale .part from a crashed export; ignore "not found".
    match fs::remove_file(&part) {
        Err(err) if err.kind() != io::ErrorKind::NotFound => return Err(err.into()),
        _ => {}
    }
    write_new(&part, bytes)?;
    if let Err(err) = fs::rename(&part, dest) {
        // Best effort; the rename error is what matters.
        let _ = fs::remove_file(&part);
        return Err(err.into());
    }
    Ok(())
}

/// Creates `path` (never replacing anything), writes `bytes` and syncs.
/// Removes the file again if writing fails.
fn write_new(path: &Path, bytes: &[u8]) -> io::Result<()> {
    let mut options = OpenOptions::new();
    options.write(true).create_new(true);
    #[cfg(unix)]
    {
        use std::os::unix::fs::OpenOptionsExt;
        options.mode(0o600);
    }
    let mut file = options.open(path)?;
    let written = file.write_all(bytes).and_then(|()| file.sync_all());
    if written.is_err() {
        drop(file);
        let _ = fs::remove_file(path);
    }
    written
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

/// Ready-to-copy payment reminder for an issued invoice that is still open
/// (issued or partially paid) and past its due date on `today`. It asks for
/// what is still owed.
pub fn reminder_text(db: &mut Database, invoice_id: Uuid, today: NaiveDate) -> Result<EmailText> {
    let (invoice, received) = db.read(|tx| {
        let invoice = db::invoices::get(tx, invoice_id)?
            .ok_or_else(|| Error::not_found("invoice", invoice_id))?;
        let payments = db::bank::linked_payments(tx)?;
        let received = payments.received(invoice_id, Billed::from(&invoice));
        Ok((invoice, received))
    })?;
    if !invoice.is_overdue(today) {
        return Err(Error::Conflict("invoice_not_overdue"));
    }
    email::reminder_for(&invoice, received.outstanding)
        .ok_or(Error::Conflict("invoice_not_overdue"))
}

/// Suggested file name for an exported ISDOC, e.g. `faktura-20260001.isdoc`.
pub fn isdoc_file_name(number: &str, language: Language) -> String {
    let pdf = pdf_file_name(number, language);
    format!("{}.isdoc", pdf.trim_end_matches(".pdf"))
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
