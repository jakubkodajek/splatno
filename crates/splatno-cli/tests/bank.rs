//! End-to-end: `splatno bank ...` and `run-due`, as far as they can run
//! without a bank and without a keychain. Nothing here may reach the real
//! keychain of the machine that runs the tests, so a well-formed token is
//! given to the binary only on Linux, where the Secret Service can be cut off
//! through its bus address.

use std::io::Write;
use std::path::Path;
use std::process::{Command, Output, Stdio};

use splatno_core::Database;
use splatno_core::domain::actor::Actor;
use splatno_core::domain::bank_movement::BankProvider;
use splatno_core::domain::profile::NewBankAccount;
use splatno_core::money::Currency;
use splatno_core::service;

/// 64 characters, obviously not a real token.
const TOKEN: &str = "FakeTokenFakeTokenFakeTokenFakeTokenFakeTokenFakeTokenFakeTokenF";

/// Runs the binary with `input` on stdin and no Secret Service (Linux).
fn splatno(db: &Path, args: &[&str], input: &str) -> Output {
    let no_bus = db.with_file_name("no-such-bus");
    let mut child = Command::new(env!("CARGO_BIN_EXE_splatno"))
        .env("SPLATNO_TEST_TODAY", "2026-11-30")
        .env(
            "DBUS_SESSION_BUS_ADDRESS",
            format!("unix:path={}", no_bus.display()),
        )
        .arg("--db")
        .arg(db)
        .args(args)
        .stdin(Stdio::piped())
        .stdout(Stdio::piped())
        .stderr(Stdio::piped())
        .spawn()
        .expect("start splatno");
    // The command may end without reading its input (a broken pipe here).
    let _ = child
        .stdin
        .take()
        .expect("stdin")
        .write_all(input.as_bytes());
    child.wait_with_output().expect("wait")
}

fn stdout(output: &Output) -> String {
    String::from_utf8_lossy(&output.stdout).replace("\r\n", "\n")
}

fn stderr(output: &Output) -> String {
    String::from_utf8_lossy(&output.stderr).replace("\r\n", "\n")
}

/// A database with the demo account `1000000005/2010` (id 1).
fn demo_db(path: &Path) {
    let mut db = Database::open(path).expect("open");
    let account = NewBankAccount {
        label: "Main".into(),
        account_number: "1000000005".into(),
        bank_code: "2010".into(),
        iban: None,
        currency: Currency::Czk,
        is_default: true,
    };
    let id = service::profile::add_bank_account(&mut db, Actor::Gui, account).expect("account");
    assert_eq!(id, 1);
}

fn provider(path: &Path) -> BankProvider {
    let mut db = Database::open(path).expect("open");
    let views = service::bank::connections(&mut db, Actor::Cli).expect("connections");
    assert_eq!(views.len(), 1);
    assert!(!views[0].token_set, "no test stores a token");
    views[0].provider
}

#[test]
fn choosing_a_provider_shows_in_the_status() {
    let dir = tempfile::tempdir().expect("temp dir");
    let db = dir.path().join("splatno.db");
    demo_db(&db);
    let before = splatno(&db, &["bank", "status"], "");
    assert!(before.status.success(), "{before:?}");
    assert!(stdout(&before).contains("1000000005/2010"), "{before:?}");
    assert!(!stdout(&before).contains("fio"), "{before:?}");

    let set = splatno(&db, &["bank", "set-provider", "1", "fio"], "");
    assert!(set.status.success(), "{set:?}");
    assert_eq!(provider(&db), BankProvider::Fio);
    let after = splatno(&db, &["bank", "status"], "");
    assert!(after.status.success(), "{after:?}");
    assert!(stdout(&after).contains("fio"), "{after:?}");
}

#[test]
fn unavailable_providers_and_unknown_accounts_fail() {
    let dir = tempfile::tempdir().expect("temp dir");
    let db = dir.path().join("splatno.db");
    demo_db(&db);
    let good = splatno(&db, &["bank", "set-provider", "1", "fio"], "");
    assert!(good.status.success(), "{good:?}");
    for args in [
        ["bank", "set-provider", "1", "moneta"],
        ["bank", "set-provider", "1", "kb"],
        ["bank", "set-provider", "99", "fio"],
    ] {
        let output = splatno(&db, &args, "");
        assert!(!output.status.success(), "{output:?}");
        assert_eq!(stdout(&output), "", "errors go to stderr");
        assert!(!stderr(&output).is_empty());
    }
    assert_eq!(provider(&db), BankProvider::Fio);
}

