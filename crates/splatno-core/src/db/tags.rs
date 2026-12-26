//! Tags and their pairing with invoices.

use std::collections::HashMap;

use rusqlite::{Connection, OptionalExtension, Row, params};
use uuid::Uuid;

use super::sql;
use crate::domain::tag::{InvoiceTag, Tag, TagData, TagIcon};
use crate::error::{Error, Result};

pub fn insert(conn: &Connection, data: &TagData) -> Result<i64> {
    let result = conn.execute(
        "INSERT INTO tags (name, icon, color, created_at, updated_at)
         VALUES (?1, ?2, ?3, ?4, ?4)",
        params![
            data.name,
            data.icon.as_str(),
            data.color.as_str(),
            sql::now()
        ],
    );
    map_name_taken(result)?;
    Ok(conn.last_insert_rowid())
}

/// Replaces a tag's fields. Returns `false` if no such tag exists.
pub fn update(conn: &Connection, id: i64, data: &TagData) -> Result<bool> {
    let result = conn.execute(
        "UPDATE tags SET name = ?2, icon = ?3, color = ?4, updated_at = ?5 WHERE id = ?1",
        params![
            id,
            data.name,
            data.icon.as_str(),
            data.color.as_str(),
            sql::now()
        ],
    );
    Ok(map_name_taken(result)? == 1)
}

/// Deletes a tag; its pairings go with it (`ON DELETE CASCADE`). Returns
/// `false` if no such tag exists.
pub fn delete(conn: &Connection, id: i64) -> Result<bool> {
    Ok(conn.execute("DELETE FROM tags WHERE id = ?1", params![id])? == 1)
}

fn map_name_taken(result: rusqlite::Result<usize>) -> Result<usize> {
    match result {
        Err(rusqlite::Error::SqliteFailure(failure, Some(message)))
            if failure.extended_code == rusqlite::ffi::SQLITE_CONSTRAINT_UNIQUE
                && message.contains("tags.name") =>
        {
            Err(Error::Conflict("tag_name_taken"))
        }
        other => Ok(other?),
    }
}

pub fn get(conn: &Connection, id: i64) -> Result<Option<Tag>> {
    Ok(conn
        .query_row("SELECT * FROM tags WHERE id = ?1", params![id], from_row)
        .optional()?)
}

/// Every tag, by name.
pub fn all(conn: &Connection) -> Result<Vec<Tag>> {
    let mut stmt = conn.prepare("SELECT * FROM tags ORDER BY name COLLATE NOCASE, id")?;
    let rows = stmt.query_map([], from_row)?;
    Ok(rows.collect::<rusqlite::Result<_>>()?)
}

/// How many invoices carry each tag, by tag id. Tags on no invoice are
/// missing from the map.
pub fn usage_counts(conn: &Connection) -> Result<HashMap<i64, u32>> {
    let mut stmt = conn.prepare("SELECT tag_id, COUNT(*) FROM invoice_tags GROUP BY tag_id")?;
    let rows = stmt.query_map([], |row| Ok((row.get(0)?, row.get(1)?)))?;
    Ok(rows.collect::<rusqlite::Result<_>>()?)
}

/// The tags of one invoice, by name.
pub fn for_invoice(conn: &Connection, invoice_id: Uuid) -> Result<Vec<Tag>> {
    let mut stmt = conn.prepare(
        "SELECT tags.* FROM tags JOIN invoice_tags ON invoice_tags.tag_id = tags.id
         WHERE invoice_tags.invoice_id = ?1
         ORDER BY tags.name COLLATE NOCASE, tags.id",
    )?;
    let rows = stmt.query_map(params![invoice_id.to_string()], from_row)?;
    Ok(rows.collect::<rusqlite::Result<_>>()?)
}

/// Replaces the tags of one invoice with `tag_ids`. The caller checks that
/// the invoice and the tags exist.
pub fn replace_for_invoice(conn: &Connection, invoice_id: Uuid, tag_ids: &[i64]) -> Result<()> {
    let id = invoice_id.to_string();
    conn.execute(
        "DELETE FROM invoice_tags WHERE invoice_id = ?1",
        params![id],
    )?;
    let mut stmt = conn.prepare("INSERT INTO invoice_tags (invoice_id, tag_id) VALUES (?1, ?2)")?;
    for tag_id in tag_ids {
        stmt.execute(params![id, tag_id])?;
    }
    Ok(())
}

/// Every (invoice, tag) pairing, for exports.
pub fn all_pairings(conn: &Connection) -> Result<Vec<InvoiceTag>> {
    let mut stmt =
        conn.prepare("SELECT invoice_id, tag_id FROM invoice_tags ORDER BY invoice_id, tag_id")?;
    let rows = stmt.query_map([], |row| {
        Ok(InvoiceTag {
            invoice_id: sql::uuid(row, "invoice_id")?,
            tag_id: row.get("tag_id")?,
        })
    })?;
    Ok(rows.collect::<rusqlite::Result<_>>()?)
}

fn from_row(row: &Row<'_>) -> rusqlite::Result<Tag> {
    Ok(Tag {
        id: row.get("id")?,
        data: TagData {
            name: row.get("name")?,
            // A newer build may know icons this one does not; the database
            // only checks their shape. Show the plain tag icon instead of
            // failing every screen that lists tags.
            icon: row
                .get::<_, String>("icon")?
                .parse()
                .unwrap_or(TagIcon::Tag),
            color: sql::parse(row, "color")?,
        },
        created_at: row.get("created_at")?,
        updated_at: row.get("updated_at")?,
    })
}
