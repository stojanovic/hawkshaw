//! Thin binary entry point.
//!
//! This is the one place that touches the real terminal and the real event
//! stream, so it is intentionally kept to glue only and is **excluded from the
//! coverage gate** (see `.github/workflows/ci.yml`). All testable logic lives in
//! the `hawkshaw` library.

use std::io;
use std::io::IsTerminal;
use std::path::Path;

use anyhow::Context;
use crossterm::event::{self, Event};
use crossterm::execute;
use crossterm::terminal::{
    disable_raw_mode, enable_raw_mode, size, EnterAlternateScreen, LeaveAlternateScreen,
};
use ratatui::backend::CrosstermBackend;
use ratatui::Terminal;

use hawkshaw::app_loop::{completion_message, run, summary_line, EventSource};
use hawkshaw::config::DecisionFile;
use hawkshaw::decisions;
use hawkshaw::git::{Repo, VerdictApply};
use hawkshaw::lint::{lint, Outcome};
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

/// Block-glyph wordmark printed above the help text.
const BANNER: &str = include_str!("banner.txt");

/// Columns the widest `BANNER` line occupies. Below this the art wraps and
/// turns to noise, so the help falls back to a plain `hawkshaw` heading.
const BANNER_COLS: u16 = 98;

const TAGLINE: &str = "A focused, fullscreen, side-by-side git review tool.";

/// Columns a section rule spans, matching the widest body line below it.
const RULE_COLS: usize = 72;

/// The wordmark is decoration, so it is earned rather than assumed: only a real
/// terminal wide enough to hold it unwrapped gets the art. Piping (`--help |
/// grep`, `| less`) always takes the plain heading.
fn banner_fits() -> bool {
    io::stdout().is_terminal() && matches!(size(), Ok((cols, _)) if cols >= BANNER_COLS)
}

/// Colour is opt-out via the `NO_COLOR` convention and never written to a pipe,
/// so `hawkshaw --help | grep` stays free of escape sequences.
fn use_colour() -> bool {
    io::stdout().is_terminal()
        && std::env::var_os("NO_COLOR").is_none()
        && std::env::var("TERM").as_deref() != Ok("dumb")
}

/// Escapes used by the help screen. Every field is empty when colour is off, so
/// the same formatting code produces plain text without branching on it.
struct Style {
    grey: &'static str,
    bold: &'static str,
    reset: &'static str,
}

impl Style {
    fn detect() -> Style {
        if use_colour() {
            Style {
                grey: "\x1b[90m",
                bold: "\x1b[1m",
                reset: "\x1b[0m",
            }
        } else {
            Style {
                grey: "",
                bold: "",
                reset: "",
            }
        }
    }

    /// A section divider: `▒▒ TITLE ▒▒▒…` spanning `RULE_COLS`, with grey
    /// blocks around a bold title.
    fn rule(&self, title: &str) -> String {
        let Style { grey, bold, reset } = *self;
        let tail = RULE_COLS.saturating_sub(4 + title.chars().count());
        format!(
            "{grey}▒▒{reset} {bold}{title}{reset} {grey}{}{reset}\n",
            "▒".repeat(tail)
        )
    }

    /// The KEYS body: a bold group label in the left column, its rows to the
    /// right, a blank line between groups.
    fn key_groups(&self) -> String {
        let Style { bold, reset, .. } = *self;
        let mut out = String::new();
        for (i, (label, rows)) in KEY_GROUPS.iter().enumerate() {
            if i > 0 {
                out.push('\n');
            }
            for (row_index, row) in rows.iter().enumerate() {
                if row_index == 0 {
                    // Pad against the label's *visible* width: the escapes are
                    // zero-width on screen and must not shift the columns.
                    let pad = " ".repeat(LABEL_COLS - label.chars().count());
                    out.push_str(&format!("  {bold}{label}{reset}{pad}{row}\n"));
                } else {
                    out.push_str(&format!("  {}{row}\n", " ".repeat(LABEL_COLS)));
                }
            }
        }
        out
    }
}

/// The full `--help` screen.
fn help() -> String {
    let style = Style::detect();
    let Style { grey, reset, .. } = style;
    let wordmark = if banner_fits() { BANNER } else { "hawkshaw\n" };
    format!(
        "{wordmark}\n\
         {grey}{TAGLINE}{reset}\n\
         {grey}version {}{reset}\n\n\
         {}{COMMANDS}\n\
         {}{CONFIGURATION}\n\
         {}{}\n\
         {FOOTER}\n",
        hawkshaw::version(),
        style.rule("AVAILABLE COMMANDS"),
        style.rule("CONFIGURATION"),
        style.rule("KEYS"),
        style.key_groups(),
    )
}

