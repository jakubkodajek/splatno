//! CSV views of the main tables, for spreadsheets.
//!
//! UTF-8, comma-separated, header row, amounts as plain decimals with a dot
//! (`1234.50`). The JSON file is the exact, complete export; these files are
//! for reading and summing.
//!
//! Text that starts with `=`, `+`, `-`, `@`, tab or carriage return gets a
//! leading `'`, so a spreadsheet shows it as text instead of running it as a
//! formula. Contact names and notes can come from ARES or an AI client, so
//! they are untrusted (OWASP, CSV Injection:
//! <https://owasp.org/www-community/attacks/CSV_Injection>). Numeric columns
//! are written as numbers and never escaped, so negative amounts stay
//! numbers.

use std::path::Path;

use super::ExportData;
use crate::backup::files;
use crate::error::Result;

pub(super) fn write_all(dir: &Path, data: &ExportData) -> Result<()> {
    write(dir, "contacts.csv", contacts(data)?)?;
    write(dir, "invoices.csv", invoices(data)?)?;
    write(dir, "invoice_lines.csv", invoice_lines(data)?)?;
    write(dir, "audit_log.csv", audit_log(data)?)?;
    Ok(())
}

fn write(dir: &Path, name: &str, bytes: Vec<u8>) -> Result<()> {
    files::write_atomic(&dir.join(name), &bytes)?;
    Ok(())
}

/// A free-text cell, escaped against formula injection.
fn text(value: &str) -> String {
    match value.chars().next() {
        Some('=' | '+' | '-' | '@' | '\t' | '\r') => format!("'{value}"),
        _ => value.to_owned(),
    }
}

fn opt_text(value: Option<&str>) -> String {
    value.map(text).unwrap_or_default()
}

fn opt<T: ToString>(value: Option<T>) -> String {
    value.map(|v| v.to_string()).unwrap_or_default()
}

fn finish(writer: csv::Writer<Vec<u8>>) -> Result<Vec<u8>> {
    writer
        .into_inner()
        .map_err(|error| std::io::Error::other(error.to_string()).into())
}

fn csv_error(error: csv::Error) -> crate::Error {
    std::io::Error::other(error.to_string()).into()
}

fn contacts(data: &ExportData) -> Result<Vec<u8>> {
    let mut w = csv::Writer::from_writer(Vec::new());
    w.write_record([
        "id",
        "name",
        "ico",
        "dic",
        "street",
        "city",
        "postal_code",
        "country",
        "email",
        "default_due_days",
        "language",
        "created_at",
        "updated_at",
        "due_from_delivery",
        "send_by_day",
        "mileage_rate",
    ])
    .map_err(csv_error)?;
    for c in &data.contacts {
        let d = &c.data;
        w.write_record([
            c.id.to_string(),
            text(&d.name),
            opt_text(d.ico.as_deref()),
            opt_text(d.dic.as_deref()),
            text(&d.address.street),
            text(&d.address.city),
            text(&d.address.postal_code),
            text(&d.address.country),
            opt_text(d.email.as_deref()),
            opt(d.default_due_days),
            d.language.to_string(),
            c.created_at.to_rfc3339(),
            c.updated_at.to_rfc3339(),
            d.due_from_delivery.to_string(),
            opt(d.send_by_day),
            opt(d.mileage_rate),
        ])
        .map_err(csv_error)?;
    }
    finish(w)
}

fn invoices(data: &ExportData) -> Result<Vec<u8>> {
    let mut w = csv::Writer::from_writer(Vec::new());
    w.write_record([
        "id",
        "number",
        "status",
        "kind",
        "original_invoice_id",
        "contact_id",
        "customer_name",
        "customer_ico",
        "issue_date",
        "taxable_supply_date",
        "due_date",
        "variable_symbol",
        "currency",
        "exchange_rate",
        "total_base",
        "total_vat",
        "total",
        "language",
        "note",
        "created_by",
        "created_at",
        "issued_at",
        "sent_at",
        "paid_at",
        "pdf_file",
        "due_from_delivery",
        "delivered_on",
        "email_note",
    ])
    .map_err(csv_error)?;
    for i in &data.invoices {
        let pdf = data
            .documents
            .iter()
            .find(|d| d.invoice_id == i.id && d.kind == "pdf")
            .map(|d| d.file.as_str());
        w.write_record([
            i.id.to_string(),
            opt_text(i.number.as_deref()),
            i.status.to_string(),
            i.kind.to_string(),
            opt(i.original_invoice_id),
            opt(i.contact_id),
            opt_text(i.customer.as_ref().map(|c| c.name.as_str())),
            opt_text(i.customer.as_ref().and_then(|c| c.ico.as_deref())),
            opt(i.issue_date),
            opt(i.taxable_supply_date),
            opt(i.due_date),
            opt_text(i.variable_symbol.as_deref()),
            i.currency.to_string(),
            opt(i.exchange_rate),
            i.totals.base.to_string(),
            i.totals.vat.to_string(),
            i.totals.total.to_string(),
            i.language.to_string(),
            text(&i.note),
            i.created_by.to_string(),
            i.created_at.to_rfc3339(),
            opt(i.issued_at.map(|t| t.to_rfc3339())),
            opt(i.sent_at.map(|t| t.to_rfc3339())),
            opt(i.paid_at),
            pdf.unwrap_or_default().to_owned(),
            i.due_from_delivery.to_string(),
            opt(i.delivered_on),
            text(&i.email_note),
        ])
        .map_err(csv_error)?;
    }
    finish(w)
}

fn invoice_lines(data: &ExportData) -> Result<Vec<u8>> {
    let mut w = csv::Writer::from_writer(Vec::new());
    w.write_record([
        "invoice_id",
        "invoice_number",
        "position",
        "description",
        "quantity",
        "unit",
        "unit_price",
        "vat_rate",
        "total",
    ])
    .map_err(csv_error)?;
    for i in &data.invoices {
        for line in &i.lines {
            w.write_record([
                i.id.to_string(),
                opt_text(i.number.as_deref()),
                line.position.to_string(),
                text(&line.description),
                line.quantity.to_string(),
                text(&line.unit),
                line.unit_price.to_string(),
                opt(line.vat_rate),
                line.total.to_string(),
            ])
            .map_err(csv_error)?;
        }
    }
    finish(w)
}

fn audit_log(data: &ExportData) -> Result<Vec<u8>> {
    let mut w = csv::Writer::from_writer(Vec::new());
    w.write_record(["id", "at", "actor", "entity", "entity_id", "action", "diff"])
        .map_err(csv_error)?;
    for e in &data.audit_log {
        w.write_record([
            e.id.to_string(),
            e.at.to_rfc3339(),
            e.actor.to_string(),
            text(&e.entity),
            text(&e.entity_id),
            text(&e.action),
            text(&e.diff.to_string()),
        ])
        .map_err(csv_error)?;
    }
    finish(w)
}

#[cfg(test)]
mod tests {
    use super::text;

    #[test]
    fn escapes_formula_prefixes() {
        assert_eq!(text("=HYPERLINK(\"x\")"), "'=HYPERLINK(\"x\")");
        assert_eq!(text("+420 123"), "'+420 123");
        assert_eq!(text("@SUM(A1)"), "'@SUM(A1)");
        assert_eq!(text("Odběratel s.r.o."), "Odběratel s.r.o.");
        assert_eq!(text(""), "");
    }
}
