//! The project filter (#286): limit the list to the issues one project holds,
//! and show each one's project Status while it is on.
//!
//! A narrowing filter over the loaded list (ADR 0008): membership comes from
//! a fetch of the project's own items, never from the issue query, and the
//! filter never widens the list to find items it does not hold. Items the
//! list lacks (closed while closed are hidden, other owners' repos, pull
//! requests, drafts) are counted on the info bar instead. Glossary:
//! `CONTEXT.md` → Projects.

use std::sync::Arc;

use super::prelude::*;
use crate::provider::types::{ProjectItems, ProjectRef};

/// The project filter's value: which project, and, once fetched, what it
/// holds.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ProjectFilter {
    pub project: ProjectRef,
    /// `None` until the items land; the filter then admits nothing, rather
    /// than everything, so the list never shows issues outside the project.
    pub items: Option<Arc<ProjectItems>>,
    /// The Status sub-filter (#290): only items whose Status is one of these
    /// pass, [`NO_STATUS`] standing for items with none. Empty is no filter.
    /// It belongs to this project, so choosing another drops it; a refresh of
    /// the same project keeps it, and a value that has gone matches nothing.
    pub statuses: Vec<String>,
}

/// The Status sub-filter's option for items with no Status set (#290), and
/// the board's name for their group.
pub const NO_STATUS: &str = "No status";

impl ProjectFilter {
    pub fn new(project: ProjectRef) -> Self {
        Self {
            project,
            items: None,
            statuses: Vec::new(),
        }
    }

    /// Whether the project holds issue `id`, with a Status the sub-filter
    /// allows. Nothing passes until the items have landed.
    pub fn admits(&self, id: &str) -> bool {
        self.items
            .as_ref()
            .and_then(|items| items.issues.get(id))
            .is_some_and(|status| self.status_ok(status.as_deref()))
    }

    /// Whether an item with `status` passes the Status sub-filter (#290).
    /// Issues and project PRs both go through this, and so do board groups.
    pub fn status_ok(&self, status: Option<&str>) -> bool {
        self.statuses.is_empty()
            || self
                .statuses
                .iter()
                .any(|s| s == status.unwrap_or(NO_STATUS))
    }

    /// Issue `id`'s Status in the project, when it has one.
    pub fn status_of(&self, id: &str) -> Option<&str> {
        self.items.as_ref()?.issues.get(id)?.as_deref()
    }
}

/// The order Status groups and the sub-filter's options take (#288, #290):
/// the project's options, then values `seen` that it no longer lists, by
/// name, then `None` (No status) last. One function, so the picker and the
/// board cannot disagree.
pub(super) fn status_order<'a>(
    options: &[String],
    seen: impl Iterator<Item = &'a Option<String>>,
) -> Vec<Option<String>> {
    let mut names: Vec<Option<String>> = options.iter().cloned().map(Some).collect();
    let mut extra: Vec<String> = seen
        .filter_map(Clone::clone)
        .filter(|s| !options.contains(s))
        .collect();
    extra.sort();
    extra.dedup();
    names.extend(extra.into_iter().map(Some));
    names.push(None);
    names
}

/// What the project filter has fetched or is fetching. Session-only, reset
/// by an org switch; the capability survives.
#[derive(Debug, Default)]
pub struct ProjectState {
    /// The provider can read projects. Without it the filter menu has no
    /// project row.
    pub supported: bool,
    /// The org's open projects, for the picker; fetched on first use.
    pub list: Option<Vec<ProjectRef>>,
    /// The picker was asked for before `list` landed: open it when it does.
    pub picker_waiting: bool,
    pub list_in_flight: bool,
    /// The project whose items are being fetched, so one is never asked for
    /// twice at once.
    pub items_in_flight: Option<u64>,
    /// A saved PR selection (#289) whose row needs the project's items, and
    /// whether the detail pane was open on it: applied when they land, since
    /// the first data load may beat them.
    pub resume_pr: Option<(String, bool)>,
}

impl ProjectState {
    /// Forget everything fetched for an org. `supported` stays: it is the
    /// provider's, not the org's.
    pub fn reset(&mut self) {
        *self = Self {
            supported: self.supported,
            ..Self::default()
        };
    }
}

/// A fetch the project filter needs, for the event loop to spawn.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ProjectWork {
    /// The org's project list, for the picker.
    List,
    /// Project `n`'s items, for the filter.
    Items(u64),
}

