//! Recurring templates, their lines and the record of created drafts.

use chrono::{DateTime, NaiveDate, Utc};
use rusqlite::{Connection, OptionalExtension, Row, params};
use serde::Serialize;
use uuid::Uuid;

use super::sql;
use crate::domain::actor::Actor;
use crate::domain::invoice::LineInput;
use crate::domain::recurring::{RecurringTemplate, Schedule, TemplateData};
use crate::error::{Error, Result};
use crate::money::Amount;

/// The computed schedule state written next to the editable data.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct RunState {
    pub starts_on: NaiveDate,
    pub next_run_on: Option<NaiveDate>,
}

/// Inserts a template with its lines and returns its id.
pub fn insert(
    conn: &Connection,
    data: &TemplateData,
    state: RunState,
    actor: Actor,
) -> Result<i64> {
    let now = sql::now();
    conn.execute(
        "INSERT INTO recurring_templates (name, contact_id, day_of_month, interval_months,
                                          starts_on, ends_on, active, next_run_on,
                                          due_days, currency, language, note,
                                          created_by, created_at, updated_at)
         VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7, ?8, ?9, ?10, ?11, ?12, ?13, ?14, ?14)",
        params![
            data.name,
            data.contact_id,
            data.schedule.day_of_month,
            data.schedule.interval_months,
            state.starts_on,
            data.ends_on,
            data.active,
            state.next_run_on,
            data.due_days,
            data.currency.map(|c| c.as_str()),
            data.language.map(|l| l.as_str()),
            data.note,
            actor.as_str(),
            now,
        ],
    )?;
    let id = conn.last_insert_rowid();
    replace_lines(conn, id, &data.lines)?;
    Ok(id)
}

/// Replaces a template's data and lines. Returns `false` if it does not exist.
pub fn update(conn: &Connection, id: i64, data: &TemplateData, state: RunState) -> Result<bool> {
    let changed = conn.execute(
        "UPDATE recurring_templates
            SET name = ?2, contact_id = ?3, day_of_month = ?4, interval_months = ?5,
                starts_on = ?6, ends_on = ?7, active = ?8, next_run_on = ?9,
                due_days = ?10, currency = ?11, language = ?12, note = ?13,
                updated_at = ?14
          WHERE id = ?1",
        params![
            id,
            data.name,
            data.contact_id,
            data.schedule.day_of_month,
            data.schedule.interval_months,
            state.starts_on,
            data.ends_on,
            data.active,
            state.next_run_on,
            data.due_days,
            data.currency.map(|c| c.as_str()),
            data.language.map(|l| l.as_str()),
            data.note,
            sql::now(),
        ],
    )?;
    if changed == 1 {
        replace_lines(conn, id, &data.lines)?;
    }
    Ok(changed == 1)
}

/// Moves the schedule forward after a draft was created for `occurrence`.
pub fn advance(
    conn: &Connection,
    id: i64,
    occurrence: NaiveDate,
    next_run_on: Option<NaiveDate>,
) -> Result<()> {
    conn.execute(
        "UPDATE recurring_templates SET last_run_on = ?2, next_run_on = ?3, updated_at = ?4
          WHERE id = ?1",
        params![id, occurrence, next_run_on, sql::now()],
    )?;
    Ok(())
}

/// Deletes a template, its lines and its run records. Drafts it created stay.
pub fn delete(conn: &Connection, id: i64) -> Result<bool> {
    Ok(conn.execute("DELETE FROM recurring_templates WHERE id = ?1", params![id])? == 1)
}

fn replace_lines(conn: &Connection, template_id: i64, lines: &[LineInput]) -> Result<()> {
    conn.execute(
        "DELETE FROM recurring_template_lines WHERE template_id = ?1",
        params![template_id],
    )?;
    let mut stmt = conn.prepare(
        "INSERT INTO recurring_template_lines (template_id, position, description, quantity,
                                               unit, unit_price_minor, vat_rate)
         VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7)",
    )?;
    for (position, line) in (1_i64..).zip(lines) {
        stmt.execute(params![
            template_id,
            position,
            line.description,
            line.quantity.to_string(),
            line.unit,
            line.unit_price.minor(),
            line.vat_rate.map(|rate| rate.to_string()),
        ])?;
    }
    Ok(())
}

/// Records that a draft was created for an occurrence. Returns
/// `Error::Conflict("recurring_occurrence_taken")` if one already was.
pub fn record_run(
    conn: &Connection,
    template_id: i64,
    occurrence: NaiveDate,
    invoice_id: Uuid,
) -> Result<()> {
    let result = conn.execute(
        "INSERT INTO recurring_runs (template_id, occurrence_on, invoice_id, created_at)
         VALUES (?1, ?2, ?3, ?4)",
        params![template_id, occurrence, invoice_id.to_string(), sql::now()],
    );
    match result {
        Ok(_) => Ok(()),
        Err(rusqlite::Error::SqliteFailure(failure, _))
            if failure.extended_code == rusqlite::ffi::SQLITE_CONSTRAINT_UNIQUE =>
        {
            Err(Error::Conflict("recurring_occurrence_taken"))
        }
        Err(error) => Err(error.into()),
    }
}

