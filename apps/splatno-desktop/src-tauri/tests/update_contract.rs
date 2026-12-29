//! What the updater's configuration, commands and wording promise
//! (ADR-0004). These read the files as text, so a change that quietly opens
//! the window's permissions or the update channel fails here. The update
//! logic itself is tested in `src/updates/tests.rs`.

use std::path::{Path, PathBuf};

use base64::Engine;
use serde_json::{Value, json};

const COMMANDS: [&str; 5] = [
    "update_status",
    "check_for_update",
    "install_update",
    "set_update_check",
    "open_update_page",
];

fn crate_file(parts: &[&str]) -> PathBuf {
    let root = Path::new(env!("CARGO_MANIFEST_DIR"));
    parts
        .iter()
        .fold(root.to_owned(), |path, part| path.join(part))
}

fn text(parts: &[&str]) -> String {
    let path = crate_file(parts);
    let text = std::fs::read_to_string(&path)
        .unwrap_or_else(|error| panic!("{}: {error}", path.display()));
    text.replace("\r\n", "\n")
}

fn json_file(parts: &[&str]) -> Value {
    serde_json::from_str(&text(parts)).expect("JSON")
}

/// Development builds and CI use this file alone: with no updater in it no
/// such build can ask for an update.
#[test]
fn the_ordinary_config_has_no_updater() {
    let config = json_file(&["tauri.conf.json"]);
    assert_eq!(config.pointer("/plugins/updater"), None);
    assert_eq!(config.pointer("/bundle/createUpdaterArtifacts"), None);
}

/// Compared as a whole: `dangerous*` options and `allowDowngrades` would be
/// new keys.
#[test]
fn the_release_config_asks_only_this_repository_and_wants_signed_versions() {
    let config = json_file(&["tauri.release.conf.json"]);
    let mut updater = config
        .pointer("/plugins/updater")
        .expect("plugins.updater in tauri.release.conf.json")
        .clone();
    let key = updater
        .as_object_mut()
        .and_then(|updater| updater.remove("pubkey"))
        .expect("pubkey");
    assert_eq!(
        updater,
        json!({
            "endpoints": [
                "https://github.com/jakubkodajek/splatno/releases/latest/download/latest.json"
            ],
            "requireSignedVersion": true,
            "windows": { "installMode": "passive" }
        })
    );

    // Empty until Jakub has made the key; a half-pasted one is an error.
    let key = key.as_str().expect("pubkey is a text");
    if !key.is_empty() {
        let decoded = base64::engine::general_purpose::STANDARD
            .decode(key)
            .expect("pubkey is base64");
        let decoded = String::from_utf8(decoded).expect("pubkey is a text");
        let lines: Vec<&str> = decoded.lines().collect();
        assert_eq!(lines.len(), 2, "{decoded}");
        assert!(
            lines[1].starts_with("RW") && lines[1].len() == 56,
            "{decoded}"
        );
    }
}

/// The window calls our commands and gets no permission of a plugin.
#[test]
fn the_window_gets_no_plugin_permission() {
    let folder = crate_file(&["capabilities"]);
    let files: Vec<_> = std::fs::read_dir(folder)
        .expect("capabilities")
        .map(|entry| entry.expect("entry").file_name())
        .collect();
    assert_eq!(files, ["main.json"]);
    let capability = json_file(&["capabilities", "main.json"]);
    assert_eq!(capability["permissions"], json!(["default"]));
    assert_eq!(capability.get("remote"), None);

    let csp = &json_file(&["tauri.conf.json"])["app"]["security"]["csp"];
    assert_eq!(csp["connect-src"], "ipc: http://ipc.localhost");
    let release = json_file(&["tauri.release.conf.json"]);
    assert_eq!(release.get("app"), None, "the release keeps the CSP");
}

/// `src/lib.rs` compares the three lists of commands with each other; this
/// says that the update commands are in them and that the window uses them.
#[test]
fn the_update_commands_are_registered_and_called() {
    let lib = text(&["src", "lib.rs"]);
    let api = text(&["..", "src", "lib", "api.ts"]);
    let missing: Vec<&str> = COMMANDS
        .into_iter()
        .filter(|command| {
            !lib.contains(&format!("commands::updates::{command},"))
                || !api.contains(&format!("(\"{command}\""))
        })
        .collect();
    assert!(missing.is_empty(), "not in lib.rs or api.ts: {missing:?}");
}

/// Without a sentence the window shows "Neznámá chyba".
#[test]
fn every_update_code_is_worded() {
    let catalog = text(&["..", "src", "lib", "i18n", "cs.ts"]);
    let (_, rest) = catalog.split_once("  errors: {").expect("errors");
    let (errors, _) = rest.split_once("  issueText: {").expect("end of errors");
    let missing: Vec<&str> = [
        "update_not_configured",
        "update_offline",
        "update_no_release",
        "update_invalid",
        "update_signature_invalid",
        "update_in_progress",
        "update_not_offered",
        "update_busy",
        "update_installing",
        "update_not_writable",
        "update_install_failed",
        "update_page_not_opened",
    ]
    .into_iter()
    .filter(|code| !errors.contains(&format!("\n    {code}:")))
    .collect();
    assert!(missing.is_empty(), "no wording in cs.ts: {missing:?}");
}

/// On Windows the plugin runs this hook before it starts the installer, and
/// its default hides every window. If the installer then does not start, the
/// app would go on without one. Only the text can be checked here: the hook
/// exists on Windows alone and needs a real installer.
#[test]
fn a_failed_installer_start_leaves_the_window_open() {
    let updates = text(&["src", "updates.rs"]);
    let (_, builder) = updates.split_once(".updater_builder()").expect("builder");
    let (builder, _) = builder.split_once(".build()").expect("build");
    assert!(builder.contains(".on_before_exit(|| ())"), "{builder}");
}

/// What an AI app starts must not be able to reach the updater
/// (`splatno mcp` runs as `Actor::Mcp`).
#[test]
fn the_mcp_server_and_core_do_not_know_the_updater() {
    for name in ["splatno-mcp", "splatno-core", "splatno-cli"] {
        let manifest = text(&["..", "..", "..", "crates", name, "Cargo.toml"]);
        assert!(!manifest.contains("tauri"), "{name} depends on Tauri");
    }
}
