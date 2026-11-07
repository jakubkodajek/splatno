## What & why
<!-- What does this change and why? Name the spec ID (F-number) or issue. -->

## How it was verified
<!-- Paste the relevant output. "Tests pass" without output is not evidence. -->
- [ ] `cargo fmt --all --check`, clippy with `-D warnings`, `cargo test --workspace --all-features --locked`
- [ ] New or changed behaviour has tests that fail on the old code, including refused paths (actor, locked invoice)
- [ ] Desktop changes: `make frontend` and a screenshot
- [ ] Dependencies changed: `cargo deny check`; agents or skills changed: `python3 scripts/sync_agents.py --check`

```
<check output>
```

## Invariants
- [ ] Issued invoices still cannot change (triggers untouched or extended, `tests/schema.rs` covers new columns)
- [ ] No edited shipped migration; new migration number checked against open PRs
- [ ] Legal rules changed only with a cited source
- [ ] No real IČO, names or account numbers; no secrets

## Agent review
- [ ] `/review` run; CONFIRMED findings fixed or listed below
- Remaining PLAUSIBLE / minor findings:
