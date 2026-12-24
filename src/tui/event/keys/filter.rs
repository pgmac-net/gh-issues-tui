use super::super::prelude::*;
use super::shared::*;
use chrono::TimeDelta;

pub(crate) fn handle_filter_menu_key(app: &mut App, key: KeyEvent) {
    match key.code {
        KeyCode::Esc | KeyCode::Char('q') => app.mode = Mode::Normal,
        // Steps over rows the provider has no use for (#286).
        KeyCode::Char('j') | KeyCode::Down => app.filter_menu_step(true),
        KeyCode::Char('k') | KeyCode::Up => app.filter_menu_step(false),
        KeyCode::Char('c') => {
            app.clear_filters();
            app.rebuild_rows();
            app.expand_single_visible();
        }
        KeyCode::Enter => {
            let field = app.filter_menu_field;
            if field == FilterField::Project {
                // The project list may need fetching first (#286).
                app.open_project_picker();
                return;
            }
            // Needs a project with its items to offer anything (#290).
            if field == FilterField::ProjectStatus && !app.project_status_ready() {
                return;
            }
            match field.kind() {
                FieldKind::Toggle => app.toggle_hide_empty(),
                FieldKind::Multi => app.open_multi_filter(field),
                FieldKind::Select => {
                    let options = app.compute_select_options(field);
                    let current = app.current_filter_value(field);
                    let initial = options.iter().position(|v| v == &current).unwrap_or(0);
                    app.picker.start(options, initial);
                    app.mode = Mode::SelectField(field);
                }
                FieldKind::Calendar => {
                    app.calendar_init(field);
                    app.mode = Mode::Calendar(field);
                }
                FieldKind::Text => {
                    let current = app.current_filter_value(field);
                    app.input.start(&current);
                    app.mode = Mode::Input(InputKind::FilterField(field));
                }
            }
        }
        _ => {}
    }
}

pub(crate) fn handle_select_field_key(app: &mut App, key: KeyEvent, field: FilterField) {
    if picker_common_key(app, key, true) {
        return;
    }
    match key.code {
        KeyCode::Esc => app.mode = Mode::FilterMenu,
        KeyCode::Enter => match app.picker.selected_original() {
            Some(orig) => {
                let raw = app.picker.options[orig].clone();
                let value = if raw == "\u{2014}" {
                    String::new()
                } else {
                    raw
                };
                app.apply_filter_input(InputKind::FilterField(field), &value);
                app.mode = Mode::FilterMenu;
            }
            // No options at all → close; filter matching nothing → no-op
            // so the filter can be corrected.
            None if app.picker.options.is_empty() => app.mode = Mode::FilterMenu,
            None => {}
        },
        _ => {}
    }
}

pub(crate) fn handle_select_field_multi_key(app: &mut App, key: KeyEvent, field: FilterField) {
    if picker_common_key(app, key, false) {
        return;
    }
    match key.code {
        KeyCode::Esc => app.mode = Mode::FilterMenu, // discard toggles
        KeyCode::Char(' ') => {
            if let Some(orig) = app.picker.selected_original() {
                app.picker.cycle_multi(orig);
            }
        }
        KeyCode::Enter => {
            let picks = app.picker.picks();
            app.apply_multi_filter(field, picks);
            app.mode = Mode::FilterMenu;
        }
        _ => {}
    }
}

