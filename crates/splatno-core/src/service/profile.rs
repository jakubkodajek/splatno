//! Profile settings (F1).

use serde_json::json;

use crate::db::{self, Database};
use crate::domain::actor::Actor;
use crate::domain::profile::{NewBankAccount, Profile, VatModeChange};
use crate::error::{Result, check};
use crate::service::require_not_mcp;

/// Saves the supplier profile after normalizing and format-checking it.
pub fn save_profile(db: &mut Database, actor: Actor, profile: Profile) -> Result<Profile> {
    require_not_mcp(actor, "save_profile")?;
    let profile = profile.normalized();
    check(profile.validate())?;
    db.write(|tx| {
        db::profile::save(tx, &profile)?;
        db::audit::record(tx, actor, "profile", "1", "save", &profile)?;
        Ok(profile)
    })
}

/// Records a VAT mode change effective from a date. Invoices issued on or
/// after that date use the new mode; issued invoices keep their snapshot.
pub fn set_vat_mode(db: &mut Database, actor: Actor, change: VatModeChange) -> Result<()> {
    require_not_mcp(actor, "set_vat_mode")?;
    db.write(|tx| {
        db::profile::record_vat_mode_change(tx, &change)?;
        db::audit::record(tx, actor, "profile", "1", "set_vat_mode", &change)
    })
}

/// Adds a bank account printed on invoices (no bank API involved).
pub fn add_bank_account(db: &mut Database, actor: Actor, account: NewBankAccount) -> Result<i64> {
    require_not_mcp(actor, "add_bank_account")?;
    let account = account.normalized();
    check(account.validate())?;
    db.write(|tx| {
        let id = db::profile::insert_bank_account(tx, &account)?;
        db::audit::record(
            tx,
            actor,
            "bank_account",
            &id.to_string(),
            "create",
            &json!({ "account": account }),
        )?;
        Ok(id)
    })
}
