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
  styles/tokens.css   design tokens, light and dark themes
  lib/theme.svelte.ts system / light / dark choice (per machine, localStorage)
  lib/icons.ts        Phosphor icon paths (MIT)
  screens/            Dashboard, Invoices, InvoiceEditor, Contacts, Approvals,
                      Obligations (Hlídač), Payments (Platby), Settings
scripts/check-contrast.mjs   WCAG contrast check of the tokens (runs in CI)
```

## Rules

- No business logic in TypeScript. Totals, validation, VAT and flat-tax
  figures, overdue status: all come from `splatno-core` through commands.
- Commands always act as `Actor::Gui`; this crate is the only one that does.
  Started as `mcp` or `run-due` it has no window and acts as `Mcp` or `Cli`.
- Adding a command takes three edits: `build.rs`, `generate_handler!` in
  `src/lib.rs`, and `permissions/app.toml`. Without the permission the window
  cannot call it. A test in `src/lib.rs` compares the lists.
- No `{@html}`, no inline `style="…"` attributes (the CSP blocks them); use
  `style:` directives, which go through CSSOM.
- Colours, spacing and radius only from `tokens.css`; both themes must pass
  `npm run check:contrast`. Flat surfaces: no shadows or gradients.

## Running

Prerequisites: Rust 1.92+, Node 22, and on Linux the WebKitGTK libraries
listed in the CI workflow (`TAURI_LINUX_DEPS`).

```sh
npm ci
npm run tauri dev            # dev server + window, uses the real database

# or try it on demo data
cargo run -p splatno-desktop --example demo_db -- /tmp/splatno-demo.db
SPLATNO_DB=/tmp/splatno-demo.db npm run tauri dev
```

The demo data in PowerShell on Windows:

```powershell
cargo run -p splatno-desktop --example demo_db -- "$env:TEMP\splatno-demo.db"
$env:SPLATNO_DB = "$env:TEMP\splatno-demo.db"; npm run tauri dev
Remove-Item Env:SPLATNO_DB    # back to the real database in this window
```

The database lives in the platform data directory
([docs/backups.md](../../docs/backups.md#where-the-database-is));
`SPLATNO_DB` points the app at another file.

`splatno-desktop run-due` does the scheduled work without a window, for the OS
scheduler ([docs/scheduling.md](../../docs/scheduling.md)).

Checks: `npm run check` (svelte-check), `npm run check:contrast`,
`npm run build`, then `cargo clippy --workspace --all-targets --all-features`.

## Payment reminders

On start the app runs the scheduled work (recurring drafts, daily backup)
and shows one system notification when invoices are overdue or due today
or tomorrow (`src/notify.rs`, through `tauri-plugin-notification` from Rust
only; the window gets no notification permission). The dashboard lists the
soon-due invoices, and an overdue invoice shows a ready reminder e-mail
(`reminder_text`) next to the normal e-mail text.

## Obligations watchdog (Hlídač)

The Hlídač screen shows core's estimate of income tax, social and health
insurance for the current or previous year (`service::obligations`), the
limits worth watching (decisive amount for a secondary activity, the 23 %
tax band, VAT registration) and the deadlines of the next 120 days. Its
inputs (main or secondary activity, health minimum, tax regime, advances)
are in Settings, section "Odvody a daně". Deadlines in the next 7 days are
highlighted and get a start-up notification next to the payment one.

## Bank payments (Platby)

Settings, section "Napojení na banku", connects an account to Fio; Platby,
the dashboard and the invoice detail show which invoice a payment may belong
to ([docs/bank-sync.md](../../docs/bank-sync.md)). The commands in
`src/commands/bank.rs` that wait for the bank or the keychain run on a second
database connection (`AppState::with_own_db`), so the window stays usable. The
app also downloads once at start, last of the start-up work. The dashboard says
when downloads fail, days are missing or the bank reversed a payment
(`BankNotices.svelte`). It reads the local data again every 30 seconds, but not
while the pointer or the focus is on the bank cards: rows must not move just
before a click that cannot be taken back.

An error that names a movement carries its booking day in `CommandError.day`
(`src/error.rs`); every other error is only a code.

The token goes from the window to the keychain and never back. Text from the
bank is untrusted: `MovementInfo.svelte` shows it as plain text.

`demo_db` fills the demo account from a fake bank. Its token is not in your
keychain, so on demo data the app does not contact Fio: an hour after 8:00 UTC
of the demo day its start-up download ends with "token missing", or "keychain
not available" without a Secret Service, and Settings shows that error. Do not
save a token on demo data; the next download would go to the real bank.

## Updates (Aktualizace)

A release build with a public key in `tauri.release.conf.json` looks for a
newer release once per start and on the button in Settings, and installs it
only when the user asks ([docs/releasing.md](../../docs/releasing.md),
[ADR-0004](../../docs/adr/0004-in-app-updates.md)). A development build has no
updater: the plugin is not registered, because without its configuration the
app would not start. The window gets no events, so `lib/updates.svelte.ts`
asks `update_status` while something runs. During an install
`UpdateProgress.svelte` covers the window and `App.svelte` makes the rest
`inert`, because the app restarts without asking. `src/updates.rs` takes the network
and the installer through the trait `Source`, which the tests fake.

An app started with `SPLATNO_DB` may open the default database after an update
on Windows, because the installer starts it again.

## Security settings

- CSP (`tauri.conf.json`): `default-src 'self'`, scripts and styles only from
  the app bundle, no `unsafe-inline`/`unsafe-eval`, `object-src 'none'`,
  no frames, IPC as the only connection. The PDF preview arrives as PNG pages
  (`data:` images), because WebKitGTK on Linux cannot show a PDF inline.
- No Tauri plugin is exposed to the window. `tauri-plugin-opener` is used
  from Rust only (to open an issued PDF in the system viewer or the release
  page in the browser), and so is `tauri-plugin-updater`.
- `withGlobalTauri` is off and `freezePrototype` is on.
- The ARES lookup runs in Rust; the IČO is checksum-validated before it is
  put into the URL. The requests to Fio run in Rust too, so the CSP needs
  no exception.

## Not done yet

- English UI is v1 (the catalog type is ready for it).

## Screenshots without a window

`examples/record_fixtures.rs` records what the read-only commands return
for a database; `scripts/screenshots.mjs` loads the Vite dev server in
headless Chrome with Tauri's IPC answered from that file:

```sh
cargo run -p splatno-desktop --example demo_db -- /tmp/demo.db
cargo run -p splatno-desktop --example record_fixtures -- /tmp/demo.db /tmp/fixtures.json
npm run dev &                                  # Vite on 127.0.0.1:5173
npm install --no-save playwright-core          # uses the installed Chrome
node scripts/screenshots.mjs /tmp/fixtures.json /tmp/shots light   # or dark
```

The demo database seeds watchdog settings (secondary activity, no health
minimum, student) and one small invoice paid last year, so the Hlídač
screen shows a year below and a year above the decisive amount. For a
main activity with the health minimum and saved advances in a given year,
pass a date and `main` to `demo_db` and the same date to
`record_fixtures` (`demo_db /tmp/demo-2027.db 2027-10-15 main`, then
`record_fixtures /tmp/demo-2027.db /tmp/fixtures-2027.json 2027-10-15`). Writes
(saving a draft, issuing) are not recorded, and the editor's live
line totals stay empty.

## App icon

`src-tauri/icons/logo.svg` is the mark; `app-icon.svg` is the icon source
(rendered to `source.png`, 1024 px). Regenerate the bundle icons with
`npx tauri icon src-tauri/icons/source.png` and keep the files listed in
`tauri.conf.json`.