/// AC-28: an argument would end up in the shell history and the process list.
#[test]
fn set_token_takes_no_token_argument() {
    let dir = tempfile::tempdir().expect("temp dir");
    let db = dir.path().join("splatno.db");
    demo_db(&db);
    let help = splatno(&db, &["bank", "set-token", "--help"], "");
    assert!(help.status.success(), "{help:?}");
    assert!(stdout(&help).contains("stdin"), "{help:?}");
    for args in [
        vec!["bank", "set-token", "1", TOKEN],
        vec!["bank", "set-token", "1", "--token", TOKEN],
    ] {
        // 2 is clap's exit code for wrong usage.
        assert_eq!(splatno(&db, &args, "").status.code(), Some(2));
    }
}

/// The user pastes the token where it does not belong. It is in the shell
/// history already; it must not get into a log as well.
fn assert_refused_without_the_token(args: &[&str]) {
    let dir = tempfile::tempdir().expect("temp dir");
    let db = dir.path().join("splatno.db");
    demo_db(&db);
    let output = splatno(&db, args, "");
    // 2 is clap's exit code for wrong usage.
    assert_eq!(output.status.code(), Some(2));
    assert_eq!(stdout(&output), "");
    let text = stderr(&output);
    assert!(!text.contains("FakeToken"), "{text}");
    assert!(!text.is_empty(), "the refusal needs an explanation");
}

#[test]
fn a_token_argument_is_refused_without_repeating_it() {
    let option = format!("--token={TOKEN}");
    assert_refused_without_the_token(&["bank", "set-token", "1", "--token", TOKEN]);
    assert_refused_without_the_token(&["bank", "set-token", "1", &option]);
    assert_refused_without_the_token(&["bank", "set-token", "1", TOKEN]);
}

#[test]
fn a_token_in_place_of_the_account_id_is_not_repeated() {
    assert_refused_without_the_token(&["bank", "set-token", TOKEN]);
}

/// Every command of `bank` may get a pasted token, not only `set-token`.
#[test]
fn no_bank_command_repeats_a_misplaced_token() {
    for command in [
        "status",
        "set-provider",
        "set-token",
        "remove-token",
        "verify",
        "sync",
        "clear-gap",
    ] {
        let option = format!("--token={TOKEN}");
        assert_refused_without_the_token(&["bank", command, TOKEN]);
        assert_refused_without_the_token(&["bank", command, "1", TOKEN]);
        assert_refused_without_the_token(&["bank", command, "1", "2", TOKEN]);
        assert_refused_without_the_token(&["bank", command, "--token", TOKEN]);
        assert_refused_without_the_token(&["bank", command, "1", &option]);
        assert_refused_without_the_token(&["bank", command, &format!("-t{TOKEN}")]);
        assert_refused_without_the_token(&["bank", &format!("{command}={TOKEN}")]);
        assert_refused_without_the_token(&["bank", &format!("{command}{TOKEN}")]);
    }
    assert_refused_without_the_token(&["bank", "clear-gap", "1", "2026-09-01", TOKEN]);
    assert_refused_without_the_token(&["bank", "set-provider", "1", "fio", TOKEN]);
}

#[test]
fn an_unknown_bank_command_is_not_repeated() {
    assert_refused_without_the_token(&["bank", TOKEN]);
    assert_refused_without_the_token(&["bank", "token", TOKEN]);
    assert_refused_without_the_token(&["bank", &format!("--{TOKEN}")]);
    assert_refused_without_the_token(&["bank", &format!("--token={TOKEN}")]);
    assert_refused_without_the_token(&[&format!("bank={TOKEN}")]);
    assert_refused_without_the_token(&["bank", "help", TOKEN]);
}

