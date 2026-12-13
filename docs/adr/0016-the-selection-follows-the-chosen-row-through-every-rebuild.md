# 16. The selection follows the chosen row through every rebuild

## Status

Accepted (#276).

## Context

The list is a `Vec<Row>` rebuilt by `rebuild_rows` whenever data, filters, sort or collapse change, and the selection is an index into it. `rebuild_rows` only clamped that index. Some callers put it back by id afterwards (`set_data`, `patch_issue`, `merge_label_ranks`, `toggle_board`, project items, outside sub-issues), each with its own `selected_key()` / `reselect()` pair. The filter paths did not: the filter editor, `/`, `f`, `c`, hide-empty, `s`/`S`, and a semantic-search answer landing. After any of them the cursor sat on whatever issue now held that row. The auto-widen refetch that follows a widening filter then faithfully kept that wrong issue.

Two further gaps:
- Nothing said where the cursor should go when its issue is filtered out, beyond the clamped index.
- Nothing made the detail pane follow a move no key made. Only `nav()` did that, and only key handlers call it.

## Decision

1. **`rebuild_rows` owns the selection.** It builds the rows, then places the cursor. Callers no longer put it back, so a new caller cannot forget to.
2. **The chosen row is what the cursor returns to.** It is the row the user last moved to on purpose. A rebuild never changes it. While it is hidden, the cursor sits on a **stand-in**. When a later rebuild shows the chosen row again, the cursor goes back to it.
3. **The stand-in is found in this order:**
   1. the same issue drawn elsewhere (its home row, or a dim context row)
   2. the stand-in already in place, if it is still shown
   3. the nearest surviving row below the old cursor in its group, then above it
   4. the group's header
   5. the nearest row of another group, below first

   On the board the group is the Status group.
4. **A deliberate move makes a new chosen row.** Movement keys, `g`/`G`, `#`, header and parent moves, collapses, `reselect` and resume call `SelectionState::moved()`. A rebuild also treats a cursor that is no longer on the stand-in as moved. Both are needed:
   - The hook covers ↓↑ back onto the stand-in, and a collapse that lands on the header the stand-in rule would also pick.
   - The check covers any move that does not call the hook.
5. **Rows are found again by a key snapshot taken when they were built** (`SelectionState.keys`). Callers replace `repos` before they rebuild, so the old rows' indices no longer name anything by then.
6. **The detail pane follows through a once-per-loop-pass `detail_follow`**, beside `repo_runs_follow` and `runs_retarget`. It compares the selected issue with `DetailState.shown` and acts only on a change, so a failed comment read is never retried in a loop. `nav()` keeps following key moves at once, and records `shown` too.

## Consequences

- Sort, state filter, semantic hits, refetches, project items and outside sub-issues all keep the cursor on its issue, with no code of their own.
- The chosen row is session-only. The layout file already saves the selection (#236), and `switch_org` resets it.
- Filtering to nothing and back returns to the chosen row: the stand-in is then "no row", which a rebuild still recognises.
- A stub or PR row can be chosen like an issue. A header can be chosen too, keyed by its group's name.
- Rejected: wrapping each filter path in `nav()`. It misses the async semantic-search answer, and it leaves every future caller to remember it.
