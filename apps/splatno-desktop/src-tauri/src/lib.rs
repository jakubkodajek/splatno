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

use tauri::Manager;

use crate::state::AppState;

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
            commands::documents::render_preview,
            commands::documents::open_invoice_pdf,
            commands::documents::email_text,
            commands::documents::reminder_text,
            commands::dashboard::payment_alerts,
            commands::contacts::list_contacts,
            commands::contacts::get_contact,
            commands::contacts::create_contact,
            commands::contacts::update_contact,
            commands::contacts::lookup_ares,
            commands::approvals::list_approvals,
            commands::approvals::approve_request,
            commands::approvals::reject_request,
            commands::settings::get_settings,
            commands::settings::save_profile,
            commands::settings::add_bank_account,
            commands::settings::set_vat_mode,
            commands::settings::obligation_settings,
            commands::settings::save_obligation_settings,
            commands::obligations::obligations,
            commands::obligations::obligation_alerts,
        ])
        .run(tauri::generate_context!())
        .expect("error while running the Splatno window");
}