/// One created draft, as remembered by [`record_run`].
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Run {
    pub occurrence_on: NaiveDate,
    /// `None` if the user deleted the draft since.
    pub invoice_id: Option<Uuid>,
}

/// Every occurrence of a template, newest first.
pub fn runs(conn: &Connection, template_id: i64) -> Result<Vec<Run>> {
    let mut stmt = conn.prepare(
        "SELECT occurrence_on, invoice_id FROM recurring_runs
          WHERE template_id = ?1 ORDER BY occurrence_on DESC",
    )?;
    let rows = stmt.query_map(params![template_id], |row| {
        Ok(Run {
            occurrence_on: row.get("occurrence_on")?,
            invoice_id: sql::parse_opt(row, "invoice_id")?,
        })
    })?;
    Ok(rows.collect::<rusqlite::Result<_>>()?)
}

/// One row of `recurring_runs`, for the export.
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub struct RunRecord {
    pub template_id: i64,
    pub occurrence_on: NaiveDate,
    /// `None` if the user deleted the draft since.
    pub invoice_id: Option<Uuid>,
    pub created_at: DateTime<Utc>,
}

/// Every occurrence of every template that got a draft.
pub fn all_runs(conn: &Connection) -> Result<Vec<RunRecord>> {
    let mut stmt = conn.prepare(
        "SELECT template_id, occurrence_on, invoice_id, created_at FROM recurring_runs
          ORDER BY template_id, occurrence_on",
    )?;
    let rows = stmt.query_map([], |row| {
        Ok(RunRecord {
            template_id: row.get("template_id")?,
            occurrence_on: row.get("occurrence_on")?,
            invoice_id: sql::parse_opt(row, "invoice_id")?,
            created_at: row.get("created_at")?,
        })
    })?;
    Ok(rows.collect::<rusqlite::Result<_>>()?)
}

/// One template with its lines.
pub fn get(conn: &Connection, id: i64) -> Result<Option<RecurringTemplate>> {
    let template = conn
        .query_row(
            "SELECT * FROM recurring_templates WHERE id = ?1",
            params![id],
            from_row,
        )
        .optional()?;
    template.map(|t| with_lines(conn, t)).transpose()
}

/// All templates with their lines, by name.
pub fn list(conn: &Connection) -> Result<Vec<RecurringTemplate>> {
    let mut stmt = conn.prepare("SELECT * FROM recurring_templates ORDER BY name, id")?;
    let rows = stmt.query_map([], from_row)?;
    rows.collect::<rusqlite::Result<Vec<_>>>()?
        .into_iter()
        .map(|t| with_lines(conn, t))
        .collect()
}

/// Ids of active templates due on or before `today`, oldest due date first.
pub fn due_ids(conn: &Connection, today: NaiveDate) -> Result<Vec<i64>> {
    let mut stmt = conn.prepare(
        "SELECT id FROM recurring_templates
          WHERE active = 1 AND next_run_on IS NOT NULL AND next_run_on <= ?1
          ORDER BY next_run_on, id",
    )?;
    let rows = stmt.query_map(params![today], |row| row.get(0))?;
    Ok(rows.collect::<rusqlite::Result<_>>()?)
}

fn with_lines(conn: &Connection, mut template: RecurringTemplate) -> Result<RecurringTemplate> {
    let mut stmt = conn.prepare(
        "SELECT * FROM recurring_template_lines WHERE template_id = ?1 ORDER BY position",
    )?;
    let rows = stmt.query_map(params![template.id], line_from_row)?;
    template.data.lines = rows.collect::<rusqlite::Result<_>>()?;
    Ok(template)
}

fn from_row(row: &Row<'_>) -> rusqlite::Result<RecurringTemplate> {
    Ok(RecurringTemplate {
        id: row.get("id")?,
        data: TemplateData {
            name: row.get("name")?,
            contact_id: row.get("contact_id")?,
            schedule: Schedule {
                day_of_month: row.get("day_of_month")?,
                interval_months: row.get("interval_months")?,
            },
            starts_on: row.get("starts_on")?,
            ends_on: row.get("ends_on")?,
            active: row.get("active")?,
            due_days: row.get("due_days")?,
            currency: sql::parse_opt(row, "currency")?,
            language: sql::parse_opt(row, "language")?,
            note: row.get("note")?,
            lines: Vec::new(),
        },
        next_run_on: row.get("next_run_on")?,
        last_run_on: row.get("last_run_on")?,
        created_by: sql::parse(row, "created_by")?,
        created_at: row.get("created_at")?,
        updated_at: row.get("updated_at")?,
    })
}

fn line_from_row(row: &Row<'_>) -> rusqlite::Result<LineInput> {
    Ok(LineInput {
        description: row.get("description")?,
        quantity: sql::decimal(row, "quantity")?,
        unit: row.get("unit")?,
        unit_price: Amount::from_minor(row.get("unit_price_minor")?),
        vat_rate: sql::parse_opt(row, "vat_rate")?,
    })
}
