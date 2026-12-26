//! Profile, VAT mode history and bank accounts.

use chrono::NaiveDate;
use rusqlite::{Connection, OptionalExtension, Row, params};

use super::sql;
use crate::domain::address::Address;
use crate::domain::profile::{BankAccount, NewBankAccount, Profile, VatModeChange};
use crate::domain::vat::VatMode;
use crate::error::Result;
use crate::money::Currency;

/// VAT mode used before any change is recorded. The spec assumes Splatno
/// starts as a non-payer.
pub const INITIAL_VAT_MODE: VatMode = VatMode::NonPayer;

pub fn get(conn: &Connection) -> Result<Option<Profile>> {
    Ok(conn
        .query_row("SELECT * FROM profile WHERE id = 1", [], profile_from_row)
        .optional()?)
}

/// Inserts or replaces the single profile row.
pub fn save(conn: &Connection, profile: &Profile) -> Result<()> {
    conn.execute(
        "INSERT INTO profile (id, name, street, city, postal_code, country, ico, dic,
                              registration_note, email, phone, default_due_days,
                              number_pattern, expense_rate, updated_at)
         VALUES (1, ?1, ?2, ?3, ?4, ?5, ?6, ?7, ?8, ?9, ?10, ?11, ?12, ?13, ?14)
         ON CONFLICT (id) DO UPDATE SET
             name = excluded.name, street = excluded.street, city = excluded.city,
             postal_code = excluded.postal_code, country = excluded.country,
             ico = excluded.ico, dic = excluded.dic,
             registration_note = excluded.registration_note,
             email = excluded.email, phone = excluded.phone,
             default_due_days = excluded.default_due_days,
             number_pattern = excluded.number_pattern,
             expense_rate = excluded.expense_rate,
             updated_at = excluded.updated_at",
        params![
            profile.name,
            profile.address.street,
            profile.address.city,
            profile.address.postal_code,
            profile.address.country,
            profile.ico,
            profile.dic,
            profile.registration_note,
            profile.email,
            profile.phone,
            profile.default_due_days,
            profile.number_pattern,
            profile.expense_rate.as_str(),
            sql::now(),
        ],
    )?;
    Ok(())
}

fn profile_from_row(row: &Row<'_>) -> rusqlite::Result<Profile> {
    Ok(Profile {
        name: row.get("name")?,
        address: Address {
            street: row.get("street")?,
            city: row.get("city")?,
            postal_code: row.get("postal_code")?,
            country: row.get("country")?,
        },
        ico: row.get("ico")?,
        dic: row.get("dic")?,
        registration_note: row.get("registration_note")?,
        email: row.get("email")?,
        phone: row.get("phone")?,
        default_due_days: row.get("default_due_days")?,
        number_pattern: row.get("number_pattern")?,
        expense_rate: sql::parse(row, "expense_rate")?,
    })
}

// --- VAT mode ----------------------------------------------------------------

/// The VAT mode valid on `date`.
pub fn vat_mode_on(conn: &Connection, date: NaiveDate) -> Result<VatMode> {
    let mode: Option<VatMode> = conn
        .query_row(
            "SELECT mode FROM vat_mode_history
             WHERE effective_from <= ?1
             ORDER BY effective_from DESC LIMIT 1",
            params![date],
            |row| sql::parse(row, "mode"),
        )
        .optional()?;
    Ok(mode.unwrap_or(INITIAL_VAT_MODE))
}

/// Records a change. A second change with the same date replaces the first.
pub fn record_vat_mode_change(conn: &Connection, change: &VatModeChange) -> Result<()> {
    conn.execute(
        "INSERT INTO vat_mode_history (mode, effective_from, created_at) VALUES (?1, ?2, ?3)
         ON CONFLICT (effective_from) DO UPDATE SET mode = excluded.mode",
        params![change.mode.as_str(), change.effective_from, sql::now()],
    )?;
    Ok(())
}

pub fn vat_mode_history(conn: &Connection) -> Result<Vec<VatModeChange>> {
    let mut stmt =
        conn.prepare("SELECT mode, effective_from FROM vat_mode_history ORDER BY effective_from")?;
    let rows = stmt.query_map([], |row| {
        Ok(VatModeChange {
            mode: sql::parse(row, "mode")?,
            effective_from: row.get("effective_from")?,
        })
    })?;
    Ok(rows.collect::<rusqlite::Result<_>>()?)
}

// --- Bank accounts -------------------------------------------------------------

/// Inserts an account. If it is the default for its currency, the previous
/// default loses that flag.
pub fn insert_bank_account(conn: &Connection, account: &NewBankAccount) -> Result<i64> {
    if account.is_default {
        conn.execute(
            "UPDATE bank_accounts SET is_default = 0 WHERE currency = ?1",
            params![account.currency.as_str()],
        )?;
    }
    conn.execute(
        "INSERT INTO bank_accounts (label, account_number, bank_code, iban, currency,
                                    is_default, created_at)
         VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7)",
        params![
            account.label,
            account.account_number,
            account.bank_code,
            account.iban,
            account.currency.as_str(),
            account.is_default,
            sql::now(),
        ],
    )?;
    Ok(conn.last_insert_rowid())
}

pub fn bank_accounts(conn: &Connection) -> Result<Vec<BankAccount>> {
    let mut stmt = conn.prepare("SELECT * FROM bank_accounts ORDER BY id")?;
    let rows = stmt.query_map([], bank_account_from_row)?;
    Ok(rows.collect::<rusqlite::Result<_>>()?)
}

/// The default account for `currency`, if one is set.
pub fn default_bank_account(conn: &Connection, currency: Currency) -> Result<Option<BankAccount>> {
    Ok(conn
        .query_row(
            "SELECT * FROM bank_accounts WHERE currency = ?1 AND is_default = 1",
            params![currency.as_str()],
            bank_account_from_row,
        )
        .optional()?)
}

fn bank_account_from_row(row: &Row<'_>) -> rusqlite::Result<BankAccount> {
    Ok(BankAccount {
        id: row.get("id")?,
        label: row.get("label")?,
        account_number: row.get("account_number")?,
        bank_code: row.get("bank_code")?,
        iban: row.get("iban")?,
        currency: sql::parse(row, "currency")?,
        is_default: row.get("is_default")?,
    })
}
