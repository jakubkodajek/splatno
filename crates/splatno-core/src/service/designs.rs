//! Invoice designs: import a design file, assign it to customers, preview
//! it, delete it.
//!
//! Importing, deleting and assigning a design are settings, so the MCP
//! server may not do them; reading and previewing is open to everyone.
//! A design changes only the look: the fields an invoice prints and their
//! values come from core whatever the design says (see `domain::design`).

use chrono::NaiveDate;
use serde::Serialize;
use serde_json::json;

use crate::db::{self, Database};
use crate::domain::actor::Actor;
use crate::domain::address::Address;
use crate::domain::contact::ContactData;
use crate::domain::design::{self, Design, DesignSummary};
use crate::domain::invoice::{DraftInput, Invoice, LineInput};
use crate::domain::language::Language;
use crate::domain::profile::{NewBankAccount, Profile};
use crate::error::{Error, Result};
use crate::money::{Amount, Currency};
use crate::output::pdf::{self, RenderKind};
use crate::service::{self, issuing, require_not_mcp};

/// Result of an import.
#[derive(Debug, Clone, PartialEq, Serialize)]
pub struct Imported {
    pub id: i64,
    /// `false` when the same design was already stored; nothing was added.
    pub created: bool,
}

/// Imports a design file (JSON, see `docs/invoice-designs.md`).
///
/// The file is checked field by field (errors are `validation_failed` with
/// issues under `design.`), then rendered once on a sample invoice as an
/// issued PDF/A. A logo Typst cannot read fails as `design.logo.data`, so a
/// design that is stored can always be printed.
pub fn import_design(db: &mut Database, actor: Actor, file: &[u8]) -> Result<Imported> {
    require_not_mcp(actor, "import_design")?;
    let design = design::parse(file).map_err(Error::Validation)?;
    render_check(&design)?;
    db.write(|tx| {
        let (id, created) = db::designs::insert(tx, &design)?;
        if created {
            db::audit::record(
                tx,
                actor,
                "invoice_design",
                &id.to_string(),
                "import",
                &json!({ "name": design.spec.name, "sha256": design.sha256() }),
            )?;
        }
        Ok(Imported { id, created })
    })
}

/// Every stored design, newest first, with how often each is used.
pub fn list_designs(db: &mut Database) -> Result<Vec<DesignSummary>> {
    db.read(|tx| db::designs::list(tx))
}

/// The design file of a stored design (or of the built-in look for `None`),
/// to edit and import again.
pub fn design_file(db: &mut Database, id: Option<i64>) -> Result<String> {
    let design = load(db, id)?;
    Ok(design::to_file(&design))
}

/// Deletes a design. Contacts that used it get the built-in look. Refused
/// with `design_in_use` while an issued invoice was printed with it, since
/// the invoice keeps a reference to its design for ten years.
pub fn delete_design(db: &mut Database, actor: Actor, id: i64) -> Result<()> {
    require_not_mcp(actor, "delete_design")?;
    db.write(|tx| {
        if db::designs::issued_use_count(tx, id)? > 0 {
            return Err(Error::Conflict("design_in_use"));
        }
        let contacts = db::designs::contacts_using(tx, id)?;
        if !db::designs::delete(tx, id)? {
            return Err(Error::not_found("invoice design", id));
        }
        db::audit::record(
            tx,
            actor,
            "invoice_design",
            &id.to_string(),
            "delete",
            &json!({ "reset_contacts": contacts }),
        )
    })
}

/// Chooses the design for a customer's invoices (`None` = built-in look).
/// Drafts show it at once; issued invoices keep the design they were
/// printed with.
pub fn set_contact_design(
    db: &mut Database,
    actor: Actor,
    contact_id: i64,
    design_id: Option<i64>,
) -> Result<()> {
    require_not_mcp(actor, "set_contact_design")?;
    db.write(|tx| {
        if let Some(id) = design_id
            && db::designs::get(tx, id)?.is_none()
        {
            return Err(Error::not_found("invoice design", id));
        }
        if !db::designs::set_for_contact(tx, contact_id, design_id)? {
            return Err(Error::not_found("contact", contact_id));
        }
        db::audit::record(
            tx,
            actor,
            "contact",
            &contact_id.to_string(),
            "set_design",
            &json!({ "design_id": design_id }),
        )
    })
}