pub(crate) fn handle_calendar_key(app: &mut App, key: KeyEvent, field: FilterField) {
    match key.code {
        KeyCode::Esc | KeyCode::Char('q') => app.mode = Mode::FilterMenu,
        KeyCode::Left => {
            app.calendar_cursor = app
                .calendar_cursor
                .pred_opt()
                .unwrap_or(app.calendar_cursor);
        }
        KeyCode::Right => {
            app.calendar_cursor = app
                .calendar_cursor
                .succ_opt()
                .unwrap_or(app.calendar_cursor);
        }
        KeyCode::Up => {
            app.calendar_cursor -= TimeDelta::days(7);
        }
        KeyCode::Down => {
            app.calendar_cursor += TimeDelta::days(7);
        }
        KeyCode::PageUp => {
            let first =
                NaiveDate::from_ymd_opt(app.calendar_cursor.year(), app.calendar_cursor.month(), 1)
                    .unwrap();
            app.calendar_cursor = first
                .pred_opt()
                .and_then(|d| d.with_day(1))
                .unwrap_or(first);
        }
        KeyCode::PageDown => {
            let first =
                NaiveDate::from_ymd_opt(app.calendar_cursor.year(), app.calendar_cursor.month(), 1)
                    .unwrap();
            let next_first = if first.month() == 12 {
                NaiveDate::from_ymd_opt(first.year() + 1, 1, 1).unwrap()
            } else {
                NaiveDate::from_ymd_opt(first.year(), first.month() + 1, 1).unwrap()
            };
            app.calendar_cursor = next_first;
        }
        KeyCode::Home => {
            app.calendar_cursor =
                NaiveDate::from_ymd_opt(app.calendar_cursor.year(), app.calendar_cursor.month(), 1)
                    .unwrap_or(app.calendar_cursor);
        }
        KeyCode::End => {
            let first =
                NaiveDate::from_ymd_opt(app.calendar_cursor.year(), app.calendar_cursor.month(), 1)
                    .unwrap();
            let next_first = if first.month() == 12 {
                NaiveDate::from_ymd_opt(first.year() + 1, 1, 1).unwrap()
            } else {
                NaiveDate::from_ymd_opt(first.year(), first.month() + 1, 1).unwrap()
            };
            app.calendar_cursor = next_first.pred_opt().unwrap_or(next_first);
        }
        KeyCode::Enter => {
            let value = app.calendar_cursor.format("%Y-%m-%d").to_string();
            app.apply_filter_input(InputKind::FilterField(field), &value);
            app.mode = Mode::FilterMenu;
        }
        _ => {}
    }
}

#[cfg(test)]
mod tests {
    use super::super::testutil::*;
    use super::*;
    use crate::tui::event::keys::form::handle_form_multi_key;

    #[test]
    fn typing_filters_and_arrows_navigate_filtered_view() {
        let mut app = picker_test_app();
        assert!(picker_common_key(&mut app, key(KeyCode::Char('a')), true));
        // "a" matches alpha/beta/gamma... narrow further.
        assert!(picker_common_key(&mut app, key(KeyCode::Char('m')), true));
        assert_eq!(app.picker.filter, "am");
        assert_eq!(app.picker.selected_original(), Some(2)); // gamma

        assert!(picker_common_key(&mut app, key(KeyCode::Backspace), true));
        assert!(picker_common_key(&mut app, key(KeyCode::Down), true));
        assert_eq!(app.picker.filter, "a");
        // filter "a" matches all three; Down moved 0 → 1.
        assert_eq!(app.picker.selected_original(), Some(1));
    }

    #[test]
    fn multi_picker_space_toggles_original_index_through_filter() {
        let mut app = picker_test_app();
        app.issue_form = Some(IssueForm::new("alpha".into()));
        app.mode = Mode::IssueFormMulti(3);

        handle_form_multi_key(&mut app, key(KeyCode::Char('g')), 3); // filter → gamma only
        handle_form_multi_key(&mut app, key(KeyCode::Char(' ')), 3); // toggle it
        assert!(
            app.picker.multi_selected.contains(&2),
            "toggle must hit gamma's original index, got {:?}",
            app.picker.multi_selected
        );

        handle_form_multi_key(&mut app, key(KeyCode::Enter), 3);
        assert_eq!(app.mode, Mode::IssueForm);
        assert!(app.issue_form.unwrap().labels.contains(&2));
    }

    #[test]
    fn select_picker_enter_noop_on_no_matches_but_closes_when_empty() {
        let mut app = picker_test_app();
        app.mode = Mode::SelectField(FilterField::Repo);
        handle_select_field_key(&mut app, key(KeyCode::Char('z')), FilterField::Repo); // no matches
        handle_select_field_key(&mut app, key(KeyCode::Enter), FilterField::Repo);
        assert_eq!(
            app.mode,
            Mode::SelectField(FilterField::Repo),
            "Enter must not pick from nothing"
        );

        app.picker.start(Vec::new(), 0); // truly empty picker
        handle_select_field_key(&mut app, key(KeyCode::Enter), FilterField::Repo);
        assert_eq!(app.mode, Mode::FilterMenu);
    }

