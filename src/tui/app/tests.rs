//! Tests for the application state machine.
//!
//! These stay together rather than following each item into its submodule:
//! nearly all of them drive a whole `App` through the shared `two_repo_app`
//! and `app_with` fixtures, so they exercise the state machine as a unit
//! rather than any one module's functions.

use super::*;
use crate::provider::types::{PrSummary, RepoIssues};
use chrono::TimeZone;

fn issue(number: u64, title: &str, state: IssueState) -> Issue {
    Issue {
        title: title.into(),
        state,
        url: format!("https://github.com/o/r/issues/{number}"),
        author: "pgmac".into(),
        // Local noon, so the local day (what filters compare) is the same on
        // every host timezone.
        created_at: chrono::Local
            .with_ymd_and_hms(2026, 6, number as u32 % 28 + 1, 12, 0, 0)
            .unwrap()
            .with_timezone(&Utc),
        updated_at: chrono::Local
            .with_ymd_and_hms(2026, 7, number as u32 % 28 + 1, 12, 0, 0)
            .unwrap()
            .with_timezone(&Utc),
        ..Issue::fixture(&format!("I_{number}"), number)
    }
}

fn app_with(repos: Vec<RepoIssues>) -> App {
    let mut app = App::new(
        "org".into(),
        None,
        false,
        false,
        "{owner}/{repo}#{number}".into(),
    );
    app.set_data(repos);
    app
}

fn two_repo_app() -> App {
    app_with(vec![
        RepoIssues {
            repo: "alpha".into(),
            repo_url: "u".into(),
            issues: vec![
                issue(1, "first bug", IssueState::Open),
                issue(2, "feature idea", IssueState::Open),
            ],
        },
        RepoIssues {
            repo: "beta".into(),
            repo_url: "u".into(),
            issues: vec![issue(3, "docs fix", IssueState::Open)],
        },
    ])
}

#[test]
fn rows_group_by_repo_with_headers() {
    let app = two_repo_app();
    assert_eq!(app.rows.len(), 5); // 2 headers + 3 issues
    assert!(matches!(app.rows[0], Row::RepoHeader { repo_idx: 0 }));
    assert!(matches!(app.rows[3], Row::RepoHeader { repo_idx: 1 }));
}

#[test]
fn collapse_hides_issue_rows_but_keeps_header() {
    let mut app = two_repo_app();
    app.selected = 0; // alpha header
    app.toggle_collapse();
    assert_eq!(app.rows.len(), 3); // alpha header + beta header + beta issue
    app.toggle_collapse();
    assert_eq!(app.rows.len(), 5);
}

#[test]
fn jump_to_number_selects_matching_issue() {
    let mut app = two_repo_app();
    app.selected = 0;
    assert!(app.jump_to_number(3));
    assert_eq!(app.selected_issue().map(|i| i.number), Some(3));
    // Filters untouched — the list still holds every issue.
    assert!(!app.filters.is_active());
}

#[test]
fn jump_to_number_expands_collapsed_group() {
    let mut app = two_repo_app();
    // Collapse beta (holds #3), then jump into it.
    app.collapsed.insert("beta".into());
    app.rebuild_rows();
    app.selected = 0; // sit on the alpha side
    assert!(app.jump_to_number(3));
    assert_eq!(app.selected_issue().map(|i| i.number), Some(3));
    assert!(!app.collapsed.contains("beta"));
}

#[test]
fn jump_to_number_absent_returns_false() {
    let mut app = two_repo_app();
    app.selected = 2;
    let before = app.selected;
    assert!(!app.jump_to_number(999));
    assert_eq!(app.selected, before);
    assert_eq!(app.status.as_deref(), Some("no issue #999 loaded"));
}

#[test]
fn jump_to_number_prefers_current_repo_on_collision() {
    // Both repos own an issue numbered 7.
    let mut app = app_with(vec![
        RepoIssues {
            repo: "alpha".into(),
            repo_url: "u".into(),
            issues: vec![issue(7, "alpha seven", IssueState::Open)],
        },
        RepoIssues {
            repo: "beta".into(),
            repo_url: "u".into(),
            issues: vec![issue(7, "beta seven", IssueState::Open)],
        },
    ]);
    // Selection sits on the beta group → beta's #7 should win.
    let beta_header = app
        .rows
        .iter()
        .position(|r| matches!(r, Row::RepoHeader { repo_idx: 1 }))
        .unwrap();
    app.selected = beta_header;
    assert!(app.jump_to_number(7));
    assert_eq!(
        app.selected_repo().map(|r| r.repo.clone()),
        Some("beta".into())
    );
    assert_eq!(
        app.selected_issue().map(|i| i.title.clone()),
        Some("beta seven".into())
    );
}

/// #129: following `o/r#7` must land in *that* repo. `jump_to_number` would
/// have preferred the group the selection already sits in, which is the wrong
/// answer when the reference named the other one.
#[test]
fn jump_to_ref_stays_in_the_named_repo_against_the_current_one() {
    let mut app = app_with(vec![
        RepoIssues {
            repo: "alpha".into(),
            repo_url: "u".into(),
            issues: vec![issue(7, "alpha seven", IssueState::Open)],
        },
        RepoIssues {
            repo: "beta".into(),
            repo_url: "u".into(),
            issues: vec![issue(7, "beta seven", IssueState::Open)],
        },
    ]);
    let beta_header = app
        .rows
        .iter()
        .position(|r| matches!(r, Row::RepoHeader { repo_idx: 1 }))
        .unwrap();
    app.selected = beta_header;

    assert!(app.jump_to_ref(Some("alpha"), 7));
    assert_eq!(
        app.selected_issue().map(|i| i.title.clone()),
        Some("alpha seven".into()),
        "the reference named alpha, so beta's #7 must not win"
    );
}

/// The browser fallback depends on this returning false quietly — a status
/// message here would overwrite the "opened …" one the caller sets.
#[test]
fn jump_to_ref_is_silent_when_the_named_repo_is_not_loaded() {
    let mut app = two_repo_app();
    app.selected = 1;
    let before = app.selected;
    app.status = None;

    assert!(!app.jump_to_ref(Some("gamma"), 1));
    assert_eq!(app.selected, before);
    assert_eq!(
        app.status, None,
        "the caller owns the message, not the jump"
    );
}

#[test]
fn jump_to_number_reveals_filtered_out_issue() {
    let mut app = app_with(vec![RepoIssues {
        repo: "alpha".into(),
        repo_url: "u".into(),
        issues: vec![
            issue(1, "open one", IssueState::Open),
            issue(2, "closed two", IssueState::Closed),
        ],
    }]);
    // State filter Open hides the closed issue; a text filter hides it too.
    app.state_filter = StateFilter::Open;
    app.filters.text = "one".into();
    app.rebuild_rows();
    assert!(app.jump_to_number(2));
    // Reveal widened the view: filters cleared and state relaxed to All.
    assert!(!app.filters.is_active());
    assert_eq!(app.state_filter, StateFilter::All);
    assert_eq!(app.selected_issue().map(|i| i.number), Some(2));
}

#[test]
fn default_collapsed_starts_all_groups_folded() {
    let mut app = App::new(
        "org".into(),
        None,
        false,
        true,
        "{owner}/{repo}#{number}".into(),
    );
    app.set_data(vec![
        RepoIssues {
            repo: "alpha".into(),
            repo_url: "u".into(),
            issues: vec![issue(1, "a", IssueState::Open)],
        },
        RepoIssues {
            repo: "beta".into(),
            repo_url: "u".into(),
            issues: vec![issue(2, "b", IssueState::Open)],
        },
    ]);
    assert_eq!(app.rows.len(), 2); // headers only
    assert_eq!(app.visible_issue_count(), 0);
}

#[test]
fn default_collapsed_preserves_manual_expand_across_reload() {
    let repos = || {
        vec![
            RepoIssues {
                repo: "alpha".into(),
                repo_url: "u".into(),
                issues: vec![issue(1, "a", IssueState::Open)],
            },
            RepoIssues {
                repo: "beta".into(),
                repo_url: "u".into(),
                issues: vec![issue(2, "b", IssueState::Open)],
            },
        ]
    };
    let mut app = App::new(
        "org".into(),
        None,
        false,
        true,
        "{owner}/{repo}#{number}".into(),
    );
    app.set_data(repos());
    assert_eq!(app.visible_issue_count(), 0);

    app.selected = 0;
    app.toggle_collapse(); // user expands alpha
    assert_eq!(app.visible_issue_count(), 1);

    app.set_data(repos()); // reload must not re-collapse it
    assert_eq!(app.visible_issue_count(), 1);
}

#[test]
fn default_collapsed_applies_to_new_repo_on_reload() {
    let alpha = RepoIssues {
        repo: "alpha".into(),
        repo_url: "u".into(),
        issues: vec![issue(1, "a", IssueState::Open)],
    };
    let beta = RepoIssues {
        repo: "beta".into(),
        repo_url: "u".into(),
        issues: vec![issue(2, "b", IssueState::Open)],
    };
    let mut app = App::new(
        "org".into(),
        None,
        false,
        true,
        "{owner}/{repo}#{number}".into(),
    );
    app.set_data(vec![alpha.clone()]);
    assert!(!app.collapsed.contains("alpha")); // single group auto-expands

    app.set_data(vec![alpha, beta]); // beta appears for the first time
    assert!(!app.collapsed.contains("alpha"));
    assert!(app.collapsed.contains("beta"));
    assert_eq!(app.visible_issue_count(), 1);
}

#[test]
fn default_collapsed_single_repo_starts_expanded() {
    let mut app = App::new(
        "org".into(),
        None,
        false,
        true,
        "{owner}/{repo}#{number}".into(),
    );
    app.set_data(vec![RepoIssues {
        repo: "solo".into(),
        repo_url: "u".into(),
        issues: vec![issue(1, "a", IssueState::Open)],
    }]);
    assert!(!app.collapsed.contains("solo"));
    assert_eq!(app.visible_issue_count(), 1);
}

#[test]
fn default_collapsed_expands_only_repo_matching_initial_filter() {
    let mut app = App::new(
        "org".into(),
        Some("beta".into()),
        false,
        true,
        "{owner}/{repo}#{number}".into(),
    );
    app.set_data(vec![
        RepoIssues {
            repo: "alpha".into(),
            repo_url: "u".into(),
            issues: vec![issue(1, "a", IssueState::Open)],
        },
        RepoIssues {
            repo: "beta".into(),
            repo_url: "u".into(),
            issues: vec![issue(2, "b", IssueState::Open)],
        },
    ]);
    // beta is the single visible group → expanded; alpha still defaults
    // collapsed and shows once the filter is cleared.
    assert!(!app.collapsed.contains("beta"));
    assert!(app.collapsed.contains("alpha"));
    assert_eq!(app.visible_issue_count(), 1);

    app.filters.clear();
    app.rebuild_rows();
    assert_eq!(app.visible_issue_count(), 1); // beta open, alpha folded
    assert_eq!(app.rows.len(), 3); // two headers + beta's issue
}

#[test]
fn manual_collapse_of_single_repo_survives_reload() {
    let repos = || {
        vec![RepoIssues {
            repo: "solo".into(),
            repo_url: "u".into(),
            issues: vec![issue(1, "a", IssueState::Open)],
        }]
    };
    let mut app = App::new(
        "org".into(),
        None,
        false,
        true,
        "{owner}/{repo}#{number}".into(),
    );
    app.set_data(repos());
    assert_eq!(app.visible_issue_count(), 1); // auto-expanded

    app.selected = 0;
    app.toggle_collapse(); // user folds it
    assert_eq!(app.visible_issue_count(), 0);

    app.set_data(repos()); // reload must not force it back open
    assert_eq!(app.visible_issue_count(), 0);
}

#[test]
fn without_default_collapsed_groups_start_expanded() {
    let app = two_repo_app(); // uses default_collapsed = false
    assert_eq!(app.visible_issue_count(), 3);
}

#[test]
fn filtering_to_single_repo_expands_it() {
    let mut app = two_repo_app();
    app.set_all_collapsed(true);
    assert_eq!(app.visible_issue_count(), 0);

    // Repo filter leaving one visible group expands it.
    app.apply_filter_input(InputKind::FilterField(FilterField::Repo), "beta");
    assert_eq!(app.visible_issue_count(), 1);
    assert!(!app.collapsed.contains("beta"));

    // Text search narrowing to one group expands too.
    app.set_all_collapsed(true);
    app.apply_filter_input(InputKind::FilterField(FilterField::Repo), "");
    app.apply_filter_input(InputKind::FilterField(FilterField::Text), "docs");
    assert_eq!(app.visible_issue_count(), 1); // beta's "docs fix"
}

#[test]
fn filtering_to_multiple_repos_keeps_them_folded() {
    let mut app = two_repo_app();
    app.set_all_collapsed(true);
    // "a" substring-matches both alpha and beta — no auto-expand.
    app.apply_filter_input(InputKind::FilterField(FilterField::Repo), "a");
    assert_eq!(app.visible_issue_count(), 0);
    assert_eq!(app.rows.len(), 2); // two folded headers
}

#[test]
fn manual_collapse_sticks_until_filters_change_again() {
    let mut app = two_repo_app();
    app.set_all_collapsed(true);
    app.apply_filter_input(InputKind::FilterField(FilterField::Repo), "beta");
    assert_eq!(app.visible_issue_count(), 1); // auto-expanded

    app.selected = 0;
    app.toggle_collapse(); // user folds it — must stay folded
    assert_eq!(app.visible_issue_count(), 0);

    app.apply_filter_input(InputKind::FilterField(FilterField::Text), "docs"); // filters change
    assert_eq!(app.visible_issue_count(), 1); // re-expanded
}

#[test]
fn detail_pane_open_close_and_focus_cycle() {
    let mut app = two_repo_app();
    assert!(!app.detail.open);
    app.cycle_focus(); // split closed → no-op
    assert_eq!(app.focus, Focus::List);

    app.open_detail();
    assert!(app.detail.open);
    assert_eq!(app.focus, Focus::Detail);

    app.cycle_focus();
    assert_eq!(app.focus, Focus::List);
    app.cycle_focus();
    assert_eq!(app.focus, Focus::Detail);

    app.close_detail();
    assert!(!app.detail.open);
    assert_eq!(app.focus, Focus::List);
}

#[test]
fn switch_org_closes_detail_pane() {
    let mut app = two_repo_app();
    app.open_detail();
    app.switch_org("other".into());
    assert!(!app.detail.open);
    assert_eq!(app.focus, Focus::List);
}

#[test]
fn filtered_issue_count_includes_collapsed_groups() {
    let mut app = two_repo_app(); // 3 issues across alpha + beta
    app.set_all_collapsed(true);
    assert_eq!(app.visible_issue_count(), 0);
    assert_eq!(app.filtered_issue_count(), 3);

    app.filters.repo = "beta".into();
    app.rebuild_rows();
    assert_eq!(app.filtered_issue_count(), 1);

    app.filters.clear();
    app.filters.text = "bug".into();
    app.rebuild_rows();
    assert_eq!(app.filtered_issue_count(), 1);
}

#[test]
fn collapse_all_and_expand_all() {
    let mut app = two_repo_app();
    app.set_all_collapsed(true);
    assert_eq!(app.rows.len(), 2);
    app.set_all_collapsed(false);
    assert_eq!(app.rows.len(), 5);
}

#[test]
fn text_filter_matches_title_and_number() {
    let mut app = two_repo_app();
    app.filters.text = "bug".into();
    app.rebuild_rows();
    assert_eq!(app.visible_issue_count(), 1);

    app.filters.text = "#3".into();
    app.rebuild_rows();
    assert_eq!(app.visible_issue_count(), 1);
    assert_eq!(app.rows.len(), 2); // beta header + issue 3
}

#[test]
fn repo_filter_is_exact_when_text_names_a_repo() {
    let mut app = app_with(vec![
        RepoIssues {
            repo: "api".into(),
            repo_url: "u".into(),
            issues: vec![issue(1, "a", IssueState::Open)],
        },
        RepoIssues {
            repo: "api-gateway".into(),
            repo_url: "u".into(),
            issues: vec![issue(2, "b", IssueState::Open)],
        },
    ]);
    app.filters.repo = "api".into();
    app.rebuild_rows();
    assert_eq!(app.visible_issue_count(), 1);
    assert!(matches!(app.rows[0], Row::RepoHeader { repo_idx: 0 }));

    // Case-insensitive exact match still wins over substring.
    app.filters.repo = "API".into();
    app.rebuild_rows();
    assert_eq!(app.visible_issue_count(), 1);

    // No exact match → substring behavior matches both.
    app.filters.repo = "ap".into();
    app.rebuild_rows();
    assert_eq!(app.visible_issue_count(), 2);
}

#[test]
fn initial_repo_filter_applies_on_first_load() {
    let mut app = App::new(
        "org".into(),
        Some("beta".into()),
        false,
        false,
        "{owner}/{repo}#{number}".into(),
    );
    app.set_data(vec![
        RepoIssues {
            repo: "alpha".into(),
            repo_url: "u".into(),
            issues: vec![issue(1, "a", IssueState::Open)],
        },
        RepoIssues {
            repo: "beta".into(),
            repo_url: "u".into(),
            issues: vec![issue(2, "b", IssueState::Open)],
        },
    ]);
    assert!(app.filters.is_active());
    assert_eq!(app.visible_issue_count(), 1);
    assert!(matches!(app.rows[0], Row::RepoHeader { repo_idx: 1 }));

    app.filters.clear();
    app.rebuild_rows();
    assert_eq!(app.visible_issue_count(), 2);
}

#[test]
fn switch_org_resets_view_state() {
    let mut app = two_repo_app();
    app.filters.repo = "alpha".into();
    app.collapsed.insert("beta".into());
    app.state_filter = StateFilter::All;
    app.selected = 2;
    app.rebuild_rows();

    app.switch_org("other".into());
    assert_eq!(app.org, "other");
    assert!(app.repos.is_empty());
    assert!(app.rows.is_empty());
    assert!(app.collapsed.is_empty());
    assert!(app.seen_repos.is_empty());
    assert!(!app.filters.is_active());
    assert_eq!(app.state_filter, StateFilter::Open);
    assert_eq!(app.selected, 0);
    assert!(app.loading);
}

#[test]
fn repo_filter_hides_whole_group() {
    let mut app = two_repo_app();
    app.filters.repo = "alph".into();
    app.rebuild_rows();
    assert_eq!(app.rows.len(), 3);
    assert!(matches!(app.rows[0], Row::RepoHeader { repo_idx: 0 }));
}

#[test]
fn state_filter_cycles_and_filters() {
    let mut app = app_with(vec![RepoIssues {
        repo: "r".into(),
        repo_url: "u".into(),
        issues: vec![
            issue(1, "open one", IssueState::Open),
            issue(2, "closed one", IssueState::Closed),
        ],
    }]);
    assert_eq!(app.visible_issue_count(), 1);
    app.state_filter = app.state_filter.next(); // closed
    app.rebuild_rows();
    assert_eq!(app.visible_issue_count(), 1);
    app.state_filter = app.state_filter.next(); // all
    app.rebuild_rows();
    assert_eq!(app.visible_issue_count(), 2);
}

