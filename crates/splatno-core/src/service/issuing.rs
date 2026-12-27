//! Issuing an invoice (F4).
//!
//! One transaction validates the legal fields for the VAT mode, allocates the
//! number, snapshots supplier and customer, freezes dates and totals, records
//! the customer's invoice design, renders the PDF/A with QR Platba, stores it with its SHA-256, and writes the audit
//! entry. If any step fails, nothing is stored and the
//! number is not used, so the series stays gap-free.

use chrono::{Datelike, NaiveDate};
use rusqlite::Connection;
use serde_json::json;
use uuid::Uuid;

use crate::db::documents::DocumentKind;
use crate::db::{self, Database};
use crate::domain::actor::Actor;
use crate::domain::contact::ContactData;
use crate::domain::design::Design;
use crate::domain::invoice::{
    BankAccountSnapshot, CustomerSnapshot, Invoice, InvoiceStatus, IssueDates, SupplierSnapshot,
};
use crate::domain::numbering::variable_symbol;
use crate::domain::profile::{BankAccount, Profile};
use crate::domain::validation::{self, IssueContext};
use crate::domain::vat::VatMode;
use crate::error::{Error, Issue, IssueCode, Result, check};
use crate::money::Currency;
use crate::output::pdf::{self, RenderKind};
use crate::output::spayd;
use crate::service::invoices::{compute_totals, load_draft};
use crate::service::{approvals, require_gui};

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
    db.write(|tx| {
        let invoice = issue_in_transaction(tx, actor, id, today)?;
        // The user decided without the approval screen, so an open request
        // has nothing left to ask for.
        approvals::supersede_open(tx, actor, id, approvals::ISSUED_DIRECTLY_REASON)?;
        Ok(invoice)
    })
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
    let vat_rates_dropped = drop_stale_vat(&mut invoice, mode)?;
    if vat_rates_dropped {
        db::invoices::replace_lines(tx, id, &invoice.lines)?;
    }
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
    let mut issues = validation::check_issue(&ctx);
    issues.extend(validation::check_plausible_dates(
        Some(dates.issue),
        Some(dates.taxable_supply),
    ));
    issues.extend(validation::check_printed_text(
        ctx.profile,
        ctx.customer,
        ctx.invoice,
    ));
    check(issues)?;
    check_qr_amount(&invoice).map_or(Ok(()), |issue| Err(Error::QrPlatba(issue)))?;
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

    // The look is the customer's design at the moment of issue; the invoice
    // remembers it (frozen by trigger invoices_freeze_design).
    let (design_id, design) = db::designs::for_contact(tx, invoice.contact_id)?;

    let number = db::numbering::allocate(
        tx,
        INVOICE_SERIES,
        dates.issue.year(),
        &profile.number_pattern,
    )?;

    invoice.variable_symbol = Some(variable_symbol(&number));
    invoice.number = Some(number);
    invoice.status = InvoiceStatus::Issued;
    fill_printed_fields(
        &mut invoice,
        dates,
        mode,
        prints_dic,
        profile,
        bank_account_snapshot(Some(bank_account)),
        contact.data,
    )?;
    let now = db::sql_now();
    invoice.issued_at = Some(now);
    invoice.updated_at = now;

    // Render inside the transaction: if Typst fails, the number, the status
    // change and the document all roll back together. The PDF can only be
    // stored once the row says "issued" (trigger invoice_documents_not_for_drafts).
    let pdf = pdf::render(&invoice, &design, RenderKind::Issued)?;

    db::designs::set_for_invoice(tx, id, design_id)?;
    if !db::invoices::mark_issued(tx, &invoice)? {
        return Err(Error::InvoiceLocked(id.to_string()));
    }
    let pdf_sha256 = db::documents::insert(tx, id, DocumentKind::Pdf, &pdf)?;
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
            "pdf_sha256": pdf_sha256,
            "design_id": design_id,
            "design_sha256": design_id.map(|_| design.sha256()),
            "vat_rates_dropped": vat_rates_dropped,
        }),
    )?;
    Ok(invoice)
}

