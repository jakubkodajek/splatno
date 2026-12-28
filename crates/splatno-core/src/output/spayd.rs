//! QR Platba payload (SPAYD, Short Payment Descriptor).
//!
//! Format: `SPD*1.0*KEY:value*KEY:value…`. Rules used here, from the Czech
//! Banking Association standard No. 26 as summarised on Wikipedia
//! (<https://en.wikipedia.org/wiki/Short_Payment_Descriptor>):
//!
//! | Key     | Meaning                 | Limit                                  |
//! |---------|-------------------------|----------------------------------------|
//! | `ACC`   | payee IBAN              | required                               |
//! | `AM`    | amount                  | ≤ 10 chars, `[1-9][0-9]*(\.[0-9]{2})?`  |
//! | `CC`    | currency                | ISO 4217                               |
//! | `DT`    | due date                | `YYYYMMDD`                             |
//! | `MSG`   | message for the payee   | ≤ 60 chars, no `*`                     |
//! | `RN`    | payee name              | ≤ 35 chars, no `*`                     |
//! | `X-VS`  | variable symbol         | ≤ 10 digits (Czech payment rules)      |
//!
//! Keys are written in alphabetical order (the canonical order the standard
//! uses for its CRC32), so the same invoice always gives the same string.
//!
//! Free text is reduced to printable ASCII: Czech diacritics are
//! transliterated (as are letters such as `ß` and typographic quotes, so
//! names stay readable), `*` and `%` become spaces, anything else is dropped. The
//! standard allows other characters only percent-encoded; plain ASCII avoids
//! relying on every banking app decoding that correctly [design choice].
//!
//! QR Platba is a CZK domestic payment, so only CZK amounts are encoded
//! (Splatno legal review, 2026-11-02).

use chrono::NaiveDate;

use crate::domain::bank::{self, AccountCheck};
use crate::money::{Amount, Currency};

/// Largest amount `AM` can hold: 10 characters including the dot.
pub const MAX_AMOUNT: Amount = Amount::from_minor(999_999_999);
/// Longest `MSG` value.
pub const MAX_MESSAGE_CHARS: usize = 60;
/// Longest `RN` value.
pub const MAX_NAME_CHARS: usize = 35;
/// Longest variable symbol.
pub const MAX_VARIABLE_SYMBOL_DIGITS: usize = 10;

/// What to pay, to whom. Build the string with [`PaymentRequest::to_spayd`].
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct PaymentRequest<'a> {
    /// Payee IBAN, upper case, no spaces.
    pub iban: &'a str,
    pub amount: Amount,
    pub currency: Currency,
    pub due_date: Option<NaiveDate>,
    pub variable_symbol: Option<&'a str>,
    pub recipient_name: &'a str,
    pub message: &'a str,
}

/// Why no QR Platba can be built for a payment.
#[derive(Debug, Clone, Copy, PartialEq, Eq, thiserror::Error)]
pub enum SpaydError {
    #[error("QR Platba supports only CZK payments")]
    UnsupportedCurrency,
    #[error("amount must be between 1.00 and 9 999 999.99")]
    AmountOutOfRange,
    #[error("payee IBAN is not valid")]
    InvalidIban,
    #[error("variable symbol must be 1 to 10 digits")]
    InvalidVariableSymbol,
}

