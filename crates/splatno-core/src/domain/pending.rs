//! Requests that wait for approval in the desktop app.
//!
//! An AI client (or the CLI) may prepare drafts but never issue, send or
//! cancel. It creates a [`PendingAction`] instead, and only the GUI may
//! approve or reject it.

use chrono::{DateTime, Utc};
use serde::{Deserialize, Serialize};
use uuid::Uuid;

use crate::domain::actor::Actor;

text_enum! {
    /// What is being requested.
    pub enum PendingActionKind {
        Issue => "issue",
        /// E-mail the invoice (F10, v1).
        Send => "send",
        /// Cancel with a credit note (F6, v1).
        Cancel => "cancel",
    }
}

text_enum! {
    pub enum PendingState {
        Pending => "pending",
        Approved => "approved",
        Rejected => "rejected",
    }
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct PendingAction {
    pub id: Uuid,
    pub action: PendingActionKind,
    pub invoice_id: Uuid,
    /// Extra parameters of the request (empty object for `issue`).
    pub payload: serde_json::Value,
    /// Draft revision the request was made for. Approval is refused if the
    /// draft changed since, so the user approves what the AI asked for.
    pub draft_revision: i64,
    /// Fingerprint of everything the issued invoice would print, including
    /// the customer and supplier data that are not part of the draft row.
    pub draft_sha256: String,
    pub requested_by: Actor,
    pub created_at: DateTime<Utc>,
    pub state: PendingState,
    pub decided_at: Option<DateTime<Utc>>,
    /// Why it was rejected; readable by the AI client afterwards.
    pub decision_reason: Option<String>,
}
