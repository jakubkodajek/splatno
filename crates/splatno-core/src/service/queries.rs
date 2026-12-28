//! Read models for front ends: everything a screen shows, assembled in one
//! read transaction so the parts agree. Front ends call these instead of the
//! `db` layer, so the GUI, the CLI and the MCP server read the same way.

use chrono::NaiveDate;
use serde::Serialize;
use uuid::Uuid;

use crate::db::{self, Database, invoices::InvoiceFilter};
use crate::domain::actor::Actor;
use crate::domain::contact::Contact;
use crate::domain::invoice::{Invoice, InvoiceStatus};
use crate::domain::pending::{PendingAction, PendingState};
use crate::domain::profile::{BankAccount, Profile, VatModeChange};
use crate::domain::received::{Billed, Received};
use crate::domain::tag::Tag;
use crate::error::{Error, Result};
use crate::money::{Amount, Currency};
use crate::service::approvals;
use crate::service::issuing::drop_stale_vat;

/// One row of an invoice list.
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub struct InvoiceSummary {
    pub id: Uuid,
    pub number: Option<String>,
    pub status: InvoiceStatus,
    pub overdue: bool,
    /// The printed name for issued invoices, the current contact's name for
    /// drafts, empty when a draft has no contact yet.
    pub customer_name: String,
    pub issue_date: Option<NaiveDate>,
    /// When the payment is due ([`Invoice::payment_due`]); for a customer
    /// that counts from delivery this can be later than the printed date.
    pub due_date: Option<NaiveDate>,
    pub paid_at: Option<NaiveDate>,
    pub total: Amount,
    /// Money received so far ([`crate::domain::received`]).
    pub received: Amount,
    /// What is still owed; zero for drafts and cancelled invoices.
    pub outstanding: Amount,
    /// The bank took a linked payment back and money is owed. The status can
    /// still be "paid", because it only moves forward.
    pub payment_reversed: bool,
    pub currency: Currency,
    pub created_by: Actor,
    /// The invoice's tags, by name.
    pub tags: Vec<Tag>,
}

/// Invoices matching `filter`, newest first, one page.
pub fn invoice_summaries(
    db: &mut Database,
    filter: &InvoiceFilter,
    today: NaiveDate,
) -> Result<Vec<InvoiceSummary>> {
    db.read(|tx| {
        let payments = db::bank::linked_payments(tx)?;
        db::invoices::list(tx, filter)?
            .into_iter()
            .map(|mut invoice| {
                // As in `detail_in`; a list row has no lines to recompute.
                if invoice.is_draft() && invoice.totals.vat != Amount::ZERO {
                    let on = invoice.issue_date.unwrap_or(today);
                    if !db::profile::vat_mode_on(tx, on)?.charges_vat() {
                        invoice.totals.total = invoice.totals.base;
                    }
                }
                let customer_name = match (&invoice.customer, invoice.contact_id) {
                    (Some(customer), _) => customer.name.clone(),
                    (None, Some(id)) => db::contacts::get(tx, id)?
                        .map(|c| c.data.name)
                        .unwrap_or_default(),
                    (None, None) => String::new(),
                };
                let received = payments.received(invoice.id, Billed::from(&invoice));
                Ok(InvoiceSummary {
                    received: received.total(),
                    outstanding: received.outstanding,
                    payment_reversed: received.payment_reversed,
                    overdue: invoice.is_overdue(today),
                    due_date: invoice.payment_due(),
                    id: invoice.id,
                    number: invoice.number,
                    status: invoice.status,
                    customer_name,
                    issue_date: invoice.issue_date,
                    paid_at: invoice.paid_at,
                    total: invoice.totals.total,
                    currency: invoice.currency,
                    created_by: invoice.created_by,
                    tags: db::tags::for_invoice(tx, invoice.id)?,
                })
            })
            .collect()
    })
}

