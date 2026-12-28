//! Where Splatno keeps its files. The GUI and the CLI both use this module,
//! so they agree on the default database location.
//!
//! Defaults come from the `directories` crate (v6), which follows each
//! platform's convention: `$XDG_DATA_HOME/splatno` on Linux,
//! `~/Library/Application Support/cz.splatno.Splatno` on macOS and
//! `%LOCALAPPDATA%\cz.splatno.Splatno\data` on Windows
//! (<https://docs.rs/directories/6/directories/struct.ProjectDirs.html>).
//!
//! The crate's own choice on Windows, `%LOCALAPPDATA%\splatno\Splatno\data`,
//! is not used: Windows ignores case, so it lies inside
//! `%LOCALAPPDATA%\Splatno`, where the installer puts the program, and whoever
//! deletes what an uninstall left behind would delete the invoices. Nor may it
//! be `app.splatno.desktop` (the app's identifier): the uninstaller offers to
//! delete that folder.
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
    let default = ProjectDirs::from("cz", "splatno", "Splatno")?
        .data_local_dir()
        .to_path_buf();
    #[cfg(windows)]
    let default = {
        let outside = ProjectDirs::from_path("cz.splatno.Splatno".into())?;
        prefer_existing(outside.data_local_dir().to_path_buf(), default)
    };
    Some(default)
}

/// `new`, unless only `old` holds a database: builds before the first release
/// kept it there, and it must not seem to have disappeared. Nothing is moved.
#[cfg(any(windows, test))]
fn prefer_existing(new: PathBuf, old: PathBuf) -> PathBuf {
    if !new.join(DATABASE_FILE).exists() && old.join(DATABASE_FILE).exists() {
        old
    } else {
        new
    }
}

/// The default database path inside [`data_dir`].
pub fn default_database_path() -> Option<PathBuf> {
    data_dir().map(|dir| dir.join(DATABASE_FILE))
}

/// The directory that holds `database`: generated files are stored relative
/// to it so the data folder can be moved as a whole. The parent of a bare
/// file name is an empty path, which no file function accepts, hence `.`.
pub fn data_dir_of(database: &Path) -> &Path {
    database
        .parent()
        .filter(|dir| !dir.as_os_str().is_empty())
        .unwrap_or_else(|| Path::new("."))
}

#[cfg(test)]
mod tests {
    use super::*;

    /// Installed copies find their database only as long as this stays.
    #[test]
    fn the_data_folder_of_each_system_is_fixed() {
        let base = directories::BaseDirs::new().expect("home directory");
        let dir = data_dir().expect("data directory");
        #[cfg(target_os = "linux")]
        assert_eq!(dir, base.data_local_dir().join("splatno"));
        #[cfg(target_os = "macos")]
        assert_eq!(
            dir,
            base.home_dir()
                .join("Library/Application Support/cz.splatno.Splatno")
        );
        #[cfg(windows)]
        {
            let local = base.data_local_dir();
            let old = local.join("splatno").join("Splatno").join("data");
            let new = local.join("cz.splatno.Splatno").join("data");
            assert_eq!(dir, prefer_existing(new, old));
        }
    }

    #[test]
    fn a_database_at_the_old_place_stays_in_use() {
        let folder = tempfile::tempdir().expect("temp dir");
        let (new, old) = (folder.path().join("new"), folder.path().join("old"));
        let choose = || prefer_existing(new.clone(), old.clone());
        assert_eq!(choose(), new, "a first start");

        std::fs::create_dir_all(&old).expect("old folder");
        assert_eq!(choose(), new, "an empty old folder holds nothing");
        std::fs::write(old.join(DATABASE_FILE), b"db").expect("old database");
        assert_eq!(choose(), old);

        std::fs::create_dir_all(&new).expect("new folder");
        std::fs::write(new.join(DATABASE_FILE), b"db").expect("new database");
        assert_eq!(choose(), new);
    }

    #[test]
    fn a_bare_file_name_lies_in_the_current_folder() {
        assert_eq!(data_dir_of(Path::new("lin.db")), Path::new("."));
        assert_eq!(data_dir_of(Path::new("data/lin.db")), Path::new("data"));
    }
}
