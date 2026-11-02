//! Schema migrations.
//!
//! Each migration is a plain `.sql` file in `migrations/`, applied in order.
//! The number of applied migrations is kept in `PRAGMA user_version`.
//! To change the schema, add a new file and append it to [`MIGRATIONS`];
//! never edit a migration that has shipped.

use rusqlite::{Connection, TransactionBehavior};

use crate::error::{Error, Result};

/// All migrations, oldest first.
const MIGRATIONS: &[&str] = &[include_str!("migrations/0001_initial.sql")];

/// Schema version this build creates and understands.
pub const LATEST_VERSION: i64 = MIGRATIONS.len() as i64;

/// Applies missing migrations under the write lock, so when two processes
/// open a new file at once only one migrates and the other sees the result.
///
/// Refuses to open a file written by a newer Splatno, because writing to it
/// could break rules this build does not know about.
pub fn run(conn: &mut Connection) -> Result<()> {
    let tx = conn.transaction_with_behavior(TransactionBehavior::Immediate)?;
    let current: i64 = tx.pragma_query_value(None, "user_version", |row| row.get(0))?;
    if current > LATEST_VERSION {
        return Err(Error::SchemaTooNew {
            found: current,
            supported: LATEST_VERSION,
        });
    }
    let already_applied = usize::try_from(current).unwrap_or(0);
    for sql in MIGRATIONS.iter().skip(already_applied) {
        tx.execute_batch(sql)?;
    }
    tx.pragma_update(None, "user_version", LATEST_VERSION)?;
    tx.commit()?;
    Ok(())
}
