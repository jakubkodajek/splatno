# Project context

## Product
- **One-liner:** local-first invoicing for one Czech sole trader (OSVČ).
- **User:** the repository owner (Jakub), a Czech sole trader. His tax
  and client details are private and stay out of the repository.
- **Problem:** issue legally correct invoices with QR Platba quickly, keep
  them unchanged for 10 years, see what is unpaid, never lose data.
- **Distribution:** none. Personal use; at most the source on GitHub (MIT).

## Scope (Jakub, 2026-11-02; MCP added 2026-11-28, Fio 2026-12-26)
- **M1 (MVP, in progress):** profile, contacts with ARES, drafts, issuing
  with PDF/A + QR Platba, mark paid by hand, dashboard, backups, export,
  recurring templates (F16, pulled forward), desktop app, local MCP server
  (`splatno mcp`, stdio; AI drafts and requests, Jakub issues and marks
  paid), read-only Fio bank sync with payment matching (`docs/bank-sync.md`),
  in-app updates (`docs/releasing.md`, ADR-0004).
- **Deferred:** Moneta, statement-file import, payment orders.
- **Not needed now:** expenses (F18).
- **Later (v1/v2 in code comments):** credit notes (F6), EUR invoices (F7),
  sending e-mail (F10), VAT-payer mode (F20), UI language switch (F24).
- Status per spec ID: `features.json`. The spec itself is outside the repo.

## Constraints
- Runs on Linux, Windows and macOS; one SQLite file shared by the desktop
  app, the CLI, the MCP server (`splatno mcp`) and the OS scheduler.
- No server, no listening port, no telemetry; the only network calls are
  ARES, the Fio API (read-only) and this repository's GitHub releases
  (updates of the desktop app, Jakub 2026-12-28). The MCP server is a child process of the AI client over stdio.
- Czech law: fields per VAT mode, gap-free numbering, 10-year retention.
  Sources and the rule table: `.claude/skills/splatno-legal-rules/`.
- Hand-editable code: plain SQL, small modules, doc comments that say why.
- UI in Czech (English later), invoices in Czech or English.

## Glossary
- **OSVČ:** self-employed person (osoba samostatně výdělečně činná).
- **neplátce DPH / plátce DPH / identifikovaná osoba:** VAT non-payer /
  payer / identified person; the three `VatMode`s.
- **IČO / DIČ:** business ID / tax ID; checked in `domain/tax_ids.rs`.
- **DUZP:** date of taxable supply (datum uskutečnění zdanitelného plnění).
- **QR Platba / SPAYD:** Czech payment QR code and its string format.
- **ARES:** public business register; contact lookup by IČO.
- **Draft → issued:** only drafts change; issuing freezes the invoice.
- **Pending action:** a request (from an AI client) waiting for approval in
  the GUI; pinned to a draft revision and a printed-content fingerprint.
- **Actor:** who calls core: `Gui`, `Cli`, `Mcp`.
- **Recurring template / `run-due`:** monthly schedule that creates drafts;
  `run-due` is run by the OS scheduler.
