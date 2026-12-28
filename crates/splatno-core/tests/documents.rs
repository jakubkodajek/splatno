//! Issued PDF, QR Platba, preview, export and e-mail text (F4, F8).

mod common;

use common::*;
use rust_decimal_macros::dec;
use splatno_core::db::documents::sha256_hex;
use splatno_core::domain::actor::Actor;
use splatno_core::domain::contact::ContactData;
use splatno_core::domain::invoice::{DraftInput, Invoice};
use splatno_core::domain::language::Language;
use splatno_core::domain::profile::VatModeChange;
use splatno_core::domain::vat::{VatMode, VatRate};
use splatno_core::error::{Issue, IssueCode};
use splatno_core::money::{Amount, Currency};
use splatno_core::output::pdf::{self, RenderKind};
use splatno_core::output::{email, isdoc};
use splatno_core::{Database, Error, db, service};

fn issue(db: &mut Database, draft: &Invoice) -> Invoice {
    service::issuing::issue_invoice(db, Actor::Gui, draft.id, today()).expect("issue")
}

/// Text of a PDF, with runs of whitespace collapsed to one space.
fn pdf_text(bytes: &[u8]) -> String {
    let text = pdf_extract::extract_text_from_mem(bytes).expect("extract text");
    text.split_whitespace().collect::<Vec<_>>().join(" ")
}

#[test]
fn issuing_stores_a_verified_pdf_a() {
    let (mut db, customer) = ready_db();
    let draft = demo_draft(&mut db, Actor::Gui, &customer);
    let invoice = issue(&mut db, &draft);

    let pdf = service::documents::issued_pdf(&mut db, invoice.id).expect("stored pdf");
    assert!(pdf.starts_with(b"%PDF-"));
    // PDF/A identification in the XMP metadata (ISO 19005-3, part 3,
    // conformance B).
    let xmp = String::from_utf8_lossy(&pdf);
    assert!(xmp.contains("<pdfaid:part>3</pdfaid:part>"), "not PDF/A-3");
    assert!(xmp.contains("<pdfaid:conformance>B</pdfaid:conformance>"));

    // The audit entry records the same hash as the stored row.
    let audit =
        db::audit::for_entity(db.conn(), "invoice", &invoice.id.to_string()).expect("audit");
    let issue_entry = audit
        .iter()
        .find(|e| e.action == "issue")
        .expect("issue entry");
    assert_eq!(issue_entry.diff["pdf_sha256"], sha256_hex(&pdf));

    // Rendering is deterministic: the stored PDF can be reproduced.
    let again = pdf::render(&invoice, &Default::default(), RenderKind::Issued).expect("render");
    assert_eq!(sha256_hex(&again), sha256_hex(&pdf));
}

#[test]
fn pdf_prints_the_legal_fields() {
    let (mut db, customer) = ready_db();
    let draft = demo_draft(&mut db, Actor::Gui, &customer);
    let invoice = issue(&mut db, &draft);
    let pdf = service::documents::issued_pdf(&mut db, invoice.id).expect("pdf");
    let text = pdf_text(&pdf);

    for expected in [
        "Faktura",
        "20260001",
        "Jan Demo",
        SUPPLIER_ICO,
        "Fyzická osoba zapsaná v živnostenském rejstříku.",
        "Nejsem plátce DPH.",
        "Odběratel s.r.o.",
        CUSTOMER_ICO,
        "Datum vystavení: 2. 11. 2026",
        "Datum splatnosti: 16. 11. 2026",
        "1000000005/2010",
        "Variabilní symbol: 20260001",
        "Vývoj",
        "Konzultace",
        "8 500,00 Kč",
        "QR Platba",
    ] {
        assert!(text.contains(expected), "missing {expected:?} in {text}");
    }
    // A non-payer's invoice never shows VAT or the supplier DIČ.
    assert!(!text.contains("DPH:"), "{text}");
    assert!(!text.contains("DIČ"), "{text}");
    // Nor the VAT-act date of taxable supply (DUZP).
    assert!(!text.contains("zdanitelného"), "{text}");
}

