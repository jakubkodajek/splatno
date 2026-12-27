//! The yearly estimate of income tax, social and health insurance for a sole
//! trader on flat-rate expenses. Pure: every input is an argument.
//!
//! Rules and sources (see [`super::params`] for the source keys):
//!
//! - Expenses: income x the flat rate, at most the cap (§ 7 odst. 7 of act
//!   586/1992 Sb.; FS-O). The tax base is income minus expenses.
//! - Income tax: the base rounded down to hundreds, 15 % up to 36 x the
//!   average wage and 23 % above it (§ 16 of act 586/1992 Sb.), minus the
//!   basic and (in years that have it) the student credit (§ 35ba, § 35bc), never
//!   below zero.
//! - Social insurance: 29.2 % of 55 % of the tax base, at least the yearly
//!   minimum (one monthly base x active months; the 2026 change in July
//!   moved only the advances, CSSZ-P26) and at most the maximum base (§ 5b
//!   of act 589/1992 Sb.; CSSZ-Z). A secondary activity whose tax base stays below
//!   the decisive amount pays nothing (§ 9 odst. 6 of act 155/1995 Sb.;
//!   CSSZ-K).
//! - Health insurance: 13.5 % of 50 % of the tax base, at least the minimum
//!   base of each active month unless the person is exempt from the minimum
//!   (§ 3a and § 3c of act 592/1992 Sb.; VZP-V, VZP-N). No maximum.
//! - The social bases (yearly, and monthly for the next advance) are rounded
//!   up to whole crowns before the rate (§ 5d and § 14 odst. 13 of act
//!   589/1992 Sb.).
//! - Rounding: see [`crate::money::round_up_to_whole`] and
//!   [`crate::money::round_down_to_hundreds`].

use chrono::Datelike;
use rust_decimal::{Decimal, RoundingStrategy};
use serde::Serialize;

use super::flat_tax::{flat_tax_band_limits, lowest_flat_tax_band};
use super::params::{YearParams, params_for};
use super::{Activity, ObligationSettings, TaxRegime};
use crate::domain::profile::ExpenseRate;
use crate::error::{Error, Issue, IssueCode, Result};
use crate::money::{Amount, percent_of, round_down_to_hundreds, round_up_to_whole};

/// Months in a year.
const MONTHS: u32 = 12;

/// The whole estimate for one year.
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub struct YearEstimate {
    pub year: i32,
    pub tax_regime: TaxRegime,
    pub activity: Activity,
    /// Months of the year with the business running (a started month counts
    /// whole).
    pub active_months: u32,
    pub income: Amount,
    pub expense_rate: ExpenseRate,
    pub expenses: Amount,
    pub expense_cap: Amount,
    pub tax_base: Amount,
    pub income_tax: IncomeTaxEstimate,
    pub social: SocialEstimate,
    pub health: HealthEstimate,
    /// Only in the flat-tax regime.
    pub flat_tax: Option<FlatTaxEstimate>,
    /// Only in the standard regime: what the flat tax would cost.
    pub flat_tax_comparison: Option<FlatTaxComparison>,
    /// Income tax + social + health, or the flat tax for the year (0 when
    /// its amount is not stored). Not serialized: front ends get
    /// `known_total`, so an unknown amount cannot be shown as 0 CZK.
    #[serde(skip)]
    pub total: Amount,
    /// `total`, or `None` when the year has no stored flat-tax amount.
    /// Serialized as `total`.
    #[serde(rename = "total")]
    pub known_total: Option<Amount>,
    /// `total / income` in percent with one decimal; 0 when income is 0.
    /// Not serialized: front ends get `shown_share`.
    #[serde(skip)]
    pub set_aside_share: Decimal,
    /// `set_aside_share` when it may be shown as advice: `None` when the
    /// total is unknown or [`YearEstimate::for_unfinished_year`] dropped it.
    /// Serialized as `set_aside_share`.
    #[serde(rename = "set_aside_share")]
    pub shown_share: Option<Decimal>,
    /// False while the year still runs: every figure then rests on the
    /// payments received so far and is not a projection.
    pub year_finished: bool,
    pub trackers: Trackers,
    /// True when the next year's parameters (behind `social.next_advance`
    /// and `health.next_advance`) are not in the table and were borrowed
    /// from the nearest known year, so the next advances rest on this
    /// year's minimums.
    pub next_params_estimated: bool,
}

