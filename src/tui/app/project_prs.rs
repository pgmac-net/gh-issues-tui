//! A project's pull requests as read-only list rows (#289, ADR 0015).
//!
//! They live in the project filter's items (`ProjectItems.prs`), never in
//! `App.repos`: a PR is not an `Issue`, carries none of the fields the issue
//! filters read, and is never written from here. `Row::ProjectPr { pr }`
//! indexes that list, so the rows and the items are rebuilt together.
//!
//! Which filters apply: the repo filter, text (title or number) and state.
//! A filter only an issue can answer (assignee, author, labels, dates) hides
//! every PR, so a narrowed list never shows one that was not checked.

use super::*;
use crate::provider::types::{PrState, ProjectPr};

impl App {
    /// The project's PRs, when a project filter has its items.
    pub fn project_prs(&self) -> &[ProjectPr] {
        self.filters
            .project
            .as_ref()
            .and_then(|p| p.items.as_deref())
            .map_or(&[], |i| i.prs.as_slice())
    }

    /// Whether `pr` passes the filters a PR can be checked against (#289).
    pub(super) fn pr_passes(&self, pr: &ProjectPr, repo_exact: bool) -> bool {
        if self.filters.issue_only_active() {
            return false;
        }
        let state_ok = match self.state_filter {
            StateFilter::All => true,
            StateFilter::Open => pr.state == PrState::Open,
            StateFilter::Closed => pr.state != PrState::Open,
        };
        if !state_ok || !self.filters.repo_matches(&pr.pr.repo, repo_exact) {
            return false;
        }
        // A PR has a project Status too (#290).
        if !self
            .filters
            .project
            .as_ref()
            .is_some_and(|p| p.status_ok(pr.status.as_deref()))
        {
            return false;
        }
        let text = self.filters.text.to_lowercase();
        text.is_empty()
            || pr.title.to_lowercase().contains(&text)
            || pr.pr.number.to_string() == text.trim_start_matches('#')
    }

    /// Indices into [`Self::project_prs`] that pass, in the project's order.
    pub(super) fn passing_prs(&self, repo_exact: bool) -> Vec<usize> {
        self.project_prs()
            .iter()
            .enumerate()
            .filter(|(_, pr)| self.pr_passes(pr, repo_exact))
            .map(|(i, _)| i)
            .collect()
    }

    /// Whether `pr` belongs under the loaded repo group `repo` (the repo
    /// view): same repo, in this org.
    pub(super) fn pr_in_repo(&self, pr: &ProjectPr, repo: &str) -> bool {
        pr.pr.owner.eq_ignore_ascii_case(&self.org) && pr.pr.repo == repo
    }

    /// The PR a row stands for.
    pub fn row_pr(&self, row: &Row) -> Option<&ProjectPr> {
        match row {
            Row::ProjectPr { pr } => self.project_prs().get(*pr),
            _ => None,
        }
    }

    /// The selected row's PR (#289). Read-only: write keys refuse it.
    pub fn selected_project_pr(&self) -> Option<&ProjectPr> {
        self.rows.get(self.selected).and_then(|r| self.row_pr(r))
    }

    /// How many passing PRs sit under repo group `repo_idx` (repo view).
    pub fn repo_pr_count(&self, repo_idx: usize) -> usize {
        let Some(repo) = self.repos.get(repo_idx) else {
            return 0;
        };
        let exact = self.repo_filter_exact();
        self.project_prs()
            .iter()
            .filter(|pr| self.pr_in_repo(pr, &repo.repo) && self.pr_passes(pr, exact))
            .count()
    }

    /// Passing PRs the repo view has no group for: another org's, or a repo
    /// not loaded. The board shows them; the repo view counts them (#289).
    pub fn prs_elsewhere(&self) -> usize {
        if self.board_active() {
            return 0;
        }
        let exact = self.repo_filter_exact();
        self.project_prs()
            .iter()
            .filter(|pr| self.pr_passes(pr, exact))
            .filter(|pr| !self.repos.iter().any(|r| self.pr_in_repo(pr, &r.repo)))
            .count()
    }

    /// How a PR row names it: `repo#N`, or `owner/repo#N` for another org.
    pub fn pr_ref_label(&self, pr: &ProjectPr) -> String {
        if pr.pr.owner.eq_ignore_ascii_case(&self.org) {
            format!("{}#{}", pr.pr.repo, pr.pr.number)
        } else {
            pr.pr.label()
        }
    }
}

#[cfg(test)]
pub(crate) mod tests {
    use std::sync::Arc;

    use super::*;
    use crate::provider::types::PrRef;

    fn pr(id: &str, repo: (&str, &str), number: u64, state: PrState, status: &str) -> ProjectPr {
        ProjectPr {
            id: id.into(),
            pr: PrRef {
                owner: repo.0.into(),
                repo: repo.1.into(),
                number,
            },
            title: format!("PR {number}"),
            state,
            draft: false,
            url: format!("https://x/{}/pull/{number}", repo.1),
            head_sha: format!("sha{number}"),
            status: (!status.is_empty()).then(|| status.to_string()),
        }
    }

