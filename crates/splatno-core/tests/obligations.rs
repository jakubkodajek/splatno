//! Obligations watchdog: the acceptance criteria of the
//! `obligations-watchdog` plan (numbers in the test names), against the
//! domain rules and through the service on a real file.

mod common;

use common::*;
use rust_decimal_macros::dec;
use splatno_core::db;
use splatno_core::domain::actor::Actor;
use splatno_core::domain::invoice::DraftInput;
use splatno_core::domain::obligations::calc::{YearEstimate, estimate};
use splatno_core::domain::obligations::deadlines::{Deadline, DeadlineKind, upcoming};
use splatno_core::domain::obligations::params::{YearParams, params_for};
use splatno_core::domain::obligations::{Activity, ObligationSettings, TaxRegime};
use splatno_core::domain::profile::ExpenseRate;
use splatno_core::money::Amount;
use splatno_core::service;

fn czk(crowns: i64) -> Amount {
    Amount::from_minor(crowns * 100)
}

fn main_activity() -> ObligationSettings {
    ObligationSettings::default()
}

fn secondary() -> ObligationSettings {
    ObligationSettings {
        activity: Activity::Secondary,
        ..ObligationSettings::default()
    }
}

fn run(settings: &ObligationSettings, income: i64, year: i32) -> YearEstimate {
    estimate(
        settings,
        ExpenseRate::Rate60,
        czk(income),
        year,
        params_for(year).params,
    )
    .expect("estimate")
}

#[test]
fn ac1_main_2027_income_1_200_000() {
    let e = run(&main_activity(), 1_200_000, 2027);
    assert_eq!(e.expenses, czk(720_000));
    assert_eq!(e.tax_base, czk(480_000));
    assert_eq!(e.income_tax.tax_before_credits, czk(72_000));
    assert_eq!(e.income_tax.credits, czk(30_840));
    assert_eq!(e.income_tax.tax, czk(41_160));
    assert_eq!(e.social.base, czk(264_000));
    assert!(!e.social.minimum_applied);
    assert_eq!(e.social.insurance, czk(77_088));
    assert_eq!(e.health.minimum_base, Amount::from_minor(30_997_800));
    assert!(e.health.minimum_applied);
    assert_eq!(e.health.insurance, czk(41_848));
    assert_eq!(e.total, czk(41_160 + 77_088 + 41_848));
    // 160 096 / 1 200 000 = 13.34 %.
    assert_eq!(e.set_aside_share, dec!(13.3));
    // Next advances: 77 088 / 12 = 6 424; health stays at the minimum.
    assert_eq!(e.social.next_advance, czk(6_424));
    assert_eq!(e.health.next_advance, czk(3_488));
}

#[test]
fn ac2_main_2027_without_income_pays_the_minimums() {
    let e = run(&main_activity(), 0, 2027);
    assert_eq!(e.social.minimum_base, czk(12 * 18_083));
    assert!(e.social.minimum_applied);
    assert_eq!(e.social.insurance, czk(63_363));
    assert_eq!(e.health.insurance, czk(41_848));
    assert_eq!(e.income_tax.tax, Amount::ZERO);
    assert_eq!(e.set_aside_share, dec!(0));
}

#[test]
fn ac3_secondary_below_decisive_amount_without_health_minimum() {
    let settings = ObligationSettings {
        health_minimum: false,
        ..secondary()
    };
    let e = run(&settings, 300_000, 2027);
    assert_eq!(e.tax_base, czk(120_000));
    assert_eq!(e.social.decisive_amount, Some(czk(123_991)));
    assert!(e.social.below_decisive_amount);
    assert_eq!(e.social.insurance, Amount::ZERO);
    assert_eq!(e.social.next_advance, Amount::ZERO);
    assert_eq!(e.health.base, czk(60_000));
    assert_eq!(e.health.insurance, czk(8_100));
    assert_eq!(e.health.next_advance, Amount::ZERO);
    assert_eq!(e.income_tax.tax_before_credits, czk(18_000));
    assert_eq!(e.income_tax.tax, Amount::ZERO);
}

#[test]
fn ac4_secondary_above_decisive_amount() {
    let e = run(&secondary(), 400_000, 2027);
    assert_eq!(e.tax_base, czk(160_000));
    assert!(!e.social.below_decisive_amount);
    assert_eq!(e.social.minimum_base, czk(68_196));
    assert_eq!(e.social.base, czk(88_000));
    assert_eq!(e.social.insurance, czk(25_696));
}

