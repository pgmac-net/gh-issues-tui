//! The selection follows the chosen row through every rebuild (#276, ADR
//! 0016).
//!
//! `rebuild_rows` used to keep only the selection's *index*, so a filter
//! change, a sort or a search answer left the cursor on whichever issue came
//! to sit at that row. Now every rebuild puts it back on the **chosen row** —
//! the row the user last moved to — and while that row is hidden, on a
//! **stand-in** next to where it was. When a later rebuild shows the chosen
//! row again, the cursor returns to it; moving off the stand-in makes the new
//! row the chosen one.

use super::prelude::*;
use super::rows::RowKey;

/// What names a row across rebuilds: an issue, PR or context row by its id
/// (and, for a dim row from another repo, the group it is drawn in), or a
/// header by its group.
#[derive(Debug, Clone, PartialEq, Eq, Hash)]
pub(super) enum SelKey {
    Row(RowKey),
    Repo(String),
    Status(String),
}

impl SelKey {
    fn is_header(&self) -> bool {
        matches!(self, SelKey::Repo(_) | SelKey::Status(_))
    }

    fn id(&self) -> Option<&str> {
        match self {
            SelKey::Row(k) => Some(k.id.as_str()),
            SelKey::Repo(_) | SelKey::Status(_) => None,
        }
    }
}

/// The chosen row, and where the cursor was put while it is hidden. Reset as
/// a whole by `switch_org`.
#[derive(Debug, Default)]
pub struct SelectionState {
    /// The row the user last moved to on purpose.
    chosen: Option<SelKey>,
    /// `Some` only while the chosen row is hidden: the stand-in the cursor
    /// was put on (`Some(None)` when there was no row to put it on).
    stand_in: Option<Option<SelKey>>,
    /// Each row's key, taken when the rows were built. Rows index into data
    /// that callers replace *before* rebuilding, so the old rows can only be
    /// read back through this.
    keys: Vec<Option<SelKey>>,
}

impl SelectionState {
    /// The user put the cursor somewhere on purpose: the next rebuild takes
    /// that row as the chosen one, even when it is the stand-in.
    pub fn moved(&mut self) {
        self.stand_in = None;
    }
}

impl App {
    /// The key a row is found again by.
    pub(super) fn row_sel_key(&self, row: &Row) -> Option<SelKey> {
        let group = |repo_idx: usize| self.repos.get(repo_idx).map(|r| r.repo.clone());
        match row {
            Row::RepoHeader { repo_idx } => group(*repo_idx).map(SelKey::Repo),
            Row::StatusHeader { group } => self
                .status_groups
                .get(*group)
                .map(|g| SelKey::Status(g.key().to_string())),
            Row::ProjectPr { .. } => self.row_pr(row).map(|pr| {
                SelKey::Row(RowKey {
                    id: pr.id.clone(),
                    link_in: None,
                })
            }),
            Row::Issue { .. } => self
                .row_issue_id(row)
                .map(|id| SelKey::Row(id.to_string().into())),
            Row::Context { repo_idx, of, .. } => {
                let id = self.row_issue_id(row)?.to_string();
                // As `selected_key_for`: a dim row drawn outside its own
                // group is found again in that group (#260, #261).
                let link_in = match of {
                    ContextRef::Loaded { repo_idx: home, .. } if home != repo_idx => {
                        group(*repo_idx)
                    }
                    ContextRef::Outside { .. } => group(*repo_idx),
                    ContextRef::Loaded { .. } | ContextRef::Stub { .. } => None,
                };
                Some(SelKey::Row(RowKey { id, link_in }))
            }
        }
    }

    /// Put the cursor back after `rebuild_rows` built new rows: on the chosen
    /// row if it is shown, else on a stand-in. `old` and `old_at` are the
    /// rows' keys and the cursor before the rebuild.
    pub(super) fn place_selection(&mut self, old: Vec<Option<SelKey>>, old_at: usize) {
        let new: Vec<Option<SelKey>> = self.rows.iter().map(|r| self.row_sel_key(r)).collect();
        let cur = old.get(old_at).cloned().flatten();
        // Off the stand-in means the user moved: the cursor's row is chosen.
        if self.selection.stand_in.as_ref() != Some(&cur) {
            self.selection.chosen.clone_from(&cur);
            self.selection.stand_in = None;
        }
        let clamp = |at: usize, len: usize| at.min(len.saturating_sub(1));
        self.selected = clamp(self.selected, self.rows.len());
        let Some(chosen) = self.selection.chosen.clone() else {
            self.selection.keys = new;
            return;
        };
        // Visible rows (issues, PRs, headers) win over context rows, as in
        // `reselect`: an id can be both an issue in one place and dim in
        // another.
        let mut index: HashMap<&SelKey, usize> = HashMap::new();
        let mut by_id: HashMap<&str, usize> = HashMap::new();
        for pass_context in [false, true] {
            for (i, (row, key)) in self.rows.iter().zip(&new).enumerate() {
                let Some(key) = key else { continue };
                if matches!(row, Row::Context { .. }) != pass_context {
                    continue;
                }
                index.entry(key).or_insert(i);
                if let Some(id) = key.id() {
                    by_id.entry(id).or_insert(i);
                }
            }
        }
        if let Some(&at) = index.get(&chosen) {
            self.selected = at;
            self.selection.stand_in = None;
        } else {
            // The same issue drawn elsewhere (dim, or in its home group) is
            // the closest stand-in; then a stand-in already in place, which
            // stays put; then the neighbours of where the cursor was.
            let at = chosen
                .id()
                .and_then(|id| by_id.get(id).copied())
                .or_else(|| cur.as_ref().and_then(|k| index.get(k).copied()))
                .or_else(|| stand_in_at(&old, old_at, &index))
                .unwrap_or_else(|| clamp(self.selected, self.rows.len()));
            self.selected = at;
            self.selection.stand_in = Some(new.get(at).cloned().flatten());
        }
        self.selection.keys = new;
    }

