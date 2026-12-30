//! The async event loop and every key handler.
//!
//! `mod.rs` owns the loop itself — the `tokio::select!` over terminal events,
//! the channel of `AppEvent`s from background tasks, and the auto-refresh
//! ticker. Work spawned onto tasks lives in `spawn`, and the per-mode key
//! handlers live under `keys/`.

use anyhow::Result;
use crossterm::event::{Event, EventStream, KeyEventKind};
use futures::StreamExt;
use ratatui::DefaultTerminal;
use tokio::sync::mpsc;

use crate::provider::Provider;
use crate::provider::error::RATE_LIMIT_MSG_PREFIX;
use crate::provider::types::{Comment, FormOptions, Issue, PrLookup, PrRef, RepoIssues, RepoLabel};

use super::app::{
    App, Mode, SessionId, inferred_priority_set_options, priority_set_options,
    repo_uses_priority_convention,
};
use super::harness::{HarnessRegistry, HarnessSettings, list_bg_sessions};
use super::theme::Theme;
use super::ui;

mod cache_io;
mod keys;
mod persist;
mod spawn;

use crate::tui::app::outside::SubIssueScope;
use keys::{HarnessCtx, handle_key};
use spawn::{
    AfterMutation, refetch_if_widened, spawn_comments, spawn_fetch, spawn_filtered_fetch,
    spawn_label_ranks, spawn_org_refresh, spawn_priority_ranks, spawn_project_work,
    spawn_readiness, spawn_repo_runs, spawn_runs, spawn_semantic_search, spawn_sub_issue_batch,
    spawn_sub_issues,
};

pub enum AppEvent {
    Data(Result<Vec<RepoIssues>, String>),
    /// One issue refetched by `r` (#229); `Ok(None)` means it is gone.
    IssueRefreshed {
        issue_id: String,
        number: u64,
        result: Result<Option<Box<Issue>>, String>,
    },
    /// One repo refetched by `r` on its header, or as the filtered scope
    /// (#229); `Ok(None)` means it is gone, archived or has issues disabled.
    RepoRefreshed {
        repo: String,
        result: Result<Option<RepoIssues>, String>,
    },
    /// Outside sub-issues for one batch of parents (#261); `Ok(None)` when the
    /// backend can't fetch them.
    SubIssues {
        batch: crate::tui::app::outside::SubIssueBatch,
        result: Result<Option<Vec<crate::provider::types::SubIssues>>, String>,
    },
    /// The org's repo names, fetched for the move picker (#230).
    RepoNames {
        org: String,
        result: Result<Vec<String>, String>,
    },
    /// The org's open projects, fetched for the project filter's picker
    /// (#286).
    ProjectList {
        org: String,
        result: Result<Vec<crate::provider::types::ProjectRef>, String>,
    },
    /// What project `number` holds, for the project filter (#286).
    ProjectItems {
        org: String,
        number: u64,
        result: Result<crate::provider::types::ProjectItems, String>,
    },
    Comments {
        issue_id: String,
        result: Result<Vec<Comment>, String>,
    },
    /// A mutation that reports nothing back finished; `after` says what has
    /// to follow it. `issue_id` is the issue it targeted (`None` for create,
    /// which reports no id).
    MutationDone {
        msg: String,
        issue_id: Option<String>,
        after: AfterMutation,
    },
    /// An issue-level mutation finished and reported the issue as it now
    /// stands; that one list entry is replaced in place (#196).
    IssuePatched {
        msg: String,
        issue: Box<Issue>,
    },
    /// A move landed (#226): the issue as it is in `target`, which replaces
    /// the copy under `from_id`.
    IssueMoved {
        msg: String,
        from_id: String,
        target: String,
        issue: Box<Issue>,
    },
    /// An issue was created (#249): the issue as the backend reports it,
    /// inserted into `repo`'s group without a refetch. `warning` says what
    /// part of the request did not take (#254), if anything.
    IssueCreated {
        repo: String,
        issue: Box<Issue>,
        warning: Option<String>,
    },
    /// An issue was created but could not be read back (Jira, #249): the
    /// one case that still refetches the org to find it.
    CreatedUnread {
        repo: String,
        number: u64,
    },
    /// A write failed. `subject` names the issue it was for (`repo#N`), when
    /// there was one — creating an issue has none yet (#294).
    MutationFailed {
        subject: Option<String>,
        error: String,
    },
    /// Per-repo picker options for the new-issue form.
    FormOptions {
        repo: String,
        result: Result<FormOptions, String>,
    },
    /// Repo labels fetched for the set-priority picker.
    PriorityOptions {
        issue_id: String,
        result: Result<Vec<RepoLabel>, String>,
    },
    /// Repo labels fetched for the edit-labels picker.
    LabelOptions {
        issue_id: String,
        result: Result<Vec<RepoLabel>, String>,
    },
    /// A ticket-readiness judgement (#160), keyed by the issue it was asked
    /// about so a late answer cannot be shown against a different ticket.
    Readiness {
        issue_id: String,
        /// The request's hash, the key it is kept under on disk (#226).
        hash: u64,
        result: Result<crate::typesafe::readiness::Readiness, String>,
    },
    /// A semantic search's hits (#158), tagged with the generation it was sent
    /// under so a response overtaken by a newer query is dropped.
    SemanticSearch {
        generation: u64,
        /// Each sent candidate's probability of being about the query; the
        /// app keeps them on disk (#226) and decides the hits.
        result: Result<std::collections::HashMap<String, f64>, String>,
    },
    /// Inferred ranks for the repo labels the set-priority picker fetched
    /// (#162). Carries `labels` so the picker can be built without a second
    /// fetch, and `issue_id` for the same staleness guard as
    /// `PriorityOptions`.
    PriorityRanks {
        issue_id: String,
        labels: Vec<RepoLabel>,
        result: Result<std::collections::HashMap<String, Option<u8>>, String>,
    },
    /// Inferred priority ranks for the loaded labels (#156). Carries the org
    /// it was asked for so a late answer cannot land on a different org.
    LabelRanks {
        org: String,
        result: Result<std::collections::HashMap<String, Option<u8>>, String>,
    },
    /// A resolved reference, fetched for the PR-summary popup. May be an issue
    /// rather than a PR — the shorthand forms cannot tell them apart.
    PrSummary {
        pr: PrRef,
        result: Box<Result<PrLookup, String>>,
    },
    /// A workflow-runs fetch finished (#222), tagged with the generation it was
    /// sent under so one overtaken by a newer fetch is dropped.
    Runs {
        issue_id: String,
        generation: u64,
        result: Box<Result<crate::runs::fetch::RunsUpdate, String>>,
    },
    /// A page read for the repo workflows view finished (#266), tagged with
    /// the generation it was sent under and the pages it covered.
    RepoPages {
        repo: String,
        generation: u64,
        first: u32,
        last: u32,
        result: Box<Result<crate::ci::repo::PagesUpdate, String>>,
    },
    /// A completed run's jobs, read because it was unfolded (#266).
    RepoJobs {
        repo: String,
        generation: u64,
        run_id: i64,
        attempt: u32,
        result: Result<Vec<crate::ci::CiJob>, String>,
    },
    /// The workflows a repo defines, for the filter menu (#266).
    RepoWorkflows {
        repo: String,
        result: Result<Vec<crate::ci::Workflow>, String>,
    },
    /// A harness session produced output. Payload-free by design: the bytes
    /// went straight into that session's parser on its reader thread, so a
    /// noisy agent cannot flood or stall this channel.
    HarnessDirty(SessionId),
    /// A harness child finished.
    HarnessExited {
        id: SessionId,
        code: i32,
    },
}

/// Everything startup hands the event loop, resolved from flags and config in
/// `main` (#232). One struct instead of eleven forwarded arguments.
pub struct RunConfig {
    pub org: String,
    /// Repo filter detected from the clone the app was started in.
    pub initial_repo: Option<String>,
    /// `--all`: want closed issues from the first fetch.
    pub include_closed: bool,
    pub default_collapsed: bool,
    /// Auto-refresh period in seconds; 0 disables it.
    pub refresh_interval: u64,
    pub hide_empty_repos: bool,
    /// Config `restore_layout`: resume where the last session left off, and
    /// save where this one does (#236).
    pub restore_layout: bool,
    /// `--fresh`: start this session clean. Still saves on the way out.
    pub fresh: bool,
    /// Config `cache`: keep a snapshot and Jev answers on disk (#226).
    pub cache: bool,
    /// `--no-cache`: wipe this org's cache before the first load.
    pub no_cache: bool,
    /// The backend's name, recorded in the saved layout: issue ids differ
    /// between backends, so another backend's file is ignored.
    pub provider: String,
    pub copy_format: String,
    pub spinner: crate::tui::spinner::Spinner,
    /// Config problems found at startup, shown until the first keypress.
    pub warnings: Vec<String>,
    pub theme: Theme,
    pub harness: HarnessSettings,
    pub typesafe: crate::typesafe::Consents,
    /// Config `[workflows]`: the repo workflows view's starting state (#271).
    pub workflows: crate::config::WorkflowsConfig,
}

