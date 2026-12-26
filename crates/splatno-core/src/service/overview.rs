//! Dashboard figures (F15): what is invoiced, paid, unpaid and overdue, and
//! how close the year is to the VAT and flat-tax limits.
//!
//! Two different turnover measures are used on purpose (Splatno legal
//! review, 2026-11-02):
//!
//! - VAT turnover: calendar year, by taxable supply date, without VAT
//!   (§ 4a and § 6 of the VAT act 235/2004 Sb.).
//! - Flat-tax income: money received in the calendar year (cash basis),
//!   compared with the flat-tax band limits (§ 2a of the income tax act
//!   586/1992 Sb.), which depend on the profile's expense category; see
//!   [`flat_tax_band_limits`]. The limits are tested against the previous
//!   year's income, so this year's figure decides next year's band.
//!
//! Known gap: supplies with place of supply abroad and exempt supplies do not
//! count towards VAT turnover, but invoices have no place-of-supply flag yet,
//! so every CZK invoice is counted. The figure can only be too high, never too
//! low, which is the safe side for a registration warning.

use chrono::{Datelike, NaiveDate};
use serde::Serialize;

use crate::db::overview::{self as q, ClientIncome, Outstanding, OverdueInvoice};
use crate::db::{self, Database};
use crate::domain::profile::ExpenseRate;
use crate::domain::send_deadline::BillingPeriod;
use crate::domain::vat::VatMode;
use crate::error::Result;
use crate::money::{Amount, Currency};

/// VAT registration is mandatory from 1 January after a calendar year with
/// turnover above this amount (§ 6 odst. 1 of the VAT act, from 2025).
pub const VAT_ANNUAL_LIMIT: Amount = whole_czk(2_000_000);
/// VAT registration is mandatory from the day after turnover exceeds this
/// amount within the calendar year (§ 6 odst. 2 of the VAT act, from 2025).
pub const VAT_IMMEDIATE_LIMIT: Amount = whole_czk(2_536_500);
/// Upper income limits of the three flat-tax bands (§ 2a odst. 1–3 of the
/// income tax act), for a person at least 75 % of whose income falls in
/// `rate`. Splatno only sees invoiced income, which is all of one category,
/// so the profile's category stands for that 75 % share.
///
/// - Band 1: 1 mil. CZK; 1.5 mil. if 75 % of income has 80 % or 60 %
///   expenses; 2 mil. if 75 % has 80 %.
/// - Band 2: 1.5 mil. CZK; 2 mil. if 75 % has 80 % or 60 %.
/// - Band 3: 2 mil. CZK for everyone.
///
/// Source: Finanční správa, "Informace k institutu paušální daně pro rok
/// 2025 a 2026"
/// (<https://financnisprava.gov.cz/cs/dane/dane/dan-z-prijmu/pausalni-dan/informace-k-institutu-pausalni-dane-pro-rok-2025>).
/// The limits are unchanged for 2027 (no amendment changes § 2a; e15,
/// "Paušální daň 2027", <https://www.e15.cz/pausalni-dan-2027>).
pub const fn flat_tax_band_limits(rate: ExpenseRate) -> [Amount; 3] {
    match rate {
        ExpenseRate::Rate80 => [
            whole_czk(2_000_000),
            whole_czk(2_000_000),
            whole_czk(2_000_000),
        ],
        ExpenseRate::Rate60 => [
            whole_czk(1_500_000),
            whole_czk(2_000_000),
            whole_czk(2_000_000),
        ],
        ExpenseRate::Rate40 | ExpenseRate::Rate30 => [
            whole_czk(1_000_000),
            whole_czk(1_500_000),
            whole_czk(2_000_000),
        ],
    }
}

/// An amount of whole crowns.
const fn whole_czk(crowns: i64) -> Amount {
    Amount::from_minor(crowns * 100)
}

/// Totals are in this currency; other currencies are counted, not summed.
const BASE_CURRENCY: Currency = Currency::Czk;
/// How many overdue invoices the dashboard lists.
const OVERDUE_LIST_LIMIT: u32 = 10;

#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub struct Dashboard {
    pub today: NaiveDate,
    pub currency: Currency,
    pub month: PeriodTotals,
    pub year: PeriodTotals,
    pub outstanding: Outstanding,
    pub overdue: Vec<OverdueInvoice>,
    pub clients: Vec<ClientIncome>,
    pub vat: VatTracker,
    pub flat_tax: FlatTaxTracker,
    pub draft_count: u32,
    pub pending_approvals: u32,
    /// Customers whose invoice for last month is still to be sent.
    pub send_deadlines: Vec<SendDeadline>,
}

