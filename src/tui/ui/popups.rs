use super::list::input_prompt;
use super::prelude::*;
use super::widgets::centered;
use crate::provider::types::priority_rank_word;
use crate::tui::app::{
    ConfirmChoice, FilterField, HarnessConfirm, INPUT_POPUP_WIDTH, ISSUE_FORM_FIELDS, InputKind,
    input_popup_width, input_scroll_skip,
};
use chrono::{Datelike, NaiveDate};

/// Single-line input popup used for search/filters/assignees/labels/title/
/// org/new-issue-title. Horizontally scrolls so the cursor always stays
/// visible when the value is wider than the box.
/// Centered close/reopen confirmation popup (`Mode::ConfirmState`), with a
/// `[ Yes ]  [ No ]` button row reusing the reversed-video focused-button
/// style from the inline comment editor.
pub(super) fn draw_confirm_popup(f: &mut Frame, app: &App, t: &Theme) {
    // Both come from what `x` recorded (#294), never the selection, so the
    // popup names the issue and the state change `y` will write.
    let action = match app.confirm_state_to {
        Some(crate::provider::types::IssueState::Closed) => "close",
        Some(crate::provider::types::IssueState::Open) => "reopen",
        None => "toggle",
    };
    let message = match &app.write_target {
        Some(t) => format!("{action} issue {}?", t.label()),
        None => format!("{action} this issue?"),
    };
    draw_confirm(f, app, t, &format!(" {action} issue "), &[message]);
}

/// The shared Yes/No popup: `lines` of warning text above the two buttons.
/// Both the close/reopen confirmation and the harness ones (#23) draw through
/// here, so the button focus styling and keys can only be defined once.
fn draw_confirm(f: &mut Frame, app: &App, t: &Theme, title: &str, lines: &[String]) {
    let widest = lines.iter().map(String::len).max().unwrap_or(0);
    let width = (widest as u16 + 4).max(24).min(f.area().width);
    let area = centered(f.area(), width, lines.len() as u16 + 3);
    f.render_widget(Clear, area);

    const YES: &str = "[ Yes ]";
    const NO: &str = "[ No ]";
    let gap = "  ";
    let inner_width = area.width.saturating_sub(2) as usize;
    let total = YES.len() + gap.len() + NO.len();
    let pad = " ".repeat(inner_width.saturating_sub(total) / 2);

    let button_style = |focused: bool| {
        if focused {
            Style::default()
                .fg(t.accent)
                .add_modifier(Modifier::REVERSED)
        } else {
            Style::default()
        }
    };
    let buttons = Line::from(vec![
        Span::raw(pad),
        Span::styled(YES, button_style(app.confirm_choice == ConfirmChoice::Yes)),
        Span::raw(gap),
        Span::styled(NO, button_style(app.confirm_choice == ConfirmChoice::No)),
    ]);

    let mut body: Vec<Line> = lines
        .iter()
        .map(|l| Line::styled(l.clone(), Style::default().fg(t.warning)))
        .collect();
    body.push(buttons);

    let para = Paragraph::new(body).block(
        Block::default()
            .borders(Borders::ALL)
            .title(title.to_string()),
    );
    f.render_widget(para, area);
}

/// Confirmation before transferring the selected issue (`Mode::ConfirmMove`),
/// naming the destination and the transfer's side effects — a move
/// renumbers the issue and notifies everyone mentioned in it, and is
/// undoable only by moving it back.
pub(super) fn draw_confirm_move_popup(f: &mut Frame, app: &App, t: &Theme) {
    let Some(pending) = &app.pending_move else {
        return;
    };
    let subject = format!("move {} to {}?", pending.issue.label(), pending.target);
    let lines = vec![
        subject,
        "Gets a new number; mentioned users are notified.".to_string(),
    ];
    draw_confirm(f, app, t, " move issue ", &lines);
}

/// Confirmation before a set-priority write that removes labels an inferred
/// rank identified (`Mode::ConfirmPriority`, #162).
///
/// The removals are named in full. A rank is a model's judgement, and this
/// popup is the whole of what stands between a wrong one and a real label
/// disappearing from a real issue — see `docs/adr/0003-*`.
pub(super) fn draw_confirm_priority_popup(f: &mut Frame, app: &App, t: &Theme) {
    let Some(pending) = &app.pending_priority else {
        return;
    };
    let issue = pending.target.label();
    let subject = match &pending.pick {
        Some(p) => format!("set {p} on {issue}?"),
        None => format!("clear the priority on {issue}?"),
    };
    let lines = vec![subject, format!("Removes: {}", pending.removes.join(", "))];
    draw_confirm(f, app, t, " set priority ", &lines);
}

/// The confirmation in front of an irreversible harness action (#23).
pub(super) fn draw_harness_confirm_popup(
    f: &mut Frame,
    app: &App,
    t: &Theme,
    what: HarnessConfirm,
) {
    let (title, lines) = match what {
        HarnessConfirm::Kill(id) => {
            let session = app.harness.get(id);
            let which = session
                .map(|s| format!("{} ({})", s.issue_ref, s.harness))
                .unwrap_or_else(|| "this session".into());
            let mut lines = vec![format!("terminate {which}?")];
            if session.is_some_and(|s| s.adopted) {
                lines.push("Adopted \u{2014} started outside this run.".to_string());
            }
            (" kill session ".to_string(), lines)
        }
        HarnessConfirm::Relaunch(id) => {
            let which = app
                .harness
                .get(id)
                .map(|s| format!("{} ({})", s.issue_ref, s.harness))
                .unwrap_or_else(|| "this session".into());
            (
                " relaunch ".to_string(),
                vec![
                    format!("{which} has exited."),
                    "Relaunching discards its output.".to_string(),
                ],
            )
        }
        HarnessConfirm::Quit => {
            let summary = app.harness.quit_summary();
            let mut lines = Vec::new();
            if !summary.terminated.is_empty() {
                lines.push(format!(
                    "{} session(s) will be terminated:",
                    summary.terminated.len()
                ));
                lines.extend(
                    summary
                        .terminated
                        .iter()
                        .map(|s| format!("  {} ({})", s.issue_ref, s.harness)),
                );
            }
            if !summary.survives.is_empty() {
                lines.push(format!(
                    "{} background session(s) keep running:",
                    summary.survives.len()
                ));
                lines.extend(
                    summary
                        .survives
                        .iter()
                        .map(|s| format!("  {} ({})", s.issue_ref, s.harness)),
                );
            }
            (" quit ".to_string(), lines)
        }
    };
    draw_confirm(f, app, t, &title, &lines);
}

