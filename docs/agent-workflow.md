# Multi-agent workflow

How the AI agents in Splatno divide work, hand it off, and check each other.
The setup comes from `jakubkodajek/dev_template` (its `docs/research.md` lists
the sources) and is tailored to this codebase: Rust core with strict
invariants, Czech legal rules, a Tauri desktop app.

## Principles

1. **Separation of duties.** Planning, testing, implementing, reviewing and verifying
   are done by different agents with fresh contexts. A reviewer that did not write
   the code is not biased toward it (Claude Code best practices,
   https://code.claude.com/docs/en/best-practices).
2. **Test-first, by a different agent.** `test-engineer` writes failing tests from the
   acceptance criteria; `implementer` makes them pass and may not edit tests.
3. **Find → Verify → Rank.** Several specialist reviewers look for problems in
   parallel; an independent `verifier` rejects false positives before anyone fixes
   anything (same structure as Claude Code Review,
   https://code.claude.com/docs/en/code-review).
4. **Evaluator-optimizer loop with a budget.** Fix → re-review → re-verify, at most
   3 rounds, then escalate to a human (pattern from Anthropic, "Building effective
   agents", https://www.anthropic.com/engineering/building-effective-agents).
5. **Evidence, not claims.** Every report includes the commands run and their output
   (`cargo test`, clippy, `make frontend`, see `splatno-verify`).
6. **Deterministic guardrails.** Rules that must never be broken are enforced by
   SQLite triggers, hooks and CI, not only by prompts (hooks are deterministic, instructions are advisory -
   https://code.claude.com/docs/en/hooks).
7. **One feature per session, state on disk.** Progress lives in `memory/` and git so a
   fresh session can resume (https://www.anthropic.com/engineering/effective-harnesses-for-long-running-agents).

## Roles

| Agent | Writes to | Model | Purpose |
| --- | --- | --- | --- |
| `planner` | `.work/`, `docs/` | opus | Plan, acceptance criteria, test plan, risks, ADR draft |
| `test-engineer` | `crates/*/tests/`, `#[cfg(test)]` modules | sonnet | Failing tests first, regression tests for confirmed bugs |
| `implementer` | `crates/`, `apps/` (not tests) | sonnet | Make tests pass layer by layer, fix CONFIRMED findings |
| `code-reviewer` | `.work/` (findings only) | sonnet | Correctness, layers, transactions, money, migrations, tests |
| `security-reviewer` | `.work/` (findings only) | sonnet | Frozen data, approval TOCTOU, untrusted text, files, Tauri, supply chain |
| `ux-ui-reviewer` | `.work/` (findings only) | sonnet | Desktop flows and states, Czech copy, keyboard, contrast |
| `bug-hunter` | `.work/` (repro only) | sonnet | Money, dates, numbering, text, concurrency edge cases with repros |
| `verifier` | `.work/` | opus | Confirm/reject every finding, dedupe, rank |
| `docs-keeper` | `memory/`, `docs/`, READMEs | haiku | Progress log, decisions, lessons, feature status, architecture doc |

The Splatno checklists are used inside this pipeline: the planner names
which of `splatno-use-case`, `splatno-schema-change` and
`splatno-legal-rules` apply, the implementer follows them, and the
reviewers check against `splatno-review`.

Model choices are defaults: stronger models where judgment matters (planning,
verification), cheaper ones for routine work. Change the `model:` field per agent.

## Pipeline (`/feature`)

```mermaid
flowchart TD
    U[User request] --> P[planner<br/>plan.md + acceptance criteria]
    P --> T[test-engineer<br/>failing tests]
    T --> I[implementer<br/>splatno-verify green]
    I --> R{parallel review}
    R --> CR[code-reviewer]
    R --> BH[bug-hunter]
    R --> SR[security-reviewer*]
    R --> UX[ux-ui-reviewer*]
    CR & BH & SR & UX --> V[verifier<br/>CONFIRMED / PLAUSIBLE / REJECTED]
    V -->|CONFIRMED critical/major<br/>round < 3| F[test-engineer: regression test<br/>implementer: fix]
    F --> R
    V -->|clean or round = 3| D[docs-keeper<br/>memory + docs]
    D --> PR[PR for human review]
```

`*` only when the diff touches security-relevant or user-facing code.

CI (`.github/workflows/ci.yml`) runs fmt, clippy and tests on Linux, Windows
and macOS, the frontend checks, MSRV, cargo-deny and the `agent-config` job.
A pull request that changes only Markdown, `docs/`, `memory/` or agent
configuration runs `agent-config` alone; a new push to a pull request
cancels its older run. Only main saves Rust caches, so a branch build
starts from main's; a weekly run on main keeps them fresh. The repository
is private and every CI minute is billed (macOS costs about ten times
Linux), so push finished work in batches rather than commit by commit.
An optional independent AI review (`.github/workflows/claude-review.yml`) can
be switched on per repository. Jakub makes the merge decision; agents never
approve or merge.

## Artifacts in `.work/<task-slug>/`

| File | Producer | Consumer |
| --- | --- | --- |
| `plan.md` | planner | everyone |
| `findings-code.md`, `findings-security.md`, `findings-ux.md`, `findings-bugs.md` | reviewers | verifier |
| `repro/` | bug-hunter | verifier, test-engineer |
| `screens/` | ux-ui-reviewer | verifier, human |
| `verified-findings.md` | verifier | implementer, test-engineer, human |

`.work/` is git-ignored: it is a scratch handoff space. Anything worth keeping goes to
`memory/` or `docs/` via `docs-keeper`.

## Handoff report

Every subagent ends with this report (the orchestrator keeps only this, not the full
transcript):

```markdown
### Handoff: <agent> - <task-slug>
- **Status:** done | blocked | needs-decision
- **Summary:** 1-3 sentences
- **Artifacts:** paths written
- **Evidence:** commands run + relevant output (trimmed)
- **Findings:** count by severity (reviewers) or n/a
- **Open questions / next step:**
```

## Finding format

```yaml
- id: CR-1                # CR | SEC | UX | BUG | VER
  severity: critical      # critical | major | minor | nit (see REVIEW.md)
  confidence: high        # high | medium | low
  location: crates/splatno-core/src/service/issuing.rs:42
  problem: One sentence.
  failure_scenario: concrete input -> wrong output / crash (exact command for BUG)
  suggested_fix: One or two sentences.
  verdict: CONFIRMED      # added by verifier: CONFIRMED | PLAUSIBLE | REJECTED
  verdict_reason: ...
```

## Cross-tool mapping

| Concept | Claude Code | OpenAI Codex | GitHub Copilot |
| --- | --- | --- | --- |
| Project instructions | `CLAUDE.md` (imports `AGENTS.md`) | `AGENTS.md` | `AGENTS.md`, `.github/copilot-instructions.md` |
| Subagents | `.claude/agents/*.md` (source) | `.codex/agents/*.toml` (generated) | `.github/agents/*.agent.md` (generated) |
| Skills | `.claude/skills/*/SKILL.md` (source) | `.agents/skills/` (generated) | - |
| Guardrails | `.claude/settings.json` hooks | sandbox / approval policy | repository rulesets |

Edit only the sources and run `python3 scripts/sync_agents.py`; CI fails if generated
files are stale.

## Tools

- **Browser for UX review:** `.mcp.json` registers Playwright MCP
  (https://github.com/microsoft/playwright-mcp). The desktop frontend needs
  the Tauri backend, so in a plain browser it must run with Tauri's IPC
  mocks (https://v2.tauri.app/develop/tests/mocking/); on Jakub's machine
  the real app on demo data is better (see `ux-ui-reviewer`).
- **Cost control:** multi-agent runs use many more tokens than a single chat
  (Anthropic measured about 15x for their research system,
  https://www.anthropic.com/engineering/multi-agent-research-system). Use
  `/feature` for real features (a new use case, a schema change, a new
  screen), not for one-line fixes; for small fixes make the change, run
  `splatno-verify`, and use the single-pass `splatno-review` checklist.