/// A total the QR Platba code cannot carry. A CZK invoice is never issued
/// without its code (`output::pdf`), so the user has to hear about the total
/// and not about a failed rendering.
pub(crate) fn check_qr_amount(invoice: &Invoice) -> Option<Issue> {
    let too_large = invoice.currency == Currency::Czk && invoice.totals.total > spayd::MAX_AMOUNT;
    too_large.then(|| Issue::new(IssueCode::QrAmountTooLarge, "total"))
}

/// Removes the VAT rates from a draft written while the supplier was a VAT
/// payer, once the mode for its issue date charges no VAT: a non-payer must
/// not hold VAT, and the editor hides the rate column then. Prices excluding
/// VAT stay. Every place that shows, saves or issues a draft calls this, so
/// the user always sees the total that will be issued. Returns whether
/// anything changed; an issued invoice never does.
pub(crate) fn drop_stale_vat(invoice: &mut Invoice, mode: VatMode) -> Result<bool> {
    let stale = invoice.is_draft()
        && !mode.charges_vat()
        && invoice.lines.iter().any(|line| line.vat_rate.is_some());
    if stale {
        for line in &mut invoice.lines {
            line.vat_rate = None;
        }
        invoice.totals = compute_totals(&invoice.lines)?;
    }
    Ok(stale)
}

/// A draft with its printed fields filled from the current profile, contact
/// and bank account, as it would look if issued `today`, but without a
/// number. Nothing is stored and missing data prints as blanks, but text the
/// fonts cannot print is refused here as it is when issuing.
/// Used for the editor's live preview, with the design the customer uses now.
pub(crate) fn preview_in(
    conn: &Connection,
    id: Uuid,
    today: NaiveDate,
) -> Result<(Invoice, Design)> {
    let mut invoice = load_draft(conn, id)?;
    let dates = IssueDates::resolve(&invoice, today)
        .ok_or_else(|| Error::Validation(vec![Issue::new(IssueCode::OutOfRange, "due_days")]))?;
    let mode = db::profile::vat_mode_on(conn, dates.issue)?;
    drop_stale_vat(&mut invoice, mode)?;
    let profile = db::profile::get(conn)?.unwrap_or_default();
    let bank_account = db::profile::default_bank_account(conn, invoice.currency)?;
    let customer = match invoice.contact_id {
        Some(contact_id) => db::contacts::get(conn, contact_id)?.map(|c| c.data),
        None => None,
    };
    let prints_dic = mode.prints_supplier_dic(validation::is_domestic(customer.as_ref()));
    check(validation::check_printed_text(
        Some(&profile),
        customer.as_ref(),
        &invoice,
    ))?;
    let customer = customer.unwrap_or_default();
    fill_printed_fields(
        &mut invoice,
        dates,
        mode,
        prints_dic,
        profile,
        bank_account_snapshot(bank_account),
        customer,
    )?;
    let (_, design) = db::designs::for_contact(conn, invoice.contact_id)?;
    Ok((invoice, design))
}

/// Freezes dates, totals and both parties into the invoice.
fn fill_printed_fields(
    invoice: &mut Invoice,
    dates: IssueDates,
    mode: VatMode,
    prints_dic: bool,
    profile: Profile,
    bank_account: BankAccountSnapshot,
    customer: ContactData,
) -> Result<()> {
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
        bank_account,
    });
    invoice.customer = Some(CustomerSnapshot {
        name: customer.name,
        address: customer.address,
        ico: customer.ico,
        dic: customer.dic,
        email: customer.email,
    });
    Ok(())
}

/// The account as printed; blank when there is none (preview only, since
/// issuing requires one).
fn bank_account_snapshot(account: Option<BankAccount>) -> BankAccountSnapshot {
    match account {
        Some(account) => BankAccountSnapshot {
            account_number: account.account_number,
            bank_code: account.bank_code,
            iban: account.iban,
            currency: account.currency,
        },
        None => BankAccountSnapshot {
            account_number: String::new(),
            bank_code: String::new(),
            iban: None,
            currency: Currency::Czk,
        },
    }
}
