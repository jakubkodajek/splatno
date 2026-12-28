//! File helpers shared by backups and exports: hashing, private files,
//! write-then-rename and folders that are removed unless they get finished.

use std::fs::{File, OpenOptions};
use std::io::{self, Read, Write};
use std::path::{Component, Path, PathBuf};
use std::time::{Duration, SystemTime};

use sha2::{Digest, Sha256};

/// SHA-256 of `bytes` as lowercase hex.
pub fn sha256_hex(bytes: &[u8]) -> String {
    to_hex(&Sha256::digest(bytes))
}

/// SHA-256 of a file's contents as lowercase hex, and its size in bytes.
pub fn sha256_file(path: &Path) -> io::Result<(String, u64)> {
    let mut file = File::open(path)?;
    let mut hasher = Sha256::new();
    let mut buffer = vec![0_u8; 64 * 1024];
    let mut size = 0_u64;
    loop {
        let read = file.read(&mut buffer)?;
        if read == 0 {
            break;
        }
        hasher.update(&buffer[..read]);
        size += read as u64;
    }
    Ok((to_hex(&hasher.finalize()), size))
}

fn to_hex(bytes: &[u8]) -> String {
    use std::fmt::Write as _;
    let mut hex = String::with_capacity(bytes.len() * 2);
    for byte in bytes {
        // Writing to a String cannot fail.
        let _ = write!(hex, "{byte:02x}");
    }
    hex
}

/// Writes `bytes` to `path` through a temporary file in the same folder, so
/// a crash leaves either the old file or the complete new one. The file is
/// flushed to disk before the rename and is readable by the owner only on
/// Unix.
pub fn write_atomic(path: &Path, bytes: &[u8]) -> io::Result<()> {
    let mut tmp_name = path.file_name().unwrap_or_default().to_os_string();
    tmp_name.push(".tmp");
    let tmp = path.with_file_name(tmp_name);
    // A leftover from a crash. Removing it (a symlink is removed, not
    // followed) lets `create_new` below guarantee a fresh private file.
    match std::fs::remove_file(&tmp) {
        Ok(()) => {}
        Err(error) if error.kind() == io::ErrorKind::NotFound => {}
        Err(error) => return Err(error),
    }
    let write = || {
        let mut file = create_private_file(&tmp)?;
        file.write_all(bytes)?;
        file.sync_all()?;
        drop(file);
        // On Windows `rename` replaces an existing file as well
        // (std docs: it uses MoveFileExW with MOVEFILE_REPLACE_EXISTING).
        std::fs::rename(&tmp, path)
    };
    write().inspect_err(|_| {
        // Best effort (a full disk, say); the first error is what matters.
        let _ = std::fs::remove_file(&tmp);
    })
}

/// Prefix of folders that are still being written.
pub const TMP_PREFIX: &str = ".tmp-";
/// An unfinished folder this old belongs to no running program any more.
const STALE_AFTER: Duration = Duration::from_secs(24 * 60 * 60);

/// A folder being assembled under a temporary name. It is renamed when it is
/// complete and removed when it is dropped before that, so a failed backup or
/// export leaves nothing behind. The random part of the name keeps two
/// programs working in the same second out of each other's folder.
#[derive(Debug)]
pub struct UnfinishedDir {
    path: PathBuf,
}

impl UnfinishedDir {
    /// Creates `<parent>/.tmp-<name>-<random>` and removes what earlier runs
    /// that crashed left in `parent` (folders of the same kind, see
    /// [`remove_stale`]).
    pub fn create(parent: &Path, name: &str, is_ours: fn(&str) -> bool) -> io::Result<Self> {
        remove_stale(parent, is_ours);
        let path = parent.join(format!(
            "{TMP_PREFIX}{name}-{}",
            uuid::Uuid::new_v4().simple()
        ));
        crate::db::create_private_dir(&path)?;
        Ok(UnfinishedDir { path })
    }

    pub fn path(&self) -> &Path {
        &self.path
    }

    /// Gives the folder its final name. Returns `false` (and removes the
    /// folder) if that name is taken: a folder with content is never
    /// replaced by a rename, neither on Unix nor on Windows.
    pub fn finish(self, target: &Path) -> io::Result<bool> {
        match std::fs::rename(&self.path, target) {
            Ok(()) => Ok(true),
            Err(_) if target.exists() => Ok(false),
            Err(error) => Err(error),
        }
        // Dropping `self` removes the folder if it is still there.
    }
}

impl Drop for UnfinishedDir {
    fn drop(&mut self) {
        let _ = std::fs::remove_dir_all(&self.path);
    }
}

/// Removes unfinished folders in `parent` that a crashed run left: named
/// `.tmp-` and something `is_ours` recognises, and a day old, so a run that
/// is still working is left alone. Best effort.
fn remove_stale(parent: &Path, is_ours: fn(&str) -> bool) {
    let Ok(entries) = std::fs::read_dir(parent) else {
        return;
    };
    for entry in entries.flatten() {
        let name = entry.file_name();
        let ours = name
            .to_str()
            .and_then(|name| name.strip_prefix(TMP_PREFIX))
            .is_some_and(is_ours);
        // `DirEntry::metadata` does not follow links, so a link is no folder.
        let stale = entry.metadata().is_ok_and(|meta| {
            meta.is_dir()
                && meta.modified().is_ok_and(|at| {
                    SystemTime::now()
                        .duration_since(at)
                        .is_ok_and(|age| age > STALE_AFTER)
                })
        });
        if ours && stale {
            let _ = std::fs::remove_dir_all(entry.path());
        }
    }
}

