//! Connects AI apps on this computer to Splatno's MCP server with one click
//! (Settings › Připojit AI in the desktop app). Each AI app keeps the local
//! servers it starts in a configuration file of its own, as an entry with
//! the command that starts the server; connecting adds Splatno's entry
//! there and keeps everything else in the file. The entry is the same for
//! every app: `<the Splatno executable> mcp`, which serves MCP on
//! stdin/stdout and opens no window (`apps/splatno-desktop/src-tauri/src/main.rs`).
//!
//! - Claude Desktop: `mcpServers` in `claude_desktop_config.json`, in
//!   Application Support on macOS and the roaming application data on
//!   Windows, which it reads when it starts ("Connect to local MCP servers",
//!   <https://modelcontextprotocol.io/docs/develop/connect-local-servers>).
//!   On Linux (in beta there) the file is taken to be in `~/.config/Claude`,
//!   the folder Anthropic names for its logs.
//! - Antigravity: `mcpServers` in `~/.gemini/config/mcp_config.json`
//!   ("MCP", <https://antigravity.google/docs/mcp>).
//! - Codex: a `[mcp_servers.<name>]` table in `~/.codex/config.toml`, which
//!   the ChatGPT desktop app, the Codex command line and its IDE extension
//!   share; `CODEX_HOME` moves the folder
//!   (<https://learn.chatgpt.com/docs/extend/mcp>).
//! - Claude Code keeps its servers itself; the app shows the
//!   `claude mcp add` command ([`ServerCommand::claude_code_command`]).
//!
//! Each app is known by the folder it makes when it first starts: one that
//! is not installed has no configuration files, and connecting it fails
//! with [`ConnectError::NotInstalled`].
//!
//! On Windows Claude Desktop's file has more than one home. The classic
//! installer keeps it in `%APPDATA%\Claude`. The packaged (MSIX) Claude
//! Desktop from claude.ai/download sees that folder through Windows' file
//! system virtualization: files it makes there go to its own copy,
//! `%LOCALAPPDATA%\Packages\Claude_<publisher>\LocalCache\Roaming\Claude`,
//! and opening a file looks in that copy first ("Understanding how packaged
//! desktop apps run on Windows",
//! <https://learn.microsoft.com/en-us/windows/msix/desktop/desktop-to-uwp-behind-the-scenes>;
//! anthropics/claude-code#26073). Users report that an update in October
//! 2026 moved the packaged app's data to
//! `%LOCALAPPDATA%\Claude-Data\claude_<publisher>` (anthropics/claude-code#103860).
//! Splatno cannot tell which file a given install reads, so connecting
//! writes every one of them.
//!
//! Ported from Jakub's Splatno app (`crates/splatno-core/src/assistants.rs`
//! there), which took it from Buzzdome (`crates/quiz-ai/src/assistants.rs`).

use std::fs;
use std::io;
use std::path::{Path, PathBuf};

use serde::{Deserialize, Serialize};
use serde_json::{Value, json};

use crate::{MCP_ARG, SERVER_NAME, json_edit};

/// The argument before the database path in a server command.
const DB_ARG: &str = "--db";

/// Claude Desktop's configuration file.
const CLAUDE_CONFIG: &str = "claude_desktop_config.json";
/// Claude Desktop's folder in the application data.
const CLAUDE_FOLDER: &str = "Claude";
/// How the folder of a packaged Claude Desktop in `%LOCALAPPDATA%\Packages`
/// starts: its package family name, `Claude_<publisher id>`, which Windows
/// compares ignoring case.
const PACKAGE_PREFIX: &str = "Claude_";
/// The folder in `%LOCALAPPDATA%` where current packaged Claude Desktops keep
/// their data, one folder each, named after the package family in lower case.
const CLAUDE_DATA: &str = "Claude-Data";
/// Largest configuration file Splatno reads and rewrites. Real ones are a few
/// kilobytes; a bigger file is left alone rather than read into memory.
const MAX_CONFIG_BYTES: u64 = 4 * 1024 * 1024;

/// An AI app Splatno can add itself to.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Assistant {
    ClaudeDesktop,
    Codex,
    Antigravity,
}

/// How an AI app keeps its servers.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Format {
    /// JSON, an object under `mcpServers`.
    Json,
    /// TOML, a table under `mcp_servers`.
    Toml,
}

/// Whether an AI app starts Splatno's server.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize)]
#[serde(rename_all = "snake_case")]
pub enum ConnectionState {
    /// The app is not installed for this user (its folder is not there).
    NotInstalled,
    NotConnected,
    Connected,
    /// The entry starts another program (Splatno moved, or an entry pasted
    /// by hand points at an older copy) or is switched off, or one of the
    /// app's files has no entry: connecting again fixes it.
    Outdated,
}

/// What connecting changed.
// Ordered from the biggest change, so that the least of what connecting
// changed in each file is what it changed in all.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Serialize)]
#[serde(rename_all = "snake_case")]
pub enum ConnectChange {
    Added,
    Updated,
    Unchanged,
}

#[derive(Debug, thiserror::Error)]
pub enum ConnectError {
    #[error("{0} is not installed for this user")]
    NotInstalled(&'static str),
    #[error("{} is not a configuration the server could be added to", .0.display())]
    NotAConfig(PathBuf),
    #[error("{}: {source}", .path.display())]
    Io { path: PathBuf, source: io::Error },
}

impl ConnectError {
    /// Stable code the UI translates.
    pub fn code(&self) -> &'static str {
        match self {
            ConnectError::NotInstalled(_) => "ai_not_installed",
            ConnectError::NotAConfig(_) => "ai_config_invalid",
            ConnectError::Io { .. } => "ai_config_io",
        }
    }
}

/// The command an AI app runs to start the server.
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub struct ServerCommand {
    pub command: String,
    pub args: Vec<String>,
}

impl ServerCommand {
    /// The command that starts `program` (the running app) as the server.
    pub fn new(program: &Path) -> ServerCommand {
        ServerCommand {
            command: program.display().to_string(),
            args: vec![MCP_ARG.to_string()],
        }
    }

