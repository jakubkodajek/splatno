// Hide the console window on Windows release builds.
#![cfg_attr(not(debug_assertions), windows_subsystem = "windows")]

fn main() {
    // `Splatno mcp` serves the MCP server for AI apps on stdin/stdout and
    // opens no window, so the installed app is all a user needs to connect
    // Claude & co. (Settings › Připojit AI writes this command for them).
    //
    // `splatno-desktop run-due` does the scheduled work and exits, also
    // without a window: the installers do not contain the CLI, so the OS
    // scheduler starts this executable (docs/scheduling.md).
    let mut args = std::env::args_os().skip(1);
    match args.next() {
        Some(arg) if arg == splatno_mcp::MCP_ARG => {
            std::process::exit(splatno_desktop_lib::serve_mcp(args.collect()));
        }
        Some(arg) if arg == splatno_desktop_lib::RUN_DUE_ARG => {
            std::process::exit(splatno_desktop_lib::run_due(args.collect()));
        }
        _ => {}
    }
    splatno_desktop_lib::run();
}
