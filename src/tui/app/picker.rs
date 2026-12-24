use super::prelude::*;

/// Sorts after the four known ranks: a `priority:<value>` label the
/// convention does not recognise and inference has no opinion on.
const UNRECOGNISED_PRIORITY: u8 = 5;

/// One row of the priority filter picker, carrying the three sort keys by
/// name rather than by tuple position.
struct PriorityOption {
    text: String,
    rank: u8,
    /// Came from a `priority:<value>` label. Sorts ahead of an inferred label
    /// of the same rank.
    convention: bool,
}

/// Everything a list-of-choices popup needs, for every mode that shows one:
/// the option list, the type-ahead filter narrowing it, the highlighted
/// position, the multi-select working set, and the staleness guards for the
/// pickers whose options are fetched.
///
/// These reset together each time a picker opens, so they live together —
/// `start` is the single entry point and cannot leave a stale filter behind.
#[derive(Debug, Default)]
pub struct PickerState {
    /// Available options for the current picker.
    pub options: Vec<String>,
    /// Highlighted position within the *filtered* view, not `options`.
    pub idx: usize,
    /// Type-ahead filter narrowing the view; reset on open.
    pub filter: String,
    /// Toggled indices for a multi-select popup, in `options` terms
    /// (committed on Enter, discarded on Esc).
    pub multi_selected: std::collections::HashSet<usize>,
    /// Excluded indices, in `options` terms (#285). Only the filter pickers
    /// set it, through [`PickerState::cycle_multi`]; `start` empties it, so
    /// the label editors can never show an exclude.
    pub excluded: std::collections::HashSet<usize>,
    /// The issue the set-priority picker was requested for (#294). Guards a
    /// stale options response, and is the issue the pick is written to.
    pub priority_issue: Option<MutationTarget>,
    /// Issue id `m` is waiting on the org repo list for (#230); same guard.
    pub move_issue: Option<String>,
    /// The issue the move picker opened on (#294): the one a committed move
    /// acts on, whatever the selection is by then.
    pub move_from: Option<MutationTarget>,
    /// The issue the edit-labels picker was requested for; same.
    pub label_issue: Option<MutationTarget>,
}

impl PickerState {
    /// Open a picker: set its options and initial highlight, and reset the
    /// type-ahead filter and the excludes.
    pub fn start(&mut self, options: Vec<String>, idx: usize) {
        self.options = options;
        self.idx = idx;
        self.filter.clear();
        self.excluded.clear();
    }

    /// The picker view under the type-ahead filter: `(original index,
    /// text)` pairs matching case-insensitively. An empty filter shows
    /// everything.
    pub fn filtered(&self) -> Vec<(usize, &str)> {
        let needle = self.filter.to_lowercase();
        self.options
            .iter()
            .enumerate()
            .filter(|(_, o)| needle.is_empty() || o.to_lowercase().contains(&needle))
            .map(|(i, o)| (i, o.as_str()))
            .collect()
    }

    /// Index into `options` of the highlighted row, `None` when the filter
    /// matches nothing.
    pub fn selected_original(&self) -> Option<usize> {
        self.filtered().get(self.idx).map(|(i, _)| *i)
    }

    /// Append a type-ahead character; the highlight jumps to the first match.
    pub fn filter_push(&mut self, c: char) {
        self.filter.push(c);
        self.idx = 0;
    }

    pub fn filter_backspace(&mut self) {
        self.filter.pop();
        self.clamp_idx();
    }

    pub fn filter_clear(&mut self) {
        self.filter.clear();
        self.clamp_idx();
    }

    /// Toggle `orig` in the multi-select set.
    pub fn toggle_multi(&mut self, orig: usize) {
        if !self.multi_selected.remove(&orig) {
            self.multi_selected.insert(orig);
        }
    }

    /// Step `orig` through off, include, exclude and back (#285).
    pub fn cycle_multi(&mut self, orig: usize) {
        if self.multi_selected.remove(&orig) {
            self.excluded.insert(orig);
        } else if !self.excluded.remove(&orig) {
            self.multi_selected.insert(orig);
        }
    }

