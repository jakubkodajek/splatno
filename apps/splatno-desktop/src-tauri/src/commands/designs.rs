//! Invoice designs: import, list, preview, delete, and the design a contact
//! uses. The window reads a chosen file itself (an `<input type="file">`)
//! and sends its text, so no path ever comes from the window.

use base64::Engine;
use base64::engine::general_purpose::STANDARD as BASE64;
use splatno_core::domain::actor::Actor;
use splatno_core::domain::design::DesignSummary;
use splatno_core::domain::language::Language;
use splatno_core::service::designs::{self, Imported};
use tauri::State;

use crate::error::CommandResult;
use crate::state::AppState;

/// Small enough for a thumbnail, sharp enough to read when enlarged.
const PREVIEW_PIXEL_PER_PT: f64 = 1.5;

#[tauri::command(async, rename_all = "snake_case")]
pub fn list_designs(state: State<'_, AppState>) -> CommandResult<Vec<DesignSummary>> {
    state.with_db(|db| Ok(designs::list_designs(db)?))
}

/// Imports a design file's contents. Core checks size, fields and contrast.
#[tauri::command(async, rename_all = "snake_case")]
pub fn import_design(state: State<'_, AppState>, content: String) -> CommandResult<Imported> {
    state.with_db(|db| Ok(designs::import_design(db, Actor::Gui, content.as_bytes())?))
}

#[tauri::command(async, rename_all = "snake_case")]
pub fn delete_design(state: State<'_, AppState>, id: i64) -> CommandResult<()> {
    state.with_db(|db| Ok(designs::delete_design(db, Actor::Gui, id)?))
}

/// The design file of a design (`None` = built-in look), for copying.
#[tauri::command(async, rename_all = "snake_case")]
pub fn design_file(state: State<'_, AppState>, id: Option<i64>) -> CommandResult<String> {
    state.with_db(|db| Ok(designs::design_file(db, id)?))
}

#[tauri::command(async, rename_all = "snake_case")]
pub fn set_contact_design(
    state: State<'_, AppState>,
    contact_id: i64,
    design_id: Option<i64>,
) -> CommandResult<()> {
    state.with_db(|db| {
        Ok(designs::set_contact_design(
            db,
            Actor::Gui,
            contact_id,
            design_id,
        )?)
    })
}

/// A sample invoice in the design, one `data:` URL per page.
#[tauri::command(async, rename_all = "snake_case")]
pub fn preview_design(
    state: State<'_, AppState>,
    id: Option<i64>,
    language: Language,
) -> CommandResult<Vec<String>> {
    let pages = state.with_db(|db| {
        Ok(designs::preview_design_png(
            db,
            id,
            language,
            PREVIEW_PIXEL_PER_PT,
        )?)
    })?;
    Ok(pages
        .iter()
        .map(|png| format!("data:image/png;base64,{}", BASE64.encode(png)))
        .collect())
}
