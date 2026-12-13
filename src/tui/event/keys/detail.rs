use super::super::prelude::*;
use super::shared::*;

pub(crate) fn handle_priority_set_key(
    app: &mut App,
    key: KeyEvent,
    client: &Provider,
    tx: &mpsc::UnboundedSender<AppEvent>,
) {
    if picker_common_key(app, key, true) {
        return;
    }
    match key.code {
        KeyCode::Esc => {
            app.picker.priority_issue = None;
            app.mode = Mode::Normal;
        }
        KeyCode::Enter => {
            let Some(orig) = app.picker.selected_original() else {
                // Filter matches nothing: keep the picker open unless it is
                // truly empty (mirrors the select-field picker).
                if app.picker.options.is_empty() {
                    app.picker.priority_issue = None;
                    app.mode = Mode::Normal;
                }
                return;
            };
            let pick = app.picker.options[orig].clone();
            // The selection cannot move while the picker is open, but the
            // issue can vanish under a refetch that landed before it opened.
            let still_target = app
                .selected_issue()
                .is_some_and(|i| app.picker.priority_issue.as_deref() == Some(i.id.as_str()));
            app.picker.priority_issue = None;
            app.mode = Mode::Normal;
            if !still_target {
                app.status = Some("selection changed — priority not set".into());
                return;
            }
            let pick = (pick != "\u{2014}").then_some(pick);
            // Which kind of picker this was is read off the options just on
            // screen rather than remembered, so the two cannot disagree.
            let convention = options_are_convention(&app.picker.options);
            let (names, removes, issue_id) = {
                let issue = app.selected_issue().expect("checked above");
                let (names, removes) = if convention {
                    (priority_label_set(issue, pick.as_deref()), Vec::new())
                } else {
                    ranked_label_set(issue, pick.as_deref())
                };
                (names, removes, issue.id.clone())
            };
            if !removes.is_empty() {
                // A rank is a model's judgement, and this is the one place it
                // can delete a real label from a real issue. Name them first
                // (#162, ADR 0003).
                app.pending_priority = Some(PendingPriority {
                    issue_id,
                    pick,
                    removes,
                    names,
                });
                app.confirm_choice = ConfirmChoice::No;
                app.mode = Mode::ConfirmPriority;
                return;
            }
            let (org, repo) = match app.selected_issue_repo() {
                Some(r) => (app.org.clone(), r.repo.clone()),
                None => return,
            };
            with_issue_patch(
                app,
                client,
                tx,
                "priority updated",
                move |c, id| async move { c.set_labels(&id, &repo, &org, &names).await },
            );
        }
        _ => {}
    }
}

pub(crate) fn handle_labels_set_key(
    app: &mut App,
    key: KeyEvent,
    client: &Provider,
    tx: &mpsc::UnboundedSender<AppEvent>,
) {
    if picker_common_key(app, key, false) {
        return;
    }
    match key.code {
        KeyCode::Esc => {
            app.picker.label_issue = None;
            app.mode = Mode::Normal;
        }
        KeyCode::Char(' ') => {
            if let Some(orig) = app.picker.selected_original() {
                app.picker.toggle_multi(orig);
            }
        }
        KeyCode::Enter => {
            // The selection cannot move while the picker is open, but the
            // issue can vanish under a refetch that landed before it opened.
            let still_target = app
                .selected_issue()
                .is_some_and(|i| app.picker.label_issue.as_deref() == Some(i.id.as_str()));
            let mut names: Vec<String> = app
                .picker
                .multi_selected
                .iter()
                .filter_map(|&i| app.picker.options.get(i).cloned())
                .collect();
            names.sort_unstable();
            app.picker.label_issue = None;
            app.mode = Mode::Normal;
            if !still_target {
                app.status = Some("selection changed — labels not set".into());
                return;
            }
            let (org, repo) = match app.selected_issue_repo() {
                Some(r) => (app.org.clone(), r.repo.clone()),
                None => return,
            };
            with_issue_patch(app, client, tx, "labels updated", move |c, id| async move {
                c.set_labels(&id, &repo, &org, &names).await
            });
        }
        _ => {}
    }
}

