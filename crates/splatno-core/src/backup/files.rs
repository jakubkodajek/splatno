//! File helpers shared by backups and exports: hashing, private files and
//! write-then-rename.

use std::fs::{File, OpenOptions};
use std::io::{self, Read, Write};
use std::path::{Component, Path};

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
    {
        let mut file = create_private_file(&tmp)?;
        file.write_all(bytes)?;
        file.sync_all()?;
    }
    // On Windows `rename` replaces an existing file as well
    // (std docs: it uses MoveFileExW with MOVEFILE_REPLACE_EXISTING).
    std::fs::rename(&tmp, path)
}

/// Creates (or truncates) a file that only the owner can read on Unix. On
/// Windows files inherit the folder's ACL.
fn create_private_file(path: &Path) -> io::Result<File> {
    let mut options = OpenOptions::new();
    options.write(true).create(true).truncate(true);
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
    fn portable_stems() {
        assert!(is_portable_file_stem("2026-0001"));
        assert!(!is_portable_file_stem("2026/0001"));
        assert!(!is_portable_file_stem("a b"));
        assert!(!is_portable_file_stem(""));
    }
}
