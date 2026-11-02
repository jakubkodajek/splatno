//! Line and invoice totals. Totals are computed only here; the database
//! stores the result and tests recompute it from the lines.

use std::collections::BTreeMap;

use serde::Serialize;

use crate::domain::invoice::{InvoiceLine, LineInput, StoredTotals};
use crate::domain::vat::VatRate;
use crate::money::{self, Amount};

/// Base and VAT for one VAT rate (the "rekapitulace DPH" block).
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize)]
pub struct RateTotal {
    /// `None` for lines without VAT (non-payer and identified modes).
    pub rate: Option<VatRate>,
    pub base: Amount,
    pub vat: Amount,
}

/// Full breakdown of an invoice's totals.
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub struct Totals {
    pub by_rate: Vec<RateTotal>,
    pub stored: StoredTotals,
}

/// Turns inputs into stored lines with their rounded totals, numbered from 1.
/// Returns `None` if a line total overflows; validation reports which one.
pub fn build_lines(inputs: &[LineInput]) -> Option<Vec<InvoiceLine>> {
    inputs
        .iter()
        .enumerate()
        .map(|(index, input)| {
            Some(InvoiceLine {
                position: u32::try_from(index + 1).ok()?,
                description: input.description.trim().to_owned(),
                quantity: input.quantity.normalize(),
                unit: input.unit.trim().to_owned(),
                unit_price: input.unit_price,
                vat_rate: input.vat_rate,
                total: money::line_total(input.quantity, input.unit_price)?,
            })
        })
        .collect()
}

/// Sums lines per VAT rate; VAT is computed once per rate on the summed base
/// [design choice; matches the per-rate recap printed on Czech tax documents,
/// § 29 odst. 1 písm. i–l of the VAT act].
pub fn compute(lines: &[InvoiceLine]) -> Option<Totals> {
    let mut bases: BTreeMap<Option<VatRate>, Amount> = BTreeMap::new();
    for line in lines {
        *bases.entry(line.vat_rate).or_default() += line.total;
    }

    let mut by_rate = Vec::with_capacity(bases.len());
    for (rate, base) in bases {
        let vat = match rate {
            Some(rate) => money::vat_amount(base, rate.percent())?,
            None => Amount::ZERO,
        };
        by_rate.push(RateTotal { rate, base, vat });
    }

    let base: Amount = by_rate.iter().map(|r| r.base).sum();
    let vat: Amount = by_rate.iter().map(|r| r.vat).sum();
    Some(Totals {
        by_rate,
        stored: StoredTotals {
            base,
            vat,
            total: base + vat,
        },
    })
}

#[cfg(test)]
mod tests {
    use super::*;
    use rust_decimal_macros::dec;

    fn input(quantity: rust_decimal::Decimal, price: i64, rate: Option<u32>) -> LineInput {
        LineInput {
            description: "Work".into(),
            quantity,
            unit: "h".into(),
            unit_price: Amount::from_minor(price),
            vat_rate: rate.and_then(|r| VatRate::new(r.into())),
        }
    }

    #[test]
    fn non_payer_totals_have_no_vat() {
        let lines = build_lines(&[
            input(dec!(10), 80_000, None),
            input(dec!(1.5), 33_333, None),
        ])
        .unwrap_or_default();
        let totals = compute(&lines);
        assert_eq!(
            totals.map(|t| t.stored),
            Some(StoredTotals {
                base: Amount::from_minor(850_000),
                vat: Amount::ZERO,
                total: Amount::from_minor(850_000),
            })
        );
        assert_eq!(lines[1].position, 2);
    }

    #[test]
    fn vat_is_computed_per_rate_on_summed_base() {
        // Three lines of 0.10 at 21 %: per line VAT would be 0.02 × 3 = 0.06,
        // on the summed base 0.30 × 21 % = 0.063 → 0.06. Add a 12 % line.
        let lines = build_lines(&[
            input(dec!(1), 10, Some(21)),
            input(dec!(1), 10, Some(21)),
            input(dec!(1), 10, Some(21)),
            input(dec!(2), 50_000, Some(12)),
        ])
        .unwrap_or_default();
        let totals = compute(&lines).expect("no overflow");
        assert_eq!(totals.by_rate.len(), 2);
        assert_eq!(totals.stored.base, Amount::from_minor(100_030));
        assert_eq!(totals.stored.vat, Amount::from_minor(6 + 12_000));
        assert_eq!(totals.stored.total, Amount::from_minor(100_030 + 12_006));
    }

    #[test]
    fn overflowing_line_is_none() {
        assert_eq!(
            build_lines(&[input(rust_decimal::Decimal::MAX, i64::MAX, None)]),
            None
        );
    }
}
