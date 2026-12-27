//! How the commands behave when something around them is wrong: a mistyped
//! database path, a damaged database, an output nobody can write to.

use std::path::{Path, PathBuf};
use std::process::{Command, Output, Stdio};

use splatno_core::Database;
use splatno_core::backup;
use splatno_core::domain::actor::Actor;
use splatno_core::domain::address::Address;
use splatno_core::domain::contact::ContactData;
use splatno_core::service;
use tempfile::TempDir;

fn command(db: &Path, args: &[&str]) -> Command {
    let mut command = Command::new(env!("CARGO_BIN_EXE_splatno"));
    command
        .env("SPLATNO_TEST_TODAY", "2026-12-01")
        .arg("--db")
        .arg(db)
        .args(args);
    command
}

fn splatno(db: &Path, args: &[&str]) -> Output {
    command(db, args).output().expect("run splatno")
}

fn stdout(output: &Output) -> String {
    String::from_utf8_lossy(&output.stdout).replace("\r\n", "\n")
}

fn stderr(output: &Output) -> String {
    String::from_utf8_lossy(&output.stderr).replace("\r\n", "\n")
}

fn text(path: &Path) -> &str {
    path.to_str().expect("utf-8 path")
}

/// A database with one contact, whose backup folder is set and exists.
struct Fixture {
    dir: TempDir,
    db: PathBuf,
    backups: PathBuf,
}

fn fixture() -> Fixture {
    let dir = tempfile::tempdir().expect("temp dir");
    let db = dir.path().join("data").join("splatno.db");
    let backups = dir.path().join("backups");
    std::fs::create_dir(&backups).expect("backup folder");
    let mut open = Database::open(&db).expect("open");
    let contact = ContactData {
        name: "Odběratel s.r.o.".into(),
        address: Address {
            street: "Demo 1".into(),
            city: "Praha".into(),
            postal_code: "110 00".into(),
            country: "CZ".into(),
        },
        ..ContactData::default()
    };
    service::contacts::create_contact(&mut open, Actor::Gui, contact).expect("contact");
    let mut settings = service::settings::backup_settings(&open).expect("settings");
    settings.target_dir = Some(backups.clone());
    service::settings::save_backup_settings(&mut open, Actor::Cli, settings).expect("save");
    Fixture { dir, db, backups }
}

fn snapshots(f: &Fixture) -> Vec<String> {
    let list = backup::list_snapshots(&f.backups).expect("list");
    list.into_iter().map(|snapshot| snapshot.name).collect()
}

#[test]
fn a_mistyped_database_path_is_an_error_and_creates_nothing() {
    let dir = tempfile::tempdir().expect("temp dir");
    let db = dir.path().join("typo").join("missing.db");
    let to = text(dir.path());
    for args in [
        &["info"][..],
        &["recurring", "list"],
        &["design", "list"],
        &["bank", "status"],
        &["email-text", "20260001"],
        &["export", "--to", to],
        &["backup"],
        &["backup", "--set-dir", to],
        &["backup", "--verify"],
    ] {
        let output = splatno(&db, args);
        assert_eq!(output.status.code(), Some(1), "{args:?}: {output:?}");
        let all = stdout(&output) + &stderr(&output);
        assert!(all.contains("no database at"), "{args:?}: {all}");
        assert!(!dir.path().join("typo").exists(), "{args:?}");
    }
    // The estimate needs no data.
    let output = splatno(&db, &["obligations", "--year", "2026"]);
    assert!(output.status.success(), "{output:?}");
    assert!(stderr(&output).contains("no database at"));
    assert!(!dir.path().join("typo").exists());

    assert!(splatno(&db, &["init"]).status.success());
    assert!(splatno(&db, &["info"]).status.success());
}

#[test]
fn another_programs_database_is_refused_with_a_reason() {
    let dir = tempfile::tempdir().expect("temp dir");
    let db = dir.path().join("other.sqlite");
    other_program_file(&db);
    let before = std::fs::read(&db).expect("read");
    let output = splatno(&db, &["init"]);
    assert_eq!(output.status.code(), Some(1));
    assert!(stderr(&output).contains("another program's database"));
    assert_eq!(std::fs::read(&db).expect("read"), before);
}

/// Stands in for another program's file: a database that has a schema version
/// but not all of Splatno's tables.
fn other_program_file(path: &Path) {
    let db = Database::open(path).expect("open");
    db.conn()
        .execute_batch("ALTER TABLE audit_log RENAME TO something_else")
        .expect("rename");
}

