//! Payment and filing deadlines of a sole trader (OSVČ). Pure: `today` is
//! an argument. Source keys as in [`super::params`], plus:
//!
//! - VZP-S: VZP, "Splatnost záloh",
//!   <https://www.vzp.cz/platci/informace/osvc/splatnost-a-dalsi-zasady-pro-platbu-pojistneho/splatnost-zaloh>
//! - VZP-P: VZP, "Přehled o výši daňového základu OSVČ a doplatek
//!   pojistného",
//!   <https://www.vzp.cz/platci/informace/osvc/prehled-o-vysi-danoveho-zakladu-osvc-a-doplatek-pojistneho>
//! - FS-G: Finanční správa, "Daň z příjmů fyzických osob: obecné informace",
//!   <https://financnisprava.gov.cz/cs/dane/dane/dan-z-prijmu/fyzicke-osoby/obecne-informace>
//! - CSSZ-PR: ČSSZ, "Přehled o příjmech a výdajích",
//!   <https://www.cssz.gov.cz/web/cz/prehled-o-prijmech-a-vydajich>
//! - VZP-T: VZP, "Aktuální termíny pro podání přehledu",
//!   <https://www.vzp.cz/platci/informace/osvc/prehled-o-vysi-danoveho-zakladu-osvc-a-doplatek-pojistneho/aktualni-terminy-pro-podani-prehledu>
//! - FO-K (secondary): Fakturaonline, "Daňový kalendář 2027",
//!   <https://www.fakturaonline.cz/podnikateluv-pruvodce/dane/danova-administrativa/danovy-kalendar-2027>
//!
//! Shifting: tax-office and health-insurance deadlines that fall on a
//! Saturday, Sunday or public holiday move to the next working day (§ 33
//! odst. 4 of act 280/2009 Sb.; FO-K shows 3 May 2027 for the electronic
//! return and 10 May 2027 for the April health advance). The overviews
//! (přehledy) are shifted the same way. Social advances are not shifted:
//! ČSSZ counts the day the money is credited, and the earlier date is the
//! safe one.

use chrono::{Datelike, Months, NaiveDate};
use serde::Serialize;

use super::calc::reduced_start_applies;
use super::params::{TAX_ADVANCE_LOWER_LIMIT, TAX_ADVANCE_UPPER_LIMIT, params_for};
use super::{Activity, ObligationSettings, TaxRegime};
use crate::domain::holidays::next_working_day;
use crate::money::{Amount, percent_of, round_up_to_hundreds};
use rust_decimal::Decimal;

/// The balance of social and health insurance is due within this many days
/// after the overview is filed (CSSZ-K, VZP-P). Not a deadline of its own,
/// since it depends on the filing day.
pub const BALANCE_DUE_DAYS: u32 = 8;

text_enum! {
    /// What is due. Front ends word these codes.
    pub enum DeadlineKind {
        /// Monthly social advance, due by the last day of the month it is
        /// for (CSSZ-Z).
        SocialAdvance => "social_advance",
        /// Monthly health advance, due by the 8th of the following month
        /// (VZP-S).
        HealthAdvance => "health_advance",
        /// Income-tax return in the basic period, on paper or electronic,
        /// and the tax payment: 1 April for the previous year (FS-G).
        TaxReturn => "tax_return",
        /// The alternative to `TaxReturn`: an electronic return filed after
        /// 1 April, by 1 May (FS-G).
        TaxReturnElectronic => "tax_return_electronic",
        /// Social-insurance overview (přehled) for the previous year when
        /// the return was filed by 1 April (CSSZ-PR).
        SocialOverviewBasic => "social_overview_basic",
        /// Health-insurance overview (přehled) for the previous year when
        /// the return was filed by 1 April (VZP-T).
        HealthOverviewBasic => "health_overview_basic",
        /// The alternative to `SocialOverviewBasic`: the return was filed
        /// electronically after 1 April (CSSZ-PR).
        SocialOverview => "social_overview",
        /// The alternative to `HealthOverviewBasic`: the return was filed
        /// electronically after 1 April (VZP-T).
        HealthOverview => "health_overview",
        /// Income-tax advance (§ 38a of act 586/1992 Sb.; FS-O).
        IncomeTaxAdvance => "income_tax_advance",
        /// Monthly flat-tax payment, due by the 20th (FS-P).
        FlatTaxAdvance => "flat_tax_advance",
        /// Last day to enter, leave or change the band of the flat tax for
        /// the year: 10 January (FS-P).
        FlatTaxRegistration => "flat_tax_registration",
    }
}

