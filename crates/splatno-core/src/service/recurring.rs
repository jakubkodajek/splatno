//! Recurring templates (F16) and `run_due`, which turns due templates into
//! drafts. Called by `splatno run-due` (from the OS scheduler) and by the
//! desktop app on start, so missed dates are caught up either way.
//!
//! A template only ever creates drafts. Issuing stays a separate, manual step
//! in the desktop app, so nothing reaches a customer without the user seeing
//! it first. Templates are settings-like, so the MCP server cannot manage
//! them or trigger a run.

use chrono::{Datelike, Days, NaiveDate};
use serde::Serialize;
use serde_json::json;
use uuid::Uuid;

use crate::db::recurring::RunState;
use crate::db::{self, Database};
use crate::domain::actor::Actor;
use crate::domain::invoice::{DraftInput, LineInput};
use crate::domain::recurring::{
    MAX_CATCH_UP, RecurringTemplate, Schedule, TemplateData, fill_placeholders,
};
use crate::domain::validation;
use crate::error::{Error, Issue, Result, check};
use crate::service::invoices::{create_draft_in, line_input};
use crate::service::require_not_mcp;

const ENTITY: &str = "recurring_template";

/// Creates a template. The first draft is due on the first occurrence on or
/// after `starts_on` (default `today`); a start date in the past makes the
/// next `run_due` create the missed drafts.
pub fn create_template(
    db: &mut Database,
    actor: Actor,
    data: TemplateData,
    today: NaiveDate,
) -> Result<RecurringTemplate> {
    require_not_mcp(actor, "create_recurring_template")?;
    let data = data.normalized();
    db.write(|tx| {
        validate(tx, &data, today)?;
        let starts_on = data.starts_on.unwrap_or(today);
        let state = RunState {
            starts_on,
            next_run_on: first_run(&data, starts_on, None, starts_on),
        };
        let id = db::recurring::insert(tx, &data, state, actor)?;
        db::audit::record(tx, actor, ENTITY, &id.to_string(), "create", &data)?;
        db::recurring::get(tx, id)?.ok_or_else(|| Error::not_found(ENTITY, id))
    })
}

/// Creates a template from an existing invoice (draft or issued): same
/// contact, lines, due days, currency, language and note. The usual way to
/// start: issue the first invoice by hand, then make it recurring.
pub fn create_template_from_invoice(
    db: &mut Database,
    actor: Actor,
    invoice_id: Uuid,
    name: String,
    schedule: Schedule,
    today: NaiveDate,
) -> Result<RecurringTemplate> {
    let invoice = db::invoices::get(db.conn(), invoice_id)?
        .ok_or_else(|| Error::not_found("invoice", invoice_id))?;
    let Some(contact_id) = invoice.contact_id else {
        return Err(Error::Validation(vec![Issue::new(
            crate::error::IssueCode::Required,
            "contact_id",
        )]));
    };
    let data = TemplateData {
        name,
        contact_id,
        schedule,
        starts_on: None,
        ends_on: None,
        active: true,
        due_days: Some(invoice.due_days),
        currency: Some(invoice.currency),
        language: Some(invoice.language),
        note: invoice.note.clone(),
        lines: invoice.lines.iter().map(line_input).collect(),
    };
    create_template(db, actor, data, today)
}

/// Replaces a template's data. Occurrences that already have a draft are
/// never repeated; the next run is recomputed from the new schedule. It is
/// not moved back before the current one: the dates before that have their
/// draft, or were skipped while the template was paused. Only a changed start
/// date asks for earlier dates again.
pub fn update_template(
    db: &mut Database,
    actor: Actor,
    id: i64,
    data: TemplateData,
    today: NaiveDate,
) -> Result<RecurringTemplate> {
    require_not_mcp(actor, "update_recurring_template")?;
    let data = data.normalized();
    db.write(|tx| {
        let current = db::recurring::get(tx, id)?.ok_or_else(|| Error::not_found(ENTITY, id))?;
        validate(tx, &data, today)?;
        let starts_on = data.starts_on.or(current.data.starts_on).unwrap_or(today);
        let mut earliest = after_last_run(starts_on, current.last_run_on);
        if current.data.starts_on == Some(starts_on)
            && let Some(first_open) = first_open_day(&current)
        {
            earliest = earliest.max(first_open);
        }
        if data.active && !current.data.active {
            // The same as `set_active`: dates missed while paused are skipped.
            earliest = earliest.max(today);
        }
        let state = RunState {
            starts_on,
            next_run_on: first_run(&data, starts_on, current.last_run_on, earliest),
        };
        db::recurring::update(tx, id, &data, state)?;
        db::audit::record(tx, actor, ENTITY, &id.to_string(), "update", &data)?;
        db::recurring::get(tx, id)?.ok_or_else(|| Error::not_found(ENTITY, id))
    })
}

