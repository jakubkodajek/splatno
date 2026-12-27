//! Yearly parameters of income tax, social and health insurance for a sole
//! trader (OSVČ), one table entry per year.
//!
//! Every number carries its source. Keys used in the comments. Verified
//! 2026-12-13:
//!
//! - CSSZ-Z: ČSSZ, "Zálohy na pojistné na důchodové pojištění",
//!   <https://www.cssz.gov.cz/zalohy-na-pojistne-na-duchodove-pojisteni>
//! - CSSZ-K: ČSSZ, "OSVČ v kostce", <https://www.cssz.gov.cz/osvc-v-kostce>
//! - VZP-M: VZP, "Minimální výše záloh",
//!   <https://www.vzp.cz/platci/informace/osvc/zalohy-na-pojistne/minimalni-vyse-zaloh>
//! - VZP-V: VZP, "Výpočet záloh na pojistné",
//!   <https://www.vzp.cz/platci/informace/osvc/zalohy-na-pojistne/vypocet-zaloh-na-pojistne>
//! - ZPMV: ZP MV ČR, "Souhrn změn v platbách pojistného od 1.1.2027",
//!   <https://www.zpmvcr.cz/o-nas/aktuality/souhrn-zmen-v-platbach-pojistneho-od-112027>
//! - FS-P: Finanční správa, "Paušální daň 2027: nové zálohy a možnost využít
//!   režim EET OFF",
//!   <https://financnisprava.gov.cz/cs/financni-sprava/media-a-verejnost/tiskove-zpravy-gfr/tiskove-zpravy-2026/pausalni-dan-2027-nove-zalohy-a-moznost-eet-off>
//! - FS-O: Finanční správa, "Podnikatel (OSVČ)",
//!   <https://financnisprava.gov.cz/cs/dane/dane/dan-z-prijmu/fyzicke-osoby/podnikatel-osvc>
//! - PP-S (secondary source): ČSOB Průvodce podnikáním, "Jaké slevy na dani a
//!   nezdanitelné položky uplatníte v roce 2027?",
//!   <https://www.pruvodcepodnikanim.cz/clanek/slevy-na-dani-a-nezdanitelne-polozky-2027/>
//!
//! Verified 2026-12-27:
//!
//! - CSSZ-P26: ČSSZ, "Pokyny k vyplnění Přehledu OSVČ za rok 2026",
//!   <https://www.cssz.gov.cz/documents/20143/3378110/OSVC_2026_Pokyny%2Bk%2Bvypln%C4%9Bn%C3%AD.pdf/1bfde017-7f6a-6555-5c71-5bdeb4cedb3a>
//! - CSSZ-2027: ČSSZ, key figures for 2027,
//!   <https://www.cssz.gov.cz/web/cz/uvod/-/asset_publisher/GQ48v1KeNe0J/content/id/3375422>
//! - FS-P26: Finanční správa, "Poplatníkům v prvním pásmu paušálního režimu
//!   ... snížení zálohy",
//!   <https://financnisprava.gov.cz/cs/financni-sprava/media-a-verejnost/tiskove-zpravy-gfr/tiskove-zpravy-2026/poplatnikum-v-prvnim-pasmu-pausalniho-rezimu-snizeni-zalohy>
//! - FS-PO: Finanční správa, "Paušální daň: obecné informace",
//!   <https://financnisprava.gov.cz/cs/dane/dane/dan-z-prijmu/pausalni-dan/obecne-informace>
//! - CSSZ-ZM: ČSSZ, "Informace pro OSVČ o změně pojistného na důchodové
//!   pojištění od 1. 7. 2026",
//!   <https://www.cssz.gov.cz/-/informace-pro-osvc-o-zmene-pojistneho-na-duchodove-pojisteni-od-1-7-2026>
//!
//! - NV-2026: nařízení vlády 365/2025 Sb., average wage of 2026
//! - NV-2027: nařízení vlády 177/2026 Sb., average wage of 2027
//! - act 180/2026 Sb.: new § 35bc of act 586/1992 Sb. (student credit)
//!
//! `[derived]` marks a value computed by arithmetic from a sourced one, the
//! way the law defines it; `(secondary)` marks a value only a secondary
//! source confirmed.
//!
//! # How to add a year
//!
//! 1. Copy the latest `const Y20xx: YearParams` block, rename it, and set
//!    `year`.
//! 2. Update every number from the sources above (the ČSSZ and VZP pages
//!    are updated each autumn when the government sets the average wage for
//!    the next year; Finanční správa publishes the flat-tax amounts). Keep a
//!    source key or `[derived: ...]` on each line.
//! 3. Add the constant to [`YEARS`] (oldest first) and extend the tests at
//!    the bottom of this file and in `tests/obligations.rs` with one known
//!    figure of the new year.
//!
//! A year that is not in the table falls back to the nearest known year with
//! `estimated: true`, and the front ends warn that the figures are estimates.

