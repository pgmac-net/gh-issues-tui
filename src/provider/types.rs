use chrono::{DateTime, Utc};
use serde::{Deserialize, Serialize};

use crate::codespan::{Backticks, backticks, fence_closes, fence_open};

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "UPPERCASE")]
pub enum IssueState {
    Open,
    Closed,
}

impl std::fmt::Display for IssueState {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            IssueState::Open => write!(f, "open"),
            IssueState::Closed => write!(f, "closed"),
        }
    }
}

#[derive(Debug, Clone, Default, Serialize, Deserialize)]
pub struct Label {
    pub name: String,
    #[serde(default)]
    pub color: String,
    /// Inferred urgency rank, 1 (low) ..= 4 (urgent), for a label that does
    /// not follow the `priority:<value>` convention. `None` means not
    /// inferred, or inferred as not being a priority label. Never comes from
    /// a backend — it is stamped on after the fact, hence `skip`.
    #[serde(skip)]
    pub rank: Option<u8>,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct Issue {
    /// GraphQL node id, needed for mutations.
    pub id: String,
    pub number: u64,
    pub title: String,
    pub body: String,
    pub state: IssueState,
    pub url: String,
    pub author: String,
    pub assignees: Vec<String>,
    pub labels: Vec<Label>,
    pub comment_count: u64,
    pub created_at: DateTime<Utc>,
    pub updated_at: DateTime<Utc>,
    pub closed_at: Option<DateTime<Utc>>,
    /// Parent, grandparent, … nearest first (#234). Empty for a top-level
    /// issue. Each backend fills what it can see without extra requests:
    /// GitHub up to its 8-level limit, Linear its parent chain, Jira one level.
    pub ancestors: Vec<IssueStub>,
    /// Sub-issue progress as the backend counts it, including children that
    /// are closed, filtered out or in another repo. `None` when it has none.
    pub sub_issues: Option<SubIssueProgress>,
    /// Blocked-by, blocking and related counts; `None` when the backend
    /// doesn't say, or all three are zero.
    pub relations: Option<Relations>,
}

/// Enough of an issue to draw it as a context row without loading it (#234):
/// a parent that is filtered out, not fetched, or in another repo or owner.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct IssueStub {
    pub id: String,
    pub number: u64,
    pub title: String,
    pub state: IssueState,
    pub url: String,
    /// Repo (group) name.
    pub repo: String,
    /// Owner login; differs from the browsed org for a cross-owner parent.
    pub owner: String,
}

/// A sub-issue fetched for its parent because it is not in the loaded scope
/// (#261, ADR 0013): the whole issue, and the repo and owner it lives in,
/// which a loaded issue gets from its group instead.
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct OutsideIssue {
    pub issue: Issue,
    pub repo: String,
    pub owner: String,
}

/// One parent's sub-issues as [`crate::provider::IssueProvider::sub_issues`]
/// reports them: all of them, loaded or not.
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct SubIssues {
    pub parent: String,
    pub children: Vec<OutsideIssue>,
}

/// A project an org (or user) owns (#286): a GitHub ProjectV2. Addressed by
/// its number, which is stable and short, rather than its node id. Not a Jira
/// project, which this app treats as a repo.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct ProjectRef {
    pub number: u64,
    pub title: String,
}

impl ProjectRef {
    /// How the project picker and the filter menu name it: the title alone
    /// can repeat, the number cannot.
    pub fn label(&self) -> String {
        format!("{} (#{})", self.title, self.number)
    }
}

/// What a project holds, as the project filter needs it (#286): each issue
/// item's node id with its `Status` value (`None` when unset), its pull
/// requests (#289), and how many items are something else (drafts, items the
/// token cannot see). Fetched from the project's side, never through the
/// issue query.
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct ProjectItems {
    pub issues: std::collections::HashMap<String, Option<String>>,
    pub other: usize,
    /// The project's `Status` options in its own order (#288), which the
    /// board view groups by. Empty when the project has no single-select
    /// Status field, or in a snapshot written before it was read.
    #[serde(default)]
    pub statuses: Vec<String>,
    /// The project's pull request items (#289), in the project's order.
    /// Read-only rows: never `Issue`s, never in `App.repos`. Empty in a
    /// snapshot written before they were read (those PRs were in `other`).
    #[serde(default)]
    pub prs: Vec<ProjectPr>,
}

/// One pull request a project holds (#289): what its row, its detail header
/// and its workflow runs need, and nothing a filter on issues could read.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct ProjectPr {
    /// The PR's node id: how a selection survives a rebuild.
    pub id: String,
    pub pr: PrRef,
    pub title: String,
    pub state: PrState,
    pub draft: bool,
    pub url: String,
    /// The head commit, which the PR's workflow runs are read for.
    pub head_sha: String,
    /// The item's project `Status`, `None` when unset.
    pub status: Option<String>,
}

