//! The board view (#288): while a project filter is on, `v` groups the list
//! by the project's Status instead of by repo, like the columns of the
//! project's board.
//!
//! Groups are flat: each member issue is one row in its own Status group,
//! with no sub-issue nesting and no context rows, because a parent and its
//! children often sit in different columns. Group order is the project's own
//! option order, any Status value it no longer lists next, and **No status**
//! last. Every filter still applies, the repo filter included. Glossary:
//! `CONTEXT.md` → Projects.

use super::prelude::*;
use super::subtree::Ranks;

/// One Status group as drawn: the option name (`None` is **No status**),
/// how many issues it holds and how many pull requests (#289), collapsed or
/// not. PRs are never counted as issues.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct StatusGroup {
    pub name: Option<String>,
    pub count: usize,
    pub prs: usize,
}

impl StatusGroup {
    /// The header text: the option name, or `No status`.
    pub fn label(&self) -> &str {
        self.name.as_deref().unwrap_or(NO_STATUS)
    }

    /// The key it is collapsed and saved under: the name, `""` for No status.
    pub fn key(&self) -> &str {
        self.name.as_deref().unwrap_or("")
    }
}

/// The header of the group for issues with no Status.
pub const NO_STATUS: &str = "No status";

impl App {
    /// Whether the list is grouped by Status now: asked for with `v`, and a
    /// project filter with its items to group by. Without one the list is
    /// grouped by repo and the choice waits.
    pub fn board_active(&self) -> bool {
        self.board
            && self
                .filters
                .project
                .as_ref()
                .is_some_and(|p| p.items.is_some())
    }

    /// `v` in the list: switch between repo and Status grouping. Without a
    /// project filter there is nothing to group by, and the status line says
    /// how to get one.
    pub fn toggle_board(&mut self) {
        if self.filters.project.is_none() {
            self.status = Some("board view needs a project filter (F → project)".into());
            return;
        }
        self.board = !self.board;
        self.rebuild_rows();
        self.status = Some(
            if self.board {
                "grouped by project status (v for repos)"
            } else {
                "grouped by repo (v for project status)"
            }
            .into(),
        );
    }

    /// The board's rows: a header per Status group, then its issues, flat, in
    /// the active sort. `passing` is what passes every filter but the repo
    /// filter, per repo, as `rebuild_rows` computed it.
    pub(super) fn board_rows(
        &self,
        passing: &[Vec<usize>],
        repo_exact: bool,
        rank: &Ranks,
    ) -> (Vec<Row>, Vec<StatusGroup>) {
        let Some(project) = &self.filters.project else {
            return (Vec::new(), Vec::new());
        };
        let options = project
            .items
            .as_ref()
            .map(|i| i.statuses.as_slice())
            .unwrap_or_default();
        let mut members: Vec<(Option<String>, (usize, usize))> = Vec::new();
        for (ri, repo) in self.repos.iter().enumerate() {
            if !self.filters.repo_matches(&repo.repo, repo_exact) {
                continue;
            }
            for &ii in &passing[ri] {
                let status = project.status_of(&repo.issues[ii].id).map(str::to_string);
                members.push((status, (ri, ii)));
            }
        }
        // The project's PRs (#289): every one that passes, in any repo, with
        // its own Status.
        let prs: Vec<(Option<String>, usize)> = self
            .passing_prs(repo_exact)
            .into_iter()
            .map(|p| (self.project_prs()[p].status.clone(), p))
            .collect();
        // Options first, in the project's order; then values it no longer
        // lists, by name; then No status.
        let names = super::projects::status_order(
            options,
            members
                .iter()
                .map(|(s, _)| s)
                .chain(prs.iter().map(|(s, _)| s)),
        );

        let mut rows = Vec::new();
        let mut groups = Vec::new();
        for name in names {
            // A Status the sub-filter leaves out is not wanted at all (#290):
            // its group goes, whatever hide-empty says.
            if !project.status_ok(name.as_deref()) {
                continue;
            }
            let mut in_group: Vec<(usize, usize)> = members
                .iter()
                .filter(|(s, _)| *s == name)
                .map(|(_, at)| *at)
                .collect();
            let group_prs: Vec<usize> = prs
                .iter()
                .filter(|(s, _)| *s == name)
                .map(|(_, p)| *p)
                .collect();
            if in_group.is_empty() && group_prs.is_empty() && self.filters.hide_empty {
                continue;
            }
            in_group.sort_by_key(|&(ri, ii)| rank.loaded[ri][ii]);
            let group = StatusGroup {
                name,
                count: in_group.len(),
                prs: group_prs.len(),
            };
            rows.push(Row::StatusHeader {
                group: groups.len(),
            });
            if !self.collapsed_statuses.contains(group.key()) {
                rows.extend(in_group.into_iter().map(|(ri, ii)| Row::Issue {
                    repo_idx: ri,
                    issue_idx: ii,
                    depth: 0,
                    branch: false,
                }));
                rows.extend(group_prs.into_iter().map(|pr| Row::ProjectPr { pr }));
            }
            groups.push(group);
        }
        (rows, groups)
    }

