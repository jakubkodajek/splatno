//! Invoices, lines and the snapshots frozen into them at issue (F3–F5, F14).
//!
//! Lifecycle: `draft → issued → partially_paid → paid`, and `issued →
//! cancelled` through a credit note (v1). Only drafts can change. Overdue is
//! derived from the due date, not stored; "sent" is the `sent_at` timestamp.
//!
//! Some customers count the due days from the day the invoice reaches them
//! (`due_from_delivery`). The printed due date stays issue date + due days,
//! which is right when the invoice is sent on the day it is issued; when it
//! is delivered later, [`Invoice::payment_due`] moves the date Splatno waits
//! for accordingly. The printed date is never changed.

use chrono::{DateTime, Days, NaiveDate, Utc};
use rust_decimal::Decimal;
use serde::{Deserialize, Serialize};
use uuid::Uuid;

use crate::domain::actor::Actor;
use crate::domain::address::Address;
use crate::domain::language::Language;
use crate::domain::vat::{VatMode, VatRate};
use crate::money::{Amount, Currency};

/// Most lines one invoice may have. Keeps sums far from `i64` overflow (see
/// [`crate::money::MAX_ABS_MINOR`]).
pub const MAX_LINES: usize = 500;

text_enum! {
    /// Stored invoice state.
    pub enum InvoiceStatus {
        Draft => "draft",
        Issued => "issued",
        PartiallyPaid => "partially_paid",
        Paid => "paid",
        /// Cancelled by a credit note (F6, v1).
        Cancelled => "cancelled",
    }
}

text_enum! {
    pub enum InvoiceKind {
        Invoice => "invoice",
        /// Opravný daňový doklad / dobropis; references the original (v1).
        CreditNote => "credit_note",
    }
}

/// One invoice line as stored.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct InvoiceLine {
    /// 1-based order on the invoice.
    pub position: u32,
    pub description: String,
    pub quantity: Decimal,
    pub unit: String,
    pub unit_price: Amount,
    /// Always `None` unless the supplier is a VAT payer.
    pub vat_rate: Option<VatRate>,
    /// `quantity × unit_price`, rounded; excludes VAT.
    pub total: Amount,
}

/// Invoice totals as stored on the invoice row.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default, Serialize, Deserialize)]
pub struct StoredTotals {
    /// Sum of line totals (tax base).
    pub base: Amount,
    pub vat: Amount,
    /// `base + vat`; the amount to pay.
    pub total: Amount,
}

/// A stored invoice with its lines.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct Invoice {
    pub id: Uuid,
    /// `None` until issued.
    pub number: Option<String>,
    pub status: InvoiceStatus,
    pub kind: InvoiceKind,
    pub original_invoice_id: Option<Uuid>,
    pub contact_id: Option<i64>,
    /// Frozen supplier data; `None` on drafts.
    pub supplier: Option<SupplierSnapshot>,
    /// Frozen customer data; `None` on drafts.
    pub customer: Option<CustomerSnapshot>,
    /// On a draft, `None` means "the day it is issued".
    pub issue_date: Option<NaiveDate>,
    /// DUZP. On a draft, `None` means "same as the issue date".
    pub taxable_supply_date: Option<NaiveDate>,
    pub due_days: u32,
    /// Set at issue: issue date + due days.
    pub due_date: Option<NaiveDate>,
    pub variable_symbol: Option<String>,
    pub currency: Currency,
    /// CZK per 1 unit of `currency`; required for non-CZK invoices (v1).
    pub exchange_rate: Option<Decimal>,
    pub language: Language,
    pub note: String,
    pub totals: StoredTotals,
    /// Incremented on every draft change.
    pub revision: i64,
    pub created_by: Actor,
    pub created_at: DateTime<Utc>,
    pub updated_at: DateTime<Utc>,
    pub issued_at: Option<DateTime<Utc>>,
    pub sent_at: Option<DateTime<Utc>>,
    pub paid_at: Option<NaiveDate>,
    /// The due days run from delivery, not from the issue date. Frozen at
    /// issue.
    #[serde(default)]
    pub due_from_delivery: bool,
    /// The day the invoice was delivered to the customer (set after issue).
    #[serde(default)]
    pub delivered_on: Option<NaiveDate>,
    /// Text appended to the e-mail, never printed on the invoice (for
    /// example the details of travel billed as cash expenses). Frozen at
    /// issue.
    #[serde(default)]
    pub email_note: String,
    pub lines: Vec<InvoiceLine>,
}

impl Invoice {
    /// The day the payment is due. Normally the printed due date. With
    /// `due_from_delivery` and a recorded delivery it is delivery + due
    /// days, but never earlier than the printed date.
    pub fn payment_due(&self) -> Option<NaiveDate> {
        let printed = self.due_date?;
        let from_delivery = self
            .delivered_on
            .filter(|_| self.due_from_delivery)
            .and_then(|d| d.checked_add_days(Days::new(u64::from(self.due_days))));
        Some(from_delivery.map_or(printed, |d| d.max(printed)))
    }

    pub fn is_draft(&self) -> bool {
        self.status == InvoiceStatus::Draft
    }

    /// Overdue is derived: issued or partially paid, and past the due date.
    pub fn is_overdue(&self, today: NaiveDate) -> bool {
        matches!(
            self.status,
            InvoiceStatus::Issued | InvoiceStatus::PartiallyPaid
        ) && self.payment_due().is_some_and(|due| today > due)
    }
}

/// Dates an invoice gets when it is issued.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct IssueDates {
    pub issue: NaiveDate,
    pub taxable_supply: NaiveDate,
    pub due: NaiveDate,
}

impl IssueDates {
    /// Fills the draft's open dates: issue date defaults to `today`, DUZP to
    /// the issue date, due date is issue date + due days.
    pub fn resolve(invoice: &Invoice, today: NaiveDate) -> Option<IssueDates> {
        let issue = invoice.issue_date.unwrap_or(today);
        let taxable_supply = invoice.taxable_supply_date.unwrap_or(issue);
        let due = issue.checked_add_days(Days::new(u64::from(invoice.due_days)))?;
        Some(IssueDates {
            issue,
            taxable_supply,
            due,
        })
    }
}

/// Supplier data as printed on an issued invoice.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct SupplierSnapshot {
    pub name: String,
    pub address: Address,
    pub ico: Option<String>,
    /// Only present when the VAT mode prints it.
    pub dic: Option<String>,
    pub registration_note: String,
    pub vat_mode: VatMode,
    pub email: Option<String>,
    pub phone: Option<String>,
    pub bank_account: BankAccountSnapshot,
}

/// The account printed on the invoice and encoded in QR Platba.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct BankAccountSnapshot {
    pub account_number: String,
    pub bank_code: String,
    pub iban: Option<String>,
    pub currency: Currency,
}

/// Customer data as printed on an issued invoice.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct CustomerSnapshot {
    pub name: String,
    pub address: Address,
    pub ico: Option<String>,
    pub dic: Option<String>,
    pub email: Option<String>,
}

/// One line as entered by the user or an AI client.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct LineInput {
    pub description: String,
    pub quantity: Decimal,
    #[serde(default)]
    pub unit: String,
    pub unit_price: Amount,
    #[serde(default)]
    pub vat_rate: Option<VatRate>,
}

/// Everything needed to create a draft. Unset fields get defaults from the
/// contact and the profile.
#[derive(Debug, Clone, PartialEq, Eq, Default, Serialize, Deserialize)]
#[serde(default)]
pub struct DraftInput {
    pub contact_id: Option<i64>,
    pub issue_date: Option<NaiveDate>,
    pub taxable_supply_date: Option<NaiveDate>,
    /// Defaults to the contact's, then the profile's due days.
    pub due_days: Option<u32>,
    pub currency: Option<Currency>,
    /// Defaults to the contact's language.
    pub language: Option<Language>,
    pub note: String,
    /// Defaults to the contact's setting.
    pub due_from_delivery: Option<bool>,
    /// Never printed; appended to the e-mail text.
    pub email_note: String,
    pub lines: Vec<LineInput>,
}

text_enum! {
    /// A draft field a [`DraftPatch`] can put back to "not set".
    pub enum ClearableField {
        /// No customer.
        ContactId => "contact_id",
        /// The day the invoice is issued.
        IssueDate => "issue_date",
        /// Same as the issue date.
        TaxableSupplyDate => "taxable_supply_date",
        /// The contact's, then the profile's due days, as for a new draft.
        DueDays => "due_days",
    }
}

/// A partial update of a draft. `None` leaves a field as it is; a field named
/// in `clear` goes back to "not set" (a value given for it as well wins);
/// `lines` replaces all lines when set. Applying the same patch twice gives
/// the same result.
#[derive(Debug, Clone, PartialEq, Eq, Default, Serialize, Deserialize)]
#[serde(default)]
pub struct DraftPatch {
    pub contact_id: Option<i64>,
    pub issue_date: Option<NaiveDate>,
    pub taxable_supply_date: Option<NaiveDate>,
    pub due_days: Option<u32>,
    pub currency: Option<Currency>,
    pub language: Option<Language>,
    pub note: Option<String>,
    pub due_from_delivery: Option<bool>,
    pub email_note: Option<String>,
    pub lines: Option<Vec<LineInput>>,
    /// Separate from the values because clients send `null` for "unchanged".
    #[serde(skip_serializing_if = "Vec::is_empty")]
    pub clear: Vec<ClearableField>,
}

