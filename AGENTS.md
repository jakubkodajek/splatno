# Instructions for AI coding assistants

The project instructions are in [`CLAUDE.md`](CLAUDE.md). They apply to
every assistant, not only Claude: read that file first and follow its
rules. It lists the scope, the stack, the commands, the layout and the
rules that must not be broken (issued invoices never change, legal fields
per VAT mode, actor rules in core, cross-platform builds).

Then read:

- [`.claude/ARCHITECTURE.md`](.claude/ARCHITECTURE.md): the architecture
  in one page, the invariants, and where to change what.
- [`.claude/skills/`](.claude/skills): checklists for common tasks, one
  folder each with a `SKILL.md`:

| Skill | Use it to |
| --- | --- |
| `splatno-verify` | run the local checks before a commit or PR |
| `splatno-use-case` | add or change anything that writes data |
| `splatno-schema-change` | change the SQLite schema, migrations or triggers |
| `splatno-legal-rules` | change invoice fields, VAT modes, numbering, dates, QR Platba |
| `splatno-review` | review a PR for architecture, code quality and security |

Never commit a real database, backup, generated invoice PDF, IČO, name or
bank account number. Tests and examples use the generated demo profile.
