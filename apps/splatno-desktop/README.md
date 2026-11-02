# splatno-desktop

The Splatno desktop app: Tauri 2 with a Svelte 5 + TypeScript frontend. It
is the only place where invoices are issued and AI requests are approved.

## Layout

```
src-tauri/            Rust side
  build.rs            list of commands for Tauri's access control
  permissions/app.toml   the commands the window may call
  capabilities/main.json grants that set to the "main" window, nothing else
  src/commands/       one module per screen; each command calls splatno-core
  src/forms.rs        turns typed text ("1 234,50") into core input
  src/error.rs        the error shape sent to the window (codes, no sentences)
  examples/demo_db.rs creates a database with made-up demo data
src/                  frontend
  lib/api.ts          the only file that calls invoke(); typed wrappers
  lib/types.ts        TypeScript mirrors of the Rust types
  lib/i18n/cs.ts      every UI string, plus translations of core error codes
  lib/format.ts       display formatting (money, dates); no arithmetic
  styles/tokens.css   design tokens from the spec
  screens/            Dashboard, Invoices, InvoiceEditor, Contacts, Approvals, Settings
scripts/check-contrast.mjs   WCAG contrast check of the tokens (runs in CI)
```

## Rules

- No business logic in TypeScript. Totals, validation, VAT and flat-tax
  figures, overdue status: all come from `splatno-core` through commands.
- Commands always act as `Actor::Gui`; this crate is the only one that does.
- Adding a command takes three edits: `build.rs`, `generate_handler!` in
  `src/lib.rs`, and `permissions/app.toml`. Without the permission the window
  cannot call it.
- No `{@html}`, no inline `style="…"` attributes (the CSP blocks them); use
  `style:` directives, which go through CSSOM.
- Colours only from `tokens.css`. No shadows, gradients or radius above 4 px.

## Running

Prerequisites: Rust 1.90+, Node 22, and on Linux the WebKitGTK libraries
listed in the CI workflow (`TAURI_LINUX_DEPS`).

```sh
npm ci
npm run tauri dev            # dev server + window, uses the real database

# or try it on demo data
cargo run -p splatno-desktop --example demo_db -- /tmp/splatno-demo.db
SPLATNO_DB=/tmp/splatno-demo.db npm run tauri dev
```

The database lives in the platform data directory (see `splatno info`);
`SPLATNO_DB` points the app at another file.

Checks: `npm run check` (svelte-check), `npm run check:contrast`,
`npm run build`, then `cargo clippy --workspace --all-targets --all-features`.

## Security settings

- CSP (`tauri.conf.json`): `default-src 'self'`, scripts and styles only from
  the app bundle, no `unsafe-inline`/`unsafe-eval`, `object-src 'none'`,
  `frame-src blob:` only for the PDF preview, IPC as the only connection.
- No Tauri plugin is exposed to the window. `tauri-plugin-opener` is used
  from Rust only (to open an issued PDF in the system viewer).
- `withGlobalTauri` is off and `freezePrototype` is on.
- The ARES lookup runs in Rust; the IČO is checksum-validated before it is
  put into the URL.

## Not done yet

- PDF preview and "Open PDF" answer `pdf_not_available` until the PDF
  milestone lands; see `src-tauri/src/commands/documents.rs`.
- English UI and the dark theme are v1 (the catalog type and token names are
  ready for them).
- The UI font falls back to the system font until Inter is bundled with the
  PDF template's font files.
