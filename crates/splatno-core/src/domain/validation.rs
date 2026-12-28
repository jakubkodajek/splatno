//! Rules an invoice must satisfy, by VAT mode.
//!
//! Two levels:
//!
//! - [`check_draft`] runs on every draft save. Drafts may be incomplete, but
//!   they may never hold something illegal for the VAT mode (a non-payer's
//!   draft cannot contain a VAT rate at all) or values out of range.
//! - [`check_issue`] runs before issuing and implements the legal-fields
//!   table of the spec, one block per row. Sources: iDoklad, "Faktura pro
//!   neplátce DPH"
//!   (<https://www.idoklad.cz/blog/faktura-pro-neplatce-dph-jak-ma-vypadat-a-na-co-si-dat-pozor>)
//!   and § 29 of the VAT act 235/2004 Sb.
//!   (<https://portal.pohoda.cz/dane-ucetnictvi-mzdy/dph/danovy-doklad/danovy-doklad-a-jeho-nalezitosti/>).

use chrono::{Datelike, Days, NaiveDate};
use rust_decimal::Decimal;

use crate::domain::contact::ContactData;
use crate::domain::glyphs;
use crate::domain::invoice::{
    DraftPatch, Invoice, InvoiceKind, InvoiceLine, IssueDates, LineInput, MAX_LINES,
};
use crate::domain::profile::{BankAccount, MAX_DUE_DAYS, Profile};
use crate::domain::tax_ids::{self, IcoCheck};
use crate::domain::text;
use crate::domain::vat::VatMode;
use crate::error::{Issue, IssueCode};
use crate::money::{Amount, Currency};

/// A VAT payer issues the tax document within 15 days of the taxable supply
/// (§ 28 odst. 8 of the VAT act).
pub const PAYER_ISSUE_DEADLINE_DAYS: u64 = 15;

/// Draft-level checks on the fields a draft input or patch sets.
pub fn check_draft(
    due_days: Option<u32>,
    note: Option<&str>,
    lines: Option<&[LineInput]>,
    mode: VatMode,
) -> Vec<Issue> {
    let mut issues = Vec::new();
    if due_days.is_some_and(|d| d > MAX_DUE_DAYS) {
        issues.push(Issue::new(IssueCode::OutOfRange, "due_days"));
    }
    if let Some(code) = note.and_then(|n| text::check_printed(n, text::MAX_LONG_CHARS, true)) {
        issues.push(Issue::new(code, "note"));
    }
    if let Some(lines) = lines {
        check_draft_lines(lines, mode, &mut issues);
    }
    issues
}

/// [`check_draft`] for a patch.
pub fn check_patch(patch: &DraftPatch, mode: VatMode) -> Vec<Issue> {
    let mut issues = check_draft(
        patch.due_days,
        patch.note.as_deref(),
        patch.lines.as_deref(),
        mode,
    );
    check_email_note(patch.email_note.as_deref(), &mut issues);
    issues
}

/// The e-mail note is not printed, but it is copied into a message to the
/// customer, so it gets the same filter as printed text.
pub fn check_email_note(email_note: Option<&str>, issues: &mut Vec<Issue>) {
    if let Some(code) = email_note.and_then(|n| text::check(n, text::MAX_LONG_CHARS, true)) {
        issues.push(Issue::new(code, "email_note"));
    }
}

