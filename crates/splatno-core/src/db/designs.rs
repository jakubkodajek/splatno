//! Invoice designs and which contact or issued invoice uses which.

use rusqlite::{Connection, OptionalExtension, Row, params};
use uuid::Uuid;

use super::sql;
use crate::domain::design::{Design, DesignSpec, DesignSummary, Logo};
use crate::error::{Error, Result};

/// Stores a design and returns its id. If the same design (same SHA-256)
/// is already stored, returns that one's id and stores nothing.
pub fn insert(conn: &Connection, design: &Design) -> Result<(i64, bool)> {
    let sha256 = design.sha256();
    if let Some(id) = conn
        .query_row(
            "SELECT id FROM invoice_designs WHERE sha256 = ?1",
            params![sha256],
            |row| row.get(0),
        )
        .optional()?
    {
        return Ok((id, false));
    }
    conn.execute(
        "INSERT INTO invoice_designs (name, spec, logo_format, logo, sha256, created_at)
         VALUES (?1, ?2, ?3, ?4, ?5, ?6)",
        params![
            design.spec.name,
            sql::to_json(&design.spec)?,
            design.logo.as_ref().map(|l| l.format.as_str()),
            design.logo.as_ref().map(|l| l.bytes.as_slice()),
            sha256,
            sql::now(),
        ],
    )?;
    Ok((conn.last_insert_rowid(), true))
}

/// A stored design, re-checked: a design that no longer passes the import
/// checks (only possible if the file was changed outside Splatno) fails
/// with `design_corrupted` instead of being printed.
pub fn get(conn: &Connection, id: i64) -> Result<Option<Design>> {
    let design = conn
        .query_row(
            "SELECT spec, logo_format, logo FROM invoice_designs WHERE id = ?1",
            params![id],
            from_row,
        )
        .optional()?;
    match design {
        Some(design) if !design.is_valid() => Err(Error::Conflict("design_corrupted")),
        other => Ok(other),
    }
}

fn from_row(row: &Row<'_>) -> rusqlite::Result<Design> {
    let spec: DesignSpec = sql::json(row, "spec")?;
    let format = sql::parse_opt(row, "logo_format")?;
    let bytes: Option<Vec<u8>> = row.get("logo")?;
    let logo = match (format, bytes) {
        (Some(format), Some(bytes)) => Some(Logo { format, bytes }),
        _ => None,
    };
    Ok(Design { spec, logo })
}

/// Every design with how often it is used, newest first.
pub fn list(conn: &Connection) -> Result<Vec<DesignSummary>> {
    let mut stmt = conn.prepare(
        "SELECT d.id, d.spec, d.logo IS NOT NULL AS has_logo, d.created_at,
                (SELECT COUNT(*) FROM contacts c WHERE c.design_id = d.id) AS contacts,
                (SELECT COUNT(*) FROM invoices i
                  WHERE i.design_id = d.id AND i.status <> 'draft') AS issued_invoices
         FROM invoice_designs d
         ORDER BY d.id DESC",
    )?;
    let rows = stmt.query_map([], |row| {
        let spec: DesignSpec = sql::json(row, "spec")?;
        Ok(DesignSummary {
            id: row.get("id")?,
            name: spec.name,
            layout: spec.layout,
            font: spec.font,
            accent: spec.colors.accent,
            texts: spec.texts,
            has_logo: row.get("has_logo")?,
            contacts: row.get("contacts")?,
            issued_invoices: row.get("issued_invoices")?,
            created_at: row.get("created_at")?,
        })
    })?;
    Ok(rows.collect::<rusqlite::Result<_>>()?)
}

/// Issued invoices printed with the design.
pub fn issued_use_count(conn: &Connection, id: i64) -> Result<u32> {
    Ok(conn.query_row(
        "SELECT COUNT(*) FROM invoices WHERE design_id = ?1 AND status <> 'draft'",
        params![id],
        |row| row.get(0),
    )?)
}

/// Contacts that use the design.
pub fn contacts_using(conn: &Connection, id: i64) -> Result<Vec<i64>> {
    let mut stmt = conn.prepare("SELECT id FROM contacts WHERE design_id = ?1 ORDER BY id")?;
    let rows = stmt.query_map(params![id], |row| row.get(0))?;
    Ok(rows.collect::<rusqlite::Result<_>>()?)
}

/// Removes a design; contacts that used it fall back to the built-in look.
/// Returns `false` if there was no such design. The trigger
/// `invoice_designs_no_delete_used` refuses a design an issued invoice uses.
pub fn delete(conn: &Connection, id: i64) -> Result<bool> {
    conn.execute(
        "UPDATE contacts SET design_id = NULL, updated_at = ?2 WHERE design_id = ?1",
        params![id, sql::now()],
    )?;
    Ok(conn.execute("DELETE FROM invoice_designs WHERE id = ?1", params![id])? == 1)
}

/// Sets the design a contact's invoices use. Returns `false` if there is no
/// such contact.
pub fn set_for_contact(conn: &Connection, contact_id: i64, design_id: Option<i64>) -> Result<bool> {
    Ok(conn.execute(
        "UPDATE contacts SET design_id = ?2, updated_at = ?3 WHERE id = ?1",
        params![contact_id, design_id, sql::now()],
    )? == 1)
}

/// The design a contact uses, if any.
pub fn id_for_contact(conn: &Connection, contact_id: i64) -> Result<Option<i64>> {
    Ok(conn
        .query_row(
            "SELECT design_id FROM contacts WHERE id = ?1",
            params![contact_id],
            |row| row.get(0),
        )
        .optional()?
        .flatten())
}

/// Records on a draft, inside the issue transaction, the design it is
/// printed with. After issue the trigger `invoices_freeze_design` keeps it.
pub fn set_for_invoice(conn: &Connection, invoice_id: Uuid, design_id: Option<i64>) -> Result<()> {
    conn.execute(
        "UPDATE invoices SET design_id = ?2 WHERE id = ?1",
        params![invoice_id.to_string(), design_id],
    )?;
    Ok(())
}

/// The design an invoice was printed with, if any.
pub fn id_for_invoice(conn: &Connection, invoice_id: Uuid) -> Result<Option<i64>> {
    Ok(conn
        .query_row(
            "SELECT design_id FROM invoices WHERE id = ?1",
            params![invoice_id.to_string()],
            |row| row.get(0),
        )
        .optional()?
        .flatten())
}

/// The design for a contact, or the built-in one when it has none.
pub fn for_contact(conn: &Connection, contact_id: Option<i64>) -> Result<(Option<i64>, Design)> {
    let Some(contact_id) = contact_id else {
        return Ok((None, Design::default()));
    };
    match id_for_contact(conn, contact_id)? {
        Some(id) => Ok((Some(id), get(conn, id)?.unwrap_or_default())),
        None => Ok((None, Design::default())),
    }
}

/// (invoice, design) for every non-draft invoice printed with a design.
pub fn invoice_links(conn: &Connection) -> Result<Vec<(Uuid, i64)>> {
    let mut stmt = conn.prepare(
        "SELECT id, design_id FROM invoices
         WHERE design_id IS NOT NULL AND status <> 'draft' ORDER BY issued_at, id",
    )?;
    let rows = stmt.query_map([], |row| {
        Ok((sql::parse(row, "id")?, row.get("design_id")?))
    })?;
    Ok(rows.collect::<rusqlite::Result<_>>()?)
}
