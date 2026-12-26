# Contributing

Splatno is a personal invoicing tool for one Czech sole trader, published
as open source so others can read it, fork it and learn from it. Issues and
pull requests are welcome, but changes that do not fit that one use may be
declined; ask in an issue before a larger change.

- The rules of the codebase are in [AGENTS.md](AGENTS.md) ("Rules that must
  not be broken") and [docs/architecture.md](docs/architecture.md).
- Run the checks before a pull request: `make check`, or the single
  commands in AGENTS.md. Building the workspace on Linux needs the
  WebKitGTK libraries and a built frontend (see AGENTS.md, "Stack").
- Use only the generated demo data. No real tax IDs, names, addresses or
  account numbers in code, tests, screenshots, issues or pull requests.
- Code, comments and commits are in English.
- The repository is set up for AI coding agents; `memory/` and
  `.claude/` are their working notes and configuration.
