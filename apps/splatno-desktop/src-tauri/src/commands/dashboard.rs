use splatno_core::service::overview::{self, Dashboard, PaymentAlerts};
use tauri::State;

use crate::error::CommandResult;
use crate::state::AppState;

#[tauri::command(async, rename_all = "snake_case")]
pub fn get_dashboard(state: State<'_, AppState>) -> CommandResult<Dashboard> {
    state.with_db(|db| Ok(overview::dashboard(db, super::today())?))
}

/// Overdue invoices and those due today or tomorrow (the dashboard banner).
#[tauri::command(async, rename_all = "snake_case")]
pub fn payment_alerts(state: State<'_, AppState>) -> CommandResult<PaymentAlerts> {
    state.with_db(|db| Ok(overview::payment_alerts(db, super::today())?))
}
