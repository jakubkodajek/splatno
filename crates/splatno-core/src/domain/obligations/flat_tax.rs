//! Flat-tax band limits (paušální daň, § 2a of the income tax act
//! 586/1992 Sb.). Used by the dashboard's flat-tax tracker and by the
//! obligations estimate; `service::overview` re-exports both functions.

use crate::domain::profile::ExpenseRate;
use crate::money::Amount;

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

/// The lowest flat-tax band (1 to 3) whose income limit `income` stays
/// within.
pub fn lowest_flat_tax_band(income: Amount, limits: [Amount; 3]) -> Option<u8> {
    (1u8..)
        .zip(limits)
        .find(|(_, limit)| income <= *limit)
        .map(|(band, _)| band)
}

/// An amount of whole crowns.
const fn whole_czk(crowns: i64) -> Amount {
    Amount::from_minor(crowns * 100)
}
