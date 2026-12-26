//! Reading movements from a bank: the token type, the traits for the network
//! and the OS keychain, and the errors.
//!
//! The token is part of the request URL, so nothing here may put a URL, a
//! library's error text or the bank's answer into an error or a log. The
//! error types have no payload to make that impossible.
//!
//! Contract skeleton: reading answers and the HTTP client are not
//! implemented yet.

pub mod fio;
#[cfg(feature = "fio-client")]
mod http;

use std::collections::HashMap;
use std::fmt;
use std::sync::{Mutex, PoisonError};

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

/// Why a request to the bank did not succeed. No payload, see the module
/// documentation. The front ends word [`BankError::code`].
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
    /// Skeleton: refuses every statement.
    pub fn belongs_to(&self, _account: &BankAccount) -> Result<(), BankError> {
        Err(BankError::BadResponse)
    }
}