pub async fn run(client: Provider, config: RunConfig) -> Result<()> {
    let terminal = ratatui::init();
    let result = event_loop(terminal, client, config).await;
    ratatui::restore();
    result
}

async fn event_loop(
    mut terminal: DefaultTerminal,
    client: Provider,
    config: RunConfig,
) -> Result<()> {
    let RunConfig {
        org,
        initial_repo,
        include_closed,
        default_collapsed,
        refresh_interval,
        hide_empty_repos,
        restore_layout,
        fresh,
        cache,
        no_cache,
        provider,
        copy_format,
        spinner,
        warnings,
        theme,
        harness: harness_settings,
        typesafe,
        workflows,
    } = config;
    let mut cache_io = cache_io::CacheIo::new(
        cache,
        typesafe.issue_text.is_some(),
        crate::cache::root(),
        provider.clone(),
        client.host(),
        org.clone(),
    );
    let mut saver = persist::LayoutSaver::new(
        restore_layout,
        persist::default_dir(),
        provider,
        org.clone(),
        initial_repo.clone(),
    );
    let mut app = App::new(
        org,
        initial_repo,
        include_closed,
        default_collapsed,
        copy_format,
    );
    app.set_hide_empty_default(hide_empty_repos);
    app.spinner = spinner;
    let mut warnings = warnings;
    warnings.extend(app.repo_runs.set_defaults(&workflows));
    app.config_warning = (!warnings.is_empty()).then(|| warnings.join("; "));
    app.typesafe = typesafe.status;
    app.runs.supported = client.ci().is_some();
    // Before the layout resumes, so a saved project filter is kept (#286).
    app.projects.supported = client.supports_projects();
    if let Some(ci) = client.ci() {
        app.repo_runs.capabilities = ci.capabilities();
    }
    // Resume where the last session left off (#236), before the first fetch so
    // a restored filter also scopes it.
    saver.resume(&mut app, fresh);
    // Adopt any background sessions still running from a previous run — the
    // fix for a session otherwise being lost the moment gh-issues-tui quits.
    // Best-effort: no `claude` on PATH, or the call failing, just means
    // nothing is adopted, not a startup error.
    reconcile_bg_sessions(&mut app, &harness_settings);
    let (tx, mut rx) = mpsc::unbounded_channel::<AppEvent>();
    let mut keys = EventStream::new();
    // The PTYs live here, not on `App` — see `tui::harness`.
    let mut registry = HarnessRegistry::default();

    // Auto-refresh ticker. `interval` fires immediately on first tick, so
    // start one period out; a disabled (0) interval still needs a valid
    // ticker for `select!` — the branch is gated off instead.
    let refresh_enabled = refresh_interval > 0;
    let period = std::time::Duration::from_secs(refresh_interval.max(1));
    let mut refresh = tokio::time::interval_at(tokio::time::Instant::now() + period, period);
    refresh.set_missed_tick_behavior(tokio::time::MissedTickBehavior::Delay);

    // A usable snapshot draws at once (#226), after the layout resumed so the
    // filters it restored decide whether the snapshot covers them. The fetch
    // below always follows: the backend has the last word (ADR 0010).
    if cache_io.start(&mut app, no_cache) {
        spawn_label_ranks(&mut app, typesafe.ranks.as_ref(), &tx);
    }

    // Startup fetches the filtered scope: just the clone's repo when started
    // inside one (#230), otherwise the org.
    spawn_filtered_fetch(&client, &mut app, &tx);

    // A detached agent producing output must not force a re-render of the
    // issue list on every chunk it writes — its bytes are already in its
    // parser either way. Only a dirty *visible* session needs a frame.
    let mut redraw = true;

    // Restored by `Drop` on every exit path out of this function, and by the
    // panic hook in `main` on the ones that never unwind this far.
    let mut title = crate::tui::title::TerminalTitle::new();
    // Extended keys, only while the find prompt is open (#314).
    let mut extended_keys = crate::tui::keyboard::ExtendedKeys::new(std::io::stdout());

    loop {
        // Driven off the drawn state rather than hooked into attach/detach/
        // kill/exit separately: one place to be right, and it cannot drift
        // out of step with what is actually on screen. `sync` is a no-op
        // unless the title really changed, so this costs nothing per frame.
        title.sync(app.harness.active_meta().map(|s| s.issue_ref.as_str()));
        extended_keys.sync(app.mode == Mode::Find);

        app.sync_loading(std::time::Instant::now());
        app.prune_pins(std::time::Instant::now());
        detail_follow(&mut app, &client, &tx);
        // Entering, leaving or moving between repo headers (#266): once per
        // pass, so every way the selection or the pane changes is covered.
        app.repo_runs_follow(std::time::Instant::now());
        app.runs_retarget(std::time::Instant::now());
        if redraw {
            terminal.draw(|f| ui::draw(f, &app, &theme, &registry))?;
        }
        redraw = true;

        // The runs tab's one timer (#222): `App` says when, this branch asks it
        // what. Gated off when nothing is due; the deadline is then unused.
        let runs_due = app.runs.due;
        let runs_timer = tokio::time::sleep_until(
            runs_due.map_or_else(tokio::time::Instant::now, tokio::time::Instant::from_std),
        );
        // The repo workflows view's timer (#266), the same shape.
        let repo_due = app.repo_runs.due;
        let repo_timer = tokio::time::sleep_until(
            repo_due.map_or_else(tokio::time::Instant::now, tokio::time::Instant::from_std),
        );
        // The layout's debounced write (#236), gated off when nothing changed.
        let save_due = saver.due();
        let save_timer =
            tokio::time::sleep_until(save_due.unwrap_or_else(tokio::time::Instant::now));
        // The snapshot's debounced write (#226), gated off when nothing settled.
        let cache_due = cache_io.due();
        let cache_timer =
            tokio::time::sleep_until(cache_due.unwrap_or_else(tokio::time::Instant::now));
        // The refresh indicator's frame clock (#250): ticks only while data is
        // loading and the list is on screen, so an idle app stays silent.
        let animating = app.indicator_animating();
        let frame_timer = tokio::time::sleep(crate::tui::spinner::FRAME);
        // A harness chunk never changes the layout, and arrives at PTY rates.
        let mut layout_may_have_changed = true;

        tokio::select! {
            Some(Ok(ev)) = keys.next() => {
                let mut hx = HarnessCtx {
                    registry: &mut registry,
                    settings: &harness_settings,
                    tx: &tx,
                };
                match ev {
                    Event::Key(key) if key.kind == KeyEventKind::Press => {
                        // A startup config warning is read once (#250).
                        app.config_warning = None;
                        handle_key(&mut app, key, &client, &tx, &mut hx);
                        // Moving the selection onto an issue whose thread is
                        // already cached settles it without any event landing,
                        // so the badge is asked for from here too.
                        spawn_readiness(&mut app, typesafe.issue_text.as_ref(), &tx);
                        // Submitting the filter editor's text field, or a
                        // change that exposes unjudged issues all land here.
                        spawn_semantic_search(&mut app, typesafe.issue_text.as_ref(), &tx);
                        // A filter change that reaches past the loaded data
                        // is served from the snapshot when it can be (#226),
                        // else fetches once (#230).
                        cache_io.widen_from_snapshot(&mut app);
                        refetch_if_widened(&client, &mut app, &tx);
                        // A project chosen, or its picker asked for (#286).
                        spawn_project_work(&client, &mut app, &tx);
                    }
                    // Children need the new size too, or their own TUI keeps
                    // drawing to the old one.
                    Event::Resize(cols, rows) => {
                        resize_sessions(&app, &mut registry, cols, rows);
                    }
                    _ => {}
                }
            }
            Some(msg) = rx.recv() => {
                if let AppEvent::HarnessDirty(id) = &msg {
                    redraw = app.harness.active == Some(*id);
                    layout_may_have_changed = false;
                }
                // Fresh data can bring labels nobody has ranked yet.
                let fresh_data = matches!(msg, AppEvent::Data(Ok(_)));
                handle_app_event(&mut app, msg, &client, typesafe.ranks.as_ref(), &tx);
                if fresh_data {
                    spawn_label_ranks(&mut app, typesafe.ranks.as_ref(), &tx);
                }
                // A landed comment thread is what the readiness judgement waits
                // for; `spawn_readiness` guards the cases where it is not ready.
                spawn_readiness(&mut app, typesafe.issue_text.as_ref(), &tx);
                // Fresh data can bring issues not yet judged for an active query.
                spawn_semantic_search(&mut app, typesafe.issue_text.as_ref(), &tx);
                // A widen held back by a fetch in flight goes out once it lands.
                cache_io.widen_from_snapshot(&mut app);
                refetch_if_widened(&client, &mut app, &tx);
                spawn_project_work(&client, &mut app, &tx);
            }
            _ = refresh.tick(), if refresh_enabled => {
                if app.should_auto_refresh() {
                    app.loading = true;
                    app.auto_refreshing = true;
                    // The org, not the filtered scope, so the snapshot stays
                    // fresh for the next start (ADR 0010).
                    spawn_org_refresh(&client, &mut app, &tx);
                }
            }
            _ = frame_timer, if animating => {
                layout_may_have_changed = false;
            }
            _ = runs_timer, if runs_due.is_some() => {
                if let Some(fetch) = app.runs_tick(std::time::Instant::now()) {
                    spawn_runs(&client, fetch, &tx);
                }
            }
            _ = repo_timer, if repo_due.is_some() => {
                for fetch in app.repo_runs_tick(std::time::Instant::now()) {
                    spawn_repo_runs(&client, fetch, &tx);
                }
            }
            _ = save_timer, if save_due.is_some() => {
                saver.flush();
                layout_may_have_changed = false;
            }
            _ = cache_timer, if cache_due.is_some() => {
                cache_io.flush(&app);
                layout_may_have_changed = false;
            }
        }

        // The saved layout may have had the runs tab showing; that needs the
        // clock, so it waits for the load and happens here (#236).
        app.resume_runs_tab(std::time::Instant::now());
        if layout_may_have_changed {
            // `w` switched org: keep the old view's layout, resume the new one.
            saver.sync_org(&mut app);
            saver.observe(&app, tokio::time::Instant::now());
            // ...and its snapshot and Jev answers (#226).
            if cache_io.sync_org(&mut app) {
                spawn_label_ranks(&mut app, typesafe.ranks.as_ref(), &tx);
            }
        }
        cache_io.observe(&app, tokio::time::Instant::now());

        if app.should_quit {
            saver.finish(&app);
            cache_io.finish(&app);
            // Children die with the process anyway once their PTY closes;
            // doing it explicitly means the terminal is restored after they
            // are gone rather than racing them.
            registry.kill_all();
            return Ok(());
        }
    }
}

