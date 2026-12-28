//! Bank account number checks. A typo here sends the customer's money to
//! someone else, so both the Czech account number and the IBAN are verified
//! with their checksums.
//!
//! - Czech account: `[prefix-]number`, prefix up to 6 digits, number 2 to 10
//!   digits of which at least two are not zero (§ 5 odst. 1 písm. b), each with a weighted modulo-11 checksum (ČNB vyhláška
//!   č. 169/2011 Sb., <https://www.cnb.cz/cs/platebni-styk/pravni-predpisy/vyhlaska-c-169-2011-sb/>).
//! - IBAN: ISO 13616, remainder 1 modulo 97 after moving the first four
//!   characters to the end and replacing letters with 10–35
//!   (<https://www.ecbs.org/iban/>). A Czech IBAN is 24 characters: `CZ`,
//!   two check digits, bank code (4), prefix (6) and number (10).

/// Weights for the 6-digit prefix (ČNB 169/2011).
const PREFIX_WEIGHTS: [u32; 6] = [10, 5, 8, 4, 2, 1];
/// Weights for the 10-digit number (ČNB 169/2011).
const NUMBER_WEIGHTS: [u32; 10] = [6, 3, 7, 9, 10, 5, 8, 4, 2, 1];
/// Length of a Czech IBAN.
pub const CZ_IBAN_LEN: usize = 24;

/// Outcome of checking an account number or IBAN.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum AccountCheck {
    Valid,
    BadFormat,
    BadChecksum,
}

/// Checks a Czech account number such as `19-2000145399` or `2000145399`.
pub fn check_czech_account(value: &str) -> AccountCheck {
    let Some((prefix, number)) = split_account(value) else {
        return AccountCheck::BadFormat;
    };
    let prefix_ok = prefix.is_none_or(|p| weighted_mod11_ok(p, &PREFIX_WEIGHTS));
    if prefix_ok && weighted_mod11_ok(number, &NUMBER_WEIGHTS) {
        AccountCheck::Valid
    } else {
        AccountCheck::BadChecksum
    }
}

/// Checks an IBAN in electronic form (no spaces, upper case).
pub fn check_iban(iban: &str) -> AccountCheck {
    let shape_ok = (15..=34).contains(&iban.len())
        && iban
            .chars()
            .all(|c| c.is_ascii_digit() || c.is_ascii_uppercase())
        && iban.chars().take(2).all(|c| c.is_ascii_uppercase())
        && iban.chars().skip(2).take(2).all(|c| c.is_ascii_digit());
    let length_ok = !iban.starts_with("CZ") || iban.len() == CZ_IBAN_LEN;
    if !shape_ok || !length_ok {
        return AccountCheck::BadFormat;
    }
    let (head, tail) = iban.split_at(4);
    if mod97(&format!("{tail}{head}")) == Some(1) {
        AccountCheck::Valid
    } else {
        AccountCheck::BadChecksum
    }
}

/// The Czech IBAN for an account number and bank code, or `None` if the
/// inputs are not well-formed.
pub fn czech_iban(account: &str, bank_code: &str) -> Option<String> {
    let (prefix, number) = split_account(account)?;
    if bank_code.len() != 4 || !bank_code.chars().all(|c| c.is_ascii_digit()) {
        return None;
    }
    let bban = format!("{bank_code}{:0>6}{number:0>10}", prefix.unwrap_or("0"));
    let check = 98 - mod97(&format!("{bban}CZ00"))?;
    Some(format!("CZ{check:02}{bban}"))
}

/// Splits `[prefix-]number` and checks digit counts. The number needs at
/// least two non-zero digits (ČNB 169/2011, § 5 odst. 1 písm. b); without
/// that rule `00` would pass the checksum.
fn split_account(value: &str) -> Option<(Option<&str>, &str)> {
    let all_digits = |s: &str| !s.is_empty() && s.chars().all(|c| c.is_ascii_digit());
    let (prefix, number) = match value.split_once('-') {
        Some((prefix, number)) => (Some(prefix), number),
        None => (None, value),
    };
    let prefix_ok = prefix.is_none_or(|p| all_digits(p) && p.len() <= 6);
    let number_ok = all_digits(number)
        && (2..=10).contains(&number.len())
        && number.chars().filter(|&c| c != '0').count() >= 2;
    (prefix_ok && number_ok).then_some((prefix, number))
}

/// Right-aligns `digits` to the weights and checks `sum % 11 == 0`.
fn weighted_mod11_ok(digits: &str, weights: &[u32]) -> bool {
    let offset = weights.len().saturating_sub(digits.len());
    let sum: u32 = digits
        .chars()
        .filter_map(|c| c.to_digit(10))
        .zip(&weights[offset..])
        .map(|(digit, weight)| digit * weight)
        .sum();
    sum.is_multiple_of(11)
}

/// Remainder modulo 97 of an alphanumeric string, letters as 10–35.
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

#[cfg(test)]
mod tests {
    use super::*;

    // Reference vector: the example account and IBAN published by banks and
    // ČNB, 19-2000145399/0800 = CZ65 0800 0000 1920 0014 5399.
    const EXAMPLE_ACCOUNT: &str = "19-2000145399";
    const EXAMPLE_IBAN: &str = "CZ6508000000192000145399";

    #[test]
    fn czech_account_checksum() {
        assert_eq!(check_czech_account(EXAMPLE_ACCOUNT), AccountCheck::Valid);
        assert_eq!(check_czech_account("2000145399"), AccountCheck::Valid);
        assert_eq!(
            check_czech_account("19-2000145398"),
            AccountCheck::BadChecksum
        );
        assert_eq!(
            check_czech_account("18-2000145399"),
            AccountCheck::BadChecksum
        );
        assert_eq!(
            check_czech_account("1234567-2000145399"),
            AccountCheck::BadFormat
        );
        assert_eq!(check_czech_account("-2000145399"), AccountCheck::BadFormat);
        assert_eq!(check_czech_account("1"), AccountCheck::BadFormat);
        assert_eq!(check_czech_account("12345678901"), AccountCheck::BadFormat);
    }

    #[test]
    fn iban_checksum() {
        assert_eq!(check_iban(EXAMPLE_IBAN), AccountCheck::Valid);
        assert_eq!(
            check_iban("CZ6508000000192000145398"),
            AccountCheck::BadChecksum
        );
        assert_eq!(
            check_iban("CZ650800000019200014539"),
            AccountCheck::BadFormat
        );
        assert_eq!(
            check_iban("cz6508000000192000145399"),
            AccountCheck::BadFormat
        );
        // Generic example from the ECBS/ISO 13616 documentation.
        assert_eq!(check_iban("GB82WEST12345698765432"), AccountCheck::Valid);
    }

    #[test]
    fn builds_czech_iban() {
        assert_eq!(
            czech_iban(EXAMPLE_ACCOUNT, "0800").as_deref(),
            Some(EXAMPLE_IBAN)
        );
        assert_eq!(czech_iban("2000145399", "08x0"), None);
    }

    #[test]
    fn account_number_needs_two_non_zero_digits() {
        for number in ["00", "0000000000", "19-0000000000", "10"] {
            assert_eq!(
                check_czech_account(number),
                AccountCheck::BadFormat,
                "{number}"
            );
            assert_eq!(czech_iban(number, "0800"), None, "{number}");
        }
        assert_eq!(check_czech_account("1000000005"), AccountCheck::Valid);
    }
}
