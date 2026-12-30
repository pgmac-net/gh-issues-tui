use super::form::draw_comment_section;
use super::list::pane_border;
use super::list::{state_style, title_style};
use super::prelude::*;
use super::runs::{draw_detail_runs, tab_title};
use super::sub_bar;
use super::widgets::{apply_hyperlinks, inner_area, paragraph_height, render_region_scrollbar};
use crate::provider::types::IssueStub;
use crate::tui::app::SubBar;
use crate::tui::app::{DetailSel, Focus, Mode};
use crate::tui::markdown;
use crate::tui::markdown::LinkSpan;

pub(super) fn draw_detail(f: &mut Frame, app: &App, t: &Theme, area: Rect) {
    // The inline comment editor, when open, takes the bottom third of the pane;
    // the body + comments regions share the rest so the body stays visible.
    let area = if app.mode == Mode::CommentEditor {
        let [thread, comment] =
            Layout::vertical([Constraint::Min(1), Constraint::Percentage(33)]).areas(area);
        draw_comment_section(f, app, t, comment);
        thread
    } else {
        area
    };

    if let Some(stub) = app.selected_stub() {
        draw_stub(f, app, t, area, stub);
        return;
    }
    // A repo header with CI behind it is the repo workflows view (#266).
    if let Some(repo) = app.repo_view_repo() {
        super::repo_runs::draw_repo_runs(f, app, t, area, repo);
        return;
    }
    // A project's pull request (#289): its header and its runs.
    if let Some(pr) = app.selected_project_pr() {
        super::project_pr::draw_project_pr(f, app, t, area, pr);
        return;
    }
    let Some(issue) = app.selected_issue() else {
        // Live follow landed on a repo header (or an empty list).
        let block = Block::default()
            .borders(Borders::ALL)
            .border_style(pane_border(app, t, Focus::Detail))
            .title(" issue ");
        f.render_widget(
            Paragraph::new(Line::styled(
                "no issue selected",
                Style::default().fg(t.dim),
            ))
            .block(block),
            area,
        );
        return;
    };

    let focused = app.focus == Focus::Detail;
    let regions = layout::detail_regions(area);

    let runs = app.runs_showing();
    match regions.comments {
        Some(lower) => {
            draw_detail_body(f, app, t, issue, regions.body, focused);
            if runs {
                draw_detail_runs(f, app, t, lower, focused);
            } else {
                draw_detail_comments(f, app, t, lower, focused);
            }
        }
        // Too short for two regions: the tab asked for keeps the screen.
        None if runs => draw_detail_runs(f, app, t, regions.body, focused),
        None => draw_detail_body(f, app, t, issue, regions.body, focused),
    }
}

/// The fixed top region: issue metadata + the description body, scrolled by
/// `body_scroll`, with a scrollbar when the content overflows.
pub(super) fn draw_detail_body(
    f: &mut Frame,
    app: &App,
    t: &Theme,
    issue: &Issue,
    area: Rect,
    focused: bool,
) {
    let runs = app.runs_showing();
    let selected = Highlight::of(app.detail.sel == DetailSel::Body && !runs, focused);
    let title = if runs {
        " issue (↑↓ move · ←→ fold · Tab next · o open · r refresh · R comments) "
    } else {
        " issue (↑↓ move · ←→ fold · Tab comment · e edit · P PR · Esc close) "
    };
    let block = Block::default()
        .borders(Borders::ALL)
        .border_style(pane_border(app, t, Focus::Detail))
        .title(title);
    let inner_w = area.width.saturating_sub(2);
    let inner_h = area.height.saturating_sub(2);

    let (lines, links) = body_lines_links(
        issue,
        app.selected_readiness(),
        app.selected_project_line().as_deref(),
        app.sub_bar(issue).as_ref(),
        selected,
        inner_w as usize,
        t,
    );
    let (wrapped, rects) = linkmap::wrap(&lines, &links, inner_w as usize);
    let content_h = u16::try_from(wrapped.len()).unwrap_or(u16::MAX);
    let max_scroll = content_h.saturating_sub(inner_h);
    let scroll = app.detail.body_scroll.min(max_scroll);

    f.render_widget(
        Paragraph::new(wrapped).block(block).scroll((scroll, 0)),
        area,
    );
    render_region_scrollbar(f, t, area, content_h, inner_h, scroll);
    apply_hyperlinks(f.buffer_mut(), inner_area(area), &rects, scroll);
}

/// The bottom region: the stacked comment cards, scrolled by `comments_scroll`,
/// with a scrollbar reflecting position within the whole thread (#217).
pub(super) fn draw_detail_comments(f: &mut Frame, app: &App, t: &Theme, area: Rect, focused: bool) {
    let block = Block::default()
        .borders(Borders::ALL)
        .border_style(pane_border(app, t, Focus::Detail))
        .title(tab_title(app, t));
    let inner_w = area.width.saturating_sub(2);
    let inner_h = area.height.saturating_sub(2);

    let selected = match app.detail.sel {
        DetailSel::Comment(i) => Some(i),
        DetailSel::Body => None,
    };

    let comments = match &app.detail.comments {
        None => {
            f.render_widget(
                Paragraph::new(Line::styled(
                    "loading comments…",
                    Style::default().fg(t.dim),
                ))
                .block(block),
                area,
            );
            return;
        }
        Some(c) if c.is_empty() => {
            f.render_widget(
                Paragraph::new(Line::styled("no comments", Style::default().fg(t.dim)))
                    .block(block),
                area,
            );
            return;
        }
        Some(c) => c,
    };

    let card_width = inner_w as usize;
    let mut lines: Vec<Line> = Vec::new();
    let mut links: Vec<LinkSpan> = Vec::new();
    for (i, c) in comments.iter().enumerate() {
        let (card, card_links) = comment_card_lines_links(
            c,
            Highlight::of(selected == Some(i), focused),
            app.is_comment_folded(c),
            card_width,
            t,
        );
        let base = lines.len();
        for mut l in card_links {
            l.line += base;
            links.push(l);
        }
        lines.extend(card);
    }
    let (wrapped, rects) = linkmap::wrap(&lines, &links, inner_w as usize);
    let total = u16::try_from(wrapped.len()).unwrap_or(u16::MAX);

    // Clamped here too so a terminal resized since the last key still draws
    // a full viewport; the scrollbar is position in the whole thread (#217,
    // ADR 0006 — #59's per-comment scrollbar is gone with its clamp).
    let scroll = app
        .detail
        .comments_scroll
        .min(total.saturating_sub(inner_h));
    f.render_widget(
        Paragraph::new(wrapped).block(block).scroll((scroll, 0)),
        area,
    );
    render_region_scrollbar(f, t, area, total, inner_h, scroll);
    apply_hyperlinks(f.buffer_mut(), inner_area(area), &rects, scroll);
}

