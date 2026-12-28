//! The updater without a network and without an installer: [`Fake`] stands in
//! for the plugin. Every test uses a database in its own temporary folder.

use std::collections::HashMap;
use std::path::PathBuf;
use std::sync::{Mutex, mpsc};
use std::time::Duration;

use chrono::{DateTime, TimeZone, Utc};
use serde_json::{Value, json};
use splatno_core::backup;
use splatno_core::domain::actor::Actor;
use splatno_core::domain::backup::BackupSettings;
use splatno_core::domain::update_settings::UpdateSettings;
use splatno_core::service::settings;

use super::*;
use crate::state::AppState;

const URL: &str =
    "https://github.com/jakubkodajek/splatno/releases/download/v0.2.1/Splatno_0.2.1_x64-setup.exe";
const FILE: &[u8] = b"the installer";
/// How long an install waits for running work where nothing should run.
const SOON: Duration = Duration::from_secs(5);

type Hook<'a> = Box<dyn Fn(&str) + Send + Sync + 'a>;

/// Answers as told, and writes down what it was asked for.
struct Fake<'a> {
    found: Result<Option<Found>, &'static str>,
    download: Result<(), &'static str>,
    install: Result<(), &'static str>,
    calls: Mutex<Vec<String>>,
    /// Runs inside every call, with its name: what the window sees meanwhile.
    during: Hook<'a>,
}

impl<'a> Fake<'a> {
    fn finds(found: Result<Option<Found>, &'static str>) -> Self {
        Fake {
            found,
            download: Ok(()),
            install: Ok(()),
            calls: Mutex::new(Vec::new()),
            during: Box::new(|_| ()),
        }
    }

    fn update() -> Self {
        Self::finds(Ok(Some(found())))
    }

    fn during(self, hook: impl Fn(&str) + Send + Sync + 'a) -> Self {
        Fake {
            during: Box::new(hook),
            ..self
        }
    }

    fn call(&self, name: &str) {
        self.calls.lock().expect("calls").push(name.to_owned());
        (self.during)(name);
    }

    fn calls(&self) -> Vec<String> {
        self.calls.lock().expect("calls").clone()
    }
}

impl Source for Fake<'_> {
    fn check(&self) -> Result<Option<Found>, &'static str> {
        self.call("check");
        self.found.clone()
    }

    fn download(
        &self,
        version: &str,
        progress: &mut dyn FnMut(u64, Option<u64>),
    ) -> Result<Vec<u8>, &'static str> {
        progress(4, Some(13));
        self.call(&format!("download {version}"));
        self.download.map(|()| FILE.to_vec())
    }

    fn install(&self, file: &[u8]) -> Result<(), &'static str> {
        assert_eq!(file, FILE, "what was downloaded and verified");
        self.call("install");
        self.install
    }
}

fn found() -> Found {
    Found {
        version: "0.2.1".into(),
        notes: "Opravy".into(),
        url: URL.into(),
    }
}

fn at(hour: u32) -> DateTime<Utc> {
    Utc.with_ymd_and_hms(2026, 12, 28, hour, 0, 0)
        .single()
        .expect("time")
}

struct Bench {
    folder: PathBuf,
    app: AppState,
}

impl Bench {
    fn new() -> Self {
        let folder = std::env::temp_dir().join(format!("splatno-{}", uuid::Uuid::new_v4()));
        std::fs::create_dir(&folder).expect("temporary folder");
        let app = AppState::open(Some(folder.join("data").join("splatno.db")));
        Bench { folder, app }
    }

    /// Sets a backup folder, which exists only if `exists`.
    fn backups(&self, exists: bool) -> PathBuf {
        let target = self.folder.join("backups");
        if exists {
            std::fs::create_dir(&target).expect("backup folder");
        }
        let chosen = BackupSettings {
            target_dir: Some(target.clone()),
            ..BackupSettings::default()
        };
        self.app
            .with_db(|db| Ok(settings::save_backup_settings(db, Actor::Gui, chosen)?))
            .expect("settings");
        target
    }
}

impl Drop for Bench {
    fn drop(&mut self) {
        let _ = std::fs::remove_dir_all(&self.folder);
    }
}

