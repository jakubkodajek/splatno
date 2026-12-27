# Lessons learned

Short imperative rules learned the hard way. Add one when the same mistake
happens twice or a review finding would have been prevented by a rule.
Newest first. Format: `- YYYY-MM-DD: <rule> (why: <one line>)`.
The entries from before 2026-11-07 were reconstructed from review-fix
commits in the git history.

- 2026-12-27: When a second program needs a front end's logic, move it to core and delete the first copy in the same change (why: the copy of `run-due` for the desktop app printed bare codes where the CLI printed sentences).
- 2026-12-26: Agents that build in parallel, or edit source temporarily (mutation tests), use their own `CARGO_TARGET_DIR` (why: a shared target dir linked a stale `splatno-core` during a review and gave a false result).
- 2026-12-26: Store what a background run finds (a gap, an error) and show it until the user acts, never only in its return value (why: the start-up bank sync has no screen, so the days it could not download were lost silently).
- 2026-12-26: After a refused action move the keyboard focus to the error box (why: the pressed button is disabled or gone, and focus fell back to the page in six places, WCAG 2.4.3).
- 2026-12-13: Take the next contiguous migration number even when an open PR holds the same one, and say in both PRs that the second to merge renumbers (why: `versions_are_contiguous_and_match_file_names` fails on a gap, so skipping a number for another branch breaks the build).
- 2026-11-07: Show the check output before claiming a task is done (why: agents tend to declare success early).
- 2026-11-03: Keep CI test builds at `line-tables-only` debug info (why: Typst + Tauri test binaries with full debug info ran the Linux runner out of disk, 0eb369a).
- 2026-11-02: Keep `opt-level = 2` for dependencies in the dev profile (why: unoptimised Typst held the issue transaction's write lock ~10x longer and the concurrency test starved the second writer, de159af).
- 2026-11-02: Route every front-end read through a `service` function, never `db` (why: reviews caught direct `db` reads in the CLI and the desktop commands several times: ef36fe8, 6c35689, c10fbbe, 34c20f6).
- 2026-11-02: When a change can alter what an invoice prints, extend the approval fingerprint (why: a security review found approve could accept a request whose content had changed, 9eb9a86).
- 2026-11-02: Run all free text (names, notes, template text) through `domain::text::check` (why: reviews found unfiltered control and bidi characters, 9eb9a86 and 9d2c135).
- 2026-11-02: Never add flags that shift dates in release builds; tests use `SPLATNO_TEST_TODAY`, read only in debug builds (why: review removed a hidden `--today` flag, 9d2c135).
- 2026-11-02: Every numbering pattern needs a year token and status only moves forward (why: review fix a77ee57).
- 2026-11-02: Restore and verify must compare the snapshot schema and use hardened connections (`SQLITE_DBCONFIG_DEFENSIVE`, `trusted_schema=OFF`) (why: backup review, 6e2f53d).
- 2026-11-02: Give migrations explicit versions and check open PRs before taking a number (why: parallel branches had to renumber migrations at merge, 6e2f53d and e82c82e).
- 2026-11-02: Do not rely on an inline PDF viewer in the desktop app; preview as PNG pages (why: WebKitGTK on Linux has none, 6b18f1b).
