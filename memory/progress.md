# Progress log

Append-only. Newest entry at the bottom. Read the last 2-3 entries at
session start.

Template:

```
## YYYY-MM-DD - <task-slug>
- Done: what changed (commits, PR)
- State: checks green/red; branch name
- Next: the single next concrete step
- Blockers / open questions:
```

## 2026-11-03 - m1-foundation (reconstructed from git history)
- Done: core domain and storage (PR #1), recurring templates F16 (#2),
  backups and export F21/F22 (#3), PDF/A + QR Platba on issue F4/F8 (#4,
  #5), desktop app with dashboard and ARES lookup (#6), CLI reads through
  services, CI on three OS with MSRV and cargo-deny.
- State: main green in CI as of PR #6.
- Next: remaining M1 items in `features.json` with `"passes": false`.
- Blockers / open questions: none recorded.

## 2026-12-26 - secure-releases
- Done: tag-triggered `release.yml` modelled on Buzzdome (build jobs with a
  read-only token and no cache; prepare/publish jobs build nothing and use
  no action; draft release + SHA256SUMS), `tauri.release.conf.json`,
  `.npmrc` (ignore-scripts, min-release-age), Dependabot for cargo and npm
  with a 7-day cooldown, `persist-credentials: false` in CI,
  `docs/releasing.md`.
- State: branch claude/project-thread-0q8a5z; Linux `.deb` bundle built
  locally; the workflow itself has not run yet (needs a tag).
- Next: first release v0.1.0 once main's CI is green.
- Blockers / open questions: private repo on Free/Pro has no required
  reviewers or attestations, so the draft release is the approval step.
