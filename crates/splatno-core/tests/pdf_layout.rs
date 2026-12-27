//! Where the invoice PDF puts its text: nothing overlaps, runs off the page
//! or stands alone on the next page.

mod common;

use std::time::{Duration, Instant};

use common::*;
use pdf_extract::{Document, MediaBox, OutputDev, OutputError, Transform, output_doc};
use rust_decimal_macros::dec;
use splatno_core::Database;
use splatno_core::domain::actor::Actor;
use splatno_core::domain::contact::{Contact, ContactData};
use splatno_core::domain::design::{Design, FORMAT, Layout};
use splatno_core::domain::invoice::{DraftInput, LineInput};
use splatno_core::domain::profile::VatModeChange;
use splatno_core::domain::text::MAX_LONG_CHARS;
use splatno_core::domain::vat::{VatMode, VatRate};
use splatno_core::output::pdf::{self, RenderKind};
use splatno_core::service;

/// A4 less the template's side margins, in points.
const LEFT: f64 = 18.0 * 72.0 / 25.4;
const RIGHT: f64 = (210.0 - 18.0) * 72.0 / 25.4;

/// Text drawn in one go: its page, left edge, baseline (from the bottom of
/// the page) and font size, in points.
#[derive(Debug, Clone)]
struct Run {
    page: u32,
    x: f64,
    y: f64,
    size: f64,
    text: String,
}

impl Run {
    /// A right edge the text surely reaches. `pdf_extract` reads no glyph
    /// widths from Typst's font tables, so this counts half an em per
    /// character, less than any letter these tests print in bulk takes.
    fn reaches(&self) -> f64 {
        self.x + 0.5 * self.size * self.text.chars().count() as f64
    }
}

#[derive(Default)]
struct Runs {
    page: u32,
    all: Vec<Run>,
}

impl OutputDev for Runs {
    fn begin_page(
        &mut self,
        page: u32,
        _: &MediaBox,
        _: Option<(f64, f64, f64, f64)>,
    ) -> Result<(), OutputError> {
        self.page = page;
        Ok(())
    }
    fn end_page(&mut self) -> Result<(), OutputError> {
        Ok(())
    }
    fn output_character(
        &mut self,
        at: &Transform,
        _: f64,
        _: f64,
        size: f64,
        text: &str,
    ) -> Result<(), OutputError> {
        // Within a run only kerning moves x (see `reaches`).
        match self.all.last_mut() {
            Some(run)
                if (run.page, run.y, run.size) == (self.page, at.m32, size)
                    && (run.x - at.m31).abs() < size =>
            {
                run.text.push_str(text);
            }
            _ => self.all.push(Run {
                page: self.page,
                x: at.m31,
                y: at.m32,
                size,
                text: text.to_owned(),
            }),
        }
        Ok(())
    }
    fn begin_word(&mut self) -> Result<(), OutputError> {
        Ok(())
    }
    fn end_word(&mut self) -> Result<(), OutputError> {
        Ok(())
    }
    fn end_line(&mut self) -> Result<(), OutputError> {
        Ok(())
    }
}

/// `text` without spaces: a PDF may hold them as gaps.
fn dense(text: &str) -> String {
    text.split_whitespace().collect()
}

impl Runs {
    fn of(pdf: &[u8]) -> Runs {
        let document = Document::load_mem(pdf).expect("load pdf");
        let mut runs = Runs::default();
        output_doc(&document, &mut runs).expect("read pdf");
        runs
    }

    /// The last run that prints `text`.
    fn find(&self, text: &str) -> &Run {
        self.all
            .iter()
            .rfind(|run| dense(&run.text).contains(&dense(text)))
            .unwrap_or_else(|| panic!("{text:?} is not printed in {:#?}", self.all))
    }

    /// Every run made only of `letter`.
    fn made_of(&self, letter: char) -> Vec<&Run> {
        self.all
            .iter()
            .filter(|run| run.text.chars().all(|c| c == letter))
            .collect()
    }

    fn assert_inside_margins(&self) {
        for run in &self.all {
            assert!(
                run.x >= LEFT - 0.5 && run.reaches() <= RIGHT + 0.5,
                "outside the margins: {run:?}"
            );
        }
    }
}

/// Issues an invoice and returns the text positions of its stored PDF.
fn issue(db: &mut Database, contact: &Contact, note: &str, lines: Vec<LineInput>) -> Runs {
    let input = DraftInput {
        contact_id: Some(contact.id),
        note: note.into(),
        lines,
        ..DraftInput::default()
    };
    let draft = service::invoices::create_draft(db, Actor::Gui, input, today()).expect("draft");
    let invoice =
        service::issuing::issue_invoice(db, Actor::Gui, draft.id, today()).expect("issue");
    Runs::of(&service::documents::issued_pdf(db, invoice.id).expect("pdf"))
}

fn use_layout(db: &mut Database, contact: &Contact, layout: Layout) {
    let file = serde_json::json!({
        "format": FORMAT, "version": 1, "name": format!("Test {layout}"), "layout": layout,
    });
    let design = service::designs::import_design(db, Actor::Gui, file.to_string().as_bytes())
        .expect("design");
    service::designs::set_contact_design(db, Actor::Gui, contact.id, Some(design.id))
        .expect("assign");
}