use rust_decimal::Decimal;
use serde::Serialize;

use crate::domain::profile::ExpenseRate;
use crate::money::Amount;

/// A minimum monthly social base and advance valid from `from_month`
/// (1..=12) until the next step.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize)]
pub struct MinimumStep {
    pub from_month: u32,
    pub base: Amount,
    pub advance: Amount,
}

/// One year's parameters. Rates are in percent (29.2 means 29.2 %).
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize)]
pub struct YearParams {
    pub year: i32,
    /// Average wage (průměrná mzda) the minimum bases derive from.
    pub average_wage: Amount,

    pub social_rate: Decimal,
    /// Share of the tax base that is the social assessment base.
    pub social_base_share: Decimal,
    /// Minimum monthly base and advance for a main activity, by month: what
    /// the monthly advances follow. Not the yearly minimum, see
    /// `social_min_main_year_base`.
    pub social_min_main: &'static [MinimumStep],
    /// Monthly base behind the yearly minimum for a main activity: the
    /// year's minimum is this times the months of activity. Separate from
    /// `social_min_main` because in 2026 the lowered base counts for the
    /// whole year, while the advances paid until June did not change
    /// (CSSZ-P26, row 27; act 90/2026 Sb., Čl. II bod 5).
    pub social_min_main_year_base: Amount,
    pub social_min_secondary_base: Amount,
    pub social_min_secondary_advance: Amount,
    /// Reduced minimum for a person starting a main activity (25 %).
    pub social_min_reduced_base: Amount,
    pub social_min_reduced_advance: Amount,
    /// Decisive amount (rozhodná částka) for a secondary activity.
    pub decisive_amount: Amount,
    /// Reduction of the decisive amount per month without activity.
    pub decisive_monthly_reduction: Amount,
    /// Maximum yearly social assessment base.
    pub social_max_base: Amount,

    pub health_rate: Decimal,
    /// Share of the tax base that is the health assessment base.
    pub health_base_share: Decimal,
    pub health_min_base: Amount,
    pub health_min_advance: Amount,

    pub tax_rate: Decimal,
    pub tax_rate_higher: Decimal,
    /// Tax base above this is taxed at `tax_rate_higher` (36 x average wage).
    pub higher_rate_threshold: Amount,
    /// Basic taxpayer credit (sleva na poplatníka).
    pub basic_credit: Amount,
    /// Student credit (sleva na studenta), `None` in years without one.
    pub student_credit: Option<Amount>,

    /// Caps on flat-rate expenses by expense category (§ 7 odst. 7 of act
    /// 586/1992 Sb.).
    pub expense_cap_80: Amount,
    pub expense_cap_60: Amount,
    pub expense_cap_40: Amount,
    pub expense_cap_30: Amount,

    /// Monthly flat tax for bands 1, 2, 3; `None` when not stored.
    pub flat_tax_monthly: Option<[Amount; 3]>,
}

