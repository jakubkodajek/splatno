#!/usr/bin/env bash
# PostToolUse hook for Edit|Write: formats an edited Rust file with rustfmt.
# Never blocks; a formatting failure (for example a syntax error mid-edit)
# is ignored and `cargo fmt --all --check` catches it later.
set -uo pipefail

command -v jq >/dev/null 2>&1 || exit 0
file=$(jq -r '.tool_input.file_path // .tool_input.path // ""')
{ [ -z "$file" ] || [ ! -f "$file" ]; } && exit 0

case "$file" in
  *.rs)
    # The workspace uses edition 2024 and has no rustfmt.toml, so pass the
    # edition explicitly (rustfmt alone defaults to 2015).
    command -v rustfmt >/dev/null 2>&1 && rustfmt --edition 2024 --quiet "$file" 2>/dev/null ;;
esac

exit 0