/// An updater that may install and has found 0.2.1.
fn with_update() -> Updates {
    let updates = Updates::new(true, true);
    check(&updates, &Fake::update());
    assert_eq!(updates.status().phase, Phase::Available);
    updates
}

fn check(updates: &Updates, source: &Fake<'_>) {
    updates.begin_check().expect("nothing else runs");
    updates.run_check(source, at(14));
}

/// Presses the button for 0.2.1 and lets it run to the end.
fn install(updates: &Updates, source: &Fake<'_>, bench: &Bench, without_backup: bool) -> bool {
    updates.begin_install("0.2.1").expect("nothing else runs");
    updates.run_install(source, &bench.app, without_backup, SOON)
}

fn assert_failed(updates: &Updates, code: &str) {
    let status = updates.status();
    assert_eq!(
        (status.phase, status.error.as_deref()),
        (Phase::Failed, Some(code))
    );
}

// --- Who asks at all (criteria 1 and 2) ------------------------------------

fn plugins(updater: Value) -> HashMap<String, Value> {
    HashMap::from([("updater".to_owned(), updater)])
}

#[test]
fn only_a_release_build_with_a_key_has_the_updater() {
    let config = plugins(json!({ "endpoints": [], "pubkey": "a2V5" }));
    assert!(is_configured(&config, false));
    assert!(!is_configured(&config, true), "a debug build");
    // The release config before the key is in it, and no config at all.
    assert!(!is_configured(&plugins(json!({ "pubkey": "" })), false));
    assert!(!is_configured(&plugins(json!({ "pubkey": " " })), false));
    assert!(!is_configured(&plugins(json!({})), false));
    assert!(!is_configured(&plugins(Value::Null), false));
    assert!(!is_configured(&HashMap::new(), false));
}

#[test]
fn a_build_without_the_updater_makes_no_request() {
    let bench = Bench::new();
    let updates = Updates::new(false, true);
    let source = Fake::update();
    updates.check_at_start(&bench.app, &source, at(8));
    assert_eq!(source.calls(), [""; 0]);
    let error = updates.begin_check().expect_err("the button");
    assert_eq!(error.code, "update_not_configured");
    assert_eq!(updates.status().phase, Phase::Idle);
}

#[test]
fn the_start_checks_once_and_only_looks() {
    let bench = Bench::new();
    let updates = Updates::new(true, true);
    let source = Fake::update();
    updates.check_at_start(&bench.app, &source, at(8));
    assert_eq!(source.calls(), ["check"]);
    let status = updates.status();
    assert_eq!(status.phase, Phase::Available);
    assert_eq!(status.checked_at, Some(at(8)));
}

#[test]
fn the_start_asks_nobody_when_the_setting_is_off_or_unreadable() {
    let bench = Bench::new();
    let off = UpdateSettings {
        check_on_start: false,
    };
    bench
        .app
        .with_db(|db| Ok(settings::save_update_settings(db, Actor::Gui, off)?))
        .expect("off");
    for app in [&bench.app, &AppState::open(None)] {
        let updates = Updates::new(true, true);
        let source = Fake::update();
        updates.check_at_start(app, &source, at(8));
        assert_eq!(source.calls(), [""; 0]);
        let status = updates.status();
        assert_eq!((status.phase, status.checked_at), (Phase::Idle, None));
        // The button still works.
        check(&updates, &source);
        assert_eq!(updates.status().phase, Phase::Available);
    }
}

// --- What a check finds (criterion 3) --------------------------------------

#[test]
fn a_check_goes_from_checking_to_its_result() {
    let updates = Updates::new(true, true);
    assert_eq!(updates.status().phase, Phase::Idle);
    let source = Fake::update().during(|_| assert_eq!(updates.status().phase, Phase::Checking));
    updates.begin_check().expect("free");
    assert_eq!(updates.status().phase, Phase::Checking, "at once");
    updates.run_check(&source, at(14));

    let status = updates.status();
    assert_eq!(status.phase, Phase::Available);
    assert_eq!(status.version.as_deref(), Some("0.2.1"));
    assert_eq!(status.notes.as_deref(), Some("Opravy"));
    assert_eq!(status.checked_at, Some(at(14)));
    assert_eq!(status.error, None);
    assert_eq!(source.calls(), ["check"], "nothing is downloaded");

    updates.begin_check().expect("again");
    updates.run_check(&Fake::finds(Ok(None)), at(15));
    let status = updates.status();
    assert_eq!(status.phase, Phase::UpToDate);
    assert_eq!((status.version, status.notes), (None, None));
    assert_eq!(status.checked_at, Some(at(15)));
}

