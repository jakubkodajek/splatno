use serde::Serialize;
use tauri::State;

use crate::state::AppState;

#[derive(Debug, Serialize)]
pub struct AppInfo {
    pub version: &'static str,
    pub db_path: Option<String>,
    /// Why the database could not be opened (`wal_unavailable`,
    /// `schema_too_new`, ...), or `None` when it is open.
    pub db_error: Option<String>,
    pub today: chrono::NaiveDate,
}

#[tauri::command(async, rename_all = "snake_case")]
pub fn app_info(state: State<'_, AppState>) -> AppInfo {
    AppInfo {
        version: env!("CARGO_PKG_VERSION"),
        db_path: state.db_path.as_ref().map(|p| p.display().to_string()),
        db_error: state.open_error(),
        today: super::today(),
    }
}