/// Pauses or resumes a template. Resuming continues with the first
/// occurrence on or after `today`; dates missed while paused are skipped.
pub fn set_active(
    db: &mut Database,
    actor: Actor,
    id: i64,
    active: bool,
    today: NaiveDate,
) -> Result<RecurringTemplate> {
    require_not_mcp(actor, "set_recurring_template_active")?;
    db.write(|tx| {
        let current = db::recurring::get(tx, id)?.ok_or_else(|| Error::not_found(ENTITY, id))?;
        let starts_on = current.data.starts_on.unwrap_or(today);
        let next_run_on = if active && !current.data.active {
            let earliest = after_last_run(starts_on, current.last_run_on).max(today);
            first_run(&current.data, starts_on, current.last_run_on, earliest)
        } else {
            current.next_run_on
        };
        let data = TemplateData {
            active,
            ..current.data
        };
        db::recurring::update(
            tx,
            id,
            &data,
            RunState {
                starts_on,
                next_run_on,
            },
        )?;
        let action = if active { "resume" } else { "pause" };
        db::audit::record(tx, actor, ENTITY, &id.to_string(), action, &json!({}))?;
        db::recurring::get(tx, id)?.ok_or_else(|| Error::not_found(ENTITY, id))
    })
}

/// Deletes a template. Drafts it already created stay as they are.
pub fn delete_template(db: &mut Database, actor: Actor, id: i64) -> Result<()> {
    require_not_mcp(actor, "delete_recurring_template")?;
    db.write(|tx| {
        if !db::recurring::delete(tx, id)? {
            return Err(Error::not_found(ENTITY, id));
        }
        db::audit::record(tx, actor, ENTITY, &id.to_string(), "delete", &json!({}))
    })
}

/// All templates with their lines, by name.
pub fn list_templates(db: &Database) -> Result<Vec<RecurringTemplate>> {
    db::recurring::list(db.conn())
}

