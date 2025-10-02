use anyhow::Result;

use crate::gitdata;
use crate::ui::Ui;
use crate::util::expand_tilde;
use crate::Cli;

pub struct AppConfig {
    pub stale_days: u32,
    pub compact: bool,
    pub purge_scrollback: bool,
    pub show_graph: bool,
}

pub struct App {
    cfg: AppConfig,
    data: gitdata::Data,
}

impl App {
    pub fn new(cli: Cli) -> Result<Self> {
        let repo_path = expand_tilde(cli.repo.as_deref().unwrap_or("."));
        let (data, _filters) = gitdata::load(
            &repo_path,
            cli.since.as_deref(),
            cli.author.as_deref(),
            cli.branch.as_deref(),
            cli.limit,
            cli.stale_days,
        )?;
        // Default: hide guide lines unless user opts-in via --no-graph=false (i.e., omit flag) or toggles in UI.
        let show_graph = if cli.no_graph { false } else { false };
        Ok(Self { cfg: AppConfig { stale_days: cli.stale_days, compact: cli.compact, purge_scrollback: cli.purge_scrollback, show_graph }, data })
    }

    pub fn run(&mut self) -> Result<()> {
        let mut ui = Ui::new(&self.data, self.cfg.stale_days, self.cfg.compact, self.cfg.purge_scrollback, self.cfg.show_graph);
        ui.run()
    }
}