impl YearParams {
    /// The flat-rate expense cap for `rate`.
    pub fn expense_cap(&self, rate: ExpenseRate) -> Amount {
        match rate {
            ExpenseRate::Rate80 => self.expense_cap_80,
            ExpenseRate::Rate60 => self.expense_cap_60,
            ExpenseRate::Rate40 => self.expense_cap_40,
            ExpenseRate::Rate30 => self.expense_cap_30,
        }
    }

    /// The minimum monthly base and advance for a main activity in `month`,
    /// for the advances (the yearly minimum is `social_min_main_year_base`).
    pub fn social_min_main_in(&self, month: u32) -> MinimumStep {
        self.social_min_main
            .iter()
            .rev()
            .find(|step| step.from_month <= month)
            .or(self.social_min_main.first())
            .copied()
            .unwrap_or(MinimumStep {
                from_month: 1,
                base: Amount::ZERO,
                advance: Amount::ZERO,
            })
    }

    /// The monthly flat tax for `band` (1..=3), if the year has amounts.
    pub fn flat_tax_for_band(&self, band: u8) -> Option<Amount> {
        let index = usize::from(band.checked_sub(1)?);
        self.flat_tax_monthly?.get(index).copied()
    }
}

/// Income-tax advances are due only when the last known tax exceeds this
/// (§ 38a odst. 1 of act 586/1992 Sb.; FS-O).
pub const TAX_ADVANCE_LOWER_LIMIT: Amount = czk(30_000);
/// Above this, four quarterly advances of 25 % instead of two of 40 %
/// (§ 38a odst. 1 of act 586/1992 Sb.; FS-O).
pub const TAX_ADVANCE_UPPER_LIMIT: Amount = czk(150_000);

/// The year's parameters and whether they were borrowed from another year.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct ParamsLookup {
    pub params: &'static YearParams,
    /// True when `year` is not in the table and the nearest known year was
    /// used instead.
    pub estimated: bool,
}

/// The parameters for `year`, or those of the nearest known year (the
/// latest for a future year) with `estimated: true`.
pub fn params_for(year: i32) -> ParamsLookup {
    if let Some(params) = YEARS.iter().copied().find(|p| p.year == year) {
        return ParamsLookup {
            params,
            estimated: false,
        };
    }
    let first = YEARS[0];
    let last = YEARS[YEARS.len() - 1];
    ParamsLookup {
        params: if year < first.year { first } else { last },
        estimated: true,
    }
}

/// Every known year, oldest first.
pub const YEARS: &[&YearParams] = &[&Y2026, &Y2027];

const fn czk(crowns: i64) -> Amount {
    Amount::from_minor(crowns * 100)
}

/// Crowns and haléře.
const fn czk_h(crowns: i64, halere: i64) -> Amount {
    Amount::from_minor(crowns * 100 + halere)
}

/// `tenths / 10` percent, e.g. `pct10(292)` is 29.2 %.
const fn pct10(tenths: u32) -> Decimal {
    Decimal::from_parts(tenths, 0, 0, false, 1)
}

/// Flat-rate expense caps (§ 7 odst. 7 of act 586/1992 Sb.; FS-O), the same
/// in 2026 and 2027.
const CAP_80: Amount = czk(1_600_000);
const CAP_60: Amount = czk(1_200_000);
const CAP_40: Amount = czk(800_000);
const CAP_30: Amount = czk(600_000);

const Y2026_SOCIAL_MAIN: &[MinimumStep] = &[
    MinimumStep {
        from_month: 1,
        // [derived: 40 % of the average wage rounded up]
        base: czk(19_587),
        // CSSZ-K; CSSZ-ZM
        advance: czk(5_720),
    },
    MinimumStep {
        from_month: 7,
        // CSSZ-Z
        base: czk(17_139),
        // CSSZ-Z
        advance: czk(5_005),
    },
];

