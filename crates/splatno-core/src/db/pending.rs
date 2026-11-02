//! Pending actions.

use rusqlite::{Connection, OptionalExtension, Row, params};
use uuid::Uuid;

use super::sql;
use crate::domain::pending::{PendingAction, PendingActionKind, PendingState};
use crate::error::Result;

pub fn insert(conn: &Connection, action: &PendingAction) -> Result<()> {
    conn.execute(
        "INSERT INTO pending_actions (id, action, invoice_id, payload, draft_revision,
                                      draft_sha256, requested_by, created_at, state)
         VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7, ?8, ?9)",
        params![
            action.id.to_string(),
            action.action.as_str(),
            action.invoice_id.to_string(),
            sql::to_json(&action.payload)?,
            action.draft_revision,
            action.draft_sha256,
            action.requested_by.as_str(),
            action.created_at,
            action.state.as_str(),
        ],
    )?;
    Ok(())
}

pub fn get(conn: &Connection, id: Uuid) -> Result<Option<PendingAction>> {
    Ok(conn
        .query_row(
            "SELECT * FROM pending_actions WHERE id = ?1",
            params![id.to_string()],
            from_row,
        )
        .optional()?)
}

/// The open request of this kind for an invoice, if any.
pub fn find_open(
    conn: &Connection,
    invoice_id: Uuid,
    kind: PendingActionKind,
) -> Result<Option<PendingAction>> {
    Ok(conn
        .query_row(
            "SELECT * FROM pending_actions
             WHERE invoice_id = ?1 AND action = ?2 AND state = 'pending'",
            params![invoice_id.to_string(), kind.as_str()],
            from_row,
        )
        .optional()?)
}

/// All requests in `state`, oldest first.
pub fn list(conn: &Connection, state: PendingState) -> Result<Vec<PendingAction>> {
    let mut stmt =
        conn.prepare("SELECT * FROM pending_actions WHERE state = ?1 ORDER BY created_at, id")?;
    let rows = stmt.query_map(params![state.as_str()], from_row)?;
    Ok(rows.collect::<rusqlite::Result<_>>()?)
}

/// Requests for one invoice, oldest first (lets an AI read a rejection reason).
pub fn for_invoice(conn: &Connection, invoice_id: Uuid) -> Result<Vec<PendingAction>> {
    let mut stmt = conn
        .prepare("SELECT * FROM pending_actions WHERE invoice_id = ?1 ORDER BY created_at, id")?;
    let rows = stmt.query_map(params![invoice_id.to_string()], from_row)?;
    Ok(rows.collect::<rusqlite::Result<_>>()?)
}

/// Moves a pending request to `state`. Returns `false` if it was not pending.
pub fn decide(
    conn: &Connection,
    id: Uuid,
    state: PendingState,
    reason: Option<&str>,
) -> Result<bool> {
    let changed = conn.execute(
        "UPDATE pending_actions SET state = ?2, decided_at = ?3, decision_reason = ?4
         WHERE id = ?1 AND state = 'pending'",
        params![id.to_string(), state.as_str(), sql::now(), reason],
    )?;
    Ok(changed == 1)
}

fn from_row(row: &Row<'_>) -> rusqlite::Result<PendingAction> {
    Ok(PendingAction {
        id: sql::uuid(row, "id")?,
        action: sql::parse(row, "action")?,
        invoice_id: sql::uuid(row, "invoice_id")?,
        payload: sql::json(row, "payload")?,
        draft_revision: row.get("draft_revision")?,
        draft_sha256: row.get("draft_sha256")?,
        requested_by: sql::parse(row, "requested_by")?,
        created_at: row.get("created_at")?,
        state: sql::parse(row, "state")?,
        decided_at: row.get("decided_at")?,
        decision_reason: row.get("decision_reason")?,
    })
}

/// Every request in any state, oldest first (for exports).
pub fn all(conn: &Connection) -> Result<Vec<PendingAction>> {
    let mut stmt = conn.prepare("SELECT * FROM pending_actions ORDER BY created_at, id")?;
    let rows = stmt.query_map([], from_row)?;
    Ok(rows.collect::<rusqlite::Result<_>>()?)
}