/// Sub-issues done and in total, as the backend reports them (#234).
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub struct SubIssueProgress {
    pub completed: u32,
    pub total: u32,
}

/// The non-hierarchical links of an issue (#234): what blocks it, what it
/// blocks, and what it is marked related to. Graphs, not a tree, so they are
/// counted in the detail pane rather than nested in the list.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default, Serialize, Deserialize)]
pub struct Relations {
    pub blocked_by: u32,
    pub blocking: u32,
    pub related: u32,
}

/// The value part of a `priority:<value>` label name, `None` for other labels.
pub fn priority_value(name: &str) -> Option<&str> {
    let (prefix, value) = name.split_at_checked("priority:".len())?;
    prefix.eq_ignore_ascii_case("priority:").then_some(value)
}

/// Rank of a known priority value: low = 1, medium = 2, high = 3, urgent = 4.
/// `None` for anything else — callers decide where unknown values land.
pub fn priority_value_rank(value: &str) -> Option<u8> {
    match value.to_lowercase().as_str() {
        "low" => Some(1),
        "medium" => Some(2),
        "high" => Some(3),
        "urgent" => Some(4),
        _ => None,
    }
}

/// The word for a rank, inverse of [`priority_value_rank`]. Names what an
/// inferred rank means so a picker row can say `P0  urgent` rather than
/// leaving the user to deduce the order (#162).
pub fn priority_rank_word(rank: u8) -> Option<&'static str> {
    match rank {
        1 => Some("low"),
        2 => Some("medium"),
        3 => Some("high"),
        4 => Some("urgent"),
        _ => None,
    }
}

impl Issue {
    /// The issue's priority label: the first one following the
    /// `priority:<value>` convention, else the highest-ranked label whose
    /// rank was inferred (`Label::rank`), the first of those on a tie.
    ///
    /// The convention always wins, so a repo that uses it behaves exactly as
    /// it did before inference existed.
    pub fn priority_label(&self) -> Option<&Label> {
        self.labels
            .iter()
            .find(|l| priority_value(&l.name).is_some())
            .or_else(|| {
                self.labels
                    .iter()
                    .filter(|l| l.rank.is_some())
                    .min_by_key(|l| std::cmp::Reverse(l.rank))
            })
    }

    /// The issue's labels carrying an inferred rank (#156) — the ones a
    /// write from the inferred priority picker would strip (#162). One
    /// definition, shared by the strip set and the confirmation that names it.
    pub fn ranked_labels(&self) -> impl Iterator<Item = &Label> {
        self.labels.iter().filter(|l| l.rank.is_some())
    }

    /// Sort rank from the priority label: low = 1, medium = 2, high = 3,
    /// urgent = 4; no priority or an unknown value = 0. A label outside the
    /// `priority:` convention contributes its inferred rank.
    pub fn priority_rank(&self) -> u8 {
        let Some(label) = self.priority_label() else {
            return 0;
        };
        match priority_value(&label.name) {
            Some(value) => priority_value_rank(value).unwrap_or(0),
            None => label.rank.unwrap_or(0),
        }
    }
}

#[cfg(test)]
impl Issue {
    /// A plain open issue for tests (#232): title `t`, url `u`, author `a`,
    /// no labels, assignees or comments, created and updated now. Tests set
    /// only what they assert on, with struct-update syntax:
    /// `Issue { labels, ..Issue::fixture("I_1", 1) }`. A new field on
    /// `Issue` is then added here once, not in every test.
    pub fn fixture(id: &str, number: u64) -> Self {
        let now = Utc::now();
        Issue {
            id: id.into(),
            number,
            title: "t".into(),
            body: String::new(),
            state: IssueState::Open,
            url: "u".into(),
            author: "a".into(),
            assignees: vec![],
            labels: vec![],
            comment_count: 0,
            created_at: now,
            updated_at: now,
            closed_at: None,
            ancestors: vec![],
            sub_issues: None,
            relations: None,
        }
    }
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct RepoIssues {
    pub repo: String,
    pub repo_url: String,
    pub issues: Vec<Issue>,
}

#[derive(Debug, Clone)]
pub struct Comment {
    /// Backend node id, needed to edit the comment.
    pub id: String,
    pub author: String,
    pub created_at: DateTime<Utc>,
    pub body: String,
}

#[derive(Debug, Clone, Deserialize)]
pub struct RepoLabel {
    pub id: String,
    pub name: String,
}

/// A GraphQL node id + display name, as shown in new-issue form pickers.
#[derive(Debug, Clone, PartialEq, Eq, Deserialize)]
pub struct IdName {
    pub id: String,
    pub name: String,
}

/// Everything the new-issue form's pickers need, fetched per repo.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct FormOptions {
    pub repo_id: String,
    pub labels: Vec<IdName>,
    /// Assignable users; `name` is the login.
    pub users: Vec<IdName>,
    /// Open milestones; `name` is the title.
    pub milestones: Vec<IdName>,
    /// ProjectsV2 linked to the repo; `name` is the title.
    pub projects: Vec<IdName>,
    /// Why `projects` is empty when it could not be fetched (#253), shown in
    /// the form's project row. `None` when the fetch worked or does not apply.
    pub projects_unavailable: Option<String>,
    /// Issue types (org feature; empty when unavailable).
    pub issue_types: Vec<IdName>,
}