impl YearEstimate {
    /// Marks the estimate as one of a year that still runs, and drops the
    /// share to set aside when it would mislead.
    ///
    /// The share divides the cost of the whole year by the income received
    /// so far. That is fair only when the cost follows the income. The
    /// minimum insurance and the flat tax are owed for the whole year
    /// whatever comes in, so early in the year the share is absurd (2027
    /// with 50 000 CZK received: 210 %). It is therefore not shown when a
    /// minimum applies, while a secondary activity is below the decisive
    /// amount, in the flat-tax regime, or above 100 %
    /// [convention: display rule, no legal source].
    pub fn for_unfinished_year(mut self) -> Self {
        // Below the decisive amount no social insurance is counted yet; one
        // more payment can bring the whole yearly minimum at once, so the
        // share would be far too low.
        let fixed_cost = self.social.minimum_applied
            || self.social.below_decisive_amount
            || self.health.minimum_applied
            || self.tax_regime == TaxRegime::FlatTax;
        self.year_finished = false;
        self.shown_share = self
            .shown_share
            .filter(|share| !fixed_cost && *share <= Decimal::ONE_HUNDRED);
        self
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Default, Serialize)]
pub struct IncomeTaxEstimate {
    /// The tax base rounded down to whole hundreds.
    pub base_rounded: Amount,
    pub tax_before_credits: Amount,
    /// Credits claimed (basic, plus student when it applies).
    pub credits: Amount,
    pub tax: Amount,
    /// The basic taxpayer credit counted in `credits` (sleva na
    /// poplatníka, § 35ba odst. 1 písm. a) of act 586/1992 Sb.).
    pub basic_credit: Amount,
    /// The student credit counted in `credits`; zero when the settings do
    /// not claim it or the year has none.
    pub student_credit: Amount,
    /// Whether the year has a student credit at all, so the screen can say
    /// why a claimed one was not counted.
    pub student_credit_available: bool,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Default, Serialize)]
pub struct SocialEstimate {
    /// The assessment base used (after minimum and maximum).
    pub base: Amount,
    /// The year's minimum monthly base times the active months.
    pub minimum_base: Amount,
    pub minimum_applied: bool,
    pub maximum_applied: bool,
    /// Secondary activity only: the year's decisive amount after the
    /// reduction for inactive months.
    pub decisive_amount: Option<Amount>,
    pub below_decisive_amount: bool,
    pub insurance: Amount,
    /// Monthly advance from the settings x active months.
    pub advances_paid: Amount,
    /// False when the settings hold no monthly advance (counted as 0).
    pub advances_known: bool,
    /// `insurance - advances_paid`; negative is an overpayment.
    pub balance: Amount,
    /// Monthly advance after the overview (přehled) for the next year.
    pub next_advance: Amount,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Default, Serialize)]
pub struct HealthEstimate {
    pub base: Amount,
    /// Sum of the minimum monthly bases over the active months; zero when
    /// the minimum does not apply.
    pub minimum_base: Amount,
    pub minimum_applied: bool,
    pub insurance: Amount,
    pub advances_paid: Amount,
    pub advances_known: bool,
    pub balance: Amount,
    /// Monthly advance for the next year; zero without the minimum, since
    /// then no advances are paid and the insurance is due after the
    /// overview (VZP-N).
    pub next_advance: Amount,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize)]
pub struct FlatTaxEstimate {
    pub band: u8,
    /// `None` when the year has no stored amounts.
    pub monthly: Option<Amount>,
    pub yearly: Option<Amount>,
    /// The band's income limit for the profile's expense category.
    pub income_limit: Amount,
    pub within_limit: bool,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub struct FlatTaxComparison {
    pub options: Vec<FlatTaxOption>,
    /// Lowest band the income fits, `None` above every band.
    pub lowest_band: Option<u8>,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize)]
pub struct FlatTaxOption {
    pub band: u8,
    pub income_limit: Amount,
    pub monthly: Option<Amount>,
    pub yearly: Option<Amount>,
}