text_enum! {
    /// How far the invoice for a billed month has got.
    pub enum SendState {
        /// Nothing issued for the month and no draft.
        NotStarted => "not_started",
        /// A draft for the customer exists.
        Draft => "draft",
        /// Issued, but not marked delivered or sent.
        NotSent => "not_sent",
    }
}

/// A customer whose invoice for the billed month is still to be sent
/// ([`crate::domain::send_deadline`]).
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub struct SendDeadline {
    pub contact_id: i64,
    pub contact_name: String,
    /// The billed month.
    pub year: i32,
    pub month: u32,
    pub deadline: NaiveDate,
    pub state: SendState,
    /// `today` is past the deadline.
    pub late: bool,
}

/// Send deadlines that are still open on `today`. A customer drops off the
/// list once an invoice issued for the billed month is marked delivered or
/// sent.
pub fn send_deadlines_in(tx: &rusqlite::Connection, today: NaiveDate) -> Result<Vec<SendDeadline>> {
    let mut open = Vec::new();
    for rule in q::send_rules(tx)? {
        let Some(period) = BillingPeriod::for_today(today, rule.send_by_day) else {
            continue;
        };
        let found = q::period_invoices(tx, rule.contact_id, period.counts_from, period.counts_to)?;
        let state = if found.sent > 0 {
            continue;
        } else if found.unsent > 0 {
            SendState::NotSent
        } else if found.drafts > 0 {
            SendState::Draft
        } else {
            SendState::NotStarted
        };
        open.push(SendDeadline {
            contact_id: rule.contact_id,
            contact_name: rule.contact_name,
            year: period.year(),
            month: period.month(),
            deadline: period.deadline,
            state,
            late: today > period.deadline,
        });
    }
    Ok(open)
}

/// Invoiced (by issue date) and received (by payment date) in a period.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize)]
pub struct PeriodTotals {
    pub from: NaiveDate,
    pub to: NaiveDate,
    pub invoiced: Amount,
    pub paid: Amount,
    /// Issued invoices in another currency, not included in the sums.
    pub other_currency_count: u32,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize)]
pub struct VatTracker {
    pub mode: VatMode,
    pub year: i32,
    pub turnover: Amount,
    pub annual_limit: Amount,
    pub immediate_limit: Amount,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize)]
pub struct FlatTaxTracker {
    pub year: i32,
    pub income: Amount,
    /// The profile's expense category the limits were chosen for.
    pub expense_rate: ExpenseRate,
    pub band_limits: [Amount; 3],
    /// Lowest band whose limit the income does not exceed, 1 to 3; `None`
    /// once income is above every band.
    pub lowest_band: Option<u8>,
}

/// Collects every dashboard figure in one read transaction, so the numbers
/// agree with each other.
pub fn dashboard(db: &mut Database, today: NaiveDate) -> Result<Dashboard> {
    let year_start = first_of_year(today);
    let year_end = last_of_year(today);
    let month_start = today.with_day(1).unwrap_or(today);
    db.read(|tx| {
        let period = |from, to| -> Result<PeriodTotals> {
            Ok(PeriodTotals {
                from,
                to,
                invoiced: q::invoiced_between(tx, BASE_CURRENCY, from, to)?,
                paid: q::paid_between(tx, BASE_CURRENCY, from, to)?,
                other_currency_count: q::other_currency_count(tx, BASE_CURRENCY, from, to)?,
            })
        };
        let income = q::paid_between(tx, BASE_CURRENCY, year_start, year_end)?;
        let expense_rate = db::profile::get(tx)?
            .map(|profile| profile.expense_rate)
            .unwrap_or_default();
        let band_limits = flat_tax_band_limits(expense_rate);
        Ok(Dashboard {
            today,
            currency: BASE_CURRENCY,
            month: period(month_start, today)?,
            year: period(year_start, year_end)?,
            outstanding: q::outstanding(tx, BASE_CURRENCY, today)?,
            overdue: q::overdue_invoices(tx, today, OVERDUE_LIST_LIMIT)?,
            clients: q::income_per_client(tx, BASE_CURRENCY, year_start, year_end)?,
            vat: VatTracker {
                mode: db::profile::vat_mode_on(tx, today)?,
                year: today.year(),
                turnover: q::supplied_base_between(tx, BASE_CURRENCY, year_start, year_end)?,
                annual_limit: VAT_ANNUAL_LIMIT,
                immediate_limit: VAT_IMMEDIATE_LIMIT,
            },
            flat_tax: FlatTaxTracker {
                year: today.year(),
                income,
                expense_rate,
                band_limits,
                lowest_band: lowest_flat_tax_band(income, band_limits),
            },
            draft_count: q::draft_count(tx)?,
            pending_approvals: q::pending_count(tx)?,
            send_deadlines: send_deadlines_in(tx, today)?,
        })
    })
}

