//! The project Status sub-filter (#290), over the project-PR fixture:
//! issues A1 Done, A2 Backlog, A3 no Status in `api`; W1 Backlog, W9 Archived
//! in `web`; PRs P1 `api` Backlog (open), P2 `web` Done (merged), P3 another
//! org's Backlog, P4 an unloaded repo's with no Status. The project lists
//! Backlog, In Progress and Done.

use super::project_prs_test_app as app;
use super::*;
use crate::provider::types::ProjectRef;

fn shown(a: &App) -> Vec<String> {
    a.rows
        .iter()
        .filter_map(|row| match row {
            Row::Issue { .. } => a.row_issue(row).map(|i| i.id.clone()),
            Row::ProjectPr { .. } => a.row_pr(row).map(|p| p.id.clone()),
            _ => None,
        })
        .collect()
}

fn pick(a: &mut App, values: &[&str]) {
    a.state_filter = StateFilter::All;
    a.apply_multi_filter(
        FilterField::ProjectStatus,
        values.iter().map(|s| s.to_string()).collect::<Vec<_>>(),
    );
}

#[test]
fn options_follow_the_board_order_with_no_status_last() {
    let a = app();
    assert_eq!(
        a.project_status_options(),
        ["Backlog", "In Progress", "Done", "Archived", "No status"]
    );
    let mut b = app();
    b.filters.project = None;
    assert!(b.project_status_options().is_empty());
}

#[test]
fn it_narrows_issues_and_project_prs_alike() {
    let mut a = app();
    pick(&mut a, &["Backlog"]);
    let mut got = shown(&a);
    got.sort();
    assert_eq!(got, ["A2", "P1", "W1"]);
    assert_eq!(
        a.multi_filter_values(FilterField::ProjectStatus).include,
        ["Backlog"]
    );
    assert_eq!(
        a.current_filter_value(FilterField::ProjectStatus),
        "Backlog"
    );
    assert!(a.filters_active());

    pick(&mut a, &["Done", "Archived"]);
    let mut got = shown(&a);
    got.sort();
    assert_eq!(got, ["A1", "P2", "W9"], "merged P2 is Done");
}

#[test]
fn an_excluded_status_hides_its_issues_prs_and_board_group() {
    let mut a = app();
    a.board = true;
    a.filters.hide_empty = false;
    a.state_filter = StateFilter::All;
    a.apply_multi_filter(
        FilterField::ProjectStatus,
        Picks {
            include: vec![],
            exclude: vec!["Done".into(), "No status".into()],
        },
    );
    let mut got = shown(&a);
    got.sort();
    assert_eq!(got, ["A2", "P1", "P3", "W1", "W9"]);
    let groups: Vec<&str> = a.status_groups.iter().map(|g| g.label()).collect();
    assert_eq!(groups, ["Backlog", "In Progress", "Archived"]);
    assert_eq!(
        a.current_filter_value(FilterField::ProjectStatus),
        "-Done, -No status"
    );

    let saved = a.layout("github");
    let mut b = app();
    b.apply_layout(&saved, false);
    assert_eq!(
        b.multi_filter_values(FilterField::ProjectStatus).exclude,
        ["Done", "No status"]
    );
}

/// A PR's labels are not fetched (#285): an exclude keeps PRs, an include
/// hides them, in each of the label-based filters.
#[test]
fn label_excludes_keep_project_prs_and_includes_hide_them() {
    for field in [
        FilterField::Label,
        FilterField::Priority,
        FilterField::Status,
    ] {
        let mut a = app();
        a.state_filter = StateFilter::All;
        let prs = |a: &App| shown(a).iter().filter(|id| id.starts_with('P')).count();
        a.rebuild_rows();
        let all = prs(&a);
        assert!(all > 0);
        a.apply_multi_filter(
            field,
            Picks {
                include: vec![],
                exclude: vec!["security".into()],
            },
        );
        assert_eq!(prs(&a), all, "{field:?} exclude");
        a.apply_multi_filter(field, vec!["security".to_string()]);
        assert_eq!(prs(&a), 0, "{field:?} include");
    }
}

