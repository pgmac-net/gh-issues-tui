# gh-issues

Interactive TUI for browsing and managing GitHub issues across an entire organisation, written in Rust with [ratatui](https://ratatui.rs).

Issues from every repository in the organisation are listed in one place, grouped by repo with collapsible groups. Filter, sort, inspect, comment on, close/reopen, re-assign, re-label, re-title, and move issues to another repo — or jump out to the GitHub website — without leaving the terminal.

## Install

Download a binary from the [releases page](https://github.com/pgmac-net/gh-issues-tui/releases), or build from source:

```sh
cargo build --release
# binary at target/release/gh-issues
```

## Usage

```sh
gh-issues --org my-org          # open issues only (default)
gh-issues --org my-org --all    # include closed issues in the initial fetch
gh-issues                       # inside a repo clone: that repo's owner, filtered to the repo
gh-issues --refresh 60          # auto-refresh every 60 seconds (0 disables)
gh-issues --no-cache            # forget this org's cached issues and start cold
gh-issues --fresh               # start clean instead of resuming where you left off
gh-issues --provider github     # issue backend (default: github; currently the only one)
```

`--org` accepts an organisation or a user account.

`--provider` selects the issue backend: `github` (default), `linear`, or `jira`.

### Linear backend

```sh
LINEAR_API_KEY=lin_api_… gh-issues --provider linear
```

Set `provider = "linear"` in the config to make it the default. Selection is explicit only — a git repo in the cwd never implies Linear.

Authentication uses a Linear **personal API key**: `--token` flag → `LINEAR_API_KEY` → `LINEAR_TOKEN`. As with GitHub, the key is never stored in the config file.

How Linear concepts map onto the UI:

| UI concept | Linear |
|---|---|
| Repo group | Team (shown by team key, e.g. `ENG`) |
| Issue number | Per-team issue number |
| `priority:*` label | Linear's native priority field, surfaced as a synthetic label so sort/colour/filter/`p` all work; setting it writes the native field back |
| Assignees | Single assignee (the list holds 0 or 1) |
| Close / reopen | Moves the issue to a `completed` / open workflow state in its team |
| Move issue (`m`) | Moves the issue to another team; Linear remaps its workflow state and label set to the target team itself |
| `--org` | Ignored — the workspace is fixed by the API key |

Not available on Linear: the linked-PR summary (`P`) and workflow runs (`R`) — Linear issues have no GitHub PR links, so the keys report "not supported". Linear has no milestones or issue types in the GitHub sense; those form fields stay empty. The list view does not show a comment count for Linear issues (the count appears once you open the detail pane).

### Jira backend

```sh
JIRA_BASE_URL=https://your-site.atlassian.net \
JIRA_EMAIL=you@example.com \
JIRA_API_TOKEN=… \
gh-issues --provider jira
```

Jira **Cloud** only. Authentication is HTTP Basic with your email + an [API token](https://id.atlassian.com/manage-profile/security/api-tokens); all three env vars are required (`--token` overrides `JIRA_API_TOKEN`). Set `provider = "jira"` in the config to make it the default. As with the other backends, no secret is stored in the config file.

How Jira concepts map onto the UI:

| UI concept | Jira |
|---|---|
| Repo group | Project (shown by project key, e.g. `PROJ`) |
| Issue number | Numeric suffix of the issue key (`PROJ-123` → `123`) |
| `priority:*` label | Jira's native priority (`Highest`→urgent … `Low`/`Lowest`→low), surfaced as a synthetic label so sort/colour/filter/`p` all work; setting it writes the native field back |
| Body | Description is Atlassian Document Format (ADF); it's flattened to plain text for display and wrapped back to ADF when you create an issue or comment |
| Assignees | Single assignee (the list holds 0 or 1) |
| Close / reopen | Runs a workflow transition to a Done / not-Done status (needs a matching transition in the project's workflow) |
| Issue type | Required when creating an issue — the new-issue form's type picker is populated from the project |
| `--org` | Ignored — the site is fixed by the credentials |

Not available on Jira: the linked-PR summary (`P`) and workflow runs (`R`), which need GitHub PR links, milestones, and moving issues to another project (`m`) — Jira Cloud has no per-issue move, only a Beta bulk-move endpoint requiring an explicit issue-type/status mapping, so the key reports "not supported". Rich ADF formatting (tables, panels, media) is dropped when flattening to text.

### Starting inside a repository clone

When run from a directory inside a git repository whose `origin` remote points at github.com, `gh-issues` browses that remote's owner with the repo filter pre-set to the repository — so you see just that repo's issues immediately. Only that repo is fetched, so startup is quick in a large org. Clear the filter (`F` → `c`, or empty the repo field) to see the whole organisation again; the org is fetched then.

Resolution order for what to browse:

1. `--org` flag (the detected repo filter is applied only when the remote's owner matches)
2. the cwd's `origin` remote owner + repo filter
3. `default_org` from the config file

### Authentication

A GitHub token is resolved in this order:

1. `--token <TOKEN>` flag
2. `GITHUB_TOKEN` environment variable
3. `GH_TOKEN` environment variable
4. `gh auth token` (the GitHub CLI's stored login)

On a machine with `gh` logged in, no configuration is needed.

The token needs these classic OAuth scopes:

| Scope | Needed for | Without it |
|---|---|---|
| `repo` | browsing, every issue and comment write, the runs tab | nothing works |
| `read:project` | listing the repo's projects in the new-issue form (`n`); the project filter (`F` → project) | the form's project row reads `unavailable — token lacks read:project`; issues can still be created, without a project. Choosing a project in the filter clears it again with `project filter cleared: token lacks read:project: gh auth refresh -s read:project`; the list itself is unaffected |
| `project` | adding a new issue to a project from the form; includes `read:project` | the issue is still created and shown, without the project; the status line reads `created #N in repo — not added to project: token lacks project` |

`gh auth login`'s default scopes include `repo` but no project scope. To add it to an existing login:

```sh
gh auth refresh -h github.com -s project
```

If `GITHUB_TOKEN` or `GH_TOKEN` is set in your environment, `gh` uses that token and leaves the stored login alone, and so does this app (see the order above). Unset the variable first, for example `env -u GITHUB_TOKEN gh auth refresh -h github.com -s project`. Check the result with `gh auth status`, which lists the token's scopes.

### Configuration

Optional TOML config at `~/.config/gh-issues/config.toml`:

```toml
default_org = "my-org"
provider = "github"         # issue backend (default: "github"; currently the only one)
default_collapsed = false   # start with repo groups expanded (default: true)
refresh_interval = 300      # seconds between auto-refreshes, 0 disables (default: 300)
restore_layout = true       # resume where you left off, and save where you are (default: true)
cache = true                # keep the last loaded issues on disk and draw them at start (default: true)
hide_empty_repos = true     # hide repo groups with no visible issues (default: true)
copy_format = "{owner}/{repo}#{number}"   # `y` clipboard format (default shown)
spinner_glyphs = "⠋⠙⠹⠸⠼⠴⠦⠧⠇⠏"          # refresh indicator frames, one column wide each (default shown)
spinner_hue_revolutions = 10              # glyph revolutions per rainbow cycle, >= 1 (default: 10)
infer_priority_ranks = false              # rank non-`priority:` labels (P0, sev1…); needs TYPESAFE_API_KEY (default: false)
send_issue_text = false                   # send issue text for the readiness badge and semantic text search; needs TYPESAFE_API_KEY (default: false)

default_harness = "claude"                # harness `A` launches (unset: `A` asks)
workspace_roots = ["~/pgmac", "~/projects"]   # searched for a repo's clone

[workflows]                               # where the repo workflows view starts (all optional)
group = "branch"                          # flat | status | workflow | branch (default: status)
status = "failure"                        # a run status word, as in the filter menu
event = "push"
branch = "main"
actor = "pgmac"
search = ""                               # text search

[harnesses.claude]                        # built in; shown here to override it
command = ["claude", "attach", "{bg_id}"]
bg_dispatch = ["claude", "--bg", "--name", "{ref}", "/pgmac-workflows:pickup-ticket {ref}"]
```

With `default_org` set, plain `gh-issues` works without `--org`. By default the issue list starts with every repo group folded; groups can still be expanded as normal (`Space` / `]`), and repos you expand stay expanded across reloads. When only one repo group is visible (for example when started inside a repo clone), that group starts expanded. Set `default_collapsed = false` to start with everything expanded. The `[workflows]` table sets the repo workflows view's starting grouping and filters — see [docs/repo-workflows.md](docs/repo-workflows.md#starting-state). Tokens are never stored in the config file.

`copy_format` controls what `y` puts on the clipboard, with `{owner}`, `{repo}`, and `{number}` placeholders substituted from the selected issue. The default (`{owner}/{repo}#{number}`) is the short form GitHub tools and Claude Code understand.

`infer_priority_ranks` makes priority sort, title colouring, the priority filter picker and the `p` (set priority) picker work on repos that label priority `P0`/`P1`, `sev1`, `blocker` and the like rather than `priority:high`. It asks TypeSafe's System One model to rate each unfamiliar label name, and needs `TYPESAFE_API_KEY` in the environment as well — either one missing leaves it off. Only label *names* are sent, never titles, bodies or the org name.

On a repo that **does** use `priority:*`, nothing changes: the `p` picker offers those labels and writes exactly what it always did. On a repo that **does not**, `p` offers the repo's own ranked labels — and because setting one replaces the issue's existing priority label, any write that would remove a label the model ranked asks first, naming each one. Details: [`docs/priority-rank-inference.md`](docs/priority-rank-inference.md) and [`docs/inferred-priority-write-path.md`](docs/inferred-priority-write-path.md).

`send_issue_text` lets the app send issue **text** — titles, bodies and comment text — to TypeSafe, for the ticket-readiness badge in the detail pane and for **semantic text search**, which adds issues judged to be *about* the query to the usual substring hits a few seconds later ([`docs/semantic-search.md`](docs/semantic-search.md)). It needs `TYPESAFE_API_KEY` too. This is a separate and much larger disclosure than `infer_priority_ranks`, which sends only label names: a private issue thread is often the most sensitive text in a repo. The two flags are independent in both directions, and neither ever sends the org or repo name. The badge is advisory — it cannot affect, delay or block a harness launch. Details: [`docs/ticket-readiness.md`](docs/ticket-readiness.md) and [`docs/adr/0004-*`](docs/adr/0004-issue-text-may-be-sent-behind-a-second-consent.md).

`default_harness`, `workspace_roots` and `[harnesses.*]` configure sending an issue to a coding agent — see [Coding harnesses](#coding-harnesses) below.

### Coding harnesses

`A` on an issue starts a coding agent in that repo's clone, primed with the ticket, in an embedded terminal pane. Full detail: [`docs/harness-sessions.md`](docs/harness-sessions.md).

```toml
default_harness = "claude"
workspace_roots = ["~/pgmac", "~/projects"]

[harnesses.claude]
command = ["claude", "attach", "{bg_id}"]
bg_dispatch = ["claude", "--bg", "--name", "{ref}", "/pgmac-workflows:pickup-ticket {ref}"]

[harnesses.opencode]
command = ["opencode", "run", "work on {url}"]

[harnesses.pi]
command = ["pi", "--name", "{ref}", "work on {ref}: {url}"]

[harnesses.copilot]
command = ["copilot", "--allow-tool", "write, edit, shell(git status:*), shell(git diff:*), shell(git add:*), shell(git commit:*), shell(git branch:*), shell(git checkout:*), shell(git switch:*), shell(git rebase:*), shell(git push origin:*), shell(git log:*), shell(git stash:*)", "--deny-tool", "write(.git/**), edit(.git/**), shell(git config:*), shell(git remote:*), shell(git clone:*)", "--no-ask-user", "-p", "work on {ref}: {url}"]

[harnesses.codex]
command = ["codex", "work on {ref}: {url}"]
```

`command` is an **argv array, never a shell string** — placeholders expand into individual arguments, so issue text containing quotes or `$(…)` is inert. Available placeholders are `{owner}`, `{repo}`, `{number}`, `{ref}` (`owner/repo#number`, always canonical), `{url}`, and `{bg_id}` (only set when `bg_dispatch` is — see below).

`claude`, `opencode`, `pi`, `copilot` and `codex` ship built in; defining a harness of the same name overrides it, and defining a new one leaves the others in place. A harness may set its own `workspace_roots`.

Sessions started with `A` are reachable from claude.ai and the Claude mobile app only if `"remoteControlAtStartup": true` is set in Claude Code's `~/.claude/settings.json`. A separate `claude remote-control` server does not feed this tool and is not listed by `Z`. See [Remote Control](docs/harness-sessions.md#remote-control-206).

`bg_dispatch` is optional, and only meaningful for a harness with a background supervisor like Claude Code's to dispatch to: it runs first (off the PTY) to start a background session, then `command` attaches a PTY viewer onto the `{bg_id}` it resolved to — the split that lets a session survive gh-issues-tui quitting. None of the other four have that concept, so `command` runs directly on the PTY for them, same as `claude` did before background dispatch. `opencode` and `copilot` run one prompt non-interactively and exit (`-p`/`run`); `pi` and `codex`, like `claude`, start interactive and stay attached. `copilot -p` can't pause for a permission prompt or a clarifying question, and an issue's title/body is attacker-controlled in a public repo. `--allow-tool` patterns match the full command line, not just the tool name, so `shell(git:*)` alone is not actually a safe boundary — `git config alias.x '!…'`, `ext::`/`--upload-pack` transports and repo hooks are all just "git." The grant instead names specific subcommands, scopes `push` to the `origin` remote so an injected instruction can't exfiltrate to an arbitrary URL, and `--deny-tool` (which beats any broader allow) blocks `config`/`remote`/`clone` plus writing anywhere under `.git/` — closing the "plant a hook via `write`, then any git subcommand triggers it" path that no subcommand allowlist alone reaches. `--no-ask-user` applies for the same reason it needs a tool grant at all. `codex` needs neither since it stays attachable, so a human can catch a bad action before it runs. `codex`, `pi` and `copilot`'s argv were each verified against docs rather than run locally (`codex`/`copilot` aren't installed on the machine this was written on; `pi` was run live, just with no model configured).

Every one of these agents (`claude`, `codex` and `copilot` confirmed; `pi` only via a separate opt-in extension, `pi-subagents`) can spawn its own subagents for a task — that's a property of the harness's own runtime, not something this tool configures.

A harness runs in the current directory's repo when that is the issue's repo; otherwise in the first `<root>/<repo>` that exists across `workspace_roots`. If none does, nothing launches and the message names every path tried.

### Refreshing

`r` refetches only what is selected: one issue (and its comment thread, if the detail pane is open), or one repo's issues when a repo header is selected. An issue or repo that no longer exists is removed from the list, and the status line says so. `Ctrl+R` refetches the filtered scope: just the repo when the repo filter names one exactly (as it does when you start inside a clone), otherwise the whole org. To refresh everything while a repo filter is on, clear the filters (`F` then `c`) first. A refresh key pressed while another refresh is running does nothing. Full detail: [docs/granular-refresh.md](docs/granular-refresh.md).

### Resuming where you left off

The next start picks up where the last one ended: filters, state filter, sort, collapsed repo groups and sub-issue parents, the selected issue and list position, and the detail pane (open or closed, focus, the comments or runs tab, folded comments), and the repo workflows view's grouping. Not saved: the org (startup still decides it), popups and half-typed input, harness sessions (they reattach on their own) and the fetched data.

Each view has its own layout: one per org, and one per clone you start the app in (`pgmac-net.json`, `pgmac-net@gh-issues-tui.json`). Copies on different views never interfere. If you run two on the same view, the last to exit wins. What you pass at startup beats what was saved: `--org`, the repo filter detected from the clone, and `--all`. Switching org with `w` saves the old org's layout and resumes the new one's.

The layout is written about two seconds after anything changes, as well as on quit, so closing the terminal window or a crash loses at most the last couple of seconds. If the saved issue has since been closed or moved, you start at the top of the list. A missing, corrupt or older-version file is ignored.

Files live in `~/.local/state/gh-issues/layout/` (`$XDG_STATE_HOME` is honoured). macOS and Windows have no state directory, so they use the local-data one (`~/Library/Application Support/gh-issues/layout/`, `%LOCALAPPDATA%\gh-issues\layout\`). `--fresh` starts one session clean and still saves on exit; `restore_layout = false` in the config never restores and never saves. Full detail: [docs/layout-state.md](docs/layout-state.md).

### Sub-issues

Sub-issues nest under their parent in the list, to any depth, with `▾`/`▸` to collapse a parent and GitHub's own progress after its title (`5/5`, which counts children that are closed or filtered out). When a filter hides a parent, it stays as a dim row with a hollow dot (`○`), so the tree keeps its shape. A parent that isn't loaded at all (closed while you show open issues, or in another repo or owner) is drawn the same way from what the child knows about it. It's read-only: write keys say it isn't loaded, and `o` opens it. Every issue stays in its own repo's group, so a parent from another repo shows with its repo name. The reverse works too: a parent also lists its loaded sub-issues from other repos, dim, under it (`web#20` under `api#10`), as long as they pass your filters; the repo filter doesn't hide them. `Enter` on a dim row from another repo jumps to that issue's own row (`←`/`→`/`Space` fold and unfold it in place). Sub-issues that aren't loaded (another owner, a repo or state not fetched) are fetched for their parent after each refresh and shown the same way, read-only: `Enter` and `o` open them in the browser (GitHub only). The detail pane adds one line for an issue's links when it has any: `parent: #227 …` and `blocked by` / `blocking` / `related` counts. Linear and Jira show one level of parent. Full detail: [docs/sub-issues.md](docs/sub-issues.md).

A parent's detail pane also draws a completion bar under the readiness line, one segment per sub-issue with `completed/total` after it (GitHub only):

```
█████▉█████▉█████▉█████▉█████▉████▉████▉ 1/7
```

Closed segments come first, in the profile's `closed` colour (purple by default). An open segment takes the colour of its status label (`status:*`, or `in-progress`, `in-review`, `blocked`, `todo`, `backlog`), and is light grey without one. Full detail: [docs/sub-issue-completion-bar.md](docs/sub-issue-completion-bar.md).

### Filters and fetching

On GitHub, the state, assignee, author and "updated after" filters, plus the included values of the label, priority **or** status filter (when only one of the three has any), are sent with the fetch, so a refresh brings back only matching issues. Narrowing a filter applies instantly from what is already loaded. Widening one past what was fetched (clearing the assignee, an earlier date, showing closed issues) is served from the cache when the cache holds it, and otherwise fetches once by itself, with the status line `filters widened, loading…`. A refresh never fetches less than is loaded, so toggling a filter back and forth fetches at most once. What is shown is always decided by the filters in the app, so the list is the same either way, just smaller to fetch. The filter pickers offer every repo, person and label seen this session, not only those in the current results. Linear and Jira fetch as before, filtering in the app. Full detail: [docs/filter-pushdown.md](docs/filter-pushdown.md).

### Including and excluding labels

The filter editor's `label` row lists every label seen this session. In its picker `Space` steps a label through `[ ]` (off), `[x]` (include) and `[-]` (exclude). An issue shows when it has **any** included label and **none** of the excluded ones, so to hide security work, exclude `security`: the row reads `-security`, and `bug, -security` shows bugs that aren't security issues. The `priority`, `status` and `project status` rows work the same way. Excludes are saved with your layout, and `F` → `c` clears them. Full detail: [docs/label-filters.md](docs/label-filters.md).

### Projects

On GitHub, the filter editor's `project` row (`F`, then the row above `hide empty repos`) limits the list to the issues one of the org's open projects holds. Its picker lists the org's projects the first time it opens. While the filter is on, each issue row shows its project Status after the number (`#79   [Backlog] …`), the detail pane adds a `project: SRE Harness · status: Backlog` line, and the info bar says how much of the project is loaded: `project: SRE Harness · 13 of 19 issues · 44 PRs`. Issues it doesn't count as loaded are closed ones while only open ones are shown, and issues in another owner's repos; draft items are counted as `other`. The filter only ever narrows what is loaded, so it never fetches them; `f` to show closed issues still widens as usual. Choosing a project shows nothing until its items arrive (about a second), never everything. The items are refreshed with `Ctrl+R` and auto-refresh, saved with your layout, and kept in the cache, so a resumed project view draws at once. Needs the `read:project` scope (see [Authentication](#authentication)); without it the filter clears itself and says why. Linear and Jira have no project row. Full detail: [docs/project-filter.md](docs/project-filter.md).

With a project filter on, `v` in the list switches to the **board view**: one group per project Status, in the project's own column order (`Backlog`, `In Progress`, `Done`, …), then any Status the project no longer lists, then **No status** last. Groups are flat, so sub-issues sit in their own Status group rather than under their parent, and each row names its repo (`sre-catalog#141 [Backlog] …`) because a group mixes repos. Every filter still applies, the repo filter included, and the active sort orders each group. Empty groups follow `hide empty repos`. On a Status header, `Space`, `Enter`, `←`, `→`, `[` and `]` fold and unfold, `r` refreshes like `Ctrl+R`, and `n` and `O` say there's no repo there. `v` again goes back to repo groups. The choice and the folded groups are saved with your layout. Clearing the project filter shows repo groups until a project is chosen again. Full detail: [docs/project-board.md](docs/project-board.md).

The project's **pull requests** show too, as dim `⇄` rows after a group's issues: `⇄ sre-catalog#140 [Backlog] audit: catalog-139`, with `merged`, `closed` or `draft` after the title. Groups count them apart (`api (3 · 2 PRs)`). On the board every PR is in its Status group. In repo groups a PR whose repo has no group (another owner, or a repo not loaded) is counted on the info bar as `(N elsewhere)`. Text, state and repo filters apply to PRs; any filter only an issue can answer (assignee, author, included labels, priorities or statuses, dates) hides them. Excluded labels don't: a PR's labels aren't fetched, so a PR carrying an excluded label still shows. A PR is read-only here: `Enter` opens the detail pane on its header and its workflow runs, `o` opens it, `y` copies its reference and `P` summarises it. Full detail: [docs/project-prs.md](docs/project-prs.md).

The filter editor's `project status` row, just below `project`, narrows the list to items whose project Status is one of those you tick, such as `Backlog` and `In Progress`. It lists the project's Status values in its board order, then `No status` for items with none. It applies to issues and the project's pull requests alike. `Space` again excludes a Status instead, such as everything but `Done`. On the board, the groups left out disappear even with `hide empty repos` off. Choosing another project, or clearing it, clears the selection; a refresh keeps it, and it is saved with your layout. Until a project is chosen the row is dim and says `choose a project first`. Full detail: [docs/project-status-filter.md](docs/project-status-filter.md).

### Caching

The last loaded issues of each org are kept on disk, so the next start draws the list at once (about 0.3 s instead of 7.5 s on a 200-issue org). The info bar says `cached 2h ago · refreshing…` while the app asks the backend in the background, which always happens. If that fails, the cached list stays usable and the bar says `refresh failed`. Edits still go straight to the backend; the cache only follows. With `send_issue_text` on, readiness and search answers are kept too, so an unchanged issue is not sent to Jev again.

Files live in `~/.cache/gh-issues/<provider>@<host>/<org>/` (`$XDG_CACHE_HOME` is honoured; `~/Library/Caches/gh-issues/` on macOS, `%LOCALAPPDATA%\gh-issues\` on Windows). They hold your issues' titles and bodies, so they are private to your user (`0600`). `--no-cache` wipes one org's cache and starts cold; `cache = false` in the config turns it off. Full detail: [docs/caching.md](docs/caching.md).

### Auto-refresh

The issue list refetches the whole org every `refresh_interval` seconds (default 5 minutes) so new and updated issues appear without a key press, and the cache stays fresh for the next start even while a repo filter is on. The `--refresh <SECS>` flag overrides the config value; `0` disables it. A background refresh keeps your selection on the same issue and skips a beat while a fetch is already running, the API is rate-limited, or you are mid-edit (typing in an input, a menu, or a confirmation).

### Refresh indicator

While issue data is being fetched (startup, `r`, `Ctrl+R`, auto-refresh), the first column of the bottom info bar shows a spinner that cycles through the colours of the rainbow, starting at red. With the defaults it completes a rainbow every 10 seconds, so the colour tells you how long the refresh has been running. It is blank when idle. `spinner_glyphs` sets a custom frame set (each frame exactly one terminal column wide; a single character gives a colour-only indicator) and `spinner_hue_revolutions` sets how many trips round the frame set make one rainbow. A bad value falls back to the default and shows a warning on the status line until your first keypress. Details: [`docs/refresh-indicator.md`](docs/refresh-indicator.md).

### Clipboard

`y` copies the selected issue's short reference via an [OSC 52](https://www.reddit.com/r/vim/comments/k1ydpn/a_guide_on_how_to_copy_text_from_anywhere/) terminal escape sequence rather than talking to a system clipboard library, so it works the same locally and over SSH (tmux passthrough is handled automatically). It needs a terminal emulator with OSC 52 support — true of most modern terminals (iTerm2, Alacritty, Kitty, WezTerm, Windows Terminal) — and, if you're not local, an SSH client/terminal combination that lets OSC 52 through.

### Colour profiles

Define any number of `[color_profiles.<name>]` tables and pick one with `color_profile`:

```toml
color_profile = "gruvbox"

[color_profiles.gruvbox]
accent      = "#83a598"   # repo headers, prompts, help keys
dim         = "#928374"   # issue numbers, dates, metadata
selected_bg = "#3c3836"   # selection bar (list + pickers + calendar)
selected_bg_unfocused = "#32302f"  # selection in the pane without focus
open        = "#b8bb26"   # open-issue dot and label
closed      = "#d3869b"   # closed-issue dot and label
assignee    = "#fabd2f"   # assignee badges / detail meta line
warning     = "#fe8019"   # rate-limit warnings, y/n prompts
error       = "#fb4934"   # errors
label_fallback = "blue"   # labels with unparsable GitHub colours
code_bg     = "#1d2021"   # fenced/inline code background
code_fg     = "#ebdbb2"   # fenced/inline code text, and unclassified tokens
code_keyword = "#fb4934"  # keywords, and json/yaml/toml keys
code_string  = "#b8bb26"  # string literals
code_comment = "#928374"  # comments
code_number  = "#d3869b"  # numeric literals
runs_eta      = "#fabd2f" # runs tab: time left and ETA clock (default: warning)
runs_eta_bold = true      # runs tab: bold forecast (default: true)
runs_elapsed  = "#928374" # runs tab: time taken (default: dim)
runs_progress = "#b8bb26" # runs tab: done/total counts, 1/2 jobs (default: open)
subissue_todo = "#bdae93" # sub-issue bar: not started (default: light grey)

[color_profiles.mono]
accent = "white"
selected_bg = "8"
```

Every entry is optional — unset entries keep the built-in colour. The four `runs_*` entries follow the colour named in their comment as your profile sets it, so a profile that recolours `warning`, `dim` or `open` gets a matching runs tab without setting them. Values accept ratatui colour names (`"cyan"`, `"lightgreen"`, `"dark gray"`), hex (`"#2d5aa0"`), or ANSI indexes (`"8"`). Naming a profile that isn't defined is a startup error listing the profiles that are.

#### Syntax highlighting

Fenced code blocks are token-highlighted for `sh`, `yaml`, `json`, `toml`, `rust`, `python`, `go` and `js`/`ts` (with the usual aliases — `bash`, `yml`, `rs`, `py`, `golang`, `typescript`, …). Any other info string, or none, renders the block flat in `code_fg` exactly as before.

There's no on/off switch: point the four `code_*` token colours at `code_fg` to turn highlighting off.

```toml
[color_profiles.flat]
code_fg      = "#dcdcdc"
code_keyword = "#dcdcdc"
code_string  = "#dcdcdc"
code_comment = "#dcdcdc"
code_number  = "#dcdcdc"
```

## Keys

| Key | Action |
|-----|--------|
| `j`/`k`, `↑`/`↓` | in the list: move the selected row. In the detail pane: move through the body and comments — a comment taller than the view scrolls a row at a time until its bottom shows, then the next `↓` selects the next comment (no wrap) |
| `PgUp`/`PgDn` | a page of `↑`/`↓` in the **focused** pane |
| `g`/`G`, `Home`/`End` | top / bottom of the **focused** pane (in the detail pane: the body / the last comment) |
| `←` | "out one level". In the list: on an expanded parent issue, collapse its sub-issues; on a sub-issue, select its parent; on a top-level issue, select its repo header; on an expanded header, collapse it. In the detail pane: fold an open comment; from a folded comment or the body, return focus to the list |
| `→` | "in one level". In the list: expand a collapsed header or parent issue; on an expanded header, select its first issue; on any other issue, move into the detail pane (opening it if closed). In the detail pane: unfold a folded comment |
| `Space` / `Enter` | mostly the same key: on an issue, the same as `→`; on a comment, fold/unfold it. On a repo header they differ: `Space` collapses/expands the group, `Enter` always opens (or focuses) the repo workflows view. Exception: `Enter` on a dim row (`○`) for an issue from another repo jumps to that issue's own row, while `Space` and `←`/`→` stay on the dim row |
| `[` / `]` | collapse all / expand all in the focused pane — repo groups and sub-issue parents in the list, comments in the detail pane |
| `Tab` / `Shift+Tab` | from the list: switch into the detail pane. In the detail pane: jump to the next / previous comment header (wrapping) |
| `Esc` / `q` | close the detail pane (from either pane) |
| `o` / `O` | open issue / repo in the browser (on a dim row, the issue and repo it belongs to) |
| `y` | copy the selected issue's short reference (`owner/repo#number`) to the clipboard, via OSC 52 |
| `/` | [find in the list](#find-in-the-list): move to a row by its name, title or `#number`, without filtering; in the repo workflows view, search runs |
| `#` | jump the selection to a loaded issue by number (moves the selector bar; does not filter — reveals a hidden match by clearing filters and relaxing the state filter, searches the current repo group first) |
| `f` | cycle state filter: open → closed → all (in the repo workflows view: filter runs) |
| `F` | filter editor (repo, assignee, author, label, priority, status, created/updated/closed date bounds, project) |
| `s` / `S` | cycle sort key / toggle direction |
| `w` | switch org/owner (free-text; resets filters and view state) |
| `c` | add a comment: opens the detail pane (if closed) and its inline editor section (`Ctrl+S` submits, `Esc` discards) |
| `e` | edit the selected detail region inline — the issue description (body) or the selected comment — in the same editor section |
| `x` | close or reopen the issue (confirmation popup: `←`/`→`/`h`/`l`/`Tab` move focus, `Enter` picks, or `y`/`n`/`Esc` shortcuts; every Yes/No popup takes the same keys) |
| `a` | edit assignees (comma-separated logins) |
| `l` | edit labels (picker of the repo's labels, current labels pre-checked) |
| `t` | edit the title |
| `p` | set the priority (picker of the repo's `priority:*` labels, `—` clears) |
| `P` | summarise a linked PR (detail pane only; picker if several links are found) |
| `R` | flip the detail pane between comments and workflow runs; on a repo header, open the repo workflows view (GitHub only) |
| `v` | in the list, with a project filter on: group by the project's Status (the board view) or back to repos. In the repo workflows view: group runs by status, workflow, branch or not at all |
| `L` | repo workflows view: load the next 100 runs |
| `m` | move the issue to another repo (picker of the org's other repos, then a confirmation popup) |
| `A` | send the issue to a coding harness — starts it in that repo's clone in an embedded terminal pane; attaches if the issue already has a session |
| `Z` | switch between harness sessions |
| `n` | create a new issue in the selected repo (opens the form) |
| `r` | refresh what is selected: the issue on an issue row, the repo's issues on a repo header (in the runs tab or the repo workflows view: refresh runs) |
| `Ctrl+R` | refresh the filtered scope: the one repo an exact repo filter names, otherwise the whole org |
| `?` / `F1` | contextual help for where you are — `?` in the list, `F1` from anywhere else, even mid-typed input (see [In-app help](#in-app-help)) |
| `q` | quit |

Sort keys: updated, created, closed, state, assignee, author, priority.

## Find in the list

`/` moves the cursor to a row by its text. Nothing is filtered and no group is opened or closed. The prompt sits on the bottom line and shows where you are, e.g. `2/7`.

| Key | Action |
|-----|--------|
| typing | move to the first match, from the selected row downwards |
| `Enter` / `↓` | next match, wrapping to the top |
| `Shift+Enter` / `↑` | previous match, wrapping to the bottom |
| `Enter`/`↓`/`↑` on an empty prompt | repeat the last search |
| `Esc` | close and stay on the match |

It matches what the list shows, ignoring case: repo and project status headers, issue and pull request titles, and numbers typed with `#` (`#12` also matches `#120`). Rows inside a collapsed group are not searched; `]` opens them all first. To narrow the list by title and body, use the text filter: `F`, then `Enter`.

`Shift+Enter` needs a terminal that can tell it from `Enter`. Where it cannot, use `↑`.

### Editing keys

Every text input (find, filters, assignees, title, org, and the comment/description editor) opens as a small popup box and supports readline-style editing; the new-issue form's title and description fields use the same editing keys but inline, in the form itself. The cursor is a block sitting **on** a character:

| Key | Action |
|-----|--------|
| `←`/`→` | move by char; at a line's start / end, wrap to the previous line's end / next line's start |
| `Home`/`End` | to line start / to line end |
| `Ctrl+←` / `Ctrl+→` | move left / right by word (whitespace-delimited); at a line edge, wrap to the adjacent line |
| `Ctrl+A` / `Ctrl+E` | line start / line end |
| `Ctrl+W` | delete the word before the cursor |
| `Ctrl+U` / `Ctrl+K` | delete to line start / to line end |
| `Ctrl+D` / `Delete` | delete the char under the cursor |

Single-line popups (run search, filters, assignees, title, org) and the new-issue form's inline title field scroll horizontally to keep the cursor visible when the value is wider than the box; `Enter` submits (on the new-issue title, `Enter` moves focus to the next field instead), `Esc` cancels.

In the multi-line comment and description editors — including the new-issue form's inline description — text word-wraps at the editor's width, `↑`/`↓` move by *visual* (wrapped) row, `Enter` inserts a newline, and `Delete` at the end of a line joins the next line on.

### Adding a comment

`c` adds a comment on the selected issue: it opens the detail pane if it's closed (loading the comment thread) and adds an inline section at the bottom, about a third of the pane's height, with a multi-line editor and a `[ Save ]  [ Cancel ]` button row. `Tab`/`Shift+Tab` cycle focus between the editor and the two buttons; `Enter`/`Space` activates whichever is focused. `Ctrl+S` saves and `Esc` cancels from anywhere in the section, regardless of focus. Saving posts the comment and refreshes the thread; cancelling discards the draft and returns to the plain detail pane.

### Editing the description and comments

The detail pane splits into two independently scrolling regions. The **top region** pins the issue metadata and description so it never scrolls away with the comments. The **bottom region** holds the comment thread, rendered as **cards** — each comment is bounded by a header rule showing its author and timestamp and a matching bottom rule, so where one comment ends and the next begins is obvious. Each region shows a scrollbar on its right edge when its content is taller than the region, marking your position through the text.

`↑`/`↓` move through the body and each comment as one sequence, the way they move through rows in the list. The view scrolls only when the selection reaches its edge, and then only by a row: on a comment taller than the view, `↓` scrolls until its bottom shows, and the next `↓` selects the next comment. `Tab` / `Shift+Tab` jump header to header (wrapping around); `←` folds an open comment, or hands focus back to the list from a folded comment or the body. The comments scrollbar marks your position in the whole thread. `PageUp`/`PageDown` step a screenful of `↑`/`↓`. All of these act only on the focused pane, and the other pane's selection is dimmed. `e` opens the same inline editor section on the selected region, prefilled with its current text — the issue **description** when the body is selected, or the **comment** otherwise. Editing uses the identical editor controls as adding a comment (`Ctrl+S` saves, `Esc` discards). Saving an edited description or comment refreshes the pane; an empty save discards a comment edit but is accepted for the description (clearing it is valid). All three backends (GitHub, Linear, Jira) support editing.

The body and each comment render as lightweight markdown: `# ` headings, `**bold**`/`*italic*`, `` `inline code` ``, fenced ` ``` ` code blocks, `> ` blockquotes, `-`/`*`/`+` and numbered lists, `---` rules, and `[text](url)` links. Rendering is line-for-line — one screen line per source line — with wrapping measured accurately so scroll positions and scrollbars stay correct; tables, nested-list re-indent, and syntax highlighting inside code fences aren't supported.

URLs in the description and comments — both bare `http(s)://` URLs and the labels of `[text](url)` links — are **clickable**. They're emitted as terminal OSC 8 hyperlinks, so **Ctrl+Click** (**Cmd+Click** on macOS) opens them in your default browser. This uses no mouse capture, so ordinary mouse text-selection still works; terminals that don't support OSC 8 simply show the URLs as plain underlined text.

### Creating issues

`n` opens a New-Issue form for the selected repo (from its header or any of its issue rows) as a single inline form — one box, no per-field popups except for the pickers below. `Tab`/`Shift+Tab` move between fields and the `[ Create ]`/`[ Cancel ]` buttons at the bottom, wrapping at both ends. **Title** and **description** edit directly in the form (description is a small multi-line box: `Enter` inserts a newline; `Tab` leaves it). **Assignees** and **labels** (multi-select pickers — Space toggles, Enter accepts) and **type**, **priority**, **project**, **milestone** (single-select pickers, `—` clears) still open a picker popup on `Enter` — the one modal exception, since these option lists benefit from the pickers' type-ahead filter. Picker options load per repo when the form opens: assignable users, repo labels, issue types (where the org has them), the repo's Projects (V2), and open milestones. Priority follows the `priority:<value>` label convention — the chosen label is added to the issue's labels. `Enter`/`Space` on `[ Create ]` submits; the status line reports `created #N` and the list refetches. `Esc` anywhere, or `Enter`/`Space` on `[ Cancel ]`, discards the form.

To create the *first* issue in a repo that shows no issues, filter to that repo by its exact name (or start the app inside its checkout, which does the same) — an exact repo filter always keeps the repo's header, as `(0)` when nothing is visible, so `n` works on it even with `hide empty repos` on. If `n` finds no repo selected it says so on the status line.

### Moving an issue to another repo

`m` moves the selected issue to a different repo in the same org: it opens a picker of every other repo in the org (type-ahead filters it; the first `m` of a session fetches the repo list, showing `loading repos…`), then a confirmation popup naming the destination and the move's side effects — the issue gets a new number, and everyone mentioned in it is notified. `Esc`/`n` cancels either step without mutating anything.

GitHub only allows same-owner transfers, so the targets are the org's own repos (owned, not archived, issues enabled), whether or not they are loaded. Labels missing from the target repo are recreated there (`priority:*`/`status:*` included) so the app's sort/colour/filter keeps working on the moved issue; recreated labels get GitHub's default colour rather than the source's. On Linear, `m` moves the issue to another team instead — see the [Linear backend](#linear-backend) table for what that remaps. Not available on Jira — see the [Jira backend](#jira-backend) section.

The selection does not follow the moved issue after the refetch — GitHub does not document whether a transferred issue keeps its id, so the cursor falls back to the same clamped-index behaviour as any issue that vanishes from view. The status line names the destination instead (`moved to <repo>`).

### Linked PR summaries

With the detail pane open, `P` scans the issue's body and its loaded comment thread for references in three forms: `github.com/<owner>/<repo>/pull/<N>` links, `<owner>/<repo>#<N>` shorthand, and bare `#<N>` (resolved against the repo the issue belongs to). One reference opens its summary directly; several open a picker to choose. The summary popup shows the PR's title/description, state (open/closed/merged/draft), base←head branches and diffstat, review status (GitHub's overall decision plus per-reviewer approve/changes-requested/comment counts), issue-comment and review-thread counts, the head commit's checks, the PR's own Actions runs, and recent Actions runs on the repo's default branch (the "merge to main" runs). `j`/`k` scroll it; `Esc`/`q` closes back to the detail pane.

The shorthands cannot say whether a number is a PR or an issue — GitHub draws both from one per-repo sequence — so a candidate is only resolved when you open it. If it turns out to be an issue, the popup says so and `o`/Enter jumps the selector to it, falling back to opening it in a browser when it isn't in the loaded data. References inside code fences and inline code spans are ignored. See `docs/pr-url-matching.md`.

### Workflow runs

`R` shows the Actions runs of the PRs linked to the selected issue, as a tab in the lower detail region. Linked PRs come from the issue's timeline and from links in its text; open and merged ones show, up to 5. Each PR unfolds to its current head commit's runs, then jobs, then steps, with progress and an ETA worked out the way [gh-eta](https://github.com/pgmac/gh-eta) does it.

The tab refreshes every 15 seconds while it is showing an active run, and stops when they finish. `r` refreshes on demand, `o` opens the selected row on GitHub, and the arrow keys fold and move as they do everywhere else. Viewing is all it does: there is no re-run or cancel. A fine-grained token needs Actions read. Full detail: [docs/workflow-runs.md](docs/workflow-runs.md).

### Repo workflows view

With the detail pane open on a **repo header**, the whole pane shows the repo's recent runs, every workflow, 100 at a time (`L` loads the next 100). `v` groups them by status (the default), workflow or branch, or not at all, and the choice is saved. `f` filters by status, workflow, event, branch or actor, one value each, sent to GitHub so a filter reaches past the loaded runs; `/` searches the loaded runs' workflow, title, branch, actor and number. Runs, jobs, steps and the ETA look and behave as in the runs tab, and polling follows the same rules. Jobs of finished runs are read when you unfold them and kept on disk (`run_jobs.json`, up to 2000 runs), so unfolding an old run again costs nothing. The selected run's title and actor show on the bottom line. Full detail: [docs/repo-workflows.md](docs/repo-workflows.md).

### In-app help

`?` (from the list) or `F1` (from anywhere else, including while typing a search or inside a popup) opens a help viewer with five pages: **keys** (this table), **search**, **readiness**, **priority** and **typesafe** (setup for all three TypeSafe features). `←`/`→` or `Tab`/`Shift+Tab` switch page, `j`/`k`/`↑`/`↓`/`PageUp`/`PageDown` scroll, `Esc`/`q`/`?`/`F1` close it and return to exactly where you were — a half-typed search included. `?` opens the page for the current context: the filter editor's `text` and `priority` rows open **search** and **priority**; the detail pane, once a readiness badge has landed, opens **readiness**; everywhere else opens **keys**.

The **search**, **readiness** and **priority** pages open with a line reporting whether that feature is on, and why not if it isn't; **typesafe** opens with all three plus whether the key is present (never its value). See `docs/help/*.md` for the pages themselves and `docs/in-app-help.md` for how they are kept honest.

### Harness sessions

`A` starts the configured coding agent for the selected issue, in that repo's clone, on a real PTY drawn full-frame inside the TUI. Several sessions run at once, one per issue.

Inside a session **every key goes to the agent** — arrows, `Esc`, `Ctrl+C` and `Shift+Tab` included, since agent CLIs bind them. `F12` is the single key the TUI keeps back, as a tmux-style prefix:

| Chord | Effect |
|---|---|
| `F12 d` | detach — back to the list, the agent keeps running |
| `F12 s` | switch session |
| `F12 k` | kill (confirmed while the agent is alive) |
| `F12 n` | start another harness for the current issue |
| `F12 ?` | help |
| `F12 F12` | send a literal `F12` to the agent |

`F12 ?` shows that table in-app; it is the one place `?`/`F1` keeps its old meaning rather than opening the topic viewer below — a session forwards `n` and `/` to the agent, so the app's own keys would be actively wrong there.

Detaching is not killing: the agent keeps working and `Z` returns to it. When an agent exits, its session stays with the final screen frozen so the closing summary is still readable — `k`/`j` scroll, `G` jumps to the end, `q` leaves it in place, `x` dismisses it. The bottom status line shows `n running, m exited (Z)` whenever any session exists, and `q` with agents still running asks first, naming them.

#### Telling a session apart from a normal terminal

An agent's own TUI fills the screen, so a session carries two rows of chrome that belong to the app rather than the agent:

```
█ gh-issues-tui █ pgmac-net/gh-issues-tui#132 · Send to Claude/harness · claude · ● running
  (the agent's own full-screen UI)
 F12 d detach · s switch · k kill · n new · F12 F12 literal · ? help
```

The top row is the identity row: a reverse-video badge, the issue, its title, which harness, and whether the child is alive. It costs the agent one row of its PTY, so on a very short terminal it is shed before the key row is. Under width pressure the title elides first, then the owner drops off the reference (`…/gh-issues-tui#132`); the badge and the running state never elide.

The window/tab title is set to `gh-issues-tui · <issue>` while attached and back to `gh-issues-tui` on detach, so provenance survives the TUI not being the focused pane. An agent that emits its own title escape will win — the identity row is the signal that cannot be overwritten.

#### Environment passed to the agent

Every harness child gets these on top of the inherited environment:

| Variable | Example |
|---|---|
| `GH_ISSUES_TUI` | `0.12.0` — presence marks the launcher, the value is its version |
| `GH_ISSUES_TUI_HARNESS` | `claude` |
| `GH_ISSUES_TUI_OWNER` | `pgmac-net` |
| `GH_ISSUES_TUI_REPO` | `gh-issues-tui` |
| `GH_ISSUES_TUI_NUMBER` | `132` |
| `GH_ISSUES_TUI_ISSUE` | `pgmac-net/gh-issues-tui#132` |
| `GH_ISSUES_TUI_URL` | `https://github.com/pgmac-net/gh-issues-tui/issues/132` |
| `GH_ISSUES_TUI_TITLE` | `Send to Claude/harness` |

The agent itself already learns its ticket from the prompt in its `command`; these are for everything that cannot read that — hooks, statuslines and scripts, including ones the agent spawns. Scraping the parent's argv instead does not generalise: every harness formats its command differently, and the `opencode` default carries a URL with no `#N` in it at all.

To render provenance inside Claude Code's own UI, in `~/.claude/settings.json`:

```json
{
  "statusLine": {
    "type": "command",
    "command": "[ -n \"$GH_ISSUES_TUI\" ] && echo \"⬡ gh-issues-tui · $GH_ISSUES_TUI_ISSUE\" || true"
  }
}
```

Full detail: [`docs/harness-sessions.md`](docs/harness-sessions.md).

## Notes

- Issues are fetched per-repository over the GraphQL API with cursor pagination, so organisations with more than 1000 issues are not truncated (the search API cap does not apply).
- Only open issues are fetched at startup unless `--all` is given; switching the state filter to closed/all triggers a one-time refetch that includes closed issues.
- Assignee edits replace the full set with what you type; label edits replace the full set with what's checked in the picker; close/reopen, title, description, assignee, label and priority edits update that issue's row in the list as soon as they complete, with no full reload. If the change means the issue no longer matches your filters (closing it under the `open` filter, removing a filtered label), it leaves the list straight away. Creating or moving an issue reloads the list. With the detail pane open, adding or editing a comment refreshes the thread, so a just-added comment appears immediately without moving the selection.
- `p` fetches the repo's labels and offers the `priority:*` ones (ordered low → urgent, current priority pre-highlighted). Picking replaces any existing priority label and keeps the rest; `—` removes the priority. Repos with no `priority:*` labels report that in the status line instead of opening the picker.
- `l` fetches the repo's labels and offers all of them as a multi-select (Space toggles, Enter accepts), with the issue's current labels pre-checked. Accepting replaces the issue's full label set with the checked ones. Repos with no labels report that in the status line instead of opening the picker.
- In the filter editor, repo/assignee/author open a single-select picker built from the loaded data (first entry clears the filter); label/priority/status open a multi-select picker (Space steps each value through off, include and exclude, Enter accepts, clearing every mark clears the filter — priority options ordered low → urgent); date fields open a calendar; text remains free-input.
- Dates and times are shown in your system timezone (`TZ`, then `/etc/localtime`) with no zone marker; providers all report UTC, and the app converts for display. The filter editor's created/updated/closed bounds and the calendar's "today" use the same local days, so a date you can see in the list is a date you can filter on. Run `TZ=UTC gh-issues` (or any zone) to override for one session. See `docs/local-timezone.md` (#211).
- Repo groups with zero visible issues are hidden by default. The `hide empty repos` row in the filter editor toggles this in place (Enter flips yes/no): set to `no`, every repo appears — including repos with no issues at all and groups emptied by the current filters — as a `(0)` header. Clearing filters (`F` → `c`) and switching org reset the toggle to the `hide_empty_repos` config default. An exact repo filter overrides the toggle: the named repo's header stays even when empty (#198). Archived repos and repos with issues disabled are never shown.
- Every option picker (filter editor and new-issue form) supports type-ahead: just start typing to narrow the list (case-insensitive substring, shown as a `/ <text>` row). `Backspace` edits the filter, `Ctrl+U` clears it, `↑`/`↓` navigate the matches, `Enter` picks, `Esc` closes. Because typing filters, `j`/`k`/`q` don't navigate/close inside pickers.
- Priority and status filters match `priority:<value>` / `status:<value>` labels (bare value or full label name, case-insensitive); the label filter matches whole label names. Several values can be included at once — an issue matches when it carries any of them and none of the excluded ones.
- Issues carrying a `priority:<value>` label have their title drawn in that label's GitHub colour (in both the list and the detail pane); issues without one keep the default colour. The first priority label wins if an issue somehow has several.
- The `priority` sort key ranks urgent > high > medium > low > no priority (descending shows urgent first). Priority values other than those four sort with the no-priority group, and equal priorities order by most recently updated regardless of sort direction.
- The repo filter is exact when its text exactly names a loaded repo (case-insensitive), so `api` won't also match `api-gateway`; otherwise it matches as a substring.
- The detail pane splits the window 40/60 beside the list and live-follows the list selection: moving with `j`/`k` shows the newly selected issue (comments refetch per issue; landing on a repo header shows "no issue selected"). The focused pane has an accent-coloured border.
- The info bar shows the API rate-limit budget (`API remaining/limit`); after creating or moving an issue, or changing a comment, the follow-up fetch is skipped if the budget is exhausted, and rate-limit errors stay visible until a fetch succeeds.

## Development

```sh
cargo test                     # unit tests
cargo clippy --all-targets -- -D warnings
cargo fmt --check
```

See [docs/](docs/) for architecture and design notes.

## License

MIT
