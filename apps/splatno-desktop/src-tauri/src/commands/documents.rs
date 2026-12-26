//! PDF preview, opening an issued PDF and the e-mail text.
//!
//! The preview is sent as PNG pages, not as a PDF: WebKitGTK (the Linux web
//! view) has no built-in PDF viewer, so a PDF in an iframe would stay blank
//! there. PNGs travel as `data:image/png;base64,…` URLs, which the CSP allows
//! for images only.

use std::fs::{self, OpenOptions};
use std::io::{self, Write};
use std::path::Path;

use base64::Engine;
use base64::engine::general_purpose::STANDARD as BASE64;
use splatno_core::output::email::EmailText;
use splatno_core::service::{documents, queries};
use tauri::{AppHandle, Manager, State};
use tauri_plugin_opener::OpenerExt;
use uuid::Uuid;

use crate::error::{CommandError, CommandResult};
use crate::state::AppState;

/// About 144 dpi: sharp on a high-density screen, a few hundred kB a page.
const PREVIEW_PIXEL_PER_PT: f64 = 2.0;
/// Folder under the app cache dir for PDFs opened in the system viewer.
const OPEN_DIR: &str = "opened-pdfs";

/// The draft as it would look if issued today, one `data:` URL per page.
#[tauri::command(async, rename_all = "snake_case")]
pub fn render_preview(state: State<'_, AppState>, id: Uuid) -> CommandResult<Vec<String>> {
    let pages = state.with_db(|db| {
        Ok(documents::render_preview_png(
            db,
            id,
            super::today(),
            PREVIEW_PIXEL_PER_PT,
        )?)
    })?;
    Ok(pages
        .iter()
        .map(|png| format!("data:image/png;base64,{}", BASE64.encode(png)))
        .collect())
}

/// Opens an issued invoice's stored PDF (hash re-checked by core) in the
/// system PDF viewer. The file is written to the app's own cache folder
/// under a name derived from the invoice number; no path comes from the
/// window.
#[tauri::command(async, rename_all = "snake_case")]
pub fn open_invoice_pdf(app: AppHandle, state: State<'_, AppState>, id: Uuid) -> CommandResult<()> {
    let (bytes, file_name) = state.with_db(|db| {
        let detail = queries::invoice_detail(db, id, super::today())?;
        let number = detail
            .invoice
            .number
            .ok_or_else(|| CommandError::code("invoice_not_issued"))?;
        let name = documents::pdf_file_name(&number, detail.invoice.language);
        Ok((documents::issued_pdf(db, id)?, name))
    })?;

    let dir = app
        .path()
        .app_cache_dir()
        .map_err(|_| CommandError::code("no_data_dir"))?
        .join(OPEN_DIR);
    fs::create_dir_all(&dir).map_err(io_error)?;
    let path = dir.join(file_name);
    write_private(&path, &bytes).map_err(io_error)?;

    app.opener()
        .open_path(path.to_string_lossy(), None::<&str>)
        .map_err(|error| {
            eprintln!("splatno: cannot open {}: {error}", path.display());
            CommandError::code("open_failed")
        })
}

/// Where [`save_attachments`] wrote the files.
#[derive(Debug, serde::Serialize)]
pub struct SavedAttachments {
    pub folder: String,
    pub files: Vec<String>,
}

/// Saves the issued invoice's PDF and its ISDOC file into the user's
/// Downloads folder (the app cache folder if there is none) and shows them
/// in the file manager, ready to attach to the e-mail. The names come from
/// the invoice number; no path comes from the window. An older copy with the
/// same name is replaced.
#[tauri::command(async, rename_all = "snake_case")]
pub fn save_attachments(
    app: AppHandle,
    state: State<'_, AppState>,
    id: Uuid,
) -> CommandResult<SavedAttachments> {
    let (pdf, isdoc, number, language) = state.with_db(|db| {
        let detail = queries::invoice_detail(db, id, super::today())?;
        let number = detail
            .invoice
            .number
            .ok_or_else(|| CommandError::code("invoice_not_issued"))?;
        Ok((
            documents::issued_pdf(db, id)?,
            documents::isdoc(db, id)?,
            number,
            detail.invoice.language,
        ))
    })?;

    let dir = match app.path().download_dir() {
        Ok(dir) if dir.is_dir() => dir,
        _ => app
            .path()
            .app_cache_dir()
            .map_err(|_| CommandError::code("no_data_dir"))?
            .join(OPEN_DIR),
    };
    fs::create_dir_all(&dir).map_err(io_error)?;
    let pdf_name = documents::pdf_file_name(&number, language);
    let isdoc_name = documents::isdoc_file_name(&number, language);
    let pdf_path = dir.join(&pdf_name);
    write_private(&pdf_path, &pdf).map_err(io_error)?;
    write_private(&dir.join(&isdoc_name), isdoc.as_bytes()).map_err(io_error)?;

    if let Err(error) = app.opener().reveal_item_in_dir(&pdf_path) {
        // The files are saved; not being able to show them is not an error.
        eprintln!("splatno: cannot show {}: {error}", pdf_path.display());
    }
    Ok(SavedAttachments {
        folder: dir.to_string_lossy().into_owned(),
        files: vec![pdf_name, isdoc_name],
    })
}

/// Subject and body of the e-mail for an issued invoice, for copying.
#[tauri::command(async, rename_all = "snake_case")]
pub fn email_text(state: State<'_, AppState>, id: Uuid) -> CommandResult<EmailText> {
    state.with_db(|db| Ok(documents::email_text(db, id)?))
}

/// Payment reminder text for an overdue invoice.
#[tauri::command(async, rename_all = "snake_case")]
pub fn reminder_text(state: State<'_, AppState>, id: Uuid) -> CommandResult<EmailText> {
    state.with_db(|db| Ok(documents::reminder_text(db, id, super::today())?))
}

/// Replaces `path` with `bytes`, readable by the current user only on Unix.
/// An earlier copy (or anything else at that name, including a symlink) is
/// removed first, and the new file is created with `create_new`, so the
/// write never follows a link planted in the cache folder.
fn write_private(path: &Path, bytes: &[u8]) -> io::Result<()> {
    match fs::remove_file(path) {
        Err(error) if error.kind() != io::ErrorKind::NotFound => return Err(error),
        _ => {}
    }
    let mut options = OpenOptions::new();
    options.write(true).create_new(true);
    #[cfg(unix)]
    {
        use std::os::unix::fs::OpenOptionsExt;
        options.mode(0o600);
    }
    let mut file = options.open(path)?;
    file.write_all(bytes)?;
    file.sync_all()
}

fn io_error(error: io::Error) -> CommandError {
    eprintln!("splatno: {error}");
    CommandError::code("io_error")
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn write_private_replaces_an_old_copy() -> io::Result<()> {
        let dir = std::env::temp_dir().join(format!("splatno-test-{}", Uuid::new_v4()));
        fs::create_dir_all(&dir)?;
        let path = dir.join("faktura-20260001.pdf");
        write_private(&path, b"old")?;
        write_private(&path, b"new")?;
        assert_eq!(fs::read(&path)?, b"new");
        #[cfg(unix)]
        {
            use std::os::unix::fs::PermissionsExt;
            assert_eq!(fs::metadata(&path)?.permissions().mode() & 0o777, 0o600);
        }
        fs::remove_dir_all(&dir)
    }
}