/// What `create_issue` made (#254): the issue as the backend holds it, and a
/// note when part of the request did not take — GitHub's follow-up "add to
/// project" call can fail after the issue exists. The issue is shown either way.
#[derive(Debug, Clone)]
pub struct Created {
    pub issue: Issue,
    pub warning: Option<String>,
}

impl Created {
    pub fn new(issue: Issue) -> Self {
        Self {
            issue,
            warning: None,
        }
    }
}

/// Parameters for `Client::create_issue`. Ids come from `FormOptions`.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct NewIssueParams {
    pub repo_id: String,
    pub title: String,
    pub body: String,
    pub assignee_ids: Vec<String>,
    pub label_ids: Vec<String>,
    pub milestone_id: Option<String>,
    pub issue_type_id: Option<String>,
    /// Applied after creation via `addProjectV2ItemById`.
    pub project_id: Option<String>,
}

#[derive(Debug, Clone, Copy)]
pub struct RateLimitData {
    pub remaining: u64,
    pub limit: u64,
    pub reset: i64,
    /// Points charged by the last completed fetch, when the backend reports a
    /// per-request cost (GitHub's `rateLimit.cost`). `None` for backends that
    /// don't — the field is filled in by `RateLimitStore::get`, never by the
    /// header parse that builds the rest of this struct.
    pub last_cost: Option<u64>,
}

impl RateLimitData {
    pub fn reset_time(&self) -> String {
        match chrono::DateTime::from_timestamp(self.reset, 0) {
            Some(dt) => {
                let now = chrono::Utc::now().timestamp();
                let diff = self.reset - now;
                let at = crate::localtime::fmt_time(dt);
                if diff > 60 {
                    format!("{at} (in {}m)", diff / 60)
                } else if diff > 0 {
                    format!("{at} (in {diff}s)")
                } else {
                    at
                }
            }
            None => format!("epoch {}", self.reset),
        }
    }
}

/// A reference to a pull request *or* an issue: `github.com/{owner}/{repo}/pull/{N}`
/// links and the `{owner}/{repo}#{N}` and `#{N}` shorthands all parse to this.
/// `owner`/`repo` come from the reference itself, except for bare `#{N}`, which
/// inherits the repo of the thread it was written in.
///
/// The name is historical. A reference is only *known* to be a pull request
/// once [`crate::provider::IssueProvider::pull_request`] resolves it: GitHub
/// draws pull request and issue numbers from one per-repo sequence, so the
/// shorthand carries no way to tell the two apart. See [`PrLookup`].
#[derive(Debug, Clone, PartialEq, Eq, Hash, Serialize, Deserialize)]
pub struct PrRef {
    pub owner: String,
    pub repo: String,
    pub number: u64,
}

impl PrRef {
    pub fn label(&self) -> String {
        format!("{}/{}#{}", self.owner, self.repo, self.number)
    }

    pub fn url(&self) -> String {
        format!(
            "https://github.com/{}/{}/pull/{}",
            self.owner, self.repo, self.number
        )
    }
}

/// The issue a [`PrRef`] turned out to name, when it was not a pull request.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct IssueRef {
    pub owner: String,
    pub repo: String,
    pub number: u64,
    pub title: String,
    pub url: String,
}

impl IssueRef {
    pub fn label(&self) -> String {
        format!("{}/{}#{}", self.owner, self.repo, self.number)
    }
}

/// One resolved reference. Because a [`PrRef`] parsed from text is only a
/// candidate, fetching it can legitimately land on an issue instead — that is
/// not an error, and the popup offers to jump to it.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum PrLookup {
    Pr(Box<PrSummary>),
    Issue(IssueRef),
}

/// Characters allowed in a GitHub owner or repository name.
fn is_name_char(c: char) -> bool {
    c.is_ascii_alphanumeric() || matches!(c, '.' | '_' | '-')
}

/// Whether `prev` — the character before a shorthand — lets it start a
/// reference. Excluding `/` is what keeps the shorthand matcher off the tail of
/// a URL (`github.com/o/r#readme`), and excluding name characters is what keeps
/// `abc#1` and `v2.0#3` from matching.
fn is_ref_boundary(prev: Option<char>) -> bool {
    match prev {
        None => true,
        Some(c) => {
            c.is_whitespace()
                || matches!(
                    c,
                    '(' | '[' | '{' | '<' | '"' | '\'' | ',' | ';' | ':' | '|' | '*'
                )
        }
    }
}

