//! Text no embedded font can print is refused as a field problem when it is
//! saved, requested, previewed and issued, never as a failed PDF render.

mod common;

use common::*;
use rusqlite::params;
use rust_decimal_macros::dec;
use splatno_core::domain::actor::Actor;
use splatno_core::domain::contact::ContactData;
use splatno_core::domain::design::Design;
use splatno_core::domain::glyphs;
use splatno_core::domain::invoice::{DraftInput, DraftPatch, Invoice};
use splatno_core::output::pdf::{self, RenderKind};
use splatno_core::{Database, Error, db, service};

/// `field (code, line n)` of every issue, so a test can compare them at once.
fn problems(err: &Error) -> Vec<String> {
    err.issues().iter().map(ToString::to_string).collect()
}

fn draft_with(
    db: &mut Database,
    actor: Actor,
    description: &str,
    unit: &str,
    note: &str,
) -> Result<Invoice, Error> {
    let customer = db::contacts::all(db.conn()).expect("contacts")[0].id;
    let mut item = line(description, dec!(1), "100");
    item.unit = unit.into();
    service::invoices::create_draft(
        db,
        actor,
        DraftInput {
            contact_id: Some(customer),
            note: note.into(),
            lines: vec![line("Vývoj", dec!(1), "100"), item],
            ..DraftInput::default()
        },
        today(),
    )
}

#[test]
fn drafts_refuse_text_the_fonts_cannot_print() {
    let (mut db, _) = ready_db();
    for actor in [Actor::Gui, Actor::Cli, Actor::Mcp] {
        let err = draft_with(&mut db, actor, "Práce 🚀", "時", "مرحبا").expect_err("refused");
        assert_eq!(
            problems(&err),
            [
                "note (unsupported_character)",
                "lines.description (unsupported_character, line 2)",
                "lines.unit (unsupported_character, line 2)",
            ]
        );
    }

    let draft = draft_with(&mut db, Actor::Mcp, "Práce", "h", "").expect("draft");
    let patch = DraftPatch {
        note: Some("Hotovo 🎉".into()),
        ..DraftPatch::default()
    };
    let err = service::invoices::update_draft(&mut db, Actor::Mcp, draft.id, patch, today())
        .expect_err("refused");
    assert_eq!(problems(&err), ["note (unsupported_character)"]);
}

#[test]
fn contacts_and_the_profile_refuse_it_too() {
    let (mut db, _) = ready_db();
    let contact = ContactData {
        name: "株式会社デモ".into(),
        ..demo_customer()
    };
    let err = service::contacts::create_contact(&mut db, Actor::Mcp, contact).expect_err("contact");
    assert_eq!(problems(&err), ["contact.name (unsupported_character)"]);

    let mut profile = demo_profile();
    profile.registration_note = "Zapsáno ✍🏽".into();
    let err = service::profile::save_profile(&mut db, Actor::Gui, profile).expect_err("profile");
    assert_eq!(
        problems(&err),
        ["profile.registration_note (unsupported_character)"]
    );
}

/// Data saved before the check existed: the preview, an AI request and
/// issuing must all name the same field, and no number is used up.
#[test]
fn older_data_is_refused_the_same_way_everywhere() {
    let (mut db, customer) = ready_db();
    let draft = demo_draft(&mut db, Actor::Gui, &customer);
    db.conn()
        .execute(
            "UPDATE invoice_lines SET description = 'Práce 🚀' WHERE invoice_id = ?1
               AND position = 2",
            params![draft.id.to_string()],
        )
        .expect("line");
    db.conn()
        .execute("UPDATE contacts SET city = '東京'", [])
        .expect("contact");
    let expected = [
        "customer.address (unsupported_character)",
        "lines.description (unsupported_character, line 2)",
    ];

    let png = service::documents::render_preview_png(&mut db, draft.id, today(), 1.0)
        .expect_err("png preview");
    assert_eq!(problems(&png), expected);
    let preview =
        service::documents::render_preview(&mut db, draft.id, today()).expect_err("preview");
    assert_eq!(problems(&preview), expected);
    let request = service::approvals::request_issue(&mut db, Actor::Mcp, draft.id, today())
        .expect_err("request");
    assert_eq!(problems(&request), expected);
    let issue =
        service::issuing::issue_invoice(&mut db, Actor::Gui, draft.id, today()).expect_err("issue");
    assert_eq!(problems(&issue), expected);

    service::contacts::update_contact(&mut db, Actor::Gui, customer.id, demo_customer())
        .expect("fix the contact");
    let next = demo_draft(&mut db, Actor::Gui, &customer);
    let issued = service::issuing::issue_invoice(&mut db, Actor::Gui, next.id, today())
        .expect("issue the next one");
    assert_eq!(issued.number.as_deref(), Some("20260001"));
}