/// What one [`run_due`] call did.
#[derive(Debug, Clone, Default, PartialEq, Serialize)]
pub struct RunReport {
    pub created: Vec<CreatedDraft>,
    pub failed: Vec<FailedRun>,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub struct CreatedDraft {
    pub template_id: i64,
    pub template_name: String,
    pub occurrence_on: NaiveDate,
    pub invoice_id: Uuid,
}

/// A template that could not produce its draft. Nothing was written for it;
/// the same occurrence is tried again on the next run.
#[derive(Debug, Clone, PartialEq, Serialize)]
pub struct FailedRun {
    pub template_id: i64,
    pub template_name: String,
    pub occurrence_on: Option<NaiveDate>,
    /// [`Error::code`] of the failure.
    pub code: &'static str,
    pub issues: Vec<Issue>,
}

/// Creates a draft for every due occurrence of every active template, at
/// most [`MAX_CATCH_UP`] per template per call. Each draft is its own
/// transaction (draft, run record, schedule step and audit entries), so one
/// broken template does not stop the others, and running twice at once
/// cannot create the same draft twice.
pub fn run_due(db: &mut Database, actor: Actor, today: NaiveDate) -> Result<RunReport> {
    require_not_mcp(actor, "run_due")?;
    let mut report = RunReport::default();
    for id in db::recurring::due_ids(db.conn(), today)? {
        for _ in 0..MAX_CATCH_UP {
            match db.write(|tx| run_once(tx, actor, id, today)) {
                Ok(Step::Created(created)) => report.created.push(created),
                Ok(Step::Skipped) => {}
                Ok(Step::NotDue) => break,
                Err(error) => {
                    // The template itself may be what cannot be read; the
                    // others still get their drafts.
                    let template = db::recurring::get(db.conn(), id).ok().flatten();
                    report.failed.push(FailedRun {
                        template_id: id,
                        template_name: template
                            .as_ref()
                            .map(|t| t.data.name.clone())
                            .unwrap_or_default(),
                        occurrence_on: template.and_then(|t| t.next_run_on),
                        code: error.code(),
                        issues: error.issues().to_vec(),
                    });
                    break;
                }
            }
        }
    }
    Ok(report)
}

enum Step {
    Created(CreatedDraft),
    /// The occurrence already had a draft (the schedule was moved back by
    /// hand); the schedule moved past it without creating anything.
    Skipped,
    NotDue,
}

/// Handles the template's next occurrence inside an open write transaction.
/// Re-reads the template, so a concurrent run that got there first is seen.
fn run_once(tx: &rusqlite::Connection, actor: Actor, id: i64, today: NaiveDate) -> Result<Step> {
    let Some(template) = db::recurring::get(tx, id)? else {
        return Ok(Step::NotDue);
    };
    let Some(occurrence) = template.next_run_on.filter(|_| template.is_due(today)) else {
        return Ok(Step::NotDue);
    };
    let next = following_run(&template.data, occurrence);

    if db::recurring::runs(tx, id)?
        .iter()
        .any(|run| run.occurrence_on == occurrence)
    {
        db::recurring::advance(tx, id, occurrence, next)?;
        return Ok(Step::Skipped);
    }

    let input = draft_input(&template.data, occurrence);
    let invoice = create_draft_in(tx, actor, &input, today)?;
    db::recurring::record_run(tx, id, occurrence, invoice.id)?;
    db::recurring::advance(tx, id, occurrence, next)?;
    let from = json!({ "template_id": id, "occurrence_on": occurrence });
    db::audit::record(
        tx,
        actor,
        "invoice",
        &invoice.id.to_string(),
        "create_draft_from_template",
        &from,
    )?;
    db::audit::record(
        tx,
        actor,
        ENTITY,
        &id.to_string(),
        "run",
        &json!({ "occurrence_on": occurrence, "invoice_id": invoice.id, "next_run_on": next }),
    )?;
    Ok(Step::Created(CreatedDraft {
        template_id: id,
        template_name: template.data.name,
        occurrence_on: occurrence,
        invoice_id: invoice.id,
    }))
}

/// The draft a template produces for one occurrence. Dates stay open, so the
/// draft gets its issue date when it is issued.
pub fn draft_input(data: &TemplateData, occurrence: NaiveDate) -> DraftInput {
    DraftInput {
        contact_id: Some(data.contact_id),
        issue_date: None,
        taxable_supply_date: None,
        due_days: data.due_days,
        currency: data.currency,
        language: data.language,
        note: fill_placeholders(&data.note, occurrence),
        // The contact's setting applies.
        due_from_delivery: None,
        email_note: String::new(),
        lines: data
            .lines
            .iter()
            .map(|line| LineInput {
                description: fill_placeholders(&line.description, occurrence),
                ..line.clone()
            })
            .collect(),
    }
}

// --- helpers ------------------------------------------------------------------

/// Same checks a draft gets, plus the template's own, plus an existing
/// contact. The VAT mode is the one valid today; `run_due` checks again with
/// the mode valid when the draft is created.
fn validate(tx: &rusqlite::Connection, data: &TemplateData, today: NaiveDate) -> Result<()> {
    let mut issues = data.validate();
    let mode = db::profile::vat_mode_on(tx, today)?;
    issues.extend(validation::check_draft(
        data.due_days,
        None,
        Some(&data.lines),
        mode,
    ));
    check(issues)?;
    if db::contacts::get(tx, data.contact_id)?.is_none() {
        return Err(Error::not_found("contact", data.contact_id));
    }
    Ok(())
}

/// The first occurrence on or after `earliest`, or `None` if that is past
/// `ends_on`. The rhythm continues from the last run (one interval later, so
/// moving the day of month never gives two drafts in one period) or starts
/// at `starts_on`.
fn first_run(
    data: &TemplateData,
    starts_on: NaiveDate,
    last_run_on: Option<NaiveDate>,
    earliest: NaiveDate,
) -> Option<NaiveDate> {
    let anchor = match last_run_on {
        Some(last) => data.schedule.next_after(last)?,
        None => data.schedule.first_on_or_after(starts_on)?,
    };
    let next = data.schedule.next_on_or_after(anchor, earliest)?;
    within_end(data, next)
}

/// The occurrence after `occurrence`, or `None` if that is past `ends_on`.
fn following_run(data: &TemplateData, occurrence: NaiveDate) -> Option<NaiveDate> {
    within_end(data, data.schedule.next_after(occurrence)?)
}

fn within_end(data: &TemplateData, date: NaiveDate) -> Option<NaiveDate> {
    match data.ends_on {
        Some(ends) if date > ends => None,
        _ => Some(date),
    }
}

/// The first day whose drafts the template still owes. With a moved day of
/// month the next occurrence may fall earlier in the same month, so this is
/// the first of the month of the next run. `None` for a finished template.
fn first_open_day(template: &RecurringTemplate) -> Option<NaiveDate> {
    template.next_run_on?.with_day(1)
}

/// The day after the last run, but never before the start.
fn after_last_run(starts_on: NaiveDate, last_run_on: Option<NaiveDate>) -> NaiveDate {
    last_run_on
        .and_then(|last| last.checked_add_days(Days::new(1)))
        .map_or(starts_on, |day| day.max(starts_on))
}
