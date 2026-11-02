//! Requests from AI clients that wait for the user's decision.

use serde::Serialize;
use splatno_core::db;
use splatno_core::domain::actor::Actor;
use splatno_core::domain::pending::{PendingAction, PendingState};
use splatno_core::domain::profile::{BankAccount, Profile};
use splatno_core::service;
use tauri::State;
use uuid::Uuid;

use crate::commands::invoices::{InvoiceDetail, load_detail};
use crate::error::CommandResult;
use crate::state::AppState;

/// One request with everything that will end up on the issued invoice:
/// the draft as it is now, the current contact, the supplier profile and the
/// bank account that will be printed.
#[derive(Debug, Serialize)]
pub struct ApprovalItem {
    pub request: PendingAction,
    pub detail: InvoiceDetail,
    pub profile: Option<Profile>,
    pub bank_account: Option<BankAccount>,
    /// False when the draft changed after the request; approving is then
    /// refused by core with `draft_changed_since_request`.
    pub revision_matches: bool,
}

#[tauri::command(async, rename_all = "snake_case")]
pub fn list_approvals(state: State<'_, AppState>) -> CommandResult<Vec<ApprovalItem>> {
    state.with_db(|db| {
        let requests = db::pending::list(db.conn(), PendingState::Pending)?;
        let profile = db::profile::get(db.conn())?;
        let mut items = Vec::with_capacity(requests.len());
        for request in requests {
            let detail = load_detail(db, request.invoice_id)?;
            let bank_account =
                db::profile::default_bank_account(db.conn(), detail.invoice.currency)?;
            items.push(ApprovalItem {
                revision_matches: detail.invoice.revision == request.draft_revision,
                request,
                detail,
                profile: profile.clone(),
                bank_account,
            });
        }
        Ok(items)
    })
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