    /// The board fixture (repos `api`, `web`; org `org`) with four project
    /// PRs: open in `api`, merged in `web`, open in another org, and open in
    /// a repo of this org that is not loaded.
    pub(crate) fn app() -> App {
        let mut a = crate::tui::app::board_test_app();
        a.board = false;
        let project = a.filters.project.as_mut().unwrap();
        let items = Arc::make_mut(project.items.as_mut().unwrap());
        items.prs = vec![
            pr("P1", ("org", "api"), 40, PrState::Open, "Backlog"),
            pr("P2", ("org", "web"), 41, PrState::Merged, "Done"),
            pr("P3", ("elsewhere", "lib"), 7, PrState::Open, "Backlog"),
            pr("P4", ("org", "gone"), 8, PrState::Open, ""),
        ];
        a.rebuild_rows();
        a
    }

    fn shape(a: &App) -> Vec<String> {
        a.rows
            .iter()
            .map(|row| match row {
                Row::RepoHeader { repo_idx } => format!("H {}", a.repos[*repo_idx].repo),
                Row::StatusHeader { group } => format!("S {}", a.status_groups[*group].label()),
                Row::ProjectPr { .. } => format!("PR {}", a.pr_ref_label(a.row_pr(row).unwrap())),
                Row::Issue { repo_idx, .. } => format!(
                    "{}#{}",
                    a.repos[*repo_idx].repo,
                    a.row_issue(row).unwrap().number
                ),
                Row::Context { .. } => "ctx".into(),
            })
            .collect()
    }

    #[test]
    fn the_repo_view_puts_a_pr_after_its_repos_issues_and_counts_the_rest() {
        let a = app();
        let rows = shape(&a);
        let web = rows.iter().position(|r| r == "H web").unwrap();
        // api's PR closes api's group; web's is merged, so open-only hides it.
        assert_eq!(rows[web - 1], "PR api#40", "{rows:?}");
        assert!(!rows.iter().any(|r| r == "PR web#41"));
        assert_eq!(a.repo_pr_count(0), 1);
        // Another org's and an unloaded repo's: no group, counted.
        assert_eq!(a.prs_elsewhere(), 2);
        assert!(
            !rows
                .iter()
                .any(|r| r.contains("lib#7") || r.contains("gone#8"))
        );
    }

    #[test]
    fn the_board_shows_every_passing_pr_in_its_status_group() {
        let mut a = app();
        a.board = true;
        a.rebuild_rows();
        let rows = shape(&a);
        let backlog = rows.iter().position(|r| r == "S Backlog").unwrap();
        let next = rows[backlog + 1..]
            .iter()
            .position(|r| r.starts_with("S "))
            .map_or(rows.len(), |i| backlog + 1 + i);
        let group = &rows[backlog + 1..next];
        // Issues first, then PRs in the project's order; another org's is
        // named in full.
        assert_eq!(
            group[group.len() - 2..],
            ["PR api#40", "PR elsewhere/lib#7"]
        );
        assert!(
            rows.contains(&"PR gone#8".to_string()),
            "No status: {rows:?}"
        );
        assert_eq!(a.prs_elsewhere(), 0, "the board has no repo groups to miss");
        let g = a
            .status_groups
            .iter()
            .find(|g| g.label() == "Backlog")
            .unwrap();
        assert_eq!((g.count, g.prs), (2, 2), "PRs never count as issues");
    }

    #[test]
    fn a_filter_only_an_issue_can_answer_hides_every_pr() {
        let mut a = app();
        a.filters.assignee = "pgmac".into();
        a.rebuild_rows();
        assert!(!a.rows.iter().any(|r| matches!(r, Row::ProjectPr { .. })));
        assert_eq!(a.prs_elsewhere(), 0);
    }

    #[test]
    fn text_and_state_apply_to_prs() {
        let mut a = app();
        a.state_filter = StateFilter::Closed;
        a.rebuild_rows();
        let rows = shape(&a);
        assert!(
            rows.contains(&"PR web#41".to_string()),
            "merged reads as closed"
        );
        assert!(!rows.contains(&"PR api#40".to_string()));

        a.state_filter = StateFilter::All;
        a.filters.text = "#40".into();
        a.rebuild_rows();
        assert!(shape(&a).contains(&"PR api#40".to_string()), "by number");
        a.filters.text = "pr 41".into();
        a.rebuild_rows();
        assert!(shape(&a).contains(&"PR web#41".to_string()), "by title");
    }

    #[test]
    fn a_selected_pr_survives_a_rebuild_by_its_id() {
        let mut a = app();
        a.selected = shape(&a).iter().position(|r| r == "PR api#40").unwrap();
        assert_eq!(a.selected_project_pr().unwrap().id, "P1");
        assert!(a.selected_issue().is_none(), "a PR is no issue to act on");
        assert_eq!(a.selected_repo().unwrap().repo, "api", "its repo's group");
        let key = a.selected_key();
        a.collapsed.insert("web".into());
        a.state_filter = StateFilter::All;
        a.rebuild_rows();
        a.reselect(key);
        assert_eq!(a.selected_project_pr().unwrap().id, "P1");
    }