/// How a selectable item (the body's title, a comment's header) is drawn: not
/// selected, selected in the focused pane, or selected in the unfocused one —
/// dimmed, so the selection is still visible but the eye goes to focus (#217).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(super) enum Highlight {
    None,
    Focused,
    Unfocused,
}

impl Highlight {
    pub(super) fn of(selected: bool, focused: bool) -> Self {
        match (selected, focused) {
            (false, _) => Highlight::None,
            (true, true) => Highlight::Focused,
            (true, false) => Highlight::Unfocused,
        }
    }
}

impl From<bool> for Highlight {
    fn from(selected: bool) -> Self {
        Highlight::of(selected, true)
    }
}

/// The issue metadata + description lines, without link positions.
pub(super) fn body_lines(
    issue: &Issue,
    readiness: Option<&Readiness>,
    project: Option<&str>,
    sub_bar: Option<&SubBar>,
    selected: impl Into<Highlight>,
    width: usize,
    t: &Theme,
) -> Vec<Line<'static>> {
    body_lines_links(issue, readiness, project, sub_bar, selected, width, t).0
}

/// [`body_lines`] plus the URL positions in the description, with each link's
/// line index offset past the metadata header so it points into the returned
/// `Vec<Line>`.
pub(super) fn body_lines_links(
    issue: &Issue,
    readiness: Option<&Readiness>,
    project: Option<&str>,
    sub_bar: Option<&SubBar>,
    selected: impl Into<Highlight>,
    width: usize,
    t: &Theme,
) -> (Vec<Line<'static>>, Vec<LinkSpan>) {
    let mut title_style = title_style(issue, t).add_modifier(Modifier::BOLD);
    match selected.into() {
        Highlight::None => {}
        Highlight::Focused => {
            title_style = title_style.fg(t.accent).add_modifier(Modifier::REVERSED);
        }
        Highlight::Unfocused => title_style = title_style.bg(t.selected_bg_unfocused),
    }
    let mut lines: Vec<Line> = vec![
        Line::from(vec![
            Span::styled(format!("#{} ", issue.number), Style::default().fg(t.dim)),
            Span::styled(issue.title.clone(), title_style),
        ]),
        Line::from(vec![
            Span::styled(format!("{} ", issue.state), state_style(issue, t)),
            Span::styled(
                format!(
                    "by {} · created {} · updated {}{}",
                    issue.author,
                    crate::localtime::fmt_date(issue.created_at),
                    crate::localtime::fmt_date(issue.updated_at),
                    issue
                        .closed_at
                        .map(|c| format!(" · closed {}", crate::localtime::fmt_date(c)))
                        .unwrap_or_default(),
                ),
                Style::default().fg(t.dim),
            ),
        ]),
        Line::from(Span::styled(
            format!(
                "assignees: {}   labels: {}",
                if issue.assignees.is_empty() {
                    "—".to_string()
                } else {
                    issue.assignees.join(", ")
                },
                if issue.labels.is_empty() {
                    "—".to_string()
                } else {
                    issue
                        .labels
                        .iter()
                        .map(|l| l.name.clone())
                        .collect::<Vec<_>>()
                        .join(", ")
                },
            ),
            Style::default().fg(t.assignee),
        )),
    ];
    // Sub-issue and relation summary (#234), only when there is one. It is
    // built here, so `body_content_height` (which measures these same lines)
    // counts it and the scroll clamp stays in step with what is drawn.
    if let Some(summary) = relations_summary(issue) {
        lines.push(Line::from(Span::styled(
            summary,
            Style::default().fg(t.dim),
        )));
    }
    // The project line (#286), only while a project filter is on, so the pane
    // is otherwise unchanged. Counted by `body_content_height` like the rest.
    if let Some(p) = project {
        lines.push(Line::from(Span::styled(
            p.to_string(),
            Style::default().fg(t.accent),
        )));
    }
    // Ticket readiness (#160), when a judgement has landed. Absent renders no
    // line at all, so with the feature off the pane is identical to before —
    // geometry included, which `body_content_height` depends on.
    if let Some(r) = readiness {
        let verdict = r.verdict();
        lines.push(Line::from(Span::styled(
            format!("readiness: {}", verdict.line()),
            Style::default().fg(verdict_colour(&verdict, t)),
        )));
    }
    // The sub-issue completion bar (#311): one row, counted by
    // `body_content_height` like the lines above it.
    if let Some(bar) = sub_bar {
        lines.push(sub_bar::line(bar, width, t));
    }
    lines.push(Line::default());
    let base = lines.len();
    let (md_lines, md_links) = markdown::render_with_links(&issue.body, width, t);
    let links = md_links
        .into_iter()
        .map(|mut l| {
            l.line += base;
            l
        })
        .collect();
    lines.extend(md_lines);
    (lines, links)
}

/// The detail pane's one-line summary of how an issue is linked (#234): its
/// parent and its blocked-by / blocking / related counts (sub-issue progress is
/// the completion bar's, #311). Each part only when present; `None` when there are none, so an
/// unlinked issue's pane is exactly as before. Full lists are a follow-up.
pub(super) fn relations_summary(issue: &Issue) -> Option<String> {
    let mut parts = Vec::new();
    if let Some(parent) = issue.ancestors.first() {
        // `#227` in the same repo, `other-repo#227` elsewhere: judged from the
        // URLs, since an issue does not carry its own repo name.
        let dir = |url: &str| url.rsplit_once('/').map(|(d, _)| d.to_string());
        let same_repo = !issue.url.is_empty() && dir(&issue.url) == dir(&parent.url);
        let reference = if same_repo {
            format!("#{}", parent.number)
        } else {
            format!("{}#{}", parent.repo, parent.number)
        };
        parts.push(format!("parent: {reference} {}", parent.title));
    }
    if let Some(r) = issue.relations {
        for (n, what) in [
            (r.blocked_by, "blocked by"),
            (r.blocking, "blocking"),
            (r.related, "related"),
        ] {
            if n > 0 {
                parts.push(format!("{what} {n}"));
            }
        }
    }
    (!parts.is_empty()).then(|| parts.join(" · "))
}

