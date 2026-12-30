//! All application state and the pure logic over it.
//!
//! No I/O and no screen geometry live here — geometry is `tui::layout`'s and
//! every fetch goes through `tui::event`. Split by concern: the filter and
//! sort model, the text editors, the new-issue form, the mode enums, the
//! picker, and the detail-pane and PR-summary state.

mod board;
mod cache;
mod detail;
mod editor;
mod filter_input;
mod filters;
pub mod find;
mod form;
mod harness;
pub mod help;
mod indicator;
mod mode;
pub mod outside;
mod patch;
mod picker;
mod picks;
mod pins;
mod pr;
mod project_prs;
#[cfg(test)]
mod project_status_tests;
pub mod projects;
mod ranks;
pub mod readiness;
mod refresh;
pub mod repo_run_tree;
pub mod repo_runs;
mod resume;
mod rows;
pub mod run_filter;
mod run_tree;
pub mod runs;
mod scope;
pub mod search;
mod selection;
pub mod sub_progress;
mod subtree;
mod target;
mod vocab;

#[cfg(test)]
mod tests;

pub use board::StatusGroup;
#[cfg(test)]
pub(crate) use board::board_test_app;
pub use detail::{DetailGeometry, DetailState};
pub use editor::*;
pub use filters::*;
pub use find::FindState;
pub use form::*;
pub use harness::{HarnessState, LaunchAction, SessionId, SessionMeta, SessionStatus};
pub use help::{HelpState, HelpTopic, StatusLine, Tone};
pub use mode::*;
pub use picker::PickerState;
#[cfg(test)]
pub use picks::Picks;
pub use pr::PrState;
#[cfg(test)]
pub(crate) use project_prs::tests::app as project_prs_test_app;
pub use projects::{ProjectState, ProjectWork};
pub use ranks::RankState;
pub use refresh::{FetchTarget, RefreshTarget};
pub use repo_run_tree::{GroupKey, RepoRowKind, RepoView};
pub use repo_runs::{Grouping, RepoFetch, RepoRunsData, RepoRunsState};
pub use rows::TreeRight;
pub use run_filter::RunFilterField;
pub use run_tree::{RunRow, RunRowKind, RunsData};
pub use runs::{DetailTab, RunsFetch, RunsState, RunsWork};
pub use scope::Loaded;
#[cfg(test)]
pub use sub_progress::Segment;
pub use sub_progress::{ProgressKind, SubBar};
pub use target::MutationTarget;
pub use vocab::Vocab;

use prelude::*;