    #[test]
    fn the_indicator_counts_prs_apart_and_the_ones_without_a_group() {
        let a = app();
        let line = a.project_indicator().unwrap();
        assert!(line.contains("issues · 4 PRs (2 elsewhere)"), "{line}");
    }

    fn on_pr(id: &str) -> App {
        let mut a = app();
        a.state_filter = StateFilter::All;
        a.rebuild_rows();
        a.selected = a
            .rows
            .iter()
            .position(|r| a.row_pr(r).is_some_and(|p| p.id == id))
            .unwrap();
        a.runs.supported = true;
        a
    }

    #[test]
    fn a_prs_pane_is_its_runs_read_without_asking_for_linked_prs() {
        use crate::tui::app::runs::{DetailTab, RunsWork};
        let mut a = on_pr("P1");
        let now = std::time::Instant::now();
        assert_eq!(a.enter_detail(), None, "no comment thread to fetch");
        assert!(a.detail.open);
        assert_eq!(a.runs.tab, DetailTab::Comments);
        assert!(a.runs_showing(), "a PR shows its runs whichever tab is set");
        a.runs_follow_selection(now);
        assert_eq!(a.runs.target.as_deref(), Some("P1"));
        let fetch = a
            .runs_tick(now + std::time::Duration::from_secs(5))
            .unwrap();
        // No comment wait: the PR is known, so it is read at once.
        let RunsWork::Pr { pr } = fetch.work else {
            panic!("{:?}", fetch.work);
        };
        assert_eq!(
            (pr.pr.number, pr.head_sha.as_str(), pr.open),
            (40, "sha40", true)
        );
    }

    #[test]
    fn opening_the_pane_on_a_pr_retargets_the_runs_once() {
        let mut a = on_pr("P1");
        let now = std::time::Instant::now();
        a.enter_detail();
        a.runs_retarget(now);
        assert_eq!(a.runs.target.as_deref(), Some("P1"));
        assert!(a.runs.due.is_some(), "a load is armed");
        // Every later pass on the same PR leaves the timer alone, so a failed
        // read is not retried in a loop.
        a.runs.due = None;
        a.runs_retarget(now);
        assert_eq!(a.runs.due, None);
        // Moving to another PR retargets.
        a.selected = a
            .rows
            .iter()
            .position(|r| a.row_pr(r).is_some_and(|p| p.id == "P2"))
            .unwrap();
        a.runs_retarget(now);
        assert_eq!(a.runs.target.as_deref(), Some("P2"));
    }

    #[test]
    fn a_merged_pr_is_read_as_not_open() {
        let mut a = on_pr("P2");
        let now = std::time::Instant::now();
        a.enter_detail();
        a.runs_follow_selection(now);
        let fetch = a
            .runs_tick(now + std::time::Duration::from_secs(5))
            .unwrap();
        let crate::tui::app::runs::RunsWork::Pr { pr } = fetch.work else {
            panic!();
        };
        assert!(!pr.open, "nothing polls it");
    }

    #[test]
    fn a_selected_pr_and_its_pane_resume() {
        use crate::tui::layout_state::Selected;
        let mut a = app();
        a.selected = a
            .rows
            .iter()
            .position(|r| matches!(r, Row::ProjectPr { .. }))
            .unwrap();
        a.enter_detail();
        let saved = a.layout("github");
        assert_eq!(saved.selected, Some(Selected::Pr("P1".into())));
        assert!(saved.detail_open);

        let items = (*a.filters.project.as_ref().unwrap().items.clone().unwrap()).clone();
        let number = a.filters.project.as_ref().unwrap().project.number;

        // Data lands first: the filter has no items yet, so the PR waits.
        let mut b = app();
        b.selected = 0;
        b.apply_layout(&saved, false);
        b.apply_resume();
        assert!(b.selected_project_pr().is_none());
        b.apply_project_items("org", number, Ok(items.clone()));
        assert_eq!(b.selected_project_pr().map(|p| p.id.as_str()), Some("P1"));
        assert!(b.detail.open, "the pane reopens on a PR");

        // Items first (from the snapshot): it applies at once.
        let mut c = app();
        c.selected = 0;
        c.apply_layout(&saved, false);
        c.apply_project_items("org", number, Ok(items));
        c.apply_resume();
        assert_eq!(c.selected_project_pr().map(|p| p.id.as_str()), Some("P1"));
    }

    #[test]
    fn a_repo_with_only_prs_keeps_its_header() {
        let mut a = app();
        a.filters.text = "#40".into();
        a.rebuild_rows();
        assert_eq!(shape(&a), ["H api", "PR api#40"]);
    }
}
