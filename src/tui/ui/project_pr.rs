//! The detail pane for a project's pull request (#289, ADR 0015): a header
//! naming the PR, and its workflow runs below. The split is the issue pane's
//! own (`layout::detail_regions`), so the runs keys' scroll clamps, which
//! measure that lower region, hold here unchanged.

use super::list::pane_border;
use super::prelude::*;
use super::runs::draw_detail_runs;
use crate::provider::types::{PrState, ProjectPr};
use crate::tui::app::Focus;

pub(super) fn draw_project_pr(f: &mut Frame, app: &App, t: &Theme, area: Rect, pr: &ProjectPr) {
    let focused = app.focus == Focus::Detail;
    let regions = layout::detail_regions(area);
    match regions.comments {
        Some(lower) => {
            draw_header(f, app, t, regions.body, pr);
            if app.runs.supported {
                draw_detail_runs(f, app, t, lower, focused);
            }
        }
        // Too short for two regions: the runs keep the screen, as the issue
        // pane's runs tab does.
        None if app.runs.supported => draw_detail_runs(f, app, t, regions.body, focused),
        None => draw_header(f, app, t, regions.body, pr),
    }
}

/// The PR's header lines: what it is, where it lives, and how it stands.
pub(super) fn header_lines(app: &App, pr: &ProjectPr, t: &Theme) -> Vec<Line<'static>> {
    let dim = Style::default().fg(t.dim);
    let state = match (pr.state, pr.draft) {
        (PrState::Merged, _) => ("merged", t.accent),
        (PrState::Closed, _) => ("closed", t.closed),
        (PrState::Open, true) => ("draft", t.dim),
        (PrState::Open, false) => ("open", t.open),
    };
    let mut lines = vec![
        Line::from(Span::styled(
            pr.title.clone(),
            Style::default().add_modifier(Modifier::BOLD),
        )),
        Line::from(vec![
            Span::styled(format!("{}  ", app.pr_ref_label(pr)), dim),
            Span::styled(state.0.to_string(), Style::default().fg(state.1)),
        ]),
    ];
    if let Some(p) = &app.filters.project {
        let status = pr.status.as_deref().unwrap_or("\u{2014}");
        lines.push(Line::styled(
            format!("project: {} \u{b7} status: {status}", p.project.title),
            dim,
        ));
    }
    lines.push(Line::styled(pr.url.clone(), dim));
    lines.push(Line::styled(
        "read-only here \u{b7} o opens it \u{b7} P summarises it".to_string(),
        dim,
    ));
    lines
}

fn draw_header(f: &mut Frame, app: &App, t: &Theme, area: Rect, pr: &ProjectPr) {
    let block = Block::default()
        .borders(Borders::ALL)
        .border_style(pane_border(app, t, Focus::Detail))
        .title(" pull request ");
    f.render_widget(Paragraph::new(header_lines(app, pr, t)).block(block), area);
}

#[cfg(test)]
mod tests {
    use super::super::testutil::render_app;
    use crate::tui::app::Row;

    #[test]
    fn the_list_and_pane_show_a_project_pr() {
        let mut app = crate::tui::app::project_prs_test_app();
        app.runs.supported = true;
        app.selected = app
            .rows
            .iter()
            .position(|r| matches!(r, Row::ProjectPr { .. }))
            .unwrap();
        app.enter_detail();
        let buf = render_app(&app, 140, 30);
        let text: String = (0..buf.area.height)
            .map(|y| {
                (0..buf.area.width)
                    .map(|x| buf[(x, y)].symbol())
                    .collect::<String>()
                    + "\n"
            })
            .collect();
        assert!(text.contains("\u{21c4} api#40 [Backlog] PR 40"), "{text}");
        assert!(
            text.contains("(3 \u{b7} 1 PR)"),
            "the group counts it apart: {text}"
        );
        assert!(text.contains(" pull request "), "{text}");
        assert!(text.contains("api#40  open"), "{text}");
        assert!(
            text.contains("project: Board \u{b7} status: Backlog"),
            "{text}"
        );
        assert!(text.contains(" runs "), "{text}");
        assert!(text.contains("loading runs"), "{text}");
    }
}
