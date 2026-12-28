//! Tauri commands, one module per screen.
//!
//! Every command is `async` in Tauri's sense (it runs on a worker thread, not
//! the window's main thread) and uses snake_case argument names, so the
//! TypeScript wrappers in src/lib/api.ts use the same names as the Rust code.

pub mod ai;
pub mod app;
pub mod approvals;
pub mod backups;
pub mod bank;
pub mod contacts;
pub mod dashboard;
pub mod designs;
pub mod documents;
pub mod invoices;
pub mod obligations;
pub mod settings;
pub mod tags;
pub mod updates;

use chrono::NaiveDate;

/// The user's local date. Core takes `today` as an argument so that tests can
/// fix it; only the front ends read the clock.
pub(crate) fn today() -> NaiveDate {
    chrono::Local::now().date_naive()
}
