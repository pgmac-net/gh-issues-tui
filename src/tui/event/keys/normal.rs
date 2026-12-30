use super::super::prelude::*;
use super::detail::{
    detail_jump_end, detail_jump_top, detail_key_fold_all, detail_key_left, detail_key_right,
    detail_key_toggle, detail_page, detail_select, detail_step,
};
use super::harness::{HarnessCtx, open_harness_picker, open_session_picker};

/// What `n` and `O` say on a Status header (#288), which spans repos.
const NO_REPO_HERE: &str = "no repo here — v for repo groups";

pub(crate) fn handle_normal_key(
    app: &mut App,
    key: KeyEvent,
    client: &Provider,
    tx: &mpsc::UnboundedSender<AppEvent>,
    hx: &mut HarnessCtx,
) {
    // A stub is an ancestor known only from a descendant (#234, ADR 0009):
    // nothing is loaded to write to, so every write key says so here, once,
    // instead of each arm failing silently.
    if let Some(stub) = app.selected_stub()
        && !key.modifiers.contains(KeyModifiers::CONTROL)
        && matches!(
            key.code,
            KeyCode::Char('x' | 'e' | 'c' | 'a' | 'l' | 't' | 'p' | 'm' | 'A')
        )
    {
        app.status = Some(format!(
            "#{} isn't loaded, so it's read-only (o opens it)",
            stub.number
        ));
        return;
    }
    // An outside sub-issue (#261, ADR 0013) is a whole issue but not in the
    // loaded scope, so a patch would have nothing to land on: read-only too.
    if let Some(o) = app.selected_outside()
        && !key.modifiers.contains(KeyModifiers::CONTROL)
        && matches!(
            key.code,
            KeyCode::Char('x' | 'e' | 'c' | 'a' | 'l' | 't' | 'p' | 'm' | 'A')
        )
    {
        app.status = Some(format!(
            "{}#{} isn't loaded here, so it's read-only (o opens it)",
            o.repo, o.issue.number
        ));
        return;
    }
    // A project's pull request (#289, ADR 0015) is read-only here: it is
    // no issue, and nothing in this app writes to a PR.
    if let Some(pr) = app.selected_project_pr()
        && !key.modifiers.contains(KeyModifiers::CONTROL)
        && matches!(
            key.code,
            KeyCode::Char('x' | 'e' | 'c' | 'a' | 'l' | 't' | 'p' | 'm' | 'A')
        )
    {
        app.status = Some(format!(
            "{} is a pull request, read-only here (o opens it)",
            app.pr_ref_label(pr)
        ));
        return;
    }
    match key.code {
        KeyCode::Char('q') => {
            if app.detail.open {
                app.close_detail();
            } else if app.harness.has_running() {
                // Quitting closes the PTYs, which SIGHUPs the children — so
                // say what is about to be lost rather than doing it silently.
                app.confirm_choice = ConfirmChoice::No;
                app.mode = Mode::ConfirmHarness(HarnessConfirm::Quit);
            } else {
                app.should_quit = true;
            }
        }
        // launch a coding harness for the selected issue (#23)
        KeyCode::Char('A') => match app.launch_action(hx.settings.default_harness.as_deref()) {
            LaunchAction::NoIssue => {
                app.status = Some("select an issue to send to a harness".into());
            }
            LaunchAction::Attach(id) => {
                app.harness.attach(id);
                app.mode = Mode::Harness;
            }
            LaunchAction::ConfirmRelaunch(id) => {
                app.confirm_choice = ConfirmChoice::No;
                app.mode = Mode::ConfirmHarness(HarnessConfirm::Relaunch(id));
            }
            LaunchAction::Spawn { issue_ref, harness } => hx.launch(app, &issue_ref, &harness),
            LaunchAction::Pick { .. } => open_harness_picker(app, hx.settings.names()),
        },
        // reattach to a detached session
        KeyCode::Char('Z') => open_session_picker(app),
        KeyCode::Esc if app.detail.open => app.close_detail(),
        // Every key below that has a meaning in both panes acts on the focused
        // pane only (#217, ADR 0006): one branch per key, split on focus, so
        // nothing reaches the pane without focus. In the detail pane Tab /
        // Shift+Tab move header to header; from the list they switch panes.
        KeyCode::Tab | KeyCode::BackTab if app.focus == Focus::Detail => {
            detail_select(app, if key.code == KeyCode::Tab { 1 } else { -1 });
        }
        KeyCode::Tab | KeyCode::BackTab => app.cycle_focus(),
        KeyCode::Char('?') => app.open_help(app.context_topic()),
        // Ctrl+R: the filtered scope — the exact-filtered repo, else the org
        // (#229). A different key from `r`, not a focus guard (ADR 0006).
        KeyCode::Char('r') if key.modifiers.contains(KeyModifiers::CONTROL) => {
            if refresh_busy(app) {
                return;
            }
            app.loading = true;
            app.status = Some(match app.filtered_target() {
                FetchTarget::Org => "refreshing org…".into(),
                FetchTarget::Repo(repo) => format!("refreshing repo {repo}…"),
            });
            spawn_filtered_fetch(client, app, tx);
        }
        // r: whatever is selected — the issue, or the repo group (#229).
        KeyCode::Char('r') => match app.focus {
            Focus::Detail if app.repo_view_showing() => {
                app.repo_runs_refresh(std::time::Instant::now())
            }
            Focus::Detail if app.runs_showing() => app.runs_refresh(std::time::Instant::now()),
            _ => {
                if refresh_busy(app) {
                    return;
                }
                app.loading = true;
                match app.refresh_target() {
                    RefreshTarget::Issue { id, number } => {
                        app.status = Some(format!("refreshing #{number}…"));
                        spawn_issue_refresh(client, id, number, tx);
                    }
                    RefreshTarget::Repo(repo) => {
                        app.status = Some(format!("refreshing repo {repo}…"));
                        spawn_repo_refresh(client, app, repo, tx);
                    }
                    RefreshTarget::Filtered => {
                        app.status = Some("refreshing…".into());
                        spawn_filtered_fetch(client, app, tx);
                    }
                }
            }
        },
        // flip the lower detail region between comments and runs (#222)
        KeyCode::Char('R') => {
            if !app.runs.supported {
                app.status = Some("workflow runs not supported by this provider".into());
                return;
            }
            // On a repo header the pane is the repo workflows view (#266):
            // `R` opens it, and once open there is no tab to flip.
            if app.selected_is_repo_header() {
                if app.detail.open {
                    app.status = Some("the workflows view follows the repo header".into());
                } else {
                    app.open_detail();
                }
                return;
            }
            if !app.detail.open {
                if let Some(issue_id) = app.enter_detail() {
                    spawn_comments(client, issue_id, tx);
                }
                if !app.detail.open {
                    app.status = Some("select an issue to see its runs".into());
                    return;
                }
            }
            app.toggle_runs_tab(std::time::Instant::now());
        }

        // navigation: ↑/↓ move a row cursor through whichever pane has focus
        // — tree rows, or the body and comments of the detail pane (#217).
        KeyCode::Char('j') | KeyCode::Down => match app.focus {
            Focus::Detail => detail_step(app, 1),
            Focus::List => nav(app, client, tx, |a| a.move_selection(1)),
        },
        KeyCode::Char('k') | KeyCode::Up => match app.focus {
            Focus::Detail => detail_step(app, -1),
            Focus::List => nav(app, client, tx, |a| a.move_selection(-1)),
        },
        KeyCode::PageDown => match app.focus {
            Focus::Detail => detail_page(app, 1),
            Focus::List => nav(app, client, tx, |a| a.move_selection(15)),
        },
        KeyCode::PageUp => match app.focus {
            Focus::Detail => detail_page(app, -1),
            Focus::List => nav(app, client, tx, |a| a.move_selection(-15)),
        },
        KeyCode::Char('g') | KeyCode::Home => match app.focus {
            Focus::Detail => detail_jump_top(app),
            Focus::List => nav(app, client, tx, |a| a.select_row(0)),
        },
        KeyCode::Char('G') | KeyCode::End => match app.focus {
            Focus::Detail => detail_jump_end(app),
            Focus::List => nav(app, client, tx, |a| a.select_row(usize::MAX)),
        },

        // nesting: ← out one level, → in one level, Space/Enter toggle — the
        // same meaning in the tree and the detail pane (#217, ADR 0006).
        KeyCode::Right => match app.focus {
            Focus::Detail => detail_key_right(app),
            Focus::List => tree_right(app, client, tx),
        },
        KeyCode::Left => match app.focus {
            Focus::Detail => detail_key_left(app),
            Focus::List => nav(app, client, tx, App::tree_left),
        },
        // `Enter` on a repo header opens the workflows pane; only `Space`
        // folds the group (#273). With nothing selected it does nothing.
        KeyCode::Enter if app.focus == Focus::List && app.selected_is_header() => {
            // A Status group has no workflows (#288): Enter folds it.
            if app.selected_is_status_header() {
                nav(app, client, tx, App::toggle_collapse);
                return;
            }
            if !app.selected_is_repo_header() {
                return;
            }
            if !app.runs.supported {
                app.status = Some("workflow runs not supported by this provider".into());
            } else if app.detail.open {
                app.focus = Focus::Detail;
            } else {
                app.open_detail();
            }
        }
        KeyCode::Char(' ') | KeyCode::Enter => match app.focus {
            Focus::Detail => detail_key_toggle(app),
            // On an issue (or a context row, #234) the toggle is `→`; on a
            // header `Space` opens or closes the group. `Enter` alone follows a
            // link: a dim row for an issue in another repo jumps to its home
            // row, where `→`/`Space` only expand, collapse or open detail
            // (#260).
            Focus::List if !app.selected_is_header() => {
                if key.code == KeyCode::Enter && app.selected_is_link() {
                    nav(app, client, tx, |a| {
                        a.follow_link();
                    });
                } else if key.code == KeyCode::Enter
                    && let Some(url) = app.selected_outside().map(|o| o.issue.url.clone())
                {
                    // An outside sub-issue has no row of its own to jump to
                    // (#261): the browser is the nearest thing.
                    app.status = Some(match open::that(&url) {
                        Ok(()) => format!("opened {url} (not loaded here)"),
                        Err(e) => format!("open failed: {e}"),
                    });
                } else {
                    tree_right(app, client, tx);
                }
            }
            Focus::List => nav(app, client, tx, App::toggle_collapse),
        },
        // `[`/`]`: fold or unfold everything in the focused pane.
        KeyCode::Char('[') | KeyCode::Char(']') => {
            let folded = key.code == KeyCode::Char('[');
            match app.focus {
                Focus::Detail => detail_key_fold_all(app, folded),
                Focus::List => nav(app, client, tx, |a| a.set_all_collapsed(folded)),
            }
        }

        // filters & sort
        KeyCode::Char('/') => match app.focus {
            Focus::Detail if app.repo_view_showing() => app.open_run_search(),
            // Find in the list (#314). It moves the list's cursor, so the
            // list takes focus. The text filter lives in `F`.
            _ => {
                app.focus = Focus::List;
                app.input.start("");
                app.mode = Mode::Find;
            }
        },
        // jump the selection to an issue by number (does not filter the list)
        KeyCode::Char('#') => {
            app.input.start("");
            app.mode = Mode::Input(InputKind::GotoNumber);
        }
        // In the repo workflows view (#266) both open its run filter menu.
        KeyCode::Char('f') => match app.focus {
            Focus::Detail if app.repo_view_showing() => app.open_run_filter_menu(),
            _ => {
                // Showing closed issues widens the wanted scope; the auto-widen
                // after this key fetches them when they were never loaded (#230).
                app.state_filter = app.state_filter.next();
                app.rebuild_rows();
                app.expand_single_visible();
            }
        },
        KeyCode::Char('F') => match app.focus {
            Focus::Detail if app.repo_view_showing() => app.open_run_filter_menu(),
            _ => {
                app.filter_menu_field = FilterField::Text;
                app.mode = Mode::FilterMenu;
            }
        },
        // The repo workflows view's grouping and next page (#266).
        // In the list: group by project Status or by repo (#288).
        KeyCode::Char('v') => match app.focus {
            Focus::Detail if app.repo_view_showing() => app.cycle_repo_grouping(),
            Focus::Detail => {}
            Focus::List => nav(app, client, tx, App::toggle_board),
        },
        KeyCode::Char('L') => {
            if app.focus == Focus::Detail
                && app.repo_view_showing()
                && !app.repo_runs_load_more(std::time::Instant::now())
            {
                app.status = Some("no more runs to load".into());
            }
        }
        KeyCode::Char('s') => {
            app.sort_key = app.sort_key.next();
            app.rebuild_rows();
        }
        KeyCode::Char('S') => {
            app.sort_desc = !app.sort_desc;
            app.rebuild_rows();
        }

        // switch org/owner
        KeyCode::Char('w') => {
            let current = app.org.clone();
            app.input.start(&current);
            app.mode = Mode::Input(InputKind::Org);
        }

        // open in browser
        KeyCode::Char('o') => {
            let group_page = || {
                let filter = app.repo_runs_selected_group_filter()?;
                let repo = app.repo_view_repo()?;
                client.ci()?.runs_page_url(&app.org, repo, &filter)
            };
            let url = app
                .repo_runs_selected_url()
                .or_else(group_page)
                .or_else(|| app.runs_selected_url())
                .or_else(|| app.selected_issue().map(|i| i.url.clone()))
                // A stub's own url (#234); empty for Jira, which falls through.
                .or_else(|| {
                    app.selected_stub()
                        .map(|s| s.url.clone())
                        .filter(|u| !u.is_empty())
                })
                .or_else(|| app.selected_project_pr().map(|p| p.url.clone()))
                .or_else(|| app.selected_repo().map(|r| r.repo_url.clone()));
            if let Some(url) = url {
                match open::that(&url) {
                    Ok(()) => app.status = Some(format!("opened {url}")),
                    Err(e) => app.status = Some(format!("open failed: {e}")),
                }
            }
        }
        // copy short reference to clipboard (via OSC 52 — works over SSH,
        // no system clipboard dependency)
        KeyCode::Char('y') => {
            if let Some(r) = app.selected_short_ref() {
                match osc52_copy(&r) {
                    Ok(()) => app.status = Some(format!("copied {r}")),
                    Err(e) => app.status = Some(format!("copy failed: {e}")),
                }
            }
        }
        KeyCode::Char('O') if app.selected_is_status_header() => {
            app.status = Some(NO_REPO_HERE.into());
        }
        KeyCode::Char('O') => {
            // An outside sub-issue's repo is its own (#261), read from its URL.
            let outside = app.selected_outside().and_then(|o| {
                o.issue
                    .url
                    .rsplit_once("/issues/")
                    .map(|(repo, _)| repo.to_string())
            });
            if let Some(url) =
                outside.or_else(|| app.selected_issue_repo().map(|r| r.repo_url.clone()))
            {
                match open::that(&url) {
                    Ok(()) => app.status = Some(format!("opened {url}")),
                    Err(e) => app.status = Some(format!("open failed: {e}")),
                }
            }
        }

        // mutations
        KeyCode::Char('c') => {
            // The editor sits under the thread it adds to.
            if app.runs_showing() {
                app.toggle_runs_tab(std::time::Instant::now());
            }
            if let Some(issue_id) = app.start_comment_editor() {
                spawn_comments(client, issue_id, tx);
            }
        }
        // Edit the highlighted detail card: the issue body or a comment. The
        // runs tab highlights neither.
        KeyCode::Char('e') if app.detail.open && !app.runs_showing() => {
            app.start_edit_selected_card();
        }
        KeyCode::Char('x') => {
            if let Some(target) = app.selected_target() {
                app.confirm_state_to = app.selected_issue().map(|i| match i.state {
                    IssueState::Open => IssueState::Closed,
                    IssueState::Closed => IssueState::Open,
                });
                app.write_target = Some(target);
                app.confirm_choice = ConfirmChoice::No;
                app.mode = Mode::ConfirmState;
            }
        }
        KeyCode::Char('a') => {
            if let Some(target) = app.selected_target() {
                let current = app
                    .selected_issue()
                    .map(|i| i.assignees.join(", "))
                    .unwrap_or_default();
                app.write_target = Some(target);
                app.input.start(&current);
                app.mode = Mode::Input(InputKind::Assignees);
            }
        }
        KeyCode::Char('l') => {
            if let Some(target) = app.selected_target() {
                app.picker.label_issue = Some(target.clone());
                app.status = Some("loading labels…".into());
                spawn_label_options(client, target.org, target.repo, target.id, tx);
            }
        }
        KeyCode::Char('t') => {
            if let Some(target) = app.selected_target() {
                let title = app
                    .selected_issue()
                    .map(|i| i.title.clone())
                    .unwrap_or_default();
                app.write_target = Some(target);
                app.input.start(&title);
                app.mode = Mode::Input(InputKind::Title);
            }
        }
        KeyCode::Char('p') => {
            if let Some(target) = app.selected_target() {
                app.picker.priority_issue = Some(target.clone());
                app.status = Some("loading priorities…".into());
                spawn_priority_options(client, target.org, target.repo, target.id, tx);
            }
        }
        KeyCode::Char('n') if app.selected_is_status_header() => {
            app.status = Some(NO_REPO_HERE.into());
        }
        KeyCode::Char('n') => {
            if let Some(repo) = app.selected_repo().map(|r| r.repo.clone()) {
                app.open_issue_form(repo.clone());
                spawn_form_options(client, app.org.clone(), repo, tx);
            } else {
                app.status = Some(
                    "no repo selected — filter to a repo or set \"hide empty repos\" to no".into(),
                );
            }
        }
        // move the selected issue to another repo (#135)
        KeyCode::Char('m') => {
            if app.selected_issue().is_some() {
                if !client.supports_move() {
                    app.status = Some("moving issues not supported by this provider".into());
                } else if app.org_repo_names.is_none() {
                    // The loaded repos may be only the filtered one (#230):
                    // ask for the org's list once, then open the picker.
                    app.picker.move_issue = app.selected_issue().map(|i| i.id.clone());
                    app.status = Some("loading repos…".into());
                    spawn_repo_names(client, app.org.clone(), tx);
                } else {
                    open_move_targets(app);
                }
            }
        }
        KeyCode::Char('P') if app.detail.open => {
            if !client.supports_pr_summary() {
                app.status = Some("PR summaries not supported by this provider".into());
                return;
            }
            let links = app.collect_pr_links();
            match links.len() {
                0 => app.status = Some("no PR links found".into()),
                1 => {
                    let pr = links.into_iter().next().expect("checked len == 1");
                    app.open_pr_summary(pr.clone());
                    spawn_pr_summary(client, pr, tx);
                }
                _ => app.open_pr_picker(links),
            }
        }
        _ => {}
    }
}

