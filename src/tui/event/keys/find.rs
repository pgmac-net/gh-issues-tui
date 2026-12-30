//! Keys for the `/` find prompt (#314).

use super::super::prelude::*;

use super::shared::apply_input_editor_key;

/// `↓`/`↑` step through the matches, `Enter`/`Esc` close and stay put;
/// anything else edits the text and moves to the first match from here.
pub(crate) fn handle_find_key(
    app: &mut App,
    key: KeyEvent,
    client: &Provider,
    tx: &mpsc::UnboundedSender<AppEvent>,
) {
    match key.code {
        // `Shift+Enter` is not used, so a terminal that reports it gets nothing.
        KeyCode::Enter if key.modifiers.contains(KeyModifiers::SHIFT) => {}
        KeyCode::Enter | KeyCode::Esc => {
            remember(app);
            app.mode = Mode::Normal;
        }
        KeyCode::Down => step(app, client, tx, true),
        KeyCode::Up => step(app, client, tx, false),
        _ => {
            let before = app.input.buffer.clone();
            if apply_input_editor_key(&mut app.input, key) && app.input.buffer != before {
                let query = app.input.buffer.clone();
                nav(app, client, tx, |a| a.find_from_selection(&query));
            }
        }
    }
}

/// Step to another match, first bringing back the last search when the prompt
/// is empty.
fn step(app: &mut App, client: &Provider, tx: &mpsc::UnboundedSender<AppEvent>, forward: bool) {
    if app.input.buffer.is_empty() {
        let last = app.find.last.clone();
        app.input.start(&last);
    }
    remember(app);
    let query = app.input.buffer.clone();
    nav(app, client, tx, |a| a.find_step(&query, forward));
}

fn remember(app: &mut App) {
    if !app.input.buffer.is_empty() {
        app.find.last.clone_from(&app.input.buffer);
    }
}

#[cfg(test)]
mod tests {
    use super::super::HarnessCtx;
    use super::super::handle_key;
    use super::super::testutil::{key, test_client};
    use super::*;
    use crate::config::builtin_harnesses;
    use crate::provider::types::RepoIssues;
    use chrono::{TimeDelta, Utc};

    /// Rows: 0 `H r`, 1 disk full, 2 login, 3 disk slow.
    fn app() -> App {
        let base = Utc::now();
        let issue = |n: u64, title: &str| Issue {
            title: title.into(),
            updated_at: base - TimeDelta::minutes(n as i64),
            ..Issue::fixture(&format!("I_{n}"), n)
        };
        let mut a = App::new("org".into(), None, false, false, "{repo}#{number}".into());
        a.set_data(vec![RepoIssues {
            repo: "r".into(),
            repo_url: "u".into(),
            issues: vec![
                issue(1, "disk full"),
                issue(2, "login"),
                issue(3, "disk slow"),
            ],
        }]);
        a.select_row(0);
        a
    }

    fn send(app: &mut App, key: KeyEvent) {
        let (tx, _rx) = mpsc::unbounded_channel::<AppEvent>();
        let mut registry = HarnessRegistry::default();
        let settings = HarnessSettings {
            default_harness: None,
            harnesses: builtin_harnesses(),
            workspace_roots: Vec::new(),
            cwd_repo: None,
            cwd: std::path::PathBuf::from("/"),
        };
        let mut hx = HarnessCtx {
            registry: &mut registry,
            settings: &settings,
            tx: &tx,
        };
        handle_key(app, key, &test_client(), &tx, &mut hx);
    }

    fn press(app: &mut App, code: KeyCode) {
        send(app, key(code));
    }

    fn typed(app: &mut App, text: &str) {
        for c in text.chars() {
            press(app, KeyCode::Char(c));
        }
    }

    fn finding(text: &str) -> App {
        let mut a = app();
        press(&mut a, KeyCode::Char('/'));
        typed(&mut a, text);
        a
    }

    #[test]
    fn slash_opens_an_empty_prompt_and_typing_moves_without_filtering() {
        let a = finding("disk");
        assert_eq!(a.mode, Mode::Find);
        assert_eq!(a.input.buffer, "disk");
        assert_eq!(a.selected, 1);
        assert_eq!(a.rows.len(), 4, "the list is not narrowed");
        assert!(a.filters.text.is_empty());
    }

