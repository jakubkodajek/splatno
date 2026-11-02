use splatno_core::service::overview::{self, Dashboard};
use tauri::State;

use crate::error::CommandResult;
use crate::state::AppState;

#[tauri::command(async, rename_all = "snake_case")]
pub fn get_dashboard(state: State<'_, AppState>) -> CommandResult<Dashboard> {
    state.with_db(|db| Ok(overview::dashboard(db, super::today())?))
}
