//! What the tool prints: results on stdout, diagnostics on stderr, and the
//! wording of core's error codes.
//!
//! `println!` panics when the stream cannot be written (a closed pipe, a full
//! disk under the log file), and a panic half way through `run-due` would
//! skip the backup. So a failed write is remembered here and `main` decides
//! at the end what it means.

use std::fmt::Arguments;
use std::io::{self, ErrorKind, Write};
use std::sync::OnceLock;

use splatno_core::Error;
use splatno_core::error::IssueCode;

/// The first error of a write to stdout; nothing more is printed after it.
static STDOUT_ERROR: OnceLock<io::Error> = OnceLock::new();

/// Prints one line of results. The only place this tool writes to stdout,
/// which belongs to the protocol while `splatno mcp` runs.
pub fn out(line: Arguments<'_>) {
    if STDOUT_ERROR.get().is_none()
        && let Err(error) = writeln!(io::stdout(), "{line}")
    {
        let _ = STDOUT_ERROR.set(error);
    }
}

/// Prints one line of diagnostics. If even stderr is gone there is nobody
/// left to tell.
pub fn err(line: Arguments<'_>) {
    let _ = writeln!(io::stderr(), "{line}");
}

/// Why the results could not be printed, if they could not. A reader that
/// closed the pipe (`splatno ... | head`) has what it wanted and is no error.
pub fn stdout_error() -> Option<&'static io::Error> {
    if let Err(error) = io::stdout().flush() {
        let _ = STDOUT_ERROR.set(error);
    }
    STDOUT_ERROR
        .get()
        .filter(|error| error.kind() != ErrorKind::BrokenPipe)
}

/// The message of an error and of everything that caused it, laid out like
/// `anyhow` does for an error returned from `main`.
pub fn report(error: &anyhow::Error) -> String {
    let mut messages = error.chain().map(word);
    let mut text = messages.next().unwrap_or_default();
    let causes: Vec<String> = messages.collect();
    if !causes.is_empty() {
        text += "\n\nCaused by:";
    }
    for (number, cause) in causes.iter().enumerate() {
        text += &match causes.len() {
            1 => format!("\n    {cause}"),
            _ => format!("\n    {number}: {cause}"),
        };
    }
    text
}

/// The same on one line, for a step of `run-due`.
pub fn report_line(error: &anyhow::Error) -> String {
    let messages: Vec<String> = error.chain().map(word).collect();
    messages.join(": ")
}

fn word(error: &(dyn std::error::Error + 'static)) -> String {
    match error.downcast_ref::<Error>() {
        Some(Error::Conflict(code)) => match conflict(code) {
            Some(text) => format!("{text} ({code})"),
            None => error.to_string(),
        },
        Some(Error::Validation(issues)) => {
            let mut text = error.to_string();
            for hint in issues.iter().filter_map(|issue| hint(issue.code)) {
                text += &format!("; {hint}");
            }
            text
        }
        _ => error.to_string(),
    }
}

/// The refusals a command of this tool can meet, in words. The desktop app
/// words the same codes in Czech (`src/lib/i18n/cs.ts`).
fn conflict(code: &str) -> Option<&'static str> {
    Some(match code {
        "backup_document_name_taken" => {
            "a file in the backup folder's documents/ has the name of an invoice document but \
             other content; use another backup folder"
        }
        "backup_exists" => "a backup from this second already exists; try again",
        "backup_folder_missing" => {
            "the backup folder does not exist or is not connected; it is not created automatically"
        }
        "backup_inside_data_dir" => "the backup folder must not be inside the database folder",
        "bank_account_duplicate" => "the same account is already connected",
        "bank_connection_changed" => "the connection changed meanwhile; nothing was saved",
        "bank_gap_changed" => {
            "the days not downloaded changed meanwhile; see `splatno bank status`"
        }
        "bank_not_connected" => "the account is not connected to a bank",
        "bank_provider_unavailable" => "Splatno cannot connect to this bank yet",
        "bank_provider_wrong_bank" => "Fio works only for an account with the bank code 2010",
        "design_corrupted" => "the stored design fails its checks; import it again",
        "design_in_use" => "an issued invoice was printed with this design, so it must stay",
        "export_exists" => "an export from this second already exists; try again",
        "export_folder_missing" => {
            "the folder for the export does not exist; create it first or choose another"
        }
        "file_exists" => "the output file already exists; add --force to replace it",
        "invoice_not_deliverable" => "this invoice cannot be marked as delivered",
        "invoice_not_issued" => "the invoice is not issued yet",
        "isdoc_not_supported" => "this kind of invoice cannot be exported as ISDOC yet",
        "not_a_splatno_database" => {
            "the file is another program's database; it was left unchanged, check --db"
        }
        "recurring_occurrence_taken" => "the template already created a draft for this date",
        "restore_target_damaged" => {
            "the database is damaged or was written by a newer Splatno; add --force to put the \
             backup in its place (the current file is kept under another name)"
        }
        "restore_target_in_use" => {
            "another program has the database open; close it (the desktop app, an AI app) and \
             try again"
        }
        "restore_target_not_empty" => {
            "the database already has data; add --force to replace it (a safety copy is kept)"
        }
        _ => return None,
    })
}

/// How to put right what a design file or a logo has wrong.
fn hint(code: IssueCode) -> Option<&'static str> {
    match code {
        IssueCode::NotUtf8 => Some("save the file as UTF-8 (it may be UTF-16)"),
        IssueCode::SvgDoctype => Some("remove the <!DOCTYPE ...> line from the SVG"),
        IssueCode::CmykImage => Some("save the JPEG in RGB colours, not CMYK"),
        _ => None,
    }
}

#[cfg(test)]
mod tests {
    use anyhow::Context;

    use super::*;

    #[test]
    fn errors_are_worded_with_their_code_and_causes() {
        let bare = anyhow::Error::new(Error::Conflict("file_exists"));
        assert_eq!(
            report(&bare),
            "the output file already exists; add --force to replace it (file_exists)"
        );
        let error = Err::<(), _>(bare)
            .context("cannot export invoice 1")
            .expect_err("error");
        assert_eq!(
            report(&error),
            "cannot export invoice 1\n\nCaused by:\n    the output file already exists; \
             add --force to replace it (file_exists)"
        );
        assert!(report_line(&error).starts_with("cannot export invoice 1: the output file"));
        let unknown = anyhow::Error::new(Error::Conflict("something_new"));
        assert_eq!(report(&unknown), "conflict: something_new");
    }
}