/// A token in another option before `bank` is still a token.
#[test]
fn an_option_before_bank_does_not_change_the_refusal() {
    assert_refused_without_the_token(&["--db", "x.db", "bank", TOKEN]);
    assert_refused_without_the_token(&["--db=x.db", "bank", "verify", TOKEN]);
    assert_refused_without_the_token(&["--token", TOKEN, "bank", "verify", "1"]);
}

/// Hiding the value must not hide what is wrong with the command.
#[test]
fn a_refused_bank_command_says_how_to_call_it() {
    let dir = tempfile::tempdir().expect("temp dir");
    let db = dir.path().join("splatno.db");
    let text = stderr(&splatno(&db, &["bank", "verify", "1", TOKEN], ""));
    // On Windows the usage line names the binary `splatno.exe`.
    let usage = text.replace("splatno.exe", "splatno");
    assert!(usage.contains("splatno bank verify"), "{text}");
    assert!(text.contains("shell history"), "{text}");
    let text = stderr(&splatno(&db, &["bank", "set-provider", "1", "kb"], ""));
    for provider in ["none", "fio", "other"] {
        assert!(text.contains(provider), "{provider} missing in {text}");
    }
    // Nothing to hide when something is only missing.
    let text = stderr(&splatno(&db, &["bank"], ""));
    assert!(text.contains("clear-gap"), "no list of commands: {text}");
    let text = stderr(&splatno(&db, &["bank", "verify"], ""));
    assert!(
        text.contains("<ACCOUNT_ID>") && !text.contains("history"),
        "{text}"
    );
    // Other commands keep their usual messages.
    let text = stderr(&splatno(&db, &["design", "delete", "bank"], ""));
    assert!(text.contains("'bank'"), "{text}");
}

/// AC-17, AC-18: a rejected token is not repeated anywhere.
#[test]
fn malformed_token_from_stdin_is_refused_without_repeating_it() {
    let dir = tempfile::tempdir().expect("temp dir");
    let db = dir.path().join("splatno.db");
    demo_db(&db);
    let set = splatno(&db, &["bank", "set-provider", "1", "fio"], "");
    assert!(set.status.success(), "{set:?}");
    for input in [
        String::new(),
        "\r\n".to_owned(),
        "FakeToken\n".to_owned(),
        format!("{TOKEN}F\r\n"),
    ] {
        let output = splatno(&db, &["bank", "set-token", "1"], &input);
        assert_eq!(output.status.code(), Some(1), "{output:?}");
        assert_eq!(stdout(&output), "");
        assert!(stderr(&output).contains("bank.token"), "{output:?}");
        assert!(!stderr(&output).contains("FakeToken"), "{output:?}");
    }
    assert_eq!(provider(&db), BankProvider::Fio);
}

/// AC-17, AC-20: without a keychain the token goes nowhere, not even to a
/// file.
#[cfg(target_os = "linux")]
#[test]
fn without_a_keychain_the_token_is_not_stored_or_printed() {
    let dir = tempfile::tempdir().expect("temp dir");
    let db = dir.path().join("splatno.db");
    demo_db(&db);
    let set = splatno(&db, &["bank", "set-provider", "1", "fio"], "");
    assert!(set.status.success(), "{set:?}");
    let output = splatno(&db, &["bank", "set-token", "1"], &format!("{TOKEN}\n"));
    assert_eq!(output.status.code(), Some(1), "{output:?}");
    assert!(stderr(&output).contains("keychain"), "{output:?}");
    for text in [stdout(&output), stderr(&output)] {
        assert!(!text.contains("FakeToken"), "{text}");
    }
    assert_eq!(provider(&db), BankProvider::Fio);
    for entry in std::fs::read_dir(dir.path()).expect("read dir") {
        let path = entry.expect("entry").path();
        let bytes = std::fs::read(&path).expect("read file");
        assert!(
            !bytes.windows(9).any(|w| w == b"FakeToken"),
            "{}",
            path.display()
        );
    }
}

