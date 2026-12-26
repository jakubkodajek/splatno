//! The operating system's keychain as a [`SecretStore`] for bank tokens:
//! Keychain on macOS, Credential Manager on Windows, Secret Service on Linux.
//!
//! A crate of its own, used by the desktop app and the CLI only, so the core
//! and the MCP server do not depend on any keychain.
//!
//! `keyring_core::Error` never leaves this crate and is never printed: some
//! of its variants carry the stored bytes. [`SecretError`] has no payload.

use keyring_core::{Entry, Error};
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
    fn get(&self, key: &str) -> Result<Option<BankToken>, SecretError> {
        read(&system::entry(key).map_err(secret_error)?)
    }

    fn set(&self, key: &str, token: &BankToken) -> Result<(), SecretError> {
        write(&system::entry(key).map_err(secret_error)?, token)
    }

    fn delete(&self, key: &str) -> Result<(), SecretError> {
        remove(&system::entry(key).map_err(secret_error)?)
    }
}

/// An entry that does not hold a well-formed token (edited by hand in the
/// system's password manager) counts as missing: the user is asked to enter
/// the token again, which replaces it.
fn read(entry: &Entry) -> Result<Option<BankToken>, SecretError> {
    match entry.get_password() {
        Ok(password) => Ok(BankToken::parse(&password).ok()),
        Err(Error::NoEntry) => Ok(None),
        Err(error) => Err(secret_error(error)),
    }
}

fn write(entry: &Entry, token: &BankToken) -> Result<(), SecretError> {
    entry.set_password(token.expose()).map_err(secret_error)
}

fn remove(entry: &Entry) -> Result<(), SecretError> {
    match entry.delete_credential() {
        Ok(()) | Err(Error::NoEntry) => Ok(()),
        Err(error) => Err(secret_error(error)),
    }
}

/// Reduces a store's error to "locked" or "unavailable" and drops the rest.
/// `NoEntry` is handled by the callers, because it is not a failure there.
fn secret_error(error: Error) -> SecretError {
    match error {
        Error::NoStorageAccess(_) => SecretError::Locked,
        Error::PlatformFailure(source) if system::is_refusal(source.as_ref()) => {
            SecretError::Locked
        }
        // Includes "no Secret Service", a damaged entry and variants added
        // later (the enum is non-exhaustive).
        _ => SecretError::Unavailable,
    }
}

type Source = dyn std::error::Error + Send + Sync + 'static;

/// Each platform's part: `entry` opens the store and names the entry (which
/// neither reads nor writes it), `is_refusal` recognises refusals the store
/// crate reports as a general platform failure.
#[cfg(target_os = "linux")]
mod system {
    use keyring_core::{Entry, Result};
    use zbus_secret_service_keyring_store::Store;

    use super::{SERVICE, Source};

    pub(super) fn entry(key: &str) -> Result<Entry> {
        let store: std::sync::Arc<keyring_core::CredentialStore> = Store::new()?;
        Entry::new_in_store(&store, SERVICE, key)
    }

    /// The store already reports a locked keyring and a dismissed prompt as
    /// `NoStorageAccess`.
    pub(super) fn is_refusal(_source: &Source) -> bool {
        false
    }
}

#[cfg(target_os = "macos")]
mod system {
    use apple_native_keyring_store::keychain::{Store, decode_error};
    use keyring_core::{Entry, Error, Result};

    use super::{SERVICE, Source};

    pub(super) fn entry(key: &str) -> Result<Entry> {
        let store: std::sync::Arc<keyring_core::CredentialStore> = Store::new()?;
        Entry::new_in_store(&store, SERVICE, key)
    }

    /// The user or the system refused access. Codes from Apple's
    /// `SecBase.h` and `MacErrors.h`.
    pub(super) fn is_refusal(source: &Source) -> bool {
        const USER_CANCELED: i32 = -128;
        const AUTH_FAILED: i32 = -25293;
        const INTERACTION_NOT_ALLOWED: i32 = -25308;
        const INTERACTION_REQUIRED: i32 = -25315;
        source_of(decode_error, source).is_some_and(|error| {
            matches!(
                error.code(),
                USER_CANCELED | AUTH_FAILED | INTERACTION_NOT_ALLOWED | INTERACTION_REQUIRED
            )
        })
    }

    /// `source` as the error type `decode_error` takes. That type belongs to
    /// `security-framework`, which the store crate does not re-export;
    /// inferring it saves a dependency that would have to match its version.
    fn source_of<E: std::error::Error + 'static>(
        _decode: fn(E) -> Error,
        source: &Source,
    ) -> Option<&E> {
        source.downcast_ref()
    }

    #[cfg(test)]
    mod tests {
        use super::*;

        #[test]
        fn a_dismissed_prompt_is_a_refusal() {
            fn failure<E: From<i32>>(decode: fn(E) -> Error, code: i32) -> Error {
                decode(E::from(code))
            }
            for (code, refusal) in [(-128, true), (-25293, true), (-25308, true), (-50, false)] {
                let Error::PlatformFailure(source) = failure(decode_error, code) else {
                    panic!("{code} is mapped by the store itself");
                };
                assert_eq!(is_refusal(source.as_ref()), refusal, "{code}");
            }
        }
    }
}

#[cfg(windows)]
mod system {
    use std::collections::HashMap;

    use keyring_core::{Entry, Result};
    use windows_native_keyring_store::Store;

    use super::{SERVICE, Source};

