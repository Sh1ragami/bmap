use std::cmp::min;
use std::time::{Duration, Instant};

use anyhow::Result;
use chrono::{Local, Utc};
use crossterm::event::{self, Event as CEvent, KeyCode, KeyEvent, KeyModifiers, MouseEventKind};
use crossterm::event::{DisableMouseCapture, EnableMouseCapture};
use crossterm::terminal::{disable_raw_mode, enable_raw_mode, Clear, ClearType};
use ratatui::backend::CrosstermBackend;
use ratatui::layout::{Constraint, Direction, Layout, Rect};
use ratatui::style::{Color, Modifier, Style};
use ratatui::text::{Line, Span};
use ratatui::widgets::{Block, Borders, Paragraph};
use ratatui::Terminal;
use unicode_width::UnicodeWidthStr;

use crate::gitdata::{Data, RefKind};
use crate::graph::graph_spans;
use crate::util::humanize_ago;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Mode { Normal, SearchInput }

#[derive(Debug, Default)]
pub struct SearchState {
    pub query: String,
}

pub struct UiState {
    pub selected: usize,
    pub scroll: usize,
    pub mode: Mode,
    pub search: SearchState,
    pub stale_days: u32,
    pub compact: bool,
    pub graph_height: usize,
    pub show_graph: bool,
}

impl UiState {
    pub fn new(stale_days: u32, compact: bool, show_graph: bool) -> Self {
        Self { selected: 0, scroll: 0, mode: Mode::Normal, search: SearchState::default(), stale_days, compact, graph_height: 0, show_graph }
    }

    fn ensure_visible(&mut self, total_rows: usize) {
        if self.graph_height == 0 { return; }
        let height = self.graph_height;
        let margin = 1usize.min(height / 2);
        let max_scroll = total_rows.saturating_sub(height);
        if self.scroll > max_scroll { self.scroll = max_scroll; }
        if self.selected < self.scroll.saturating_add(margin) {
            self.scroll = self.selected.saturating_sub(margin);
        }
        if self.selected + 1 + margin > self.scroll + height {
            self.scroll = self.selected + 1 + margin - height;
        }
    }
}

pub struct Ui<'a> {
    pub data: &'a Data,
    pub state: UiState,
    purge_scrollback: bool,
}

impl<'a> Ui<'a> {
    pub fn new(data: &'a Data, stale_days: u32, compact: bool, purge_scrollback: bool, show_graph: bool) -> Self {
        Self { data, state: UiState::new(stale_days, compact, show_graph), purge_scrollback }
    }

    pub fn run(&mut self) -> Result<()> {
        enable_raw_mode()?;
        let mut stdout = std::io::stdout();
        // Optionally purge primary screen scrollback before entering alternate screen
        if self.purge_scrollback {
            crossterm::execute!(stdout, Clear(ClearType::All), Clear(ClearType::Purge))?;
        }
        // Use alternate screen, enable mouse capture, and hide the cursor for a fullscreen TUI
        crossterm::execute!(
            stdout,
            crossterm::terminal::EnterAlternateScreen,
            EnableMouseCapture,
            crossterm::cursor::Hide
        )?;
        let backend = CrosstermBackend::new(stdout);
        let mut terminal = Terminal::new(backend)?;
        terminal.clear()?;
        // Attempt to purge scrollback again inside the alternate screen
        if self.purge_scrollback {
            let _ = crossterm::execute!(
                terminal.backend_mut(),
                Clear(ClearType::All),
                Clear(ClearType::Purge)
            );
        }

        let tick_rate = Duration::from_millis(200);
        let mut last_tick = Instant::now();

        let mut running = true;
        while running {
            terminal.draw(|f| self.draw(f))?;

            let timeout = tick_rate
                .checked_sub(last_tick.elapsed())
                .unwrap_or(Duration::from_secs(0));

            if crossterm::event::poll(timeout)? {
                match event::read()? {
                    CEvent::Key(key) => { running = self.handle_key(key)?; }
                    CEvent::Mouse(me) => {
                        // Map wheel to selection movement to avoid terminal window scroll
                        match me.kind {
                            MouseEventKind::ScrollUp => {
                                if self.state.selected > 0 { self.state.selected -= 1; }
                                self.state.ensure_visible(self.data.nodes.len());
                            }
                            MouseEventKind::ScrollDown => {
                                if self.state.selected + 1 < self.data.nodes.len() { self.state.selected += 1; }
                                self.state.ensure_visible(self.data.nodes.len());
                            }
                            _ => {}
                        }
                    }
                    CEvent::Resize(_, _) => { /* redraw on next tick */ }
                    _ => {}
                }
            }
            if last_tick.elapsed() >= tick_rate { last_tick = Instant::now(); }
        }

        disable_raw_mode()?;
        crossterm::execute!(
            terminal.backend_mut(),
            crossterm::terminal::LeaveAlternateScreen,
            DisableMouseCapture,
            crossterm::cursor::Show
        )?;
        terminal.show_cursor()?;
        Ok(())
    }