/// `→` (and `Space`/`Enter` on an issue) in the tree (#217): one level in. On
/// an issue that is the detail pane — opened, or just focused when already
/// open so its place is kept — with the comment fetch it may need.
fn tree_right(app: &mut App, client: &Provider, tx: &mpsc::UnboundedSender<AppEvent>) {
    let mut step = TreeRight::Handled;
    nav(app, client, tx, |a| step = a.tree_right());
    if step == TreeRight::EnterDetail
        && let Some(issue_id) = app.enter_detail()
    {
        spawn_comments(client, issue_id, tx);
    }
}

/// A refresh of any scope is already out: say so and start nothing, so two
/// answers cannot race to settle the list (#229).
fn refresh_busy(app: &mut App) -> bool {
    if app.loading {
        app.status = Some("a refresh is already running".into());
    }
    app.loading
}

#[cfg(test)]
mod tests {
    use super::super::testutil::{app_with_issue, key, test_client};
    use super::*;
    use crate::config::builtin_harnesses;
    use crate::tui::app::Row;

    /// Press `key` in Normal mode. Spawned fetches go nowhere: the receiver
    /// is dropped and the runtime ends with the test.
    fn press(app: &mut App, key: KeyEvent) {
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
        handle_normal_key(app, key, &test_client(), &tx, &mut hx);
    }

