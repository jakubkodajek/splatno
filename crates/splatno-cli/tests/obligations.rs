//! End-to-end: `splatno obligations` prints the report as JSON, and
//! `splatno run-due` lists the deadlines of the next days.

use std::path::Path;
use std::process::{Command, Output};

/// Runs the binary with `today` as the date (test builds read
/// `SPLATNO_TEST_TODAY`; release builds ignore it).
fn splatno(db: &Path, today: &str, args: &[&str]) -> Output {
    Command::new(env!("CARGO_BIN_EXE_splatno"))
        .env("SPLATNO_TEST_TODAY", today)
        .arg("--db")
        .arg(db)
        .args(args)
        .output()
        .expect("run splatno")
}

#[test]
fn obligations_prints_json_for_the_year() {
    let dir = tempfile::tempdir().expect("temp dir");
    let db = dir.path().join("splatno.db");
    let output = splatno(&db, "2027-04-28", &["obligations", "--year", "2027"]);
    assert!(output.status.success(), "{output:?}");
    let json: serde_json::Value = serde_json::from_slice(&output.stdout).expect("json on stdout");
    assert_eq!(json["year"], 2027);
    assert_eq!(json["params_estimated"], false);
    assert_eq!(json["settings"]["activity"], "main");
    // Minimum social insurance for 2027 without income: 63 363 CZK.
    assert_eq!(json["estimate"]["social"]["insurance"], 6_336_300);
    assert_eq!(json["deadlines"][0]["kind"], "social_advance");

    let default_year = splatno(&db, "2027-04-28", &["obligations"]);
    assert!(default_year.status.success(), "{default_year:?}");
    let json: serde_json::Value =
        serde_json::from_slice(&default_year.stdout).expect("json on stdout");
    assert_eq!(json["year"], 2027);
}

/// Saves the default obligation settings (main activity), as the user would
/// in the desktop app's Settings.
fn save_default_settings(db: &Path) {
    let mut database = splatno_core::Database::open(db).expect("open");
    splatno_core::service::settings::save_obligation_settings(
        &mut database,
        splatno_core::domain::actor::Actor::Cli,
        splatno_core::domain::obligations::ObligationSettings::default(),
    )
    .expect("save settings");
}

#[test]
fn run_due_lists_no_obligations_before_settings_are_saved() {
    let dir = tempfile::tempdir().expect("temp dir");
    let db = dir.path().join("splatno.db");
    let output = splatno(&db, "2027-04-28", &["run-due"]);
    assert!(output.status.success(), "{output:?}");
    let stdout = String::from_utf8_lossy(&output.stdout);
    assert!(
        stdout.contains("obligations: nothing due in the next 7 days"),
        "{stdout}"
    );
}

#[test]
fn run_due_lists_obligation_deadlines() {
    let dir = tempfile::tempdir().expect("temp dir");
    let db = dir.path().join("splatno.db");
    save_default_settings(&db);
    let output = splatno(&db, "2027-04-28", &["run-due"]);
    assert!(output.status.success(), "{output:?}");
    let stdout = String::from_utf8_lossy(&output.stdout);
    assert!(
        stdout.contains("obligations: social_advance for 2027-04 due 2027-04-30"),
        "{stdout}"
    );
    assert!(
        stdout.contains("obligations: tax_return_electronic for 2026 due 2027-05-03"),
        "{stdout}"
    );
}