#[test]
fn ac5_student_credit_only_from_2027() {
    let student = ObligationSettings {
        student: true,
        ..main_activity()
    };
    let with = run(&student, 1_200_000, 2027);
    let without = run(&main_activity(), 1_200_000, 2027);
    assert_eq!(with.income_tax.credits, czk(30_840 + 4_020));
    assert_eq!(with.income_tax.tax, without.income_tax.tax - czk(4_020));
    let in_2026 = run(&student, 1_200_000, 2026);
    assert_eq!(in_2026.income_tax.credits, czk(30_840));
}

#[test]
fn ac6_2026_main_minimum_is_the_lowered_base_all_year() {
    let e = run(&main_activity(), 0, 2026);
    // CSSZ-P26, row 27; only the advances changed in July.
    assert_eq!(e.social.minimum_base, czk(12 * 17_139));
    assert_eq!(e.social.base, czk(205_668));
    // 29.2 % of 205 668 = 60 055.06, rounded up.
    assert_eq!(e.social.insurance, czk(60_056));
}

#[test]
fn ac7_expense_cap() {
    let e = run(&main_activity(), 2_500_000, 2027);
    assert_eq!(e.expenses, czk(1_200_000));
    assert_eq!(e.tax_base, czk(1_300_000));
    assert_eq!(e.trackers.expense_cap_income, czk(2_000_000));
}

#[test]
fn ac8_higher_rate_only_on_the_excess() {
    // Income 3 200 000 at 60 %: capped expenses, tax base 2 000 000.
    let e = run(&main_activity(), 3_200_000, 2027);
    assert_eq!(e.income_tax.base_rounded, czk(2_000_000));
    // 15 % x 1 859 868 + 23 % x 140 132 = 278 980.20 + 32 230.36.
    assert_eq!(e.income_tax.tax_before_credits, czk(311_211));
    // Just below the threshold everything is 15 %.
    let at = estimate(
        &main_activity(),
        ExpenseRate::Rate60,
        czk(3_059_800),
        2027,
        params_for(2027).params,
    )
    .expect("estimate");
    assert_eq!(at.income_tax.base_rounded, czk(1_859_800));
    assert_eq!(at.income_tax.tax_before_credits, czk(278_970));
}

#[test]
fn ac9_unknown_year_falls_back_to_2027() {
    let lookup = params_for(2028);
    assert!(lookup.estimated);
    assert_eq!(lookup.params.year, 2027);
    let e = run(&main_activity(), 1_200_000, 2028);
    assert_eq!(e.social.insurance, czk(77_088));
}

fn find(list: &[Deadline], kind: DeadlineKind) -> Option<Deadline> {
    list.iter().copied().find(|d| d.kind == kind)
}

#[test]
fn ac10_deadlines_shift_in_2027() {
    let settings = main_activity();
    let around_may = upcoming(&settings, date(2027, 4, 20), 30);
    let electronic = find(&around_may, DeadlineKind::TaxReturnElectronic).expect("return");
    assert_eq!(electronic.statutory_date, date(2027, 5, 1));
    assert_eq!(electronic.date, date(2027, 5, 3));
    let health = around_may
        .iter()
        .find(|d| d.kind == DeadlineKind::HealthAdvance && d.period.month == Some(4))
        .expect("april health advance");
    assert_eq!(health.statutory_date, date(2027, 5, 8));
    assert_eq!(health.date, date(2027, 5, 10));

    let january = upcoming(&settings, date(2027, 1, 1), 15);
    let registration = find(&january, DeadlineKind::FlatTaxRegistration).expect("registration");
    assert_eq!(registration.date, date(2027, 1, 11));

    let june = upcoming(&settings, date(2027, 5, 20), 30);
    for kind in [DeadlineKind::SocialOverview, DeadlineKind::HealthOverview] {
        let overview = find(&june, kind).expect("overview");
        assert_eq!(overview.date, date(2027, 6, 3));
        assert_eq!(overview.period.year, 2026);
    }
}

#[test]
fn ac10_flat_tax_deadlines() {
    let settings = ObligationSettings {
        tax_regime: TaxRegime::FlatTax,
        flat_tax_band: 1,
        ..main_activity()
    };
    let list = upcoming(&settings, date(2027, 3, 1), 60);
    let kinds: Vec<_> = list.iter().map(|d| (d.kind, d.date, d.amount)).collect();
    assert_eq!(
        kinds,
        [
            (
                DeadlineKind::FlatTaxAdvance,
                date(2027, 3, 22),
                Some(czk(9_661))
            ),
            (
                DeadlineKind::FlatTaxAdvance,
                date(2027, 4, 20),
                Some(czk(9_661))
            ),
        ]
    );
}

