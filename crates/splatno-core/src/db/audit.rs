//! Audit log writes and reads.

use rusqlite::{Connection, Row, params};
use serde::Serialize;

use super::sql;
use crate::domain::actor::Actor;
use crate::domain::audit::AuditEntry;
use crate::error::Result;

/// Appends one entry. Call it inside the same transaction as the change.
pub fn record(
    conn: &Connection,
    actor: Actor,
    entity: &str,
    entity_id: &str,
    action: &str,
    diff: &impl Serialize,
) -> Result<()> {
    conn.execute(
        "INSERT INTO audit_log (at, actor, entity, entity_id, action, diff)
         VALUES (?1, ?2, ?3, ?4, ?5, ?6)",
        params![
            sql::now(),
            actor.as_str(),
            entity,
            entity_id,
            action,
            sql::to_json(diff)?,
        ],
    )?;
    Ok(())
}

/// History of one entity, oldest first.
pub fn for_entity(conn: &Connection, entity: &str, entity_id: &str) -> Result<Vec<AuditEntry>> {
    let mut stmt =
        conn.prepare("SELECT * FROM audit_log WHERE entity = ?1 AND entity_id = ?2 ORDER BY id")?;
    let rows = stmt.query_map(params![entity, entity_id], from_row)?;
    Ok(rows.collect::<rusqlite::Result<_>>()?)
}

fn from_row(row: &Row<'_>) -> rusqlite::Result<AuditEntry> {
    Ok(AuditEntry {
        id: row.get("id")?,
        at: row.get("at")?,
        actor: sql::parse(row, "actor")?,
        entity: row.get("entity")?,
        entity_id: row.get("entity_id")?,
        action: row.get("action")?,
        diff: sql::json(row, "diff")?,
    })
}

/// The whole log, oldest first (for exports).
pub fn all(conn: &Connection) -> Result<Vec<AuditEntry>> {
    let mut stmt = conn.prepare("SELECT * FROM audit_log ORDER BY id")?;
    let rows = stmt.query_map([], from_row)?;
    Ok(rows.collect::<rusqlite::Result<_>>()?)
}
