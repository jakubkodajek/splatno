//! Drafts (F3, F5) and manual payment (F14).

use chrono::NaiveDate;
use rusqlite::Connection;
use serde_json::json;
use uuid::Uuid;

use crate::db::{self, Database};
use crate::domain::actor::Actor;
use crate::domain::invoice::{
    DraftInput, DraftPatch, Invoice, InvoiceKind, InvoiceLine, InvoiceStatus, LineInput,
    StoredTotals,
};
use crate::domain::pending::PendingActionKind;
use crate::domain::totals;
use crate::domain::validation;
use crate::error::{Error, Issue, IssueCode, Result, check};
use crate::money::Currency;
use crate::service::issuing::drop_stale_vat;
use crate::service::{require_gui, require_not_mcp};

/// Creates a draft. `today` decides which VAT mode applies when the draft
/// has no issue date yet.
pub fn create_draft(
    db: &mut Database,
    actor: Actor,
    input: DraftInput,
    today: NaiveDate,
) -> Result<Invoice> {
    db.write(|tx| {
        let invoice = create_draft_in(tx, actor, &input, today)?;
        db::audit::record(
            tx,
            actor,
            "invoice",
            &invoice.id.to_string(),
            "create_draft",
            &input,
        )?;
        Ok(invoice)
    })
}

/// The draft-creation steps inside an open write transaction, without the
/// audit entry (callers record what happened in their own words).
pub(crate) fn create_draft_in(
    tx: &Connection,
    actor: Actor,
    input: &DraftInput,
    today: NaiveDate,
) -> Result<Invoice> {
    let mode = db::profile::vat_mode_on(tx, input.issue_date.unwrap_or(today))?;
    let mut issues =
        validation::check_draft(input.due_days, Some(&input.note), Some(&input.lines), mode);
    validation::check_email_note(Some(&input.email_note), &mut issues);
    issues.extend(validation::check_plausible_dates(
        input.issue_date,
        input.taxable_supply_date,
    ));
    check(issues)?;

    let profile = db::profile::get(tx)?.unwrap_or_default();
    let contact = load_contact(tx, input.contact_id)?;
    let contact_data = contact.as_ref().map(|c| &c.data);

    let lines = build_lines(&input.lines)?;
    let now = db::sql_now();
    let invoice = Invoice {
        id: Uuid::new_v4(),
        number: None,
        status: InvoiceStatus::Draft,
        kind: InvoiceKind::Invoice,
        original_invoice_id: None,
        contact_id: input.contact_id,
        supplier: None,
        customer: None,
        issue_date: input.issue_date,
        taxable_supply_date: input.taxable_supply_date,
        due_days: input
            .due_days
            .or(contact_data.and_then(|c| c.default_due_days))
            .unwrap_or(profile.default_due_days),
        due_date: None,
        variable_symbol: None,
        currency: input.currency.unwrap_or(Currency::Czk),
        exchange_rate: None,
        language: input
            .language
            .or(contact_data.map(|c| c.language))
            .unwrap_or_default(),
        note: input.note.trim().to_owned(),
        totals: compute_totals(&lines)?,
        revision: 1,
        created_by: actor,
        created_at: now,
        updated_at: now,
        issued_at: None,
        sent_at: None,
        paid_at: None,
        due_from_delivery: input
            .due_from_delivery
            .or(contact_data.map(|c| c.due_from_delivery))
            .unwrap_or(false),
        delivered_on: None,
        email_note: input.email_note.trim().to_owned(),
        lines,
    };

    db::invoices::insert_draft(tx, &invoice)?;
    db::invoices::replace_lines(tx, invoice.id, &invoice.lines)?;
    Ok(invoice)
}

