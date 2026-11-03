//! Which snapshots to keep (F21 retention).
//!
//! The rule follows restic's `--keep-daily` / `--keep-monthly`
//! (<https://restic.readthedocs.io/en/stable/060_forget.html>): going from
//! newest to oldest, keep the newest snapshot of each of the last
//! `keep_daily` days that have one, and the newest of each of the last
//! `keep_monthly` months that have one. Days and months are UTC.
//!
//! On top of that, two safety rules:
//!
//! - The newest snapshot is always kept.
//! - A snapshot is never removed while it holds an issued invoice from the
//!   last [`ISSUED_RETENTION_YEARS`] years that the newest snapshot does not
//!   have. Issued invoices cannot be deleted from the database, so normally
//!   the newest snapshot has them all; this rule matters after a restore of
//!   an older backup, and it is what makes "nothing issued is pruned before
//!   10 years" (spec, Backups) hold by construction.
//!
//! Everything here is pure; [`super::prune`] does the deleting.

use std::collections::{BTreeSet, HashSet};

use chrono::{DateTime, Datelike, Months, NaiveDate, Utc};
use uuid::Uuid;

use super::manifest::Manifest;

/// Issued invoices are kept for 10 years: § 35 of the VAT act requires 10
/// years for tax documents, the longest of the Czech retention periods
/// (spec, Legal; Fakturoid archiving guide).
pub const ISSUED_RETENTION_YEARS: u32 = 10;

/// One snapshot as seen by the retention rule.
#[derive(Debug, Clone)]
pub struct Candidate<'a> {
    pub created_at: DateTime<Utc>,
    /// `None` if the manifest could not be read; such a snapshot is kept
    /// (it might be the only copy of something) and reported by verify.
    pub manifest: Option<&'a Manifest>,
}

/// Why a snapshot stays.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum KeepReason {
    Newest,
    Daily,
    Monthly,
    /// Holds an issued invoice younger than 10 years that the newest
    /// snapshot lacks.
    IssuedInvoices,
    /// The manifest is missing or unreadable.
    Unreadable,
}