#[test]
fn assignee_and_author_filters() {
    let mut a = issue(1, "a", IssueState::Open);
    a.assignees = vec!["pgmac".into()];
    let mut b = issue(2, "b", IssueState::Open);
    b.author = "someone".into();
    let mut app = app_with(vec![RepoIssues {
        repo: "r".into(),
        repo_url: "u".into(),
        issues: vec![a, b],
    }]);

    app.filters.assignee = "PGMAC".into(); // case-insensitive
    app.rebuild_rows();
    assert_eq!(app.visible_issue_count(), 1);

    app.filters.clear();
    app.filters.author = "someone".into();
    app.rebuild_rows();
    assert_eq!(app.visible_issue_count(), 1);
}

#[test]
fn date_filters_bound_created() {
    let mut app = two_repo_app(); // created 2026-06-02, 06-03, 06-04
    app.filters.created_after = parse_date("2026-06-03");
    app.rebuild_rows();
    assert_eq!(app.visible_issue_count(), 2);
    app.filters.created_before = parse_date("2026-06-03");
    app.rebuild_rows();
    assert_eq!(app.visible_issue_count(), 1);
}

#[test]
fn closed_date_filter_excludes_never_closed() {
    let mut app = two_repo_app();
    app.filters.closed_after = parse_date("2020-01-01");
    app.rebuild_rows();
    assert_eq!(app.visible_issue_count(), 0);
}

#[test]
fn sort_by_created_ascending_and_descending() {
    let mut issues = vec![
        issue(3, "c", IssueState::Open),
        issue(1, "a", IssueState::Open),
        issue(2, "b", IssueState::Open),
    ];
    sort_issues(&mut issues, SortKey::Created, false);
    assert_eq!(
        issues.iter().map(|i| i.number).collect::<Vec<_>>(),
        vec![1, 2, 3]
    );
    sort_issues(&mut issues, SortKey::Created, true);
    assert_eq!(
        issues.iter().map(|i| i.number).collect::<Vec<_>>(),
        vec![3, 2, 1]
    );
}

fn priority_issue(number: u64, priority: Option<&str>) -> Issue {
    let mut i = issue(number, "t", IssueState::Open);
    if let Some(p) = priority {
        i.labels = vec![crate::provider::types::Label {
            name: format!("priority:{p}"),
            color: String::new(),
            ..Default::default()
        }];
    }
    i
}

#[test]
fn sort_by_priority_descending_and_ascending() {
    let mut issues = vec![
        priority_issue(1, Some("low")),
        priority_issue(2, Some("urgent")),
        priority_issue(3, Some("medium")),
        priority_issue(4, Some("high")),
        priority_issue(5, None),
    ];
    sort_issues(&mut issues, SortKey::Priority, true);
    assert_eq!(
        issues.iter().map(|i| i.number).collect::<Vec<_>>(),
        vec![2, 4, 3, 1, 5]
    );
    sort_issues(&mut issues, SortKey::Priority, false);
    assert_eq!(
        issues.iter().map(|i| i.number).collect::<Vec<_>>(),
        vec![5, 1, 3, 4, 2]
    );
}

#[test]
fn sort_by_priority_unknown_value_ranks_with_unsorted() {
    let mut issues = vec![
        priority_issue(1, Some("P1")),
        priority_issue(2, Some("low")),
    ];
    sort_issues(&mut issues, SortKey::Priority, true);
    assert_eq!(
        issues.iter().map(|i| i.number).collect::<Vec<_>>(),
        vec![2, 1]
    );
}

/// The bug that motivated rank inference: a repo labelling priority `P0`/`P1`/
/// `P2` has no `priority:*` label at all, so every issue ranked 0 and the
/// priority sort silently did nothing. With ranks stamped on, it orders.
#[test]
fn sort_by_priority_orders_an_inferred_label_convention() {
    let ranked = |number, label: &str, rank| {
        let mut i = issue(number, "t", IssueState::Open);
        i.labels = vec![crate::provider::types::Label {
            name: label.into(),
            rank,
            ..Default::default()
        }];
        i
    };
    let mut issues = vec![
        ranked(1, "P2", Some(2)),
        ranked(2, "chore", None),
        ranked(3, "P0", Some(4)),
        ranked(4, "P1", Some(3)),
    ];
    sort_issues(&mut issues, SortKey::Priority, true);
    assert_eq!(
        issues.iter().map(|i| i.number).collect::<Vec<_>>(),
        vec![3, 4, 1, 2]
    );
}

#[test]
fn priority_ties_break_by_updated_desc_in_both_directions() {
    // updated_at grows with the issue number in the test helper.
    let mut issues = vec![
        priority_issue(1, Some("high")),
        priority_issue(3, Some("high")),
        priority_issue(2, Some("high")),
    ];
    sort_issues(&mut issues, SortKey::Priority, true);
    assert_eq!(
        issues.iter().map(|i| i.number).collect::<Vec<_>>(),
        vec![3, 2, 1]
    );
    sort_issues(&mut issues, SortKey::Priority, false);
    assert_eq!(
        issues.iter().map(|i| i.number).collect::<Vec<_>>(),
        vec![3, 2, 1]
    );
}

#[test]
fn sort_key_cycle_covers_all_keys_and_wraps() {
    let mut key = SortKey::Updated;
    let mut seen = vec![key];
    loop {
        key = key.next();
        if key == SortKey::Updated {
            break;
        }
        seen.push(key);
    }
    assert_eq!(seen.len(), 7);
    assert!(seen.contains(&SortKey::Priority));
}

#[test]
fn sort_by_author() {
    let mut a = issue(1, "a", IssueState::Open);
    a.author = "zed".into();
    let mut b = issue(2, "b", IssueState::Open);
    b.author = "amy".into();
    let mut issues = vec![a, b];
    sort_issues(&mut issues, SortKey::Author, false);
    assert_eq!(issues[0].author, "amy");
}

#[test]
fn selection_clamps_after_filter_shrinks_rows() {
    let mut app = two_repo_app();
    app.selected = 4;
    app.filters.text = "docs".into();
    app.rebuild_rows();
    assert!(app.selected < app.rows.len());
}

#[test]
fn selected_issue_none_on_header() {
    let mut app = two_repo_app();
    app.selected = 0;
    assert!(app.selected_issue().is_none());
    app.selected = 1;
    assert_eq!(app.selected_issue().unwrap().number, 2); // sorted updated desc
}

#[test]
fn selected_short_ref_none_on_header() {
    let mut app = two_repo_app();
    app.selected = 0;
    assert!(app.selected_short_ref().is_none());
}

#[test]
fn selected_short_ref_default_format() {
    let mut app = two_repo_app();
    app.selected = 1; // "alpha" issue #2
    assert_eq!(app.selected_short_ref().unwrap(), "org/alpha#2");
}

#[test]
fn selected_short_ref_custom_format() {
    let mut app = two_repo_app();
    app.selected = 1;
    app.copy_format = "{repo}#{number} ({owner})".into();
    assert_eq!(app.selected_short_ref().unwrap(), "alpha#2 (org)");
}

#[test]
fn filter_input_round_trip() {
    let mut app = two_repo_app();
    app.apply_filter_input(InputKind::FilterField(FilterField::Priority), "2026-06-03");
    assert_eq!(
        app.current_filter_value(FilterField::Priority),
        "2026-06-03"
    );
    app.apply_filter_input(InputKind::FilterField(FilterField::Priority), "");
    assert_eq!(app.current_filter_value(FilterField::Priority), "");
}

#[test]
fn filter_input_priority_parses_comma_list() {
    let mut app = two_repo_app();
    app.apply_filter_input(
        InputKind::FilterField(FilterField::Priority),
        "high, urgent, ,",
    );
    assert_eq!(app.filters.priority.include, vec!["high", "urgent"]);
    assert_eq!(
        app.current_filter_value(FilterField::Priority),
        "high, urgent"
    );
}

#[test]
fn apply_multi_filter_sets_and_clears() {
    let mut app = two_repo_app();
    app.apply_multi_filter(
        FilterField::Status,
        vec!["blocked".into(), "in-progress".into()],
    );
    assert_eq!(app.filters.status.include, vec!["blocked", "in-progress"]);
    assert!(app.filters.is_active());
    app.apply_multi_filter(FilterField::Status, Vec::new());
    assert!(app.filters.status.is_empty());
    assert!(!app.filters.is_active());
}

#[test]
fn input_scroll_skip_keeps_cursor_in_window() {
    // Cursor within the first window: no scroll.
    assert_eq!(input_scroll_skip(0, 10), 0);
    assert_eq!(input_scroll_skip(9, 10), 0);
    // Cursor past the window: skip advances to keep it on the last column.
    assert_eq!(input_scroll_skip(10, 10), 1);
    assert_eq!(input_scroll_skip(25, 10), 16);
    // Zero width is treated as one column wide.
    assert_eq!(input_scroll_skip(5, 0), 5);
}

#[test]
fn input_state_edits_utf8_safely() {
    let mut input = InputState::default();
    input.start("héllo");
    input.left();
    input.backspace(); // remove second 'l'
    assert_eq!(input.buffer, "hélo");
    input.insert('x'); // cursor sits before the final 'o'
    assert_eq!(input.buffer, "hélxo");
}

fn input(text: &str, cursor: usize) -> InputState {
    InputState {
        buffer: text.to_string(),
        cursor,
    }
}

#[test]
fn word_motion_is_whitespace_delimited() {
    let mut i = input("foo-bar  baz héllo", 18);
    i.word_left();
    assert_eq!(i.cursor, 13); // start of "héllo"
    i.word_left();
    assert_eq!(i.cursor, 9); // start of "baz"
    i.word_left();
    assert_eq!(i.cursor, 0); // "foo-bar" is one word
    i.word_right();
    assert_eq!(i.cursor, 7); // end of "foo-bar"
    i.word_right();
    assert_eq!(i.cursor, 12); // end of "baz"
}

#[test]
fn delete_word_back_removes_word_and_gap() {
    let mut i = input("one two  three", 14);
    i.delete_word_back();
    assert_eq!(i.buffer, "one two  ");
    assert_eq!(i.cursor, 9);
    i.delete_word_back();
    assert_eq!(i.buffer, "one ");
    i.delete_word_back();
    assert_eq!(i.buffer, "");
    i.delete_word_back(); // no-op at start
    assert_eq!(i.buffer, "");
}

#[test]
fn kill_to_start_and_end() {
    let mut i = input("héllo world", 6);
    i.kill_to_end();
    assert_eq!(i.buffer, "héllo ");
    assert_eq!(i.cursor, 6);
    i.cursor = 3;
    i.kill_to_start();
    assert_eq!(i.buffer, "lo ");
    assert_eq!(i.cursor, 0);
}

#[test]
fn delete_char_under_cursor() {
    let mut i = input("héllo", 1);
    i.delete_char();
    assert_eq!(i.buffer, "hllo");
    assert_eq!(i.cursor, 1);
    i.end();
    i.delete_char(); // no-op at end
    assert_eq!(i.buffer, "hllo");
}

#[test]
fn home_and_end() {
    let mut i = input("abc", 1);
    i.home();
    assert_eq!(i.cursor, 0);
    i.end();
    assert_eq!(i.cursor, 3);
}

#[test]
fn body_delete_char_merges_next_line_at_eol() {
    let mut b = BodyEditor::default();
    for c in "ab".chars() {
        b.insert(c);
    }
    b.newline();
    for c in "cd".chars() {
        b.insert(c);
    }
    b.line = 0;
    b.lines[0].end();
    b.delete_char();
    assert_eq!(b.text(), "abcd");
    assert_eq!(b.lines.len(), 1);
}

#[test]
fn wrap_lines_breaks_at_word_boundary() {
    let lines = vec![input("aaa bbb ccc", 0)];
    let rows = wrap_lines(&lines, 5);
    // "aaa bbb ccc" at width 5 → "aaa " / "bbb " / "ccc"
    assert_eq!(
        rows,
        vec![
            VisualRow {
                line: 0,
                start: 0,
                end: 4
            },
            VisualRow {
                line: 0,
                start: 4,
                end: 8
            },
            VisualRow {
                line: 0,
                start: 8,
                end: 11
            },
        ]
    );
}

#[test]
fn wrap_lines_hard_breaks_long_words_and_keeps_empty_lines() {
    let lines = vec![input("abcdefghij", 0), input("", 0)];
    let rows = wrap_lines(&lines, 4);
    assert_eq!(rows.len(), 4); // 3 hard-broken rows + 1 empty row
    assert_eq!(
        rows[0],
        VisualRow {
            line: 0,
            start: 0,
            end: 4
        }
    );
    assert_eq!(
        rows[2],
        VisualRow {
            line: 0,
            start: 8,
            end: 10
        }
    );
    assert_eq!(
        rows[3],
        VisualRow {
            line: 1,
            start: 0,
            end: 0
        }
    );
}

#[test]
fn wrap_lines_exact_width_does_not_split() {
    let lines = vec![input("abcd", 0)];
    assert_eq!(wrap_lines(&lines, 4).len(), 1);
}

#[test]
fn cursor_row_maps_wrap_boundary_to_next_row() {
    let lines = vec![input("aaa bbb", 0)];
    let rows = wrap_lines(&lines, 5); // rows: "aaa " / "bbb"
    assert_eq!(rows.len(), 2);
    assert_eq!(cursor_row(&rows, 0, 2), (0, 2));
    // Cursor at the boundary char index 4 belongs to the second row.
    assert_eq!(cursor_row(&rows, 0, 4), (1, 0));
    // End of the line stays on its final row.
    assert_eq!(cursor_row(&rows, 0, 7), (1, 3));
}

#[test]
fn visual_up_down_walk_wrapped_rows() {
    let mut b = BodyEditor::default();
    for c in "aaa bbb ccc".chars() {
        b.insert(c);
    }
    // width 5 → rows "aaa " / "bbb " / "ccc"; cursor at end (11) = row 2 col 3.
    b.up_visual(5);
    assert_eq!(b.lines[0].cursor, 7); // row 1 col 3 = char 4+3
    b.up_visual(5);
    assert_eq!(b.lines[0].cursor, 3); // row 0 col 3
    b.up_visual(5); // no-op on first row
    assert_eq!(b.lines[0].cursor, 3);
    b.down_visual(5);
    assert_eq!(b.lines[0].cursor, 7);
    b.down_visual(5);
    assert_eq!(b.lines[0].cursor, 11);
    b.down_visual(5); // no-op on last row
    assert_eq!(b.lines[0].cursor, 11);
}

#[test]
fn visual_down_crosses_logical_lines() {
    let mut b = BodyEditor::default();
    for c in "short".chars() {
        b.insert(c);
    }
    b.newline();
    for c in "aaaa bbbb".chars() {
        b.insert(c);
    }
    b.line = 0;
    b.lines[0].cursor = 5;
    b.down_visual(6); // into line 1's first row "aaaa "
    assert_eq!((b.line, b.lines[1].cursor), (1, 4)); // clamped to end-1 of non-final row
    b.down_visual(6); // into "bbbb"
    assert_eq!((b.line, b.lines[1].cursor), (1, 9));
}

fn repo_label(name: &str) -> RepoLabel {
    RepoLabel {
        id: format!("L_{name}"),
        name: name.into(),
    }
}

#[test]
fn priority_set_options_filters_sorts_and_prepends_clear() {
    let labels = vec![
        repo_label("bug"),
        repo_label("priority:urgent"),
        repo_label("priority:low"),
        repo_label("priority:aardvark"),
        repo_label("priority:high"),
        repo_label("status:blocked"),
    ];
    assert_eq!(
        priority_set_options(&labels),
        vec![
            "\u{2014}",
            "priority:low",
            "priority:high",
            "priority:urgent",
            "priority:aardvark",
        ]
    );
}

#[test]
fn priority_set_options_empty_repo_is_clear_only() {
    assert_eq!(priority_set_options(&[repo_label("bug")]), vec!["\u{2014}"]);
}

#[test]
fn priority_label_set_replaces_existing_priority() {
    let mut i = issue(1, "a", IssueState::Open);
    i.labels = vec![
        crate::provider::types::Label {
            name: "bug".into(),
            color: "".into(),
            ..Default::default()
        },
        crate::provider::types::Label {
            name: "Priority:Low".into(),
            color: "".into(),
            ..Default::default()
        },
    ];
    assert_eq!(
        priority_label_set(&i, Some("priority:high")),
        vec!["bug", "priority:high"]
    );
    // None clears the priority and keeps everything else.
    assert_eq!(priority_label_set(&i, None), vec!["bug"]);
}

#[test]
fn priority_label_set_adds_when_none_present() {
    let mut i = issue(1, "a", IssueState::Open);
    i.labels = vec![crate::provider::types::Label {
        name: "bug".into(),
        color: "".into(),
        ..Default::default()
    }];
    assert_eq!(
        priority_label_set(&i, Some("priority:urgent")),
        vec!["bug", "priority:urgent"]
    );
}

/// Filter values for `label_filter_matches` tests.
fn fv(vals: &[&str]) -> super::Picks {
    vals.iter()
        .map(|s| s.to_string())
        .collect::<Vec<_>>()
        .into()
}

#[test]
fn label_filter_matches_bare_value() {
    let mut issue = issue(1, "a", IssueState::Open);
    issue.labels = vec![crate::provider::types::Label {
        name: "priority:high".into(),
        color: "".into(),
        ..Default::default()
    }];
    assert!(super::label_filter_matches(
        &issue,
        Some("priority"),
        &fv(&["high"])
    ));
    assert!(super::label_filter_matches(
        &issue,
        Some("priority"),
        &fv(&["priority:high"])
    ));
    assert!(!super::label_filter_matches(
        &issue,
        Some("priority"),
        &fv(&["low"])
    ));
    assert!(super::label_filter_matches(
        &issue,
        Some("priority"),
        &fv(&[])
    ));
}

#[test]
fn label_filter_matches_any_of_several_values() {
    let mut issue = issue(4, "d", IssueState::Open);
    issue.labels = vec![crate::provider::types::Label {
        name: "priority:urgent".into(),
        color: "".into(),
        ..Default::default()
    }];
    assert!(super::label_filter_matches(
        &issue,
        Some("priority"),
        &fv(&["high", "urgent"])
    ));
    assert!(!super::label_filter_matches(
        &issue,
        Some("priority"),
        &fv(&["high", "medium"])
    ));
}

#[test]
fn label_filter_matches_status() {
    let mut issue = issue(2, "b", IssueState::Open);
    issue.labels = vec![crate::provider::types::Label {
        name: "status:needs-review".into(),
        color: "".into(),
        ..Default::default()
    }];
    assert!(super::label_filter_matches(
        &issue,
        Some("status"),
        &fv(&["needs-review"])
    ));
    assert!(super::label_filter_matches(
        &issue,
        Some("status"),
        &fv(&["status:needs-review"])
    ));
    assert!(!super::label_filter_matches(
        &issue,
        Some("status"),
        &fv(&["blocked"])
    ));
}

#[test]
fn label_filter_matches_is_case_insensitive() {
    let mut issue = issue(3, "c", IssueState::Open);
    issue.labels = vec![crate::provider::types::Label {
        name: "Priority:High".into(),
        color: "".into(),
        ..Default::default()
    }];
    assert!(super::label_filter_matches(
        &issue,
        Some("priority"),
        &fv(&["high"])
    ));
    assert!(super::label_filter_matches(
        &issue,
        Some("priority"),
        &fv(&["HIGH"])
    ));
}

