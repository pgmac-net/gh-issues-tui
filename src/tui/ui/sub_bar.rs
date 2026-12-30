//! The sub-issue completion bar's one row (#311): a fixed-width bar split into
//! a segment per sub-issue, then `completed/total`.

use super::prelude::*;
use super::widgets::label_color;
use crate::tui::app::sub_progress::Segment;
use crate::tui::app::{ProgressKind, SubBar};

/// The bar's width in cells, on any pane wide enough for it and the count.
const BAR_CELLS: usize = 40;

/// Cells each segment gets, in `segments` order: equal to within one cell.
/// With more segments than cells, a run of like segments is drawn as one,
/// sized by its share and never less than a cell.
fn split(segments: &[Segment], cells: usize) -> Vec<(&Segment, usize)> {
    let total = segments.len();
    if total == 0 || cells == 0 {
        return Vec::new();
    }
    if total <= cells {
        let (each, extra) = (cells / total, cells % total);
        return segments
            .iter()
            .enumerate()
            .map(|(i, s)| (s, each + usize::from(i < extra)))
            .collect();
    }
    // Sorted already, so like segments are neighbours.
    let groups: Vec<&[Segment]> = segments.chunk_by(|a, b| a == b).take(cells).collect();
    let mut widths: Vec<usize> = groups
        .iter()
        .map(|g| (g.len() * cells / total).max(1))
        .collect();
    let mut by_remainder: Vec<usize> = (0..groups.len()).collect();
    by_remainder.sort_by_key(|&i| std::cmp::Reverse(groups[i].len() * cells % total));
    let short = cells.saturating_sub(widths.iter().sum());
    for &i in by_remainder.iter().cycle().take(short) {
        widths[i] += 1;
    }
    // The one-cell minimums can overshoot: the widest give the cells back.
    while widths.iter().sum::<usize>() > cells {
        let Some(widest) = widths.iter_mut().max() else {
            break;
        };
        *widest -= 1;
    }
    groups.iter().map(|g| &g[0]).zip(widths).collect()
}

fn colour(segment: &Segment, t: &Theme) -> Color {
    let fallback = match segment.kind {
        ProgressKind::Closed => return t.closed,
        ProgressKind::NoStatus => return t.subissue_todo,
        ProgressKind::InProgress => t.open,
        ProgressKind::Todo => t.subissue_todo,
        ProgressKind::InReview | ProgressKind::OtherStatus | ProgressKind::Blocked => {
            t.label_fallback
        }
    };
    label_color(&segment.colour, fallback)
}