    /// The same command with the database path made absolute. The AI app
    /// starts the server in a folder of its own, where a relative path
    /// (`SPLATNO_DB=my.db`) would name another file, which would be created
    /// empty. Everything that writes or shows the command to be copied goes
    /// through this.
    fn with_absolute_database(&self) -> ServerCommand {
        let mut command = self.clone();
        let mut args = command.args.iter_mut();
        if args.any(|arg| arg == DB_ARG)
            && let Some(path) = args.next()
            && let Ok(absolute) = std::path::absolute(&*path)
        {
            *path = absolute.display().to_string();
        }
        command
    }

    /// The configuration most AI apps take, with the server under
    /// `mcpServers`, for apps Splatno cannot add itself to.
    pub fn json_config(&self) -> String {
        let server = self.with_absolute_database();
        let config = json!({ "mcpServers": { SERVER_NAME: { "command": server.command, "args": server.args } } });
        serde_json::to_string_pretty(&config).expect("JSON values serialize")
    }

    /// The command that adds the server to Claude Code for every project
    /// (`--scope user`; Claude Code docs, "Connect Claude Code to tools via
    /// MCP", <https://code.claude.com/docs/en/mcp>), quoted for the shell
    /// the user pastes it into on this OS.
    pub fn claude_code_command(&self) -> String {
        let shell = if cfg!(windows) {
            Shell::Windows
        } else {
            Shell::Unix
        };
        self.claude_code_command_for(shell)
    }

    fn claude_code_command_for(&self, shell: Shell) -> String {
        let server = self.with_absolute_database();
        let quote = |text: &str| shell.quote(text);
        let mut parts = vec![
            "claude mcp add --scope user".to_owned(),
            SERVER_NAME.to_owned(),
            "--".to_owned(),
            quote(&server.command),
        ];
        parts.extend(server.args.iter().map(|arg| quote(arg)));
        parts.join(" ")
    }
}

/// The shell a pasted command goes to.
#[derive(Debug, Clone, Copy)]
enum Shell {
    /// sh, bash, zsh (macOS Terminal, Linux).
    Unix,
    /// PowerShell or cmd.exe.
    Windows,
}

impl Shell {
    /// Quotes `text` as one literal argument, unless it is made of
    /// characters no shell treats specially.
    fn quote(self, text: &str) -> String {
        let plain = !text.is_empty()
            && text
                .chars()
                .all(|c| c.is_ascii_alphanumeric() || "/\\._-+:,=@%".contains(c));
        match self {
            _ if plain => text.to_owned(),
            // Inside single quotes POSIX sh expands nothing; a quote itself
            // is closed, escaped and reopened (POSIX Shell Command Language,
            // 2.2.2 Single-Quotes).
            Shell::Unix => format!("'{}'", text.replace('\'', "'\\''")),
            // Double quotes are the one form both PowerShell and cmd.exe read
            // as one argument; Windows paths cannot contain `"`. PowerShell
            // would still expand `$` in them, which Windows paths very rarely
            // hold [no source - convention].
            Shell::Windows => format!("\"{text}\""),
        }
    }
}

/// One AI app as the Connect dialog lists it.
#[derive(Debug, Clone, Serialize)]
pub struct AssistantInfo {
    pub id: Assistant,
    pub name: &'static str,
    pub state: ConnectionState,
    /// The files connecting writes (empty when the app is not installed).
    pub files: Vec<String>,
}

impl Assistant {
    pub const ALL: [Assistant; 3] = [
        Assistant::ClaudeDesktop,
        Assistant::Codex,
        Assistant::Antigravity,
    ];

    /// The app's name, as it calls itself.
    pub fn name(self) -> &'static str {
        match self {
            Assistant::ClaudeDesktop => "Claude Desktop",
            Assistant::Codex => "Codex",
            Assistant::Antigravity => "Antigravity",
        }
    }

    fn format(self) -> Format {
        match self {
            Assistant::ClaudeDesktop | Assistant::Antigravity => Format::Json,
            Assistant::Codex => Format::Toml,
        }
    }

    /// The configuration files the app reads for this user, which connecting
    /// writes (and makes when they are not there yet): none where the app is
    /// not installed.
    pub fn config_files(self) -> Vec<PathBuf> {
        self.config_files_with(&|name| {
            std::env::var_os(name)
                .map(PathBuf::from)
                .filter(|path| path.is_absolute())
        })
    }

    /// `config_files`, with `var` giving the folder an environment variable
    /// names.
    fn config_files_with(self, var: &dyn Fn(&str) -> Option<PathBuf>) -> Vec<PathBuf> {
        let home = var(if cfg!(windows) { "USERPROFILE" } else { "HOME" });
        let installed = |folder: PathBuf| folder.is_dir().then_some(folder);
        match self {
            Assistant::ClaudeDesktop if cfg!(windows) => {
                windows_claude_configs(var("APPDATA").as_deref(), var("LOCALAPPDATA").as_deref())
            }
            Assistant::ClaudeDesktop => {
                let data = if cfg!(target_os = "macos") {
                    home.map(|home| home.join("Library").join("Application Support"))
                } else {
                    home.map(|home| home.join(".config"))
                };
                data.and_then(|data| claude_config_in(&data.join(CLAUDE_FOLDER)))
                    .into_iter()
                    .collect()
            }
            Assistant::Antigravity => home
                .and_then(|home| installed(home.join(".gemini")))
                .map(|gemini| gemini.join("config").join("mcp_config.json"))
                .into_iter()
                .collect(),
            Assistant::Codex => var("CODEX_HOME")
                .or_else(|| home.map(|home| home.join(".codex")))
                .and_then(installed)
                .map(|codex| codex.join("config.toml"))
                .into_iter()
                .collect(),
        }
    }

    /// Whether the app starts `command` as the server.
    pub fn state(self, command: &ServerCommand) -> ConnectionState {
        let configs = self.config_files();
        if configs.is_empty() {
            return ConnectionState::NotInstalled;
        }
        state_in(self.format(), &configs, &command.with_absolute_database())
    }

    /// Adds `command` as the server to each of the app's configuration files.
    pub fn connect(self, command: &ServerCommand) -> Result<ConnectChange, ConnectError> {
        let configs = self.config_files();
        if configs.is_empty() {
            return Err(ConnectError::NotInstalled(self.name()));
        }
        connect_in(self.format(), &configs, &command.with_absolute_database())
    }

    pub fn info(self, command: &ServerCommand) -> AssistantInfo {
        AssistantInfo {
            id: self,
            name: self.name(),
            state: self.state(command),
            files: self
                .config_files()
                .iter()
                .map(|p| p.display().to_string())
                .collect(),
        }
    }
}

