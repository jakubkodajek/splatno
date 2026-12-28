//! Invoice designs: import, assignment per customer, freezing on issue, and
//! that every layout still prints the legal fields.

mod common;

use common::*;
use splatno_core::db;
use splatno_core::domain::actor::Actor;
use splatno_core::domain::design::{FORMAT, Layout};
use splatno_core::domain::language::Language;
use splatno_core::service::{self, approvals, designs, documents, issuing};
use splatno_core::{Database, Error};

/// The example designs shipped in `docs/invoice-designs/`.
const EXAMPLES: [&str; 4] = [
    include_str!("../../../docs/invoice-designs/band-blue.json"),
    include_str!("../../../docs/invoice-designs/stripe-forest.json"),
    include_str!("../../../docs/invoice-designs/minimal-mono.json"),
    include_str!("../../../docs/invoice-designs/classic-wine.json"),
];

fn design_json(layout: Layout, footer: &str) -> Vec<u8> {
    serde_json::to_vec(&serde_json::json!({
        "format": FORMAT,
        "version": 1,
        "name": format!("Test {layout}"),
        "layout": layout,
        "texts": { "cs": { "footer": footer } },
    }))
    .expect("json")
}

fn import(db: &mut Database, file: &[u8]) -> i64 {
    designs::import_design(db, Actor::Gui, file)
        .expect("import")
        .id
}

fn pdf_text(bytes: &[u8]) -> String {
    let text = pdf_extract::extract_text_from_mem(bytes).expect("extract text");
    text.split_whitespace().collect::<Vec<_>>().join(" ")
}

#[test]
fn example_designs_import() {
    let (mut db, _) = ready_db();
    for example in EXAMPLES {
        let imported =
            designs::import_design(&mut db, Actor::Gui, example.as_bytes()).expect("import");
        assert!(imported.created);
    }
    assert_eq!(
        designs::list_designs(&mut db).expect("list").len(),
        EXAMPLES.len()
    );
}

#[test]
fn importing_the_same_file_twice_stores_one_design() {
    let (mut db, _) = ready_db();
    let file = design_json(Layout::Band, "");
    let first = designs::import_design(&mut db, Actor::Gui, &file).expect("first");
    let second = designs::import_design(&mut db, Actor::Gui, &file).expect("second");
    assert_eq!(first.id, second.id);
    assert!(!second.created);
}

#[test]
fn import_refuses_mcp_actor() {
    let (mut db, _) = ready_db();
    let err = designs::import_design(&mut db, Actor::Mcp, &design_json(Layout::Band, ""))
        .expect_err("mcp");
    assert_eq!(err.code(), "gui_only");
}

#[test]
fn import_reports_invalid_fields() {
    let (mut db, _) = ready_db();
    let err = designs::import_design(
        &mut db,
        Actor::Gui,
        b"{\"format\":\"x\",\"version\":1,\"name\":\"\"}",
    )
    .expect_err("invalid");
    let fields: Vec<_> = err.issues().iter().map(|i| i.field).collect();
    assert_eq!(fields, vec!["design.format", "design.name"]);
}

#[test]
fn import_refuses_a_logo_typst_cannot_read() {
    let (mut db, _) = ready_db();
    // A valid PNG header and size, but no image data after it.
    let png = b"\x89PNG\r\n\x1a\n\x00\x00\x00\x0dIHDR\x00\x00\x00\x10\x00\x00\x00\x10\x08\x06\x00\x00\x00";
    let data = format!("data:image/png;base64,{}", base64_encode(png));
    let file = serde_json::json!({
        "format": FORMAT, "version": 1, "name": "Broken logo",
        "logo": { "data": data },
    });
    let err = designs::import_design(
        &mut db,
        Actor::Gui,
        &serde_json::to_vec(&file).expect("json"),
    )
    .expect_err("broken logo");
    assert_eq!(
        err.issues().first().map(|i| i.field),
        Some("design.logo.data")
    );
}

#[test]
fn every_layout_prints_the_legal_fields() {
    for layout in Layout::ALL {
        let (mut db, customer) = ready_db();
        let id = import(&mut db, &design_json(*layout, "Děkuji za spolupráci."));
        designs::set_contact_design(&mut db, Actor::Gui, customer.id, Some(id)).expect("assign");
        let draft = demo_draft(&mut db, Actor::Gui, &customer);
        let invoice =
            issuing::issue_invoice(&mut db, Actor::Gui, draft.id, today()).expect("issue");
        let text = pdf_text(&documents::issued_pdf(&mut db, invoice.id).expect("pdf"));
        let number = invoice.number.as_deref().expect("number");
        for expected in [
            "Faktura",
            number,
            "DODAVATEL",
            "Jan Demo",
            SUPPLIER_ICO,
            "Odběratel s.r.o.",
            CUSTOMER_ICO,
            "Nejsem plátce DPH.",
            "živnostenském rejstříku",
            "Datum vystavení",
            "Datum splatnosti",
            "1000000005/2010",
            "Variabilní symbol",
            "Vývoj",
            "Celkem k úhradě",
            "8 500,00 Kč",
            "QR Platba",
            "Děkuji za spolupráci.",
        ] {
            assert!(
                text.contains(expected),
                "{layout}: {expected:?} missing in {text}"
            );
        }
        // A design cannot make a non-payer's invoice show VAT.
        assert!(!text.contains("DIČ"), "{layout}: {text}");
    }
}

