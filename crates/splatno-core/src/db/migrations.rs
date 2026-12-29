//! Schema migrations.
//!
//! Each migration is a plain `.sql` file in `migrations/` whose name starts
//! with its version number. `PRAGMA user_version` holds the version of the
//! last migration applied, and opening a file applies every migration with a
//! higher version, in order. To change the schema, add a new file with the
//! next number and append it to [`MIGRATIONS`]; never edit a migration that
//! has shipped.
//!
//! Versions are explicit rather than list positions, so a file made by a
//! branch that skipped a number is never mistaken for one that has it.

use rusqlite::{Connection, TransactionBehavior};

use crate::error::{Error, Result};

/// One migration: its version, file name and SQL.
#[derive(Debug, Clone, Copy)]
pub struct Migration {
    pub version: i64,
    pub file: &'static str,
    pub sql: &'static str,
}

macro_rules! migration {
    ($version:literal, $file:literal) => {
        Migration {
            version: $version,
            file: $file,
            sql: include_str!(concat!("migrations/", $file)),
        }
    };
}

/// All migrations, oldest first.
pub const MIGRATIONS: &[Migration] = &[
    migration!(1, "0001_initial.sql"),
    migration!(2, "0002_recurring.sql"),
    migration!(3, "0003_backup_settings.sql"),
    migration!(4, "0004_expense_rate.sql"),
    migration!(5, "0005_tags.sql"),
    migration!(6, "0006_client_invoicing_rules.sql"),
    migration!(7, "0007_obligation_settings.sql"),
    migration!(8, "0008_invoice_designs.sql"),
    migration!(9, "0009_bank_sync.sql"),
    migration!(10, "0010_no_replace.sql"),
    migration!(11, "0011_update_settings.sql"),
];

/// Schema version this build creates and understands.
pub const LATEST_VERSION: i64 = MIGRATIONS[MIGRATIONS.len() - 1].version;

/// Applies missing migrations under the write lock, so when two processes
/// open a new file at once only one migrates and the other sees the result.
/// An up-to-date file is only read, so opening never waits for another
/// process's write lock.
///
/// Refuses to open a file written by a newer Splatno, because writing to it
/// could break rules this build does not know about.
pub fn run(conn: &mut Connection) -> Result<()> {
    let current = check_version(conn)?;
    if current == LATEST_VERSION {
        return Ok(());
    }
    let tx = conn.transaction_with_behavior(TransactionBehavior::Immediate)?;
    // Another process may have migrated while we waited for the lock.
    let current = check_version(&tx)?;
    for migration in MIGRATIONS.iter().filter(|m| m.version > current) {
        tx.execute_batch(migration.sql)?;
        tx.pragma_update(None, "user_version", migration.version)?;
    }
    tx.commit()?;
    Ok(())
}

/// Refuses a file that holds tables but has no schema version, or not the
/// tables every version has (other programs number their schemas too):
/// another program's SQLite database, opened by mistake with `--db`. Called
/// before anything is written, so the file stays as it was.
///
/// Tables are read before the version: another process may be creating the
/// schema right now, and it commits both at once.
pub(super) fn refuse_foreign_file(conn: &Connection) -> Result<()> {
    let (has_tables, ours): (bool, bool) = conn.query_row(
        "SELECT count(*) > 0,
                count(*) FILTER (
                    WHERE name IN ('invoices', 'invoice_lines', 'invoice_documents', 'audit_log')
                ) = 4
         FROM sqlite_schema WHERE type = 'table'",
        [],
        |row| Ok((row.get(0)?, row.get(1)?)),
    )?;
    if has_tables && (!ours || check_version(conn)? == 0) {
        return Err(Error::Conflict("not_a_splatno_database"));
    }
    Ok(())
}

/// Reads `user_version` and refuses versions newer than this build.
fn check_version(conn: &Connection) -> Result<i64> {
    let current: i64 = conn.pragma_query_value(None, "user_version", |row| row.get(0))?;
    if current > LATEST_VERSION {
        return Err(Error::SchemaTooNew {
            found: current,
            supported: LATEST_VERSION,
        });
    }
    Ok(current)
}

/// One schema object (`type`, `name`, `tbl_name`, `sql`) as stored in
/// `sqlite_schema`.
pub type SchemaObject = (String, String, String, Option<String>);

/// Every table, index, trigger and view of `conn` except SQLite's own
/// `sqlite_*` objects, sorted.
pub fn schema_of(conn: &Connection) -> Result<Vec<SchemaObject>> {
    let mut stmt = conn.prepare(
        "SELECT type, name, tbl_name, sql FROM sqlite_schema
         WHERE name NOT LIKE 'sqlite\\_%' ESCAPE '\\'
         ORDER BY type, name",
    )?;
    let rows = stmt.query_map([], |row| {
        Ok((row.get(0)?, row.get(1)?, row.get(2)?, row.get(3)?))
    })?;
    Ok(rows.collect::<rusqlite::Result<_>>()?)
}

/// The schema this build creates at `version`, built by applying the first
/// `version` migrations to an empty in-memory database. A file whose
/// [`schema_of`] differs was changed outside Splatno (for example a dropped
/// integrity trigger) and must not be trusted.
pub fn expected_schema(version: i64) -> Result<Vec<SchemaObject>> {
    if version > LATEST_VERSION {
        return Err(Error::SchemaTooNew {
            found: version,
            supported: LATEST_VERSION,
        });
    }
    let conn = Connection::open_in_memory()?;
    for migration in MIGRATIONS.iter().filter(|m| m.version <= version) {
        conn.execute_batch(migration.sql)?;
    }
    schema_of(&conn)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn versions_are_contiguous_and_match_file_names() {
        let mut previous = 0;
        for migration in MIGRATIONS {
            assert_eq!(
                migration.version,
                previous + 1,
                "{} is out of order or leaves a gap",
                migration.file
            );
            let prefix: i64 = migration.file[..4].parse().expect("numeric prefix");
            assert_eq!(prefix, migration.version, "{}", migration.file);
            previous = migration.version;
        }
    }
}
