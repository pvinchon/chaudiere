# AGENTS.md

Whatever can be checked is a check in `make check`, not a line here. This file holds only how we work. What is built, and why, is in `.claude/rules/`.

## Tiers

Run the fastest tier first and move on only when it passes: tests for what changed, then `make check` and `make e2e`, then `make live`.

A test is never weakened, skipped or deleted to get green.

## When stuck

Stop and wait for the engineer. Say what fails, what was tried and what decision is needed.

## Learnings

Save a learning when corrected, when a reviewer catches something, or when a decision is settled. Put it in the strongest place it fits:

1. A check in `make check`, when it can be checked mechanically.
2. A rule in `.claude/rules/`, in the file whose `paths:` cover the code it is about. Rules describe what is built; a decision for work not yet built stays with that work.
3. This file, for how we work.

When a learning contradicts a rule, replace the rule. Keep every rules file short.
