//! Full export (F22): every table as JSON (see [`TABLES`]), the main tables as CSV, and every
//! stored document as a file.
//!
//! ```text
//! <folder>/splatno-export-2026-11-02T215900Z/
//!   splatno-export.json   everything, exact values (the portable format)
//!   contacts.csv          spreadsheet views of the main tables
//!   invoices.csv
//!   invoice_lines.csv
//!   bank_movements.csv
//!   audit_log.csv
//!   documents/20260001.pdf
//!   designs/1.json        invoice designs, importable again
//! ```
//!
//! The data is read in one read transaction, so the files agree with each
//! other even while another process keeps writing. The export is assembled
//! in a `.tmp-*` folder and renamed when complete.

mod csv_tables;

use std::path::{Path, PathBuf};

use chrono::{DateTime, Utc};
use serde::Serialize;

use crate::backup::files::UnfinishedDir;
use crate::backup::{BackupProblem, files, snapshot_name, with_free_second};
use crate::db::{self, Database, create_private_dir};
use crate::domain::actor::Actor;
use crate::domain::audit::AuditEntry;
use crate::domain::backup::BackupSettings;
use crate::domain::bank_movement::{BankConnection, MatchRejection, MovementRecord, PaymentLink};
use crate::domain::contact::Contact;
use crate::domain::invoice::Invoice;
use crate::domain::obligations::ObligationSettings;
use crate::domain::pending::PendingAction;
use crate::domain::profile::{BankAccount, Profile, VatModeChange};
use crate::domain::recurring::RecurringTemplate;
use crate::domain::tag::{InvoiceTag, Tag};
use crate::domain::update_settings::UpdateSettings;
use crate::error::{Error, Result};
use crate::service::require_not_mcp;

/// Layout version of `splatno-export.json`.
pub const EXPORT_FORMAT_VERSION: u32 = 1;
/// An export folder is named by this and the UTC time.
const NAME_PREFIX: &str = "splatno-export-";
/// Name of the JSON file inside an export folder.
pub const JSON_FILE: &str = "splatno-export.json";
/// Sub-folder for document files.
pub const DOCUMENTS_DIR: &str = "documents";
/// Sub-folder for invoice design files (importable again).
pub const DESIGNS_DIR: &str = "designs";

/// Every table of the schema and the key in `splatno-export.json` that holds
/// its rows. `tests/export.rs` compares this list with the schema, so a
/// migration that adds a table cannot forget the export. A table that must
/// not be exported gets `None` and a comment that says why; none does today
/// (the bank token is not in the database at all).
pub const TABLES: &[(&str, Option<&str>)] = &[
    ("audit_log", Some("audit_log")),
    ("backup_settings", Some("backup_settings")),
    ("bank_accounts", Some("bank_accounts")),
    ("bank_connections", Some("bank_connections")),
    ("bank_match_rejections", Some("bank_match_rejections")),
    ("bank_movements", Some("bank_movements")),
    ("bank_payment_links", Some("bank_payment_links")),
    ("contacts", Some("contacts")),
    // The files are in `documents/`, the list of them in the JSON.
    ("invoice_documents", Some("documents")),
    // Likewise in `designs/`.
    ("invoice_designs", Some("designs")),
    // Inside each invoice.
    ("invoice_lines", Some("invoices")),
    ("invoice_tags", Some("invoice_tags")),
    ("invoices", Some("invoices")),
    ("number_sequences", Some("number_sequences")),
    ("obligation_settings", Some("obligation_settings")),
    ("pending_actions", Some("pending_actions")),
    ("profile", Some("profile")),
    ("recurring_runs", Some("recurring_runs")),
    // Inside each template.
    ("recurring_template_lines", Some("recurring_templates")),
    ("recurring_templates", Some("recurring_templates")),
    ("tags", Some("tags")),
    ("update_settings", Some("update_settings")),
    ("vat_mode_history", Some("vat_mode_history")),
];

