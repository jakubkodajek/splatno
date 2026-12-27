//! ISDOC 6.0.2: the Czech XML standard for exchanging invoices between
//! accounting systems. Many customers ask for the `.isdoc` file next to the
//! PDF so their accounting can import the invoice without retyping it.
//!
//! Source: ISDOC 6.0.2 schema `isdoc-invoice-6.0.2.xsd`, published by the
//! Ministry of the Interior (<https://mv.gov.cz/isdoc/clanek/aktualni-verze.aspx>,
//! element reference <https://isdoc.cz/6.0.2/doc-en/isdoc-invoice-6_0_2_xsd>).
//! The file is rendered from the frozen invoice on each export and is not
//! stored, so the invoice data in it does not change, but the
//! `IssuingSystem` version, or a later fix to this mapping, can. The PDF is
//! the document of record; the ISDOC is a convenience copy for import.
//!
//! Mapping choices:
//!
//! - `DocumentType` 1 (invoice) for every invoice; `VATApplicable` says
//!   whether VAT is charged, which is `false` for non-payers and identified
//!   persons invoicing at home.
//! - The whole street line goes into `StreetName` and `BuildingNumber` stays
//!   empty, because Splatno stores the street and number as one field.
//! - `IBAN` is the one the PDF and QR Platba use: the stored one, or the one
//!   derived from the Czech account number.
//! - `PaymentMeansCode` 42 is payment to a bank account (schema enumeration).

use std::fmt::Write as _;

use rust_decimal::Decimal;

use crate::domain::address::Address;
use crate::domain::invoice::{Invoice, InvoiceKind};
use crate::domain::totals;
use crate::money::{self, Amount};
use crate::output::pdf::payee_iban;

/// ISDOC namespace and version this module writes.
pub const NAMESPACE: &str = "http://isdoc.cz/namespace/2013";
pub const VERSION: &str = "6.0.2";

