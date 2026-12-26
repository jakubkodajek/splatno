//! The start-up notification about invoices to act on.
//!
//! It fires from Rust before (or without) the window being looked at, so its
//! short Czech text lives here rather than in the frontend catalog
//! (`src/lib/i18n/cs.ts`), which holds every other UI string.

use splatno_core::db::overview::OverdueInvoice;
use splatno_core::domain::language::Language;
use splatno_core::output::format;
use splatno_core::service::overview::{PaymentAlerts, SendDeadline};
use tauri::AppHandle;
use tauri_plugin_notification::NotificationExt;

/// Shows one system notification when something is overdue or due today or
/// tomorrow; nothing otherwise. A refused notification (the user turned
/// them off) is only logged.
pub fn payment_alerts(app: &AppHandle, alerts: &PaymentAlerts) {
    let Some((title, body)) = text(alerts) else {
        return;
    };
    if let Err(error) = app.notification().builder().title(title).body(body).show() {
        eprintln!("splatno: notification not shown: {error}");
    }
}

fn text(alerts: &PaymentAlerts) -> Option<(String, String)> {
    let line = |inv: &OverdueInvoice| {
        format!(
            "{} {}, {}",
            inv.number,
            inv.customer_name,
            format::money(inv.total, inv.currency, Language::Czech)
        )
    };
    let deadline = |d: &SendDeadline| {
        format!(
            "{}: faktura za {}/{} do {}",
            d.contact_name,
            d.month,
            d.year,
            format::date(d.deadline, Language::Czech)
        )
    };
    let title = match (
        alerts.overdue.len(),
        alerts.due_soon.len(),
        alerts.send_deadlines.len(),
    ) {
        (0, 0, 0) => return None,
        (0, 0, n) => format!("Faktury k odeslání: {n}"),
        (0, n, _) => format!("Splatné dnes nebo zítra: {n}"),
        (n, 0, _) => format!("Faktury po splatnosti: {n}"),
        (n, m, _) => format!("Po splatnosti: {n}, splatné brzy: {m}"),
    };
    let payments = alerts.overdue.len() + alerts.due_soon.len();
    let title = match alerts.send_deadlines.len() {
        n if n > 0 && payments > 0 => format!("{title}, k odeslání: {n}"),
        _ => title,
    };
    // Keep one of the three lines for an invoice still to be sent, so many
    // payment alerts cannot hide it.
    let payment_lines = if alerts.send_deadlines.is_empty() {
        3
    } else {
        2
    };
    let body = alerts
        .overdue
        .iter()
        .chain(&alerts.due_soon)
        .map(line)
        .take(payment_lines)
        .chain(alerts.send_deadlines.iter().map(deadline))
        .take(3)
        .collect::<Vec<_>>()
        .join("\n");
    Some((title, body))
}

#[cfg(test)]
mod tests {
    use super::*;
    use chrono::NaiveDate;
    use splatno_core::money::{Amount, Currency};
    use uuid::Uuid;

    fn invoice(number: &str) -> OverdueInvoice {
        OverdueInvoice {
            id: Uuid::nil(),
            number: number.into(),
            customer_name: "Odběratel s.r.o.".into(),
            due_date: NaiveDate::from_ymd_opt(2026, 11, 1).unwrap_or_default(),
            total: Amount::from_minor(15_200_000),
            currency: Currency::Czk,
        }
    }

    fn alerts(overdue: Vec<OverdueInvoice>, due_soon: Vec<OverdueInvoice>) -> PaymentAlerts {
        PaymentAlerts {
            today: NaiveDate::from_ymd_opt(2026, 11, 2).unwrap_or_default(),
            overdue,
            due_soon,
            send_deadlines: Vec::new(),
        }
    }

    #[test]
    fn nothing_to_say_means_no_notification() {
        assert!(text(&alerts(vec![], vec![])).is_none());
    }

    #[test]
    fn overdue_and_due_soon_are_counted_and_listed() {
        let (title, body) = text(&alerts(
            vec![invoice("20260003")],
            vec![invoice("20260004")],
        ))
        .unwrap_or_default();
        assert_eq!(title, "Po splatnosti: 1, splatné brzy: 1");
        assert!(body.contains("20260003 Odběratel s.r.o."), "{body}");
        assert!(body.contains("20260004"), "{body}");
    }

    #[test]
    fn invoices_to_send_get_their_own_title() {
        let mut only_deadlines = alerts(vec![], vec![]);
        only_deadlines.send_deadlines.push(SendDeadline {
            contact_id: 1,
            contact_name: "Odběratel s.r.o.".into(),
            year: 2026,
            month: 12,
            deadline: NaiveDate::from_ymd_opt(2027, 1, 5).unwrap_or_default(),
            state: splatno_core::service::overview::SendState::NotStarted,
            late: false,
        });
        let (title, body) = text(&only_deadlines).unwrap_or_default();
        assert_eq!(title, "Faktury k odeslání: 1");
        assert_eq!(body, "Odběratel s.r.o.: faktura za 12/2026 do 5. 1. 2027");
    }

    #[test]
    fn invoices_to_send_keep_a_line_among_many_payment_alerts() {
        let mut many = alerts(
            vec![
                invoice("20260001"),
                invoice("20260002"),
                invoice("20260003"),
            ],
            vec![],
        );
        many.send_deadlines.push(SendDeadline {
            contact_id: 1,
            contact_name: "Odběratel s.r.o.".into(),
            year: 2026,
            month: 12,
            deadline: NaiveDate::from_ymd_opt(2027, 1, 5).unwrap_or_default(),
            state: splatno_core::service::overview::SendState::NotStarted,
            late: false,
        });
        let (title, body) = text(&many).unwrap_or_default();
        assert_eq!(title, "Faktury po splatnosti: 3, k odeslání: 1");
        assert_eq!(body.lines().count(), 3);
        assert!(body.ends_with("faktura za 12/2026 do 5. 1. 2027"), "{body}");
    }
}