/// Every AI app Splatno can connect, with its state for `command`.
pub fn list(command: &ServerCommand) -> Vec<AssistantInfo> {
    Assistant::ALL.iter().map(|a| a.info(command)).collect()
}

/// The files Claude Desktop reads on Windows, given the roaming (`roaming`)
/// and local (`local`) application data: the file in the real folder; the
/// one in each packaged app's copy of it, unless it is not there yet and the
/// real one is, which the packaged app then reads instead; and the one in
/// each packaged app's own data folder (see the module's notes).
fn windows_claude_configs(roaming: Option<&Path>, local: Option<&Path>) -> Vec<PathBuf> {
    let real = roaming.and_then(|roaming| claude_config_in(&roaming.join(CLAUDE_FOLDER)));
    let real_exists = real.as_deref().is_some_and(Path::is_file);
    let packaged_in = |folder: &str| {
        local
            .map(|local| packaged_claude_folders(&local.join(folder)))
            .unwrap_or_default()
    };
    let copies = packaged_in("Packages")
        .into_iter()
        .filter_map(|package| {
            claude_config_in(
                &package
                    .join("LocalCache")
                    .join("Roaming")
                    .join(CLAUDE_FOLDER),
            )
        })
        .filter(|config| config.is_file() || !real_exists);
    let data = packaged_in(CLAUDE_DATA)
        .into_iter()
        .map(|folder| folder.join(CLAUDE_CONFIG));
    real.into_iter().chain(copies).chain(data).collect()
}

/// The folders in `parent` named after a packaged Claude Desktop, whose
/// names start with `PACKAGE_PREFIX` in any case, in order of name.
fn packaged_claude_folders(parent: &Path) -> Vec<PathBuf> {
    let named = |name: &str| {
        name.get(..PACKAGE_PREFIX.len())
            .is_some_and(|start| start.eq_ignore_ascii_case(PACKAGE_PREFIX))
    };
    let mut folders: Vec<PathBuf> = fs::read_dir(parent)
        .into_iter()
        .flatten()
        .flatten()
        .filter(|entry| named(&entry.file_name().to_string_lossy()))
        .map(|entry| entry.path())
        .filter(|path| path.is_dir())
        .collect();
    folders.sort();
    folders
}

/// The configuration file in Claude Desktop's folder `folder`, when the
/// folder is there.
fn claude_config_in(folder: &Path) -> Option<PathBuf> {
    folder.is_dir().then(|| folder.join(CLAUDE_CONFIG))
}

/// Reads a configuration file: `None` when it is not there, an error when
/// it cannot be read or is implausibly large.
fn read_config(config: &Path) -> Result<Option<String>, ConnectError> {
    let io_err = |source| ConnectError::Io {
        path: config.to_path_buf(),
        source,
    };
    match fs::metadata(config) {
        Ok(meta) if meta.len() > MAX_CONFIG_BYTES => {
            return Err(ConnectError::NotAConfig(config.to_path_buf()));
        }
        Ok(_) => {}
        Err(e) if e.kind() == io::ErrorKind::NotFound => return Ok(None),
        Err(e) => return Err(io_err(e)),
    }
    match fs::read_to_string(config) {
        // Editors on Windows may save a UTF-8 byte order mark, which JSON
        // and TOML parsers refuse; it is dropped on rewrite.
        Ok(text) => Ok(Some(match text.strip_prefix('\u{feff}') {
            Some(rest) => rest.to_owned(),
            None => text,
        })),
        Err(e) if e.kind() == io::ErrorKind::NotFound => Ok(None),
        Err(e) if e.kind() == io::ErrorKind::InvalidData => {
            Err(ConnectError::NotAConfig(config.to_path_buf()))
        }
        Err(e) => Err(io_err(e)),
    }
}

/// Whether the configuration files `configs`, in `format`, start `command`:
/// connected when each of them does, not connected when none has the server
/// or none can be read.
fn state_in(format: Format, configs: &[PathBuf], command: &ServerCommand) -> ConnectionState {
    let entry = |config: &PathBuf| {
        read_config(config)
            .ok()
            .flatten()
            .and_then(|text| server_entry(format, &text, command).ok())
            .and_then(|(found, _)| found)
    };
    let entries: Vec<Option<bool>> = configs.iter().map(entry).collect();
    if entries.iter().all(Option::is_none) {
        ConnectionState::NotConnected
    } else if entries.iter().all(|found| *found == Some(true)) {
        ConnectionState::Connected
    } else {
        ConnectionState::Outdated
    }
}

/// Adds `command` to each of the configuration files `configs`, in
/// `format`, making those that are not there yet. Nothing is written when
/// one of them is not a configuration, which is left as it is.
fn connect_in(
    format: Format,
    configs: &[PathBuf],
    command: &ServerCommand,
) -> Result<ConnectChange, ConnectError> {
    let changes = configs
        .iter()
        .map(|config| with_server(format, config, command))
        .collect::<Result<Vec<_>, _>>()?;
    for (config, (_, text)) in configs.iter().zip(&changes) {
        if let Some(text) = text {
            write_keeping_mode(&linked_file(config), text)?;
        }
    }
    Ok(changes
        .iter()
        .map(|(change, _)| *change)
        .min()
        .unwrap_or(ConnectChange::Unchanged))
}