pub struct App {
    pub org: String,
    /// Raw data as fetched.
    pub repos: Vec<RepoIssues>,
    /// Outside sub-issues (#261, ADR 0013): fetched for their parents, never
    /// part of `repos`, the loaded scope or any count.
    pub outside: outside::Outside,
    /// Collapsed repo names (survives reload).
    pub collapsed: std::collections::HashSet<String>,
    /// Collapsed sub-issue parents, by issue id (#234). Survives reloads;
    /// cleared by `switch_org`.
    pub collapsed_issues: std::collections::HashSet<String>,
    /// The list is grouped by project Status rather than repo (#288), when a
    /// project filter is on; `board_active` says whether it is now.
    pub board: bool,
    /// Collapsed Status groups, by name (`""` is No status).
    pub collapsed_statuses: std::collections::HashSet<String>,
    /// The Status groups the board rows were built with, which
    /// `Row::StatusHeader` indexes.
    pub status_groups: Vec<StatusGroup>,
    /// The part of a saved layout that needs data (selection, detail pane),
    /// waiting for the first load (#236). `None` once applied.
    pub resume: Option<resume::Resume>,
    /// The saved layout had the runs tab showing; the event loop switches to
    /// it after the load, because that needs the clock.
    pub resume_runs: bool,
    /// Repo names seen in any previous load; used to apply `default_collapsed`
    /// only to repos appearing for the first time.
    pub seen_repos: std::collections::HashSet<String>,
    /// Config: newly seen repos start collapsed.
    pub default_collapsed: bool,
    /// Config: default for the hide-empty-repos filter; restored on
    /// filter clear and org switch.
    pub hide_empty_default: bool,
    /// Template for the short reference `y` copies to the clipboard.
    /// Supports `{owner}`, `{repo}`, `{number}` placeholders.
    pub copy_format: String,
    /// Visible rows derived from repos + filters + sort + collapsed.
    pub rows: Vec<Row>,
    pub selected: usize,
    /// The chosen row and its stand-in (#276): what every rebuild puts the
    /// selection back on.
    pub selection: selection::SelectionState,
    /// First visible list row, remembered between frames (see `layout::scroll_top`).
    pub list_top: std::cell::Cell<usize>,
    pub state_filter: StateFilter,
    pub filters: Filters,
    pub sort_key: SortKey,
    pub sort_desc: bool,
    pub focus: Focus,
    /// The detail pane (right split) and its two scrolling regions.
    pub detail: DetailState,
    pub mode: Mode,
    pub input: InputState,
    pub filter_menu_field: FilterField,
    /// The option-picker popup's state, for every mode that shows one.
    pub picker: PickerState,
    /// A move committed from `Mode::MovePicker`, awaiting confirmation.
    /// `None` whenever `Mode` isn't `MovePicker`/`ConfirmMove`.
    pub pending_move: Option<PendingMove>,
    /// A priority committed from `Mode::PrioritySet` whose write would strip
    /// inferred labels, awaiting confirmation (#162). `None` whenever `Mode`
    /// isn't `ConfirmPriority`.
    pub pending_priority: Option<PendingPriority>,
    /// The new-issue form, present while it is open.
    pub issue_form: Option<IssueForm>,
    /// The inline comment/description editor's session state.
    pub editor: EditorState,
    /// Which button has keys in the `Mode::ConfirmState` popup; reset to
    /// `No` each time the popup opens.
    pub confirm_choice: ConfirmChoice,
    /// The issue the open close/reopen confirm, title input or assignees
    /// input will write (#294): named when it opened, taken on submit, so a
    /// refresh under the popup cannot retarget the write.
    pub write_target: Option<MutationTarget>,
    /// The state the open close/reopen confirm will write (#294): fixed when
    /// `x` is pressed, so the popup's wording and the write cannot disagree
    /// even if a refresh flips the issue underneath.
    pub confirm_state_to: Option<IssueState>,
    /// Cursor position for the calendar date picker.
    pub calendar_cursor: NaiveDate,
    pub loading: bool,
    /// When `loading` last went true: the refresh indicator's clock (#250).
    /// Kept in step by `sync_loading`, so no `loading = true` site touches it.
    pub loading_since: Option<std::time::Instant>,
    /// The refresh indicator's glyphs and hue period (#250).
    pub spinner: crate::tui::spinner::Spinner,
    /// Issues created or moved this session that no refetch has seen yet
    /// (#249, ADR 0011); a refetch that lacks one keeps it.
    pub pins: pins::Pins,
    /// A startup config warning, held on the status line until the first
    /// keypress so the first data load cannot overwrite it (#250).
    pub config_warning: Option<String>,
    /// The in-flight fetch was started by the auto-refresh ticker, not a
    /// keypress — picks the quieter status wording when it lands.
    pub auto_refreshing: bool,
    pub include_closed: bool,
    /// What the loaded data was fetched for (#230); `None` before the first
    /// load lands.
    pub loaded: Option<Loaded>,
    /// What the fetch in flight asked for; becomes `loaded` when it lands.
    pub pending_fetch: Option<Loaded>,
    /// Bumped on every settle (#226): load, refresh, patch, removal or move.
    /// The snapshot saver writes when it changes.
    pub data_gen: u64,
    /// When the list was last fetched (an org or filtered fetch landing), or
    /// the snapshot's age when drawn from one. Saved with the snapshot.
    pub fetched_at: Option<DateTime<Utc>>,
    /// The list shows a snapshot no fetch has replaced yet; when it was
    /// fetched. Drives the info bar's `cached <age>` (ADR 0010).
    pub cached: Option<DateTime<Utc>>,
    /// The refresh meant to replace that snapshot failed.
    pub cache_refresh_failed: bool,
    /// Search answers kept on disk across sessions (#226); disabled unless
    /// `cache` is on and issue text may be sent.
    pub search_disk: crate::cache::answers::SearchCache,
    /// Every repo, person and label seen this session, for the pickers.
    pub vocab: Vocab,
    /// The org's full repo list, fetched lazily for move targets (#230).
    pub org_repo_names: Option<Vec<String>>,
    /// The project filter's fetched state (#286).
    pub projects: ProjectState,
    pub status: Option<String>,
    /// Most recently observed API rate limit state.
    pub rate_limit: Option<RateLimitData>,
    /// Persistent rate-limit error (shown until cleared by a successful fetch).
    pub rate_limit_error: Option<String>,
    /// The PR summary popup and the links that feed it.
    pub pr: PrState,
    /// The workflow-runs tab of the detail pane (#222).
    pub runs: RunsState,
    /// The repo workflows view, while a repo header is selected (#266).
    pub repo_runs: RepoRunsState,
    /// Inferred priority ranks for labels outside the `priority:` convention
    /// (#156). Read-only: it affects sort and title colour, never what is
    /// written back to a backend.
    pub label_rank: RankState,
    /// Comment threads already fetched this refresh cycle, keyed by issue id.
    ///
    /// Navigating with the detail pane open used to spawn one request per row
    /// (#107); this makes revisiting a row free. Cleared wholesale by
    /// `set_data` and `switch_org` — a refetch can reveal comments added
    /// elsewhere, and a stale thread is worse than a cheap refetch.
    pub comment_cache: HashMap<String, Vec<Comment>>,
    /// Ids of comments folded down to their header row (#210). Keyed by comment
    /// id, not position, so it survives the thread being refetched after an
    /// add or edit. Session-only; cleared by `switch_org`.
    pub folded_comments: std::collections::HashSet<String>,
    /// Ticket-readiness judgements this session (#160). Advisory and
    /// display-only — nothing here reaches a harness launch. Dropped with the
    /// comment threads they were derived from.
    pub readiness: ReadinessState,
    /// Semantic search (#158): what has been judged for the current text
    /// query, and whether asking has failed this session.
    pub search: SearchState,
    /// What TypeSafe features are configured, for the help pages and info bar
    /// to report (#184). Display only — the clients live in the event loop.
    pub typesafe: crate::typesafe::Status,
    /// The help viewer's return point and scroll (#184).
    pub help: HelpState,
    /// Find in the list (#314).
    pub find: FindState,
    /// Coding-harness sessions (#23) — metadata only; the PTYs themselves
    /// are owned by the event loop. Deliberately *not* reset by
    /// `switch_org`: an agent working a ticket is unaffected by the list
    /// being pointed at another owner.
    pub harness: HarnessState,
    pub should_quit: bool,
}