/// What a deadline is for: a month, or a whole year (`month` is `None`).
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize)]
pub struct Period {
    pub year: i32,
    pub month: Option<u32>,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize)]
pub struct Deadline {
    pub kind: DeadlineKind,
    /// The day to act by, after shifting for weekends and holidays.
    pub date: NaiveDate,
    /// The date the rule names, before shifting.
    pub statutory_date: NaiveDate,
    pub period: Period,
    /// Amount to pay, when known.
    pub amount: Option<Amount>,
}

/// Deadlines whose (shifted) date is in `today..=today + horizon_days`,
/// sorted by date.
pub fn upcoming(
    settings: &ObligationSettings,
    today: NaiveDate,
    horizon_days: u32,
) -> Vec<Deadline> {
    let end = today
        .checked_add_days(chrono::Days::new(u64::from(horizon_days)))
        .unwrap_or(today);
    let mut all: Vec<Deadline> = (today.year() - 1..=end.year() + 1)
        .flat_map(|year| for_year(settings, year))
        .filter(|d| (today..=end).contains(&d.date))
        .collect();
    all.sort_by_key(|d| (d.date, kind_order(d.kind), d.period.year, d.period.month));
    all
}

/// Every deadline that belongs to calendar year `year` (monthly ones for its
/// months, yearly ones dated in it), before the business start removed.
pub fn for_year(settings: &ObligationSettings, year: i32) -> Vec<Deadline> {
    let mut out = Vec::new();
    let params = params_for(year).params;

    // Always: the flat-tax entry deadline for this year.
    if let Some(statutory) = ymd(year, 1, 10) {
        out.push(shifted(
            DeadlineKind::FlatTaxRegistration,
            statutory,
            year_period(year),
            None,
        ));
    }

    match settings.tax_regime {
        TaxRegime::FlatTax => {
            let amount = params.flat_tax_for_band(settings.flat_tax_band);
            for month in 1..=12 {
                if let Some(statutory) = ymd(year, month, 20) {
                    out.push(shifted(
                        DeadlineKind::FlatTaxAdvance,
                        statutory,
                        month_period(year, month),
                        amount,
                    ));
                }
            }
        }
        TaxRegime::Standard => {
            standard_monthly(settings, year, &mut out);
            standard_yearly(settings, year, &mut out);
        }
    }

    out.retain(|d| !before_start(settings, d));
    out
}

/// Monthly social and health advances of `year`.
///
/// The amount shown is the saved advance, but never less than the legal
/// minimum of that month: a saved advance is typically the one set by the
/// last overview and stays valid only while it is at least the current
/// minimum, which rises every January (and, in 2026, changed in July):
///
/// - Social, main activity: at least the month's minimum advance, or the
///   reduced one in the start year and the two following ones (CSSZ-Z).
/// - Social, secondary activity: no advances unless a non-zero advance is
///   saved (it pays advances only after a year above the decisive amount,
///   CSSZ-K); a saved one is at least the year's secondary minimum advance
///   (CSSZ-Z). A saved 0 means no advances.
/// - Health, with the minimum base: at least the year's minimum advance
///   (VZP-M). Without the minimum base there are no advances (VZP-N).
fn standard_monthly(settings: &ObligationSettings, year: i32, out: &mut Vec<Deadline>) {
    let params = params_for(year).params;
    let reduced = reduced_start_applies(settings, year);
    for month in 1..=12 {
        let saved = settings.social_advance.unwrap_or(Amount::ZERO);
        let social_amount = match settings.activity {
            Activity::Main if reduced => Some(saved.max(params.social_min_reduced_advance)),
            Activity::Main => Some(saved.max(params.social_min_main_in(month).advance)),
            Activity::Secondary if saved > Amount::ZERO => {
                Some(saved.max(params.social_min_secondary_advance))
            }
            Activity::Secondary => None,
        };
        if let (Some(amount), Some(statutory)) = (social_amount, last_day_of_month(year, month)) {
            out.push(Deadline {
                kind: DeadlineKind::SocialAdvance,
                date: statutory,
                statutory_date: statutory,
                period: month_period(year, month),
                amount: Some(amount),
            });
        }
        // No minimum, no advances (VZP-N).
        if settings.health_minimum {
            let amount = settings
                .health_advance
                .unwrap_or(Amount::ZERO)
                .max(params.health_min_advance);
            if let Some(statutory) = first_of_next_month(year, month).and_then(|d| d.with_day(8)) {
                out.push(shifted(
                    DeadlineKind::HealthAdvance,
                    statutory,
                    month_period(year, month),
                    Some(amount),
                ));
            }
        }
    }
}