#[test]
fn qr_platba_payload_matches_the_invoice() {
    let (mut db, customer) = ready_db();
    let draft = demo_draft(&mut db, Actor::Gui, &customer);
    let invoice = issue(&mut db, &draft);
    // IBAN of the fictional 1000000005/2010.
    assert_eq!(
        pdf::qr_payload(&invoice).ok().flatten().as_deref(),
        Some(
            "SPD*1.0*ACC:CZ8920100000001000000005*AM:8500.00*CC:CZK*DT:20261116\
             *MSG:Faktura 20260001*RN:Jan Demo*X-VS:20260001"
        )
    );
}

#[test]
fn english_payer_invoice_shows_vat() {
    let (mut db, _) = ready_db();
    service::profile::set_vat_mode(
        &mut db,
        Actor::Gui,
        VatModeChange {
            mode: VatMode::Payer,
            effective_from: date(2026, 1, 1),
        },
    )
    .expect("payer");
    let customer = service::contacts::create_contact(
        &mut db,
        Actor::Gui,
        ContactData {
            language: Language::English,
            dic: Some(format!("CZ{CUSTOMER_ICO}")),
            ..demo_customer()
        },
    )
    .expect("contact");
    let mut work = line("Development", dec!(10), "1000");
    work.vat_rate = VatRate::new(dec!(21));
    let draft = service::invoices::create_draft(
        &mut db,
        Actor::Gui,
        DraftInput {
            contact_id: Some(customer.id),
            lines: vec![work],
            ..DraftInput::default()
        },
        today(),
    )
    .expect("draft");
    let invoice = issue(&mut db, &draft);
    let text = pdf_text(&service::documents::issued_pdf(&mut db, invoice.id).expect("pdf"));

    for expected in [
        "Invoice – tax document",
        "VAT ID: CZ12345679",
        "Date of taxable supply: 2 Nov 2026",
        "21%",
        "VAT SUMMARY",
        "10,000.00",
        "2,100.00",
        "12,100.00 CZK",
    ] {
        assert!(text.contains(expected), "missing {expected:?} in {text}");
    }
}