/// The decision for each candidate, in the same order as the input.
pub fn plan(
    candidates: &[Candidate<'_>],
    keep_daily: u32,
    keep_monthly: u32,
    today: NaiveDate,
) -> Vec<Option<KeepReason>> {
    let mut decisions = vec![None; candidates.len()];

    // Indices from newest to oldest.
    let mut order: Vec<usize> = (0..candidates.len()).collect();
    order.sort_by_key(|&i| std::cmp::Reverse(candidates[i].created_at));

    let Some(&newest) = order.first() else {
        return decisions;
    };
    decisions[newest] = Some(KeepReason::Newest);

    keep_buckets(
        candidates,
        &order,
        keep_daily,
        &mut decisions,
        KeepReason::Daily,
        |t| (t.year(), t.month(), t.day()),
    );
    keep_buckets(
        candidates,
        &order,
        keep_monthly,
        &mut decisions,
        KeepReason::Monthly,
        |t| (t.year(), t.month(), 0),
    );

    let newest_issued: HashSet<Uuid> = candidates[newest]
        .manifest
        .map(|m| m.issued_invoices.iter().map(|i| i.id).collect())
        .unwrap_or_default();
    let cutoff = today
        .checked_sub_months(Months::new(ISSUED_RETENTION_YEARS * 12))
        .unwrap_or(NaiveDate::MIN);

    for (i, candidate) in candidates.iter().enumerate() {
        if decisions[i].is_some() {
            continue;
        }
        decisions[i] = match candidate.manifest {
            None => Some(KeepReason::Unreadable),
            Some(manifest) => manifest
                .issued_invoices
                .iter()
                .any(|inv| inv.issue_date >= cutoff && !newest_issued.contains(&inv.id))
                .then_some(KeepReason::IssuedInvoices),
        };
    }
    decisions
}

/// Marks the newest candidate of each of the first `count` distinct buckets.
fn keep_buckets(
    candidates: &[Candidate<'_>],
    newest_first: &[usize],
    count: u32,
    decisions: &mut [Option<KeepReason>],
    reason: KeepReason,
    bucket: impl Fn(DateTime<Utc>) -> (i32, u32, u32),
) {
    let mut seen = BTreeSet::new();
    for &i in newest_first {
        if seen.len() >= count as usize {
            break;
        }
        if seen.insert(bucket(candidates[i].created_at)) {
            decisions[i].get_or_insert(reason);
        }
    }
}

#[cfg(test)]
mod tests {
    use chrono::{Duration, TimeZone};

    use super::*;
    use crate::backup::manifest::{FileEntry, IssuedInvoice};

    fn at(y: i32, m: u32, d: u32, h: u32) -> DateTime<Utc> {
        Utc.with_ymd_and_hms(y, m, d, h, 0, 0)
            .single()
            .expect("valid time")
    }

    fn manifest(issued: &[(Uuid, NaiveDate)]) -> Manifest {
        Manifest {
            format: 1,
            created_at: at(2026, 1, 1, 0),
            splatno_version: "test".into(),
            schema_version: 1,
            database: FileEntry {
                file: "splatno.db".into(),
                sha256: String::new(),
                bytes: 0,
            },
            issued_invoices: issued
                .iter()
                .map(|&(id, issue_date)| IssuedInvoice {
                    id,
                    number: id.to_string(),
                    issue_date,
                })
                .collect(),
            documents: Vec::new(),
        }
    }

    fn kept(decisions: &[Option<KeepReason>]) -> usize {
        decisions.iter().filter(|d| d.is_some()).count()
    }

    #[test]
    fn daily_for_a_year_keeps_30_daily_and_12_monthly() {
        let empty = manifest(&[]);
        let start = at(2025, 11, 3, 9);
        let candidates: Vec<_> = (0..365)
            .map(|day| Candidate {
                created_at: start + Duration::days(day),
                manifest: Some(&empty),
            })
            .collect();
        let today = start.date_naive() + Duration::days(364);
        let decisions = plan(&candidates, 30, 12, today);
        // 30 daily (the last 30 days) plus the newest of each earlier month
        // among the last 12 months. The last 30 days cover parts of 2 months,
        // whose newest snapshots are already kept as daily.
        let daily = decisions
            .iter()
            .filter(|d| **d == Some(KeepReason::Daily))
            .count();
        let monthly = decisions
            .iter()
            .filter(|d| **d == Some(KeepReason::Monthly))
            .count();
        assert_eq!(daily, 29); // the newest one is marked Newest
        assert_eq!(monthly, 10);
        assert_eq!(kept(&decisions), 40);
        assert_eq!(decisions[364], Some(KeepReason::Newest));
    }

    #[test]
    fn several_per_day_keep_only_the_newest_of_the_day() {
        let empty = manifest(&[]);
        let candidates = [
            Candidate {
                created_at: at(2026, 11, 1, 8),
                manifest: Some(&empty),
            },
            Candidate {
                created_at: at(2026, 11, 1, 18),
                manifest: Some(&empty),
            },
            Candidate {
                created_at: at(2026, 11, 2, 8),
                manifest: Some(&empty),
            },
        ];
        let decisions = plan(&candidates, 30, 0, at(2026, 11, 2, 0).date_naive());
        assert_eq!(
            decisions,
            [None, Some(KeepReason::Daily), Some(KeepReason::Newest)]
        );
    }

    #[test]
    fn keeps_snapshot_with_issued_invoice_missing_from_newest() {
        let lost = Uuid::new_v4();
        let old = manifest(&[(lost, NaiveDate::from_ymd_opt(2020, 5, 1).expect("date"))]);
        let newest = manifest(&[]);
        let candidates = [
            Candidate {
                created_at: at(2026, 1, 1, 8),
                manifest: Some(&old),
            },
            Candidate {
                created_at: at(2026, 1, 2, 8),
                manifest: Some(&newest),
            },
        ];
        // No daily or monthly slots: only the safety rules apply.
        let today = NaiveDate::from_ymd_opt(2026, 11, 2).expect("date");
        let decisions = plan(&candidates, 1, 0, today);
        assert_eq!(decisions[0], Some(KeepReason::IssuedInvoices));

        // Older than 10 years: no longer protected.
        let decisions = plan(
            &candidates,
            1,
            0,
            NaiveDate::from_ymd_opt(2030, 5, 2).expect("date"),
        );
        assert_eq!(decisions[0], None);
    }

    #[test]
    fn unreadable_manifest_is_kept() {
        let empty = manifest(&[]);
        let candidates = [
            Candidate {
                created_at: at(2026, 1, 1, 8),
                manifest: None,
            },
            Candidate {
                created_at: at(2026, 1, 2, 8),
                manifest: Some(&empty),
            },
        ];
        let decisions = plan(&candidates, 1, 0, at(2026, 1, 2, 8).date_naive());
        assert_eq!(decisions[0], Some(KeepReason::Unreadable));
    }
}