/// The tax return, the overviews and the income-tax advances of `year`.
///
/// Splatno does not know when or how the return is filed, so the basic and
/// the electronic dates are separate entries that the front ends word as
/// alternatives. The third one, a tax adviser filing after 1 April (overviews
/// for 2026 by 2 August 2027, CSSZ-P26), is only a hint on the screen.
fn standard_yearly(settings: &ObligationSettings, year: i32, out: &mut Vec<Deadline>) {
    let previous = year_period(year - 1);
    for (month, tax_return, overviews) in [
        (
            4,
            DeadlineKind::TaxReturn,
            [
                DeadlineKind::SocialOverviewBasic,
                DeadlineKind::HealthOverviewBasic,
            ],
        ),
        (
            5,
            DeadlineKind::TaxReturnElectronic,
            [DeadlineKind::SocialOverview, DeadlineKind::HealthOverview],
        ),
    ] {
        let Some(statutory) = ymd(year, month, 1) else {
            continue;
        };
        let filed = shifted(tax_return, statutory, previous, None);
        out.push(filed);
        // The overviews are due one month after the return deadline ends
        // (ČSSZ: "do jednoho měsíce ode dne uplynutí lhůty pro podání
        // daňového přiznání", CSSZ-K; VZP-P), counted from the shifted
        // return deadline and shifted again. 2027: 1 April -> 1 May -> 3 May,
        // and 3 May -> 3 June (CSSZ-P26, CSSZ-PR, VZP-T).
        if let Some(overview) = filed.date.checked_add_months(Months::new(1)) {
            for kind in overviews {
                out.push(shifted(kind, overview, previous, None));
            }
        }
    }
    // Income-tax advances (§ 38a odst. 1 of act 586/1992 Sb.; FS-O), each
    // rounded up to whole hundreds.
    let Some(last_tax) = settings.last_tax else {
        return;
    };
    let (months, percent): (&[u32], u32) = if last_tax > TAX_ADVANCE_UPPER_LIMIT {
        (&[3, 6, 9, 12], 25)
    } else if last_tax > TAX_ADVANCE_LOWER_LIMIT {
        (&[6, 12], 40)
    } else {
        return;
    };
    let amount = percent_of(last_tax, Decimal::from(percent)).and_then(round_up_to_hundreds);
    for &month in months {
        if let Some(statutory) = ymd(year, month, 15) {
            out.push(shifted(
                DeadlineKind::IncomeTaxAdvance,
                statutory,
                year_period(year),
                amount,
            ));
        }
    }
}

/// True when the deadline concerns a time before the business started, or
/// falls (by its statutory date) before the start. The second covers yearly
/// deadlines of the start year, such as income-tax advances due before the
/// start, and the 10 January flat-tax entry (entering the flat tax at the
/// start of a business has its own deadline).
fn before_start(settings: &ObligationSettings, deadline: &Deadline) -> bool {
    let Some(start) = settings.started_on else {
        return false;
    };
    let period_end = match deadline.period.month {
        Some(month) => last_day_of_month(deadline.period.year, month),
        None => ymd(deadline.period.year, 12, 31),
    };
    let ended_before = period_end.is_some_and(|end| end < start);
    ended_before || deadline.statutory_date < start
}

fn shifted(
    kind: DeadlineKind,
    statutory: NaiveDate,
    period: Period,
    amount: Option<Amount>,
) -> Deadline {
    Deadline {
        kind,
        date: next_working_day(statutory),
        statutory_date: statutory,
        period,
        amount,
    }
}

