//! Backup settings and their rules (F21).

use std::path::PathBuf;

use serde::{Deserialize, Serialize};

use crate::error::{Issue, IssueCode};

/// Daily snapshots kept by default \[spec default, "30 daily and 12 monthly"\].
pub const DEFAULT_KEEP_DAILY: u32 = 30;
/// Monthly snapshots kept by default.
pub const DEFAULT_KEEP_MONTHLY: u32 = 12;
/// Upper bounds, matching the CHECK constraints in `0003_backup_settings.sql`.
pub const MAX_KEEP_DAILY: u32 = 366;
pub const MAX_KEEP_MONTHLY: u32 = 120;

/// Where backups go and how many are kept.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct BackupSettings {
    /// Absolute folder for backups. `None` until the user picks one.
    pub target_dir: Option<PathBuf>,
    /// Keep the newest snapshot of each of this many most recent days.
    pub keep_daily: u32,
    /// Keep the newest snapshot of each of this many most recent months.
    pub keep_monthly: u32,
}

impl Default for BackupSettings {
    fn default() -> Self {
        BackupSettings {
            target_dir: None,
            keep_daily: DEFAULT_KEEP_DAILY,
            keep_monthly: DEFAULT_KEEP_MONTHLY,
        }
    }
}

impl BackupSettings {
    pub fn validate(&self) -> Vec<Issue> {
        let mut issues = Vec::new();
        if let Some(dir) = &self.target_dir {
            // A relative path would depend on the directory the scheduler
            // happens to start in; a non-UTF-8 path cannot be stored as TEXT.
            if !dir.is_absolute() || dir.to_str().is_none() {
                issues.push(Issue::new(IssueCode::InvalidFormat, "target_dir"));
            }
        }
        if !(1..=MAX_KEEP_DAILY).contains(&self.keep_daily) {
            issues.push(Issue::new(IssueCode::OutOfRange, "keep_daily"));
        }
        if self.keep_monthly > MAX_KEEP_MONTHLY {
            issues.push(Issue::new(IssueCode::OutOfRange, "keep_monthly"));
        }
        issues
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn defaults_are_valid() {
        assert!(BackupSettings::default().validate().is_empty());
    }

    #[test]
    fn rejects_relative_folder_and_bad_counts() {
        let settings = BackupSettings {
            target_dir: Some(PathBuf::from("relative/dir")),
            keep_daily: 0,
            keep_monthly: 500,
        };
        let fields: Vec<_> = settings.validate().iter().map(|i| i.field).collect();
        assert_eq!(fields, ["target_dir", "keep_daily", "keep_monthly"]);
    }
}