pub(super) fn draw_filter_menu(f: &mut Frame, app: &App, t: &Theme) {
    // The project row only where the provider can read projects (#286).
    let rows = app.filter_menu_rows();
    let area = centered(f.area(), 60, rows.len() as u16 + 4);
    f.render_widget(Clear, area);
    let items: Vec<ListItem> = rows
        .into_iter()
        .map(|field| {
            let name = field.label();
            let value = app.current_filter_value(field);
            let style = if field == app.filter_menu_field {
                Style::default().bg(t.selected_bg)
            } else {
                Style::default()
            };
            // Nothing to filter on until a project is chosen (#290).
            let style = if field == FilterField::ProjectStatus && app.filters.project.is_none() {
                style.fg(t.dim)
            } else {
                style
            };
            ListItem::new(Line::from(vec![
                Span::styled(format!(" {name:<28}"), style.fg(t.accent)),
                Span::styled(value, style),
            ]))
        })
        .collect();
    let list = List::new(items).block(
        Block::default()
            .borders(Borders::ALL)
            .title(" filters (Enter edit · c clear all · Esc close) "),
    );
    f.render_widget(list, area);
}

/// Rows for an option picker under the active type-ahead filter: a `/`
/// row while a filter is typed, then the filtered options. The highlight
/// is positional within the filtered view; multi-select `[x]` marks and
/// the "—" clear row key off original option indices. ASCII prefix on
/// purpose — emoji cell widths are unreliable across terminals.
pub(super) fn picker_items(
    app: &App,
    t: &Theme,
    multi: bool,
    clear_label: &str,
    annotate_ranks: bool,
) -> Vec<ListItem<'static>> {
    let mut items: Vec<ListItem> = Vec::new();
    if !app.picker.filter.is_empty() {
        items.push(ListItem::new(Line::from(vec![
            Span::styled(" / ", Style::default().fg(t.accent)),
            Span::raw(app.picker.filter.clone()),
            Span::styled("█", Style::default().fg(t.accent)),
        ])));
    }
    // Column the rank words line up in. Measured over every option rather
    // than the filtered view so narrowing the list doesn't shift the column.
    let rank_col = if annotate_ranks {
        app.picker
            .options
            .iter()
            .filter(|o| app.label_rank.rank_of(o).is_some())
            .map(|o| o.chars().count())
            .max()
            .unwrap_or(0)
    } else {
        0
    };
    let filtered = app.picker.filtered();
    if filtered.is_empty() {
        let msg = if app.picker.options.is_empty() {
            " nothing available"
        } else {
            " no matches"
        };
        items.push(ListItem::new(Line::styled(
            msg.to_string(),
            Style::default().fg(t.dim),
        )));
        return items;
    }
    for (pos, (orig, opt)) in filtered.into_iter().enumerate() {
        let style = if pos == app.picker.idx {
            Style::default().bg(t.selected_bg)
        } else {
            Style::default()
        };
        let text = if multi {
            let mark = if app.picker.multi_selected.contains(&orig) {
                "[x]"
            } else if app.picker.excluded.contains(&orig) {
                "[-]"
            } else {
                "[ ]"
            };
            format!(" {mark} {opt}")
        } else if opt == "\u{2014}" {
            format!(" \u{2014} {clear_label} \u{2014}")
        } else {
            // What a rank means, for a label whose name does not say (#162).
            // Decoration only: `picker.options` holds the label name that is
            // written to the backend, and the type-ahead filter matches that
            // name alone, so the word can never end up in a mutation.
            match annotate_ranks
                .then(|| app.label_rank.rank_of(opt))
                .flatten()
                .and_then(priority_rank_word)
            {
                Some(word) => format!(" {opt:<rank_col$}  {word}"),
                None => format!(" {opt}"),
            }
        };
        items.push(ListItem::new(Line::from(Span::styled(text, style))));
    }
    items
}

/// Popup height for `rows` list items (+2 borders), clamped to the frame.
pub(super) fn picker_height(f: &Frame, rows: usize) -> u16 {
    (rows.max(1) as u16 + 2).min(f.area().height)
}

/// Default popup width for every picker but the PR one, which needs more
/// room for `owner/repo#number` entries.
pub(super) const PICKER_WIDTH: u16 = 50;
pub(super) const PR_PICKER_WIDTH: u16 = 60;

/// What distinguishes one picker popup from another. Everything else — the
/// item list, the centring, the border — is identical across all of them.
pub(super) struct PickerSpec {
    /// Full border title, including its surrounding spaces. Longer than the
    /// popup is wide in most cases; the border clips it.
    title: String,
    /// Explains the marks, on the bottom border.
    footer: Option<&'static str>,
    width: u16,
    /// Space toggles and items carry `[ ]`/`[x]` marks.
    multi: bool,
    /// Wording for the leading "clear this field" entry.
    clear_label: &'static str,
    /// Rows name what an inferred rank means (`P0  urgent`). Only the
    /// set-priority picker does: elsewhere a ranked label is just a label,
    /// and the `l` picker lists the repo's whole set.
    annotate_ranks: bool,
}

impl PickerSpec {
    /// A standard-width picker clearing to "clear".
    pub(super) fn new(title: impl Into<String>, multi: bool) -> Self {
        Self {
            title: title.into(),
            footer: None,
            width: PICKER_WIDTH,
            multi,
            clear_label: "clear",
            annotate_ranks: false,
        }
    }