/// A sample invoice in a design (`None` = built-in look), as PNG pages,
/// marked as a preview. Uses fictional demo data, never the user's.
pub fn preview_design_png(
    db: &mut Database,
    id: Option<i64>,
    language: Language,
    pixel_per_pt: f64,
) -> Result<Vec<Vec<u8>>> {
    let design = load(db, id)?;
    let invoice = sample_invoice(language)?;
    pdf::render_png(&invoice, &design, RenderKind::Preview, pixel_per_pt)
}

fn load(db: &mut Database, id: Option<i64>) -> Result<Design> {
    match id {
        None => Ok(Design::default()),
        Some(id) => db
            .read(|tx| db::designs::get(tx, id))?
            .ok_or_else(|| Error::not_found("invoice design", id)),
    }
}

/// Renders the design on the sample invoice in both languages as an issued
/// PDF/A, the strictest output. Maps a render failure to the logo when there
/// is one, because the rest of the design is plain checked data.
fn render_check(design: &Design) -> Result<()> {
    for language in Language::ALL {
        let mut invoice = sample_invoice(*language)?;
        invoice.number = Some("2026000001".into());
        invoice.variable_symbol = Some("2026000001".into());
        if let Err(error) = pdf::render(&invoice, design, RenderKind::Issued) {
            eprintln!("splatno: design cannot be rendered: {error}");
            // Blame the logo only if the design renders without it; otherwise
            // the texts (a glyph no embedded font has, for example).
            let without_logo = Design {
                logo: None,
                ..design.clone()
            };
            let field = if design.logo.is_some()
                && pdf::render(&invoice, &without_logo, RenderKind::Issued).is_ok()
            {
                "design.logo.data"
            } else {
                "design.texts"
            };
            return Err(Error::Validation(vec![crate::error::Issue::new(
                crate::error::IssueCode::InvalidFormat,
                field,
            )]));
        }
    }
    Ok(())
}

/// A fictional invoice (demo supplier, demo customer, two lines) built in a
/// throwaway in-memory database through the normal services, so it always
/// has every field a real one has.
fn sample_invoice(language: Language) -> Result<Invoice> {
    let today = NaiveDate::from_ymd_opt(2026, 11, 2).unwrap_or_default();
    let mut db = Database::open_in_memory()?;
    let address = |street: &str, city: &str, postal_code: &str| Address {
        street: street.into(),
        city: city.into(),
        postal_code: postal_code.into(),
        country: "CZ".into(),
    };
    service::profile::save_profile(
        &mut db,
        Actor::Gui,
        Profile {
            name: "Jan Demo".into(),
            address: address("Ukázková 12", "Brno", "602 00"),
            ico: Some("12345679".into()),
            registration_note: "Fyzická osoba zapsaná v živnostenském rejstříku.".into(),
            email: Some("jan@example.com".into()),
            ..Profile::default()
        },
    )?;
    service::profile::add_bank_account(
        &mut db,
        Actor::Gui,
        NewBankAccount {
            label: "Demo".into(),
            account_number: "1000000005".into(),
            bank_code: "2010".into(),
            iban: None,
            currency: Currency::Czk,
            is_default: true,
        },
    )?;
    let customer = service::contacts::create_contact(
        &mut db,
        Actor::Gui,
        ContactData {
            name: "Odběratel s.r.o.".into(),
            ico: Some("00000078".into()),
            dic: Some("CZ00000078".into()),
            address: address("Firemní 1", "Praha 1", "110 00"),
            language,
            ..ContactData::default()
        },
    )?;
    let (first, second) = match language {
        Language::Czech => ("Vývoj software", "Konzultace"),
        Language::English => ("Software development", "Consulting"),
    };
    let line = |description: &str, hours: i64, price: i64| LineInput {
        description: description.into(),
        quantity: rust_decimal::Decimal::from(hours),
        unit: "h".into(),
        unit_price: Amount::from_minor(price),
        vat_rate: None,
    };
    let draft = service::invoices::create_draft(
        &mut db,
        Actor::Gui,
        DraftInput {
            contact_id: Some(customer.id),
            language: Some(language),
            lines: vec![line(first, 120, 90_000), line(second, 4, 120_000)],
            ..DraftInput::default()
        },
        today,
    )?;
    let (invoice, _) = db.read(|tx| issuing::preview_in(tx, draft.id, today))?;
    Ok(invoice)
}