/// Limits to draw as meters.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize)]
pub struct Trackers {
    /// Tax base above which 23 % applies.
    pub higher_rate_threshold: Amount,
    /// Income at which the expense cap starts to bite (cap / rate).
    pub expense_cap_income: Amount,
    /// Decisive amount for a secondary activity, after the reduction for
    /// inactive months.
    pub decisive_amount: Amount,
}

/// The flat expense rate in percent.
pub fn expense_percent(rate: ExpenseRate) -> Decimal {
    Decimal::from(match rate {
        ExpenseRate::Rate80 => 80,
        ExpenseRate::Rate60 => 60,
        ExpenseRate::Rate40 => 40,
        ExpenseRate::Rate30 => 30,
    })
}

/// Months of `year` with the business running: 12, or from the start month
/// to December in the start year (a started month counts whole), or 0 when
/// the business starts after `year`.
pub fn active_months(settings: &ObligationSettings, year: i32) -> u32 {
    match settings.started_on {
        Some(start) if start.year() > year => 0,
        Some(start) if start.year() == year => MONTHS + 1 - start.month(),
        _ => MONTHS,
    }
}

/// Whether the reduced 25 % minimum social base applies in `year`: in the
/// start year and the two following ones (CSSZ-Z).
pub fn reduced_start_applies(settings: &ObligationSettings, year: i32) -> bool {
    settings.reduced_start
        && settings
            .started_on
            .is_some_and(|start| (start.year()..=start.year() + 2).contains(&year))
}

/// Estimates the year. `income` is the money received in `year`; `params`
/// are that year's parameters (possibly borrowed from another year).
///
/// A year before the business starts (`active_months == 0`) has no social
/// or health insurance, no next advances and a decisive amount of 0; the
/// flat tax for it is 0 (0 months). Income tax is still computed from the
/// income, which normally is 0 then.
pub fn estimate(
    settings: &ObligationSettings,
    expense_rate: ExpenseRate,
    income: Amount,
    year: i32,
    params: &YearParams,
) -> Result<YearEstimate> {
    let income = income.max(Amount::ZERO);
    let months = active_months(settings, year);
    let expense_cap = params.expense_cap(expense_rate);
    let expenses = money(percent_of(income, expense_percent(expense_rate)))?.min(expense_cap);
    let tax_base = (income - expenses).max(Amount::ZERO);
    // A year before the business starts has no decisive amount, and below
    // no insurance at all (nothing derived from the minimum floors).
    let decisive_amount = if months == 0 {
        Amount::ZERO
    } else {
        (params.decisive_amount - times(params.decisive_monthly_reduction, MONTHS - months))
            .max(Amount::ZERO)
    };
    let trackers = Trackers {
        higher_rate_threshold: params.higher_rate_threshold,
        expense_cap_income: money(
            expense_cap
                .to_decimal()
                .checked_mul(Decimal::ONE_HUNDRED)
                .and_then(|v| v.checked_div(expense_percent(expense_rate))),
        )?,
        decisive_amount,
    };
    let limits = flat_tax_band_limits(expense_rate);

    let mut result = YearEstimate {
        year,
        tax_regime: settings.tax_regime,
        activity: settings.activity,
        active_months: months,
        income,
        expense_rate,
        expenses,
        expense_cap,
        tax_base,
        income_tax: IncomeTaxEstimate::default(),
        social: SocialEstimate::default(),
        health: HealthEstimate::default(),
        flat_tax: None,
        flat_tax_comparison: None,
        total: Amount::ZERO,
        known_total: None,
        set_aside_share: Decimal::ZERO,
        shown_share: None,
        year_finished: true,
        trackers,
        next_params_estimated: params_for(year.saturating_add(1)).estimated,
    };

    match settings.tax_regime {
        TaxRegime::FlatTax => {
            let band = settings.flat_tax_band;
            let monthly = params.flat_tax_for_band(band);
            let yearly = monthly.map(|m| times(m, months));
            let income_limit = limits
                .get(usize::from(band.saturating_sub(1)))
                .copied()
                .unwrap_or(Amount::ZERO);
            result.flat_tax = Some(FlatTaxEstimate {
                band,
                monthly,
                yearly,
                income_limit,
                within_limit: income <= income_limit,
            });
            result.total = yearly.unwrap_or(Amount::ZERO);
            result.known_total = yearly;
        }
        TaxRegime::Standard => {
            result.income_tax = income_tax(settings, tax_base, params)?;
            if months > 0 {
                result.social = social(settings, tax_base, year, months, decisive_amount, params)?;
                result.health = health(settings, tax_base, months, year, params)?;
            } else {
                // Not in business in `year`: no insurance, no advances, no
                // next advance.
                result.social.decisive_amount = match settings.activity {
                    Activity::Main => None,
                    Activity::Secondary => Some(Amount::ZERO),
                };
            }
            result.flat_tax_comparison = Some(FlatTaxComparison {
                options: (1u8..=3)
                    .zip(limits)
                    .map(|(band, income_limit)| {
                        let monthly = params.flat_tax_for_band(band);
                        FlatTaxOption {
                            band,
                            income_limit,
                            monthly,
                            yearly: monthly.map(|m| times(m, months)),
                        }
                    })
                    .collect(),
                lowest_band: lowest_flat_tax_band(income, limits),
            });
            result.total =
                result.income_tax.tax + result.social.insurance + result.health.insurance;
            result.known_total = Some(result.total);
        }
    }
    result.set_aside_share = share_percent(result.total, income);
    result.shown_share = result.known_total.map(|_| result.set_aside_share);
    Ok(result)
}

