//! The render → read-event → dispatch loop.
//!
//! `run` is generic over a ratatui [`Backend`] and an [`EventSource`], so the
//! whole loop is driven in tests by a `TestBackend` plus a scripted event
//! queue — no real terminal involved. The real crossterm event source lives in
//! the coverage-excluded binary.
//!
//! Step 3 wires only quit; full key dispatch and the real diff rendering are
//! layered in by later steps, which replace [`handle_key`] and
//! [`draw_placeholder`] respectively.

use std::io;

use anyhow::Result;
use crossterm::event::Event;
use ratatui::backend::Backend;
use ratatui::Terminal;

use crate::event::{dispatch, Outcome};
use crate::git::VerdictApply;
use crate::model::App;
use crate::render::{render, Highlighter};

/// Source of input events. Abstracted so tests can script a fixed sequence and
/// inject I/O errors; the real implementation wraps `crossterm::event::read`.
pub trait EventSource {
    fn next_event(&mut self) -> io::Result<Event>;
}

/// Run the event loop until a quit is requested, the event source errors, or a
/// verdict application fails.
pub fn run<B: Backend, E: EventSource>(
    terminal: &mut Terminal<B>,
    events: &mut E,
    app: &mut App,
    apply: &dyn VerdictApply,
) -> Result<()> {
    // Syntax/theme sets are loaded once and reused for every frame.
    let highlighter = Highlighter::new();
    loop {
        terminal.draw(|frame| render(frame, app, &highlighter))?;
        // Body height = total minus the one-line header and footer.
        let body_height = terminal.size()?.height.saturating_sub(2) as usize;
        match events.next_event()? {
            // Resize re-renders on the next iteration; nothing else to do.
            Event::Resize(_, _) => continue,
            Event::Key(key) => {
                if dispatch(app, apply, key, body_height)? == Outcome::Quit {
                    break;
                }
            }
            // Mouse, focus, paste — ignored in v1.
            _ => {}
        }
    }
    Ok(())
}

/// One-line session summary for the shell, printed on exit (pseudocode §2).
pub fn summary_line(app: &App) -> String {
    let counts = app.verdict_counts();
    format!(
        "{} staged · {} skipped · {} discarded",
        counts.staged, counts.skipped, counts.discarded
    )
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::git::VerdictApply;
    use crate::model::{FileEntry, FileStatus, Hunk, Verdict};
    use crossterm::event::{KeyCode, KeyEvent, KeyModifiers};
    use ratatui::backend::TestBackend;
    use std::collections::VecDeque;

    /// Scripted event source; queued `Err`s exercise the loop's error path.
    struct Scripted {
        queue: VecDeque<io::Result<Event>>,
    }

    impl Scripted {
        fn new(events: Vec<io::Result<Event>>) -> Self {
            Self {
                queue: events.into_iter().collect(),
            }
        }
    }

    impl EventSource for Scripted {
        fn next_event(&mut self) -> io::Result<Event> {
            self.queue
                .pop_front()
                .unwrap_or_else(|| Err(io::Error::other("script exhausted")))
        }
    }

    /// A no-op verdict sink for loop tests (verdict logic is tested in `event`).
    struct NoopApply;
    impl VerdictApply for NoopApply {
        fn stage_hunk(&self, _f: &FileEntry, _h: &Hunk) -> Result<()> {
            Ok(())
        }
        fn discard_hunk(&self, _f: &FileEntry, _h: &Hunk) -> Result<()> {
            Ok(())
        }
        fn discard_file(&self, _f: &FileEntry) -> Result<()> {
            Ok(())
        }
        fn unstage_hunk(&self, _f: &FileEntry, _h: &Hunk) -> Result<()> {
            Ok(())
        }
        fn resnapshot(&self) -> Result<Vec<FileEntry>> {
            Ok(Vec::new())
        }
    }

    #[test]
    fn noop_apply_is_inert() {
        let f = FileEntry::new("x.txt", FileStatus::Modified, vec![]);
        let h = Hunk::new(1, 1, vec![], "p");
        NoopApply.stage_hunk(&f, &h).unwrap();
        NoopApply.discard_hunk(&f, &h).unwrap();
        NoopApply.discard_file(&f).unwrap();
        NoopApply.unstage_hunk(&f, &h).unwrap();
        assert!(NoopApply.resnapshot().unwrap().is_empty());
    }

    #[test]
    fn summary_line_counts_each_verdict() {
        let mut hunks = vec![
            Hunk::new(1, 1, vec![], "a"),
            Hunk::new(2, 2, vec![], "b"),
            Hunk::new(3, 3, vec![], "c"),
        ];
        hunks[0].verdict = Verdict::Staged;
        hunks[1].verdict = Verdict::Skipped;
        hunks[2].verdict = Verdict::Discarded;
        let app = App::new(vec![FileEntry::new("f.txt", FileStatus::Modified, hunks)]);
        assert_eq!(summary_line(&app), "1 staged · 1 skipped · 1 discarded");
    }

    fn press(c: char) -> Event {
        Event::Key(KeyEvent::new(KeyCode::Char(c), KeyModifiers::NONE))
    }

    fn terminal() -> Terminal<TestBackend> {
        Terminal::new(TestBackend::new(40, 6)).unwrap()
    }

    #[test]
    fn quits_on_q_after_navigating_and_resizing() {
        let mut term = terminal();
        let mut app = App::new(vec![]);
        let mut events = Scripted::new(vec![
            Ok(Event::Resize(80, 24)),
            Ok(press('j')),
            Ok(press('q')),
        ]);
        run(&mut term, &mut events, &mut app, &NoopApply).unwrap();
        // A frame was drawn at least once (empty tree → clean-tree header).
        let buf = term.backend().buffer().clone();
        let text: String = buf.content().iter().map(|c| c.symbol()).collect();
        assert!(text.contains("triage"));
    }

    #[test]
    fn ignores_unhandled_events_then_quits() {
        let mut term = terminal();
        let mut app = App::new(vec![]);
        let mut events = Scripted::new(vec![Ok(Event::FocusGained), Ok(press('q'))]);
        run(&mut term, &mut events, &mut app, &NoopApply).unwrap();
    }

    #[test]
    fn scripted_source_errors_when_exhausted() {
        let mut events = Scripted::new(vec![]);
        let err = events.next_event().unwrap_err();
        assert_eq!(err.to_string(), "script exhausted");
    }

    #[test]
    fn propagates_event_source_error() {
        let mut term = terminal();
        let mut app = App::new(vec![]);
        let mut events = Scripted::new(vec![Err(io::Error::other("read failed"))]);
        let err = run(&mut term, &mut events, &mut app, &NoopApply).unwrap_err();
        assert_eq!(err.to_string(), "read failed");
    }
}