#[test]
fn a_failed_check_is_kept_until_the_next_one() {
    let updates = Updates::new(true, true);
    check(&updates, &Fake::finds(Err("update_offline")));
    for _ in 0..2 {
        assert_failed(&updates, "update_offline");
    }
    check(&updates, &Fake::finds(Ok(None)));
    let status = updates.status();
    assert_eq!((status.phase, status.error), (Phase::UpToDate, None));
}

/// The frontend compares these names.
#[test]
fn the_phases_have_stable_names() {
    for (phase, name) in [
        (Phase::Idle, "idle"),
        (Phase::Checking, "checking"),
        (Phase::UpToDate, "up_to_date"),
        (Phase::Available, "available"),
        (Phase::Downloading, "downloading"),
        (Phase::BackingUp, "backing_up"),
        (Phase::Waiting, "waiting"),
        (Phase::Installing, "installing"),
        (Phase::Failed, "failed"),
    ] {
        assert_eq!(serde_json::to_value(phase).expect("json"), name);
    }
}

// --- What latest.json may say (criterion 5): it is not signed --------------

#[test]
fn only_downloads_of_this_repository_are_ours() {
    assert!(is_our_download(URL));
    for url in [
        "",
        "http://github.com/jakubkodajek/splatno/releases/download/v0.2.1/a.exe",
        "file:///github.com/jakubkodajek/splatno/releases/download/v0.2.1/a.exe",
        "https://github.com/someone/splatno/releases/download/v0.2.1/a.exe",
        "https://github.com/jakubkodajek/splatno-fake/releases/download/v0.2.1/a.exe",
        "https://github.com/jakubkodajek/splatno/raw/main/a.exe",
        "https://github.com.evil.tld/jakubkodajek/splatno/releases/download/v0.2.1/a.exe",
        "https://github.com@evil.tld/jakubkodajek/splatno/releases/download/v0.2.1/a.exe",
        "https://user:x@github.com/jakubkodajek/splatno/releases/download/v0.2.1/a.exe",
        "https://github.com:8443/jakubkodajek/splatno/releases/download/v0.2.1/a.exe",
        "https://evil.tld/https://github.com/jakubkodajek/splatno/releases/download/a.exe",
        // Same start, but the browser and the plugin resolve the dots.
        "https://github.com/jakubkodajek/splatno/releases/download/../../../../someone/x/a.exe",
        "https://github.com/jakubkodajek/splatno/releases/download/%2e%2e/%2E%2E/a.exe",
    ] {
        assert!(!is_our_download(url), "{url}");
    }
}

/// GitHub shows the repository as `Splatno` and ignores the case of owner and
/// repository names, so an address in either spelling is ours.
#[test]
fn the_case_of_the_repository_name_does_not_matter() {
    for repository in [
        "jakubkodajek/splatno",
        "jakubkodajek/Splatno",
        "JakubKodajek/SPLATNO",
    ] {
        let url = format!("https://github.com/{repository}/releases/download/v0.2.1/a.exe");
        assert!(is_our_download(&url), "{url}");
    }
}

#[test]
fn an_update_from_elsewhere_is_not_offered() {
    let updates = Updates::new(true, true);
    let source = Fake::finds(Ok(Some(Found {
        url: "https://example.invalid/Splatno_0.2.1_x64-setup.exe".into(),
        ..found()
    })));
    check(&updates, &source);
    assert_failed(&updates, "update_invalid");
    updates.begin_install("0.2.1").expect_err("not offered");
    assert_eq!(source.calls(), ["check"]);
}