// --- Through the service ---------------------------------------------------

#[test]
fn ac11_settings_saved_by_gui_and_cli_and_audited() {
    let (mut db, _) = ready_db();
    assert_eq!(
        service::settings::obligation_settings(&db).expect("read"),
        ObligationSettings::default()
    );
    let settings = ObligationSettings {
        activity: Activity::Secondary,
        health_minimum: false,
        tax_regime: TaxRegime::FlatTax,
        flat_tax_band: 2,
        student: true,
        started_on: Some(date(2025, 3, 1)),
        reduced_start: true,
        social_advance: Some(czk(1_660)),
        health_advance: Some(Amount::from_minor(348_850)),
        last_tax: Some(czk(41_160)),
    };
    let saved = service::settings::save_obligation_settings(&mut db, Actor::Gui, settings.clone())
        .expect("gui saves");
    assert_eq!(saved, settings);
    assert_eq!(
        service::settings::obligation_settings(&db).expect("read"),
        settings
    );
    let cli = ObligationSettings {
        last_tax: None,
        ..settings.clone()
    };
    service::settings::save_obligation_settings(&mut db, Actor::Cli, cli.clone())
        .expect("cli saves");
    assert_eq!(
        service::settings::obligation_settings(&db).expect("read"),
        cli
    );
    let audit = db::audit::for_entity(db.conn(), "obligation_settings", "1").expect("audit");
    assert_eq!(audit.len(), 2);
    assert_eq!(audit[0].actor, Actor::Gui);
    assert_eq!(audit[1].actor, Actor::Cli);
    assert_eq!(audit[1].action, "save");
}

#[test]
fn ac11_settings_refused_for_mcp() {
    let (mut db, _) = ready_db();
    let err = service::settings::save_obligation_settings(
        &mut db,
        Actor::Mcp,
        ObligationSettings::default(),
    )
    .expect_err("mcp refused");
    assert_eq!(err.code(), "gui_only");
    let audit = db::audit::for_entity(db.conn(), "obligation_settings", "1").expect("audit");
    assert!(audit.is_empty());
}

#[test]
fn ac11_invalid_settings_are_refused_with_codes() {
    let (mut db, _) = ready_db();
    let err = service::settings::save_obligation_settings(
        &mut db,
        Actor::Gui,
        ObligationSettings {
            flat_tax_band: 4,
            social_advance: Some(Amount::from_minor(-100)),
            ..ObligationSettings::default()
        },
    )
    .expect_err("invalid");
    assert_eq!(err.code(), "validation_failed");
    let fields: Vec<_> = err.issues().iter().map(|i| i.field).collect();
    assert_eq!(fields, ["flat_tax_band", "social_advance"]);
}

/// The report counts money received in the year and uses the profile's
/// expense rate (AC 1 through the service).
#[test]
fn report_uses_paid_income_of_the_year() {
    let (mut db, customer) = ready_db();
    let issued_on = date(2027, 1, 4);
    let input = DraftInput {
        contact_id: Some(customer.id),
        lines: vec![line("Vývoj", dec!(1), "1200000")],
        ..DraftInput::default()
    };
    let draft =
        service::invoices::create_draft(&mut db, Actor::Gui, input, issued_on).expect("draft");
    service::issuing::issue_invoice(&mut db, Actor::Gui, draft.id, issued_on).expect("issue");
    service::invoices::mark_paid(
        &mut db,
        Actor::Gui,
        draft.id,
        date(2027, 1, 20),
        date(2027, 1, 20),
    )
    .expect("paid");
    // An unpaid invoice does not count.
    let unpaid = demo_draft(&mut db, Actor::Gui, &customer);
    service::issuing::issue_invoice(&mut db, Actor::Gui, unpaid.id, issued_on).expect("issue");

    let today = date(2027, 4, 20);
    let report = service::obligations::obligations(&mut db, today, 2027).expect("report");
    assert_eq!(report.year, 2027);
    assert_eq!(report.income, czk(1_200_000));
    assert_eq!(report.expense_rate, ExpenseRate::Rate60);
    assert!(!report.params_estimated);
    assert_eq!(report.estimate.income_tax.tax, czk(41_160));
    assert_eq!(report.estimate.social.insurance, czk(77_088));
    assert_eq!(report.estimate.health.insurance, czk(41_848));
    assert_eq!(report.vat.year, 2027);
    assert!(report.deadlines.iter().all(|d| d.date >= today));
    assert!(find(&report.deadlines, DeadlineKind::TaxReturnElectronic).is_some());
    let comparison = report
        .estimate
        .flat_tax_comparison
        .clone()
        .expect("comparison");
    assert_eq!(comparison.lowest_band, Some(1));

    // The previous year saw no income; 2028 is estimated.
    let previous = service::obligations::obligations(&mut db, today, 2026).expect("2026");
    assert_eq!(previous.income, Amount::ZERO);
    let later = service::obligations::obligations(&mut db, today, 2028).expect("2028");
    assert!(later.params_estimated);
    assert_eq!(later.params_year, 2027);

    // The report is JSON for the front ends, with codes for the enums.
    let json = serde_json::to_value(&report).expect("json");
    assert_eq!(json["settings"]["activity"], "main");
    assert_eq!(json["settings"]["tax_regime"], "standard");
    assert!(json["deadlines"][0]["kind"].is_string());
}

