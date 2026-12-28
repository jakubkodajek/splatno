//! Pending actions: requests from AI clients that the user approves in the
//! desktop app.
//!
//! A request pins a fingerprint of everything the issued invoice would print.
//! Approval recomputes it in the same transaction and refuses if anything
//! moved, including data outside the draft row such as the customer contact,
//! which an AI client may edit. The user therefore approves exactly what was
//! requested.

use chrono::NaiveDate;
use rusqlite::Connection;
use serde::Serialize;
use serde_json::json;
use sha2::{Digest, Sha256};
use uuid::Uuid;

use crate::db::{self, Database};
use crate::domain::actor::Actor;
use crate::domain::invoice::{CustomerSnapshot, Invoice, InvoiceLine};
use crate::domain::language::Language;
use crate::domain::pending::{PendingAction, PendingActionKind, PendingState};
use crate::domain::profile::{BankAccount, Profile};
use crate::domain::text;
use crate::domain::validation;
use crate::domain::vat::VatMode;
use crate::error::{Error, Issue, IssueCode, Result, check};
use crate::money::Currency;
use crate::service::invoices::load_draft;
use crate::service::issuing::{check_qr_amount, drop_stale_vat, issue_in_transaction};
use crate::service::require_gui;

/// Reason stored on a request replaced by a newer one for a changed draft.
pub const SUPERSEDED_REASON: &str = "superseded_by_newer_request";
/// Reason stored on a request whose draft the user issued from the editor.
pub const ISSUED_DIRECTLY_REASON: &str = "superseded_by_direct_issue";

/// Asks for a draft to be issued. Any actor may ask.
///
/// Repeating the request for an unchanged draft returns the open request. If
/// the draft or anything it prints changed since the open request, that
/// request is rejected as superseded and a new one is created. A draft without
/// lines and a date, a text or a total that could never be issued are refused now,
/// while the client that wrote them can still fix them; other missing data
/// waits for the approval.
pub fn request_issue(
    db: &mut Database,
    actor: Actor,
    invoice_id: Uuid,
    today: NaiveDate,
) -> Result<PendingAction> {
    db.write(|tx| {
        let invoice = load_draft(tx, invoice_id)?;
        check_requested(tx, &invoice, today)?;
        let fingerprint = issue_fingerprint(tx, &invoice, today)?;
        if let Some(open) = db::pending::find_open(tx, invoice_id, PendingActionKind::Issue)? {
            if open.draft_revision == invoice.revision && open.draft_sha256 == fingerprint {
                return Ok(open);
            }
            supersede_open(tx, actor, invoice_id, SUPERSEDED_REASON)?;
        }
        let action = PendingAction {
            id: Uuid::new_v4(),
            action: PendingActionKind::Issue,
            invoice_id,
            payload: json!({}),
            draft_revision: invoice.revision,
            draft_sha256: fingerprint,
            requested_by: actor,
            created_at: db::sql_now(),
            state: PendingState::Pending,
            decided_at: None,
            decision_reason: None,
        };
        db::pending::insert(tx, &action)?;
        db::audit::record(
            tx,
            actor,
            "pending_action",
            &action.id.to_string(),
            "request_issue",
            &json!({
                "invoice_id": invoice_id,
                "draft_revision": action.draft_revision,
                "draft_sha256": action.draft_sha256,
            }),
        )?;
        Ok(action)
    })
}

fn check_requested(conn: &Connection, invoice: &Invoice, today: NaiveDate) -> Result<()> {
    let issue_date = invoice.issue_date.unwrap_or(today);
    let supply_date = invoice.taxable_supply_date.unwrap_or(issue_date);
    let mut issues = validation::check_plausible_dates(Some(issue_date), Some(supply_date));
    let contact = match invoice.contact_id {
        Some(id) => db::contacts::get(conn, id)?,
        None => None,
    };
    issues.extend(validation::check_printed_text(
        db::profile::get(conn)?.as_ref(),
        contact.as_ref().map(|c| &c.data),
        invoice,
    ));
    if invoice.lines.is_empty() {
        issues.push(Issue::new(IssueCode::Required, "lines"));
    }
    // A request nobody could approve; the draft may still change. Issuing
    // drops stale VAT first, so its total is the one that counts.
    let mut issued = invoice.clone();
    drop_stale_vat(&mut issued, db::profile::vat_mode_on(conn, issue_date)?)?;
    issues.extend(check_qr_amount(&issued));
    check(issues)
}

/// Closes the open requests for an invoice that something else has settled,
/// inside the caller's write transaction, with an audit entry each.
pub(crate) fn supersede_open(
    tx: &Connection,
    actor: Actor,
    invoice_id: Uuid,
    reason: &str,
) -> Result<()> {
    for kind in PendingActionKind::ALL {
        let Some(open) = db::pending::find_open(tx, invoice_id, *kind)? else {
            continue;
        };
        db::pending::decide(tx, open.id, PendingState::Rejected, Some(reason))?;
        db::audit::record(
            tx,
            actor,
            "pending_action",
            &open.id.to_string(),
            "supersede",
            &json!({ "reason": reason }),
        )?;
    }
    Ok(())
}

