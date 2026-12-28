//! Ready-to-copy e-mail text for an issued invoice (F8).

use serde::Serialize;

use crate::domain::invoice::Invoice;
use crate::domain::language::Language;
use crate::money::Amount;
use crate::output::format;
use crate::output::pdf::{payment_message, qr_payload};

/// Subject and plain-text body. The user pastes them into their mail client
/// and attaches the PDF.
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub struct EmailText {
    pub subject: String,
    pub body: String,
}

/// The clause pointing to the QR code on the invoice, or nothing when the
/// invoice has none. Decided by [`qr_payload`], the function that decides it
/// for the PDF.
fn qr_clause(invoice: &Invoice) -> &'static str {
    if !matches!(qr_payload(invoice), Ok(Some(_))) {
        return "";
    }
    match invoice.language {
        Language::Czech => ", případně použijte QR kód na faktuře",
        Language::English => ", or scan the QR code on the invoice",
    }
}

/// [`reminder_for`] an invoice nothing was paid on yet.
pub fn reminder_text(invoice: &Invoice) -> Option<EmailText> {
    reminder_for(invoice, invoice.totals.total)
}

/// A polite payment reminder (upomínka) for an issued invoice that is past
/// its due date, in the invoice language. It asks for `outstanding`; if that is
/// not the whole total, it says that a part was paid and leaves out the QR
/// code, which carries the total. Returns `None` for a draft.
/// There is no statutory wording for a reminder; this is a plain request
/// with the payment details [no source — common convention].
pub fn reminder_for(invoice: &Invoice, outstanding: Amount) -> Option<EmailText> {
    let number = invoice.number.as_deref()?;
    let due = invoice.payment_due()?;
    let supplier = invoice.supplier.as_ref()?;
    let lang = invoice.language;
    let amount = format::money(outstanding, invoice.currency, lang).replace('\u{a0}', " ");
    let due = format::date(due, lang);
    let vs = invoice.variable_symbol.as_deref().unwrap_or("");
    let part_paid = outstanding != invoice.totals.total;
    let qr = if part_paid { "" } else { qr_clause(invoice) };
    let account = format!(
        "{}/{}",
        supplier.bank_account.account_number, supplier.bank_account.bank_code
    );
    let (subject, body) = match lang {
        Language::Czech => {
            let state = if part_paid {
                format!(
                    "dovoluji si připomenout fakturu č. {number} se splatností {due}, \
                     ze které zatím evidujeme jen částečnou úhradu. Zbývá uhradit {amount}."
                )
            } else {
                format!(
                    "dovoluji si připomenout fakturu č. {number} na částku {amount} \
                     se splatností {due}, kterou zatím neevidujeme jako uhrazenou."
                )
            };
            (
                format!("Připomenutí platby: faktura {number}"),
                format!(
                    "Dobrý den,\n\n\
                     {state}\n\
                     Platbu prosím pošlete na účet {account} s variabilním symbolem {vs}{qr}.\n\n\
                     Pokud jste už platbu odeslali, děkuji a tuto zprávu prosím berte jako bezpředmětnou.\n\n\
                     S pozdravem\n{name}\n",
                    name = supplier.name
                ),
            )
        }
        Language::English => {
            let state = if part_paid {
                format!(
                    "this is a friendly reminder that invoice {number}, due on {due}, \
                     has been paid only in part. The amount still to be paid is {amount}."
                )
            } else {
                format!(
                    "this is a friendly reminder that invoice {number} for {amount}, \
                     due on {due}, has not been paid yet."
                )
            };
            (
                format!("Payment reminder: invoice {number}"),
                format!(
                    "Hello,\n\n\
                     {state}\n\
                     Please pay to account {account} with variable symbol {vs}{qr}.\n\n\
                     If you have already sent the payment, thank you, and please disregard this message.\n\n\
                     Best regards\n{name}\n",
                    name = supplier.name
                ),
            )
        }
    };
    Some(EmailText { subject, body })
}

/// The invoice's e-mail note as its own paragraph, or nothing. Line endings
/// are normalised so a note typed on Windows does not mix `\r\n` into the
/// body.
fn email_note_block(note: &str) -> String {
    let note = note.replace("\r\n", "\n").replace('\r', "\n");
    let note = note.trim();
    if note.is_empty() {
        String::new()
    } else {
        format!("{note}\n\n")
    }
}

/// Builds the e-mail in the invoice language. Returns `None` for a draft
/// (no number, due date or supplier yet).
pub fn email_text(invoice: &Invoice) -> Option<EmailText> {
    let number = invoice.number.as_deref()?;
    let due = invoice.due_date?;
    let supplier = invoice.supplier.as_ref()?;
    let lang = invoice.language;
    let amount = format::money(invoice.totals.total, invoice.currency, lang).replace('\u{a0}', " ");
    let due = format::date(due, lang);
    let vs = invoice.variable_symbol.as_deref().unwrap_or("");
    let qr = qr_clause(invoice);
    let account = format!(
        "{}/{}",
        supplier.bank_account.account_number, supplier.bank_account.bank_code
    );

    let extra = email_note_block(&invoice.email_note);
    let body = match lang {
        Language::Czech => format!(
            "Dobrý den,\n\n\
             v příloze posílám fakturu č. {number} na částku {amount} se splatností {due}.\n\
             Platbu prosím pošlete na účet {account} s variabilním symbolem {vs}{qr}.\n\n\
             {extra}Děkuji a přeji hezký den\n{name}\n",
            name = supplier.name
        ),
        Language::English => format!(
            "Hello,\n\n\
             please find attached invoice {number} for {amount}, due on {due}.\n\
             Please pay to account {account} with variable symbol {vs}{qr}.\n\n\
             {extra}Thank you and best regards\n{name}\n",
            name = supplier.name
        ),
    };
    Some(EmailText {
        subject: payment_message(lang, number),
        body,
    })
}
