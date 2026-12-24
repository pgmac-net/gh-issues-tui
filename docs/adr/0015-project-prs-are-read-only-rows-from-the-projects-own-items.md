# 15. Project PRs are read-only rows from the project's own items

## Status

Accepted (#289).

## Context

#289 asks the project view to show the pull requests a project holds, and their workflow runs. `pgmac-net` project #2 holds 19 issues and 44 PRs. Until now every PR item was counted in `other` and never shown.

The list's rows are issues. Every key that writes (`x`, `e`, `c`, `a`, `l`, `t`, `p`, `m`, `A`) and every filter but text and state is about an issue. A PR has no assignee filter match here, no priority label and no sub-issue parent. The runs tab finds its PRs through an issue (`linked_prs`). A PR item already says which PR it is.

## Decision

1. **PR rows come from the project's items, never from the issue list.** `PROJECT_ITEMS_QUERY` reads a PR item's number, title, state, draft flag, URL, head SHA and repository into `ProjectItems.prs`. The issue list queries still name no project field, and nothing fetches PRs another way.
2. **A PR is its own row kind, `Row::ProjectPr { pr }`**, an index into `ProjectItems.prs`. It is never an issue: `selected_issue()` is `None` on it, it never counts as an issue, and group headers count PRs apart (`api (3 · 2 PRs)`).
3. **It is placed after its group's issues.** In the repo view that is its repo's group, which shows when it holds only PRs. A PR in a repo with no group (another owner, or a repo not loaded) is counted on the info bar as *elsewhere*. On the board it is in its Status group, whatever its repo.
4. **Only filters a PR can answer apply.** Text (title, or `#N`), state (merged reads as closed) and the repo filter. Any filter only an issue can answer (assignee, author, priority, status labels, dates) hides every PR. *Amended by #285:* a label, priority or status filter that only **excludes** keeps PRs. Their labels are not fetched, so a PR carrying an excluded label still shows; hiding all of them would empty the project view for as long as a saved exclude is on.
5. **It is read-only.** A guard beside the stub and outside guards refuses the write keys and names the PR. `o` opens it, `y` copies its reference, `P` summarises it, `Enter` opens the pane.
6. **Its pane is its header and its runs.** The runs tab keys on the PR's node id (node ids never collide with issue ids) and reads it as a one-PR list (`RunsWork::Pr`), with no comment wait and no `linked_prs`. The split is the issue pane's (`detail_regions`), so the runs keys' scroll clamps hold.
7. **A per-loop pass retargets the runs for a PR row** (`runs_retarget`). `nav()` follows the selection by issue id, which a PR has none of. It acts only on a change of target, so a failed read is never retried in a loop.

## Consequences

- A PR's runs use ADR 0007's scheduling unchanged: one timer, polled only while an active run is on an open PR.
- A merged PR has no merge time from the project's items, so it is read as not open and never polled.
- A saved PR selection waits for the project's items (`ProjectState.resume_pr`), since the first data load can beat them.
- Draft items are still only counted, in `other`.
