//! Settings › Připojit AI: connecting AI apps to the MCP server that this
//! same executable serves when started as `Splatno mcp` (see `main.rs` and
//! the `splatno-mcp` crate). The approach of Jakub's Buzzdome and Tectora
//! apps: one click adds Splatno's entry to an AI app's own settings file and
//! keeps everything else in it.

use std::path::PathBuf;

use serde::Serialize;
use splatno_mcp::assistants::{self, Assistant, AssistantInfo, ConnectChange, ServerCommand};
use tauri::State;

use crate::error::{CommandError, CommandResult};
use crate::state::AppState;

/// Everything the Připojit AI section shows.
#[derive(Debug, Serialize)]
pub struct AiSetup {
    /// The AI apps Splatno can add itself to, with their state.
    pub assistants: Vec<AssistantInfo>,
    /// The command AI apps run, for the "other app" instructions.
    pub server: ServerCommand,
    /// `{"mcpServers": {"splatno": ...}}` to paste into another app.
    pub json_config: String,
    /// `claude mcp add ...` for Claude Code.
    pub claude_code_command: String,
}

/// The command that starts this executable as the MCP server on the
/// database this window has open. The path is passed only when it is not
/// the default (`SPLATNO_DB` was set), so a normal install gets the same
/// plain `<exe> mcp` entry as Buzzdome and Tectora write.
fn server_command(state: &AppState) -> ServerCommand {
    let exe = std::env::current_exe().unwrap_or_else(|_| PathBuf::from("splatno-desktop"));
    let mut command = ServerCommand::new(&exe);
    let default = splatno_core::paths::default_database_path();
    if let Some(path) = state
        .db_path
        .as_ref()
        .filter(|p| Some(*p) != default.as_ref())
    {
        command.args.push(crate::DB_ARG.to_owned());
        command.args.push(path.display().to_string());
    }
    command
}

#[tauri::command(async, rename_all = "snake_case")]
pub fn ai_setup(state: State<'_, AppState>) -> AiSetup {
    let server = server_command(&state);
    AiSetup {
        assistants: assistants::list(&server),
        json_config: server.json_config(),
        claude_code_command: server.claude_code_command(),
        server,
    }
}

/// Adds Splatno's server to one AI app's settings file(s), keeping
/// everything else in them. The AI app reads it when it next starts.
#[tauri::command(async, rename_all = "snake_case")]
pub fn connect_ai_assistant(
    state: State<'_, AppState>,
    id: Assistant,
) -> CommandResult<ConnectChange> {
    id.connect(&server_command(&state)).map_err(|error| {
        eprintln!("splatno: connecting {}: {error}", id.name());
        CommandError::code(error.code())
    })
}
