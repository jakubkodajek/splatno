//! The one error shape every command returns to the frontend.
//!
//! It carries codes only, never sentences: the frontend looks `code` and
//! each issue up in its message catalog. Details that would help debugging
//! (SQL errors, paths) go to stderr, not to the window.

use chrono::NaiveDate;
use serde::Serialize;
use splatno_core::ares::AresError;
use splatno_core::bank::BankError;
use splatno_core::error::{Error, Issue};

#[derive(Debug, Serialize)]
pub struct CommandError {
    /// Stable code such as `validation_failed`, `invoice_locked` or
    /// `draft_changed_since_request`.
    pub code: String,
    /// Field problems for `validation_failed` and a missing QR Platba code
    /// (`render_failed`); empty otherwise.
    pub issues: Vec<Issue>,
    /// The booking day the error is about; only for `bank_movement_changed`.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub day: Option<NaiveDate>,
}

pub type CommandResult<T> = Result<T, CommandError>;

impl CommandError {
    pub fn code(code: &str) -> Self {
        CommandError {
            code: code.to_owned(),
            issues: Vec::new(),
            day: None,
        }
    }

    pub fn validation(issues: Vec<Issue>) -> Self {
        CommandError {
            code: "validation_failed".to_owned(),
            issues,
            day: None,
        }
    }
}

impl From<Error> for CommandError {
    fn from(error: Error) -> Self {
        if matches!(
            error,
            Error::Database(_)
                | Error::Json(_)
                | Error::Io(_)
                | Error::Render(_)
                | Error::SchemaTooNew { .. }
        ) {
            eprintln!("splatno: {error}");
        }
        let day = match error {
            Error::Bank(BankError::MovementChanged { booked_on }) => Some(booked_on),
            _ => None,
        };
        CommandError {
            code: error.code().to_owned(),
            issues: error.issues().to_vec(),
            day,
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

#[cfg(test)]
mod tests {
    use super::*;

    /// The window names the day, so the user can find the movement in
    /// internet banking. No other error has the field.
    #[test]
    fn a_changed_movement_carries_its_stored_day() {
        let booked_on = NaiveDate::from_ymd_opt(2026, 12, 10).expect("date");
        let json = |error: Error| serde_json::to_value(CommandError::from(error)).expect("json");
        assert_eq!(
            json(BankError::MovementChanged { booked_on }.into()),
            serde_json::json!({
                "code": "bank_movement_changed", "issues": [], "day": "2026-12-10"
            })
        );
        assert_eq!(
            json(BankError::Busy.into()),
            serde_json::json!({ "code": "bank_busy", "issues": [] })
        );
    }
}