/// Whether the character after a shorthand's digits ends it. Rejecting a
/// trailing alphanumeric is what keeps `#12abc` and `#L12`-style anchors out.
fn ends_ref(next: Option<char>) -> bool {
    !matches!(next, Some(c) if c.is_ascii_alphanumeric() || c == '_')
}

/// Leading run of name characters, and the rest of the input.
fn take_name(s: &str) -> Option<(String, &str)> {
    let end = s.find(|c: char| !is_name_char(c)).unwrap_or(s.len());
    (end > 0).then(|| (s[..end].to_string(), &s[end..]))
}

/// Leading run of digits as a number, and the rest of the input.
fn take_number(s: &str) -> Option<(u64, &str)> {
    let end = s.find(|c: char| !c.is_ascii_digit()).unwrap_or(s.len());
    s[..end].parse::<u64>().ok().map(|n| (n, &s[end..]))
}

/// `{owner}/{repo}/pull/{N}`, positioned just past the `github.com/` marker.
/// No terminator rule: a link may legitimately continue into a path or query
/// (`/pull/9/files?diff=split`).
fn match_pull_url(rest: &str) -> Option<(PrRef, usize)> {
    let (owner, r) = take_name(rest)?;
    let (repo, r) = take_name(r.strip_prefix('/')?)?;
    let (number, r) = take_number(r.strip_prefix("/pull/")?)?;
    Some((
        PrRef {
            owner,
            repo,
            number,
        },
        rest.len() - r.len(),
    ))
}

/// `{owner}/{repo}#{N}` shorthand.
fn match_qualified(rest: &str) -> Option<(PrRef, usize)> {
    let (owner, r) = take_name(rest)?;
    let (repo, r) = take_name(r.strip_prefix('/')?)?;
    let (number, r) = take_number(r.strip_prefix('#')?)?;
    ends_ref(r.chars().next()).then(|| {
        (
            PrRef {
                owner,
                repo,
                number,
            },
            rest.len() - r.len(),
        )
    })
}

/// `#{N}` shorthand, resolved against the repo whose thread is being read.
fn match_bare(rest: &str, current: Option<(&str, &str)>) -> Option<(PrRef, usize)> {
    let (owner, repo) = current?;
    let (number, r) = take_number(rest.strip_prefix('#')?)?;
    ends_ref(r.chars().next()).then(|| {
        (
            PrRef {
                owner: owner.to_string(),
                repo: repo.to_string(),
                number,
            },
            rest.len() - r.len(),
        )
    })
}

/// Backtick-delimited spans within one line, appended to `out` as absolute byte
/// ranges. A run of N backticks is closed by the next run of exactly N; an
/// unclosed run masks nothing. Backticks are ASCII, so byte indices here are
/// always char boundaries.
fn inline_code_ranges(line: &str, offset: usize, out: &mut Vec<std::ops::Range<usize>>) {
    // The shared rule works over chars; the scanner masks byte ranges, so keep
    // each char's byte offset and map back. The delimiters are part of the mask.
    let starts: Vec<usize> = line.char_indices().map(|(b, _)| b).collect();
    let chars: Vec<char> = line.chars().collect();
    let byte = |i: usize| starts.get(i).copied().unwrap_or(line.len());
    let mut i = 0;
    while i < chars.len() {
        if chars[i] != '`' {
            i += 1;
            continue;
        }
        match backticks(&chars, i) {
            Backticks::Span { end, .. } => {
                out.push(offset + byte(i)..offset + byte(end));
                i = end;
            }
            Backticks::Literal { end } => i = end,
        }
    }
}

/// Byte ranges of fenced code blocks and inline code spans. These are excluded
/// from the scan: literal examples, diffs and hex colours (`#123456` is six
/// digits) live there and are not references. An unterminated fence masks the
/// rest of the text, which is the safe direction to err in.
fn code_ranges(text: &str) -> Vec<std::ops::Range<usize>> {
    let mut out = Vec::new();
    let mut fence: Option<(usize, char, usize)> = None;
    let mut pos = 0usize;
    for line in text.split_inclusive('\n') {
        let line_start = pos;
        pos += line.len();
        match fence {
            Some((start, fc, flen)) => {
                if fence_closes(line, fc, flen) {
                    out.push(start..pos);
                    fence = None;
                }
            }
            None => match fence_open(line) {
                Some((fc, flen)) => fence = Some((line_start, fc, flen)),
                None => inline_code_ranges(line, line_start, &mut out),
            },
        }
    }
    if let Some((start, _, _)) = fence {
        out.push(start..text.len());
    }
    out
}