/// Writes `text` to `file` through a temporary file in the same folder, so
/// the AI app never reads half a file, keeping the old file's permissions
/// (a config with secrets in it may be readable by its owner only).
fn write_keeping_mode(file: &Path, text: &str) -> Result<(), ConnectError> {
    let io_err = |path: &Path, source| ConnectError::Io {
        path: path.to_path_buf(),
        source,
    };
    if let Some(folder) = file.parent() {
        fs::create_dir_all(folder).map_err(|e| io_err(folder, e))?;
    }
    let name = file
        .file_name()
        .map(|n| n.to_string_lossy().into_owned())
        .unwrap_or_default();
    let tmp = file.with_file_name(format!(".{name}.splatno-{}.tmp", std::process::id()));
    let existing = fs::metadata(file).ok().map(|meta| meta.permissions());
    // A leftover from a crashed run (or anything planted at this name) is
    // removed, never written through: `create_new` below refuses to follow it.
    let _ = fs::remove_file(&tmp);
    write_synced(&tmp, text.as_bytes(), existing.as_ref()).map_err(|e| io_err(&tmp, e))?;
    fs::rename(&tmp, file).map_err(|e| {
        let _ = fs::remove_file(&tmp);
        io_err(file, e)
    })?;
    sync_parent(file);
    Ok(())
}

/// Creates the new file `path` with the permissions of the file it will
/// replace (owner-only when there is none yet), so the settings are never
/// readable by more users than before, then writes and syncs `contents`.
fn write_synced(path: &Path, contents: &[u8], like: Option<&fs::Permissions>) -> io::Result<()> {
    use std::io::Write as _;
    let mut options = fs::OpenOptions::new();
    options.write(true).create_new(true);
    #[cfg(unix)]
    {
        use std::os::unix::fs::{OpenOptionsExt as _, PermissionsExt as _};
        options.mode(like.map_or(0o600, |p| p.mode() & 0o7777));
    }
    let mut file = options.open(path)?;
    // `mode` is reduced by the umask; set it exactly. (Windows: the new file
    // inherits the folder's ACL, as the old one did.)
    #[cfg(unix)]
    if let Some(like) = like {
        file.set_permissions(like.clone())?;
    }
    #[cfg(not(unix))]
    let _ = like;
    file.write_all(contents)?;
    file.sync_all()
}

/// Syncs the folder that holds `path`, so a rename into it survives a crash.
/// Unix only: Windows has no way to open a folder for syncing from std, and
/// NTFS journals the rename itself.
fn sync_parent(path: &Path) {
    #[cfg(unix)]
    if let Some(dir) = path.parent() {
        let dir = if dir.as_os_str().is_empty() {
            Path::new(".")
        } else {
            dir
        };
        if let Ok(d) = fs::File::open(dir) {
            let _ = d.sync_all();
        }
    }
    #[cfg(not(unix))]
    let _ = path;
}

/// The file that writing `config` changes: the one a link there leads to,
/// so that a link (dotfiles kept in one folder) stays a link.
fn linked_file(config: &Path) -> PathBuf {
    if !fs::symlink_metadata(config).is_ok_and(|meta| meta.file_type().is_symlink()) {
        return config.to_path_buf();
    }
    // A link to a file that is not there yet leads where it names.
    fs::canonicalize(config)
        .or_else(|_| {
            fs::read_link(config).map(|target| {
                config
                    .parent()
                    .map_or_else(|| target.clone(), |folder| folder.join(&target))
            })
        })
        .unwrap_or_else(|_| config.to_path_buf())
}

/// What adding `command` to the configuration file `config` changes, and
/// the file's new text when it changes it.
fn with_server(
    format: Format,
    config: &Path,
    command: &ServerCommand,
) -> Result<(ConnectChange, Option<String>), ConnectError> {
    let text = read_config(config)?.unwrap_or_default();
    let (found, changed) = server_entry(format, &text, command)
        .map_err(|NotAConfig| ConnectError::NotAConfig(config.to_path_buf()))?;
    Ok(match found {
        Some(true) => (ConnectChange::Unchanged, None),
        Some(false) => (ConnectChange::Updated, Some(changed)),
        None => (ConnectChange::Added, Some(changed)),
    })
}

/// A configuration's text holds something else than a configuration.
struct NotAConfig;

/// The server's entry in the configuration text `text`, in `format`:
/// whether it starts `command` (none without an entry), and the text with
/// the entry starting `command`, keeping everything else, the entry's other
/// settings too.
fn server_entry(
    format: Format,
    text: &str,
    command: &ServerCommand,
) -> Result<(Option<bool>, String), NotAConfig> {
    match format {
        Format::Json => json_entry(text, command),
        Format::Toml => toml_entry(text, command),
    }
}

fn json_entry(text: &str, command: &ServerCommand) -> Result<(Option<bool>, String), NotAConfig> {
    let text = if text.trim().is_empty() { "{}\n" } else { text };
    let settings: Value = serde_json::from_str(text).map_err(|_| NotAConfig)?;
    let settings = settings.as_object().ok_or(NotAConfig)?;
    let args = json!(command.args);
    let wanted = json!({ "command": command.command, "args": args });

    // Written into the text itself, so the user's key order, numbers and
    // layout stay as they are.
    let Some(servers) = settings.get("mcpServers") else {
        let servers = json!({ SERVER_NAME: wanted });
        let new = json_edit::set(text, &[], "mcpServers", &servers).ok_or(NotAConfig)?;
        return Ok((None, new));
    };
    let entry = servers.as_object().ok_or(NotAConfig)?.get(SERVER_NAME);
    let Some(settings) = entry.and_then(Value::as_object) else {
        let new = json_edit::set(text, &["mcpServers"], SERVER_NAME, &wanted).ok_or(NotAConfig)?;
        return Ok((entry.map(|_| false), new));
    };
    // Several AI apps switch a server off with this flag; the user who
    // presses Connect wants it on.
    let disabled = settings.get("disabled") == Some(&json!(true));
    let found = settings.get("command") == wanted.get("command")
        && settings.get("args") == Some(&args)
        && !disabled;
    let mut new = text.to_owned();
    let mut set = |key: &str, value: &Value| -> Result<(), NotAConfig> {
        new = json_edit::set(&new, &["mcpServers", SERVER_NAME], key, value).ok_or(NotAConfig)?;
        Ok(())
    };
    set("command", &wanted["command"])?;
    set("args", &args)?;
    if disabled {
        set("disabled", &json!(false))?;
    }
    Ok((Some(found), new))
}

