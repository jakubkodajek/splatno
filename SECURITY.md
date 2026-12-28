# Security

Splatno is a local desktop app: it has no server and no account. Its only
network calls are the ARES company lookup, if you connect an account the
read-only Fio bank API ([docs/bank-sync.md](docs/bank-sync.md)), and in the
installed app the check for a new version in this repository's GitHub
releases ([docs/releasing.md](docs/releasing.md)). The bank
token is kept in the operating system's keychain. The things worth reporting
are ways to change an issued invoice, to bypass the approval of an AI
client's request, to make the bank token leave the keychain (into a file, log,
error message or another server), to read or write files outside the app's
folders, to make the app install an update that is not a signed release of
this repository, or problems in the release workflow.

Please report a vulnerability privately through GitHub: **Security >
Report a vulnerability** on this repository. Do not open a public issue
for it. Never include real invoices, tax IDs, account numbers, bank
tokens or bank answers in a report; the demo data
(`apps/splatno-desktop/README.md`) reproduces everything.

Only the latest release is supported.