/// Scan `text` for pull-request references, in first-seen order, deduped.
///
/// Three forms are recognised:
///
/// - `github.com/{owner}/{repo}/pull/{N}` — an explicit link.
/// - `{owner}/{repo}#{N}` — qualified shorthand.
/// - `#{N}` — bare shorthand, resolved against `current`, the `(owner, repo)`
///   of the thread being read. Ignored when `current` is `None`.
///
/// The two shorthands are ambiguous between issues and pull requests, since
/// GitHub numbers both from one per-repo sequence. A match is therefore a
/// *candidate*; the type is settled by fetching it (see [`PrLookup`]).
///
/// False positives are held down by three rules: matches inside fenced code
/// blocks and inline code spans are skipped, a shorthand must be preceded by a
/// boundary ([`is_ref_boundary`]), and its digits must be terminated
/// ([`ends_ref`]). `github.com/o/r#129` — a repo URL with a numeric fragment —
/// matches nothing, because the owner is preceded by `/`, and that is correct: a
/// fragment on a repo URL is a page anchor, not issue 129.
///
/// What counts as code is decided by [`crate::codespan`], shared with the
/// markdown renderer so the two cannot disagree (#157).
pub fn parse_pr_links(text: &str, current: Option<(&str, &str)>) -> Vec<PrRef> {
    const MARKER: &str = "github.com/";
    let masks = code_ranges(text);

    let mut out: Vec<PrRef> = Vec::new();
    let mut prev: Option<char> = None;
    let mut i = 0usize;
    while i < text.len() {
        let rest = &text[i..];
        let ch = rest.chars().next().expect("i is a char boundary below len");
        let matched = if masks.iter().any(|r| r.contains(&i)) {
            None
        } else if let Some(after) = rest.strip_prefix(MARKER) {
            match_pull_url(after).map(|(pr, len)| (pr, MARKER.len() + len))
        } else if is_ref_boundary(prev) {
            match_qualified(rest).or_else(|| match_bare(rest, current))
        } else {
            None
        };
        match matched {
            Some((pr, len)) => {
                if !out.contains(&pr) {
                    out.push(pr);
                }
                prev = text[..i + len].chars().next_back();
                i += len;
            }
            None => {
                prev = Some(ch);
                i += ch.len_utf8();
            }
        }
    }
    out
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub enum PrState {
    Open,
    Closed,
    Merged,
}

impl std::fmt::Display for PrState {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            PrState::Open => write!(f, "open"),
            PrState::Closed => write!(f, "closed"),
            PrState::Merged => write!(f, "merged"),
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Deserialize)]
#[serde(rename_all = "SCREAMING_SNAKE_CASE")]
pub enum ReviewDecision {
    Approved,
    ChangesRequested,
    ReviewRequired,
}

impl std::fmt::Display for ReviewDecision {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            ReviewDecision::Approved => write!(f, "approved"),
            ReviewDecision::ChangesRequested => write!(f, "changes requested"),
            ReviewDecision::ReviewRequired => write!(f, "review required"),
        }
    }
}

/// Latest review state per reviewer, plus GitHub's overall `reviewDecision`.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct ReviewSummary {
    pub decision: Option<ReviewDecision>,
    pub approved: u32,
    pub changes_requested: u32,
    pub commented: u32,
}

/// One check run or legacy commit status, as shown under a PR's checks.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct CheckContextInfo {
    pub name: String,
    /// Raw GitHub conclusion/state string (e.g. `SUCCESS`, `FAILURE`, `PENDING`).
    pub conclusion: String,
    /// Details/target URL for this check or status, opened by the PR
    /// summary popup's `o`/Enter action.
    pub url: String,
}

#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct CheckRollup {
    /// Overall rollup state, when GitHub reports one.
    pub state: Option<String>,
    pub contexts: Vec<CheckContextInfo>,
}

/// One Actions workflow run, either attached to the PR's head commit or to a
/// recent commit on the repo's default branch.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct WorkflowRunInfo {
    pub workflow: String,
    pub run_number: u64,
    pub event: String,
    pub conclusion: Option<String>,
    pub created_at: DateTime<Utc>,
    /// The run's URL on GitHub, opened by the PR summary popup's `o`/Enter
    /// action.
    pub url: String,
}

