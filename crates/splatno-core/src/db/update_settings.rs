//! In-app update settings: the single `update_settings` row.

use rusqlite::{Connection, OptionalExtension, params};

use super::sql;
use crate::domain::update_settings::UpdateSettings;
use crate::error::Result;

/// The stored settings, or the defaults if never saved.
pub fn get(conn: &Connection) -> Result<UpdateSettings> {
    Ok(stored(conn)?.unwrap_or_default())
}

/// The stored settings, or `None` if they were never saved.
pub fn stored(conn: &Connection) -> Result<Option<UpdateSettings>> {
    let stored = conn
        .query_row(
            "SELECT check_on_start FROM update_settings WHERE id = 1",
            [],
            |row| {
                Ok(UpdateSettings {
                    check_on_start: row.get("check_on_start")?,
                })
            },
        )
        .optional()?;
    Ok(stored)
}

/// Inserts or replaces the settings row.
pub fn save(conn: &Connection, settings: UpdateSettings) -> Result<()> {
    conn.execute(
        "INSERT INTO update_settings (id, check_on_start, updated_at)
         VALUES (1, ?1, ?2)
         ON CONFLICT (id) DO UPDATE SET
             check_on_start = excluded.check_on_start,
             updated_at = excluded.updated_at",
        params![settings.check_on_start, sql::now()],
    )?;
    Ok(())
}