#[test]
fn alerts_cover_the_next_seven_days() {
    let (mut db, _) = ready_db();
    save_settings(&mut db, main_activity());
    let alerts = service::obligations::obligation_alerts(&db, date(2027, 5, 1)).expect("alerts");
    let kinds: Vec<_> = alerts.iter().map(|d| (d.kind, d.date)).collect();
    assert_eq!(
        kinds,
        [
            (DeadlineKind::TaxReturnElectronic, date(2027, 5, 3)),
            (DeadlineKind::SocialOverviewBasic, date(2027, 5, 3)),
            (DeadlineKind::HealthOverviewBasic, date(2027, 5, 3)),
        ]
    );
    // Without the health minimum and in the flat-tax regime the list changes.
    service::settings::save_obligation_settings(
        &mut db,
        Actor::Gui,
        ObligationSettings {
            tax_regime: TaxRegime::FlatTax,
            ..ObligationSettings::default()
        },
    )
    .expect("save");
    let alerts = service::obligations::obligation_alerts(&db, date(2027, 3, 16)).expect("alerts");
    let kinds: Vec<_> = alerts.iter().map(|d| (d.kind, d.date)).collect();
    assert_eq!(kinds, [(DeadlineKind::FlatTaxAdvance, date(2027, 3, 22))]);
}

#[test]
fn nothing_is_due_before_the_business_starts() {
    let settings = ObligationSettings {
        started_on: Some(date(2027, 7, 1)),
        ..main_activity()
    };
    let list = upcoming(&settings, date(2027, 4, 20), 60);
    assert!(list.is_empty(), "{list:?}");
    let e = run(&settings, 0, 2027);
    assert_eq!(e.active_months, 6);
}

/// A saved advance below a later year's minimum is shown as that minimum:
/// on 2027-01-25 advances saved in 2026 (5 005 / 3 306) are too low.
#[test]
fn saved_advances_below_the_new_minimum_show_the_minimum() {
    let settings = ObligationSettings {
        social_advance: Some(czk(5_005)),
        health_advance: Some(czk(3_306)),
        ..main_activity()
    };
    let list = upcoming(&settings, date(2027, 1, 25), 20);
    let social = find(&list, DeadlineKind::SocialAdvance).expect("social");
    assert_eq!(social.date, date(2027, 1, 31));
    assert_eq!(social.amount, Some(czk(5_281)));
    let health = find(&list, DeadlineKind::HealthAdvance).expect("health");
    assert_eq!(health.date, date(2027, 2, 8));
    assert_eq!(health.amount, Some(czk(3_488)));
}

#[test]
fn saved_advances_above_the_minimum_are_kept() {
    let settings = ObligationSettings {
        social_advance: Some(czk(7_000)),
        health_advance: Some(czk(4_000)),
        ..main_activity()
    };
    let list = upcoming(&settings, date(2027, 1, 25), 20);
    let social = find(&list, DeadlineKind::SocialAdvance).expect("social");
    assert_eq!(social.amount, Some(czk(7_000)));
    let health = find(&list, DeadlineKind::HealthAdvance).expect("health");
    assert_eq!(health.amount, Some(czk(4_000)));
}