    #[test]
    fn select_picker_enter_applies_filtered_pick() {
        let mut app = picker_test_app();
        app.mode = Mode::SelectField(FilterField::Repo); // repo filter field
        handle_select_field_key(&mut app, key(KeyCode::Char('b')), FilterField::Repo);
        handle_select_field_key(&mut app, key(KeyCode::Enter), FilterField::Repo);
        assert_eq!(app.filters.repo, "beta");
        assert_eq!(app.mode, Mode::FilterMenu);
    }

    #[test]
    fn multi_filter_picker_space_toggles_and_enter_applies() {
        let mut app = App::new(
            "org".into(),
            None,
            false,
            false,
            "{owner}/{repo}#{number}".into(),
        );
        app.picker
            .start(vec!["low".into(), "high".into(), "urgent".into()], 0);
        app.mode = Mode::SelectFieldMulti(FilterField::Priority);

        handle_select_field_multi_key(&mut app, key(KeyCode::Char(' ')), FilterField::Priority); // low
        handle_select_field_multi_key(&mut app, key(KeyCode::Down), FilterField::Priority);
        handle_select_field_multi_key(&mut app, key(KeyCode::Down), FilterField::Priority);
        handle_select_field_multi_key(&mut app, key(KeyCode::Char(' ')), FilterField::Priority); // urgent
        handle_select_field_multi_key(&mut app, key(KeyCode::Enter), FilterField::Priority);

        assert_eq!(app.filters.priority.include, vec!["low", "urgent"]);
        assert_eq!(app.mode, Mode::FilterMenu);
    }

    /// `Space` steps off, include, exclude, off (#285), and Enter commits both.
    #[test]
    fn space_cycles_a_filter_value_through_exclude() {
        let field = FilterField::Label;
        let mut app = picker_test_app(); // alpha, beta, gamma
        app.mode = Mode::SelectFieldMulti(field);
        let space =
            |app: &mut App| handle_select_field_multi_key(app, key(KeyCode::Char(' ')), field);
        space(&mut app); // alpha: include
        handle_select_field_multi_key(&mut app, key(KeyCode::Down), field);
        space(&mut app);
        space(&mut app); // beta: exclude
        handle_select_field_multi_key(&mut app, key(KeyCode::Down), field);
        space(&mut app);
        space(&mut app);
        space(&mut app); // gamma: back to off
        handle_select_field_multi_key(&mut app, key(KeyCode::Enter), field);
        assert_eq!(app.filters.label.include, vec!["alpha"]);
        assert_eq!(app.filters.label.exclude, vec!["beta"]);
    }

    /// A resumed `-security` whose label no loaded issue carries must survive
    /// opening and accepting the picker (#285).
    #[test]
    fn a_pick_missing_from_the_options_is_listed_and_kept() {
        let mut app = App::new("org".into(), None, false, false, String::new());
        app.filters.label.exclude = vec!["security".into()];
        app.filter_menu_field = FilterField::Label;
        app.mode = Mode::FilterMenu;
        handle_filter_menu_key(&mut app, key(KeyCode::Enter));
        assert_eq!(app.picker.options, vec!["security"]);
        assert!(app.picker.excluded.contains(&0));
        handle_select_field_multi_key(&mut app, key(KeyCode::Enter), FilterField::Label);
        assert_eq!(app.filters.label.exclude, vec!["security"]);

        // The next picker, a label editor say, starts with no excludes.
        app.picker.start(vec!["security".into()], 0);
        assert!(app.picker.excluded.is_empty());
    }

