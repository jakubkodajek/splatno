//! Writes, reads and removes a made-up token in the real keychain of this
//! computer. No automated test may do that, so run it by hand once on each
//! system before a release:
//!
//! ```text
//! cargo run -p splatno-keychain --example roundtrip
//! ```
//!
//! It uses its own entry name and never touches a saved bank token.

use splatno_core::bank::{BankToken, SecretError, SecretStore};
use splatno_keychain::{OsKeychain, SERVICE};

/// Real keys start with `fio:`.
const KEY: &str = "roundtrip-example";

fn main() -> Result<(), Box<dyn std::error::Error>> {
    let first = BankToken::parse(&"A".repeat(64)).map_err(|issue| issue.to_string())?;
    let second = BankToken::parse(&"B".repeat(64)).map_err(|issue| issue.to_string())?;
    let keychain = OsKeychain::new();

    let result = round_trip(&keychain, &first, &second);
    // Leave nothing behind, whatever happened.
    let cleaned = keychain.delete(KEY);
    if !result? {
        return Err("the keychain returned something else than was stored".into());
    }
    cleaned?;
    eprintln!("ok: {SERVICE} / {KEY} was written, replaced, read and removed");
    Ok(())
}

fn round_trip(
    keychain: &OsKeychain,
    first: &BankToken,
    second: &BankToken,
) -> Result<bool, SecretError> {
    keychain.set(KEY, first)?;
    let stored = keychain.get(KEY)?.as_ref() == Some(first);
    keychain.set(KEY, second)?;
    let replaced = keychain.get(KEY)?.as_ref() == Some(second);
    keychain.delete(KEY)?;
    let removed = keychain.get(KEY)?.is_none();
    Ok(stored && replaced && removed)
}
