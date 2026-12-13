//! Money, currencies and every rounding rule in Splatno.
//!
//! Amounts are integer minor units (haléře, cents) wrapped in [`Amount`].
//! Anything that multiplies (quantity × price, base × VAT rate) goes through
//! [`Decimal`] and is rounded back to minor units here and nowhere else.
//!
//! Rounding rule: half away from zero to 2 decimal places (0.005 → 0.01,
//! -0.005 → -0.01). This is the usual commercial rounding
//! [no source — common convention]; VAT-payer specific rounding (§ 37 of the
//! VAT act) can be revisited when VAT-payer mode is built (F20, v2).

use std::fmt;
use std::iter::Sum;
use std::ops::{Add, AddAssign, Neg, Sub};
use std::str::FromStr;

use rust_decimal::prelude::ToPrimitive;
use rust_decimal::{Decimal, RoundingStrategy};
use serde::{Deserialize, Serialize};

/// Decimal places of every supported currency.
pub const MINOR_DIGITS: u32 = 2;

/// The single rounding strategy used for money.
pub const ROUNDING: RoundingStrategy = RoundingStrategy::MidpointAwayFromZero;

/// Largest absolute amount accepted on one line or as a unit price:
/// 1 000 000 000 000.00 (10^14 minor units). Far above any real invoice, and
/// low enough that sums of [`crate::domain::invoice::MAX_LINES`] lines can
/// never overflow `i64`.
pub const MAX_ABS_MINOR: i64 = 100_000_000_000_000;

text_enum! {
    /// Invoice currency. CZK is the default; EUR arrives with F7 (v1).
    pub enum Currency {
        Czk => "CZK",
        Eur => "EUR",
    }
}

/// An amount of money in minor units (1 CZK = 100 haléřů).
///
/// The currency is not part of the value; it belongs to the invoice or the
/// bank account that holds the amount.
#[derive(
    Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash, Default, Serialize, Deserialize,
)]
#[serde(transparent)]
pub struct Amount(i64);

impl Amount {
    pub const ZERO: Amount = Amount(0);

    pub const fn from_minor(minor: i64) -> Self {
        Amount(minor)
    }

    pub const fn minor(self) -> i64 {
        self.0
    }

    pub fn to_decimal(self) -> Decimal {
        Decimal::new(self.0, MINOR_DIGITS)
    }

    /// Rounds `value` to minor units. Returns `None` if it does not fit.
    pub fn from_decimal_rounded(value: Decimal) -> Option<Self> {
        let rounded = value.round_dp_with_strategy(MINOR_DIGITS, ROUNDING);
        let minor = rounded.checked_mul(Decimal::ONE_HUNDRED)?;
        minor.to_i64().map(Amount)
    }

    /// Converts an exact decimal (at most 2 decimal places) without rounding.
    pub fn from_decimal_exact(value: Decimal) -> Option<Self> {
        if value.normalize().scale() > MINOR_DIGITS {
            return None;
        }
        Self::from_decimal_rounded(value)
    }

    pub fn is_zero(self) -> bool {
        self.0 == 0
    }

    pub fn is_within_limit(self) -> bool {
        self.0.checked_abs().is_some_and(|abs| abs <= MAX_ABS_MINOR)
    }
}

impl fmt::Display for Amount {
    /// Plain decimal with two places and a dot, e.g. `1234.50`.
    /// Locale-aware formatting belongs to the front ends.
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(f, "{:.2}", self.to_decimal())
    }
}

/// Error returned when text is not a valid amount.
#[derive(Debug, Clone, PartialEq, Eq, thiserror::Error)]
#[error("invalid amount {0:?}: expected a number with at most 2 decimal places")]
pub struct ParseAmountError(pub String);

impl FromStr for Amount {
    type Err = ParseAmountError;

