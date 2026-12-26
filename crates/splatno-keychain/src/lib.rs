//! The operating system's keychain as a [`SecretStore`] for bank tokens:
//! Keychain on macOS, Credential Manager on Windows, Secret Service on Linux.
//!
//! A crate of its own, used by the desktop app and the CLI only, so the core
//! and the MCP server do not depend on any keychain.
//!
//! Contract skeleton: every call reports [`SecretError::Unavailable`] until
//! the stores are wired up.

use splatno_core::bank::{BankToken, SecretError, SecretStore};

/// The service name tokens are filed under in the keychain.
pub const SERVICE: &str = "cz.splatno.bank";

/// The keychain of the logged-in user. Creating it touches nothing; the
/// system store is opened on each call, so an unavailable keychain matters
/// only when a token is needed.
#[derive(Debug, Clone, Copy, Default)]
pub struct OsKeychain;

impl OsKeychain {
    pub fn new() -> Self {
        OsKeychain
    }
}

impl SecretStore for OsKeychain {
    fn get(&self, _key: &str) -> Result<Option<BankToken>, SecretError> {
        Err(SecretError::Unavailable)
    }

    fn set(&self, _key: &str, _token: &BankToken) -> Result<(), SecretError> {
        Err(SecretError::Unavailable)
    }

    fn delete(&self, _key: &str) -> Result<(), SecretError> {
        Err(SecretError::Unavailable)
    }
}
