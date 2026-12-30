# Find in the list (`/`)

Ticket: [pgmac-net/gh-issues-tui#314](https://github.com/pgmac-net/gh-issues-tui/issues/314)

## What it does

`/` moves the selection to a row by its text. It is for getting around a long list quickly, so it filters nothing and opens or closes no group. Keys and matching rules are in the [README](../README.md#find-in-the-list).

## Decisions

| Decision | Choice | Why |
|----------|--------|-----|
| The old `/` text filter | filter editor only (`F`, then `Enter`) | Already the first row of that menu, so no new key; semantic search stays with it |
| Collapsed groups | not searched | The ticket asks for what is listed, and stepping through matches must not unfold the list |
| Numbers | only with `#`, as a prefix | A bare `12` would land on every `#12x` |
| Stepping | `↑`/`↓` only | More intuitive than `Enter`/`Shift+Enter`, and every terminal sends them |
| `Enter` / `Esc` | close, staying on the match | Both are what you press when you have found it |
| Prompt | bottom line | A centred popup would cover the match |
| Reopening | empty; `↑`/`↓` repeat | `n`/`N` cannot repeat: `n` is "new issue" |

## `Shift+Enter`

Not used. A terminal that reports it, or maps it to a newline (`Ctrl+J`), gets nothing. Many terminals send it as a plain `Enter`, which the app cannot tell apart, so there it closes the prompt.

## Implementation

| Area | File |
|------|------|
| Row text, matching, movement, position | `src/tui/app/find.rs` |
| Keys and recall of the last search | `src/tui/event/keys/find.rs` |
| Prompt | `src/tui/ui/list.rs` (`find_prompt`) |

Matches are recomputed from the current rows at every step, so a refresh or auto-collapse under an open prompt cannot leave a stale index. The last search is kept for the run only and is not part of the saved layout.