    fn draw(&mut self, f: &mut ratatui::Frame<'_>) {
        let size = f.size();
        let details_height = if self.state.compact { 3 } else { 5 };
        let chunks = Layout::default()
            .direction(Direction::Vertical)
            .constraints([
                Constraint::Min(5),
                Constraint::Length(details_height),
            ])
            .split(size);

        self.draw_graph(f, chunks[0]);
        self.draw_details(f, chunks[1]);
    }

    fn draw_graph(&mut self, f: &mut ratatui::Frame<'_>, area: Rect) {
        let nodes = &self.data.nodes;
        if nodes.is_empty() {
            let p = Paragraph::new("No commits found").block(Block::default().borders(Borders::ALL).title("commits"));
            f.render_widget(p, area);
            return;
        }

        // Keep selection in view with a small bottom/top margin
        let height = area.height.saturating_sub(2) as usize; // borders
        self.state.graph_height = height;
        self.state.ensure_visible(self.data.nodes.len());

        let mut lines: Vec<Line> = Vec::with_capacity(height);
        let lanes = self.data.nodes.iter().map(|n| n.lane).max().unwrap_or(0) + 1;

        let end = min(nodes.len(), self.state.scroll + height);
        for (i, node) in nodes[self.state.scroll..end].iter().enumerate() {
            let idx = self.state.scroll + i;
            let mut spans: Vec<Span> = Vec::new();
            if self.state.show_graph {
                spans.extend(graph_spans(node.lane, lanes));
            } else {
                // Minimal marker only (no vertical guide lines)
                spans.push(Span::styled("● ", Style::default().fg(crate::graph::lane_color(node.lane))));
            }

            // labels
            if let Some(labels) = self.data.labels_by_oid.get(&node.oid) {
                for lab in labels {
                    let style = match lab.kind {
                        RefKind::LocalBranch => {
                            // main/master emphasized
                            let base = if ["main", "master"].iter().any(|p| lab.name == *p) {
                                Style::default().fg(Color::Green).add_modifier(Modifier::BOLD)
                            } else { Style::default().fg(Color::Cyan) };
                            // dynamic stale by UI toggle
                            let is_stale = self.is_branch_stale(lab.target);
                            if is_stale { base.bg(Color::DarkGray) } else { base }
                        }
                        RefKind::RemoteBranch => Style::default().fg(Color::DarkGray),
                        RefKind::Tag => Style::default().fg(Color::Yellow),
                    };
                    let text = match lab.kind {
                        RefKind::LocalBranch => format!("{}{} ", if lab.head { " " } else { "" }, lab.name),
                        RefKind::RemoteBranch => format!("{} ", lab.name),
                        RefKind::Tag => format!("{} ", lab.name),
                    };
                    spans.push(Span::styled(text, style));
                }
                spans.push(Span::raw(" "));
            }

            // Subject
            spans.push(Span::raw(truncate_middle(&node.subject, area.width.saturating_sub(8) as usize)));

            // meta (author, age)
            let age = humanize_ago(node.time);
            spans.push(Span::raw("  "));
            spans.push(Span::styled(truncate_end(&node.author, 16), Style::default().fg(Color::DarkGray)));
            spans.push(Span::raw("  "));
            spans.push(Span::styled(age, Style::default().fg(Color::DarkGray)));

            let mut line = Line::from(spans);
            if idx == self.state.selected {
                line = line.style(Style::default().fg(Color::Black).bg(Color::White).add_modifier(Modifier::BOLD));
            } else if idx % 2 == 1 { // zebra rows
                line = line.style(Style::default().bg(Color::Rgb(24,24,24)));
            }

            lines.push(line);
        }

        let title = format!("commits ({} shown)", end - self.state.scroll);
        // Do not wrap lines in the main list to keep each commit as a single row.
        // Wrapping could cause the selected row to be partially hidden at the bottom.
        let p = Paragraph::new(lines)
            .block(Block::default().borders(Borders::ALL).title(title));
        f.render_widget(p, area);
    }

    fn is_branch_stale(&self, tip: git2::Oid) -> bool {
        if let Some(id) = self.data.index_by_oid.get(&tip) {
            if let Some(node) = self.data.nodes.get(id.0) {
                let cutoff = Utc::now() - chrono::Duration::days(self.state.stale_days as i64);
                return node.time < cutoff;
            }
        }
        false
    }