/// Keys for the inline comment/description editor (`Mode::CommentEditor`).
pub(crate) fn handle_comment_editor_key(
    app: &mut App,
    key: KeyEvent,
    client: &Provider,
    tx: &mpsc::UnboundedSender<AppEvent>,
) {
    let ctrl = key.modifiers.contains(KeyModifiers::CONTROL);
    match key.code {
        KeyCode::Esc => cancel_comment(app),
        KeyCode::Char('s') if ctrl => submit_comment(app, client, tx),
        KeyCode::Tab => app.editor.focus = next_comment_focus(app.editor.focus),
        KeyCode::BackTab => app.editor.focus = prev_comment_focus(app.editor.focus),
        KeyCode::Enter | KeyCode::Char(' ') if app.editor.focus == CommentFocus::Save => {
            submit_comment(app, client, tx)
        }
        KeyCode::Enter | KeyCode::Char(' ') if app.editor.focus == CommentFocus::Cancel => {
            cancel_comment(app)
        }
        _ if app.editor.focus == CommentFocus::Editor => {
            apply_body_editor_key(&mut app.editor.body, key, comment_wrap_width());
        }
        _ => {}
    }
}

pub(crate) fn cancel_comment(app: &mut App) {
    app.editor = EditorState::default();
    app.mode = Mode::Normal;
    app.status = Some("comment discarded".into());
}

pub(crate) fn next_comment_focus(focus: CommentFocus) -> CommentFocus {
    match focus {
        CommentFocus::Editor => CommentFocus::Save,
        CommentFocus::Save => CommentFocus::Cancel,
        CommentFocus::Cancel => CommentFocus::Editor,
    }
}

pub(crate) fn prev_comment_focus(focus: CommentFocus) -> CommentFocus {
    match focus {
        CommentFocus::Editor => CommentFocus::Cancel,
        CommentFocus::Save => CommentFocus::Editor,
        CommentFocus::Cancel => CommentFocus::Save,
    }
}

pub(crate) fn submit_comment(
    app: &mut App,
    client: &Provider,
    tx: &mpsc::UnboundedSender<AppEvent>,
) {
    let (value, target) = app.editor.take();
    app.mode = Mode::Normal;
    // An empty comment is discarded; an empty description is a valid edit
    // (clearing the body).
    if value.trim().is_empty() && !matches!(target, EditorTarget::EditBody) {
        app.status = Some("empty — discarded".into());
        return;
    }
    match target {
        EditorTarget::NewComment => {
            with_issue(
                app,
                client,
                tx,
                "comment added",
                AfterMutation::CommentAdded,
                move |c, id| async move { c.add_comment(&id, &value).await },
            );
        }
        EditorTarget::EditComment { comment_id } => {
            with_issue(
                app,
                client,
                tx,
                "comment updated",
                AfterMutation::CommentEdited,
                move |c, id| async move { c.update_comment(&id, &comment_id, &value).await },
            );
        }
        EditorTarget::EditBody => {
            with_issue_patch(
                app,
                client,
                tx,
                "description updated",
                move |c, id| async move { c.update_body(&id, &value).await },
            );
        }
    }
}

/// The detail pane's geometry at the live terminal size (#217), measured
/// with the renderer's own height functions so the key handlers and the draw
/// can't disagree about where a comment starts. `None` with no issue selected.
pub(crate) fn detail_geometry(app: &App) -> Option<DetailGeometry> {
    let (inner_w, body_view, comments_view) = detail_metrics();
    let issue = app.selected_issue()?;
    let comment_heights = app.detail.comments.as_ref().map_or_else(Vec::new, |cs| {
        cs.iter()
            .map(|c| ui::comment_height(c, inner_w, app.is_comment_folded(c)))
            .collect()
    });
    Some(DetailGeometry {
        body_height: ui::body_content_height(
            issue,
            app.selected_readiness(),
            app.selected_project_line().as_deref(),
            inner_w,
        ),
        body_view,
        comment_heights,
        comments_view,
    })
}

