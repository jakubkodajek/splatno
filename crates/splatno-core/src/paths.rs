//! Where Splatno keeps its files. The GUI and the CLI both use this module,
//! so they agree on the default database location.
//!
//! Defaults come from the `directories` crate (v6), which follows each
//! platform's convention: `$XDG_DATA_HOME/splatno` on Linux,
//! `~/Library/Application Support/cz.splatno.Splatno` on macOS and
//! `%LOCALAPPDATA%\splatno\Splatno\data` on Windows
//! (<https://docs.rs/directories/6/directories/struct.ProjectDirs.html>).
//!
//! The local (not roaming) data directory is used on purpose: a roaming
//! profile would copy the live database to a server, and SQLite WAL does not
//! work over network filesystems (<https://www.sqlite.org/wal.html>).

use std::path::{Path, PathBuf};

use directories::ProjectDirs;

/// File name of the database inside the data directory.
pub const DATABASE_FILE: &str = "splatno.db";

/// The platform data directory, or `None` if the home directory is unknown.
pub fn data_dir() -> Option<PathBuf> {
    ProjectDirs::from("cz", "splatno", "Splatno").map(|dirs| dirs.data_local_dir().to_path_buf())
}

/// The default database path inside [`data_dir`].
pub fn default_database_path() -> Option<PathBuf> {
    data_dir().map(|dir| dir.join(DATABASE_FILE))
}

/// The directory that holds `database`: generated files are stored relative
/// to it so the data folder can be moved as a whole.
pub fn data_dir_of(database: &Path) -> &Path {
    database.parent().unwrap_or_else(|| Path::new("."))
}
