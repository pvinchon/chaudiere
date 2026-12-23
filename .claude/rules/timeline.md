---
paths:
  - "apps/service/src/timeline.rs"
  - "apps/service/src/timeline.js"
  - "platform/database/src/activity.rs"
  - "platform/database/src/run_event.rs"
  - "e2e/support/fake-agent.mjs"
  - "e2e/tests/timeline.spec.ts"
---

# Timeline

- A thread is a list of activities, shown in time order on `/threads/{id}` with when, who and what; long text folds in a `<details>`. Posts, steps and state changes keep their own tables and are read into it (state changes without the queued and running churn, status comments without their edits); everything else that happens to a thread (CI results, label and status comment changes, admin actions) is recorded in `activities` with `database::record`.
- The page is read-only and live through Datastar, as Topcoat recommends: it subscribes to `/threads/{id}/live`, a server-sent event stream that first morphs the whole list, then every half second appends new sections and activities and morphs what changed by id: the map, the pill, section titles and lines. Every fold carries `data-preserve-attr="open"`, so a fold the reader opened stays open through any morph, including the first, which can land after the reader has already clicked.
- The thread is cut into sections, one per run plus Start, each holding what happened until the next run. Only the last is open at first, and a new one arrives open; none is ever closed under the reader. A section's edge and tint follow its title's `data-tone` through `:has`, so patching the title recolours it. People's comments are light blue, the bot's light grey, housekeeping (labels, status comments, state changes, admin actions) muted and hidden by a CSS-only checkbox.
- The map beside it (`#flow`, sticky) is built by `flow` from those sections: one node per run that happened, repeats included, then what the thread waits on in its pill's colour, then the good path to End in grey, dashed. Green is a run that finished, also when its review sent the work back; orange one that failed; grey one that was interrupted. The forecast skips the planner on someone else's PR and lists the plan's remaining parts. Merging is not a run, so a finished merge is drawn before the planner that followed it. A node links to its section; `timeline.js` opens it and marks the section being read.
- A step is one line: agent, outcome, duration and summary. Its fold holds the run: the CLI runs with `--output-format stream-json --verbose`, and each line it prints is stored in `run_events` as it arrives (Claude's text, each tool call with its input, each tool output), after the run's proxy token is replaced by `***`. Output shows its first 50 lines with the rest one more click away. Live, a step's line is patched on its own and new events are appended into `#run-<step>`, so an open run keeps streaming in.
- Status comments link to it through `DASHBOARD_URL` (default `http://localhost:$PORT`), the address developers reach the dashboard on.
