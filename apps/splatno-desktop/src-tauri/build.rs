//! Declares the app's own commands to Tauri's access control.
//!
//! With an app manifest, a command is callable from the frontend only if a
//! capability grants its `allow-<command>` permission. Our capability
//! (capabilities/main.json) grants the set in permissions/app.toml, so a new
//! command must be added in three places: here, in `generate_handler!` in
//! src/lib.rs, and in permissions/app.toml.

const COMMANDS: &[&str] = &[
    "app_info",
    "get_dashboard",
    "list_invoices",
    "get_invoice",
    "create_draft",
    "update_draft",
    "preview_totals",
    "duplicate_invoice",
    "delete_draft",
    "issue_invoice",
    "mark_paid",
    "render_preview",
    "open_invoice_pdf",
    "email_text",
    "reminder_text",
    "payment_alerts",
    "list_contacts",
    "get_contact",
    "create_contact",
    "update_contact",
    "lookup_ares",
    "list_designs",
    "import_design",
    "delete_design",
    "design_file",
    "set_contact_design",
    "preview_design",
    "list_approvals",
    "approve_request",
    "reject_request",
    "get_settings",
    "save_profile",
    "add_bank_account",
    "set_vat_mode",
    "list_tags",
    "create_tag",
    "update_tag",
    "delete_tag",
    "set_invoice_tags",
    "ai_setup",
    "connect_ai_assistant",
    "obligations",
    "obligation_alerts",
    "obligation_settings",
    "save_obligation_settings",
];

fn main() {
    tauri_build::try_build(
        tauri_build::Attributes::new()
            .app_manifest(tauri_build::AppManifest::new().commands(COMMANDS)),
    )
    .expect("failed to run tauri-build");
}