/// The pane for a stub (#234): an ancestor known only from a descendant, so
/// there is no body or thread to show. Read-only; `o` opens it.
fn draw_stub(f: &mut Frame, app: &App, t: &Theme, area: Rect, stub: &IssueStub) {
    let block = Block::default()
        .borders(Borders::ALL)
        .border_style(pane_border(app, t, Focus::Detail))
        .title(" issue (not loaded) ");
    let home = if stub.owner.is_empty() || stub.owner.eq_ignore_ascii_case(&app.org) {
        stub.repo.clone()
    } else {
        format!("{}/{}", stub.owner, stub.repo)
    };
    let lines = vec![
        Line::from(vec![
            Span::styled(format!("#{} ", stub.number), Style::default().fg(t.dim)),
            Span::styled(
                stub.title.clone(),
                Style::default().add_modifier(Modifier::BOLD),
            ),
        ]),
        Line::from(Span::styled(
            format!("{} · {home}", stub.state),
            Style::default().fg(t.dim),
        )),
        Line::default(),
        Line::from(Span::styled(
            "Not loaded: shown because an issue in the list is its sub-issue. \
             It is read-only here; o opens it in the browser.",
            Style::default().fg(t.dim),
        )),
    ];
    f.render_widget(
        Paragraph::new(lines)
            .wrap(ratatui::widgets::Wrap { trim: false })
            .block(block),
        area,
    );
}

/// One comment card: an author·timestamp header rule, the rendered body, a
/// bottom rule, and a trailing blank separator. Highlighted (accent/reversed)
/// when it is the selected card. Shared by the renderer and `comment_height`.
pub(super) fn comment_card_lines(
    c: &Comment,
    selected: impl Into<Highlight>,
    folded: bool,
    card_width: usize,
    t: &Theme,
) -> Vec<Line<'static>> {
    comment_card_lines_links(c, selected, folded, card_width, t).0
}

/// [`comment_card_lines`] plus the URL positions in the comment body, with each
/// link's line index offset past the header rule.
///
/// A folded card (#210) is the header rule alone, marked `▸` and carrying the
/// number of rows unfolding would reveal; an open card is marked `▾`. Folding
/// drops the footer rule and trailing blank too, so a folded thread reads as a
/// compact list of headers.
pub(super) fn comment_card_lines_links(
    c: &Comment,
    selected: impl Into<Highlight>,
    folded: bool,
    card_width: usize,
    t: &Theme,
) -> (Vec<Line<'static>>, Vec<LinkSpan>) {
    let marker = if folded { '▸' } else { '▾' };
    let mut header = format!(
        "── {marker} {} · {} ",
        c.author,
        crate::localtime::fmt_datetime(c.created_at)
    );
    let mut header_style = Style::default().fg(t.accent).add_modifier(Modifier::BOLD);
    let mut rule_style = Style::default().fg(t.dim);
    match selected.into() {
        Highlight::None => {}
        Highlight::Focused => {
            header_style = header_style.add_modifier(Modifier::REVERSED);
            rule_style = Style::default().fg(t.accent);
        }
        Highlight::Unfocused => header_style = header_style.bg(t.selected_bg_unfocused),
    }
    let (md_lines, md_links) = markdown::render_with_links(&c.body, card_width, t);
    if folded {
        let hidden = linkmap::wrapped_height(&md_lines, card_width);
        let noun = if hidden == 1 { "line" } else { "lines" };
        header.push_str(&format!("({hidden} {noun}) "));
        return (
            vec![rule_line(&header, card_width, header_style)],
            Vec::new(),
        );
    }
    let mut lines = vec![rule_line(&header, card_width, header_style)];
    let base = lines.len();
    let links = md_links
        .into_iter()
        .map(|mut l| {
            l.line += base;
            l
        })
        .collect();
    lines.extend(md_lines);
    lines.push(rule_line("", card_width, rule_style));
    lines.push(Line::default());
    (lines, links)
}

/// Wrapped (visual) height of the body region's content at inner width
/// `width`, measured with the same wrapper the region renders with so the
/// scroll clamps match the drawn rows.
/// Colour for a verdict: a veto reads as a warning, a thin or undecided ticket
/// as dim, and a ready one takes no emphasis at all — the badge is advice, and
/// "ready" is the unremarkable case.
fn verdict_colour(verdict: &Verdict, t: &Theme) -> Color {
    match verdict {
        // A possible blocker or duplicate prompts the same action as a confirmed
        // one — go and read the thread — so it takes the same colour. The text
        // carries the certainty; the colour carries "needs your eyes" (#175).
        Verdict::Blocked
        | Verdict::AlreadyCovered
        | Verdict::NotActionable
        | Verdict::MaybeBlocked
        | Verdict::MaybeDuplicate => t.warning,
        Verdict::Unclear(_) | Verdict::Thin(_) => t.dim,
        Verdict::Ready => t.assignee,
    }
}

/// Wrapped height of the body region's content.
///
/// Takes the same `readiness` the renderer does: `detail_scroll` clamps against
/// this, so a line drawn but not counted here would let the body scroll past its
/// own end (CLAUDE.md: "both `ui::draw` and `event.rs`'s scroll clamps call
/// these so the renderer and key handler can't drift").
pub fn body_content_height(
    issue: &Issue,
    readiness: Option<&Readiness>,
    project: Option<&str>,
    sub_bar: Option<&SubBar>,
    width: u16,
) -> u16 {
    paragraph_height(
        &body_lines(
            issue,
            readiness,
            project,
            sub_bar,
            false,
            width as usize,
            &Theme::default(),
        ),
        width,
    )
}

/// Wrapped height of one comment card (header rule + body + footer + blank) at
/// inner width `width`.
/// A folded card (#210) is its header row alone.
pub fn comment_height(c: &Comment, width: u16, folded: bool) -> u16 {
    paragraph_height(
        &comment_card_lines(c, false, folded, width as usize, &Theme::default()),
        width,
    )
}