fn income_tax(
    settings: &ObligationSettings,
    tax_base: Amount,
    params: &YearParams,
) -> Result<IncomeTaxEstimate> {
    let base_rounded = round_down_to_hundreds(tax_base);
    let lower = base_rounded.min(params.higher_rate_threshold);
    let upper = (base_rounded - lower).max(Amount::ZERO);
    let exact = percent_of(lower, params.tax_rate)
        .zip(percent_of(upper, params.tax_rate_higher))
        .and_then(|(a, b)| a.checked_add(b));
    let tax_before_credits = whole_up(exact)?;
    let student = if settings.student {
        params.student_credit.unwrap_or(Amount::ZERO)
    } else {
        Amount::ZERO
    };
    let credits = params.basic_credit + student;
    Ok(IncomeTaxEstimate {
        base_rounded,
        tax_before_credits,
        credits,
        tax: (tax_before_credits - credits).max(Amount::ZERO),
        basic_credit: params.basic_credit,
        student_credit: student,
        student_credit_available: params.student_credit.is_some(),
    })
}

fn social(
    settings: &ObligationSettings,
    tax_base: Amount,
    year: i32,
    months: u32,
    decisive_amount: Amount,
    params: &YearParams,
) -> Result<SocialEstimate> {
    let next = params_for(year + 1).params;
    // § 5d of act 589/1992 Sb.: the yearly base is rounded up to whole crowns
    // before the rate.
    let share_base = whole_up(percent_of(tax_base, params.social_base_share))?;
    let (minimum_base, decisive, below) = match settings.activity {
        Activity::Main => {
            let monthly = if reduced_start_applies(settings, year) {
                params.social_min_reduced_base
            } else {
                params.social_min_main_year_base
            };
            (times(monthly, months), None, false)
        }
        Activity::Secondary => (
            times(params.social_min_secondary_base, months),
            Some(decisive_amount),
            tax_base < decisive_amount,
        ),
    };
    let (advances_paid, advances_known) = advances(settings.social_advance, months);
    if below {
        return Ok(SocialEstimate {
            decisive_amount: decisive,
            below_decisive_amount: true,
            advances_paid,
            advances_known,
            balance: -advances_paid,
            ..SocialEstimate::default()
        });
    }
    let floored = share_base.max(minimum_base);
    let base = floored.min(params.social_max_base);
    let insurance = whole_up(percent_of(base, params.social_rate))?;
    let minimum_advance = match settings.activity {
        Activity::Main if reduced_start_applies(settings, year + 1) => {
            next.social_min_reduced_advance
        }
        Activity::Main => next.social_min_main_in(1).advance,
        Activity::Secondary => next.social_min_secondary_advance,
    };
    // From the real share of the tax base, not from `base`: this year's
    // minimum must not leak into an advance that has the next year's one.
    // § 14 odst. 13 of act 589/1992 Sb.: the monthly base is rounded up to
    // whole crowns too, then the advance.
    let advance_base = share_base.min(params.social_max_base);
    let monthly_base = whole_up(advance_base.to_decimal().checked_div(Decimal::from(months)))?;
    let next_advance = whole_up(percent_of(monthly_base, params.social_rate))?.max(minimum_advance);
    Ok(SocialEstimate {
        base,
        minimum_base,
        minimum_applied: minimum_base > share_base,
        maximum_applied: floored > params.social_max_base,
        decisive_amount: decisive,
        below_decisive_amount: false,
        insurance,
        advances_paid,
        advances_known,
        balance: insurance - advances_paid,
        next_advance,
    })
}