    fn ctrl_r() -> KeyEvent {
        KeyEvent::new(KeyCode::Char('r'), KeyModifiers::CONTROL)
    }

    /// One issue whose parent #1 is not loaded, so it is drawn as a stub;
    /// the stub row is selected.
    fn stub_app() -> App {
        use crate::provider::types::{IssueStub, RepoIssues};
        let parent = IssueStub {
            id: "I_1".into(),
            number: 1,
            title: "parent".into(),
            state: IssueState::Open,
            url: "https://github.com/org/r/issues/1".into(),
            repo: "r".into(),
            owner: "org".into(),
        };
        let mut app = App::new("org".into(), None, false, false, String::new());
        app.set_data(vec![RepoIssues {
            repo: "r".into(),
            repo_url: "u".into(),
            issues: vec![Issue {
                ancestors: vec![parent],
                ..Issue::fixture("I_5", 5)
            }],
        }]);
        app.selected = 1; // 0 = header, 1 = the stub, 2 = the child
        assert!(app.selected_stub().is_some());
        app
    }

    /// #234: a stub is read-only; every write key says so instead of acting.
    #[tokio::test]
    async fn write_keys_on_a_stub_say_it_is_not_loaded() {
        for c in ['x', 'e', 'c', 'a', 'l', 't', 'p', 'm', 'A'] {
            let mut app = stub_app();
            press(&mut app, key(KeyCode::Char(c)));
            assert_eq!(app.mode, Mode::Normal, "{c} opened something on a stub");
            assert_eq!(
                app.status.as_deref(),
                Some("#1 isn't loaded, so it's read-only (o opens it)"),
                "{c}"
            );
        }
    }