/// Applies a patch to a draft. Refused with [`Error::InvoiceLocked`] once the
/// invoice is issued.
pub fn update_draft(
    db: &mut Database,
    actor: Actor,
    id: Uuid,
    mut patch: DraftPatch,
    today: NaiveDate,
) -> Result<Invoice> {
    db.write(|tx| {
        let mut invoice = load_draft(tx, id)?;
        invoice.issue_date = patch.new_issue_date(invoice.issue_date);
        let mode = db::profile::vat_mode_on(tx, invoice.issue_date.unwrap_or(today))?;
        // Rates left from a time as a VAT payer go away here instead of
        // blocking the save; the form may still send them back.
        let stale_vat = drop_stale_vat(&mut invoice, mode)?;
        if stale_vat {
            for line in patch.lines.iter_mut().flatten() {
                line.vat_rate = None;
            }
        }
        check(validation::check_patch(&patch, mode))?;
        let contact_id = patch.new_contact_id(invoice.contact_id);
        if contact_id != invoice.contact_id {
            // A newly picked customer brings its own rules unless the patch
            // sets them, as `create_draft` does for a draft made with one. A
            // customer without due days leaves the draft's as they are.
            let contact = load_contact(tx, contact_id)?.map(|c| c.data);
            if let Some(days) = contact.as_ref().and_then(|c| c.default_due_days) {
                invoice.due_days = days;
            }
            invoice.due_from_delivery = contact.is_some_and(|c| c.due_from_delivery);
            invoice.contact_id = contact_id;
        }

        invoice.taxable_supply_date = patch.new_taxable_supply_date(invoice.taxable_supply_date);
        if let Some(days) = patch.due_days {
            invoice.due_days = days;
        } else if patch.resets_due_days() {
            invoice.due_days = default_due_days(tx, contact_id)?;
        }
        if let Some(currency) = patch.currency {
            invoice.currency = currency;
        }
        if let Some(language) = patch.language {
            invoice.language = language;
        }
        if let Some(note) = &patch.note {
            invoice.note = note.trim().to_owned();
        }
        if let Some(flag) = patch.due_from_delivery {
            invoice.due_from_delivery = flag;
        }
        if let Some(email_note) = &patch.email_note {
            invoice.email_note = email_note.trim().to_owned();
        }
        if let Some(lines) = &patch.lines {
            invoice.lines = build_lines(lines)?;
            invoice.totals = compute_totals(&invoice.lines)?;
            db::invoices::replace_lines(tx, id, &invoice.lines)?;
        } else if stale_vat {
            db::invoices::replace_lines(tx, id, &invoice.lines)?;
        }
        check(validation::check_plausible_dates(
            invoice.issue_date,
            invoice.taxable_supply_date,
        ))?;
        invoice.revision += 1;
        invoice.updated_at = db::sql_now();

        if !db::invoices::update_draft(tx, &invoice)? {
            return Err(Error::InvoiceLocked(id.to_string()));
        }
        db::audit::record(
            tx,
            actor,
            "invoice",
            &id.to_string(),
            "update_draft",
            &patch,
        )?;
        Ok(invoice)
    })
}

/// Copies any invoice (draft or issued) into a new draft with the same
/// contact, lines, due days, currency, language and note (F5). Dates are left
/// open so the new draft is issued with the day it is issued.
pub fn duplicate(db: &mut Database, actor: Actor, id: Uuid, today: NaiveDate) -> Result<Invoice> {
    db.write(|tx| {
        let source = db::invoices::get(tx, id)?.ok_or_else(|| Error::not_found("invoice", id))?;
        // A payer's invoice copied after a switch to non-payer: the copy is
        // a new invoice under today's mode, which may not hold VAT.
        let charges_vat = db::profile::vat_mode_on(tx, today)?.charges_vat();
        let input = DraftInput {
            contact_id: source.contact_id,
            issue_date: None,
            taxable_supply_date: None,
            due_days: Some(source.due_days),
            currency: Some(source.currency),
            language: Some(source.language),
            note: source.note.clone(),
            due_from_delivery: Some(source.due_from_delivery),
            // Travel details and the like belong to one invoice only.
            email_note: String::new(),
            lines: source
                .lines
                .iter()
                .map(|line| LineInput {
                    vat_rate: line.vat_rate.filter(|_| charges_vat),
                    ..line_input(line)
                })
                .collect(),
        };
        let copy = create_draft_in(tx, actor, &input, today)?;
        // Tags describe what the work is for, which a copy shares.
        let tag_ids: Vec<i64> = db::tags::for_invoice(tx, id)?
            .iter()
            .map(|tag| tag.id)
            .collect();
        db::tags::replace_for_invoice(tx, copy.id, &tag_ids)?;
        db::audit::record(
            tx,
            actor,
            "invoice",
            &copy.id.to_string(),
            "duplicate",
            &json!({ "source": id, "tag_ids": tag_ids }),
        )?;
        Ok(copy)
    })
}

