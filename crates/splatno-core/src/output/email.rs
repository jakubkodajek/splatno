//! Ready-to-copy e-mail text for an issued invoice (F8).

use serde::Serialize;

use crate::domain::invoice::Invoice;
use crate::domain::language::Language;
use crate::output::format;
use crate::output::pdf::payment_message;

/// Subject and plain-text body. The user pastes them into their mail client
/// and attaches the PDF.
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub struct EmailText {
    pub subject: String,
    pub body: String,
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
    let account = format!(
        "{}/{}",
        supplier.bank_account.account_number, supplier.bank_account.bank_code
    );

    let body = match lang {
        Language::Czech => format!(
            "Dobrý den,\n\n\
             v příloze posílám fakturu č. {number} na částku {amount} se splatností {due}.\n\
             Platbu prosím pošlete na účet {account} s variabilním symbolem {vs}, \
             případně použijte QR kód na faktuře.\n\n\
             Děkuji a přeji hezký den\n{name}\n",
            name = supplier.name
        ),
        Language::English => format!(
            "Hello,\n\n\
             please find attached invoice {number} for {amount}, due on {due}.\n\
             Please pay to account {account} with variable symbol {vs}, \
             or scan the QR code on the invoice.\n\n\
             Thank you and best regards\n{name}\n",
            name = supplier.name
        ),
    };
    Some(EmailText {
        subject: payment_message(lang, number),
        body,
    })
}
