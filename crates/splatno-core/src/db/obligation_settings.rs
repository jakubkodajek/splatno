//! Obligations watchdog settings: the single `obligation_settings` row.

use rusqlite::{Connection, OptionalExtension, Row, params};

use super::sql;
use crate::domain::obligations::ObligationSettings;
use crate::error::Result;
use crate::money::Amount;

/// The stored settings, or the defaults if never saved.
pub fn get(conn: &Connection) -> Result<ObligationSettings> {
    Ok(stored(conn)?.unwrap_or_default())
}

/// The stored settings, or `None` if they were never saved. Callers that
/// must not act on guessed defaults (notifications) use this.
pub fn stored(conn: &Connection) -> Result<Option<ObligationSettings>> {
    let stored = conn
        .query_row(
            "SELECT activity, health_minimum, tax_regime, flat_tax_band, student,
                    started_on, reduced_start, social_advance_minor,
                    health_advance_minor, last_tax_minor
             FROM obligation_settings WHERE id = 1",
            [],
            from_row,
        )
        .optional()?;
    Ok(stored)
}

fn from_row(row: &Row<'_>) -> rusqlite::Result<ObligationSettings> {
    let amount = |column: &str| -> rusqlite::Result<Option<Amount>> {
        Ok(row.get::<_, Option<i64>>(column)?.map(Amount::from_minor))
    };
    Ok(ObligationSettings {
        activity: sql::parse(row, "activity")?,
        health_minimum: row.get("health_minimum")?,
        tax_regime: sql::parse(row, "tax_regime")?,
        flat_tax_band: row.get("flat_tax_band")?,
        student: row.get("student")?,
        started_on: row.get("started_on")?,
        reduced_start: row.get("reduced_start")?,
        social_advance: amount("social_advance_minor")?,
        health_advance: amount("health_advance_minor")?,
        last_tax: amount("last_tax_minor")?,
    })
}

/// Inserts or replaces the settings row. `settings` must be validated first.
pub fn save(conn: &Connection, settings: &ObligationSettings) -> Result<()> {
    let minor = |amount: Option<Amount>| amount.map(Amount::minor);
    conn.execute(
        "INSERT INTO obligation_settings (
             id, activity, health_minimum, tax_regime, flat_tax_band, student,
             started_on, reduced_start, social_advance_minor,
             health_advance_minor, last_tax_minor, updated_at)
         VALUES (1, ?1, ?2, ?3, ?4, ?5, ?6, ?7, ?8, ?9, ?10, ?11)
         ON CONFLICT (id) DO UPDATE SET
             activity = excluded.activity,
             health_minimum = excluded.health_minimum,
             tax_regime = excluded.tax_regime,
             flat_tax_band = excluded.flat_tax_band,
             student = excluded.student,
             started_on = excluded.started_on,
             reduced_start = excluded.reduced_start,
             social_advance_minor = excluded.social_advance_minor,
             health_advance_minor = excluded.health_advance_minor,
             last_tax_minor = excluded.last_tax_minor,
             updated_at = excluded.updated_at",
        params![
            settings.activity.as_str(),
            settings.health_minimum,
            settings.tax_regime.as_str(),
            settings.flat_tax_band,
            settings.student,
            settings.started_on,
            settings.reduced_start,
            minor(settings.social_advance),
            minor(settings.health_advance),
            minor(settings.last_tax),
            sql::now()
        ],
    )?;
    Ok(())
}