/// Deletes a draft. Issued invoices are never deleted (the database refuses
/// too). Refused while an approval request for the draft is open.
pub fn delete_draft(db: &mut Database, actor: Actor, id: Uuid) -> Result<()> {
    require_gui(actor, "delete_draft")?;
    db.write(|tx| {
        load_draft(tx, id)?;
        for kind in PendingActionKind::ALL {
            if db::pending::find_open(tx, id, *kind)?.is_some() {
                return Err(Error::Conflict("pending_action_open"));
            }
        }
        if !db::invoices::delete_draft(tx, id)? {
            return Err(Error::InvoiceLocked(id.to_string()));
        }
        db::audit::record(
            tx,
            actor,
            "invoice",
            &id.to_string(),
            "delete_draft",
            &json!({}),
        )
    })
}

/// Marks an issued invoice as paid on `paid_on` (F14, by hand): the day the
/// money was credited to the account. It may precede the issue date (an
/// advance payment) but not lie after `today`. If the bank brought a part
/// already, only the rest counts as received on `paid_on`
/// ([`crate::domain::received`]).
pub fn mark_paid(
    db: &mut Database,
    actor: Actor,
    id: Uuid,
    paid_on: NaiveDate,
    today: NaiveDate,
) -> Result<Invoice> {
    require_gui(actor, "mark_paid")?;
    db.write(|tx| {
        mark_paid_in(
            tx,
            actor,
            id,
            paid_on,
            today,
            &json!({ "paid_on": paid_on }),
        )?;
        db::invoices::get(tx, id)?.ok_or_else(|| Error::not_found("invoice", id))
    })
}

/// The payment step inside an open write transaction, with its audit entry
/// (`diff` says where the payment came from). The caller has checked that the
/// actor is the desktop app.
pub(crate) fn mark_paid_in(
    tx: &Connection,
    actor: Actor,
    id: Uuid,
    paid_on: NaiveDate,
    today: NaiveDate,
    diff: &serde_json::Value,
) -> Result<()> {
    check_received_on(paid_on, today)?;
    if !db::invoices::mark_paid(tx, id, paid_on)? {
        return Err(not_payable(tx, id)?);
    }
    db::audit::record(tx, actor, "invoice", &id.to_string(), "mark_paid", diff)
}

/// Like [`mark_paid_in`] for a payment that does not cover what is owed: the
/// invoice stays open and gets no payment date. The amount is not written
/// here; it is the linked movement's.
pub(crate) fn mark_partially_paid_in(
    tx: &Connection,
    actor: Actor,
    id: Uuid,
    received_on: NaiveDate,
    today: NaiveDate,
    diff: &serde_json::Value,
) -> Result<()> {
    check_received_on(received_on, today)?;
    if !db::invoices::mark_partially_paid(tx, id)? {
        return Err(not_payable(tx, id)?);
    }
    db::audit::record(tx, actor, "invoice", &id.to_string(), "part_payment", diff)
}

/// A payment cannot be in the future. Being paid cannot be undone, and such
/// an invoice would be missing from the unpaid ones and from the income of the
/// year it was really paid in.
fn check_received_on(day: NaiveDate, today: NaiveDate) -> Result<()> {
    if day > today {
        return Err(Error::Validation(vec![Issue::new(
            IssueCode::DateOrder,
            "paid_on",
        )]));
    }
    Ok(())
}

/// Why no row changed: there is no such invoice, or it takes no payment.
fn not_payable(tx: &Connection, id: Uuid) -> Result<Error> {
    Ok(match db::invoices::get(tx, id)? {
        None => Error::not_found("invoice", id),
        Some(_) => Error::Conflict("invoice_not_payable"),
    })
}

