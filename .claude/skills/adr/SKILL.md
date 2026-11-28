---
name: adr
description: Write an Architecture Decision Record for a significant or hard-to-reverse Splatno choice (storage, PDF engine, a new dependency, an integration such as Fio or MCP, a schema strategy) with context, options, decision and consequences. Use when such a decision is made or proposed.
argument-hint: "[decision title]"
---

# Architecture Decision Record

Decision: $ARGUMENTS

1. Find the next number: `ls docs/adr/ | sort | tail -1`.
2. Copy `docs/adr/template.md` to `docs/adr/NNNN-<kebab-title>.md`.
3. Fill in context, at least two considered options with pros and cons, the
   decision and consequences. Cite sources (docs, the law, benchmarks) for
   factual claims; mark conventions without a source as such.
4. Status starts as `Proposed`; only Jakub sets `Accepted`.
5. Add a one-line entry to `memory/decisions.md` linking the ADR.
