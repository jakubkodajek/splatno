//! Invoice PDF rendering with Typst (F4).
//!
//! The template `invoice.typ` is compiled into the binary, as are the fonts.
//! Invoice data reaches Typst only as JSON in `sys.inputs.data`, and the QR
//! code as SVG text in `sys.inputs.qr`; the template parses both as data.
//! Nothing from the invoice is ever pasted into Typst source, so a customer
//! named `#panic()` is just a name. The Typst world below serves the template
//! and nothing else: no files from disk, no packages, no network.
//!
//! Output is PDF/A-3b (ISO 19005-3), which keeps archived invoices readable
//! and self-contained and, unlike PDF/A-2, allows embedding the ISDOC XML in
//! v1 (Typst docs, "PDF standards",
//! <https://typst.app/docs/reference/pdf/#pdf-standards>).
//!
//! The look comes from a [`Design`]: layout, font, colours, logo and two
//! optional texts, passed the same way as `sys.inputs.design` (JSON) and
//! `sys.inputs.logo` (bytes). A design only chooses how fields look; which
//! fields are printed stays decided here and in the template, so every
//! design prints everything the law requires.
//!
//! The PDF is deterministic: the same invoice gives the same bytes, because
//! the document id is derived from the invoice id and the PDF timestamp is
//! the issue time.

mod view;
mod world;

pub use view::{DesignView, InvoiceView, LineView, PartyView, PaymentView, VatRowView};
pub(crate) use view::{currency_has_qr, payee_iban, payment_message};

use chrono::{DateTime, Datelike, Timelike, Utc};
use typst::diag::SourceDiagnostic;
use typst::foundations::{Datetime, Smart};
use typst::utils::Scalar;
use typst_layout::PagedDocument;
use typst_pdf::{PdfOptions, PdfStandard, PdfStandards, Timestamp};

use crate::domain::design::Design;
use crate::domain::invoice::Invoice;
use crate::error::{Error, Result};
use crate::money::Amount;
use crate::output::spayd::SpaydError;
use crate::output::{qr, spayd};

/// Whether a render is the final document or a draft preview.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum RenderKind {
    /// The issued invoice, stored and sent.
    Issued,
    /// A draft shown while editing. Marked as a preview, never stored.
    Preview,
}

/// Renders an invoice to PDF/A bytes in `design`.
///
/// The invoice must have its supplier and customer snapshots; for a draft,
/// the preview service fills them from the current profile and contact.
pub fn render(invoice: &Invoice, design: &Design, kind: RenderKind) -> Result<Vec<u8>> {
    let document = compile(invoice, design, kind)?;
    let options = PdfOptions {
        ident: Smart::Custom(invoice.id.to_string()),
        creator: Smart::Custom(Some(format!("Splatno {}", env!("CARGO_PKG_VERSION")))),
        timestamp: timestamp(invoice.issued_at.unwrap_or(invoice.updated_at)),
        standards: PdfStandards::new(&[PdfStandard::A_3b])
            .map_err(|err| render_error(err.message().as_ref()))?,
        ..PdfOptions::default()
    };
    typst_pdf::pdf(&document, &options).map_err(|errors| render_error(&join_diagnostics(&errors)))
}

/// Renders an invoice to one PNG per page, `pixel_per_pt` pixels per
/// typographic point (2.0 gives about 144 dpi). For previews in web views
/// that cannot show a PDF inline (WebKitGTK on Linux).
pub fn render_png(
    invoice: &Invoice,
    design: &Design,
    kind: RenderKind,
    pixel_per_pt: f64,
) -> Result<Vec<Vec<u8>>> {
    let document = compile(invoice, design, kind)?;
    let options = typst_render::RenderOptions {
        pixel_per_pt: Scalar::new(pixel_per_pt.clamp(0.25, 8.0)),
        render_bleed: false,
    };
    document
        .pages()
        .iter()
        .map(|page| {
            typst_render::render(page, &options)
                .encode_png()
                .map_err(|err| render_error(&format!("PNG: {err}")))
        })
        .collect()
}

/// Lays out the template with the invoice data.
fn compile(invoice: &Invoice, design: &Design, kind: RenderKind) -> Result<PagedDocument> {
    let preview = kind == RenderKind::Preview;
    let view = InvoiceView::new(invoice, preview)
        .ok_or_else(|| render_error("invoice has no snapshots or its totals overflow"))?;
    let data = serde_json::to_string(&view)?;
    let payload = match kind {
        // An issued CZK invoice must carry its QR code: fail (and roll the
        // issue back) rather than freeze an invoice without it.
        RenderKind::Issued => {
            qr_payload(invoice).map_err(|err| render_error(&format!("qr_platba: {err}")))?
        }
        // A draft may be incomplete; preview it without the code.
        RenderKind::Preview => qr_payload(invoice).ok().flatten(),
    };
    let qr_svg = payload
        .map(|payload| qr::svg(&payload))
        .transpose()
        .map_err(|err| render_error(&format!("QR code: {err}")))?;

    let design_json = serde_json::to_string(&DesignView::new(design, invoice.language))?;
    let logo = design.logo.as_ref().map(|logo| logo.bytes.clone());
    let world = world::InvoiceWorld::new(data, design_json, logo, qr_svg);
    typst::compile(&world)
        .output
        .map_err(|errors| render_error(&join_diagnostics(&errors)))
}

/// The QR Platba string for an invoice.
///
/// `Ok(None)` when the invoice has no QR code by design: not CZK, or nothing
/// to pay (total below 1.00, the smallest amount SPAYD can carry). An error
/// when it should have one but the data does not fit SPAYD (no valid IBAN,
/// total above 9 999 999.99, variable symbol over 10 digits).
pub fn qr_payload(invoice: &Invoice) -> Result<Option<String>, SpaydError> {
    if !currency_has_qr(invoice.currency) || invoice.totals.total < Amount::from_minor(100) {
        return Ok(None);
    }
    let supplier = invoice.supplier.as_ref().ok_or(SpaydError::InvalidIban)?;
    let iban = payee_iban(&supplier.bank_account).ok_or(SpaydError::InvalidIban)?;
    let number = invoice.number.as_deref().unwrap_or("");
    let message = payment_message(invoice.language, number);
    spayd::PaymentRequest {
        iban: &iban,
        amount: invoice.totals.total,
        currency: invoice.currency,
        due_date: invoice.due_date,
        variable_symbol: invoice
            .variable_symbol
            .as_deref()
            .filter(|vs| !vs.is_empty()),
        recipient_name: &supplier.name,
        message: if number.is_empty() { "" } else { &message },
    }
    .to_spayd()
    .map(Some)
}

/// The PDF creation date. Typst needs it for PDF/A metadata; `None` only for
/// dates Typst cannot represent, which `chrono` timestamps from SQLite never are.
fn timestamp(at: DateTime<Utc>) -> Option<Timestamp> {
    let datetime = Datetime::from_ymd_hms(
        at.year(),
        u8::try_from(at.month()).ok()?,
        u8::try_from(at.day()).ok()?,
        u8::try_from(at.hour()).ok()?,
        u8::try_from(at.minute()).ok()?,
        u8::try_from(at.second()).ok()?,
    )?;
    Some(Timestamp::new_utc(datetime))
}

fn join_diagnostics(errors: &[SourceDiagnostic]) -> String {
    errors
        .iter()
        .map(|e| e.message.as_str())
        .collect::<Vec<_>>()
        .join("; ")
}

fn render_error(message: &str) -> Error {
    Error::Render(message.to_owned())
}
