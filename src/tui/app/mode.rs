use super::harness::SessionId;
use super::help::HelpTopic;
use super::target::MutationTarget;

/// A visible row in the main list: repo header, issue, or context ancestor.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Row {
    RepoHeader {
        repo_idx: usize,
    },
    /// A project Status group's header in the board view (#288): an index
    /// into `App.status_groups`, rebuilt with the rows.
    StatusHeader {
        group: usize,
    },
    /// A project's pull request (#289, ADR 0015): an index into the project
    /// filter's `ProjectItems.prs`. Read-only, never counted as an issue, and
    /// drawn after its group's issues.
    ProjectPr {
        pr: usize,
    },
    /// An issue that passes the filters, `depth` levels below the top of its
    /// sub-issue tree (#234). `branch` when it has children in this group.
    Issue {
        repo_idx: usize,
        issue_idx: usize,
        depth: u8,
        branch: bool,
    },
    /// An ancestor drawn only so its descendants keep their place (#234):
    /// filtered out, in another repo, or not loaded. Dim, and never counted.
    /// `repo_idx` is the group it is drawn in, not necessarily its own repo.
    Context {
        repo_idx: usize,
        depth: u8,
        branch: bool,
        of: ContextRef,
    },
}

/// What a context row stands for (#234).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ContextRef {
    /// A loaded issue, possibly in another repo's group.
    Loaded { repo_idx: usize, issue_idx: usize },
    /// Known only from a descendant's ancestry: the descendant, and how far up
    /// its `ancestors` the stub is. Read-only.
    Stub {
        repo_idx: usize,
        issue_idx: usize,
        level: usize,
    },
    /// An outside sub-issue (#261, ADR 0013): `App.outside`'s entry and the
    /// child in it. Read-only.
    Outside { entry: usize, child: usize },
}

/// A row of the filter editor (#290). Every site that gives a row meaning
/// matches on this exhaustively, so a new row is a compile error until each
/// one handles it. Never index the rows by number.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum FilterField {
    Text,
    Repo,
    Assignee,
    Author,
    /// Any label by its whole name (#285).
    Label,
    Priority,
    Status,
    CreatedAfter,
    CreatedBefore,
    UpdatedAfter,
    UpdatedBefore,
    ClosedAfter,
    ClosedBefore,
    /// Hidden when the provider cannot read projects (#286); Enter opens a
    /// picker of the org's projects.
    Project,
    /// The chosen project's Status values (#290): only items with one of
    /// them pass. Drawn dim, and refused, until a project is chosen.
    ProjectStatus,
    /// Flipped in place on Enter rather than opening an input or picker.
    HideEmpty,
}

/// How a filter row is edited.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum FieldKind {
    /// A single-line text input.
    Text,
    /// A single-select picker with a `—` (no filter) row.
    Select,
    /// A multi-select picker whose values are included or excluded
    /// ([`Picks`](super::Picks), #285).
    Multi,
    /// The calendar date picker.
    Calendar,
    /// Flipped in place.
    Toggle,
}

impl FilterField {
    /// Every row, in display order.
    pub const ALL: [FilterField; 16] = [
        FilterField::Text,
        FilterField::Repo,
        FilterField::Assignee,
        FilterField::Author,
        FilterField::Label,
        FilterField::Priority,
        FilterField::Status,
        FilterField::CreatedAfter,
        FilterField::CreatedBefore,
        FilterField::UpdatedAfter,
        FilterField::UpdatedBefore,
        FilterField::ClosedAfter,
        FilterField::ClosedBefore,
        FilterField::Project,
        FilterField::ProjectStatus,
        FilterField::HideEmpty,
    ];

