# Project board view (#288)

With a project filter on, `v` in the list groups issues by the project's Status (Backlog, In Progress, Done, …) instead of by repo, like the columns of the project's board. This is the first follow-up to the project filter ([project-filter.md](project-filter.md), #286). Terms: *board view*, *status group* in [CONTEXT.md](../CONTEXT.md). User-facing summary: README → Projects.

## Decisions (from the ticket's grilling)

| Question | Decision |
|---|---|
| Sub-issue nesting | None: groups are flat. A parent and its children often sit in different columns, so each member issue is one row in its own Status group, with no context rows. The `5/5` progress count still shows. |
| Group order | The project's own Status options, read with the first items page (one object per project, not per item). Then any value the project no longer lists, by name. **No status** comes last. |
| Empty groups | They follow `hide empty repos`: hidden by default, `(0)` headers when it is off. |
| Toggle | `v` in the list (in the repo workflows view, `v` still groups runs). It only works with a project filter on, and is saved in the layout. Clearing the project shows repo groups until a project is chosen again. |
| Rows | `repo#N` before the title, because a group mixes repos, and the `[Status]` badge kept. Every filter applies, the repo filter included. The active sort orders each group. |
| Header keys | `Space`, `Enter`, `←`, `→`, `[` and `]` fold and unfold. Folds are keyed by status name (`""` for No status) and saved. `r` refreshes the filtered scope, like `Ctrl+R`. `n` and `O` say `no repo here — v for repo groups`. There is no workflows view. |

## How

- **Data**: `PROJECT_ITEMS_QUERY` reads `field(name: "Status") { ... on ProjectV2SingleSelectField { options { name } } }` beside `items`, and the first page fills `ProjectItems.statuses`. The field is `serde(default)`, so a snapshot written before it reads as "no order". The groups then come from the values seen, sorted by name.
- **Rows**: `Row::StatusHeader { group }` indexes `App.status_groups`, rebuilt with the rows. Board rows are ordinary `Row::Issue` with the issue's home `repo_idx` and depth 0, so every issue-scoped key (labels, refresh, runs, move, `y`) works unchanged.
- **`rebuild_rows`** hands over to `board_rows` (`src/tui/app/board.rs`) while `board_active()`: the project filter has its items and `App.board` is set. It reuses the filter pass and the global sort rank from the repo path. It also restores a selected Status header by key, since no issue id names it.
- **Group-scoped helpers** each have a board arm:
  - `selected_repo()` is `None` on a Status header.
  - `toggle_collapse` and `set_current_collapsed` act through `collapsed_statuses`.
  - `select_repo_header` (`←` from an issue) goes to the Status header above it.
  - `select_first_issue` handles the Status header.
  - `set_all_collapsed` folds every Status group.
  - `jump_to_ref` unfolds the target's group.
  - `refresh_target` returns `Filtered`.
- **Keys**: `v` in list focus calls `App::toggle_board`, which keeps the selected issue. `Enter` on a Status header folds it. `n` and `O` show `NO_REPO_HERE`.
- **Layout**: `board`, `collapsed_statuses` and `Selected::Status(key)`, all `serde(default)`. No version bump.

## Verification

- `cargo fmt --check`, `cargo clippy --all-targets -- -D warnings`, `cargo test`. New tests: 13 board tests in `app/board.rs` (order, No status last, hide-empty, repo filter, toggle, collapse, collapse-all, header kept across a rebuild, layout round trip, jump), 2 key tests in `keys/normal.rs`, and 1 Status-options parse test.
- Live against `pgmac-net`, in tmux with isolated state:
  - `v` without a project shows the guard message.
  - SRE Harness (#2) gives `Backlog (13)` with rows from 3 repos as `repo#N`. With all states it gives `Backlog (13)` and `Done (6)`, and `[` folds both.
  - Project #1 gives `In Progress (1)`, `Done (165)` and `No status (173)`: all 339 issues.
  - `r` on a header refreshes. `n` on a header shows `no repo here — v for repo groups`.
  - Quitting and restarting resumes the board, with `Done` folded and selected, on the first frame from the snapshot.

## Deviations from the plan

- None in behaviour. One structural choice: the board fixture is shared with the key tests as `board_test_app()`, a test-only helper re-exported from `app`.
- Folds are keyed by status name, not per project, so folding `Done` in one project also folds it in the next. Repo folds work the same way (by name). This was not raised in the grilling.
