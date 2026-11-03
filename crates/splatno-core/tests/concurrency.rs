//! Two processes (here: two connections on two threads) writing at once must
//! never surface "database is locked".

mod common;

use std::thread;

use common::*;
use splatno_core::domain::actor::Actor;
use splatno_core::{Database, db, service};

#[test]
fn parallel_writers_do_not_fail() {
    let dir = tempfile::tempdir().expect("tempdir");
    let path = dir.path().join("splatno.db");
    let customer = {
        let mut db = Database::open(&path).expect("open");
        service::profile::save_profile(&mut db, Actor::Gui, demo_profile()).expect("profile");
        service::profile::add_bank_account(&mut db, Actor::Gui, demo_account()).expect("account");
        service::contacts::create_contact(&mut db, Actor::Gui, demo_customer()).expect("contact")
    };

    let writers: Vec<_> = [Actor::Gui, Actor::Mcp]
        .into_iter()
        .map(|actor| {
            let path = path.clone();
            let customer = customer.clone();
            thread::spawn(move || {
                let mut db = Database::open(&path).expect("open in thread");
                for _ in 0..25 {
                    let draft = demo_draft(&mut db, actor, &customer);
                    if actor == Actor::Gui {
                        service::issuing::issue_invoice(&mut db, actor, draft.id, today())
                            .expect("issue under contention");
                    }
                }
            })
        })
        .collect();
    for writer in writers {
        writer.join().expect("writer thread");
    }

    let db = Database::open(&path).expect("reopen");
    let all = db::invoices::list(
        db.conn(),
        &db::invoices::InvoiceFilter {
            limit: 100,
            ..Default::default()
        },
    )
    .expect("list");
    assert_eq!(all.len(), 50);
    let mut numbers: Vec<_> = all.iter().filter_map(|i| i.number.clone()).collect();
    numbers.sort();
    let expected: Vec<_> = (1..=25).map(|n| format!("2026{n:04}")).collect();
    assert_eq!(numbers, expected);
}
