use super::super::prelude::*;

pub(crate) fn handle_confirm_key(
    app: &mut App,
    key: KeyEvent,
    client: &Provider,
    tx: &mpsc::UnboundedSender<AppEvent>,
) {
    match super::shared::confirm_decision(app, key) {
        Some(true) => confirm_toggle_state(app, client, tx),
        Some(false) => {
            app.mode = Mode::Normal;
            app.write_target = None;
            app.status = Some("cancelled".into());
        }
        None => {}
    }
}

/// Applies the close/reopen mutation and returns to `Mode::Normal`. Shared
/// by the `y` shortcut and Enter-on-Yes in `handle_confirm_key`.
pub(crate) fn confirm_toggle_state(
    app: &mut App,
    client: &Provider,
    tx: &mpsc::UnboundedSender<AppEvent>,
) {
    app.mode = Mode::Normal;
    let Some(issue) = app.write_target.take() else {
        return;
    };
    // The direction is read off the issue as it is now, so a refresh that
    // already closed it does not turn "close" into "reopen" unseen.
    let Some(current) = app.issue_by_id(&issue.id).map(|i| i.state) else {
        app.status = Some(format!(
            "{} is no longer loaded — state not changed",
            issue.label()
        ));
        return;
    };
    let state = match current {
        IssueState::Open => IssueState::Closed,
        IssueState::Closed => IssueState::Open,
    };
    let msg = match state {
        IssueState::Closed => "issue closed",
        IssueState::Open => "issue reopened",
    };
    with_issue_patch(app, client, tx, &issue, msg, move |c, id| async move {
        c.set_state(&id, state).await
    });
}

#[cfg(test)]
mod tests {
    use super::super::testutil::*;
    use super::*;

    #[test]
    fn confirm_arrow_and_tab_toggle_focus() {
        let (mut app, client, tx) = confirm_test_app();

        handle_confirm_key(&mut app, key(KeyCode::Right), &client, &tx);
        assert_eq!(app.confirm_choice, ConfirmChoice::Yes);
        assert_eq!(
            app.mode,
            Mode::ConfirmState,
            "toggling focus must not close the popup"
        );

        handle_confirm_key(&mut app, key(KeyCode::Left), &client, &tx);
        assert_eq!(app.confirm_choice, ConfirmChoice::No);

        handle_confirm_key(&mut app, key(KeyCode::Tab), &client, &tx);
        assert_eq!(app.confirm_choice, ConfirmChoice::Yes);

        handle_confirm_key(&mut app, key(KeyCode::Char('h')), &client, &tx);
        assert_eq!(app.confirm_choice, ConfirmChoice::No);

        handle_confirm_key(&mut app, key(KeyCode::Char('l')), &client, &tx);
        assert_eq!(app.confirm_choice, ConfirmChoice::Yes);
    }

    #[test]
    fn confirm_enter_on_no_cancels_without_mutating() {
        let (mut app, client, tx) = confirm_test_app();
        let original_state = app.selected_issue().unwrap().state;

        handle_confirm_key(&mut app, key(KeyCode::Enter), &client, &tx);

        assert_eq!(app.mode, Mode::Normal);
        assert_eq!(app.status.as_deref(), Some("cancelled"));
        assert_eq!(app.selected_issue().unwrap().state, original_state);
    }

    #[tokio::test]
    async fn confirm_enter_on_yes_triggers_mutation() {
        let (mut app, client, tx) = confirm_test_app();
        app.confirm_choice = ConfirmChoice::Yes;

        handle_confirm_key(&mut app, key(KeyCode::Enter), &client, &tx);

        assert_eq!(app.mode, Mode::Normal);
        assert_eq!(app.status.as_deref(), Some("working… r#1"));
    }

    #[tokio::test]
    async fn confirm_y_shortcut_triggers_mutation_regardless_of_focus() {
        let (mut app, client, tx) = confirm_test_app();
        assert_eq!(app.confirm_choice, ConfirmChoice::No);

        handle_confirm_key(&mut app, key(KeyCode::Char('y')), &client, &tx);

        assert_eq!(app.mode, Mode::Normal);
        assert_eq!(app.status.as_deref(), Some("working… r#1"));
    }

    #[test]
    fn confirm_n_and_esc_shortcuts_cancel_regardless_of_focus() {
        for code in [KeyCode::Char('n'), KeyCode::Esc] {
            let (mut app, client, tx) = confirm_test_app();
            app.confirm_choice = ConfirmChoice::Yes;

            handle_confirm_key(&mut app, key(code), &client, &tx);

            assert_eq!(app.mode, Mode::Normal);
            assert_eq!(app.status.as_deref(), Some("cancelled"));
        }
    }
}