impl PaymentRequest<'_> {
    /// Builds the SPAYD string, or explains why the payment cannot be one.
    pub fn to_spayd(&self) -> Result<String, SpaydError> {
        if self.currency != Currency::Czk {
            return Err(SpaydError::UnsupportedCurrency);
        }
        // The AM pattern has no leading zero, so the smallest amount is 1.00.
        if self.amount < Amount::from_minor(100) || self.amount > MAX_AMOUNT {
            return Err(SpaydError::AmountOutOfRange);
        }
        if bank::check_iban(self.iban) != AccountCheck::Valid {
            return Err(SpaydError::InvalidIban);
        }
        if let Some(vs) = self.variable_symbol {
            let ok = (1..=MAX_VARIABLE_SYMBOL_DIGITS).contains(&vs.len())
                && vs.bytes().all(|b| b.is_ascii_digit());
            if !ok {
                return Err(SpaydError::InvalidVariableSymbol);
            }
        }

        let mut fields: Vec<(&str, String)> = vec![
            ("ACC", self.iban.to_owned()),
            ("AM", self.amount.to_string()),
            ("CC", self.currency.as_str().to_owned()),
        ];
        if let Some(due) = self.due_date {
            fields.push(("DT", due.format("%Y%m%d").to_string()));
        }
        let message = clean_text(self.message, MAX_MESSAGE_CHARS);
        if !message.is_empty() {
            fields.push(("MSG", message));
        }
        let name = clean_text(self.recipient_name, MAX_NAME_CHARS);
        if !name.is_empty() {
            fields.push(("RN", name));
        }
        if let Some(vs) = self.variable_symbol {
            fields.push(("X-VS", vs.to_owned()));
        }

        let mut out = String::from("SPD*1.0");
        for (key, value) in fields {
            out.push('*');
            out.push_str(key);
            out.push(':');
            out.push_str(&value);
        }
        Ok(out)
    }
}

/// Reduces free text to printable ASCII without `*` and `%`, collapses runs
/// of spaces, trims, and cuts it to `max_chars`.
pub fn clean_text(text: &str, max_chars: usize) -> String {
    let mut out = String::with_capacity(text.len());
    for c in text.chars() {
        let mapped = match c {
            '*' | '%' => ' ',
            c if c.is_whitespace() => ' ',
            ' '..='~' => c,
            'ß' => {
                out.push_str("ss");
                continue;
            }
            'ẞ' => {
                out.push_str("SS");
                continue;
            }
            c => match transliterate(c) {
                Some(plain) => plain,
                None => continue,
            },
        };
        if !(mapped == ' ' && (out.is_empty() || out.ends_with(' '))) {
            out.push(mapped);
        }
    }
    out.truncate(max_chars.min(out.len()));
    out.trim_end().to_owned()
}