    fn draw_details(&mut self, f: &mut ratatui::Frame<'_>, area: Rect) {
        let nodes = &self.data.nodes;
        let mut lines: Vec<Line> = Vec::new();
        if let Some(node) = nodes.get(self.state.selected) {
            let dt_local = node.time.with_timezone(&Local);
            let parents = if node.parents.is_empty() {
                "0".to_string()
            } else {
                format!("{} ({})", node.parents.len(), short_list(&node.parents))
            };
            lines.push(Line::from(vec![
                Span::raw(format!("hash: {}   ", short_oid(node.oid))),
                Span::raw(format!("author: {}   ", node.author)),
                Span::raw(format!("date: {}", dt_local.format("%Y-%m-%d %H:%M"))),
            ]));
            lines.push(Line::from(Span::raw(format!("subject: {}", node.subject))));
            lines.push(Line::from(Span::raw(format!("parents: {}", parents))));
        } else {
            lines.push(Line::raw("No selection"));
        }

        // status bar / key guide with filters
        let help = match self.state.mode {
            Mode::Normal => "[↑↓] move  [←→] parent/child  [/] search  [n/N] next/prev  [o] stale  [g] graph on/off  [q] quit",
            Mode::SearchInput => {
                let q = &self.state.search.query;
                if q.is_empty() { "Search: (type...) Enter=accept  Esc=cancel" } else { "Search:" }
            }
        };
        let mut footer = String::new();
        footer.push_str(help);
        footer.push_str("   ");
        footer.push_str(&format!("stale≤{}d", self.state.stale_days));
        if !self.state.search.query.is_empty() && matches!(self.state.mode, Mode::SearchInput) {
            lines.push(Line::from(Span::raw(format!("Search: {}", self.state.search.query))));
        }
        lines.push(Line::styled(footer, Style::default().fg(Color::DarkGray)));
        lines.push(Line::styled(help, Style::default().fg(Color::DarkGray)));

        let p = Paragraph::new(lines)
            .block(Block::default().borders(Borders::ALL).title("details"));
        f.render_widget(p, area);
    }

    fn handle_key(&mut self, key: KeyEvent) -> Result<bool> {
        match self.state.mode {
            Mode::Normal => self.handle_key_normal(key),
            Mode::SearchInput => self.handle_key_search(key),
        }
    }

    fn handle_key_normal(&mut self, key: KeyEvent) -> Result<bool> {
        // Ctrl+u / Ctrl+d: half-page up/down
        if key.modifiers.contains(KeyModifiers::CONTROL) {
            let half = (self.state.graph_height / 2).max(1);
            match key.code {
                KeyCode::Char('u') => {
                    self.state.selected = self.state.selected.saturating_sub(half);
                }
                KeyCode::Char('d') => {
                    if !self.data.nodes.is_empty() {
                        self.state.selected = (self.state.selected + half).min(self.data.nodes.len() - 1);
                    }
                }
                _ => {}
            }
        }
        match key.code {
            KeyCode::Char('q') => return Ok(false),
            KeyCode::Up => { if self.state.selected > 0 { self.state.selected -= 1; } },
            KeyCode::Down => { if self.state.selected + 1 < self.data.nodes.len() { self.state.selected += 1; } },
            KeyCode::Char('k') => { if self.state.selected > 0 { self.state.selected -= 1; } },
            KeyCode::Char('j') => { if self.state.selected + 1 < self.data.nodes.len() { self.state.selected += 1; } },
            KeyCode::PageUp => {
                let page = self.state.graph_height.max(1);
                self.state.selected = self.state.selected.saturating_sub(page);
            }
            KeyCode::PageDown => {
                if !self.data.nodes.is_empty() {
                    let page = self.state.graph_height.max(1);
                    self.state.selected = (self.state.selected + page).min(self.data.nodes.len() - 1);
                }
            }
            KeyCode::Home => { self.state.selected = 0; }
            KeyCode::End => { if !self.data.nodes.is_empty() { self.state.selected = self.data.nodes.len() - 1; } }
            KeyCode::Left => { self.jump_parent(); },
            KeyCode::Right => { self.jump_child(); },
            KeyCode::Char('/') => { self.state.mode = Mode::SearchInput; self.state.search.query.clear(); },
            KeyCode::Char('n') => { self.find_next(); },
            KeyCode::Char('N') => { self.find_prev(); },
            KeyCode::Char('o') => { self.toggle_stale_days(); },
            KeyCode::Char('g') => { self.state.show_graph = !self.state.show_graph; },
            _ => {}
        }
        // After any movement, ensure selected row is visible
        self.state.ensure_visible(self.data.nodes.len());
        Ok(true)
    }

    fn handle_key_search(&mut self, key: KeyEvent) -> Result<bool> {
        match key.code {
            KeyCode::Esc => { self.state.mode = Mode::Normal; },
            KeyCode::Enter => {
                // commit search and find first match from current
                self.find_next();
                self.state.mode = Mode::Normal;
            }
            KeyCode::Backspace => { self.state.search.query.pop(); },
            KeyCode::Char(c) => { self.state.search.query.push(c); },
            _ => {}
        }
        Ok(true)
    }