    /// Picker for a filter field (`Mode::SelectField` / `SelectFieldMulti`).
    pub(super) fn filter_field(field: FilterField, multi: bool) -> Self {
        let field_name = field.label();
        let hint = if multi {
            "type filters · Space cycles · Enter accepts"
        } else {
            "type to filter · Enter picks · Esc cancels"
        };
        Self {
            footer: multi.then_some(" [x] has any of these · [-] has none of these "),
            ..Self::new(format!(" select {field_name} ({hint}) "), multi)
        }
    }

    /// Picker for a new-issue form field (`Mode::IssueFormSelect` /
    /// `IssueFormMulti`). These clear to "none" rather than "clear".
    pub(super) fn form_field(idx: usize, multi: bool) -> Self {
        let field_name = ISSUE_FORM_FIELDS[idx];
        let hint = if multi {
            "type filters · Space toggles · Enter accepts"
        } else {
            "type filters · Enter picks · Esc cancels"
        };
        Self {
            clear_label: "none",
            ..Self::new(format!(" {field_name} ({hint}) "), multi)
        }
    }

    /// Setting the selected issue's priority (`Mode::PrioritySet`).
    pub(super) fn priority() -> Self {
        Self {
            annotate_ranks: true,
            ..Self::new(
                " set priority (type to filter · Enter sets · Esc cancels) ",
                false,
            )
        }
    }

    /// Editing the selected issue's labels (`Mode::LabelsSet`).
    pub(super) fn labels() -> Self {
        Self::new(
            " set labels (type to filter · Space toggles · Enter accepts · Esc cancels) ",
            true,
        )
    }

    /// Choosing which coding harness to launch (`Mode::HarnessPicker`).
    ///
    /// Branded like the session's own identity row (#132) so the whole harness
    /// surface reads as one thing rather than only the attached view.
    pub(super) fn harnesses() -> Self {
        Self::new(
            " gh-issues-tui \u{00b7} send to harness (type to filter · Enter starts · Esc cancels) ",
            false,
        )
    }

    /// Choosing which session to attach to (`Mode::SessionPicker`).
    pub(super) fn sessions() -> Self {
        Self {
            width: PR_PICKER_WIDTH,
            ..Self::new(
                " gh-issues-tui \u{00b7} sessions (type to filter · Enter attaches · Esc cancels) ",
                false,
            )
        }
    }

    /// Choosing among several linked PRs (`Mode::PrPicker`).
    pub(super) fn pr_links() -> Self {
        Self {
            width: PR_PICKER_WIDTH,
            ..Self::new(
                " linked PRs (type to filter · Enter picks · Esc cancels) ",
                false,
            )
        }
    }

    /// Choosing a repo to move the selected issue to (`Mode::MovePicker`).
    /// The repo workflows view's filter menu (`Mode::RunFilterMenu`, #266).
    pub(super) fn run_filter_menu() -> Self {
        Self::new(" filter runs (Enter edits a field · Esc closes) ", false)
    }

    /// A run filter field's values (`Mode::RunFilterPick`, #266).
    pub(super) fn run_filter_field(field: crate::tui::app::RunFilterField) -> Self {
        Self::new(
            format!(
                " runs \u{00b7} {} (type to filter · Enter picks · Esc back) ",
                field.label()
            ),
            false,
        )
    }

    pub(super) fn move_target() -> Self {
        Self::new(
            " move to repo (type to filter · Enter picks · Esc cancels) ",
            false,
        )
    }
}

/// The one picker popup. Every `Mode` that shows a list of choices renders
/// through here; only the [`PickerSpec`] differs.
pub(super) fn draw_picker(f: &mut Frame, app: &App, t: &Theme, spec: PickerSpec) {
    let items = picker_items(app, t, spec.multi, spec.clear_label, spec.annotate_ranks);
    let area = centered(f.area(), spec.width, picker_height(f, items.len()));
    f.render_widget(Clear, area);
    let mut block = Block::default().borders(Borders::ALL).title(spec.title);
    if let Some(footer) = spec.footer {
        block = block.title_bottom(footer);
    }
    // Follows the highlight, so a list taller than the frame scrolls (#285).
    // The type-ahead row, when shown, comes before the options.
    let typed = usize::from(!app.picker.filter.is_empty());
    let mut state =
        ratatui::widgets::ListState::default().with_selected(Some(app.picker.idx + typed));
    f.render_stateful_widget(List::new(items).block(block), area, &mut state);
}

/// Single-line input popup used for search/filters/assignees/labels/title/
/// org/new-issue-title. Horizontally scrolls so the cursor always stays
/// visible when the value is wider than the box.
pub(super) fn draw_input_popup(f: &mut Frame, app: &App, t: &Theme, kind: InputKind) {
    let area = centered(f.area(), INPUT_POPUP_WIDTH, 3.min(f.area().height));
    f.render_widget(Clear, area);
    let width = input_popup_width(f.area().width) as usize;

    let skip = input_scroll_skip(app.input.cursor, width);
    let visible: String = app.input.buffer.chars().skip(skip).take(width).collect();
    let col = app.input.cursor - skip;

    let para = Paragraph::new(Line::from(cursor_spans(&visible, col))).block(
        Block::default()
            .borders(Borders::ALL)
            .border_style(Style::default().fg(t.accent))
            .title(format!(" {} ", input_prompt(kind)))
            .title_bottom(
                Line::from(Span::styled(" F1 help ", Style::default().fg(t.dim))).right_aligned(),
            ),
    );
    f.render_widget(para, area);
}

/// The text with the char at `cursor` drawn as a block cursor (reversed
/// video); a reversed space when the cursor sits past the end of the text.
pub(super) fn cursor_spans(text: &str, cursor: usize) -> Vec<Span<'static>> {
    let byte = text
        .char_indices()
        .nth(cursor)
        .map(|(b, _)| b)
        .unwrap_or(text.len());
    let mut rest = text[byte..].chars();
    let under = rest.next().unwrap_or(' ').to_string();
    let after: String = rest.collect();
    vec![
        Span::raw(text[..byte].to_string()),
        Span::styled(under, Style::default().add_modifier(Modifier::REVERSED)),
        Span::raw(after),
    ]
}