#[test]
fn notes_are_plain_short_text() {
    assert_eq!(
        clean_notes("Příliš žluťoučký\n- kůň"),
        "Příliš žluťoučký\n- kůň"
    );
    let cleaned = clean_notes("a\u{1b}[31mb\u{0}c\u{202e}d\u{2066}e\u{2069}\u{7f}f\r\ng");
    assert!(
        !cleaned.chars().any(|c| (c.is_control() && c != '\n')
            || matches!(c, '\u{202a}'..='\u{202e}' | '\u{2066}'..='\u{2069}')),
        "{cleaned:?}"
    );
    assert!(cleaned.ends_with("f\ng"), "{cleaned:?}");
    // Characters, not bytes: `ž` has two.
    assert_eq!(clean_notes(&"ž".repeat(4000)), "ž".repeat(4000));
    assert!(clean_notes(&"ž".repeat(4001)).chars().count() <= 4000);

    let updates = Updates::new(true, true);
    let source = Fake::finds(Ok(Some(Found {
        notes: format!("\u{202e}{}", "x".repeat(5000)),
        ..found()
    })));
    check(&updates, &source);
    let notes = updates.status().notes.expect("notes");
    assert!(notes.starts_with('x') && notes.len() <= 4000);
}

/// The same characters as in core's check of free text: they show nothing,
/// but can reorder or disguise the text around them.
#[test]
fn notes_lose_invisible_and_direction_characters() {
    for c in [
        '\u{061C}',
        '\u{200B}',
        '\u{200E}',
        '\u{200F}',
        '\u{2028}',
        '\u{2029}',
        '\u{2060}',
        '\u{FEFF}',
        '\u{E0041}',
        '\u{E0100}',
    ] {
        assert_eq!(clean_notes(&format!("a{c}b")), "ab", "{c:?}");
    }
}

/// The window shows the version and the release page is built from it.
/// `release.yml` makes no other form than 1.2.3.
#[test]
fn only_a_plain_version_is_offered() {
    for version in [
        format!("0.2.1-{}", "a".repeat(1_000_000)),
        format!("0.2.{}", "1".repeat(1_000_000)),
        "0.2.1-beta.1".into(),
        "0.2.1+build".into(),
        "0.2".into(),
        "0.2.1.0".into(),
        "0..1".into(),
        "v0.2.1".into(),
        "0.2.1\u{202e}".into(),
        "0.2.\u{0661}".into(),
        String::new(),
    ] {
        let updates = Updates::new(true, true);
        check(
            &updates,
            &Fake::finds(Ok(Some(Found { version, ..found() }))),
        );
        assert_failed(&updates, "update_invalid");
        assert_eq!(updates.status().version, None);
    }
    for version in ["0.2.1", "10.20.30"] {
        let updates = Updates::new(true, true);
        let version = version.to_owned();
        check(
            &updates,
            &Fake::finds(Ok(Some(Found { version, ..found() }))),
        );
        assert_eq!(updates.status().phase, Phase::Available);
    }
}

#[test]
fn the_page_to_open_is_built_from_the_version() {
    assert_eq!(
        release_page("0.2.1"),
        "https://github.com/jakubkodajek/splatno/releases/tag/v0.2.1"
    );
}

/// `Reqwest`, `Network` and the errors of the signature library are not
/// here: they cannot be made without a request or another dependency.
#[test]
fn plugin_errors_get_our_codes() {
    use tauri_plugin_updater::Error;
    let io = |kind| Error::Io(std::io::Error::from(kind));
    let not_json = serde_json::from_str::<Value>("{").expect_err("not JSON");
    for (error, code) in [
        (Error::ReleaseNotFound, "update_no_release"),
        (Error::Serialization(not_json), "update_invalid"),
        (Error::MissingSignedVersion, "update_signature_invalid"),
        (
            Error::SignedVersionMismatch {
                signed: "0.1.0".into(),
                announced: "0.2.1".into(),
            },
            "update_signature_invalid",
        ),
        (Error::SignatureUtf8("x".into()), "update_signature_invalid"),
        (
            io(std::io::ErrorKind::PermissionDenied),
            "update_not_writable",
        ),
        (
            io(std::io::ErrorKind::ReadOnlyFilesystem),
            "update_not_writable",
        ),
        (Error::BinaryNotFoundInArchive, "update_install_failed"),
    ] {
        assert_eq!(error_code(&error), code, "{error}");
    }
}

// --- Installing (criteria 4 to 7) ------------------------------------------

