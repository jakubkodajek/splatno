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

/// Contacts whose name contains `query` in any letter case or whose IČO starts
/// with it. An empty query lists everyone. Sorted by name.
///
/// Compared here and not in SQL: SQLite's LIKE and NOCASE fold ASCII only, so
/// "škoda" would not find "Škoda" and "Č" would sort after "Z". One trader has
/// few enough contacts to read them all.
pub fn search(conn: &Connection, query: &str, limit: u32) -> Result<Vec<Contact>> {
    let query = query.trim().to_lowercase();
    let mut found = all(conn)?;
    found.retain(|contact| {
        let data = &contact.data;
        data.name.to_lowercase().contains(&query)
            || data
                .ico
                .as_deref()
                .is_some_and(|ico| ico.starts_with(&query))
    });
    // `all` is sorted by id and the sort is stable, so equal names keep it.
    found.sort_by_cached_key(|contact| czech_sort_key(&contact.data.name));
    found.truncate(usize::try_from(limit).unwrap_or(usize::MAX));
    Ok(found)
}

/// Orders names as a Czech index does: č, ř, š and ž follow their plain
/// letter, "ch" follows h, and other accents do not matter (ČSN 97 6030,
/// simplified: names differing only in such an accent keep their order).
fn czech_sort_key(name: &str) -> Vec<(char, u8)> {
    let mut key: Vec<(char, u8)> = Vec::with_capacity(name.len());
    for c in name.to_lowercase().chars() {
        let letter = match c {
            'č' => ('c', 1),
            'ř' => ('r', 1),
            'š' => ('s', 1),
            'ž' => ('z', 1),
            'á' | 'ä' => ('a', 0),
            'ď' => ('d', 0),
            'é' | 'ě' | 'ë' => ('e', 0),
            'í' => ('i', 0),
            'ĺ' | 'ľ' | 'ł' => ('l', 0),
            'ň' => ('n', 0),
            'ó' | 'ö' | 'ô' => ('o', 0),
            'ŕ' => ('r', 0),
            'ť' => ('t', 0),
            'ú' | 'ů' | 'ü' => ('u', 0),
            'ý' => ('y', 0),
            other => (other, 0),
        };
        if letter == ('h', 0) && key.last() == Some(&('c', 0)) {
            key.pop();
            key.push(('h', 1));
        } else {
            key.push(letter);
        }
    }
    key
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
