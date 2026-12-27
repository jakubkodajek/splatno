//! What the tool prints: results on stdout, diagnostics on stderr. The
//! sentences for core's error codes are in `splatno_core::output::terminal`.
//!
//! `println!` panics when the stream cannot be written (a closed pipe, a full
//! disk under the log file), and a panic half way through `run-due` would
//! skip the backup. So a failed write is remembered here and `main` decides
//! at the end what it means.

use std::fmt::Arguments;
use std::io::{self, ErrorKind, Write};
use std::sync::OnceLock;

use splatno_core::Error;
use splatno_core::output::terminal;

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

/// The same on one line.
pub fn report_line(error: &anyhow::Error) -> String {
    let messages: Vec<String> = error.chain().map(word).collect();
    messages.join(": ")
}

fn word(error: &(dyn std::error::Error + 'static)) -> String {
    match error.downcast_ref::<Error>() {
        Some(error) => terminal::describe(error),
        None => error.to_string(),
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
