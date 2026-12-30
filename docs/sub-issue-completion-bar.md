# Sub-issue completion bar (#311)

A parent issue's detail pane draws its progress as a segmented bar, under the readiness line (or under the last header line when there is none). Terms: [CONTEXT.md](../CONTEXT.md#sub-issues-234). The tree it belongs with: [sub-issues.md](sub-issues.md).

```
parent: #227 Refactor after organic growth · blocked by 1
readiness: ready
█████▉█████▉█████▉█████▉█████▉████▉████▉ 1/7
```

## Behaviour

- The count is the backend's own `completed/total`, the same as the list row. It includes children that are closed, filtered out or in another repo.
- Closed segments use the theme's `closed` colour, whatever labels the issue has, including ones closed as "not planned".
- Open segments take their status label's colour. A status label is `status:<anything>`, or `in-progress`, `in-review`, `blocked`, `todo` or `backlog`; case is ignored and space, `-` and `_` are the same. With several, the most active wins: blocked, in review, in progress, any other `status:*`, then todo/backlog.
- No status label: `subissue_todo`, light grey by default.
- An unreadable or missing label colour falls back to `open` (in progress), `subissue_todo` (todo/backlog) or `label_fallback` (the others).
- Order: closed, in review, in progress, other status, blocked, todo/backlog, no status.
- 40 cells. Segments are equal to within one cell, and the last cell of each is `▉`, which leaves a thin gap. A narrow pane shrinks the bar; it never wraps.
- More sub-issues than cells: each run of like segments is sized by its share, with at least one cell.
- No bar for an issue without sub-issues, for a stub, or on Linear and Jira, which report no progress.

## How

- `app/sub_progress.rs`: `classify` reads one issue's state and labels; `App::sub_bar` gathers the children from loaded issues (by nearest ancestor) and the outside store (#261), each once with the loaded copy winning, then fits them to the parent's counts.
- `ui/sub_bar.rs`: splits the cells, resolves colours and builds the one row. `body_lines_links` and `body_content_height` both take the `SubBar`, so the scroll clamp matches what is drawn.
- No new requests and no query change.

## Known limits

- The outside store holds at most 50 children per parent. Past that, and until the fetch lands, the closed ones are still known from the count and the rest draw as not started.
- A status label that is itself grey looks not started. Recolour the label.
- After closing a child in the app, the bar updates when the parent is next refreshed, as the list count does.

## Decisions

| Question | Decision | Rejected |
|---|---|---|
| Colour source | State, then the status label's colour | Label colour even when closed; fixed colours; project board colours |
| Which labels | `status:*` plus plain names | `status:*` only; a config key for more |
| Width | 40 cells, equal to within one | Strictly equal segments of varying total width |
| Order | By progress | GitHub's sub-issue order; issue number |
| Links line | Drop its sub-issue count | Show both |

## Verification

- `cargo fmt --check`, `cargo clippy --all-targets -- -D warnings`, `cargo test` (1469 pass, 3 ignored).
- Live (pgmac-net, tmux): `homelabia#750` drew 16 segments, the one in review first in blue and the rest light grey; `homelabia#768` (74 sub-issues, none with a status label) drew one 40-cell run with `0/74`, also at 110 columns; `gh-issues-tui#227` drew five equal purple segments with `5/5`.

No deviations from the approved plan.
