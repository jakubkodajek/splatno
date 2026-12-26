//! The Splatno desktop app.
//!
//! The frontend (TypeScript, Svelte) shows data and collects input; every
//! rule lives in `splatno-core`. Each command in [`commands`] parses the
//! frontend's input, calls one `splatno_core::service` function with
//! [`Actor::Gui`](splatno_core::domain::actor::Actor::Gui), and returns data
//! or a [`CommandError`](error::CommandError) with stable codes that the
//! frontend translates.
//!
//! This crate is the only place that acts as `Actor::Gui`, which is what lets
//! it issue invoices and approve AI requests.

mod commands;
mod error;
mod forms;
mod notify;
mod state;

use std::ffi::OsString;
use std::path::PathBuf;

use tauri::Manager;

use crate::state::AppState;

/// `Splatno mcp --db <path>`: serve another database than the default (the
/// window passes it on when it was started with `SPLATNO_DB`).
pub(crate) const DB_ARG: &str = "--db";

/// Serves MCP on stdin/stdout instead of opening a window, for an AI app
/// that started this executable as `Splatno mcp [--db <path>]`. Returns the
/// process exit code. The actor is `Actor::Mcp` (inside `splatno-mcp`), not
/// `Gui`: what an AI may do does not depend on which binary serves it.
pub fn serve_mcp(args: Vec<OsString>) -> i32 {
    let path = match args.as_slice() {
        [] => state::database_path(),
        [flag, path] if flag == DB_ARG => Some(PathBuf::from(path)),
        _ => {
            eprintln!("usage: Splatno mcp [--db <path>]");
            return 2;
        }
    };
    let Some(path) = path else {
        eprintln!("splatno mcp: cannot determine the data directory");
        return 1;
    };
    match splatno_mcp::serve(&path, || Ok(commands::today())) {
        Ok(()) => 0,
        Err(error) => {
            eprintln!("splatno mcp: {error:#}");
            1
        }
    }
}

/// Starts the app. Panics only if the window system cannot start at all.
pub fn run() {
    tauri::Builder::default()
        .plugin(tauri_plugin_opener::init())
        .plugin(tauri_plugin_notification::init())
        .setup(|app| {
            app.manage(AppState::open_default());
            // Catch up on recurring drafts and the daily backup without
            // holding up the window; commands wait for the database lock.
            let handle = app.handle().clone();
            std::thread::spawn(move || {
                let today = commands::today();
                let state = handle.state::<AppState>();
                state.run_due_work(today);
                if let Some(alerts) = state.payment_alerts(today) {
                    notify::payment_alerts(&handle, &alerts);
                }
                if let Some(deadlines) = state.obligation_alerts(today) {
                    notify::obligation_alerts(&handle, &deadlines);
                }
                // Last, because the bank or a keychain prompt may take long.
                state.sync_banks();
            });
            Ok(())
        })
        .invoke_handler(tauri::generate_handler![
            commands::app::app_info,
            commands::dashboard::get_dashboard,
            commands::invoices::list_invoices,
            commands::invoices::get_invoice,
            commands::invoices::create_draft,
            commands::invoices::update_draft,
            commands::invoices::preview_totals,
            commands::invoices::duplicate_invoice,
            commands::invoices::delete_draft,
            commands::invoices::issue_invoice,
            commands::invoices::mark_paid,
            commands::invoices::mark_delivered,
            commands::invoices::trip_expense,
            commands::documents::render_preview,
            commands::documents::open_invoice_pdf,
            commands::documents::save_attachments,
            commands::documents::email_text,
            commands::documents::reminder_text,
            commands::dashboard::payment_alerts,
            commands::contacts::list_contacts,
            commands::contacts::get_contact,
            commands::contacts::create_contact,
            commands::contacts::update_contact,
            commands::contacts::lookup_ares,
            commands::designs::list_designs,
            commands::designs::import_design,
            commands::designs::delete_design,
            commands::designs::design_file,
            commands::designs::set_contact_design,
            commands::designs::preview_design,
            commands::approvals::list_approvals,
            commands::approvals::approve_request,
            commands::approvals::reject_request,
            commands::settings::get_settings,
            commands::settings::save_profile,
            commands::settings::add_bank_account,
            commands::settings::set_vat_mode,
            commands::tags::list_tags,
            commands::tags::create_tag,
            commands::tags::update_tag,
            commands::tags::delete_tag,
            commands::tags::set_invoice_tags,
            commands::ai::ai_setup,
            commands::ai::connect_ai_assistant,
            commands::settings::obligation_settings,
            commands::settings::save_obligation_settings,
            commands::obligations::obligations,
            commands::obligations::obligation_alerts,
            commands::bank::bank_connections,
            commands::bank::set_bank_provider,
            commands::bank::save_bank_token,
            commands::bank::remove_bank_token,
            commands::bank::verify_bank_connection,
            commands::bank::sync_bank_account,
            commands::bank::clear_bank_gap,
            commands::bank::bank_overview,
            commands::bank::invoice_bank_payments,
            commands::bank::assignable_invoices,
            commands::bank::confirm_bank_payment,
            commands::bank::reject_bank_match,
            commands::bank::set_bank_movements_dismissed,
        ])
        .run(tauri::generate_context!())
        .expect("error while running the Splatno window");
}