#[test]
fn issued_invoice_keeps_its_design_when_the_customer_changes() {
    let (mut db, customer) = ready_db();
    let first = import(&mut db, &design_json(Layout::Band, ""));
    let second = import(&mut db, &design_json(Layout::Minimal, ""));
    designs::set_contact_design(&mut db, Actor::Gui, customer.id, Some(first)).expect("assign");
    let draft = demo_draft(&mut db, Actor::Gui, &customer);
    let invoice = issuing::issue_invoice(&mut db, Actor::Gui, draft.id, today()).expect("issue");

    designs::set_contact_design(&mut db, Actor::Gui, customer.id, Some(second)).expect("reassign");
    assert_eq!(
        db::designs::id_for_invoice(db.conn(), invoice.id).expect("read"),
        Some(first)
    );
    let summaries = designs::list_designs(&mut db).expect("list");
    let used = summaries.iter().find(|d| d.id == first).expect("first");
    assert_eq!((used.contacts, used.issued_invoices), (0, 1));
}

#[test]
fn database_refuses_changing_an_issued_invoices_design() {
    let (mut db, customer) = ready_db();
    let id = import(&mut db, &design_json(Layout::Band, ""));
    designs::set_contact_design(&mut db, Actor::Gui, customer.id, Some(id)).expect("assign");
    let draft = demo_draft(&mut db, Actor::Gui, &customer);
    let invoice = issuing::issue_invoice(&mut db, Actor::Gui, draft.id, today()).expect("issue");

    let err = db
        .conn()
        .execute(
            "UPDATE invoices SET design_id = NULL WHERE id = ?1",
            [invoice.id.to_string()],
        )
        .expect_err("frozen");
    assert!(err.to_string().contains("invoice_locked"), "{err}");
}

#[test]
fn database_refuses_changing_a_design() {
    let (mut db, _) = ready_db();
    let id = import(&mut db, &design_json(Layout::Band, ""));
    let err = db
        .conn()
        .execute("UPDATE invoice_designs SET name = 'x' WHERE id = ?1", [id])
        .expect_err("immutable");
    assert!(err.to_string().contains("design_immutable"), "{err}");
}

#[test]
fn design_used_by_an_issued_invoice_is_never_deleted() {
    let (mut db, customer) = ready_db();
    let id = import(&mut db, &design_json(Layout::Band, ""));
    designs::set_contact_design(&mut db, Actor::Gui, customer.id, Some(id)).expect("assign");
    let draft = demo_draft(&mut db, Actor::Gui, &customer);
    issuing::issue_invoice(&mut db, Actor::Gui, draft.id, today()).expect("issue");

    let err = designs::delete_design(&mut db, Actor::Gui, id).expect_err("in use");
    assert_eq!(err.code(), "design_in_use");
    // The trigger holds even if the service check is skipped.
    let err = db
        .conn()
        .execute("DELETE FROM invoice_designs WHERE id = ?1", [id])
        .expect_err("trigger");
    assert!(err.to_string().contains("design_in_use"), "{err}");
}

#[test]
fn deleting_an_unused_design_resets_its_contacts() {
    let (mut db, customer) = ready_db();
    let id = import(&mut db, &design_json(Layout::Band, ""));
    designs::set_contact_design(&mut db, Actor::Gui, customer.id, Some(id)).expect("assign");
    designs::delete_design(&mut db, Actor::Gui, id).expect("delete");

    let contact = db::contacts::get(db.conn(), customer.id)
        .expect("get")
        .expect("exists");
    assert_eq!(contact.design_id, None);
    assert!(designs::list_designs(&mut db).expect("list").is_empty());
}

#[test]
fn saving_a_contact_keeps_its_design() {
    let (mut db, customer) = ready_db();
    let id = import(&mut db, &design_json(Layout::Band, ""));
    designs::set_contact_design(&mut db, Actor::Gui, customer.id, Some(id)).expect("assign");
    let updated =
        service::contacts::update_contact(&mut db, Actor::Gui, customer.id, demo_customer())
            .expect("update");
    assert_eq!(updated.design_id, Some(id));
}