fn health(
    settings: &ObligationSettings,
    tax_base: Amount,
    months: u32,
    year: i32,
    params: &YearParams,
) -> Result<HealthEstimate> {
    let next = params_for(year + 1).params;
    let share_base = money(percent_of(tax_base, params.health_base_share))?;
    let minimum_base = if settings.health_minimum {
        times(params.health_min_base, months)
    } else {
        Amount::ZERO
    };
    let base = share_base.max(minimum_base);
    let insurance = whole_up(percent_of(base, params.health_rate))?;
    let (advances_paid, advances_known) = advances(settings.health_advance, months);
    let next_advance = if settings.health_minimum {
        // The real share again, then the next year's minimum.
        health_monthly_advance(share_base, params.health_rate, months)?.max(next.health_min_advance)
    } else {
        Amount::ZERO
    };
    Ok(HealthEstimate {
        base,
        minimum_base,
        minimum_applied: minimum_base > share_base,
        insurance,
        advances_paid,
        advances_known,
        balance: insurance - advances_paid,
        next_advance,
    })
}

/// The next health advance: `rate` of the average monthly base
/// (`base / months`), rounded up to whole crowns (VZP-V). Only the result is
/// rounded; the rounded monthly base is a rule of social insurance.
/// Multiplies before dividing so an exact result stays exact.
fn health_monthly_advance(base: Amount, rate: Decimal, months: u32) -> Result<Amount> {
    if months == 0 {
        return Ok(Amount::ZERO);
    }
    whole_up(percent_of(base, rate).and_then(|v| v.checked_div(Decimal::from(months))))
}

/// Advances assumed paid: the monthly advance x active months, and whether
/// the settings knew the advance at all.
fn advances(monthly: Option<Amount>, months: u32) -> (Amount, bool) {
    match monthly {
        Some(advance) => (times(advance, months), true),
        None => (Amount::ZERO, false),
    }
}

/// `total / income` in percent, one decimal, half away from zero
/// [convention: display precision].
fn share_percent(total: Amount, income: Amount) -> Decimal {
    if income <= Amount::ZERO {
        return Decimal::ZERO;
    }
    let share = total
        .to_decimal()
        .checked_mul(Decimal::ONE_HUNDRED)
        .and_then(|v| v.checked_div(income.to_decimal()))
        .unwrap_or(Decimal::ZERO);
    share.round_dp_with_strategy(1, RoundingStrategy::MidpointAwayFromZero)
}

fn times(amount: Amount, months: u32) -> Amount {
    Amount::from_minor(amount.minor().saturating_mul(i64::from(months)))
}

/// An exact product rounded to minor units with the money rule.
fn money(value: Option<Decimal>) -> Result<Amount> {
    value
        .and_then(Amount::from_decimal_rounded)
        .ok_or_else(too_large)
}

/// An exact product rounded up to whole crowns.
fn whole_up(value: Option<Decimal>) -> Result<Amount> {
    value.and_then(round_up_to_whole).ok_or_else(too_large)
}

fn too_large() -> Error {
    Error::Validation(vec![Issue::new(IssueCode::OutOfRange, "income")])
}

#[cfg(test)]
mod tests {
    use super::*;
    use chrono::NaiveDate;

    fn czk(crowns: i64) -> Amount {
        Amount::from_minor(crowns * 100)
    }

    fn run(settings: &ObligationSettings, income: i64, year: i32) -> YearEstimate {
        estimate(
            settings,
            ExpenseRate::Rate60,
            czk(income),
            year,
            params_for(year).params,
        )
        .expect("estimate")
    }