#[cfg(test)]
mod tests {
    use std::collections::BTreeSet;

    /// The text between `start` and the next `end`. The first occurrence is
    /// the real list; this module comes after it in this file.
    fn between<'a>(text: &'a str, start: &str, end: &str) -> &'a str {
        let (_, rest) = text.split_once(start).expect("start of the list");
        rest.split_once(end).expect("end of the list").0
    }

    /// One trimmed entry per line, without comments and the final comma.
    fn entries(list: &str) -> Vec<&str> {
        list.lines()
            .map(|line| line.trim().trim_end_matches(','))
            .filter(|line| !line.is_empty() && !line.starts_with("//") && !line.starts_with('#'))
            .collect()
    }

    /// As a set, after checking that nothing is listed twice.
    fn unique(names: Vec<String>) -> BTreeSet<String> {
        let set: BTreeSet<String> = names.iter().cloned().collect();
        assert_eq!(set.len(), names.len(), "duplicate in {names:?}");
        set
    }

    fn registered() -> BTreeSet<String> {
        let list = between(include_str!("lib.rs"), "tauri::generate_handler![", "]");
        unique(
            entries(list)
                .iter()
                .map(|path| path.rsplit("::").next().unwrap_or(path).to_owned())
                .collect(),
        )
    }

    /// Tauri refuses a registered command that the manifest or the
    /// permission set does not name, and only at run time.
    #[test]
    fn the_three_command_lists_agree() {
        let registered = registered();
        assert!(registered.contains("app_info"));

        let build = include_str!("../build.rs");
        let manifest = unique(
            entries(between(build, "const COMMANDS: &[&str] = &[", "];"))
                .iter()
                .map(|name| name.trim_matches('"').to_owned())
                .collect(),
        );
        assert_eq!(registered, manifest, "generate_handler! and build.rs");

        let toml = include_str!("../permissions/app.toml");
        let allowed = unique(
            entries(between(toml, "permissions = [", "]"))
                .iter()
                .map(|name| {
                    let name = name.trim_matches('"');
                    let name = name.strip_prefix("allow-").expect("only allow- entries");
                    name.replace('-', "_")
                })
                .collect(),
        );
        assert_eq!(registered, allowed, "generate_handler! and app.toml");
    }

    /// Every command the window calls exists.
    #[test]
    fn the_frontend_calls_only_registered_commands() {
        let api = include_str!("../../src/lib/api.ts");
        let object = between(api, "export const api = {", "\n};");
        let called: Vec<&str> = object
            .split("call<")
            .skip(1)
            .map(|rest| between(rest, ">(\"", "\""))
            .collect();
        assert!(called.len() > 40, "found only {}", called.len());
        let registered = registered();
        for name in called {
            assert!(registered.contains(name), "{name} is not registered");
        }
    }

    /// Every bank and keychain code core can return has a sentence in the
    /// message catalog; without one the window shows "Neznámá chyba".
    #[test]
    fn every_bank_error_code_is_worded() {
        let bank = include_str!("../../../../crates/splatno-core/src/bank/mod.rs");
        let codes = between(bank, "pub fn code(self) -> &'static str {", "impl ");
        let mut expected: BTreeSet<&str> = codes
            .split("=> \"")
            .skip(1)
            .map(|rest| rest.split('"').next().unwrap_or(rest))
            .collect();
        assert_eq!(expected.len(), 14, "BankError codes: {expected:?}");
        for service in [
            include_str!("../../../../crates/splatno-core/src/service/bank.rs"),
            include_str!("../../../../crates/splatno-core/src/service/bank/download.rs"),
            include_str!("../../../../crates/splatno-core/src/service/bank/payments.rs"),
        ] {
            expected.extend(
                service
                    .split("Conflict(\"")
                    .skip(1)
                    .map(|rest| rest.split('"').next().unwrap_or(rest)),
            );
        }
        assert!(expected.contains("bank_connection_changed"));
        assert!(expected.contains("bank_match_changed"));
        assert!(expected.contains("bank_gap_changed"));
        assert!(expected.contains("bank_movement_changed"));

        let catalog = include_str!("../../src/lib/i18n/cs.ts");
        let errors = between(catalog, "  errors: {", "  issueText: {");
        let worded: BTreeSet<&str> = errors
            .lines()
            .filter_map(|line| line.trim().split_once(':'))
            .map(|(key, _)| key)
            .collect();
        let missing: Vec<_> = expected.difference(&worded).collect();
        assert!(missing.is_empty(), "no wording in cs.ts: {missing:?}");

        // The table in the documentation quotes the same sentences.
        let docs = include_str!("../../../../docs/bank-sync.md");
        for code in &expected {
            let row = docs
                .lines()
                .find(|line| line.starts_with(&format!("| `{code}` |")));
            let Some(row) = row else {
                assert_eq!(*code, "invoice_not_payable", "not in docs/bank-sync.md");
                continue;
            };
            let czech = row.split(" | ").nth(2).expect("the Czech column");
            assert!(
                errors.contains(&format!("\"{czech}\"")),
                "{code}: docs/bank-sync.md and cs.ts differ"
            );
        }

        // The two issues a token can have.
        for issue in ["bank.token.required", "bank.token.invalid_format"] {
            assert!(catalog.contains(&format!("\"{issue}\":")), "{issue}");
        }
    }
}
