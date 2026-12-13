# Selection across rebuilds (#276)

Decision record: [ADR 0016](adr/0016-the-selection-follows-the-chosen-row-through-every-rebuild.md). Terms: **chosen row** and **stand-in**, in `CONTEXT.md`.

## Behaviour

- A filter change, a sort, a state cycle (`f`), a semantic-search answer or a refetch leaves the cursor on the issue it was on.
- If the change hides that issue, the cursor moves to a **stand-in**:
  1. the same issue drawn elsewhere (a dim context row, or its home row)
  2. else the nearest row still shown below it in its group, then above it
  3. else the group's header
  4. else the nearest other group

  On the board view the group is the Status group.
- Clearing or loosening the filter so the issue shows again brings the cursor back to it.
- If you move while it is hidden (any movement key, `#`, a collapse), the row you moved to becomes the chosen row, and clearing the filter leaves you there.
- An open detail pane follows the cursor whichever way it moved.

Example, on `nagios-android`:

| Step | Cursor | Pane |
|---|---|---|
| select `#111` | `#111` | `#111` |
| `/emoji` (hides `#111`) | `#93` (stand-in) | `#93` |
| `/` cleared | `#111` | `#111` |
| `/emoji`, then `k` to the header, then cleared | header | — |

## Code

- `src/tui/app/selection.rs`: `SelectionState { chosen, stand_in, keys }` on `App.selection`, `SelKey` (a `RowKey`, or a repo or Status header), `place_selection` and `stand_in_at`, and the tests.
- `rebuild_rows` (`app/rows.rs`) is `take_selection_keys` → `build_rows` → `place_selection`. Callers no longer `selected_key()` / `reselect()` around a rebuild. `reselect` is now only a deliberate "put the cursor on this issue" (resume, follow a moved or created issue, `Enter` on a link).
- Deliberate placements call `SelectionState::moved()`:
  - `select_row` (used by `move_selection`, `g`/`G`, `jump_to_ref`, `select_parent_row`, resume)
  - `select_repo_header`, `select_first_issue`, `select_status_header`
  - `reselect`
  - every collapse
- `DetailState.shown` holds the issue the pane last followed. `nav()` sets it. `detail_follow` (event loop, once per pass) follows the selection when it differs, and only records it while the pane is closed.

## Why a key snapshot

Rows hold indices into `repos`. `set_data`, `patch_issue`, `replace_repo` and the rest replace `repos` before they rebuild, so the old rows can no longer be read for ids. The keys taken when the rows were built can.