impl App {
    /// What the project filter needs fetched now, marked in flight. Called
    /// after every key and event, like `refetch_if_widened`: a picker waiting
    /// on the list, or a filter (just chosen, or resumed) still without its
    /// items.
    pub fn project_work(&mut self) -> Vec<ProjectWork> {
        let mut work = Vec::new();
        if self.projects.picker_waiting
            && self.projects.list.is_none()
            && !self.projects.list_in_flight
        {
            self.projects.list_in_flight = true;
            work.push(ProjectWork::List);
        }
        if let Some(p) = &self.filters.project
            && p.items.is_none()
            && self.projects.items_in_flight != Some(p.project.number)
        {
            self.projects.items_in_flight = Some(p.project.number);
            work.push(ProjectWork::Items(p.project.number));
        }
        work
    }

    /// The project to refetch with a filtered-scope or org refresh, marked in
    /// flight; `None` with no project filter or a fetch already out.
    pub fn project_refresh(&mut self) -> Option<u64> {
        let number = self.filters.project.as_ref()?.project.number;
        if self.projects.items_in_flight == Some(number) {
            return None;
        }
        self.projects.items_in_flight = Some(number);
        Some(number)
    }

    /// The org's project list landed. Opens the picker when it was waiting
    /// on it and the filter menu is still up.
    pub fn apply_project_list(&mut self, org: &str, result: Result<Vec<ProjectRef>, String>) {
        if org != self.org {
            return;
        }
        self.projects.list_in_flight = false;
        let waiting = std::mem::take(&mut self.projects.picker_waiting);
        match result {
            Ok(list) => {
                self.projects.list = Some(list);
                if waiting && self.mode == Mode::FilterMenu {
                    self.open_project_picker();
                }
            }
            Err(e) => self.status = Some(format!("projects failed: {e}")),
        }
    }

    /// Project `number`'s items landed. A stale answer (another org, or a
    /// project no longer filtered on) is dropped. A failure with nothing yet
    /// loaded drops the filter, so the list is never left empty by it; with
    /// items already showing, they stay and the status line says so.
    pub fn apply_project_items(
        &mut self,
        org: &str,
        number: u64,
        result: Result<ProjectItems, String>,
    ) {
        if org != self.org {
            return;
        }
        if self.projects.items_in_flight == Some(number) {
            self.projects.items_in_flight = None;
        }
        // The rows are rebuilt under whatever is open: a confirm or an input
        // acting on "the selected issue" must still find the same one, so the
        // selection follows the issue, not the row index (as `set_data` does).
        let key = self.selected_key();
        let Some(filter) = self
            .filters
            .project
            .as_mut()
            .filter(|p| p.project.number == number)
        else {
            return;
        };
        match result {
            Ok(items) => filter.items = Some(Arc::new(items)),
            Err(e) if filter.items.is_none() => {
                self.filters.project = None;
                self.status = Some(format!("project filter cleared: {e}"));
            }
            Err(e) => self.status = Some(format!("project refresh failed: {e}")),
        }
        // The snapshot keeps the items (#226), so this is a settle too.
        self.data_gen += 1;
        self.rebuild_rows();
        self.expand_single_visible();
        self.reselect(key);
        if let Some((id, open)) = self.projects.resume_pr.take() {
            self.reselect(Some(id));
            if open && self.selected_project_pr().is_some() && !self.detail.open {
                self.open_detail();
            }
        }
    }

    /// Enter on the filter menu's project row: the picker, or a fetch of the
    /// list it needs first.
    pub fn open_project_picker(&mut self) {
        if !self.projects.supported {
            self.status = Some("projects not supported by this provider".into());
            return;
        }
        if self.projects.list.is_none() {
            self.projects.picker_waiting = true;
            self.status = Some("loading projects…".into());
            return;
        }
        let options = self.project_options();
        let current = self.current_filter_value(FilterField::Project);
        let initial = options.iter().position(|v| v == &current).unwrap_or(0);
        self.picker.start(options, initial);
        self.mode = Mode::SelectField(FilterField::Project);
    }

    /// The project picker's rows: `—` (no project), then each open project.
    /// The filtered project stays offered even if it has since closed.
    pub fn project_options(&self) -> Vec<String> {
        let mut opts = vec!["\u{2014}".to_string()];
        let list = self.projects.list.as_deref().unwrap_or_default();
        opts.extend(list.iter().map(ProjectRef::label));
        if let Some(p) = &self.filters.project
            && !list.contains(&p.project)
        {
            opts.push(p.project.label());
        }
        opts
    }

