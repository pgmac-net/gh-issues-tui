# Project Status filter (#290)

With a project filter on, the filter editor's `project status` row narrows the list to items whose project Status is one of the values you pick: for example only `Backlog` and `In Progress`. It is the third follow-up to the project filter ([project-filter.md](project-filter.md), #286), after the board view ([project-board.md](project-board.md), #288) and project PRs ([project-prs.md](project-prs.md), #289). Term: *project status filter* in [CONTEXT.md](../CONTEXT.md). User-facing summary: README → Projects.

## Decisions (grilled on the ticket)

| Question | Decision |
|---|---|
| Numeric row indices | Replaced first with a `FilterField` enum, in the same PR (commit 1, no behaviour change). |
| Row with no project | Always shown on GitHub, drawn dim with `choose a project first`. `Enter` says so and opens nothing. |
| Options | The board's order: the project's Status options, then values its items carry that it no longer lists, then `No status`. |
| Project PRs | The filter applies to them. It is not an issue-only filter, so PRs keep showing, filtered. |
| Lifetime | Cleared when the project changes or is cleared. Kept across a refresh of the same project. Saved with the layout. |
| Board | Unselected Status groups go, even with `hide empty repos` off. |
| Name | `project status`. The existing `status` row (the `status:*` label filter) is unchanged. |

## How it works

- **Rows are an enum** (`app/mode.rs`): `FilterField` with `label()` and `kind()` (`Text`, `Select`, `Multi`, `Calendar`, `Toggle`).
  - `InputKind::FilterField`, `Mode::SelectField`, `Mode::SelectFieldMulti` and `Mode::Calendar` carry it, and `App.filter_menu_field` is the menu cursor.
  - Every site that gives a row meaning matches it exhaustively: `apply_filter_input`, `apply_multi_filter`, `multi_filter_values`, `current_filter_value`, `compute_select_options` and `compute_multi_options`. A new row fails to compile until each one handles it.
- **The selection** is `ProjectFilter.statuses` (`app/projects.rs`), with `NO_STATUS` (`"No status"`) standing for items with none.
  - It lives inside the project filter, so `set_project_filter` choosing another project drops it by construction.
  - `apply_project_items` only replaces the items, so a refresh keeps it. A value that has gone matches nothing.
- **Excludes** (#285): the value is a `Picks`, so a Status can be excluded as well as included. See [label-filters.md](label-filters.md).
- **Matching** goes through `ProjectFilter::status_ok`, which three places use:
  - `admits`, for issues;
  - `pr_passes`, for project PRs;
  - `board_rows`, which skips a group whose Status fails it, whatever hide-empty says.
- **Options** are `App::project_status_options`. Their order comes from `status_order`, the helper `board_rows` uses, so the picker and the board cannot disagree.
- **Without a project**, or before its items land, `project_status_ready` refuses with a status line.
- **Layout**: `SavedFilters.project_statuses` and `project_statuses_not` (`serde(default)`), restored into the `ProjectFilter` built from the saved project.
- **No fetch**: it only narrows loaded items (ADR 0008).

## Verified live

Read-only, against `pgmac-net`:

- With project #2, the picker listed `Backlog`, `Ready`, `In progress`, `In review`, `Done`, `No status`.
- Picking `Backlog` left 13 issues and 2 PRs in the repo view, down from 44 PRs. The board showed one group, `Backlog (13 · 2 PRs)`.
- Switching to project #1 emptied the selection.
- Clearing the project drew the row as `choose a project first`, and `Enter` said `project status: choose a project first`.