fn toml_entry(text: &str, command: &ServerCommand) -> Result<(Option<bool>, String), NotAConfig> {
    use toml_edit::{Array, DocumentMut, Item, Table};
    let mut config: DocumentMut = text.parse().map_err(|_| NotAConfig)?;
    let implicit = || {
        let mut table = Table::new();
        table.set_implicit(true);
        Item::Table(table)
    };
    let servers = config
        .entry("mcp_servers")
        .or_insert_with(implicit)
        .as_table_like_mut()
        .ok_or(NotAConfig)?;
    let found = servers.get(SERVER_NAME).map(|entry| {
        let args = entry.get("args").and_then(Item::as_array);
        entry.get("enabled").and_then(Item::as_bool) != Some(false)
            && entry.get("command").and_then(Item::as_str) == Some(command.command.as_str())
            && args.is_some_and(|args| {
                args.iter()
                    .map(toml_edit::Value::as_str)
                    .eq(command.args.iter().map(|arg| Some(arg.as_str())))
            })
    });
    let entry = servers.entry(SERVER_NAME).or_insert(toml_edit::table());
    if !entry.is_table_like() {
        *entry = toml_edit::table();
    }
    let entry = entry.as_table_like_mut().expect("made a table");
    entry.insert("command", toml_edit::value(command.command.as_str()));
    entry.insert(
        "args",
        toml_edit::value(command.args.iter().map(String::as_str).collect::<Array>()),
    );
    // Codex switches a server off with `enabled = false`.
    if entry.get("enabled").and_then(Item::as_bool) == Some(false) {
        entry.insert("enabled", toml_edit::value(true));
    }
    Ok((found, config.to_string()))
}

#[cfg(test)]
mod tests {
    use super::*;

    fn scratch(name: &str) -> PathBuf {
        let dir =
            std::env::temp_dir().join(format!("splatno-assistants-{name}-{}", std::process::id()));
        let _ = fs::remove_dir_all(&dir);
        fs::create_dir_all(&dir).expect("test step");
        dir
    }

    fn command(program: &str) -> ServerCommand {
        ServerCommand::new(Path::new(program))
    }

    #[test]
    fn the_server_is_added_beside_the_others_and_moved_with_the_app() {
        let dir = scratch("claude-config");
        let config = [dir.join(CLAUDE_CONFIG)];
        fs::write(
            &config[0],
            r#"{ "mcpServers": { "files": { "command": "npx", "args": ["fs"] } }, "theme": "dark" }"#,
        )
        .expect("test step");
        let app = dir.join("Splatno/splatno-app.exe");
        let server = ServerCommand::new(&app);
        assert_eq!(
            state_in(Format::Json, &config, &server),
            ConnectionState::NotConnected
        );
        assert_eq!(
            connect_in(Format::Json, &config, &server).expect("test step"),
            ConnectChange::Added
        );
        assert_eq!(
            connect_in(Format::Json, &config, &server).expect("test step"),
            ConnectChange::Unchanged
        );
        let written: Value =
            serde_json::from_str(&fs::read_to_string(&config[0]).expect("test step"))
                .expect("test step");
        assert_eq!(
            written,
            json!({
                "mcpServers": {
                    "files": { "command": "npx", "args": ["fs"] },
                    "splatno": { "command": app, "args": ["mcp"] },
                },
                "theme": "dark",
            })
        );
        assert_eq!(
            serde_json::from_str::<Value>(&server.json_config()).expect("test step")["mcpServers"],
            json!({ "splatno": written["mcpServers"]["splatno"] })
        );
        let moved = ServerCommand::new(&dir.join("moved/splatno-app.exe"));
        assert_eq!(
            state_in(Format::Json, &config, &moved),
            ConnectionState::Outdated
        );
        assert_eq!(
            connect_in(Format::Json, &config, &moved).expect("test step"),
            ConnectChange::Updated
        );
        assert_eq!(
            state_in(Format::Json, &config, &moved),
            ConnectionState::Connected
        );
    }

    #[cfg(unix)]
    #[test]
    fn connecting_keeps_an_owner_only_file_owner_only() {
        use std::os::unix::fs::PermissionsExt as _;
        let dir = scratch("claude-config-mode");
        let config = [dir.join(CLAUDE_CONFIG)];
        fs::write(&config[0], "{}").expect("test step");
        fs::set_permissions(&config[0], fs::Permissions::from_mode(0o600)).expect("test step");
        connect_in(Format::Json, &config, &command("/opt/splatno")).expect("test step");
        let mode = fs::metadata(&config[0])
            .expect("test step")
            .permissions()
            .mode();
        assert_eq!(mode & 0o777, 0o600);
    }

    #[test]
    fn a_config_with_a_byte_order_mark_is_read() {
        let dir = scratch("claude-config-bom");
        let config = [dir.join(CLAUDE_CONFIG)];
        fs::write(&config[0], "\u{feff}{ \"theme\": \"dark\" }").expect("test step");
        assert_eq!(
            connect_in(Format::Json, &config, &command("/opt/splatno")).expect("test step"),
            ConnectChange::Added
        );
        let written: Value =
            serde_json::from_str(&fs::read_to_string(&config[0]).expect("test step"))
                .expect("test step");
        assert_eq!(written["theme"], "dark");
    }