#[test]
fn a_payers_note_stays_left_of_the_totals() {
    for layout in Layout::ALL {
        let (mut db, customer) = ready_db();
        let payer = VatModeChange {
            mode: VatMode::Payer,
            effective_from: date(2026, 1, 1),
        };
        service::profile::set_vat_mode(&mut db, Actor::Gui, payer).expect("payer");
        use_layout(&mut db, &customer, *layout);
        let mut work = line("Vývoj", dec!(160), "750");
        work.vat_rate = VatRate::new(dec!(21));
        let page = issue(&mut db, &customer, "Děkuji za rychlou platbu.", vec![work]);

        // On one line, so it has a column of its own, and left of the totals.
        let note = page.find("Děkuji za rychlou platbu.");
        let base = page.find("120 000,00 Kč");
        let vat = page.find("25 200,00 Kč");
        for (label, amount) in [("Základ:", base), ("DPH:", vat)] {
            let label = page.find(label);
            assert_eq!((label.page, label.y), (amount.page, amount.y), "{layout}");
            assert!(note.reaches() < label.x, "{layout}: {note:?} {label:?}");
            assert!(label.x < amount.x, "{layout}: {label:?} {amount:?}");
            assert!(RIGHT - label.x < 200.0, "{layout}: label beside its amount");
        }
    }
}

#[test]
fn the_qr_code_is_on_the_page_of_the_total() {
    for layout in Layout::ALL {
        for count in 12..30 {
            let (mut db, customer) = ready_db();
            use_layout(&mut db, &customer, *layout);
            let lines = (1..=count)
                .map(|n| line(&format!("Položka {n}"), dec!(1), "100"))
                .collect();
            let page = issue(&mut db, &customer, "", lines);
            assert_eq!(
                page.find("Celkem k úhradě").page,
                page.find("QR Platba").page,
                "{layout}, {count} lines"
            );
        }
    }
}

#[test]
fn long_words_stay_inside_their_column() {
    let long = "W".repeat(180);
    let (mut db, _) = ready_db();
    let contact = ContactData {
        name: long.clone(),
        email: Some(format!("{}@example.com", "a".repeat(100))),
        ..demo_customer()
    };
    let contact = service::contacts::create_contact(&mut db, Actor::Gui, contact).expect("contact");
    let mut item = line(&long, dec!(1), "123.45");
    item.unit = "u".repeat(180);
    let page = issue(&mut db, &contact, &long, vec![item]);

    page.assert_inside_margins();
    let quantity = page.find("Množství");
    let price = page.find("123,45");
    assert!(page.find("Popis").reaches() < quantity.x);
    // The table is below the parties and above the note.
    let rows = |letter| {
        page.made_of(letter)
            .into_iter()
            .filter(|r| r.size == price.size)
    };
    for unit in rows('u') {
        assert!(quantity.x < unit.x && unit.reaches() < price.x, "{unit:?}");
    }
    for description in rows('W').filter(|r| r.y == price.y) {
        assert!(description.reaches() < quantity.x, "{description:?}");
    }
    // Nothing is lost, and nothing invisible is added.
    let count = |letter| {
        let printed: usize = page.made_of(letter).iter().map(|r| r.text.len()).sum();
        printed
    };
    assert_eq!((count('W'), count('u')), (3 * 180, 180));
    assert!(page.all.iter().all(|run| !run.text.contains('\u{200b}')));
}

/// Issuing renders under the database's write lock, so a draft of the longest
/// words must not take many times longer than the same amount of plain text.
/// Compared with each other, because a time in seconds depends on the machine.
#[test]
fn breaking_long_words_costs_little() {
    const LINES: usize = 150;
    let (mut db, customer) = ready_db();
    let draft = demo_draft(&mut db, Actor::Gui, &customer);
    let sample = service::issuing::issue_invoice(&mut db, Actor::Gui, draft.id, today())
        .expect("sample invoice");
    // `run` makes every text new, so Typst cannot reuse an earlier result.
    let time = |word: &dyn Fn(usize) -> String| {
        let mut runs = (0..3).map(|run| {
            let mut invoice = sample.clone();
            invoice.lines = (0..LINES)
                .map(|n| {
                    let mut line = sample.lines[0].clone();
                    let start = format!("{run}-{n}-");
                    let rest = word(MAX_LONG_CHARS - start.len());
                    line.description = start + &rest;
                    line
                })
                .collect();
            let started = Instant::now();
            pdf::render(&invoice, &Design::default(), RenderKind::Issued).expect("render");
            started.elapsed()
        });
        // The fastest: other tests run at the same time.
        let first = runs.next().expect("one run");
        runs.fold(first, Duration::min)
    };
    let plain = time(&|length| "slovo a ".repeat(length / 8));
    // The narrowest letters make the longest rows.
    for letter in [".", "i"] {
        let long = time(&|length| letter.repeat(length));
        let ratio = long.as_secs_f64() / plain.as_secs_f64();
        assert!(ratio < 3.0, "{letter}: {ratio:.1} times slower");
    }
}

#[test]
fn a_long_unit_with_spaces_does_not_squeeze_the_description() {
    let (mut db, customer) = ready_db();
    let mut item = line("Popisovaná práce", dec!(1), "100");
    item.unit = "jednotka ".repeat(20).trim().into();
    let page = issue(&mut db, &customer, "", vec![item]);
    page.assert_inside_margins();
    assert!(page.find("Popis").reaches() < page.find("Množství").x);
}
