//! Reading movements from a bank: the token type, the traits for the network
//! and the OS keychain, and the errors.
//!
//! The token is part of the request URL, so nothing here may put a URL, a
//! library's error text or the bank's answer into an error or a log. The
//! error types hold no text to make that impossible.

pub mod fio;
#[cfg(feature = "fio-client")]
mod http;

use std::collections::HashMap;
use std::fmt;
use std::sync::{Mutex, PoisonError};

use chrono::NaiveDate;

use crate::domain::bank::czech_iban;
use crate::domain::bank_movement::NewMovement;
use crate::domain::profile::BankAccount;
use crate::error::{Issue, IssueCode};

/// Length of a Fio token (Fio API Bankovnictví v1.9, import parameters).
pub const TOKEN_CHARS: usize = 64;
/// Field path of token issues.
pub const TOKEN_FIELD: &str = "bank.token";

/// A bank API token. It gives access to every movement of the account, so it
/// has no `Display` or `Serialize`, and `Debug` hides it.
#[derive(Clone, PartialEq, Eq)]
pub struct BankToken(String);

impl BankToken {
    /// Trims and checks the token: exactly [`TOKEN_CHARS`] ASCII letters or
    /// digits. Fio documents the length; the alphabet is our assumption, and
    /// it also makes the token safe inside a URL. The issue never repeats the
    /// input.
    pub fn parse(raw: &str) -> Result<Self, Issue> {
        let token = raw.trim();
        if token.is_empty() {
            return Err(Issue::new(IssueCode::Required, TOKEN_FIELD));
        }
        if token.len() != TOKEN_CHARS || !token.bytes().all(|b| b.is_ascii_alphanumeric()) {
            return Err(Issue::new(IssueCode::InvalidFormat, TOKEN_FIELD));
        }
        Ok(BankToken(token.to_owned()))
    }

    /// The token itself. Only for `bank/fio.rs` (the URL) and
    /// `splatno-keychain` (storing it).
    pub fn expose(&self) -> &str {
        &self.0
    }
}

impl fmt::Debug for BankToken {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str("BankToken(***)")
    }
}

/// Where tokens are kept. The key is `fio:<IBAN>:<currency>`, not the row id:
/// a demo database also has an account 1, and removing its token must not
/// delete the real one.
pub trait SecretStore {
    fn get(&self, key: &str) -> Result<Option<BankToken>, SecretError>;
    fn set(&self, key: &str, token: &BankToken) -> Result<(), SecretError>;
    /// Deleting a missing entry is `Ok`.
    fn delete(&self, key: &str) -> Result<(), SecretError>;
}

/// Why the keychain did not answer. No payload: a store's own error may
/// quote the secret.
#[derive(Debug, Clone, Copy, PartialEq, Eq, thiserror::Error)]
pub enum SecretError {
    /// There is no keychain here, or it failed.
    #[error("the system keychain is not available")]
    Unavailable,
    /// The keychain is locked or refused access.
    #[error("the system keychain is locked or refused access")]
    Locked,
}

/// Tokens in memory, for tests.
#[derive(Debug, Default)]
pub struct MemorySecretStore {
    tokens: Mutex<HashMap<String, BankToken>>,
}

impl MemorySecretStore {
    pub fn new() -> Self {
        Self::default()
    }

    fn tokens(&self) -> std::sync::MutexGuard<'_, HashMap<String, BankToken>> {
        self.tokens.lock().unwrap_or_else(PoisonError::into_inner)
    }
}

impl SecretStore for MemorySecretStore {
    fn get(&self, key: &str) -> Result<Option<BankToken>, SecretError> {
        Ok(self.tokens().get(key).cloned())
    }

    fn set(&self, key: &str, token: &BankToken) -> Result<(), SecretError> {
        self.tokens().insert(key.to_owned(), token.clone());
        Ok(())
    }

    fn delete(&self, key: &str) -> Result<(), SecretError> {
        self.tokens().remove(key);
        Ok(())
    }
}

/// Sends one request to the bank. The real one is
/// [`fio::HttpTransport`] (feature `fio-client`); tests use a fake.
pub trait Transport {
    fn get(&self, request: &fio::FioRequest) -> Result<Reply, TransportFailure>;
}

/// The bank's answer, whatever its status. The body holds private data, so
/// `Debug` shows only its length.
#[derive(Clone, PartialEq, Eq)]
pub struct Reply {
    pub status: u16,
    pub body: Vec<u8>,
}

impl fmt::Debug for Reply {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(
            f,
            "Reply {{ status: {}, body: {} bytes }}",
            self.status,
            self.body.len()
        )
    }
}