    /// `tf#32` with an outside sub-issue `homelabia#221`, selected (#261).
    fn outside_app() -> App {
        use crate::provider::types::{
            IssueStub, OutsideIssue, RepoIssues, SubIssueProgress, SubIssues,
        };
        use crate::tui::app::outside::SubIssueScope;
        let mut app = App::new("org".into(), None, false, false, String::new());
        app.set_data(vec![RepoIssues {
            repo: "tf".into(),
            repo_url: "https://github.com/org/tf".into(),
            issues: vec![Issue {
                sub_issues: Some(SubIssueProgress {
                    completed: 0,
                    total: 1,
                }),
                ..Issue::fixture("I_32", 32)
            }],
        }]);
        let batch = app.sub_issue_batch(&SubIssueScope::All).unwrap();
        let parent = IssueStub {
            id: "I_32".into(),
            number: 32,
            title: "p".into(),
            state: IssueState::Open,
            url: "https://github.com/org/tf/issues/32".into(),
            repo: "tf".into(),
            owner: "org".into(),
        };
        app.apply_sub_issues(
            &batch,
            vec![SubIssues {
                parent: "I_32".into(),
                children: vec![OutsideIssue {
                    issue: Issue {
                        ancestors: vec![parent],
                        ..Issue::fixture("I_221", 221)
                    },
                    repo: "homelabia".into(),
                    owner: "org".into(),
                }],
            }],
        );
        app.selected = app
            .rows
            .iter()
            .position(|r| app.row_outside(r).is_some())
            .unwrap();
        app
    }