    /// Take the selection snapshot a rebuild starts from.
    pub(super) fn take_selection_keys(&mut self) -> Vec<Option<SelKey>> {
        std::mem::take(&mut self.selection.keys)
    }
}

/// Where the cursor goes when the row at `at` in `old` is gone: the nearest
/// surviving row below it in its group, else above it, else the group's
/// header, else the nearest row of another group (below first). `None` when
/// nothing survived.
fn stand_in_at(
    old: &[Option<SelKey>],
    at: usize,
    index: &HashMap<&SelKey, usize>,
) -> Option<usize> {
    let shown = |i: usize| old.get(i)?.as_ref().and_then(|k| index.get(k).copied());
    let header = |i: usize| {
        old.get(i)
            .and_then(Option::as_ref)
            .is_some_and(SelKey::is_header)
    };
    let at = at.min(old.len().saturating_sub(1));
    // The group's rows: after the header at or above `at`, up to the next.
    let start = (0..=at).rev().find(|&i| header(i));
    let end = (at + 1..old.len())
        .find(|&i| header(i))
        .unwrap_or(old.len());
    let first_row = start.map_or(0, |h| h + 1);
    (at + 1..end)
        .find_map(shown)
        .or_else(|| (first_row..at).rev().find_map(shown))
        .or_else(|| start.and_then(shown))
        .or_else(|| (end..old.len()).find_map(shown))
        .or_else(|| (0..start.unwrap_or(at)).rev().find_map(shown))
}

#[cfg(test)]
mod tests {
    use super::*;
    use chrono::TimeDelta;

    /// `alpha`: #1 disk full, #2 login, #3 disk slow, #4 ui; `beta`: #5 disk
    /// quota, #6 docs. Listed in number order (most recently updated first).
    fn app() -> App {
        let base = Utc::now();
        let issue = |n: u64, title: &str| Issue {
            title: title.into(),
            updated_at: base - TimeDelta::minutes(n as i64),
            ..Issue::fixture(&format!("I_{n}"), n)
        };
        let mut a = App::new("org".into(), None, false, false, "{repo}#{number}".into());
        a.set_data(vec![
            RepoIssues {
                repo: "alpha".into(),
                repo_url: "u".into(),
                issues: vec![
                    issue(1, "disk full"),
                    issue(2, "login"),
                    issue(3, "disk slow"),
                    issue(4, "ui"),
                ],
            },
            RepoIssues {
                repo: "beta".into(),
                repo_url: "u".into(),
                issues: vec![issue(5, "disk quota"), issue(6, "docs")],
            },
        ]);
        a
    }

    /// What the cursor is on: an issue id, or `H <group>` for a header.
    fn on(a: &App) -> String {
        match a.rows.get(a.selected) {
            Some(Row::RepoHeader { repo_idx }) => format!("H {}", a.repos[*repo_idx].repo),
            Some(Row::StatusHeader { group }) => format!("H {}", a.status_groups[*group].key()),
            Some(row) => a
                .row_issue_id(row)
                .map(str::to_string)
                .or_else(|| a.row_pr(row).map(|p| p.id.clone()))
                .unwrap_or_default(),
            None => "nothing".into(),
        }
    }

    fn pick(a: &mut App, id: &str) {
        a.reselect(Some(id.to_string()));
        assert_eq!(on(a), id);
    }

    fn search(a: &mut App, text: &str) {
        a.apply_filter_input(InputKind::FilterField(FilterField::Text), text);
    }

    #[test]
    fn a_hidden_row_stands_in_with_its_neighbour_below() {
        let mut a = app();
        pick(&mut a, "I_2");
        search(&mut a, "disk");
        assert_eq!(on(&a), "I_3");
    }

    #[test]
    fn with_nothing_below_in_its_group_the_neighbour_above() {
        let mut a = app();
        pick(&mut a, "I_4");
        search(&mut a, "disk");
        assert_eq!(on(&a), "I_3");
    }

