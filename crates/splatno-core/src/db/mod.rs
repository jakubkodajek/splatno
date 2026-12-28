//! SQLite storage.
//!
//! One file per table group, each with plain SQL and a `from_row` function.
//! Functions take a `&Connection`; inside [`Database::write`] that is the open
//! transaction (a `Transaction` derefs to `Connection`).
//!
//! Settings applied on every open (SQLite docs, <https://www.sqlite.org/pragma.html>
//! and <https://www.sqlite.org/wal.html>):
//!
//! - `journal_mode = WAL`: readers do not block the single writer, so the GUI,
//!   the CLI and the MCP server can share the file.
//! - `synchronous = FULL`: a committed invoice survives a power cut. Integrity
//!   outranks write speed here.
//! - `foreign_keys = ON`: SQLite has them off by default.
//! - `busy_timeout = 5 s`: wait for another process's write instead of failing
//!   with "database is locked".
//!
//! Every write uses `BEGIN IMMEDIATE`, which takes the write lock up front. A
//! deferred transaction that reads first and writes later can fail with
//! `SQLITE_BUSY` without waiting for the busy timeout when another connection
//! writes in between (<https://www.sqlite.org/lang_transaction.html>).

pub mod audit;
pub mod backup_settings;
pub mod bank;
pub mod contacts;
pub mod designs;
pub mod documents;
pub mod invoices;
pub mod migrations;
pub mod numbering;
pub mod obligation_settings;
pub mod overview;
pub mod pending;
pub mod profile;
pub mod recurring;
mod sql;
pub mod tags;
pub mod update_settings;

/// Current UTC time; the single clock for stored timestamps.
pub(crate) use sql::now as sql_now;

use std::fs::OpenOptions;
use std::io;
use std::path::Path;
use std::time::{Duration, Instant};

use rusqlite::{Connection, ErrorCode, Transaction, TransactionBehavior};

use crate::error::{Error, Result};

/// How long a connection waits for another writer before giving up.
pub const BUSY_TIMEOUT: Duration = Duration::from_secs(5);

/// An open Splatno database. Not `Sync`; front ends that share it across
/// threads wrap it in a `Mutex` or open one per thread.
#[derive(Debug)]
pub struct Database {
    conn: Connection,
}

impl Database {
    /// Opens (or creates) the database file and brings the schema up to date.
    ///
    /// A new file is created readable by the current user only (mode 0600 on
    /// Unix; on Windows the per-user data folder's ACL already restricts it).
    pub fn open(path: &Path) -> Result<Self> {
        if let Some(parent) = path.parent().filter(|p| !p.as_os_str().is_empty()) {
            create_private_dir(parent)?;
        }
        create_private_file(path)?;
        let conn = Connection::open(path)?;
        Self::init(conn, true)
    }

    /// An in-memory database for tests and previews.
    pub fn open_in_memory() -> Result<Self> {
        Self::init(Connection::open_in_memory()?, false)
    }

    fn init(mut conn: Connection, require_wal: bool) -> Result<Self> {
        harden(&conn)?;
        conn.busy_timeout(BUSY_TIMEOUT)?;
        // SQLite answers with the mode it actually uses. It stays in rollback
        // mode where WAL is impossible, e.g. on a network filesystem
        // (<https://www.sqlite.org/wal.html>); refuse rather than run silently
        // without the concurrency guarantees. In-memory databases report
        // "memory".
        migrations::refuse_foreign_file(&conn)?;
        let mode = switch_to_wal(&conn)?;
        if require_wal && !mode.eq_ignore_ascii_case("wal") {
            return Err(Error::WalUnavailable(mode));
        }
        conn.pragma_update(None, "synchronous", "FULL")?;
        conn.pragma_update(None, "foreign_keys", "ON")?;
        migrations::run(&mut conn)?;
        Ok(Database { conn })
    }

    /// Read access. Each statement sees a consistent snapshot; use
    /// [`Database::read`] when several reads must agree with each other.
    pub fn conn(&self) -> &Connection {
        &self.conn
    }