/// `↓`/`↑` (`dir` = ±1) in the detail pane: one row-cursor step.
///
/// This and the handlers below are the one place the detail pane's keys split
/// between its tabs (#222), so `keys/normal.rs` keeps one arm per key.
pub(crate) fn detail_step(app: &mut App, dir: isize) {
    if app.repo_view_showing() {
        app.repo_runs_move(dir);
    } else if app.runs_showing() {
        app.runs_move(dir);
    } else if let Some(g) = detail_geometry(app) {
        app.detail.step(dir, &g);
    }
}

/// `PgDn`/`PgUp` in the detail pane: one viewport of steps.
pub(crate) fn detail_page(app: &mut App, dir: isize) {
    if app.repo_view_showing() {
        app.repo_runs_move(dir * isize::from(repo_view_height().max(1) as i16));
    } else if app.runs_showing() {
        let (_, _, view) = detail_metrics();
        app.runs_move(dir * isize::from(view.max(1) as i16));
    } else if let Some(g) = detail_geometry(app) {
        app.detail.page(dir, &g);
    }
}

/// `g`/`Home` in the detail pane.
pub(crate) fn detail_jump_top(app: &mut App) {
    if app.repo_view_showing() {
        app.repo_runs_jump_top();
    } else if app.runs_showing() {
        app.runs_jump_top();
    } else {
        app.detail.jump_top();
    }
}

/// `G`/`End` in the detail pane: last comment, thread scrolled to its end.
pub(crate) fn detail_jump_end(app: &mut App) {
    if app.repo_view_showing() {
        app.repo_runs_jump_end();
    } else if app.runs_showing() {
        app.runs_jump_end();
    } else if let Some(g) = detail_geometry(app) {
        app.detail.jump_end(&g);
    }
}

/// `→` in the detail pane.
pub(crate) fn detail_key_right(app: &mut App) {
    if app.repo_view_showing() {
        app.repo_runs_right(std::time::Instant::now());
    } else if app.runs_showing() {
        app.runs_right();
    } else {
        with_fold(app, App::detail_right);
    }
}

/// `←` in the detail pane.
pub(crate) fn detail_key_left(app: &mut App) {
    if app.repo_view_showing() {
        app.repo_runs_left(std::time::Instant::now());
    } else if app.runs_showing() {
        app.runs_left();
    } else {
        with_fold(app, App::detail_left);
    }
}

/// `Space`/`Enter` in the detail pane.
pub(crate) fn detail_key_toggle(app: &mut App) {
    if app.repo_view_showing() {
        app.repo_runs_toggle(std::time::Instant::now());
    } else if app.runs_showing() {
        app.runs_toggle();
    } else {
        with_fold(app, App::toggle_selected_comment_fold);
    }
}

/// `[`/`]` in the detail pane.
pub(crate) fn detail_key_fold_all(app: &mut App, folded: bool) {
    if app.repo_view_showing() {
        app.repo_runs_set_all_folded(folded);
    } else if app.runs_showing() {
        app.runs_set_all_folded(folded);
    } else {
        with_fold(app, |a| {
            a.set_all_comments_folded(folded);
            true
        });
    }
}

/// `Tab`/`Shift+Tab` in the detail pane: move the selection header to header
/// (wrapping), then edge-scroll it into view.
pub(crate) fn detail_select(app: &mut App, delta: isize) {
    if app.repo_view_showing() {
        app.repo_runs_next_header(delta);
        return;
    }
    if app.runs_showing() {
        app.runs_next_header(delta);
        return;
    }
    app.detail.select(delta);
    if let Some(g) = detail_geometry(app) {
        app.detail.reveal_selected(&g);
    }
}

/// Rows the repo workflows view shows at once (#266): the whole detail pane
/// less its border, measured the way the renderer lays it out.
fn repo_view_height() -> u16 {
    let frame = layout::frame(layout::from_terminal_size());
    layout::panes(frame.main, true)
        .detail
        .map_or(1, |d| d.height.saturating_sub(2))
}

/// Run a fold change (`fold` returns whether anything folded or unfolded)
/// and re-anchor the comments viewport so the selected header keeps its
/// screen row (#210, #217).
pub(crate) fn with_fold(app: &mut App, fold: impl FnOnce(&mut App) -> bool) {
    let anchor = detail_geometry(app).and_then(|g| app.detail.fold_anchor(&g));
    if fold(app)
        && let Some(g) = detail_geometry(app)
    {
        app.detail.after_fold(anchor, &g);
    }
}

