//! The data the Typst template prints.
//!
//! Everything is already formatted for the invoice language, so the template
//! only places strings and never computes or formats anything. The view is
//! serialized to JSON and passed to Typst as `sys.inputs.data`; no invoice
//! text is ever pasted into Typst source.

use serde::Serialize;

use crate::domain::address::Address;
use crate::domain::bank;
use crate::domain::design::{Colors, Design, Layout};
use crate::domain::invoice::{BankAccountSnapshot, CustomerSnapshot, Invoice, SupplierSnapshot};
use crate::domain::language::Language;
use crate::domain::totals;
use crate::domain::vat::VatMode;
use crate::money::Currency;
use crate::output::format;

/// Top-level template data. Field names are the template's API: rename one
/// here and in `invoice.typ` together.
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub struct InvoiceView {
    /// `cs` or `en`; picks the label set in the template.
    pub lang: &'static str,
    /// A draft preview: no number yet, marked as not valid.
    pub preview: bool,
    /// Empty on a preview.
    pub number: String,
    pub vat_mode: VatMode,
    /// Whether VAT columns and the VAT recap are printed (payer only).
    pub shows_vat: bool,
    pub issue_date: String,
    /// DUZP. Printed on every invoice (Splatno legal review, 2026-11-02).
    pub taxable_supply_date: String,
    pub due_date: String,
    pub variable_symbol: String,
    pub supplier: PartyView,
    pub customer: PartyView,
    pub payment: PaymentView,
    pub lines: Vec<LineView>,
    /// One row per VAT rate; empty unless `shows_vat`.
    pub vat_summary: Vec<VatRowView>,
    pub total_base: String,
    pub total_vat: String,
    pub total: String,
    pub note: String,
}

