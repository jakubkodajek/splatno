//! Schema migrations.
//!
//! Each migration is a plain `.sql` file in `migrations/`, applied in order.
//! The number of applied migrations is kept in `PRAGMA user_version`.
//! To change the schema, add a new file and append it to [`MIGRATIONS`];
//! never edit a migration that has shipped.

use rusqlite::{Connection, TransactionBehavior};

use crate::error::{Error, Result};

/// All migrations, oldest first.
const MIGRATIONS: &[&str] = &[
    include_str!("migrations/0001_initial.sql"),
    // 0002 (recurring invoices) is developed on a parallel branch; the files
    // must be listed in number order once both are merged.
    include_str!("migrations/0003_backup_settings.sql"),
];

/// Schema version this build creates and understands.
pub const LATEST_VERSION: i64 = MIGRATIONS.len() as i64;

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
    let already_applied = usize::try_from(current).unwrap_or(0);
    for sql in MIGRATIONS.iter().skip(already_applied) {
        tx.execute_batch(sql)?;
    }
    tx.pragma_update(None, "user_version", LATEST_VERSION)?;
    tx.commit()?;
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