#[test]
fn no_status_matches_items_with_none() {
    let mut a = app();
    a.board = true;
    pick(&mut a, &["No status"]);
    let mut got = shown(&a);
    got.sort();
    assert_eq!(got, ["A3", "P4"]);
}

#[test]
fn unselected_board_groups_vanish_even_with_hide_empty_off() {
    let mut a = app();
    a.board = true;
    a.filters.hide_empty = false;
    a.rebuild_rows();
    assert!(a.status_groups.iter().any(|g| g.label() == "In Progress"));
    pick(&mut a, &["Backlog", "In Progress"]);
    let groups: Vec<&str> = a.status_groups.iter().map(|g| g.label()).collect();
    assert_eq!(groups, ["Backlog", "In Progress"]);
}

#[test]
fn another_project_drops_the_selection_and_a_refresh_keeps_it() {
    let mut a = app();
    let this = a.filters.project.as_ref().unwrap().project.clone();
    let other = ProjectRef {
        number: 9,
        title: "Other".into(),
    };
    a.projects.list = Some(vec![this.clone(), other.clone()]);
    pick(&mut a, &["Backlog"]);

    // A refresh of the same project, without the selected value any more.
    let mut items = (**a.filters.project.as_ref().unwrap().items.as_ref().unwrap()).clone();
    items.statuses.retain(|s| s != "Backlog");
    for s in items.issues.values_mut() {
        if s.as_deref() == Some("Backlog") {
            *s = Some("Todo".into());
        }
    }
    items.prs.clear();
    a.apply_project_items("org", this.number, Ok(items));
    assert_eq!(
        a.multi_filter_values(FilterField::ProjectStatus).include,
        ["Backlog"]
    );
    assert!(shown(&a).is_empty(), "a gone value matches nothing");

    // Picking the same project again keeps it too.
    a.set_project_filter(&this.label());
    assert_eq!(
        a.multi_filter_values(FilterField::ProjectStatus).include,
        ["Backlog"]
    );

    a.set_project_filter(&other.label());
    assert!(a.multi_filter_values(FilterField::ProjectStatus).is_empty());
}

#[test]
fn the_row_waits_for_a_project_and_its_items() {
    let mut a = app();
    assert!(a.project_status_ready());

    a.filters.project.as_mut().unwrap().items = None;
    assert!(!a.project_status_ready());
    assert_eq!(
        a.status.as_deref(),
        Some("project status: the project is still loading")
    );

    a.filters.project = None;
    assert!(!a.project_status_ready());
    assert_eq!(
        a.status.as_deref(),
        Some("project status: choose a project first")
    );
    assert_eq!(
        a.current_filter_value(FilterField::ProjectStatus),
        "choose a project first"
    );
}

#[test]
fn the_row_sits_under_project_and_hides_with_it() {
    let mut a = app();
    let rows = a.filter_menu_rows();
    let at = rows
        .iter()
        .position(|&f| f == FilterField::Project)
        .unwrap();
    assert_eq!(rows[at + 1], FilterField::ProjectStatus);
    a.projects.supported = false;
    assert!(!a.filter_menu_rows().contains(&FilterField::ProjectStatus));
}

#[test]
fn the_selection_resumes_with_its_project_and_clears_with_all() {
    let mut a = app();
    pick(&mut a, &["Done", "Backlog"]);
    let saved = a.layout("github");
    assert_eq!(saved.filters.project_statuses, ["Backlog", "Done"]);

    let mut b = app();
    b.filters.project = None;
    b.apply_layout(&saved, false);
    let mut restored = b.multi_filter_values(FilterField::ProjectStatus).include;
    restored.sort();
    assert_eq!(restored, ["Backlog", "Done"]);

    a.clear_filters();
    assert!(a.filters.project.is_none());
    assert!(a.multi_filter_values(FilterField::ProjectStatus).is_empty());
}
