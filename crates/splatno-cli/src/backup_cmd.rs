//! `splatno backup`, `splatno export` and the backup step of `run-due`.
//!
//! ```text
//! splatno backup                          back up now, then apply retention
//! splatno backup --list                   list snapshots
//! splatno backup --verify [SNAPSHOT]      check the database and a snapshot
//!                                         (default: the newest)
//! splatno backup --restore SNAPSHOT [--force]
//! splatno backup --set-dir DIR [--keep-daily N] [--keep-monthly N]
//! ```
//!
//! `--to DIR` uses another backup folder than the configured one. SNAPSHOT is
//! a snapshot name such as `2026-11-02T215900Z` or a path to its folder.

use std::path::{Path, PathBuf};

use anyhow::{Context, Result, anyhow, bail, ensure};
use chrono::Utc;
use clap::Args;
use splatno_core::backup::{self, BackupProblem, DueBackup, SNAPSHOTS_DIR};
use splatno_core::domain::actor::Actor;
use splatno_core::domain::backup::BackupSettings;
use splatno_core::{Database, export, service};

use crate::console::{err, out, report_line};
use crate::{is_missing, open};

const ACTOR: Actor = Actor::Cli;

#[derive(Debug, Args)]
#[command(group = clap::ArgGroup::new("mode").multiple(false))]
pub struct BackupArgs {
    /// Backup folder to use instead of the configured one.
    #[arg(long, value_name = "DIR")]
    to: Option<PathBuf>,

    /// List the snapshots in the backup folder.
    #[arg(long, group = "mode")]
    list: bool,

    /// Check the live database and a snapshot (default: the newest).
    #[arg(long, group = "mode")]
    verify: bool,

    /// Replace the database with SNAPSHOT. The current data is kept as a
    /// safety copy next to the database.
    #[arg(long, group = "mode", requires = "snapshot")]
    restore: bool,

    /// Allow --restore to replace a database that already has data.
    #[arg(long, requires = "restore")]
    force: bool,

    /// Save DIR as the backup folder (it must exist).
    #[arg(long, group = "mode", value_name = "DIR")]
    set_dir: Option<PathBuf>,

    /// With --set-dir: number of daily snapshots to keep.
    #[arg(long, requires = "set_dir", value_name = "N")]
    keep_daily: Option<u32>,

    /// With --set-dir: number of monthly snapshots to keep.
    #[arg(long, requires = "set_dir", value_name = "N")]
    keep_monthly: Option<u32>,

    /// Snapshot name or folder, for --verify and --restore.
    #[arg(value_name = "SNAPSHOT")]
    snapshot: Option<String>,
}

pub fn run(db_path: &Path, args: BackupArgs) -> Result<()> {
    if args.snapshot.is_some() && !(args.verify || args.restore) {
        bail!("SNAPSHOT is only used with --verify or --restore");
    }
    if args.restore {
        return restore(db_path, &args);
    }
    if args.verify {
        return verify(db_path, &args);
    }
    if args.list
        && let Some(root) = &args.to
    {
        // Must work without the database: this is how to find a snapshot to
        // restore when the database is lost.
        return list(root);
    }
    let mut db = open(db_path)?;
    if let Some(dir) = &args.set_dir {
        return set_dir(&mut db, db_path, dir, &args);
    }
    let settings = service::settings::backup_settings(&db)?;
    let root = backup_root(args.to.as_deref(), &settings)?;
    if args.list {
        list(&root)
    } else {
        back_up(&db, &root, &settings)
    }
}

/// `--to` if given, else the configured folder.
fn backup_root(to: Option<&Path>, settings: &BackupSettings) -> Result<PathBuf> {
    to.map(Path::to_path_buf)
        .or_else(|| settings.target_dir.clone())
        .ok_or_else(|| {
            anyhow!(
                "no backup folder configured; pass --to DIR or run `splatno backup --set-dir DIR`"
            )
        })
}

