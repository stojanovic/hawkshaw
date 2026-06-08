//! Thin binary entry point.
//!
//! This is the one place that touches the real terminal and the real event
//! stream, so it is intentionally kept to glue only and is **excluded from the
//! coverage gate** (see `.github/workflows/ci.yml`). All testable logic lives in
//! the `hawkshaw` library.

use std::io;

use crossterm::event::{self, Event};
use crossterm::execute;
use crossterm::terminal::{
    disable_raw_mode, enable_raw_mode, EnterAlternateScreen, LeaveAlternateScreen,
};
use ratatui::backend::CrosstermBackend;
use ratatui::Terminal;

use hawkshaw::app_loop::{completion_message, run, summary_line, EventSource};
use hawkshaw::git::Repo;
use hawkshaw::model::App;
use hawkshaw::terminal::{TerminalControl, TerminalGuard};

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

/// Real clipboard: an OSC 52 escape written to the terminal, which sets the
/// system clipboard (and keeps working over SSH on terminals that support it).
struct Osc52Clipboard;

impl hawkshaw::clip::Clipboard for Osc52Clipboard {
    fn copy(&mut self, text: &str) -> anyhow::Result<()> {
        use std::io::Write;
        let mut out = io::stdout();
        out.write_all(hawkshaw::clip::osc52(text).as_bytes())?;
        out.flush()?;
        Ok(())
    }
}

const USAGE: &str = "\
hawkshaw — review unstaged git changes one hunk at a time

USAGE:
    hawkshaw            review the current repository's working tree
    hawkshaw --help     show this help
    hawkshaw --version  show the version

KEYS (also available in-app via ?):
    j/k scroll   J/K hunk   h/l file   g/G top/bottom   Ctrl-d/u half page
    y/n stage·skip hunk     Y/N whole file     dd/DD discard (confirm)
    t split/inline view     c copy file+hunk   u undo   r refresh   ? help   q quit

A wide terminal (>=120 cols) is recommended for the side-by-side view; press
t for a unified inline view that fits narrower terminals. c copies the current
file path and hunk (as a diff) to the clipboard for pasting into an assistant.
";

fn main() -> anyhow::Result<()> {
    let args: Vec<String> = std::env::args().skip(1).collect();
    if args.iter().any(|a| a == "--version" || a == "-V") {
        println!("hawkshaw {}", hawkshaw::version());
        return Ok(());
    }
    if args.iter().any(|a| a == "--help" || a == "-h") {
        print!("{USAGE}");
        return Ok(());
    }

    let repo = Repo::open(".")?;
    let files = repo.snapshot()?;
    if files.is_empty() {
        println!("nothing to review — working tree clean");
        return Ok(());
    }
    let mut app = App::new(files);

    let mut guard = TerminalGuard::enter(CrosstermControl)?;
    let mut terminal = Terminal::new(CrosstermBackend::new(io::stdout()))?;
    let mut events = CrosstermEvents;
    let mut clipboard = Osc52Clipboard;

    let result = run(&mut terminal, &mut events, &mut app, &repo, &mut clipboard);

    // Restore the terminal before reporting any error or the summary.
    guard.leave()?;
    result?;
    // On a full review the loop auto-finishes; celebrate it. Otherwise fall
    // back to the plain verdict tally.
    println!(
        "{}",
        completion_message(&app).unwrap_or_else(|| summary_line(&app))
    );
    Ok(())
}