#[test]
fn saved_advance_below_the_reduced_minimum_shows_the_reduced_minimum() {
    let settings = ObligationSettings {
        started_on: Some(date(2026, 1, 1)),
        reduced_start: true,
        social_advance: Some(czk(3_575)),
        ..main_activity()
    };
    let list = upcoming(&settings, date(2027, 1, 25), 10);
    let social = find(&list, DeadlineKind::SocialAdvance).expect("social");
    assert_eq!(social.amount, Some(czk(3_772)));
}

#[test]
fn secondary_saved_advance_is_at_least_the_secondary_minimum() {
    let settings = ObligationSettings {
        social_advance: Some(czk(1_574)),
        ..secondary()
    };
    let list = upcoming(&settings, date(2027, 1, 25), 10);
    let social = find(&list, DeadlineKind::SocialAdvance).expect("social");
    assert_eq!(social.amount, Some(czk(1_660)));
    // A saved zero means no social advances at all.
    let zero = ObligationSettings {
        social_advance: Some(Amount::ZERO),
        ..secondary()
    };
    let list = upcoming(&zero, date(2027, 1, 1), 365);
    assert!(
        find(&list, DeadlineKind::SocialAdvance).is_none(),
        "{list:?}"
    );
}

#[test]
fn no_insurance_before_the_business_year() {
    for settings in [
        ObligationSettings {
            started_on: Some(date(2028, 3, 1)),
            ..main_activity()
        },
        ObligationSettings {
            started_on: Some(date(2028, 3, 1)),
            ..secondary()
        },
    ] {
        let e = run(&settings, 0, 2027);
        assert_eq!(e.active_months, 0);
        assert_eq!(e.social.insurance, Amount::ZERO);
        assert_eq!(e.social.next_advance, Amount::ZERO);
        assert!(!e.social.below_decisive_amount);
        assert_eq!(e.health.insurance, Amount::ZERO);
        assert_eq!(e.health.next_advance, Amount::ZERO);
        assert_eq!(e.trackers.decisive_amount, Amount::ZERO);
        assert_eq!(e.total, Amount::ZERO);
        let comparison = e.flat_tax_comparison.expect("comparison");
        assert!(
            comparison
                .options
                .iter()
                .all(|o| o.yearly.is_none_or(|y| y == Amount::ZERO))
        );
    }
}

#[test]
fn income_tax_advances_before_the_start_are_not_due() {
    let settings = ObligationSettings {
        started_on: Some(date(2027, 7, 1)),
        last_tax: Some(czk(41_160)),
        ..main_activity()
    };
    let list = upcoming(&settings, date(2027, 1, 1), 365);
    let advances: Vec<_> = list
        .iter()
        .filter(|d| d.kind == DeadlineKind::IncomeTaxAdvance)
        .map(|d| d.date)
        .collect();
    assert_eq!(advances, [date(2027, 12, 15)]);
    assert!(list.iter().all(|d| d.statutory_date >= date(2027, 7, 1)));
}

#[test]
fn next_params_estimated_flags_a_borrowed_next_year() {
    assert!(!run(&main_activity(), 0, 2026).next_params_estimated);
    // 2028 is not in the table: the next advance uses 2027 minimums.
    let e = run(&main_activity(), 0, 2027);
    assert!(e.next_params_estimated);
    let json = serde_json::to_value(&e).expect("json");
    assert_eq!(json["next_params_estimated"], true);
}

#[test]
fn reduced_start_without_start_date_is_refused() {
    let (mut db, _) = ready_db();
    let err = service::settings::save_obligation_settings(
        &mut db,
        Actor::Gui,
        ObligationSettings {
            reduced_start: true,
            ..ObligationSettings::default()
        },
    )
    .expect_err("invalid");
    assert_eq!(err.code(), "validation_failed");
    let issues: Vec<_> = err
        .issues()
        .iter()
        .map(|i| (i.code.as_str(), i.field))
        .collect();
    assert_eq!(issues, [("required", "started_on")]);
}

fn save_settings(db: &mut splatno_core::Database, settings: ObligationSettings) {
    service::settings::save_obligation_settings(db, Actor::Gui, settings).expect("save");
}

/// A fresh database has no obligation settings: no notification may be
/// built on the defaults, but the report still lists the deadlines and
/// says the settings were never saved.
#[test]
fn no_alerts_until_settings_are_saved() {
    let (mut db, _) = ready_db();
    let today = date(2027, 5, 1);
    let alerts = service::obligations::obligation_alerts(&db, today).expect("alerts");
    assert!(alerts.is_empty(), "{alerts:?}");
    let report = service::obligations::obligations(&mut db, today, 2027).expect("report");
    assert!(!report.settings_saved);
    assert!(!report.deadlines.is_empty());

    save_settings(&mut db, main_activity());
    let report = service::obligations::obligations(&mut db, today, 2027).expect("report");
    assert!(report.settings_saved);
    assert!(
        !service::obligations::obligation_alerts(&db, today)
            .expect("alerts")
            .is_empty()
    );
}