/// The ticket's case (#285): hide `security`, keep the rest, and still be
/// able to ask for it.
#[test]
fn the_label_filter_includes_and_excludes_by_whole_name() {
    let labelled = |n, labels: &[&str]| Issue {
        labels: labels
            .iter()
            .map(|l| crate::provider::types::Label {
                name: l.to_string(),
                ..Default::default()
            })
            .collect(),
        ..issue(n, "a", IssueState::Open)
    };
    let mut app = App::new("org".into(), None, false, false, String::new());
    app.set_data(vec![RepoIssues {
        repo: "api".into(),
        repo_url: String::new(),
        issues: vec![
            labelled(1, &["Security", "bug"]),
            labelled(2, &["bug"]),
            labelled(3, &["area:security"]),
            labelled(4, &[]),
        ],
    }]);
    let shown = |app: &App| {
        let mut n: Vec<u64> = app
            .rows
            .iter()
            .filter_map(|r| app.row_issue(r).map(|i| i.number))
            .collect();
        n.sort_unstable();
        n
    };
    let picks = |include: &[&str], exclude: &[&str]| super::Picks {
        include: include.iter().map(|s| s.to_string()).collect(),
        exclude: exclude.iter().map(|s| s.to_string()).collect(),
    };
    app.apply_multi_filter(FilterField::Label, picks(&[], &["security"]));
    assert_eq!(shown(&app), [2, 3, 4], "whole names only, any case");
    assert!(app.filters_active());
    assert_eq!(app.current_filter_value(FilterField::Label), "-security");

    app.apply_multi_filter(FilterField::Label, picks(&["bug"], &["security"]));
    assert_eq!(shown(&app), [2]);
    app.apply_multi_filter(FilterField::Label, picks(&["security"], &[]));
    assert_eq!(shown(&app), [1]);
    app.clear_filters();
    app.rebuild_rows();
    assert_eq!(shown(&app), [1, 2, 3, 4]);
    assert_eq!(
        app.compute_multi_options(FilterField::Label),
        ["area:security", "bug", "Security"]
    );
}

#[test]
fn compute_repo_options() {
    let app = two_repo_app();
    let opts = app.compute_select_options(FilterField::Repo);
    assert_eq!(opts.len(), 3);
    assert_eq!(opts[0], "\u{2014}");
    assert!(opts.contains(&"alpha".to_string()));
    assert!(opts.contains(&"beta".to_string()));
}

#[test]
fn compute_assignee_options() {
    let mut a = issue(1, "a", IssueState::Open);
    a.assignees = vec!["bob".into(), "alice".into()];
    let mut b = issue(2, "b", IssueState::Open);
    b.assignees = vec!["bob".into()];
    let app = app_with(vec![RepoIssues {
        repo: "r".into(),
        repo_url: "u".into(),
        issues: vec![a, b],
    }]);
    let opts = app.compute_select_options(FilterField::Assignee);
    assert_eq!(opts[0], "\u{2014}");
    assert!(opts.contains(&"alice".to_string()));
    assert!(opts.contains(&"bob".to_string()));
    assert_eq!(opts.len(), 3);
}

#[test]
fn compute_author_options() {
    let mut a = issue(1, "a", IssueState::Open);
    a.author = "pgmac".into();
    let mut b = issue(2, "b", IssueState::Open);
    b.author = "someone".into();
    let app = app_with(vec![RepoIssues {
        repo: "r".into(),
        repo_url: "u".into(),
        issues: vec![a, b],
    }]);
    let opts = app.compute_select_options(FilterField::Author);
    assert_eq!(opts[0], "\u{2014}");
    assert!(opts.contains(&"pgmac".to_string()));
    assert!(opts.contains(&"someone".to_string()));
    assert_eq!(opts.len(), 3);
}

#[test]
fn compute_priority_options() {
    let mut a = issue(1, "a", IssueState::Open);
    a.labels = vec![crate::provider::types::Label {
        name: "priority:high".into(),
        color: "".into(),
        ..Default::default()
    }];
    let mut b = issue(2, "b", IssueState::Open);
    b.labels = vec![crate::provider::types::Label {
        name: "priority:low".into(),
        color: "".into(),
        ..Default::default()
    }];
    let app = app_with(vec![RepoIssues {
        repo: "r".into(),
        repo_url: "u".into(),
        issues: vec![a, b],
    }]);
    // Multi-select options: no "—" row, rank-ordered low → urgent.
    let opts = app.compute_multi_options(FilterField::Priority);
    assert_eq!(opts, vec!["low".to_string(), "high".to_string()]);
}

#[test]
fn compute_priority_options_rank_order_unknown_last() {
    let mut a = issue(1, "a", IssueState::Open);
    a.labels = ["priority:urgent", "priority:medium", "priority:P1"]
        .iter()
        .map(|n| crate::provider::types::Label {
            name: n.to_string(),
            color: "".into(),
            ..Default::default()
        })
        .collect();
    let app = app_with(vec![RepoIssues {
        repo: "r".into(),
        repo_url: "u".into(),
        issues: vec![a],
    }]);
    assert_eq!(
        app.compute_multi_options(FilterField::Priority),
        vec!["medium".to_string(), "urgent".to_string(), "P1".to_string()]
    );
}

#[test]
fn compute_status_options() {
    let mut a = issue(1, "a", IssueState::Open);
    a.labels = vec![crate::provider::types::Label {
        name: "status:needs-review".into(),
        color: "".into(),
        ..Default::default()
    }];
    let app = app_with(vec![RepoIssues {
        repo: "r".into(),
        repo_url: "u".into(),
        issues: vec![a],
    }]);
    let opts = app.compute_multi_options(FilterField::Status);
    assert_eq!(opts, vec!["needs-review".to_string()]);
}

#[test]
fn compute_multi_options_empty_when_no_label_match() {
    let app = two_repo_app();
    assert!(app.compute_multi_options(FilterField::Priority).is_empty());
}

#[test]
fn collapse_from_child_row_selects_group_header() {
    let mut app = two_repo_app();
    app.selected = 2; // second issue inside alpha
    app.set_current_collapsed(true);
    assert_eq!(app.selected, 0); // alpha header
    assert!(matches!(
        app.rows[app.selected],
        Row::RepoHeader { repo_idx: 0 }
    ));
}

#[test]
fn expand_via_set_current_collapsed_keeps_selection() {
    let mut app = two_repo_app();
    app.selected = 0;
    app.set_current_collapsed(true);
    app.set_current_collapsed(false);
    assert_eq!(app.selected, 0);
    assert_eq!(app.visible_issue_count(), 3);
}

#[test]
fn label_values_handles_mixed_case_prefix() {
    let mut a = issue(1, "a", IssueState::Open);
    a.labels = vec![crate::provider::types::Label {
        name: "Priority:High".into(),
        color: "".into(),
        ..Default::default()
    }];
    let app = app_with(vec![RepoIssues {
        repo: "r".into(),
        repo_url: "u".into(),
        issues: vec![a],
    }]);
    let opts = app.compute_multi_options(FilterField::Priority);
    assert_eq!(opts, vec!["High".to_string()]);
}

#[test]
fn every_filter_field_has_its_kind() {
    use FieldKind::*;
    let kinds: Vec<FieldKind> = FilterField::ALL.iter().map(|f| f.kind()).collect();
    assert_eq!(
        kinds,
        [
            Text, Select, Select, Select, Multi, Multi, Multi, Calendar, Calendar, Calendar,
            Calendar, Calendar, Calendar, Select, Multi, Toggle
        ]
    );
}

#[test]
fn enter_detail_on_header_is_none_and_keeps_pane_closed() {
    let mut app = two_repo_app();
    app.selected = 0; // repo header
    assert_eq!(app.enter_detail(), None);
    assert!(!app.detail.open);
    assert_eq!(app.focus, Focus::List);
}

#[test]
fn enter_detail_opens_closed_pane_and_requests_comments() {
    let mut app = two_repo_app();
    app.selected = 1; // first issue row
    app.repos[0].issues[0].comment_count = 1; // otherwise the fetch is skipped
    let expected = app.selected_issue().unwrap().id.clone();
    assert_eq!(app.enter_detail(), Some(expected));
    assert!(app.detail.open);
    assert_eq!(app.focus, Focus::Detail);
}

#[test]
fn enter_detail_on_open_pane_just_moves_focus() {
    let mut app = two_repo_app();
    app.selected = 1;
    app.open_detail();
    app.focus = Focus::List; // as after ← backing out
    assert_eq!(app.enter_detail(), None); // no comment refetch
    assert!(app.detail.open);
    assert_eq!(app.focus, Focus::Detail);
}

#[test]
fn start_comment_editor_on_header_is_none_and_keeps_pane_closed() {
    let mut app = two_repo_app();
    app.selected = 0; // repo header
    assert_eq!(app.start_comment_editor(), None);
    assert!(!app.detail.open);
    assert_eq!(app.mode, Mode::Normal);
}

#[test]
fn start_comment_editor_opens_closed_pane_and_requests_comments() {
    let mut app = two_repo_app();
    app.selected = 1; // first issue row
    app.repos[0].issues[0].comment_count = 1; // otherwise the fetch is skipped
    let expected = app.selected_issue().unwrap().id.clone();
    assert_eq!(app.start_comment_editor(), Some(expected));
    assert!(app.detail.open);
    assert_eq!(app.focus, Focus::Detail);
    assert_eq!(app.mode, Mode::CommentEditor);
    assert_eq!(app.editor.focus, CommentFocus::Editor);
}

#[test]
fn start_comment_editor_on_open_pane_keeps_comments_and_skips_refetch() {
    let mut app = two_repo_app();
    app.selected = 1;
    app.open_detail();
    app.detail.comments = Some(vec![]);
    assert_eq!(app.start_comment_editor(), None); // no comment refetch
    assert!(app.detail.open);
    assert_eq!(app.mode, Mode::CommentEditor);
    assert_eq!(app.detail.comments.as_ref().map(Vec::len), Some(0));
}

#[test]
fn start_comment_editor_resets_stale_editor_content_and_focus() {
    let mut app = two_repo_app();
    app.selected = 1;
    app.editor.body.insert('x');
    app.editor.focus = CommentFocus::Save;
    app.start_comment_editor();
    assert_eq!(app.editor.body.text(), "");
    assert_eq!(app.editor.focus, CommentFocus::Editor);
}

fn comment(id: &str, body: &str) -> Comment {
    Comment {
        id: id.into(),
        author: "octocat".into(),
        created_at: Utc.with_ymd_and_hms(2026, 7, 22, 13, 6, 0).unwrap(),
        body: body.into(),
    }
}

/// Detail pane open on issue #1 (empty body) with two comments loaded.
fn detail_app_with_comments() -> App {
    let mut app = two_repo_app();
    app.selected = 1; // issue #1
    app.open_detail();
    app.detail.comments = Some(vec![
        comment("c1", "first\nsecond"),
        comment("c2", "only one line"),
    ]);
    app
}

#[test]
fn space_fold_toggles_only_the_selected_comment() {
    let mut app = detail_app_with_comments();
    // Body selected: nothing to fold.
    assert!(!app.toggle_selected_comment_fold());
    assert!(app.folded_comments.is_empty());

    app.detail.sel = DetailSel::Comment(1);
    assert!(app.toggle_selected_comment_fold());
    assert!(app.folded_comments.contains("c2"));
    assert!(!app.folded_comments.contains("c1"));
    assert!(app.toggle_selected_comment_fold()); // toggles back
    assert!(app.folded_comments.is_empty());
}

#[test]
fn fold_all_and_unfold_all_cover_the_loaded_thread_only() {
    let mut app = detail_app_with_comments();
    app.folded_comments.insert("elsewhere".into()); // another issue's comment
    app.set_all_comments_folded(true);
    assert!(app.folded_comments.contains("c1") && app.folded_comments.contains("c2"));
    app.set_all_comments_folded(false);
    assert!(!app.folded_comments.contains("c1") && !app.folded_comments.contains("c2"));
    assert!(app.folded_comments.contains("elsewhere"));
}

#[test]
fn folds_survive_a_thread_refetch_and_reopening_the_pane() {
    let mut app = detail_app_with_comments();
    app.set_all_comments_folded(true);
    // A refetch after an add/edit replaces the thread with fresh copies.
    app.detail.comments = Some(vec![
        comment("c1", "first, edited"),
        comment("c2", "only one line"),
        comment("c3", "brand new"),
    ]);
    assert!(app.is_comment_folded(&comment("c1", "")));
    assert!(
        !app.is_comment_folded(&comment("c3", "")),
        "new starts open"
    );
    app.close_detail();
    app.open_detail();
    assert!(app.folded_comments.contains("c2"));
}

#[test]
fn switching_org_clears_folds() {
    let mut app = detail_app_with_comments();
    app.set_all_comments_folded(true);
    app.switch_org("other".into());
    assert!(app.folded_comments.is_empty());
}

#[test]
fn body_editor_from_text_splits_lines_and_ends_cursor() {
    let b = BodyEditor::from_text("hello\nworld");
    assert_eq!(b.text(), "hello\nworld");
    assert_eq!(b.line, 1);
    assert_eq!(b.lines[1].cursor, 5); // end of "world"
}

#[test]
fn body_editor_from_empty_text_is_default() {
    let b = BodyEditor::from_text("");
    assert_eq!(b.lines.len(), 1);
    assert_eq!(b.text(), "");
}

#[test]
fn detail_comment_count_reflects_loaded_thread() {
    let app = detail_app_with_comments();
    assert_eq!(app.detail.comment_count(), 2);
    let mut none = two_repo_app();
    none.selected = 1;
    none.open_detail();
    assert_eq!(none.detail.comment_count(), 0);
}

#[test]
fn select_detail_cycles_body_through_comments_and_wraps() {
    let mut app = detail_app_with_comments(); // body + 2 comments
    assert_eq!(app.detail.sel, DetailSel::Body);

    app.detail.select(1);
    assert_eq!(app.detail.sel, DetailSel::Comment(0));
    app.detail.select(1);
    assert_eq!(app.detail.sel, DetailSel::Comment(1));
    app.detail.select(1); // wraps back to body
    assert_eq!(app.detail.sel, DetailSel::Body);

    app.detail.select(-1); // wraps to last comment
    assert_eq!(app.detail.sel, DetailSel::Comment(1));
}

#[test]
fn select_detail_with_no_comments_stays_on_body() {
    let mut app = two_repo_app();
    app.selected = 1;
    app.open_detail();
    app.detail.comments = Some(vec![]);
    app.detail.select(1);
    assert_eq!(app.detail.sel, DetailSel::Body);
    app.detail.select(-1);
    assert_eq!(app.detail.sel, DetailSel::Body);
}

#[test]
fn clamp_detail_sel_falls_back_when_thread_shrinks() {
    let mut app = detail_app_with_comments();
    app.detail.sel = DetailSel::Comment(1);
    app.detail.comments = Some(vec![comment("c1", "only one now")]);
    app.detail.clamp_sel();
    assert_eq!(app.detail.sel, DetailSel::Comment(0));

    app.detail.comments = Some(vec![]);
    app.detail.clamp_sel();
    assert_eq!(app.detail.sel, DetailSel::Body);
}

#[test]
fn reset_detail_scroll_returns_to_body_top() {
    let mut app = detail_app_with_comments();
    app.detail.sel = DetailSel::Comment(1);
    app.detail.body_scroll = 4;
    app.detail.comments_scroll = 12;
    app.detail.reset_scroll();
    assert_eq!(app.detail.sel, DetailSel::Body);
    assert_eq!(app.detail.body_scroll, 0);
    assert_eq!(app.detail.comments_scroll, 0);
}

#[test]
fn start_edit_body_card_prefills_and_targets_body() {
    let mut app = detail_app_with_comments();
    if let Some(&Row::Issue {
        repo_idx,
        issue_idx,
        ..
    }) = app.rows.get(app.selected)
    {
        app.repos[repo_idx].issues[issue_idx].body = "current description".into();
    }
    app.detail.sel = DetailSel::Body;
    app.start_edit_selected_card();
    assert_eq!(app.mode, Mode::CommentEditor);
    assert_eq!(app.editor.target, EditorTarget::EditBody);
    assert_eq!(app.editor.body.text(), "current description");
}

#[test]
fn start_edit_comment_card_prefills_and_targets_comment_id() {
    let mut app = detail_app_with_comments();
    app.detail.sel = DetailSel::Comment(0); // first comment
    app.start_edit_selected_card();
    assert_eq!(app.mode, Mode::CommentEditor);
    assert_eq!(
        app.editor.target,
        EditorTarget::EditComment {
            comment_id: "c1".into()
        }
    );
    assert_eq!(app.editor.body.text(), "first\nsecond");
}

// `detail_split` moved to `tui::layout`, which owns all screen geometry;
// its tests moved with it.

#[test]
fn start_edit_selected_card_noop_when_pane_closed() {
    let mut app = two_repo_app();
    app.selected = 1;
    app.start_edit_selected_card();
    assert_eq!(app.mode, Mode::Normal);
}

#[test]
fn parse_date_rejects_garbage() {
    assert!(parse_date("not-a-date").is_none());
    assert!(parse_date("").is_none());
    assert_eq!(
        parse_date("2026-07-05"),
        NaiveDate::from_ymd_opt(2026, 7, 5)
    );
}

fn select_issue(app: &mut App, id: &str) {
    let idx = app
        .rows
        .iter()
        .position(|row| match row {
            Row::Issue {
                repo_idx,
                issue_idx,
                ..
            } => app.repos[*repo_idx].issues[*issue_idx].id == id,
            Row::RepoHeader { .. }
            | Row::StatusHeader { .. }
            | Row::ProjectPr { .. }
            | Row::Context { .. } => false,
        })
        .expect("issue row present");
    app.selected = idx;
}

#[test]
fn set_data_keeps_selection_on_same_issue() {
    let mut app = two_repo_app();
    select_issue(&mut app, "I_1");

    // Refresh delivers a new issue that sorts above the selected one.
    app.set_data(vec![
        RepoIssues {
            repo: "alpha".into(),
            repo_url: "u".into(),
            issues: vec![
                issue(1, "first bug", IssueState::Open),
                issue(2, "feature idea", IssueState::Open),
                issue(5, "brand new", IssueState::Open),
            ],
        },
        RepoIssues {
            repo: "beta".into(),
            repo_url: "u".into(),
            issues: vec![issue(3, "docs fix", IssueState::Open)],
        },
    ]);

    assert_eq!(app.selected_issue().map(|i| i.id.as_str()), Some("I_1"));
}

#[test]
fn set_data_clamps_when_selected_issue_vanishes() {
    let mut app = two_repo_app();
    select_issue(&mut app, "I_3"); // last row (beta's only issue)

    app.set_data(vec![RepoIssues {
        repo: "alpha".into(),
        repo_url: "u".into(),
        issues: vec![issue(1, "first bug", IssueState::Open)],
    }]);

    assert!(app.selected < app.rows.len());
    assert!(app.selected_issue().is_none_or(|i| i.id != "I_3"));
}

fn form_options() -> FormOptions {
    let id_name = |id: &str, name: &str| IdName {
        id: id.into(),
        name: name.into(),
    };
    FormOptions {
        repo_id: "R_repo".into(),
        labels: vec![
            id_name("L_bug", "bug"),
            id_name("L_enh", "enhancement"),
            id_name("L_ph", "priority:high"),
            id_name("L_pl", "priority:low"),
        ],
        users: vec![id_name("U_pgmac", "pgmac"), id_name("U_bot", "bot")],
        milestones: vec![id_name("M_1", "v1.0")],
        projects: vec![id_name("P_1", "Homelab")],
        projects_unavailable: None,
        issue_types: vec![id_name("T_bug", "Bug"), id_name("T_feat", "Feature")],
    }
}