#[cfg(test)]
mod tests {
    use super::super::testutil::*;
    use super::*;

    use crate::tui::event::handle_app_event;

    #[test]
    fn label_options_prechecks_current_labels_and_opens_picker() {
        let (mut app, issue_id) = app_with_issue(&["bug", "priority:high"]);
        app.picker.label_issue = Some(issue_id.clone());
        let client = test_client();
        let (tx, _rx) = mpsc::unbounded_channel::<AppEvent>();

        handle_app_event(
            &mut app,
            AppEvent::LabelOptions {
                issue_id,
                result: Ok(vec![
                    repo_label("L1", "bug"),
                    repo_label("L2", "enhancement"),
                    repo_label("L3", "priority:high"),
                ]),
            },
            &client,
            None,
            &tx,
        );

        assert_eq!(app.mode, Mode::LabelsSet);
        assert_eq!(
            app.picker.options,
            vec![
                "bug".to_string(),
                "enhancement".to_string(),
                "priority:high".to_string()
            ]
        );
        assert_eq!(app.picker.multi_selected, [0, 2].into_iter().collect());
    }

    #[test]
    fn label_options_stale_when_selection_moved_on() {
        let (mut app, issue_id) = app_with_issue(&["bug"]);
        // Options land after the user already moved off this issue.
        app.picker.label_issue = Some(issue_id.clone());
        app.selected = 0; // header row: selected_issue() is now None
        let client = test_client();
        let (tx, _rx) = mpsc::unbounded_channel::<AppEvent>();

        handle_app_event(
            &mut app,
            AppEvent::LabelOptions {
                issue_id,
                result: Ok(vec![repo_label("L1", "bug")]),
            },
            &client,
            None,
            &tx,
        );

        assert_eq!(app.mode, Mode::Normal);
        assert!(app.picker.label_issue.is_none());
    }

    #[test]
    fn label_options_empty_repo_labels_sets_status() {
        let (mut app, issue_id) = app_with_issue(&[]);
        app.picker.label_issue = Some(issue_id.clone());
        let client = test_client();
        let (tx, _rx) = mpsc::unbounded_channel::<AppEvent>();

        handle_app_event(
            &mut app,
            AppEvent::LabelOptions {
                issue_id,
                result: Ok(vec![]),
            },
            &client,
            None,
            &tx,
        );

        assert_eq!(app.mode, Mode::Normal);
        assert!(app.picker.label_issue.is_none());
        assert_eq!(app.status.as_deref(), Some("no labels on this repo"));
    }

    #[test]
    fn labels_set_esc_discards_toggles() {
        let (mut app, issue_id) = app_with_issue(&["bug"]);
        app.picker.label_issue = Some(issue_id);
        app.picker
            .start(vec!["bug".into(), "enhancement".into()], 0);
        app.picker.multi_selected = [0].into_iter().collect();
        app.mode = Mode::LabelsSet;
        let client = test_client();
        let (tx, _rx) = mpsc::unbounded_channel::<AppEvent>();

        handle_labels_set_key(&mut app, key(KeyCode::Char(' ')), &client, &tx); // toggle enhancement on
        handle_labels_set_key(&mut app, key(KeyCode::Esc), &client, &tx);

        assert_eq!(app.mode, Mode::Normal);
        assert!(app.picker.label_issue.is_none());
    }

    #[test]
    fn labels_set_space_toggles_original_index_through_filter() {
        let (mut app, issue_id) = app_with_issue(&[]);
        app.picker.label_issue = Some(issue_id);
        app.picker
            .start(vec!["alpha".into(), "beta".into(), "gamma".into()], 0);
        app.mode = Mode::LabelsSet;
        let client = test_client();
        let (tx, _rx) = mpsc::unbounded_channel::<AppEvent>();

        handle_labels_set_key(&mut app, key(KeyCode::Char('g')), &client, &tx); // filter → gamma only
        handle_labels_set_key(&mut app, key(KeyCode::Char(' ')), &client, &tx); // toggle it

        assert!(
            app.picker.multi_selected.contains(&2),
            "toggle must hit gamma's original index, got {:?}",
            app.picker.multi_selected
        );
    }

