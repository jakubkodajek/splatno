//! In-app updates (ADR-0004): what was found, what runs now and in which
//! order an install happens. The network and the installer are behind
//! [`Source`], so the tests need neither; [`Plugin`] is the real one.
//!
//! Nothing here installs on its own. A check only looks; the download starts
//! when the user presses the button for the version the window showed.

use std::collections::HashMap;
use std::panic::AssertUnwindSafe;
use std::sync::{Mutex, MutexGuard, PoisonError};
use std::time::Duration;

use chrono::{DateTime, Utc};
use serde::Serialize;
use serde_json::Value;
use splatno_core::domain::text;
use splatno_core::service::settings;
use tauri::AppHandle;
use tauri_plugin_updater::{Error, Update, UpdaterExt};

use crate::commands::backups;
use crate::error::{CommandError, CommandResult};
use crate::state::AppState;

/// Whether the app replaces itself. Not on Linux: when the system's password
/// prompt is cancelled the plugin asks for the sudo password itself, and
/// `dpkg -i` does not install new dependencies. There the window opens the
/// release page instead.
pub const SELF_INSTALL: bool = !cfg!(target_os = "linux");

/// How long an install waits for running commands before it gives up.
pub const WAIT_FOR_WORK: Duration = Duration::from_secs(30);

/// Limit for the whole request of a check.
const CHECK_TIMEOUT: Duration = Duration::from_secs(30);
/// Limit for a silence on the line.
const READ_TIMEOUT: Duration = Duration::from_secs(60);
/// Limit for a whole download, because the window is covered meanwhile and a
/// line that only trickles is never silent. Enough for 35 MB at 20 kB/s.
const DOWNLOAD_TIMEOUT: Duration = Duration::from_secs(30 * 60);

const DOWNLOADS: &str = "https://github.com/jakubkodajek/splatno/releases/download/";
const RELEASE_PAGE: &str = "https://github.com/jakubkodajek/splatno/releases/tag/v";

/// Longer release notes are cut.
const MAX_NOTES_CHARS: usize = 4000;

/// A newer version, as `latest.json` describes it. That file is not signed:
/// only the downloaded file is, together with its version.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Found {
    pub version: String,
    pub notes: String,
    pub url: String,
}

/// Where updates come from. Errors are codes for the window.
pub trait Source {
    /// The newer version, or `None` if this one is the newest.
    fn check(&self) -> Result<Option<Found>, &'static str>;

    /// Downloads the update found by the last check and verifies its
    /// signature. `progress` gets the bytes so far and the size, if known.
    fn download(
        &self,
        version: &str,
        progress: &mut dyn FnMut(u64, Option<u64>),
    ) -> Result<Vec<u8>, &'static str>;

    /// Installs what [`download`](Self::download) returned. On Windows it
    /// does not return: the installer replaces and restarts the app.
    fn install(&self, file: &[u8]) -> Result<(), &'static str>;
}

/// What the updater is doing or found last. The frontend compares the names.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Serialize)]
#[serde(rename_all = "snake_case")]
pub enum Phase {
    #[default]
    Idle,
    Checking,
    UpToDate,
    Available,
    Downloading,
    BackingUp,
    /// Until no command works with the database.
    Waiting,
    Installing,
    Failed,
}

impl Phase {
    /// Whether an action runs, so that another one must wait.
    fn is_running(self) -> bool {
        matches!(
            self,
            Phase::Checking
                | Phase::Downloading
                | Phase::BackingUp
                | Phase::Waiting
                | Phase::Installing
        )
    }
}

/// What the window shows. Kept in memory only: each start looks again.
#[derive(Debug, Clone, Default, Serialize)]
pub struct Status {
    pub phase: Phase,
    /// The version on offer. Stays after a failed install, for a retry.
    pub version: Option<String>,
    pub notes: Option<String>,
    /// When the last check ended, also a failed one.
    pub checked_at: Option<DateTime<Utc>>,
    /// Why the last action failed; only with [`Phase::Failed`].
    pub error: Option<String>,
    /// The error is about the backup before the install, so the user may
    /// choose to install without one.
    pub backup_failed: bool,
    pub downloaded: u64,
    pub total: Option<u64>,
    /// `false` in a development build and in one without a public key.
    pub configured: bool,
    /// `false` where the window offers the release page ([`SELF_INSTALL`]).
    pub self_install: bool,
}

/// The state of the updater, shared by the commands and the threads that do
/// the work. An action begins (refused if another runs) before its thread
/// starts, so two presses cannot start two.
#[derive(Debug)]
pub struct Updates {
    status: Mutex<Status>,
    /// A verified download that was not installed, because the backup failed
    /// or running work did not end: a retry need not download it again. Kept
    /// until the next check or install.
    kept: Mutex<Option<Download>>,
}