    fn toggle_stale_days(&mut self) {
        self.state.stale_days = match self.state.stale_days {
            30 => 90,
            90 => 180,
            _ => 30,
        };
    }

    fn find_next(&mut self) {
        if self.state.search.query.is_empty() { return; }
        let q = self.state.search.query.to_ascii_lowercase();
        let start = self.state.selected + 1;
        for i in start..self.data.nodes.len() {
            let n = &self.data.nodes[i];
            if n.subject.to_ascii_lowercase().contains(&q)
                || short_oid(n.oid).contains(&q)
                || n.author.to_ascii_lowercase().contains(&q) {
                self.state.selected = i;
                self.state.ensure_visible(self.data.nodes.len());
                return;
            }
        }
        // wrap
        for i in 0..start.min(self.data.nodes.len()) {
            let n = &self.data.nodes[i];
            if n.subject.to_ascii_lowercase().contains(&q)
                || short_oid(n.oid).contains(&q)
                || n.author.to_ascii_lowercase().contains(&q) {
                self.state.selected = i;
                self.state.ensure_visible(self.data.nodes.len());
                return;
            }
        }
    }

    fn find_prev(&mut self) {
        if self.state.search.query.is_empty() { return; }
        let q = self.state.search.query.to_ascii_lowercase();
        let mut i = self.state.selected as isize - 1;
        while i >= 0 {
            let u = i as usize;
            let n = &self.data.nodes[u];
            if n.subject.to_ascii_lowercase().contains(&q)
                || short_oid(n.oid).contains(&q)
                || n.author.to_ascii_lowercase().contains(&q) {
                self.state.selected = u;
                self.state.ensure_visible(self.data.nodes.len());
                return;
            }
            i -= 1;
        }
        // wrap
        i = self.data.nodes.len() as isize - 1;
        while i as usize > self.state.selected {
            let u = i as usize;
            let n = &self.data.nodes[u];
            if n.subject.to_ascii_lowercase().contains(&q)
                || short_oid(n.oid).contains(&q)
                || n.author.to_ascii_lowercase().contains(&q) {
                self.state.selected = u;
                self.state.ensure_visible(self.data.nodes.len());
                return;
            }
            i -= 1;
        }
    }

    fn jump_parent(&mut self) {
        if let Some(cur) = self.data.nodes.get(self.state.selected) {
            if let Some(p) = cur.parents.first() {
                if let Some(id) = self.data.index_by_oid.get(p) { self.state.selected = id.0; self.state.ensure_visible(self.data.nodes.len()); }
            }
        }
    }

    fn jump_child(&mut self) {
        if let Some(cur) = self.data.nodes.get(self.state.selected) {
            if let Some(children) = self.data.children.get(&cur.oid) {
                if let Some(first) = children.first() {
                    if let Some(id) = self.data.index_by_oid.get(first) { self.state.selected = id.0; self.state.ensure_visible(self.data.nodes.len()); }
                }
            }
        }
    }
}

fn short_oid(oid: git2::Oid) -> String {
    oid.to_string()[..7].to_string()
}

fn short_list(ids: &[git2::Oid]) -> String {
    let mut s = String::new();
    for (i, id) in ids.iter().enumerate() {
        if i > 0 { s.push_str(", "); }
        s.push_str(&short_oid(*id));
    }
    s
}

fn truncate_end(s: &str, max_width: usize) -> String {
    if UnicodeWidthStr::width(s) <= max_width { return s.to_string(); }
    let mut out = String::new();
    for ch in s.chars() {
        let w = UnicodeWidthStr::width(out.as_str());
        if w + UnicodeWidthStr::width(ch.to_string().as_str()) > max_width.saturating_sub(1) { break; }
        out.push(ch);
    }
    out.push('…');
    out
}

fn truncate_middle(s: &str, max_width: usize) -> String {
    if UnicodeWidthStr::width(s) <= max_width { return s.to_string(); }
    if max_width <= 4 { return truncate_end(s, max_width); }
    let half = (max_width - 1) / 2; // for '…'
    let mut left = String::new();
    for ch in s.chars() {
        let w = UnicodeWidthStr::width(left.as_str());
        if w + UnicodeWidthStr::width(ch.to_string().as_str()) > half { break; }
        left.push(ch);
    }
    let mut right = String::new();
    for ch in s.chars().rev() {
        let w = UnicodeWidthStr::width(right.as_str());
        if w + UnicodeWidthStr::width(ch.to_string().as_str()) > half { break; }
        right.insert(0, ch);
    }
    format!("{}…{}", left, right)
}