/// Records the day an issued invoice was delivered to the customer (sent to
/// their invoicing e-mail). For a customer that counts the due days from
/// delivery this moves the day Splatno expects the payment
/// ([`Invoice::payment_due`]); the printed due date stays as issued. May be
/// corrected later. Not for the MCP server: it changes when an invoice
/// counts as overdue.
pub fn mark_delivered(
    db: &mut Database,
    actor: Actor,
    id: Uuid,
    delivered_on: NaiveDate,
    today: NaiveDate,
) -> Result<Invoice> {
    require_not_mcp(actor, "mark_delivered")?;
    // A delivery cannot be in the future: a typo such as 2072 would push
    // the payment due date out of every overdue list.
    if delivered_on > today {
        return Err(Error::Validation(vec![Issue::new(
            IssueCode::DateOrder,
            "delivered_on",
        )]));
    }
    db.write(|tx| {
        let invoice = db::invoices::get(tx, id)?.ok_or_else(|| Error::not_found("invoice", id))?;
        if invoice.is_draft() {
            return Err(Error::Conflict("invoice_not_issued"));
        }
        if invoice
            .issue_date
            .is_some_and(|issued| delivered_on < issued)
        {
            return Err(Error::Validation(vec![Issue::new(
                IssueCode::DateOrder,
                "delivered_on",
            )]));
        }
        if !db::invoices::mark_delivered(tx, id, delivered_on)? {
            return Err(Error::Conflict("invoice_not_deliverable"));
        }
        db::audit::record(
            tx,
            actor,
            "invoice",
            &id.to_string(),
            "mark_delivered",
            &json!({ "delivered_on": delivered_on }),
        )?;
        db::invoices::get(tx, id)?.ok_or_else(|| Error::not_found("invoice", id))
    })
}

/// Finds an invoice by its id or, failing that, by its number (as typed by a
/// user: `20260001` or a UUID).
pub fn find(db: &Database, reference: &str) -> Result<Invoice> {
    let reference = reference.trim();
    let found = match reference.parse::<Uuid>() {
        Ok(id) => db::invoices::get(db.conn(), id)?,
        Err(_) => db::invoices::get_by_number(db.conn(), reference)?,
    };
    found.ok_or_else(|| Error::not_found("invoice", reference))
}

// --- helpers shared with issuing --------------------------------------------

/// Loads an invoice and fails unless it is a draft.
pub(crate) fn load_draft(conn: &Connection, id: Uuid) -> Result<Invoice> {
    let invoice = db::invoices::get(conn, id)?.ok_or_else(|| Error::not_found("invoice", id))?;
    if !invoice.is_draft() {
        let label = invoice.number.clone().unwrap_or_else(|| id.to_string());
        return Err(Error::InvoiceLocked(label));
    }
    Ok(invoice)
}

fn load_contact(
    conn: &Connection,
    id: Option<i64>,
) -> Result<Option<crate::domain::contact::Contact>> {
    match id {
        None => Ok(None),
        Some(id) => db::contacts::get(conn, id)?
            .map(Some)
            .ok_or_else(|| Error::not_found("contact", id)),
    }
}

/// The due days of a draft that sets none: the contact's, then the profile's.
fn default_due_days(conn: &Connection, contact_id: Option<i64>) -> Result<u32> {
    if let Some(days) = load_contact(conn, contact_id)?.and_then(|c| c.data.default_due_days) {
        return Ok(days);
    }
    Ok(db::profile::get(conn)?.unwrap_or_default().default_due_days)
}

fn build_lines(inputs: &[LineInput]) -> Result<Vec<InvoiceLine>> {
    totals::build_lines(inputs).ok_or_else(lines_out_of_range)
}

pub(crate) fn compute_totals(lines: &[InvoiceLine]) -> Result<StoredTotals> {
    totals::compute(lines)
        .map(|t| t.stored)
        .ok_or_else(lines_out_of_range)
}

fn lines_out_of_range() -> Error {
    Error::Validation(vec![Issue::new(IssueCode::OutOfRange, "lines")])
}

pub(crate) fn line_input(line: &InvoiceLine) -> LineInput {
    LineInput {
        description: line.description.clone(),
        quantity: line.quantity,
        unit: line.unit.clone(),
        unit_price: line.unit_price,
        vat_rate: line.vat_rate,
    }
}