#[test]
fn restore_with_force_replaces_a_damaged_database() {
    let f = fixture();
    assert!(splatno(&f.db, &["backup"]).status.success());
    let name = snapshots(&f).remove(0);
    std::fs::write(&f.db, b"garbage ".repeat(2000)).expect("damage");

    let bare = splatno(&f.db, &["backup", "--restore", &name, "--force"]);
    assert!(stderr(&bare).contains("pass --to DIR"), "{bare:?}");

    // The snapshot can be found and checked without the database.
    let to = text(&f.backups);
    let list = splatno(&f.db, &["backup", "--list", "--to", to]);
    assert_eq!(stdout(&list).trim(), name, "{list:?}");
    let verify = splatno(&f.db, &["backup", "--verify", "--to", to]);
    assert_eq!(verify.status.code(), Some(1));
    assert!(stdout(&verify).contains("live database: PROBLEMS"));
    assert!(stdout(&verify).contains(&format!("snapshot {name}: ok")));

    let unforced = splatno(&f.db, &["backup", "--restore", &name, "--to", to]);
    assert_eq!(unforced.status.code(), Some(1));
    assert!(stderr(&unforced).contains("--force"), "{unforced:?}");

    let restored = splatno(
        &f.db,
        &["backup", "--restore", &name, "--to", to, "--force"],
    );
    assert!(restored.status.success(), "{restored:?}");
    assert!(stdout(&restored).contains("splatno.db.damaged-"));
    let info = splatno(&f.db, &["info"]);
    assert!(info.status.success(), "{info:?}");
}

/// A database that still opens but is damaged inside: the snapshot is checked
/// all the same, whether the folder is given or read from the database.
#[test]
fn verify_goes_on_to_the_snapshot_when_the_database_is_damaged_inside() {
    const PAGE: usize = 4096;
    let f = fixture();
    assert!(splatno(&f.db, &["backup"]).status.success());
    let name = snapshots(&f).remove(0);
    let healthy = std::fs::read(&f.db).expect("read");
    let to = text(&f.backups);
    let mut opened = 0;
    for page in 1..healthy.len() / PAGE {
        let mut spoiled = healthy.clone();
        spoiled[page * PAGE..(page + 1) * PAGE].fill(0xFF);
        std::fs::write(&f.db, &spoiled).expect("damage");
        opened += usize::from(Database::open(&f.db).is_ok());
        let verify = splatno(&f.db, &["backup", "--verify", "--to", to]);
        assert_eq!(verify.status.code(), Some(1), "page {page}: {verify:?}");
        let output = stdout(&verify);
        assert!(output.contains("live database: PROBLEMS\n  "), "{output}");
        assert!(output.contains(&format!("snapshot {name}: ok")), "{output}");
    }
    assert!(opened > 0);
}

/// The lock another process holds is seen, also on Linux and macOS, where an
/// open file could be renamed.
#[test]
fn restore_with_force_refuses_while_another_program_has_the_database_open() {
    let f = fixture();
    assert!(splatno(&f.db, &["backup"]).status.success());
    let name = snapshots(&f).remove(0);
    let open = Database::open(&f.db).expect("open");
    open.conn()
        .execute_batch("PRAGMA user_version = 999")
        .expect("a newer Splatno");
    let to = text(&f.backups);
    let args = ["backup", "--restore", &name, "--to", to, "--force"];
    let refused = splatno(&f.db, &args);
    assert_eq!(refused.status.code(), Some(1), "{refused:?}");
    assert!(
        stderr(&refused).contains("(restore_target_in_use)"),
        "{refused:?}"
    );
    drop(open);
    let restored = splatno(&f.db, &args);
    assert!(restored.status.success(), "{restored:?}");
}

#[test]
fn verify_without_a_backup_folder_checks_the_live_database() {
    let dir = tempfile::tempdir().expect("temp dir");
    let db = dir.path().join("splatno.db");
    assert!(splatno(&db, &["init"]).status.success());
    let output = splatno(&db, &["backup", "--verify"]);
    assert_eq!(stdout(&output), "live database: ok\n");
    // Not a success: no backup was checked.
    assert_eq!(output.status.code(), Some(1));
    assert!(stderr(&output).contains("--set-dir"), "{output:?}");
}

#[test]
fn two_exports_and_backups_in_a_row_succeed() {
    let f = fixture();
    let to = f.dir.path().join("exports");
    std::fs::create_dir(&to).expect("export folder");
    for _ in 0..2 {
        assert!(
            splatno(&f.db, &["export", "--to", text(&to)])
                .status
                .success()
        );
        assert!(splatno(&f.db, &["backup"]).status.success());
    }
    assert_eq!(std::fs::read_dir(&to).expect("dir").count(), 2);
    // Retention keeps one backup of a day.
    assert_eq!(snapshots(&f).len(), 1);
}

