# Label filter, and excluding values (#285)

The filter editor (`F`) has a `label` row, and every multi-select filter (`label`, `priority`, `status`, `project status`) can exclude values as well as include them. The case it was built for: hide everything labelled `security` to focus on feature work. Terms: *picks* and *label filter* in [CONTEXT.md](../CONTEXT.md). User-facing summary: README → Including and excluding labels.

## Decisions (grilled on the ticket)

| Question | Decision |
|---|---|
| How to invert | Per value, in the picker: `Space` steps `[ ]` off → `[x]` include → `[-]` exclude → off. Inverting a whole row could not say "bugs that aren't security". |
| Several includes | Any of them, as `priority` and `status` already worked. "All of them" is left to a future filter-chaining design. |
| Include and exclude on one issue | Exclude wins. |
| Which filters | All four multi-select ones, since they share a picker. `repo`, `assignee` and `author` stay single-select. |
| Project PRs | Label excludes keep them, because a PR's labels are not fetched. A PR carrying an excluded label still shows. Any include hides all PRs, as before. |
| Excluded parent of a shown sub-issue | Still a dim context row, like any filtered-out parent (ADR 0009). |

## How it works

- **`Picks { include, exclude }`** (`app/picks.rs`) is the value of all four filters. `Picks::passes` is the one match rule, and `summary` is the row's text (`bug, -security`).
- **The label filter** matches whole label names, ignoring case: `security` does not match `area:security`. `priority` and `status` also accept the bare value of a prefixed label. It works on every provider, including the priority labels made up for Linear and Jira.
- **Options** are the session vocabulary's labels, so a filtered fetch does not shrink them.
- **The picker** keeps excludes in `PickerState.excluded`, beside `multi_selected`. Only the filter pickers use `cycle_multi`; the set-labels and new-issue pickers stay two-state. `start` empties the excludes, so they cannot leak into the next picker.
- **Fetching**: includes push down when exactly one of label, priority and status has any. Excludes never do, so adding or removing one never fetches. See [filter-pushdown.md](filter-pushdown.md).
- **Layout**: excludes are saved in `label_not`, `priority_not`, `status_not` and `project_statuses_not`. Older layouts load with their values as includes.
- **Search**: `/` only searches what the other filters let through, so it does not bring back an excluded issue. `#` still does, by clearing the filters.

## Two picker fixes that came with it

- **Pickers scroll.** They drew from the first option whatever the highlight, so a list taller than the terminal ran off the bottom. An org's labels do that easily. All pickers now follow the highlight.
- **Saved values stay listed.** A pick no loaded issue carries was missing from the options, and accepting the picker dropped it. `open_multi_filter` adds current picks to the list.

## Verified live

Read-only, against `pgmac-net` in a 24-row terminal, with GitHub's own search counts alongside:

- No filter: 501 issues (GitHub: 501).
- `-security`: 295 (GitHub: 295), and still 295 after quitting and restarting.
- `security` included: 206 (GitHub: 206).
- The label picker scrolled to its last option, `status:todo`.

Excludes on the board and on project PRs are covered by tests, not by this run.