/// Invoices to act on: past due (send a reminder) and due today or tomorrow
/// (expect the payment). Used for the start-up notification in the desktop
/// app and by `splatno run-due`.
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub struct PaymentAlerts {
    pub today: NaiveDate,
    pub overdue: Vec<OverdueInvoice>,
    pub due_soon: Vec<OverdueInvoice>,
    /// Invoices still to be sent for last month.
    pub send_deadlines: Vec<SendDeadline>,
}

impl PaymentAlerts {
    pub fn is_empty(&self) -> bool {
        self.overdue.is_empty() && self.due_soon.is_empty() && self.send_deadlines.is_empty()
    }
}

/// Most invoices listed per group; the notification only needs a few.
const ALERT_LIST_LIMIT: u32 = 50;

pub fn payment_alerts(db: &mut Database, today: NaiveDate) -> Result<PaymentAlerts> {
    let tomorrow = today.succ_opt().unwrap_or(today);
    db.read(|tx| {
        Ok(PaymentAlerts {
            today,
            overdue: q::overdue_invoices(tx, today, ALERT_LIST_LIMIT)?,
            due_soon: q::open_invoices_due_between(tx, today, tomorrow, ALERT_LIST_LIMIT)?,
            send_deadlines: send_deadlines_in(tx, today)?,
        })
    })
}

/// The lowest flat-tax band (1 to 3) whose income limit `income` stays
/// within.
pub fn lowest_flat_tax_band(income: Amount, limits: [Amount; 3]) -> Option<u8> {
    (1u8..)
        .zip(limits)
        .find(|(_, limit)| income <= *limit)
        .map(|(band, _)| band)
}

fn first_of_year(day: NaiveDate) -> NaiveDate {
    NaiveDate::from_ymd_opt(day.year(), 1, 1).unwrap_or(day)
}

fn last_of_year(day: NaiveDate) -> NaiveDate {
    NaiveDate::from_ymd_opt(day.year(), 12, 31).unwrap_or(day)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn flat_tax_band_boundaries() {
        let other = flat_tax_band_limits(ExpenseRate::Rate40);
        let band = |income| lowest_flat_tax_band(income, other);
        let cent = Amount::from_minor(1);
        assert_eq!(band(Amount::ZERO), Some(1));
        assert_eq!(band(whole_czk(1_000_000)), Some(1));
        assert_eq!(band(whole_czk(1_000_000) + cent), Some(2));
        assert_eq!(band(whole_czk(1_500_000) + cent), Some(3));
        assert_eq!(band(whole_czk(2_000_000)), Some(3));
        assert_eq!(band(whole_czk(2_000_000) + cent), None);
    }

    /// 60 % (trades such as IT): band 1 up to 1.5 mil., band 2 up to 2 mil.
    #[test]
    fn flat_tax_bands_for_60_percent() {
        let limits = flat_tax_band_limits(ExpenseRate::Rate60);
        let band = |income| lowest_flat_tax_band(income, limits);
        let cent = Amount::from_minor(1);
        assert_eq!(band(whole_czk(1_200_000)), Some(1));
        assert_eq!(band(whole_czk(1_500_000)), Some(1));
        assert_eq!(band(whole_czk(1_500_000) + cent), Some(2));
        assert_eq!(band(whole_czk(2_000_000)), Some(2));
        assert_eq!(band(whole_czk(2_000_000) + cent), None);
    }

    /// 80 %: every band reaches 2 mil., so band 1 applies up to the limit.
    #[test]
    fn flat_tax_bands_for_80_percent() {
        let limits = flat_tax_band_limits(ExpenseRate::Rate80);
        assert_eq!(lowest_flat_tax_band(whole_czk(1_900_000), limits), Some(1));
    }
}
