---
name: splatno-verify
description: Runs Splatno's local checks (rustfmt, clippy, tests, cargo-deny, MSRV) before a commit or pull request, and says what each one catches and how to keep the build working on Linux, Windows and macOS. Use when asked to verify, test or check a change, or before opening a PR.
---

# Verify a Splatno change

Run the checks from the repository root. CI (`.github/workflows/ci.yml`)
runs the same ones on Linux, Windows and macOS, so a PR should be green
locally first.

## Setup (once per machine or container)

- Rust stable from rustup. SQLite is compiled in (`rusqlite` with
  `bundled`), so nothing else is needed for the core and the CLI.
- `cargo install cargo-deny --locked` for the dependency audit.
- The desktop app is a workspace member, so the workspace commands also
  need the Tauri system libraries on Linux (`TAURI_LINUX_DEPS` in
  `.github/workflows/ci.yml`) and Node.js 22 with a built frontend
  (`npm ci && npm run build` in `apps/splatno-desktop`). Without them, run
  `make test-core` (core and CLI only) and say that the desktop crate was
  not built.

## Checks, in order

1. `cargo fmt --all --check` (run `cargo fmt --all` to fix).
2. `cargo clippy --workspace --all-targets --all-features --locked -- -D warnings`
   The workspace lints in `Cargo.toml` warn on `unwrap`, `dbg!`, `todo!`
   and `println!`; with `-D warnings` they fail. `unsafe` is forbidden.
   Allow a lint only on the one item that needs it, with a comment why.
3. `cargo test --workspace --all-features --locked`
   Unit tests, integration tests against real SQLite files, the schema
   trigger tests (`tests/schema.rs`) and the two-connection concurrency
   test. A failing trigger test means an issued invoice could change:
   fix the code, never the test.
4. `cargo deny check advisories bans licenses sources`
   Needed when `Cargo.toml` or `Cargo.lock` changed. A new licence goes
   into `deny.toml` only after checking it is compatible with MIT.
5. Desktop frontend, when `apps/splatno-desktop/src/` changed: `make
   frontend` (svelte-check with `--fail-on-warnings`, the WCAG contrast
   check of the tokens, the production build).
6. Agent files, when `.claude/agents/` or `.claude/skills/` changed:
   `python3 scripts/sync_agents.py --check`.
7. MSRV, when you used a newer language or library feature:
   `cargo +<rust-version from Cargo.toml> check --workspace --all-targets --locked`.

If `--locked` fails, the lock file is out of date: run `cargo build` once,
check the diff of `Cargo.lock`, and commit it.

## Cross-platform traps (CI catches these, but only after a push)

- Paths: build them with `Path::join`, compare `Path`s, never strings with
  `/`. Data locations come from `splatno_core::paths`.
- Temporary files: `tempfile`, never `/tmp`. Windows cannot delete or
  rename a file that is still open: drop connections before cleanup.
- File permissions: Unix-only code (mode 0600) sits behind
  `#[cfg(unix)]` with a Windows branch that compiles.
- Line endings: `.gitattributes` checks text files out with LF on every
  OS; text the code generates at runtime is compared after normalising
  `\r\n`.
- No shelling out to tools that may not exist on every OS.

## Report

Say which checks ran and passed, with the number of tests, and name any
check you skipped and why. Never skip, ignore or loosen a test to get
green, and never add `#[allow]` just to silence clippy.