/// The flat-tax registration deadline concerns everyone (it is the last day
/// to enter the regime), so the report lists it, but only a flat-tax payer
/// is alerted about it.
#[test]
fn flat_tax_registration_alerts_only_flat_tax_payers() {
    let (mut db, _) = ready_db();
    let today = date(2027, 1, 6);
    let registration = |list: &[Deadline]| find(list, DeadlineKind::FlatTaxRegistration).is_some();

    save_settings(&mut db, main_activity());
    let alerts = service::obligations::obligation_alerts(&db, today).expect("alerts");
    assert!(!registration(&alerts), "{alerts:?}");
    let report = service::obligations::obligations(&mut db, today, 2027).expect("report");
    assert!(registration(&report.deadlines));
    // The screen highlights every listed deadline in the alert window.
    assert!(registration(&report.due_soon));

    save_settings(
        &mut db,
        ObligationSettings {
            tax_regime: TaxRegime::FlatTax,
            ..main_activity()
        },
    );
    let alerts = service::obligations::obligation_alerts(&db, today).expect("alerts");
    assert!(registration(&alerts), "{alerts:?}");
}

#[test]
fn report_states_its_horizons() {
    let (mut db, _) = ready_db();
    let report =
        service::obligations::obligations(&mut db, date(2027, 5, 1), 2027).expect("report");
    assert_eq!(
        report.horizon_days,
        service::obligations::REPORT_HORIZON_DAYS
    );
    assert_eq!(report.alert_days, service::obligations::ALERT_HORIZON_DAYS);
    let json = serde_json::to_value(&report).expect("json");
    assert_eq!(json["horizon_days"], 120);
    assert_eq!(json["alert_days"], 7);
    assert_eq!(json["settings_saved"], false);
}

/// The credits are reported one by one, so the screen can say which were
/// counted and why the student credit was not.
#[test]
fn credits_are_reported_separately() {
    let student = ObligationSettings {
        student: true,
        ..main_activity()
    };
    let with = run(&student, 1_200_000, 2027);
    assert_eq!(with.income_tax.basic_credit, czk(30_840));
    assert_eq!(with.income_tax.student_credit, czk(4_020));
    assert!(with.income_tax.student_credit_available);

    let not_student = run(&main_activity(), 1_200_000, 2027);
    assert_eq!(not_student.income_tax.student_credit, Amount::ZERO);
    assert!(not_student.income_tax.student_credit_available);

    let in_2026 = run(&student, 1_200_000, 2026);
    assert_eq!(in_2026.income_tax.basic_credit, czk(30_840));
    assert_eq!(in_2026.income_tax.student_credit, Amount::ZERO);
    assert!(!in_2026.income_tax.student_credit_available);
}

/// CSSZ-P26 (row 27) and act 90/2026 Sb., Čl. II bod 5: the yearly minimum
/// of 2026 uses the lowered 17 139 for every month, also January to June.
#[test]
fn main_minimum_2026_uses_the_lowered_base_all_year() {
    let e = run(&main_activity(), 600_000, 2026);
    assert_eq!(e.social.base, czk(205_668));
    assert_eq!(e.social.insurance, czk(60_056));
    assert_eq!(e.social.next_advance, czk(5_281));
}

#[test]
fn main_minimum_2026_drops_17_139_per_inactive_month() {
    let settings = ObligationSettings {
        started_on: Some(date(2026, 3, 1)),
        ..main_activity()
    };
    let e = run(&settings, 600_000, 2026);
    assert_eq!(e.social.base, czk(171_390));
    assert_eq!(e.social.insurance, czk(50_046));
    assert_eq!(e.social.next_advance, czk(5_281));
}

#[test]
fn reduced_start_minimum_2026_is_146_904_a_year() {
    let settings = ObligationSettings {
        started_on: Some(date(2026, 1, 1)),
        reduced_start: true,
        ..main_activity()
    };
    let e = run(&settings, 0, 2026);
    assert_eq!(e.social.minimum_base, czk(146_904));
}

