//! The start-up notification about invoices to act on.
//!
//! It fires from Rust before (or without) the window being looked at, so its
//! short Czech text lives here rather than in the frontend catalog
//! (`src/lib/i18n/cs.ts`), which holds every other UI string.

use splatno_core::db::overview::OverdueInvoice;
use splatno_core::domain::language::Language;
use splatno_core::output::format;
use splatno_core::service::overview::PaymentAlerts;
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
    let title = match (alerts.overdue.len(), alerts.due_soon.len()) {
        (0, 0) => return None,
        (0, n) => format!("Splatné dnes nebo zítra: {n}"),
        (n, 0) => format!("Faktury po splatnosti: {n}"),
        (n, m) => format!("Po splatnosti: {n}, splatné brzy: {m}"),
    };
    let body = alerts
        .overdue
        .iter()
        .chain(&alerts.due_soon)
        .take(3)
        .map(line)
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
}
