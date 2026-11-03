//! Issuing an invoice (F4).
//!
//! One transaction validates the legal fields for the VAT mode, allocates the
//! number, snapshots supplier and customer, freezes dates and totals, and
//! writes the audit entry. If any step fails, nothing is stored and the
//! number is not used, so the series stays gap-free.

use chrono::{Datelike, NaiveDate};
use rusqlite::Connection;
use serde_json::json;
use uuid::Uuid;

use crate::db::{self, Database};
use crate::domain::actor::Actor;
use crate::domain::invoice::{
    BankAccountSnapshot, CustomerSnapshot, Invoice, InvoiceStatus, IssueDates, SupplierSnapshot,
};
use crate::domain::numbering::variable_symbol;
use crate::domain::validation::{self, IssueContext};
use crate::error::{Error, Issue, IssueCode, Result, check};
use crate::service::invoices::{compute_totals, load_draft};
use crate::service::require_gui;

/// Number series used for regular invoices.
const INVOICE_SERIES: &str = "invoice";

/// Issues a draft. Only the desktop app may do this.
pub fn issue_invoice(
    db: &mut Database,
    actor: Actor,
    id: Uuid,
    today: NaiveDate,
) -> Result<Invoice> {
    require_gui(actor, "issue_invoice")?;
    db.write(|tx| issue_in_transaction(tx, actor, id, today))
}

/// The issue steps, for callers that already hold a write transaction (such
/// as approving a pending request).
pub(crate) fn issue_in_transaction(
    tx: &Connection,
    actor: Actor,
    id: Uuid,
    today: NaiveDate,
) -> Result<Invoice> {
    let mut invoice = load_draft(tx, id)?;
    let dates = IssueDates::resolve(&invoice, today)
        .ok_or_else(|| Error::Validation(vec![Issue::new(IssueCode::OutOfRange, "due_days")]))?;

    // Gather everything the legal check looks at.
    let mode = db::profile::vat_mode_on(tx, dates.issue)?;
    let profile = db::profile::get(tx)?;
    let bank_account = db::profile::default_bank_account(tx, invoice.currency)?;
    let contact = match invoice.contact_id {
        Some(contact_id) => db::contacts::get(tx, contact_id)?,
        None => None,
    };
    let ctx = IssueContext {
        mode,
        profile: profile.as_ref(),
        bank_account: bank_account.as_ref(),
        customer: contact.as_ref().map(|c| &c.data),
        invoice: &invoice,
        dates,
    };
    check(validation::check_issue(&ctx))?;
    let prints_dic = mode.prints_supplier_dic(validation::customer_is_domestic(&ctx));
    // check_issue reports a missing profile, contact or account as issues, so
    // these are present here; the `else` branch only satisfies the compiler.
    let (Some(profile), Some(bank_account), Some(contact)) = (profile, bank_account, contact)
    else {
        return Err(Error::Validation(vec![Issue::new(
            IssueCode::Required,
            "supplier",
        )]));
    };

    let number = db::numbering::allocate(
        tx,
        INVOICE_SERIES,
        dates.issue.year(),
        &profile.number_pattern,
    )?;

    invoice.variable_symbol = Some(variable_symbol(&number));
    invoice.number = Some(number);
    invoice.status = InvoiceStatus::Issued;
    invoice.issue_date = Some(dates.issue);
    invoice.taxable_supply_date = Some(dates.taxable_supply);
    invoice.due_date = Some(dates.due);
    invoice.totals = compute_totals(&invoice.lines)?;
    invoice.supplier = Some(SupplierSnapshot {
        name: profile.name,
        address: profile.address,
        ico: profile.ico,
        dic: profile.dic.filter(|_| prints_dic),
        registration_note: profile.registration_note,
        vat_mode: mode,
        email: profile.email,
        phone: profile.phone,
        bank_account: BankAccountSnapshot {
            account_number: bank_account.account_number,
            bank_code: bank_account.bank_code,
            iban: bank_account.iban,
            currency: bank_account.currency,
        },
    });
    invoice.customer = Some(CustomerSnapshot {
        name: contact.data.name,
        address: contact.data.address,
        ico: contact.data.ico,
        dic: contact.data.dic,
        email: contact.data.email,
    });
    let now = db::sql_now();
    invoice.issued_at = Some(now);
    invoice.updated_at = now;

    // The PDF/A rendering step (Typst) goes here, inside this transaction, so
    // a failed render rolls the number back. It stores the bytes and hash in
    // `invoice_documents`.

    if !db::invoices::mark_issued(tx, &invoice)? {
        return Err(Error::InvoiceLocked(id.to_string()));
    }
    db::audit::record(
        tx,
        actor,
        "invoice",
        &id.to_string(),
        "issue",
        &json!({
            "number": invoice.number,
            "vat_mode": mode,
            "total_minor": invoice.totals.total,
            "revision": invoice.revision,
        }),
    )?;
    Ok(invoice)
}
