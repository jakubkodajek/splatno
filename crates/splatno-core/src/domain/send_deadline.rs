//! Send deadlines: "the invoice for a month is sent by day N of the next
//! month", a rule many companies give contractors who bill monthly. The
//! contact holds the day ([`crate::domain::contact::ContactData::send_by_day`]);
//! this module works out which month is being billed and when it is due.
//!
//! The rule is a customer's own term, not a legal one. For a VAT payer the
//! law has its own limit (a tax document within 15 days of the taxable
//! supply, § 28 odst. 8 of the VAT act 235/2004 Sb.), which the issue check
//! enforces separately.

use chrono::{Datelike, Days, Months, NaiveDate};
use serde::Serialize;

/// How many days at the end of the billed month count as "issued for that
/// month". Customers often ask for an invoice dated the last day of the month
/// it bills, or the first days of the next one, so an invoice issued from a
/// week before the month ends counts; one issued earlier in the month is
/// taken as billing the month before. [no source — convention chosen here]
///
/// Known limit: an invoice for one month issued late, in the last days of
/// the next month, also falls in the next month's window and can hide that
/// month's reminder. Splatno does not record which month an invoice bills.
pub const EARLY_ISSUE_DAYS: u64 = 6;

/// The billed month and the dates around it, for `today`.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize)]
pub struct BillingPeriod {
    /// First day of the billed month (the month before `today`).
    pub month_start: NaiveDate,
    /// Last day of the billed month.
    pub month_end: NaiveDate,
    /// The day the invoice must be sent by.
    pub deadline: NaiveDate,
    /// Invoices issued from this day on count for the billed month.
    pub counts_from: NaiveDate,
    /// ... up to this day (the end of the month the deadline is in).
    pub counts_to: NaiveDate,
}

impl BillingPeriod {
    /// The period billed during the month of `today`: the previous month,
    /// due by `send_by_day` of the current one. `None` only at the ends of
    /// chrono's date range.
    pub fn for_today(today: NaiveDate, send_by_day: u32) -> Option<BillingPeriod> {
        let this_month = today.with_day(1)?;
        let month_start = this_month.checked_sub_months(Months::new(1))?;
        let month_end = this_month.pred_opt()?;
        let next_month = this_month.checked_add_months(Months::new(1))?;
        Some(BillingPeriod {
            month_start,
            month_end,
            deadline: this_month.with_day(send_by_day.clamp(1, 28))?,
            counts_from: month_end.checked_sub_days(Days::new(EARLY_ISSUE_DAYS))?,
            counts_to: next_month.pred_opt()?,
        })
    }

    pub fn year(&self) -> i32 {
        self.month_start.year()
    }

    pub fn month(&self) -> u32 {
        self.month_start.month()
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn date(y: i32, m: u32, d: u32) -> NaiveDate {
        NaiveDate::from_ymd_opt(y, m, d).unwrap_or_default()
    }

    #[test]
    fn bills_the_previous_month_across_the_year_end() {
        let period = BillingPeriod::for_today(date(2027, 1, 3), 5).expect("period");
        assert_eq!(period.month_start, date(2026, 12, 1));
        assert_eq!(period.month_end, date(2026, 12, 31));
        assert_eq!(period.deadline, date(2027, 1, 5));
        assert_eq!(period.counts_from, date(2026, 12, 25));
        assert_eq!(period.counts_to, date(2027, 1, 31));
        assert_eq!((period.year(), period.month()), (2026, 12));
    }

    #[test]
    fn february_billing_counts_its_last_week() {
        let period = BillingPeriod::for_today(date(2028, 3, 10), 28).expect("period");
        assert_eq!(period.month_end, date(2028, 2, 29));
        assert_eq!(period.counts_from, date(2028, 2, 23));
        assert_eq!(period.deadline, date(2028, 3, 28));
    }
}