/// Approves a request and performs it in the same transaction. Desktop only.
///
/// Refused with `draft_changed_since_request` if the draft, its customer, the
/// supplier profile, the bank account or the VAT mode changed after the
/// request, so the user never approves something other than what was asked
/// for.
pub fn approve(
    db: &mut Database,
    actor: Actor,
    id: Uuid,
    today: NaiveDate,
) -> Result<PendingAction> {
    require_gui(actor, "approve")?;
    db.write(|tx| {
        let action = load_open(tx, id)?;
        match action.action {
            PendingActionKind::Issue => {
                let invoice = load_draft(tx, action.invoice_id)?;
                let unchanged = invoice.revision == action.draft_revision
                    && issue_fingerprint(tx, &invoice, today)? == action.draft_sha256;
                if !unchanged {
                    return Err(Error::Conflict("draft_changed_since_request"));
                }
                issue_in_transaction(tx, actor, action.invoice_id, today)?;
            }
            // Sending (F10) and cancelling (F6) arrive in v1.
            PendingActionKind::Send | PendingActionKind::Cancel => {
                return Err(Error::Conflict("action_not_supported_yet"));
            }
        }
        db::pending::decide(tx, id, PendingState::Approved, None)?;
        db::audit::record(
            tx,
            actor,
            "pending_action",
            &id.to_string(),
            "approve",
            &json!({}),
        )?;
        db::pending::get(tx, id)?.ok_or_else(|| Error::not_found("pending_action", id))
    })
}

/// Rejects a request with a reason the AI client can read back. Desktop only.
pub fn reject(db: &mut Database, actor: Actor, id: Uuid, reason: &str) -> Result<PendingAction> {
    require_gui(actor, "reject")?;
    if let Some(code) = text::check(reason, text::MAX_LONG_CHARS, true) {
        return Err(Error::Validation(vec![Issue::new(code, "reason")]));
    }
    db.write(|tx| {
        load_open(tx, id)?;
        db::pending::decide(tx, id, PendingState::Rejected, Some(reason.trim()))?;
        db::audit::record(
            tx,
            actor,
            "pending_action",
            &id.to_string(),
            "reject",
            &json!({ "reason": reason.trim() }),
        )?;
        db::pending::get(tx, id)?.ok_or_else(|| Error::not_found("pending_action", id))
    })
}

fn load_open(conn: &Connection, id: Uuid) -> Result<PendingAction> {
    let action =
        db::pending::get(conn, id)?.ok_or_else(|| Error::not_found("pending_action", id))?;
    if action.state != PendingState::Pending {
        return Err(Error::Conflict("pending_action_decided"));
    }
    Ok(action)
}

/// Everything that ends up printed on the issued invoice. Field order is
/// fixed by the struct, so the JSON is canonical for a given build.
#[derive(Serialize)]
struct IssueInputs<'a> {
    // Draft row.
    contact_id: Option<i64>,
    issue_date: Option<NaiveDate>,
    taxable_supply_date: Option<NaiveDate>,
    due_days: u32,
    currency: Currency,
    exchange_rate: Option<rust_decimal::Decimal>,
    language: Language,
    note: &'a str,
    lines: &'a [InvoiceLine],
    // Data the issue snapshots from other tables.
    customer: Option<CustomerSnapshot>,
    supplier: Option<Profile>,
    bank_account: Option<BankAccount>,
    vat_mode: VatMode,
    /// SHA-256 of the customer's invoice design: a design prints a logo and
    /// texts. Left out for the built-in look, so requests made before
    /// designs existed keep their fingerprint.
    #[serde(skip_serializing_if = "Option::is_none")]
    design_sha256: Option<String>,
}

/// Whether approving `action` now would issue exactly what was requested:
/// same draft revision and same fingerprint of customer, supplier, account,
/// VAT mode and invoice design. The desktop app uses it to warn before the user clicks
/// Approve; [`approve`] checks the same thing itself.
pub fn is_current(conn: &Connection, action: &PendingAction, today: NaiveDate) -> Result<bool> {
    let Some(invoice) = db::invoices::get(conn, action.invoice_id)? else {
        return Ok(false);
    };
    if !invoice.is_draft() || invoice.revision != action.draft_revision {
        return Ok(false);
    }
    Ok(issue_fingerprint(conn, &invoice, today)? == action.draft_sha256)
}

/// SHA-256 (lowercase hex) of [`IssueInputs`] for `invoice` as of now.
fn issue_fingerprint(conn: &Connection, invoice: &Invoice, today: NaiveDate) -> Result<String> {
    let customer = match invoice.contact_id {
        Some(id) => db::contacts::get(conn, id)?.map(|c| CustomerSnapshot {
            name: c.data.name,
            address: c.data.address,
            ico: c.data.ico,
            dic: c.data.dic,
            email: c.data.email,
        }),
        None => None,
    };
    let inputs = IssueInputs {
        contact_id: invoice.contact_id,
        issue_date: invoice.issue_date,
        taxable_supply_date: invoice.taxable_supply_date,
        due_days: invoice.due_days,
        currency: invoice.currency,
        exchange_rate: invoice.exchange_rate,
        language: invoice.language,
        note: &invoice.note,
        lines: &invoice.lines,
        customer,
        supplier: db::profile::get(conn)?,
        bank_account: db::profile::default_bank_account(conn, invoice.currency)?,
        vat_mode: db::profile::vat_mode_on(conn, invoice.issue_date.unwrap_or(today))?,
        design_sha256: match db::designs::for_contact(conn, invoice.contact_id)? {
            (Some(_), design) => Some(design.sha256()),
            (None, _) => None,
        },
    };
    let digest = Sha256::digest(serde_json::to_vec(&inputs)?);
    Ok(digest.iter().map(|byte| format!("{byte:02x}")).collect())
}