    #[test]
    fn claude_code_command_leaves_a_plain_path_bare() {
        assert_eq!(
            command("/Applications/Splatno.app/Contents/MacOS/splatno-desktop")
                .claude_code_command_for(Shell::Unix),
            "claude mcp add --scope user splatno -- /Applications/Splatno.app/Contents/MacOS/splatno-desktop mcp"
        );
    }

    #[test]
    fn claude_code_command_quotes_shell_characters_on_unix() {
        assert_eq!(
            command("/Users/me/R&D $x/it's/splatno").claude_code_command_for(Shell::Unix),
            "claude mcp add --scope user splatno -- '/Users/me/R&D $x/it'\\''s/splatno' mcp"
        );
    }

    #[test]
    fn claude_code_command_double_quotes_on_windows() {
        assert_eq!(
            command("C:\\Program Files\\J&K\\Splatno.exe").claude_code_command_for(Shell::Windows),
            "claude mcp add --scope user splatno -- \"C:\\Program Files\\J&K\\Splatno.exe\" mcp"
        );
    }

    #[test]
    fn a_relative_database_path_is_written_as_an_absolute_one() {
        let mut server = command("/app/splatno");
        server.args.extend(["--db".into(), "my.db".into()]);
        let absolute = std::path::absolute("my.db").expect("absolute");
        let absolute = absolute.to_str().expect("utf-8");
        let config: Value = serde_json::from_str(&server.json_config()).expect("json");
        assert_eq!(
            config["mcpServers"]["splatno"]["args"],
            json!(["mcp", "--db", absolute])
        );
        assert!(server.claude_code_command().contains(absolute));
        assert_eq!(server.with_absolute_database().args[2], absolute);
        // The plain command stays as it is.
        assert_eq!(command("/s").with_absolute_database(), command("/s"));
    }