    pub(super) fn entry(key: &str) -> Result<Entry> {
        let store: std::sync::Arc<keyring_core::CredentialStore> = Store::new()?;
        // The default, "enterprise", would copy the token to other computers
        // through a roaming profile.
        let modifiers = HashMap::from([("persistence", "local")]);
        Entry::new_in_store_with_modifiers(&store, SERVICE, key, &modifiers)
    }

    /// The store already reports a missing logon session as
    /// `NoStorageAccess`; Credential Manager has no lock of its own.
    pub(super) fn is_refusal(_source: &Source) -> bool {
        false
    }
}

/// Splatno supports the three systems above; elsewhere there is no keychain.
#[cfg(not(any(target_os = "linux", target_os = "macos", windows)))]
mod system {
    use keyring_core::{Entry, Error, Result};

    use super::Source;

    pub(super) fn entry(_key: &str) -> Result<Entry> {
        Err(Error::NoDefaultStore)
    }

    pub(super) fn is_refusal(_source: &Source) -> bool {
        false
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// Entries are found again only under the same name, so it may not change
    /// between releases.
    #[test]
    fn service_name_is_stable() {
        assert_eq!(SERVICE, "cz.splatno.bank");
    }

    /// Without a Secret Service (a server, cron) every call answers
    /// "unavailable" instead of hanging, panicking or pretending there is no
    /// token. The bus address can only be changed for a new process, so the
    /// test starts itself again. It never reaches a real keychain.
    #[cfg(target_os = "linux")]
    #[test]
    fn missing_secret_service_is_unavailable() {
        const CHILD: &str = "SPLATNO_KEYCHAIN_TEST_CHILD";
        if std::env::var_os(CHILD).is_some() {
            let token = BankToken::parse(&"F".repeat(64)).expect("token");
            let keychain = OsKeychain::new();
            assert_eq!(keychain.get("test"), Err(SecretError::Unavailable));
            assert_eq!(keychain.set("test", &token), Err(SecretError::Unavailable));
            assert_eq!(keychain.delete("test"), Err(SecretError::Unavailable));
            return;
        }
        let output = std::process::Command::new(std::env::current_exe().expect("test binary"))
            .args(["--exact", "tests::missing_secret_service_is_unavailable"])
            .env(CHILD, "1")
            .env(
                "DBUS_SESSION_BUS_ADDRESS",
                "unix:path=/nonexistent/splatno-test-bus",
            )
            .output()
            .expect("start the child test");
        assert!(output.status.success(), "{output:?}");
        // Guards against a renamed test that would run nothing.
        let text = String::from_utf8_lossy(&output.stdout);
        assert!(text.contains("1 passed"), "{text}");
    }

    // --- Error mapping, with keyring-core's in-memory mock -----------------

    const TOKEN: &str = "FakeTokenFakeTokenFakeTokenFakeTokenFakeTokenFakeTokenFakeTokenF";

    fn mock_entry() -> Entry {
        let store: std::sync::Arc<keyring_core::CredentialStore> =
            keyring_core::mock::Store::new().expect("mock store");
        Entry::new_in_store(&store, SERVICE, "fio:demo:CZK").expect("entry")
    }

    /// The next call on `entry` fails with `error`.
    fn fail_next(entry: &Entry, error: Error) {
        let cred: &keyring_core::mock::Cred =
            entry.as_any().downcast_ref().expect("mock credential");
        cred.set_error(error);
    }

    fn platform() -> keyring_core::error::PlatformError {
        TOKEN.into()
    }

    /// One of every error. Several quote the token, as a real store might.
    fn failures() -> Vec<(Error, SecretError)> {
        use SecretError::{Locked, Unavailable};
        vec![
            (Error::NoStorageAccess(platform()), Locked),
            (Error::PlatformFailure(platform()), Unavailable),
            (Error::BadEncoding(TOKEN.into()), Unavailable),
            (Error::BadDataFormat(TOKEN.into(), platform()), Unavailable),
            (Error::BadStoreFormat(TOKEN.into()), Unavailable),
            (Error::TooLong(TOKEN.into(), 1), Unavailable),
            (Error::Invalid(TOKEN.into(), TOKEN.into()), Unavailable),
            (Error::Ambiguous(Vec::new()), Unavailable),
            (Error::NoDefaultStore, Unavailable),
            (Error::NotSupportedByStore(TOKEN.into()), Unavailable),
        ]
    }

    #[test]
    fn every_failure_is_mapped_without_the_secret() {
        let token = BankToken::parse(TOKEN).expect("token");
        type Call = fn(&Entry, &BankToken) -> Result<(), SecretError>;
        let calls: [Call; 3] = [
            |entry, _| read(entry).map(drop),
            write,
            |entry, _| remove(entry),
        ];
        for call in calls {
            for (error, expected) in failures() {
                let entry = mock_entry();
                fail_next(&entry, error);
                let got = call(&entry, &token).expect_err("the store failed");
                assert_eq!(got, expected);
                assert!(!format!("{got} {got:?}").contains("FakeToken"));
            }
        }
    }

    #[test]
    fn a_token_is_written_read_and_removed() {
        let token = BankToken::parse(TOKEN).expect("token");
        let entry = mock_entry();
        assert_eq!(read(&entry), Ok(None), "no entry is not an error");
        assert_eq!(write(&entry, &token), Ok(()));
        assert_eq!(read(&entry), Ok(Some(token)));
        assert_eq!(remove(&entry), Ok(()));
        assert_eq!(read(&entry), Ok(None));
        assert_eq!(remove(&entry), Ok(()), "removing twice is fine");
    }

    #[test]
    fn an_entry_that_is_no_token_counts_as_missing() {
        let entry = mock_entry();
        entry.set_password("edited by hand").expect("set");
        assert_eq!(read(&entry), Ok(None));
    }
}