#[test]
fn an_install_downloads_backs_up_and_installs_in_this_order() {
    let bench = Bench::new();
    let target = bench.backups(true);
    let updates = with_update();
    let snapshot = || backup::latest_snapshot(&target).expect("backups");
    let source = Fake::update().during(|call| {
        let status = updates.status();
        if call == "install" {
            assert_eq!(status.phase, Phase::Installing);
            assert!(snapshot().is_some(), "backed up before");
        } else {
            assert_eq!(status.phase, Phase::Downloading);
            assert_eq!((status.downloaded, status.total), (4, Some(13)));
            assert!(snapshot().is_none(), "only what is verified is worth it");
            bench.app.with_db(|_| Ok(())).expect("the app stays usable");
        }
        assert_eq!(status.version.as_deref(), Some("0.2.1"));
    });
    assert!(install(&updates, &source, &bench, false));
    assert_eq!(source.calls(), ["download 0.2.1", "install"]);
}

#[test]
fn nothing_is_installed_that_was_not_shown() {
    let updates = Updates::new(true, true);
    updates.begin_install("0.2.1").expect_err("never checked");
    check(&updates, &Fake::finds(Ok(None)));
    updates.begin_install("0.2.1").expect_err("up to date");
    check(&updates, &Fake::finds(Err("update_offline")));
    updates.begin_install("0.2.1").expect_err("nothing found");

    let updates = with_update();
    for other in ["0.2.2", "0.2.0", "", "0.2.1 "] {
        updates.begin_install(other).expect_err(other);
        assert_eq!(updates.status().phase, Phase::Available);
    }
}

/// Linux gets a link: the plugin's fallback would ask for the sudo password.
#[test]
fn where_the_app_cannot_install_itself_it_only_tells() {
    assert_eq!(SELF_INSTALL, !cfg!(target_os = "linux"));
    let updates = Updates::new(true, false);
    check(&updates, &Fake::update());
    assert_eq!(updates.status().phase, Phase::Available);
    updates.begin_install("0.2.1").expect_err("no self-install");
    assert_eq!(updates.status().phase, Phase::Available);
}

#[test]
fn a_second_action_is_refused_while_one_runs() {
    let bench = Bench::new();
    let refused = |updates: &Updates| {
        for error in [
            updates.begin_check().expect_err("check"),
            updates.begin_install("0.2.1").expect_err("install"),
        ] {
            assert_eq!(error.code, "update_in_progress");
        }
    };
    let updates = with_update();
    let source = Fake::update().during(|_| refused(&updates));
    check(&updates, &source);
    install(&updates, &source, &bench, false);
    assert_eq!(source.calls(), ["check", "download 0.2.1", "install"]);
}

#[test]
fn a_start_check_does_not_disturb_a_running_install() {
    let bench = Bench::new();
    let updates = with_update();
    updates.begin_install("0.2.1").expect("free");
    let source = Fake::update();
    updates.check_at_start(&bench.app, &source, at(9));
    assert_eq!(source.calls(), [""; 0]);
    assert_eq!(updates.status().phase, Phase::Downloading);
}

#[test]
fn a_bad_signature_installs_nothing() {
    let bench = Bench::new();
    let target = bench.backups(true);
    let updates = with_update();
    let source = Fake {
        download: Err("update_signature_invalid"),
        ..Fake::update()
    };
    assert!(!install(&updates, &source, &bench, false));
    assert_failed(&updates, "update_signature_invalid");
    assert_eq!(source.calls(), ["download 0.2.1"]);
    assert_eq!(backup::latest_snapshot(&target).expect("backups"), None);
}

#[test]
fn a_failed_backup_stops_the_install_until_the_user_says_otherwise() {
    let bench = Bench::new();
    bench.backups(false);
    let updates = with_update();
    let source = Fake::update();
    assert!(!install(&updates, &source, &bench, false));
    assert_failed(&updates, "backup_folder_missing");
    assert_eq!(source.calls(), ["download 0.2.1"]);

    assert!(install(&updates, &source, &bench, true));
    assert_eq!(source.calls().last().map(String::as_str), Some("install"));
}

#[test]
fn without_a_backup_folder_it_installs_without_a_backup() {
    let bench = Bench::new();
    let source = Fake::update();
    assert!(install(&with_update(), &source, &bench, false));
    assert_eq!(source.calls(), ["download 0.2.1", "install"]);
}