/// Everything in the database, as written to `splatno-export.json`.
#[derive(Debug, Clone, Serialize)]
pub struct ExportData {
    pub format: u32,
    pub exported_at: DateTime<Utc>,
    pub splatno_version: String,
    pub schema_version: i64,
    pub profile: Option<Profile>,
    pub vat_mode_history: Vec<VatModeChange>,
    pub bank_accounts: Vec<BankAccount>,
    pub contacts: Vec<Contact>,
    pub invoices: Vec<Invoice>,
    pub pending_actions: Vec<PendingAction>,
    /// Added with schema 5; readers of format 1 that predate it ignore it.
    pub tags: Vec<Tag>,
    pub invoice_tags: Vec<InvoiceTag>,
    pub audit_log: Vec<AuditEntry>,
    pub documents: Vec<ExportedDocument>,
    /// Invoice designs, each as an importable design file.
    pub designs: Vec<ExportedDesign>,
    /// Which design each issued invoice was printed with (invoices with the
    /// built-in look are not listed).
    pub invoice_designs: Vec<InvoiceDesign>,
    /// Added with schema 9, like the next three. The bank token is not in the
    /// database, so it is not here either.
    pub bank_connections: Vec<BankConnection>,
    pub bank_movements: Vec<MovementRecord>,
    pub bank_payment_links: Vec<PaymentLink>,
    pub bank_match_rejections: Vec<MatchRejection>,
    /// This and the next four were added with schema 10. Templates have their
    /// lines inside; `null` settings were never saved.
    pub recurring_templates: Vec<RecurringTemplate>,
    pub recurring_runs: Vec<db::recurring::RunRecord>,
    pub number_sequences: Vec<db::numbering::NumberSequence>,
    pub backup_settings: Option<BackupSettings>,
    pub obligation_settings: Option<ObligationSettings>,
    /// Added with schema 11; `null` if never saved.
    pub update_settings: Option<UpdateSettings>,
}

/// One issued invoice and the design it was printed with.
#[derive(Debug, Clone, Serialize)]
pub struct InvoiceDesign {
    pub invoice_id: uuid::Uuid,
    pub design_id: i64,
}

/// An invoice design file in the export (`contacts[].design_id` and the
/// invoices' designs refer to `id`).
#[derive(Debug, Clone, Serialize)]
pub struct ExportedDesign {
    pub id: i64,
    pub name: String,
    /// Path relative to the export folder.
    pub file: String,
}

/// A document file in the export.
#[derive(Debug, Clone, Serialize)]
pub struct ExportedDocument {
    pub invoice_id: uuid::Uuid,
    pub number: String,
    pub kind: String,
    /// Path relative to the export folder.
    pub file: String,
    pub sha256: String,
}

/// Result of [`export_all`].
#[derive(Debug, Clone, Serialize)]
pub struct ExportReport {
    pub path: PathBuf,
    pub contacts: usize,
    pub invoices: usize,
    pub documents: usize,
    /// Documents whose bytes do not match their recorded hash. They are
    /// exported as they are; the caller must tell the user.
    pub problems: Vec<BackupProblem>,
}

/// [`export_all`] for front ends: if an export from this second exists, the
/// new one is named by the next free second instead of failing.
pub fn export_now(db: &mut Database, actor: Actor, parent: &Path) -> Result<ExportReport> {
    with_free_second(Utc::now(), "export_exists", |at| {
        export_all(db, actor, parent, at)
    })
}