/// One invoice with what an editor or detail view needs around it.
#[derive(Debug, Clone, PartialEq, Serialize)]
pub struct InvoiceDetail {
    pub invoice: Invoice,
    /// The current contact (for drafts this is what will be printed).
    pub contact: Option<Contact>,
    pub requests: Vec<PendingAction>,
    pub overdue: bool,
    /// [`Invoice::payment_due`]: the day the payment is expected.
    pub payment_due: Option<NaiveDate>,
    /// Whether lines carry a VAT rate in the VAT mode that applies on the
    /// invoice's issue date (or `today` for an undated draft).
    pub charges_vat: bool,
    /// As in [`InvoiceSummary`].
    pub received: Amount,
    pub outstanding: Amount,
    pub payment_reversed: bool,
    /// The invoice's tags, by name. Never printed.
    pub tags: Vec<Tag>,
}

pub fn invoice_detail(db: &mut Database, id: Uuid, today: NaiveDate) -> Result<InvoiceDetail> {
    db.read(|tx| detail_in(tx, id, today))
}

fn detail_in(conn: &rusqlite::Connection, id: Uuid, today: NaiveDate) -> Result<InvoiceDetail> {
    let mut invoice =
        db::invoices::get(conn, id)?.ok_or_else(|| Error::not_found("invoice", id))?;
    let contact = match invoice.contact_id {
        Some(contact_id) => db::contacts::get(conn, contact_id)?,
        None => None,
    };
    let mode = match &invoice.supplier {
        Some(supplier) => supplier.vat_mode,
        None => db::profile::vat_mode_on(conn, invoice.issue_date.unwrap_or(today))?,
    };
    drop_stale_vat(&mut invoice, mode)?;
    // Nothing is paid on a draft, and the approvals list has only drafts.
    let received = if invoice.is_draft() {
        Received::default()
    } else {
        db::bank::linked_payments(conn)?.received(id, Billed::from(&invoice))
    };
    Ok(InvoiceDetail {
        received: received.total(),
        outstanding: received.outstanding,
        payment_reversed: received.payment_reversed,
        overdue: invoice.is_overdue(today),
        payment_due: invoice.payment_due(),
        requests: db::pending::for_invoice(conn, id)?,
        charges_vat: mode.charges_vat(),
        tags: db::tags::for_invoice(conn, id)?,
        contact,
        invoice,
    })
}

/// An open request with everything that will end up on the issued invoice.
#[derive(Debug, Clone, PartialEq, Serialize)]
pub struct ApprovalItem {
    pub request: PendingAction,
    pub detail: InvoiceDetail,
    pub profile: Option<Profile>,
    pub bank_account: Option<BankAccount>,
    /// False when the draft or anything it prints changed after the request;
    /// approving is then refused with `draft_changed_since_request`.
    pub is_current: bool,
}

/// Every request that waits for a decision, oldest first.
pub fn pending_approvals(db: &mut Database, today: NaiveDate) -> Result<Vec<ApprovalItem>> {
    db.read(|tx| {
        let profile = db::profile::get(tx)?;
        db::pending::list(tx, PendingState::Pending)?
            .into_iter()
            .map(|request| {
                let detail = detail_in(tx, request.invoice_id, today)?;
                Ok(ApprovalItem {
                    is_current: approvals::is_current(tx, &request, today)?,
                    bank_account: db::profile::default_bank_account(tx, detail.invoice.currency)?,
                    profile: profile.clone(),
                    detail,
                    request,
                })
            })
            .collect()
    })
}

/// Contacts whose name contains `query` or whose IČO starts with it.
pub fn search_contacts(db: &mut Database, query: &str, limit: u32) -> Result<Vec<Contact>> {
    db::contacts::search(db.conn(), query, limit)
}

pub fn contact(db: &mut Database, id: i64) -> Result<Contact> {
    db::contacts::get(db.conn(), id)?.ok_or_else(|| Error::not_found("contact", id))
}

/// The settings screen: profile (or defaults), accounts and VAT history.
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub struct Settings {
    pub profile: Profile,
    pub profile_saved: bool,
    pub bank_accounts: Vec<BankAccount>,
    pub vat_history: Vec<VatModeChange>,
}

pub fn settings(db: &mut Database) -> Result<Settings> {
    db.read(|tx| {
        let saved = db::profile::get(tx)?;
        Ok(Settings {
            profile_saved: saved.is_some(),
            profile: saved.unwrap_or_default(),
            bank_accounts: db::profile::bank_accounts(tx)?,
            vat_history: db::profile::vat_mode_history(tx)?,
        })
    })
}
