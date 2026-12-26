//! Contacts (F2). ARES lookup lives elsewhere; its result arrives here as
//! `ares_snapshot`.

use crate::db::{self, Database};
use crate::domain::actor::Actor;
use crate::domain::contact::{Contact, ContactData, ContactPatch};
use crate::error::{Error, Result, check};

pub fn create_contact(db: &mut Database, actor: Actor, data: ContactData) -> Result<Contact> {
    let data = data.normalized();
    check(data.validate())?;
    db.write(|tx| {
        let id = db::contacts::insert(tx, &data)?;
        db::audit::record(tx, actor, "contact", &id.to_string(), "create", &data)?;
        db::contacts::get(tx, id)?.ok_or_else(|| Error::not_found("contact", id))
    })
}

/// Replaces a contact's data. Issued invoices are unaffected: they hold a
/// snapshot of the customer taken at issue.
pub fn update_contact(
    db: &mut Database,
    actor: Actor,
    id: i64,
    data: ContactData,
) -> Result<Contact> {
    let data = data.normalized();
    check(data.validate())?;
    db.write(|tx| {
        if !db::contacts::update(tx, id, &data)? {
            return Err(Error::not_found("contact", id));
        }
        db::audit::record(tx, actor, "contact", &id.to_string(), "update", &data)?;
        db::contacts::get(tx, id)?.ok_or_else(|| Error::not_found("contact", id))
    })
}

/// Changes the fields set in `patch` and keeps the rest, in one transaction
/// (read, apply, validate, write), so an edit made meanwhile in the desktop
/// app is not overwritten with old values. See [`ContactPatch::apply`] for
/// what happens to the ARES snapshot.
pub fn patch_contact(
    db: &mut Database,
    actor: Actor,
    id: i64,
    patch: ContactPatch,
) -> Result<Contact> {
    db.write(|tx| {
        let current = db::contacts::get(tx, id)?.ok_or_else(|| Error::not_found("contact", id))?;
        let data = patch.clone().apply(current.data);
        check(data.validate())?;
        if !db::contacts::update(tx, id, &data)? {
            return Err(Error::not_found("contact", id));
        }
        db::audit::record(tx, actor, "contact", &id.to_string(), "patch", &patch)?;
        db::contacts::get(tx, id)?.ok_or_else(|| Error::not_found("contact", id))
    })
}