/// Renders an issued invoice. Returns `None` for a draft (no number,
/// snapshots or dates yet) and for credit notes (v1, not mapped yet).
pub fn render(invoice: &Invoice) -> Option<String> {
    if invoice.kind != InvoiceKind::Invoice {
        return None;
    }
    let number = invoice.number.as_deref()?;
    let supplier = invoice.supplier.as_ref()?;
    let customer = invoice.customer.as_ref()?;
    let issue_date = invoice.issue_date?;
    let due_date = invoice.due_date?;
    let totals = totals::compute(&invoice.lines)?;
    let charges_vat = invoice.totals.vat != Amount::ZERO
        || invoice.lines.iter().any(|line| line.vat_rate.is_some());

    let mut x = String::with_capacity(4096);
    x.push_str("<?xml version=\"1.0\" encoding=\"UTF-8\"?>\n");
    let _ = writeln!(x, "<Invoice xmlns=\"{NAMESPACE}\" version=\"{VERSION}\">");
    el(&mut x, 1, "DocumentType", "1");
    el(&mut x, 1, "ID", number);
    el(&mut x, 1, "UUID", &invoice.id.to_string().to_uppercase());
    el(
        &mut x,
        1,
        "IssuingSystem",
        concat!("Splatno ", env!("CARGO_PKG_VERSION")),
    );
    el(&mut x, 1, "IssueDate", &issue_date.to_string());
    if charges_vat && let Some(supply) = invoice.taxable_supply_date {
        el(&mut x, 1, "TaxPointDate", &supply.to_string());
    }
    el(&mut x, 1, "VATApplicable", bool_text(charges_vat));
    el(&mut x, 1, "ElectronicPossibilityAgreementReference", "");
    if !invoice.note.is_empty() {
        el(&mut x, 1, "Note", &invoice.note);
    }
    el(&mut x, 1, "LocalCurrencyCode", invoice.currency.as_str());
    el(&mut x, 1, "CurrRate", "1");
    el(&mut x, 1, "RefCurrRate", "1");

    open(&mut x, 1, "AccountingSupplierParty");
    party(
        &mut x,
        &supplier.name,
        supplier.ico.as_deref(),
        supplier.dic.as_deref(),
        &supplier.address,
        supplier.email.as_deref(),
        supplier.phone.as_deref(),
    );
    close(&mut x, 1, "AccountingSupplierParty");
    open(&mut x, 1, "AccountingCustomerParty");
    party(
        &mut x,
        &customer.name,
        customer.ico.as_deref(),
        customer.dic.as_deref(),
        &customer.address,
        customer.email.as_deref(),
        None,
    );
    close(&mut x, 1, "AccountingCustomerParty");

    open(&mut x, 1, "InvoiceLines");
    for line in &invoice.lines {
        let percent = line.vat_rate.map_or(Decimal::ZERO, |r| r.percent());
        let line_vat = match line.vat_rate {
            Some(rate) => money::vat_amount(line.total, rate.percent())?,
            None => Amount::ZERO,
        };
        let unit_vat = match line.vat_rate {
            Some(rate) => money::vat_amount(line.unit_price, rate.percent())?,
            None => Amount::ZERO,
        };
        open(&mut x, 2, "InvoiceLine");
        el(&mut x, 3, "ID", &line.position.to_string());
        let _ = writeln!(
            x,
            "{}<InvoicedQuantity unitCode=\"{}\">{}</InvoicedQuantity>",
            indent(3),
            escape(&line.unit),
            line.quantity.normalize()
        );
        el(&mut x, 3, "LineExtensionAmount", &line.total.to_string());
        el(
            &mut x,
            3,
            "LineExtensionAmountTaxInclusive",
            &(line.total + line_vat).to_string(),
        );
        el(&mut x, 3, "LineExtensionTaxAmount", &line_vat.to_string());
        el(&mut x, 3, "UnitPrice", &line.unit_price.to_string());
        el(
            &mut x,
            3,
            "UnitPriceTaxInclusive",
            &(line.unit_price + unit_vat).to_string(),
        );
        open(&mut x, 3, "ClassifiedTaxCategory");
        el(&mut x, 4, "Percent", &percent.normalize().to_string());
        el(&mut x, 4, "VATCalculationMethod", "0");
        el(
            &mut x,
            4,
            "VATApplicable",
            bool_text(line.vat_rate.is_some()),
        );
        close(&mut x, 3, "ClassifiedTaxCategory");
        open(&mut x, 3, "Item");
        el(&mut x, 4, "Description", &line.description);
        close(&mut x, 3, "Item");
        close(&mut x, 2, "InvoiceLine");
    }
    close(&mut x, 1, "InvoiceLines");

    open(&mut x, 1, "TaxTotal");
    for rate in &totals.by_rate {
        let percent = rate.rate.map_or(Decimal::ZERO, |r| r.percent());
        open(&mut x, 2, "TaxSubTotal");
        el(&mut x, 3, "TaxableAmount", &rate.base.to_string());
        el(&mut x, 3, "TaxAmount", &rate.vat.to_string());
        el(
            &mut x,
            3,
            "TaxInclusiveAmount",
            &(rate.base + rate.vat).to_string(),
        );
        el(&mut x, 3, "AlreadyClaimedTaxableAmount", "0");
        el(&mut x, 3, "AlreadyClaimedTaxAmount", "0");
        el(&mut x, 3, "AlreadyClaimedTaxInclusiveAmount", "0");
        el(&mut x, 3, "DifferenceTaxableAmount", &rate.base.to_string());
        el(&mut x, 3, "DifferenceTaxAmount", &rate.vat.to_string());
        el(
            &mut x,
            3,
            "DifferenceTaxInclusiveAmount",
            &(rate.base + rate.vat).to_string(),
        );
        open(&mut x, 3, "TaxCategory");
        el(&mut x, 4, "Percent", &percent.normalize().to_string());
        el(&mut x, 4, "VATApplicable", bool_text(rate.rate.is_some()));
        close(&mut x, 3, "TaxCategory");
        close(&mut x, 2, "TaxSubTotal");
    }
    el(&mut x, 2, "TaxAmount", &invoice.totals.vat.to_string());
    close(&mut x, 1, "TaxTotal");

    let base = invoice.totals.base.to_string();
    let total = invoice.totals.total.to_string();
    open(&mut x, 1, "LegalMonetaryTotal");
    el(&mut x, 2, "TaxExclusiveAmount", &base);
    el(&mut x, 2, "TaxInclusiveAmount", &total);
    el(&mut x, 2, "AlreadyClaimedTaxExclusiveAmount", "0");
    el(&mut x, 2, "AlreadyClaimedTaxInclusiveAmount", "0");
    el(&mut x, 2, "DifferenceTaxExclusiveAmount", &base);
    el(&mut x, 2, "DifferenceTaxInclusiveAmount", &total);
    el(&mut x, 2, "PayableRoundingAmount", "0");
    el(&mut x, 2, "PaidDepositsAmount", "0");
    el(&mut x, 2, "PayableAmount", &total);
    close(&mut x, 1, "LegalMonetaryTotal");

    let account = &supplier.bank_account;
    open(&mut x, 1, "PaymentMeans");
    open(&mut x, 2, "Payment");
    el(&mut x, 3, "PaidAmount", &total);
    el(&mut x, 3, "PaymentMeansCode", "42");
    open(&mut x, 3, "Details");
    el(&mut x, 4, "PaymentDueDate", &due_date.to_string());
    el(&mut x, 4, "ID", &account.account_number);
    el(&mut x, 4, "BankCode", &account.bank_code);
    el(&mut x, 4, "Name", "");
    el(&mut x, 4, "IBAN", &payee_iban(account).unwrap_or_default());
    el(&mut x, 4, "BIC", "");
    el(
        &mut x,
        4,
        "VariableSymbol",
        invoice.variable_symbol.as_deref().unwrap_or(""),
    );
    el(&mut x, 4, "ConstantSymbol", "");
    el(&mut x, 4, "SpecificSymbol", "");
    close(&mut x, 3, "Details");
    close(&mut x, 2, "Payment");
    close(&mut x, 1, "PaymentMeans");
    x.push_str("</Invoice>\n");
    Some(x)
}

