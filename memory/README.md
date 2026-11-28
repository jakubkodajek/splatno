# Project memory

Durable, version-controlled memory shared by Jakub and every AI agent.
Agents start each session with an empty context; this folder is how
knowledge survives between sessions, tools (Claude Code, Codex, Copilot)
and people.

| File | What goes in | Who writes | Loaded |
| --- | --- | --- | --- |
| `project-context.md` | Product, user, scope, constraints, glossary | Jakub (agents propose) | Every Claude session (imported by `CLAUDE.md`) |
| `lessons-learned.md` | Short imperative rules learned from mistakes and reviews | `docs-keeper`, Jakub | Every Claude session (imported) |
| `decisions.md` | One-line log of decisions, links to ADRs in `docs/adr/` | `docs-keeper`, `adr` skill | On demand |
| `progress.md` | Append-only session log and handoff notes | `docs-keeper`, `handoff` skill | Latest entries at session start |
| `features.json` | Spec items (F-numbers) with status and `passes` flag | Jakub adds and edits items; agents only flip `passes` | On demand |

## Rules

- Keep the always-loaded files short (under ~100 lines each). Long
  instruction files reduce adherence (Claude Code docs, "How Claude
  remembers your project": https://code.claude.com/docs/en/memory).
- Rules for one part of the code belong in `.claude/rules/` with `paths:`
  frontmatter; procedures belong in skills (`.claude/skills/`); facts about
  the code belong in `docs/architecture.md` or doc comments.
- Never store secrets, real IČO, names, addresses or account numbers here.
- `features.json` is JSON on purpose: Anthropic found models are less likely
  to rewrite JSON inappropriately than Markdown task lists
  (https://www.anthropic.com/engineering/effective-harnesses-for-long-running-agents).