#[test]
fn issue_form_opens_and_options_land() {
    let mut app = two_repo_app();
    app.open_issue_form("alpha".into());
    assert_eq!(app.mode, Mode::IssueForm);
    let form = app.issue_form.as_ref().unwrap();
    assert_eq!(form.repo, "alpha");
    assert!(form.options.is_none());
    assert!(form.field_options(3).is_empty()); // loading → empty

    app.set_form_options("alpha", form_options());
    let form = app.issue_form.as_ref().unwrap();
    assert_eq!(form.field_options(2), vec!["pgmac", "bot"]);
    assert_eq!(form.field_options(5), vec!["priority:high", "priority:low"]);
}

#[test]
fn stale_form_options_are_dropped() {
    let mut app = two_repo_app();
    app.open_issue_form("alpha".into());
    app.set_form_options("beta", form_options()); // stale: other repo
    assert!(app.issue_form.as_ref().unwrap().options.is_none());

    app.cancel_issue_form();
    app.set_form_options("alpha", form_options()); // stale: form closed
    assert!(app.issue_form.is_none());
    assert_eq!(app.mode, Mode::Normal);
}

#[test]
fn build_params_requires_options_and_title() {
    let mut form = IssueForm::new("alpha".into());
    form.title.start("hello");
    assert!(form.build_params().is_none()); // options not loaded

    form.options = Some(form_options());
    form.title.start("   ");
    assert!(form.build_params().is_none()); // blank title

    form.title.start("hello");
    let p = form.build_params().unwrap();
    assert_eq!(p.repo_id, "R_repo");
    assert_eq!(p.title, "hello");
    assert!(p.label_ids.is_empty() && p.assignee_ids.is_empty());
    assert!(p.milestone_id.is_none() && p.issue_type_id.is_none() && p.project_id.is_none());
}

#[test]
fn build_params_assembles_ids_and_merges_priority() {
    let mut form = IssueForm::new("alpha".into());
    form.options = Some(form_options());
    form.title.start("t");
    form.assignees.insert(0); // pgmac
    form.labels.insert(0); // bug
    form.priority = Some(0); // priority:high → L_ph
    form.issue_type = Some(1); // Feature
    form.project = Some(0);
    form.milestone = Some(0);

    let p = form.build_params().unwrap();
    assert_eq!(p.assignee_ids, vec!["U_pgmac"]);
    assert_eq!(p.label_ids, vec!["L_bug", "L_ph"]);
    assert_eq!(p.issue_type_id.as_deref(), Some("T_feat"));
    assert_eq!(p.project_id.as_deref(), Some("P_1"));
    assert_eq!(p.milestone_id.as_deref(), Some("M_1"));

    // Picking the same priority label in the labels field must not
    // duplicate its id.
    form.labels.insert(2); // priority:high via labels
    let p = form.build_params().unwrap();
    assert_eq!(
        p.label_ids.iter().filter(|i| *i == "L_ph").count(),
        1,
        "priority label id duplicated"
    );
}

#[test]
fn form_field_display_joins_multi_selections() {
    let mut form = IssueForm::new("alpha".into());
    form.options = Some(form_options());
    form.labels.insert(1);
    form.labels.insert(0);
    assert_eq!(form.field_display(3), "bug, enhancement");
    form.priority = Some(1);
    assert_eq!(form.field_display(5), "priority:low");
}

#[test]
fn body_editor_splits_merges_and_clamps() {
    let mut b = BodyEditor::default();
    for c in "hello".chars() {
        b.insert(c);
    }
    b.left();
    b.left(); // cursor after "hel"
    b.newline();
    assert_eq!(b.text(), "hel\nlo");
    assert_eq!(b.line, 1);
    assert_eq!(b.lines[1].cursor, 0);

    b.backspace(); // col 0 → merge back
    assert_eq!(b.text(), "hello");
    assert_eq!(b.line, 0);
    assert_eq!(b.lines[0].cursor, 3); // at the old split point

    b.newline();
    b.insert('x');
    b.up_visual(80); // wide enough that visual rows == logical lines
    assert_eq!(b.line, 0);
    b.down_visual(80);
    assert_eq!(b.line, 1);
    assert_eq!(b.text(), "hel\nxlo");
    assert_eq!(b.summary(), "hel (+1 more lines)");
}

#[test]
fn body_editor_handles_multibyte() {
    let mut b = BodyEditor::default();
    for c in "héllo".chars() {
        b.insert(c);
    }
    b.left();
    b.left();
    b.left(); // after "hé"
    b.newline();
    assert_eq!(b.text(), "hé\nllo");
    b.backspace();
    assert_eq!(b.text(), "héllo");
}

/// Put the cursor at `(line, col)` for the arrow-motion tests.
fn body_at(text: &str, line: usize, col: usize) -> BodyEditor {
    let mut b = BodyEditor::from_text(text);
    b.line = line;
    b.lines[line].cursor = col;
    b
}

#[test]
fn body_left_at_col_zero_wraps_to_previous_line_end() {
    let mut b = body_at("ab\ncd", 1, 0);
    b.left();
    assert_eq!((b.line, b.lines[b.line].cursor), (0, 2));
}

#[test]
fn body_left_on_first_line_col_zero_stays_put() {
    let mut b = body_at("ab\ncd", 0, 0);
    b.left();
    assert_eq!((b.line, b.lines[0].cursor), (0, 0));
}

#[test]
fn body_left_mid_line_moves_within_line() {
    let mut b = body_at("ab\ncd", 1, 1);
    b.left();
    assert_eq!((b.line, b.lines[1].cursor), (1, 0));
}

#[test]
fn body_left_onto_empty_previous_line() {
    let mut b = body_at("\nx", 1, 0);
    b.left();
    assert_eq!((b.line, b.lines[0].cursor), (0, 0));
}

#[test]
fn body_right_at_end_wraps_to_next_line_start() {
    let mut b = body_at("ab\ncd", 0, 2);
    b.right();
    assert_eq!((b.line, b.lines[1].cursor), (1, 0));
}

#[test]
fn body_right_on_last_line_end_stays_put() {
    let mut b = body_at("ab\ncd", 1, 2);
    b.right();
    assert_eq!((b.line, b.lines[1].cursor), (1, 2));
}

#[test]
fn body_right_mid_line_moves_within_line() {
    let mut b = body_at("ab\ncd", 0, 0);
    b.right();
    assert_eq!((b.line, b.lines[0].cursor), (0, 1));
}

#[test]
fn body_right_across_empty_line() {
    let mut b = body_at("ab\n\ncd", 0, 2);
    b.right();
    assert_eq!((b.line, b.lines[1].cursor), (1, 0));
    b.right(); // empty line: its end is also its start, so this crosses
    assert_eq!((b.line, b.lines[2].cursor), (2, 0));
}

#[test]
fn body_word_left_at_col_zero_wraps_then_steps_by_word() {
    let mut b = body_at("one two\nthree", 1, 0);
    b.word_left();
    assert_eq!((b.line, b.lines[0].cursor), (0, 7));
    b.word_left();
    assert_eq!((b.line, b.lines[0].cursor), (0, 4));
}

#[test]
fn body_word_left_on_first_line_col_zero_stays_put() {
    let mut b = body_at("one\ntwo", 0, 0);
    b.word_left();
    assert_eq!((b.line, b.lines[0].cursor), (0, 0));
}

#[test]
fn body_word_right_at_end_wraps_then_steps_by_word() {
    let mut b = body_at("one\ntwo three", 0, 3);
    b.word_right();
    assert_eq!((b.line, b.lines[1].cursor), (1, 0));
    b.word_right();
    assert_eq!((b.line, b.lines[1].cursor), (1, 3));
}

#[test]
fn body_word_right_on_last_line_end_stays_put() {
    let mut b = body_at("one\ntwo", 1, 3);
    b.word_right();
    assert_eq!((b.line, b.lines[1].cursor), (1, 3));
}

#[test]
fn body_arrows_handle_multibyte_line_edges() {
    let mut b = body_at("héé\nü", 1, 0);
    b.left();
    assert_eq!((b.line, b.lines[0].cursor), (0, 3));
    b.right();
    assert_eq!((b.line, b.lines[1].cursor), (1, 0));
}

fn picker_app(options: &[&str]) -> App {
    let mut app = two_repo_app();
    app.picker
        .start(options.iter().map(|s| s.to_string()).collect(), 0);
    app
}

#[test]
fn picker_filter_narrows_and_maps_to_original_indices() {
    let mut app = picker_app(&["\u{2014}", "ansible", "budgeteer", "gh-issues-tui", "ghar"]);
    app.picker.filter_push('g');
    app.picker.filter_push('h');
    let filtered = app.picker.filtered();
    assert_eq!(
        filtered,
        vec![(3, "gh-issues-tui"), (4, "ghar")],
        "case-insensitive substring over original indices"
    );
    assert_eq!(app.picker.idx, 0); // reset to first match
    assert_eq!(app.picker.selected_original(), Some(3));

    app.picker.idx = 1;
    assert_eq!(app.picker.selected_original(), Some(4));
}

#[test]
fn picker_filter_matches_case_insensitively() {
    let mut app = picker_app(&["Docker-Nagios", "homelabia"]);
    app.picker.filter_push('N');
    app.picker.filter_push('A');
    assert_eq!(app.picker.filtered(), vec![(0, "Docker-Nagios")]);
}

#[test]
fn picker_backspace_and_clear_restore_and_clamp() {
    let mut app = picker_app(&["alpha", "beta"]);
    app.picker.idx = 1; // beta
    app.picker.filter_push('x'); // no matches
    assert!(app.picker.filtered().is_empty());
    assert_eq!(app.picker.selected_original(), None);

    app.picker.filter_backspace();
    assert_eq!(app.picker.filtered().len(), 2);
    assert!(app.picker.idx < 2); // clamped into range

    app.picker.filter_push('b');
    app.picker.filter_clear();
    assert_eq!(app.picker.filter, "");
    assert_eq!(app.picker.filtered().len(), 2);
}

#[test]
fn start_picker_resets_filter() {
    let mut app = picker_app(&["alpha"]);
    app.picker.filter_push('z');
    app.picker.start(vec!["beta".into()], 0);
    assert_eq!(app.picker.filter, "");
    assert_eq!(app.picker.filtered(), vec![(0, "beta")]);
}

fn app_with_empty_repo() -> App {
    app_with(vec![
        RepoIssues {
            repo: "alpha".into(),
            repo_url: "u".into(),
            issues: vec![issue(1, "first bug", IssueState::Open)],
        },
        RepoIssues {
            repo: "empty-repo".into(),
            repo_url: "u".into(),
            issues: vec![],
        },
    ])
}

#[test]
fn hide_empty_hides_and_toggle_reveals_zero_issue_repos() {
    let mut app = app_with_empty_repo();
    // Default: hidden — only alpha's header + issue.
    assert_eq!(app.rows.len(), 2);

    app.toggle_hide_empty();
    assert_eq!(app.rows.len(), 3); // + empty-repo header
    assert!(matches!(app.rows[2], Row::RepoHeader { repo_idx: 1 }));
    assert_eq!(app.repo_visible_count(1), 0);

    app.toggle_hide_empty();
    assert_eq!(app.rows.len(), 2);
}

#[test]
fn hide_empty_off_also_reveals_filtered_to_zero_groups() {
    let mut app = two_repo_app();
    app.filters.text = "docs".into(); // matches only beta's issue
    app.rebuild_rows();
    assert_eq!(app.rows.len(), 2); // beta header + its issue

    app.toggle_hide_empty();
    // alpha reappears as an empty group under the same rule.
    assert!(
        app.rows
            .iter()
            .any(|r| matches!(r, Row::RepoHeader { repo_idx: 0 }))
    );
    assert_eq!(app.repo_visible_count(0), 0);
}

#[test]
fn exact_repo_filter_keeps_an_empty_repo_despite_hide_empty() {
    let mut app = app_with_empty_repo();
    assert!(app.filters.hide_empty);
    app.filters.repo = "empty-repo".into();
    app.rebuild_rows();
    assert_eq!(app.rows.len(), 1);
    assert!(matches!(app.rows[0], Row::RepoHeader { repo_idx: 1 }));
    assert_eq!(
        app.selected_repo().map(|r| r.repo.as_str()),
        Some("empty-repo")
    );
}

#[test]
fn exact_repo_filter_keeps_a_repo_whose_issues_are_all_filtered_out() {
    let mut app = two_repo_app();
    app.filters.repo = "alpha".into();
    app.filters.text = "no-such-text".into();
    app.rebuild_rows();
    assert_eq!(app.rows.len(), 1);
    assert!(matches!(app.rows[0], Row::RepoHeader { repo_idx: 0 }));
    assert_eq!(app.repo_visible_count(0), 0);
}

#[test]
fn partial_repo_filter_still_hides_empty_repos() {
    let mut app = app_with_empty_repo();
    app.filters.repo = "empty".into(); // substring, not exact
    app.rebuild_rows();
    assert!(app.rows.is_empty());
}

#[test]
fn clear_filters_restores_config_default_not_false() {
    let mut app = app_with_empty_repo();
    app.set_hide_empty_default(false); // config says show empties
    app.rebuild_rows();
    assert_eq!(app.rows.len(), 3);
    assert!(!app.filters_active(), "config default is not 'active'");

    app.toggle_hide_empty(); // user hides them this session
    assert!(app.filters_active());

    app.clear_filters();
    app.rebuild_rows();
    assert!(!app.filters.hide_empty); // back to config default
    assert!(!app.filters_active());
    assert_eq!(app.rows.len(), 3);
}

#[test]
fn switch_org_restores_hide_empty_default() {
    let mut app = app_with_empty_repo();
    app.toggle_hide_empty();
    assert!(!app.filters.hide_empty);
    app.switch_org("other".into());
    assert!(app.filters.hide_empty); // default true restored
}

#[test]
fn filters_active_only_on_hide_empty_deviation() {
    let mut app = two_repo_app();
    assert!(!app.filters_active());
    app.toggle_hide_empty();
    assert!(app.filters_active());
    app.toggle_hide_empty();
    assert!(!app.filters_active());
}

#[test]
fn hide_empty_row_shows_yes_no_in_filter_menu() {
    let mut app = two_repo_app();
    assert_eq!(app.current_filter_value(FilterField::HideEmpty), "yes");
    app.toggle_hide_empty();
    assert_eq!(app.current_filter_value(FilterField::HideEmpty), "no");
}

#[test]
fn auto_refresh_blocked_in_form_modes() {
    let mut app = two_repo_app();
    assert!(app.should_auto_refresh());
    for mode in [
        Mode::IssueForm,
        Mode::IssueFormSelect(4),
        Mode::IssueFormMulti(2),
        Mode::CommentEditor,
    ] {
        app.mode = mode;
        assert!(!app.should_auto_refresh(), "{mode:?} must block refresh");
    }
}

#[test]
fn auto_refresh_gated_by_loading_rate_limit_and_mode() {
    let mut app = two_repo_app(); // set_data cleared `loading`
    assert!(app.should_auto_refresh());

    app.loading = true;
    assert!(!app.should_auto_refresh());
    app.loading = false;

    app.rate_limit_error = Some("rate limited".into());
    assert!(!app.should_auto_refresh());
    app.rate_limit_error = None;

    app.mode = Mode::Input(InputKind::FilterField(FilterField::Text));
    assert!(!app.should_auto_refresh());
    app.mode = Mode::ConfirmState;
    assert!(!app.should_auto_refresh());
    // Help opened from the list is passive, like the list. Opened over a popup
    // or an input, a refresh would replace the data under it (#184).
    app.mode = Mode::Normal;
    app.open_help(HelpTopic::Keys);
    assert!(app.should_auto_refresh());
    app.close_help();
    app.mode = Mode::Input(InputKind::FilterField(FilterField::Text));
    app.open_help(HelpTopic::Search);
    assert!(!app.should_auto_refresh());
    app.close_help();
    app.mode = Mode::Normal;
    assert!(app.should_auto_refresh());
}

/// A resolved reference that is a PR — what most of these tests mean when
/// they say "the fetch landed".
fn sample_pr_lookup(pr: PrRef) -> PrLookup {
    PrLookup::Pr(Box::new(sample_pr_summary(pr)))
}

fn sample_pr_summary(pr: PrRef) -> PrSummary {
    PrSummary {
        pr,
        title: "t".into(),
        body: String::new(),
        state: crate::provider::types::PrState::Open,
        is_draft: false,
        base_ref: "main".into(),
        head_ref: "feature".into(),
        additions: 0,
        deletions: 0,
        changed_files: 0,
        comment_count: 0,
        review_thread_count: 0,
        reviews: Default::default(),
        checks: Default::default(),
        pr_runs: vec![],
        default_branch_name: "main".into(),
        default_branch_runs: vec![],
    }
}

/// #129: a bare `#N` means "this repo", so it resolves against the repo the
/// selected issue belongs to — not against whatever repo was mentioned last.
#[test]
fn collect_pr_links_resolves_bare_shorthand_against_the_selected_repo() {
    let mut app = two_repo_app();
    app.selected = 1; // first issue in alpha
    app.repos[0].issues[0].body = "closes #7 and pgmac-net/other#8".into();

    assert_eq!(
        app.collect_pr_links(),
        vec![
            PrRef {
                owner: "org".into(),
                repo: "alpha".into(),
                number: 7
            },
            PrRef {
                owner: "pgmac-net".into(),
                repo: "other".into(),
                number: 8
            },
        ]
    );
}

/// The repo's own URL is the source of truth for the owner, so a list that
/// mixes owners still resolves each thread's bare `#N` correctly.
#[test]
fn current_repo_takes_the_owner_from_the_repo_url() {
    let mut app = app_with(vec![RepoIssues {
        repo: "gh-issues-tui".into(),
        repo_url: "https://github.com/pgmac-net/gh-issues-tui".into(),
        issues: vec![issue(1, "a", IssueState::Open)],
    }]);
    app.selected = 1;
    assert_eq!(
        app.current_repo(),
        Some(("pgmac-net".into(), "gh-issues-tui".into()))
    );
}

#[test]
fn collect_pr_links_scans_body_then_comments_in_order() {
    let mut app = two_repo_app();
    app.selected = 1; // first issue in alpha
    {
        let issue = &mut app.repos[0].issues[0];
        issue.body = "see https://github.com/o/r/pull/1".into();
    }
    app.detail.comments = Some(vec![Comment {
        id: "c1".into(),
        author: "x".into(),
        created_at: Utc::now(),
        body: "also https://github.com/o/r2/pull/2".into(),
    }]);
    let links = app.collect_pr_links();
    assert_eq!(
        links,
        vec![
            PrRef {
                owner: "o".into(),
                repo: "r".into(),
                number: 1
            },
            PrRef {
                owner: "o".into(),
                repo: "r2".into(),
                number: 2
            },
        ]
    );
}

#[test]
fn open_pr_summary_sets_target_and_loading_state() {
    let mut app = two_repo_app();
    let pr = PrRef {
        owner: "o".into(),
        repo: "r".into(),
        number: 1,
    };
    app.open_pr_summary(pr.clone());
    assert_eq!(app.mode, Mode::PrSummary);
    assert_eq!(app.pr.target, Some(pr));
    assert!(app.pr.summary.is_none());
}

#[test]
fn open_pr_picker_populates_options_from_links() {
    let mut app = two_repo_app();
    let links = vec![
        PrRef {
            owner: "o".into(),
            repo: "r".into(),
            number: 1,
        },
        PrRef {
            owner: "o".into(),
            repo: "r".into(),
            number: 2,
        },
    ];
    app.open_pr_picker(links);
    assert_eq!(app.mode, Mode::PrPicker);
    assert_eq!(app.picker.options, vec!["o/r#1", "o/r#2"]);
}