/// Visual-row offset of comment `i`'s top within the stacked comments
/// paragraph: the summed heights of the comments before it. `folded` holds the
/// ids of folded comments, which are one row tall. The key handlers get the
/// same answer from `DetailGeometry::comment_top`; this stays for the tests.
#[cfg(test)]
pub fn comment_offset(
    comments: &[Comment],
    i: usize,
    width: u16,
    folded: &std::collections::HashSet<String>,
) -> u16 {
    comments
        .iter()
        .take(i)
        .map(|c| comment_height(c, width, folded.contains(&c.id)))
        .fold(0u16, |acc, h| acc.saturating_add(h))
}

/// A horizontal card rule: `prefix` followed by box-drawing dashes filling out
/// to `width`, all in `style`. Used for the comment cards' header and footer.
pub(super) fn rule_line(prefix: &str, width: usize, style: Style) -> Line<'static> {
    let fill = width.saturating_sub(prefix.chars().count());
    Span::styled(format!("{prefix}{}", "─".repeat(fill)), style).into()
}

#[cfg(test)]
mod tests {
    /// `body_content_height` with no readiness badge — what every test here
    /// predates, and what the pane renders with the feature off.
    fn body_content_height_t(issue: &Issue, width: u16) -> u16 {
        super::body_content_height(issue, None, None, None, width)
    }