    #[test]
    fn multi_filter_picker_empty_selection_clears_filter() {
        let mut app = App::new(
            "org".into(),
            None,
            false,
            false,
            "{owner}/{repo}#{number}".into(),
        );
        app.filters.status = vec!["blocked".into()].into();
        app.picker
            .start(vec!["blocked".into(), "in-progress".into()], 0);
        app.picker.multi_selected = [0].into_iter().collect();
        app.mode = Mode::SelectFieldMulti(FilterField::Status);

        handle_select_field_multi_key(&mut app, key(KeyCode::Char(' ')), FilterField::Status); // exclude blocked
        handle_select_field_multi_key(&mut app, key(KeyCode::Char(' ')), FilterField::Status); // and off
        handle_select_field_multi_key(&mut app, key(KeyCode::Enter), FilterField::Status);

        assert!(app.filters.status.is_empty());
        assert_eq!(app.mode, Mode::FilterMenu);
    }

    /// An inferred label chosen in the priority filter picker (#164) is
    /// carried in `filters.priority` by its bare name. Reopening the picker
    /// must find it in the options again, or the checkmark would silently
    /// vanish and the next Enter would drop the filter.
    #[test]
    fn inferred_priority_label_round_trips_through_the_filter_picker() {
        let (mut app, _id) = app_with_issue(&["P0", "bug"]);
        app.merge_label_ranks([("P0".to_string(), Some(4)), ("bug".to_string(), None)].into());
        app.mode = Mode::FilterMenu;
        app.filter_menu_field = FilterField::Priority;

        handle_filter_menu_key(&mut app, key(KeyCode::Enter));
        assert_eq!(app.mode, Mode::SelectFieldMulti(FilterField::Priority));
        assert_eq!(app.picker.options, vec!["P0".to_string()]);
        handle_select_field_multi_key(&mut app, key(KeyCode::Char(' ')), FilterField::Priority);
        handle_select_field_multi_key(&mut app, key(KeyCode::Enter), FilterField::Priority);
        assert_eq!(app.filters.priority.include, vec!["P0"]);

        // Reopen: the current filter is pre-checked.
        app.filter_menu_field = FilterField::Priority;
        handle_filter_menu_key(&mut app, key(KeyCode::Enter));
        assert_eq!(
            app.picker.multi_selected,
            [0].into_iter().collect(),
            "P0 must still be checked on reopen"
        );
    }

    #[test]
    fn multi_filter_picker_esc_discards_toggles() {
        let mut app = App::new(
            "org".into(),
            None,
            false,
            false,
            "{owner}/{repo}#{number}".into(),
        );
        app.filters.priority = vec!["high".into()].into();
        app.picker.start(vec!["low".into(), "high".into()], 0);
        app.picker.multi_selected = [1].into_iter().collect();
        app.mode = Mode::SelectFieldMulti(FilterField::Priority);

        handle_select_field_multi_key(&mut app, key(KeyCode::Char(' ')), FilterField::Priority); // toggle low on
        handle_select_field_multi_key(&mut app, key(KeyCode::Esc), FilterField::Priority);

        assert_eq!(app.filters.priority.include, vec!["high"]);
        assert_eq!(app.mode, Mode::FilterMenu);
    }

    /// #290: the `project status` row refuses without a project, and opens
    /// with the selection ticked once there is one.
    #[test]
    fn the_project_status_row_needs_a_project() {
        let mut app = crate::tui::app::project_prs_test_app();
        app.mode = Mode::FilterMenu;
        app.filter_menu_field = FilterField::ProjectStatus;
        let chosen = app.filters.project.take();

        handle_filter_menu_key(&mut app, key(KeyCode::Enter));
        assert_eq!(app.mode, Mode::FilterMenu);
        assert_eq!(
            app.status.as_deref(),
            Some("project status: choose a project first")
        );

        app.filters.project = chosen;
        app.apply_multi_filter(FilterField::ProjectStatus, vec!["Done".into()]);
        handle_filter_menu_key(&mut app, key(KeyCode::Enter));
        assert_eq!(app.mode, Mode::SelectFieldMulti(FilterField::ProjectStatus));
        let done = app.picker.options.iter().position(|o| o == "Done").unwrap();
        assert!(app.picker.multi_selected.contains(&done));
    }
}