/// Why there is no [`Reply`]. No payload: the HTTP library's errors may quote
/// the URL with the token.
#[derive(Debug, Clone, Copy, PartialEq, Eq, thiserror::Error)]
pub enum TransportFailure {
    /// DNS, TLS, timeout, a refused connection.
    #[error("the bank could not be reached")]
    Unavailable,
    /// The body is over the size limit.
    #[error("the bank's answer is too large")]
    TooLarge,
}

/// Why a request to the bank did not succeed. Never holds text, see the
/// module documentation; at most a day. The front ends word
/// [`BankError::code`].
#[derive(Debug, Clone, Copy, PartialEq, Eq, thiserror::Error)]
pub enum BankError {
    /// Our own rule: one request per 30 seconds.
    #[error("the last request to the bank was less than 30 seconds ago")]
    TooSoon,
    /// 409: the token was used within the last 30 seconds.
    #[error("the bank refused a second request within 30 seconds")]
    Busy,
    /// 413: more than 50 000 movements.
    #[error("too many movements for one request")]
    TooManyMovements,
    /// 422: data older than 90 days need an extra authorisation.
    #[error("the bank requires authorisation for movements older than 90 days")]
    HistoryLocked,
    /// 500: the token does not exist or is not active.
    #[error("the bank did not accept the token")]
    TokenRejected,
    /// 404: malformed request.
    #[error("the bank did not understand the request")]
    RequestRefused,
    /// Any other status, or no answer.
    #[error("the bank is not available")]
    Unavailable,
    /// The answer is unreadable, too large or lacks a mandatory field.
    #[error("the bank sent an unexpected answer")]
    BadResponse,
    /// A movement stored under this booking day now has another amount or
    /// currency. One of the two answers is wrong about money.
    #[error("the bank now reports another amount or currency for a movement of {booked_on}")]
    MovementChanged { booked_on: NaiveDate },
    #[error("the token belongs to another account")]
    AccountMismatch,
    #[error("the account at the bank has another currency")]
    CurrencyMismatch,
    #[error("no token is stored for this account")]
    TokenMissing,
    #[error("the system keychain is not available")]
    KeychainUnavailable,
    #[error("the system keychain is locked or refused access")]
    KeychainLocked,
}

impl BankError {
    /// Stable code, passed on by [`crate::Error::code`].
    pub fn code(self) -> &'static str {
        match self {
            BankError::TooSoon => "bank_too_soon",
            BankError::Busy => "bank_busy",
            BankError::TooManyMovements => "bank_too_many_movements",
            BankError::HistoryLocked => "bank_history_locked",
            BankError::TokenRejected => "bank_token_rejected",
            BankError::RequestRefused => "bank_request_refused",
            BankError::Unavailable => "bank_unavailable",
            BankError::BadResponse => "bank_bad_response",
            BankError::MovementChanged { .. } => "bank_movement_changed",
            BankError::AccountMismatch => "bank_account_mismatch",
            BankError::CurrencyMismatch => "bank_currency_mismatch",
            BankError::TokenMissing => "bank_token_missing",
            BankError::KeychainUnavailable => "keychain_unavailable",
            BankError::KeychainLocked => "keychain_locked",
        }
    }
}

impl From<SecretError> for BankError {
    fn from(error: SecretError) -> Self {
        match error {
            SecretError::Unavailable => BankError::KeychainUnavailable,
            SecretError::Locked => BankError::KeychainLocked,
        }
    }
}

/// A bank's answer for one period, read and checked, independent of the
/// provider. The account fields are kept as sent, for
/// [`Statement::belongs_to`].
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Statement {
    pub iban: Option<String>,
    pub account_id: Option<String>,
    pub bank_code: Option<String>,
    pub currency: String,
    pub movements: Vec<NewMovement>,
}

impl Statement {
    /// Checks that the statement is for `account`:
    /// [`BankError::AccountMismatch`], [`BankError::CurrencyMismatch`], or
    /// [`BankError::BadResponse`] if it does not say which account it is for.
    ///
    /// Every field that is present must agree. The IBAN alone is enough;
    /// without it the account number and the bank code are needed.
    pub fn belongs_to(&self, account: &BankAccount) -> Result<(), BankError> {
        let expected = czech_iban(&account.account_number, &account.bank_code)
            .ok_or(BankError::AccountMismatch)?;
        let iban = self.iban.as_deref().map(|iban| {
            let compact: String = iban.chars().filter(|c| !c.is_whitespace()).collect();
            compact.to_ascii_uppercase()
        });
        let from_number = self
            .account_id
            .as_deref()
            .and_then(|id| iban_of_account_id(id, &account.bank_code));

        let bank_differs = self
            .bank_code
            .as_deref()
            .is_some_and(|code| code != account.bank_code);
        let iban_differs = iban.as_ref().is_some_and(|iban| *iban != expected);
        let number_differs = from_number.as_ref().is_some_and(|iban| *iban != expected);
        if bank_differs || iban_differs || number_differs {
            return Err(BankError::AccountMismatch);
        }
        if iban.is_none() && (from_number.is_none() || self.bank_code.is_none()) {
            return Err(BankError::BadResponse);
        }
        if self.currency != account.currency.as_str() {
            return Err(BankError::CurrencyMismatch);
        }
        Ok(())
    }
}