    /// Parses `1234`, `1234.5` or `-12.30`. More than two decimal places is an
    /// error rather than a silent rounding.
    fn from_str(s: &str) -> Result<Self, Self::Err> {
        let error = || ParseAmountError(s.to_owned());
        let value = Decimal::from_str(s.trim()).map_err(|_| error())?;
        Amount::from_decimal_exact(value).ok_or_else(error)
    }
}

impl Add for Amount {
    type Output = Amount;
    fn add(self, rhs: Amount) -> Amount {
        Amount(self.0 + rhs.0)
    }
}

impl AddAssign for Amount {
    fn add_assign(&mut self, rhs: Amount) {
        self.0 += rhs.0;
    }
}

impl Sub for Amount {
    type Output = Amount;
    fn sub(self, rhs: Amount) -> Amount {
        Amount(self.0 - rhs.0)
    }
}

impl Neg for Amount {
    type Output = Amount;
    fn neg(self) -> Amount {
        Amount(-self.0)
    }
}

impl Sum for Amount {
    fn sum<I: Iterator<Item = Amount>>(iter: I) -> Amount {
        iter.fold(Amount::ZERO, Add::add)
    }
}

/// `quantity × unit_price`, rounded to minor units.
///
/// Returns `None` on overflow; callers turn that into a validation issue.
pub fn line_total(quantity: Decimal, unit_price: Amount) -> Option<Amount> {
    let exact = quantity.checked_mul(unit_price.to_decimal())?;
    Amount::from_decimal_rounded(exact)
}

/// VAT on `base` at `rate_percent` (21 means 21 %), rounded to minor units.
pub fn vat_amount(base: Amount, rate_percent: Decimal) -> Option<Amount> {
    let exact = base
        .to_decimal()
        .checked_mul(rate_percent)?
        .checked_div(Decimal::ONE_HUNDRED)?;
    Amount::from_decimal_rounded(exact)
}

/// One crown in minor units.
const MINOR_PER_WHOLE: i64 = 100;
/// One hundred crowns in minor units.
const MINOR_PER_HUNDRED: i64 = 100 * MINOR_PER_WHOLE;

/// `value` (crowns) rounded up to whole crowns (towards positive infinity).
///
/// Social and health insurance and their advances are rounded up to whole
/// crowns: § 14 odst. 8 and § 15 of act 589/1992 Sb. (social), § 8 and § 15
/// of act 592/1992 Sb. (health), and the income tax by § 146 odst. 1 of act
/// 280/2009 Sb. [no source fetched; the published minimum advances match
/// rounding up]. Returns `None` if it does not fit.
pub fn round_up_to_whole(value: Decimal) -> Option<Amount> {
    let whole = value.ceil();
    Amount::from_decimal_exact(whole)
}

/// `value` (crowns) rounded up to whole hundreds of crowns.
///
/// Income-tax advances are rounded up to whole hundreds (Finanční správa,
/// "Podnikatel (OSVČ)",
/// <https://financnisprava.gov.cz/cs/dane/dane/dan-z-prijmu/fyzicke-osoby/podnikatel-osvc>).
pub fn round_up_to_hundreds(value: Decimal) -> Option<Amount> {
    let hundreds = value.checked_div(Decimal::ONE_HUNDRED)?.ceil();
    Amount::from_decimal_exact(hundreds.checked_mul(Decimal::ONE_HUNDRED)?)
}

/// `amount` rounded down to whole hundreds of crowns (towards zero for
/// positive amounts, towards negative infinity otherwise).
///
/// The income-tax base is rounded down to whole hundreds of crowns (§ 16 of
/// act 586/1992 Sb.) [no source fetched; the usual worked examples match].
pub fn round_down_to_hundreds(amount: Amount) -> Amount {
    Amount(amount.0.div_euclid(MINOR_PER_HUNDRED) * MINOR_PER_HUNDRED)
}