/// Ask `claude agents` for sessions still running from a previous launch and
/// register any that match `owner/repo#number` for a configured `bg_dispatch`
/// harness — see `HarnessState::reconcile` for the matching rule. Registered
/// with metadata only; `HarnessCtx::launch`'s `Attach` path opens the actual
/// PTY viewer the first time the session is attached.
fn reconcile_bg_sessions(app: &mut App, settings: &HarnessSettings) {
    let bg_harnesses: Vec<&str> = settings
        .harnesses
        .iter()
        .filter(|(_, cfg)| cfg.bg_dispatch.is_some())
        .map(|(name, _)| name.as_str())
        .collect();
    if bg_harnesses.is_empty() {
        return;
    }
    let Ok(sessions) = list_bg_sessions() else {
        return;
    };
    let named: Vec<(String, String)> = sessions
        .into_iter()
        .filter_map(|s| Some((s.id, s.name?)))
        .collect();
    for harness in bg_harnesses {
        app.harness.reconcile(harness, &named);
    }
}

/// Keep every session's PTY the size of the pane it is drawn into. All
/// sessions render full-frame, so they all take the same size — an inactive
/// one resized now is correct the moment it is attached.
fn resize_sessions(app: &App, registry: &mut HarnessRegistry, cols: u16, rows: u16) {
    let areas = super::layout::harness_areas(ratatui::layout::Rect::new(0, 0, cols, rows));
    let ids: Vec<SessionId> = app.harness.sessions.iter().map(|s| s.id).collect();
    for id in ids {
        registry.resize(id, areas.pane.height, areas.pane.width);
    }
}

pub(crate) fn nav(
    app: &mut App,
    client: &Provider,
    tx: &mpsc::UnboundedSender<AppEvent>,
    action: impl FnOnce(&mut App),
) {
    let prev = app.selected_issue().map(|i| i.id.clone());
    action(app);
    let current = app.selected_issue().map(|i| i.id.clone());
    app.detail.shown.clone_from(&current);
    if !app.detail.open || current == prev {
        return;
    }
    follow_issue(app, client, tx, current);
}

/// Once per loop pass (#276): the detail pane follows a selection that moved
/// without a key — a rebuild under a filter change, a search answer, a
/// refetch — exactly as `nav()` would have. Fires only on a change of issue,
/// so a failed comment read is never retried in a loop.
fn detail_follow(app: &mut App, client: &Provider, tx: &mpsc::UnboundedSender<AppEvent>) {
    let current = app.selected_issue().map(|i| i.id.clone());
    if current == app.detail.shown {
        return;
    }
    app.detail.shown.clone_from(&current);
    if app.detail.open {
        follow_issue(app, client, tx, current);
    }
}

/// Point the open detail pane at `current`: scroll to the top, retarget the
/// runs tab, load the thread.
fn follow_issue(
    app: &mut App,
    client: &Provider,
    tx: &mpsc::UnboundedSender<AppEvent>,
    current: Option<String>,
) {
    app.detail.reset_scroll();
    // Debounced, so walking the list only loads runs where it stops (#222).
    if app.runs_showing() {
        app.runs_follow_selection(std::time::Instant::now());
    }
    // Holding j/k walks a row at a time; `load_comments` keeps that free for
    // issues already fetched this cycle and for issues with no comments (#107).
    match current {
        Some(id) => {
            if let Some(id) = app.load_comments(id) {
                spawn_comments(client, id, tx);
            }
        }
        None => app.detail.comments = None,
    }
}

/// The issue id whose comment thread should be refetched after a mutation
/// completes, when the detail pane is open and showing an issue.
/// A fetch of any scope failed: clear the in-flight flags and say so. A rate
/// limit also sets `rate_limit_error`, which pauses auto-refresh.
fn refresh_failed(app: &mut App, what: &str, e: &str) {
    app.loading = false;
    app.auto_refreshing = false;
    // The loaded scope stays what the last *successful* fetch asked for.
    app.finish_fetch(false);
    if e.starts_with(RATE_LIMIT_MSG_PREFIX) {
        app.rate_limit_error = Some(e.to_string());
        app.status = Some(format!("{what} failed — {e}"));
    } else {
        app.status = Some(format!("{what} failed: {e}"));
    }
}

/// Open the move picker over [`App::move_targets`], or say there is nowhere
/// to move to. Shared by `m` and the repo-list answer it may wait for.
pub(crate) fn open_move_targets(app: &mut App) {
    let targets = app.move_targets();
    if targets.is_empty() {
        app.status = Some("no other repo to move this issue to".into());
    } else {
        app.open_move_picker(targets);
    }
}

pub(crate) fn comments_refresh_target(app: &App) -> Option<String> {
    if !app.detail.open {
        return None;
    }
    app.selected_issue().map(|i| i.id.clone())
}

/// The thread to refetch after a comment write: the issue the write went to
/// (#294), not whichever is selected now, and only while the pane is open.
pub(crate) fn written_thread_refresh(app: &App, written: Option<&str>) -> Option<String> {
    if !app.detail.open {
        return None;
    }
    written.map(str::to_string)
}

/// Open the set-priority picker on `options`, highlighting the issue's
/// current priority label. `options` always holds `\u{2014}` plus at least one
/// label — a list with nothing to pick is handled by [`no_priority_options`].
fn open_priority_picker(app: &mut App, options: Vec<String>) {
    let idx = app
        .selected_issue()
        .and_then(|i| i.priority_label())
        .and_then(|l| options.iter().position(|o| o.eq_ignore_ascii_case(&l.name)))
        .unwrap_or(0);
    app.status = None;
    app.picker.start(options, idx);
    app.mode = Mode::PrioritySet;
}

/// The repo offers nothing to set. Same message whether or not inference ran:
/// a repo with no rankable label has no `priority:*` label either, and the
/// wording should not turn into a report on the model.
fn no_priority_options(app: &mut App) {
    app.status = Some("no priority:* labels on this repo".into());
    app.picker.priority_issue = None;
}

/// Open the picker over the repo's ranked labels (#162), or say there are none.
fn open_inferred_priority_picker(app: &mut App, labels: &[RepoLabel]) {
    let options = inferred_priority_set_options(labels, &app.label_rank);
    if options.len() == 1 {
        no_priority_options(app);
    } else {
        open_priority_picker(app, options);
    }
}

