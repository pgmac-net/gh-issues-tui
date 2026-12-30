mod cache;
mod ci;
mod codespan;
mod config;
mod cwd_repo;
mod github;
mod jira;
mod linear;
mod localtime;
mod provider;
mod runs;
mod tui;
mod typesafe;

use anyhow::Result;
use clap::Parser;

/// Interactive TUI for browsing and managing GitHub issues across an organisation.
#[derive(Parser, Debug)]
#[command(version, about)]
struct Cli {
    /// GitHub organisation to browse. Falls back to `default_org` in the config file.
    #[arg(short, long)]
    org: Option<String>,

    /// GitHub token. Falls back to GITHUB_TOKEN, GH_TOKEN, then `gh auth token`.
    #[arg(long)]
    token: Option<String>,

    /// Issue backend to use. Falls back to `provider` in the config file,
    /// then "github".
    #[arg(long)]
    provider: Option<String>,

    /// Include closed issues in the initial fetch.
    #[arg(long)]
    all: bool,

    /// Auto-refresh interval in seconds (0 disables). Overrides
    /// `refresh_interval` in the config file.
    #[arg(long, value_name = "SECS")]
    refresh: Option<u64>,

    /// Start this session clean instead of resuming the saved layout. The
    /// layout is still saved on the way out.
    #[arg(long)]
    fresh: bool,

    /// Wipe this org's cached snapshot and Jev answers, then start as on a
    /// first run. The cache is rebuilt as you go unless `cache = false`.
    #[arg(long)]
    no_cache: bool,
}

fn install_panic_hook() {
    let original = std::panic::take_hook();
    std::panic::set_hook(Box::new(move |info| {
        // Best-effort terminal restore so the panic message is readable.
        // Before leaving the alternate screen, which the request belongs to.
        tui::keyboard::restore();
        let _ = crossterm::terminal::disable_raw_mode();
        let _ = crossterm::execute!(std::io::stderr(), crossterm::terminal::LeaveAlternateScreen);
        // A hook runs before unwinding, so `TerminalTitle`'s Drop may never be
        // reached — without this the tab keeps an issue's name after a crash.
        tui::title::restore();
        original(info);
    }));
}

#[tokio::main]
async fn main() -> Result<()> {
    let cli = Cli::parse();
    let cfg = config::Config::load()?;

    // Precedence: --org flag → cwd git remote (owner + repo filter) →
    // config default_org. The repo filter only applies when the org being
    // browsed is the detected remote's owner.
    let detected = cwd_repo::detect();
    // Kept for the harness feature (#23): launching an issue in the repo the
    // TUI was started from should use that clone, whatever `workspace_roots`
    // says.
    let cwd_repo = detected.clone();
    let (org, initial_repo) = match (cli.org, detected) {
        (Some(org), Some((owner, repo))) => {
            let filter = owner.eq_ignore_ascii_case(&org).then_some(repo);
            (org, filter)
        }
        (Some(org), None) => (org, None),
        (None, Some((owner, repo))) => (owner, Some(repo)),
        (None, None) => (
            cfg.default_org.clone().ok_or_else(|| {
                anyhow::anyhow!(
                    "no organisation given: pass --org, set default_org in {}, \
                     or run from inside a GitHub repository clone",
                    config::Config::path().display()
                )
            })?,
            None,
        ),
    };

    let theme = cfg.resolve_theme()?;
    // Precedence: --provider flag → config `provider` → "github".
    let provider_name = cli
        .provider
        .or_else(|| cfg.provider.clone())
        .unwrap_or_else(|| "github".into());
    let client = provider::build(&provider_name, cli.token)?;

    let harness = tui::harness::HarnessSettings {
        default_harness: cfg.default_harness.clone(),
        harnesses: cfg.harnesses.clone(),
        workspace_roots: cfg.workspace_roots.clone(),
        cwd_repo,
        cwd: std::env::current_dir().unwrap_or_else(|_| std::path::PathBuf::from(".")),
    };

    // Each dormant unless its own flag is set AND `TYPESAFE_API_KEY` is
    // present (#156 for label names, #160 for issue text).
    let typesafe = typesafe::Consents::from_config(cfg.infer_priority_ranks, cfg.send_issue_text);

    let (spinner, warnings) = tui::spinner::Spinner::from_config(
        cfg.spinner_glyphs.as_deref(),
        cfg.spinner_hue_revolutions,
    );
    // Also on stderr, for the scrollback once the TUI has gone.
    for w in &warnings {
        eprintln!("warning: {w}");
    }

    install_panic_hook();
    tui::run(
        client,
        tui::RunConfig {
            org,
            initial_repo,
            include_closed: cli.all,
            default_collapsed: cfg.default_collapsed,
            refresh_interval: cli.refresh.unwrap_or(cfg.refresh_interval),
            hide_empty_repos: cfg.hide_empty_repos,
            restore_layout: cfg.restore_layout,
            fresh: cli.fresh,
            cache: cfg.cache,
            no_cache: cli.no_cache,
            provider: provider_name,
            copy_format: cfg.copy_format,
            spinner,
            warnings,
            theme,
            harness,
            typesafe,
            workflows: cfg.workflows,
        },
    )
    .await
}