    /// The Status group the selection is in: its header, or the group an
    /// issue row sits under. `None` outside the board.
    pub fn selected_status_group(&self) -> Option<&StatusGroup> {
        if !self.board_active() {
            return None;
        }
        let header = self.rows[..=self.selected.min(self.rows.len().checked_sub(1)?)]
            .iter()
            .rev()
            .find_map(|r| match r {
                Row::StatusHeader { group } => Some(*group),
                _ => None,
            })?;
        self.status_groups.get(header)
    }

    /// Whether the selection is on a Status header.
    pub fn selected_is_status_header(&self) -> bool {
        matches!(self.rows.get(self.selected), Some(Row::StatusHeader { .. }))
    }

    /// Collapse or expand the selected Status group; collapsing lands the
    /// selection on its header, as a repo group does.
    pub(super) fn set_status_collapsed(&mut self, collapsed: bool) {
        let Some(key) = self.selected_status_group().map(|g| g.key().to_string()) else {
            return;
        };
        if collapsed {
            self.collapsed_statuses.insert(key.clone());
        } else {
            self.collapsed_statuses.remove(&key);
        }
        self.rebuild_rows();
        if collapsed {
            self.select_status_header(&key);
        }
        self.selection.moved();
    }

    /// Put the selection on the header of the group keyed `key`.
    pub(super) fn select_status_header(&mut self, key: &str) {
        if let Some(idx) = self.rows.iter().position(|r| {
            matches!(r, Row::StatusHeader { group }
                if self.status_groups.get(*group).is_some_and(|g| g.key() == key))
        }) {
            self.selected = idx;
            self.selection.moved();
        }
    }

    /// The Status group key the issue `id` falls in, while on the board.
    pub(super) fn status_key_of(&self, id: &str) -> Option<String> {
        if !self.board_active() {
            return None;
        }
        Some(self.project_status(id).unwrap_or("").to_string())
    }
}

#[cfg(test)]
use std::sync::Arc;

#[cfg(test)]
use crate::provider::types::{ProjectItems, ProjectRef};
#[cfg(test)]
use crate::tui::app::projects::ProjectFilter;

#[cfg(test)]
fn board_issue(id: &str, number: u64, days_ago: i64) -> Issue {
    Issue {
        updated_at: Utc::now() - chrono::TimeDelta::days(days_ago),
        ..Issue::fixture(id, number)
    }
}

/// A board fixture (#288), shared with the key tests. Two repos; a project holding five of their issues across two Status
/// options, one Status it no longer lists, and none.
#[cfg(test)]
pub(crate) fn board_test_app() -> App {
    let mut a = App::new("org".into(), None, false, false, String::new());
    a.projects.supported = true;
    a.set_data(vec![
        RepoIssues {
            repo: "api".into(),
            repo_url: "u".into(),
            issues: vec![
                board_issue("A1", 1, 1),
                board_issue("A2", 2, 5),
                board_issue("A3", 3, 0),
            ],
        },
        RepoIssues {
            repo: "web".into(),
            repo_url: "u".into(),
            issues: vec![board_issue("W1", 1, 2), board_issue("W9", 9, 3)],
        },
    ]);
    let status = |s: &str| Some(s.to_string());
    a.filters.project = Some(ProjectFilter {
        project: ProjectRef {
            number: 2,
            title: "Board".into(),
        },
        items: Some(Arc::new(ProjectItems {
            issues: [
                ("A1".to_string(), status("Done")),
                ("A2".to_string(), status("Backlog")),
                ("W1".to_string(), status("Backlog")),
                ("W9".to_string(), status("Archived")),
                ("A3".to_string(), None),
            ]
            .into_iter()
            .collect(),
            other: 0,
            statuses: vec!["Backlog".into(), "In Progress".into(), "Done".into()],
            prs: Vec::new(),
        })),
        statuses: Picks::default(),
    });
    a.board = true;
    a.rebuild_rows();
    a
}

#[cfg(test)]
mod tests {
    use super::*;

    fn app() -> App {
        board_test_app()
    }

    /// The rows as `H <group>` and `<repo>#<n>` lines.
    fn shape(a: &App) -> Vec<String> {
        a.rows
            .iter()
            .map(|r| match r {
                Row::StatusHeader { group } => format!(
                    "H {} ({})",
                    a.status_groups[*group].label(),
                    a.status_groups[*group].count
                ),
                Row::Issue {
                    repo_idx,
                    issue_idx,
                    ..
                } => format!(
                    "{}#{}",
                    a.repos[*repo_idx].repo, a.repos[*repo_idx].issues[*issue_idx].number
                ),
                other => format!("{other:?}"),
            })
            .collect()
    }