/// An update is the cure for `schema_too_new`, so a closed database must
/// not block it; but no backup can be made, which the user has to accept.
#[test]
fn a_closed_database_needs_the_same_explicit_choice() {
    let mut bench = Bench::new();
    bench.app = AppState::open(None);
    let updates = with_update();
    let source = Fake::update();
    assert!(!install(&updates, &source, &bench, false));
    assert_failed(&updates, "no_data_dir");
    assert!(install(&updates, &source, &bench, true));
}

#[test]
fn a_failed_install_reopens_the_app_and_can_be_retried() {
    let bench = Bench::new();
    let updates = with_update();
    let source = Fake {
        install: Err("update_not_writable"),
        ..Fake::update()
    }
    .during(|call| {
        if call == "install" {
            let error = bench.app.with_db(|_| Ok(())).expect_err("closed");
            assert_eq!(error.code, "update_installing");
        }
    });
    assert!(!install(&updates, &source, &bench, false));
    assert_failed(&updates, "update_not_writable");
    assert_eq!(updates.status().version.as_deref(), Some("0.2.1"));
    bench.app.with_db(|_| Ok(())).expect("works again");

    assert!(install(&updates, &Fake::update(), &bench, false), "retry");
}

fn downloads(source: &Fake<'_>) -> usize {
    let calls = source.calls();
    calls.iter().filter(|c| c.starts_with("download")).count()
}

#[test]
fn a_retry_after_a_failed_backup_does_not_download_again() {
    let bench = Bench::new();
    bench.backups(false);
    let updates = with_update();
    let source = Fake::update();
    for _ in 0..2 {
        assert!(!install(&updates, &source, &bench, false));
        assert_failed(&updates, "backup_folder_missing");
    }
    assert!(install(&updates, &source, &bench, true));
    assert_eq!(source.calls(), ["download 0.2.1", "install"]);
}

#[test]
fn a_retry_after_waiting_in_vain_does_not_download_again() {
    let bench = Bench::new();
    let updates = with_update();
    let source = Fake::update();
    updates.begin_install("0.2.1").expect("free");
    let installed = bench
        .app
        .with_own_db(|_| {
            let limit = Duration::from_millis(20);
            Ok(updates.run_install(&source, &bench.app, false, limit))
        })
        .expect("own connection");
    assert!(!installed);
    assert_failed(&updates, "update_busy");
    assert!(install(&updates, &source, &bench, false));
    assert_eq!(source.calls(), ["download 0.2.1", "install"]);
}

/// The window words the two differently: while waiting, answering a keychain
/// prompt lets the install go on.
#[test]
fn waiting_for_running_work_is_a_phase_of_its_own() {
    let bench = Bench::new();
    let updates = with_update();
    let source = Fake::update();
    updates.begin_install("0.2.1").expect("free");
    let (started, working) = mpsc::channel();
    let (finish, finished) = mpsc::channel::<()>();
    std::thread::scope(|scope| {
        let bench = &bench;
        scope.spawn(move || {
            let work = |_: &mut splatno_core::Database| {
                started.send(()).expect("the test waits");
                finished.recv().expect("told to finish");
                Ok(())
            };
            bench.app.with_own_db(work).expect("work");
        });
        working.recv().expect("started");
        let install = scope.spawn(|| updates.run_install(&source, &bench.app, false, SOON));
        let deadline = std::time::Instant::now() + SOON;
        while updates.status().phase != Phase::Waiting && std::time::Instant::now() < deadline {
            std::thread::sleep(Duration::from_millis(5));
        }
        let phase = updates.status().phase;
        let error = updates.begin_check().expect_err("still running");
        finish.send(()).expect("the work waits");
        assert_eq!(phase, Phase::Waiting);
        assert_eq!(error.code, "update_in_progress");
        assert!(install.join().expect("install"));
    });
    assert_eq!(updates.status().phase, Phase::Installing);
}

/// The kept file belongs to one check: the release may have been replaced
/// since.
#[test]
fn a_new_check_or_a_failed_install_downloads_again() {
    let bench = Bench::new();
    bench.backups(false);
    let updates = with_update();
    let source = Fake::update();
    assert!(!install(&updates, &source, &bench, false));
    check(&updates, &source);
    assert!(!install(&updates, &source, &bench, false));
    assert_eq!(downloads(&source), 2, "after a check");

    let source = Fake {
        install: Err("update_install_failed"),
        ..Fake::update()
    };
    assert!(!install(&updates, &source, &bench, true));
    assert_eq!(downloads(&source), 0, "still kept");
    assert!(!install(&updates, &source, &bench, true));
    assert_eq!(downloads(&source), 1, "after a failed install");
}