fn back_up(db: &Database, root: &Path, settings: &BackupSettings) -> Result<()> {
    let outcome = backup::run_backup(db, ACTOR, root, settings, Utc::now())
        .with_context(|| format!("backup to {} failed", root.display()))?;
    let s = &outcome.snapshot;
    if s.same_volume {
        warn_same_volume();
    }
    out(format_args!("snapshot: {}", s.snapshot.path.display()));
    out(format_args!(
        "issued invoices: {}, documents: {} ({} new), database: {} bytes",
        s.issued_invoices, s.documents_total, s.documents_written, s.database_bytes
    ));
    out(format_args!(
        "retention: kept {}, removed {}",
        outcome.prune.kept,
        outcome.prune.removed.len()
    ));
    for name in &outcome.prune.protected {
        out(format_args!(
            "kept because it holds issued invoices missing from the newest snapshot: {name}"
        ));
    }
    fail_on_problems("stored documents do not match their hashes", &s.problems)
}

fn list(root: &Path) -> Result<()> {
    let snapshots = backup::list_snapshots(root)?;
    if snapshots.is_empty() {
        err(format_args!("no snapshots in {}", root.display()));
    }
    for snapshot in snapshots {
        out(format_args!("{}", snapshot.name));
    }
    Ok(())
}

/// Checks the live database, then a snapshot. Each check is made even if the
/// other one cannot be: a damaged database is when it matters that the
/// backup is good.
fn verify(db_path: &Path, args: &BackupArgs) -> Result<()> {
    let (live_ok, configured) = match open(db_path) {
        Ok(db) => {
            let live = backup::verify_database(&db)?;
            out(format_args!(
                "live database: {}",
                if live.is_empty() { "ok" } else { "PROBLEMS" }
            ));
            print_problems(&live);
            let settings = service::settings::backup_settings(&db)?;
            (live.is_empty(), settings.target_dir)
        }
        Err(error) => {
            out(format_args!("live database: PROBLEMS"));
            out(format_args!("  {}", report_line(&error)));
            (false, None)
        }
    };

    let root = args.to.clone().or(configured);
    let dir = match (args.snapshot.as_deref(), &root) {
        (Some(snapshot), _) => snapshot_dir(root.as_deref(), snapshot)?,
        (None, Some(root)) => {
            backup::latest_snapshot(root)?
                .with_context(|| format!("no snapshots in {}", root.display()))?
                .path
        }
        (None, None) => bail!(
            "only the live database was checked: no backup folder is known; pass --to DIR or run \
             `splatno backup --set-dir DIR`"
        ),
    };
    let report = backup::verify_snapshot(&dir)?;
    out(format_args!(
        "snapshot {}: {} ({} issued invoices, {} document files checked)",
        report.snapshot,
        if report.is_ok() { "ok" } else { "PROBLEMS" },
        report.issued_invoices,
        report.documents_checked
    ));
    print_problems(&report.database_problems);
    print_problems(&report.file_problems);
    if !report.can_restore() {
        err(format_args!("this snapshot cannot be restored"));
    }
    ensure!(live_ok && report.is_ok(), "verification found problems");
    Ok(())
}

fn restore(db_path: &Path, args: &BackupArgs) -> Result<()> {
    let snapshot = args.snapshot.as_deref().context("SNAPSHOT is required")?;
    // The database is asked for its backup folder only when a bare snapshot
    // name needs it: it may be the damaged file this restore replaces, and
    // reading must not create one at the target path.
    let root = match &args.to {
        Some(root) => Some(root.clone()),
        None if Path::new(snapshot).is_dir() || is_missing(db_path) => None,
        None => {
            let db = open(db_path).context(
                "cannot read the backup folder from the database; pass --to DIR to say where the \
                 backups are",
            )?;
            service::settings::backup_settings(&db)?.target_dir
        }
    };
    let dir = snapshot_dir(root.as_deref(), snapshot)?;
    let report = backup::restore_snapshot(db_path, &dir, ACTOR, args.force, Utc::now())
        .with_context(|| format!("cannot restore into {}", db_path.display()))?;
    out(format_args!(
        "restored {} into {}",
        report.snapshot,
        db_path.display()
    ));
    out(format_args!(
        "issued invoices: {}, schema version: {}",
        report.issued_invoices, report.schema_version
    ));
    if let Some(copy) = report.safety_copy {
        out(format_args!("previous data kept in {}", copy.display()));
    }
    if let Some(copy) = report.damaged_copy {
        out(format_args!(
            "the previous database could not be opened; it is kept as {}",
            copy.display()
        ));
    }
    Ok(())
}