const Y2026: YearParams = YearParams {
    year: 2026,
    // NV-2026: 46 278 x 1.0581, rounded up
    average_wage: czk(48_967),
    // CSSZ-Z
    social_rate: pct10(292),
    // CSSZ-Z
    social_base_share: pct10(550),
    social_min_main: Y2026_SOCIAL_MAIN,
    // CSSZ-P26, row 27: 205 668 a year, less 17 139 per month without a
    // main activity
    social_min_main_year_base: czk(17_139),
    // CSSZ-Z
    social_min_secondary_base: czk(5_387),
    // CSSZ-Z
    social_min_secondary_advance: czk(1_574),
    // CSSZ-Z
    social_min_reduced_base: czk(12_242),
    // CSSZ-Z
    social_min_reduced_advance: czk(3_575),
    // CSSZ-K
    decisive_amount: czk(117_521),
    // CSSZ-K
    decisive_monthly_reduction: czk(9_794),
    // CSSZ-Z
    social_max_base: czk(2_350_416),
    // VZP-V
    health_rate: pct10(135),
    // VZP-V
    health_base_share: pct10(500),
    // VZP-M
    health_min_base: czk_h(24_483, 50),
    // VZP-M
    health_min_advance: czk(3_306),
    // § 16 of act 586/1992 Sb.
    tax_rate: pct10(150),
    // § 16 of act 586/1992 Sb.
    tax_rate_higher: pct10(230),
    // § 16 of act 586/1992 Sb. [derived: 36 x average wage]
    higher_rate_threshold: czk(1_762_812),
    // PP-S (FS-O states the same amount for 2025)
    basic_credit: czk(30_840),
    // No student credit in tax year 2026: § 35bc (act 180/2026 Sb.) applies
    // from 2027
    student_credit: None,
    expense_cap_80: CAP_80,
    expense_cap_60: CAP_60,
    expense_cap_40: CAP_40,
    expense_cap_30: CAP_30,
    // FS-P26 (band 1), FS-PO (bands 2 and 3). Band 1 was cut from 9 984 to
    // 9 162 for the whole year; the advances of January to June were still
    // paid at 9 984, and the difference (6 x 822 = 4 932) is an overpayment.
    // The yearly cost is therefore 12 x 9 162 = 109 944.
    flat_tax_monthly: Some([czk(9_162), czk(16_745), czk(27_139)]),
};

const Y2027_SOCIAL_MAIN: &[MinimumStep] = &[MinimumStep {
    from_month: 1,
    // [derived: 35 % of the average wage rounded up; gives the published
    // advance]
    base: czk(18_083),
    // CSSZ-2027
    advance: czk(5_281),
}];

const Y2027: YearParams = YearParams {
    year: 2027,
    // NV-2027: 48 900 x 1.0565, rounded up
    average_wage: czk(51_663),
    // CSSZ-Z
    social_rate: pct10(292),
    // CSSZ-Z
    social_base_share: pct10(550),
    social_min_main: Y2027_SOCIAL_MAIN,
    // As in Y2027_SOCIAL_MAIN: one minimum for the whole year
    social_min_main_year_base: czk(18_083),
    // [derived: 11 % of the average wage rounded up]
    social_min_secondary_base: czk(5_683),
    // CSSZ-2027
    social_min_secondary_advance: czk(1_660),
    // [derived: 25 % of the average wage rounded up]
    social_min_reduced_base: czk(12_916),
    // CSSZ-2027
    social_min_reduced_advance: czk(3_772),
    // CSSZ-2027. Do not derive it from the rounded average wage: § 10 odst. 2
    // of act 155/1995 Sb. rounds up only the end of 2.4 x 48 900 x 1.0565 =
    // 123 990.84, while 2.4 x 51 663 = 123 991.20 would give 123 992.
    decisive_amount: czk(123_991),
    // [derived: 1/12 of the decisive amount rounded up, as in 2026]
    decisive_monthly_reduction: czk(10_333),
    // [derived: 48 x average wage, as in 2026]
    social_max_base: czk(2_479_824),
    // VZP-V
    health_rate: pct10(135),
    // VZP-V
    health_base_share: pct10(500),
    // ZPMV
    health_min_base: czk_h(25_831, 50),
    // ZPMV
    health_min_advance: czk(3_488),
    // § 16 of act 586/1992 Sb.
    tax_rate: pct10(150),
    // § 16 of act 586/1992 Sb.
    tax_rate_higher: pct10(230),
    // § 16 of act 586/1992 Sb. [derived: 36 x average wage]
    higher_rate_threshold: czk(1_859_868),
    // PP-S (secondary)
    basic_credit: czk(30_840),
    // § 35bc of act 586/1992 Sb., added by act 180/2026 Sb. from tax year 2027
    student_credit: Some(czk(4_020)),
    expense_cap_80: CAP_80,
    expense_cap_60: CAP_60,
    expense_cap_40: CAP_40,
    expense_cap_30: CAP_30,
    // FS-P
    flat_tax_monthly: Some([czk(9_661), czk(16_745), czk(27_139)]),
};

