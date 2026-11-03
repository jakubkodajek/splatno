//! Application settings that are not part of the supplier profile.

use crate::db::{self, Database};
use crate::domain::actor::Actor;
use crate::domain::backup::BackupSettings;
use crate::error::{Result, check};
use crate::service::require_not_mcp;

/// The current backup settings (defaults if never saved).
pub fn backup_settings(db: &Database) -> Result<BackupSettings> {
    db::backup_settings::get(db.conn())
}

/// Saves the backup folder and retention counts. Not available to AI clients.
pub fn save_backup_settings(
    db: &mut Database,
    actor: Actor,
    settings: BackupSettings,
) -> Result<BackupSettings> {
    require_not_mcp(actor, "save_backup_settings")?;
    check(settings.validate())?;
    db.write(|tx| {
        db::backup_settings::save(tx, &settings)?;
        db::audit::record(tx, actor, "backup_settings", "1", "save", &settings)?;
        Ok(settings)
    })
}
