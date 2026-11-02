//! PDF preview and opening issued PDFs.
//!
//! Rendering (Typst, PDF/A, QR Platba) is built in a parallel branch as
//! `splatno_core::service::documents`. Until it lands, both commands answer
//! `pdf_not_available` and the window shows that instead of a preview.
//! Wiring it up means replacing the two `Err` lines below:
//!
//! - `render_preview`: `documents::render_preview(db, id, today())` returns
//!   the draft PDF (marked as preview, not stored).
//! - `open_invoice_pdf`: `documents::issued_pdf(db, id)` returns the stored
//!   PDF after re-checking its SHA-256; write it to the app cache folder and
//!   open it with the system viewer via `tauri_plugin_opener`.

use tauri::State;
use uuid::Uuid;

use crate::error::{CommandError, CommandResult};
use crate::state::AppState;

/// The draft as a PDF, for the editor's preview pane and the approval
/// screen. Returned as raw bytes (`ArrayBuffer` in the window).
#[tauri::command(async, rename_all = "snake_case")]
pub fn render_preview(state: State<'_, AppState>, id: Uuid) -> CommandResult<tauri::ipc::Response> {
    state.with_db(|_db| {
        let _ = id;
        Err(CommandError::code("pdf_not_available"))
    })
}

/// Opens an issued invoice's stored PDF in the system PDF viewer.
#[tauri::command(async, rename_all = "snake_case")]
pub fn open_invoice_pdf(state: State<'_, AppState>, id: Uuid) -> CommandResult<()> {
    state.with_db(|_db| {
        let _ = id;
        Err(CommandError::code("pdf_not_available"))
    })
}
