//! Invoice tags: create, rename, recolour and delete tags, and choose which
//! tags an invoice carries.
//!
//! Tags are not printed, so tagging works on drafts and issued invoices
//! alike, does not bump a draft's `revision` and leaves open approval
//! requests valid. Managing the tag list is a setting (refused for
//! `Actor::Mcp`); tagging an invoice is open to every actor, like editing a
//! draft.

use std::collections::BTreeSet;

use serde::Serialize;
use serde_json::json;
use uuid::Uuid;

use crate::db::{self, Database};
use crate::domain::actor::Actor;
use crate::domain::tag::{MAX_TAGS_PER_INVOICE, Tag, TagData};
use crate::error::{Error, Issue, IssueCode, Result, check};
use crate::service::require_not_mcp;

/// A tag with how many invoices carry it (for the settings screen).
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub struct TagUsage {
    #[serde(flatten)]
    pub tag: Tag,
    pub invoice_count: u32,
}

/// Every tag by name, with its usage.
pub fn list_tags(db: &mut Database) -> Result<Vec<TagUsage>> {
    db.read(|tx| {
        let counts = db::tags::usage_counts(tx)?;
        Ok(db::tags::all(tx)?
            .into_iter()
            .map(|tag| TagUsage {
                invoice_count: counts.get(&tag.id).copied().unwrap_or(0),
                tag,
            })
            .collect())
    })
}

/// Creates a tag. Names are unique regardless of case
/// (`Error::Conflict("tag_name_taken")`).
pub fn create_tag(db: &mut Database, actor: Actor, data: TagData) -> Result<Tag> {
    require_not_mcp(actor, "create_tag")?;
    let data = data.normalized();
    check(data.validate())?;
    db.write(|tx| {
        refuse_taken_name(tx, None, &data.name)?;
        let id = db::tags::insert(tx, &data)?;
        db::audit::record(tx, actor, "tag", &id.to_string(), "create", &data)?;
        db::tags::get(tx, id)?.ok_or_else(|| Error::not_found("tag", id))
    })
}

/// Renames, re-icons or recolours a tag; every invoice carrying it shows the
/// change.
pub fn update_tag(db: &mut Database, actor: Actor, id: i64, data: TagData) -> Result<Tag> {
    require_not_mcp(actor, "update_tag")?;
    let data = data.normalized();
    check(data.validate())?;
    db.write(|tx| {
        refuse_taken_name(tx, Some(id), &data.name)?;
        if !db::tags::update(tx, id, &data)? {
            return Err(Error::not_found("tag", id));
        }
        db::audit::record(tx, actor, "tag", &id.to_string(), "update", &data)?;
        db::tags::get(tx, id)?.ok_or_else(|| Error::not_found("tag", id))
    })
}

/// Deletes a tag and removes it from every invoice. Invoices themselves do
/// not change.
pub fn delete_tag(db: &mut Database, actor: Actor, id: i64) -> Result<()> {
    require_not_mcp(actor, "delete_tag")?;
    db.write(|tx| {
        let tag = db::tags::get(tx, id)?.ok_or_else(|| Error::not_found("tag", id))?;
        let invoice_count = db::tags::usage_counts(tx)?.get(&id).copied().unwrap_or(0);
        db::tags::delete(tx, id)?;
        db::audit::record(
            tx,
            actor,
            "tag",
            &id.to_string(),
            "delete",
            &json!({ "tag": tag.data, "invoice_count": invoice_count }),
        )
    })
}

/// Sets the tags of an invoice (draft or issued) to exactly `tag_ids`;
/// duplicates are ignored. Returns the invoice's tags by name.
pub fn set_invoice_tags(
    db: &mut Database,
    actor: Actor,
    invoice_id: Uuid,
    tag_ids: &[i64],
) -> Result<Vec<Tag>> {
    let tag_ids: Vec<i64> = tag_ids
        .iter()
        .copied()
        .collect::<BTreeSet<_>>()
        .into_iter()
        .collect();
    if tag_ids.len() > MAX_TAGS_PER_INVOICE {
        return Err(Error::Validation(vec![Issue::new(
            IssueCode::OutOfRange,
            "invoice.tags",
        )]));
    }
    db.write(|tx| {
        if db::invoices::get(tx, invoice_id)?.is_none() {
            return Err(Error::not_found("invoice", invoice_id));
        }
        for tag_id in &tag_ids {
            if db::tags::get(tx, *tag_id)?.is_none() {
                return Err(Error::not_found("tag", tag_id));
            }
        }
        let current: Vec<i64> = db::tags::for_invoice(tx, invoice_id)?
            .iter()
            .map(|tag| tag.id)
            .collect::<BTreeSet<_>>()
            .into_iter()
            .collect();
        if current == tag_ids {
            // Nothing changes, so nothing is audited.
            return db::tags::for_invoice(tx, invoice_id);
        }
        db::tags::replace_for_invoice(tx, invoice_id, &tag_ids)?;
        db::audit::record(
            tx,
            actor,
            "invoice",
            &invoice_id.to_string(),
            "set_tags",
            &json!({ "tag_ids": tag_ids }),
        )?;
        db::tags::for_invoice(tx, invoice_id)
    })
}

/// SQLite's `NOCASE` folds ASCII only, so "Škoda" and "ŠKODA" would both
/// pass the UNIQUE constraint. Compare with Unicode lowercase first.
fn refuse_taken_name(conn: &rusqlite::Connection, own_id: Option<i64>, name: &str) -> Result<()> {
    let wanted = name.to_lowercase();
    let taken = db::tags::all(conn)?
        .iter()
        .any(|tag| Some(tag.id) != own_id && tag.data.name.to_lowercase() == wanted);
    if taken {
        return Err(Error::Conflict("tag_name_taken"));
    }
    Ok(())
}
