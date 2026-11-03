//! Dashboard figures (F15): what is invoiced, paid, unpaid and overdue, and
//! how close the year is to the VAT and flat-tax limits.
//!
//! Two different turnover measures are used on purpose (Splatno legal
//! review, 2026-11-02):
//!
//! - VAT turnover: calendar year, by taxable supply date, without VAT
//!   (§ 4a and § 6 of the VAT act 235/2004 Sb.).
//! - Flat-tax income: money received in the calendar year (cash basis),
//!   compared with the flat-tax band limits of 1, 1.5 and 2 million CZK
//!   (§ 2a of the income tax act 586/1992 Sb.; summary in Fakturoid,
//!   "Paušální daň", <https://www.fakturoid.cz/almanach/dane/pausalni-dan>).
//!
//! Known gap: supplies with place of supply abroad and exempt supplies do not
//! count towards VAT turnover, but invoices have no place-of-supply flag yet,
//! so every CZK invoice is counted. The figure can only be too high, never too
//! low, which is the safe side for a registration warning.

use chrono::{Datelike, NaiveDate};
use serde::Serialize;

use crate::db::overview::{self as q, ClientIncome, Outstanding, OverdueInvoice};
use crate::db::{self, Database};
use crate::domain::vat::VatMode;
use crate::error::Result;
use crate::money::{Amount, Currency};

/// VAT registration is mandatory from 1 January after a calendar year with
/// turnover above this amount (§ 6 odst. 1 of the VAT act, from 2025).
pub const VAT_ANNUAL_LIMIT: Amount = whole_czk(2_000_000);
/// VAT registration is mandatory from the day after turnover exceeds this
/// amount within the calendar year (§ 6 odst. 2 of the VAT act, from 2025).
pub const VAT_IMMEDIATE_LIMIT: Amount = whole_czk(2_536_500);
/// Upper income limits of the three flat-tax bands. Which band a person may
/// use also depends on the share of income per expense-rate category, which
/// Splatno does not track, so the dashboard shows all three limits.
pub const FLAT_TAX_BAND_LIMITS: [Amount; 3] = [
    whole_czk(1_000_000),
    whole_czk(1_500_000),
    whole_czk(2_000_000),
];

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
                band_limits: FLAT_TAX_BAND_LIMITS,
                lowest_band: lowest_flat_tax_band(income),
            },
            draft_count: q::draft_count(tx)?,
            pending_approvals: q::pending_count(tx)?,
        })
    })
}

/// The lowest flat-tax band (1 to 3) whose income limit `income` stays
/// within.
pub fn lowest_flat_tax_band(income: Amount) -> Option<u8> {
    (1u8..)
        .zip(FLAT_TAX_BAND_LIMITS)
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
        assert_eq!(lowest_flat_tax_band(Amount::ZERO), Some(1));
        assert_eq!(lowest_flat_tax_band(FLAT_TAX_BAND_LIMITS[0]), Some(1));
        assert_eq!(
            lowest_flat_tax_band(whole_czk(1_000_000) + Amount::from_minor(1)),
            Some(2)
        );
        assert_eq!(lowest_flat_tax_band(FLAT_TAX_BAND_LIMITS[2]), Some(3));
        assert_eq!(
            lowest_flat_tax_band(whole_czk(2_000_000) + Amount::from_minor(1)),
            None
        );
    }
}
