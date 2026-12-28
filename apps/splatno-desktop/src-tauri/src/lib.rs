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
//! it issue invoices and approve AI requests. Started as `mcp` or `run-due` it
//! opens no window and does not act as `Gui`.

mod commands;
mod error;
mod forms;
mod notify;
mod state;
mod updates;

use std::cell::RefCell;
use std::ffi::OsString;
use std::io::Write;
use std::path::PathBuf;

use splatno_core::Database;
use splatno_core::bank::fio::HttpTransport;
use splatno_core::domain::actor::Actor;
use splatno_core::output::terminal;
use splatno_core::service::scheduled;
use splatno_keychain::OsKeychain;
use tauri::Manager;

use crate::state::AppState;
use crate::updates::{Plugin, SELF_INSTALL, Updates};

/// `Splatno mcp --db <path>`: serve another database than the default (the
/// window passes it on when it was started with `SPLATNO_DB`).
pub(crate) const DB_ARG: &str = "--db";

/// The argument that makes this executable do the scheduled work, the same
/// word as the CLI's subcommand.
pub const RUN_DUE_ARG: &str = "run-due";

/// The database for a start without a window: `args` is what follows `mcp`
/// or `run-due`. `Err` is the exit code, after saying why.
fn database_argument(command: &str, args: &[OsString]) -> Result<PathBuf, i32> {
    let path = match args {
        [] => state::database_path(),
        [flag, path] if flag == DB_ARG => Some(state::absolute(PathBuf::from(path))),
        _ => {
            say(
                std::io::stderr(),
                format_args!("usage: Splatno {command} [{DB_ARG} <path>]"),
            );
            return Err(2);
        }
    };
    path.ok_or_else(|| {
        say(
            std::io::stderr(),
            format_args!("splatno {command}: cannot determine the data directory"),
        );
        1
    })
}

/// Prints a line without the panic of `println!` when nobody reads it any
/// more: a scheduler may have closed the stream, and a Windows program
/// without a console has none.
fn say(mut stream: impl Write, line: std::fmt::Arguments<'_>) {
    let _ = writeln!(stream, "{line}");
}

/// `splatno-desktop run-due [--db <path>]`: the scheduled work of
/// `splatno run-due`, without a window. Returns the exit code: 0 done, 1 a
/// step failed, 2 wrong arguments, as in the CLI. The actor is `Cli`, not
/// `Gui`: nobody at the window asked for this.
pub fn run_due(args: Vec<OsString>) -> i32 {
    let path = match database_argument(RUN_DUE_ARG, &args) {
        Ok(path) => path,
        Err(code) => return code,
    };
    let err = |line: std::fmt::Arguments<'_>| say(std::io::stderr(), line);
    // The same words as the CLI's: after a typo in `--db` the log says it.
    if matches!(path.try_exists(), Ok(false)) {
        err(format_args!(
            "note: no database at {}; creating an empty one",
            path.display()
        ));
    }
    let mut db = match Database::open(&path) {
        Ok(db) => db,
        Err(error) => {
            err(format_args!(
                "Error: cannot open {}: {}",
                path.display(),
                terminal::describe(&error)
            ));
            return 1;
        }
    };
    let unprinted = RefCell::new(None);
    let io = scheduled::Io {
        secrets: &OsKeychain::new(),
        transport: &HttpTransport::new(),
        clock: &chrono::Utc::now,
        out: &|line| {
            if let Err(error) = writeln!(std::io::stdout(), "{line}") {
                unprinted.borrow_mut().get_or_insert(error);
            }
        },
        err: &err,
    };
    let ok = scheduled::run_worded(&mut db, Actor::Cli, commands::today(), &io);
    // A full disk under the log is worth a word, but the work is done. A
    // reader that closed the pipe has what it wanted.
    if let Some(error) = unprinted.into_inner()
        && ok
        && error.kind() != std::io::ErrorKind::BrokenPipe
    {
        err(format_args!("warning: cannot print the results: {error}"));
    }
    i32::from(!ok)
}

/// Serves MCP on stdin/stdout instead of opening a window, for an AI app
/// that started this executable as `Splatno mcp [--db <path>]`. Returns the
/// process exit code. The actor is `Actor::Mcp` (inside `splatno-mcp`), not
/// `Gui`: what an AI may do does not depend on which binary serves it.
pub fn serve_mcp(args: Vec<OsString>) -> i32 {
    let path = match database_argument(splatno_mcp::MCP_ARG, &args) {
        Ok(path) => path,
        Err(code) => return code,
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
    let context = tauri::generate_context!();
    let updatable = updates::is_configured(&context.config().plugins.0, cfg!(debug_assertions));
    let mut builder = tauri::Builder::default()
        .plugin(tauri_plugin_opener::init())
        .plugin(tauri_plugin_notification::init());
    if updatable {
        builder = builder.plugin(tauri_plugin_updater::Builder::new().build());
    }
    builder
        .setup(move |app| {
            app.manage(AppState::open_default());
            app.manage(Updates::new(updatable, SELF_INSTALL));
            app.manage(Plugin::new(app.handle().clone()));
            // On its own thread: the bank sync below may wait for a keychain
            // prompt, and an update must not wait with it.
            let handle = app.handle().clone();
            std::thread::spawn(move || {
                handle.state::<Updates>().check_at_start(
                    handle.state::<AppState>().inner(),
                    handle.state::<Plugin>().inner(),
                    chrono::Utc::now(),
                );
            });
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
            commands::backups::backup_status,
            commands::backups::set_backup_folder,
            commands::backups::back_up_now,
            commands::updates::update_status,
            commands::updates::check_for_update,
            commands::updates::install_update,
            commands::updates::set_update_check,
            commands::updates::open_update_page,
        ])
        .run(context)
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

    /// The names of the `pub fn`s of a commands module.
    fn commands_of(module: &str) -> Vec<&str> {
        let names = module.split("\npub fn ").skip(1);
        names.filter_map(|rest| rest.split('(').next()).collect()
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
        for command in commands_of(include_str!("commands/backups.rs")) {
            assert!(registered.contains(command), "{command}");
            assert!(object.contains(&format!("(\"{command}\"")), "{command}");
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