/// Supplier or customer block. Empty strings are not printed.
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub struct PartyView {
    pub name: String,
    pub address_lines: Vec<String>,
    pub ico: String,
    pub dic: String,
    /// Supplier only: the trade register note (§ 435 of the civil code).
    pub registration_note: String,
    pub email: String,
    pub phone: String,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub struct PaymentView {
    /// Domestic form, e.g. `19-2000145399/0800`.
    pub account: String,
    /// Grouped in fours, e.g. `CZ65 0800 0000 1920 0014 5399`.
    pub iban: String,
    /// Amount to pay with currency.
    pub amount: String,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub struct LineView {
    pub description: String,
    pub quantity: String,
    pub unit: String,
    pub unit_price: String,
    /// Empty unless the invoice shows VAT.
    pub vat_rate: String,
    /// Line total excluding VAT.
    pub total: String,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub struct VatRowView {
    pub rate: String,
    pub base: String,
    pub vat: String,
    pub total: String,
}

impl InvoiceView {
    /// Builds the view of an invoice whose supplier and customer snapshots
    /// are filled (an issued invoice, or a draft prepared for preview).
    /// Returns `None` if a snapshot is missing or the totals overflow.
    pub fn new(invoice: &Invoice, preview: bool) -> Option<InvoiceView> {
        let supplier = invoice.supplier.as_ref()?;
        let customer = invoice.customer.as_ref()?;
        let lang = invoice.language;
        let currency = invoice.currency;
        let shows_vat = supplier.vat_mode.charges_vat();
        // The date of taxable supply (DUZP) is a VAT-act field (§ 29 odst. 1
        // písm. h of 235/2004 Sb.). It is printed only on invoices that carry
        // the § 29 field set: a payer's, or an identified person's invoice to
        // another EU state (the only case where the supplier DIČ is in the
        // snapshot). A non-payer leaves it off so the invoice shows nothing
        // that reads as VAT (Fakturoid, "Jak správně určit DUZP",
        // <https://www.fakturoid.cz/almanach/zacatky-podnikani/duzp>). It is
        // still stored on every invoice: VAT turnover is counted by it.
        let shows_supply_date = shows_vat || supplier.dic.is_some();
        let money = |amount| format::money(amount, currency, lang);
        let number = |amount| format::amount_number(amount, lang);
        let date =
            |d: Option<chrono::NaiveDate>| d.map(|d| format::date(d, lang)).unwrap_or_default();

        let lines = invoice
            .lines
            .iter()
            .map(|line| LineView {
                description: line.description.clone(),
                quantity: format::quantity(line.quantity, lang),
                unit: line.unit.clone(),
                unit_price: number(line.unit_price),
                vat_rate: line
                    .vat_rate
                    .filter(|_| shows_vat)
                    .map(|rate| format::vat_rate(rate, lang))
                    .unwrap_or_default(),
                total: number(line.total),
            })
            .collect();

        let breakdown = totals::compute(&invoice.lines)?;
        let vat_summary = if shows_vat {
            breakdown
                .by_rate
                .iter()
                .map(|row| VatRowView {
                    rate: row
                        .rate
                        .map(|rate| format::vat_rate(rate, lang))
                        .unwrap_or_default(),
                    base: number(row.base),
                    vat: number(row.vat),
                    total: number(row.base + row.vat),
                })
                .collect()
        } else {
            Vec::new()
        };
        let stored = breakdown.stored;

        Some(InvoiceView {
            lang: lang.as_str(),
            preview,
            number: if preview {
                String::new()
            } else {
                invoice.number.clone().unwrap_or_default()
            },
            vat_mode: supplier.vat_mode,
            shows_vat,
            issue_date: date(invoice.issue_date),
            taxable_supply_date: if shows_supply_date {
                date(invoice.taxable_supply_date)
            } else {
                String::new()
            },
            due_date: date(invoice.due_date),
            variable_symbol: invoice.variable_symbol.clone().unwrap_or_default(),
            supplier: PartyView::supplier(supplier),
            customer: PartyView::customer(customer),
            payment: PaymentView::new(&supplier.bank_account, money(stored.total)),
            lines,
            vat_summary,
            total_base: money(stored.base),
            total_vat: money(stored.vat),
            total: money(stored.total),
            note: invoice.note.clone(),
        })
    }
}

impl PartyView {
    fn supplier(s: &SupplierSnapshot) -> PartyView {
        PartyView {
            name: s.name.clone(),
            address_lines: address_lines(&s.address),
            ico: s.ico.clone().unwrap_or_default(),
            dic: s.dic.clone().unwrap_or_default(),
            registration_note: s.registration_note.clone(),
            email: s.email.clone().unwrap_or_default(),
            phone: s.phone.clone().unwrap_or_default(),
        }
    }

    fn customer(c: &CustomerSnapshot) -> PartyView {
        PartyView {
            name: c.name.clone(),
            address_lines: address_lines(&c.address),
            ico: c.ico.clone().unwrap_or_default(),
            dic: c.dic.clone().unwrap_or_default(),
            registration_note: String::new(),
            email: c.email.clone().unwrap_or_default(),
            phone: String::new(),
        }
    }
}

impl PaymentView {
    fn new(account: &BankAccountSnapshot, amount: String) -> PaymentView {
        let domestic = if account.account_number.is_empty() {
            String::new()
        } else {
            format!("{}/{}", account.account_number, account.bank_code)
        };
        PaymentView {
            account: domestic,
            iban: payee_iban(account)
                .map(|iban| format::iban(&iban))
                .unwrap_or_default(),
            amount,
        }
    }
}

/// The IBAN to print and to encode in QR Platba: the stored one, or one
/// derived from the Czech account number.
pub(crate) fn payee_iban(account: &BankAccountSnapshot) -> Option<String> {
    account
        .iban
        .clone()
        .or_else(|| bank::czech_iban(&account.account_number, &account.bank_code))
}

/// Street, then "postal code city", then the country code unless it is CZ.
fn address_lines(address: &Address) -> Vec<String> {
    let city = format!("{} {}", address.postal_code, address.city);
    let mut lines = vec![address.street.clone(), city.trim().to_owned()];
    if address.country != "CZ" {
        lines.push(address.country.clone());
    }
    lines.retain(|line| !line.is_empty());
    lines
}

/// Whether QR Platba can be printed for this currency at all.
pub(crate) fn currency_has_qr(currency: Currency) -> bool {
    currency == Currency::Czk
}

/// Payment message used in QR Platba and the e-mail subject.
pub(crate) fn payment_message(language: Language, number: &str) -> String {
    match language {
        Language::Czech => format!("Faktura {number}"),
        Language::English => format!("Invoice {number}"),
    }
}

/// The look, as the template reads it from `sys.inputs.design`. Texts are
/// those of the invoice language only.
#[derive(Debug, Clone, PartialEq, Serialize)]
pub struct DesignView {
    pub layout: Layout,
    /// Font family name.
    pub font: &'static str,
    pub colors: Colors,
    pub radius_mm: f64,
    /// `png`, `jpg` or `svg` when a logo is passed in `sys.inputs.logo`.
    pub logo_format: Option<&'static str>,
    pub logo_height_mm: f64,
    pub tagline: String,
    pub footer: String,
}

impl DesignView {
    pub fn new(design: &Design, language: Language) -> DesignView {
        let spec = &design.spec;
        let texts = spec.texts.get(language);
        DesignView {
            layout: spec.layout,
            font: spec.font.family(),
            colors: spec.colors.clone(),
            radius_mm: spec.corner_radius_mm,
            logo_format: design.logo.as_ref().map(|logo| logo.format.as_str()),
            logo_height_mm: spec.logo_height_mm,
            tagline: texts.tagline.clone(),
            footer: texts.footer.clone(),
        }
    }
}