fn check_draft_lines(lines: &[LineInput], mode: VatMode, issues: &mut Vec<Issue>) {
    if lines.len() > MAX_LINES {
        issues.push(Issue::new(IssueCode::OutOfRange, "lines"));
        return;
    }
    for (i, line) in lines.iter().enumerate() {
        if let Some(code) = text::check_printed(&line.description, text::MAX_LONG_CHARS, true) {
            issues.push(Issue::on_line(code, "lines.description", i));
        }
        if let Some(code) = text::check_printed(&line.unit, text::MAX_SHORT_CHARS, false) {
            issues.push(Issue::on_line(code, "lines.unit", i));
        }
        if !line.unit_price.is_within_limit() {
            issues.push(Issue::on_line(IssueCode::OutOfRange, "lines.unit_price", i));
        }
        let total = crate::money::line_total(line.quantity, line.unit_price);
        if !total.is_some_and(Amount::is_within_limit) {
            issues.push(Issue::on_line(IssueCode::OutOfRange, "lines.quantity", i));
        }
        // Non-payer: printing VAT would make the supplier liable to pay it,
        // so the field cannot be filled at all. Identified person: payer field
        // set, but no VAT charged.
        if line.vat_rate.is_some() && !mode.charges_vat() {
            issues.push(Issue::on_line(
                IssueCode::NotAllowedForVatMode,
                "lines.vat_rate",
                i,
            ));
        }
    }
}

/// Everything [`check_issue`] looks at.
#[derive(Debug, Clone, Copy)]
pub struct IssueContext<'a> {
    /// VAT mode valid on the issue date.
    pub mode: VatMode,
    pub profile: Option<&'a Profile>,
    /// Default account in the invoice currency.
    pub bank_account: Option<&'a BankAccount>,
    pub customer: Option<&'a ContactData>,
    pub invoice: &'a Invoice,
    pub dates: IssueDates,
}

/// All problems that block issuing. Empty means the invoice can be issued.
pub fn check_issue(ctx: &IssueContext<'_>) -> Vec<Issue> {
    let mut issues = Vec::new();
    check_supplier(ctx, &mut issues);
    check_customer(ctx, &mut issues);
    check_lines(&ctx.invoice.lines, ctx.mode, &mut issues);
    check_total(ctx.invoice, &mut issues);
    check_dates(ctx, &mut issues);
    check_payment(ctx, &mut issues);
    issues
}

fn check_supplier(ctx: &IssueContext<'_>, issues: &mut Vec<Issue>) {
    let Some(profile) = ctx.profile else {
        issues.push(Issue::new(IssueCode::Required, "supplier"));
        return;
    };
    // Row "Supplier name and registered address": mandatory in every mode.
    if !text::has_visible(&profile.name) {
        issues.push(Issue::new(IssueCode::Required, "supplier.name"));
    }
    if !profile.address.is_complete() {
        issues.push(Issue::new(IssueCode::Required, "supplier.address"));
    }
    // Row "Supplier IČO": mandatory for non-payers; Splatno always prints it.
    match profile.ico.as_deref().map(tax_ids::check_ico) {
        None => issues.push(Issue::new(IssueCode::Required, "supplier.ico")),
        Some(IcoCheck::BadFormat) => {
            issues.push(Issue::new(IssueCode::InvalidFormat, "supplier.ico"))
        }
        Some(IcoCheck::BadChecksum) => {
            issues.push(Issue::new(IssueCode::InvalidChecksum, "supplier.ico"));
        }
        Some(IcoCheck::Valid) => {}
    }
    // Row "Registration note": mandatory for non-payers; always printed.
    if profile.registration_note.trim().is_empty() {
        issues.push(Issue::new(
            IssueCode::Required,
            "supplier.registration_note",
        ));
    }
    // Row "Supplier DIČ": mandatory for payers (§ 29/1 b) and for identified
    // persons invoicing abroad; not printed on other domestic invoices.
    if ctx.mode.prints_supplier_dic(customer_is_domestic(ctx)) {
        match profile.dic.as_deref() {
            None => issues.push(Issue::new(IssueCode::Required, "supplier.dic")),
            Some(dic) if !tax_ids::is_valid_dic(dic) => {
                issues.push(Issue::new(IssueCode::InvalidFormat, "supplier.dic"));
            }
            Some(_) => {}
        }
    }
}

/// The customer counts as domestic unless its address says otherwise.
pub fn customer_is_domestic(ctx: &IssueContext<'_>) -> bool {
    is_domestic(ctx.customer)
}