    /// #261: an outside sub-issue is read-only; every write key says so.
    #[tokio::test]
    async fn write_keys_on_an_outside_sub_issue_say_it_is_not_loaded() {
        for c in ['x', 'e', 'c', 'a', 'l', 't', 'p', 'm', 'A'] {
            let mut app = outside_app();
            press(&mut app, key(KeyCode::Char(c)));
            assert_eq!(app.mode, Mode::Normal, "{c} opened something");
            assert_eq!(
                app.status.as_deref(),
                Some("homelabia#221 isn't loaded here, so it's read-only (o opens it)"),
                "{c}"
            );
        }
    }

    /// #261: `→` opens the detail pane on it like any row.
    #[tokio::test]
    async fn right_on_an_outside_sub_issue_opens_its_detail() {
        let mut app = outside_app();
        press(&mut app, key(KeyCode::Right));
        assert!(app.detail.open);
        assert_eq!(app.selected_issue().map(|i| i.number), Some(221));
    }

    /// `api#10` with its sub-issue `web#20`; the dim `api#10` row in `web` is
    /// selected (#260).
    fn link_app() -> App {
        use crate::provider::types::{IssueStub, RepoIssues};
        let parent = IssueStub {
            id: "I_10".into(),
            number: 10,
            title: "parent".into(),
            state: IssueState::Open,
            url: "https://github.com/org/api/issues/10".into(),
            repo: "api".into(),
            owner: "org".into(),
        };
        let repo = |name: &str, issues: Vec<Issue>| RepoIssues {
            repo: name.into(),
            repo_url: format!("https://github.com/org/{name}"),
            issues,
        };
        let mut app = App::new("org".into(), None, false, false, String::new());
        app.set_data(vec![
            repo("api", vec![Issue::fixture("I_10", 10)]),
            repo(
                "web",
                vec![Issue {
                    ancestors: vec![parent],
                    ..Issue::fixture("I_20", 20)
                }],
            ),
        ]);
        app.selected = app
            .rows
            .iter()
            .position(|r| {
                matches!(r, Row::Context { repo_idx, .. } if app.repos[*repo_idx].repo == "web")
            })
            .unwrap();
        assert!(app.selected_is_link());
        app
    }