pub(super) fn draw_calendar_popup(f: &mut Frame, app: &App, t: &Theme, field: FilterField) {
    let field_name = field.label();
    let cursor = app.calendar_cursor;

    let first = NaiveDate::from_ymd_opt(cursor.year(), cursor.month(), 1).unwrap();
    let next_first = if first.month() == 12 {
        NaiveDate::from_ymd_opt(first.year() + 1, 1, 1).unwrap()
    } else {
        NaiveDate::from_ymd_opt(first.year(), first.month() + 1, 1).unwrap()
    };
    let last = next_first.pred_opt().unwrap_or(next_first);
    let dow_offset = first.weekday().num_days_from_monday() as usize;
    let days_in_month = last.day();

    let mut lines: Vec<Line> = Vec::new();

    lines.push(Line::from(Span::styled(
        format!("{} {}", cursor.format("%B"), cursor.year()),
        Style::default().add_modifier(Modifier::BOLD),
    )));
    lines.push(Line::raw(" Mo Tu We Th Fr Sa Su".to_string()));

    let mut day = 1u32;
    for _row in 0..6 {
        if day > days_in_month {
            break;
        }
        let mut week: Vec<Span> = Vec::new();
        for col in 0..7 {
            if day == 1 && col < dow_offset {
                week.push(Span::raw("   ".to_string()));
            } else if day <= days_in_month {
                let style = if day == cursor.day() {
                    Style::default()
                        .bg(t.selected_bg)
                        .add_modifier(Modifier::BOLD)
                } else {
                    Style::default()
                };
                week.push(Span::styled(format!("{:>2} ", day), style));
                day += 1;
            }
        }
        if !week.is_empty() {
            lines.push(Line::from(week));
        }
    }

    lines.push(Line::raw("".to_string()));
    lines.push(Line::from(vec![
        Span::styled("\u{2190}\u{2192} day  ", Style::default().fg(t.dim)),
        Span::styled("\u{2191}\u{2193} week  ", Style::default().fg(t.dim)),
        Span::styled("PgUp/PgDn month  ", Style::default().fg(t.dim)),
        Span::styled("Enter select  Esc cancel", Style::default().fg(t.dim)),
    ]));

    let height = lines.len() as u16 + 2;
    let area = centered(f.area(), 32, height);
    f.render_widget(Clear, area);
    let para = Paragraph::new(lines).block(
        Block::default()
            .borders(Borders::ALL)
            .title(format!(" {field_name} ")),
    );
    f.render_widget(para, area);
}

/// Keys that only exist inside a session (#23, documented in-app by #132).
///
/// A session forwards every key to the agent bar the `F12` prefix, so this
/// table is the only place the chords are discoverable from inside the app —
/// the list-mode table below shares none of them.
const HARNESS_HELP: &[(&str, &str)] = &[
    (
        "F12 d",
        "detach \u{2014} back to the list, agent keeps running",
    ),
    ("F12 s", "switch session"),
    ("F12 k", "kill (confirmed while the agent is alive)"),
    ("F12 n", "start another harness for this issue"),
    ("F12 ?", "this help"),
    ("F12 F12", "send a literal F12 to the agent"),
    ("", ""),
    ("j/k", "scroll scrollback"),
    ("x", "dismiss an exited session"),
    ("q", "back to the list"),
];

/// The `F12 ?` help, over a session. Showing the list's keys to someone inside
/// a session is the gap #132 closed: a session forwards almost every key to the
/// agent, so the app's own keys would be actively wrong there. Everywhere else
/// help is the topic viewer (`ui::help`, #184).
pub(super) fn draw_session_help(f: &mut Frame, t: &Theme) {
    draw_key_table(
        f,
        t,
        " session keys ",
        HARNESS_HELP,
        Some("every key goes to the agent, except:"),
        52,
    );
}

/// The key column's narrowest width. Tables whose keys all fit keep the layout
/// they always had (the `F12 ?` popup is sized around it).
const KEY_COL_MIN: usize = 10;
/// Columns between the widest key and its description.
const KEY_GAP: usize = 2;

/// One row per key: the key in accent, then what it does. A blank pair is a
/// spacer between groups, not a key.
///
/// The key column is as wide as the table's widest key plus a gap, so a long
/// key such as `Space / Enter` can never run into its description (#224).
/// Measured in terminal columns, not bytes: `↑`/`↓` are multi-byte.
pub(super) fn key_table_lines(
    rows: &[(&'static str, &'static str)],
    t: &Theme,
) -> Vec<Line<'static>> {
    let col = rows
        .iter()
        .map(|(k, _)| k.width() + KEY_GAP)
        .max()
        .unwrap_or(0)
        .max(KEY_COL_MIN);
    rows.iter()
        .map(|(k, v)| {
            if k.is_empty() && v.is_empty() {
                return Line::raw("");
            }
            let pad = " ".repeat(col - k.width());
            Line::from(vec![
                Span::styled(format!(" {k}{pad}"), Style::default().fg(t.accent).bold()),
                Span::raw(*v),
            ])
        })
        .collect()
}

fn draw_key_table(
    f: &mut Frame,
    t: &Theme,
    title: &str,
    rows: &[(&'static str, &'static str)],
    preamble: Option<&str>,
    width: u16,
) {
    let mut lines: Vec<Line> = Vec::with_capacity(rows.len() + 2);
    if let Some(p) = preamble {
        lines.push(Line::from(Span::styled(
            format!(" {p}"),
            Style::default().fg(t.dim).italic(),
        )));
        lines.push(Line::raw(""));
    }
    lines.extend(key_table_lines(rows, t));

    let area = centered(f.area(), width, lines.len() as u16 + 2);
    f.render_widget(Clear, area);
    f.render_widget(
        Paragraph::new(lines).block(
            Block::default()
                .borders(Borders::ALL)
                .title(title.to_string())
                .title_bottom(
                    Line::from(format!(" v{} ", env!("CARGO_PKG_VERSION"))).right_aligned(),
                ),
        ),
        area,
    );
}

