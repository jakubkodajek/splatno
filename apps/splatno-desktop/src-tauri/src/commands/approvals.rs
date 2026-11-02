//! Requests from AI clients that wait for the user's decision.

use splatno_core::domain::actor::Actor;
use splatno_core::domain::pending::PendingAction;
use splatno_core::service::{self, queries, queries::ApprovalItem};
use tauri::State;
use uuid::Uuid;

use crate::error::CommandResult;
use crate::state::AppState;

#[tauri::command(async, rename_all = "snake_case")]
pub fn list_approvals(state: State<'_, AppState>) -> CommandResult<Vec<ApprovalItem>> {
    state.with_db(|db| Ok(queries::pending_approvals(db, super::today())?))
}

#[tauri::command(async, rename_all = "snake_case")]
pub fn approve_request(state: State<'_, AppState>, id: Uuid) -> CommandResult<PendingAction> {
    state.with_db(|db| {
        Ok(service::approvals::approve(
            db,
            Actor::Gui,
            id,
            super::today(),
        )?)
    })
}

#[tauri::command(async, rename_all = "snake_case")]
pub fn reject_request(
    state: State<'_, AppState>,
    id: Uuid,
    reason: String,
) -> CommandResult<PendingAction> {
    state.with_db(|db| Ok(service::approvals::reject(db, Actor::Gui, id, &reason)?))
}
