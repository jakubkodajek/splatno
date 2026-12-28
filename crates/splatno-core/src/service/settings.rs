//! Application settings that are not part of the supplier profile.

use crate::db::{self, Database};
use crate::domain::actor::Actor;
use crate::domain::backup::BackupSettings;
use crate::domain::obligations::ObligationSettings;
use crate::domain::update_settings::UpdateSettings;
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

/// The obligations watchdog settings (defaults if never saved). Open to
/// every actor.
pub fn obligation_settings(db: &Database) -> Result<ObligationSettings> {
    db::obligation_settings::get(db.conn())
}

/// Saves the obligations watchdog settings (main or secondary activity,
/// health minimum, tax regime, advances; see
/// [`crate::domain::obligations`]). Not available to AI clients.
pub fn save_obligation_settings(
    db: &mut Database,
    actor: Actor,
    settings: ObligationSettings,
) -> Result<ObligationSettings> {
    require_not_mcp(actor, "save_obligation_settings")?;
    check(settings.validate())?;
    db.write(|tx| {
        db::obligation_settings::save(tx, &settings)?;
        db::audit::record(tx, actor, "obligation_settings", "1", "save", &settings)?;
        Ok(settings)
    })
}

/// Whether the desktop app looks for a new version when it starts (on if
/// never saved).
pub fn update_settings(db: &Database) -> Result<UpdateSettings> {
    db::update_settings::get(db.conn())
}

/// Turns the check for new versions at start on or off (ADR-0004). Not
/// available to AI clients: one must not be able to keep the user on an old
/// version.
pub fn save_update_settings(
    db: &mut Database,
    actor: Actor,
    settings: UpdateSettings,
) -> Result<UpdateSettings> {
    require_not_mcp(actor, "save_update_settings")?;
    db.write(|tx| {
        db::update_settings::save(tx, settings)?;
        db::audit::record(tx, actor, "update_settings", "1", "save", &settings)?;
        Ok(settings)
    })
}