/// Keys available from the issue list and detail pane.
pub(super) const LIST_HELP: &[(&str, &str)] = &[
    ("j/k ↑/↓", "move tree row / move through body + comments"),
    ("PgUp / PgDn", "a page of ↑/↓ in the focused pane"),
    ("g G Home End", "top / bottom of the focused pane"),
    ("←", "tree: up to repo, collapse · pane: fold, back to tree"),
    ("→", "tree: expand, first issue, into pane · pane: unfold"),
    (
        "Space / Enter",
        "repo: Space folds, Enter opens workflows; issue: into pane",
    ),
    (
        "Enter on ○",
        "dim row from another repo: jump to it (unloaded: browser)",
    ),
    ("[ / ]", "collapse / expand all in the focused pane"),
    (
        "Tab",
        "next comment in pane / switch pane (Shift+Tab reverse)",
    ),
    ("Esc / q", "close detail pane"),
    ("o / O", "open issue / repo in browser"),
    ("y", "copy issue ref to clipboard"),
    ("/", "find in the list (workflows view: search runs)"),
    ("#", "jump to issue number"),
    ("f", "cycle state filter (workflows view: filter runs)"),
    ("F", "filter editor (pickers + calendar)"),
    ("? / F1", "help for where you are (F1 works while typing)"),
    ("s / S", "cycle sort key / toggle direction"),
    ("w", "switch org/owner"),
    ("c", "add comment (inline, Tab to buttons, Ctrl+S save)"),
    ("e", "edit description / comment (detail pane)"),
    ("x", "close / reopen issue"),
    ("a", "edit assignees"),
    ("l", "edit labels"),
    ("t", "edit title"),
    ("p", "set priority"),
    ("P", "summarise linked PR (in detail pane)"),
    (
        "R",
        "flip comments / workflow runs; repo header: workflows view",
    ),
    ("v", "list: by project status / repo; workflows view: runs"),
    ("L", "workflows view: load the next 100 runs"),
    ("m", "move issue to another repo"),
    ("n", "new issue"),
    ("A", "start a coding harness (F12 ? for its keys)"),
    ("Z", "switch between harness sessions"),
    (
        "r",
        "refresh selected issue / repo (runs tab and view: runs)",
    ),
    ("Ctrl+R", "refresh filtered repo, else whole org"),
    ("q", "back / quit"),
];

#[cfg(test)]
mod tests {
    use super::super::testutil::*;
    use super::*;
    use crate::provider::types::IssueState;
    use crate::tui::app::HarnessConfirm;
    use crate::tui::app::IssueForm;
    use crate::tui::app::Mode;

    /// Where each key row's description starts, in terminal columns.
    fn description_columns(rows: &[(&'static str, &'static str)]) -> Vec<usize> {
        key_table_lines(rows, &Theme::default())
            .iter()
            .filter(|l| l.spans.len() == 2)
            .map(|l| l.spans[0].content.width())
            .collect()
    }

    /// #224: `PgUp / PgDn`, `g G Home End` and `Space / Enter` used to run into
    /// their descriptions, because the column was a fixed 10 wide.
    #[test]
    fn every_key_description_starts_in_one_column_clear_of_the_widest_key() {
        let cols = description_columns(LIST_HELP);
        assert!(cols.windows(2).all(|w| w[0] == w[1]), "{cols:?}");
        let widest = LIST_HELP.iter().map(|(k, _)| k.width()).max().unwrap();
        assert!(
            cols[0] >= 1 + widest + KEY_GAP,
            "col {} vs key {widest}",
            cols[0]
        );
    }

    #[test]
    fn a_table_of_short_keys_keeps_its_old_layout() {
        let cols = description_columns(HARNESS_HELP);
        assert!(cols.iter().all(|c| *c == 1 + KEY_COL_MIN), "{cols:?}");
    }

    #[test]
    fn confirm_popup_prompts_close_for_open_issue() {
        let app = confirm_app(IssueState::Open);
        let text = rendered_confirm_popup(&app);
        assert!(text.contains("close issue"), "got: {text}");
        assert!(text.contains("r#114"), "got: {text}");
        assert!(text.contains("Yes"), "got: {text}");
        assert!(text.contains("No"), "got: {text}");
    }

    /// #294: the popup names the issue `x` was pressed on and the change
    /// `y` will write, not whatever the selection is by the time it renders.
    #[test]
    fn the_confirm_popup_names_the_recorded_issue_when_the_selection_moves() {
        let mut app = confirm_app(IssueState::Open);
        app.selected = 0; // a refresh left the selection on a header
        let text = rendered_confirm_popup(&app);
        assert!(text.contains("close issue r#114?"), "got: {text}");
        // And if a refresh closed it meanwhile, the wording still matches
        // what will be written.
        app.repos[0].issues[0].state = IssueState::Closed;
        let text = rendered_confirm_popup(&app);
        assert!(text.contains("close issue r#114?"), "got: {text}");
    }

    #[test]
    fn confirm_popup_prompts_reopen_for_closed_issue() {
        let app = confirm_app(IssueState::Closed);
        let text = rendered_confirm_popup(&app);
        assert!(text.contains("reopen issue"), "got: {text}");
    }

    #[test]
    fn confirm_popup_highlights_focused_button() {
        let mut app = confirm_app(IssueState::Open);

        app.confirm_choice = super::ConfirmChoice::Yes;
        let buf = render_confirm_buffer(&app);
        assert!(is_reversed_at(&buf, "Yes"));
        assert!(!is_reversed_at(&buf, "No"));

        app.confirm_choice = super::ConfirmChoice::No;
        let buf = render_confirm_buffer(&app);
        assert!(!is_reversed_at(&buf, "Yes"));
        assert!(is_reversed_at(&buf, "No"));
    }