    #[test]
    fn connecting_leaves_the_rest_of_a_json_file_byte_for_byte() {
        let dir = scratch("order");
        let config = [dir.join(CLAUDE_CONFIG)];
        let text = r#"{
    "zeta": 12345678901234567890123,
    "mcpServers": {
        "files": { "command": "npx", "args": ["fs"] }
    },
    "alpha": 1.50
}
"#;
        fs::write(&config[0], text).expect("test step");
        let server = command("/s");
        connect_in(Format::Json, &config, &server).expect("connect");
        let written = fs::read_to_string(&config[0]).expect("read");
        let (before, after) = text.split_once("] }\n").expect("split");
        assert!(written.starts_with(before), "{written}");
        assert!(written.ends_with(after), "{written}");
        assert_eq!(
            state_in(Format::Json, &config, &server),
            ConnectionState::Connected
        );
        connect_in(Format::Json, &config, &command("/moved")).expect("connect");
        assert_eq!(
            fs::read_to_string(&config[0]).expect("read"),
            written.replace("/s\"", "/moved\"")
        );
        let _ = fs::remove_dir_all(dir);
    }

    #[test]
    fn a_switched_off_entry_is_not_connected_and_connecting_switches_it_on() {
        let dir = scratch("disabled");
        for (format, name, text, on) in [
            (
                Format::Json,
                "a.json",
                r#"{"mcpServers": {"splatno": {"command": "/s", "args": ["mcp"], "disabled": true}}}"#,
                r#"{"mcpServers": {"splatno": {"command": "/s", "args": ["mcp"], "disabled": false}}}"#,
            ),
            (
                Format::Toml,
                "a.toml",
                "[mcp_servers.splatno]\ncommand = \"/s\"\nargs = [\"mcp\"]\nenabled = false\n",
                "[mcp_servers.splatno]\ncommand = \"/s\"\nargs = [\"mcp\"]\nenabled = true\n",
            ),
        ] {
            let config = [dir.join(name)];
            fs::write(&config[0], text).expect("test step");
            assert_eq!(
                state_in(format, &config, &command("/s")),
                ConnectionState::Outdated
            );
            assert_eq!(
                connect_in(format, &config, &command("/s")).expect("connect"),
                ConnectChange::Updated
            );
            assert_eq!(fs::read_to_string(&config[0]).expect("read"), on);
            assert_eq!(
                state_in(format, &config, &command("/s")),
                ConnectionState::Connected
            );
        }
        let _ = fs::remove_dir_all(dir);
    }

    #[test]
    fn a_hand_pasted_entry_keeps_its_other_settings() {
        let dir = scratch("claude-config-env");
        let config = [dir.join(CLAUDE_CONFIG)];
        fs::write(
            &config[0],
            r#"{ "mcpServers": { "splatno": { "command": "/old", "args": ["mcp"], "env": { "TECTORA_PROJECTS_DIR": "/jobs" } } } }"#,
        )
        .expect("test step");
        assert_eq!(
            state_in(Format::Json, &config, &command("/t")),
            ConnectionState::Outdated
        );
        assert_eq!(
            connect_in(Format::Json, &config, &command("/t")).expect("test step"),
            ConnectChange::Updated
        );
        let written: Value =
            serde_json::from_str(&fs::read_to_string(&config[0]).expect("test step"))
                .expect("test step");
        assert_eq!(
            written["mcpServers"]["splatno"],
            json!({ "command": "/t", "args": ["mcp"], "env": { "TECTORA_PROJECTS_DIR": "/jobs" } })
        );
    }

    #[test]
    fn a_file_that_is_no_configuration_is_left_as_it_is() {
        let dir = scratch("broken");
        let config = [dir.join(CLAUDE_CONFIG)];
        for text in ["{ broken", "[1]", r#"{ "mcpServers": [] }"#] {
            fs::write(&config[0], text).expect("test step");
            assert_eq!(
                state_in(Format::Json, &config, &command("/t")),
                ConnectionState::NotConnected,
                "{text}"
            );
            assert!(
                matches!(
                    connect_in(Format::Json, &config, &command("/t")),
                    Err(ConnectError::NotAConfig(_))
                ),
                "{text}"
            );
            assert_eq!(fs::read_to_string(&config[0]).expect("test step"), text);
        }
        fs::write(&config[0], [0xff, 0xfe, 0x00]).expect("test step");
        assert!(matches!(
            connect_in(Format::Json, &config, &command("/t")),
            Err(ConnectError::NotAConfig(_))
        ));
        let config = [dir.join("config.toml")];
        for text in ["model = ", "mcp_servers = 3"] {
            fs::write(&config[0], text).expect("test step");
            assert!(
                matches!(
                    connect_in(Format::Toml, &config, &command("/t")),
                    Err(ConnectError::NotAConfig(_))
                ),
                "{text}"
            );
            assert_eq!(fs::read_to_string(&config[0]).expect("test step"), text);
        }
    }

    #[test]
    fn a_first_configuration_is_made_with_its_folder() {
        let dir = scratch("first");
        let config = [dir.join(".gemini/config/mcp_config.json")];
        let app = command("/Applications/Splatno.app/Contents/MacOS/splatno-app");
        assert_eq!(
            connect_in(Format::Json, &config, &app).expect("test step"),
            ConnectChange::Added
        );
        assert_eq!(
            state_in(Format::Json, &config, &app),
            ConnectionState::Connected
        );
        let config = [dir.join(".codex/config.toml")];
        connect_in(Format::Toml, &config, &command("/t")).expect("test step");
        assert_eq!(
            fs::read_to_string(&config[0]).expect("test step"),
            "[mcp_servers.splatno]\ncommand = \"/t\"\nargs = [\"mcp\"]\n"
        );
    }

    #[test]
    fn codex_gets_a_table_and_keeps_its_comments_and_other_servers() {
        let dir = scratch("codex-config");
        let config = [dir.join("config.toml")];
        let before = "# My settings\nmodel = \"gpt-5\"\n\n[mcp_servers.docs]\ncommand = \"npx\" # the docs server\nargs = [\"docs\"]\n";
        fs::write(&config[0], before).expect("test step");
        let app = command("C:\\Program Files\\Splatno\\splatno-app.exe");
        assert_eq!(
            state_in(Format::Toml, &config, &app),
            ConnectionState::NotConnected
        );
        assert_eq!(
            connect_in(Format::Toml, &config, &app).expect("test step"),
            ConnectChange::Added
        );
        let written = fs::read_to_string(&config[0]).expect("test step");
        assert!(written.starts_with(before), "{written}");
        let parsed: toml_edit::DocumentMut = written.parse().expect("test step");
        assert_eq!(
            parsed["mcp_servers"]["splatno"]["command"].as_str(),
            Some("C:\\Program Files\\Splatno\\splatno-app.exe")
        );
        assert_eq!(
            state_in(Format::Toml, &config, &app),
            ConnectionState::Connected
        );
        assert_eq!(
            connect_in(Format::Toml, &config, &app).expect("test step"),
            ConnectChange::Unchanged
        );
        fs::write(
            &config[0],
            "[mcp_servers.splatno]\ncommand = \"/old\"\nargs = [\"mcp\"]\nstartup_timeout_sec = 30\n",
        )
        .expect("test step");
        assert_eq!(
            connect_in(Format::Toml, &config, &command("/t")).expect("test step"),
            ConnectChange::Updated
        );
        assert_eq!(
            fs::read_to_string(&config[0]).expect("test step"),
            "[mcp_servers.splatno]\ncommand = \"/t\"\nargs = [\"mcp\"]\nstartup_timeout_sec = 30\n"
        );
    }

    /// The folders of a Windows user: the roaming and the local application
    /// data, and a packaged Claude Desktop's copy of the roaming one.
    fn windows_user(name: &str) -> (PathBuf, PathBuf, PathBuf) {
        let dir = scratch(name);
        let (roaming, local) = (dir.join("Roaming"), dir.join("Local"));
        let packaged = local
            .join("Packages/Claude_pzs8sxrjxfjjc/LocalCache/Roaming")
            .join(CLAUDE_FOLDER);
        fs::create_dir_all(&roaming).expect("test step");
        fs::create_dir_all(
            local
                .join("Packages/Microsoft.WindowsCalculator_8wekyb3d8bbwe/LocalCache/Roaming")
                .join(CLAUDE_FOLDER),
        )
        .expect("test step");
        (roaming, local, packaged)
    }

    fn found(roaming: &Path, local: &Path) -> Vec<PathBuf> {
        windows_claude_configs(Some(roaming), Some(local))
    }

    #[test]
    fn on_windows_the_classic_and_the_packaged_claude_desktop_are_both_found() {
        let (roaming, local, packaged) = windows_user("claude-windows");
        let real = roaming.join(CLAUDE_FOLDER);
        assert_eq!(
            found(&roaming, &local),
            Vec::<PathBuf>::new(),
            "not installed"
        );
        assert_eq!(windows_claude_configs(None, None), Vec::<PathBuf>::new());
        fs::create_dir_all(&packaged).expect("test step");
        assert_eq!(
            found(&roaming, &local),
            [packaged.join(CLAUDE_CONFIG)],
            "packaged, started once"
        );
        fs::create_dir_all(&real).expect("test step");
        assert_eq!(
            found(&roaming, &local),
            [real.join(CLAUDE_CONFIG), packaged.join(CLAUDE_CONFIG)],
            "both, neither file written yet"
        );
        fs::write(real.join(CLAUDE_CONFIG), "{}").expect("test step");
        assert_eq!(
            found(&roaming, &local),
            [real.join(CLAUDE_CONFIG)],
            "the packaged app reads the real file while its copy has none"
        );
        fs::write(packaged.join(CLAUDE_CONFIG), "").expect("test step");
        assert_eq!(
            found(&roaming, &local),
            [real.join(CLAUDE_CONFIG), packaged.join(CLAUDE_CONFIG)],
            "its own file hides the real one"
        );
    }

    #[test]
    fn a_current_packaged_claude_desktop_is_found_in_its_data_folder() {
        let (roaming, local, packaged) = windows_user("claude-windows-data");
        let data = local.join(CLAUDE_DATA).join("claude_pzs8sxrjxfjjc");
        fs::create_dir_all(&data).expect("test step");
        fs::create_dir_all(local.join(CLAUDE_DATA).join("logs")).expect("test step");
        assert_eq!(found(&roaming, &local), [data.join(CLAUDE_CONFIG)]);
        let real = roaming.join(CLAUDE_FOLDER);
        fs::create_dir_all(&real).expect("test step");
        fs::write(real.join(CLAUDE_CONFIG), "{}").expect("test step");
        fs::create_dir_all(&packaged).expect("test step");
        fs::write(packaged.join(CLAUDE_CONFIG), "{}").expect("test step");
        assert_eq!(
            found(&roaming, &local),
            [
                real.join(CLAUDE_CONFIG),
                packaged.join(CLAUDE_CONFIG),
                data.join(CLAUDE_CONFIG)
            ]
        );
    }

    #[test]
    fn a_packaged_claude_desktop_is_known_by_its_package_name_in_any_case() {
        let (roaming, local, _) = windows_user("claude-windows-names");
        let copy = |package: &str| {
            local
                .join("Packages")
                .join(package)
                .join("LocalCache/Roaming")
                .join(CLAUDE_FOLDER)
        };
        for package in ["CLAUDE_pzs8sxrjxfjjc", "ClaudeHelper_pzs8sxrjxfjjc"] {
            fs::create_dir_all(copy(package)).expect("test step");
        }
        assert_eq!(
            found(&roaming, &local),
            [copy("CLAUDE_pzs8sxrjxfjjc").join(CLAUDE_CONFIG)]
        );
    }

    #[test]
    fn antigravity_and_codex_are_known_by_their_folders() {
        let home = scratch("installed");
        let codex_home = home.join("codex-home");
        let files = |assistant: Assistant, codex_home_set: bool| {
            assistant.config_files_with(&|name| match name {
                "HOME" | "USERPROFILE" => Some(home.clone()),
                "CODEX_HOME" if codex_home_set => Some(codex_home.clone()),
                _ => None,
            })
        };
        assert_eq!(files(Assistant::Antigravity, false), Vec::<PathBuf>::new());
        assert_eq!(files(Assistant::Codex, false), Vec::<PathBuf>::new());
        fs::create_dir_all(home.join(".gemini")).expect("test step");
        fs::create_dir_all(home.join(".codex")).expect("test step");
        assert_eq!(
            files(Assistant::Antigravity, false),
            [home.join(".gemini").join("config").join("mcp_config.json")]
        );
        assert_eq!(
            files(Assistant::Codex, false),
            [home.join(".codex").join("config.toml")]
        );
        assert_eq!(
            files(Assistant::Codex, true),
            Vec::<PathBuf>::new(),
            "CODEX_HOME not there"
        );
        fs::create_dir_all(&codex_home).expect("test step");
        assert_eq!(
            files(Assistant::Codex, true),
            [codex_home.join("config.toml")]
        );
    }

    #[cfg(unix)]
    #[test]
    fn a_linked_configuration_is_written_where_the_link_leads_keeping_its_mode() {
        use std::os::unix::fs::{PermissionsExt, symlink};
        let dir = scratch("link");
        let dotfiles = dir.join("dotfiles");
        fs::create_dir_all(&dotfiles).expect("test step");
        let (real, link) = (dotfiles.join("config.toml"), dir.join("config.toml"));
        fs::write(&real, "model = \"gpt-5\"\n").expect("test step");
        fs::set_permissions(&real, fs::Permissions::from_mode(0o600)).expect("test step");
        symlink(&real, &link).expect("test step");
        assert_eq!(
            connect_in(Format::Toml, std::slice::from_ref(&link), &command("/t"))
                .expect("test step"),
            ConnectChange::Added
        );
        assert!(
            fs::symlink_metadata(&link)
                .expect("test step")
                .file_type()
                .is_symlink()
        );
        assert!(
            fs::read_to_string(&real)
                .expect("test step")
                .contains("[mcp_servers.splatno]")
        );
        assert_eq!(
            fs::metadata(&real).expect("test step").permissions().mode() & 0o777,
            0o600
        );
    }

    #[test]
    fn connecting_writes_every_file_claude_desktop_may_read_or_none() {
        let (roaming, local, packaged) = windows_user("claude-windows-connect");
        let real = roaming.join(CLAUDE_FOLDER);
        fs::create_dir_all(&real).expect("test step");
        fs::create_dir_all(&packaged).expect("test step");
        fs::write(
            packaged.join(CLAUDE_CONFIG),
            r#"{ "preferences": { "menuBarEnabled": false } }"#,
        )
        .expect("test step");
        let configs = found(&roaming, &local);
        let app = command("C:/Splatno/splatno-app.exe");
        assert_eq!(
            connect_in(Format::Json, &configs, &app).expect("test step"),
            ConnectChange::Added
        );
        assert_eq!(
            state_in(Format::Json, &configs, &app),
            ConnectionState::Connected
        );
        let kept: Value = serde_json::from_str(
            &fs::read_to_string(packaged.join(CLAUDE_CONFIG)).expect("test step"),
        )
        .expect("test step");
        assert_eq!(kept["preferences"], json!({ "menuBarEnabled": false }));
        fs::write(real.join(CLAUDE_CONFIG), "[1]").expect("test step");
        let before = fs::read_to_string(packaged.join(CLAUDE_CONFIG)).expect("test step");
        assert!(matches!(
            connect_in(Format::Json, &configs, &command("D:/splatno-app.exe")),
            Err(ConnectError::NotAConfig(_))
        ));
        assert_eq!(
            fs::read_to_string(packaged.join(CLAUDE_CONFIG)).expect("test step"),
            before,
            "nothing written"
        );
    }
}