// Every line below stays inside RULE_COLS, so the help reads intact on a narrow
// terminal even when the wordmark is too wide to print, and every section rule
// lands on the same right edge. The key groups follow the order you work in:
// read the change, decide on it, act.
// NOTE: these start flush against the opening quote on purpose. A `\` line
// continuation would swallow the leading indent of the first line.
const COMMANDS: &str = "  hawkshaw                  review the current repository's working tree
  hawkshaw --config <path>  read config from <path>
  hawkshaw decision-file lint
                            check the decision log; exits with 2 if it is
                            not valid
  hawkshaw decision-file clean
                            take the reviewed decisions out of the log
  hawkshaw --help           show this help
  hawkshaw --version        show the version
";

const CONFIGURATION: &str = "  ~/.hawkshaw/config.toml, or wherever --config points

  theme = \"default\"         default | minimal | noir
  view  = \"auto\"            auto | split | inline
  powerline = false         true if the font has the Powerline symbols
  decisions = \".hawkshaw/decisions-log.json\"
                            the decision log, from the repository root
  clear_reviewed = false    true to clear reviewed decisions out of it
";

/// Columns reserved for the bold group label at the left of the KEYS body.
const LABEL_COLS: usize = 10;

/// Key rows grouped by the order you work in: read the change, decide on it,
/// act. Rows carry no indent of their own; `Style::key_groups` lays them out.
const KEY_GROUPS: &[(&str, &[&str])] = &[
    (
        "read",
        &[
            "j / k      line          F / B      page",
            "Ctrl-d/u   half page     g / G      top / bottom",
            "J / K      hunk          h / l      file",
        ],
    ),
    (
        "decide",
        &[
            "y / n      stage / skip the current hunk",
            "Y / N      stage / skip the rest of the file",
            "dd / DD    discard the hunk / the whole file (confirms)",
            "1 / 2 / 3  in a conflict: keep ours / theirs / both",
            "u          undo the last verdict",
        ],
    ),
    (
        "act",
        &[
            "w          why: the decisions behind the change, if logged",
            "t          cycle view: auto -> split -> inline",
            "c          copy the file path and hunk to the clipboard",
            "i / I      add the file / its folder to .gitignore",
            "r          refresh",
            "?          this help, in-app",
            "q          quit",
        ],
    ),
];

const FOOTER: &str = "\
The view follows the terminal width: split at 120 columns or wider,
inline below that.
";

/// Problems go to stderr with exit code 2: what hooks in Claude Code and Codex
/// need to hand them to the agent.
fn lint_decisions(repo: &Repo, path: &Path) -> anyhow::Result<()> {
    let root = repo
        .root()
        .context("a bare repository has no decision log")?;
    let outcome = lint(root, path);
    let report = outcome.report(path);
    if matches!(outcome, Outcome::Problems(_)) {
        eprintln!("{report}");
        std::process::exit(2);
    }
    println!("{report}");
    Ok(())
}

/// Silent when there is nothing to do, since it is meant for a git hook.
fn clean_decisions(repo: &Repo, path: &Path) -> anyhow::Result<()> {
    let root = repo
        .root()
        .context("a bare repository has no decision log")?;
    let log = repo.decisions(path);
    if let Some(notice) = log.notice {
        anyhow::bail!(notice);
    }
    let mut app = App::new(repo.snapshot()?);
    app.set_decisions(log);
    let cleared = app.clear_reviewed();
    decisions::remove(root, path, &cleared)?;
    if !cleared.is_empty() {
        println!("reviewed decisions cleared: {}", cleared.len());
    }
    Ok(())
}

fn main() -> anyhow::Result<()> {
    let argv: Vec<String> = std::env::args().skip(1).collect();
    let args = hawkshaw::config::parse_args(&argv)?;
    if args.version {
        println!("hawkshaw {}", hawkshaw::version());
        return Ok(());
    }
    if args.help {
        print!("{}", help());
        return Ok(());
    }

    // Load (and validate) the config before touching the terminal, so a bad
    // theme/view value reports cleanly instead of corrupting the alternate
    // screen.
    let config = hawkshaw::config::load(args.config_path.as_deref())?;

    let repo = Repo::open(".")?;
    match args.decision_file {
        Some(DecisionFile::Lint) => return lint_decisions(&repo, &config.decisions),
        Some(DecisionFile::Clean) => return clean_decisions(&repo, &config.decisions),
        None => {}
    }
    let files = repo.snapshot()?;
    let clean = files.is_empty();
    let mut app = App::new(files);
    app.apply_config(&config);
    app.set_decisions(repo.decisions(&config.decisions));
    let log = repo.root().filter(|_| config.clear_reviewed);
    if let Some(root) = log {
        let cleared = app.clear_reviewed();
        if let Err(error) = decisions::remove(root, &config.decisions, &cleared) {
            app.flash = Some(format!("could not clear reviewed decisions: {error}"));
        }
    }
    if clean {
        println!("nothing to review - working tree clean");
        return Ok(());
    }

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
    if let Some(root) = log {
        let reviewed = app.reviewed_decisions();
        decisions::mark_reviewed(root, &config.decisions, &reviewed)
            .context("could not mark decisions as reviewed")?;
        if !reviewed.is_empty() {
            let count = reviewed.len();
            println!("decisions reviewed: {count} (the next review clears them)");
        }
    }
    Ok(())
}
