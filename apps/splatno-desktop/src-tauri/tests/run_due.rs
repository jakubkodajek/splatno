//! `splatno-desktop run-due`: what the OS scheduler of an installed app runs.
//! It must work without a window (the tests give it no display), end by
//! itself and use the exit codes of `splatno run-due`.

use std::path::{Path, PathBuf};
use std::process::{Child, Command, Output, Stdio};
use std::time::{Duration, Instant};

use splatno_core::domain::actor::Actor;
use splatno_core::domain::backup::BackupSettings;
use splatno_core::{Database, service};

struct Folder(PathBuf);

impl Folder {
    fn new() -> Self {
        let path = std::env::temp_dir().join(format!("splatno-{}", uuid::Uuid::new_v4()));
        std::fs::create_dir(&path).expect("temporary folder");
        Folder(path)
    }

    /// The backup folder may not contain the database, hence `data`.
    fn db(&self) -> PathBuf {
        self.0.join("data").join("splatno.db")
    }
}

impl Drop for Folder {
    fn drop(&mut self) {
        let _ = std::fs::remove_dir_all(&self.0);
    }
}

fn start(args: &[&str], db: &Path) -> Child {
    Command::new(env!("CARGO_BIN_EXE_splatno-desktop"))
        .arg("run-due")
        .args(args)
        .env("SPLATNO_DB", db)
        .env_remove("DISPLAY")
        .env_remove("WAYLAND_DISPLAY")
        .stdin(Stdio::null())
        .stdout(Stdio::piped())
        .stderr(Stdio::piped())
        .spawn()
        .expect("start splatno-desktop")
}

/// Waits, but not for a window that nobody will close. The little output
/// fits into the pipe.
fn finish(mut child: Child) -> Output {
    let start = Instant::now();
    while child.try_wait().expect("state of the program").is_none() {
        if start.elapsed() > Duration::from_secs(60) {
            child.kill().expect("stop the program");
            panic!("run-due did not end by itself");
        }
        std::thread::sleep(Duration::from_millis(50));
    }
    child.wait_with_output().expect("output")
}

fn text(bytes: &[u8]) -> String {
    String::from_utf8_lossy(bytes).into_owned()
}

fn set_backup_folder(db: &Path, folder: &Path) {
    let mut db = Database::open(db).expect("open");
    let settings = BackupSettings {
        target_dir: Some(folder.to_path_buf()),
        ..BackupSettings::default()
    };
    service::settings::save_backup_settings(&mut db, Actor::Cli, settings).expect("save");
}

#[test]
fn does_the_scheduled_work_and_ends() {
    let folder = Folder::new();
    let backups = folder.0.join("backups");
    std::fs::create_dir(&backups).expect("backup folder");
    set_backup_folder(&folder.db(), &backups);

    let output = finish(start(&[], &folder.db()));
    assert_eq!(output.status.code(), Some(0), "{output:?}");
    // The lines of `splatno run-due`.
    let stdout = text(&output.stdout);
    let lines: Vec<&str> = stdout.lines().collect();
    assert_eq!(lines.len(), 4, "{stdout}");
    assert_eq!(lines[0], "recurring: nothing due");
    assert!(lines[1].starts_with("backup: "), "{stdout}");
    assert!(lines[2].starts_with("payments: nothing"), "{stdout}");
    assert!(lines[3].starts_with("obligations: nothing"), "{stdout}");
    assert_eq!(
        splatno_core::backup::list_snapshots(&backups)
            .expect("list")
            .len(),
        1
    );
}

#[test]
fn a_failed_step_and_wrong_arguments_have_their_exit_codes() {
    let folder = Folder::new();
    set_backup_folder(&folder.db(), &folder.0.join("unplugged"));
    let failed = finish(start(&[], &folder.db()));
    assert_eq!(failed.status.code(), Some(1), "{failed:?}");
    assert!(text(&failed.stderr).contains("backup_folder_missing"));
    assert!(text(&failed.stdout).contains("obligations:"), "went on");

    let wrong = finish(start(&["--today", "2026-12-01"], &folder.db()));
    assert_eq!(wrong.status.code(), Some(2), "{wrong:?}");
    assert!(text(&wrong.stderr).contains("usage: "), "{wrong:?}");

    // `--db` wins over the environment variable.
    let other = folder.0.join("other").join("splatno.db");
    let other_text = other.to_str().expect("UTF-8");
    let output = finish(start(&["--db", other_text], &folder.db()));
    assert_eq!(output.status.code(), Some(0), "{output:?}");
    assert!(other.exists());
    // The words of `splatno run-due`.
    assert!(text(&output.stderr).contains("note: no database at"));
    assert!(text(&failed.stderr).contains("it is not created automatically"));
}

/// A scheduler or `| head` may close the streams while the work goes on.
#[test]
fn closed_streams_are_not_a_failure() {
    let folder = Folder::new();
    let mut child = start(&[], &folder.db());
    drop(child.stdout.take());
    drop(child.stderr.take());
    let output = finish(child);
    assert_eq!(output.status.code(), Some(0), "{output:?}");
}
