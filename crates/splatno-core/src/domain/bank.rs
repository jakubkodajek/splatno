//! Czech bank account numbers and IBAN.
//!
//! QR Platba needs the payee account as an IBAN, while Czech users usually
//! know theirs as `prefix-number/bank code`. This module checks the domestic
//! number and derives the IBAN from it.
//!
//! Sources:
//! - Account checksum: ČNB decree 169/2011 Sb., "o pravidlech tvorby čísla
//!   účtu", weights 6, 3, 7, 9, 10, 5, 8, 4, 2, 1 for the number and
//!   10, 5, 8, 4, 2, 1 for the prefix, sum divisible by 11
//!   (<https://www.cnb.cz/cs/platebni-styk/iban/>).
//! - Czech IBAN layout `CZkk BBBB PPPPPP NNNNNNNNNN` (bank code, zero-padded
//!   prefix, zero-padded number) and the ISO 13616 mod-97 check digits (same
//!   ČNB page).

/// Weights for the 10-digit account number, left to right.
const NUMBER_WEIGHTS: [u32; 10] = [6, 3, 7, 9, 10, 5, 8, 4, 2, 1];
/// Weights for the 6-digit prefix, left to right.
const PREFIX_WEIGHTS: [u32; 6] = [10, 5, 8, 4, 2, 1];

/// A Czech account split into its parts. Both parts are digits only.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct CzechAccount<'a> {
    pub prefix: Option<&'a str>,
    pub number: &'a str,
}

impl<'a> CzechAccount<'a> {
    /// Splits `[prefix-]number`. Checks the shape only (prefix up to 6
    /// digits, number 2 to 10 digits).
    pub fn parse(value: &'a str) -> Option<Self> {
        let (prefix, number) = match value.split_once('-') {
            Some((prefix, number)) => (Some(prefix), number),
            None => (None, value),
        };
        let digits = |s: &str, max: usize| {
            !s.is_empty() && s.len() <= max && s.bytes().all(|b| b.is_ascii_digit())
        };
        let shape_ok =
            prefix.is_none_or(|p| digits(p, 6)) && digits(number, 10) && number.len() >= 2;
        shape_ok.then_some(CzechAccount { prefix, number })
    }

    /// True when both parts pass the mod-11 checksum.
    pub fn has_valid_checksum(&self) -> bool {
        let prefix_ok = self
            .prefix
            .is_none_or(|p| weighted_sum(p, &PREFIX_WEIGHTS).is_multiple_of(11));
        prefix_ok && weighted_sum(self.number, &NUMBER_WEIGHTS).is_multiple_of(11)
    }
}

/// Sum of digits times weights, with the digits right-aligned to the weights
/// (missing leading digits count as zeros).
fn weighted_sum(digits: &str, weights: &[u32]) -> u32 {
    let offset = weights.len().saturating_sub(digits.len());
    digits
        .bytes()
        .zip(&weights[offset..])
        .map(|(digit, weight)| u32::from(digit - b'0') * weight)
        .sum()
}

/// Builds the IBAN for a Czech account, e.g. `19-2000145399` at `0800` gives
/// `CZ6508000000192000145399`. Returns `None` if the account or the bank code
/// has the wrong shape. Does not check the domestic checksum.
pub fn czech_iban(account_number: &str, bank_code: &str) -> Option<String> {
    let account = CzechAccount::parse(account_number)?;
    if bank_code.len() != 4 || !bank_code.bytes().all(|b| b.is_ascii_digit()) {
        return None;
    }
    let bban = format!(
        "{bank_code}{:0>6}{:0>10}",
        account.prefix.unwrap_or(""),
        account.number
    );
    let check = 98 - mod97(&format!("{bban}CZ00"))?;
    Some(format!("CZ{check:02}{bban}"))
}

/// True when `iban` (no spaces, upper case) has a valid ISO 13616 checksum.
pub fn is_valid_iban(iban: &str) -> bool {
    let shape_ok = (15..=34).contains(&iban.len())
        && iban
            .bytes()
            .all(|b| b.is_ascii_digit() || b.is_ascii_uppercase())
        && iban.bytes().take(2).all(|b| b.is_ascii_uppercase())
        && iban.bytes().skip(2).take(2).all(|b| b.is_ascii_digit());
    // Move the country code and check digits to the end, then mod 97 == 1.
    shape_ok && mod97(&format!("{}{}", &iban[4..], &iban[..4])) == Some(1)
}

/// ISO 7064 mod 97 over an alphanumeric string, letters counting as 10..35.
/// Processes one digit at a time, so the number never overflows.
fn mod97(value: &str) -> Option<u32> {
    let mut remainder = 0u32;
    for c in value.chars() {
        let n = c.to_digit(36)?;
        remainder = if n < 10 {
            (remainder * 10 + n) % 97
        } else {
            (remainder * 100 + n) % 97
        };
    }
    Some(remainder)
}

/// Groups an IBAN in fours for printing: `CZ65 0800 0000 1920 0014 5399`.
pub fn format_iban(iban: &str) -> String {
    let mut out = String::with_capacity(iban.len() + iban.len() / 4);
    for (index, c) in iban.chars().enumerate() {
        if index > 0 && index % 4 == 0 {
            out.push(' ');
        }
        out.push(c);
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn checksum() {
        // Example account from the SPAYD article on Wikipedia
        // (CZ5855000000001265098001 = 1265098001/5500).
        assert!(CzechAccount::parse("1265098001").is_some_and(|a| a.has_valid_checksum()));
        assert!(CzechAccount::parse("19-2000145399").is_some_and(|a| a.has_valid_checksum()));
        assert!(!CzechAccount::parse("2000000001").is_some_and(|a| a.has_valid_checksum()));
        assert!(!CzechAccount::parse("18-2000145399").is_some_and(|a| a.has_valid_checksum()));
    }

    #[test]
    fn shape() {
        assert!(CzechAccount::parse("1234567-2000145399").is_none());
        assert!(CzechAccount::parse("-2000145399").is_none());
        assert!(CzechAccount::parse("1").is_none());
        assert!(CzechAccount::parse("12345678901").is_none());
    }

    #[test]
    fn iban_from_czech_account() {
        assert_eq!(
            czech_iban("1265098001", "5500").as_deref(),
            Some("CZ5855000000001265098001")
        );
        // ČNB's own example.
        assert_eq!(
            czech_iban("19-2000145399", "0800").as_deref(),
            Some("CZ6508000000192000145399")
        );
        assert_eq!(czech_iban("19-2000145399", "80"), None);
    }

    #[test]
    fn iban_checksum() {
        assert!(is_valid_iban("CZ6508000000192000145399"));
        assert!(is_valid_iban("DE89370400440532013000"));
        assert!(!is_valid_iban("CZ6608000000192000145399"));
        assert!(!is_valid_iban("cz6508000000192000145399"));
        assert!(!is_valid_iban("CZ65"));
    }

    #[test]
    fn iban_grouping() {
        assert_eq!(
            format_iban("CZ6508000000192000145399"),
            "CZ65 0800 0000 1920 0014 5399"
        );
    }
}
