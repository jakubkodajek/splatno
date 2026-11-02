//! The one error shape every command returns to the frontend.
//!
//! It carries codes only, never sentences: the frontend looks `code` and
//! each issue up in its message catalog. Details that would help debugging
//! (SQL errors, paths) go to stderr, not to the window.

use serde::Serialize;
use splatno_core::ares::AresError;
use splatno_core::error::{Error, Issue};

#[derive(Debug, Serialize)]
pub struct CommandError {
    /// Stable code such as `validation_failed`, `invoice_locked` or
    /// `draft_changed_since_request`.
    pub code: String,
    /// Field problems for `validation_failed`; empty otherwise.
    pub issues: Vec<Issue>,
}

pub type CommandResult<T> = Result<T, CommandError>;

impl CommandError {
    pub fn code(code: &str) -> Self {
        CommandError {
            code: code.to_owned(),
            issues: Vec::new(),
        }
    }

    pub fn validation(issues: Vec<Issue>) -> Self {
        CommandError {
            code: "validation_failed".to_owned(),
            issues,
        }
    }
}

impl From<Error> for CommandError {
    fn from(error: Error) -> Self {
        if matches!(
            error,
            Error::Database(_) | Error::Json(_) | Error::Io(_) | Error::SchemaTooNew { .. }
        ) {
            eprintln!("splatno: {error}");
        }
        CommandError {
            code: error.code().to_owned(),
            issues: error.issues().to_vec(),
        }
    }
}

impl From<AresError> for CommandError {
    fn from(error: AresError) -> Self {
        match error {
            AresError::InvalidIco(issue) => CommandError::validation(vec![issue]),
            other => {
                eprintln!("splatno: {other}");
                CommandError::code(other.code())
            }
        }
    }
}
