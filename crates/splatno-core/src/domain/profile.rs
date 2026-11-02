//! Supplier profile and bank accounts (F1).

use chrono::NaiveDate;
use serde::{Deserialize, Serialize};

use crate::domain::address::Address;
use crate::domain::bank::{self, CzechAccount};
use crate::domain::numbering::NumberPattern;
use crate::domain::tax_ids::{self, IcoCheck};
use crate::domain::vat::VatMode;
use crate::error::{Issue, IssueCode};
use crate::money::Currency;

/// Due days used when nothing else is set. 14 is a common Czech B2B default
/// [no source — common convention]; the statutory fallback is 30 days.
pub const DEFAULT_DUE_DAYS: u32 = 14;
/// Upper bound for any due-days setting.
pub const MAX_DUE_DAYS: u32 = 365;
/// Default numbering pattern: year plus a four-digit counter, e.g. 20260001.
pub const DEFAULT_NUMBER_PATTERN: &str = "{YYYY}{NNNN}";

/// The supplier: the one person Splatno invoices for.
///
/// Saving a profile only checks formats. Whether it is complete enough to
/// issue an invoice is checked at issue time (see
/// [`crate::domain::validation`]), so the first-run setup can be saved in
/// steps.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct Profile {
    pub name: String,
    pub address: Address,
    pub ico: Option<String>,
    pub dic: Option<String>,
    /// e.g. "Fyzická osoba zapsaná v živnostenském rejstříku."
    pub registration_note: String,
    pub email: Option<String>,
    pub phone: Option<String>,
    pub default_due_days: u32,
    pub number_pattern: String,
}

impl Default for Profile {
    fn default() -> Self {
        Profile {
            name: String::new(),
            address: Address::default(),
            ico: None,
            dic: None,
            registration_note: String::new(),
            email: None,
            phone: None,
            default_due_days: DEFAULT_DUE_DAYS,
            number_pattern: DEFAULT_NUMBER_PATTERN.to_owned(),
        }
    }
}

impl Profile {
    /// Trims text and normalizes identifiers; empty optionals become `None`.
    pub fn normalized(mut self) -> Self {
        self.name = self.name.trim().to_owned();
        self.address = self.address.normalized();
        self.ico = normalize_id(self.ico);
        self.dic = normalize_id(self.dic).map(|dic| dic.to_ascii_uppercase());
        self.registration_note = self.registration_note.trim().to_owned();
        self.email = non_empty(self.email);
        self.phone = non_empty(self.phone);
        self.number_pattern = self.number_pattern.trim().to_owned();
        self
    }

    /// Format checks run on save.
    pub fn validate(&self) -> Vec<Issue> {
        let mut issues = Vec::new();
        check_ico_field(self.ico.as_deref(), "profile.ico", &mut issues);
        check_dic_field(self.dic.as_deref(), "profile.dic", &mut issues);
        check_email_field(self.email.as_deref(), "profile.email", &mut issues);
        if !self.address.has_valid_country() {
            issues.push(Issue::new(
                IssueCode::InvalidFormat,
                "profile.address.country",
            ));
        }
        if self.default_due_days > MAX_DUE_DAYS {
            issues.push(Issue::new(
                IssueCode::OutOfRange,
                "profile.default_due_days",
            ));
        }
        if NumberPattern::parse(&self.number_pattern).is_err() {
            issues.push(Issue::new(
                IssueCode::InvalidFormat,
                "profile.number_pattern",
            ));
        }
        issues
    }
}

/// A change of VAT mode that applies from `effective_from` on.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub struct VatModeChange {
    pub mode: VatMode,
    pub effective_from: NaiveDate,
}

/// A bank account invoices can be paid to.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct BankAccount {
    pub id: i64,
    pub label: String,
    /// Czech format `[prefix-]number`, e.g. `19-2000145399` or `2000145399`.
    pub account_number: String,
    /// Four-digit bank code, e.g. `2010` for Fio.
    pub bank_code: String,
    pub iban: Option<String>,
    pub currency: Currency,
    /// The account printed on invoices in its currency.
    pub is_default: bool,
}

/// Data for creating a bank account.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct NewBankAccount {
    pub label: String,
    pub account_number: String,
    pub bank_code: String,
    pub iban: Option<String>,
    pub currency: Currency,
    pub is_default: bool,
}

impl NewBankAccount {
    pub fn normalized(mut self) -> Self {
        self.label = self.label.trim().to_owned();
        self.account_number = tax_ids::normalize(&self.account_number);
        self.bank_code = tax_ids::normalize(&self.bank_code);
        self.iban = normalize_id(self.iban).map(|iban| iban.to_ascii_uppercase());
        self
    }