/// The window's buttons are off while an action runs, so a phase that never
/// ends would lock the updater until a restart.
#[test]
fn a_panic_in_the_plugin_ends_the_action() {
    let bench = Bench::new();
    for call in ["check", "download 0.2.1", "install"] {
        let updates = with_update();
        let source = Fake::update().during(|name| assert!(name != call, "in the plugin"));
        let run = std::panic::AssertUnwindSafe(|| {
            if call == "check" {
                check(&updates, &source);
            } else {
                install(&updates, &source, &bench, false);
            }
        });
        std::panic::catch_unwind(run).expect_err("the panic goes on");
        assert_failed(&updates, "internal");
        bench.app.with_db(|_| Ok(())).expect("the app works again");
        updates.begin_check().expect("the updater is free");
    }
}

/// Whatever hid the window for the installer, a failure shows it again.
#[test]
fn only_a_failed_install_shows_the_window_again() {
    let after = |install: &dyn Fn() -> bool| {
        let then = Mutex::new(Vec::new());
        let note = |what: &'static str| then.lock().expect("then").push(what);
        after_install(install, || note("restart"), || note("show"));
        then.into_inner().expect("then")
    };
    let bench = Bench::new();
    let updates = with_update();
    assert_eq!(
        after(&|| install(&updates, &Fake::update(), &bench, false)),
        ["restart"]
    );

    let bench = Bench::new();
    for failing in [
        Fake {
            download: Err("update_offline"),
            ..Fake::update()
        },
        Fake {
            install: Err("update_install_failed"),
            ..Fake::update()
        },
        Fake::update().during(|call| assert!(call != "install", "in the plugin")),
    ] {
        let updates = with_update();
        assert_eq!(
            after(&|| install(&updates, &failing, &bench, false)),
            ["show"]
        );
        assert_eq!(updates.status().phase, Phase::Failed);
    }
}

#[test]
fn a_thread_that_does_not_start_ends_the_action() {
    let updates = with_update();
    let no_thread = || Err::<(), _>(std::io::Error::from(std::io::ErrorKind::WouldBlock));
    updates.begin_install("0.2.1").expect("free");
    updates.started(Ok(()));
    assert_eq!(updates.status().phase, Phase::Downloading);
    updates.started(no_thread());
    assert_failed(&updates, "internal");

    updates.begin_check().expect("free again");
    updates.started(no_thread());
    assert_failed(&updates, "internal");
}

/// Windows ends the process inside `install`: a write under way would be
/// cut off.
#[test]
fn an_install_waits_for_a_write_in_flight() {
    let bench = Bench::new();
    let updates = with_update();
    let order = Mutex::new(Vec::new());
    let note = |what: &'static str| order.lock().expect("order").push(what);
    let source = Fake::update().during(|call| {
        if call == "install" {
            note("install");
        }
    });
    let (started, writing) = mpsc::channel();
    std::thread::scope(|scope| {
        scope.spawn(|| {
            bench
                .app
                .with_own_db(|_| {
                    started.send(()).expect("the test waits");
                    std::thread::sleep(Duration::from_millis(300));
                    note("write done");
                    Ok(())
                })
                .expect("write");
        });
        writing.recv().expect("started");
        assert!(install(&updates, &source, &bench, false));
    });
    assert_eq!(*order.lock().expect("order"), ["write done", "install"]);
}

#[test]
fn work_that_does_not_end_stops_the_install() {
    let bench = Bench::new();
    let updates = with_update();
    let source = Fake::update();
    updates.begin_install("0.2.1").expect("free");
    let installed = bench
        .app
        .with_own_db(|_| {
            let limit = Duration::from_millis(50);
            Ok(updates.run_install(&source, &bench.app, false, limit))
        })
        .expect("own connection");
    assert!(!installed);
    assert_failed(&updates, "update_busy");
    assert_eq!(source.calls(), ["download 0.2.1"]);
    bench.app.with_db(|_| Ok(())).expect("open again");
}