    /// `body_lines` with no readiness badge.
    fn body_lines_t(issue: &Issue, selected: bool, width: usize, t: &Theme) -> Vec<Line<'static>> {
        super::body_lines(issue, None, None, None, selected, width, t)
    }

    use super::super::draw;
    use super::super::testutil::*;
    use super::*;
    use crate::tui::app::DetailSel;
    use crate::tui::harness::HarnessRegistry;

    #[test]
    fn body_content_height_counts_metadata_and_body() {
        // 4 metadata lines (title, state, assignees, blank) + 0 body lines.
        let empty = issue(vec![]);
        assert_eq!(body_content_height_t(&empty, 80), 4);
        // + three body lines, none wide enough to wrap at width 80.
        let mut three = issue(vec![]);
        three.body = "line one\nline two\nline three".into();
        assert_eq!(body_content_height_t(&three, 80), 7);
    }

    fn parent_stub(number: u64, repo: &str) -> crate::provider::types::IssueStub {
        crate::provider::types::IssueStub {
            id: format!("I_{number}"),
            number,
            title: "Refactor".into(),
            state: crate::provider::types::IssueState::Open,
            url: format!("https://github.com/org/{repo}/issues/{number}"),
            repo: repo.into(),
            owner: "org".into(),
        }
    }

    /// #234: an issue with no links has no summary line, so its pane and its
    /// height are exactly as before.
    #[test]
    fn an_unlinked_issue_has_no_relations_line() {
        assert_eq!(relations_summary(&issue(vec![])), None);
    }

    #[test]
    fn the_relations_line_names_each_link_that_is_present() {
        use crate::provider::types::{Relations, SubIssueProgress};
        let mut i = issue(vec![]);
        i.url = "https://github.com/org/r/issues/229".into();
        i.ancestors = vec![parent_stub(227, "r")];
        assert_eq!(
            relations_summary(&i).as_deref(),
            Some("parent: #227 Refactor"),
            "a parent in the same repo needs no repo name"
        );
        i.ancestors = vec![parent_stub(12, "api")];
        i.sub_issues = Some(SubIssueProgress {
            completed: 2,
            total: 5,
        });
        i.relations = Some(Relations {
            blocked_by: 1,
            blocking: 0,
            related: 3,
        });
        assert_eq!(
            relations_summary(&i).as_deref(),
            Some("parent: api#12 Refactor · blocked by 1 · related 3"),
            "zero counts are left out, and the bar shows sub-issue progress"
        );
    }

    #[test]
    fn the_relations_line_is_counted_in_the_body_height() {
        let plain = issue(vec![]);
        let mut linked = issue(vec![]);
        linked.ancestors = vec![parent_stub(227, "r")];
        assert_eq!(
            body_content_height_t(&linked, 80),
            body_content_height_t(&plain, 80) + 1
        );
    }

    fn two_of_three() -> SubBar {
        use crate::tui::app::{ProgressKind, Segment};
        let seg = |kind| Segment {
            kind,
            colour: String::new(),
        };
        SubBar {
            completed: 2,
            total: 3,
            segments: vec![
                seg(ProgressKind::Closed),
                seg(ProgressKind::Closed),
                seg(ProgressKind::NoStatus),
            ],
        }
    }

    fn row_texts(lines: &[Line]) -> Vec<String> {
        lines
            .iter()
            .map(|l| l.spans.iter().map(|s| s.content.as_ref()).collect())
            .collect()
    }

    /// #311: the bar sits under the readiness line, or where that would be.
    #[test]
    fn the_sub_issue_bar_follows_the_readiness_line() {
        let t = Theme::default();
        let bar = two_of_three();
        let with = |readiness: Option<&Readiness>| {
            row_texts(&super::body_lines(
                &issue(vec![]),
                readiness,
                None,
                Some(&bar),
                false,
                80,
                &t,
            ))
        };
        let ready = Readiness {
            specifics: 0.9,
            criteria: 0.9,
            actionable: 0.9,
            blocked: 0.1,
            duplicate: 0.1,
        };
        let rows = with(Some(&ready));
        assert!(rows[3].starts_with("readiness:"), "{rows:?}");
        assert!(rows[4].ends_with(" 2/3"), "{rows:?}");
        assert_eq!(rows[5], "", "{rows:?}");
        let rows = with(None);
        assert!(rows[3].ends_with(" 2/3"), "{rows:?}");
        assert_eq!(rows[4], "", "{rows:?}");
    }

    #[test]
    fn the_sub_issue_bar_is_counted_in_the_body_height() {
        let plain = issue(vec![]);
        let bar = two_of_three();
        for width in [20, 80] {
            assert_eq!(
                super::body_content_height(&plain, None, None, Some(&bar), width),
                body_content_height_t(&plain, width) + 1,
                "width {width}"
            );
        }
    }

    /// #311: an open parent's pane draws the bar from what is loaded, and the
    /// links line no longer repeats the count.
    #[test]
    fn a_parents_pane_draws_the_bar_and_keeps_its_other_links() {
        use crate::provider::types::{Relations, RepoIssues, SubIssueProgress};
        let mut app = test_app();
        let mut parent = issue(vec![]);
        parent.sub_issues = Some(SubIssueProgress {
            completed: 1,
            total: 7,
        });
        parent.relations = Some(Relations {
            blocked_by: 1,
            blocking: 0,
            related: 0,
        });
        app.set_data(vec![RepoIssues {
            repo: "r".into(),
            repo_url: "u".into(),
            issues: vec![parent],
        }]);
        app.selected = 1;
        app.detail.open = true;
        let buf = render_app(&app, 160, 30);
        let text: String = (0..buf.area.height)
            .flat_map(|y| (0..buf.area.width).map(move |x| (x, y)))
            .map(|(x, y)| buf[(x, y)].symbol().to_string())
            .collect();
        assert!(text.contains("█▉"), "{text}");
        assert!(text.contains(" 1/7"), "{text}");
        assert!(text.contains("blocked by 1"), "{text}");
        assert!(!text.contains("sub-issues:"), "{text}");
    }

    /// #234: a selected stub gets its own read-only pane, not "no issue".
    #[test]
    fn a_stub_shows_a_read_only_pane() {
        use crate::provider::types::RepoIssues;
        let mut app = test_app();
        let mut child = issue(vec![]);
        child.ancestors = vec![parent_stub(1, "r")];
        app.set_data(vec![RepoIssues {
            repo: "r".into(),
            repo_url: "u".into(),
            issues: vec![child],
        }]);
        app.selected = 1; // 0 = header, 1 = the stub
        app.detail.open = true;
        let buf = render_app(&app, 120, 30);
        let text: String = (0..buf.area.height)
            .flat_map(|y| (0..buf.area.width).map(move |x| (x, y)))
            .map(|(x, y)| buf[(x, y)].symbol().to_string())
            .collect();
        assert!(text.contains("issue (not loaded)"), "{text}");
        assert!(text.contains("#1 Refactor"), "{text}");
        assert!(!text.contains("no issue selected"));
    }

    #[test]
    fn comment_height_counts_header_body_footer_blank() {
        // header rule + 1 body line + footer rule + trailing blank.
        assert_eq!(comment_height(&test_comment("one line"), 80, false), 4);
        // header + 3 body + footer + blank.
        assert_eq!(comment_height(&test_comment("a\nb\nc"), 80, false), 6);
    }

    #[test]
    fn folded_comment_is_one_header_row_with_hidden_line_count() {
        let c = test_comment("a\nb\nc");
        assert_eq!(comment_height(&c, 80, true), 1);
        let t = Theme::default();
        let folded = comment_card_lines(&c, false, true, 80, &t);
        assert_eq!(folded.len(), 1);
        let text: String = folded[0].iter().map(|s| s.content.as_ref()).collect();
        assert!(text.starts_with("── ▸ octocat"), "got: {text}");
        assert!(text.contains("(3 lines)"), "got: {text}");
        // Singular for one row, and an open card is marked ▾ instead.
        let one = comment_card_lines(&test_comment("x"), false, true, 80, &t);
        let one: String = one[0].iter().map(|s| s.content.as_ref()).collect();
        assert!(one.contains("(1 line)"), "got: {one}");
        let open = comment_card_lines(&c, false, false, 80, &t);
        let open: String = open[0].iter().map(|s| s.content.as_ref()).collect();
        assert!(open.starts_with("── ▾ octocat"), "got: {open}");
    }

    #[test]
    fn folded_hidden_count_uses_wrapped_rows() {
        let long = "word ".repeat(60);
        let c = test_comment(&long);
        let rows = comment_height(&c, 40, false) - 3; // minus header, footer, blank
        let folded = comment_card_lines(&c, false, true, 40, &Theme::default());
        let text: String = folded[0].iter().map(|s| s.content.as_ref()).collect();
        assert!(text.contains(&format!("({rows} lines)")), "got: {text}");
    }

    /// A table breaks the renderer's one-line-per-source-line property, so the
    /// only thing keeping the scroll clamps honest is that the measurement and
    /// the draw render through the same function at the same width.
    #[test]
    fn table_measured_height_matches_the_rendered_rows() {
        let body =
            "| Repo | Notes |\n|------|-------|\n| homelabia | needs a regression test today |";
        let mut with_table = issue(vec![]);
        with_table.body = body.into();

        for width in [30u16, 46, 80] {
            let lines = body_lines_t(&with_table, false, width as usize, &Theme::default());
            let drawn = linkmap::wrap(&lines, &[], width as usize).0.len();
            assert_eq!(
                body_content_height_t(&with_table, width) as usize,
                drawn,
                "at width {width}"
            );
        }
    }

    /// A fence also breaks the one-line-per-source-line property (delimiters
    /// dropped, content hard-broken), so it needs the same measured-vs-drawn
    /// agreement check as the table above — including a width narrow enough to
    /// force the fence renderer's own hard-break.
    #[test]
    fn fence_measured_height_matches_the_rendered_rows() {
        // Second body: syntax highlighting (#122) splits a row into several
        // spans and carries block-comment state across lines, so re-pin that
        // it still changes no row *counts*.
        let bodies = [
            "```rust\nfn very_long_function_name_that_will_need_to_wrap(a, b, c) {}\n```",
            "```rust\n/* a block comment\n   spanning three lines\n*/\nlet s = \"a string long enough to be broken across rows\";\n```",
        ];
        for body in bodies {
            let mut with_fence = issue(vec![]);
            with_fence.body = body.into();

            for width in [20u16, 46, 80] {
                let lines = body_lines_t(&with_fence, false, width as usize, &Theme::default());
                let drawn = linkmap::wrap(&lines, &[], width as usize).0.len();
                assert_eq!(
                    body_content_height_t(&with_fence, width) as usize,
                    drawn,
                    "at width {width} for {body:?}"
                );
            }
        }
    }

    /// Guards the test above against passing trivially: a renderer that left the
    /// table as raw pipes would also wrap, so pin the height the *table* layout
    /// produces (4 metadata + header + rule + a body row wrapped over 3 rows).
    #[test]
    fn table_body_expands_to_its_laid_out_row_count() {
        let body =
            "| Repo | Notes |\n|------|-------|\n| homelabia | needs a regression test today |";
        let mut with_table = issue(vec![]);
        with_table.body = body.into();
        // Measured against an empty body so the metadata header's own wrapping
        // at this width cancels out: the table contributes a header row, a rule,
        // and a body row laid out over three rows. Left as raw pipes it would
        // contribute four.
        let baseline = body_content_height_t(&issue(vec![]), 30);
        assert_eq!(body_content_height_t(&with_table, 30), baseline + 5);

        let lines = body_lines_t(&with_table, false, 30, &Theme::default());
        let rendered: Vec<String> = lines
            .iter()
            .map(|l| l.spans.iter().map(|s| s.content.as_ref()).collect())
            .collect();
        assert!(
            rendered.iter().any(|l: &String| l.contains('┼')),
            "expected a table rule, got {rendered:?}"
        );
    }

    #[test]
    fn comment_height_accounts_for_wrapping() {
        // A body line far wider than the pane wraps into multiple visual rows,
        // so the measured height exceeds the naive source-line count.
        let long = "x".repeat(200);
        let h = comment_height(&test_comment(&long), 40, false);
        assert!(h > 4, "expected wrapped height > 4, got {h}");
    }

    #[test]
    fn comment_offset_sums_preceding_card_heights() {
        let none = std::collections::HashSet::new();
        let comments = vec![test_comment("a\nb\nc"), test_comment("only one")];
        assert_eq!(comment_offset(&comments, 0, 80, &none), 0);
        // First card is header + 3 body + footer + blank = 6 rows.
        assert_eq!(comment_offset(&comments, 1, 80, &none), 6);
    }

    #[test]
    fn comment_offset_counts_a_folded_card_as_one_row() {
        let mut comments = vec![test_comment("a\nb\nc"), test_comment("only one")];
        comments[0].id = "first".into();
        let folded: std::collections::HashSet<String> = ["first".to_string()].into();
        assert_eq!(comment_offset(&comments, 1, 80, &folded), 1);
        // The whole thread: 1 folded row + the open card's 4.
        assert_eq!(comment_offset(&comments, 2, 80, &folded), 5);
    }

    #[test]
    fn folded_comment_renders_marker_and_hides_its_body() {
        use crate::tui::app::DetailSel;
        let mut app = detail_app_with_comments();
        app.detail.sel = DetailSel::Comment(0);
        let open = render_detail_string(&app);
        assert!(open.contains("▾ octocat"), "open marker missing");
        assert!(open.contains("Comment line 1 "), "open body missing");
        assert!(app.toggle_selected_comment_fold());
        let folded = render_detail_string(&app);
        assert!(folded.contains("▸ octocat"), "folded marker missing");
        assert!(folded.contains("(15 lines)"), "hidden count missing");
        assert!(!folded.contains("Comment line 1 "), "body should be hidden");
        // The next card is untouched.
        assert!(folded.contains("Second comment, short."));
    }

    /// A detail-pane app with a long body and one long + two short comments,
    /// rendered into a `TestBackend` so the two-region layout can be asserted.
    fn detail_app_with_comments_at(sel: DetailSel) -> App {
        use crate::provider::types::RepoIssues;

        let mut i = issue(vec![]);
        i.number = 42;
        i.title = "Redesign the detail pane".into();
        i.body = (1..=20)
            .map(|n| format!("Body line {n} with enough words to possibly wrap in a narrow pane."))
            .collect::<Vec<_>>()
            .join("\n");
        let mut app = App::new(
            "org".into(),
            None,
            false,
            false,
            "{owner}/{repo}#{number}".into(),
        );
        app.state_filter = crate::tui::app::StateFilter::All;
        app.set_data(vec![RepoIssues {
            repo: "r".into(),
            repo_url: "u".into(),
            issues: vec![i],
        }]);
        app.selected = 1;
        app.open_detail();
        let mut comments = vec![
            test_comment(
                &(1..=15)
                    .map(|n| format!("Comment line {n} long enough to scroll within one card."))
                    .collect::<Vec<_>>()
                    .join("\n"),
            ),
            test_comment("Second comment, short."),
            test_comment("Third comment."),
        ];
        for (n, c) in comments.iter_mut().enumerate() {
            c.id = format!("c{n}");
        }
        app.detail.comments = Some(comments);
        app.detail.sel = sel;
        if let DetailSel::Comment(idx) = sel {
            let w = layout::detail_inner_width(100);
            app.detail.comments_scroll = comment_offset(
                app.detail.comments.as_ref().unwrap(),
                idx,
                w,
                &app.folded_comments,
            );
        }
        app
    }

    fn detail_render_string(sel: DetailSel) -> String {
        render_detail_string(&detail_app_with_comments_at(sel))
    }

    fn detail_app_with_comments() -> App {
        detail_app_with_comments_at(DetailSel::Body)
    }

    fn render_detail_string(app: &App) -> String {
        use ratatui::Terminal;
        use ratatui::backend::TestBackend;

        let backend = TestBackend::new(100, 32);
        let mut terminal = Terminal::new(backend).unwrap();
        terminal
            .draw(|f| draw(f, app, &Theme::default(), &HarnessRegistry::default()))
            .unwrap();
        terminal
            .backend()
            .buffer()
            .content()
            .iter()
            .map(|c| c.symbol())
            .collect()
    }

    #[test]
    fn detail_pane_shows_two_regions_body_and_comments() {
        let out = detail_render_string(DetailSel::Comment(0));
        // Both region blocks are titled and present.
        assert!(out.contains("issue (↑↓ move"), "body title missing");
        assert!(out.contains(" comments "), "comments title missing");
        // The pinned body metadata and description render in the top region.
        assert!(out.contains("#42"), "issue number missing");
        assert!(out.contains("Body line 1"), "body text missing");
        // The selected comment's header rule renders in the bottom region.
        assert!(out.contains("── ▾ octocat"), "comment header missing");
    }

    #[test]
    fn detail_pane_draws_scrollbars_when_content_overflows() {
        // Long body + long selected comment both overflow their regions, so a
        // scrollbar thumb (█) is drawn for each.
        let out = detail_render_string(DetailSel::Comment(0));
        assert!(out.contains('█'), "expected scrollbar thumbs to be drawn");
    }

    /// Render `app` into a 100×32 buffer.
    fn render_buffer(app: &App) -> ratatui::buffer::Buffer {
        use ratatui::Terminal;
        use ratatui::backend::TestBackend;

        let mut terminal = Terminal::new(TestBackend::new(100, 32)).unwrap();
        terminal
            .draw(|f| draw(f, app, &Theme::default(), &HarnessRegistry::default()))
            .unwrap();
        terminal.backend().buffer().clone()
    }

    /// Rows of the comments region's scrollbar thumb (the right border column).
    fn comments_thumb_rows(app: &App) -> Vec<u16> {
        let buf = render_buffer(app);
        let frame = layout::frame(Rect::new(0, 0, 100, 32));
        let detail = layout::panes(frame.main, true).detail.unwrap();
        let comments = layout::detail_regions(detail).comments.unwrap();
        let x = comments.right() - 1;
        (comments.y + 1..comments.bottom() - 1)
            .filter(|&y| buf[(x, y)].symbol() == "█")
            .collect()
    }

    #[test]
    fn comments_scrollbar_shows_position_in_the_whole_thread() {
        let frame = layout::frame(Rect::new(0, 0, 100, 32));
        let detail = layout::panes(frame.main, true).detail.unwrap();
        let comments = layout::detail_regions(detail).comments.unwrap();
        let (first, last) = (comments.y + 1, comments.bottom() - 2);

        // Comment 1 selected with its header at the top of the viewport. The
        // old per-comment bar (#59) sat at the top here; the thread bar is
        // well down, since the long comment 0 is scrolled past.
        let app = detail_app_with_comments_at(DetailSel::Comment(1));
        assert!(app.detail.comments_scroll > 0);
        let rows = comments_thumb_rows(&app);
        assert!(!rows.is_empty(), "thread overflows: thumb drawn");
        assert!(rows[0] > first, "thumb {rows:?} should not be at the top");

        // A stale offset past the end (a since-shrunk terminal) is clamped:
        // it draws exactly as the last full viewport does.
        let mut app = detail_app_with_comments_at(DetailSel::Comment(2));
        let w = layout::inner_width(detail);
        let total: u16 = app
            .detail
            .comments
            .as_ref()
            .unwrap()
            .iter()
            .map(|c| comment_height(c, w, false))
            .sum();
        app.detail.comments_scroll = total - layout::inner_height(comments);
        let at_end = comments_thumb_rows(&app);
        assert!(*at_end.last().unwrap() <= last);
        app.detail.comments_scroll = u16::MAX;
        assert_eq!(comments_thumb_rows(&app), at_end);

        // Top of the thread: thumb at the top, whichever comment is selected.
        let mut app = detail_app_with_comments_at(DetailSel::Comment(2));
        app.detail.comments_scroll = 0;
        assert_eq!(comments_thumb_rows(&app)[0], first);
    }

    #[test]
    fn the_unfocused_panes_selection_is_dimmed() {
        let t = Theme::default();
        let mut app = detail_app_with_comments_at(DetailSel::Comment(0));
        let frame = layout::frame(Rect::new(0, 0, 100, 32));
        let panes = layout::panes(frame.main, true);
        let comments = layout::detail_regions(panes.detail.unwrap())
            .comments
            .unwrap();
        // The selected list row is row 1 (the issue, under its header).
        let list_cell = (panes.list.x + 1, panes.list.y + 2);
        // Comment 0's header is the comments viewport's first row.
        let header_cell = (comments.x + 1, comments.y + 1);

        app.focus = Focus::Detail;
        let buf = render_buffer(&app);
        assert_eq!(buf[list_cell].bg, t.selected_bg_unfocused, "tree dimmed");
        assert!(
            buf[header_cell].modifier.contains(Modifier::REVERSED),
            "focused comment header stays loud"
        );

        app.focus = Focus::List;
        let buf = render_buffer(&app);
        assert_eq!(buf[list_cell].bg, t.selected_bg, "focused tree loud");
        assert_eq!(
            buf[header_cell].bg, t.selected_bg_unfocused,
            "comment dimmed"
        );
        assert!(!buf[header_cell].modifier.contains(Modifier::REVERSED));
    }

    #[test]
    fn with_the_split_closed_the_list_selection_is_never_dimmed() {
        let mut app = detail_app_with_comments();
        app.close_detail();
        let buf = render_buffer(&app);
        assert_eq!(buf[(1, 2)].bg, Theme::default().selected_bg);
    }

    /// Render a detail pane whose body and first comment each hold a URL, then
    /// return every buffer cell symbol joined into one string (so the embedded
    /// OSC 8 escape sequences are visible).
    fn detail_hyperlink_symbols() -> String {
        use crate::provider::types::RepoIssues;
        use ratatui::Terminal;
        use ratatui::backend::TestBackend;

        let mut i = issue(vec![]);
        i.body = "Visit https://example.com for the docs.".into();
        let mut app = App::new(
            "org".into(),
            None,
            false,
            false,
            "{owner}/{repo}#{number}".into(),
        );
        app.state_filter = crate::tui::app::StateFilter::All;
        app.set_data(vec![RepoIssues {
            repo: "r".into(),
            repo_url: "u".into(),
            issues: vec![i],
        }]);
        app.selected = 1;
        app.open_detail();
        app.detail.comments = Some(vec![test_comment(
            "See [the site](https://comment.example.org)",
        )]);

        let backend = TestBackend::new(100, 32);
        let mut terminal = Terminal::new(backend).unwrap();
        terminal
            .draw(|f| draw(f, &app, &Theme::default(), &HarnessRegistry::default()))
            .unwrap();
        terminal
            .backend()
            .buffer()
            .content()
            .iter()
            .map(|c| c.symbol())
            .collect()
    }

    #[test]
    fn detail_urls_are_wrapped_in_osc8_hyperlinks() {
        let out = detail_hyperlink_symbols();
        // The body's bare URL is bracketed by an OSC 8 open (…;URL\e\\) and close.
        assert!(
            out.contains(";https://example.com\x1b\\"),
            "body URL not opened as a hyperlink"
        );
        // The markdown link's label is hyperlinked to its target URL.
        assert!(
            out.contains(";https://comment.example.org\x1b\\"),
            "comment link target not opened as a hyperlink"
        );
        // The closing sequence is present.
        assert!(out.contains("\x1b]8;;\x1b\\"), "no OSC 8 close sequence");
        // The visible URL text is preserved (the escapes only bracket it).
        assert!(out.contains("https://example.com"), "URL text was lost");
    }

    /// The drawn detail-pane geometry at several terminal sizes. Expected
    /// values are written out by hand rather than recomputed from the
    /// layout constants, so a change to those constants shows up here.
    #[test]
    fn golden_detail_pane_geometry() {
        // (cols, rows, expected pane x, expected body region height)
        //
        // Pane x: the list takes 40% of the full width, the detail pane the
        // rest. Body height: main area is rows - 2 (info + status lines),
        // split 45/55 with a 6-row floor on the body.
        for (cols, rows, want_x, want_body_h) in [
            (80u16, 24u16, 32u16, 9u16), // main 22 → body 45% = 9
            (100, 32, 40, 13),           // main 30 → body 45% = 13
            (200, 60, 80, 26),           // main 58 → body 45% = 26
        ] {
            let buf = render_app(&detail_app(), cols, rows);
            let pane_x = detail_pane_x(&buf);
            assert_eq!(pane_x, want_x, "detail pane x at {cols}x{rows}");

            let split_y = detail_region_split_y(&buf, pane_x);
            // Body region spans rows 0..=split_y, so its height is split_y + 1.
            assert_eq!(
                split_y + 1,
                want_body_h,
                "body region height at {cols}x{rows}"
            );

            // The comments region fills the rest of the main area.
            let main_h = rows - 2;
            assert_eq!(
                main_h - want_body_h,
                layout::detail_split(main_h).1,
                "comments region height at {cols}x{rows}"
            );
        }
    }

    /// The width the key handler wraps and clamps against must be the width
    /// actually drawn — `layout::detail_inner_width` is what
    /// `event::detail_metrics` feeds into every scroll clamp.
    #[test]
    fn golden_detail_pane_width_matches_drawn_pane() {
        for (cols, rows) in [(80u16, 24u16), (100, 32), (200, 60)] {
            let buf = render_app(&detail_app(), cols, rows);
            let pane_x = detail_pane_x(&buf);
            let drawn_inner = cols - pane_x - 2; // minus both border columns
            assert_eq!(
                layout::detail_inner_width(cols),
                drawn_inner,
                "detail_inner_width disagrees with the drawn pane at {cols}x{rows}"
            );
        }
    }
}

