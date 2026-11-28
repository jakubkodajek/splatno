---
paths:
  - "crates/*/tests/**"
  - "apps/splatno-desktop/src-tauri/**/*.rs"
  - "crates/**/*.rs"
---

# Testing rules

- One behaviour per test; the name states it (`issue_refuses_mcp_actor`).
- Integration tests use real SQLite files from `tempfile` and the demo
  profile and contact in `crates/splatno-core/tests/common/mod.rs`.
- No network (ARES is parsed from fixtures), no wall clock (pass `today`;
  `SPLATNO_TEST_TODAY` only in debug builds), no randomness.
- Never delete, skip (`#[ignore]`) or loosen an existing assertion to make
  a change pass; a failing trigger test means an issued invoice could
  change.
- A bug fix starts with a regression test that fails on the old code.
- Tests pass on Linux, Windows and macOS: `Path::join`, drop connections
  before removing files, normalise `\r\n`.