#[test]
fn set_pr_summary_applies_only_to_current_target() {
    let mut app = two_repo_app();
    let pr1 = PrRef {
        owner: "o".into(),
        repo: "r".into(),
        number: 1,
    };
    let pr2 = PrRef {
        owner: "o".into(),
        repo: "r".into(),
        number: 2,
    };
    app.open_pr_summary(pr1.clone());
    // A response for a different PR (the popup retargeted before this
    // landed) must not overwrite the current summary.
    app.pr.set_summary(&pr2, Ok(sample_pr_lookup(pr2.clone())));
    assert!(app.pr.summary.is_none());

    app.pr.set_summary(&pr1, Ok(sample_pr_lookup(pr1.clone())));
    assert!(app.pr.summary.is_some());
}

#[test]
fn close_detail_clears_pr_state() {
    let mut app = two_repo_app();
    app.selected = 1;
    app.open_detail();
    let pr = PrRef {
        owner: "o".into(),
        repo: "r".into(),
        number: 1,
    };
    app.open_pr_summary(pr.clone());
    app.pr.set_summary(&pr.clone(), Ok(sample_pr_lookup(pr)));
    app.close_detail();
    assert!(app.pr.target.is_none());
    assert!(app.pr.summary.is_none());
}

/// A `sample_pr_summary` with two checks, one PR run, and one
/// default-branch run, so `pr_targets()` has more than the header row.
fn sample_pr_summary_with_checks(pr: PrRef) -> PrLookup {
    use crate::provider::types::{CheckContextInfo, CheckRollup, WorkflowRunInfo};
    PrLookup::Pr(Box::new(PrSummary {
        checks: CheckRollup {
            state: Some("FAILURE".into()),
            contexts: vec![
                CheckContextInfo {
                    name: "build".into(),
                    conclusion: "FAILURE".into(),
                    url: "https://github.com/o/r/runs/1".into(),
                },
                CheckContextInfo {
                    name: "test".into(),
                    conclusion: "SUCCESS".into(),
                    url: "https://github.com/o/r/runs/2".into(),
                },
            ],
        },
        pr_runs: vec![WorkflowRunInfo {
            workflow: "ci.yml".into(),
            run_number: 42,
            event: "push".into(),
            conclusion: Some("FAILURE".into()),
            created_at: Utc::now(),
            url: "https://github.com/o/r/actions/runs/42".into(),
        }],
        default_branch_runs: vec![WorkflowRunInfo {
            workflow: "release.yml".into(),
            run_number: 7,
            event: "push".into(),
            conclusion: Some("SUCCESS".into()),
            created_at: Utc::now(),
            url: "https://github.com/o/r/actions/runs/7".into(),
        }],
        ..sample_pr_summary(pr)
    }))
}

/// Targets as `ui::pr_targets` would report them: the PR header at row 0,
/// then rows further down the popup. Selection arithmetic only cares
/// about the sequence, so it is tested against plain data — the mapping
/// from a summary to these rows is `ui`'s to verify.
fn sample_targets() -> Vec<PrTarget> {
    [
        ("https://github.com/o/r/pull/1", 0u16),
        ("https://github.com/o/r/runs/1", 12),
        ("https://github.com/o/r/runs/2", 13),
        ("https://github.com/o/r/actions/runs/42", 16),
        ("https://github.com/o/r/actions/runs/7", 19),
    ]
    .into_iter()
    .map(|(url, line)| PrTarget {
        url: url.into(),
        line,
    })
    .collect()
}

#[test]
fn select_pr_target_wraps_and_snaps_scroll() {
    let mut app = two_repo_app();
    let targets = sample_targets();

    assert_eq!(app.pr.sel, 0);
    app.pr.select(1, &targets);
    assert_eq!(app.pr.sel, 1);
    assert_eq!(app.pr.scroll, targets[1].line);

    // Shift+Tab from the first row wraps to the last.
    app.pr.sel = 0;
    app.pr.select(-1, &targets);
    assert_eq!(app.pr.sel, targets.len() - 1);
    assert_eq!(app.pr.scroll, targets.last().unwrap().line);
}

#[test]
fn select_pr_target_is_a_noop_without_targets() {
    let mut app = two_repo_app();
    app.pr.select(1, &[]);
    assert_eq!(app.pr.sel, 0);
    assert_eq!(app.pr.scroll, 0);
}

#[test]
fn pr_selected_url_tracks_selection() {
    let mut app = two_repo_app();
    let targets = sample_targets();

    assert_eq!(
        app.pr.selected_url(&targets),
        Some("https://github.com/o/r/pull/1".to_string())
    );
    app.pr.select(1, &targets);
    assert_eq!(
        app.pr.selected_url(&targets),
        Some("https://github.com/o/r/runs/1".to_string())
    );
}

#[test]
fn pr_sel_resets_on_open_close_and_refresh() {
    let mut app = two_repo_app();
    let pr1 = PrRef {
        owner: "o".into(),
        repo: "r".into(),
        number: 1,
    };
    app.open_pr_summary(pr1.clone());
    app.pr
        .set_summary(&pr1, Ok(sample_pr_summary_with_checks(pr1.clone())));
    app.pr.select(1, &sample_targets());
    assert_eq!(app.pr.sel, 1);

    app.pr.refresh();
    assert_eq!(app.pr.sel, 0);
    assert!(app.pr.summary.is_none());

    app.pr
        .set_summary(&pr1, Ok(sample_pr_summary_with_checks(pr1.clone())));
    app.pr.select(1, &sample_targets());
    assert_eq!(app.pr.sel, 1);
    app.close_pr_summary();
    assert_eq!(app.pr.sel, 0);

    app.open_pr_summary(pr1.clone());
    app.pr
        .set_summary(&pr1.clone(), Ok(sample_pr_summary_with_checks(pr1)));
    app.pr.select(1, &sample_targets());
    assert_eq!(app.pr.sel, 1);
    let pr2 = PrRef {
        owner: "o".into(),
        repo: "r".into(),
        number: 2,
    };
    app.open_pr_summary(pr2);
    assert_eq!(app.pr.sel, 0);
}

// ---- comment thread cache (#107) ----

#[test]
fn load_comments_skips_the_fetch_when_the_issue_has_none() {
    let mut app = two_repo_app();
    app.selected = 1;
    let id = app.selected_issue().unwrap().id.clone();
    assert_eq!(app.repos[0].issues[0].comment_count, 0);

    // No request, and the pane shows a loaded-empty thread rather than
    // sitting on `None` waiting for a response that would never come.
    assert_eq!(app.load_comments(id), None);
    assert!(app.detail.comments.is_some());
    assert_eq!(app.detail.comment_count(), 0);
}

#[test]
fn load_comments_fetches_once_then_serves_from_cache() {
    let mut app = two_repo_app();
    app.selected = 1;
    app.repos[0].issues[0].comment_count = 2;
    let id = app.selected_issue().unwrap().id.clone();

    // First visit: a fetch is required and the pane waits.
    assert_eq!(app.load_comments(id.clone()), Some(id.clone()));
    assert!(app.detail.comments.is_none());

    app.cache_comments(id.clone(), vec![comment("c1", "one")]);

    // Second visit: served from cache, no request.
    assert_eq!(app.load_comments(id), None);
    assert_eq!(app.detail.comment_count(), 1);
}

#[test]
fn invalidate_comments_forces_the_next_load_to_refetch() {
    let mut app = two_repo_app();
    app.selected = 1;
    app.repos[0].issues[0].comment_count = 1;
    let id = app.selected_issue().unwrap().id.clone();
    app.cache_comments(id.clone(), vec![comment("c1", "one")]);
    assert_eq!(app.load_comments(id.clone()), None);

    app.invalidate_comments(&id);
    assert_eq!(app.load_comments(id.clone()), Some(id));
}

#[test]
fn set_data_clears_the_comment_cache() {
    let mut app = two_repo_app();
    app.selected = 1;
    app.repos[0].issues[0].comment_count = 1;
    let id = app.selected_issue().unwrap().id.clone();
    app.cache_comments(id.clone(), vec![comment("c1", "one")]);

    // A refetch can carry comments added elsewhere, so the cache goes.
    let repos = app.repos.clone();
    app.set_data(repos);
    assert!(app.comment_cache.is_empty());
    assert_eq!(app.load_comments(id.clone()), Some(id));
}

#[test]
fn switch_org_clears_the_comment_cache() {
    let mut app = two_repo_app();
    app.cache_comments("I_1".into(), vec![comment("c1", "one")]);
    app.switch_org("other-org".into());
    assert!(app.comment_cache.is_empty());
}

// ---- label-rank inference (#156) ----

fn labelled(number: u64, labels: &[&str]) -> Issue {
    let mut i = issue(number, "t", IssueState::Open);
    i.labels = labels
        .iter()
        .map(|n| crate::provider::types::Label {
            name: (*n).into(),
            ..Default::default()
        })
        .collect();
    i
}

fn one_repo(issues: Vec<Issue>) -> Vec<RepoIssues> {
    vec![RepoIssues {
        repo: "r".into(),
        repo_url: "u".into(),
        issues,
    }]
}

fn answers(pairs: &[(&str, Option<u8>)]) -> Result<HashMap<String, Option<u8>>, String> {
    Ok(pairs.iter().map(|(k, v)| (k.to_string(), *v)).collect())
}

#[test]
fn inference_asks_only_about_unresolved_labels_outside_the_convention() {
    let mut app = app_with(one_repo(vec![
        labelled(1, &["priority:high", "P0", "bug"]),
        labelled(2, &["bug", "P1"]),
    ]));
    // `priority:high` is ranked by the convention; each name is asked once.
    assert_eq!(
        app.begin_rank_inference(),
        Some(vec!["P0".into(), "P1".into(), "bug".into()])
    );
}

#[test]
fn inference_is_single_flight_until_the_answer_lands() {
    let mut app = app_with(one_repo(vec![labelled(1, &["P0"])]));
    assert!(app.begin_rank_inference().is_some());
    // A refresh landing mid-request must not ask for the same labels again.
    assert_eq!(app.begin_rank_inference(), None);
    app.apply_label_ranks("org", answers(&[("P0", Some(4))]));
    // Everything is resolved now, so there is nothing left to ask.
    assert_eq!(app.begin_rank_inference(), None);
}

#[test]
fn a_none_answer_is_remembered_so_the_label_is_not_asked_again() {
    let mut app = app_with(one_repo(vec![labelled(1, &["bug"])]));
    app.begin_rank_inference();
    app.apply_label_ranks("org", answers(&[("bug", None)]));
    app.set_data(one_repo(vec![labelled(1, &["bug"])]));
    assert_eq!(app.begin_rank_inference(), None);
}

#[test]
fn ranks_are_restamped_when_a_refresh_replaces_the_issues() {
    let mut app = app_with(one_repo(vec![labelled(1, &["P0"])]));
    app.begin_rank_inference();
    app.apply_label_ranks("org", answers(&[("P0", Some(4))]));
    assert_eq!(app.repos[0].issues[0].priority_rank(), 4);

    // The fetch hands back brand-new issues whose labels carry no rank.
    app.set_data(one_repo(vec![labelled(1, &["P0"])]));
    assert_eq!(
        app.repos[0].issues[0].priority_rank(),
        4,
        "an auto-refresh must not throw the inferred ranks away"
    );
}

#[test]
fn the_priority_sort_orders_a_p_number_repo_once_ranks_land() {
    let mut app = app_with(one_repo(vec![
        labelled(1, &["P2"]),
        labelled(2, &["P0"]),
        labelled(3, &["P1"]),
    ]));
    app.sort_key = SortKey::Priority;
    app.sort_desc = true;
    app.rebuild_rows();
    app.begin_rank_inference();
    app.apply_label_ranks(
        "org",
        answers(&[("P0", Some(4)), ("P1", Some(3)), ("P2", Some(2))]),
    );
    let order: Vec<u64> = app.repos[0].issues.iter().map(|i| i.number).collect();
    assert_eq!(order, vec![2, 3, 1]);
}

#[test]
fn a_rank_that_reorders_the_list_keeps_the_selection_on_the_same_issue() {
    let mut app = app_with(one_repo(vec![
        labelled(1, &["P2"]),
        labelled(2, &["P0"]),
        labelled(3, &["P1"]),
    ]));
    app.sort_key = SortKey::Priority;
    app.sort_desc = true;
    app.rebuild_rows();
    // Before ranks exist the order is by recency: #3, #2, #1. Once ranked it
    // is #2, #3, #1, so #3 moves from row 1 to row 2 — a stale index would
    // land on #2. (Selecting #1 proves nothing: it is last either way.)
    app.selected = app
        .rows
        .iter()
        .position(|r| {
            matches!(r, Row::Issue { repo_idx, issue_idx, .. }
                if app.repos[*repo_idx].issues[*issue_idx].number == 3)
        })
        .unwrap();
    app.begin_rank_inference();
    app.apply_label_ranks(
        "org",
        answers(&[("P0", Some(4)), ("P1", Some(3)), ("P2", Some(2))]),
    );
    assert_eq!(
        app.selected_issue().map(|i| i.number),
        Some(3),
        "the selection follows the issue, not the row index"
    );
}

#[test]
fn a_failure_sets_the_status_and_switches_inference_off_for_the_session() {
    let mut app = app_with(one_repo(vec![labelled(1, &["P0"])]));
    app.begin_rank_inference();
    app.apply_label_ranks("org", Err("TypeSafe returned 429 Too Many Requests".into()));
    let status = app.status.clone().unwrap();
    assert!(status.contains("priority ranks unavailable"), "{status}");
    assert!(status.contains("429"), "{status}");

    // No retry, even when a refresh brings a brand-new label.
    app.set_data(one_repo(vec![labelled(1, &["P0", "sev1"])]));
    assert_eq!(app.begin_rank_inference(), None);
}

#[test]
fn an_answer_for_another_org_is_dropped_and_leaves_the_newer_request_alone() {
    let mut app = app_with(one_repo(vec![labelled(1, &["P0"])]));
    app.begin_rank_inference();
    app.apply_label_ranks("some-other-org", answers(&[("P0", Some(4))]));
    assert_eq!(app.repos[0].issues[0].priority_rank(), 0, "not applied");
    // Still marked in flight: the request for *this* org has not landed.
    assert_eq!(app.begin_rank_inference(), None);
}

#[test]
fn switching_org_forgets_the_ranks_and_the_failure() {
    let mut app = app_with(one_repo(vec![labelled(1, &["P0"])]));
    app.begin_rank_inference();
    app.apply_label_ranks("org", Err("boom".into()));
    app.switch_org("other".into());
    app.set_data(one_repo(vec![labelled(1, &["P0"])]));
    assert_eq!(
        app.begin_rank_inference(),
        Some(vec!["P0".into()]),
        "a new org gets a fresh attempt"
    );
}

// ---- inferred priority write path (#162) ----

/// An `App` whose session ranks are `pairs`, for the option/strip-set helpers.
/// Ranks have no public setter — they arrive as answers — so they go in the
/// way the real thing does.
fn app_ranked(issues: Vec<Issue>, pairs: &[(&str, Option<u8>)]) -> App {
    let mut app = app_with(one_repo(issues));
    app.merge_label_ranks(pairs.iter().map(|(k, v)| (k.to_string(), *v)).collect());
    app
}

#[test]
fn one_priority_label_anywhere_means_the_repo_uses_the_convention() {
    assert!(repo_uses_priority_convention(&[
        repo_label("bug"),
        repo_label("P0"),
        repo_label("priority:low"),
    ]));
    // Ranked-looking names are not the convention, whatever a model thinks.
    assert!(!repo_uses_priority_convention(&[
        repo_label("P0"),
        repo_label("blocker"),
        repo_label("bug"),
    ]));
    assert!(!repo_uses_priority_convention(&[]));
}

#[test]
fn inferred_options_order_by_rank_and_leave_out_the_unranked() {
    let app = app_ranked(
        vec![labelled(1, &["P0"])],
        &[
            ("P0", Some(4)),
            ("blocker", Some(4)),
            ("P1", Some(3)),
            ("P3", Some(1)),
            ("bug", None),
        ],
    );
    let labels = vec![
        repo_label("bug"),
        repo_label("P0"),
        repo_label("P3"),
        repo_label("blocker"),
        repo_label("P1"),
        repo_label("docs"),
    ];
    assert_eq!(
        inferred_priority_set_options(&labels, &app.label_rank),
        vec!["\u{2014}", "P3", "P1", "P0", "blocker"],
        "low to urgent, alphabetical within a rank, unranked left out"
    );
}

#[test]
fn inferred_options_with_nothing_ranked_are_clear_only() {
    let app = app_with(one_repo(vec![]));
    assert_eq!(
        inferred_priority_set_options(&[repo_label("bug")], &app.label_rank),
        vec!["\u{2014}"]
    );
}

#[test]
fn options_are_convention_reads_the_list_the_user_saw() {
    assert!(options_are_convention(&[
        "\u{2014}".into(),
        "priority:low".into()
    ]));
    assert!(!options_are_convention(&[
        "\u{2014}".into(),
        "P1".into(),
        "blocker".into()
    ]));
    // `—` alone never reaches a commit, but it must not read as either.
    assert!(!options_are_convention(&["\u{2014}".into()]));
}

#[test]
fn ranked_label_set_strips_every_ranked_label_not_just_the_designated_one() {
    let app = app_ranked(
        vec![labelled(1, &["blocker", "sev2", "bug"])],
        &[("blocker", Some(4)), ("sev2", Some(3)), ("bug", None)],
    );
    let issue = &app.repos[0].issues[0];
    let (names, removed) = ranked_label_set(issue, Some("P1"));
    assert_eq!(names, vec!["bug", "P1"]);
    assert_eq!(removed, vec!["blocker", "sev2"]);
}

#[test]
fn ranked_label_set_never_reports_the_pick_as_removed() {
    let app = app_ranked(
        vec![labelled(1, &["P1", "bug"])],
        &[("P1", Some(3)), ("bug", None)],
    );
    let issue = &app.repos[0].issues[0];
    // Re-picking what the issue already has removes nothing, so no
    // confirmation is owed — and the label is not written twice.
    let (names, removed) = ranked_label_set(issue, Some("P1"));
    assert_eq!(names, vec!["P1", "bug"]);
    assert!(removed.is_empty());
}

#[test]
fn ranked_label_set_clearing_removes_the_ranked_labels_only() {
    let app = app_ranked(
        vec![labelled(1, &["blocker", "bug", "docs"])],
        &[("blocker", Some(4)), ("bug", None), ("docs", None)],
    );
    let issue = &app.repos[0].issues[0];
    let (names, removed) = ranked_label_set(issue, None);
    assert_eq!(names, vec!["bug", "docs"]);
    assert_eq!(removed, vec!["blocker"]);
}

#[test]
fn ranked_label_set_on_an_unranked_issue_removes_nothing() {
    let app = app_ranked(vec![labelled(1, &["bug"])], &[("bug", None)]);
    let issue = &app.repos[0].issues[0];
    let (names, removed) = ranked_label_set(issue, Some("P0"));
    assert_eq!(names, vec!["bug", "P0"]);
    assert!(
        removed.is_empty(),
        "nothing to lose, so nothing to confirm: {removed:?}"
    );
}

