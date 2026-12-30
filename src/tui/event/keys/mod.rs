//! Per-mode key handlers. `handle_key` dispatches on `App::mode`; each
//! submodule owns the modes named after it.

use super::prelude::*;

pub(crate) mod confirm;
pub(crate) mod detail;
pub(crate) mod filter;
pub(crate) mod find;
pub(crate) mod form;
pub(crate) mod harness;
pub(crate) mod help;
pub(crate) mod input;
pub(crate) mod move_issue;
pub(crate) mod normal;
pub(crate) mod pr;
pub(crate) mod priority;
pub(crate) mod run_filter;
pub(super) mod shared;
#[cfg(test)]
pub(crate) mod testutil;

use confirm::handle_confirm_key;
use detail::{handle_comment_editor_key, handle_labels_set_key, handle_priority_set_key};
use filter::{
    handle_calendar_key, handle_filter_menu_key, handle_select_field_key,
    handle_select_field_multi_key,
};
use find::handle_find_key;
use form::{handle_form_multi_key, handle_form_select_key, handle_issue_form_key};
pub(crate) use harness::HarnessCtx;
use harness::{
    handle_confirm_harness_key, handle_harness_key, handle_harness_picker_key,
    handle_session_picker_key,
};
use help::handle_help_key;
use input::handle_input_key;
use move_issue::{handle_confirm_move_key, handle_move_picker_key};
use normal::handle_normal_key;
use pr::{handle_pr_picker_key, handle_pr_summary_key};
use priority::handle_confirm_priority_key;
use run_filter::{handle_run_filter_menu_key, handle_run_filter_pick_key};

pub(super) fn handle_key(
    app: &mut App,
    key: KeyEvent,
    client: &Provider,
    tx: &mpsc::UnboundedSender<AppEvent>,
    hx: &mut HarnessCtx,
) {
    // F1 opens help for the current context from every mode but a session,
    // where it belongs to the agent — including the text inputs and popups
    // where `?` is a typed character (#184).
    if key.code == KeyCode::F(1) && app.mode != Mode::Harness {
        app.toggle_help();
        return;
    }
    match app.mode {
        Mode::Normal => handle_normal_key(app, key, client, tx, hx),
        Mode::Harness => handle_harness_key(app, key, hx),
        Mode::HarnessPicker => handle_harness_picker_key(app, key, hx),
        Mode::SessionPicker => handle_session_picker_key(app, key),
        Mode::ConfirmHarness(what) => handle_confirm_harness_key(app, key, what, hx),
        Mode::Input(kind) => handle_input_key(app, key, kind, client, tx),
        Mode::Find => handle_find_key(app, key, client, tx),
        Mode::FilterMenu => handle_filter_menu_key(app, key),
        Mode::SelectField(idx) => handle_select_field_key(app, key, idx),
        Mode::SelectFieldMulti(idx) => handle_select_field_multi_key(app, key, idx),
        Mode::Calendar(idx) => handle_calendar_key(app, key, idx),
        Mode::ConfirmState => handle_confirm_key(app, key, client, tx),
        Mode::IssueForm => handle_issue_form_key(app, key, client, tx),
        Mode::IssueFormSelect(idx) => handle_form_select_key(app, key, idx),
        Mode::IssueFormMulti(idx) => handle_form_multi_key(app, key, idx),
        Mode::CommentEditor => handle_comment_editor_key(app, key, client, tx),
        Mode::PrioritySet => handle_priority_set_key(app, key, client, tx),
        Mode::LabelsSet => handle_labels_set_key(app, key, client, tx),
        Mode::PrPicker => handle_pr_picker_key(app, key, client, tx),
        Mode::PrSummary => handle_pr_summary_key(app, key, client, tx),
        Mode::MovePicker => handle_move_picker_key(app, key),
        Mode::ConfirmMove => handle_confirm_move_key(app, key, client, tx),
        Mode::ConfirmPriority => handle_confirm_priority_key(app, key, client, tx),
        Mode::Help(_) => handle_help_key(app, key),
        Mode::RunFilterMenu => handle_run_filter_menu_key(app, key),
        Mode::RunFilterPick(field) => handle_run_filter_pick_key(app, key, field),
    }
}
