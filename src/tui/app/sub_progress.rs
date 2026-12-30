//! What the sub-issue completion bar (#311) is made of: one segment per
//! sub-issue, each with a progress kind and its status label's colour.
//!
//! The counts are the backend's own (`Issue.sub_issues`), the same numbers the
//! list row shows. What the app knows about the individual sub-issues, loaded
//! or outside (#261), only decides how the open segments are coloured.

use super::prelude::*;

/// How far along one sub-issue is. Declared in the order the bar draws them.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord)]
pub enum ProgressKind {
    Closed,
    InReview,
    InProgress,
    /// A `status:*` label with no meaning of its own here.
    OtherStatus,
    Blocked,
    Todo,
    /// No status label, or a sub-issue the app knows nothing about.
    NoStatus,
}

/// One sub-issue's segment.
#[derive(Debug, Clone, PartialEq, Eq, PartialOrd, Ord)]
pub struct Segment {
    pub kind: ProgressKind,
    /// The status label's colour as the backend sends it (hex, no `#`);
    /// empty when the kind doesn't come from a label.
    pub colour: String,
}

impl Segment {
    fn plain(kind: ProgressKind) -> Self {
        Segment {
            kind,
            colour: String::new(),
        }
    }
}

/// An issue's completion bar: `total` segments in drawing order.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct SubBar {
    pub completed: u32,
    pub total: u32,
    pub segments: Vec<Segment>,
}

/// The kind a label name stands for, `None` for a label that is no status:
/// `status:<anything>`, or one of the plain names. Case is ignored, and a
/// space, `-` and `_` are the same.
fn label_kind(name: &str) -> Option<ProgressKind> {
    let name = name.to_ascii_lowercase().replace([' ', '_'], "-");
    let (value, prefixed) = match name.strip_prefix("status:") {
        Some(rest) => (rest.trim_start_matches('-'), true),
        None => (name.as_str(), false),
    };
    match value {
        "blocked" => Some(ProgressKind::Blocked),
        "in-review" => Some(ProgressKind::InReview),
        "in-progress" => Some(ProgressKind::InProgress),
        "todo" | "backlog" => Some(ProgressKind::Todo),
        _ => prefixed.then_some(ProgressKind::OtherStatus),
    }
}

/// Which status wins when an issue carries several: the most active one.
/// Not the drawing order, where blocked sits near the end.
fn activity(kind: ProgressKind) -> u8 {
    match kind {
        ProgressKind::Blocked => 4,
        ProgressKind::InReview => 3,
        ProgressKind::InProgress => 2,
        ProgressKind::OtherStatus => 1,
        ProgressKind::Todo | ProgressKind::Closed | ProgressKind::NoStatus => 0,
    }
}

/// The segment `issue` stands for. Closed is closed whatever it is labelled.
pub fn classify(issue: &Issue) -> Segment {
    if issue.state == IssueState::Closed {
        return Segment::plain(ProgressKind::Closed);
    }
    issue
        .labels
        .iter()
        .filter_map(|l| label_kind(&l.name).map(|kind| (kind, l)))
        .max_by_key(|(kind, _)| activity(*kind))
        .map_or_else(
            || Segment::plain(ProgressKind::NoStatus),
            |(kind, l)| Segment {
                kind,
                colour: l.color.clone(),
            },
        )
}