impl App {
    pub fn new(
        org: String,
        initial_repo: Option<String>,
        include_closed: bool,
        default_collapsed: bool,
        copy_format: String,
    ) -> Self {
        Self {
            org,
            repos: Vec::new(),
            outside: outside::Outside::default(),
            collapsed: Default::default(),
            collapsed_issues: Default::default(),
            board: false,
            collapsed_statuses: Default::default(),
            status_groups: Vec::new(),
            resume: None,
            resume_runs: false,
            seen_repos: Default::default(),
            default_collapsed,
            hide_empty_default: true,
            copy_format,
            rows: Vec::new(),
            selected: 0,
            selection: selection::SelectionState::default(),
            list_top: Default::default(),
            state_filter: StateFilter::Open,
            filters: Filters {
                repo: initial_repo.unwrap_or_default(),
                ..Filters::default()
            },
            sort_key: SortKey::Updated,
            sort_desc: true,
            focus: Focus::List,
            detail: DetailState::default(),
            mode: Mode::Normal,
            input: InputState::default(),
            filter_menu_field: FilterField::Text,
            picker: PickerState::default(),
            pending_move: None,
            pending_priority: None,
            issue_form: None,
            editor: EditorState::default(),
            confirm_choice: ConfirmChoice::No,
            write_target: None,
            confirm_state_to: None,
            calendar_cursor: crate::localtime::today(),
            loading: true,
            loading_since: None,
            spinner: crate::tui::spinner::Spinner::default(),
            config_warning: None,
            pins: pins::Pins::default(),
            auto_refreshing: false,
            include_closed,
            loaded: None,
            data_gen: 0,
            fetched_at: None,
            cached: None,
            cache_refresh_failed: false,
            search_disk: crate::cache::answers::SearchCache::disabled(),
            pending_fetch: None,
            vocab: Vocab::default(),
            org_repo_names: None,
            projects: ProjectState::default(),
            status: None,
            rate_limit: None,
            rate_limit_error: None,
            comment_cache: HashMap::new(),
            folded_comments: std::collections::HashSet::new(),
            readiness: ReadinessState::default(),
            search: SearchState::default(),
            typesafe: Default::default(),
            help: HelpState::default(),
            find: FindState::default(),
            pr: PrState::default(),
            runs: RunsState::default(),
            repo_runs: RepoRunsState::default(),
            label_rank: RankState::default(),
            harness: HarnessState::default(),
            should_quit: false,
        }
    }

