//! Number and date formatting for printed documents.
//!
//! The template receives finished strings, so all locale rules live here and
//! are unit-tested. Czech uses a comma for decimals and a space between
//! thousands (ÚJČ AV ČR, Internetová jazyková příručka, "Psaní čísel",
//! <https://prirucka.ujc.cas.cz/?id=791>). Thousands are separated by a
//! no-break space so an amount never wraps.

use chrono::NaiveDate;
use rust_decimal::Decimal;

use crate::domain::language::Language;
use crate::domain::vat::VatRate;
use crate::money::{Amount, Currency};

/// No-break space.
const NBSP: char = '\u{a0}';

/// `8 500,00 Kč` (cs) or `8,500.00 CZK` (en).
pub fn money(amount: Amount, currency: Currency, language: Language) -> String {
    let number = amount_number(amount, language);
    let unit = match (currency, language) {
        (Currency::Czk, Language::Czech) => "Kč",
        (Currency::Eur, _) => "EUR",
        (Currency::Czk, Language::English) => "CZK",
    };
    format!("{number}{NBSP}{unit}")
}

/// The number part of an amount with two decimals: `8 500,00` or `8,500.00`.
pub fn amount_number(amount: Amount, language: Language) -> String {
    let minor = amount.minor();
    let sign = if minor < 0 { "-" } else { "" };
    let abs = minor.unsigned_abs();
    let whole = group_thousands(abs / 100, language);
    let cents = abs % 100;
    let decimal = decimal_mark(language);
    format!("{sign}{whole}{decimal}{cents:02}")
}

/// A quantity without trailing zeros: `1,5` or `1.5`; `10` stays `10`.
pub fn quantity(value: Decimal, language: Language) -> String {
    let text = value.normalize().to_string();
    match language {
        Language::Czech => text.replace('.', ","),
        Language::English => text,
    }
}

/// `21 %` (cs, with a no-break space) or `21%` (en).
pub fn vat_rate(rate: VatRate, language: Language) -> String {
    let number = quantity(rate.percent(), language);
    match language {
        Language::Czech => format!("{number}{NBSP}%"),
        Language::English => format!("{number}%"),
    }
}

/// `2. 11. 2026` (cs) or `2 Nov 2026` (en).
pub fn date(value: NaiveDate, language: Language) -> String {
    match language {
        Language::Czech => value.format("%-d. %-m. %Y").to_string(),
        Language::English => value.format("%-d %b %Y").to_string(),
    }
}

/// Groups an IBAN in fours for printing: `CZ65 0800 0000 1920 0014 5399`.
pub fn iban(iban: &str) -> String {
    let mut out = String::with_capacity(iban.len() + iban.len() / 4);
    for (index, c) in iban.chars().enumerate() {
        if index > 0 && index.is_multiple_of(4) {
            out.push(' ');
        }
        out.push(c);
    }
    out
}

fn decimal_mark(language: Language) -> char {
    match language {
        Language::Czech => ',',
        Language::English => '.',
    }
}

fn group_thousands(value: u64, language: Language) -> String {
    let separator = match language {
        Language::Czech => NBSP,
        Language::English => ',',
    };
    let digits = value.to_string();
    let mut out = String::with_capacity(digits.len() + digits.len() / 3);
    for (index, c) in digits.chars().enumerate() {
        if index > 0 && (digits.len() - index).is_multiple_of(3) {
            out.push(separator);
        }
        out.push(c);
    }
    out
}

#[cfg(test)]
mod tests {
    use rust_decimal_macros::dec;

    use super::*;

    #[test]
    fn money_formats() {
        let a = Amount::from_minor(123_456_789);
        assert_eq!(
            money(a, Currency::Czk, Language::Czech),
            "1\u{a0}234\u{a0}567,89\u{a0}Kč"
        );
        assert_eq!(
            money(a, Currency::Czk, Language::English),
            "1,234,567.89\u{a0}CZK"
        );
        assert_eq!(
            amount_number(Amount::from_minor(5), Language::Czech),
            "0,05"
        );
        assert_eq!(
            amount_number(Amount::from_minor(-100_000), Language::English),
            "-1,000.00"
        );
        assert_eq!(
            amount_number(Amount::from_minor(99_900), Language::Czech),
            "999,00"
        );
    }

    #[test]
    fn quantities_and_rates() {
        assert_eq!(quantity(dec!(1.50), Language::Czech), "1,5");
        assert_eq!(quantity(dec!(10), Language::English), "10");
        let rate = VatRate::new(dec!(21)).expect("rate");
        assert_eq!(vat_rate(rate, Language::Czech), "21\u{a0}%");
        assert_eq!(vat_rate(rate, Language::English), "21%");
    }

    #[test]
    fn iban_grouping() {
        assert_eq!(
            iban("CZ6508000000192000145399"),
            "CZ65 0800 0000 1920 0014 5399"
        );
    }

    #[test]
    fn dates() {
        let d = NaiveDate::from_ymd_opt(2026, 11, 2).expect("date");
        assert_eq!(date(d, Language::Czech), "2. 11. 2026");
        assert_eq!(date(d, Language::English), "2 Nov 2026");
    }
}