// ---- inferred labels in the priority filter picker (#164) ----

/// Two repos so the org-wide shape is real: repo `a` follows the convention,
/// repo `b` labels priority `P0`/`P1`/`P2`. Ranks are supplied as answers.
fn mixed_convention_app(ranks: &[(&str, Option<u8>)]) -> App {
    let mut app = app_with(vec![
        RepoIssues {
            repo: "a".into(),
            repo_url: "u".into(),
            issues: vec![
                labelled(1, &["priority:low", "priority:high"]),
                labelled(2, &["priority:urgent", "priority:medium"]),
            ],
        },
        RepoIssues {
            repo: "b".into(),
            repo_url: "u".into(),
            issues: vec![
                labelled(3, &["P0", "bug"]),
                labelled(4, &["P1"]),
                labelled(5, &["P2", "bug"]),
            ],
        },
    ]);
    app.merge_label_ranks(ranks.iter().map(|(k, v)| (k.to_string(), *v)).collect());
    app
}

const P_SCALE: &[(&str, Option<u8>)] = &[
    ("P0", Some(4)),
    ("P1", Some(3)),
    ("P2", Some(2)),
    ("bug", None),
];

#[test]
fn filter_picker_interleaves_inferred_labels_by_rank_convention_first_on_a_tie() {
    let mut app = mixed_convention_app(&[
        ("P0", Some(4)),
        ("P1", Some(3)),
        ("P2", Some(2)),
        ("P3", Some(1)),
        ("bug", None),
    ]);
    // Give repo b a rank-1 label so the tie-break with `low` is exercised.
    // Pushed by hand, so it must reach the picker vocabulary by hand too
    // (#230): real data arrives through `set_data`, which does both.
    let extra = labelled(6, &["P3"]);
    app.vocab.absorb_issue(&extra);
    app.repos[1].issues.push(extra);
    app.merge_label_ranks([("P3".to_string(), Some(1))].into());

    assert_eq!(
        app.compute_multi_options(FilterField::Priority),
        vec!["low", "P3", "medium", "P2", "high", "P1", "urgent", "P0"],
        "one low-to-urgent scale; on an equal rank the convention value leads"
    );
}

#[test]
fn filter_picker_is_unchanged_when_no_ranks_have_resolved() {
    // AC3: inference off means an empty ranks map. A bare `P0` must not
    // appear, and the convention entries keep today's order.
    let app = mixed_convention_app(&[]);
    assert_eq!(
        app.compute_multi_options(FilterField::Priority),
        vec!["low", "medium", "high", "urgent"]
    );
}

#[test]
fn filter_picker_is_not_gated_on_any_repo_using_the_convention() {
    // Repo `a` has `priority:*` labels, and repo `b` still gets its own
    // ranked labels listed — the gate guards the p-picker's write, and this
    // list is read-only and org-wide.
    let app = mixed_convention_app(P_SCALE);
    let opts = app.compute_multi_options(FilterField::Priority);
    for label in ["P0", "P1", "P2"] {
        assert!(opts.iter().any(|o| o == label), "{label} missing: {opts:?}");
    }
    assert!(opts.iter().any(|o| o == "low"), "convention lost: {opts:?}");
}

#[test]
fn a_label_answered_as_not_priority_never_appears() {
    let app = mixed_convention_app(P_SCALE);
    assert!(
        !app.compute_multi_options(FilterField::Priority)
            .iter()
            .any(|o| o == "bug")
    );
}

#[test]
fn a_convention_value_and_a_bare_label_of_the_same_text_are_one_entry() {
    // `priority:P1` yields the option `P1`, and a bare `P1` label elsewhere
    // ranked 3 yields the same text. `label_filter_matches` makes a filter of
    // `P1` match both, so two entries would be indistinguishable.
    let mut app = app_with(vec![
        RepoIssues {
            repo: "a".into(),
            repo_url: "u".into(),
            issues: vec![labelled(1, &["priority:P1", "priority:urgent"])],
        },
        RepoIssues {
            repo: "b".into(),
            repo_url: "u".into(),
            issues: vec![labelled(2, &["P1"])],
        },
    ]);
    app.merge_label_ranks([("P1".to_string(), Some(3))].into());

    assert_eq!(
        app.compute_multi_options(FilterField::Priority),
        vec!["P1", "urgent"],
        "one entry, ordered at the inferred rank 3 rather than dropped last"
    );
}

#[test]
fn an_unrecognised_convention_value_stays_last_when_inference_has_no_opinion() {
    // Same shape as `compute_priority_options_rank_order_unknown_last`, with
    // the resolver running but saying nothing about `P1`.
    let mut app = app_with(one_repo(vec![labelled(
        1,
        &["priority:urgent", "priority:medium", "priority:P1"],
    )]));
    app.merge_label_ranks([("bug".to_string(), None)].into());
    assert_eq!(
        app.compute_multi_options(FilterField::Priority),
        vec!["medium", "urgent", "P1"]
    );
}

#[test]
fn a_recognised_convention_value_keeps_its_rank_over_an_inferred_one() {
    // A bare `low` in repo b that a model reads as urgent (4) must not drag
    // repo a's declared `priority:low` (1) past `medium` (2). The inferred
    // rank has to *cross* another entry, or swapping which source wins would
    // change nothing and the test would prove nothing.
    let mut app = app_with(vec![
        RepoIssues {
            repo: "a".into(),
            repo_url: "u".into(),
            issues: vec![labelled(1, &["priority:low", "priority:medium"])],
        },
        RepoIssues {
            repo: "b".into(),
            repo_url: "u".into(),
            issues: vec![labelled(2, &["low"])],
        },
    ]);
    app.merge_label_ranks([("low".to_string(), Some(4))].into());
    assert_eq!(
        app.compute_multi_options(FilterField::Priority),
        vec!["low", "medium"]
    );
}

#[test]
fn selecting_an_inferred_label_filters_to_the_issues_carrying_it() {
    // AC2. Matching already compares label names directly; this pins that the
    // picker's value round-trips through it.
    let mut app = mixed_convention_app(P_SCALE);
    app.apply_multi_filter(FilterField::Priority, vec!["P0".into()]);

    let visible: Vec<u64> = app
        .rows
        .iter()
        .filter_map(|r| match r {
            Row::Issue {
                repo_idx,
                issue_idx,
                ..
            } => Some(app.repos[*repo_idx].issues[*issue_idx].number),
            Row::RepoHeader { .. }
            | Row::StatusHeader { .. }
            | Row::ProjectPr { .. }
            | Row::Context { .. } => None,
        })
        .collect();
    assert_eq!(visible, vec![3], "only the issue labelled P0");
}

// ---- ticket readiness (#160) ----

fn readiness_app() -> (App, String) {
    let mut app = app_with(one_repo(vec![labelled(1, &["bug"])]));
    app.selected = 1; // 0 = repo header, 1 = the issue
    let id = app.repos[0].issues[0].id.clone();
    (app, id)
}

fn some_readiness() -> Readiness {
    Readiness {
        specifics: 0.9,
        criteria: 0.9,
        actionable: 0.9,
        blocked: 0.1,
        duplicate: 0.1,
    }
}

#[test]
fn readiness_is_not_asked_for_until_the_comment_thread_has_settled() {
    let (mut app, _id) = readiness_app();
    // `blocked` and `duplicate` are answered from the comments, so judging on
    // the body alone would cache a wrong answer.
    assert_eq!(app.begin_readiness(), None, "no thread yet");

    let id = app.repos[0].issues[0].id.clone();
    app.cache_comments(id, Vec::new());
    assert!(app.begin_readiness().is_some(), "settled thread, empty");
}

#[test]
fn readiness_is_asked_for_once_per_issue() {
    let (mut app, id) = readiness_app();
    app.cache_comments(id.clone(), Vec::new());

    let (asked, _state, _hash) = app.begin_readiness().expect("first ask");
    assert_eq!(asked, id);
    assert_eq!(
        app.begin_readiness(),
        None,
        "a request is already out for this issue"
    );

    app.apply_readiness(id, 0, Ok(some_readiness()));
    assert_eq!(app.begin_readiness(), None, "already answered");
}

#[test]
fn a_move_places_the_returned_issue_and_the_selection_follows() {
    let mut app = two_repo_app();
    app.collapsed.clear();
    app.rebuild_rows();
    select_issue(&mut app, "I_1");
    let before = app.data_gen;
    // GitHub gives a transferred issue a new id and number.
    let moved = Issue {
        url: "https://github.com/o/beta/issues/9".into(),
        ..issue(9, "first bug", IssueState::Open)
    };
    assert!(app.apply_move("I_1", "beta", moved, std::time::Instant::now()));
    let ids = |repo: &str| -> Vec<String> {
        app.repos
            .iter()
            .find(|r| r.repo == repo)
            .unwrap()
            .issues
            .iter()
            .map(|i| i.id.clone())
            .collect()
    };
    assert!(!ids("alpha").contains(&"I_1".to_string()));
    assert!(ids("beta").contains(&"I_9".to_string()));
    assert_eq!(app.selected_issue().unwrap().id, "I_9");
    assert!(app.data_gen > before, "the snapshot saves the move");
}

#[test]
fn a_move_into_a_repo_not_loaded_creates_its_group() {
    let mut app = two_repo_app();
    let moved = Issue {
        url: "https://github.com/o/gamma/issues/1".into(),
        ..issue(10, "first bug", IssueState::Open)
    };
    app.apply_move("I_1", "gamma", moved, std::time::Instant::now());
    let g = app.repos.iter().find(|r| r.repo == "gamma").unwrap();
    assert_eq!(g.repo_url, "https://github.com/o/gamma");
    assert_eq!(g.issues[0].id, "I_10");
    let names: Vec<_> = app.repos.iter().map(|r| r.repo.as_str()).collect();
    assert_eq!(names, vec!["alpha", "beta", "gamma"], "name order kept");
}

#[test]
fn a_kept_judgement_is_reused_next_session_until_its_source_changes() {
    let tmp = tempfile::tempdir().unwrap();
    let path = crate::cache::answers::readiness_path(tmp.path());
    let session = || {
        let (mut app, id) = readiness_app();
        app.readiness
            .set_disk(crate::cache::answers::ReadinessCache::load(path.clone()));
        app.cache_comments(id.clone(), Vec::new());
        (app, id)
    };

    let (mut first, id) = session();
    let (_, _, hash) = first.begin_readiness().expect("nothing kept yet");
    first.apply_readiness(id.clone(), hash, Ok(some_readiness()));

    // Next start: same title, body and thread, so nothing is sent.
    let (mut second, _) = session();
    assert_eq!(second.begin_readiness(), None);
    assert_eq!(second.selected_readiness(), Some(&some_readiness()));

    // The body was edited since: the kept answer no longer applies.
    let (mut third, _) = session();
    third.readiness.clear();
    third.repos[0].issues[0].body = "edited".into();
    assert!(third.begin_readiness().is_some());
}

#[test]
fn a_landed_judgement_is_shown_against_its_own_issue() {
    let (mut app, id) = readiness_app();
    app.cache_comments(id.clone(), Vec::new());
    app.begin_readiness();
    app.apply_readiness(id, 0, Ok(some_readiness()));
    assert_eq!(app.selected_readiness(), Some(&some_readiness()));
}

#[test]
fn a_failed_judgement_stops_asking_and_says_nothing() {
    let (mut app, id) = readiness_app();
    app.cache_comments(id.clone(), Vec::new());
    app.begin_readiness();
    app.apply_readiness(id, 0, Err("TypeSafe returned 429".into()));

    assert!(app.readiness.has_failed());
    assert_eq!(app.begin_readiness(), None, "no retry storm");
    assert!(app.selected_readiness().is_none());
    // Unlike the label-rank failure, this sets no status: a missing badge is
    // not actionable and must not displace a real message.
    assert_eq!(app.status, None);
}

#[test]
fn the_comment_thread_and_its_judgement_are_invalidated_together() {
    let (mut app, id) = readiness_app();
    app.cache_comments(id.clone(), Vec::new());
    app.begin_readiness();
    app.apply_readiness(id.clone(), 0, Ok(some_readiness()));

    // Editing the body or adding a comment invalidates the thread; the
    // judgement was derived from it, so it goes too.
    app.invalidate_comments(&id);
    assert!(app.selected_readiness().is_none());
    assert!(
        app.begin_readiness().is_none(),
        "and cannot be re-asked until the thread settles again"
    );
}

#[test]
fn fresh_data_clears_judgements_and_the_failure() {
    let (mut app, id) = readiness_app();
    app.cache_comments(id.clone(), Vec::new());
    app.begin_readiness();
    app.apply_readiness(id, 0, Err("boom".into()));

    app.set_data(one_repo(vec![labelled(1, &["bug"])]));
    assert!(
        !app.readiness.has_failed(),
        "a refetch deserves a fresh attempt"
    );
    assert!(app.selected_readiness().is_none());
}

#[test]
fn switching_org_clears_judgements() {
    let (mut app, id) = readiness_app();
    app.cache_comments(id.clone(), Vec::new());
    app.begin_readiness();
    app.apply_readiness(id, 0, Ok(some_readiness()));

    app.switch_org("other".into());
    app.set_data(one_repo(vec![labelled(1, &["bug"])]));
    assert!(app.selected_readiness().is_none());
}

#[test]
fn the_state_sent_is_the_selected_issues_own_text() {
    let mut app = app_with(one_repo(vec![labelled(1, &["bug"])]));
    app.repos[0].issues[0].title = "Upgrade Calico".into();
    app.repos[0].issues[0].body = "steps to reproduce".into();
    app.rebuild_rows();
    app.selected = 1;
    let id = app.repos[0].issues[0].id.clone();
    app.cache_comments(
        id,
        vec![crate::provider::types::Comment {
            id: "c1".into(),
            author: "a".into(),
            created_at: Utc::now(),
            body: "blocked on #184".into(),
        }],
    );

    let (_id, state, _hash) = app.begin_readiness().expect("ask");
    assert_eq!(state["title"], "Upgrade Calico");
    assert_eq!(state["body"], "steps to reproduce");
    assert_eq!(state["recent_comments"][0], "blocked on #184");
}

// ---- semantic search (#158) ----

/// Two repos: `a` holds a disk issue and an unrelated one; `b` holds a disk
/// issue too. No title contains the query words, so any hit is semantic.
fn search_app() -> App {
    app_with(vec![
        RepoIssues {
            repo: "a".into(),
            repo_url: "u".into(),
            issues: vec![
                issue(1, "PVC read-only on k8s02", IssueState::Open),
                issue(2, "Update the help pane", IssueState::Open),
            ],
        },
        RepoIssues {
            repo: "b".into(),
            repo_url: "u".into(),
            issues: vec![issue(3, "Jiva replica crash-loops", IssueState::Open)],
        },
    ])
}

fn shown(app: &App) -> Vec<u64> {
    app.rows
        .iter()
        .filter_map(|r| match r {
            Row::Issue {
                repo_idx,
                issue_idx,
                ..
            } => Some(app.repos[*repo_idx].issues[*issue_idx].number),
            Row::RepoHeader { .. }
            | Row::StatusHeader { .. }
            | Row::ProjectPr { .. }
            | Row::Context { .. } => None,
        })
        .collect()
}

fn hit_ids(ids: &[&str]) -> HashSet<String> {
    ids.iter().map(|s| s.to_string()).collect()
}

/// Answers that make exactly `ids` hits: each scored well above the bar.
fn hits(ids: &[&str]) -> HashMap<String, f64> {
    ids.iter().map(|s| (s.to_string(), 0.95)).collect()
}

const QUERY: &str = "persistent disks becoming unwritable";

#[test]
fn a_semantic_hit_widens_the_text_match() {
    let mut app = search_app();
    app.set_text_filter(QUERY.into());
    app.rebuild_rows();
    assert!(
        shown(&app).is_empty(),
        "no substring hit for a natural-language query"
    );

    let (g, _, _) = app.begin_semantic_search().expect("worth searching");
    app.apply_semantic_search(g, Ok(hits(&["I_1", "I_3"])));
    assert_eq!(shown(&app), vec![1, 3]);
}

#[test]
fn kept_search_answers_are_not_sent_again_next_session() {
    let tmp = tempfile::tempdir().unwrap();
    let path = crate::cache::answers::search_path(tmp.path());
    let session = || {
        let mut app = search_app();
        app.search_disk = crate::cache::answers::SearchCache::load(path.clone());
        app.set_text_filter(QUERY.into());
        app.rebuild_rows();
        app
    };

    let mut first = session();
    let (g, _, sent) = first.begin_semantic_search().unwrap();
    let all = sent.len();
    let mut scores = hits(&["I_1", "I_3"]);
    for c in &sent {
        scores.entry(c.id.clone()).or_insert(0.05);
    }
    first.apply_semantic_search(g, Ok(scores));

    // Same query, same issues: settled from disk, nothing sent.
    let mut second = session();
    assert!(second.begin_semantic_search().is_none());
    assert_eq!(shown(&second), vec![1, 3]);

    // One issue edited: only it is sent, and the kept hits still count.
    let mut third = session();
    let two = third
        .repos
        .iter_mut()
        .flat_map(|r| r.issues.iter_mut())
        .find(|i| i.number == 2)
        .unwrap();
    two.body = "now about unwritable disks".into();
    let edited = two.id.clone();
    let (g, _, sent) = third.begin_semantic_search().unwrap();
    assert_eq!(
        sent.iter().map(|c| c.id.clone()).collect::<Vec<_>>(),
        vec![edited.clone()]
    );
    assert!(all > 1);
    third.apply_semantic_search(g, Ok(hits(&[edited.as_str()])));
    let mut now = shown(&third);
    now.sort_unstable();
    assert_eq!(now, vec![1, 2, 3]);
}

#[test]
fn substring_hits_still_show_alongside_semantic_ones() {
    let mut app = search_app();
    app.set_text_filter("help".into());
    let (g, _, _) = app.begin_semantic_search().unwrap();
    app.apply_semantic_search(g, Ok(hits(&["I_3"])));
    assert_eq!(shown(&app), vec![2, 3], "the substring hit is never lost");
}

/// A semantic hit must not bypass a filter that lives inside
/// `Filters::matches`. The repo test below cannot catch that: the repo filter is
/// applied per repo in `rebuild_rows`, outside `matches`, so a hit that
/// short-circuited `matches` would still be hidden by it. Author is inside.
#[test]
fn a_semantic_hit_does_not_bypass_a_filter_inside_matches() {
    let mut app = search_app();
    app.set_text_filter(QUERY.into());
    let (g, _, _) = app.begin_semantic_search().expect("worth searching");
    app.apply_semantic_search(g, Ok(hits(&["I_1", "I_3"])));
    assert_eq!(shown(&app), vec![1, 3]);
    // Now narrow by a filter inside `matches`. (It admits no candidates, so it
    // would send nothing — the hits are the ones that already landed.)
    app.filters.author = "someone-else".into();
    app.rebuild_rows();
    assert!(
        shown(&app).is_empty(),
        "every issue is by pgmac, so none may show"
    );
}

/// Semantic hits widen only the text condition — every other filter applies.
#[test]
fn a_semantic_hit_does_not_bypass_another_filter() {
    let mut app = search_app();
    app.filters.repo = "a".into();
    app.set_text_filter(QUERY.into());
    let (g, _, _) = app.begin_semantic_search().unwrap();
    // A hit in repo b, outside the repo filter, must stay hidden.
    app.apply_semantic_search(g, Ok(hits(&["I_1", "I_3"])));
    assert_eq!(shown(&app), vec![1]);
}

