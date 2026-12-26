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
        ])
        .run(tauri::generate_context!())
        .expect("error while running the Splatno window");
}