/// `amount × percent / 100`, exact (not rounded), for the obligation rules
/// that round with their own rule afterwards.
pub fn percent_of(amount: Amount, percent: Decimal) -> Option<Decimal> {
    amount
        .to_decimal()
        .checked_mul(percent)?
        .checked_div(Decimal::ONE_HUNDRED)
}

#[cfg(test)]
mod tests {
    use super::*;
    use rust_decimal_macros::dec;

    #[test]
    fn obligation_rounding_helpers() {
        assert_eq!(round_up_to_whole(dec!(41847.03)), Some(Amount(4_184_800)));
        assert_eq!(round_up_to_whole(dec!(77088)), Some(Amount(7_708_800)));
        assert_eq!(round_up_to_whole(dec!(0)), Some(Amount(0)));
        assert_eq!(round_up_to_hundreds(dec!(16464)), Some(Amount(1_650_000)));
        assert_eq!(round_up_to_hundreds(dec!(16400)), Some(Amount(1_640_000)));
        assert_eq!(
            round_down_to_hundreds(Amount(48_009_999)),
            Amount(48_000_000)
        );
        assert_eq!(round_down_to_hundreds(Amount(0)), Amount(0));
        assert_eq!(
            percent_of(Amount(48_000_000), dec!(15)),
            Some(dec!(72000.00))
        );
    }

    #[test]
    fn rounds_half_away_from_zero() {
        assert_eq!(Amount::from_decimal_rounded(dec!(0.005)), Some(Amount(1)));
        assert_eq!(Amount::from_decimal_rounded(dec!(0.004)), Some(Amount(0)));
        assert_eq!(Amount::from_decimal_rounded(dec!(-0.005)), Some(Amount(-1)));
        assert_eq!(Amount::from_decimal_rounded(dec!(2.675)), Some(Amount(268)));
    }

    #[test]
    fn line_total_multiplies_and_rounds() {
        // 1.5 h × 333.33 = 499.995 → 500.00
        assert_eq!(line_total(dec!(1.5), Amount(33_333)), Some(Amount(50_000)));
        // 3 × 0.10 = 0.30 exactly, no float error
        assert_eq!(line_total(dec!(3), Amount(10)), Some(Amount(30)));
        // credit-note style negative quantity
        assert_eq!(line_total(dec!(-2), Amount(1_050)), Some(Amount(-2_100)));
    }

    #[test]
    fn vat_amount_rounds() {
        // 21 % of 99.99 = 20.9979 → 21.00
        assert_eq!(vat_amount(Amount(9_999), dec!(21)), Some(Amount(2_100)));
        // 12 % of 0.04 = 0.0048 → 0.00
        assert_eq!(vat_amount(Amount(4), dec!(12)), Some(Amount(0)));
    }

    #[test]
    fn overflow_is_none_not_panic() {
        assert_eq!(line_total(Decimal::MAX, Amount(i64::MAX)), None);
        assert_eq!(Amount::from_decimal_rounded(Decimal::MAX), None);
    }

    #[test]
    fn parses_and_displays() {
        assert_eq!("1234.5".parse::<Amount>(), Ok(Amount(123_450)));
        assert_eq!(" -12.30 ".parse::<Amount>(), Ok(Amount(-1_230)));
        assert!("1.234".parse::<Amount>().is_err());
        assert!("abc".parse::<Amount>().is_err());
        assert_eq!(Amount(123_450).to_string(), "1234.50");
        assert_eq!(Amount(-5).to_string(), "-0.05");
    }

    #[test]
    fn limit_check() {
        assert!(Amount(MAX_ABS_MINOR).is_within_limit());
        assert!(!Amount(MAX_ABS_MINOR + 1).is_within_limit());
        assert!(!Amount(i64::MIN).is_within_limit());
    }

    #[test]
    fn currency_round_trips_through_text() {
        for currency in Currency::ALL {
            assert_eq!(currency.as_str().parse::<Currency>(), Ok(*currency));
        }
    }
}
