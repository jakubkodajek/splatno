---
name: feature
description: Run the full Splatno multi-agent pipeline for one feature - plan, failing tests first, implement, parallel review (code, security, UX, bug-hunt), independent verification, fix loop, memory update. Use when Jakub asks to build or change a feature (an F-number or a features.json item).
argument-hint: "[feature description, F-number or features.json id]"
---

# Feature pipeline

Task: $ARGUMENTS

You are the **orchestrator**. Coordinate subagents and keep the main context
small: delegate heavy reading and keep only their handoff reports. Protocol,
roles and formats: `docs/agent-workflow.md`.

## 0. Set up
- Check scope in `AGENTS.md`: Moneta, statement-file import and payment
  orders are deferred, expenses (F18) not needed now. If the task is there, ask Jakub before anything else.
- Pick a short kebab-case `<task-slug>` and create `.work/<task-slug>/`.
- Find the item in `memory/features.json` (by F-number or title). If there
  is none, tell Jakub and propose an entry; humans add items.
- Work on a branch (`git switch -c feat/<task-slug>` unless the session
  already gave you one).

## 1. Plan
Delegate to **planner** with the slug, the task and the spec text if Jakub
gave it. If the plan lists open questions that change the design, or any
legal question without a source, ask Jakub before continuing.

## 2. Tests first
Delegate to **test-engineer** with the slug. Confirm the report shows new
tests failing for the right reason.

## 3. Implement
Delegate to **implementer** with the slug and the skills the plan named.
Require the `splatno-verify` output in its report.

## 4. Review in parallel
In one message launch, each with the slug and the diff range:
- **code-reviewer** (always)
- **bug-hunter** (always)
- **security-reviewer** if the diff touches `service/`, `db/` or migrations,
  `output/` (PDF, SPAYD), `backup/`, `ares.rs`, `bank/`, `splatno-keychain`, Tauri config or
  capabilities, dependencies or workflows
- **ux-ui-reviewer** if the diff touches `apps/splatno-desktop/src/` or adds
  an error code the GUI words

## 5. Verify
Delegate to **verifier** with the slug; it writes `verified-findings.md`.

## 6. Fix loop (at most 3 rounds)
While CONFIRMED critical or major findings remain:
1. **test-engineer** writes regression tests for confirmed bugs.
2. **implementer** fixes the CONFIRMED findings.
3. Re-run step 4 only for the reviewers whose findings were fixed, then step 5.
After 3 rounds, stop and escalate what remains to Jakub.

## 7. Finish
- Run the `splatno-verify` checks yourself and show the output.
- Delegate to **docs-keeper** with the slug and all reports.
- Summarise for Jakub (in Czech): what was built, the evidence, remaining
  PLAUSIBLE/minor findings, and a PR title. Open the PR only if asked.