#[derive(Debug)]
struct Download {
    version: String,
    file: Vec<u8>,
}

/// Ends the action if its thread panics. The window lets the user do nothing
/// while one runs, so a phase that never ends would need a restart.
struct EndOnPanic<'a>(&'a Updates);

impl Drop for EndOnPanic<'_> {
    fn drop(&mut self) {
        if std::thread::panicking() {
            self.0.fail("internal", false);
        }
    }
}

impl Updates {
    pub fn new(configured: bool, self_install: bool) -> Self {
        Updates {
            status: Mutex::new(Status {
                configured,
                self_install,
                ..Status::default()
            }),
            kept: Mutex::new(None),
        }
    }

    pub fn status(&self) -> Status {
        self.lock().clone()
    }

    /// Every change is one assignment of plain values, so the status is
    /// whole even after a panic.
    fn lock(&self) -> MutexGuard<'_, Status> {
        self.status.lock().unwrap_or_else(PoisonError::into_inner)
    }

    fn kept(&self) -> MutexGuard<'_, Option<Download>> {
        self.kept.lock().unwrap_or_else(PoisonError::into_inner)
    }

    /// Claims the updater for a check; [`run_check`](Self::run_check) must
    /// follow.
    pub fn begin_check(&self) -> CommandResult<()> {
        let mut status = self.lock();
        if !status.configured {
            return Err(CommandError::code("update_not_configured"));
        }
        if status.phase.is_running() {
            return Err(CommandError::code("update_in_progress"));
        }
        *status = Status {
            phase: Phase::Checking,
            checked_at: status.checked_at,
            configured: status.configured,
            self_install: status.self_install,
            ..Status::default()
        };
        Ok(())
    }

    /// Looks for a newer version and keeps what it finds. Downloads nothing.
    pub fn run_check(&self, source: &dyn Source, now: DateTime<Utc>) {
        let _guard = EndOnPanic(self);
        // The release may have been replaced since the download.
        *self.kept() = None;
        let found = source.check().and_then(|found| match found {
            Some(found) if !is_our_download(&found.url) => {
                eprintln!("splatno: update from a foreign address refused");
                Err("update_invalid")
            }
            Some(found) if !is_plain_version(&found.version) => {
                eprintln!("splatno: update with a malformed version refused");
                Err("update_invalid")
            }
            other => Ok(other),
        });
        let mut status = self.lock();
        status.checked_at = Some(now);
        match found {
            Ok(None) => status.phase = Phase::UpToDate,
            Ok(Some(found)) => {
                status.phase = Phase::Available;
                status.version = Some(found.version);
                status.notes = Some(clean_notes(&found.notes));
            }
            Err(code) => {
                status.phase = Phase::Failed;
                status.error = Some(code.to_owned());
            }
        }
    }

    /// The check when the app starts. Asks nobody if the user turned it off,
    /// or if that cannot be read; the button still works then.
    pub fn check_at_start(&self, app: &AppState, source: &dyn Source, now: DateTime<Utc>) {
        if !self.status().configured {
            return;
        }
        match app.with_db(|db| Ok(settings::update_settings(db)?)) {
            Ok(settings) if settings.check_on_start => {}
            Ok(_) => return,
            Err(error) => {
                eprintln!("splatno: update check skipped ({})", error.code);
                return;
            }
        }
        // Refused if the user was faster; that check is as good as this one.
        if self.begin_check().is_ok() {
            self.run_check(source, now);
        }
    }

    /// Claims the updater for installing `version`, which must be the one on
    /// offer: the user agreed to what the window showed.
    /// [`run_install`](Self::run_install) must follow.
    pub fn begin_install(&self, version: &str) -> CommandResult<()> {
        let mut status = self.lock();
        if status.phase.is_running() {
            return Err(CommandError::code("update_in_progress"));
        }
        if !status.self_install {
            return Err(CommandError::code("update_not_configured"));
        }
        if status.version.as_deref() != Some(version) {
            return Err(CommandError::code("update_not_offered"));
        }
        status.phase = Phase::Downloading;
        status.error = None;
        status.backup_failed = false;
        status.downloaded = 0;
        status.total = None;
        Ok(())
    }

    /// Downloads and verifies the offered version, backs up, waits up to
    /// `limit` until no command works with the database, and installs.
    /// Commands work until the last step, but the window lets the user do
    /// nothing meanwhile: the restart would drop what was typed. `true` means
    /// installed: the caller must restart the app, whose commands stay
    /// refused.
    pub fn run_install(
        &self,
        source: &dyn Source,
        app: &AppState,
        without_backup: bool,
        limit: Duration,
    ) -> bool {
        let _guard = EndOnPanic(self);
        let Some(version) = self.status().version else {
            self.fail("update_not_offered", false);
            return false;
        };
        let mut progress = |downloaded, total| {
            let mut status = self.lock();
            status.downloaded = downloaded;
            status.total = total;
        };
        let kept = self.kept().take().filter(|kept| kept.version == version);
        let download = match kept {
            Some(kept) => kept,
            None => match source.download(&version, &mut progress) {
                Ok(file) => Download { version, file },
                Err(code) => {
                    self.fail(code, false);
                    return false;
                }
            },
        };
        if !without_backup {
            self.lock().phase = Phase::BackingUp;
            match backups::back_up(app) {
                Ok(()) => {}
                // The window said before the button that there is none.
                Err(error) if error.code == backups::NOT_CONFIGURED => {}
                Err(error) => {
                    *self.kept() = Some(download);
                    self.fail(&error.code, true);
                    return false;
                }
            }
        }
        self.lock().phase = Phase::Waiting;
        let mut tried = false;
        let installed = app.install_exclusively(limit, || {
            tried = true;
            self.lock().phase = Phase::Installing;
            source.install(&download.file).map_err(CommandError::code)
        });
        match installed {
            Ok(()) => true,
            Err(error) => {
                // After a failed install the file itself may be the reason.
                if !tried {
                    *self.kept() = Some(download);
                }
                self.fail(&error.code, false);
                false
            }
        }
    }

    /// Ends the action that has begun if the thread for its work did not
    /// start.
    pub fn started<T>(&self, thread: std::io::Result<T>) {
        if let Err(error) = thread {
            eprintln!("splatno: cannot start a thread for the update: {error}");
            self.fail("internal", false);
        }
    }

    fn fail(&self, code: &str, backup_failed: bool) {
        let mut status = self.lock();
        status.phase = Phase::Failed;
        status.error = Some(code.to_owned());
        status.backup_failed = backup_failed;
    }
}

