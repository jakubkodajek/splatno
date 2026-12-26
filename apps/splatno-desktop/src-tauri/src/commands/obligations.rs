//! The watchdog screen (Hlídač): estimated tax and insurance for a year and
//! the upcoming deadlines. Read-only; the figures come from core.

use chrono::Datelike;
use splatno_core::domain::obligations::deadlines::Deadline;
use splatno_core::service::obligations::{self, ObligationsReport};
use tauri::State;

use crate::error::CommandResult;
use crate::state::AppState;

/// The report for `year`, or for the current year when `year` is `None`
/// (the screen does not know "today" before its first call).
#[tauri::command(async, rename_all = "snake_case")]
pub fn obligations(
    state: State<'_, AppState>,
    year: Option<i32>,
) -> CommandResult<ObligationsReport> {
    let today = super::today();
    let year = year.unwrap_or_else(|| today.year());
    state.with_db(|db| Ok(obligations::obligations(db, today, year)?))
}

/// Deadlines in the next days (`ALERT_HORIZON_DAYS`), which the screen
/// highlights; the same list feeds the start-up notification.
#[tauri::command(async, rename_all = "snake_case")]
pub fn obligation_alerts(state: State<'_, AppState>) -> CommandResult<Vec<Deadline>> {
    state.with_db(|db| Ok(obligations::obligation_alerts(db, super::today())?))
}
