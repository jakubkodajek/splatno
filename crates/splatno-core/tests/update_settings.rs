//! The setting "look for a new version when the app starts" (ADR-0004).
//! What the app does with it is tested in the desktop crate.

mod common;

use common::*;
use splatno_core::domain::actor::Actor;
use splatno_core::domain::update_settings::UpdateSettings;
use splatno_core::service::settings::{save_update_settings, update_settings};
use splatno_core::{Database, db};

const OFF: UpdateSettings = UpdateSettings {
    check_on_start: false,
};

#[test]
fn the_check_is_on_until_someone_turns_it_off() {
    let (db, _) = ready_db();
    assert!(UpdateSettings::default().check_on_start);
    assert_eq!(
        update_settings(&db).expect("read"),
        UpdateSettings::default()
    );
}

#[test]
fn the_setting_survives_a_restart() {
    let dir = tempfile::tempdir().expect("tempdir");
    let path = dir.path().join("splatno.db");
    let (mut db, _) = ready_db_at(&path);
    assert_eq!(
        save_update_settings(&mut db, Actor::Gui, OFF).expect("off"),
        OFF
    );
    drop(db);
    let mut db = Database::open(&path).expect("reopen");
    assert_eq!(update_settings(&db).expect("read"), OFF);
    // And back on: the one row is replaced.
    save_update_settings(&mut db, Actor::Gui, UpdateSettings::default()).expect("on");
    assert!(update_settings(&db).expect("read").check_on_start);
}

#[test]
fn every_change_is_audited() {
    let (mut db, _) = ready_db();
    save_update_settings(&mut db, Actor::Gui, OFF).expect("gui saves");
    save_update_settings(&mut db, Actor::Cli, UpdateSettings::default()).expect("cli saves");
    let audit = db::audit::for_entity(db.conn(), "update_settings", "1").expect("audit");
    let entries: Vec<_> = audit
        .iter()
        .map(|entry| (entry.actor, entry.action.as_str()))
        .collect();
    assert_eq!(entries, [(Actor::Gui, "save"), (Actor::Cli, "save")]);
}

/// An AI client must not be able to keep the user on an old version.
#[test]
fn ai_clients_cannot_change_it() {
    let (mut db, _) = ready_db();
    let error = save_update_settings(&mut db, Actor::Mcp, OFF).expect_err("refused");
    assert_eq!(error.code(), "gui_only");
    assert!(update_settings(&db).expect("read").check_on_start);
    let audit = db::audit::for_entity(db.conn(), "update_settings", "1").expect("audit");
    assert!(audit.is_empty(), "{audit:?}");
}