/// Creates a new file that only the owner can read on Unix; fails if the
/// path exists (`O_EXCL`, which also refuses a symlink). On Windows files
/// inherit the folder's ACL.
fn create_private_file(path: &Path) -> io::Result<File> {
    let mut options = OpenOptions::new();
    options.write(true).create_new(true);
    #[cfg(unix)]
    {
        use std::os::unix::fs::OpenOptionsExt;
        options.mode(0o600);
    }
    options.open(path)
}

/// Restricts an existing file to the owner on Unix; no-op elsewhere.
pub fn make_private(path: &Path) -> io::Result<()> {
    #[cfg(unix)]
    {
        use std::os::unix::fs::PermissionsExt;
        std::fs::set_permissions(path, std::fs::Permissions::from_mode(0o600))?;
    }
    #[cfg(not(unix))]
    let _ = path;
    Ok(())
}

/// True if `path` is relative and has only plain components (no `..`, no
/// root, no drive prefix). Manifests are data read from disk, so a path in
/// one must never point outside the backup folder.
pub fn is_safe_relative(path: &Path) -> bool {
    !path.as_os_str().is_empty()
        && path
            .components()
            .all(|component| matches!(component, Component::Normal(_)))
}

/// True if `name` can be used as a file name on Linux, macOS and Windows
/// without escaping: ASCII letters, digits, `-` and `_`, not empty. Invoice
/// numbers satisfy this by construction (see `domain::numbering`).
pub fn is_portable_file_stem(name: &str) -> bool {
    !name.is_empty()
        && name.len() <= 64
        && name
            .chars()
            .all(|c| c.is_ascii_alphanumeric() || c == '-' || c == '_')
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn sha256_of_known_input() {
        // FIPS 180-2 test vector for "abc".
        assert_eq!(
            sha256_hex(b"abc"),
            "ba7816bf8f01cfea414140de5dae2223b00361a396177a9cb410ff61f20015ad"
        );
    }

    #[test]
    fn rejects_escaping_paths() {
        assert!(is_safe_relative(Path::new("documents/2026-0001.pdf")));
        assert!(!is_safe_relative(Path::new("../outside.pdf")));
        assert!(!is_safe_relative(Path::new("documents/../../x")));
        assert!(!is_safe_relative(Path::new("/etc/passwd")));
        assert!(!is_safe_relative(Path::new("")));
    }

    #[test]
    fn atomic_write_replaces_a_planted_temp_file() {
        let dir = tempfile::tempdir().expect("tempdir");
        let target = dir.path().join("doc.pdf");
        let elsewhere = dir.path().join("elsewhere");
        std::fs::write(&elsewhere, b"keep").expect("write");
        #[cfg(unix)]
        std::os::unix::fs::symlink(&elsewhere, dir.path().join("doc.pdf.tmp")).expect("symlink");
        #[cfg(not(unix))]
        std::fs::write(dir.path().join("doc.pdf.tmp"), b"stale").expect("write");

        write_atomic(&target, b"new").expect("write");
        assert_eq!(std::fs::read(&target).expect("read"), b"new");
        assert_eq!(std::fs::read(&elsewhere).expect("read"), b"keep");
        #[cfg(unix)]
        {
            use std::os::unix::fs::PermissionsExt;
            let mode = std::fs::metadata(&target)
                .expect("meta")
                .permissions()
                .mode();
            assert_eq!(mode & 0o777, 0o600);
        }
    }

    #[test]
    fn an_unfinished_folder_is_removed_or_renamed() {
        let dir = tempfile::tempdir().expect("tempdir");
        let count = || std::fs::read_dir(dir.path()).expect("list").count();
        let create = || UnfinishedDir::create(dir.path(), "x", |_| false).expect("create");

        let failed = create();
        std::fs::write(failed.path().join("part"), b"half").expect("write");
        drop(failed);
        assert_eq!(count(), 0);

        // Two at once under one name; the second one finished loses.
        let (first, second) = (create(), create());
        std::fs::write(first.path().join("a"), b"1").expect("write");
        std::fs::write(second.path().join("b"), b"2").expect("write");
        let target = dir.path().join("x");
        assert!(first.finish(&target).expect("first"));
        assert!(!second.finish(&target).expect("second"));
        assert!(target.join("a").exists());
        assert_eq!(count(), 1);
    }

    #[test]
    fn only_our_old_leftovers_are_swept() {
        let dir = tempfile::tempdir().expect("tempdir");
        let old = SystemTime::now() - 2 * STALE_AFTER;
        for (name, is_old) in [
            (".tmp-ours-1", true),
            (".tmp-ours-2", false),
            (".tmp-other", true),
            ("ours", true),
        ] {
            let path = dir.path().join(name);
            std::fs::create_dir(&path).expect("dir");
            if is_old && !set_modified(&path, old) {
                return; // this system cannot date a folder from std
            }
        }
        remove_stale(dir.path(), |name| name.starts_with("ours"));
        let mut left: Vec<_> = std::fs::read_dir(dir.path())
            .expect("list")
            .map(|e| e.expect("entry").file_name())
            .collect();
        left.sort();
        assert_eq!(left, [".tmp-other", ".tmp-ours-2", "ours"]);
    }

    /// False on Windows, where std cannot open a folder to change its time.
    fn set_modified(dir: &Path, at: SystemTime) -> bool {
        File::open(dir).is_ok_and(|dir| dir.set_modified(at).is_ok())
    }

    #[test]
    fn portable_stems() {
        assert!(is_portable_file_stem("2026-0001"));
        assert!(!is_portable_file_stem("2026/0001"));
        assert!(!is_portable_file_stem("a b"));
        assert!(!is_portable_file_stem(""));
    }
}