/// The check and the PDF/A renderer agree: what a draft accepts, every font a
/// design can choose prints, and what it refuses the renderer refuses too.
#[test]
fn the_check_agrees_with_the_renderer() {
    let (mut db, customer) = ready_db();
    let draft = demo_draft(&mut db, Actor::Gui, &customer);
    let sample =
        service::issuing::issue_invoice(&mut db, Actor::Gui, draft.id, today()).expect("sample");
    let renders = |text: &str| {
        let mut invoice = sample.clone();
        invoice.lines[0].description = text.to_owned();
        ["sans", "serif", "mono"].iter().all(|font| {
            let mut design = Design::default();
            design.spec.font = font.parse().expect("font");
            pdf::render(&invoice, &design, RenderKind::Issued).is_ok()
        })
    };

    for text in [
        "Příliš žluťoučký kůň úpěl ďábelské ódy",
        "PŘÍLIŠ ŽLUŤOUČKÝ KŮŇ",
        // The same letters decomposed, as macOS file names have them.
        "Pr\u{30C}i\u{301}lis\u{30C} z\u{30C}lut\u{30C}",
        "Żółć, Đặng, Ελλάδα, Киев, ß æ ø",
        "20 €, 30 £, ½ × 3 ≤ 5, 21 °C, §, №, →",
        "„uvozovky“ – pomlčka — … \u{2011}",
        "pevná\u{A0}mezera, úzká\u{202F}mezera, \u{2009}",
        "první\nřádek\tdruhý",
        "Hotovo ✓\u{FE0F}",
    ] {
        draft_with(&mut db, Actor::Gui, text, "h", "")
            .unwrap_or_else(|err| panic!("{text:?} should be accepted: {err}"));
        assert!(renders(text), "{text:?} was accepted but does not render");
    }
    for text in [
        "🚀",
        "🎉",
        "👍🏽",
        "🇨🇿",
        "中文",
        "日本語",
        "한국어",
        "العربية",
        "עברית",
        "हिन्दी",
        "ไทย",
        "\u{FFFE}",
        "✔",
    ] {
        let refused = draft_with(&mut db, Actor::Gui, text, "h", "").is_err();
        assert!(
            refused,
            "{text:?} was accepted (renders: {})",
            renders(text)
        );
        assert!(!renders(text), "{text:?} was refused but renders");
    }

    // Every single character the check lets through, spaced so that no two
    // of them form a ligature or a cluster.
    let accepted: Vec<char> = (' '..=char::MAX)
        .filter(|c| glyphs::is_printable(&c.to_string()))
        .collect();
    assert!(accepted.len() > 1_000, "{}", accepted.len());
    for chunk in accepted.chunks(500) {
        let text: String = chunk.iter().flat_map(|c| ['a', *c, ' ']).collect();
        if !renders(&text) {
            let bad: Vec<_> = chunk
                .iter()
                .filter(|c| !renders(&format!("a{c} ")))
                .map(|c| u32::from(*c))
                .collect();
            panic!("accepted but does not render: {bad:X?}");
        }
    }
}