pub(crate) fn handle_app_event(
    app: &mut App,
    msg: AppEvent,
    client: &Provider,
    ranker: Option<&crate::typesafe::Client>,
    tx: &mpsc::UnboundedSender<AppEvent>,
) {
    // Harness events never touch the API, so they must not disturb the
    // rate-limit display or be counted as an interaction.
    match msg {
        // Output already went into the parser on the reader thread; the redraw
        // at the top of the loop is the whole response.
        AppEvent::HarnessDirty(_) => return,
        AppEvent::HarnessExited { id, code } => {
            app.harness.mark_exited(id, code);
            // The PTY stays until the session is dismissed — that frozen
            // screen is the agent's summary of what it did.
            if let Some(session) = app.harness.get(id) {
                app.status = Some(format!("{} exited ({code})", session.issue_ref));
            }
            return;
        }
        _ => {}
    }

    // Pull rate limit state from client after any API interaction.
    app.rate_limit = client.rate_limit();
    app.runs.budget = client.ci().and_then(|ci| ci.rate_limit());

    match msg {
        AppEvent::Runs {
            issue_id,
            generation,
            result,
        } => app.apply_runs(
            &issue_id,
            generation,
            *result,
            chrono::Utc::now(),
            std::time::Instant::now(),
        ),
        AppEvent::RepoPages {
            repo,
            generation,
            first,
            last,
            result,
        } => app.apply_repo_pages(
            &repo,
            generation,
            (first, last),
            *result,
            chrono::Utc::now(),
            std::time::Instant::now(),
        ),
        AppEvent::RepoJobs {
            repo,
            generation,
            run_id,
            attempt,
            result,
        } => app.apply_repo_jobs(&repo, generation, run_id, attempt, result),
        AppEvent::RepoWorkflows { repo, result } => app.apply_repo_workflows(&repo, result),
        AppEvent::Data(Ok(repos)) => {
            app.rate_limit_error = None;
            // First load of an org says "loaded"; every later one names its
            // scope like the one-repo and one-issue refreshes do (#229).
            let first = app.repos.is_empty();
            app.finish_fetch(true);
            nav(app, client, tx, |app| app.set_data(repos));
            let verb = if app.auto_refreshing {
                "auto-refreshed org:"
            } else if first {
                "loaded"
            } else {
                "refreshed org:"
            };
            app.auto_refreshing = false;
            app.status = Some(format!(
                "{verb} {} issues across {} repos",
                app.repos.iter().map(|r| r.issues.len()).sum::<usize>(),
                app.repos.len()
            ));
            spawn_sub_issues(client, app, SubIssueScope::All, tx);
        }
        AppEvent::SubIssues { batch, result } => match result {
            Ok(Some(answer)) => {
                let mut next = None;
                nav(app, client, tx, |app| {
                    next = app.apply_sub_issues(&batch, answer);
                });
                if let Some(next) = next {
                    spawn_sub_issue_batch(client, next, tx);
                }
            }
            Ok(None) => {}
            Err(e) => app.status = Some(format!("sub-issues failed: {e}")),
        },
        AppEvent::LabelRanks { org, result } => app.apply_label_ranks(&org, result),
        AppEvent::Readiness {
            issue_id,
            hash,
            result,
        } => app.apply_readiness(issue_id, hash, result),
        AppEvent::SemanticSearch { generation, result } => {
            app.apply_semantic_search(generation, result)
        }
        AppEvent::Data(Err(e)) => refresh_failed(app, "load", &e),
        AppEvent::IssueRefreshed {
            issue_id,
            number,
            result,
        } => match result {
            Ok(Some(issue)) => {
                app.loading = false;
                app.rate_limit_error = None;
                let mut listed = false;
                nav(app, client, tx, |app| listed = app.patch_issue(*issue));
                app.status = Some(if listed {
                    format!("refreshed #{number}")
                } else {
                    format!("refreshed #{number} (no longer listed)")
                });
                // The thread may have moved on too; reload it if it is showing.
                if comments_refresh_target(app).as_deref() == Some(issue_id.as_str()) {
                    app.invalidate_comments(&issue_id);
                    spawn_comments(client, issue_id.clone(), tx);
                }
                spawn_label_ranks(app, ranker, tx);
                spawn_sub_issues(client, app, SubIssueScope::Issue(issue_id), tx);
            }
            Ok(None) => {
                app.loading = false;
                app.rate_limit_error = None;
                nav(app, client, tx, |app| {
                    app.remove_issue(&issue_id);
                });
                app.status = Some(format!("#{number} no longer exists, removed"));
            }
            Err(e) => refresh_failed(app, "refresh", &e),
        },
        AppEvent::RepoRefreshed { repo, result } => match result {
            Ok(fresh) => {
                app.loading = false;
                app.rate_limit_error = None;
                let verb = if app.auto_refreshing {
                    "auto-refreshed"
                } else if app.repos.is_empty() {
                    "loaded"
                } else {
                    "refreshed"
                };
                // A filtered fetch narrowed to this repo becomes the loaded
                // scope; `r` on a header began no fetch, so this is a no-op.
                app.finish_fetch(true);
                app.auto_refreshing = false;
                let gone = fresh.is_none();
                nav(app, client, tx, |app| app.replace_repo(&repo, fresh));
                app.status = Some(if gone {
                    format!("repo {repo} is gone, archived or has issues off, removed")
                } else {
                    format!("{verb} repo {repo} ({})", app.repo_issue_count(&repo))
                });
                spawn_label_ranks(app, ranker, tx);
                spawn_sub_issues(client, app, SubIssueScope::Repo(repo), tx);
            }
            Err(e) => refresh_failed(app, "refresh", &e),
        },
        AppEvent::RepoNames { org, result } => {
            if org != app.org {
                return;
            }
            let waiting = app.picker.move_issue.take();
            match result {
                Ok(names) => app.org_repo_names = Some(names),
                // Not fatal: the loaded and seen repos still make targets.
                Err(e) => app.status = Some(format!("repo list failed: {e}")),
            }
            if waiting.is_some()
                && app.mode == Mode::Normal
                && app.selected_issue().map(|i| i.id.clone()) == waiting
            {
                open_move_targets(app);
            }
        }
        AppEvent::ProjectList { org, result } => app.apply_project_list(&org, result),
        AppEvent::ProjectItems {
            org,
            number,
            result,
        } => nav(app, client, tx, |app| {
            app.apply_project_items(&org, number, result);
        }),
        AppEvent::Comments { issue_id, result } => {
            let is_selected = app.selected_issue().map(|i| i.id.clone()) == Some(issue_id.clone());
            match result {
                // Cached even when the selection has moved on: the thread is
                // still valid for `issue_id`, so navigating back to it should
                // not cost another request. Only the *display* is stale.
                Ok(c) => {
                    app.cache_comments(issue_id, c.clone());
                    if is_selected {
                        app.detail.comments = Some(c);
                        // Keep the selection valid within the new comment count.
                        app.detail.clamp_sel();
                    }
                }
                Err(e) if is_selected => app.status = Some(format!("comments failed: {e}")),
                Err(_) => {}
            }
        }
        AppEvent::MutationDone {
            msg,
            issue_id,
            after,
        } => {
            app.status = Some(msg);
            // Only refetch if we have rate limit budget left.
            let should_fetch = app.rate_limit.is_none_or(|rl| rl.remaining > 0);
            if after == AfterMutation::CommentAdded
                && let Some(id) = &issue_id
            {
                app.bump_comment_count(id);
            }
            if !should_fetch {
                app.rate_limit_error = Some("rate limited — refetch skipped until reset".into());
            } else if let Some(id) = written_thread_refresh(app, issue_id.as_deref()) {
                // The mutation changed the comment thread itself, so the
                // cached copy is known-stale — drop it before refetching.
                app.invalidate_comments(&id);
                spawn_comments(client, id, tx);
            }
        }
        AppEvent::IssuePatched { msg, issue } => {
            let mut listed = false;
            nav(app, client, tx, |app| listed = app.patch_issue(*issue));
            // Unlisted: it left the list under a refetch while the write was
            // in flight; the next refresh settles where it belongs.
            app.status = Some(if listed {
                msg
            } else {
                format!("{msg} (no longer listed)")
            });
            spawn_label_ranks(app, ranker, tx);
        }
        AppEvent::IssueMoved {
            msg,
            from_id,
            target,
            issue,
        } => {
            let mut listed = false;
            nav(app, client, tx, |app| {
                listed = app.apply_move(&from_id, &target, *issue, std::time::Instant::now());
            });
            app.status = Some(if listed {
                msg
            } else {
                format!("{msg} (not shown under the current filters)")
            });
            spawn_label_ranks(app, ranker, tx);
        }
        AppEvent::IssueCreated {
            repo,
            issue,
            warning,
        } => {
            let number = issue.number;
            let mut shown = false;
            nav(app, client, tx, |app| {
                shown = app.insert_created(&repo, *issue, std::time::Instant::now());
            });
            let mut status = if shown {
                format!("created #{number} in {repo}")
            } else {
                format!("created #{number} in {repo} (hidden by filters)")
            };
            if let Some(why) = warning {
                status.push_str(&format!(" \u{2014} not added to project: {why}"));
            }
            app.status = Some(status);
            spawn_label_ranks(app, ranker, tx);
        }
        AppEvent::CreatedUnread { repo, number } => {
            app.status = Some(format!(
                "created #{number} in {repo} — not shown yet, r to refresh"
            ));
            if app.rate_limit.is_none_or(|rl| rl.remaining > 0) && !app.loading {
                app.loading = true;
                spawn_fetch(client, app, tx);
            }
        }
        AppEvent::MutationFailed { subject, error } => {
            if error.starts_with(RATE_LIMIT_MSG_PREFIX) {
                app.rate_limit_error = Some(error.clone());
            }
            app.status = Some(match subject {
                Some(s) => format!("update failed ({s}): {error}"),
                None => format!("update failed: {error}"),
            });
        }
        AppEvent::FormOptions { repo, result } => match result {
            Ok(options) => app.set_form_options(&repo, options),
            Err(e) => {
                // Without options there is no repo id, so the form cannot
                // submit — surface the error; the user can Esc out.
                // The form keeps the error too (#253): the status line is
                // overwritten by the next key.
                if let Some(form) = app.issue_form.as_mut().filter(|f| f.repo == repo) {
                    form.options_error = Some(e.to_string());
                    app.status = Some(format!("form options failed: {e}"));
                }
            }
        },
        AppEvent::PriorityOptions { issue_id, result } => {
            // Stale unless we are still in Normal mode waiting on this
            // issue's options with the selection unmoved.
            if app.mode != Mode::Normal
                || app.picker.priority_issue.as_ref().map(|t| t.id.as_str())
                    != Some(issue_id.as_str())
                || app.selected_issue().is_none_or(|i| i.id != issue_id)
            {
                if app.picker.priority_issue.as_ref().map(|t| t.id.as_str())
                    == Some(issue_id.as_str())
                {
                    app.picker.priority_issue = None;
                }
                return;
            }
            match result {
                Ok(labels) => {
                    // One `priority:*` label anywhere in the repo's list and
                    // this is the pre-inference code path, exactly (#162,
                    // ADR 0003): the convention says what it means, so no
                    // judgement is invited and no confirmation can appear.
                    if repo_uses_priority_convention(&labels) {
                        let options = priority_set_options(&labels);
                        if options.len() == 1 {
                            no_priority_options(app);
                        } else {
                            open_priority_picker(app, options);
                        }
                        return;
                    }
                    // No convention: offer the repo's own ranked labels. The
                    // background pass only sees labels on loaded issues, so
                    // the repo's list can hold names nobody has asked about.
                    let ask = app.label_rank.unranked(&labels);
                    match ranker {
                        Some(r) if !ask.is_empty() && !app.label_rank.has_failed() => {
                            spawn_priority_ranks(r, app.org.clone(), issue_id, labels, ask, tx);
                        }
                        // No ranker, nothing left to ask, or inference failed
                        // this session — open on what is already known, which
                        // may be nothing at all.
                        _ => open_inferred_priority_picker(app, &labels),
                    }
                }
                Err(e) => {
                    app.status = Some(format!("priorities failed: {e}"));
                    app.picker.priority_issue = None;
                }
            }
        }
        AppEvent::PriorityRanks {
            issue_id,
            labels,
            result,
        } => {
            // Same staleness rule as `PriorityOptions`: only useful while
            // that issue's picker is still the one being waited on.
            if app.mode != Mode::Normal
                || app.picker.priority_issue.as_ref().map(|t| t.id.as_str())
                    != Some(issue_id.as_str())
                || app.selected_issue().is_none_or(|i| i.id != issue_id)
            {
                if app.picker.priority_issue.as_ref().map(|t| t.id.as_str())
                    == Some(issue_id.as_str())
                {
                    app.picker.priority_issue = None;
                }
                // The answers are kept even so. They cost a request, and
                // sorting can use them although this picker no longer can.
                if let Ok(ranks) = result {
                    app.merge_label_ranks(ranks);
                }
                return;
            }
            match result {
                Ok(ranks) => {
                    app.merge_label_ranks(ranks);
                    open_inferred_priority_picker(app, &labels);
                }
                Err(e) => {
                    // One failure turns inference off for the session, as in
                    // #156 — a keypress-driven retry storm is worse than
                    // falling back to the pre-inference behaviour.
                    app.label_rank.mark_failed();
                    app.status = Some(format!("priorities failed: {e}"));
                    app.picker.priority_issue = None;
                }
            }
        }
        AppEvent::LabelOptions { issue_id, result } => {
            // Stale unless we are still in Normal mode waiting on this
            // issue's options with the selection unmoved.
            if app.mode != Mode::Normal
                || app.picker.label_issue.as_ref().map(|t| t.id.as_str()) != Some(issue_id.as_str())
                || app.selected_issue().is_none_or(|i| i.id != issue_id)
            {
                if app.picker.label_issue.as_ref().map(|t| t.id.as_str()) == Some(issue_id.as_str())
                {
                    app.picker.label_issue = None;
                }
                return;
            }
            match result {
                Ok(labels) => {
                    if labels.is_empty() {
                        app.status = Some("no labels on this repo".into());
                        app.picker.label_issue = None;
                    } else {
                        let options: Vec<String> = labels.iter().map(|l| l.name.clone()).collect();
                        // Pre-check the issue's current labels.
                        app.picker.multi_selected = app
                            .selected_issue()
                            .expect("checked above")
                            .labels
                            .iter()
                            .filter_map(|l| {
                                options.iter().position(|o| o.eq_ignore_ascii_case(&l.name))
                            })
                            .collect();
                        app.status = None;
                        app.picker.start(options, 0);
                        app.mode = Mode::LabelsSet;
                    }
                }
                Err(e) => {
                    app.status = Some(format!("labels failed: {e}"));
                    app.picker.label_issue = None;
                }
            }
        }
        // Both are fully handled above; listed so a new event cannot be
        // added without the compiler pointing here.
        AppEvent::HarnessDirty(_) | AppEvent::HarnessExited { .. } => {}
        AppEvent::PrSummary { pr, result } => {
            if let Err(e) = result.as_ref() {
                app.status = Some(format!("PR summary failed: {e}"));
            }
            app.pr.set_summary(&pr, *result);
        }
    }
}

