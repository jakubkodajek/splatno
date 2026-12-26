// Hide the console window on Windows release builds.
#![cfg_attr(not(debug_assertions), windows_subsystem = "windows")]

fn main() {
    // `Splatno mcp` serves the MCP server for AI apps on stdin/stdout and
    // opens no window, so the installed app is all a user needs to connect
    // Claude & co. (Settings › Připojit AI writes this command for them).
    let mut args = std::env::args_os().skip(1);
    if args.next().is_some_and(|arg| arg == splatno_mcp::MCP_ARG) {
        std::process::exit(splatno_desktop_lib::serve_mcp(args.collect()));
    }
    splatno_desktop_lib::run();
}