    /// The marked options as filter picks, in option order.
    pub fn picks(&self) -> Picks {
        let marked = |set: &HashSet<usize>| {
            self.options
                .iter()
                .enumerate()
                .filter(|(i, _)| set.contains(i))
                .map(|(_, o)| o.clone())
                .collect()
        };
        Picks {
            include: marked(&self.multi_selected),
            exclude: marked(&self.excluded),
        }
    }

    fn clamp_idx(&mut self) {
        let len = self.filtered().len();
        if self.idx >= len {
            self.idx = len.saturating_sub(1);
        }
    }
}

impl App {
    /// Open the new-issue form targeting `repo`. Options arrive later via
    /// `set_form_options`; the caller spawns that fetch.
    pub fn open_issue_form(&mut self, repo: String) {
        self.issue_form = Some(IssueForm::new(repo));
        self.mode = Mode::IssueForm;
    }

    /// Discard the form and return to Normal mode.
    pub fn cancel_issue_form(&mut self) {
        self.issue_form = None;
        self.mode = Mode::Normal;
    }

    /// Repo names available as a move target for the selected issue: every
    /// known repo except its own ([`App::known_repos`]: the org's list once
    /// fetched, plus every repo seen). Empty when nothing is selected or no
    /// other repo is known.
    pub fn move_targets(&self) -> Vec<String> {
        let Some(current) = self.selected_issue_repo().map(|r| r.repo.clone()) else {
            return Vec::new();
        };
        self.known_repos()
            .into_iter()
            .filter(|r| *r != current)
            .collect()
    }

    /// Open the move-target picker. Callers gate on `move_targets()` being
    /// non-empty and the provider supporting moves before calling this.
    pub fn open_move_picker(&mut self, targets: Vec<String>) {
        self.picker.move_from = self.selected_target();
        self.picker.start(targets, 0);
        self.mode = Mode::MovePicker;
    }

    /// Deliver a per-repo options fetch. Dropped when the form has been
    /// closed or retargeted since the fetch was spawned (stale response).
    pub fn set_form_options(&mut self, repo: &str, options: FormOptions) {
        if let Some(form) = &mut self.issue_form
            && form.repo == repo
        {
            form.options = Some(options);
        }
    }

    /// Build the list of options shown when the user presses Enter on a
    /// select-style filter field (repo, assignee, author).
    /// The first entry is always `"—"` which means "no filter".
    ///
    /// Options come from the session vocabulary, not the loaded issues
    /// (#230): with filters pushed down, the loaded issues are only the ones
    /// already matching, so they would offer nothing new to switch to.
    pub fn compute_select_options(&self, field: FilterField) -> Vec<String> {
        let mut opts: Vec<String> = match field {
            FilterField::Repo => self.known_repos(),
            FilterField::Assignee => self.vocab.assignees.iter().cloned().collect(),
            FilterField::Author => self.vocab.authors.iter().cloned().collect(),
            // Already starts with its own "—" row.
            FilterField::Project => return self.project_options(),
            FilterField::Text
            | FilterField::Label
            | FilterField::Priority
            | FilterField::Status
            | FilterField::ProjectStatus
            | FilterField::CreatedAfter
            | FilterField::CreatedBefore
            | FilterField::UpdatedAfter
            | FilterField::UpdatedBefore
            | FilterField::ClosedAfter
            | FilterField::ClosedBefore
            | FilterField::HideEmpty => vec![],
        };
        opts.insert(0, "\u{2014}".to_string());
        opts
    }