/// Exports everything into a new folder inside `parent`, named by `now`.
/// Fails with `export_exists` if there is one with that name.
pub fn export_all(
    db: &mut Database,
    actor: Actor,
    parent: &Path,
    now: DateTime<Utc>,
) -> Result<ExportReport> {
    require_not_mcp(actor, "export")?;
    if !parent.is_dir() {
        return Err(Error::Conflict("export_folder_missing"));
    }
    let name = format!("{NAME_PREFIX}{}", snapshot_name(now));
    let final_dir = parent.join(&name);
    if final_dir.exists() {
        return Err(Error::Conflict("export_exists"));
    }
    let unfinished = UnfinishedDir::create(parent, &name, |name| name.starts_with(NAME_PREFIX))?;
    let tmp_dir = unfinished.path();
    create_private_dir(&tmp_dir.join(DOCUMENTS_DIR))?;
    create_private_dir(&tmp_dir.join(DESIGNS_DIR))?;

    let schema_version = db.schema_version()?;
    let mut problems = Vec::new();
    let (data, payments) = db.read(|tx| {
        let mut documents = Vec::new();
        db::documents::for_each(tx, |doc| {
            let sha256 = files::sha256_hex(&doc.content);
            if sha256 != doc.sha256 {
                problems.push(BackupProblem::new(
                    "document_hash_mismatch",
                    format!("{} ({})", doc.number, doc.kind),
                ));
            }
            // Numbers are unique and (number, kind) is unique, so this name
            // is too; fall back to the id for numbers edited outside Splatno.
            let stem = if files::is_portable_file_stem(&doc.number) {
                doc.number.clone()
            } else {
                doc.invoice_id.to_string()
            };
            let file = format!("{DOCUMENTS_DIR}/{stem}.{}", doc.extension());
            files::write_atomic(&tmp_dir.join(&file), &doc.content)?;
            documents.push(ExportedDocument {
                invoice_id: doc.invoice_id,
                number: doc.number,
                kind: doc.kind,
                file,
                sha256,
            });
            Ok(())
        })?;
        let mut designs = Vec::new();
        for summary in db::designs::list(tx)? {
            if let Some(design) = db::designs::get(tx, summary.id)? {
                let file = format!("{DESIGNS_DIR}/{}.json", summary.id);
                let content = crate::domain::design::to_file(&design);
                files::write_atomic(&tmp_dir.join(&file), content.as_bytes())?;
                designs.push(ExportedDesign {
                    id: summary.id,
                    name: summary.name,
                    file,
                });
            }
        }
        let payments = db::bank::linked_payments(tx)?;
        let data = ExportData {
            format: EXPORT_FORMAT_VERSION,
            exported_at: now,
            splatno_version: env!("CARGO_PKG_VERSION").to_owned(),
            schema_version,
            profile: db::profile::get(tx)?,
            vat_mode_history: db::profile::vat_mode_history(tx)?,
            bank_accounts: db::profile::bank_accounts(tx)?,
            contacts: db::contacts::all(tx)?,
            invoices: db::invoices::all(tx)?,
            pending_actions: db::pending::all(tx)?,
            tags: db::tags::all(tx)?,
            invoice_tags: db::tags::all_pairings(tx)?,
            audit_log: db::audit::all(tx)?,
            documents,
            designs,
            invoice_designs: db::designs::invoice_links(tx)?
                .into_iter()
                .map(|(invoice_id, design_id)| InvoiceDesign {
                    invoice_id,
                    design_id,
                })
                .collect(),
            bank_connections: db::bank::connections(tx)?,
            bank_movements: db::bank::movement_records(tx)?,
            bank_payment_links: db::bank::links(tx)?,
            bank_match_rejections: db::bank::rejections(tx)?,
            recurring_templates: db::recurring::list(tx)?,
            recurring_runs: db::recurring::all_runs(tx)?,
            number_sequences: db::numbering::all(tx)?,
            backup_settings: db::backup_settings::stored(tx)?,
            obligation_settings: db::obligation_settings::stored(tx)?,
            update_settings: db::update_settings::stored(tx)?,
        };
        Ok((data, payments))
    })?;

    let mut json = serde_json::to_vec_pretty(&data)?;
    json.push(b'\n');
    files::write_atomic(&tmp_dir.join(JSON_FILE), &json)?;
    csv_tables::write_all(tmp_dir, &data, &payments)?;
    if !unfinished.finish(&final_dir)? {
        return Err(Error::Conflict("export_exists"));
    }

    Ok(ExportReport {
        path: final_dir,
        contacts: data.contacts.len(),
        invoices: data.invoices.len(),
        documents: data.documents.len(),
        problems,
    })
}