    /// Whether the auto-refresh ticker may fire now: not while a fetch is
    /// in flight, rate-limited, or anything interactive is open (only the
    /// passive Normal and Help modes qualify).
    pub fn should_auto_refresh(&self) -> bool {
        !self.loading
            && self.rate_limit_error.is_none()
            && match self.mode {
                Mode::Normal => true,
                // Help opened over anything else is over a popup or an input,
                // and a refresh replaces the data under it.
                Mode::Help(_) => self.help.return_to == Mode::Normal,
                _ => false,
            }
    }

    pub fn set_data(&mut self, repos: Vec<RepoIssues>) {
        self.data_gen += 1;
        // Fresh data can carry comments added since the last fetch, so the
        // cached threads are no longer trustworthy — nor are the readiness
        // judgements derived from them (#160).
        self.comment_cache.clear();
        self.readiness.clear();
        // Never regress an issue to an older copy: a refetch can read a
        // replica that has not yet seen a patch applied since (#196).
        self.vocab.absorb_repos(&repos);
        self.repos =
            patch::keep_newer_loaded(std::mem::take(&mut self.repos), repos, &mut self.pins);
        // A refresh brings fresh issues whose labels carry no rank.
        self.stamp_label_ranks();
        // First-seen repos take the configured default; repos the user has
        // already interacted with keep their manual collapse state. When the
        // current filters leave exactly one repo group visible, that group
        // defaults to expanded so its issues are immediately readable.
        let auto_expand = if self.default_collapsed {
            self.single_visible_repo()
        } else {
            None
        };
        for repo in &self.repos {
            if self.seen_repos.insert(repo.repo.clone())
                && self.default_collapsed
                && auto_expand.as_deref() != Some(repo.repo.as_str())
            {
                self.collapsed.insert(repo.repo.clone());
            }
        }
        self.loading = false;
        // The rebuild keeps the highlight on the chosen issue across a
        // refresh, or on a stand-in beside it when it is gone (#276).
        self.rebuild_rows();
        self.apply_resume();
    }