#[cfg(test)]
mod readiness_tests {
    use super::super::testutil::issue;
    use super::*;
    use crate::typesafe::readiness::{Readiness, Signal};

    fn ready() -> Readiness {
        Readiness {
            specifics: 0.95,
            criteria: 0.92,
            actionable: 0.98,
            blocked: 0.02,
            duplicate: 0.03,
        }
    }

    /// The renderer and the scroll clamp must measure the same thing, or the
    /// body scrolls past its own end. `body_content_height` therefore takes the
    /// readiness the renderer draws.
    #[test]
    fn the_project_line_is_counted_in_the_measured_height() {
        let issue = issue(vec![]);
        let without = body_content_height(&issue, None, None, None, 80);
        let line = "project: SRE Harness · status: Backlog";
        let with = body_content_height(&issue, None, Some(line), None, 80);
        assert_eq!(with, without + 1, "one line, counted");
        let text: String = body_lines(&issue, None, Some(line), None, false, 80, &Theme::default())
            .iter()
            .flat_map(|l| l.spans.iter())
            .map(|s| s.content.as_ref())
            .collect();
        assert!(text.contains(line));
    }

    #[test]
    fn the_badge_is_counted_in_the_measured_height() {
        let issue = issue(vec![]);
        let without = body_content_height(&issue, None, None, None, 80);
        let with = body_content_height(&issue, Some(&ready()), None, None, 80);
        assert_eq!(with, without + 1, "one line, counted");
    }