    /// The row's name in the menu and its popups.
    pub fn label(self) -> &'static str {
        match self {
            FilterField::Text => "text",
            FilterField::Repo => "repo",
            FilterField::Assignee => "assignee",
            FilterField::Author => "author",
            FilterField::Label => "label",
            FilterField::Priority => "priority",
            FilterField::Status => "status",
            FilterField::CreatedAfter => "created after (YYYY-MM-DD)",
            FilterField::CreatedBefore => "created before",
            FilterField::UpdatedAfter => "updated after",
            FilterField::UpdatedBefore => "updated before",
            FilterField::ClosedAfter => "closed after",
            FilterField::ClosedBefore => "closed before",
            FilterField::Project => "project",
            FilterField::ProjectStatus => "project status",
            FilterField::HideEmpty => "hide empty repos",
        }
    }

    pub fn kind(self) -> FieldKind {
        match self {
            FilterField::Text => FieldKind::Text,
            FilterField::Repo | FilterField::Assignee | FilterField::Author => FieldKind::Select,
            FilterField::Project => FieldKind::Select,
            FilterField::Label
            | FilterField::Priority
            | FilterField::Status
            | FilterField::ProjectStatus => FieldKind::Multi,
            FilterField::CreatedAfter
            | FilterField::CreatedBefore
            | FilterField::UpdatedAfter
            | FilterField::UpdatedBefore
            | FilterField::ClosedAfter
            | FilterField::ClosedBefore => FieldKind::Calendar,
            FilterField::HideEmpty => FieldKind::Toggle,
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Mode {
    Normal,
    /// Single-line text input; `kind` says what the submitted text does.
    Input(InputKind),
    /// The `/` find prompt on the bottom line (#314): moves the selection to
    /// matching rows without filtering.
    Find,
    /// Filter editor list.
    FilterMenu,
    /// Picking from a list of values for a filter field.
    SelectField(FilterField),
    /// Multi-select picker (Space cycles off, include, exclude) for a filter
    /// field.
    SelectFieldMulti(FilterField),
    /// Calendar date picker.
    Calendar(FilterField),
    /// Confirmation popup for close/reopen.
    ConfirmState,
    /// New-issue form: single inline form, `Tab`/`Shift+Tab` moves between
    /// fields and the Create/Cancel buttons; text fields (title, body) edit
    /// in place, choice fields open a picker popup.
    IssueForm,
    /// Single-select popup for a new-issue form field.
    IssueFormSelect(usize),
    /// Multi-select popup (Space toggles) for a new-issue form field.
    IssueFormMulti(usize),
    /// Multi-line editor for adding a comment to the selected issue.
    CommentEditor,
    /// Single-select popup choosing a priority label for the selected issue.
    PrioritySet,
    /// Multi-select popup editing the full label set of the selected issue.
    LabelsSet,
    /// Picker choosing which linked PR to summarise, when more than one link
    /// was found.
    PrPicker,
    /// Popup showing a linked PR's summary.
    PrSummary,
    /// Picker choosing which repo to move the selected issue to.
    MovePicker,
    /// Confirmation popup for a move committed from `MovePicker`.
    ConfirmMove,
    /// Confirmation popup for a priority committed from `PrioritySet` on a
    /// repo with no `priority:*` convention, where the write would strip
    /// labels an inferred rank identified (#162).
    ConfirmPriority,
    /// A coding-harness session is on screen (#23). Every key is forwarded
    /// to the child except the `F12` prefix chord — see
    /// `event::keys::harness`.
    Harness,
    /// Picker choosing which harness to launch for the selected issue.
    HarnessPicker,
    /// Picker choosing which running/exited session to attach to.
    SessionPicker,
    /// Confirmation popup whose `Yes` performs a harness action.
    ConfirmHarness(HarnessConfirm),
    /// The help viewer (#184). Where it returns to is `App::help.return_to`.
    Help(HelpTopic),
    /// The repo workflows view's filter menu (#266).
    RunFilterMenu,
    /// Picking a value for one run filter field (#266).
    RunFilterPick(super::run_filter::RunFilterField),
}

/// What a `Mode::ConfirmHarness` popup will do if confirmed. Each carries
/// everything the action needs, so the popup cannot act on a selection that
/// moved while it was open.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum HarnessConfirm {
    /// Terminate a live session's child.
    Kill(SessionId),
    /// Discard an exited session's screen and start its harness again.
    Relaunch(SessionId),
    /// Quit the app while sessions are still running.
    Quit,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum InputKind {
    FilterField(FilterField),
    Assignees,
    Title,
    /// Switch the org/owner being browsed.
    Org,
    /// Jump the selection to a loaded issue by its number (does not filter).
    GotoNumber,
    /// The repo workflows view's text search (#266).
    RunSearch,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Focus {
    List,
    Detail,
}

/// What the detail pane's keyboard focus is on: the issue body region, or one
/// of the comment cards (0-indexed). Tab/Shift+Tab cycle through
/// `Body → Comment(0) → … → Comment(n-1) → Body`; the selected region is the
/// one `j/k` scroll and `e` edits.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum DetailSel {
    /// The pane opens on the body, and an empty thread falls back to it.
    #[default]
    Body,
    Comment(usize),
}

/// One open-able row in the PR summary popup (`Mode::PrSummary`): the PR
/// header, a check, or a workflow run. `line` is the row's position in the
/// popup's drawn rows, read straight off the row model by `ui::pr_targets`
/// rather than derived a second time.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct PrTarget {
    pub url: String,
    pub line: u16,
}

/// A move committed from `Mode::MovePicker`, awaiting confirmation in
/// `Mode::ConfirmMove`. `Mode` stays `Copy` (a `String` payload can't live
/// inside a variant the way `HarnessConfirm::Kill(SessionId)` does), so this
/// lives in `App` instead — captured at picker-commit time so a selection
/// change or refetch while the confirm popup is open can't retarget the
/// mutation onto a different issue.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct PendingMove {
    /// The issue the picker opened on (#294); the move acts on this one.
    pub issue: MutationTarget,
    pub target: String,
}

