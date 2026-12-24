#!/usr/bin/env bash
set -uo pipefail

input=$(cat)
[ -n "$(jq -r '.agent_id // empty' <<< "$input")" ] && exit 0
[ "$(jq -r '.stop_hook_active // false' <<< "$input")" = true ] && exit 0

cd "$CLAUDE_PROJECT_DIR" || exit 0
git fetch -q origin main 2>/dev/null
dirty=$(git status --porcelain)
[ -z "$dirty" ] && git merge-base --is-ancestor HEAD origin/main && exit 0

block() {
  jq -n --arg reason "$1" '{decision: "block", reason: $reason}'
  exit 0
}

tree=$(mise exec -- make -s tree)
passed() { [ -n "$tree" ] && [ "$tree" = "$(cat "$(git rev-parse --git-path "passed-$1")" 2>/dev/null)" ]; }

if ! passed check; then
  log=$(mktemp)
  mise exec -- make check >"$log" 2>&1 || block "make check failed. Fix it before finishing. Last lines:
$(tail -n 60 "$log")"
fi

head=$(git rev-parse HEAD)
pr=$(gh pr view --json state,headRefOid --jq '.state + " " + .headRefOid' 2>/dev/null)
[ -z "$dirty" ] && [ "$pr" = "MERGED $head" ] && exit 0

missing=""
miss() { missing+="- $1"$'\n'; }

git merge-base --is-ancestor origin/main HEAD || miss "the branch does not contain the latest origin/main"
passed e2e || miss "make e2e has not passed on this code"
passed live || miss "make live has not passed on this code"
[ -n "$dirty" ] && miss "there are uncommitted changes"
if [ "$pr" != "OPEN $head" ]; then
  miss "the last commit is not pushed to an open PR"
elif ! gh pr checks >/dev/null 2>&1; then
  miss "CI is not green on the PR"
fi
[ -z "$missing" ] && exit 0

state=$(git rev-parse --git-path claude-reminded)
key=$(shasum <<< "$tree $missing")
[ "$key" = "$(cat "$state" 2>/dev/null)" ] && exit 0
echo "$key" > "$state"

block "Not done yet, by the Done list in AGENTS.md:
${missing}This hook cannot see the ponytail review, so check that too. Finish the list if the work is agreed and ready. If you are waiting on the engineer or on something running, say so and stop."