#[test]
fn refusals_say_what_to_do() {
    let f = fixture();
    let missing = f.dir.path().join("no-such-folder");
    let missing = text(&missing);
    let output = splatno(&f.db, &["export", "--to", missing]);
    assert!(stderr(&output).contains("create it first"), "{output:?}");
    assert!(stderr(&output).contains("(export_folder_missing)"));
    let output = splatno(&f.db, &["backup", "--to", missing]);
    assert!(stderr(&output).contains("does not exist or is not connected"));
}

#[test]
fn a_template_file_from_a_windows_editor_is_read() {
    let f = fixture();
    let json = r#"{"name": "Monthly", "contact_id": 1, "active": true,
        "schedule": {"day_of_month": 1, "interval_months": 1},
        "lines": [{"description": "Work", "quantity": "1", "unit": "h", "unit_price": 80000}]}"#;
    let file = f.dir.path().join("template.json");
    std::fs::write(&file, format!("\u{feff}{json}")).expect("write");
    let output = splatno(&f.db, &["recurring", "create", text(&file)]);
    assert!(output.status.success(), "{output:?}");

    let utf_16: Vec<u8> = json.encode_utf16().flat_map(u16::to_le_bytes).collect();
    std::fs::write(&file, &utf_16).expect("write");
    let output = splatno(&f.db, &["recurring", "create", text(&file)]);
    assert!(stderr(&output).contains("save it as UTF-8"), "{output:?}");
    let output = splatno(&f.db, &["design", "import", text(&file)]);
    assert!(stderr(&output).contains("not_utf8"), "{output:?}");
}

/// The reader of the pipe closes it before the command prints.
#[test]
fn a_closed_pipe_ends_a_command_quietly() {
    let f = fixture();
    let mut child = command(&f.db, &["design", "file"])
        .stdout(Stdio::piped())
        .stderr(Stdio::piped())
        .spawn()
        .expect("spawn");
    drop(child.stdout.take());
    let output = child.wait_with_output().expect("wait");
    assert!(output.status.success(), "{output:?}");
    assert!(!stderr(&output).contains("panicked"), "{output:?}");
}

/// The scheduler's log is on a full disk, or the scheduler closed the pipe.
#[test]
fn run_due_backs_up_although_nothing_can_be_printed() {
    let f = fixture();
    let mut child = command(&f.db, &["run-due"])
        .stdout(Stdio::piped())
        .stderr(Stdio::piped())
        .spawn()
        .expect("spawn");
    drop(child.stdout.take());
    drop(child.stderr.take());
    let status = child.wait().expect("wait");
    assert!(status.success(), "{status:?}");
    assert_eq!(snapshots(&f).len(), 1);
}

#[cfg(target_os = "linux")]
#[test]
fn a_full_disk_under_stdout_is_reported_but_does_not_fail_run_due() {
    let f = fixture();
    let full = || std::fs::File::create("/dev/full").expect("/dev/full");
    let output = command(&f.db, &["run-due"])
        .stdout(full())
        .output()
        .expect("run");
    assert!(output.status.success(), "{output:?}");
    assert!(stderr(&output).contains("cannot print the results"));
    assert_eq!(snapshots(&f).len(), 1);

    let output = command(&f.db, &["info"])
        .stdout(full())
        .output()
        .expect("run");
    assert_eq!(output.status.code(), Some(1), "{output:?}");
    assert!(stderr(&output).contains("cannot print the results"));
}

/// The scheduler's log says what to do and names the failure once.
#[test]
fn a_failed_step_of_run_due_is_worded() {
    let f = fixture();
    std::fs::remove_dir(&f.backups).expect("unplug the disk");
    let output = splatno(&f.db, &["run-due"]);
    assert_eq!(output.status.code(), Some(1), "{output:?}");
    let errors = stderr(&output);
    let line = "backup: the backup folder does not exist or is not connected; it is not created \
                automatically (backup_folder_missing)\n";
    assert!(errors.contains(line), "{errors}");
    assert_eq!(errors.matches("Error: ").count(), 1, "{errors}");
    assert!(errors.ends_with("Error: some scheduled work failed; see the messages above\n"));
    // The later steps still ran.
    assert!(stdout(&output).contains("obligations: "), "{output:?}");
}