    /// #260: only Enter follows a link; ←/→/Space expand, collapse or open
    /// detail on the dim row itself.
    #[tokio::test]
    async fn only_enter_follows_a_dim_row_to_its_home() {
        for code in [KeyCode::Left, KeyCode::Right, KeyCode::Char(' ')] {
            let mut app = link_app();
            press(&mut app, key(code));
            assert!(
                matches!(app.rows[app.selected], Row::Context { .. }),
                "{code:?} left the dim row"
            );
        }
        let mut app = link_app();
        press(&mut app, key(KeyCode::Enter));
        assert!(matches!(app.rows[app.selected], Row::Issue { .. }));
        assert_eq!(app.selected_issue().map(|i| i.number), Some(10));
        assert_eq!(app.selected_repo().map(|r| r.repo.as_str()), Some("api"));
    }

    // ---- #294: a write goes to the issue its popup opened on ----

    /// Two issues in repo `r`: `I_1` (#1) and `I_2` (#2), `I_1` selected.
    fn two_issue_app() -> App {
        let mut app = App::new(
            "org".into(),
            None,
            false,
            false,
            "{owner}/{repo}#{number}".into(),
        );
        app.set_data(vec![crate::provider::types::RepoIssues {
            repo: "r".into(),
            repo_url: "u".into(),
            issues: vec![
                crate::provider::types::Issue::fixture("I_1", 1),
                crate::provider::types::Issue::fixture("I_2", 2),
            ],
        }]);
        select(&mut app, "I_1");
        app
    }

    fn select(app: &mut App, id: &str) {
        app.selected = app
            .rows
            .iter()
            .position(|row| match row {
                Row::Issue {
                    repo_idx,
                    issue_idx,
                    ..
                } => app.repos[*repo_idx].issues[*issue_idx].id == id,
                _ => false,
            })
            .expect("issue row");
    }

    /// What a refresh under an open popup does: the selection is now
    /// another issue.
    fn selection_moves_to_issue_two(app: &mut App) {
        select(app, "I_2");
        assert_eq!(app.selected_issue().unwrap().number, 2);
    }

    fn named_issue_one(app: &App) {
        assert_eq!(app.status.as_deref(), Some("working… r#1"), "wrote I_1");
    }

    #[tokio::test]
    async fn x_closes_the_issue_it_was_pressed_on() {
        let mut app = two_issue_app();
        press(&mut app, key(KeyCode::Char('x')));
        selection_moves_to_issue_two(&mut app);
        let (tx, _rx) = mpsc::unbounded_channel::<AppEvent>();
        super::super::confirm::handle_confirm_key(
            &mut app,
            key(KeyCode::Char('y')),
            &test_client(),
            &tx,
        );
        named_issue_one(&app);
        assert!(app.write_target.is_none());
    }

    #[tokio::test]
    async fn t_retitles_the_issue_it_was_pressed_on() {
        let mut app = two_issue_app();
        press(&mut app, key(KeyCode::Char('t')));
        selection_moves_to_issue_two(&mut app);
        let (tx, _rx) = mpsc::unbounded_channel::<AppEvent>();
        super::super::input::handle_input_key(
            &mut app,
            key(KeyCode::Enter),
            InputKind::Title,
            &test_client(),
            &tx,
        );
        named_issue_one(&app);
    }

    #[tokio::test]
    async fn a_reassigns_the_issue_it_was_pressed_on() {
        let mut app = two_issue_app();
        press(&mut app, key(KeyCode::Char('a')));
        selection_moves_to_issue_two(&mut app);
        let (tx, _rx) = mpsc::unbounded_channel::<AppEvent>();
        super::super::input::handle_input_key(
            &mut app,
            key(KeyCode::Enter),
            InputKind::Assignees,
            &test_client(),
            &tx,
        );
        named_issue_one(&app);
    }

    #[tokio::test]
    async fn a_new_comment_goes_to_the_issue_it_was_started_on() {
        let mut app = two_issue_app();
        assert!(app.start_comment_editor().is_some() || app.detail.open);
        app.editor.body = BodyEditor::from_text("hello");
        selection_moves_to_issue_two(&mut app);
        let (tx, _rx) = mpsc::unbounded_channel::<AppEvent>();
        super::super::detail::submit_comment(&mut app, &test_client(), &tx);
        named_issue_one(&app);
    }

