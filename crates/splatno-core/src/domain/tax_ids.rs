//! Czech company identifiers: IČO and DIČ.
//!
//! IČO is 8 digits; the last one is a check digit computed with weights
//! 8, 7, 6, 5, 4, 3, 2 over the first seven digits, modulo 11
//! (ARES documentation on IČO validation,
//! <https://ares.gov.cz/stranky/vyvojar-info>, and
//! <https://cs.wikipedia.org/wiki/Identifikační_číslo_osoby>).

/// Removes whitespace so `"123 45 679"` and `"12345679"` compare equal.
pub fn normalize(raw: &str) -> String {
    raw.chars().filter(|c| !c.is_whitespace()).collect()
}

/// Outcome of checking an IČO.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum IcoCheck {
    Valid,
    /// Not exactly eight digits.
    BadFormat,
    /// Eight digits, wrong check digit.
    BadChecksum,
}

/// Checks a normalized IČO (see [`normalize`]).
pub fn check_ico(ico: &str) -> IcoCheck {
    let digits: Vec<u32> = ico.chars().filter_map(|c| c.to_digit(10)).collect();
    if ico.len() != 8 || digits.len() != 8 {
        return IcoCheck::BadFormat;
    }
    let weighted_sum: u32 = digits[..7]
        .iter()
        .zip((2..=8).rev())
        .map(|(digit, weight)| digit * weight)
        .sum();
    let expected = (11 - weighted_sum % 11) % 10;
    if digits[7] == expected {
        IcoCheck::Valid
    } else {
        IcoCheck::BadChecksum
    }
}

/// Checks the shape of a normalized DIČ: a two-letter country prefix followed
/// by 2 to 12 alphanumeric characters. For `CZ` it must be 8 to 10 digits
/// (Czech DIČ is "CZ" + IČO or birth number, Finanční správa,
/// <https://financnisprava.gov.cz/cs/dane/dane/dan-z-pridane-hodnoty/registrace-k-dph>).
pub fn is_valid_dic(dic: &str) -> bool {
    let Some((prefix, rest)) = dic.split_at_checked(2) else {
        return false;
    };
    if !prefix.chars().all(|c| c.is_ascii_uppercase()) {
        return false;
    }
    if prefix == "CZ" {
        (8..=10).contains(&rest.len()) && rest.chars().all(|c| c.is_ascii_digit())
    } else {
        (2..=12).contains(&rest.len()) && rest.chars().all(|c| c.is_ascii_alphanumeric())
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    // Generated demo numbers, not real companies.
    #[test]
    fn ico_checksum() {
        assert_eq!(check_ico("12345679"), IcoCheck::Valid);
        assert_eq!(check_ico("12345678"), IcoCheck::BadChecksum);
        // remainder 0 → check digit 1
        assert_eq!(check_ico("00000001"), IcoCheck::Valid);
        // remainder 1 → check digit 0: 1000000 → 8 % 11 = 8 → 3; pick 0000007x:
        // 7*2 = 14, 14 % 11 = 3, check = 8
        assert_eq!(check_ico("00000078"), IcoCheck::Valid);
        // 6*2 = 12, 12 % 11 = 1, check = 0
        assert_eq!(check_ico("00000060"), IcoCheck::Valid);
    }

    #[test]
    fn ico_format() {
        assert_eq!(check_ico("1234567"), IcoCheck::BadFormat);
        assert_eq!(check_ico("123456789"), IcoCheck::BadFormat);
        assert_eq!(check_ico("1234567a"), IcoCheck::BadFormat);
        assert_eq!(check_ico(""), IcoCheck::BadFormat);
        assert_eq!(check_ico(&normalize(" 123 456 79 ")), IcoCheck::Valid);
    }

    #[test]
    fn dic_format() {
        assert!(is_valid_dic("CZ12345679"));
        assert!(is_valid_dic("CZ9001011234"));
        assert!(!is_valid_dic("CZ1234567"));
        assert!(!is_valid_dic("cz12345679"));
        assert!(!is_valid_dic("12345679"));
        assert!(is_valid_dic("DE123456789"));
        assert!(!is_valid_dic("C"));
        assert!(!is_valid_dic("ČZ12345679"));
    }
}