/// Text that looks like Typst markup or code is printed as it is.
#[test]
fn template_never_evaluates_invoice_text() {
    let (mut db, _) = ready_db();
    let hostile = r#"#panic("x") *bold* $x$ ]) #read("/etc/passwd") <a> @b \ "#;
    let customer = service::contacts::create_contact(
        &mut db,
        Actor::Gui,
        ContactData {
            name: format!("Evil {hostile}"),
            ..demo_customer()
        },
    )
    .expect("contact");
    let draft = service::invoices::create_draft(
        &mut db,
        Actor::Gui,
        DraftInput {
            contact_id: Some(customer.id),
            note: hostile.into(),
            lines: vec![line(hostile, dec!(1), "100")],
            ..DraftInput::default()
        },
        today(),
    )
    .expect("draft");
    let invoice = issue(&mut db, &draft);
    let text = pdf_text(&service::documents::issued_pdf(&mut db, invoice.id).expect("pdf"));
    assert!(text.contains(r#"#panic("x") *bold* $x$"#), "{text}");
    assert!(text.contains(r#"#read("/etc/passwd")"#), "{text}");
}

#[test]
fn tampered_pdf_is_refused() {
    let (mut db, customer) = ready_db();
    let draft = demo_draft(&mut db, Actor::Gui, &customer);
    let invoice = issue(&mut db, &draft);
    // Simulate a change made outside Splatno, which would have to get past
    // the write-once trigger first.
    db.conn()
        .execute_batch(
            "DROP TRIGGER invoice_documents_no_update;
             UPDATE invoice_documents SET content = x'255044462D312E37';",
        )
        .expect("tamper");
    let err = service::documents::issued_pdf(&mut db, invoice.id).expect_err("corrupt");
    assert!(matches!(err, Error::DocumentCorrupted { .. }), "{err}");
    assert_eq!(err.code(), "document_corrupted");
}

#[test]
fn preview_renders_a_draft_without_storing_it() {
    let (mut db, customer) = ready_db();
    let draft = demo_draft(&mut db, Actor::Gui, &customer);
    let pdf = service::documents::render_preview(&mut db, draft.id, today()).expect("preview");
    let text = pdf_text(&pdf);
    assert!(text.contains("NÁHLED"), "{text}");
    assert!(text.contains("8 500,00 Kč"), "{text}");
    assert!(
        !text.contains("20260001"),
        "a preview has no number: {text}"
    );

    let err = service::documents::issued_pdf(&mut db, draft.id).expect_err("nothing stored");
    assert_eq!(err.code(), "not_found");

    // The same preview as PNG, for web views without a PDF viewer.
    let pages = service::documents::render_preview_png(&mut db, draft.id, today(), 1.0)
        .expect("png preview");
    assert_eq!(pages.len(), 1);
    assert!(pages[0].starts_with(b"\x89PNG\r\n\x1a\n"));

    // A bare draft without a customer still previews.
    let bare = service::invoices::create_draft(&mut db, Actor::Gui, DraftInput::default(), today())
        .expect("bare draft");
    service::documents::render_preview(&mut db, bare.id, today()).expect("bare preview");
}

#[test]
fn export_writes_the_stored_bytes() {
    let (mut db, customer) = ready_db();
    let draft = demo_draft(&mut db, Actor::Gui, &customer);
    let invoice = issue(&mut db, &draft);
    let dir = tempfile::tempdir().expect("tempdir");
    let name = service::documents::pdf_file_name("2026/0001", Language::Czech);
    assert_eq!(name, "faktura-2026-0001.pdf");
    let dest = dir.path().join(name);

    let export = |db: &mut Database, actor, overwrite| {
        service::documents::export_pdf(db, actor, invoice.id, &dest, overwrite)
    };

    export(&mut db, Actor::Gui, false).expect("export");
    // An existing file is kept unless the caller confirms overwriting.
    let err = export(&mut db, Actor::Cli, false).expect_err("exists");
    assert_eq!(err.code(), "file_exists");
    // A stale .part from a crashed export does not block the next one.
    let mut part = dest.clone().into_os_string();
    part.push(".part");
    std::fs::write(&part, b"stale").expect("stale part");
    export(&mut db, Actor::Gui, true).expect("overwrite");

    let written = std::fs::read(&dest).expect("read back");
    let stored = service::documents::issued_pdf(&mut db, invoice.id).expect("pdf");
    assert_eq!(written, stored);
    let files = std::fs::read_dir(dir.path()).expect("dir").count();
    assert_eq!(files, 1, "no .part left");

    #[cfg(unix)]
    {
        use std::os::unix::fs::PermissionsExt;
        let mode = std::fs::metadata(&dest).expect("meta").permissions().mode();
        assert_eq!(mode & 0o777, 0o600);
    }

    // The MCP server may not choose where files are written.
    let err = export(&mut db, Actor::Mcp, true).expect_err("mcp");
    assert_eq!(err.code(), "gui_only");
}

/// A CZK invoice that cannot carry a QR code is not issued at all.
#[test]
fn issue_fails_when_qr_platba_cannot_be_built() {
    let (mut db, customer) = ready_db();
    // 10 000 000.00 CZK is one haléř over SPAYD's maximum amount.
    let draft = service::invoices::create_draft(
        &mut db,
        Actor::Gui,
        DraftInput {
            contact_id: Some(customer.id),
            lines: vec![line("Big", dec!(1), "10000000")],
            ..DraftInput::default()
        },
        today(),
    )
    .expect("draft");
    let err = service::issuing::issue_invoice(&mut db, Actor::Gui, draft.id, today())
        .expect_err("no QR, no issue");
    assert_eq!(err.code(), "render_failed");
    assert!(err.to_string().contains("qr_platba"), "{err}");

    // Rolled back: still a draft, and the number was not used.
    let still = db::invoices::get(db.conn(), draft.id)
        .expect("get")
        .expect("exists");
    assert!(still.is_draft());
    let next = demo_draft(&mut db, Actor::Gui, &customer);
    assert_eq!(issue(&mut db, &next).number.as_deref(), Some("20260001"));

    // The preview still works, without the code.
    service::documents::render_preview(&mut db, draft.id, today()).expect("preview");
}

/// The refusal names the total. The last amount that fits is issued.
#[test]
fn a_total_too_large_for_the_qr_code_is_named() {
    let (mut db, customer) = ready_db();
    let mut draft = |price: &str| {
        let input = DraftInput {
            contact_id: Some(customer.id),
            lines: vec![line("Big", dec!(1), price)],
            ..DraftInput::default()
        };
        service::invoices::create_draft(&mut db, Actor::Gui, input, today()).expect("draft")
    };
    let (too_large, fits) = (draft("10000000"), draft("9999999.99"));
    let issue_too_large = [Issue::new(IssueCode::QrAmountTooLarge, "total")];
    let err = service::issuing::issue_invoice(&mut db, Actor::Gui, too_large.id, today())
        .expect_err("no QR, no issue");
    assert_eq!(err.issues(), issue_too_large);
    // An AI hears it already when it asks.
    let err = service::approvals::request_issue(&mut db, Actor::Mcp, too_large.id, today())
        .expect_err("nobody could approve it");
    assert_eq!(err.issues(), issue_too_large);
    issue(&mut db, &fits);
}

#[test]
fn email_text_for_issued_invoice() {
    let (mut db, customer) = ready_db();
    let draft = demo_draft(&mut db, Actor::Gui, &customer);
    let err = service::documents::email_text(&mut db, draft.id).expect_err("draft");
    assert_eq!(err.code(), "invoice_not_issued");

    let invoice = issue(&mut db, &draft);
    let email = service::documents::email_text(&mut db, invoice.id).expect("email");
    assert_eq!(email.subject, "Faktura 20260001");
    assert!(
        email
            .body
            .contains("fakturu č. 20260001 na částku 8 500,00 Kč")
    );
    assert!(email.body.contains("splatností 16. 11. 2026"));
    assert!(email.body.contains("1000000005/2010"));
    assert!(email.body.contains("symbolem 20260001"));
}

#[test]
fn isdoc_carries_the_iban_derived_from_the_czech_account() {
    let (mut db, customer) = ready_db();
    let draft = demo_draft(&mut db, Actor::Gui, &customer);
    let mut invoice = issue(&mut db, &draft);
    let account = &mut invoice.supplier.as_mut().expect("supplier").bank_account;
    account.account_number = "19-2000145399".into();
    account.bank_code = "0800".into();
    account.iban = None;
    let xml = isdoc::render(&invoice).expect("isdoc");
    assert!(
        xml.contains("<IBAN>CZ6508000000192000145399</IBAN>"),
        "{xml}"
    );
}

/// The e-mail and the reminder point to the QR code only when the PDF has one.
#[test]
fn emails_mention_the_qr_code_only_when_the_invoice_has_one() {
    let (mut db, customer) = ready_db();
    let draft = demo_draft(&mut db, Actor::Gui, &customer);
    let issued = issue(&mut db, &draft);
    let bodies = |invoice: &Invoice| {
        [
            email::email_text(invoice).expect("email").body,
            email::reminder_text(invoice).expect("reminder").body,
        ]
    };

    for (language, mention) in [
        (Language::Czech, ", případně použijte QR kód na faktuře."),
        (Language::English, ", or scan the QR code on the invoice."),
    ] {
        let with_qr = Invoice {
            language,
            ..issued.clone()
        };
        for body in bodies(&with_qr) {
            assert!(body.contains(mention), "{body}");
        }

        let mut zero = with_qr.clone();
        zero.totals.total = Amount::ZERO;
        let mut negative = with_qr.clone();
        negative.totals.total = Amount::from_minor(-10_000);
        let mut too_big = with_qr.clone();
        too_big.totals.total = Amount::from_minor(1_000_000_000);
        let mut eur = with_qr.clone();
        eur.currency = Currency::Eur;
        for invoice in [zero, negative, too_big, eur] {
            for body in bodies(&invoice) {
                assert!(!body.contains("QR"), "{body}");
                assert!(body.contains("20260001.\n\n"), "{body}");
            }
        }
    }
}