/// Runs `install`, then `restart` if it says that it installed. After any
/// failure, also a panic, `show_window`: if something hid the window for the
/// installer, the user would be left with an app that runs unseen. On
/// Windows a successful install does not return, the installer restarts the
/// app.
pub fn after_install(
    install: impl FnOnce() -> bool,
    restart: impl FnOnce(),
    show_window: impl FnOnce(),
) {
    // The panic is on stderr already, and `EndOnPanic` has ended the action.
    let installed = std::panic::catch_unwind(AssertUnwindSafe(install)).unwrap_or(false);
    if installed { restart() } else { show_window() }
}

/// Whether this build has an updater: a release build whose configuration
/// (`tauri.release.conf.json`) holds a public key. The plugin must not be
/// registered otherwise, because without its configuration the app would not
/// start.
pub fn is_configured(plugins: &HashMap<String, Value>, debug_build: bool) -> bool {
    let key = plugins
        .get("updater")
        .and_then(|updater| updater.get("pubkey"))
        .and_then(Value::as_str);
    !debug_build && key.is_some_and(|key| !key.trim().is_empty())
}

/// Whether a download address is a release file of this repository. The
/// signature decides what may be installed; this keeps a changed
/// `latest.json` from sending the app elsewhere at all (the plugin only
/// warns, even about plain `http`).
///
/// GitHub ignores the case of owner and repository names and shows this one
/// as `Splatno`, so the case does not matter here either. What follows must
/// be exactly a tag and a file in plain characters: no `..`, no `%2e`, no
/// query.
fn is_our_download(url: &str) -> bool {
    let Some((start, rest)) = url.split_at_checked(DOWNLOADS.len()) else {
        return false;
    };
    let plain = |part: &str| {
        !matches!(part, "" | "." | "..")
            && part
                .bytes()
                .all(|b| b.is_ascii_alphanumeric() || matches!(b, b'.' | b'-' | b'_' | b'+'))
    };
    start.eq_ignore_ascii_case(DOWNLOADS)
        && rest
            .split_once('/')
            .is_some_and(|(tag, file)| plain(tag) && plain(file))
}

/// Whether a version is of the form 1.2.3, the only one `release.yml` makes.
/// It comes from the unsigned `latest.json` and is shown in the sidebar, so a
/// pre-release part of any length must not get there.
fn is_plain_version(version: &str) -> bool {
    let parts: Vec<&str> = version.split('.').collect();
    parts.len() == 3
        && parts
            .iter()
            .all(|part| (1..=9).contains(&part.len()) && part.bytes().all(|b| b.is_ascii_digit()))
}

/// The page of a release, built from the version: an address from
/// `latest.json` is never opened.
pub fn release_page(version: &str) -> String {
    format!("{RELEASE_PAGE}{version}")
}