    /// Set the project filter from a picker row's label; empty clears it.
    /// Choosing the project already filtered keeps its items.
    pub fn set_project_filter(&mut self, label: &str) {
        if label.is_empty() {
            self.filters.project = None;
            return;
        }
        if self
            .filters
            .project
            .as_ref()
            .is_some_and(|p| p.project.label() == label)
        {
            return;
        }
        self.filters.project = self
            .projects
            .list
            .as_deref()
            .unwrap_or_default()
            .iter()
            .find(|p| p.label() == label)
            .cloned()
            .map(ProjectFilter::new);
    }

    /// The Status sub-filter's options (#290), in the board's order: the
    /// project's own options, then values its items carry that it no longer
    /// lists, then No status.
    pub fn project_status_options(&self) -> Vec<String> {
        let Some(items) = self.filters.project.as_ref().and_then(|p| p.items.as_ref()) else {
            return Vec::new();
        };
        let seen: Vec<Option<String>> = items
            .issues
            .values()
            .cloned()
            .chain(items.prs.iter().map(|p| p.status.clone()))
            .collect();
        status_order(&items.statuses, seen.iter())
            .into_iter()
            .map(|s| s.unwrap_or_else(|| NO_STATUS.to_string()))
            .collect()
    }

    /// Issue `id`'s Status in the filtered project; `None` with no project
    /// filter or no Status.
    pub fn project_status(&self, id: &str) -> Option<&str> {
        self.filters.project.as_ref()?.status_of(id)
    }

    /// The info bar's project part: which project, and how much of it is
    /// loaded — `project: SRE Harness · 15 of 63 loaded`. Loaded, not shown:
    /// other filters may still hide some of them.
    pub fn project_indicator(&self) -> Option<String> {
        let p = self.filters.project.as_ref()?;
        let Some(items) = &p.items else {
            return Some(format!("project: {} · loading…", p.project.title));
        };
        let loaded = self
            .repos
            .iter()
            .flat_map(|r| &r.issues)
            .filter(|i| items.issues.contains_key(&i.id))
            .count();
        // Issues loaded of the issues it holds; its PRs apart (#289), never
        // counted as issues; and what is neither, only when there is any.
        let mut out = format!(
            "project: {} · {loaded} of {} issues",
            p.project.title,
            items.issues.len()
        );
        match items.prs.len() {
            0 => {}
            1 => out.push_str(" · 1 PR"),
            n => out.push_str(&format!(" · {n} PRs")),
        }
        let elsewhere = self.prs_elsewhere();
        if elsewhere > 0 {
            out.push_str(&format!(" ({elsewhere} elsewhere)"));
        }
        if items.other > 0 {
            out.push_str(&format!(" · {} other", items.other));
        }
        Some(out)
    }

    /// The detail pane's project line for the selected issue, while a
    /// project filter is on: `project: SRE Harness · status: Backlog`.
    pub fn selected_project_line(&self) -> Option<String> {
        let p = self.filters.project.as_ref()?;
        let issue = self.selected_issue()?;
        if !p.admits(&issue.id) {
            return None;
        }
        Some(match p.status_of(&issue.id) {
            Some(s) => format!("project: {} · status: {s}", p.project.title),
            None => format!("project: {} · status: —", p.project.title),
        })
    }

    /// The filter menu's rows, in order: the project row only when the
    /// provider can read projects.
    pub fn filter_menu_rows(&self) -> Vec<FilterField> {
        FilterField::ALL
            .into_iter()
            .filter(|&f| {
                !matches!(f, FilterField::Project | FilterField::ProjectStatus)
                    || self.projects.supported
            })
            .collect()
    }