/// A priority committed from `Mode::PrioritySet` on a repo with no
/// `priority:*` convention, awaiting confirmation in `Mode::ConfirmPriority`.
///
/// Lives in `App` for the same reason as [`PendingMove`] — `Mode` stays
/// `Copy`. Both the written set and the removals are captured at
/// picker-commit time: a refetch while the popup is open must not let the
/// mutation land on a different issue, and must not silently change which
/// labels go missing after the user read the list.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct PendingPriority {
    /// The issue the picker opened on (#294); the write goes here.
    pub target: MutationTarget,
    /// The chosen label, or `None` for `—` (clear).
    pub pick: Option<String>,
    /// Labels this write removes. Never empty — an empty strip set writes
    /// straight through without a confirmation.
    pub removes: Vec<String>,
    /// The full label set to write.
    pub names: Vec<String>,
    /// The issue's label names, sorted, when the pick was committed. The
    /// write replaces the whole set, so it is dropped if they have changed
    /// since the user read what it removes.
    pub labels: Vec<String>,
}

/// Which element of the inline comment section (`Mode::CommentEditor`) has
/// keys: the multi-line editor itself, or one of its two buttons.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum CommentFocus {
    /// The editor has keys when the widget opens.
    #[default]
    Editor,
    Save,
    Cancel,
}

/// What the inline editor (`Mode::CommentEditor`) writes on save. All three
/// share the same multi-line-editor + Save/Cancel widget; only the mutation
/// and the header text differ.
#[derive(Debug, Clone, PartialEq, Eq, Default)]
pub enum EditorTarget {
    /// Add a new comment to the selected issue (`c`).
    #[default]
    NewComment,
    /// Edit an existing comment by its backend id (`e` on a comment card).
    EditComment { comment_id: String },
    /// Edit the selected issue's description (`e` on the body card).
    EditBody,
}

/// Which button has keys in the `Mode::ConfirmState` popup. Reset to `No`
/// each time the popup opens — the safe default if Enter is pressed without
/// looking.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ConfirmChoice {
    Yes,
    No,
}
