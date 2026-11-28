#!/usr/bin/env bash
# PreToolUse hook for Bash: blocks destructive or exfiltrating commands.
# Exit code 2 blocks the tool call and shows stderr to the agent.
set -euo pipefail

if ! command -v jq >/dev/null 2>&1; then
  echo "guard-bash.sh: jq not found, command not checked (install jq to enable the guard)" >&2
  exit 0
fi

command=$(jq -r '.tool_input.command // ""')

block() {
  echo "Blocked by .claude/hooks/guard-bash.sh: $1" >&2
  echo "If this is really needed, ask Jakub to run it." >&2
  exit 2
}

# Normalise whitespace for matching.
cmd=$(printf '%s' "$command" | tr -s '[:space:]' ' ')

case "$cmd" in
  *"rm -rf /"|*"rm -rf / "*|*"rm -rf /*"*|*"rm -rf ~"|*"rm -rf ~/"|*"rm -rf \$HOME"|*"rm -rf ."|*"rm -rf . "*|*"rm -rf *"*)
    block "recursive delete of a root, home or whole working directory" ;;
  *"git push --force"*|*"git push -f "*|*"git push -f"|*"--force-with-lease"*main*)
    block "force push" ;;
  *"git push "*" main"|*"git push "*" main "*|*"git push "*":main"*)
    block "direct push to main; open a pull request instead" ;;
  *"git reset --hard origin"*|*"git clean -fdx"*)
    block "discarding all local work" ;;
  *"git commit"*"--no-verify"*|*"git push"*"--no-verify"*)
    block "skipping git hooks" ;;
  *"curl "*"| sh"*|*"curl "*"| bash"*|*"wget "*"| sh"*|*"wget "*"| bash"*)
    block "piping a remote script into a shell" ;;
  *"chmod -R 777"*|*"mkfs"*|*"dd if="*" of=/dev/"*)
    block "dangerous system command" ;;
  *"cat .env"*|*"printenv"*|*"echo \$"*TOKEN*|*"echo \$"*KEY*|*"echo \$"*SECRET*|*"echo \$"*PASSWORD*)
    block "printing secrets" ;;
  *"sqlite3 "*"DROP TRIGGER"*|*"sqlite3 "*"drop trigger"*)
    block "dropping an immutability trigger" ;;
esac

exit 0