    /// Move the filter menu's cursor one visible row down (`+1`) or up
    /// (`-1`), wrapping and skipping hidden rows.
    pub fn filter_menu_step(&mut self, down: bool) {
        let rows = self.filter_menu_rows();
        let at = rows
            .iter()
            .position(|&f| f == self.filter_menu_field)
            .unwrap_or(0);
        let next = if down {
            (at + 1) % rows.len()
        } else {
            (at + rows.len() - 1) % rows.len()
        };
        self.filter_menu_field = rows[next];
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn app() -> App {
        let mut a = App::new("org".into(), None, false, false, String::new());
        a.projects.supported = true;
        a.set_data(vec![RepoIssues {
            repo: "r".into(),
            repo_url: "ru".into(),
            issues: (1..=3).map(|n| issue(&format!("I_{n}"), n)).collect(),
        }]);
        a
    }

    /// Issue `n` was updated `n` minutes after a fixed base, so the default
    /// newest-first sort is `3, 2, 1` on every platform. Separate
    /// `Utc::now()` calls can tie on a coarse clock (macOS), and a tie keeps
    /// insertion order.
    fn issue(id: &str, n: u64) -> Issue {
        let base = chrono::DateTime::parse_from_rfc3339("2026-12-01T00:00:00Z")
            .unwrap()
            .with_timezone(&Utc);
        let at = base + chrono::TimeDelta::minutes(n as i64);
        Issue {
            created_at: at,
            updated_at: at,
            ..Issue::fixture(id, n)
        }
    }

    fn sre() -> ProjectRef {
        ProjectRef {
            number: 2,
            title: "SRE Harness".into(),
        }
    }

    fn items() -> ProjectItems {
        ProjectItems {
            issues: [
                ("I_1".to_string(), Some("Backlog".to_string())),
                ("I_3".to_string(), None),
            ]
            .into_iter()
            .collect(),
            other: 5,
            statuses: vec!["Backlog".into(), "In Progress".into(), "Done".into()],
            prs: Vec::new(),
        }
    }

    fn visible(a: &App) -> Vec<u64> {
        a.rows
            .iter()
            .filter_map(|r| match r {
                Row::Issue {
                    repo_idx,
                    issue_idx,
                    ..
                } => Some(a.repos[*repo_idx].issues[*issue_idx].number),
                _ => None,
            })
            .collect()
    }

    fn filtered(a: &mut App) {
        a.projects.list = Some(vec![sre()]);
        a.set_project_filter(&sre().label());
        a.rebuild_rows();
    }

    #[test]
    fn a_chosen_project_admits_nothing_until_its_items_land() {
        let mut a = app();
        filtered(&mut a);
        assert!(visible(&a).is_empty(), "never everything while loading");
        assert_eq!(a.project_work(), vec![ProjectWork::Items(2)]);
        assert!(a.project_work().is_empty(), "asked for once");
        assert_eq!(
            a.project_indicator().as_deref(),
            Some("project: SRE Harness · loading…")
        );
        a.apply_project_items("org", 2, Ok(items()));
        assert_eq!(visible(&a), vec![3, 1]);
        assert_eq!(a.projects.items_in_flight, None);
    }

    #[test]
    fn the_indicator_counts_items_the_list_does_not_hold() {
        let mut a = app();
        filtered(&mut a);
        a.project_work();
        a.apply_project_items("org", 2, Ok(items()));
        // Two issues loaded of 2, and 5 items that are neither (#289: PRs
        // are counted apart, drafts and hidden items as other).
        assert_eq!(
            a.project_indicator().as_deref(),
            Some("project: SRE Harness · 2 of 2 issues · 5 other")
        );
    }

    #[test]
    fn status_is_shown_only_for_members_with_one() {
        let mut a = app();
        filtered(&mut a);
        a.apply_project_items("org", 2, Ok(items()));
        assert_eq!(a.project_status("I_1"), Some("Backlog"));
        assert_eq!(a.project_status("I_3"), None);
        assert_eq!(a.project_status("I_2"), None);
        a.filters.project = None;
        assert_eq!(a.project_status("I_1"), None, "only while filtered");
    }

    #[test]
    fn a_first_failure_drops_the_filter_and_a_refresh_failure_keeps_it() {
        let mut a = app();
        filtered(&mut a);
        a.apply_project_items("org", 2, Err("token lacks read:project".into()));
        assert!(a.filters.project.is_none());
        assert_eq!(visible(&a).len(), 3, "the list is not left empty");
        assert!(a.status.as_deref().unwrap().contains("read:project"));

        filtered(&mut a);
        a.apply_project_items("org", 2, Ok(items()));
        assert_eq!(a.project_refresh(), Some(2));
        a.apply_project_items("org", 2, Err("boom".into()));
        assert!(a.filters.project.as_ref().unwrap().items.is_some());
        assert_eq!(visible(&a), vec![3, 1]);
    }

    #[test]
    fn a_refresh_that_changes_membership_keeps_the_selected_issue() {
        let mut a = app();
        filtered(&mut a);
        a.apply_project_items("org", 2, Ok(items()));
        // Rows: header, #3, #1. Select #1, then a refresh adds #2 above it.
        a.selected = 2;
        assert_eq!(a.selected_issue().unwrap().id, "I_1");
        let mut more = items();
        more.issues.insert("I_2".into(), None);
        a.apply_project_items("org", 2, Ok(more));
        assert_eq!(
            a.selected_issue().unwrap().id,
            "I_1",
            "a pending confirm or input must not retarget"
        );
    }

    #[test]
    fn stale_answers_are_dropped() {
        let mut a = app();
        filtered(&mut a);
        a.apply_project_items("other", 2, Ok(items()));
        a.apply_project_items("org", 9, Ok(items()));
        assert!(a.filters.project.as_ref().unwrap().items.is_none());
    }

    #[test]
    fn the_picker_waits_for_the_list_then_opens() {
        let mut a = app();
        a.mode = Mode::FilterMenu;
        a.open_project_picker();
        assert_eq!(a.mode, Mode::FilterMenu);
        assert_eq!(a.project_work(), vec![ProjectWork::List]);
        a.apply_project_list("org", Ok(vec![sre()]));
        assert_eq!(a.mode, Mode::SelectField(FilterField::Project));
        assert_eq!(
            a.picker.options,
            vec!["\u{2014}".to_string(), "SRE Harness (#2)".to_string()]
        );
    }

    #[test]
    fn rechoosing_the_same_project_keeps_its_items() {
        let mut a = app();
        filtered(&mut a);
        a.apply_project_items("org", 2, Ok(items()));
        a.set_project_filter(&sre().label());
        assert!(a.filters.project.as_ref().unwrap().items.is_some());
        a.set_project_filter("");
        assert!(a.filters.project.is_none());
    }

    #[test]
    fn the_project_row_is_hidden_without_support() {
        let mut a = app();
        assert!(a.filter_menu_rows().contains(&FilterField::Project));
        a.projects.supported = false;
        assert!(!a.filter_menu_rows().contains(&FilterField::Project));
        a.filter_menu_field = FilterField::ClosedBefore;
        a.filter_menu_step(true);
        assert_eq!(a.filter_menu_field, FilterField::HideEmpty);
        a.filter_menu_step(false);
        assert_eq!(a.filter_menu_field, FilterField::ClosedBefore);
    }

    #[test]
    fn the_layout_keeps_the_project_and_the_snapshot_its_items() {
        let mut a = app();
        filtered(&mut a);
        a.apply_project_items("org", 2, Ok(items()));
        a.fetched_at = Some(Utc::now());
        a.loaded = Some(super::super::Loaded {
            scope: Default::default(),
            repo: None,
        });

        let layout = a.layout("github");
        assert_eq!(layout.filters.project, Some(sre()));
        let snap = a.snapshot().expect("loaded");
        assert_eq!(snap.project.as_ref().map(|p| p.number), Some(2));

        // A fresh start: the layout gives the project, the snapshot its
        // items, before any fetch.
        let mut b = App::new("org".into(), None, false, false, String::new());
        b.projects.supported = true;
        b.apply_layout(&layout, false);
        assert!(b.filters.project.as_ref().unwrap().items.is_none());
        b.apply_snapshot(snap);
        assert_eq!(visible(&b), vec![3, 1]);
        assert_eq!(b.project_status("I_1"), Some("Backlog"));
        // The refresh that follows still refetches them.
        assert_eq!(b.project_refresh(), Some(2));
    }

    #[test]
    fn a_saved_project_is_dropped_where_projects_are_unsupported() {
        let mut a = app();
        filtered(&mut a);
        let layout = a.layout("github");
        let mut b = App::new("org".into(), None, false, false, String::new());
        b.apply_layout(&layout, false);
        assert!(b.filters.project.is_none());
    }

    #[test]
    fn a_layout_written_before_projects_reads_as_none() {
        let mut a = app();
        let mut json = serde_json::to_value(a.layout("github")).unwrap();
        json["filters"].as_object_mut().unwrap().remove("project");
        let back: crate::tui::layout_state::Layout = serde_json::from_value(json).unwrap();
        a.apply_layout(&back, false);
        assert!(a.filters.project.is_none());
    }

    #[test]
    fn an_org_switch_forgets_projects_but_not_support() {
        let mut a = app();
        filtered(&mut a);
        a.switch_org("other".into());
        assert!(a.filters.project.is_none());
        assert!(a.projects.list.is_none());
        assert!(a.projects.supported);
    }
}
