//! English sentences for core's error codes, for a terminal and for the log
//! of a scheduled run. They are here and not in a front end because two
//! programs print the same log: the CLI and the desktop app's `run-due`
//! (`service::scheduled`). The window words the same codes in Czech
//! (`apps/splatno-desktop/src/lib/i18n/cs.ts`), and MCP passes codes on.

use crate::error::{Error, Issue, IssueCode};

/// What went wrong and, where the reader can do something, what to do. The
/// code stays in brackets: the documentation explains errors by code.
pub fn describe(error: &Error) -> String {
    match error {
        Error::Conflict(code) => match conflict(code) {
            Some(text) => format!("{text} ({code})"),
            None => error.to_string(),
        },
        Error::Bank(bank) => format!("{bank} ({})", bank.code()),
        _ => format!("{error}{}", hints(error.issues())),
    }
}

/// The hints for a list of issues, each once, to put after the list.
pub fn hints(issues: &[Issue]) -> String {
    let mut seen: Vec<&str> = Vec::new();
    for hint in issues.iter().filter_map(|issue| hint(issue.code)) {
        if !seen.contains(&hint) {
            seen.push(hint);
        }
    }
    seen.iter().map(|hint| format!("; {hint}")).collect()
}

/// Every code of [`Error::Conflict`]; the test below finds a missing one.
fn conflict(code: &str) -> Option<&'static str> {
    Some(match code {
        "action_not_supported_yet" => "this kind of request cannot be approved yet",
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
        "bank_match_changed" => "the payment no longer matches the invoice as it was shown",
        "bank_movement_assigned" => "the payment already belongs to an invoice",
        "bank_movement_dismissed" => "the payment was set aside; put it back first",
        "bank_movement_not_incoming" => "the movement is not an incoming payment",
        "bank_movement_other_currency" => {
            "the payment is in another currency than the invoice, so it cannot be linked"
        }
        "bank_movement_reversed" => "the bank took this payment back",
        "bank_not_connected" => "the account is not connected to a bank",
        "bank_provider_unavailable" => "Splatno cannot connect to this bank yet",
        "bank_provider_wrong_bank" => "Fio works only for an account with the bank code 2010",
        "design_corrupted" => "the stored design fails its checks; import it again",
        "design_in_use" => "an issued invoice was printed with this design, so it must stay",
        "draft_changed_since_request" => "the draft changed after the request was made",
        "export_exists" => "an export from this second already exists; try again",
        "export_folder_missing" => {
            "the folder for the export does not exist; create it first or choose another"
        }
        "file_exists" => "the output file already exists; add --force to replace it",
        "invoice_not_deliverable" => "this invoice cannot be marked as delivered",
        "invoice_not_issued" => "the invoice is not issued yet",
        "invoice_not_overdue" => "the invoice is not overdue",
        "invoice_not_payable" => "this invoice cannot be marked as paid",
        "invoice_number_taken" => "another invoice already has this number",
        "isdoc_not_supported" => "this kind of invoice cannot be exported as ISDOC yet",
        "mileage_rate_missing" => "the contact has no rate per kilometre",
        "not_a_splatno_database" => {
            "the file is another program's database; it was left unchanged, check --db"
        }
        "pending_action_decided" => "the request was already decided",
        "pending_action_open" => "the draft has a request waiting for approval",
        "recurring_occurrence_taken" => "the template already created a draft for this date",
        "restore_target_damaged" => {
            "the database is damaged or was written by a newer Splatno; close the desktop app and \
             AI apps first, then add --force to put the backup in its place (the current file is \
             kept under another name)"
        }
        "restore_target_in_use" => {
            "another program has the database open; close it (the desktop app, an AI app) and \
             try again"
        }
        "restore_target_not_empty" => {
            "the database already has data; add --force to replace it (a safety copy is kept)"
        }
        "tag_name_taken" => "another tag already has this name",
        _ => return None,
    })
}

/// How to put an issue right, where its code alone does not say it.
fn hint(code: IssueCode) -> Option<&'static str> {
    match code {
        IssueCode::NotUtf8 => Some("save the file as UTF-8 (it may be UTF-16)"),
        IssueCode::SvgDoctype => Some("remove the <!DOCTYPE ...> line from the SVG"),
        IssueCode::CmykImage => Some("save the JPEG in RGB colours, not CMYK"),
        IssueCode::UnsupportedCharacter => {
            Some("remove emoji, invisible characters and others no invoice font has")
        }
        IssueCode::SequenceExhausted => Some("the number series of this year is full"),
        IssueCode::QrAmountTooLarge => {
            Some("a QR Platba code carries less than 10 000 000 CZK; split it into more invoices")
        }
        IssueCode::NegativeTotal => {
            Some("an ordinary invoice cannot have a negative total; check the lines")
        }
        IssueCode::Required
        | IssueCode::InvalidFormat
        | IssueCode::InvalidChecksum
        | IssueCode::OutOfRange
        | IssueCode::NotAllowedForVatMode
        | IssueCode::DateOrder
        | IssueCode::NotAllowedInDesign => None,
    }
}

#[cfg(test)]
mod tests {
    use std::path::Path;

    use super::*;
    use crate::bank::BankError;

    fn sources(folder: &Path, texts: &mut Vec<String>) {
        for entry in std::fs::read_dir(folder).expect("source folder") {
            let path = entry.expect("entry").path();
            if path.is_dir() {
                sources(&path, texts);
            } else if path.extension().is_some_and(|ext| ext == "rs") {
                texts.push(std::fs::read_to_string(&path).expect("source file"));
            }
        }
    }

    #[test]
    fn every_conflict_code_is_worded() {
        let mut texts = Vec::new();
        let source = Path::new(env!("CARGO_MANIFEST_DIR")).join("src");
        sources(&source, &mut texts);
        // Split, so that this line is not found as a code.
        let start = concat!("Conflict", "(\"");
        let codes: Vec<&str> = texts
            .iter()
            .flat_map(|text| text.split(start).skip(1))
            .filter_map(|rest| rest.split('"').next())
            .collect();
        assert!(codes.len() > 40, "found only {}", codes.len());
        for code in codes {
            assert!(conflict(code).is_some(), "no wording for {code}");
        }
    }

    #[test]
    fn the_code_stays_in_the_sentence() {
        let error = Error::Conflict("backup_folder_missing");
        assert_eq!(
            describe(&error),
            "the backup folder does not exist or is not connected; it is not created \
             automatically (backup_folder_missing)"
        );
        let error = describe(&Error::Bank(BankError::TooSoon));
        assert!(error.ends_with("(bank_too_soon)"), "{error}");
    }

    #[test]
    fn a_hint_is_given_once() {
        let issue = Issue::on_line(IssueCode::UnsupportedCharacter, "lines.description", 0);
        let error = describe(&Error::Validation(vec![issue.clone(), issue]));
        assert_eq!(error.matches("remove emoji").count(), 1, "{error}");
        assert!(error.contains("(unsupported_character, line 1)"), "{error}");
    }
}
