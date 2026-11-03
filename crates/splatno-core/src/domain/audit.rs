//! Append-only record of every change.

use chrono::{DateTime, Utc};
use serde::{Deserialize, Serialize};

use crate::domain::actor::Actor;

/// One audit log row. The database refuses updates and deletes.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct AuditEntry {
    pub id: i64,
    pub at: DateTime<Utc>,
    pub actor: Actor,
    /// Table-like name: `profile`, `contact`, `invoice`, `pending_action`, ...
    pub entity: String,
    pub entity_id: String,
    /// What happened: `create`, `update`, `issue`, `approve`, ...
    pub action: String,
    /// JSON with the relevant data (new values, patch, reason).
    pub diff: serde_json::Value,
}