/// AC-22: deciding about payments stays in the desktop app.
#[test]
fn bank_has_no_command_to_confirm_payments() {
    let dir = tempfile::tempdir().expect("temp dir");
    let db = dir.path().join("splatno.db");
    let help = splatno(&db, &["bank", "--help"], "");
    assert!(help.status.success(), "{help:?}");
    let text = stdout(&help).to_lowercase();
    for command in [
        "status",
        "set-provider",
        "set-token",
        "remove-token",
        "verify",
        "sync",
    ] {
        assert!(text.contains(command), "{command} missing in {text}");
    }
    for command in ["confirm", "reject", "dismiss"] {
        let output = splatno(&db, &["bank", command, "1"], "");
        assert_eq!(output.status.code(), Some(2), "{output:?}");
    }
}

/// AC-28: a scheduled run on a computer without a bank connection prints
/// what it printed before the bank sync existed.
#[test]
fn run_due_without_a_connection_prints_as_before() {
    let dir = tempfile::tempdir().expect("temp dir");
    let db = dir.path().join("splatno.db");
    demo_db(&db);
    let output = splatno(&db, &["run-due"], "");
    assert!(output.status.success(), "{output:?}");
    assert_eq!(
        stdout(&output),
        "recurring: nothing due\n\
         payments: nothing overdue or due soon, no invoice waiting to be sent\n\
         obligations: nothing due in the next 7 days\n"
    );
    assert!(!stderr(&output).contains("bank"), "{output:?}");
}

/// The keychain may ask the user for permission and wait without a limit, so
/// everything else of a scheduled run, above all the backup, comes before it.
/// Linux only: elsewhere the binary would open the real keychain.
#[cfg(target_os = "linux")]
#[test]
fn run_due_asks_the_bank_last() {
    let dir = tempfile::tempdir().expect("temp dir");
    // The backup folder must not be inside the database's folder.
    let db = dir.path().join("data").join("splatno.db");
    let backups = dir.path().join("backups");
    std::fs::create_dir(&backups).expect("backup folder");
    demo_db(&db);
    {
        let secrets = splatno_core::bank::MemorySecretStore::new();
        let mut open = Database::open(&db).expect("open");
        let fio = BankProvider::Fio;
        service::bank::set_provider(&mut open, Actor::Cli, 1, fio, &secrets).expect("Fio");
        service::bank::save_token(&mut open, Actor::Cli, 1, TOKEN, &secrets).expect("token");
    }
    let folder = backups.to_str().expect("utf-8");
    let set = splatno(&db, &["backup", "--set-dir", folder], "");
    assert!(set.status.success(), "{set:?}");

    // Both streams into one file, so the order of the lines is known.
    let log = dir.path().join("log.txt");
    let file = std::fs::File::create(&log).expect("log");
    let no_bus = dir.path().join("no-such-bus");
    let status = Command::new(env!("CARGO_BIN_EXE_splatno"))
        .env("SPLATNO_TEST_TODAY", "2026-11-30")
        .env(
            "DBUS_SESSION_BUS_ADDRESS",
            format!("unix:path={}", no_bus.display()),
        )
        .arg("--db")
        .arg(&db)
        .arg("run-due")
        .stdin(Stdio::null())
        .stdout(file.try_clone().expect("same file"))
        .stderr(file)
        .status()
        .expect("run splatno");
    assert!(!status.success(), "there is no keychain here");
    let log = std::fs::read_to_string(&log).expect("read log");
    let steps: Vec<&str> = log
        .lines()
        .filter_map(|line| line.split_once(':').map(|(step, _)| step))
        .filter(|step| ["recurring", "backup", "payments", "obligations", "bank"].contains(step))
        .collect();
    assert_eq!(
        steps,
        ["recurring", "backup", "payments", "obligations", "bank"],
        "{log}"
    );
    assert!(log.contains("keychain_unavailable"), "{log}");
}

/// AC-28: Fio is chosen but the token was never entered: nothing to do, and
/// the keychain is not opened.
#[test]
fn run_due_ignores_an_account_without_a_token() {
    let dir = tempfile::tempdir().expect("temp dir");
    let db = dir.path().join("splatno.db");
    demo_db(&db);
    let set = splatno(&db, &["bank", "set-provider", "1", "fio"], "");
    assert!(set.status.success(), "{set:?}");
    let output = splatno(&db, &["run-due"], "");
    assert!(output.status.success(), "{output:?}");
    assert!(!stderr(&output).contains("keychain"), "{output:?}");
}
