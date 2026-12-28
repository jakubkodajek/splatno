//! The user's choice about in-app updates (ADR-0004). The updater itself is
//! in the desktop app; core only keeps the choice.

use serde::{Deserialize, Serialize};

/// The single row of `update_settings`; the default until first saved.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub struct UpdateSettings {
    /// Look for a new version when the desktop app starts. Nothing is ever
    /// installed without the user, whatever this says.
    pub check_on_start: bool,
}

impl Default for UpdateSettings {
    /// On: someone who never opens Settings should still hear about a fix.
    fn default() -> Self {
        UpdateSettings {
            check_on_start: true,
        }
    }
}
