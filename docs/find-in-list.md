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
| `Esc` | stays on the match | `Enter` is taken by "next", so `Esc` is how a find is accepted |
| Prompt | bottom line | A centred popup would cover the match |
| Reopening | empty; `Enter` repeats | `n`/`N` cannot repeat: `n` is "new issue" |

## `Shift+Enter`

Most terminals send `Shift+Enter` as a plain `Enter`. `tui/keyboard.rs` asks for the kitty protocol's disambiguation while the prompt is open, and withdraws it on close, on exit and in the panic hook.

A terminal configured to send a newline for `Shift+Enter` (Ghostty's `keybind = shift+enter=text:\n`) sends `Ctrl+J` whatever the program asks, so `Ctrl+J` also means previous. A terminal with neither sends `Enter`; `↑` goes back there.

## Implementation

| Area | File |
|------|------|
| Row text, matching, movement, position | `src/tui/app/find.rs` |
| Keys and recall of the last search | `src/tui/event/keys/find.rs` |
| Prompt | `src/tui/ui/list.rs` (`find_prompt`) |
| Extended keys | `src/tui/keyboard.rs` |

Matches are recomputed from the current rows at every step, so a refresh or auto-collapse under an open prompt cannot leave a stale index. The last search is kept for the run only and is not part of the saved layout.
