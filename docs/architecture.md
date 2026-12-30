# gh-issues — architecture and design notes

Built for [pgmac-net/homelabia#128](https://github.com/pgmac-net/homelabia/issues/128).

## Overview

`gh-issues` is a single-binary Rust TUI (ratatui + crossterm + tokio) that browses and manages GitHub issues across a whole organisation. The module layout deliberately mirrors [docker-registry-walk](https://github.com/pgmac-net/docker-registry-walk), the org's existing Rust TUI.

```
src/
├── main.rs          CLI (clap), panic hook, wiring
├── config.rs        ~/.config/gh-issues/config.toml (default_org, provider, copy_format, ...)
├── cwd_repo.rs      owner/repo of the git clone the app was started in
├── codespan.rs      fence and code-span rules, shared by the renderer and PR-link scanning (#157)
├── localtime.rs     UTC in, local days and times out
├── cache/           on-disk snapshot and Jev answer caches (#226): private atomic JSON, stable request hash
├── provider/
│   ├── mod.rs       IssueProvider trait, Provider alias (Arc<dyn>), name → provider factory
│   ├── types.rs     backend-neutral domain types: Issue / RepoIssues / Comment / IssueState / ...
│   ├── scope.rs     FetchScope: what a fetch pushes down to the backend (#230)
│   ├── error.rs     ProviderError (thiserror), incl. Unsupported and NotFound; found()
│   ├── http.rs      HTTP plumbing shared by every backend (rate limits, GraphQL envelope)
│   └── priority.rs  synthetic priority:* labels for backends with a native priority
├── github/
│   ├── auth.rs      token chain: --token → GITHUB_TOKEN → GH_TOKEN → gh auth token
│   ├── client.rs    GraphQL v4 client: org/repo/issue reads, mutations, PR summaries; impl IssueProvider
│   └── actions.rs   linked PRs and their Actions runs over REST (#222)
├── linear/
│   ├── auth.rs      key chain: --token → LINEAR_API_KEY → LINEAR_TOKEN
│   ├── client.rs    Linear GraphQL client; impl IssueProvider
│   └── mod.rs       priority int ↔ priority:* label mapping, synthetic-label helpers
├── jira/
│   ├── auth.rs      env creds: JIRA_BASE_URL + JIRA_EMAIL + JIRA_API_TOKEN (Basic auth)
│   ├── client.rs    Jira Cloud REST client; impl IssueProvider
│   └── mod.rs       priority name ↔ priority:* mapping, ADF flatten/wrap, Jira datetime parse
├── ci/              CiProvider trait, backend-neutral runs/jobs/steps, the estimator (gh-eta port) and repo run reads (#266, ADR 0014)
├── runs/            workflow runs for an issue's linked PRs (#222)
├── typesafe/        optional model features: label-rank inference (#156), semantic search (#158), readiness (#160)
└── tui/
    ├── app/         all state + pure logic, one file per concern (no I/O, no screen geometry)
    ├── event/       async event loop, key handlers (keys/), background tasks (spawn.rs)
    ├── ui/          pure render
    ├── layout.rs    screen geometry, computed once; shared by ui and the key handlers
    ├── linkmap.rs   detail-pane word wrap and URL positions (OSC 8 links)
    ├── markdown/    line-oriented markdown renderer for the detail pane
    ├── harness/     coding-harness PTY sessions (#23)
    ├── spinner.rs   refresh indicator glyphs and rainbow hue (#250)
    ├── theme.rs     colours, overridable per profile
    └── title.rs     the outer terminal's window title (#132)
```

## Provider abstraction ([#63](https://github.com/pgmac-net/gh-issues-tui/issues/63))

The TUI is written against `provider::IssueProvider`, a backend-neutral async trait covering the core issue operations (org-wide fetch, comments, create, mutations, label/form lookups, rate-limit state). The event loop holds a `Provider` (`Arc<dyn IssueProvider>`) and clones it into spawned tasks exactly as it used to clone the concrete client; `github::Client` implements the trait by thin delegation to its inherent methods.

One backend is chosen per session: `--provider` flag → `provider` config key → `"github"`. The factory (`provider::build`) resolves per-provider credentials — GitHub keeps its existing token chain — and rejects unknown names with the supported list. Linear ([#24](https://github.com/pgmac-net/gh-issues-tui/issues/24)) and Jira ([#25](https://github.com/pgmac-net/gh-issues-tui/issues/25)) slot in as new trait impls plus a factory arm.

Backend-specific features are **capabilities**: trait methods with safe defaults (`Err(ProviderError::Unsupported)`) paired with a `supports_*` probe the UI checks before offering the affordance. There are two today: the linked-PR summary popup (`supports_pr_summary` / `pull_request` — GitHub only) and moving an issue to another repo (`supports_move` / `move_issue` — GitHub and Linear; Jira falls back to the default). A provider that opts out gets a status-bar message instead of a doomed fetch. Domain types stay in `provider/types.rs` even when only one backend can fetch them today (e.g. `PrSummary`): the data is neutral, the fetch is a capability.

Deliberately out of scope for #63: mixed-source views (multiple providers in one list) and renaming the org/repo terminology — both revisit when a second provider lands.

### Linear provider ([#24](https://github.com/pgmac-net/gh-issues-tui/issues/24))

The second backend. Selected explicitly (`--provider linear` / `provider = "linear"`); a cwd git repo never implies Linear. Auth is a Linear personal API key (`--token` → `LINEAR_API_KEY` → `LINEAR_TOKEN`), sent raw in the `Authorization` header (no `Bearer` — that's the personal-key convention).

Concept mapping onto the shared domain types:

| Domain type | Linear source | Notes |
|---|---|---|
| `RepoIssues` | Team | `repo` = team key, `repo_url` = team URL. `org_issues` ignores its `org` arg (the workspace is the key's). |
| `Issue.number` | `issue.number` | Per-team. |
| `Issue.state` | `state.type` | `completed`/`canceled` → Closed, else Open. |
| `Issue.assignees` | `issue.assignee` | Single-assignee → a 0-or-1 vec. |
| `Issue.labels` | issue labels **+ synthetic `priority:*`** | Native priority (`1=urgent … 4=low`, `0=none`) is folded into a `priority:*` label so the app's existing sort/colour/filter/picker code needs no Linear special-casing. |
| `Issue.closed_at` | `completedAt ?? canceledAt` | |

**Priority round-trip.** Linear priority is a native field, but the UI works in `priority:*` labels. The provider bridges both directions:
- **Read:** `to_issue` inserts a synthetic `priority:<value>` label from the native int.
- **Picker/form:** `repo_labels` and `repo_form_options` append the four synthetic `priority:*` entries (ids prefixed `linear-priority:`) so the `p` picker and new-issue form have something to show. (Side effect: the `l` label editor also lists them — selecting one there sets priority, which is harmless.)
- **Write:** `set_labels` peels a `priority:*` *name* to the native `priority` field and resolves only the real names to team label ids; `create_issue` peels a synthetic priority *id* out of `label_ids` the same way. Real label ids are resolved against `real_repo_labels` (the synthetic entries are never sent to Linear).

**Capabilities.** `supports_pr_summary` stays `false` (no GitHub PR links in Linear), so the `P` keybind degrades to a status message via the #63 capability gate. `supports_move` is `true`: `move_issue` resolves the target team key to an id (`teams(filter: {key: {eq:}})`, the same lookup `real_repo_labels` uses) and calls `issueUpdate(teamId:)` — Linear remaps the issue's workflow state and label set to the target team server-side, so the provider makes no attempt to reconcile them itself (#135). Milestones and issue types have no Linear equivalent and stay empty; `projects` maps to Linear projects. Comment count is not fetched in the bulk list query (it appears when the detail pane loads the thread).

Close/reopen has no single flag in Linear — state is a per-team workflow object — so `set_state` first resolves the issue's team states and moves it to the lowest-position state of the wanted category (`completed` to close; a non-done state to reopen).

### Jira provider ([#25](https://github.com/pgmac-net/gh-issues-tui/issues/25))

The third backend and the only **REST** one (`/rest/api/3`, Jira Cloud). Selected explicitly (`--provider jira` / `provider = "jira"`). Credentials come from env — `provider::build` has no `Config`, and Jira needs more than a token: `JIRA_BASE_URL`, `JIRA_EMAIL`, and the token (`--token` → `JIRA_API_TOKEN`), combined into HTTP Basic auth (`base64(email:token)`).

Concept mapping onto the shared domain types:

| Domain type | Jira source | Notes |
|---|---|---|
| `RepoIssues` | Project | `repo` = project key, `repo_url` = `{site}/browse/{KEY}`. `org` arg ignored. |
| `Issue.id` | Issue **key** (`PROJ-123`) | Used directly in every mutation URL. |
| `Issue.number` | Numeric suffix of the key | `key_to_number`. |
| `Issue.body` | `description` (ADF) | Flattened to text via `adf_to_text`; write paths wrap text back with `text_to_adf`. |
| `Issue.state` | `status.statusCategory.key` | `done` → Closed, else Open. |
| `Issue.assignees` | `assignee` | Single → 0-or-1 vec. |
| `Issue.labels` | `labels[]` (strings) **+ synthetic `priority:*`** | Native priority (`Highest…Lowest`) folded into a `priority:*` label; Jira labels have no ids. |
| `Issue.closed_at` | `resolutiondate` | Parsed with `parse_jira_dt` (Jira's `+0000` offset isn't RFC 3339). |
| `comment_count` | `fields.comment.total` | Available in the list fetch (unlike Linear). |

**Fetch** is two-phase (like Linear): page `/project/search`, then page each project's issues via `GET /search` with JQL `project = "KEY" ORDER BY updated DESC` (`AND statusCategory != Done` unless closed are included), `startAt`/`total` pagination.

**Priority round-trip** mirrors Linear: read folds native→`priority:*`; `repo_labels`/`repo_form_options` append the four synthetic entries (ids prefixed `jira-priority:`); `set_labels` peels a `priority:*` *name* to the native `priority` field, `create_issue` peels a synthetic *id* from `label_ids`. Unlike Linear/GitHub, real labels need no id resolution — Jira labels are free-form strings sent verbatim.

**Jira-specific wrinkles:** the new-issue form's **issue type is required** (`create_issue` errors without one) and is populated from the project's `issueTypes`; `set_state` fetches the issue's workflow **transitions** and posts the one whose target `statusCategory` matches the wanted open/closed state (fails clearly if the workflow offers none); `supports_pr_summary = false`; `supports_move = false` — Jira Cloud has no per-issue move, only a Beta `POST /rest/api/3/bulk/issues/move` needing an async task poll and an explicit issue-type/status mapping per target project, so `m` degrades to a status message rather than growing that endpoint's complexity into the provider (#135); milestones and GitHub-style projects stay empty; `rate_limit` is always `None` (Jira Cloud reports no counts). ADF flattening is intentionally lossy — tables, panels, and media are dropped.

**Verification gap:** no live Jira instance was available, so the REST endpoint shapes, ADF structure, and transition workflow are covered only by unit tests against sample payloads. (The Linear live drive caught two API bugs mocks would have missed — the same risk stands here until someone runs it against a real site.)

## Data fetch strategy

Org-wide issue listing uses the GraphQL `repositoryOwner(login:).repositories` connection (organisations and user accounts) with cursor pagination, fetching each repo's `issues` connection inline (first page) and following per-repo issue cursors where a repo has more than 100 issues.

The GitHub search API (`org:X is:issue`) was rejected because it silently caps at 1000 results. Repository iteration has no such cap.

**The fetch is two-phase, and the split is a cost decision, not a structural one** (#107). GitHub bills GraphQL against a points budget where `cost = 1 + n_nested_connections × (reposFirst × issuesFirst) / 100` — a connection nested inside `issues` is charged per issue *slot requested*, regardless of its own page size or how much data comes back. Carrying `assignees` and `labels` inline cost 101 points a page (202 a refresh, 2,424/hour at the default interval). So the bulk query (`ORG_ISSUES_QUERY` / `REPO_ISSUES_QUERY`, via the `issue_fields!` macro) requests **scalars only** — cost 1 for the whole org — and `Client::hydrate_issues` fills in labels and assignees with `nodes(ids:)` batches of 100, at 2 points a batch. Measured end-to-end: **4 points, down from 202**. `issue_fields_has_no_nested_connections` fails the build if a connection reappears there. Full measurements and the rejected alternatives: `docs/graphql-api-cost.md`.

Hydration is atomic — `org_issues` returns fully populated issues — because `provider::priority` derives priority from labels and the label filters read them; a progressive render would sort the list, then reshuffle it when hydration landed.

`reposFirst` is 100 (GitHub's maximum) precisely because cost no longer scales with it: the largest page is also the cheapest, needing fewer requests for the same points.

Only open issues are fetched at startup (fast path). The first time the user cycles the state filter to closed/all, the dataset is upgraded once with a refetch that includes closed issues.

Including closed issues can push a single request's combined repo/issue page size over GitHub's GraphQL complexity budget (`Resource limits for this query exceeded`). `Client::graphql_with_backoff` catches this (`ProviderError::ResourceLimited`) and retries the same cursor with halved page sizes — cursors are opaque positions, so a smaller `first` mid-fetch is valid — down to a floor, after which the error is surfaced as readable text instead of a raw JSON dump.

## UI model

- **Row model**: the visible list is a flat `Vec<Row>` of `RepoHeader` and `Issue` entries, rebuilt (`rebuild_rows`) whenever data, filters, sort, or collapse state change. Selection is an index into this vector; each rebuild puts it back on the chosen row, or a stand-in beside it while that row is hidden (#276, `docs/selection.md`).
- **Collapse state** is a `HashSet<String>` of repo names, so it survives reloads and re-sorts.
- **Modes**: `Normal`, `Input(kind)` (single-line popup editor for filters/assignees/title/org/number/run search), `Find` (`/`, a bottom-line prompt that moves the cursor without filtering; see `docs/find-in-list.md`), `IssueFormBody` (multi-line popup editor, `BodyEditor` key handling), `CommentEditor` (multi-line editor inline at the bottom of the detail pane rather than a popup — `Editor`/`Save`/`Cancel` sub-focus via `CommentFocus`, `Tab` cycles it, `Ctrl+S`/`Esc` work from any of the three), `PrioritySet` / `LabelsSet` (picker popups editing an existing issue's priority / label set, fed by `repo_labels`), `PrPicker` / `PrSummary` (`P` in the detail pane — picker over PR links found in the issue body/comments, then a summary popup fed by `Client::pull_request`), `MovePicker` / `ConfirmMove` (`m` — picker over the org's other repos, then a confirm popup fed by `App::pending_move`; see "Moving an issue to another repo" above), `FilterMenu`, `ConfirmState` (close/reopen confirmation popup with a `[ Yes ]  [ No ]` button row — `confirm_choice` on `App`, reset to `No` on open; `←`/`→`/`Tab`/`h`/`l` toggle focus, `Enter` picks, `y`/`n`/`Esc` remain direct shortcuts), `Help`.
- **Async**: all GitHub calls run in `tokio::spawn`ed tasks that report back over an mpsc channel (`AppEvent`); the event loop `select!`s over keys and app events. The UI never blocks on the network.
- **Consistency (#196)**: issue-level mutations (state, title, description, assignees, labels/priority) return the issue as the backend holds it after the write — GitHub and Linear from the mutation payload, Jira from one follow-up `GET /issue/{key}` since its writes answer 204 — and `AppEvent::IssuePatched` replaces that one list entry in place (`App::patch_issue`). They used to trigger a full org refetch, which could read a replica that had not seen the write yet (or lose a race to an older auto-refresh), leaving stale labels and an "open" marker on a just-closed issue until the next refresh. `set_data` closes the same window from the refetch side: a loaded issue whose `updated_at` is strictly newer than the incoming copy is kept (`keep_newer_loaded`). Since #226 a move returns the moved issue and is placed by `App::apply_move`; since #249 a create returns the created issue and is placed by `App::insert_created`. Both pin the issue (`App.pins`) so a refetch that cannot see it yet does not drop it (`docs/adr/0011-*`); nothing refetches the org after a mutation, except a Jira create whose read-back failed. Comment mutations refetch only the open issue's thread (invalidating its cache entry first); adding one bumps the listed count locally. See `docs/adr/0005-*` and `docs/tree-view-in-place-updates.md`.
- **Comment threads are cached per issue** (`App::comment_cache`, keyed by issue id). `App::load_comments` returns an issue id only when a request is genuinely needed: a thread already fetched this cycle, or an issue whose `comment_count` is zero, resolves with no API call — navigating the list with the detail pane open used to cost one request per row. Both cases settle `detail.comments` to a loaded (possibly empty) thread so the pane never waits on a response that will never arrive. The cache is cleared wholesale by `set_data` and `switch_org`.
- **Two-region detail pane & inline editing**: the pane splits vertically (`detail_split` in `ui/detail.rs`, body ≈45%) into a body region (issue metadata + description, scrolled by `body_scroll`) pinned above a comments region (comment cards — author · timestamp header rule, body, bottom rule — scrolled by `comments_scroll`). Each region draws its own right-edge `Scrollbar` when its content overflows; the comments one covers the whole thread. The selection is `DetailSel { Body, Comment(i) }` (`DetailState.sel`). The pane follows the same tree keys as every nested pane (#217, [ADR 0006](adr/0006-pane-keys-are-tree-semantics-and-the-comments-viewport-edge-scrolls.md)):
- `↑`/`↓` move a row cursor (`DetailState::step`), `PgUp`/`PgDn` page, `g`/`G` jump.
- `Tab`/`Shift+Tab` move header to header (`DetailState::select`, wrapping).
- `←` folds a comment or hands focus back to the list.
- The comments viewport only edge-scrolls to keep the selection in view (`DetailState::reveal_selected` over `layout::scroll_into_view`).

Wrapping is owned by `tui::linkmap`, not ratatui: lines are pre-wrapped with `linkmap::wrap`, and `linkmap::wrapped_height` counts rows the same way. The handler measures a `DetailGeometry` with `ui::comment_height`/`body_content_height` (via `detail_metrics`), so measured and drawn geometry match exactly. Folded comments count as one row (#210). `e` edits the selected region. The single `CommentEditor` mode serves add-comment, edit-comment, and edit-description via `EditorTarget` on `App`; `submit_comment` branches to the matching mutation and an empty save is discarded except for the description.

## Mutations

| Action | GraphQL |
|--------|---------|
| add comment | `addComment` |
| edit comment | `updateIssueComment(body:)` |
| edit description | `updateIssue(body:)` |
| close / reopen | `closeIssue` / `reopenIssue` |
| edit title | `updateIssue(title:)` |
| replace assignees | `user(login){id}` lookups, then `updateIssue(assigneeIds:)` |
| replace labels | `repository.labels` lookup, then `updateIssue(labelIds:)` |
| move to another repo | `repository(owner:,name:){id}` lookup, then `transferIssue(repositoryId:, createLabelsIfMissing: true)` |

The `IssueProvider::update_comment(issue_id, comment_id, body)` signature carries the issue id for every backend even though only Jira needs it (Jira's REST comment endpoint is `PUT /issue/{key}/comment/{id}`; GitHub/Linear address a comment by its node id alone). Linear maps the description edit to `issueUpdate(description:)` and Jira to a `PUT /issue/{key}` `fields.description` (ADF), so all three backends support editing.

Assignee/label edits are whole-set replacements. Assignees use a comma-separated text input pre-filled with the current set. Labels use a multi-select picker (same mechanics as the new-issue form's labels field) fed by `repository.labels`, pre-checked with the issue's current labels — Enter submits the checked set as the new full label set.

## Moving an issue to another repo

`m` (#135) moves the selected issue: `Mode::MovePicker` lists every other repo already loaded for the org (`App::move_targets`), then commits into `Mode::ConfirmMove`, a confirmation popup naming the destination and the transfer's side effects (new issue number, mentioned users notified). Full detail: `docs/move-issue.md`.

Requiring a same-owner target isn't a corner this implementation cut — GitHub's `transferIssue` genuinely rejects cross-owner transfers, so the picker's targets (every repo the org fetch already returned) are exactly its legal target set; there is nothing to fetch for the picker to open.

The confirmed target doesn't ride inside `Mode` the way `HarnessConfirm::Kill(SessionId)` does, because a `String` payload would cost `Mode` its `Copy` bound. It lives in `App::pending_move: Option<PendingMove>` instead, captured at picker-commit time — the same "resolve now, recheck at commit" shape as `PickerState::priority_issue`/`label_issue` — so a refetch or selection change while the confirm popup is open can't retarget the mutation onto a different issue; `confirm_move` checks the captured issue id against the current selection before dispatching.

## Linked PR summaries

`P` in the detail pane scans the selected issue's body and loaded comment thread for explicit `github.com/{owner}/{repo}/pull/{N}` links (`parse_pr_links` in `provider/types.rs`) — bare `#N` is deliberately not matched, since in an issues tool it's ambiguous between an issue and a PR. Zero links reports a status message; one link fetches the summary directly; several open `Mode::PrPicker` first (reusing the filter-editor's picker machinery).

`Client::pull_request` fetches everything in one GraphQL query: title/body/state/draft, base/head refs, diffstat, `reviewDecision` plus the review list (deduped to each reviewer's latest state), comment/review-thread counts, the head commit's `statusCheckRollup` (the `CheckRun`/`StatusContext` union flattened into one DTO via `__typename`), the head commit's `checkSuites` (the PR's own Actions runs), and `defaultBranchRef`'s recent commits' `checkSuites` (the "merge to main" runs). `PrState.target` guards the async response against a stale PR (the popup closed or retargeted before it landed) — the same pattern as `PickerState.priority_issue`/`label_issue`.

## Security decisions

- Tokens never touch the config file; resolution is flag → env → `gh` CLI.
- The `Authorization` header is marked sensitive in reqwest (excluded from debug logs).
- TLS is rustls (no OpenSSL system dependency).
- Clipboard copy (`y`) is implemented via the OSC 52 terminal escape sequence written to stdout, not a system clipboard crate — keeps the "no system dependencies beyond a Rust toolchain" invariant and works over SSH (tmux passthrough handled).
- In the release workflow, `github.ref_name` is passed via `env:` rather than interpolated into the script.

## Testing

Pure logic lives in `tui/app.rs` and is covered by unit tests: filtering (state/text/repo/assignee/author/date bounds), sorting, grouping/collapse row building, selection clamping, UTF-8-safe input editing, date parsing, PR-link collection/picker/stale-drop state, and move-target computation/picker-commit/stale-selection-drop state (`tui/event/keys/move_issue.rs`). `github/client.rs` tests cover response DTO parsing (including deleted-author → `ghost`, pagination shapes, and `PrSummary` deserialisation across the `CheckRun`/`StatusContext` union and an empty rollup). `provider/types.rs` tests cover `parse_pr_links` (full URLs, dedup, trailing path/query, non-PR GitHub URLs, and rejecting bare `#N`). `github/auth.rs` tests the token chain with injected closures.

End-to-end verification for the initial release was done against the live `pgmac-net` org: initial load (106 issues / 18 repos), and a scripted keystroke session that added a comment to and closed a scratch issue through the TUI.