    #[test]
    fn quit_popup_all_local_sessions_says_terminated_only() {
        let mut app = test_app();
        app.harness
            .register("o/r#1".into(), "opencode".into(), String::new());
        app.mode = Mode::ConfirmHarness(HarnessConfirm::Quit);
        let text: String = render_app(&app, 120, 30)
            .content()
            .iter()
            .map(|c| c.symbol())
            .collect();
        assert!(text.contains("will be terminated"), "got: {text}");
        assert!(!text.contains("keep running"), "got: {text}");
    }

    #[test]
    fn quit_popup_all_background_sessions_says_survives_only() {
        let mut app = test_app();
        app.harness
            .reconcile("claude", &[("1".into(), "o/r#1".into())]);
        app.mode = Mode::ConfirmHarness(HarnessConfirm::Quit);
        let text: String = render_app(&app, 120, 30)
            .content()
            .iter()
            .map(|c| c.symbol())
            .collect();
        assert!(
            !text.contains("terminated"),
            "a bg_dispatch session survives quit — must never be called terminated: {text}"
        );
        assert!(text.contains("keep running"), "got: {text}");
    }

    #[test]
    fn quit_popup_mixed_sessions_groups_both_fates() {
        let mut app = test_app();
        app.harness
            .register("o/r#1".into(), "opencode".into(), String::new());
        app.harness
            .reconcile("claude", &[("1".into(), "o/r#2".into())]);
        app.mode = Mode::ConfirmHarness(HarnessConfirm::Quit);
        let text: String = render_app(&app, 120, 30)
            .content()
            .iter()
            .map(|c| c.symbol())
            .collect();
        assert!(text.contains("will be terminated"), "got: {text}");
        assert!(text.contains("keep running"), "got: {text}");
    }

    #[test]
    fn kill_popup_warns_when_the_session_is_adopted() {
        let mut app = test_app();
        app.harness
            .reconcile("claude", &[("1".into(), "o/r#1".into())]);
        let id = app.harness.sessions[0].id;
        app.mode = Mode::ConfirmHarness(HarnessConfirm::Kill(id));
        let text: String = render_app(&app, 120, 30)
            .content()
            .iter()
            .map(|c| c.symbol())
            .collect();
        assert!(text.contains("Adopted"), "got: {text}");
    }

    #[test]
    fn kill_popup_is_silent_for_a_directly_launched_session() {
        let mut app = test_app();
        let id = app
            .harness
            .register("o/r#1".into(), "opencode".into(), String::new());
        app.mode = Mode::ConfirmHarness(HarnessConfirm::Kill(id));
        let text: String = render_app(&app, 120, 30)
            .content()
            .iter()
            .map(|c| c.symbol())
            .collect();
        assert!(!text.contains("Adopted"), "got: {text}");
    }

