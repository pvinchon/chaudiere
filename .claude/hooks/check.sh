#!/usr/bin/env bash
set -uo pipefail

input=$(cat)
[ -n "$(jq -r '.agent_id // empty' <<< "$input")" ] && exit 0
[ "$(jq -r '.stop_hook_active // false' <<< "$input")" = true ] && exit 0

cd "$CLAUDE_PROJECT_DIR" || exit 0
[ -n "$(git status --porcelain)" ] || exit 0

state="$(git rev-parse --git-dir)/claude-checked"
hash=$({ git diff HEAD; git ls-files --others --exclude-standard | git hash-object --stdin-paths; } | shasum | cut -c1-40)
[ "$hash" = "$(cat "$state" 2>/dev/null)" ] && exit 0

log=$(mktemp)
if mise exec -- make check >"$log" 2>&1; then
  echo "$hash" > "$state"
  exit 0
fi

jq -n --arg reason "make check failed. Fix it before finishing. Last lines:
$(tail -n 60 "$log")" '{decision: "block", reason: $reason}'
