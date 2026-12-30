//! Find in the list (#314): `/` moves the selection to a row by its text
//! without filtering anything.
//!
//! Rows are read at the moment of each step and no row index is kept, so a
//! rebuild under an open prompt cannot leave a stale one. Folded rows are not
//! in `App.rows`, so they are not searched and no fold is ever changed.

use super::prelude::*;

/// What outlives the prompt. Session-only: never saved in the layout.
#[derive(Debug, Default)]
pub struct FindState {
    /// The last search, which `Enter` on an empty prompt brings back.
    pub last: String,
}

/// What a row can be found by: the names on it, and its number.
struct RowText<'a> {
    names: [Option<&'a str>; 2],
    number: Option<u64>,
}

impl RowText<'_> {
    /// `needle` is already lowercase. A number matches only when typed with
    /// its `#`, so `12` does not land on every `#12x`.
    fn matches(&self, needle: &str) -> bool {
        self.names
            .iter()
            .flatten()
            .any(|n| n.to_lowercase().contains(needle))
            || (needle.starts_with('#')
                && self
                    .number
                    .is_some_and(|n| format!("#{n}").starts_with(needle)))
    }
}

impl App {
    /// The names and number drawn on `row`, matching `ui::list`: a repo name
    /// counts wherever a row shows one.
    fn row_find_text<'a>(&'a self, row: &'a Row) -> RowText<'a> {
        let none = RowText {
            names: [None, None],
            number: None,
        };
        let named = |name| RowText {
            names: [Some(name), None],
            number: None,
        };
        let group = |idx: usize| self.repos.get(idx).map(|r| r.repo.as_str());
        match row {
            Row::RepoHeader { repo_idx } => group(*repo_idx).map_or(none, named),
            Row::StatusHeader { group } => self
                .status_groups
                .get(*group)
                .map_or(none, |g| named(g.label())),
            Row::ProjectPr { .. } => self.row_pr(row).map_or(none, |pr| RowText {
                names: [
                    Some(pr.title.as_str()),
                    // A PR row always draws its `repo#N`.
                    Some(pr.pr.repo.as_str()),
                ],
                number: Some(pr.pr.number),
            }),
            Row::Issue { repo_idx, .. } => self.row_issue(row).map_or(none, |i| RowText {
                names: [
                    Some(i.title.as_str()),
                    // Status groups mix repos, so a board row names its own.
                    group(*repo_idx).filter(|_| self.board_active()),
                ],
                number: Some(i.number),
            }),
            Row::Context { repo_idx, .. } => {
                let (title, number, home) = if let Some(i) = self.context_issue(row) {
                    let home = match self.row_outside(row) {
                        Some(o) => Some(o.repo.as_str()),
                        None => self.issue_repo(&i.id),
                    };
                    (i.title.as_str(), i.number, home)
                } else if let Some(s) = self.row_stub(row) {
                    (s.title.as_str(), s.number, Some(s.repo.as_str()))
                } else {
                    return none;
                };
                RowText {
                    // A dim row from another repo names it.
                    names: [Some(title), home.filter(|h| Some(*h) != group(*repo_idx))],
                    number: Some(number),
                }
            }
        }
    }

    /// Rows whose text matches `query`, in list order.
    pub fn find_matches(&self, query: &str) -> Vec<usize> {
        if query.is_empty() {
            return Vec::new();
        }
        let needle = query.to_lowercase();
        self.rows
            .iter()
            .enumerate()
            .filter(|(_, row)| self.row_find_text(row).matches(&needle))
            .map(|(idx, _)| idx)
            .collect()
    }

    /// Move to the first match at or below the cursor, wrapping.
    pub fn find_from_selection(&mut self, query: &str) {
        let matches = self.find_matches(query);
        let next = matches.iter().find(|&&i| i >= self.selected);
        if let Some(&idx) = next.or_else(|| matches.first()) {
            self.select_row(idx);
        }
    }

    /// Move to the next (`forward`) or previous match, wrapping.
    pub fn find_step(&mut self, query: &str, forward: bool) {
        let matches = self.find_matches(query);
        let at = self.selected;
        let next = if forward {
            matches
                .iter()
                .find(|&&i| i > at)
                .or_else(|| matches.first())
        } else {
            matches
                .iter()
                .rfind(|&&i| i < at)
                .or_else(|| matches.last())
        };
        if let Some(&idx) = next {
            self.select_row(idx);
        }
    }