#[test]
fn candidates_are_what_every_other_filter_admits() {
    let mut app = search_app();
    app.filters.repo = "a".into();
    app.set_text_filter(QUERY.into());
    let (_, query, cands) = app.begin_semantic_search().unwrap();
    assert_eq!(query, QUERY);
    // Order follows the list's sort, so compare as a set.
    let mut ids: Vec<&str> = cands.iter().map(|c| c.id.as_str()).collect();
    ids.sort_unstable();
    assert_eq!(
        ids,
        vec!["I_1", "I_2"],
        "repo b is excluded; the text is not applied"
    );
}

#[test]
fn the_state_filter_limits_candidates() {
    let mut app = search_app();
    app.repos[1].issues[0].state = IssueState::Closed;
    app.set_text_filter(QUERY.into());
    let (_, _, cands) = app.begin_semantic_search().unwrap();
    assert!(
        !cands.iter().any(|c| c.id == "I_3"),
        "closed, and the view is open-only"
    );
}

#[test]
fn empty_and_bare_number_queries_send_nothing() {
    let mut app = search_app();
    for q in ["", "3", "#3"] {
        app.set_text_filter(q.into());
        assert!(app.begin_semantic_search().is_none(), "{q:?}");
    }
}

#[test]
fn asking_again_for_the_same_query_and_candidates_sends_nothing() {
    let mut app = search_app();
    app.set_text_filter(QUERY.into());
    assert!(app.begin_semantic_search().is_some());
    assert!(
        app.begin_semantic_search().is_none(),
        "already judged, even while in flight"
    );
}

/// The deviation from the plan: relaxing a filter exposes issues never judged
/// for this query, so it must search again.
#[test]
fn relaxing_a_filter_searches_the_newly_exposed_issues() {
    let mut app = search_app();
    app.filters.repo = "a".into();
    app.set_text_filter(QUERY.into());
    app.begin_semantic_search().unwrap();

    app.filters.repo.clear();
    let (_, _, cands) = app
        .begin_semantic_search()
        .expect("repo b's issue was never judged");
    assert_eq!(
        cands.len(),
        3,
        "the whole candidate set is re-sent, at measured shape"
    );
}

#[test]
fn narrowing_a_filter_sends_nothing() {
    let mut app = search_app();
    app.set_text_filter(QUERY.into());
    app.begin_semantic_search().unwrap();
    app.filters.repo = "a".into();
    assert!(
        app.begin_semantic_search().is_none(),
        "every remaining candidate was already judged"
    );
}

#[test]
fn changing_the_text_clears_the_hits_even_if_nothing_is_sent() {
    let mut app = search_app();
    app.set_text_filter(QUERY.into());
    let (g, _, _) = app.begin_semantic_search().unwrap();
    app.apply_semantic_search(g, Ok(hits(&["I_1"])));
    // A bare number is never sent, so stale hits must not linger to widen it.
    app.set_text_filter("#2".into());
    app.rebuild_rows();
    assert_eq!(shown(&app), vec![2]);
    assert!(app.filters.semantic_hits.is_empty());
}

#[test]
fn a_response_for_an_older_query_is_dropped() {
    let mut app = search_app();
    app.set_text_filter(QUERY.into());
    let (g, _, _) = app.begin_semantic_search().unwrap();
    app.set_text_filter("something else entirely".into());
    app.apply_semantic_search(g, Ok(hits(&["I_1"])));
    assert!(app.filters.semantic_hits.is_empty());
}

#[test]
fn a_response_after_clearing_the_filters_is_dropped() {
    let mut app = search_app();
    app.set_text_filter(QUERY.into());
    let (g, _, _) = app.begin_semantic_search().unwrap();
    app.clear_filters();
    app.apply_semantic_search(g, Ok(hits(&["I_1"])));
    assert!(app.filters.semantic_hits.is_empty());
}

/// Generations only ever increase: resetting on an org switch must not let a
/// new search reuse a number an old in-flight response still carries.
#[test]
fn a_reset_never_reuses_a_generation() {
    let mut app = search_app();
    app.set_text_filter(QUERY.into());
    let (old, _, _) = app.begin_semantic_search().unwrap();
    app.reset_search();
    app.set_text_filter(QUERY.into());
    let (new, _, _) = app.begin_semantic_search().unwrap();
    assert!(new > old);
    app.apply_semantic_search(old, Ok(hits(&["I_2"])));
    assert!(
        app.filters.semantic_hits.is_empty(),
        "the old response is stale"
    );
}

#[test]
fn a_landed_answer_replaces_the_hits() {
    let mut app = search_app();
    app.filters.repo = "a".into();
    app.set_text_filter(QUERY.into());
    let (g, _, _) = app.begin_semantic_search().unwrap();
    app.apply_semantic_search(g, Ok(hits(&["I_1"])));
    app.filters.repo.clear();
    let (g, _, _) = app.begin_semantic_search().unwrap();
    app.apply_semantic_search(g, Ok(hits(&["I_3"])));
    assert_eq!(app.filters.semantic_hits, hit_ids(&["I_3"]));
}

#[test]
fn a_failure_latches_off_and_keeps_substring_results() {
    let mut app = search_app();
    app.set_text_filter("help".into());
    let (g, _, _) = app.begin_semantic_search().unwrap();
    app.apply_semantic_search(g, Err("TypeSafe returned 429".into()));
    assert!(app.search.has_failed());
    assert!(
        app.status
            .as_deref()
            .unwrap_or_default()
            .contains("semantic search off")
    );
    app.rebuild_rows();
    assert_eq!(shown(&app), vec![2], "substring still works");
    app.set_text_filter(QUERY.into());
    assert!(app.begin_semantic_search().is_none(), "no retry storm");
}

/// Both places that set the text filter go through `set_text_filter`, so both
/// clear stale hits and both can trigger a search. The ticket named only `/`.
#[test]
fn both_text_entry_points_clear_hits_and_can_search() {
    for kind in [
        InputKind::FilterField(FilterField::Text),
        InputKind::FilterField(FilterField::Text),
    ] {
        let mut app = search_app();
        app.filters.semantic_hits = hit_ids(&["I_1"]);
        app.apply_filter_input(kind, QUERY);
        assert_eq!(app.filters.text, QUERY, "{kind:?}");
        assert!(
            app.filters.semantic_hits.is_empty(),
            "{kind:?}: stale hits cleared"
        );
        assert!(
            app.begin_semantic_search().is_some(),
            "{kind:?}: can search"
        );
    }
}

// ---- semantic-search indicator (#184) ----

use crate::tui::app::search::SemanticIndicator;
use crate::typesafe::Status;

/// `search_app` with the issue-text consent and key both present.
fn consenting_search_app() -> App {
    let mut app = search_app();
    app.typesafe = Status::new(false, true, Some("key"));
    app
}

#[test]
fn the_indicator_says_nothing_without_the_consent_and_key() {
    for status in [
        Status::default(),
        Status::new(false, true, None),       // flag, no key
        Status::new(false, false, Some("k")), // key, no flag
        Status::new(true, false, Some("k")),  // the *other* flag
    ] {
        let mut app = search_app();
        app.typesafe = status;
        app.set_text_filter(QUERY.into());
        let (g, _, _) = app.begin_semantic_search().expect("worth searching");
        app.apply_semantic_search(g, Ok(hits(&["I_1"])));
        assert_eq!(app.semantic_indicator(), None, "{status:?}");
    }
}

#[test]
fn the_indicator_says_nothing_for_a_query_that_is_never_sent() {
    for q in ["", "#123", "123", "  "] {
        let mut app = consenting_search_app();
        app.set_text_filter(q.into());
        assert_eq!(app.semantic_indicator(), None, "{q:?}");
    }
}

#[test]
fn the_indicator_follows_a_search_from_asking_to_answered() {
    let mut app = consenting_search_app();
    app.set_text_filter(QUERY.into());
    assert_eq!(
        app.semantic_indicator(),
        None,
        "typed, nothing asked yet — no claim"
    );

    let (g, _, _) = app.begin_semantic_search().unwrap();
    assert_eq!(app.semantic_indicator(), Some(SemanticIndicator::Searching));

    app.apply_semantic_search(g, Ok(hits(&["I_1", "I_3"])));
    assert_eq!(app.semantic_indicator(), Some(SemanticIndicator::Added(2)));
}

#[test]
fn zero_added_is_reported_not_hidden() {
    let mut app = consenting_search_app();
    app.set_text_filter(QUERY.into());
    let (g, _, _) = app.begin_semantic_search().unwrap();
    app.apply_semantic_search(g, Ok(HashMap::new()));
    assert_eq!(app.semantic_indicator(), Some(SemanticIndicator::Added(0)));
}

/// "+N" is what semantic search added — not every hit. A hit the substring
/// match already showed adds nothing.
#[test]
fn added_counts_only_what_the_substring_match_did_not_show() {
    let mut app = consenting_search_app();
    app.set_text_filter("help".into()); // substring-matches #2
    let (g, _, _) = app.begin_semantic_search().unwrap();
    app.apply_semantic_search(g, Ok(hits(&["I_1", "I_2"])));
    assert_eq!(app.semantic_indicator(), Some(SemanticIndicator::Added(1)));
    let mut on_screen = shown(&app);
    on_screen.sort_unstable(); // list order follows the sort key
    assert_eq!(on_screen, vec![1, 2]);
}

/// A hit hidden by another filter is not "added" — it is not on screen.
#[test]
fn added_does_not_count_a_hit_another_filter_hides() {
    let mut app = consenting_search_app();
    app.filters.repo = "a".into();
    app.set_text_filter(QUERY.into());
    let (g, _, _) = app.begin_semantic_search().unwrap();
    app.apply_semantic_search(g, Ok(hits(&["I_1", "I_3"])));
    assert_eq!(
        app.semantic_indicator(),
        Some(SemanticIndicator::Added(1)),
        "I_3 is in repo b, outside the repo filter"
    );
}

#[test]
fn a_new_query_drops_the_previous_count() {
    let mut app = consenting_search_app();
    app.set_text_filter(QUERY.into());
    let (g, _, _) = app.begin_semantic_search().unwrap();
    app.apply_semantic_search(g, Ok(hits(&["I_1"])));
    assert!(app.semantic_indicator().is_some());

    app.set_text_filter("something else entirely".into());
    assert_eq!(
        app.semantic_indicator(),
        None,
        "the +N belonged to the old query"
    );
}

/// An overtaken response must not turn "searching…" into a count that belongs
/// to an earlier query.
#[test]
fn a_stale_response_leaves_the_indicator_searching() {
    let mut app = consenting_search_app();
    app.set_text_filter(QUERY.into());
    let (old, _, _) = app.begin_semantic_search().unwrap();
    app.set_text_filter("a different question".into());
    let (_new, _, _) = app.begin_semantic_search().unwrap();

    app.apply_semantic_search(old, Ok(hits(&["I_1"])));
    assert_eq!(app.semantic_indicator(), Some(SemanticIndicator::Searching));
}

#[test]
fn a_failure_shows_off_with_a_short_first_line_reason() {
    let mut app = consenting_search_app();
    app.set_text_filter(QUERY.into());
    let (g, _, _) = app.begin_semantic_search().unwrap();
    app.apply_semantic_search(
        g,
        Err(
            "TypeSafe returned 429 Too Many Requests — slow down and try again later\nsecond line"
                .into(),
        ),
    );
    let Some(SemanticIndicator::Off(why)) = app.semantic_indicator() else {
        panic!("expected off, got {:?}", app.semantic_indicator());
    };
    assert!(why.starts_with("TypeSafe returned 429"), "{why}");
    assert!(why.ends_with('…'), "cut to fit: {why}");
    assert!(why.chars().count() <= 30, "{why}");
    assert!(!why.contains("second line"));
}

#[test]
fn switching_org_clears_the_failure_and_the_indicator() {
    let mut app = consenting_search_app();
    app.set_text_filter(QUERY.into());
    let (g, _, _) = app.begin_semantic_search().unwrap();
    app.apply_semantic_search(g, Err("boom".into()));
    assert!(matches!(
        app.semantic_indicator(),
        Some(SemanticIndicator::Off(_))
    ));

    app.switch_org("other".into());
    app.set_text_filter(QUERY.into());
    assert_eq!(
        app.semantic_indicator(),
        None,
        "a fresh attempt, nothing said"
    );
}

// ---- help (#184) ----

/// One issue, selected, in the detail pane with a readiness verdict landed.
fn help_app_with_badge() -> App {
    let (mut app, id) = readiness_app();
    app.detail.open = true;
    app.focus = Focus::Detail;
    app.apply_readiness(id, 0, Ok(some_readiness()));
    app
}

#[test]
fn f1_context_picks_the_page_for_where_you_are() {
    let mut app = help_app_with_badge();
    let at = |app: &mut App, mode: Mode| {
        app.mode = mode;
        app.context_topic()
    };

    // The list, and the detail pane with a badge.
    app.focus = Focus::List;
    assert_eq!(at(&mut app, Mode::Normal), HelpTopic::Keys);
    app.focus = Focus::Detail;
    assert_eq!(at(&mut app, Mode::Normal), HelpTopic::Readiness);

    // Detail focused but nothing judged yet: no badge, so the keys.
    let (mut bare, _) = readiness_app();
    bare.detail.open = true;
    bare.focus = Focus::Detail;
    assert_eq!(bare.context_topic(), HelpTopic::Keys);

    // Searching and the filter editor's text field.
    assert_eq!(
        at(
            &mut app,
            Mode::Input(InputKind::FilterField(FilterField::Text))
        ),
        HelpTopic::Search
    );
    assert_eq!(
        at(
            &mut app,
            Mode::Input(InputKind::FilterField(FilterField::Text))
        ),
        HelpTopic::Search
    );
    app.filter_menu_field = FilterField::Text;
    assert_eq!(at(&mut app, Mode::FilterMenu), HelpTopic::Search);

    // The filter editor's priority field and the priority pickers.
    app.filter_menu_field = FilterField::Priority;
    assert_eq!(at(&mut app, Mode::FilterMenu), HelpTopic::Priority);
    assert_eq!(
        at(&mut app, Mode::SelectFieldMulti(FilterField::Priority)),
        HelpTopic::Priority
    );
    assert_eq!(at(&mut app, Mode::PrioritySet), HelpTopic::Priority);
    assert_eq!(at(&mut app, Mode::ConfirmPriority), HelpTopic::Priority);

    // Everything else falls back to the keys.
    app.filter_menu_field = FilterField::Assignee;
    assert_eq!(at(&mut app, Mode::FilterMenu), HelpTopic::Keys);
    assert_eq!(
        at(&mut app, Mode::SelectFieldMulti(FilterField::Assignee)),
        HelpTopic::Keys
    );
    assert_eq!(at(&mut app, Mode::Input(InputKind::Title)), HelpTopic::Keys);
    assert_eq!(at(&mut app, Mode::ConfirmState), HelpTopic::Keys);
    assert_eq!(at(&mut app, Mode::CommentEditor), HelpTopic::Keys);
}

/// The context table names filter rows by index; this fails if the editor's
/// rows are reordered, rather than help silently opening the wrong page.
#[test]
fn the_context_table_still_points_at_the_right_filter_rows() {
    assert_eq!(FilterField::ALL[0].label(), "text");
    assert_eq!(FilterField::ALL[5].label(), "priority");
}

/// Closing returns to the exact mode help was opened from, so `F1` in the
/// middle of typing a search does not lose the search.
#[test]
fn closing_help_returns_to_a_half_typed_search() {
    let mut app = search_app();
    app.mode = Mode::Input(InputKind::FilterField(FilterField::Text));
    app.input.buffer = "half typed".into();
    app.input.cursor = 4;

    app.toggle_help();
    assert_eq!(app.mode, Mode::Help(HelpTopic::Search));
    app.close_help();

    assert_eq!(
        app.mode,
        Mode::Input(InputKind::FilterField(FilterField::Text))
    );
    assert_eq!(app.input.buffer, "half typed");
    assert_eq!(app.input.cursor, 4);
}

#[test]
fn f1_toggles_and_a_second_open_never_makes_help_its_own_return_point() {
    let mut app = search_app();
    app.toggle_help();
    assert!(matches!(app.mode, Mode::Help(_)));
    app.toggle_help();
    assert_eq!(app.mode, Mode::Normal);

    app.mode = Mode::ConfirmState;
    app.open_help(HelpTopic::Keys);
    app.open_help(HelpTopic::TypeSafe); // e.g. switching page
    app.close_help();
    assert_eq!(app.mode, Mode::ConfirmState);
}

#[test]
fn session_help_returns_to_the_session() {
    let mut app = search_app();
    app.mode = Mode::Harness;
    app.open_session_help();
    assert!(app.help_is_session());
    app.close_help();
    assert_eq!(app.mode, Mode::Harness);

    app.mode = Mode::Normal;
    app.open_help(HelpTopic::Keys);
    assert!(!app.help_is_session(), "list help is not the session table");
}

#[test]
fn pages_cycle_both_ways_and_start_at_the_top() {
    let mut app = search_app();
    app.open_help(HelpTopic::TypeSafe);
    app.help.scroll = 9;
    app.help_switch(1);
    assert_eq!(app.mode, Mode::Help(HelpTopic::Keys), "wraps forward");
    assert_eq!(app.help.scroll, 0, "a new page starts at the top");
    app.help_switch(-1);
    assert_eq!(app.mode, Mode::Help(HelpTopic::TypeSafe), "wraps back");

    let mut seen = Vec::new();
    app.open_help(HelpTopic::Keys);
    for _ in 0..HelpTopic::ALL.len() {
        if let Mode::Help(t) = app.mode {
            seen.push(t);
        }
        app.help_switch(1);
    }
    assert_eq!(seen, HelpTopic::ALL, "every page is on the strip, in order");
}

#[test]
fn help_scroll_is_clamped_to_the_page() {
    let mut s = HelpState::default();
    s.scroll_by(-5, 10);
    assert_eq!(s.scroll, 0);
    s.scroll_by(7, 10);
    s.scroll_by(7, 10);
    assert_eq!(s.scroll, 10);
    s.scroll_by(-3, 10);
    assert_eq!(s.scroll, 7);
}

fn status_of(app: &App, topic: HelpTopic) -> Vec<(&'static str, String, Tone)> {
    app.help_status(topic)
        .into_iter()
        .map(|l| (l.label, l.value, l.tone))
        .collect()
}

#[test]
fn every_feature_page_opens_with_its_own_status_line_and_keys_with_none() {
    let app = search_app();
    assert!(app.help_status(HelpTopic::Keys).is_empty());
    for (topic, label) in [
        (HelpTopic::Search, "semantic search"),
        (HelpTopic::Readiness, "readiness badge"),
        (HelpTopic::Priority, "priority ranks"),
    ] {
        let rows = status_of(&app, topic);
        assert_eq!(rows.len(), 1, "{topic:?}");
        assert_eq!(rows[0].0, label);
    }
    let all = status_of(&app, HelpTopic::TypeSafe);
    let labels: Vec<&str> = all.iter().map(|r| r.0).collect();
    assert_eq!(
        labels,
        [
            "TYPESAFE_API_KEY",
            "send_issue_text",
            "infer_priority_ranks",
            "semantic search",
            "readiness badge",
            "priority ranks"
        ]
    );
}