/// CSSZ-2027: a tax base of exactly 123 991 reaches the decisive amount, so
/// social insurance is due; one crown less and it is not.
#[test]
fn decisive_amount_2027_is_123_991() {
    let with_base = |tax_base: i64| {
        // At 80 % flat-rate expenses the tax base is a fifth of the income.
        estimate(
            &secondary(),
            ExpenseRate::Rate80,
            czk(tax_base * 5),
            2027,
            params_for(2027).params,
        )
        .expect("estimate")
    };
    assert_eq!(with_base(123_991).tax_base, czk(123_991));
    assert!(!with_base(123_991).social.below_decisive_amount);
    assert!(with_base(123_990).social.below_decisive_amount);
}

/// § 14 odst. 13 of act 589/1992 Sb.: 244 640 / 12 = 20 386.67 is rounded up
/// to 20 387 before the rate (5 953.004 -> 5 954).
#[test]
fn next_social_advance_rounds_the_monthly_base_up_first() {
    let e = run(&main_activity(), 1_112_000, 2027);
    assert_eq!(e.social.base, czk(244_640));
    assert_eq!(e.social.next_advance, czk(5_954));
}

/// § 5d of act 589/1992 Sb.: 55 % of 400 000.40 is 220 000.22.
#[test]
fn yearly_social_base_is_rounded_up_to_whole_crowns() {
    let e = run(&main_activity(), 1_000_001, 2027);
    assert_eq!(e.tax_base, Amount::from_minor(40_000_040));
    assert_eq!(e.social.base, czk(220_001));
}

#[test]
fn secondary_minimum_base_2026_is_whole_crowns() {
    let e = run(&secondary(), 295_000, 2026);
    // Tax base 118 000: above the decisive amount; 55 % is 64 900.
    assert_eq!(e.social.base, czk(64_900));
    assert_eq!(e.social.minimum_base, czk(12 * 5_387));
}

/// The next advances rest on the real share of the tax base raised to the
/// next year's minimum. A higher minimum of the old year must not leak in.
#[test]
fn next_advances_ignore_the_old_years_minimum() {
    let params = YearParams {
        social_min_main_year_base: czk(19_587),
        health_min_base: czk(30_000),
        ..*params_for(2026).params
    };
    let e = estimate(
        &main_activity(),
        ExpenseRate::Rate60,
        czk(600_000),
        2026,
        &params,
    )
    .expect("estimate");
    assert!(e.social.minimum_applied && e.health.minimum_applied);
    assert_eq!(e.social.next_advance, czk(5_281));
    assert_eq!(e.health.next_advance, czk(3_488));
}

fn flat_tax(band: u8) -> ObligationSettings {
    ObligationSettings {
        tax_regime: TaxRegime::FlatTax,
        flat_tax_band: band,
        ..main_activity()
    }
}

/// FS-P26 (band 1, cut to 9 162 for the whole year) and FS-PO (2 and 3).
#[test]
fn flat_tax_2026_has_a_yearly_cost_in_every_band() {
    for (band, monthly) in [(1, 9_162), (2, 16_745), (3, 27_139)] {
        let e = run(&flat_tax(band), 600_000, 2026);
        assert_eq!(e.flat_tax.expect("flat").monthly, Some(czk(monthly)));
        assert_eq!(e.total, czk(12 * monthly));
    }
    assert_eq!(run(&flat_tax(1), 600_000, 2026).total, czk(109_944));
}

/// A year without stored flat-tax amounts reaches the front ends as `null`,
/// never as 0 CZK or 0 %.
#[test]
fn unknown_flat_tax_has_no_total_and_no_share() {
    let params = YearParams {
        flat_tax_monthly: None,
        ..*params_for(2027).params
    };
    let e = estimate(
        &flat_tax(1),
        ExpenseRate::Rate60,
        czk(600_000),
        2027,
        &params,
    )
    .expect("estimate");
    let json = serde_json::to_value(&e).expect("json");
    assert!(json["total"].is_null(), "{json}");
    assert!(json["set_aside_share"].is_null(), "{json}");
    let known = serde_json::to_value(run(&flat_tax(1), 600_000, 2027)).expect("json");
    assert_eq!(known["total"], 12 * 966_100);
    assert_eq!(known["set_aside_share"], "19.3");
}