/// Everything the PR-summary popup needs, fetched in one GraphQL query.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct PrSummary {
    pub pr: PrRef,
    pub title: String,
    pub body: String,
    pub state: PrState,
    pub is_draft: bool,
    pub base_ref: String,
    pub head_ref: String,
    pub additions: u64,
    pub deletions: u64,
    pub changed_files: u64,
    pub comment_count: u64,
    pub review_thread_count: u64,
    pub reviews: ReviewSummary,
    pub checks: CheckRollup,
    pub pr_runs: Vec<WorkflowRunInfo>,
    pub default_branch_name: String,
    pub default_branch_runs: Vec<WorkflowRunInfo>,
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn reset_time_is_local_with_no_zone_suffix() {
        let reset = chrono::Utc::now().timestamp() + 600;
        let data = RateLimitData {
            remaining: 1,
            limit: 5,
            reset,
            last_cost: None,
        };
        let shown = data.reset_time();
        let at = crate::localtime::fmt_time(chrono::DateTime::from_timestamp(reset, 0).unwrap());
        assert!(shown.starts_with(&at), "{shown}");
        assert!(!shown.contains("UTC"), "{shown}");
    }

    fn issue_with_labels(labels: Vec<Label>) -> Issue {
        Issue {
            labels,
            ..Issue::fixture("id", 1)
        }
    }

    fn label(name: &str, color: &str) -> Label {
        Label {
            name: name.into(),
            color: color.into(),
            ..Default::default()
        }
    }

    #[test]
    fn priority_label_found() {
        let issue = issue_with_labels(vec![
            label("bug", "d73a4a"),
            label("priority:high", "ff0000"),
        ]);
        assert_eq!(issue.priority_label().unwrap().name, "priority:high");
    }

    #[test]
    fn priority_label_absent() {
        let issue = issue_with_labels(vec![label("bug", "d73a4a")]);
        assert!(issue.priority_label().is_none());
    }

    #[test]
    fn priority_label_case_insensitive() {
        let issue = issue_with_labels(vec![label("Priority:High", "ff0000")]);
        assert_eq!(issue.priority_label().unwrap().name, "Priority:High");
    }

    #[test]
    fn priority_label_first_wins() {
        let issue = issue_with_labels(vec![
            label("priority:low", "00ff00"),
            label("priority:high", "ff0000"),
        ]);
        assert_eq!(issue.priority_label().unwrap().name, "priority:low");
    }

    #[test]
    fn bare_priority_label_does_not_match() {
        let issue = issue_with_labels(vec![label("priority", "ff0000")]);
        assert!(issue.priority_label().is_none());
    }

    #[test]
    fn priority_value_extracts_case_insensitively() {
        assert_eq!(priority_value("priority:high"), Some("high"));
        assert_eq!(priority_value("Priority:High"), Some("High"));
        assert_eq!(priority_value("bug"), None);
        assert_eq!(priority_value("priority"), None);
    }

    #[test]
    fn priority_value_rank_known_and_unknown() {
        assert_eq!(priority_value_rank("low"), Some(1));
        assert_eq!(priority_value_rank("Urgent"), Some(4));
        assert_eq!(priority_value_rank("P1"), None);
    }

    #[test]
    fn priority_rank_maps_known_values() {
        for (value, rank) in [("low", 1), ("medium", 2), ("high", 3), ("urgent", 4)] {
            let issue = issue_with_labels(vec![label(&format!("priority:{value}"), "")]);
            assert_eq!(issue.priority_rank(), rank, "value {value}");
        }
    }

    #[test]
    fn priority_rank_zero_without_priority() {
        assert_eq!(issue_with_labels(vec![]).priority_rank(), 0);
        assert_eq!(
            issue_with_labels(vec![label("bug", "d73a4a")]).priority_rank(),
            0
        );
    }

    #[test]
    fn priority_rank_zero_for_unknown_value() {
        assert_eq!(
            issue_with_labels(vec![label("priority:P1", "")]).priority_rank(),
            0
        );
    }

    #[test]
    fn priority_rank_is_case_insensitive() {
        assert_eq!(
            issue_with_labels(vec![label("Priority:High", "")]).priority_rank(),
            3
        );
    }

    fn ranked(name: &str, rank: Option<u8>) -> Label {
        Label {
            name: name.into(),
            rank,
            ..Label::default()
        }
    }

    #[test]
    fn an_inferred_rank_orders_a_label_outside_the_convention() {
        let issue = issue_with_labels(vec![ranked("bug", None), ranked("P0", Some(4))]);
        assert_eq!(issue.priority_label().unwrap().name, "P0");
        assert_eq!(issue.priority_rank(), 4);
    }

    #[test]
    fn the_convention_beats_a_higher_inferred_rank_on_the_same_issue() {
        // Inference must never override a repo that already follows the
        // `priority:` convention.
        let issue = issue_with_labels(vec![
            ranked("blocker", Some(4)),
            ranked("priority:low", None),
        ]);
        assert_eq!(issue.priority_label().unwrap().name, "priority:low");
        assert_eq!(issue.priority_rank(), 1);
    }

    #[test]
    fn the_highest_inferred_rank_wins_and_the_first_wins_a_tie() {
        let issue = issue_with_labels(vec![
            ranked("nice-to-have", Some(1)),
            ranked("sev1", Some(4)),
            ranked("P0", Some(4)),
        ]);
        assert_eq!(issue.priority_label().unwrap().name, "sev1");
        assert_eq!(issue.priority_rank(), 4);
    }

    #[test]
    fn unranked_labels_outside_the_convention_leave_the_rank_at_zero() {
        let issue = issue_with_labels(vec![ranked("bug", None), ranked("docs", None)]);
        assert!(issue.priority_label().is_none());
        assert_eq!(issue.priority_rank(), 0);
    }

    fn pr(owner: &str, repo: &str, number: u64) -> PrRef {
        PrRef {
            owner: owner.into(),
            repo: repo.into(),
            number,
        }
    }

    /// The repo a thread is being read in, for bare `#N` resolution.
    const HERE: Option<(&str, &str)> = Some(("o", "r"));

    #[test]
    fn parse_pr_links_full_url() {
        let text = "fixed by https://github.com/pgmac-net/gh-issues-tui/pull/72 thanks";
        assert_eq!(
            parse_pr_links(text, None),
            vec![pr("pgmac-net", "gh-issues-tui", 72)]
        );
    }

    #[test]
    fn parse_pr_links_multiple_preserves_order() {
        let text = "see https://github.com/o/r/pull/1 and https://github.com/o/r2/pull/2";
        assert_eq!(
            parse_pr_links(text, None),
            vec![pr("o", "r", 1), pr("o", "r2", 2)]
        );
    }

    #[test]
    fn parse_pr_links_dedupes() {
        let text = "https://github.com/o/r/pull/5 mentioned again: github.com/o/r/pull/5";
        assert_eq!(parse_pr_links(text, None), vec![pr("o", "r", 5)]);
    }

    #[test]
    fn parse_pr_links_trailing_path_and_query() {
        let text = "https://github.com/o/r/pull/9/files?diff=split and (github.com/o/r/pull/10)";
        assert_eq!(
            parse_pr_links(text, None),
            vec![pr("o", "r", 9), pr("o", "r", 10)]
        );
    }

    #[test]
    fn parse_pr_links_ignores_non_pull_github_urls() {
        let text = "https://github.com/o/r/issues/3 and https://github.com/o/r/commit/abc123";
        assert!(parse_pr_links(text, None).is_empty());
    }

    /// #129: the shortened form GitHub renders for cross-repo references.
    #[test]
    fn parse_pr_links_qualified_shorthand() {
        let text = "superseded by pgmac-net/gh-issues-tui#72 now";
        assert_eq!(
            parse_pr_links(text, HERE),
            vec![pr("pgmac-net", "gh-issues-tui", 72)]
        );
    }

    /// #129: bare `#N` means "this repo", so it can only resolve when the
    /// caller says which repo the thread belongs to.
    #[test]
    fn parse_pr_links_bare_shorthand_uses_the_current_repo() {
        let text = "closes #45, see also PR #72";
        assert_eq!(
            parse_pr_links(text, HERE),
            vec![pr("o", "r", 45), pr("o", "r", 72)]
        );
    }

    #[test]
    fn parse_pr_links_bare_shorthand_needs_a_current_repo() {
        assert!(parse_pr_links("closes #45", None).is_empty());
    }

    #[test]
    fn parse_pr_links_interleaves_forms_in_first_seen_order() {
        let text = "a/b#7 then https://github.com/o/r/pull/8 then #9";
        assert_eq!(
            parse_pr_links(text, HERE),
            vec![pr("a", "b", 7), pr("o", "r", 8), pr("o", "r", 9)]
        );
    }

    /// A thread routinely carries both a link and its shorthand for the same
    /// PR; they must collapse to one candidate.
    #[test]
    fn parse_pr_links_dedupes_a_url_against_its_own_shorthand() {
        let text = "https://github.com/o/r/pull/5 aka o/r#5 aka #5";
        assert_eq!(parse_pr_links(text, HERE), vec![pr("o", "r", 5)]);
    }

    #[test]
    fn parse_pr_links_requires_a_boundary_before_the_hash() {
        // `abc#1` is not a reference; `#L12` is a line anchor, not a number.
        assert!(parse_pr_links("abc#1 and #L12", HERE).is_empty());
    }

    #[test]
    fn parse_pr_links_requires_the_digits_to_be_terminated() {
        assert!(parse_pr_links("#12abc", HERE).is_empty());
    }

    /// A repo URL with a numeric fragment matches nothing, because the owner is
    /// preceded by `/`. That is the right answer, not a cost: on GitHub the
    /// fragment is a page anchor, so `github.com/o/r#129` never reaches issue 129.
    /// Pinned so it stays a deliberate non-match rather than a rediscovered bug.
    #[test]
    fn parse_pr_links_skips_a_repo_url_with_a_numeric_fragment() {
        assert!(parse_pr_links("https://github.com/o/r#129", HERE).is_empty());
    }

    #[test]
    fn parse_pr_links_skips_fenced_code_blocks() {
        let text = "before #1\n```\n#2\no/r#22\n```\nafter #3";
        assert_eq!(
            parse_pr_links(text, HERE),
            vec![pr("o", "r", 1), pr("o", "r", 3)]
        );
    }

    #[test]
    fn parse_pr_links_skips_inline_code_spans() {
        // `#123456` is a valid hex colour as well as a plausible issue number,
        // which is exactly why code spans are excluded.
        let text = "use `#123456` for the border, tracked in #5";
        assert_eq!(parse_pr_links(text, HERE), vec![pr("o", "r", 5)]);
    }

    /// #157: the scanner never checked for `\`, so an escaped backtick opened a
    /// code span and masked a real reference. In the rendered text that `#123` is
    /// prose. This is the scanner's one deliberate behaviour change.
    ///
    /// The reference needs a valid boundary for the mask to be what decides it:
    /// `` \`#123\` `` puts a backtick directly before the `#`, which
    /// [`is_ref_boundary`] never accepted, so that was never a reference whatever
    /// the masking did.
    #[test]
    fn parse_pr_links_does_not_treat_an_escaped_backtick_as_code() {
        assert_eq!(
            parse_pr_links("see \\` #123 \\` here", HERE),
            vec![pr("o", "r", 123)]
        );
    }

    /// The boundary rule, not the mask, is what excludes a reference glued to a
    /// backtick — so an escaped backtick does not change this either way.
    #[test]
    fn parse_pr_links_still_needs_a_boundary_before_a_reference_after_a_backtick() {
        assert!(parse_pr_links("see \\`#123\\` here", HERE).is_empty());
    }

    /// An unescaped run still masks, and an even number of backslashes is an
    /// escaped backslash, not an escape.
    #[test]
    fn parse_pr_links_still_masks_after_an_escaped_backslash() {
        assert_eq!(
            parse_pr_links("\\\\` #123 ` #5", HERE),
            vec![pr("o", "r", 5)]
        );
    }

    #[test]
    fn parse_pr_links_masks_a_double_backtick_span_holding_a_backtick() {
        assert_eq!(
            parse_pr_links("``a ` #5 b`` #6", HERE),
            vec![pr("o", "r", 6)]
        );
    }

    #[test]
    fn parse_pr_links_finds_the_reference_after_a_nested_fence() {
        let text = "````\n```\n#77\n````\n#88\n";
        assert_eq!(parse_pr_links(text, HERE), vec![pr("o", "r", 88)]);
    }

    /// The scanner maps char indices back to byte offsets. With enough multi-byte
    /// characters before the span, a wrong mapping puts the mask entirely off it,
    /// so `#9` would be reported. Two accents were not enough (the wrong range still
    /// overlapped the span), and neither was `` `#9` ``: a backtick directly before
    /// the `#` fails the boundary rule, so the mask never decided anything.
    #[test]
    fn parse_pr_links_masks_correctly_after_multibyte_characters() {
        assert_eq!(
            parse_pr_links("ééééééé ` #9 ` and é #10", HERE),
            vec![pr("o", "r", 10)]
        );
    }

    #[test]
    fn parse_pr_links_treats_an_unterminated_fence_as_code_to_the_end() {
        let text = "real #1\n```\n#2\nstill code #3";
        assert_eq!(parse_pr_links(text, HERE), vec![pr("o", "r", 1)]);
    }
}