pub(crate) fn osc52_copy(text: &str) -> std::io::Result<()> {
    use base64::Engine;
    use std::io::Write;

    let encoded = base64::engine::general_purpose::STANDARD.encode(text);
    let seq = format!("\x1b]52;c;{encoded}\x07");
    let seq = if std::env::var_os("TMUX").is_some() {
        format!("\x1bPtmux;{}\x1b\\", seq.replace('\x1b', "\x1b\x1b"))
    } else {
        seq
    };
    let mut stdout = std::io::stdout();
    stdout.write_all(seq.as_bytes())?;
    stdout.flush()
}

pub(crate) fn split_csv(value: &str) -> Vec<String> {
    value
        .split(',')
        .map(|s| s.trim().to_string())
        .filter(|s| !s.is_empty())
        .collect()
}

/// Items every key-handling and event submodule needs. One place for what
/// was a single import block at the top of the old `event.rs`.
pub(crate) mod prelude {
    pub use chrono::{Datelike, NaiveDate};
    pub use crossterm::event::{KeyCode, KeyEvent, KeyModifiers};
    pub use tokio::sync::mpsc;

    pub use crate::provider::Provider;
    pub use crate::provider::scope::FetchScope;
    pub use crate::provider::types::{Issue, IssueState, PrRef, RepoLabel};
    pub use crate::tui::app::outside::{SubIssueBatch, SubIssueScope};
    pub use crate::tui::app::{
        App, BodyEditor, CommentFocus, ConfirmChoice, DetailGeometry, EditorState, EditorTarget,
        FetchTarget, FieldKind, FilterField, Focus, HarnessConfirm, ISSUE_FORM_CANCEL_ROW,
        ISSUE_FORM_CREATE_ROW, ISSUE_FORM_LABEL_WIDTH, InputKind, InputState, IssueForm,
        LaunchAction, Loaded, Mode, MutationTarget, PendingMove, PendingPriority, ProjectWork,
        RefreshTarget, RepoFetch, RunsFetch, RunsWork, SessionId, TreeRight, issue_form_width,
        options_are_convention, priority_label_set, ranked_label_set,
    };
    pub use crate::tui::harness::{HarnessRegistry, HarnessSettings};
    pub use crate::tui::{layout, ui};

    pub(crate) use super::spawn::*;
    pub(crate) use super::{AppEvent, nav, open_move_targets, osc52_copy, split_csv};
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::provider::scope::FetchScope;
    use crate::provider::types::{Comment, Issue, IssueState, Label, RepoIssues};
    use crate::tui::app::{Loaded, Row};
    use keys::testutil::{app_with_issue, test_client};

    fn stub_comment(body: &str) -> Comment {
        Comment {
            id: "C_1".into(),
            author: "a".into(),
            created_at: chrono::Utc::now(),
            body: body.into(),
        }
    }

    fn send(app: &mut App, event: AppEvent) {
        let client = test_client();
        let (tx, _rx) = mpsc::unbounded_channel::<AppEvent>();
        handle_app_event(app, event, &client, None, &tx);
    }

    #[test]
    fn org_data_says_loaded_first_and_refreshed_org_after() {
        let mut app = App::new("org".into(), None, false, false, String::new());
        let data = || {
            AppEvent::Data(Ok(vec![RepoIssues {
                repo: "r".into(),
                repo_url: "u".into(),
                issues: vec![Issue::fixture("I_1", 1)],
            }]))
        };
        send(&mut app, data());
        assert_eq!(
            app.status.as_deref(),
            Some("loaded 1 issues across 1 repos")
        );
        send(&mut app, data());
        assert_eq!(
            app.status.as_deref(),
            Some("refreshed org: 1 issues across 1 repos")
        );
    }