/// The report for `year` as the front ends get it, seen on `today`, with one
/// invoice of `income` paid on `paid_on`.
fn report_json(
    settings: ObligationSettings,
    income: &str,
    paid_on: chrono::NaiveDate,
    today: chrono::NaiveDate,
) -> serde_json::Value {
    let (mut db, customer) = ready_db();
    save_settings(&mut db, settings);
    let input = DraftInput {
        contact_id: Some(customer.id),
        lines: vec![line("Vývoj", dec!(1), income)],
        ..DraftInput::default()
    };
    let draft =
        service::invoices::create_draft(&mut db, Actor::Gui, input, paid_on).expect("draft");
    service::issuing::issue_invoice(&mut db, Actor::Gui, draft.id, paid_on).expect("issue");
    service::invoices::mark_paid(&mut db, Actor::Gui, draft.id, paid_on, paid_on).expect("paid");
    let report = service::obligations::obligations(&mut db, today, 2027).expect("report");
    serde_json::to_value(&report.estimate).expect("json")
}

/// 50 000 received by February against a full year of minimums is 210 %.
#[test]
fn unfinished_year_on_minimums_has_no_set_aside_share() {
    let paid = date(2027, 2, 10);
    let e = report_json(main_activity(), "50000", paid, date(2027, 2, 15));
    assert!(e["set_aside_share"].is_null(), "{e}");
    assert_eq!(e["year_finished"], false);
    // The last day of the year is still unfinished.
    let e = report_json(main_activity(), "50000", paid, date(2027, 12, 31));
    assert!(e["set_aside_share"].is_null(), "{e}");
}

#[test]
fn finished_year_keeps_the_set_aside_share() {
    let e = report_json(
        main_activity(),
        "50000",
        date(2027, 2, 10),
        date(2028, 1, 1),
    );
    assert_eq!(e["set_aside_share"], "210.4");
    assert_eq!(e["year_finished"], true);
}

/// Above both minimums the insurance follows the income, so the share means
/// something during the year too.
#[test]
fn unfinished_year_above_the_minimums_keeps_the_share() {
    let e = report_json(
        main_activity(),
        "1600000",
        date(2027, 2, 10),
        date(2027, 6, 1),
    );
    assert_eq!(e["health"]["minimum_applied"], false);
    assert!(e["set_aside_share"].is_string(), "{e}");
}

/// A secondary activity still below the decisive amount owes no social
/// insurance yet; one more payment can bring the whole yearly minimum at
/// once, so a share computed without it would be far too low.
#[test]
fn unfinished_year_below_the_decisive_amount_has_no_set_aside_share() {
    let settings = ObligationSettings {
        health_minimum: false,
        ..secondary()
    };
    let e = report_json(settings, "300000", date(2027, 2, 10), date(2027, 6, 1));
    assert_eq!(e["social"]["below_decisive_amount"], true);
    assert!(e["set_aside_share"].is_null(), "{e}");
}

/// The flat tax is a fixed yearly amount, whatever was received so far.
#[test]
fn unfinished_flat_tax_year_has_no_set_aside_share() {
    let e = report_json(flat_tax(1), "600000", date(2027, 2, 10), date(2027, 6, 1));
    assert!(e["set_aside_share"].is_null(), "{e}");
    assert_eq!(e["total"], 12 * 966_100);
}

/// Overviews (CSSZ-P26, CSSZ-PR, VZP-T): one month after the return deadline
/// that was used, so each has a basic and an electronic date.
#[test]
fn overviews_have_a_basic_and_an_electronic_date() {
    for (year, basic, electronic) in [
        // 1 May 2026 is a holiday on Friday; electronic return by 4 May.
        (2026, date(2026, 5, 4), date(2026, 6, 4)),
        // The published dates: 3 May and 3 June 2027.
        (2027, date(2027, 5, 3), date(2027, 6, 3)),
        // 1 April 2028 is a Saturday, so the return is due on 3 April;
        // 1 May 2028 is a holiday, so the electronic one is due on 2 May.
        (2028, date(2028, 5, 3), date(2028, 6, 2)),
    ] {
        let list = upcoming(&main_activity(), date(year, 4, 1), 90);
        let date_of = |code: &str| {
            let found: Vec<_> = list.iter().filter(|d| d.kind.as_str() == code).collect();
            assert_eq!(found.len(), 1, "{code} {year}");
            assert_eq!(found[0].period.year, year - 1);
            found[0].date
        };
        assert_eq!(date_of("social_overview_basic"), basic);
        assert_eq!(date_of("health_overview_basic"), basic);
        assert_eq!(date_of("social_overview"), electronic);
        assert_eq!(date_of("health_overview"), electronic);
    }
}