    #[test]
    fn labels_set_enter_without_target_issue_reports_stale() {
        let mut app = App::new(
            "org".into(),
            None,
            false,
            false,
            "{owner}/{repo}#{number}".into(),
        ); // no data, no selected issue
        app.picker.label_issue = Some("I_ghost".into());
        app.picker.start(vec!["bug".into()], 0);
        app.picker.multi_selected = [0].into_iter().collect();
        app.mode = Mode::LabelsSet;
        let client = test_client();
        let (tx, _rx) = mpsc::unbounded_channel::<AppEvent>();

        handle_labels_set_key(&mut app, key(KeyCode::Enter), &client, &tx);

        assert_eq!(app.mode, Mode::Normal);
        assert!(app.picker.label_issue.is_none());
        assert_eq!(
            app.status.as_deref(),
            Some("selection changed — labels not set")
        );
    }

    #[test]
    fn tab_cycles_comment_focus_editor_save_cancel() {
        let mut app = comment_editor_test_app();
        let client = test_client();
        let (tx, _rx) = mpsc::unbounded_channel::<AppEvent>();

        assert_eq!(app.editor.focus, CommentFocus::Editor);
        handle_comment_editor_key(&mut app, key(KeyCode::Tab), &client, &tx);
        assert_eq!(app.editor.focus, CommentFocus::Save);
        handle_comment_editor_key(&mut app, key(KeyCode::Tab), &client, &tx);
        assert_eq!(app.editor.focus, CommentFocus::Cancel);
        handle_comment_editor_key(&mut app, key(KeyCode::Tab), &client, &tx);
        assert_eq!(app.editor.focus, CommentFocus::Editor);
    }

    #[test]
    fn back_tab_cycles_comment_focus_in_reverse() {
        let mut app = comment_editor_test_app();
        let client = test_client();
        let (tx, _rx) = mpsc::unbounded_channel::<AppEvent>();

        handle_comment_editor_key(&mut app, key(KeyCode::BackTab), &client, &tx);
        assert_eq!(app.editor.focus, CommentFocus::Cancel);
    }

    #[test]
    fn enter_on_cancel_focus_discards_and_returns_to_normal() {
        let mut app = comment_editor_test_app();
        app.editor.body.insert('x');
        app.editor.focus = CommentFocus::Cancel;
        let client = test_client();
        let (tx, _rx) = mpsc::unbounded_channel::<AppEvent>();

        handle_comment_editor_key(&mut app, key(KeyCode::Enter), &client, &tx);

        assert_eq!(app.mode, Mode::Normal);
        assert_eq!(app.editor.body.text(), "");
        assert_eq!(app.status.as_deref(), Some("comment discarded"));
    }

    #[test]
    fn typed_chars_only_reach_editor_when_editor_focused() {
        let mut app = comment_editor_test_app();
        let client = test_client();
        let (tx, _rx) = mpsc::unbounded_channel::<AppEvent>();

        app.editor.focus = CommentFocus::Save;
        handle_comment_editor_key(&mut app, key(KeyCode::Char('x')), &client, &tx);
        assert_eq!(app.editor.body.text(), "");

        app.editor.focus = CommentFocus::Editor;
        handle_comment_editor_key(&mut app, key(KeyCode::Char('x')), &client, &tx);
        assert_eq!(app.editor.body.text(), "x");
    }

    #[test]
    fn esc_discards_regardless_of_focus() {
        let mut app = comment_editor_test_app();
        app.editor.body.insert('x');
        app.editor.focus = CommentFocus::Save;
        let client = test_client();
        let (tx, _rx) = mpsc::unbounded_channel::<AppEvent>();

        handle_comment_editor_key(&mut app, key(KeyCode::Esc), &client, &tx);

        assert_eq!(app.mode, Mode::Normal);
        assert_eq!(app.editor.body.text(), "");
    }
}