    #[test]
    fn issue_refreshed_patches_the_issue_in_place() {
        let (mut app, id) = app_with_issue(&[]);
        app.loading = true;
        let mut fresh = Issue::fixture(&id, 1);
        fresh.title = "renamed".into();
        send(
            &mut app,
            AppEvent::IssueRefreshed {
                issue_id: id,
                number: 1,
                result: Ok(Some(Box::new(fresh))),
            },
        );
        assert!(!app.loading);
        assert_eq!(app.repos[0].issues[0].title, "renamed");
        assert_eq!(app.status.as_deref(), Some("refreshed #1"));
    }

    #[test]
    fn issue_refreshed_as_gone_removes_it() {
        let (mut app, id) = app_with_issue(&[]);
        app.loading = true;
        send(
            &mut app,
            AppEvent::IssueRefreshed {
                issue_id: id,
                number: 1,
                result: Ok(None),
            },
        );
        assert!(!app.loading);
        assert!(app.repos[0].issues.is_empty());
        assert_eq!(app.status.as_deref(), Some("#1 no longer exists, removed"));
    }

    #[test]
    fn repo_refreshed_replaces_that_repo_and_reports_its_count() {
        let (mut app, _) = app_with_issue(&[]);
        app.loading = true;
        send(
            &mut app,
            AppEvent::RepoRefreshed {
                repo: "r".into(),
                result: Ok(Some(RepoIssues {
                    repo: "r".into(),
                    repo_url: "u".into(),
                    issues: vec![Issue::fixture("I_1", 1), Issue::fixture("I_2", 2)],
                })),
            },
        );
        assert!(!app.loading);
        assert_eq!(app.repos[0].issues.len(), 2);
        assert_eq!(app.status.as_deref(), Some("refreshed repo r (2)"));
    }

    #[test]
    fn auto_refresh_of_a_repo_says_so_and_clears_the_flag() {
        let (mut app, _) = app_with_issue(&[]);
        app.loading = true;
        app.auto_refreshing = true;
        send(
            &mut app,
            AppEvent::RepoRefreshed {
                repo: "r".into(),
                result: Ok(Some(RepoIssues {
                    repo: "r".into(),
                    repo_url: "u".into(),
                    issues: vec![],
                })),
            },
        );
        assert!(!app.auto_refreshing);
        assert_eq!(app.status.as_deref(), Some("auto-refreshed repo r (0)"));
    }

    #[test]
    fn a_failed_partial_refresh_clears_loading_and_reports() {
        let (mut app, id) = app_with_issue(&[]);
        app.loading = true;
        send(
            &mut app,
            AppEvent::IssueRefreshed {
                issue_id: id,
                number: 1,
                result: Err("boom".into()),
            },
        );
        assert!(!app.loading);
        assert_eq!(app.status.as_deref(), Some("refresh failed: boom"));
        assert_eq!(app.repos[0].issues.len(), 1, "a failure removes nothing");
    }

    /// #233: like every other failure, a failed mutation names its subject.
    #[test]
    fn a_failed_mutation_says_what_failed() {
        let (mut app, _) = app_with_issue(&[]);
        send(
            &mut app,
            AppEvent::MutationFailed {
                subject: None,
                error: "boom".into(),
            },
        );
        assert_eq!(app.status.as_deref(), Some("update failed: boom"));
        send(
            &mut app,
            AppEvent::MutationFailed {
                subject: Some("api#12".into()),
                error: "boom".into(),
            },
        );
        assert_eq!(app.status.as_deref(), Some("update failed (api#12): boom"));
    }

    #[test]
    fn a_rate_limited_partial_refresh_pauses_auto_refresh() {
        let (mut app, _) = app_with_issue(&[]);
        let e = format!("{RATE_LIMIT_MSG_PREFIX} (GraphQL)");
        send(
            &mut app,
            AppEvent::RepoRefreshed {
                repo: "r".into(),
                result: Err(e.clone()),
            },
        );
        assert_eq!(app.rate_limit_error.as_deref(), Some(e.as_str()));
        assert!(!app.should_auto_refresh());
    }

    fn one_repo(issues: Vec<Issue>) -> Vec<RepoIssues> {
        vec![RepoIssues {
            repo: "r".into(),
            repo_url: "u".into(),
            issues,
        }]
    }

    #[test]
    fn a_landed_fetch_becomes_the_loaded_scope() {
        let mut app = App::new("org".into(), None, false, false, String::new());
        let target = Loaded {
            scope: FetchScope {
                assignee: Some("pgmac".into()),
                ..FetchScope::default()
            },
            repo: None,
        };
        app.begin_fetch(target.clone());
        send(&mut app, AppEvent::Data(Ok(one_repo(vec![]))));
        assert_eq!(app.loaded, Some(target));
        assert!(app.pending_fetch.is_none());
    }

    #[test]
    fn a_failed_fetch_leaves_the_loaded_scope_alone() {
        let mut app = App::new("org".into(), None, false, false, String::new());
        app.begin_fetch(Loaded {
            scope: FetchScope::default(),
            repo: None,
        });
        send(&mut app, AppEvent::Data(Err("boom".into())));
        assert_eq!(app.loaded, None);
        assert!(app.pending_fetch.is_none());
    }

    #[test]
    fn a_filtered_repo_fetch_loads_that_repo_but_r_on_a_header_does_not() {
        let (mut app, _) = app_with_issue(&[]);
        let fresh = || {
            Ok(Some(RepoIssues {
                repo: "r".into(),
                repo_url: "u".into(),
                issues: vec![],
            }))
        };
        // `r` on the header: no fetch begun, loaded scope untouched.
        send(
            &mut app,
            AppEvent::RepoRefreshed {
                repo: "r".into(),
                result: fresh(),
            },
        );
        assert_eq!(app.loaded, None);
        // Ctrl+R with an exact filter: begun, so it lands as loaded.
        let target = Loaded {
            scope: FetchScope::default(),
            repo: Some("r".into()),
        };
        app.begin_fetch(target.clone());
        send(
            &mut app,
            AppEvent::RepoRefreshed {
                repo: "r".into(),
                result: fresh(),
            },
        );
        assert_eq!(app.loaded, Some(target));
    }

    #[test]
    fn the_repo_list_opens_the_move_picker_it_was_fetched_for() {
        let (mut app, id) = app_with_issue(&[]);
        app.picker.move_issue = Some(id);
        send(
            &mut app,
            AppEvent::RepoNames {
                org: "org".into(),
                result: Ok(vec!["r".into(), "other".into()]),
            },
        );
        assert_eq!(app.mode, Mode::MovePicker);
        assert_eq!(app.picker.options, vec!["other".to_string()]);
        assert!(app.picker.move_issue.is_none());
    }

    #[test]
    fn a_repo_list_for_another_org_or_a_moved_selection_opens_nothing() {
        let (mut app, id) = app_with_issue(&[]);
        app.picker.move_issue = Some(id);
        send(
            &mut app,
            AppEvent::RepoNames {
                org: "elsewhere".into(),
                result: Ok(vec!["x".into()]),
            },
        );
        assert_eq!(app.mode, Mode::Normal);
        assert!(app.org_repo_names.is_none());

        app.picker.move_issue = Some("I_moved_on".into());
        send(
            &mut app,
            AppEvent::RepoNames {
                org: "org".into(),
                result: Ok(vec!["r".into(), "other".into()]),
            },
        );
        assert_eq!(app.mode, Mode::Normal, "the selection is not that issue");
        assert!(app.org_repo_names.is_some(), "the list is still cached");
    }

    #[tokio::test]
    async fn widening_the_filters_refetches_once() {
        let (mut app, _) = app_with_issue(&[]);
        app.loading = false;
        app.loaded = Some(Loaded {
            scope: FetchScope {
                assignee: Some("pgmac".into()),
                ..FetchScope::default()
            },
            repo: None,
        });
        let client = test_client();
        let (tx, _rx) = mpsc::unbounded_channel::<AppEvent>();
        refetch_if_widened(&client, &mut app, &tx);
        assert!(app.loading);
        assert_eq!(app.status.as_deref(), Some("filters widened, loading…"));
        assert_eq!(
            app.pending_fetch.as_ref().map(|t| t.scope.clone()),
            Some(FetchScope::default())
        );
        // Still loading: a second check starts nothing more.
        app.status = None;
        refetch_if_widened(&client, &mut app, &tx);
        assert_eq!(app.status, None);
    }