/// The `Party` block of a supplier or customer.
fn party(
    x: &mut String,
    name: &str,
    ico: Option<&str>,
    dic: Option<&str>,
    address: &Address,
    email: Option<&str>,
    phone: Option<&str>,
) {
    open(x, 2, "Party");
    open(x, 3, "PartyIdentification");
    el(x, 4, "ID", ico.unwrap_or(""));
    close(x, 3, "PartyIdentification");
    open(x, 3, "PartyName");
    el(x, 4, "Name", name);
    close(x, 3, "PartyName");
    open(x, 3, "PostalAddress");
    el(x, 4, "StreetName", &address.street);
    el(x, 4, "BuildingNumber", "");
    el(x, 4, "CityName", &address.city);
    el(x, 4, "PostalZone", &address.postal_code);
    open(x, 4, "Country");
    el(x, 5, "IdentificationCode", &address.country);
    el(x, 5, "Name", "");
    close(x, 4, "Country");
    close(x, 3, "PostalAddress");
    if let Some(dic) = dic {
        open(x, 3, "PartyTaxScheme");
        el(x, 4, "CompanyID", dic);
        el(x, 4, "TaxScheme", "VAT");
        close(x, 3, "PartyTaxScheme");
    }
    if email.is_some() || phone.is_some() {
        open(x, 3, "Contact");
        if let Some(phone) = phone {
            el(x, 4, "Telephone", phone);
        }
        if let Some(email) = email {
            el(x, 4, "ElectronicMail", email);
        }
        close(x, 3, "Contact");
    }
    close(x, 2, "Party");
}

fn bool_text(value: bool) -> &'static str {
    if value { "true" } else { "false" }
}

fn indent(level: usize) -> String {
    "  ".repeat(level)
}

fn open(x: &mut String, level: usize, name: &str) {
    let _ = writeln!(x, "{}<{name}>", indent(level));
}

fn close(x: &mut String, level: usize, name: &str) {
    let _ = writeln!(x, "{}</{name}>", indent(level));
}

/// One element with escaped text.
fn el(x: &mut String, level: usize, name: &str, text: &str) {
    let _ = writeln!(x, "{}<{name}>{}</{name}>", indent(level), escape(text));
}

/// Escapes text for XML element content and attribute values. Control
/// characters never reach here: every free-text field passed
/// `domain::text::check` before it was stored, and tabs and line breaks are
/// legal XML.
fn escape(text: &str) -> String {
    let mut out = String::with_capacity(text.len());
    for c in text.chars() {
        match c {
            '&' => out.push_str("&amp;"),
            '<' => out.push_str("&lt;"),
            '>' => out.push_str("&gt;"),
            '"' => out.push_str("&quot;"),
            '\'' => out.push_str("&apos;"),
            '\r' => out.push_str("&#13;"),
            _ => out.push(c),
        }
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn escapes_markup_and_quotes() {
        assert_eq!(
            escape("A & B <c> \"d\" 'e'\r\n"),
            "A &amp; B &lt;c&gt; &quot;d&quot; &apos;e&apos;&#13;\n"
        );
    }
}