    #[tokio::test]
    async fn an_edited_description_goes_to_the_issue_it_was_opened_on() {
        let mut app = two_issue_app();
        app.detail.open = true;
        app.detail.sel = crate::tui::app::DetailSel::Body;
        press(&mut app, key(KeyCode::Char('e')));
        assert_eq!(app.mode, Mode::CommentEditor);
        selection_moves_to_issue_two(&mut app);
        let (tx, _rx) = mpsc::unbounded_channel::<AppEvent>();
        super::super::detail::submit_comment(&mut app, &test_client(), &tx);
        named_issue_one(&app);
    }

    #[tokio::test]
    async fn l_sets_the_labels_of_the_issue_it_was_pressed_on() {
        let mut app = two_issue_app();
        press(&mut app, key(KeyCode::Char('l')));
        app.picker.start(vec!["bug".into()], 0);
        app.picker.multi_selected = [0].into_iter().collect();
        app.mode = Mode::LabelsSet;
        selection_moves_to_issue_two(&mut app);
        let (tx, _rx) = mpsc::unbounded_channel::<AppEvent>();
        super::super::detail::handle_labels_set_key(
            &mut app,
            key(KeyCode::Enter),
            &test_client(),
            &tx,
        );
        named_issue_one(&app);
    }

    #[tokio::test]
    async fn p_sets_the_priority_of_the_issue_it_was_pressed_on() {
        let mut app = two_issue_app();
        press(&mut app, key(KeyCode::Char('p')));
        app.picker
            .start(vec!["\u{2014}".into(), "priority:high".into()], 1);
        app.mode = Mode::PrioritySet;
        selection_moves_to_issue_two(&mut app);
        let (tx, _rx) = mpsc::unbounded_channel::<AppEvent>();
        super::super::detail::handle_priority_set_key(
            &mut app,
            key(KeyCode::Enter),
            &test_client(),
            &tx,
        );
        named_issue_one(&app);
    }

    #[tokio::test]
    async fn m_moves_the_issue_it_was_pressed_on() {
        let mut app = two_issue_app();
        app.org_repo_names = Some(vec!["r".into(), "other".into()]);
        press(&mut app, key(KeyCode::Char('m')));
        assert_eq!(app.mode, Mode::MovePicker);
        selection_moves_to_issue_two(&mut app);
        super::super::move_issue::handle_move_picker_key(&mut app, key(KeyCode::Enter));
        assert_eq!(app.mode, Mode::ConfirmMove);
        let pending = app.pending_move.clone().expect("pending move");
        assert_eq!(pending.issue.id, "I_1");
        assert_eq!(pending.issue.label(), "r#1");
    }

    /// A priority that has to ask first records the issue in the pending
    /// confirm, not in the selection.
    #[test]
    fn selected_target_names_the_issue_row_not_a_header() {
        let mut app = two_issue_app();
        assert_eq!(app.selected_target().unwrap().label(), "r#1");
        app.selected = 0; // the repo header
        assert!(app.selected_target().is_none());
    }

    /// #289: a project PR row is read-only, and `Enter` opens the pane on it.
    #[tokio::test]
    async fn a_project_pr_row_refuses_writes_and_opens_the_pane() {
        let mut app = crate::tui::app::project_prs_test_app();
        app.selected = app
            .rows
            .iter()
            .position(|r| matches!(r, Row::ProjectPr { .. }))
            .expect("a PR row");
        for code in ['x', 't', 'a', 'l', 'p', 'm', 'e', 'c'] {
            app.status = None;
            press(&mut app, key(KeyCode::Char(code)));
            assert_eq!(
                app.status.as_deref(),
                Some("api#40 is a pull request, read-only here (o opens it)"),
                "{code}"
            );
            assert_eq!(app.mode, Mode::Normal, "{code}");
            assert!(app.write_target.is_none() && app.picker.label_issue.is_none());
        }
        app.copy_format = "{owner}/{repo}#{number}".into();
        assert_eq!(app.selected_short_ref().as_deref(), Some("org/api#40"));
        assert_eq!(
            app.collect_pr_links().len(),
            1,
            "P summarises the PR itself"
        );

        press(&mut app, key(KeyCode::Enter));
        assert!(app.detail.open);
        assert_eq!(app.selected_project_pr().unwrap().id, "P1");
    }

    /// #288: `v` switches the list between repo and Status groups.
    #[tokio::test]
    async fn v_toggles_the_board_in_the_list() {
        let mut app = crate::tui::app::board_test_app();
        assert!(app.board_active());
        press(&mut app, key(KeyCode::Char('v')));
        assert!(!app.board_active());
        assert!(matches!(app.rows[0], Row::RepoHeader { .. }));
        press(&mut app, key(KeyCode::Char('v')));
        assert!(matches!(app.rows[0], Row::StatusHeader { .. }));
    }

