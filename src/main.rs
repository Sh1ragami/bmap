mod app;
mod gitdata;
mod graph;
mod ui;
mod util;

use anyhow::Result;
use clap::{ArgAction, Parser};

#[derive(Debug, Clone, Parser)]
#[command(name = "bmap", version, about = "Branch map (TUI): visualize branches/merges", disable_help_subcommand = true)]
pub struct Cli {
    /// Path to the git repository (defaults to current directory)
    #[arg(long)]
    pub repo: Option<String>,
    /// Only include commits since this time. Accepts YYYY-MM-DD, RFC3339, or relative like "90d", "3 months ago"
    #[arg(long)]
    pub since: Option<String>,

    /// Filter commits by author (glob). Example: "Alice*"
    #[arg(long)]
    pub author: Option<String>,

    /// Only include refs whose name matches this glob (e.g. "feat/*")
    #[arg(long)]
    pub branch: Option<String>,

    /// Consider local branches stale if tip older than N days (toggle in UI with 'o')
    #[arg(long, default_value_t = 90)]
    pub stale_days: u32,

    /// Limit maximum commits to load
    #[arg(long, default_value_t = 5000)]
    pub limit: usize,

    /// Compact rendering (tighter rows)
    #[arg(long, action = ArgAction::SetTrue)]
    pub compact: bool,

    /// Purge terminal scrollback on start (prevents viewing previous output while running)
    #[arg(long, action = ArgAction::SetTrue)]
    pub purge_scrollback: bool,

    /// Hide lane guide lines (no ASCII graph)
    #[arg(long, action = ArgAction::SetTrue)]
    pub no_graph: bool,
}

fn main() -> Result<()> {
    let cli = Cli::parse();
    let mut app = app::App::new(cli)?;
    app.run()
}