/// The bar row for a pane `width` cells wide. The last cell of each segment
/// is a seven-eighths block, which leaves a thin gap before the next.
pub(super) fn line(bar: &SubBar, width: usize, t: &Theme) -> Line<'static> {
    let count = format!("{}/{}", bar.completed, bar.total);
    let cells = BAR_CELLS.min(width.saturating_sub(count.len() + 1));
    let mut spans: Vec<Span<'static>> = split(&bar.segments, cells)
        .into_iter()
        .map(|(segment, n)| {
            Span::styled(
                format!("{}▉", "█".repeat(n.saturating_sub(1))),
                Style::default().fg(colour(segment, t)),
            )
        })
        .collect();
    let gap = if spans.is_empty() { "" } else { " " };
    spans.push(Span::styled(
        format!("{gap}{count}"),
        Style::default().fg(t.dim),
    ));
    Line::from(spans)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn seg(kind: ProgressKind, colour: &str) -> Segment {
        Segment {
            kind,
            colour: colour.into(),
        }
    }

    fn bar(completed: u32, segments: Vec<Segment>) -> SubBar {
        SubBar {
            completed,
            total: segments.len() as u32,
            segments,
        }
    }

    fn done_and_rest(done: usize, total: usize) -> SubBar {
        let mut segments = vec![seg(ProgressKind::Closed, ""); done];
        segments.resize(total, seg(ProgressKind::NoStatus, ""));
        bar(done as u32, segments)
    }

    fn widths(b: &SubBar, cells: usize) -> Vec<usize> {
        split(&b.segments, cells).iter().map(|(_, n)| *n).collect()
    }

    fn text(l: &Line) -> String {
        l.spans.iter().map(|s| s.content.as_ref()).collect()
    }

    /// The bar cells' colours, one per cell, the count left off.
    fn cell_colours(l: &Line) -> Vec<Color> {
        l.spans
            .iter()
            .flat_map(|s| {
                let n = s.content.chars().filter(|c| matches!(c, '█' | '▉')).count();
                std::iter::repeat_n(s.style.fg.unwrap_or(Color::Reset), n)
            })
            .collect()
    }

    #[test]
    fn segments_are_equal_to_within_one_cell() {
        assert_eq!(widths(&done_and_rest(0, 1), 40), [40]);
        assert_eq!(widths(&done_and_rest(1, 7), 40), [6, 6, 6, 6, 6, 5, 5]);
        assert_eq!(widths(&done_and_rest(0, 40), 40), [1; 40]);
    }

    /// Past one cell each, a segment is a whole status, sized by its share.
    #[test]
    fn more_sub_issues_than_cells_are_drawn_by_share_of_each_status() {
        assert_eq!(widths(&done_and_rest(0, 41), 40), [40]);
        assert_eq!(widths(&done_and_rest(37, 74), 40), [20, 20]);
        let one = widths(&done_and_rest(1, 74), 40);
        assert_eq!(one.iter().sum::<usize>(), 40);
        assert!(one[0] >= 1 && one[0] <= 2, "{one:?}");
    }

    #[test]
    fn every_status_present_keeps_at_least_one_cell() {
        let mut segments = vec![seg(ProgressKind::Closed, ""); 98];
        segments.push(seg(ProgressKind::InReview, "0075ca"));
        segments.push(seg(ProgressKind::Blocked, "d93f0b"));
        let w = widths(&bar(98, segments), 40);
        assert_eq!(w, [38, 1, 1]);
    }

    #[test]
    fn the_row_is_forty_cells_with_a_gap_per_segment_and_the_count() {
        let row = text(&line(&done_and_rest(1, 7), 80, &Theme::default()));
        assert_eq!(row, "█████▉█████▉█████▉█████▉█████▉████▉████▉ 1/7");
    }

    #[test]
    fn a_narrow_pane_shrinks_the_bar_and_never_wraps_it() {
        let t = Theme::default();
        let row = line(&done_and_rest(1, 7), 24, &t);
        assert_eq!(row.width(), 24);
        assert!(text(&row).ends_with(" 1/7"), "{}", text(&row));
        for width in 0..8 {
            let row = line(&done_and_rest(1, 7), width, &t);
            assert!(row.width() <= width.max(3), "width {width}: {}", text(&row));
        }
    }

    #[test]
    fn closed_is_the_theme_closed_colour_and_open_takes_its_label() {
        let t = Theme::default();
        let b = bar(
            1,
            vec![
                seg(ProgressKind::Closed, ""),
                seg(ProgressKind::InReview, "0075ca"),
                seg(ProgressKind::NoStatus, ""),
                seg(ProgressKind::Todo, "ededed"),
            ],
        );
        let colours = cell_colours(&line(&b, 80, &t));
        assert_eq!(colours.len(), 40);
        assert_eq!(colours[0], t.closed);
        assert_eq!(colours[10], Color::Rgb(0x00, 0x75, 0xca));
        assert_eq!(colours[20], t.subissue_todo);
        assert_eq!(colours[30], Color::Rgb(0xed, 0xed, 0xed));
    }

    #[test]
    fn a_label_colour_that_cannot_be_read_falls_back_by_kind() {
        let t = Theme::default();
        for (kind, want) in [
            (ProgressKind::InProgress, t.open),
            (ProgressKind::Todo, t.subissue_todo),
            (ProgressKind::InReview, t.label_fallback),
            (ProgressKind::Blocked, t.label_fallback),
            (ProgressKind::OtherStatus, t.label_fallback),
        ] {
            let colours = cell_colours(&line(&bar(0, vec![seg(kind, "")]), 80, &t));
            assert_eq!(colours[0], want, "{kind:?}");
        }
    }

    #[test]
    fn a_colour_profile_recolours_not_started() {
        let profile = toml::from_str("subissue_todo = \"#101010\"").unwrap();
        let t = Theme::with_profile(&profile);
        let colours = cell_colours(&line(&done_and_rest(0, 1), 80, &t));
        assert_eq!(colours[0], Color::Rgb(0x10, 0x10, 0x10));
    }
}