/// Whether a customer counts as domestic (Czech address). No customer yet
/// counts as domestic.
pub fn is_domestic(customer: Option<&ContactData>) -> bool {
    customer.is_none_or(|c| c.address.country == "CZ")
}

fn check_customer(ctx: &IssueContext<'_>, issues: &mut Vec<Issue>) {
    // Row "Customer name and address": recommended for non-payers, mandatory
    // for payers (§ 29/1 c); Splatno requires it always.
    let Some(customer) = ctx.customer else {
        issues.push(Issue::new(IssueCode::Required, "customer"));
        return;
    };
    if !text::has_visible(&customer.name) {
        issues.push(Issue::new(IssueCode::Required, "customer.name"));
    }
    if !customer.address.is_complete() {
        issues.push(Issue::new(IssueCode::Required, "customer.address"));
    }
    // Row "Customer DIČ": optional; when present it must look right.
    if customer
        .dic
        .as_deref()
        .is_some_and(|d| !tax_ids::is_valid_dic(d))
    {
        issues.push(Issue::new(IssueCode::InvalidFormat, "customer.dic"));
    }
}

fn check_lines(lines: &[InvoiceLine], mode: VatMode, issues: &mut Vec<Issue>) {
    // Row "Description and quantity": mandatory for payers (§ 29/1 f);
    // Splatno requires it always.
    if lines.is_empty() {
        issues.push(Issue::new(IssueCode::Required, "lines"));
    }
    for (i, line) in lines.iter().enumerate() {
        if !text::has_visible(&line.description) {
            issues.push(Issue::on_line(IssueCode::Required, "lines.description", i));
        }
        if line.quantity == Decimal::ZERO {
            issues.push(Issue::on_line(IssueCode::Required, "lines.quantity", i));
        }
        // Row "Unit price excl. VAT, tax base, rate, VAT": payer only.
        match (mode.charges_vat(), line.vat_rate.is_some()) {
            (true, false) => issues.push(Issue::on_line(IssueCode::Required, "lines.vat_rate", i)),
            (false, true) => issues.push(Issue::on_line(
                IssueCode::NotAllowedForVatMode,
                "lines.vat_rate",
                i,
            )),
            _ => {}
        }
    }
}

/// Not in the legal table: an ordinary invoice asks for a payment, so its
/// total cannot be negative. Money goes back through a credit note (F6).
/// Negative lines (discounts) and a zero total are fine.
fn check_total(invoice: &Invoice, issues: &mut Vec<Issue>) {
    if invoice.kind == InvoiceKind::Invoice && invoice.totals.total < Amount::ZERO {
        issues.push(Issue::new(IssueCode::NegativeTotal, "total"));
    }
}

fn check_dates(ctx: &IssueContext<'_>, issues: &mut Vec<Issue>) {
    let dates = ctx.dates;
    // Row "Due date": always printed; it cannot precede the issue date.
    if dates.due < dates.issue {
        issues.push(Issue::new(IssueCode::DateOrder, "due_date"));
    }
    // Row "Date of taxable supply": stored on every issued invoice (it is
    // always resolved, defaulting to the issue date). The 15-day issue
    // deadline for payers (§ 28 odst. 8) is a warning, not a block; see
    // [`issue_deadline_passed`].
}

/// True when a VAT payer issues later than 15 days after the taxable supply
/// (§ 28 odst. 8). Front ends show it as a warning; it never blocks issuing.
pub fn issue_deadline_passed(mode: VatMode, dates: &IssueDates) -> bool {
    mode == VatMode::Payer
        && dates
            .taxable_supply
            .checked_add_days(Days::new(PAYER_ISSUE_DEADLINE_DAYS))
            .is_some_and(|deadline| dates.issue > deadline)
}