    #[test]
    fn active_months_prorate_the_start_year() {
        let mut s = ObligationSettings::default();
        assert_eq!(active_months(&s, 2027), 12);
        s.started_on = NaiveDate::from_ymd_opt(2027, 4, 30);
        assert_eq!(active_months(&s, 2027), 9);
        assert_eq!(active_months(&s, 2026), 0);
        assert_eq!(active_months(&s, 2028), 12);
    }

    #[test]
    fn started_year_prorates_minimums() {
        let s = ObligationSettings {
            started_on: NaiveDate::from_ymd_opt(2027, 7, 15),
            ..ObligationSettings::default()
        };
        let e = run(&s, 0, 2027);
        assert_eq!(e.active_months, 6);
        assert_eq!(e.social.minimum_base, czk(6 * 18_083));
        assert_eq!(e.health.minimum_base, Amount::from_minor(6 * 2_583_150));
    }

    #[test]
    fn reduced_start_uses_the_25_percent_base() {
        let s = ObligationSettings {
            started_on: NaiveDate::from_ymd_opt(2026, 1, 1),
            reduced_start: true,
            ..ObligationSettings::default()
        };
        let e = run(&s, 0, 2027);
        assert_eq!(e.social.minimum_base, czk(12 * 12_916));
        assert_eq!(e.social.next_advance, czk(3_772));
        // 2029 is the start year + 3: back to the normal minimum.
        assert!(!reduced_start_applies(&s, 2029));
    }

    #[test]
    fn higher_rate_applies_to_the_excess_only() {
        // 60 %: expenses capped at 1 200 000, so the tax base is 2 000 000.
        let e = run(&ObligationSettings::default(), 3_200_000, 2027);
        assert_eq!(e.expenses, czk(1_200_000));
        assert_eq!(e.income_tax.base_rounded, czk(2_000_000));
        // 15 % x 1 859 868 = 278 980.20; 23 % x 140 132 = 32 230.36;
        // 311 210.56 rounded up.
        assert_eq!(e.income_tax.tax_before_credits, czk(311_211));
        assert_eq!(e.income_tax.tax, czk(311_211 - 30_840));
    }

    #[test]
    fn maximum_social_base_caps() {
        let e = estimate(
            &ObligationSettings::default(),
            ExpenseRate::Rate30,
            czk(10_000_000),
            2027,
            params_for(2027).params,
        )
        .expect("estimate");
        assert!(e.social.maximum_applied);
        assert_eq!(e.social.base, czk(2_479_824));
    }

    #[test]
    fn flat_tax_regime_uses_the_band() {
        let s = ObligationSettings {
            tax_regime: TaxRegime::FlatTax,
            flat_tax_band: 2,
            ..ObligationSettings::default()
        };
        let e = run(&s, 1_000_000, 2027);
        let flat = e.flat_tax.expect("flat tax");
        assert_eq!(flat.yearly, Some(czk(12 * 16_745)));
        assert_eq!(e.total, czk(12 * 16_745));
        assert_eq!(e.income_tax.tax, Amount::ZERO);
        assert_eq!(e.social.insurance, Amount::ZERO);
        assert!(e.flat_tax_comparison.is_none());
        // FS-PO: band 2 costs the same in 2026.
        let e = run(&s, 1_000_000, 2026);
        assert_eq!(e.flat_tax.expect("flat").yearly, Some(czk(12 * 16_745)));
        assert_eq!(e.total, czk(12 * 16_745));
    }

    #[test]
    fn set_aside_share_has_one_decimal() {
        assert_eq!(share_percent(czk(1), czk(3)), Decimal::new(333, 1));
        assert_eq!(share_percent(czk(1), Amount::ZERO), Decimal::ZERO);
    }

    #[test]
    fn advances_balance() {
        let s = ObligationSettings {
            social_advance: Some(czk(6_000)),
            health_advance: Some(czk(3_488)),
            ..ObligationSettings::default()
        };
        let e = run(&s, 1_200_000, 2027);
        assert!(e.social.advances_known);
        assert_eq!(e.social.advances_paid, czk(72_000));
        assert_eq!(e.social.balance, czk(77_088 - 72_000));
        assert_eq!(e.health.balance, czk(41_848 - 41_856));
        let e = run(&ObligationSettings::default(), 1_200_000, 2027);
        assert!(!e.social.advances_known);
        assert_eq!(e.social.balance, e.social.insurance);
    }
}