    /// #288: a Status header has no workflows view, so `Enter` folds it, like
    /// `Space`; `n` and `O` name no repo.
    #[tokio::test]
    async fn keys_on_a_status_header() {
        let mut app = crate::tui::app::board_test_app();
        app.selected = 0; // H Backlog
        press(&mut app, key(KeyCode::Enter));
        assert!(app.collapsed_statuses.contains("Backlog"));
        assert!(!app.detail.open, "no workflows view");
        press(&mut app, key(KeyCode::Char(' ')));
        assert!(app.collapsed_statuses.is_empty());

        for code in [KeyCode::Char('n'), KeyCode::Char('O')] {
            app.status = None;
            press(&mut app, key(code));
            assert_eq!(app.status.as_deref(), Some(NO_REPO_HERE), "{code:?}");
            assert!(app.issue_form.is_none());
        }

        // `←` on an issue goes to its Status header; `→` back to the first.
        app.selected = 2; // api#2 under Backlog
        press(&mut app, key(KeyCode::Left));
        assert!(app.selected_is_status_header());
        press(&mut app, key(KeyCode::Right));
        assert_eq!(app.selected, 1);
    }

    /// #234: Space on a stub acts on the tree node, never the repo group.
    #[tokio::test]
    async fn space_on_a_stub_never_folds_the_repo_group() {
        let mut app = stub_app();
        press(&mut app, key(KeyCode::Char(' ')));
        assert!(app.collapsed.is_empty(), "the repo group stayed open");
    }

    /// #273: `Enter` on a repo header opens the workflows pane and never folds.
    #[tokio::test]
    async fn enter_on_a_repo_header_opens_workflows_and_space_folds() {
        let (mut app, _) = app_with_issue(&[]);
        app.runs.supported = true;
        app.selected = 0;
        assert!(app.selected_is_repo_header());
        press(&mut app, key(KeyCode::Enter));
        assert!(app.detail.open, "the pane opened");
        assert_eq!(app.focus, Focus::Detail);
        assert!(app.collapsed.is_empty(), "Enter did not fold the group");
        assert!(app.repo_view_showing());

        // Already open, list focused: Enter focuses it, still no fold.
        app.focus = Focus::List;
        press(&mut app, key(KeyCode::Enter));
        assert!(app.detail.open);
        assert_eq!(app.focus, Focus::Detail);
        assert!(app.collapsed.is_empty());

        // Space is the fold key.
        app.focus = Focus::List;
        press(&mut app, key(KeyCode::Char(' ')));
        assert_eq!(app.collapsed.len(), 1, "Space folded the group");
    }

    #[tokio::test]
    async fn enter_on_a_header_without_ci_says_so_and_does_not_fold() {
        let (mut app, _) = app_with_issue(&[]);
        app.runs.supported = false;
        app.selected = 0;
        press(&mut app, key(KeyCode::Enter));
        assert!(!app.detail.open);
        assert!(app.collapsed.is_empty());
        assert_eq!(
            app.status.as_deref(),
            Some("workflow runs not supported by this provider")
        );
    }

    #[tokio::test]
    async fn enter_on_an_issue_still_opens_the_issue_pane() {
        let (mut app, _) = app_with_issue(&[]);
        app.runs.supported = true;
        app.selected = 1;
        assert!(!app.selected_is_header());
        press(&mut app, key(KeyCode::Enter));
        assert!(app.detail.open);
        assert!(!app.repo_view_showing(), "the issue, not the workflows");
    }

    #[tokio::test]
    async fn r_on_an_issue_refreshes_that_issue() {
        let (mut app, _) = app_with_issue(&[]);
        press(&mut app, key(KeyCode::Char('r')));
        assert!(app.loading);
        assert_eq!(app.status.as_deref(), Some("refreshing #1…"));
    }

    #[tokio::test]
    async fn r_on_a_repo_header_refreshes_that_repo() {
        let (mut app, _) = app_with_issue(&[]);
        app.selected = 0;
        press(&mut app, key(KeyCode::Char('r')));
        assert!(app.loading);
        assert_eq!(app.status.as_deref(), Some("refreshing repo r…"));
    }

    #[tokio::test]
    async fn ctrl_r_refreshes_the_org_unless_a_repo_is_named_exactly() {
        let (mut app, _) = app_with_issue(&[]);
        press(&mut app, ctrl_r());
        assert_eq!(app.status.as_deref(), Some("refreshing org…"));

        app.loading = false;
        app.filters.repo = "R".into();
        press(&mut app, ctrl_r());
        assert_eq!(app.status.as_deref(), Some("refreshing repo r…"));
    }

    #[tokio::test]
    async fn no_refresh_starts_while_one_is_running() {
        let (mut app, _) = app_with_issue(&[]);
        app.loading = true;
        press(&mut app, key(KeyCode::Char('r')));
        assert_eq!(app.status.as_deref(), Some("a refresh is already running"));
        press(&mut app, ctrl_r());
        assert_eq!(app.status.as_deref(), Some("a refresh is already running"));
    }
}
