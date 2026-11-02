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
//! The PDF is deterministic: the same invoice gives the same bytes, because
//! the document id is derived from the invoice id and the PDF timestamp is
//! the issue time.

mod view;
mod world;

pub use view::{InvoiceView, LineView, PartyView, PaymentView, VatRowView};
pub(crate) use view::{currency_has_qr, payee_iban, payment_message};

use chrono::{DateTime, Datelike, Timelike, Utc};
use typst::diag::SourceDiagnostic;
use typst::foundations::{Datetime, Smart};
use typst_layout::PagedDocument;
use typst_pdf::{PdfOptions, PdfStandard, PdfStandards, Timestamp};

use crate::domain::invoice::Invoice;
use crate::error::{Error, Result};
use crate::output::{qr, spayd};

/// Whether a render is the final document or a draft preview.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum RenderKind {
    /// The issued invoice, stored and sent.
    Issued,
    /// A draft shown while editing. Marked as a preview, never stored.
    Preview,
}

/// Renders an invoice to PDF/A bytes.
///
/// The invoice must have its supplier and customer snapshots; for a draft,
/// the preview service fills them from the current profile and contact.
pub fn render(invoice: &Invoice, kind: RenderKind) -> Result<Vec<u8>> {
    let preview = kind == RenderKind::Preview;
    let view = InvoiceView::new(invoice, preview)
        .ok_or_else(|| render_error("invoice has no snapshots or its totals overflow"))?;
    let data = serde_json::to_string(&view)?;
    let qr_svg = qr_payload(invoice)
        .map(|payload| qr::svg(&payload))
        .transpose()
        .map_err(|err| render_error(&format!("QR code: {err}")))?;

    let world = world::InvoiceWorld::new(data, qr_svg);
    let document: PagedDocument = typst::compile(&world)
        .output
        .map_err(|errors| render_error(&join_diagnostics(&errors)))?;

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

/// The QR Platba string for an invoice, or `None` when it cannot have one
/// (not CZK, amount out of range, no usable account). The PDF is still
/// issued without the code in that case; the account and amount are printed.
pub fn qr_payload(invoice: &Invoice) -> Option<String> {
    if !currency_has_qr(invoice.currency) {
        return None;
    }
    let supplier = invoice.supplier.as_ref()?;
    let iban = payee_iban(&supplier.bank_account)?;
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
    .ok()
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
