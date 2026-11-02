//! VAT modes and rates.
//!
//! The three modes come from the spec's legal-fields table: a non-payer must
//! never show VAT (a non-payer who prints VAT becomes liable to pay it), a
//! payer follows § 29 of the VAT act 235/2004 Sb., and an identified person
//! (identifikovaná osoba) uses the payer's field set but charges no VAT.
//! Source: iDoklad, "Faktura pro neplátce DPH"
//! (<https://www.idoklad.cz/blog/faktura-pro-neplatce-dph-jak-ma-vypadat-a-na-co-si-dat-pozor>).

use rust_decimal::Decimal;
use serde::{Deserialize, Serialize};

text_enum! {
    /// The supplier's VAT status.
    pub enum VatMode {
        /// Neplátce DPH. VAT fields are impossible to fill.
        NonPayer => "non_payer",
        /// Plátce DPH. Every line carries a rate.
        Payer => "payer",
        /// Identifikovaná osoba. No VAT charged; § 29 field set (DIČ printed)
        /// only for customers abroad.
        Identified => "identified",
    }
}

impl VatMode {
    /// Whether invoice lines carry a VAT rate in this mode.
    pub fn charges_vat(self) -> bool {
        self == VatMode::Payer
    }

    /// Whether the invoice uses the § 29 field set (supplier DIČ printed and
    /// required). Chosen per invoice: an identified person invoicing a
    /// domestic customer uses the non-payer field set, and the § 29 set only
    /// for customers abroad (§ 29 odst. 2–3 of the VAT act; Splatno legal
    /// review, 2026-11-02).
    pub fn prints_supplier_dic(self, customer_is_domestic: bool) -> bool {
        match self {
            VatMode::Payer => true,
            VatMode::Identified => !customer_is_domestic,
            VatMode::NonPayer => false,
        }
    }
}

/// A VAT rate in percent, `0 ≤ rate ≤ 100`. `21` means 21 %.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, PartialOrd, Ord, Serialize, Deserialize)]
#[serde(try_from = "Decimal", into = "Decimal")]
pub struct VatRate(Decimal);

impl VatRate {
    pub fn new(percent: Decimal) -> Option<Self> {
        (Decimal::ZERO..=Decimal::ONE_HUNDRED)
            .contains(&percent)
            .then(|| VatRate(percent.normalize()))
    }

    pub fn percent(self) -> Decimal {
        self.0
    }
}

impl TryFrom<Decimal> for VatRate {
    type Error = String;

    fn try_from(value: Decimal) -> Result<Self, Self::Error> {
        VatRate::new(value).ok_or_else(|| format!("VAT rate {value} is outside 0..=100"))
    }
}

impl From<VatRate> for Decimal {
    fn from(rate: VatRate) -> Decimal {
        rate.0
    }
}

impl std::str::FromStr for VatRate {
    type Err = String;

    fn from_str(s: &str) -> Result<Self, Self::Err> {
        let value = Decimal::from_str(s.trim()).map_err(|e| e.to_string())?;
        VatRate::try_from(value)
    }
}

impl std::fmt::Display for VatRate {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        self.0.fmt(f)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use rust_decimal_macros::dec;

    #[test]
    fn rate_range() {
        assert!(VatRate::new(dec!(21)).is_some());
        assert!(VatRate::new(dec!(0)).is_some());
        assert!(VatRate::new(dec!(-1)).is_none());
        assert!(VatRate::new(dec!(100.01)).is_none());
        assert_eq!(
            VatRate::new(dec!(21.00)).map(|r| r.to_string()),
            Some("21".into())
        );
    }

    #[test]
    fn mode_rules() {
        assert!(!VatMode::NonPayer.charges_vat());
        assert!(!VatMode::Identified.charges_vat());
        assert!(VatMode::Payer.charges_vat());
        assert!(!VatMode::NonPayer.prints_supplier_dic(true));
        assert!(!VatMode::NonPayer.prints_supplier_dic(false));
        assert!(!VatMode::Identified.prints_supplier_dic(true));
        assert!(VatMode::Identified.prints_supplier_dic(false));
        assert!(VatMode::Payer.prints_supplier_dic(true));
    }
}