    #[test]
    fn data_event_resyncs_detail_pane_when_the_selected_issue_vanishes() {
        let (mut app, _id) = app_with_issue(&[]);
        // A second issue survives the "close" below.
        app.repos[0].issues.push(Issue::fixture("I_2", 2));
        app.rebuild_rows();
        app.selected = app
            .rows
            .iter()
            .position(|row| match row {
                Row::Issue {
                    repo_idx,
                    issue_idx,
                    ..
                } => app.repos[*repo_idx].issues[*issue_idx].id == "I_1",
                Row::RepoHeader { .. }
                | Row::StatusHeader { .. }
                | Row::ProjectPr { .. }
                | Row::Context { .. } => false,
            })
            .expect("I_1 must be a row");
        app.detail.open = true;
        app.detail.body_scroll = 7;
        // Stale thread left over from I_1 — must not survive the resync.
        app.detail.comments = Some(vec![stub_comment("stale from I_1")]);

        let client = test_client();
        let (tx, _rx) = mpsc::unbounded_channel::<AppEvent>();

        // "Close" I_1: the refetch it triggers only ever returns I_2.
        handle_app_event(
            &mut app,
            AppEvent::Data(Ok(vec![RepoIssues {
                repo: "r".into(),
                repo_url: "u".into(),
                issues: vec![Issue::fixture("I_2", 2)],
            }])),
            &client,
            None,
            &tx,
        );

        assert_eq!(app.selected_issue().map(|i| i.id.as_str()), Some("I_2"));
        assert_eq!(
            app.detail.body_scroll, 0,
            "scroll must reset for the new issue"
        );
        // I_2 has comment_count 0, so load_comments settles it to an empty,
        // loaded thread rather than leaving the stale one in place.
        assert_eq!(app.detail.comments.as_ref().map(Vec::len), Some(0));
    }

    /// #276: a filter change moves the cursor without a key handler's
    /// `nav()`, and the loop's `detail_follow` makes the open pane follow —
    /// once, so a pass that finds nothing new leaves the pane alone.
    #[test]
    fn detail_follow_follows_a_cursor_a_filter_moved_once() {
        let (mut app, _id) = app_with_issue(&[]);
        app.repos[0].issues.push(Issue {
            title: "disk".into(),
            ..Issue::fixture("I_2", 2)
        });
        app.rebuild_rows();
        assert_eq!(app.selected_issue().map(|i| i.id.as_str()), Some("I_1"));
        app.detail.open = true;
        app.detail.shown = Some("I_1".into());
        app.detail.body_scroll = 7;
        app.detail.comments = Some(vec![stub_comment("stale from I_1")]);
        let client = test_client();
        let (tx, _rx) = mpsc::unbounded_channel::<AppEvent>();

        app.apply_filter_input(
            crate::tui::app::InputKind::FilterField(crate::tui::app::FilterField::Text),
            "disk",
        );
        assert_eq!(app.selected_issue().map(|i| i.id.as_str()), Some("I_2"));
        detail_follow(&mut app, &client, &tx);

        assert_eq!(app.detail.shown.as_deref(), Some("I_2"));
        assert_eq!(app.detail.body_scroll, 0, "scroll resets for the new issue");
        assert_eq!(app.detail.comments.as_ref().map(Vec::len), Some(0));

        // Nothing changed since: the next pass must not reset the pane again.
        app.detail.body_scroll = 4;
        detail_follow(&mut app, &client, &tx);
        assert_eq!(app.detail.body_scroll, 4);
    }

    /// With the pane closed, `detail_follow` only records the issue, so
    /// opening the pane later does not fire a second follow.
    #[test]
    fn detail_follow_with_the_pane_closed_only_records() {
        let (mut app, _id) = app_with_issue(&[]);
        let client = test_client();
        let (tx, _rx) = mpsc::unbounded_channel::<AppEvent>();
        app.detail.comments = Some(vec![stub_comment("left alone")]);
        detail_follow(&mut app, &client, &tx);
        assert_eq!(app.detail.shown.as_deref(), Some("I_1"));
        assert_eq!(app.detail.comments.as_ref().map(Vec::len), Some(1));
    }

    #[test]
    fn data_event_clears_detail_pane_when_no_issue_survives() {
        let (mut app, _id) = app_with_issue(&[]);
        app.detail.open = true;
        app.detail.comments = Some(vec![stub_comment("stale")]);

        let client = test_client();
        let (tx, _rx) = mpsc::unbounded_channel::<AppEvent>();

        handle_app_event(&mut app, AppEvent::Data(Ok(vec![])), &client, None, &tx);

        assert!(app.selected_issue().is_none());
        assert!(app.detail.comments.is_none());
    }

    #[test]
    fn data_event_leaves_detail_pane_untouched_when_selection_is_unchanged() {
        let (mut app, _id) = app_with_issue(&[]);
        app.detail.open = true;
        app.detail.body_scroll = 3;
        app.detail.comments = Some(vec![stub_comment("still current")]);

        let client = test_client();
        let (tx, _rx) = mpsc::unbounded_channel::<AppEvent>();

        // Same issue comes back on refresh — just a title change.
        let mut refreshed = Issue::fixture("I_1", 1);
        refreshed.title = "updated".into();
        handle_app_event(
            &mut app,
            AppEvent::Data(Ok(vec![RepoIssues {
                repo: "r".into(),
                repo_url: "u".into(),
                issues: vec![refreshed],
            }])),
            &client,
            None,
            &tx,
        );

        assert_eq!(
            app.detail.body_scroll, 3,
            "unrelated selection must not reset scroll"
        );
        assert_eq!(
            app.detail.comments.as_ref().map(|c| c.len()),
            Some(1),
            "unrelated selection must not touch the loaded thread"
        );
        assert_eq!(
            app.detail.comments.as_ref().unwrap()[0].body,
            "still current"
        );
    }

    #[tokio::test]
    async fn a_failed_options_fetch_is_remembered_by_the_form() {
        let (mut app, _) = app_with_issue(&[]);
        app.open_issue_form("r".into());
        let client = test_client();
        let (tx, _rx) = mpsc::unbounded_channel::<AppEvent>();

        handle_app_event(
            &mut app,
            AppEvent::FormOptions {
                repo: "r".into(),
                result: Err("API errors: boom".into()),
            },
            &client,
            None,
            &tx,
        );

        let form = app.issue_form.as_ref().unwrap();
        assert_eq!(form.options_error.as_deref(), Some("API errors: boom"));
        // The status line is still set, but the form no longer relies on it.
        assert!(
            app.status
                .as_deref()
                .unwrap()
                .starts_with("form options failed")
        );
    }

    #[tokio::test]
    async fn a_failed_options_fetch_for_another_repo_is_ignored() {
        let (mut app, _) = app_with_issue(&[]);
        app.open_issue_form("r".into());
        let client = test_client();
        let (tx, _rx) = mpsc::unbounded_channel::<AppEvent>();

        handle_app_event(
            &mut app,
            AppEvent::FormOptions {
                repo: "elsewhere".into(),
                result: Err("API errors: boom".into()),
            },
            &client,
            None,
            &tx,
        );

        assert!(app.issue_form.as_ref().unwrap().options_error.is_none());
    }

    #[tokio::test]
    async fn a_failed_project_add_is_a_warning_on_a_created_issue() {
        let (mut app, _) = app_with_issue(&[]);
        app.loading = false;
        let client = test_client();
        let (tx, _rx) = mpsc::unbounded_channel::<AppEvent>();

        handle_app_event(
            &mut app,
            AppEvent::IssueCreated {
                repo: "r".into(),
                issue: Box::new(Issue::fixture("I_new", 99)),
                warning: Some("token lacks project".into()),
            },
            &client,
            None,
            &tx,
        );

        assert_eq!(
            app.status.as_deref(),
            Some("created #99 in r \u{2014} not added to project: token lacks project")
        );
        // The issue is shown and pinned all the same (#254).
        assert_eq!(app.selected_issue().map(|i| i.id.as_str()), Some("I_new"));
        assert!(app.pins.contains("I_new"));
        assert!(!app.loading);
    }

    #[tokio::test]
    async fn the_project_warning_follows_the_hidden_by_filters_note() {
        let (mut app, _) = app_with_issue(&[]);
        app.set_text_filter("nothing matches this".into());
        let client = test_client();
        let (tx, _rx) = mpsc::unbounded_channel::<AppEvent>();

        handle_app_event(
            &mut app,
            AppEvent::IssueCreated {
                repo: "r".into(),
                issue: Box::new(Issue::fixture("I_new", 99)),
                warning: Some("boom".into()),
            },
            &client,
            None,
            &tx,
        );

        assert_eq!(
            app.status.as_deref(),
            Some("created #99 in r (hidden by filters) \u{2014} not added to project: boom")
        );
    }

    #[tokio::test]
    async fn a_created_issue_is_inserted_without_a_refetch() {
        let (mut app, _) = app_with_issue(&[]);
        app.loading = false;
        let client = test_client();
        let (tx, _rx) = mpsc::unbounded_channel::<AppEvent>();
        let created = Issue {
            title: "new one".into(),
            ..Issue::fixture("I_new", 99)
        };

        handle_app_event(
            &mut app,
            AppEvent::IssueCreated {
                repo: "r".into(),
                issue: Box::new(created),
                warning: None,
            },
            &client,
            None,
            &tx,
        );

        assert!(!app.loading, "a create must not refetch the org (#249)");
        assert_eq!(app.status.as_deref(), Some("created #99 in r"));
        assert_eq!(app.selected_issue().map(|i| i.id.as_str()), Some("I_new"));
        assert!(app.pins.contains("I_new"));
    }