/// ASCII replacement for letters with diacritics used in Czech and Slovak,
/// plus a few common in names from other European countries, and for
/// typographic quotes and dashes.
fn transliterate(c: char) -> Option<char> {
    let plain = match c {
        'á' | 'ä' | 'à' | 'â' | 'ą' => 'a',
        'Á' | 'Ä' | 'À' | 'Â' | 'Ą' => 'A',
        'č' | 'ć' | 'ç' => 'c',
        'Č' | 'Ć' | 'Ç' => 'C',
        'ď' | 'đ' => 'd',
        'Ď' | 'Đ' => 'D',
        'é' | 'ě' | 'ë' | 'è' | 'ê' | 'ę' => 'e',
        'É' | 'Ě' | 'Ë' | 'È' | 'Ê' | 'Ę' => 'E',
        'í' | 'ï' | 'î' => 'i',
        'Í' | 'Ï' | 'Î' => 'I',
        'ĺ' | 'ľ' | 'ł' => 'l',
        'Ĺ' | 'Ľ' | 'Ł' => 'L',
        'ň' | 'ń' => 'n',
        'Ň' | 'Ń' => 'N',
        'ó' | 'ö' | 'ô' | 'ő' | 'ø' => 'o',
        'Ó' | 'Ö' | 'Ô' | 'Ő' | 'Ø' => 'O',
        'ř' | 'ŕ' => 'r',
        'Ř' | 'Ŕ' => 'R',
        'š' | 'ś' => 's',
        'Š' | 'Ś' => 'S',
        'ť' => 't',
        'Ť' => 'T',
        'ú' | 'ů' | 'ü' | 'ű' => 'u',
        'Ú' | 'Ů' | 'Ü' | 'Ű' => 'U',
        'ý' | 'ÿ' => 'y',
        'Ý' => 'Y',
        'ž' | 'ź' | 'ż' => 'z',
        'Ž' | 'Ź' | 'Ż' => 'Z',
        '\u{a0}' => ' ',
        '–' | '—' => '-',
        '’' | '‘' | '‚' | '‛' => '\'',
        '“' | '”' | '„' | '‟' => '"',
        _ => return None,
    };
    Some(plain)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn request() -> PaymentRequest<'static> {
        PaymentRequest {
            iban: "CZ5855000000001265098001",
            amount: Amount::from_minor(48_050),
            currency: Currency::Czk,
            due_date: None,
            variable_symbol: Some("1234567890"),
            recipient_name: "",
            message: "PLATBA ZA ZBOZI",
        }
    }

    /// The example string from the Wikipedia article on SPAYD.
    #[test]
    fn golden_wikipedia_example() {
        assert_eq!(
            request().to_spayd().as_deref(),
            Ok(
                "SPD*1.0*ACC:CZ5855000000001265098001*AM:480.50*CC:CZK*MSG:PLATBA ZA ZBOZI*X-VS:1234567890"
            )
        );
    }

    #[test]
    fn golden_invoice() {
        let request = PaymentRequest {
            iban: "CZ6508000000192000145399",
            amount: Amount::from_minor(850_000),
            due_date: NaiveDate::from_ymd_opt(2026, 11, 16),
            variable_symbol: Some("20260001"),
            recipient_name: "Jan Novák – vývoj*software",
            message: "Faktura 20260001",
            ..request()
        };
        assert_eq!(
            request.to_spayd().as_deref(),
            Ok(
                "SPD*1.0*ACC:CZ6508000000192000145399*AM:8500.00*CC:CZK*DT:20261116*MSG:Faktura 20260001*RN:Jan Novak - vyvoj software*X-VS:20260001"
            )
        );
    }

    #[test]
    fn limits() {
        let at = |minor| {
            PaymentRequest {
                amount: Amount::from_minor(minor),
                ..request()
            }
            .to_spayd()
        };
        assert!(at(100).is_ok());
        assert_eq!(at(99), Err(SpaydError::AmountOutOfRange));
        assert!(at(999_999_999).is_ok_and(|s| s.contains("*AM:9999999.99*")));
        assert_eq!(at(1_000_000_000), Err(SpaydError::AmountOutOfRange));

        let eur = PaymentRequest {
            currency: Currency::Eur,
            ..request()
        };
        assert_eq!(eur.to_spayd(), Err(SpaydError::UnsupportedCurrency));

        let long_vs = PaymentRequest {
            variable_symbol: Some("12345678901"),
            ..request()
        };
        assert_eq!(long_vs.to_spayd(), Err(SpaydError::InvalidVariableSymbol));

        let bad_iban = PaymentRequest {
            iban: "CZ5955000000001265098001",
            ..request()
        };
        assert_eq!(bad_iban.to_spayd(), Err(SpaydError::InvalidIban));
    }

    #[test]
    fn text_is_cleaned_and_cut() {
        assert_eq!(clean_text("Žluťoučký kůň", 60), "Zlutoucky kun");
        assert_eq!(clean_text("  a**b%%c  \n d ", 60), "a b c d");
        assert_eq!(clean_text("日本 test", 60), "test");
        let long = "x".repeat(100);
        assert_eq!(
            clean_text(&long, MAX_MESSAGE_CHARS).len(),
            MAX_MESSAGE_CHARS
        );
        assert_eq!(clean_text("abc def", 4), "abc");
    }

    #[test]
    fn letters_and_quotes_without_an_ascii_base_are_transliterated() {
        assert_eq!(
            clean_text("ACME 100% + A:B/ß Øre đ ’ €", 60),
            "ACME 100 + A:B/ss Ore d '"
        );
        assert_eq!(
            clean_text("„Đuro“ ”ø” ‘x’ ‚y‛ STRAẞE", 60),
            "\"Duro\" \"o\" 'x' 'y' STRASSE"
        );
        // A two-letter replacement still respects the limit.
        assert_eq!(clean_text("abcß", 4), "abcs");
    }
}
