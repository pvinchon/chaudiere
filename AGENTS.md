# AGENTS.md

Whatever can be checked is a check in `make check`, not a line here. This file holds only how we work. What is built, and why, is in `.claude/rules/`.

## Before building

Before writing code for a feature or a design change, read the code it touches, then grill the engineer about it, with a grilling skill when one is installed. State the assumptions, and ask about each decision that is theirs, one question at a time, each with a recommended answer. Look up what the code can answer instead of asking. Start building once they agree. A brief from another session does not replace this. Small fixes skip it.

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