    #[test]
    fn with_nothing_left_in_its_group_the_groups_header() {
        let mut a = app();
        a.filters.hide_empty = false;
        pick(&mut a, "I_2");
        search(&mut a, "docs");
        assert_eq!(on(&a), "H alpha");
    }

    #[test]
    fn with_its_group_gone_the_nearest_group() {
        let mut a = app();
        a.filters.hide_empty = true;
        pick(&mut a, "I_2");
        search(&mut a, "docs");
        assert_eq!(on(&a), "H beta");
    }

    #[test]
    fn clearing_the_filter_returns_to_the_chosen_row() {
        let mut a = app();
        pick(&mut a, "I_2");
        search(&mut a, "disk");
        search(&mut a, "slow");
        search(&mut a, "");
        assert_eq!(on(&a), "I_2");
    }

    #[test]
    fn a_filter_that_hides_everything_still_returns() {
        let mut a = app();
        a.filters.hide_empty = true;
        pick(&mut a, "I_2");
        search(&mut a, "no such words");
        assert_eq!(on(&a), "nothing");
        search(&mut a, "");
        assert_eq!(on(&a), "I_2");
    }

    #[test]
    fn moving_while_it_is_hidden_chooses_the_new_row() {
        let mut a = app();
        pick(&mut a, "I_2");
        search(&mut a, "disk");
        a.move_selection(1); // past I_3 to beta's header
        a.move_selection(1);
        assert_eq!(on(&a), "I_5");
        search(&mut a, "");
        assert_eq!(on(&a), "I_5");
    }

    #[test]
    fn moving_back_onto_the_stand_in_still_counts_as_a_move() {
        let mut a = app();
        pick(&mut a, "I_2");
        search(&mut a, "disk");
        assert_eq!(on(&a), "I_3");
        a.move_selection(1);
        a.move_selection(-1);
        search(&mut a, "");
        assert_eq!(on(&a), "I_3");
    }

    #[test]
    fn a_sort_keeps_the_issue() {
        let mut a = app();
        pick(&mut a, "I_2");
        a.sort_desc = !a.sort_desc;
        a.rebuild_rows();
        assert_eq!(on(&a), "I_2");
    }

    #[test]
    fn the_state_filter_keeps_the_issue() {
        let mut a = app();
        pick(&mut a, "I_3");
        a.state_filter = StateFilter::All;
        a.rebuild_rows();
        assert_eq!(on(&a), "I_3");
    }

    /// Semantic hits widen the text match after the search was submitted:
    /// the answer lands as a rebuild, which must not move the cursor.
    #[test]
    fn a_search_answer_landing_keeps_the_issue() {
        let mut a = app();
        search(&mut a, "disk");
        pick(&mut a, "I_3");
        a.filters.semantic_hits = HashSet::from(["I_2".to_string()]);
        a.rebuild_rows();
        assert_eq!(on(&a), "I_3");
    }

    #[test]
    fn a_refetch_while_hidden_keeps_the_chosen_row() {
        let mut a = app();
        pick(&mut a, "I_2");
        search(&mut a, "disk");
        let repos = a.repos.clone();
        a.set_data(repos);
        assert_eq!(on(&a), "I_3");
        search(&mut a, "");
        assert_eq!(on(&a), "I_2");
    }

    #[test]
    fn a_selected_header_stays_selected() {
        let mut a = app();
        a.select_row(5); // beta's header
        assert_eq!(on(&a), "H beta");
        search(&mut a, "disk");
        assert_eq!(on(&a), "H beta");
    }

    /// A collapse puts the cursor on the header on purpose: expanding again
    /// must not carry it back into the group.
    #[test]
    fn a_collapse_chooses_the_header() {
        let mut a = app();
        pick(&mut a, "I_2");
        a.set_current_collapsed(true);
        assert_eq!(on(&a), "H alpha");
        a.set_current_collapsed(false);
        assert_eq!(on(&a), "H alpha");
    }

    #[test]
    fn switching_org_forgets_the_chosen_row() {
        let mut a = app();
        pick(&mut a, "I_2");
        search(&mut a, "disk");
        a.switch_org("other".into());
        assert_eq!(a.selection.chosen, None);
        assert_eq!(a.selection.stand_in, None);
        assert!(a.selection.keys.is_empty());
    }

    /// The board (#288): a Status group is the group a stand-in stays in.
    #[test]
    fn on_the_board_the_stand_in_is_found_by_status_group() {
        let mut a = super::super::project_prs_test_app();
        a.state_filter = StateFilter::All;
        a.toggle_board();
        assert!(a.board_active());
        pick(&mut a, "A2"); // Backlog
        a.apply_multi_filter(FilterField::ProjectStatus, vec!["Done".into()]);
        assert_eq!(on(&a), "H Done");
        a.apply_multi_filter(FilterField::ProjectStatus, vec![]);
        assert_eq!(on(&a), "A2");
    }
}
