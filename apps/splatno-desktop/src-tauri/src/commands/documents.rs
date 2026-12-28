//! PDF preview, opening an issued PDF and the e-mail text.
//!
//! The preview is sent as PNG pages, not as a PDF: WebKitGTK (the Linux web
//! view) has no built-in PDF viewer, so a PDF in an iframe would stay blank
//! there. PNGs travel as `data:image/png;base64,…` URLs, which the CSP allows
//! for images only.

use std::fs::{self, OpenOptions};
use std::io::{self, Write};
use std::path::{Path, PathBuf};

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
    let path = write_copy(&dir, &file_name, &bytes).map_err(io_error)?;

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
/// same name is replaced, unless another program holds it (see [`write_copy`]).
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
    let pdf_path = write_copy(&dir, &pdf_name, &pdf).map_err(io_error)?;
    let isdoc_path = write_copy(&dir, &isdoc_name, isdoc.as_bytes()).map_err(io_error)?;

    if let Err(error) = app.opener().reveal_item_in_dir(&pdf_path) {
        // The files are saved; not being able to show them is not an error.
        eprintln!("splatno: cannot show {}: {error}", pdf_path.display());
    }
    Ok(SavedAttachments {
        folder: dir.to_string_lossy().into_owned(),
        files: [pdf_path, isdoc_path]
            .iter()
            .filter_map(|path| Some(path.file_name()?.to_string_lossy().into_owned()))
            .collect(),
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

/// How many names [`write_copy`] tries.
const MAX_COPIES: u32 = 20;

/// Writes `bytes` into `dir` under `name` and returns the path. On Windows a
/// PDF viewer can hold an open file so that it cannot be deleted. A copy with
/// the same bytes is therefore used as it is, and if an old one with other
/// bytes cannot be replaced, the new one becomes `name (2)`. A numbered name
/// may be the user's own file (a signed copy, a browser's duplicate), so
/// whatever has one is left alone and the next number is tried.
fn write_copy(dir: &Path, name: &str, bytes: &[u8]) -> io::Result<PathBuf> {
    let plain = Path::new(name);
    let stem = plain.file_stem().unwrap_or_default().to_string_lossy();
    let ext = plain.extension().unwrap_or_default().to_string_lossy();
    let mut result = Err(io::ErrorKind::AlreadyExists.into());
    for copy in 1..=MAX_COPIES {
        let path = match copy {
            1 => dir.join(name),
            _ => dir.join(format!("{stem} ({copy}).{ext}")),
        };
        // `symlink_metadata`, so that a planted link is replaced, not opened.
        let is_file = fs::symlink_metadata(&path).is_ok_and(|meta| meta.is_file());
        if is_file && fs::read(&path).is_ok_and(|old| old == bytes) && make_private(&path).is_ok() {
            return Ok(path);
        }
        let written = match copy {
            1 => write_private(&path, bytes),
            _ => create_private(&path, bytes),
        };
        result = written.map(|()| path.clone());
        // Another name helps only if something is in the way at this one.
        if result.is_ok() || fs::symlink_metadata(&path).is_err() {
            break;
        }
    }
    result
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
    create_private(path, bytes)
}

/// Takes the access of other users away from a copy that is used again, so
/// it is as private as a new one. The owner's own access stays as it is.
fn make_private(path: &Path) -> io::Result<()> {
    #[cfg(unix)]
    {
        use std::os::unix::fs::PermissionsExt;
        let mode = fs::metadata(path)?.permissions().mode();
        if mode & 0o077 != 0 {
            fs::set_permissions(path, fs::Permissions::from_mode(mode & 0o600))?;
        }
    }
    #[cfg(not(unix))]
    let _ = path;
    Ok(())
}

/// Writes a file that must not exist yet, readable by the current user only
/// on Unix.
fn create_private(path: &Path, bytes: &[u8]) -> io::Result<()> {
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
        // A full disk: half a PDF is of no use to anyone.
        drop(file);
        let _ = fs::remove_file(path);
    }
    written
}

fn io_error(error: io::Error) -> CommandError {
    eprintln!("splatno: {error}");
    CommandError::code("io_error")
}

#[cfg(test)]
mod tests {
    use super::*;

    /// A folder stands for a file that a Windows viewer holds: it is in the
    /// way and cannot be removed as a file, on every system.
    #[test]
    fn a_copy_that_cannot_be_replaced_gets_another_name() -> io::Result<()> {
        let dir = std::env::temp_dir().join(format!("splatno-test-{}", Uuid::new_v4()));
        let name = "faktura-20260001.pdf";
        fs::create_dir_all(dir.join(name))?;
        let second = dir.join("faktura-20260001 (2).pdf");
        assert_eq!(write_copy(&dir, name, b"new")?, second);
        assert_eq!(fs::read(&second)?, b"new");
        assert_eq!(write_copy(&dir, name, b"new")?, second, "not a third copy");
        fs::remove_dir_all(&dir)
    }

    /// The same bytes are not written again, so a viewer may hold the file.
    #[test]
    fn an_identical_copy_is_left_alone() -> io::Result<()> {
        let dir = std::env::temp_dir().join(format!("splatno-test-{}", Uuid::new_v4()));
        fs::create_dir_all(&dir)?;
        let path = write_copy(&dir, "faktura.pdf", b"same")?;
        let mut permissions = fs::metadata(&path)?.permissions();
        permissions.set_readonly(true);
        fs::set_permissions(&path, permissions.clone())?;
        assert_eq!(write_copy(&dir, "faktura.pdf", b"same")?, path);
        assert_eq!(fs::metadata(&path)?.permissions(), permissions);
        // Other bytes replace it; a missing folder is still an error.
        assert_eq!(write_copy(&dir, "x.pdf", b"old")?, dir.join("x.pdf"));
        assert_eq!(write_copy(&dir, "x.pdf", b"new")?, dir.join("x.pdf"));
        assert_eq!(fs::read(dir.join("x.pdf"))?, b"new");
        assert!(write_copy(&dir.join("missing"), "x.pdf", b"new").is_err());
        #[cfg(windows)]
        {
            let mut permissions = fs::metadata(&path)?.permissions();
            #[expect(clippy::permissions_set_readonly_false, reason = "Windows only")]
            permissions.set_readonly(false);
            fs::set_permissions(&path, permissions)?;
        }
        fs::remove_dir_all(&dir)
    }

    /// "name (2)" may be a copy the customer signed or the browser's duplicate.
    #[test]
    fn a_numbered_file_with_other_content_is_never_touched() -> io::Result<()> {
        let dir = std::env::temp_dir().join(format!("splatno-test-{}", Uuid::new_v4()));
        let name = "faktura-20260001.pdf";
        fs::create_dir_all(dir.join(name))?;
        let signed = dir.join("faktura-20260001 (2).pdf");
        fs::write(&signed, b"signed by the customer")?;
        let third = dir.join("faktura-20260001 (3).pdf");
        assert_eq!(write_copy(&dir, name, b"new")?, third);
        assert_eq!(write_copy(&dir, name, b"new")?, third, "not a fourth copy");
        // Also when every name is taken.
        for copy in 4..=MAX_COPIES {
            fs::write(dir.join(format!("faktura-20260001 ({copy}).pdf")), b"x")?;
        }
        assert!(write_copy(&dir, name, b"newer").is_err());
        assert_eq!(fs::read(&signed)?, b"signed by the customer");
        assert_eq!(fs::read(&third)?, b"new");
        fs::remove_dir_all(&dir)
    }

    #[cfg(unix)]
    #[test]
    fn a_copy_used_again_becomes_private() -> io::Result<()> {
        use std::os::unix::fs::PermissionsExt;
        let dir = std::env::temp_dir().join(format!("splatno-test-{}", Uuid::new_v4()));
        fs::create_dir_all(&dir)?;
        let path = dir.join("faktura.pdf");
        fs::write(&path, b"same")?;
        fs::set_permissions(&path, fs::Permissions::from_mode(0o644))?;
        assert_eq!(write_copy(&dir, "faktura.pdf", b"same")?, path);
        assert_eq!(fs::metadata(&path)?.permissions().mode() & 0o777, 0o600);
        fs::remove_dir_all(&dir)
    }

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
