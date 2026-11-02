//! Pending actions: requests from AI clients that the user approves in the
//! desktop app.

use chrono::NaiveDate;
use serde_json::json;
use uuid::Uuid;

use crate::db::{self, Database};
use crate::domain::actor::Actor;
use crate::domain::pending::{PendingAction, PendingActionKind, PendingState};
use crate::error::{Error, Result};
use crate::service::invoices::load_draft;
use crate::service::issuing::issue_in_transaction;
use crate::service::require_gui;

/// Reason stored on a request replaced by a newer one for a changed draft.
pub const SUPERSEDED_REASON: &str = "superseded_by_newer_request";

/// Asks for a draft to be issued. Any actor may ask.
///
/// Repeating the request for an unchanged draft returns the open request. If
/// the draft changed since the open request, that request is rejected as
/// superseded and a new one is created for the current revision.
pub fn request_issue(db: &mut Database, actor: Actor, invoice_id: Uuid) -> Result<PendingAction> {
    db.write(|tx| {
        let invoice = load_draft(tx, invoice_id)?;
        if let Some(open) = db::pending::find_open(tx, invoice_id, PendingActionKind::Issue)? {
            if open.draft_revision == invoice.revision {
                return Ok(open);
            }
            db::pending::decide(tx, open.id, PendingState::Rejected, Some(SUPERSEDED_REASON))?;
        }
        let action = PendingAction {
            id: Uuid::new_v4(),
            action: PendingActionKind::Issue,
            invoice_id,
            payload: json!({}),
            draft_revision: invoice.revision,
            requested_by: actor,
            created_at: db::sql_now(),
            state: PendingState::Pending,
            decided_at: None,
            decision_reason: None,
        };
        db::pending::insert(tx, &action)?;
        db::audit::record(
            tx,
            actor,
            "pending_action",
            &action.id.to_string(),
            "request_issue",
            &json!({ "invoice_id": invoice_id, "draft_revision": invoice.revision }),
        )?;
        Ok(action)
    })
}

/// Approves a request and performs it in the same transaction. Desktop only.
///
/// Refused with `draft_changed_since_request` if the draft was edited after
/// the request, so the user never approves something other than what was
/// asked for.
pub fn approve(
    db: &mut Database,
    actor: Actor,
    id: Uuid,
    today: NaiveDate,
) -> Result<PendingAction> {
    require_gui(actor, "approve")?;
    db.write(|tx| {
        let action = load_open(tx, id)?;
        match action.action {
            PendingActionKind::Issue => {
                let invoice = load_draft(tx, action.invoice_id)?;
                if invoice.revision != action.draft_revision {
                    return Err(Error::Conflict("draft_changed_since_request"));
                }
                issue_in_transaction(tx, actor, action.invoice_id, today)?;
            }
            // Sending (F10) and cancelling (F6) arrive in v1.
            PendingActionKind::Send | PendingActionKind::Cancel => {
                return Err(Error::Conflict("action_not_supported_yet"));
            }
        }
        db::pending::decide(tx, id, PendingState::Approved, None)?;
        db::audit::record(
            tx,
            actor,
            "pending_action",
            &id.to_string(),
            "approve",
            &json!({}),
        )?;
        db::pending::get(tx, id)?.ok_or_else(|| Error::not_found("pending_action", id))
    })
}

/// Rejects a request with a reason the AI client can read back. Desktop only.
pub fn reject(db: &mut Database, actor: Actor, id: Uuid, reason: &str) -> Result<PendingAction> {
    require_gui(actor, "reject")?;
    db.write(|tx| {
        load_open(tx, id)?;
        db::pending::decide(tx, id, PendingState::Rejected, Some(reason.trim()))?;
        db::audit::record(
            tx,
            actor,
            "pending_action",
            &id.to_string(),
            "reject",
            &json!({ "reason": reason.trim() }),
        )?;
        db::pending::get(tx, id)?.ok_or_else(|| Error::not_found("pending_action", id))
    })
}

fn load_open(conn: &rusqlite::Connection, id: Uuid) -> Result<PendingAction> {
    let action =
        db::pending::get(conn, id)?.ok_or_else(|| Error::not_found("pending_action", id))?;
    if action.state != PendingState::Pending {
        return Err(Error::Conflict("pending_action_decided"));
    }
    Ok(action)
}