    /// The cursor's 1-based place among the matches (`None` when it is not on
    /// one), and how many there are.
    pub fn find_position(&self, query: &str) -> (Option<usize>, usize) {
        let matches = self.find_matches(query);
        let at = matches.iter().position(|&i| i == self.selected);
        (at.map(|i| i + 1), matches.len())
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::tui::app::board::board_test_app;
    use chrono::TimeDelta;

    /// Rows: 0 `H alpha`, 1 #1 Disk full, 2 #2 login, 3 #12 disk slow,
    /// 4 `H beta`, 5 #5 disk quota, 6 #120 docs.
    fn app() -> App {
        let base = Utc::now();
        let issue = |n: u64, age: i64, title: &str| Issue {
            title: title.into(),
            updated_at: base - TimeDelta::minutes(age),
            ..Issue::fixture(&format!("I_{n}"), n)
        };
        let mut a = App::new("org".into(), None, false, false, "{repo}#{number}".into());
        a.set_data(vec![
            RepoIssues {
                repo: "alpha".into(),
                repo_url: "u".into(),
                issues: vec![
                    issue(1, 1, "Disk full"),
                    issue(2, 2, "login"),
                    issue(12, 3, "disk slow"),
                ],
            },
            RepoIssues {
                repo: "beta".into(),
                repo_url: "u".into(),
                issues: vec![issue(5, 4, "disk quota"), issue(120, 5, "docs")],
            },
        ]);
        a.select_row(0);
        a
    }

    #[test]
    fn matches_titles_whatever_the_case() {
        assert_eq!(app().find_matches("disk"), vec![1, 3, 5]);
        assert_eq!(app().find_matches("DISK F"), vec![1]);
    }

    #[test]
    fn matches_repo_headers() {
        assert_eq!(app().find_matches("bet"), vec![4]);
    }

    #[test]
    fn a_number_matches_only_with_its_hash_and_as_a_prefix() {
        assert_eq!(app().find_matches("#12"), vec![3, 6]);
        assert_eq!(app().find_matches("12"), Vec::<usize>::new());
    }

    #[test]
    fn an_empty_query_matches_nothing() {
        assert_eq!(app().find_matches(""), Vec::<usize>::new());
    }

    #[test]
    fn finding_starts_at_the_cursor_and_keeps_it_while_it_matches() {
        let mut a = app();
        a.select_row(2);
        a.find_from_selection("disk");
        assert_eq!(a.selected, 3, "first match below the cursor");
        a.find_from_selection("disk s");
        assert_eq!(a.selected, 3, "still matches, so it stays");
    }

    #[test]
    fn finding_wraps_to_the_top() {
        let mut a = app();
        a.select_row(6);
        a.find_from_selection("disk");
        assert_eq!(a.selected, 1);
    }

    #[test]
    fn no_match_leaves_the_cursor_alone() {
        let mut a = app();
        a.select_row(2);
        a.find_from_selection("zzz");
        a.find_step("zzz", true);
        assert_eq!(a.selected, 2);
    }

    #[test]
    fn stepping_goes_both_ways_and_wraps() {
        let mut a = app();
        a.select_row(3);
        a.find_step("disk", true);
        assert_eq!(a.selected, 5);
        a.find_step("disk", true);
        assert_eq!(a.selected, 1, "past the last match");
        a.find_step("disk", false);
        assert_eq!(a.selected, 5, "before the first match");
        a.find_step("disk", false);
        assert_eq!(a.selected, 3);
    }

    #[test]
    fn the_position_counts_matches_from_the_top() {
        let mut a = app();
        a.select_row(3);
        assert_eq!(a.find_position("disk"), (Some(2), 3));
        a.select_row(2);
        assert_eq!(a.find_position("disk"), (None, 3));
    }

    #[test]
    fn folded_and_filtered_rows_are_not_searched_and_stay_that_way() {
        let mut a = app();
        a.select_row(0);
        a.toggle_collapse();
        let rows = a.rows.clone();
        // Rows now: H alpha, H beta, disk quota, docs.
        assert_eq!(a.find_matches("disk"), vec![2]);
        a.find_from_selection("disk");
        assert_eq!(a.rows, rows, "nothing unfolded or filtered");
        assert!(a.filters.text.is_empty());

        a.filters.text = "quota".into();
        a.rebuild_rows();
        assert_eq!(a.find_matches("docs"), Vec::<usize>::new());
    }

    #[test]
    fn a_found_row_stays_chosen_through_a_rebuild() {
        let mut a = app();
        a.find_from_selection("quota");
        a.sort_desc = !a.sort_desc;
        a.rebuild_rows();
        assert_eq!(a.selected_issue().map(|i| i.number), Some(5));
    }

    #[test]
    fn the_board_matches_status_headers_and_the_repo_drawn_on_a_row() {
        let a = board_test_app();
        assert!(a.board_active());
        let header = a.find_matches("backlog");
        assert_eq!(header.len(), 1);
        assert!(matches!(a.rows[header[0]], Row::StatusHeader { .. }));
        let web = a.find_matches("web");
        assert!(!web.is_empty());
        assert!(web.iter().all(|&i| matches!(a.rows[i], Row::Issue { .. })));
    }
}
