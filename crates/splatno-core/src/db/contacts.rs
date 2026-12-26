//! Contacts.

use rusqlite::{Connection, OptionalExtension, Row, params};

use super::sql;
use crate::domain::address::Address;
use crate::domain::contact::{Contact, ContactData};
use crate::error::Result;
use crate::money::Amount;

pub fn insert(conn: &Connection, data: &ContactData) -> Result<i64> {
    let now = sql::now();
    conn.execute(
        "INSERT INTO contacts (name, ico, dic, street, city, postal_code, country, email,
                               default_due_days, language, ares_snapshot, ares_fetched_at,
                               created_at, updated_at, due_from_delivery, send_by_day,
                               mileage_rate_minor)
         VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7, ?8, ?9, ?10, ?11, ?12, ?13, ?13, ?14, ?15, ?16)",
        params![
            data.name,
            data.ico,
            data.dic,
            data.address.street,
            data.address.city,
            data.address.postal_code,
            data.address.country,
            data.email,
            data.default_due_days,
            data.language.as_str(),
            data.ares_snapshot.as_ref().map(sql::to_json).transpose()?,
            data.ares_fetched_at,
            now,
            data.due_from_delivery,
            data.send_by_day,
            data.mileage_rate.map(|r| r.minor()),
        ],
    )?;
    Ok(conn.last_insert_rowid())
}

/// Replaces the editable fields. Returns `false` if no such contact exists.
pub fn update(conn: &Connection, id: i64, data: &ContactData) -> Result<bool> {
    let changed = conn.execute(
        "UPDATE contacts SET name = ?2, ico = ?3, dic = ?4, street = ?5, city = ?6,
                             postal_code = ?7, country = ?8, email = ?9,
                             default_due_days = ?10, language = ?11, ares_snapshot = ?12,
                             ares_fetched_at = ?13, updated_at = ?14,
                             due_from_delivery = ?15, send_by_day = ?16,
                             mileage_rate_minor = ?17
         WHERE id = ?1",
        params![
            id,
            data.name,
            data.ico,
            data.dic,
            data.address.street,
            data.address.city,
            data.address.postal_code,
            data.address.country,
            data.email,
            data.default_due_days,
            data.language.as_str(),
            data.ares_snapshot.as_ref().map(sql::to_json).transpose()?,
            data.ares_fetched_at,
            sql::now(),
            data.due_from_delivery,
            data.send_by_day,
            data.mileage_rate.map(|r| r.minor()),
        ],
    )?;
    Ok(changed == 1)
}

pub fn get(conn: &Connection, id: i64) -> Result<Option<Contact>> {
    Ok(conn
        .query_row(
            "SELECT * FROM contacts WHERE id = ?1",
            params![id],
            from_row,
        )
        .optional()?)
}

/// Contacts whose name contains `query` (case-insensitive for ASCII) or whose
/// IČO starts with it. An empty query lists everyone. Sorted by name.
pub fn search(conn: &Connection, query: &str, limit: u32) -> Result<Vec<Contact>> {
    let pattern = format!("%{}%", escape_like(query.trim()));
    let ico_prefix = format!("{}%", escape_like(query.trim()));
    let mut stmt = conn.prepare(
        "SELECT * FROM contacts
         WHERE name LIKE ?1 ESCAPE '\\' OR ico LIKE ?2 ESCAPE '\\'
         ORDER BY name COLLATE NOCASE, id
         LIMIT ?3",
    )?;
    let rows = stmt.query_map(params![pattern, ico_prefix, limit], from_row)?;
    Ok(rows.collect::<rusqlite::Result<_>>()?)
}

/// Escapes `%`, `_` and `\` so user input is matched literally in LIKE.
fn escape_like(value: &str) -> String {
    let mut out = String::with_capacity(value.len());
    for c in value.chars() {
        if matches!(c, '%' | '_' | '\\') {
            out.push('\\');
        }
        out.push(c);
    }
    out
}

fn from_row(row: &Row<'_>) -> rusqlite::Result<Contact> {
    Ok(Contact {
        id: row.get("id")?,
        data: ContactData {
            name: row.get("name")?,
            ico: row.get("ico")?,
            dic: row.get("dic")?,
            address: Address {
                street: row.get("street")?,
                city: row.get("city")?,
                postal_code: row.get("postal_code")?,
                country: row.get("country")?,
            },
            email: row.get("email")?,
            default_due_days: row.get("default_due_days")?,
            language: sql::parse(row, "language")?,
            due_from_delivery: row.get("due_from_delivery")?,
            send_by_day: row.get("send_by_day")?,
            mileage_rate: row
                .get::<_, Option<i64>>("mileage_rate_minor")?
                .map(Amount::from_minor),
            ares_snapshot: sql::json_opt(row, "ares_snapshot")?,
            ares_fetched_at: row.get("ares_fetched_at")?,
        },
        design_id: row.get("design_id")?,
        created_at: row.get("created_at")?,
        updated_at: row.get("updated_at")?,
    })
}

/// Every contact, oldest first (for exports).
pub fn all(conn: &Connection) -> Result<Vec<Contact>> {
    let mut stmt = conn.prepare("SELECT * FROM contacts ORDER BY id")?;
    let rows = stmt.query_map([], from_row)?;
    Ok(rows.collect::<rusqlite::Result<_>>()?)
}
