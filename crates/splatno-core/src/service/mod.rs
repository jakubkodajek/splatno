//! Use cases. Each public function is one transaction that validates input,
//! changes the data and writes the audit log, so a front end can never forget
//! one of the three.
//!
//! Who may do what:
//!
//! | Action                                    | GUI | CLI | MCP |
//! |-------------------------------------------|-----|-----|-----|
//! | profile, VAT mode, bank accounts          | yes | yes | no  |
//! | backup settings, backup, restore, export  | yes | yes | no  |
//! | obligation settings                       | yes | yes | no  |
//! | update settings (check on start)          | yes | yes | no  |
//! | create / update contacts                  | yes | yes | yes |
//! | import / delete / assign invoice designs  | yes | yes | no  |
//! | create / update / duplicate drafts        | yes | yes | yes |
//! | request issue (pending action)            | yes | yes | yes |
//! | recurring templates, run due templates    | yes | yes | no  |
//! | create / update / delete tags             | yes | yes | no  |
//! | set an invoice's tags (draft or issued)   | yes | yes | yes |
//! | issue, approve, reject, delete draft, pay | yes | no  | no  |
//! | mark delivered                            | yes | yes | no  |
//! | read PDF, ISDOC, preview, e-mail text     | yes | yes | yes |
//! | write PDF or ISDOC to a file              | yes | yes | no  |
//! | read obligations report and alerts        | yes | yes | yes |
//! | connect a bank account, verify, sync      | yes | yes | no  |
//! | mark days not downloaded as checked       | yes | yes | no  |
//! | read bank movements and suggestions       | yes | yes | no  |
//! | confirm, reject, dismiss a bank payment   | yes | no  | no  |
//!
//! The MCP server will simply not expose profile tools; the core still
//! refuses them for `Actor::Mcp` so the rule does not depend on the server.

pub mod approvals;
pub mod bank;
pub mod contacts;
pub mod designs;
pub mod documents;
pub mod expenses;
pub mod invoices;
pub mod issuing;
pub mod obligations;
pub mod overview;
pub mod profile;
pub mod queries;
pub mod recurring;
pub mod scheduled;
pub mod settings;
pub mod tags;

use crate::domain::actor::Actor;
use crate::error::{Error, Result};

/// Fails unless the actor is the desktop app.
pub(crate) fn require_gui(actor: Actor, action: &'static str) -> Result<()> {
    if actor.is_gui() {
        Ok(())
    } else {
        Err(Error::GuiOnly { action, actor })
    }
}

/// Fails for the MCP server (settings are not exposed to AI clients).
pub(crate) fn require_not_mcp(actor: Actor, action: &'static str) -> Result<()> {
    if actor == Actor::Mcp {
        Err(Error::GuiOnly { action, actor })
    } else {
        Ok(())
    }
}