#[cfg(test)]
mod tests {
    use super::*;
    use crate::money::{percent_of, round_up_to_whole};

    #[test]
    fn known_years_are_not_estimated() {
        assert_eq!(params_for(2026).params.year, 2026);
        assert!(!params_for(2026).estimated);
        assert_eq!(params_for(2027).params.year, 2027);
        assert!(!params_for(2027).estimated);
    }

    #[test]
    fn unknown_years_fall_back_to_the_nearest() {
        let later = params_for(2028);
        assert_eq!((later.params.year, later.estimated), (2027, true));
        let earlier = params_for(2020);
        assert_eq!((earlier.params.year, earlier.estimated), (2026, true));
    }

    #[test]
    fn years_are_sorted_and_unique() {
        assert!(YEARS.windows(2).all(|w| w[0].year < w[1].year));
    }

    /// The derived numbers agree with the sourced ones: each minimum advance
    /// is the rate times the minimum base, rounded up.
    #[test]
    fn derived_minimums_match_published_advances() {
        for params in YEARS {
            let advance = |base| {
                round_up_to_whole(percent_of(base, params.social_rate).expect("fits"))
                    .expect("fits")
            };
            for step in params.social_min_main {
                assert_eq!(advance(step.base), step.advance, "{}", params.year);
            }
            assert_eq!(
                advance(params.social_min_secondary_base),
                params.social_min_secondary_advance
            );
            assert_eq!(
                advance(params.social_min_reduced_base),
                params.social_min_reduced_advance
            );
            let health = round_up_to_whole(
                percent_of(params.health_min_base, params.health_rate).expect("fits"),
            )
            .expect("fits");
            assert_eq!(health, params.health_min_advance, "{}", params.year);
            // 36 x and 48 x the average wage; the health minimum is half of it.
            assert_eq!(
                params.higher_rate_threshold.minor(),
                36 * params.average_wage.minor()
            );
            assert_eq!(
                params.social_max_base.minor(),
                48 * params.average_wage.minor()
            );
            assert_eq!(
                params.health_min_base.minor() * 2,
                params.average_wage.minor()
            );
        }
    }

    #[test]
    fn mid_year_step_in_2026() {
        let y = params_for(2026).params;
        assert_eq!(y.social_min_main_in(6).base, czk(19_587));
        assert_eq!(y.social_min_main_in(7).base, czk(17_139));
        assert_eq!(y.social_min_main_in(12).advance, czk(5_005));
    }

    #[test]
    fn flat_tax_bands() {
        let y = params_for(2027).params;
        assert_eq!(y.flat_tax_for_band(1), Some(czk(9_661)));
        assert_eq!(y.flat_tax_for_band(3), Some(czk(27_139)));
        assert_eq!(y.flat_tax_for_band(0), None);
        assert_eq!(y.flat_tax_for_band(4), None);
        assert_eq!(
            params_for(2026).params.flat_tax_for_band(1),
            Some(czk(9_162))
        );
    }
}