    #[tokio::test]
    async fn a_created_issue_hidden_by_filters_says_so() {
        let (mut app, _) = app_with_issue(&[]);
        app.loading = false;
        app.set_text_filter("nothing matches this".into());
        let client = test_client();
        let (tx, _rx) = mpsc::unbounded_channel::<AppEvent>();

        handle_app_event(
            &mut app,
            AppEvent::IssueCreated {
                repo: "r".into(),
                issue: Box::new(Issue::fixture("I_new", 99)),
                warning: None,
            },
            &client,
            None,
            &tx,
        );

        assert_eq!(
            app.status.as_deref(),
            Some("created #99 in r (hidden by filters)")
        );
        assert!(app.pins.contains("I_new"), "pinned even while hidden");
    }

    #[tokio::test]
    async fn a_create_that_could_not_be_read_back_refetches_the_org() {
        let (mut app, _) = app_with_issue(&[]);
        app.loading = false;
        let client = test_client();
        let (tx, _rx) = mpsc::unbounded_channel::<AppEvent>();

        handle_app_event(
            &mut app,
            AppEvent::CreatedUnread {
                repo: "r".into(),
                number: 7,
            },
            &client,
            None,
            &tx,
        );

        assert!(app.loading);
        assert_eq!(
            app.status.as_deref(),
            Some("created #7 in r — not shown yet, r to refresh")
        );
    }

    #[tokio::test]
    async fn mutation_done_comment_edit_invalidates_cached_comments() {
        let (mut app, issue_id) = app_with_issue(&[]);
        app.detail.open = true;
        app.comment_cache
            .insert(issue_id.clone(), vec![stub_comment("cached")]);

        let client = test_client();
        let (tx, _rx) = mpsc::unbounded_channel::<AppEvent>();

        handle_app_event(
            &mut app,
            AppEvent::MutationDone {
                msg: "comment updated".into(),
                issue_id: Some(issue_id.clone()),
                after: AfterMutation::CommentEdited,
            },
            &client,
            None,
            &tx,
        );

        assert!(!app.comment_cache.contains_key(&issue_id));
        assert!(!app.loading, "a comment mutation must not refetch the org");
        assert_eq!(app.repos[0].issues[0].comment_count, 0);
    }

    #[tokio::test]
    async fn mutation_done_comment_added_bumps_the_listed_count() {
        let (mut app, issue_id) = app_with_issue(&[]);
        let client = test_client();
        let (tx, _rx) = mpsc::unbounded_channel::<AppEvent>();

        handle_app_event(
            &mut app,
            AppEvent::MutationDone {
                msg: "comment added".into(),
                issue_id: Some(issue_id),
                after: AfterMutation::CommentAdded,
            },
            &client,
            None,
            &tx,
        );

        assert_eq!(app.repos[0].issues[0].comment_count, 1);
        assert!(!app.loading, "a comment mutation must not refetch the org");
    }

    /// The #196 contract: an issue-level mutation patches its one entry and
    /// does not refetch the org — the refetch is what read stale data.
    #[tokio::test]
    async fn issue_patched_replaces_the_entry_without_an_org_refetch() {
        let (mut app, issue_id) = app_with_issue(&["bug"]);
        app.state_filter = crate::tui::app::StateFilter::All;
        app.rebuild_rows();
        let client = test_client();
        let (tx, _rx) = mpsc::unbounded_channel::<AppEvent>();

        let mut patched = app.repos[0].issues[0].clone();
        patched.state = IssueState::Closed;
        patched.labels = vec![Label {
            name: "wontfix".into(),
            color: String::new(),
            rank: None,
        }];
        handle_app_event(
            &mut app,
            AppEvent::IssuePatched {
                msg: "issue closed".into(),
                issue: Box::new(patched),
            },
            &client,
            None,
            &tx,
        );

        let issue = app.selected_issue().expect("still listed under `all`");
        assert_eq!(issue.id, issue_id);
        assert_eq!(issue.state, IssueState::Closed);
        assert_eq!(issue.labels[0].name, "wontfix");
        assert!(!app.loading, "no org refetch after an issue-level mutation");
        assert_eq!(app.status.as_deref(), Some("issue closed"));
    }

    #[tokio::test]
    async fn issue_patched_for_an_unlisted_issue_says_so() {
        let (mut app, _issue_id) = app_with_issue(&[]);
        let client = test_client();
        let (tx, _rx) = mpsc::unbounded_channel::<AppEvent>();

        handle_app_event(
            &mut app,
            AppEvent::IssuePatched {
                msg: "labels updated".into(),
                issue: Box::new(Issue::fixture("I_gone", 9)),
            },
            &client,
            None,
            &tx,
        );

        assert_eq!(
            app.status.as_deref(),
            Some("labels updated (no longer listed)")
        );
        assert_eq!(app.repos[0].issues.len(), 1);
    }

    /// The consent contract for issue text (#160): without `send_issue_text`
    /// (flag off, or no key) nothing is sent and nothing is marked in flight,
    /// so a settled thread does not become a request.
    #[test]
    fn readiness_is_inert_without_the_issue_text_consent() {
        let (mut app, issue_id) = app_with_issue(&["bug"]);
        app.cache_comments(issue_id, Vec::new());
        let (tx, mut rx) = mpsc::unbounded_channel();

        spawn_readiness(&mut app, None, &tx);

        assert!(rx.try_recv().is_err(), "no event may be produced");
        assert!(
            app.begin_readiness().is_some(),
            "nothing may be marked in flight, or the first consented ask would \
             be skipped"
        );
    }

    /// Semantic search is gated on the issue-text consent (#158). Without it
    /// nothing is sent and nothing is marked judged, so the filter stays the substring
    /// match it always was.
    #[test]
    fn semantic_search_is_inert_without_the_issue_text_consent() {
        let (mut app, _id) = app_with_issue(&["bug"]);
        app.set_text_filter("persistent disks becoming unwritable".into());
        let (tx, mut rx) = mpsc::unbounded_channel();

        spawn_semantic_search(&mut app, None, &tx);

        assert!(rx.try_recv().is_err(), "no event may be produced");
        assert!(
            app.begin_semantic_search().is_some(),
            "nothing may be marked judged, or the first consented search would be skipped"
        );
    }

    /// The two consents are independent: the label-rank client is not
    /// permission to send issue text.
    #[test]
    fn the_two_typesafe_consents_are_separate_clients() {
        let both = crate::typesafe::Consents::default();
        assert!(both.ranks.is_none());
        assert!(both.issue_text.is_none());
    }

    /// The consent contract: with no ranker (flag off, or no key) the feature
    /// is inert — no request, and nothing marked in flight, so behaviour is
    /// exactly what it was before inference existed.
    #[test]
    fn label_ranking_is_inert_without_a_ranker() {
        let (mut app, _id) = app_with_issue(&["P0"]);
        let (tx, mut rx) = mpsc::unbounded_channel();
        spawn_label_ranks(&mut app, None, &tx);
        assert!(rx.try_recv().is_err(), "no event may be produced");
        assert!(
            app.begin_rank_inference().is_some(),
            "must not have been marked in flight"
        );
    }

    #[test]
    fn a_label_ranks_event_stamps_the_issue_through_the_handler() {
        let (mut app, _id) = app_with_issue(&["P0"]);
        let client = test_client();
        let (tx, _rx) = mpsc::unbounded_channel();
        app.begin_rank_inference();
        handle_app_event(
            &mut app,
            AppEvent::LabelRanks {
                org: "org".into(),
                result: Ok([("P0".to_string(), Some(4))].into()),
            },
            &client,
            None,
            &tx,
        );
        assert_eq!(app.repos[0].issues[0].priority_rank(), 4);
    }

    #[test]
    fn split_csv_trims_and_drops_empties() {
        assert_eq!(split_csv(" a , b ,, c "), vec!["a", "b", "c"]);
        assert!(split_csv("  ").is_empty());
    }

    #[test]
    fn comments_refresh_target_is_selected_issue_when_pane_open() {
        let (mut app, issue_id) = app_with_issue(&[]);
        app.detail.open = true;
        assert_eq!(comments_refresh_target(&app), Some(issue_id));
    }

    /// #294: after a comment write the thread to refetch is the written
    /// issue's, even when the selection has since moved off it.
    #[test]
    fn a_comment_write_refetches_the_thread_of_the_issue_it_wrote() {
        let (mut app, issue_id) = app_with_issue(&[]);
        app.detail.open = true;
        app.selected = 0; // selection elsewhere: a header
        assert_eq!(comments_refresh_target(&app), None);
        assert_eq!(
            written_thread_refresh(&app, Some(&issue_id)),
            Some(issue_id.clone())
        );
        app.detail.open = false;
        assert_eq!(written_thread_refresh(&app, Some(&issue_id)), None);
    }

    #[test]
    fn comments_refresh_target_none_when_pane_closed() {
        let (mut app, _issue_id) = app_with_issue(&[]);
        app.detail.open = false;
        assert_eq!(comments_refresh_target(&app), None);
    }

    #[test]
    fn comments_refresh_target_none_on_repo_header() {
        let (mut app, _issue_id) = app_with_issue(&[]);
        app.detail.open = true;
        app.selected = 0; // repo header row
        assert_eq!(comments_refresh_target(&app), None);
    }
}
