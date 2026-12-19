#!/usr/bin/env bash
set -uo pipefail

file=$(jq -r '.tool_input.file_path // empty')
[[ "$file" == *.rs && -f "$file" ]] || exit 0

cd "$CLAUDE_PROJECT_DIR" && mise exec -- topcoat fmt --rustfmt "$file" >/dev/null 2>&1
exit 0