    /// With the feature off there is no badge, so the pane is what it was —
    /// geometry included.
    #[test]
    fn no_judgement_renders_nothing_and_changes_no_geometry() {
        let issue = issue(vec![]);
        assert_eq!(body_content_height(&issue, None, None, None, 80), 4);
        let lines = body_lines(&issue, None, None, None, false, 80, &Theme::default());
        let text: String = lines
            .iter()
            .flat_map(|l| l.spans.iter())
            .map(|s| s.content.as_ref())
            .collect();
        assert!(!text.contains("readiness"));
    }

    fn badge(readiness: &Readiness) -> String {
        body_lines(
            &issue(vec![]),
            Some(readiness),
            None,
            None,
            false,
            200,
            &Theme::default(),
        )
        .iter()
        .flat_map(|l| l.spans.iter())
        .map(|s| s.content.as_ref())
        .collect::<String>()
    }

    #[test]
    fn a_ready_ticket_says_so() {
        assert!(
            badge(&ready()).contains("readiness: ready"),
            "{}",
            badge(&ready())
        );
    }

    #[test]
    fn a_veto_is_named_in_the_badge() {
        let blocked = Readiness {
            blocked: 0.93,
            ..ready()
        };
        assert!(
            badge(&blocked).contains("readiness: blocked"),
            "{}",
            badge(&blocked)
        );
    }