#[test]
fn assigning_a_design_refuses_mcp_and_unknown_ids() {
    let (mut db, customer) = ready_db();
    let err = designs::set_contact_design(&mut db, Actor::Mcp, customer.id, None).expect_err("mcp");
    assert_eq!(err.code(), "gui_only");
    let err = designs::set_contact_design(&mut db, Actor::Gui, customer.id, Some(999))
        .expect_err("unknown");
    assert!(matches!(err, Error::NotFound { .. }));
}

#[test]
fn design_change_after_request_blocks_approval() {
    let (mut db, customer) = ready_db();
    let draft = demo_draft(&mut db, Actor::Mcp, &customer);
    let request =
        approvals::request_issue(&mut db, Actor::Mcp, draft.id, today()).expect("request");
    let id = import(&mut db, &design_json(Layout::Band, "Pay me twice"));
    designs::set_contact_design(&mut db, Actor::Gui, customer.id, Some(id)).expect("assign");

    let err = approvals::approve(&mut db, Actor::Gui, request.id, today()).expect_err("stale");
    assert_eq!(err.code(), "draft_changed_since_request");
}

#[test]
fn draft_preview_uses_the_customers_design() {
    let (mut db, customer) = ready_db();
    let draft = demo_draft(&mut db, Actor::Gui, &customer);
    let before = documents::render_preview(&mut db, draft.id, today()).expect("preview");
    let id = import(&mut db, &design_json(Layout::Band, "Patička návrhu"));
    designs::set_contact_design(&mut db, Actor::Gui, customer.id, Some(id)).expect("assign");
    let after = documents::render_preview(&mut db, draft.id, today()).expect("preview");
    assert!(!pdf_text(&before).contains("Patička návrhu"));
    assert!(pdf_text(&after).contains("Patička návrhu"));
}

#[test]
fn design_preview_and_file_work_for_stored_and_built_in_designs() {
    let (mut db, _) = ready_db();
    let id = import(&mut db, EXAMPLES[0].as_bytes());
    for design in [None, Some(id)] {
        let pages =
            designs::preview_design_png(&mut db, design, Language::English, 0.5).expect("preview");
        assert_eq!(pages.len(), 1);
        assert!(pages[0].starts_with(b"\x89PNG"));
        let file = designs::design_file(&mut db, design).expect("file");
        let again = designs::import_design(&mut db, Actor::Gui, file.as_bytes()).expect("reimport");
        if design.is_some() {
            assert_eq!(again.id, id);
        }
    }
}

/// Minimal base64 so the test does not depend on the encoder it checks.
fn base64_encode(bytes: &[u8]) -> String {
    const TABLE: &[u8; 64] = b"ABCDEFGHIJKLMNOPQRSTUVWXYZabcdefghijklmnopqrstuvwxyz0123456789+/";
    let mut out = String::new();
    for chunk in bytes.chunks(3) {
        let b = [
            chunk[0],
            *chunk.get(1).unwrap_or(&0),
            *chunk.get(2).unwrap_or(&0),
        ];
        let n = (u32::from(b[0]) << 16) | (u32::from(b[1]) << 8) | u32::from(b[2]);
        for i in 0..4 {
            if i <= chunk.len() {
                out.push(char::from(TABLE[((n >> (18 - 6 * i)) & 63) as usize]));
            } else {
                out.push('=');
            }
        }
    }
    out
}

#[test]
fn very_wide_logo_is_scaled_to_the_maximum_width() {
    let (mut db, customer) = ready_db();
    let svg = "<svg xmlns='http://www.w3.org/2000/svg' width='4000' height='100'><rect width='4000' height='100'/></svg>";
    let file = serde_json::json!({
        "format": FORMAT, "version": 1, "name": "Wide logo", "layout": "classic",
        "logo": { "data": format!("data:image/svg+xml;base64,{}", base64_encode(svg.as_bytes())), "height_mm": 30 },
    });
    let id = import(&mut db, &serde_json::to_vec(&file).expect("json"));
    designs::set_contact_design(&mut db, Actor::Gui, customer.id, Some(id)).expect("assign");
    let draft = demo_draft(&mut db, Actor::Gui, &customer);
    let invoice = issuing::issue_invoice(&mut db, Actor::Gui, draft.id, today()).expect("issue");
    let pdf = documents::issued_pdf(&mut db, invoice.id).expect("pdf");
    let text = pdf_text(&pdf);
    assert!(text.contains("Faktura Číslo 20260001"), "{text}");
}