    /// Open a multi-select filter field's picker with its current picks
    /// marked. A pick that is not among the options (a saved label no issue
    /// loaded so far carries) is added to them: left out, accepting the
    /// picker would silently drop it (#285).
    pub fn open_multi_filter(&mut self, field: FilterField) {
        let mut options = self.compute_multi_options(field);
        let current = self.multi_filter_values(field);
        for pick in current.include.iter().chain(&current.exclude) {
            if !options.iter().any(|o| o.eq_ignore_ascii_case(pick)) {
                options.push(pick.clone());
            }
        }
        let marked = |picks: &[String]| -> HashSet<usize> {
            options
                .iter()
                .enumerate()
                .filter(|(_, o)| picks.iter().any(|p| p.eq_ignore_ascii_case(o)))
                .map(|(i, _)| i)
                .collect()
        };
        let (include, exclude) = (marked(&current.include), marked(&current.exclude));
        self.picker.start(options, 0);
        self.picker.multi_selected = include;
        self.picker.excluded = exclude;
        self.mode = Mode::SelectFieldMulti(field);
    }

    /// Options for a multi-select filter field. No "—"
    /// row — clearing is deselecting everything. Labels are alphabetical. Priority values are
    /// ordered low → urgent with unknown values last (like the set-priority
    /// picker) and include labels whose rank was inferred (#164); status
    /// values stay alphabetical.
    pub fn compute_multi_options(&self, field: FilterField) -> Vec<String> {
        match field {
            FilterField::Label => self.label_options(),
            FilterField::Priority => self.priority_filter_options(),
            FilterField::Status => self.label_values("status"),
            FilterField::ProjectStatus => self.project_status_options(),
            FilterField::Text
            | FilterField::Repo
            | FilterField::Assignee
            | FilterField::Author
            | FilterField::CreatedAfter
            | FilterField::CreatedBefore
            | FilterField::UpdatedAfter
            | FilterField::UpdatedBefore
            | FilterField::ClosedAfter
            | FilterField::ClosedBefore
            | FilterField::Project
            | FilterField::HideEmpty => vec![],
        }
    }

    /// The priority filter picker's options: `priority:<value>` values and
    /// labels whose rank was inferred (#156), on one low → urgent scale.
    ///
    /// Deliberately *not* gated on the repo using the `priority:*` convention,
    /// unlike the set-priority picker (#162, ADR 0003). That gate guards a
    /// write; this list is read-only and spans every loaded repo, so gating it
    /// would let one convention repo hide `P0` from every other repo in the
    /// org — the very thing this exists to fix.
    ///
    /// One entry per option text. `label_filter_matches` makes a filter of
    /// `P1` match both `P1` and `priority:P1`, so two entries for the same
    /// text would look identical and select identical issues. The rank the
    /// entry sorts by is the convention's when it recognises the value, and an
    /// inferred rank only fills a gap: the fallback `5` means "unrecognised",
    /// not a position, so a declared `low` is never reordered by a model's
    /// opinion of a bare `low` elsewhere, while `priority:P1` still sorts
    /// with the inferred `P1` rather than dropping to the end.
    ///
    /// With no ranks resolved every entry is a convention entry and the sort
    /// key collapses to `(rank, text)` — the list as it was before inference
    /// existed.
    fn priority_filter_options(&self) -> Vec<String> {
        let mut options: Vec<PriorityOption> = self
            .label_values("priority")
            .into_iter()
            .map(|text| PriorityOption {
                rank: priority_value_rank(&text)
                    .or_else(|| self.label_rank.rank_of(&text))
                    .unwrap_or(UNRECOGNISED_PRIORITY),
                convention: true,
                text,
            })
            .collect();

        let mut inferred: Vec<PriorityOption> = self
            .vocab
            .labels
            .iter()
            .filter(|name| priority_value(name).is_none())
            .filter(|name| !options.iter().any(|o| o.text.eq_ignore_ascii_case(name)))
            .filter_map(|name| {
                Some(PriorityOption {
                    text: name.clone(),
                    rank: self.label_rank.rank_of(name)?,
                    convention: false,
                })
            })
            .collect();
        inferred.sort_by(|a, b| a.text.cmp(&b.text));
        inferred.dedup_by(|a, b| a.text.eq_ignore_ascii_case(&b.text));
        options.extend(inferred);

        // Convention first on an equal rank, so every entry that exists today
        // keeps its position relative to the others.
        options.sort_by(|a, b| {
            (a.rank, !a.convention, &a.text).cmp(&(b.rank, !b.convention, &b.text))
        });
        options.into_iter().map(|o| o.text).collect()
    }

