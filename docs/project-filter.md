# Project filter and project Status (#286)

The filter editor gains a `project` row: pick one of the org's open GitHub Projects (ProjectV2) and the list shows only the issues that project holds, each with its project Status. This is v1 of the "Project view" ticket; a board view ([project-board.md](project-board.md), #288), project PRs and workflows ([project-prs.md](project-prs.md), #289), a Status sub-filter ([project-status-filter.md](project-status-filter.md), #290) and Linear projects are follow-ups. Terms: *project*, *project item*, *project status*, *project filter* in [CONTEXT.md](../CONTEXT.md). User-facing summary: README → Projects.

## Problem

An org's projects span repos: `pgmac-net` project #1 holds 339 issues and 4 PRs across 12 repos, and #2 holds 19 issues and 44 PRs across 3. The list is grouped by repo and had no way to show "what is in this project" or where each item stands on the project's board.

## Decisions (from the ticket's grilling)

| Question | Decision |
|---|---|
| Scope of v1 | An issue-list filter plus each issue's project Status. The board view, project PRs/workflows, a Status sub-filter and Linear projects are follow-up issues. |
| Where membership comes from | A fetch of the project's own items (`projectV2(number).items`, 100 per page, about 1 point a page), building issue id → Status. Not `projectItems` on every issue: the bulk query bills nested connections per slot, and a token without `read:project` would then lose the whole list. |
| Status display | A `[Status]` badge after the issue number and a `project: <title> · status: <value>` line in the detail pane, both only while the filter is on. No Status, no badge. |
| Items the list does not hold | Hidden, and counted on the info bar: `project: SRE Harness · 13 of 63 loaded` (since #289 PRs are counted apart: `13 of 19 issues · 44 PRs`). The filter only narrows (ADR 0008) and never fetches them. |
| Providers | GitHub only, behind `IssueProvider::supports_projects()`. The row is hidden elsewhere. |
| Persistence and refresh | Saved in the layout by project number and title. The items refetch with every filtered or org fetch (startup, `Ctrl+R`, auto-widen, auto-refresh), not with `r` on an issue or repo. The project list for the picker is fetched lazily, the first time it opens. |
| Startup and missing scope | The items are kept in the snapshot, so a resumed project view draws at once. A failed first fetch (for example `token lacks read:project`) clears the filter and says why on the status line; the list is never left empty. A failed refresh keeps the items already shown. |

## How

- **Provider** (`src/provider/mod.rs`, `types.rs`): `ProjectRef { number, title }`, `ProjectItems { issues: id → Option<Status>, other }`, and `supports_projects` / `projects` / `project_items` with unsupported defaults. `ProviderError::MissingScope` reads `token lacks read:project: gh auth refresh -s read:project`.
- **GitHub** (`src/github/projects.rs`): `PROJECTS_QUERY` and `PROJECT_ITEMS_QUERY`, both through `repositoryOwner { ... on ProjectV2Owner }`, which covers orgs and users. Items that are not issues (PRs, drafts, items the token cannot see) are counted in `other`. `the_issue_list_queries_never_name_a_project` keeps every issue-list query free of project fields.
- **App** (`src/tui/app/projects.rs`): `Filters.project: Option<ProjectFilter>` carries the project and, behind an `Arc`, its items, so `Filters::matches` can check membership. Until the items land it admits nothing. `ProjectState` on `App` holds the capability, the lazily fetched list, the picker waiting on it and the one fetch in flight. `project_work()` says what to fetch now; `project_refresh()` what to refetch with the list.
- **Event loop**: `spawn_project_work` runs after every key and event, like `refetch_if_widened`, because key handlers have no client. `spawn_project_refresh` runs inside `begin` and `spawn_fetch`. `AppEvent::ProjectList` and `AppEvent::ProjectItems` carry the org, and the items event also carries the project number, so a stale answer is dropped.
- **Filter menu**: `PROJECT_FIELD = 12`, just above `hide empty repos`, so every earlier index is unchanged (since #290 the rows are the `FilterField` enum, and `FilterField::Project` is this row). `filter_menu_rows` and `filter_menu_step` skip it when projects are unsupported, and the popup draws the same rows.
- **UI**: `issue_item` takes the Status. `body_lines`, `body_lines_links` and `body_content_height` take the project line, so the scroll clamp counts it where it is drawn.
- **Persistence**: `SavedFilters.project` (`serde(default)`) and `Snapshot.project: Option<SavedProject>` (`serde(default)`). Neither format's version changes; older files read as "no project".

## Verification

- `cargo fmt --check`, `cargo clippy --all-targets -- -D warnings`, `cargo test` (new: 6 GitHub tests, 12 app tests, 1 detail-pane height test).
- Live against `pgmac-net` in tmux: the picker lists both projects. With `SRE Harness (#2)`: 13 open issues across 3 repos, all `[Backlog]`, and `13 of 63 loaded`. Showing all states: `19 of 63 loaded`, with `[Done]` badges. The detail pane shows the project line. Quitting and restarting draws the project from the snapshot on the first frame (`cached just now · refreshing…`).
- Not exercised live: a token without `read:project`. Covered by `a_missing_read_project_scope_names_the_fix` and `a_first_failure_drops_the_filter_and_a_refresh_failure_keeps_it`.

## Deviations from the plan

- The info-bar count reads `N of M loaded` rather than `N shown · M not in list`: it counts loaded members, which other filters (repo, state) may still hide, so "shown" would have been wrong.
- While a newly chosen project's items load, the filter shows nothing and the info bar says `loading…`. The plan was silent on this; showing everything would have looked like the filter was on when it wasn't.