fn set_dir(db: &mut Database, db_path: &Path, dir: &Path, args: &BackupArgs) -> Result<()> {
    ensure!(dir.is_dir(), "{} is not an existing folder", dir.display());
    let dir = std::path::absolute(dir)?;
    let placement = backup::check_target(&dir, db_path)?;
    if placement.same_volume {
        warn_same_volume();
    }
    let current = service::settings::backup_settings(db)?;
    let settings = BackupSettings {
        target_dir: Some(dir),
        keep_daily: args.keep_daily.unwrap_or(current.keep_daily),
        keep_monthly: args.keep_monthly.unwrap_or(current.keep_monthly),
    };
    let saved = service::settings::save_backup_settings(db, ACTOR, settings)?;
    if let Some(dir) = &saved.target_dir {
        out(format_args!("backup folder: {}", dir.display()));
    }
    out(format_args!(
        "keep: {} daily, {} monthly",
        saved.keep_daily, saved.keep_monthly
    ));
    Ok(())
}

/// A snapshot given as a path to its folder, or as a name inside `root`.
fn snapshot_dir(root: Option<&Path>, snapshot: &str) -> Result<PathBuf> {
    let as_path = Path::new(snapshot);
    if as_path.is_dir() {
        return Ok(as_path.to_path_buf());
    }
    ensure!(
        backup::parse_snapshot_name(snapshot).is_some(),
        "{snapshot} is neither a folder nor a snapshot name like 2026-11-02T215900Z"
    );
    let root = root.context("pass --to DIR to say which backup folder holds the snapshot")?;
    let dir = root.join(SNAPSHOTS_DIR).join(snapshot);
    ensure!(dir.is_dir(), "no snapshot {snapshot} in {}", root.display());
    Ok(dir)
}

pub fn export(db_path: &Path, to: &Path) -> Result<()> {
    let mut db = open(db_path)?;
    let report = export::export_now(&mut db, ACTOR, to)
        .with_context(|| format!("export to {} failed", to.display()))?;
    out(format_args!("export: {}", report.path.display()));
    out(format_args!(
        "contacts: {}, invoices: {}, documents: {}",
        report.contacts, report.invoices, report.documents
    ));
    fail_on_problems(
        "stored documents do not match their hashes",
        &report.problems,
    )
}

/// The backup step of `splatno run-due`.
pub fn run_due_step(db: &Database) -> Result<()> {
    match backup::run_due_backup(db, ACTOR, Utc::now())? {
        DueBackup::NotConfigured => {
            err(format_args!("backup: skipped, no backup folder configured"));
            Ok(())
        }
        DueBackup::AlreadyDone { snapshot } => {
            err(format_args!("backup: already done today ({snapshot})"));
            Ok(())
        }
        DueBackup::Done(outcome) => {
            out(format_args!(
                "backup: {}",
                outcome.snapshot.snapshot.path.display()
            ));
            fail_on_problems(
                "stored documents do not match their hashes",
                &outcome.snapshot.problems,
            )
        }
    }
}

fn warn_same_volume() {
    err(format_args!(
        "warning: the backup folder is on the same disk as the database; \
         it will not survive a disk failure. Prefer an external disk or a synced folder."
    ));
}

fn print_problems(problems: &[BackupProblem]) {
    for problem in problems {
        out(format_args!("  {problem}"));
    }
}

fn fail_on_problems(what: &str, problems: &[BackupProblem]) -> Result<()> {
    print_problems(problems);
    ensure!(problems.is_empty(), "{what}: {}", problems.len());
    Ok(())
}
