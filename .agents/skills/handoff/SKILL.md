---
name: handoff
description: End-of-session handoff for Splatno - leave the working tree clean or documented, run the checks, and record progress, decisions and lessons in memory/ so the next session can continue without context. Use when Jakub says he is done, before context runs out, or after finishing a task.
---

# Session handoff

1. Run `git status` and the `splatno-verify` checks that apply (at least
   `cargo test -p splatno-core -p splatno-cli --locked` and clippy). If the
   tree is dirty, commit work that passes (only if commits were asked for)
   or describe exactly what is unfinished.
2. Delegate to **docs-keeper** with: what was done, the task slugs, the
   check results, and open questions for Jakub.
3. Make sure the new `memory/progress.md` entry answers: what changed,
   current state (green/red, branch, PR), the next concrete step, blockers.
4. Show Jakub (in Czech) the progress entry and the changed memory files.