    #[test]
    fn a_thin_ticket_names_what_is_missing() {
        let thin = Readiness {
            specifics: 0.03,
            criteria: 0.02,
            ..ready()
        };
        assert!(
            badge(&thin).contains("thin \u{2014} no specifics, criteria"),
            "{}",
            badge(&thin)
        );
    }

    /// A possible blocker or duplicate takes the same colour as a confirmed one,
    /// because it prompts the same action — go and read the thread — while a
    /// quality hedge stays dim (#175). Otherwise the split would be text-only and
    /// "this is advice" would be lost visually.
    #[test]
    fn hedged_vetoes_are_warning_coloured_and_quality_hedges_are_dim() {
        let t = Theme::default();
        assert_ne!(t.warning, t.dim, "the test needs two distinct colours");
        for v in [
            Verdict::Blocked,
            Verdict::AlreadyCovered,
            Verdict::NotActionable,
            Verdict::MaybeBlocked,
            Verdict::MaybeDuplicate,
        ] {
            assert_eq!(verdict_colour(&v, &t), t.warning, "{v:?}");
        }
        for v in [
            Verdict::Unclear(vec![Signal::Specifics]),
            Verdict::Thin(vec![Signal::Criteria]),
        ] {
            assert_eq!(verdict_colour(&v, &t), t.dim, "{v:?}");
        }
    }

    #[test]
    fn an_undecided_ticket_does_not_claim_a_verdict() {
        let unsure = Readiness {
            specifics: 0.5,
            ..ready()
        };
        let line = badge(&unsure);
        assert!(line.contains("unclear"), "{line}");
        assert!(
            !line.contains("ready \u{2014}"),
            "must not claim ready: {line}"
        );
        assert!(!line.contains("thin"), "must not claim thin: {line}");
    }
}
