---
name: review
description: Multi-agent review of a Splatno branch or PR - parallel specialist reviewers (code, bug-hunt, security, UX) find issues against the splatno-review checklist, an independent verifier filters false positives, results are deduplicated and ranked. Use when asked to review code, a diff, a branch or a PR.
argument-hint: "[PR number | branch | diff range] (default: current branch vs origin/main)"
---

# Find → Verify → Rank review

Target: $ARGUMENTS (if empty: `git diff --merge-base origin/main`).

1. **Scope.** Determine the diff and a slug `review-<branch>`; create
   `.work/<slug>/`. Classify the changed files: core rules (`domain/`,
   `money.rs`), storage and schema (`db/`, migrations), use cases
   (`service/`), output (PDF, QR, e-mail), backup/export, CLI, desktop
   Rust, desktop frontend, tests, CI/dependencies, docs.
2. **Find (parallel).** In one message launch `code-reviewer` and
   `bug-hunter`, plus `security-reviewer` for anything but docs-only or
   frontend-only styling changes, and `ux-ui-reviewer` for frontend
   changes. Give each the slug, the diff range, `REVIEW.md` and
   `.claude/skills/splatno-review/SKILL.md`.
3. **Verify.** Launch `verifier` on all findings files.
4. **Rank & report.** Show only CONFIRMED and PLAUSIBLE findings, most
   severe first, each with `file:line`, failure scenario and fix. Say how
   many were REJECTED so the filter is visible.
5. **Post only when asked.** For a PR, post the CONFIRMED findings as
   inline comments (one per finding), each ending with the attribution
   footer the session requires. On your own PR use a comment review.
   Never approve or merge.

For a quick single-pass review (small diff, low budget) use the
`splatno-review` checklist directly instead.