impl DraftPatch {
    fn clears(&self, field: ClearableField) -> bool {
        self.clear.contains(&field)
    }

    /// The contact after the patch.
    pub fn new_contact_id(&self, current: Option<i64>) -> Option<i64> {
        let kept = current.filter(|_| !self.clears(ClearableField::ContactId));
        self.contact_id.or(kept)
    }

    /// The issue date after the patch.
    pub fn new_issue_date(&self, current: Option<NaiveDate>) -> Option<NaiveDate> {
        let kept = current.filter(|_| !self.clears(ClearableField::IssueDate));
        self.issue_date.or(kept)
    }

    /// The date of taxable supply after the patch.
    pub fn new_taxable_supply_date(&self, current: Option<NaiveDate>) -> Option<NaiveDate> {
        let kept = current.filter(|_| !self.clears(ClearableField::TaxableSupplyDate));
        self.taxable_supply_date.or(kept)
    }

    /// The due days go back to their default.
    pub fn resets_due_days(&self) -> bool {
        self.due_days.is_none() && self.clears(ClearableField::DueDays)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn date(y: i32, m: u32, d: u32) -> NaiveDate {
        NaiveDate::from_ymd_opt(y, m, d).unwrap_or_default()
    }

    fn draft() -> Invoice {
        Invoice {
            id: Uuid::nil(),
            number: None,
            status: InvoiceStatus::Draft,
            kind: InvoiceKind::Invoice,
            original_invoice_id: None,
            contact_id: None,
            supplier: None,
            customer: None,
            issue_date: None,
            taxable_supply_date: None,
            due_days: 14,
            due_date: None,
            variable_symbol: None,
            currency: Currency::Czk,
            exchange_rate: None,
            language: Language::Czech,
            note: String::new(),
            totals: StoredTotals::default(),
            revision: 1,
            created_by: Actor::Gui,
            created_at: DateTime::UNIX_EPOCH,
            updated_at: DateTime::UNIX_EPOCH,
            issued_at: None,
            sent_at: None,
            paid_at: None,
            due_from_delivery: false,
            delivered_on: None,
            email_note: String::new(),
            lines: Vec::new(),
        }
    }

    #[test]
    fn resolve_dates_defaults() {
        let dates = IssueDates::resolve(&draft(), date(2026, 12, 25));
        assert_eq!(
            dates,
            Some(IssueDates {
                issue: date(2026, 12, 25),
                taxable_supply: date(2026, 12, 25),
                due: date(2027, 1, 8),
            })
        );
    }

    #[test]
    fn overdue_is_derived() {
        let mut invoice = draft();
        invoice.due_date = Some(date(2026, 1, 10));
        assert!(
            !invoice.is_overdue(date(2026, 2, 1)),
            "drafts are never overdue"
        );
        invoice.status = InvoiceStatus::Issued;
        assert!(
            !invoice.is_overdue(date(2026, 1, 10)),
            "due date itself is fine"
        );
        assert!(invoice.is_overdue(date(2026, 1, 11)));
        invoice.status = InvoiceStatus::Paid;
        assert!(!invoice.is_overdue(date(2026, 1, 11)));
    }

    #[test]
    fn payment_due_counts_from_delivery_when_the_customer_does() {
        let mut invoice = draft();
        invoice.status = InvoiceStatus::Issued;
        invoice.due_days = 14;
        invoice.due_date = Some(date(2027, 1, 14));
        invoice.delivered_on = Some(date(2027, 1, 5));
        assert_eq!(
            invoice.payment_due(),
            Some(date(2027, 1, 14)),
            "without the setting the printed date counts"
        );
        invoice.due_from_delivery = true;
        assert_eq!(invoice.payment_due(), Some(date(2027, 1, 19)));
        assert!(!invoice.is_overdue(date(2027, 1, 19)));
        assert!(invoice.is_overdue(date(2027, 1, 20)));
    }

    #[test]
    fn payment_due_is_never_before_the_printed_date() {
        let mut invoice = draft();
        invoice.due_from_delivery = true;
        invoice.due_days = 14;
        invoice.due_date = Some(date(2027, 1, 14));
        invoice.delivered_on = Some(date(2026, 12, 20));
        assert_eq!(invoice.payment_due(), Some(date(2027, 1, 14)));
        invoice.delivered_on = None;
        assert_eq!(invoice.payment_due(), Some(date(2027, 1, 14)));
    }
}
