//! Who performed an action.

text_enum! {
    /// The process that performed a change. Stored on drafts (`created_by`),
    /// pending actions and every audit log entry.
    pub enum Actor {
        /// The desktop app. The only actor allowed to issue, send, cancel and
        /// approve.
        Gui => "gui",
        /// An AI client through the MCP server.
        Mcp => "mcp",
        /// The `splatno` command-line tool.
        Cli => "cli",
    }
}

impl Actor {
    pub fn is_gui(self) -> bool {
        self == Actor::Gui
    }
}