impl App {
    /// `issue`'s completion bar, `None` when it has no sub-issues.
    pub fn sub_bar(&self, issue: &Issue) -> Option<SubBar> {
        let progress = issue.sub_issues.filter(|p| p.total > 0)?;
        let completed = progress.completed.min(progress.total);
        let open_slots = (progress.total - completed) as usize;

        // Loaded copies first, so they win over a stale outside one.
        let loaded = self
            .repos
            .iter()
            .flat_map(|r| r.issues.iter())
            .filter(|i| i.ancestors.first().is_some_and(|p| p.id == issue.id));
        let outside = self
            .outside
            .entries()
            .iter()
            .filter(|e| e.parent == issue.id)
            .flat_map(|e| e.children.iter().map(|c| &c.issue));
        let mut seen = HashSet::new();
        let mut open: Vec<Segment> = loaded
            .chain(outside)
            .filter(|c| seen.insert(c.id.as_str()))
            .map(classify)
            .filter(|s| s.kind != ProgressKind::Closed)
            .collect();
        open.sort();
        open.truncate(open_slots);
        open.resize(open_slots, Segment::plain(ProgressKind::NoStatus));

        let mut segments = vec![Segment::plain(ProgressKind::Closed); completed as usize];
        segments.extend(open);
        Some(SubBar {
            completed,
            total: progress.total,
            segments,
        })
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::provider::types::{
        IssueState, IssueStub, Label, OutsideIssue, RepoIssues, SubIssueProgress, SubIssues,
    };

    fn label(name: &str, color: &str) -> Label {
        Label {
            name: name.into(),
            color: color.into(),
            ..Label::default()
        }
    }

    fn open_with(names: &[&str]) -> Issue {
        Issue {
            labels: names.iter().map(|n| label(n, n)).collect(),
            ..Issue::fixture("I", 1)
        }
    }

    fn kind_of(names: &[&str]) -> ProgressKind {
        classify(&open_with(names)).kind
    }

    #[test]
    fn closed_beats_every_label() {
        let issue = Issue {
            state: IssueState::Closed,
            ..open_with(&["status:in-progress", "blocked"])
        };
        assert_eq!(classify(&issue), Segment::plain(ProgressKind::Closed));
    }

    #[test]
    fn status_labels_are_read_in_every_spelling() {
        use ProgressKind::*;
        for (name, kind) in [
            ("in-progress", InProgress),
            ("In Progress", InProgress),
            ("status:in_progress", InProgress),
            ("Status: In Progress", InProgress),
            ("in-review", InReview),
            ("status:in-review", InReview),
            ("blocked", Blocked),
            ("status:blocked", Blocked),
            ("todo", Todo),
            ("status:todo", Todo),
            ("backlog", Todo),
            ("status:backlog", Todo),
            ("status:done", OtherStatus),
            ("status:canceled", OtherStatus),
        ] {
            assert_eq!(kind_of(&[name]), kind, "{name}");
        }
    }

    #[test]
    fn other_labels_are_not_a_status() {
        for name in ["bug", "priority:high", "done", "design-review", "status"] {
            assert_eq!(
                classify(&open_with(&[name])),
                Segment::plain(ProgressKind::NoStatus),
                "{name}"
            );
        }
    }

    #[test]
    fn the_most_active_status_wins() {
        use ProgressKind::*;
        let cases: [(&[&str], ProgressKind); 4] = [
            (&["status:todo", "in-progress"], InProgress),
            (&["in-progress", "in-review"], InReview),
            (&["in-review", "blocked"], Blocked),
            (&["status:backlog", "status:done"], OtherStatus),
        ];
        for (names, kind) in cases {
            assert_eq!(kind_of(names), kind, "{names:?}");
        }
        assert_eq!(
            classify(&open_with(&["status:todo", "in-progress"])).colour,
            "in-progress",
            "the colour is the winning label's"
        );
    }

    fn progress(completed: u32, total: u32) -> Option<SubIssueProgress> {
        Some(SubIssueProgress { completed, total })
    }

    fn parent(completed: u32, total: u32) -> Issue {
        Issue {
            sub_issues: progress(completed, total),
            ..Issue::fixture("P", 100)
        }
    }

    fn child(id: &str, closed: bool, labels: &[&str]) -> Issue {
        Issue {
            state: if closed {
                IssueState::Closed
            } else {
                IssueState::Open
            },
            labels: labels.iter().map(|n| label(n, n)).collect(),
            ancestors: vec![IssueStub {
                id: "P".into(),
                number: 100,
                title: "t".into(),
                state: IssueState::Open,
                url: "u".into(),
                repo: "r".into(),
                owner: "org".into(),
            }],
            ..Issue::fixture(id, 1)
        }
    }

    fn app_with(issues: Vec<Issue>, outside: Vec<Issue>) -> App {
        let mut app = App::new("org".into(), None, false, false, String::new());
        app.set_data(vec![RepoIssues {
            repo: "r".into(),
            repo_url: "u".into(),
            issues,
        }]);
        app.restore_outside(vec![SubIssues {
            parent: "P".into(),
            children: outside
                .into_iter()
                .map(|issue| OutsideIssue {
                    issue,
                    repo: "r".into(),
                    owner: "org".into(),
                })
                .collect(),
        }]);
        app
    }

    fn kinds(app: &App, issue: &Issue) -> Vec<ProgressKind> {
        app.sub_bar(issue)
            .expect("a bar")
            .segments
            .iter()
            .map(|s| s.kind)
            .collect()
    }

    #[test]
    fn an_issue_without_sub_issues_has_no_bar() {
        let app = app_with(vec![], vec![]);
        assert_eq!(app.sub_bar(&Issue::fixture("P", 1)), None);
        assert_eq!(app.sub_bar(&parent(0, 0)), None);
    }

    #[test]
    fn loaded_and_outside_sub_issues_are_counted_once() {
        use ProgressKind::*;
        let app = app_with(
            vec![child("a", false, &["in-progress"])],
            vec![
                // The same sub-issue, stale: the loaded copy wins.
                child("a", false, &["blocked"]),
                child("b", false, &["in-review"]),
                child("c", true, &[]),
            ],
        );
        assert_eq!(kinds(&app, &parent(1, 3)), [Closed, InReview, InProgress]);
    }

    #[test]
    fn segments_are_drawn_closed_first_then_by_progress() {
        use ProgressKind::*;
        let app = app_with(
            vec![
                child("a", false, &[]),
                child("b", false, &["status:backlog"]),
                child("c", false, &["blocked"]),
                child("d", false, &["status:done"]),
                child("e", false, &["in-progress"]),
                child("f", false, &["in-review"]),
                child("g", true, &[]),
            ],
            vec![],
        );
        assert_eq!(
            kinds(&app, &parent(1, 7)),
            [
                Closed,
                InReview,
                InProgress,
                OtherStatus,
                Blocked,
                Todo,
                NoStatus
            ]
        );
    }

    #[test]
    fn unknown_sub_issues_are_closed_up_to_the_count_then_no_status() {
        use ProgressKind::*;
        let app = app_with(vec![child("a", false, &["in-progress"])], vec![]);
        assert_eq!(
            kinds(&app, &parent(2, 4)),
            [Closed, Closed, InProgress, NoStatus]
        );
    }

    /// The count is the backend's, so it and the closed segments always agree,
    /// even while what is loaded is ahead of the parent's count.
    #[test]
    fn the_parents_count_decides_how_many_segments_are_closed() {
        use ProgressKind::*;
        let app = app_with(
            vec![child("a", true, &[]), child("b", false, &["blocked"])],
            vec![],
        );
        assert_eq!(kinds(&app, &parent(0, 2)), [Blocked, NoStatus]);
        let app = app_with(
            vec![child("a", false, &["in-review"]), child("b", false, &[])],
            vec![],
        );
        assert_eq!(kinds(&app, &parent(1, 2)), [Closed, InReview]);
    }
}
