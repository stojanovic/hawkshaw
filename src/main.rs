//! Thin binary entry point.
//!
//! This is the one place that touches the real terminal and the real event
//! stream, so it is intentionally kept to glue only and is **excluded from the
//! coverage gate** (see `.github/workflows/ci.yml`). All testable logic lives in
//! the `triage` library.

use std::io;

use crossterm::event::{self, Event};
use crossterm::execute;
use crossterm::terminal::{
    disable_raw_mode, enable_raw_mode, EnterAlternateScreen, LeaveAlternateScreen,
};
use ratatui::backend::CrosstermBackend;
use ratatui::Terminal;

use triage::app_loop::{run, EventSource};
use triage::model::App;
use triage::terminal::{TerminalControl, TerminalGuard};

/// Real raw-mode + alternate-screen control via crossterm.
struct CrosstermControl;

impl TerminalControl for CrosstermControl {
    fn enter(&mut self) -> io::Result<()> {
        enable_raw_mode()?;
        execute!(io::stdout(), EnterAlternateScreen)
    }

    fn leave(&mut self) -> io::Result<()> {
        execute!(io::stdout(), LeaveAlternateScreen)?;
        disable_raw_mode()
    }
}

/// Real blocking event source via crossterm.
struct CrosstermEvents;

impl EventSource for CrosstermEvents {
    fn next_event(&mut self) -> io::Result<Event> {
        event::read()
    }
}

fn main() -> anyhow::Result<()> {
    // git snapshot is wired in a later step; for now start with no files.
    let mut app = App::new(Vec::new());

    let mut guard = TerminalGuard::enter(CrosstermControl)?;
    let mut terminal = Terminal::new(CrosstermBackend::new(io::stdout()))?;
    let mut events = CrosstermEvents;

    let result = run(&mut terminal, &mut events, &mut app);

    // Restore the terminal before reporting any error from the loop.
    guard.leave()?;
    result?;
    Ok(())
}
