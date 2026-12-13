# Mutation targets (#294)

A write goes to the issue its popup was opened on, not to whichever issue is selected when the popup is submitted. Term: *mutation target* in [CONTEXT.md](../CONTEXT.md).

## The problem

`with_issue_patch` and friends used to read `app.selected_issue()` when they spawned. A confirm, an input or an editor stays open while background events land, and `Data`, `RepoRefreshed`, `IssueRefreshed` and the project-items settle all rebuild the rows. If one reorders the list under an open popup, the selected row index points at a different issue and the submit writes to it. Labels, priority and move had guarded against that (store the id, refuse on mismatch); `x`, `t`, `a` and the comment editor had not. Found by an automated security review of #293, which fixed the one path that lacked a reselect (`apply_project_items`); this makes the rule structural.

## Decisions (from the grilling)

| Question | Decision |
|---|---|
| Selection moved under the popup | Write the recorded issue. Typed text is never discarded because the selection moved. |
| Scope | Unify every flow. Every helper takes its target as an argument; labels, priority and move switch from "refuse on mismatch" to "write the recorded issue". |
| Status lines | Always name the issue: `title updated: api#12`, `update failed (api#12): …`. |

## How

- **`MutationTarget { id, org, repo, number }`** (`app/target.rs`). `repo` is the issue's own repo (`selected_issue_repo`), not the row group's, which is what a write needs when a context row from another repo is selected. `label()` is `repo#N`.
- **Capture at open**, by `App::selected_target()`:
  - `x` close/reopen, `t` title and `a` assignees: `App.write_target`, taken on submit and cleared on cancel.
  - Comment editor (new comment, edit comment, edit body): `EditorState.issue`, returned by `take()`.
  - Label and priority pickers: `PickerState.label_issue` and `priority_issue` (now `MutationTarget`s).
  - Move picker: `PickerState.move_from`, set when the picker opens, then `PendingMove.issue`.
  - Priority confirm: `PendingPriority.target`.
- **`spawn.rs`**: `with_issue`, `with_issue_patch` and `with_issue_move` take `&MutationTarget`; `mutate_selected` became `mutate_target`. `MutationFailed` carries `{ subject, error }` so the rate-limit check still sees the raw error.
- **Reading the issue as it is now**: `x` works out close-or-reopen from the loaded issue (`issue_by_id`), and the priority picker derives its label set from it. If the issue is no longer loaded they say so and write nothing, since there is nothing to derive from. A plain write (title, assignees, labels, comments, move) still goes, and `patch_issue` finds no entry to patch.
- **Comment follow-up**: after a comment write, the thread refetched and dropped from the cache is the written issue's (`written_thread_refresh`), still only while the detail pane is open.
- **Unchanged on purpose**: the `LabelOptions` and `PriorityOptions` handlers still compare against the selection. They decide whether the options *arrive* in time to be shown for the issue you are on, not where a write goes.

## Guard

`spawn_never_reads_the_selection` fails if `spawn.rs` mentions `selected_issue`, `selected_target`, `selected_repo`, `selected_home` or `app.selected`. The behaviour tests in `keys/normal.rs` open each popup with its real key, move the selection to another issue, submit, and assert the status names the first one (`x`, `t`, `a`, new comment, edit description, `l`, `p`, `m`). Mutating `confirm_toggle_state` back to the selection fails the `x` test with `r#2` against `r#1`.

## Deviations from the plan

- The move picker records its target when it **opens** (`open_move_picker`), not when `Enter` commits it as the plan implied for `PendingMove`. Capturing at commit left the same window open while the picker was on screen.
- `MutationFailed` became a struct variant instead of prefixing the text, so `RATE_LIMIT_MSG_PREFIX` detection keeps working. The status reads `update failed (api#12): …`.