    #[test]
    fn down_and_up_step_through_the_matches_and_wrap() {
        let mut a = finding("disk");
        press(&mut a, KeyCode::Down);
        assert_eq!(a.selected, 3);
        press(&mut a, KeyCode::Down);
        assert_eq!(a.selected, 1, "wraps to the top");
        press(&mut a, KeyCode::Up);
        assert_eq!(a.selected, 3, "wraps to the bottom");
        assert_eq!(a.mode, Mode::Find);
    }

    #[test]
    fn enter_closes_and_stays_on_the_match() {
        let mut a = finding("disk");
        press(&mut a, KeyCode::Down);
        press(&mut a, KeyCode::Enter);
        assert_eq!(a.mode, Mode::Normal);
        assert_eq!(a.selected, 3);
        assert_eq!(a.find.last, "disk");
    }

    /// `Ctrl+J` is what a terminal that maps Shift+Enter to a newline sends.
    #[test]
    fn shift_enter_does_nothing() {
        for k in [
            KeyEvent::new(KeyCode::Enter, KeyModifiers::SHIFT),
            KeyEvent::new(KeyCode::Char('j'), KeyModifiers::CONTROL),
        ] {
            let mut a = finding("disk");
            send(&mut a, k);
            assert_eq!(a.mode, Mode::Find, "{k:?}");
            assert_eq!(a.selected, 1, "{k:?}");
            assert_eq!(a.input.buffer, "disk", "{k:?}");
        }
    }

    #[test]
    fn the_string_can_still_be_edited_between_steps() {
        let mut a = finding("disk");
        press(&mut a, KeyCode::Down);
        typed(&mut a, " f");
        assert_eq!(a.selected, 1);
        press(&mut a, KeyCode::Backspace);
        press(&mut a, KeyCode::Backspace);
        assert_eq!(a.input.buffer, "disk");
        assert_eq!(a.selected, 1, "still a match, so no move");
    }

    #[test]
    fn esc_closes_and_stays_on_the_match() {
        let mut a = finding("login");
        press(&mut a, KeyCode::Esc);
        assert_eq!(a.mode, Mode::Normal);
        assert_eq!(a.selected, 2);
    }

    #[test]
    fn reopening_starts_empty_and_each_arrow_recalls_the_last_search() {
        for code in [KeyCode::Down, KeyCode::Up] {
            let mut a = finding("disk");
            press(&mut a, KeyCode::Esc);
            press(&mut a, KeyCode::Char('/'));
            assert_eq!(a.input.buffer, "");
            assert_eq!(a.selected, 1, "opening moves nothing");
            press(&mut a, code);
            assert_eq!(a.input.buffer, "disk");
            assert_eq!(a.selected, 3, "{code:?}");
        }
    }

    #[test]
    fn closing_an_empty_prompt_keeps_the_last_search() {
        let mut a = finding("disk");
        press(&mut a, KeyCode::Esc);
        press(&mut a, KeyCode::Char('/'));
        press(&mut a, KeyCode::Esc);
        press(&mut a, KeyCode::Char('/'));
        press(&mut a, KeyCode::Down);
        assert_eq!(a.input.buffer, "disk");
    }

    #[test]
    fn a_step_with_nothing_to_recall_does_nothing() {
        let mut a = app();
        press(&mut a, KeyCode::Char('/'));
        press(&mut a, KeyCode::Down);
        assert_eq!(a.selected, 0);
        assert_eq!(a.mode, Mode::Find);
    }

    #[test]
    fn question_mark_types_but_f1_opens_help_and_returns() {
        let mut a = finding("disk?");
        assert_eq!(a.input.buffer, "disk?");
        press(&mut a, KeyCode::F(1));
        assert!(matches!(a.mode, Mode::Help(_)));
        press(&mut a, KeyCode::Esc);
        assert_eq!(a.mode, Mode::Find);
        assert_eq!(a.input.buffer, "disk?");
    }

    #[test]
    fn slash_from_the_detail_pane_puts_focus_on_the_list() {
        let mut a = app();
        a.select_row(1);
        a.open_detail();
        a.focus = Focus::Detail;
        press(&mut a, KeyCode::Char('/'));
        assert_eq!(a.focus, Focus::List);
    }
}
