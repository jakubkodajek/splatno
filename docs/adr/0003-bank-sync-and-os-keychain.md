# ADR-0003: Fio bank sync with the token in the OS keychain

- **Status:** Proposed
- **Date:** 2026-12-26
- **Deciders:** Jakub

## Context
Jakub lifted the bank-sync deferral on 2026-12-26: he wants to see when an
invoice was paid. Fio offers a token API: the token is part of the URL path and
is valid for exactly one account (Fio API Bankovnictví v1.9, ch. 2 and 5). The
document describes no webhooks, so we poll. A read-only token still shows the
account's movements, so it must be kept like a password.
The repository is public and the database is copied into backups and exports.

Constraints: Linux, Windows and macOS; MSRV 1.92; licences in `deny.toml`; no
async runtime in our code; `unsafe_code = "forbid"`; tests without network or a
real keychain; the MCP server must not reach bank data.

## Options considered

### Where the token lives
1. **OS keychain** - encrypted by the system, never in our files. Needs a crate per
   platform and can be unavailable (cron, a server without a desktop session).
2. **SQLite or a file** - simple, but ends up in backups, exports and synced
   folders. Ruled out by `AGENTS.md`.

### Which crate
1. **`keyring-core` 1.1.1 with one store crate per platform** - we choose each
   store. The `keyring` documentation itself sends applications that want to
   control their stores here.
2. **`keyring` 4.2.0 (feature `v1`)** - one dependency, a thin wrapper over the same
   crates. It pins the Linux store to 1.x (zbus 5), pulls `regex` on Windows, and
   gives no control over credential roaming there. 5.0 is an alpha.
3. **`keyring` 3.6.3** - the older single-crate design, superseded by 4.x.
4. **`dbus-secret-service-keyring-store` on Linux** - synchronous, but links the C
   library libdbus, which the CLI does not need today.

### Where the code lives
1. **New crate `splatno-keychain`** implementing a trait from core.
2. **A feature of `splatno-core`**, like `ares-client` - fewer crates, but Cargo merges
   features across the workspace, so the MCP server's core would contain it too.

## Decision
We choose `keyring-core` 1.1.1 with:

| Platform | Crate | Licence | MSRV |
| --- | --- | --- | --- |
| all | `keyring-core` 1.1.1 | MIT OR Apache-2.0 | 1.85 |
| macOS | `apple-native-keyring-store` 1.0.3, feature `keychain` | MIT OR Apache-2.0 | 1.85 |
| Windows | `windows-native-keyring-store` 1.1.0, no default features | MIT OR Apache-2.0 | 1.88 |
| Linux | `zbus-secret-service-keyring-store` 2.0.0, feature `crypto-rust` | MIT OR Apache-2.0 | 1.89 |

in a new crate `crates/splatno-keychain`, used only by the CLI and the desktop app.
Core defines the trait `SecretStore`, so tests use an in-memory store.

The HTTP client stays in core behind the feature `fio-client` (`ureq`, already used
for ARES), behind a `Transport` trait. We call only the `periods` endpoint and keep
our own cursor: the bank's `last` cursor belongs to the token (ch. 5), so two
programs that share a token would take movements from each other. That `periods`
does not move that cursor is our assumption; the document does not say. Matches
are suggestions; only the GUI marks an invoice paid.

The first request covers today and the 88 days before it, because Fio does not say
whether its 90-day limit counts days or hours. Days that can no longer be read are
stored as a gap until the user has checked them. If the bank reports a stored
movement on another day, we keep our row and report it; with another amount or
currency we refuse the whole answer (`bank_movement_changed`).

Our cursor depends on the computer's clock. One that lies in the future is
replaced, as soon as a request notices it, by the day of the newest stored
movement, the only date that comes from the bank. `docs/bank-sync.md` says which
cases stay unnoticed. A failed download and a failed access to the bank are
stored separately, because a working token does not end the first.

Amounts are read from the JSON number text (`serde_json` feature `raw_value`), not
through `f64`. We rejected `arbitrary_precision`, because it changes
`serde_json::Value` in every crate of the build.

## Consequences
- Positive: the token is in no file of ours; the parser, limits and matching are
  tested offline; a second provider needs a client and one `match` arm.
- Negative / risks: 21 more packages in `Cargo.lock`. zbus runs a small internal
  executor thread on Linux (not tokio; our code stays synchronous). On macOS the
  CLI and the app are different programs to the keychain, and our releases are
  signed ad hoc, so macOS may ask for permission on the first scheduled run and
  again after an update. Without a Secret Service there is no sync. On Linux a
  locked keyring opens the system's unlock prompt and the call waits for it without a
  time limit, so `run-due` and the app's start-up sync can wait too; both
  therefore sync last, after the backup, and the app on its own database connection.
- The keychain does not protect against programs that run as the user, for example an
  AI client with shell access. The token must be read-only for that reason too.
- A movement whose amount the bank changed stops new downloads until it leaves the
  period, up to 88 days.
- Every store error becomes `keychain_locked` or `keychain_unavailable` and its text is
  dropped, because it may quote the secret. macOS reports a refusal as a general platform
  failure, so its codes -128, -25293, -25308 and -25315 are mapped to `keychain_locked`.
  An entry that is not a well-formed token counts as missing.
- Follow-ups: Moneta when its documentation is available; automatic marking of exact
  matches if Jakub asks.

## Evidence (planning, in a scratch copy of this repository, 2026-12-26)
- `cargo +1.92 check -p splatno-keychain --locked` on Linux: passes.
- The same store code type-checks for `x86_64-pc-windows-msvc` and
  `aarch64-apple-darwin`. It was not run there.
- `cargo deny check advisories bans licenses sources` with the new crates: all ok,
  no new exception in `deny.toml`.
- Not tested: reading and writing a real keychain on any system, and any request
  to the real bank. `docs/bank-sync.md` lists what to check with a real token.

## Sources
- Fio banka, API Bankovnictví v1.9 (16.10.2025): https://www.fio.cz/docs/cz/API_Bankovnictvi.pdf
- `keyring` 4.2.0, crate documentation: https://docs.rs/keyring/4.2.0
- `keyring-core` 1.1.1: https://docs.rs/keyring-core/1.1.1
- Linux store: https://docs.rs/zbus-secret-service-keyring-store/2.0.0
- Windows store: https://docs.rs/windows-native-keyring-store/1.1.0
- macOS store: https://docs.rs/apple-native-keyring-store/1.0.3
