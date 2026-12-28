//! Backup settings: the single `backup_settings` row.

use std::path::PathBuf;

use rusqlite::{Connection, OptionalExtension, params};

use super::sql;
use crate::domain::backup::BackupSettings;
use crate::error::Result;

/// The stored settings, or the defaults (no target folder) if never saved.
pub fn get(conn: &Connection) -> Result<BackupSettings> {
    Ok(stored(conn)?.unwrap_or_default())
}

/// The stored settings, or `None` if they were never saved.
pub fn stored(conn: &Connection) -> Result<Option<BackupSettings>> {
    let stored = conn
        .query_row(
            "SELECT target_dir, keep_daily, keep_monthly FROM backup_settings WHERE id = 1",
            [],
            |row| {
                Ok(BackupSettings {
                    target_dir: row
                        .get::<_, Option<String>>("target_dir")?
                        .map(PathBuf::from),
                    keep_daily: row.get("keep_daily")?,
                    keep_monthly: row.get("keep_monthly")?,
                })
            },
        )
        .optional()?;
    Ok(stored)
}

/// Inserts or replaces the settings row. `settings` must be validated first
/// (a target folder that is not valid UTF-8 is stored as lossy text).
pub fn save(conn: &Connection, settings: &BackupSettings) -> Result<()> {
    let target = settings
        .target_dir
        .as_ref()
        .map(|dir| dir.to_string_lossy().into_owned());
    conn.execute(
        "INSERT INTO backup_settings (id, target_dir, keep_daily, keep_monthly, updated_at)
         VALUES (1, ?1, ?2, ?3, ?4)
         ON CONFLICT (id) DO UPDATE SET
             target_dir = excluded.target_dir,
             keep_daily = excluded.keep_daily,
             keep_monthly = excluded.keep_monthly,
             updated_at = excluded.updated_at",
        params![
            target,
            settings.keep_daily,
            settings.keep_monthly,
            sql::now()
        ],
    )?;
    Ok(())
}