fn kind_order(kind: DeadlineKind) -> usize {
    DeadlineKind::ALL
        .iter()
        .position(|k| *k == kind)
        .unwrap_or(usize::MAX)
}

fn ymd(year: i32, month: u32, day: u32) -> Option<NaiveDate> {
    NaiveDate::from_ymd_opt(year, month, day)
}

fn first_of_next_month(year: i32, month: u32) -> Option<NaiveDate> {
    ymd(year, month, 1)?.checked_add_months(Months::new(1))
}

fn last_day_of_month(year: i32, month: u32) -> Option<NaiveDate> {
    first_of_next_month(year, month)?.pred_opt()
}

fn year_period(year: i32) -> Period {
    Period { year, month: None }
}

fn month_period(year: i32, month: u32) -> Period {
    Period {
        year,
        month: Some(month),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn date(y: i32, m: u32, d: u32) -> NaiveDate {
        NaiveDate::from_ymd_opt(y, m, d).expect("valid date")
    }

    fn czk(crowns: i64) -> Amount {
        Amount::from_minor(crowns * 100)
    }

    fn find(list: &[Deadline], kind: DeadlineKind) -> Vec<Deadline> {
        list.iter().copied().filter(|d| d.kind == kind).collect()
    }

    #[test]
    fn standard_2027_dates() {
        let all = for_year(&ObligationSettings::default(), 2027);
        let one = |kind| find(&all, kind)[0];
        let e = one(DeadlineKind::TaxReturnElectronic);
        assert_eq!(
            (e.statutory_date, e.date),
            (date(2027, 5, 1), date(2027, 5, 3))
        );
        assert_eq!(e.period, year_period(2026));
        let paper = one(DeadlineKind::TaxReturn);
        assert_eq!(paper.date, date(2027, 4, 1));
        let social = one(DeadlineKind::SocialOverview);
        assert_eq!(social.date, date(2027, 6, 3));
        assert_eq!(one(DeadlineKind::HealthOverview).date, date(2027, 6, 3));
        for kind in [
            DeadlineKind::SocialOverviewBasic,
            DeadlineKind::HealthOverviewBasic,
        ] {
            let basic = one(kind);
            assert_eq!(
                (basic.statutory_date, basic.date),
                (date(2027, 5, 1), date(2027, 5, 3))
            );
            assert_eq!(basic.period, year_period(2026));
        }
        let reg = one(DeadlineKind::FlatTaxRegistration);
        assert_eq!(
            (reg.statutory_date, reg.date),
            (date(2027, 1, 10), date(2027, 1, 11))
        );
        let april_health = find(&all, DeadlineKind::HealthAdvance)
            .into_iter()
            .find(|d| d.period.month == Some(4))
            .expect("april");
        assert_eq!(april_health.statutory_date, date(2027, 5, 8));
        assert_eq!(april_health.date, date(2027, 5, 10));
        assert_eq!(april_health.amount, Some(czk(3_488)));
        let social = find(&all, DeadlineKind::SocialAdvance);
        assert_eq!(social.len(), 12);
        // 28 February 2027 is a Sunday; social advances are not shifted.
        assert_eq!(social[1].date, date(2027, 2, 28));
        assert_eq!(social[1].amount, Some(czk(5_281)));
        assert!(find(&all, DeadlineKind::IncomeTaxAdvance).is_empty());
        assert!(find(&all, DeadlineKind::FlatTaxAdvance).is_empty());
    }

    #[test]
    fn social_minimum_changes_in_july_2026() {
        let all = for_year(&ObligationSettings::default(), 2026);
        let social = find(&all, DeadlineKind::SocialAdvance);
        assert_eq!(social[5].amount, Some(czk(5_720)));
        assert_eq!(social[6].amount, Some(czk(5_005)));
    }

    #[test]
    fn no_health_advances_without_minimum_and_none_social_for_secondary() {
        let s = ObligationSettings {
            activity: Activity::Secondary,
            health_minimum: false,
            ..ObligationSettings::default()
        };
        let all = for_year(&s, 2027);
        assert!(find(&all, DeadlineKind::HealthAdvance).is_empty());
        assert!(find(&all, DeadlineKind::SocialAdvance).is_empty());
        assert_eq!(find(&all, DeadlineKind::HealthOverview).len(), 1);
        let s = ObligationSettings {
            social_advance: Some(czk(1_700)),
            ..s
        };
        let social = find(&for_year(&s, 2027), DeadlineKind::SocialAdvance);
        assert_eq!(social.len(), 12);
        assert_eq!(social[0].amount, Some(czk(1_700)));
    }

    #[test]
    fn income_tax_advances_by_last_tax() {
        let two = ObligationSettings {
            last_tax: Some(czk(41_160)),
            ..ObligationSettings::default()
        };
        let adv = find(&for_year(&two, 2027), DeadlineKind::IncomeTaxAdvance);
        assert_eq!(adv.len(), 2);
        assert_eq!(adv[0].date, date(2027, 6, 15));
        // 40 % of 41 160 = 16 464 -> 16 500.
        assert_eq!(adv[0].amount, Some(czk(16_500)));
        // 15 December 2027 is a Wednesday.
        assert_eq!(adv[1].date, date(2027, 12, 15));
        let four = ObligationSettings {
            last_tax: Some(czk(200_000)),
            ..ObligationSettings::default()
        };
        let adv = find(&for_year(&four, 2027), DeadlineKind::IncomeTaxAdvance);
        assert_eq!(adv.len(), 4);
        assert_eq!(adv[0].statutory_date, date(2027, 3, 15));
        assert_eq!(adv[0].amount, Some(czk(50_000)));
        // 15 September 2029 is a Saturday -> Monday 17th.
        let adv = find(&for_year(&four, 2029), DeadlineKind::IncomeTaxAdvance);
        assert_eq!(adv[2].date, date(2029, 9, 17));
        let none = ObligationSettings {
            last_tax: Some(czk(30_000)),
            ..ObligationSettings::default()
        };
        assert!(find(&for_year(&none, 2027), DeadlineKind::IncomeTaxAdvance).is_empty());
    }

    #[test]
    fn flat_tax_regime_has_monthly_payments_only() {
        let s = ObligationSettings {
            tax_regime: TaxRegime::FlatTax,
            flat_tax_band: 1,
            ..ObligationSettings::default()
        };
        let all = for_year(&s, 2027);
        let flat = find(&all, DeadlineKind::FlatTaxAdvance);
        assert_eq!(flat.len(), 12);
        // 20 March 2027 is a Saturday -> Monday 22nd.
        assert_eq!(flat[2].date, date(2027, 3, 22));
        assert_eq!(flat[0].amount, Some(czk(9_661)));
        assert_eq!(all.len(), 13);
    }

    #[test]
    fn nothing_before_the_start() {
        let s = ObligationSettings {
            started_on: Some(date(2027, 3, 15)),
            ..ObligationSettings::default()
        };
        let all = for_year(&s, 2027);
        let social = find(&all, DeadlineKind::SocialAdvance);
        assert_eq!(social.len(), 10);
        assert_eq!(social[0].period.month, Some(3));
        assert!(find(&all, DeadlineKind::TaxReturn).is_empty());
        assert!(find(&all, DeadlineKind::FlatTaxRegistration).is_empty());
        assert_eq!(find(&for_year(&s, 2028), DeadlineKind::TaxReturn).len(), 1);
    }

    #[test]
    fn upcoming_is_sorted_and_bounded() {
        let s = ObligationSettings::default();
        let list = upcoming(&s, date(2027, 4, 28), 14);
        let kinds: Vec<_> = list.iter().map(|d| (d.kind, d.date)).collect();
        assert_eq!(
            kinds,
            [
                (DeadlineKind::SocialAdvance, date(2027, 4, 30)),
                (DeadlineKind::TaxReturnElectronic, date(2027, 5, 3)),
                (DeadlineKind::SocialOverviewBasic, date(2027, 5, 3)),
                (DeadlineKind::HealthOverviewBasic, date(2027, 5, 3)),
                (DeadlineKind::HealthAdvance, date(2027, 5, 10)),
            ]
        );
        // The December health advance is due in January of the next year.
        let list = upcoming(&s, date(2027, 1, 1), 10);
        assert!(list.iter().any(|d| d.kind == DeadlineKind::HealthAdvance
            && d.period == month_period(2026, 12)
            && d.date == date(2027, 1, 8)));
    }
}
