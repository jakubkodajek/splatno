---
name: ux-audit
description: Audit the Splatno desktop app's screens, states, Czech copy and accessibility (WCAG 2.2 AA), with screenshots or file:line evidence. Use when asked for a UX, UI, design or accessibility review of the desktop app.
argument-hint: "[screen or flow names, e.g. InvoiceEditor, approvals] (default: all screens)"
---

# UX / UI audit

Target: $ARGUMENTS

1. Slug `ux-<area>`; create `.work/<slug>/screens/`.
2. Choose how to see the app (details in `.claude/agents/ux-ui-reviewer.md`):
   the real app on demo data (`demo_db` example + `SPLATNO_DB=... npm run
   tauri dev`) on Jakub's machine, or the frontend with Tauri IPC mocks in a
   headless browser. If no browser tool is available, do a source review
   and say so.
3. Run `npm run check` and `npm run check:contrast` in
   `apps/splatno-desktop` and keep the output.
4. Delegate to **ux-ui-reviewer** with the flows, the method and the slug.
   Core flows: issue the monthly invoice from a recurring draft, find what
   is unpaid or overdue, mark paid, approve or reject a pending request,
   add a contact from ARES, change backup settings.
5. Delegate to **verifier** to drop findings that are not reproducible.
6. Report findings grouped as blockers (task cannot be finished),
   accessibility, consistency, copy; each with evidence and a fix.
