# Context

Terms used across this repo's code and docs.

## Fetching and refreshing

**Refresh scope**: how much of the list a refresh refetches. Three sizes: one **issue** (`r` on an issue row), one **repo** (`r` on a repo header), and the **filtered scope** (`Ctrl+R` and auto-refresh). *Avoid*: "reload", which used to mean the whole org every time.

**Filtered scope**: the one repo an exact repo filter names, otherwise the whole org. A substring repo filter does not narrow it.

**Fetch scope** (`FetchScope`): the parameters a fetch sends to the backend: `include_closed`, assignee, author, updated-since and one label group (#230). *Avoid*: "filter" alone, which means the client-side `Filters` that decide what is shown.

**Loaded scope** (`App.loaded`): the fetch scope the loaded data was fetched with, plus the one repo it was narrowed to, if any. Partial refreshes reuse it, so one group is never fresher in kind than the others.

**Vocabulary** (`App.vocab`): every repo, assignee, author and label seen in any fetch this session, which the filter pickers offer. *Avoid*: "loaded labels", which since #230 is only what matches.

**Widen** and **narrow**: a filter change widens when it could show issues outside the loaded scope (clearing an assignee, showing closed issues), and narrows when it can only hide loaded ones. Narrowing never fetches; widening refetches the filtered scope once.

**Picks** (#285): a multi-select filter's value: the values it **includes** (`[x]`, any of them must match) and **excludes** (`[-]`, none may; beats include). *Avoid*: "inverted filter", since one filter can do both; "hidden label", since it is the issues that are hidden.

**Label filter** (#285): the filter editor's `label` row, matching whole label names. *Avoid*: "label group", which is one of the label, priority and status filters as the fetch scope sees them.

## Caching (#226)

**Snapshot**: the last loaded issues of one org on one backend, with the loaded scope they were fetched with, kept on disk and drawn at startup before the first fetch lands. Read-only: writes go to the backend and the snapshot follows. *Avoid*: "cache" alone, which also covers the Jev answer caches; "offline copy", since nothing can be edited from it.

**Usable snapshot**: one whose scope covers the wanted scope. Any other snapshot is treated as missing.

**Settle**: fold an answer from the backend (a load, refresh, patch or move) into the list. Each settle is what the snapshot saves.

**Jev answer cache**: a readiness or search answer kept on disk under a hash of the exact state sent, plus model and prompt version. Stale exactly when that input changes. *Avoid*: "Jev cache", which would include the label-rank cache, a separate thing with its own lifecycle.

**Load** (of the list): fetch data the list does not hold yet: the first load, or a widen past the loaded scope. A **refresh** refetches data it already holds. *Avoid*: calling a widen a refresh.

## Workflow runs

**Linked PR**: a pull request connected to an issue, by the issue's timeline (a cross-reference or a connected PR) or by a link in the issue's body or comments. Mentioning is enough; closing is not required. *Avoid*: "the issue's PR", since an issue can have several.

**Run**: one GitHub Actions workflow run. The tab shows a PR's runs for its current head SHA, newest per workflow and trigger event.

**Attempt**: one execution of a run. Re-running a run makes a new attempt of the same run, and the API returns the latest attempt. Not a new run.

**ETA history**: the last 10 successful runs of the same workflow and trigger event, which a forecast is learned from. *Avoid*: "cache", which is how it is held, not what it is.

**Forecast**: the figures that look ahead: time remaining (`~2m54s`, `~2m54s+`) and the ETA clock (`ETA 13:01`). Drawn in `runs_eta`, bold by default. *Avoid*: "ETA" for the whole group, since the clock time is only one part. `blocked` and `overdue` are problems, not forecasts, and use `warning`.

**Load** and **poll**: a load finds the PRs from scratch; a poll re-reads the PRs already known. *Avoid*: "refresh" for either. `r` is a refresh, and it does a load.

**Repo workflows view** (#266): what the detail pane shows while a repo header is selected: every recent run of that repo, grouped and filtered. *Avoid*: "runs tab", which is the issue-scoped region of #222.

**Page** (of runs): one list call's worth, 100 runs, newest first. The view starts with one; `L` adds the next. A poll re-reads every loaded page.

**Run filter**: status, workflow, event, branch and actor, one value each, sent to the CI backend with the list call; plus a text search that never leaves the client. Per repo, session-only. *Avoid*: "filter" alone, which means the issue list's `Filters`.

**Grouping** (of runs): one level, `flat`, `status`, `workflow` or `branch`, cycled with `v`. Saved in the layout.

**CI provider** (`ci::CiProvider`): the backend that runs workflows. Separate from the issue provider, though GitHub is both. *Avoid*: "Actions" for the abstraction; it is one backend.

**Run status** (`RunStatus`): a run's, job's or step's state in backend-neutral words: queued, waiting, running, success, failure, cancelled, skipped, neutral. *Avoid*: reading GitHub's `status`/`conclusion` strings outside the GitHub mapping.

**Completed-run cache**: jobs of finished runs on disk, keyed by run and attempt (ADR 0014). The run list itself is never cached.

## Detail pane

**Fold** is comments and tree nodes in the detail pane. **Collapse** is repo groups and sub-issue parents in the list.

## Layout (#236)

**Layout**: where you were in a view: filters, sort, collapse, the selected issue and the detail pane. Saved per view and resumed on the next start. *Avoid*: "state" (too broad: fetched data, popups and sessions are also state, and none of them are saved) and "session" (that is a harness session).

**View**: the org browsed plus the clone the app was started in, if any. One layout file per view.

**Resume**: apply a saved layout at startup. The parts that don't need data (filters, sort, collapse) apply at once, before the first fetch; the selection and the detail pane wait for the first load.

## Sub-issues (#234)

**Sub-issue**: an issue with a parent issue, which nests under it in the list. It is the only link that nests; dependencies (blocked by / blocking) and related links are counted in the detail pane. *Avoid*: "linked issue" for a sub-issue, since that covers all three.

**Ancestry**: an issue's parent, grandparent, and so on, nearest first (`Issue.ancestors`), fetched with the issue.

**Context row**: an issue drawn dim in a group where it is not a visible issue, to keep the tree whole. Two kinds: an ancestor above its sub-issues (filtered out, in another repo, or not loaded), and a **cross-repo descendant** below a visible parent (#260): a loaded sub-issue from another repo that passes every filter but the repo filter. Never counted. *Avoid*: "ghost row".

**Home row**: an issue's own row, in its own repo's group. A context row from another repo is a link to it: `Enter` jumps there (#260); `←`/`→`/`Space` stay on the dim row.

**Outside sub-issue**: a sub-issue fetched for its parent because it is not in the loaded scope (another owner or repo not fetched, closed while showing open, outside a pushed-down filter) (#261). A full issue, filtered like any other, held in `App.outside` apart from `App.repos`: drawn as a context row, never counted, read-only (`o` and `Enter` open it). *Avoid*: "stub", which has only what a descendant's ancestry carries; "loaded", which still means inside the loaded scope.

**Find** (#314): `/`, which moves the cursor to a row by its text and changes nothing about what is listed. *Avoid*: "search", which also reads as the next term.

**Text filter**: the filter editor's text field, which narrows the list by title, body and number, and is where semantic search applies.

**Completion bar** (#311): a parent's progress in the detail pane, one **segment** per sub-issue. *Avoid*: "progress bar" alone, which reads as loading.

**Status label**: an open sub-issue's `status:*` label, or `in-progress`, `in-review`, `blocked`, `todo`, `backlog`, whose colour its segment takes. *Avoid*: confusing it with **project status**, which is a project field, not a label.

**Anchor**: the visible issue of a group that a cross-repo descendant hangs under. Only visible issues anchor; a context row never does, so an epic drawn as context does not pull its whole tree into the group.

**Stub**: a context row whose issue is not loaded, known only from a descendant's ancestry. Read-only; `o` opens it.

## Selection (#276)

**Chosen row**: the row the user last moved the cursor to on purpose (a movement key, `#`, `Enter` on a link). A filter change, sort, refetch or search answer never changes it; while it is hidden the cursor sits on a stand-in, and it returns when the chosen row is visible again. *Avoid*: "anchor", which is a cross-repo descendant's visible parent (#260); "selected issue", which is whatever row the cursor is on.

**Stand-in**: the row the cursor sits on while the chosen row is hidden: the nearest surviving row below it in its group, else above, else the group's header, else the nearest group. Moving off it makes the new row the chosen row.

## Refresh indicator (#250)

**Refresh indicator**: the one-column spinner at the left of the info bar while `App.loading` is true. Glyph steps every 100 ms; colour is a rainbow hue of the time since loading began. *Avoid*: "loading spinner" or "progress bar" (it shows that data is loading, not how far along it is), and "refresh" for the runs-tab poll, which does not light it.

**Revolution**: one pass through the indicator's whole glyph set. `spinner_hue_revolutions` revolutions make one rainbow cycle.

**Config warning**: a startup problem with a config value that falls back instead of failing (so far the `spinner_*` keys). Printed to stderr and held on the status line until the first keypress.

## Pins (#249)

**Pin**: a mark on an issue this session created or moved, held until a refetch has included it (or 10 minutes pass, a refresh finds it gone, or the org changes). A refetch that lacks a pinned issue keeps it. *Avoid*: "optimistic insert" — the pinned issue is the copy the backend reported, never a guess.

## Projects (#286)

**Project**: a GitHub ProjectV2 an org or user owns, addressed by its number (`SRE Harness (#2)`). A Linear project would be one too. *Avoid*: using it for a Jira project, which this app treats as a repo (a group in the list).

**Project item**: one entry in a project: an issue, a pull request, or a draft. Issue items match list rows, and pull request items are *project PRs* (#289); drafts are counted, not shown.

**Project status**: an item's value for the project's `Status` single-select field (`Backlog`, `Done`). Shown as a badge only while the project filter is on. *Avoid*: "status" alone, which is the `status:*` label filter.

**Project filter**: the filter editor's `project` row: only issues the project holds pass. A narrowing filter over the loaded list; it never fetches issues to find items the list lacks. Its membership comes from the project's own items, fetched apart from the issue list.

**Project PR** (#289): a pull request item of the project filter's project, drawn as a read-only row (`Row::ProjectPr`) after its group's issues and never counted as an issue. Its pane is its runs. *Avoid*: "linked PR", which is a PR found through an issue.

**Project status filter** (#290): the filter editor's `project status` row, which allows only items whose project status is one of those picked (`No status` for items with none). It belongs to the chosen project and is dropped with it. *Avoid*: "status filter", which is the `status:*` label filter.

**Board view** (#288): the list grouped by project status instead of repo, toggled with `v` while a project filter is on (`App.board`; `board_active()` says whether it is in effect). *Avoid*: "board" for GitHub's own board layout, which this only mirrors.

**Status group**: one project status's issues in the board view, under a `Row::StatusHeader`. Flat: no sub-issue nesting, no context rows. **No status** is the group for issues without one, keyed `""`. *Avoid*: "column".

**Mutation target** (#294): the issue a write acts on, named when the popup that leads to it opens (`MutationTarget`: id, org, repo, number) and carried to submit. Never "the selected issue" at submit time. *Avoid*: "selected issue" for a write's subject.