    /// Distinct sorted values of `<prefix>:<value>` labels seen this session
    /// (the vocabulary, #230). Splits on `:` rather than byte-slicing so
    /// mixed-case or non-ASCII label names can never panic on a char boundary.
    fn label_values(&self, prefix: &str) -> Vec<String> {
        let mut v: Vec<String> = self
            .vocab
            .labels
            .iter()
            .filter_map(|name| {
                name.split_once(':')
                    .filter(|(p, _)| p.eq_ignore_ascii_case(prefix))
                    .map(|(_, value)| value.to_string())
            })
            .collect();
        v.sort();
        v.dedup();
        v
    }

    /// Every label seen this session, by name whatever its case (#285).
    fn label_options(&self) -> Vec<String> {
        let mut v = self.vocab.labels.clone();
        v.sort_by_key(|name| name.to_lowercase());
        v
    }

    /// Prepares the calendar cursor from the current filter value or today.
    pub fn calendar_init(&mut self, field: FilterField) {
        let current = self.current_filter_value(field);
        self.calendar_cursor = parse_date(&current).unwrap_or_else(crate::localtime::today);
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn picker(options: &[&str]) -> PickerState {
        let mut p = PickerState::default();
        p.start(options.iter().map(|s| s.to_string()).collect(), 0);
        p
    }

    #[test]
    fn start_resets_the_filter_left_by_a_previous_picker() {
        let mut p = picker(&["alpha", "beta"]);
        p.filter_push('z');
        p.start(vec!["gamma".into()], 0);
        assert!(p.filter.is_empty(), "a stale filter must not survive open");
        assert_eq!(p.idx, 0);
    }

    #[test]
    fn filtered_narrows_case_insensitively_and_keeps_original_indices() {
        let mut p = picker(&["alpha", "Beta", "gamma"]);
        p.filter_push('B');
        assert_eq!(p.filtered(), vec![(1, "Beta")]);
        // The reported index is into `options`, not into the filtered view.
        assert_eq!(p.selected_original(), Some(1));
    }

    #[test]
    fn empty_filter_shows_everything() {
        let p = picker(&["alpha", "beta"]);
        assert_eq!(p.filtered().len(), 2);
    }

    #[test]
    fn typing_moves_the_highlight_to_the_first_match() {
        let mut p = picker(&["alpha", "beta", "gamma"]);
        p.idx = 2;
        p.filter_push('a');
        assert_eq!(p.idx, 0, "a new filter re-homes the highlight");
    }

    #[test]
    fn backspace_clamps_the_highlight_into_the_widened_view() {
        let mut p = picker(&["alpha", "beta", "gamma"]);
        for c in "gam".chars() {
            p.filter_push(c);
        }
        p.idx = 0;
        p.filter_backspace();
        assert!(p.idx < p.filtered().len());
    }

    #[test]
    fn clearing_a_filter_that_matched_nothing_leaves_a_valid_index() {
        let mut p = picker(&["alpha", "beta"]);
        p.filter_push('z');
        assert!(p.filtered().is_empty());
        assert_eq!(p.selected_original(), None, "no match, nothing selected");
        p.filter_clear();
        assert!(p.idx < p.filtered().len(), "index must be back in range");
    }

    #[test]
    fn selected_original_is_none_when_there_are_no_options() {
        assert_eq!(PickerState::default().selected_original(), None);
    }

    #[test]
    fn toggle_multi_adds_then_removes() {
        let mut p = picker(&["alpha", "beta"]);
        p.toggle_multi(1);
        assert!(p.multi_selected.contains(&1));
        p.toggle_multi(1);
        assert!(!p.multi_selected.contains(&1));
    }
}