#[cfg(test)]
mod serde_tests {
    use super::*;

    /// A snapshot (#226) stores issues as JSON; everything a backend gave us
    /// comes back, and the stamped-on label rank does not (it is re-stamped).
    #[test]
    fn an_issue_round_trips_through_json_without_its_label_ranks() {
        let issue = Issue {
            labels: vec![Label {
                name: "urgent".into(),
                color: "ff0000".into(),
                rank: Some(4),
            }],
            assignees: vec!["pgmac".into()],
            closed_at: Some(Utc::now()),
            state: IssueState::Closed,
            ancestors: vec![IssueStub {
                id: "P".into(),
                number: 7,
                title: "parent".into(),
                state: IssueState::Open,
                url: "pu".into(),
                repo: "r".into(),
                owner: "o".into(),
            }],
            sub_issues: Some(SubIssueProgress {
                completed: 1,
                total: 3,
            }),
            relations: Some(Relations {
                blocked_by: 1,
                blocking: 0,
                related: 2,
            }),
            ..Issue::fixture("I_1", 1)
        };
        let repo = RepoIssues {
            repo: "r".into(),
            repo_url: "ru".into(),
            issues: vec![issue.clone()],
        };
        let back: RepoIssues =
            serde_json::from_str(&serde_json::to_string(&repo).unwrap()).unwrap();
        let got = &back.issues[0];
        assert_eq!(got.id, issue.id);
        assert_eq!(got.state, IssueState::Closed);
        assert_eq!(got.closed_at, issue.closed_at);
        assert_eq!(got.updated_at, issue.updated_at);
        assert_eq!(got.ancestors, issue.ancestors);
        assert_eq!(got.sub_issues, issue.sub_issues);
        assert_eq!(got.relations, issue.relations);
        assert_eq!(got.labels[0].name, "urgent");
        assert_eq!(got.labels[0].color, "ff0000");
        assert_eq!(got.labels[0].rank, None);
    }
}
