//! The start-up notifications about invoices to act on and about tax and
//! insurance deadlines in the next days.
//!
//! It fires from Rust before (or without) the window being looked at, so its
//! short Czech text lives here rather than in the frontend catalog
//! (`src/lib/i18n/cs.ts`), which holds every other UI string.

use splatno_core::db::overview::OverdueInvoice;
use splatno_core::domain::language::Language;
use splatno_core::domain::obligations::deadlines::{Deadline, DeadlineKind};
use splatno_core::money::Currency;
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

/// Shows one system notification when a tax or insurance deadline falls in
/// the next days (`service::obligations::ALERT_HORIZON_DAYS`); nothing
/// otherwise.
pub fn obligation_alerts(app: &AppHandle, deadlines: &[Deadline]) {
    let Some((title, body)) = obligation_text(deadlines) else {
        return;
    };
    if let Err(error) = app.notification().builder().title(title).body(body).show() {
        eprintln!("splatno: notification not shown: {error}");
    }
}

/// Short Czech name of a deadline. The same words as `obligations.kind` in
/// the frontend catalog (`src/lib/i18n/cs.ts`), so the notification and the
/// Hlídač screen name a deadline identically; change both together.
fn kind_name(kind: DeadlineKind) -> &'static str {
    match kind {
        DeadlineKind::SocialAdvance => "Záloha na sociální pojištění",
        DeadlineKind::HealthAdvance => "Záloha na zdravotní pojištění",
        DeadlineKind::TaxReturn => "Daňové přiznání a úhrada daně (základní lhůta)",
        DeadlineKind::TaxReturnElectronic => "Daňové přiznání a úhrada daně (elektronicky)",
        DeadlineKind::SocialOverviewBasic => "Přehled pro ČSSZ (přiznání podáno do 1. 4.)",
        DeadlineKind::HealthOverviewBasic => {
            "Přehled pro zdravotní pojišťovnu (přiznání podáno do 1. 4.)"
        }
        DeadlineKind::SocialOverview => "Přehled pro ČSSZ (přiznání podáno elektronicky po 1. 4.)",
        DeadlineKind::HealthOverview => {
            "Přehled pro zdravotní pojišťovnu (přiznání podáno elektronicky po 1. 4.)"
        }
        DeadlineKind::IncomeTaxAdvance => "Záloha na daň z příjmů",
        DeadlineKind::FlatTaxAdvance => "Paušální daň",
        DeadlineKind::FlatTaxRegistration => "Vstup do paušální daně nebo změna pásma",
    }
}

/// How many deadlines a notification lists by name.
const LISTED: usize = 3;

/// "a 1 další", "a 3 další", "a 5 dalších": the Czech plural of the
/// adjective after a number (1, 2 to 4, 5 and more).
fn more_line(n: usize) -> String {
    let word = if n <= 4 { "další" } else { "dalších" };
    format!("a {n} {word}")
}

fn obligation_text(deadlines: &[Deadline]) -> Option<(String, String)> {
    if deadlines.is_empty() {
        return None;
    }
    let line = |d: &Deadline| {
        let period = match d.period.month {
            Some(month) => format!("{month}/{}", d.period.year),
            None => d.period.year.to_string(),
        };
        let amount = d
            .amount
            .map(|a| format!(", {}", format::money(a, Currency::Czk, Language::Czech)))
            .unwrap_or_default();
        format!(
            "{}: {} za {period}{amount}",
            format::date(d.date, Language::Czech),
            kind_name(d.kind)
        )
    };
    let title = format!("Odvody a daně v příštích dnech: {}", deadlines.len());
    let mut lines: Vec<String> = deadlines.iter().take(LISTED).map(line).collect();
    let rest = deadlines.len().saturating_sub(LISTED);
    if rest > 0 {
        lines.push(more_line(rest));
    }
    Some((title, lines.join("\n")))
}

fn text(alerts: &PaymentAlerts) -> Option<(String, String)> {
    let line = |inv: &OverdueInvoice| {
        format!(
            "{} {}, {}",
            inv.number,
            inv.customer_name,
            format::money(inv.outstanding, inv.currency, Language::Czech)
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
    use splatno_core::domain::obligations::deadlines::Period;
    use splatno_core::money::{Amount, Currency};
    use uuid::Uuid;

    fn invoice(number: &str) -> OverdueInvoice {
        OverdueInvoice {
            id: Uuid::nil(),
            number: number.into(),
            customer_name: "Odběratel s.r.o.".into(),
            due_date: NaiveDate::from_ymd_opt(2026, 11, 1).unwrap_or_default(),
            total: Amount::from_minor(15_200_000),
            outstanding: Amount::from_minor(15_200_000),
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

    /// After a part payment the notification names what is still owed.
    #[test]
    fn a_partly_paid_invoice_is_listed_with_the_rest() {
        let mut partly_paid = invoice("20260003");
        partly_paid.outstanding = Amount::from_minor(350_000);
        let (_, body) = text(&alerts(vec![partly_paid], vec![])).unwrap_or_default();
        assert_eq!(
            body.replace('\u{a0}', " "),
            "20260003 Odběratel s.r.o., 3 500,00 Kč"
        );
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

    #[test]
    fn no_deadline_means_no_obligation_notification() {
        assert!(obligation_text(&[]).is_none());
    }

    #[test]
    fn obligation_deadlines_are_counted_and_listed() {
        let day = |d| NaiveDate::from_ymd_opt(2027, 1, d).unwrap_or_default();
        let deadlines = [Deadline {
            kind: DeadlineKind::HealthAdvance,
            date: day(8),
            statutory_date: day(8),
            period: Period {
                year: 2026,
                month: Some(12),
            },
            amount: Some(Amount::from_minor(330_600)),
        }];
        let (title, body) = obligation_text(&deadlines).unwrap_or_default();
        assert_eq!(title, "Odvody a daně v příštích dnech: 1");
        assert!(
            body.contains("Záloha na zdravotní pojištění za 12/2026"),
            "{body}"
        );
        assert!(body.contains("Kč"), "{body}");
        assert!(!body.contains("další"), "{body}");
    }

    fn deadlines(n: u32) -> Vec<Deadline> {
        (1..=n)
            .map(|d| {
                let day = NaiveDate::from_ymd_opt(2027, 1, d).unwrap_or_default();
                Deadline {
                    kind: DeadlineKind::SocialAdvance,
                    date: day,
                    statutory_date: day,
                    period: Period {
                        year: 2026,
                        month: Some(12),
                    },
                    amount: None,
                }
            })
            .collect()
    }

    #[test]
    fn deadlines_beyond_the_listed_ones_are_counted_in_czech() {
        let last_line = |n| {
            let (_, body) = obligation_text(&deadlines(n)).unwrap_or_default();
            body.lines().last().unwrap_or_default().to_owned()
        };
        assert!(!last_line(3).starts_with("a "));
        assert_eq!(last_line(4), "a 1 další");
        assert_eq!(last_line(5), "a 2 další");
        assert_eq!(last_line(7), "a 4 další");
        assert_eq!(last_line(8), "a 5 dalších");
        let (_, body) = obligation_text(&deadlines(8)).unwrap_or_default();
        assert_eq!(body.lines().count(), 4);
    }

    #[test]
    fn deadline_names_match_the_frontend_catalog() {
        let catalog = include_str!("../../src/lib/i18n/cs.ts");
        for kind in DeadlineKind::ALL.iter() {
            let entry = format!("{}: \"{}\",", kind.as_str(), kind_name(*kind));
            assert!(catalog.contains(&entry), "cs.ts lacks `{entry}`");
        }
    }
}