    /// The help popup's text: the session table over a session, otherwise the
    /// viewer's keys page (#184).
    fn rendered_help(in_session: bool) -> String {
        use crate::tui::app::HelpTopic;
        use ratatui::Terminal;
        use ratatui::backend::TestBackend;

        // Tall enough that the viewer's 80% height holds the whole key table.
        let backend = TestBackend::new(60, 80);
        let mut terminal = Terminal::new(backend).unwrap();
        let mut app = test_app();
        if in_session {
            app.open_session_help();
        } else {
            app.open_help(HelpTopic::Keys);
        }
        terminal
            .draw(|f| {
                if in_session {
                    draw_session_help(f, &Theme::default());
                } else {
                    super::super::help::draw_help(f, &app, &Theme::default(), HelpTopic::Keys);
                }
            })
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
    fn help_popup_renders_version() {
        assert!(
            rendered_help(false).contains(concat!("v", env!("CARGO_PKG_VERSION"))),
            "version not found in help popup"
        );
    }

    #[test]
    fn help_from_a_session_documents_the_f12_chords() {
        // The gap #132 closes: these chords existed only in the README, so
        // `F12 ?` inside a session answered a question nobody had asked.
        let text = rendered_help(true);
        for chord in ["F12 d", "F12 s", "F12 k", "F12 n", "F12 F12"] {
            assert!(text.contains(chord), "{chord} missing from: {text}");
        }
        assert!(
            text.contains("every key goes to the agent"),
            "the session table must lead with why the chords exist: {text}"
        );
    }

    #[test]
    fn help_from_the_list_keeps_the_list_keys() {
        let text = rendered_help(false);
        assert!(text.contains("new issue"), "got: {text}");
        assert!(text.contains("find in the list"), "got: {text}");
    }

    #[test]
    fn the_two_help_tables_do_not_bleed_into_each_other() {
        // A session forwards `n` and `/` to the agent, so offering them as
        // app keys inside a session would be actively wrong.
        let session = rendered_help(true);
        assert!(!session.contains("new issue"), "got: {session}");
        assert!(!session.contains("text search"), "got: {session}");

        let list = rendered_help(false);
        assert!(!list.contains("F12 d"), "got: {list}");
    }

    #[test]
    fn help_popup_versions_both_tables() {
        assert!(rendered_help(true).contains(concat!("v", env!("CARGO_PKG_VERSION"))));
    }

    // ----------------------------------------------------------------------
    // Characterisation goldens (issue #87).
    //
    // These pin what the screen actually looks like today, so the refactor
    // phases that follow have something to preserve. They read geometry back
    // out of the rendered buffer rather than recomputing it from the same
    // constants the renderer used — a test that repeats the production
    // arithmetic proves only that the arithmetic was copied correctly.
    //
    // Do not edit these to make a refactor pass. A golden that needs to
    // change means behaviour changed; investigate that first.

    #[test]
    fn golden_filter_select_popup() {
        let app = picker_app(Mode::SelectField(FilterField::Repo));
        let popup = popup_box(&render_app(&app, 100, 30));

        assert_eq!(popup.width, 50, "filter select popup width");
        let text = popup.text();
        // Field name comes from FilterField::Repo.label().
        assert!(
            text.contains("select repo (type to filter · Enter picks"),
            "title missing: {text}"
        );
        // Filter pickers label the clear entry "clear".
        assert!(text.contains("— clear —"), "clear entry missing: {text}");
        assert!(text.contains("alpha"), "options missing: {text}");
        // Single-select draws no checkbox marks.
        assert!(!text.contains("[ ]"), "unexpected multi marks: {text}");
    }

    #[test]
    fn golden_filter_select_multi_popup() {
        let mut app = picker_app(Mode::SelectFieldMulti(FilterField::Priority));
        app.picker.multi_selected.insert(2); // "beta"
        let popup = popup_box(&render_app(&app, 100, 30));

        assert_eq!(popup.width, 50, "filter multi popup width");
        let text = popup.text();
        assert!(
            text.contains("select priority (type filters · Space cycles"),
            "title missing: {text}"
        );
        assert!(text.contains("[x] beta"), "checked mark missing: {text}");
        assert!(text.contains("[ ] alpha"), "unchecked mark missing: {text}");
    }

    #[test]
    fn the_filter_picker_marks_excludes_and_explains_the_marks() {
        let mut app = picker_app(Mode::SelectFieldMulti(FilterField::Label));
        app.picker.multi_selected.insert(1); // "alpha"
        app.picker.excluded.insert(2); // "beta"
        let text = popup_box(&render_app(&app, 100, 30)).text();
        assert!(text.contains("[x] alpha"), "include missing: {text}");
        assert!(text.contains("[-] beta"), "exclude missing: {text}");
        assert!(
            text.contains("[x] has any of these · [-] has none of these"),
            "legend missing: {text}"
        );
    }

    /// A list taller than the frame keeps the highlighted row on screen, with
    /// and without the type-ahead row above the options (#285).
    #[test]
    fn a_long_picker_scrolls_to_the_highlight() {
        let mut app = picker_app(Mode::SelectFieldMulti(FilterField::Label));
        app.picker
            .start((0..60).map(|i| format!("label-{i:02}")).collect(), 59);
        let text = popup_box(&render_app(&app, 100, 30)).text();
        assert!(text.contains("label-59"), "end not visible: {text}");
        assert!(!text.contains("label-00"), "did not scroll: {text}");

        app.picker.filter_push('l');
        app.picker.idx = 59;
        let text = popup_box(&render_app(&app, 100, 30)).text();
        assert!(text.contains("label-59"), "end not visible: {text}");
    }

    #[test]
    fn golden_priority_set_popup() {
        let app = picker_app(Mode::PrioritySet);
        let popup = popup_box(&render_app(&app, 100, 30));

        assert_eq!(popup.width, 50, "priority popup width");
        let text = popup.text();
        assert!(
            text.contains("set priority (type to filter · Enter sets"),
            "title missing: {text}"
        );
        assert!(!text.contains("[ ]"), "unexpected multi marks: {text}");
    }

    #[test]
    fn golden_priority_set_popup_names_what_an_inferred_rank_means() {
        let mut app = picker_app(Mode::PrioritySet);
        app.picker
            .start(vec!["\u{2014}".into(), "P1".into(), "blocker".into()], 1);
        app.merge_label_ranks(
            [
                ("P1".to_string(), Some(3)),
                ("blocker".to_string(), Some(4)),
            ]
            .into(),
        );
        let text = popup_box(&render_app(&app, 100, 30)).text();

        // Padded to the widest ranked option so the words share a column.
        assert!(text.contains("P1       high"), "rank word missing: {text}");
        assert!(
            text.contains("blocker  urgent"),
            "rank words must line up in one column: {text}"
        );
    }

    #[test]
    fn golden_priority_filter_popup_lists_an_inferred_label_without_a_rank_word() {
        use crate::provider::types::{Label, RepoIssues};

        let mut app = picker_app(Mode::SelectFieldMulti(FilterField::Priority));
        app.set_data(vec![RepoIssues {
            repo: "r".into(),
            repo_url: "u".into(),
            issues: vec![issue(vec![
                Label {
                    name: "priority:low".into(),
                    ..Default::default()
                },
                Label {
                    name: "P0".into(),
                    ..Default::default()
                },
            ])],
        }]);
        app.merge_label_ranks([("P0".to_string(), Some(4))].into());
        let options = app.compute_multi_options(FilterField::Priority);
        app.picker.start(options, 0);
        let text = popup_box(&render_app(&app, 100, 30)).text();

        assert!(text.contains("[ ] low"), "convention entry missing: {text}");
        assert!(text.contains("[ ] P0"), "inferred entry missing: {text}");
        // Ordering carries the rank here, and the rows already have marks;
        // the `p` picker's annotation would only add noise.
        assert!(
            !text.contains("P0  urgent") && !text.contains("P0 urgent"),
            "no rank word on the filter picker: {text}"
        );
    }

    #[test]
    fn golden_priority_set_popup_leaves_convention_labels_bare() {
        let mut app = picker_app(Mode::PrioritySet);
        app.picker
            .start(vec!["\u{2014}".into(), "priority:high".into()], 1);
        let text = popup_box(&render_app(&app, 100, 30)).text();

        assert!(text.contains("priority:high"), "option missing: {text}");
        assert!(
            !text.contains("priority:high  high"),
            "the convention says what it means; no annotation: {text}"
        );
    }

    #[test]
    fn golden_confirm_priority_popup_names_every_removal() {
        let mut app = confirm_app(crate::provider::types::IssueState::Open);
        app.pending_priority = Some(crate::tui::app::PendingPriority {
            target: app.target_of("id"),
            pick: Some("P1".into()),
            removes: vec!["blocker".into(), "sev2".into()],
            names: vec!["bug".into(), "P1".into()],
            labels: Vec::new(),
        });
        app.mode = Mode::ConfirmPriority;
        let text = popup_box(&render_app(&app, 100, 30)).text();

        assert!(text.contains("set priority"), "title missing: {text}");
        assert!(text.contains("set P1 on r#114?"), "subject missing: {text}");
        assert!(
            text.contains("Removes: blocker, sev2"),
            "every removal must be named: {text}"
        );
        assert!(text.contains("[ Yes ]"), "buttons missing: {text}");
    }

    #[test]
    fn golden_confirm_priority_popup_says_clear_when_nothing_is_picked() {
        let mut app = confirm_app(crate::provider::types::IssueState::Open);
        app.pending_priority = Some(crate::tui::app::PendingPriority {
            target: app.target_of("id"),
            pick: None,
            removes: vec!["blocker".into()],
            names: vec!["bug".into()],
            labels: Vec::new(),
        });
        app.mode = Mode::ConfirmPriority;
        let text = popup_box(&render_app(&app, 100, 30)).text();

        assert!(
            text.contains("clear the priority on r#114?"),
            "clear wording missing: {text}"
        );
        assert!(text.contains("Removes: blocker"), "removal missing: {text}");
    }

    #[test]
    fn golden_labels_set_popup() {
        let mut app = picker_app(Mode::LabelsSet);
        app.picker.multi_selected.insert(1); // "alpha"
        let popup = popup_box(&render_app(&app, 100, 30));

        assert_eq!(popup.width, 50, "labels popup width");
        let text = popup.text();
        assert!(
            text.contains("set labels (type to filter · Space toggles"),
            "title missing: {text}"
        );
        assert!(text.contains("[x] alpha"), "checked mark missing: {text}");
    }

    #[test]
    fn golden_pr_picker_popup() {
        let app = picker_app(Mode::PrPicker);
        let popup = popup_box(&render_app(&app, 100, 30));

        // The PR picker is the one wider popup.
        assert_eq!(popup.width, 60, "PR picker popup width");
        let text = popup.text();
        assert!(
            text.contains("linked PRs (type to filter · Enter picks · Esc cancels)"),
            "title missing: {text}"
        );
    }

    #[test]
    fn golden_issue_form_select_popup() {
        let mut app = picker_app(Mode::IssueFormSelect(4));
        app.issue_form = Some(IssueForm::new("repo".into()));
        let popup = popup_box(&render_app(&app, 100, 30));

        assert_eq!(popup.width, 50, "form select popup width");
        let text = popup.text();
        // Field name comes from ISSUE_FORM_FIELDS[4], with no "select" prefix.
        assert!(text.contains(" type ("), "title missing: {text}");
        assert!(
            text.contains("type filters · Enter picks · Esc cancels"),
            "single-select hint missing: {text}"
        );
        // Form pickers label the clear entry "none", not "clear".
        assert!(text.contains("— none —"), "none entry missing: {text}");
        assert!(!text.contains("— clear —"), "wrong clear label: {text}");
    }

    #[test]
    fn golden_issue_form_multi_popup() {
        let mut app = picker_app(Mode::IssueFormMulti(3));
        app.issue_form = Some(IssueForm::new("repo".into()));
        app.picker.multi_selected.insert(3); // "gamma"
        let popup = popup_box(&render_app(&app, 100, 30));

        assert_eq!(popup.width, 50, "form multi popup width");
        let text = popup.text();
        assert!(
            text.contains(" labels (type filters · Space toggles"),
            "title missing: {text}"
        );
        assert!(text.contains("[x] gamma"), "checked mark missing: {text}");
    }

    /// Pickers are centred on the frame and sized to their content: one row
    /// per option plus the two border rows.
    #[test]
    fn golden_picker_is_centred_and_sized_to_content() {
        let popup = popup_box(&render_app(
            &picker_app(Mode::SelectField(FilterField::Repo)),
            100,
            30,
        ));
        // 4 options + 2 borders.
        assert_eq!(popup.height, 6, "picker height");
        assert_eq!(popup.width, 50, "picker width");
        assert_eq!(popup.x, (100 - popup.width) / 2, "picker not centred in x");
        assert_eq!(popup.y, (30 - popup.height) / 2, "picker not centred in y");
    }

    /// Picker titles are longer than the popups are wide, so the border
    /// clips them. That clipping is the current appearance and any change to
    /// popup width or title wording moves it.
    #[test]
    fn golden_picker_titles_clip_at_the_border() {
        let cases = [
            (
                Mode::SelectField(FilterField::Repo),
                "┌ select repo (type to filter · Enter picks · Esc┐",
            ),
            (
                Mode::PrioritySet,
                "┌ set priority (type to filter · Enter sets · Esc┐",
            ),
        ];
        for (mode, want) in cases {
            let popup = popup_box(&render_app(&picker_app(mode), 100, 30));
            assert_eq!(popup.rows[0], want, "clipped title for {mode:?}");
        }

        // The PR picker is wide enough that its title is not clipped.
        let popup = popup_box(&render_app(&picker_app(Mode::PrPicker), 100, 30));
        assert!(
            popup.rows[0].contains("Esc cancels) "),
            "PR picker title unexpectedly clipped: {}",
            popup.rows[0]
        );
    }

    #[test]
    fn golden_picker_type_ahead_filter_row() {
        let mut app = picker_app(Mode::SelectField(FilterField::Repo));
        app.picker.filter_push('a');
        app.picker.filter_push('l');
        let popup = popup_box(&render_app(&app, 100, 30));

        let text = popup.text();
        assert!(text.contains("/ al"), "filter row missing: {text}");
        assert!(text.contains("alpha"), "match missing: {text}");
        assert!(!text.contains("beta"), "non-match still shown: {text}");
    }

    #[test]
    fn golden_picker_reports_empty_and_no_match_distinctly() {
        let mut empty = test_app();
        empty.picker.start(vec![], 0);
        empty.mode = Mode::SelectField(FilterField::Repo);
        assert!(
            popup_box(&render_app(&empty, 100, 30))
                .text()
                .contains("nothing available")
        );

        let mut no_match = picker_app(Mode::SelectField(FilterField::Repo));
        no_match.picker.filter_push('z');
        assert!(
            popup_box(&render_app(&no_match, 100, 30))
                .text()
                .contains("no matches")
        );
    }

    // ---- PR summary row model -------------------------------------------
}