    #[test]
    fn groups_follow_the_projects_order_with_no_status_last() {
        let a = app();
        assert_eq!(
            shape(&a),
            vec![
                // Updated newest first within a group, across repos.
                "H Backlog (2)",
                "web#1",
                "api#2",
                "H Done (1)",
                "api#1",
                // A value the project no longer lists, after its options.
                "H Archived (1)",
                "web#9",
                "H No status (1)",
                "api#3",
            ]
        );
    }

    #[test]
    fn empty_groups_show_when_hide_empty_is_off() {
        let mut a = app();
        a.filters.hide_empty = false;
        a.rebuild_rows();
        assert!(shape(&a).contains(&"H In Progress (0)".to_string()));
    }

    #[test]
    fn every_filter_still_applies_the_repo_filter_too() {
        let mut a = app();
        a.filters.repo = "web".into();
        a.rebuild_rows();
        assert_eq!(
            shape(&a),
            vec!["H Backlog (1)", "web#1", "H Archived (1)", "web#9"]
        );
    }

    #[test]
    fn without_a_project_the_list_is_grouped_by_repo() {
        let mut a = app();
        a.filters.project = None;
        a.rebuild_rows();
        assert!(!a.board_active(), "the choice waits");
        assert!(a.board);
        assert!(matches!(a.rows[0], Row::RepoHeader { .. }));
    }

    #[test]
    fn toggling_needs_a_project_and_keeps_the_selection() {
        let mut a = app();
        a.selected = 4; // api#1, under Done
        a.toggle_board();
        assert!(!a.board_active());
        assert_eq!(a.selected_issue().unwrap().id, "A1");
        a.toggle_board();
        assert_eq!(a.selected_issue().unwrap().id, "A1");

        a.filters.project = None;
        a.toggle_board();
        assert!(
            a.status
                .as_deref()
                .unwrap()
                .contains("needs a project filter")
        );
    }

    #[test]
    fn collapse_is_by_status_and_lands_on_the_header() {
        let mut a = app();
        a.selected = 2; // api#2, under Backlog
        a.set_status_collapsed(true);
        assert_eq!(a.rows[a.selected], Row::StatusHeader { group: 0 });
        assert!(a.collapsed_statuses.contains("Backlog"));
        assert_eq!(shape(&a)[..2], ["H Backlog (2)", "H Done (1)"]);
        a.set_status_collapsed(false);
        assert_eq!(shape(&a).len(), 9);
    }

    #[test]
    fn a_status_header_has_no_repo_and_refreshes_the_filtered_scope() {
        let mut a = app();
        a.selected = 0;
        assert!(a.selected_repo().is_none());
        assert_eq!(a.refresh_target(), crate::tui::app::RefreshTarget::Filtered);
        // An issue row is still its own repo's.
        a.selected = 1;
        assert_eq!(a.selected_repo().unwrap().repo, "web");
    }

    #[test]
    fn collapse_all_folds_every_status_group() {
        let mut a = app();
        a.set_all_collapsed(true);
        assert!(a.rows.iter().all(|r| matches!(r, Row::StatusHeader { .. })));
        a.set_all_collapsed(false);
        assert_eq!(shape(&a).len(), 9);
    }

    #[test]
    fn a_selected_header_survives_a_rebuild() {
        let mut a = app();
        a.selected = 3; // H Done
        a.collapsed_statuses.insert("Backlog".into());
        a.rebuild_rows();
        assert_eq!(shape(&a)[a.selected], "H Done (1)");
    }

    #[test]
    fn the_board_and_its_folds_resume_from_the_layout() {
        let mut a = app();
        a.collapsed_statuses.insert("Done".into());
        a.rebuild_rows();
        a.selected = 3; // H Done
        let layout = a.layout("github");
        assert!(layout.board);
        assert_eq!(layout.collapsed_statuses, vec!["Done".to_string()]);
        assert_eq!(
            layout.selected,
            Some(crate::tui::layout_state::Selected::Status("Done".into()))
        );

        let mut b = App::new("org".into(), None, false, false, String::new());
        b.projects.supported = true;
        b.apply_layout(&layout, false);
        assert!(b.board && b.collapsed_statuses.contains("Done"));
        // The project and its items arrive; the waiting header is selected.
        let fresh = app();
        b.filters.project = fresh.filters.project.clone();
        b.set_data(fresh.repos.clone());
        assert_eq!(shape(&b)[b.selected], "H Done (1)");
    }

    #[test]
    fn jumping_to_an_issue_opens_its_status_group() {
        let mut a = app();
        a.set_all_collapsed(true);
        assert!(a.jump_to_ref(Some("web"), 9));
        assert_eq!(shape(&a)[a.selected], "web#9");
    }

    #[test]
    fn no_status_collapses_under_the_empty_key() {
        let mut a = app();
        a.selected = 8; // api#3, under No status
        a.set_status_collapsed(true);
        assert!(a.collapsed_statuses.contains(""));
    }
}