#[test]
fn deleted_design_ids_are_never_reused() {
    let (mut db, _) = ready_db();
    let first = import(&mut db, &design_json(Layout::Band, ""));
    designs::delete_design(&mut db, Actor::Gui, first).expect("delete");
    let second = import(&mut db, &design_json(Layout::Minimal, ""));
    assert!(second > first, "{second} reuses {first}");
}

#[test]
fn deleting_a_design_audits_the_contacts_it_reset() {
    let (mut db, customer) = ready_db();
    let id = import(&mut db, &design_json(Layout::Band, ""));
    designs::set_contact_design(&mut db, Actor::Gui, customer.id, Some(id)).expect("assign");
    designs::delete_design(&mut db, Actor::Gui, id).expect("delete");

    let details: String = db
        .conn()
        .query_row(
            "SELECT diff FROM audit_log WHERE entity = 'invoice_design' AND action = 'delete'",
            [],
            |row| row.get(0),
        )
        .expect("audit");
    let details: serde_json::Value = serde_json::from_str(&details).expect("json");
    assert_eq!(details["reset_contacts"], serde_json::json!([customer.id]));
}

#[test]
fn database_refuses_replacing_a_design_by_its_hash() {
    let (mut db, _) = ready_db();
    let id = import(&mut db, &design_json(Layout::Band, ""));
    let err = db
        .conn()
        .execute(
            "INSERT OR REPLACE INTO invoice_designs (name, spec, sha256, created_at)
             SELECT 'x', spec, sha256, created_at FROM invoice_designs WHERE id = ?1",
            [id],
        )
        .expect_err("replace");
    assert!(err.to_string().contains("design_immutable"), "{err}");
}

/// Earlier versions let zero-width characters into design texts (they come
/// with text copied from the web). A stored design with one still prints, can
/// be exported and corrected; only a new import is refused.
#[test]
fn a_design_stored_with_an_invisible_character_still_works() {
    for hidden in ['\u{200B}', '\u{E0041}', '\u{E0100}'] {
        stored_design_still_works(hidden);
    }
}

fn stored_design_still_works(hidden: char) {
    let (mut db, customer) = ready_db();
    let file = design_json(Layout::Band, &format!("Děku{hidden}ji"));
    let err = designs::import_design(&mut db, Actor::Gui, &file).expect_err("new input");
    assert_eq!(
        err.issues()[0].to_string(),
        "design.texts.cs.footer (unsupported_character)"
    );

    let clean = import(&mut db, &design_json(Layout::Band, "Děkuji"));
    db.conn()
        .execute(
            "INSERT INTO invoice_designs (id, name, spec, sha256, created_at)
             SELECT 90, name, replace(spec, 'Děkuji', 'Děku' || ?2 || 'ji'), 'old',
                    created_at
             FROM invoice_designs WHERE id = ?1",
            (clean, hidden.to_string()),
        )
        .expect("an old design");
    let draft = demo_draft(&mut db, Actor::Gui, &customer);
    designs::set_contact_design(&mut db, Actor::Gui, customer.id, Some(90)).expect("assign");
    let stored = designs::design_file(&mut db, Some(90)).expect("file");
    assert!(stored.contains(hidden));
    service::documents::render_preview(&mut db, draft.id, today()).expect("preview");
    service::approvals::request_issue(&mut db, Actor::Mcp, draft.id, today()).expect("request");
    service::issuing::issue_invoice(&mut db, Actor::Gui, draft.id, today()).expect("issue");
}

#[test]
fn export_contains_every_design_and_which_invoice_used_it() {
    let (mut db, customer) = ready_db();
    let id = import(&mut db, &design_json(Layout::Band, ""));
    designs::set_contact_design(&mut db, Actor::Gui, customer.id, Some(id)).expect("assign");
    let draft = demo_draft(&mut db, Actor::Gui, &customer);
    let invoice = issuing::issue_invoice(&mut db, Actor::Gui, draft.id, today()).expect("issue");

    let parent = tempfile::tempdir().expect("tempdir");
    let now = chrono::Utc::now();
    let report =
        splatno_core::export::export_all(&mut db, Actor::Cli, parent.path(), now).expect("export");
    let file =
        std::fs::read(report.path.join("designs").join(format!("{id}.json"))).expect("design file");
    let design = splatno_core::domain::design::parse(&file).expect("importable");
    assert_eq!(design.spec.layout, Layout::Band);

    let json: serde_json::Value = serde_json::from_slice(
        &std::fs::read(report.path.join("splatno-export.json")).expect("json"),
    )
    .expect("parse");
    assert_eq!(
        json["invoice_designs"],
        serde_json::json!([{ "invoice_id": invoice.id.to_string(), "design_id": id }])
    );
}