    /// Runs `f` in a read transaction, so all its queries see one snapshot.
    pub fn read<T>(&mut self, f: impl FnOnce(&Transaction<'_>) -> Result<T>) -> Result<T> {
        let tx = self
            .conn
            .transaction_with_behavior(TransactionBehavior::Deferred)?;
        let value = f(&tx)?;
        tx.commit()?;
        Ok(value)
    }

    /// Runs `f` in a write transaction (`BEGIN IMMEDIATE`). Commits if `f`
    /// returns `Ok`, rolls back otherwise.
    pub fn write<T>(&mut self, f: impl FnOnce(&Transaction<'_>) -> Result<T>) -> Result<T> {
        let tx = self
            .conn
            .transaction_with_behavior(TransactionBehavior::Immediate)?;
        let value = f(&tx)?;
        tx.commit()?;
        Ok(value)
    }

    /// Mutable access for crate-internal operations that need it (restoring
    /// a snapshot into this connection).
    pub(crate) fn conn_mut(&mut self) -> &mut Connection {
        &mut self.conn
    }

    /// The schema version stored in the file (`PRAGMA user_version`).
    pub fn schema_version(&self) -> Result<i64> {
        Ok(self
            .conn
            .pragma_query_value(None, "user_version", |row| row.get(0))?)
    }
}

/// Switches the file to WAL and returns the mode SQLite answers with. The
/// first switch of a new file needs the file to itself, and SQLite then
/// reports "database is locked" at once instead of waiting for the busy
/// timeout, so several processes creating the same database (the desktop app
/// and the scheduler on the first start) need this retry.
fn switch_to_wal(conn: &Connection) -> Result<String> {
    let deadline = Instant::now() + BUSY_TIMEOUT;
    loop {
        match conn.pragma_update_and_check(None, "journal_mode", "WAL", |row| row.get(0)) {
            Err(error)
                if error.sqlite_error_code() == Some(ErrorCode::DatabaseBusy)
                    && Instant::now() < deadline =>
            {
                std::thread::sleep(Duration::from_millis(10));
            }
            other => return Ok(other?),
        }
    }
}

/// Settings for any connection to a file that may have been changed outside
/// Splatno (SQLite, "Defense against dark arts",
/// <https://www.sqlite.org/security.html>):
///
/// - `SQLITE_DBCONFIG_DEFENSIVE`: no `writable_schema` and no other ways to
///   corrupt the file through SQL;
/// - `trusted_schema = OFF`: triggers and views in the file may not call
///   functions with side effects.
pub(crate) fn harden(conn: &Connection) -> Result<()> {
    conn.set_db_config(rusqlite::config::DbConfig::SQLITE_DBCONFIG_DEFENSIVE, true)?;
    conn.pragma_update(None, "trusted_schema", "OFF")?;
    Ok(())
}

/// Creates `dir` and missing parents; new directories get owner-only
/// permissions (0700) on Unix. Existing directories are left as they are.
pub(crate) fn create_private_dir(dir: &Path) -> io::Result<()> {
    let mut builder = std::fs::DirBuilder::new();
    builder.recursive(true);
    #[cfg(unix)]
    {
        use std::os::unix::fs::DirBuilderExt;
        builder.mode(0o700);
    }
    builder.create(dir)
}

/// Creates an empty file with owner-only permissions if it does not exist.
/// An empty file is a valid, empty SQLite database.
pub(crate) fn create_private_file(path: &Path) -> io::Result<()> {
    let mut options = OpenOptions::new();
    options.write(true).create_new(true);
    #[cfg(unix)]
    {
        use std::os::unix::fs::OpenOptionsExt;
        options.mode(0o600);
    }
    match options.open(path) {
        Ok(_) => Ok(()),
        Err(error) if error.kind() == io::ErrorKind::AlreadyExists => Ok(()),
        Err(error) => Err(error),
    }
}
