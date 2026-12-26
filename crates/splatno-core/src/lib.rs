//! Splatno core: everything the desktop app, the CLI and the MCP server share.
//!
//! The crate is layered so that each layer only calls the one below it:
//!
//! - [`money`] and [`domain`]: plain types, rules and validation. No I/O.
//! - [`db`]: SQLite storage. One module per table group, plain SQL.
//! - [`output`]: QR Platba, PDF and e-mail text built from an invoice.
//!   Pure functions; the service layer stores what they produce.
//! - [`service`]: use cases (create a draft, issue an invoice, approve a
//!   request). Each runs in one transaction and writes the audit log.
//!
//! Next to these, [`backup`] (snapshots, retention, verify, restore) and
//! [`export`] (CSV/JSON and documents) work with files outside the database.
//!
//! [`bank`] holds the bank client: reading the bank's answers, the token type
//! and the traits for the network and the OS keychain. Only [`service::bank`]
//! uses it.
//!
//! Front ends (GUI, CLI, MCP) should only call [`service`] and read through
//! [`db`]; they never write SQL themselves.

#[macro_use]
mod macros;

pub mod ares;
pub mod backup;
pub mod bank;
pub mod db;
pub mod domain;
pub mod error;
pub mod export;
pub mod money;
pub mod output;
pub mod paths;
pub mod service;

pub use db::Database;
pub use error::{Error, Result};
