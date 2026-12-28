//! Error types.
//!
//! Core never returns sentences meant for the user. Every error has a stable
//! [`Error::code`], and validation failures carry a list of [`Issue`]s with a
//! code and a field path. The GUI translates codes into Czech or English; the
//! MCP server passes them to the model as they are.

use serde::Serialize;

use crate::backup::BackupProblem;
use crate::bank::BankError;
use crate::domain::actor::Actor;

pub type Result<T, E = Error> = std::result::Result<T, E>;

#[derive(Debug, thiserror::Error)]
pub enum Error {
    /// Input or state does not satisfy the business rules.
    #[error("validation failed: {}", format_issues(.0))]
    Validation(Vec<Issue>),

    #[error("{entity} {id} not found")]
    NotFound { entity: &'static str, id: String },

    /// The invoice is no longer a draft, so it cannot be edited or deleted.
    #[error("invoice {0} is not a draft and cannot be changed")]
    InvoiceLocked(String),

    /// The action may only be performed from the desktop app.
    #[error("{action} is allowed only from the desktop app, not from {actor}")]
    GuiOnly { action: &'static str, actor: Actor },

    /// The request conflicts with the current state (for example approving a
    /// request that was already decided). The string is a stable code.
    #[error("conflict: {0}")]
    Conflict(&'static str),

    /// The database file is on a filesystem where SQLite cannot use WAL
    /// (typically a network or synced drive). The string is the mode SQLite
    /// reported instead.
    #[error("SQLite cannot use WAL for this file (journal mode is {0:?}); move it to a local disk")]
    WalUnavailable(String),

    #[error("database schema version {found} is newer than this build supports ({supported})")]
    SchemaTooNew { found: i64, supported: i64 },

    /// A backup snapshot failed verification; nothing was changed.
    #[error("backup is not usable: {}", format_list(.0))]
    BackupInvalid(Vec<BackupProblem>),

    /// Talking to the bank or to the OS keychain failed. Carries no text: the
    /// request URL holds the token, and an answer holds private data.
    #[error(transparent)]
    Bank(#[from] BankError),

    /// Typst could not render the invoice PDF. The string is Typst's
    /// diagnostic, meant for logs and bug reports.
    #[error("PDF rendering failed: {0}")]
    Render(String),

    /// The invoice cannot have the QR Platba code it must be issued with. The
    /// same code as [`Error::Render`], because that is where it used to come
    /// out; the issue says what is wrong.
    #[error("PDF rendering failed: qr_platba: {0}")]
    QrPlatba(Issue),

    /// A stored document no longer matches the SHA-256 recorded when it was
    /// written: the database file was changed outside Splatno or is damaged.
    #[error("stored {kind} of invoice {invoice_id} does not match its SHA-256")]
    DocumentCorrupted {
        invoice_id: String,
        kind: &'static str,
    },

    #[error(transparent)]
    Database(#[from] rusqlite::Error),

    #[error(transparent)]
    Json(#[from] serde_json::Error),

    #[error(transparent)]
    Io(#[from] std::io::Error),
}

impl Error {
    /// Stable machine-readable code for front ends and MCP clients.
    pub fn code(&self) -> &'static str {
        match self {
            Error::Validation(_) => "validation_failed",
            Error::NotFound { .. } => "not_found",
            Error::InvoiceLocked(_) => "invoice_locked",
            Error::GuiOnly { .. } => "gui_only",
            Error::Conflict(code) => code,
            Error::WalUnavailable(_) => "wal_unavailable",
            Error::SchemaTooNew { .. } => "schema_too_new",
            Error::BackupInvalid(_) => "backup_invalid",
            Error::Bank(error) => error.code(),
            Error::Render(_) | Error::QrPlatba(_) => "render_failed",
            Error::DocumentCorrupted { .. } => "document_corrupted",
            Error::Database(_) => "database_error",
            Error::Json(_) => "serialization_error",
            Error::Io(_) => "io_error",
        }
    }

    /// The fields that have to be put right, if the error is about any.
    pub fn issues(&self) -> &[Issue] {
        match self {
            Error::Validation(issues) => issues,
            Error::QrPlatba(issue) => std::slice::from_ref(issue),
            _ => &[],
        }
    }

    pub(crate) fn not_found(entity: &'static str, id: impl ToString) -> Self {
        Error::NotFound {
            entity,
            id: id.to_string(),
        }
    }
}

text_enum! {
    /// What is wrong with a field.
    pub enum IssueCode {
        /// The field is empty but must be filled.
        Required => "required",
        /// The value has the wrong shape (letters in an IČO, a bad pattern).
        InvalidFormat => "invalid_format",
        /// The value has the right shape but fails its checksum.
        InvalidChecksum => "invalid_checksum",
        /// The value is outside its allowed range.
        OutOfRange => "out_of_range",
        /// The field must stay empty in the current VAT mode.
        NotAllowedForVatMode => "not_allowed_for_vat_mode",
        /// The amount to pay is below zero.
        NegativeTotal => "negative_total",
        /// Two dates are in the wrong order.
        DateOrder => "date_order",
        /// The number series for the year has run out of numbers.
        SequenceExhausted => "sequence_exhausted",
        /// An invoice design may not contain this (payment details in a
        /// design text, for example).
        NotAllowedInDesign => "not_allowed_in_design",
        /// The file or image is not UTF-8 text (UTF-16 from a Windows
        /// editor, for example).
        NotUtf8 => "not_utf8",
        /// An SVG logo has a DOCTYPE, which Splatno refuses.
        SvgDoctype => "svg_doctype",
        /// A JPEG logo has CMYK (print) colours instead of RGB or grey.
        CmykImage => "cmyk_image",
        /// The text holds a character that is invisible or that no invoice
        /// font has (an emoji, for example).
        UnsupportedCharacter => "unsupported_character",
        /// The total in CZK is more than a QR Platba code can carry.
        QrAmountTooLarge => "qr_amount_too_large",
    }
}

/// One problem found by validation.
///
/// `field` is a dotted path such as `supplier.ico` or `lines.description`;
/// `line` is the zero-based line index for line fields.
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub struct Issue {
    pub code: IssueCode,
    pub field: &'static str,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub line: Option<usize>,
}

impl Issue {
    pub fn new(code: IssueCode, field: &'static str) -> Self {
        Issue {
            code,
            field,
            line: None,
        }
    }

    pub fn on_line(code: IssueCode, field: &'static str, line: usize) -> Self {
        Issue {
            code,
            field,
            line: Some(line),
        }
    }
}

impl std::fmt::Display for Issue {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self.line {
            Some(line) => write!(f, "{} ({}, line {})", self.field, self.code, line + 1),
            None => write!(f, "{} ({})", self.field, self.code),
        }
    }
}

fn format_issues(issues: &[Issue]) -> String {
    format_list(issues)
}

fn format_list<T: std::fmt::Display>(items: &[T]) -> String {
    items
        .iter()
        .map(ToString::to_string)
        .collect::<Vec<_>>()
        .join(", ")
}

/// A string that does not match any variant of a text enum.
#[derive(Debug, Clone, PartialEq, Eq, thiserror::Error)]
#[error("unknown {kind} value {value:?}")]
pub struct UnknownValue {
    pub kind: &'static str,
    pub value: String,
}

/// Turns a list of issues into `Ok(())` or `Err(Error::Validation)`.
pub(crate) fn check(issues: Vec<Issue>) -> Result<()> {
    if issues.is_empty() {
        Ok(())
    } else {
        Err(Error::Validation(issues))
    }
}