/// Release notes as plain text: no control characters but the line break,
/// none that core's check of free text refuses because they show nothing but
/// can reorder or disguise the text, and not endless.
fn clean_notes(notes: &str) -> String {
    notes
        .replace('\t', " ")
        .chars()
        .filter(|&c| c == '\n' || !c.is_control())
        .filter(|&c| !text::is_invisible(c) && !matches!(c, '\u{2028}' | '\u{2029}'))
        .take(MAX_NOTES_CHARS)
        .collect()
}

/// The window's code for an error of the plugin. The details go to stderr.
fn error_code(error: &Error) -> &'static str {
    use std::io::ErrorKind;
    match error {
        Error::EmptyEndpoints | Error::UnsupportedArch | Error::UnsupportedOs => {
            "update_not_configured"
        }
        // Nothing published yet, or GitHub answered with an error.
        Error::ReleaseNotFound | Error::Network(_) => "update_no_release",
        Error::Reqwest(error) if is_bad_json(error) => "update_invalid",
        Error::Reqwest(_) => "update_offline",
        Error::Serialization(_)
        | Error::Semver(_)
        | Error::UrlParse(_)
        | Error::TargetNotFound(_)
        | Error::TargetsNotFound(_) => "update_invalid",
        Error::Minisign(_)
        | Error::Base64(_)
        | Error::SignatureUtf8(_)
        | Error::MissingSignedVersion
        | Error::SignedVersionMismatch { .. } => "update_signature_invalid",
        Error::TempDirNotOnSameMountPoint => "update_not_writable",
        Error::Io(error)
            if matches!(
                error.kind(),
                ErrorKind::PermissionDenied | ErrorKind::ReadOnlyFilesystem
            ) =>
        {
            "update_not_writable"
        }
        _ => "update_install_failed",
    }
}

/// Whether the answer arrived but is not JSON. `reqwest` calls a line that
/// broke in the middle a decoding error too, so only the cause tells.
fn is_bad_json(error: &(dyn std::error::Error + 'static)) -> bool {
    std::iter::successors(error.source(), |cause| cause.source())
        .any(|cause| cause.is::<serde_json::Error>())
}

fn logged(error: &Error) -> &'static str {
    let code = error_code(error);
    eprintln!("splatno: update: {error} ({code})");
    code
}

/// The Tauri updater plugin. It downloads and verifies; the window never
/// talks to it. Its methods wait for the network, so they run on a thread of
/// their own, never inside an async command.
///
/// Must not be used in a build where [`is_configured`] is false, because the
/// plugin is not registered there; [`Updates`] refuses before it gets here.
pub struct Plugin {
    app: AppHandle,
    /// What the last check found, with the address and the signature.
    update: Mutex<Option<Update>>,
}

impl Plugin {
    pub fn new(app: AppHandle) -> Self {
        Plugin {
            app,
            update: Mutex::new(None),
        }
    }

    fn update(&self) -> MutexGuard<'_, Option<Update>> {
        self.update.lock().unwrap_or_else(PoisonError::into_inner)
    }
}

impl Source for Plugin {
    fn check(&self) -> Result<Option<Found>, &'static str> {
        *self.update() = None;
        let updater = self
            .app
            .updater_builder()
            .timeout(CHECK_TIMEOUT)
            // Also for the redirects GitHub answers with.
            .configure_client(|client| client.https_only(true).read_timeout(READ_TIMEOUT))
            // Windows only. The plugin runs this hook before it starts the
            // installer, and its default hides every window. If a policy or
            // an antivirus then blocks the installer, the app would go on
            // without a window. After a good start the process ends anyway.
            .on_before_exit(|| ())
            .build()
            .map_err(|error| logged(&error))?;
        let update =
            tauri::async_runtime::block_on(updater.check()).map_err(|error| logged(&error))?;
        let found = update.as_ref().map(|update| Found {
            version: update.version.clone(),
            notes: update.body.clone().unwrap_or_default(),
            url: update.download_url.to_string(),
        });
        *self.update() = update;
        Ok(found)
    }

    fn download(
        &self,
        version: &str,
        progress: &mut dyn FnMut(u64, Option<u64>),
    ) -> Result<Vec<u8>, &'static str> {
        let mut update = self
            .update()
            .clone()
            .filter(|update| update.version == version)
            .ok_or("update_not_offered")?;
        update.timeout = Some(DOWNLOAD_TIMEOUT);
        let mut downloaded = 0;
        let on_chunk = |length: usize, total| {
            downloaded += length as u64;
            progress(downloaded, total);
        };
        tauri::async_runtime::block_on(update.download(on_chunk, || ()))
            .map_err(|error| logged(&error))
    }

    fn install(&self, file: &[u8]) -> Result<(), &'static str> {
        let update = self.update().clone().ok_or("update_not_offered")?;
        // Verifies the signature and the signed version once more.
        update.install(file).map_err(|error| logged(&error))
    }
}

#[cfg(test)]
mod tests;