/// The IBAN of an account number as the bank writes it: `[prefix-]number`, or
/// 11 to 16 digits whose last 10 are the number. `None` for any other form.
fn iban_of_account_id(account_id: &str, bank_code: &str) -> Option<String> {
    let digits_only = account_id.bytes().all(|b| b.is_ascii_digit());
    if digits_only && (11..=16).contains(&account_id.len()) {
        let (prefix, number) = account_id.split_at(account_id.len() - 10);
        czech_iban(&format!("{prefix}-{number}"), bank_code)
    } else {
        czech_iban(account_id, bank_code)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::money::Currency;

    /// 64 characters, obviously not a real token.
    const TOKEN: &str = "FakeTokenFakeTokenFakeTokenFakeTokenFakeTokenFakeTokenFakeTokenF";
    const IBAN: &str = "CZ8920100000001000000005";
    const OTHER_IBAN: &str = "CZ6720100000001000000013";

    // --- AC-18: token input ---------------------------------------------------

    #[test]
    fn token_is_trimmed() {
        for raw in [
            TOKEN.to_owned(),
            format!("  {TOKEN}\t"),
            format!("{TOKEN}\n"),
            format!("{TOKEN}\r\n"),
        ] {
            assert_eq!(BankToken::parse(&raw).expect("token").expose(), TOKEN);
        }
    }

    #[test]
    fn empty_token_is_required() {
        for raw in ["", "   ", "\r\n"] {
            let issue = BankToken::parse(raw).expect_err("empty");
            assert_eq!(
                (issue.code, issue.field),
                (IssueCode::Required, "bank.token")
            );
        }
    }

    #[test]
    fn malformed_token_is_refused_without_repeating_it() {
        let short = &TOKEN[..63];
        for raw in [
            short.to_owned(),
            format!("{TOKEN}F"),
            format!("{short}/"),
            format!("{short}?"),
            format!("{short}%"),
            format!("{short}."),
            format!("{} {}", &TOKEN[..32], &TOKEN[..31]),
            // 64 bytes but not 64 letters, and 64 letters that are not ASCII.
            format!("{}ž", &TOKEN[..62]),
            "ž".repeat(64),
            format!("https://fioapi.fio.cz/v1/rest/periods/{TOKEN}/"),
        ] {
            let issue = BankToken::parse(&raw).expect_err("malformed");
            assert_eq!(
                (issue.code, issue.field),
                (IssueCode::InvalidFormat, "bank.token")
            );
            let text = format!("{issue:?}");
            assert!(!text.contains(&TOKEN[..9]), "{text}");
        }
    }

    // --- AC-17: nothing prints the token ------------------------------------------

    #[test]
    fn debug_hides_tokens_and_bodies() {
        let token = BankToken::parse(TOKEN).expect("token");
        assert_eq!(format!("{token:?}"), "BankToken(***)");
        let store = MemorySecretStore::new();
        store.set("fio:demo:CZK", &token).expect("set");
        assert!(!format!("{store:?}").contains("FakeToken"));
        let reply = Reply {
            status: 200,
            body: b"Jan Demo".to_vec(),
        };
        let text = format!("{reply:?}");
        assert!(!text.contains("Jan"), "{text}");
        // Not even as a list of byte values.
        assert!(!text.contains("74, 97"), "{text}");
    }

    #[test]
    fn memory_store_keeps_keys_apart_and_forgets() {
        let token = BankToken::parse(TOKEN).expect("token");
        let store = MemorySecretStore::new();
        store.set("a", &token).expect("set");
        assert_eq!(store.get("a"), Ok(Some(token)));
        assert_eq!(store.get("b"), Ok(None));
        assert_eq!(store.delete("b"), Ok(()));
        assert_eq!(store.delete("a"), Ok(()));
        assert_eq!(store.get("a"), Ok(None));
    }

    // --- AC-5: codes ----------------------------------------------------------------

    #[test]
    fn error_codes_are_stable() {
        for (error, code) in [
            (BankError::TooSoon, "bank_too_soon"),
            (BankError::Busy, "bank_busy"),
            (BankError::TooManyMovements, "bank_too_many_movements"),
            (BankError::HistoryLocked, "bank_history_locked"),
            (BankError::TokenRejected, "bank_token_rejected"),
            (BankError::RequestRefused, "bank_request_refused"),
            (BankError::Unavailable, "bank_unavailable"),
            (BankError::BadResponse, "bank_bad_response"),
            (
                BankError::MovementChanged {
                    booked_on: NaiveDate::default(),
                },
                "bank_movement_changed",
            ),
            (BankError::AccountMismatch, "bank_account_mismatch"),
            (BankError::CurrencyMismatch, "bank_currency_mismatch"),
            (BankError::TokenMissing, "bank_token_missing"),
            (SecretError::Unavailable.into(), "keychain_unavailable"),
            (SecretError::Locked.into(), "keychain_locked"),
        ] {
            assert_eq!(crate::Error::from(error).code(), code);
        }
    }

    // --- AC-10: the account check -------------------------------------------------------

    fn account() -> BankAccount {
        BankAccount {
            id: 1,
            label: "Main".into(),
            account_number: "1000000005".into(),
            bank_code: "2010".into(),
            iban: None,
            currency: Currency::Czk,
            is_default: true,
        }
    }

    fn statement(iban: Option<&str>, account_id: Option<&str>, bank: Option<&str>) -> Statement {
        Statement {
            iban: iban.map(Into::into),
            account_id: account_id.map(Into::into),
            bank_code: bank.map(Into::into),
            currency: "CZK".into(),
            movements: Vec::new(),
        }
    }

    #[test]
    fn statement_of_the_same_account_is_accepted() {
        for (iban, account_id, bank) in [
            (Some(IBAN), Some("1000000005"), Some("2010")),
            (Some(IBAN), None, None),
            (Some("cz89 2010 0000 0010 0000 0005"), None, None),
            // `accountId` padded to 16 digits (the document's "16n").
            (Some(IBAN), Some("0000001000000005"), Some("2010")),
            // An `accountId` in an unknown form does not outweigh the IBAN.
            (Some(IBAN), Some("n/a"), Some("2010")),
            // Without an IBAN the number and the bank code decide.
            (None, Some("1000000005"), Some("2010")),
        ] {
            let statement = statement(iban, account_id, bank);
            assert_eq!(statement.belongs_to(&account()), Ok(()), "{statement:?}");
        }
    }

    #[test]
    fn account_with_a_prefix_is_compared_whole() {
        // The published example account 19-2000145399/0800.
        let account = BankAccount {
            account_number: "19-2000145399".into(),
            bank_code: "0800".into(),
            ..account()
        };
        for account_id in ["19-2000145399", "192000145399", "0000192000145399"] {
            let same = statement(None, Some(account_id), Some("0800"));
            assert_eq!(same.belongs_to(&account), Ok(()), "{account_id}");
        }
        let without_prefix = statement(None, Some("2000145399"), Some("0800"));
        assert_eq!(
            without_prefix.belongs_to(&account),
            Err(BankError::AccountMismatch)
        );
    }

    #[test]
    fn statement_of_another_account_is_refused() {
        for (iban, account_id, bank) in [
            (Some(OTHER_IBAN), Some("1000000013"), Some("2010")),
            (Some(OTHER_IBAN), None, None),
            // Any one field that disagrees is enough.
            (Some(OTHER_IBAN), Some("1000000005"), Some("2010")),
            (Some(IBAN), Some("1000000013"), Some("2010")),
            (Some(IBAN), Some("1000000005"), Some("0800")),
            (None, Some("1000000013"), Some("2010")),
            (None, Some("1000000005"), Some("0800")),
        ] {
            let statement = statement(iban, account_id, bank);
            assert_eq!(
                statement.belongs_to(&account()),
                Err(BankError::AccountMismatch),
                "{statement:?}"
            );
        }
    }

    #[test]
    fn statement_without_an_account_is_a_bad_response() {
        assert_eq!(
            statement(Some(IBAN), None, None).belongs_to(&account()),
            Ok(())
        );
        assert_eq!(
            statement(None, None, None).belongs_to(&account()),
            Err(BankError::BadResponse)
        );
    }

    #[test]
    fn statement_in_another_currency_is_refused() {
        let mut statement = statement(Some(IBAN), Some("1000000005"), Some("2010"));
        statement.currency = "EUR".into();
        assert_eq!(
            statement.belongs_to(&account()),
            Err(BankError::CurrencyMismatch)
        );
        let euro = BankAccount {
            currency: Currency::Eur,
            ..account()
        };
        assert_eq!(statement.belongs_to(&euro), Ok(()));
    }
}
