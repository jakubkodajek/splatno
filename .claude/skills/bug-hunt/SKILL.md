---
name: bug-hunt
description: Adversarial bug hunt on a Splatno module, feature or the whole core - the bug-hunter tries to break it with reproducible inputs, the verifier confirms, the test-engineer turns confirmed bugs into regression tests. Use when asked to find bugs, stress-test or harden code.
argument-hint: "[path, feature, or area, e.g. numbering, issuing, backup restore]"
---

# Bug hunt

Target: $ARGUMENTS

1. Slug `bughunt-<area>`; create `.work/<slug>/`.
2. Delegate to **bug-hunter** with the target and slug. Ask for at least 10
   attack ideas and a reproduction for every one that fails. Good targets:
   `money.rs` rounding, `domain/numbering.rs` across years, issuing under
   concurrency, `run-due` catch-up, `backup/restore.rs` with crafted
   archives, SPAYD and Typst input escaping, `domain/text.rs` limits.
3. Delegate to **verifier** to confirm each bug.
4. For each CONFIRMED bug delegate to **test-engineer** for a failing
   regression test.
5. Report the confirmed bugs to Jakub ranked by severity with their
   reproduction commands, and ask whether to fix them now (then
   **implementer**) or open issues.
