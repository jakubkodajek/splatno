//! Splatno core: everything the desktop app, the CLI and the MCP server share.
//!
//! The crate is layered so that each layer only calls the one below it:
//!
//! - [`money`] and [`domain`]: plain types, rules and validation. No I/O.
//! - [`db`]: SQLite storage. One module per table group, plain SQL.
//! - [`service`]: use cases (create a draft, issue an invoice, approve a
//!   request). Each runs in one transaction and writes the audit log.
//!
//! Next to these, [`backup`] (snapshots, retention, verify, restore) and
//! [`export`] (CSV/JSON and documents) work with files outside the database.
//!
//! Front ends (GUI, CLI, MCP) should only call [`service`] and read through
//! [`db`]; they never write SQL themselves.

#[macro_use]
mod macros;

pub mod backup;
pub mod db;
pub mod domain;
pub mod error;
pub mod export;
pub mod money;
pub mod paths;
pub mod service;

pub use db::Database;
pub use error::{Error, Result};