fn check_payment(ctx: &IssueContext<'_>, issues: &mut Vec<Issue>) {
    // Not in the legal table, but every invoice is paid by transfer and
    // carries QR Platba, so it needs an account in its currency.
    if ctx
        .bank_account
        .is_none_or(|account| account.currency != ctx.invoice.currency)
    {
        issues.push(Issue::new(IssueCode::Required, "supplier.bank_account"));
    }
    // A Czech account number and bank code give exactly one IBAN (§ 4 of
    // ČNB decree 169/2011 Sb.). QR Platba pays the stored IBAN while the
    // invoice prints the domestic number, so the two must be the same
    // account. Saving an account checks this too; this catches rows stored
    // before that check covered foreign IBANs.
    if let Some(account) = ctx.bank_account
        && let Some(iban) = &account.iban
        && crate::domain::bank::czech_iban(&account.account_number, &account.bank_code)
            .is_some_and(|derived| &derived != iban)
    {
        issues.push(Issue::new(
            IssueCode::InvalidFormat,
            "supplier.bank_account.iban",
        ));
    }
    // Foreign-currency invoices store the ČNB rate of the issue date (F7).
    if ctx.invoice.currency != Currency::Czk && ctx.invoice.exchange_rate.is_none() {
        issues.push(Issue::new(IssueCode::Required, "exchange_rate"));
    }
}

/// Years an issue date or a supply date may have. A technical sanity bound
/// with no legal source: it catches a mistyped year (such as 0026) before it
/// is frozen into an invoice that can never be deleted.
const PLAUSIBLE_YEARS: std::ops::RangeInclusive<i32> = 2000..=2100;

/// Dates with a year outside [`PLAUSIBLE_YEARS`]. Runs on every draft save,
/// on an issue request and again when issuing; an open date (`None`) passes.
pub fn check_plausible_dates(issue: Option<NaiveDate>, supply: Option<NaiveDate>) -> Vec<Issue> {
    [(issue, "issue_date"), (supply, "taxable_supply_date")]
        .into_iter()
        .filter(|(date, _)| date.is_some_and(|d| !PLAUSIBLE_YEARS.contains(&d.year())))
        .map(|(_, field)| Issue::new(IssueCode::OutOfRange, field))
        .collect()
}

/// Printed text that no invoice font can show. Saving refuses such text, so
/// this finds only data stored before that check existed. The preview, an
/// issue request and issuing all run it, so they agree with each other and
/// name the field instead of failing while rendering.
pub fn check_printed_text(
    profile: Option<&Profile>,
    customer: Option<&ContactData>,
    invoice: &Invoice,
) -> Vec<Issue> {
    let mut issues = Vec::new();
    let mut check = |field: &'static str, texts: &[&str]| {
        if !texts.iter().all(|text| glyphs::is_printable(text)) {
            issues.push(Issue::new(IssueCode::UnsupportedCharacter, field));
        }
    };
    if let Some(p) = profile {
        let a = &p.address;
        check("supplier.name", &[&p.name]);
        check("supplier.address", &[&a.street, &a.city, &a.postal_code]);
        check("supplier.registration_note", &[&p.registration_note]);
        check("supplier.email", &[p.email.as_deref().unwrap_or("")]);
        check("supplier.phone", &[p.phone.as_deref().unwrap_or("")]);
    }
    if let Some(c) = customer {
        let a = &c.address;
        check("customer.name", &[&c.name]);
        check("customer.address", &[&a.street, &a.city, &a.postal_code]);
        check("customer.email", &[c.email.as_deref().unwrap_or("")]);
    }
    check("note", &[&invoice.note]);
    for (i, line) in invoice.lines.iter().enumerate() {
        for (field, text) in [
            ("lines.description", &line.description),
            ("lines.unit", &line.unit),
        ] {
            if !glyphs::is_printable(text) {
                issues.push(Issue::on_line(IssueCode::UnsupportedCharacter, field, i));
            }
        }
    }
    issues
}