#[test]
fn status_names_the_setting_that_is_missing() {
    let mut app = search_app();

    // Nothing configured: the flag is named, not the key — the flag is the
    // choice the user makes.
    app.typesafe = Status::new(false, false, None);
    let rows = status_of(&app, HelpTopic::TypeSafe);
    assert_eq!(rows[0], ("TYPESAFE_API_KEY", "not set".into(), Tone::Off));
    assert_eq!(rows[1], ("send_issue_text", "false".into(), Tone::Off));
    assert_eq!(
        rows[3],
        (
            "semantic search",
            "off — send_issue_text is false".into(),
            Tone::Off
        )
    );
    assert_eq!(
        rows[5],
        (
            "priority ranks",
            "off — infer_priority_ranks is false".into(),
            Tone::Off
        )
    );

    // Flag set, key missing.
    app.typesafe = Status::new(true, true, None);
    let rows = status_of(&app, HelpTopic::TypeSafe);
    assert_eq!(rows[3].1, "off — TYPESAFE_API_KEY is not set");
    assert_eq!(rows[5].1, "off — TYPESAFE_API_KEY is not set");

    // Both.
    app.typesafe = Status::new(true, true, Some("k"));
    let rows = status_of(&app, HelpTopic::TypeSafe);
    assert_eq!(rows[0], ("TYPESAFE_API_KEY", "set".into(), Tone::On));
    for row in &rows[3..] {
        assert_eq!(row.1, "on", "{}", row.0);
        assert_eq!(row.2, Tone::On, "{}", row.0);
    }
}

/// The two flags are independent: one on must not read as the other on.
#[test]
fn status_keeps_the_two_flags_independent() {
    let mut app = search_app();
    app.typesafe = Status::new(false, true, Some("k"));
    let rows = status_of(&app, HelpTopic::TypeSafe);
    assert_eq!(rows[3].1, "on", "semantic search");
    assert_eq!(rows[4].1, "on", "readiness");
    assert!(
        rows[5].1.starts_with("off"),
        "priority ranks: {}",
        rows[5].1
    );
}

#[test]
fn status_reports_a_failure_and_how_it_recovers() {
    let mut app = consenting_search_app();
    app.set_text_filter(QUERY.into());
    let (g, _, _) = app.begin_semantic_search().unwrap();
    app.apply_semantic_search(g, Err("boom".into()));

    let rows = status_of(&app, HelpTopic::Search);
    assert_eq!(rows[0].2, Tone::Failed);
    assert!(rows[0].1.contains("switching org"), "{}", rows[0].1);

    // The badge fails independently, and recovers on the next refresh.
    let (mut r, id) = readiness_app();
    r.typesafe = Status::new(false, true, Some("k"));
    r.apply_readiness(id, 0, Err("x".into()));
    let rows = status_of(&r, HelpTopic::Readiness);
    assert_eq!(rows[0].2, Tone::Failed);
    assert!(rows[0].1.contains("next refresh"), "{}", rows[0].1);
}

#[test]
fn editor_viewport_top_is_stable_when_cursor_moves_up_inside_it() {
    use crate::tui::layout::scroll_top;
    // Cursor walks down a 20-row buffer through a 5-row viewport, then up.
    let mut top = 0;
    for cur in 0..20 {
        top = scroll_top(top, cur, 5, 20);
    }
    assert_eq!(top, 15);
    for cur in (15..19).rev() {
        assert_eq!(scroll_top(top, cur, 5, 20), 15, "cursor at {cur}");
    }
    assert_eq!(scroll_top(top, 14, 5, 20), 14);
}

// ---- In-place patches after a mutation (#196) ----

fn later(issue: &Issue, mins: i64) -> Issue {
    let mut i = issue.clone();
    i.updated_at = issue.updated_at + chrono::Duration::minutes(mins);
    i
}

#[test]
fn patch_replaces_only_the_matching_issue() {
    let mut app = two_repo_app();
    select_issue(&mut app, "I_1");
    let mut patched = later(&labelled(1, &["wontfix"]), 1);
    patched.title = "first bug".into();

    assert!(app.patch_issue(patched));

    let one = &app.repos[0].issues.iter().find(|i| i.id == "I_1").unwrap();
    assert_eq!(one.labels[0].name, "wontfix");
    let two = &app.repos[0].issues.iter().find(|i| i.id == "I_2").unwrap();
    assert!(two.labels.is_empty(), "other issues are untouched");
    assert_eq!(app.selected_issue().map(|i| i.id.as_str()), Some("I_1"));
}

#[test]
fn patch_of_an_unlisted_issue_is_a_no_op() {
    let mut app = two_repo_app();
    let rows = app.rows.len();
    assert!(!app.patch_issue(issue(99, "gone", IssueState::Closed)));
    assert_eq!(app.rows.len(), rows);
}

#[test]
fn patch_closing_under_the_open_filter_drops_the_row_and_clamps() {
    let mut app = two_repo_app();
    select_issue(&mut app, "I_1");
    let closed = later(&issue(1, "first bug", IssueState::Closed), 1);

    assert!(app.patch_issue(closed));

    assert!(
        app.rows.iter().all(|row| match row {
            Row::Issue {
                repo_idx,
                issue_idx,
                ..
            } => app.repos[*repo_idx].issues[*issue_idx].id != "I_1",
            Row::RepoHeader { .. }
            | Row::StatusHeader { .. }
            | Row::ProjectPr { .. }
            | Row::Context { .. } => true,
        }),
        "a closed issue leaves the `open` view at once"
    );
    assert!(app.selected < app.rows.len(), "selection stays in bounds");
}

#[test]
fn patch_closing_under_the_all_filter_keeps_the_row_with_its_new_state() {
    let mut app = two_repo_app();
    app.state_filter = StateFilter::All;
    app.rebuild_rows();
    select_issue(&mut app, "I_1");

    assert!(app.patch_issue(later(&issue(1, "first bug", IssueState::Closed), 1)));

    let selected = app.selected_issue().expect("still listed");
    assert_eq!(selected.id, "I_1");
    assert_eq!(selected.state, IssueState::Closed);
}

#[test]
fn patch_removing_a_filtered_label_drops_the_row() {
    let mut app = app_with(one_repo(vec![
        labelled(1, &["status:blocked"]),
        labelled(2, &["status:blocked"]),
    ]));
    app.filters.status = vec!["blocked".into()].into();
    app.rebuild_rows();
    select_issue(&mut app, "I_1");

    assert!(app.patch_issue(later(&labelled(1, &[]), 1)));

    assert_eq!(app.selected_issue().map(|i| i.id.as_str()), Some("I_2"));
}

#[test]
fn patch_invalidates_the_issues_readiness() {
    let (mut app, id) = readiness_app();
    app.apply_readiness(id.clone(), 0, Ok(some_readiness()));
    let patched = later(app.selected_issue().unwrap(), 1);

    assert!(app.patch_issue(patched));

    assert!(app.readiness.get(&id).is_none());
}

#[test]
fn bump_comment_count_touches_only_that_issue() {
    let mut app = two_repo_app();
    app.bump_comment_count("I_2");
    let counts: Vec<u64> = app.repos[0]
        .issues
        .iter()
        .map(|i| i.comment_count)
        .collect();
    assert!(counts.contains(&1) && counts.contains(&0));
}

/// A refetch that read a replica from before the patch must not roll it back.
#[test]
fn set_data_keeps_a_loaded_copy_newer_than_the_refetch() {
    let mut app = two_repo_app();
    app.state_filter = StateFilter::All;
    let stale = issue(1, "first bug", IssueState::Open);
    assert!(app.patch_issue(later(&issue(1, "first bug", IssueState::Closed), 5)));

    app.set_data(vec![RepoIssues {
        repo: "alpha".into(),
        repo_url: "u".into(),
        issues: vec![stale, issue(2, "feature idea", IssueState::Open)],
    }]);

    let one = app.repos[0].issues.iter().find(|i| i.id == "I_1").unwrap();
    assert_eq!(one.state, IssueState::Closed, "the newer patch wins");
}

#[test]
fn set_data_takes_a_refetch_newer_than_the_loaded_copy() {
    let mut app = two_repo_app();
    let mut theirs = later(&issue(1, "renamed by someone else", IssueState::Open), 10);
    theirs.labels = labelled(1, &["bug"]).labels;

    app.set_data(vec![RepoIssues {
        repo: "alpha".into(),
        repo_url: "u".into(),
        issues: vec![theirs, issue(2, "feature idea", IssueState::Open)],
    }]);

    let one = app.repos[0].issues.iter().find(|i| i.id == "I_1").unwrap();
    assert_eq!(one.title, "renamed by someone else");
}

#[test]
fn set_data_drops_an_issue_the_refetch_no_longer_returns() {
    let mut app = two_repo_app();
    assert!(app.patch_issue(later(&issue(1, "first bug", IssueState::Open), 5)));

    app.set_data(vec![RepoIssues {
        repo: "alpha".into(),
        repo_url: "u".into(),
        issues: vec![issue(2, "feature idea", IssueState::Open)],
    }]);

    assert!(app.repos[0].issues.iter().all(|i| i.id != "I_1"));
}

// --- #217: ←/→ in the tree are "out one level" / "in one level" ---

#[test]
fn tree_left_on_an_issue_selects_its_header_without_collapsing() {
    let mut app = two_repo_app();
    app.selected = 2; // alpha #2
    app.tree_left();
    assert_eq!(app.selected, 0);
    assert!(app.collapsed.is_empty(), "the group stays open");
    app.selected = 4; // beta #3
    app.tree_left();
    assert_eq!(app.selected, 3);
}

#[test]
fn tree_left_collapses_an_expanded_header_and_ignores_a_collapsed_one() {
    let mut app = two_repo_app();
    app.selected = 3; // beta header
    app.tree_left();
    assert!(app.collapsed.contains("beta"));
    assert_eq!(app.selected, 3);
    let rows = app.rows.len();
    app.tree_left();
    assert!(app.collapsed.contains("beta"));
    assert_eq!((app.selected, app.rows.len()), (3, rows));
}

#[test]
fn tree_right_expands_a_collapsed_header_then_enters_its_first_issue() {
    let mut app = two_repo_app();
    app.selected = 0;
    app.set_current_collapsed(true);
    assert_eq!(app.tree_right(), TreeRight::Handled);
    assert!(!app.collapsed.contains("alpha"));
    assert_eq!(app.selected, 0, "expanding keeps the header selected");
    assert_eq!(app.tree_right(), TreeRight::Handled);
    assert_eq!(app.selected, 1, "first issue of alpha");
    assert_eq!(app.tree_right(), TreeRight::EnterDetail);
    assert_eq!(app.selected, 1, "the caller opens the pane");
}

#[test]
fn tree_right_on_an_expanded_group_with_no_visible_issues_stays_on_the_header() {
    let mut app = two_repo_app();
    app.filters.hide_empty = false;
    app.filters.text = "docs".into(); // only beta has a match
    app.rebuild_rows();
    app.selected = 0; // alpha header, no issue rows under it
    assert!(matches!(app.rows[1], Row::RepoHeader { .. }));
    app.tree_right();
    assert_eq!(app.selected, 0);
}

// --- #217: ←/→ in the detail pane ---

#[test]
fn detail_left_folds_an_open_comment_then_returns_focus_to_the_tree() {
    let mut app = detail_app_with_comments();
    app.focus = Focus::Detail;
    app.detail.sel = DetailSel::Comment(0);
    assert!(app.detail_left(), "an open comment folds");
    assert_eq!(app.focus, Focus::Detail);
    assert_eq!(app.folded_comments.len(), 1);
    assert!(!app.detail_left(), "a folded comment hands focus back");
    assert_eq!(app.focus, Focus::List);
    assert_eq!(app.folded_comments.len(), 1, "and stays folded");
}

#[test]
fn detail_left_on_the_body_returns_focus_to_the_tree() {
    let mut app = detail_app_with_comments();
    app.focus = Focus::Detail;
    assert!(!app.detail_left());
    assert_eq!(app.focus, Focus::List);
}

#[test]
fn detail_right_unfolds_a_folded_comment_and_is_otherwise_a_no_op() {
    let mut app = detail_app_with_comments();
    app.focus = Focus::Detail;
    assert!(!app.detail_right(), "body: nothing to unfold");
    app.detail.sel = DetailSel::Comment(1);
    assert!(!app.detail_right(), "open comment: nothing to unfold");
    app.set_all_comments_folded(true);
    assert!(app.detail_right());
    assert_eq!(app.folded_comments.len(), 1, "only the selected one opened");
    assert_eq!(app.focus, Focus::Detail);
}

// ---- #249: created issues are inserted and pinned; moves are pinned ----

fn ids_in(app: &App, repo: &str) -> Vec<String> {
    app.repos
        .iter()
        .find(|r| r.repo == repo)
        .map(|r| r.issues.iter().map(|i| i.id.clone()).collect())
        .unwrap_or_default()
}

fn alpha_and_beta_without(app: &App, drop: &str) -> Vec<RepoIssues> {
    app.repos
        .iter()
        .map(|r| RepoIssues {
            issues: r.issues.iter().filter(|i| i.id != drop).cloned().collect(),
            ..r.clone()
        })
        .collect()
}

#[test]
fn a_created_issue_goes_to_the_top_of_its_group_and_is_selected() {
    let mut app = two_repo_app();
    app.collapsed.insert("beta".into());
    app.rebuild_rows();
    let before = app.data_gen;
    let shown = app.insert_created(
        "beta",
        issue(9, "new ticket", IssueState::Open),
        std::time::Instant::now(),
    );
    assert!(shown);
    assert_eq!(ids_in(&app, "beta")[0], "I_9");
    assert!(!app.collapsed.contains("beta"), "its group is expanded");
    assert_eq!(app.selected_issue().unwrap().id, "I_9");
    assert!(app.pins.contains("I_9"));
    assert!(app.data_gen > before, "the snapshot saves it");
}

#[test]
fn a_created_issue_in_an_unloaded_repo_creates_its_group() {
    let mut app = two_repo_app();
    let created = Issue {
        url: "https://github.com/o/gamma/issues/1".into(),
        ..issue(10, "new ticket", IssueState::Open)
    };
    assert!(app.insert_created("gamma", created, std::time::Instant::now()));
    let names: Vec<_> = app.repos.iter().map(|r| r.repo.as_str()).collect();
    assert_eq!(names, vec!["alpha", "beta", "gamma"]);
    assert!(
        !app.collapsed.contains("gamma"),
        "a first-seen group is not folded by default_collapsed"
    );
}

#[test]
fn a_created_issue_hidden_by_filters_keeps_the_selection() {
    let mut app = two_repo_app();
    app.collapsed.clear();
    app.rebuild_rows();
    select_issue(&mut app, "I_3");
    app.set_text_filter("docs".into());
    let shown = app.insert_created(
        "alpha",
        issue(9, "unrelated", IssueState::Open),
        std::time::Instant::now(),
    );
    assert!(!shown);
    assert_eq!(app.selected_issue().unwrap().id, "I_3");
    assert!(app.pins.contains("I_9"));
}

#[test]
fn a_refetch_without_a_pinned_issue_keeps_it() {
    let mut app = two_repo_app();
    app.insert_created(
        "alpha",
        issue(9, "new ticket", IssueState::Open),
        std::time::Instant::now(),
    );
    // A lagging replica: everything but the new issue.
    let lagging = alpha_and_beta_without(&app, "I_9");
    app.set_data(lagging);
    assert!(ids_in(&app, "alpha").contains(&"I_9".to_string()));
    assert!(app.pins.contains("I_9"), "still waiting to be seen");
}

#[test]
fn a_refetch_that_includes_a_pinned_issue_releases_it() {
    let mut app = two_repo_app();
    app.insert_created(
        "alpha",
        issue(9, "new ticket", IssueState::Open),
        std::time::Instant::now(),
    );
    let fresh = app.repos.clone();
    app.set_data(fresh);
    assert!(!app.pins.contains("I_9"));
    // Released: the next refetch without it decides membership again.
    let gone = alpha_and_beta_without(&app, "I_9");
    app.set_data(gone);
    assert!(!ids_in(&app, "alpha").contains(&"I_9".to_string()));
}

#[test]
fn an_expired_pin_lets_a_refetch_drop_the_issue() {
    let mut app = two_repo_app();
    let t0 = std::time::Instant::now();
    app.insert_created("alpha", issue(9, "new ticket", IssueState::Open), t0);
    app.prune_pins(t0 + crate::tui::app::pins::PIN_TTL);
    let lagging = alpha_and_beta_without(&app, "I_9");
    app.set_data(lagging);
    assert!(!ids_in(&app, "alpha").contains(&"I_9".to_string()));
}

#[test]
fn a_pinned_issue_survives_a_refetch_that_lost_its_whole_group() {
    let mut app = two_repo_app();
    app.insert_created(
        "beta",
        issue(9, "new ticket", IssueState::Open),
        std::time::Instant::now(),
    );
    let only_alpha: Vec<RepoIssues> = app
        .repos
        .iter()
        .filter(|r| r.repo == "alpha")
        .cloned()
        .collect();
    app.set_data(only_alpha);
    assert_eq!(ids_in(&app, "beta"), vec!["I_9".to_string()]);
}

#[test]
fn a_repo_refresh_without_a_pinned_issue_keeps_it() {
    let mut app = two_repo_app();
    app.insert_created(
        "beta",
        issue(9, "new ticket", IssueState::Open),
        std::time::Instant::now(),
    );
    app.replace_repo(
        "beta",
        Some(RepoIssues {
            repo: "beta".into(),
            repo_url: "u".into(),
            issues: vec![issue(3, "docs fix", IssueState::Open)],
        }),
    );
    assert!(ids_in(&app, "beta").contains(&"I_9".to_string()));
}

#[test]
fn a_repo_found_gone_drops_its_pins() {
    let mut app = two_repo_app();
    app.insert_created(
        "beta",
        issue(9, "new ticket", IssueState::Open),
        std::time::Instant::now(),
    );
    app.replace_repo("beta", None);
    assert!(!app.pins.contains("I_9"));
    assert!(ids_in(&app, "beta").is_empty());
}

#[test]
fn an_issue_found_gone_is_unpinned() {
    let mut app = two_repo_app();
    app.insert_created(
        "alpha",
        issue(9, "new ticket", IssueState::Open),
        std::time::Instant::now(),
    );
    assert!(app.remove_issue("I_9"));
    assert!(!app.pins.contains("I_9"));
}

#[test]
fn an_org_switch_clears_pins() {
    let mut app = two_repo_app();
    app.insert_created(
        "alpha",
        issue(9, "new ticket", IssueState::Open),
        std::time::Instant::now(),
    );
    app.switch_org("other".into());
    assert!(!app.pins.contains("I_9"));
}

#[test]
fn a_moved_issue_survives_a_lagging_refetch() {
    let mut app = two_repo_app();
    let moved = Issue {
        url: "https://github.com/o/beta/issues/9".into(),
        ..issue(9, "first bug", IssueState::Open)
    };
    app.apply_move("I_1", "beta", moved, std::time::Instant::now());
    assert!(app.pins.contains("I_9"));
    // A replica that has not seen the transfer land in `beta` yet.
    let lagging = vec![
        RepoIssues {
            repo: "alpha".into(),
            repo_url: "u".into(),
            issues: vec![issue(2, "feature idea", IssueState::Open)],
        },
        RepoIssues {
            repo: "beta".into(),
            repo_url: "u".into(),
            issues: vec![issue(3, "docs fix", IssueState::Open)],
        },
    ];
    app.set_data(lagging);
    assert!(ids_in(&app, "beta").contains(&"I_9".to_string()));
}
