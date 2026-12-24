# Project pull requests and their runs (#289)

With a project filter on, the list shows the pull requests the project holds next to its issues, and the detail pane shows a PR's workflow runs. This is the second follow-up to the project filter ([project-filter.md](project-filter.md), #286), after the board view ([project-board.md](project-board.md), #288). Decision record: [ADR 0015](adr/0015-project-prs-are-read-only-rows-from-the-projects-own-items.md). Term: *project PR* in [CONTEXT.md](../CONTEXT.md).

## Decisions (grilled on the ticket)

| Question | Decision |
|---|---|
| Where do PRs go | Mixed into the groups: after a repo group's issues in the repo view, in their Status group on the board. |
| Issue-only filters | Hide every PR while one is on (assignee, author, included labels, priorities or statuses, dates). Label excludes keep PRs, whose labels are not fetched (#285). Text, state and repo apply. |
| Detail pane | A header (title, reference, state, project status, URL) and the PR's runs below. |
| Counts | Apart from issues: `api (3 · 2 PRs)`, and the info bar `project: SRE Harness · 19 of 19 issues · 44 PRs`. |
| Repo view vs board | The board shows every PR. The repo view shows PRs in loaded repos and counts the rest as `(N elsewhere)`. |

## How it works

- **Data** (`src/github/projects.rs`): `PROJECT_ITEMS_QUERY` selects `... on PullRequest { id number title state isDraft url headRefOid repository { name owner { login } } }`. These are scalars and one object, so the page cost is unchanged. `fold_items` puts them in `ProjectItems.prs` (`ProjectPr`). A PR missing its number or repository is counted in `other`. `prs` is `serde(default)`, so an older snapshot reads as "no PRs".
- **Rows** (`src/tui/app/project_prs.rs`): `Row::ProjectPr { pr }` indexes `ProjectItems.prs`. `passing_prs` applies the filters (`Filters::issue_only_active` hides them all). `rebuild_rows` appends a repo's PRs after its forest, and `board_rows` adds them to their Status group, whose `StatusGroup.prs` counts them. Selection survives rebuilds by the PR's node id, like any row (`app/selection.rs`, #276).
- **Keys** (`keys/normal.rs`): the read-only guard sits beside the stub and outside guards. `o`, `y` and `P` read the PR. `enter_detail` opens the pane without a comment fetch.
- **Runs** (`app/runs.rs`): `RunsState.target` holds the PR's node id. `runs_tick` builds `RunsWork::Pr`, read by `runs::fetch::load_pr` without `linked_prs`. `runs_showing()` is true on a PR whichever tab is chosen. `runs_retarget` runs once per loop pass, because `nav()` follows issue ids only.
- **Pane** (`ui/project_pr.rs`): the issue pane's `detail_regions` split, with the header in the top region and `draw_detail_runs` below.
- **Layout**: `Selected::Pr(id)`. Until the project's items land it waits in `ProjectState.resume_pr`, then is applied with the pane.

## Verified live

Read-only, against `pgmac-net`:

- Project #1 drew `Done (165 · 3 PRs)` and `No status (173 · 1 PR)`, and a merged PR read `no runs for this commit`.
- Project #2 drew `Backlog (13 · 2 PRs)` and `Done (6 · 42 PRs)`. Its info bar said `44 PRs`, and the repo view showed `claude-plugins (8 · 42 PRs)`.
- `sre-catalog#140` showed its `validate · pull_request` run. Moving to `#154` retargeted the runs.
- `x` on a PR said `pg-actions#15 is a pull request, read-only here (o opens it)`.

## Not done

Draft items are still only counted, in `other`. Writing to a PR (review, merge, labels) is out of scope.