    /// True when the repo filter text exactly names a fetched repo — then
    /// `Filters::repo_matches` matches only that repo instead of substrings.
    fn repo_filter_exact(&self) -> bool {
        !self.filters.repo.is_empty()
            && self
                .repos
                .iter()
                .any(|r| r.repo.eq_ignore_ascii_case(&self.filters.repo))
    }

    /// Expand the lone visible repo group, if any. Called after every
    /// filter change so filtering down to one repo reveals its issues;
    /// a manual collapse afterwards sticks until the filters change again.
    pub fn expand_single_visible(&mut self) {
        if let Some(repo) = self.single_visible_repo()
            && self.collapsed.remove(&repo)
        {
            self.rebuild_rows();
        }
    }

    /// Name of the only repo group visible under the current filters, or
    /// `None` when zero or several groups are visible.
    fn single_visible_repo(&self) -> Option<String> {
        let exact = self.repo_filter_exact();
        let mut visible = self.repos.iter().filter(|r| {
            self.filters.repo_matches(&r.repo, exact)
                && r.issues
                    .iter()
                    .any(|i| self.filters.matches(i, self.state_filter))
        });
        let first = visible.next()?;
        visible.next().is_none().then(|| first.repo.clone())
    }

    /// Switch to browsing a different org/owner: drop all fetched data and
    /// per-org view state (filters, collapse, seen repos) for a fresh view.
    /// Keeps `include_closed` so the state-filter dataset stays consistent.
    pub fn switch_org(&mut self, org: String) {
        self.org = org;
        self.repos.clear();
        self.outside = outside::Outside::default();
        self.comment_cache.clear();
        self.folded_comments.clear();
        self.readiness.clear();
        self.reset_search();
        self.rows.clear();
        self.collapsed.clear();
        self.collapsed_issues.clear();
        self.board = false;
        self.collapsed_statuses.clear();
        self.status_groups.clear();
        self.resume = None;
        self.resume_runs = false;
        self.seen_repos.clear();
        self.pins.clear();
        self.clear_filters();
        self.state_filter = StateFilter::Open;
        self.selected = 0;
        self.selection = selection::SelectionState::default();
        self.focus = Focus::List;
        self.detail.open = false;
        self.detail.comments = None;
        self.detail.reset_scroll();
        self.pr = PrState::default();
        self.runs.reset();
        self.repo_runs.reset();
        self.label_rank = RankState::default();
        self.loaded = None;
        self.fetched_at = None;
        self.cached = None;
        self.cache_refresh_failed = false;
        self.pending_fetch = None;
        self.vocab = Vocab::default();
        self.org_repo_names = None;
        self.projects.reset();
        self.loading = true;
    }

    /// Tab / Shift+Tab: move focus to the other pane. With two panes the
    /// direction doesn't matter; no-op when the split is closed.
    pub fn cycle_focus(&mut self) {
        if self.detail.open {
            self.focus = match self.focus {
                Focus::List => Focus::Detail,
                Focus::Detail => Focus::List,
            };
        }
    }
}
/// Items the state submodules share. One place for what was a single import
/// block at the top of the old `app.rs`.
pub(crate) mod prelude {
    pub use std::collections::HashMap;

    pub use chrono::{DateTime, NaiveDate, Utc};

    pub use crate::provider::types::{
        Comment, FormOptions, IdName, Issue, IssueRef, IssueState, NewIssueParams, PrLookup, PrRef,
        RateLimitData, RepoIssues, RepoLabel, parse_pr_links, priority_value, priority_value_rank,
    };

    pub use super::editor::*;
    pub use super::filters::*;
    pub use super::form::*;
    pub use super::mode::*;
    pub use super::picks::Picks;
    pub use super::target::MutationTarget;

    pub use super::App;

    pub use std::collections::HashSet;

    pub use super::pr::PrState;
    pub use super::ranks::RankState;
    pub use super::readiness::ReadinessState;
    pub use super::search::SearchState;
    pub use crate::typesafe::readiness::Readiness;
}