    /// Checks the account number (shape and ČNB mod-11 checksum), the bank
    /// code and, when given, the IBAN (ISO 13616 checksum).
    pub fn validate(&self) -> Vec<Issue> {
        let mut issues = Vec::new();
        match CzechAccount::parse(&self.account_number) {
            None => issues.push(Issue::new(
                IssueCode::InvalidFormat,
                "bank_account.account_number",
            )),
            Some(account) if !account.has_valid_checksum() => issues.push(Issue::new(
                IssueCode::InvalidChecksum,
                "bank_account.account_number",
            )),
            Some(_) => {}
        }
        if self.bank_code.len() != 4 || !self.bank_code.chars().all(|c| c.is_ascii_digit()) {
            issues.push(Issue::new(
                IssueCode::InvalidFormat,
                "bank_account.bank_code",
            ));
        }
        if let Some(iban) = &self.iban
            && !bank::is_valid_iban(iban)
        {
            issues.push(Issue::new(IssueCode::InvalidChecksum, "bank_account.iban"));
        }
        issues
    }
}

// --- small helpers shared with contacts ------------------------------------

pub(crate) fn non_empty(value: Option<String>) -> Option<String> {
    value.map(|v| v.trim().to_owned()).filter(|v| !v.is_empty())
}

pub(crate) fn normalize_id(value: Option<String>) -> Option<String> {
    value
        .map(|v| tax_ids::normalize(&v))
        .filter(|v| !v.is_empty())
}

pub(crate) fn check_ico_field(ico: Option<&str>, field: &'static str, issues: &mut Vec<Issue>) {
    match ico.map(tax_ids::check_ico) {
        Some(IcoCheck::BadFormat) => issues.push(Issue::new(IssueCode::InvalidFormat, field)),
        Some(IcoCheck::BadChecksum) => issues.push(Issue::new(IssueCode::InvalidChecksum, field)),
        Some(IcoCheck::Valid) | None => {}
    }
}

pub(crate) fn check_dic_field(dic: Option<&str>, field: &'static str, issues: &mut Vec<Issue>) {
    if dic.is_some_and(|d| !tax_ids::is_valid_dic(d)) {
        issues.push(Issue::new(IssueCode::InvalidFormat, field));
    }
}

pub(crate) fn check_email_field(email: Option<&str>, field: &'static str, issues: &mut Vec<Issue>) {
    // Deliberately loose: one '@' with text on both sides and no spaces.
    let ok = |e: &str| {
        e.split_once('@')
            .is_some_and(|(user, host)| !user.is_empty() && host.contains('.'))
            && !e.contains(char::is_whitespace)
    };
    if email.is_some_and(|e| !ok(e)) {
        issues.push(Issue::new(IssueCode::InvalidFormat, field));
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn bank_account_validation() {
        let account = |number: &str, iban: Option<&str>| NewBankAccount {
            label: String::new(),
            account_number: number.into(),
            bank_code: "0800".into(),
            iban: iban.map(Into::into),
            currency: Currency::Czk,
            is_default: true,
        };
        let codes = |a: NewBankAccount| {
            a.validate()
                .into_iter()
                .map(|i| (i.code, i.field))
                .collect::<Vec<_>>()
        };
        assert!(codes(account("19-2000145399", Some("CZ6508000000192000145399"))).is_empty());
        assert_eq!(
            codes(account("2000000001", None)),
            vec![(IssueCode::InvalidChecksum, "bank_account.account_number")]
        );
        assert_eq!(
            codes(account("1234567-2000145399", None)),
            vec![(IssueCode::InvalidFormat, "bank_account.account_number")]
        );
        assert_eq!(
            codes(account("19-2000145399", Some("CZ6608000000192000145399"))),
            vec![(IssueCode::InvalidChecksum, "bank_account.iban")]
        );
    }

    #[test]
    fn profile_validation_reports_each_bad_field() {
        let profile = Profile {
            ico: Some("12345678".into()),
            dic: Some("XX".into()),
            email: Some("no-at-sign".into()),
            number_pattern: "{YYYY}".into(),
            default_due_days: 400,
            ..Profile::default()
        };
        let fields: Vec<_> = profile.validate().iter().map(|i| i.field).collect();
        assert_eq!(
            fields,
            [
                "profile.ico",
                "profile.dic",
                "profile.email",
                "profile.default_due_days",
                "profile.number_pattern"
            ]
        );
    }

    #[test]
    fn normalization() {
        let profile = Profile {
            ico: Some(" 123 456 79 ".into()),
            dic: Some("cz 12345679".into()),
            email: Some("  ".into()),
            ..Profile::default()
        }
        .normalized();
        assert_eq!(profile.ico.as_deref(), Some("12345679"));
        assert_eq!(profile.dic.as_deref(), Some("CZ12345679"));
        assert_eq!(profile.email, None);
        assert!(profile.validate().is_empty());
    }
}
