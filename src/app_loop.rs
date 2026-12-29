//! The render → read-event → dispatch loop.
//!
//! `run` is generic over a ratatui [`Backend`] and an [`EventSource`] and takes
//! the verdict sink as `&dyn VerdictApply`, so the whole loop is driven in tests
//! by a `TestBackend` plus a scripted event queue and a fake sink — no real
//! terminal or repository involved. The real crossterm event source and git
//! repository live in the coverage-excluded binary.

use std::io;

use anyhow::Result;
use crossterm::event::Event;
use ratatui::backend::Backend;
use ratatui::Terminal;

use crate::clip::Clipboard;
use crate::event::{dispatch, Outcome};
use crate::git::VerdictApply;
use crate::model::{App, VerdictCounts};
use crate::render::{chrome_height, render, Highlighter};

/// Source of input events. Abstracted so tests can script a fixed sequence and
/// inject I/O errors; the real implementation wraps `crossterm::event::read`.
pub trait EventSource {
    fn next_event(&mut self) -> io::Result<Event>;
}

/// Run the event loop until a quit is requested, the event source errors, or a
/// verdict application fails.
// ratatui 0.30 made `Backend::Error` an associated type rather than always
// `io::Error`, so `?` needs it to satisfy anyhow's error bound.
pub fn run<B: Backend, E: EventSource>(
    terminal: &mut Terminal<B>,
    events: &mut E,
    app: &mut App,
    apply: &dyn VerdictApply,
    clipboard: &mut dyn Clipboard,
) -> Result<()>
where
    B::Error: std::error::Error + Send + Sync + 'static,
{
    // Syntax/theme sets are loaded once and reused for every frame.
    let highlighter = Highlighter::for_theme(app.theme);
    loop {
        // Body height = total minus the header, footer, and any strip; width is
        // the full terminal width (the body spans it).
        let size = terminal.size()?;
        let body_height = size.height.saturating_sub(chrome_height(app)) as usize;
        let body_width = size.width as usize;
        // Resolve the effective layout from the preference and current width
        // before rendering, so an `auto` preference follows pane resizes.
        app.resolve_view(body_width);
        terminal.draw(|frame| render(frame, app, &highlighter))?;
        let quit = match events.next_event()? {
            Event::Key(key) => dispatch(app, apply, key, body_height, body_width)? == Outcome::Quit,
            // Resize re-renders on the next iteration; mouse/focus/paste ignored.
            _ => false,
        };
        // A `c` press leaves the payload here for the terminal's clipboard.
        if let Some(text) = app.pending_copy.as_deref() {
            clipboard.copy(text)?;
            app.pending_copy = None;
        }
        if quit {
            break;
        }
    }
    Ok(())
}

/// One-line session summary for the shell, printed on exit (pseudocode §2).
pub fn summary_line(app: &App) -> String {
    tally(&app.verdict_counts())
}

/// The verdict tally; conflicts are mentioned only when some were resolved.
fn tally(counts: &VerdictCounts) -> String {
    let mut text = format!(
        "{} staged · {} skipped · {} discarded",
        counts.staged, counts.skipped, counts.discarded
    );
    if counts.resolved > 0 {
        text.push_str(&format!(" · {} resolved", counts.resolved));
    }
    text
}

/// A celebratory one-line message for when the user reviewed *every* hunk, or
/// `None` if the session ended with work still pending (the caller then falls
/// back to [`summary_line`]). The review loop auto-finishes the moment this
/// becomes true, so the binary prints it on the restored screen.
pub fn completion_message(app: &App) -> Option<String> {
    if !app.all_reviewed() {
        return None;
    }
    let counts = app.verdict_counts();
    let total = counts.staged + counts.skipped + counts.discarded + counts.resolved;
    let noun = if total == 1 { "hunk" } else { "hunks" };
    Some(format!(
        "✓ All {total} {noun} reviewed - {}",
        tally(&counts)
    ))
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::git::VerdictApply;
    use crate::model::{DiffRow, FileEntry, FileStatus, Hunk, Verdict};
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

    /// Records clipboard copies; can be made to fail to test error propagation.
    struct RecordingClipboard {
        copies: Vec<String>,
        fail: bool,
    }

    impl RecordingClipboard {
        fn new() -> Self {
            Self {
                copies: Vec::new(),
                fail: false,
            }
        }
    }

    impl Clipboard for RecordingClipboard {
        fn copy(&mut self, text: &str) -> Result<()> {
            if self.fail {
                anyhow::bail!("clipboard write failed");
            }
            self.copies.push(text.to_string());
            Ok(())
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
    fn completion_message_celebrates_a_full_review() {
        // Plural: a couple of decided hunks, nothing pending.
        let mut hunks = vec![Hunk::new(1, 1, vec![], "a"), Hunk::new(2, 2, vec![], "b")];
        hunks[0].verdict = Verdict::Staged;
        hunks[1].verdict = Verdict::Discarded;
        let app = App::new(vec![FileEntry::new("f.txt", FileStatus::Modified, hunks)]);
        let msg = completion_message(&app).expect("all reviewed → message");
        assert!(msg.contains("All 2 hunks reviewed"), "{msg}");
        assert!(
            msg.contains("1 staged") && msg.contains("1 discarded"),
            "{msg}"
        );

        // Singular noun for a single decided hunk.
        let mut one = vec![Hunk::new(1, 1, vec![], "a")];
        one[0].verdict = Verdict::Skipped;
        let app1 = App::new(vec![FileEntry::new("f.txt", FileStatus::Modified, one)]);
        assert_eq!(
            completion_message(&app1).as_deref(),
            Some("✓ All 1 hunk reviewed - 0 staged · 1 skipped · 0 discarded")
        );
    }

    #[test]
    fn completion_message_is_absent_while_work_remains() {
        // A pending hunk: not a finished review, so no celebration.
        let app = App::new(vec![FileEntry::new(
            "f.txt",
            FileStatus::Modified,
            vec![Hunk::new(1, 1, vec![], "a")],
        )]);
        assert!(completion_message(&app).is_none());
        // Likewise for an empty tree.
        assert!(completion_message(&App::new(vec![])).is_none());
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
        run(
            &mut term,
            &mut events,
            &mut app,
            &NoopApply,
            &mut RecordingClipboard::new(),
        )
        .unwrap();
        // A frame was drawn at least once (empty tree → clean-tree header).
        let buf = term.backend().buffer().clone();
        let text: String = buf.content().iter().map(|c| c.symbol()).collect();
        assert!(text.contains("hawkshaw"));
    }

    #[test]
    fn ignores_unhandled_events_then_quits() {
        let mut term = terminal();
        let mut app = App::new(vec![]);
        let mut events = Scripted::new(vec![Ok(Event::FocusGained), Ok(press('q'))]);
        run(
            &mut term,
            &mut events,
            &mut app,
            &NoopApply,
            &mut RecordingClipboard::new(),
        )
        .unwrap();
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
        let err = run(
            &mut term,
            &mut events,
            &mut app,
            &NoopApply,
            &mut RecordingClipboard::new(),
        )
        .unwrap_err();
        assert_eq!(err.to_string(), "read failed");
    }

    fn app_with_a_hunk() -> App {
        let hunk = Hunk::new(2, 2, vec![DiffRow::added(2, "added line")], "");
        App::new(vec![FileEntry::new(
            "f.txt",
            FileStatus::Modified,
            vec![hunk],
        )])
    }

    #[test]
    fn copy_request_is_handed_to_the_clipboard() {
        let mut term = terminal();
        let mut app = app_with_a_hunk();
        // c copies; q then y confirm-quit past the still-pending hunk.
        let mut events = Scripted::new(vec![Ok(press('c')), Ok(press('q')), Ok(press('y'))]);
        let mut clip = RecordingClipboard::new();
        run(&mut term, &mut events, &mut app, &NoopApply, &mut clip).unwrap();
        assert_eq!(clip.copies.len(), 1);
        assert!(clip.copies[0].starts_with("f.txt\n"));
        assert!(clip.copies[0].contains("+added line"));
        // The request was drained, not left dangling.
        assert!(app.pending_copy.is_none());
    }

    #[test]
    fn clipboard_error_propagates() {
        let mut term = terminal();
        let mut app = app_with_a_hunk();
        let mut events = Scripted::new(vec![Ok(press('c'))]);
        let mut clip = RecordingClipboard {
            copies: Vec::new(),
            fail: true,
        };
        let err = run(&mut term, &mut events, &mut app, &NoopApply, &mut clip).unwrap_err();
        assert_eq!(err.to_string(), "clipboard write failed");
    }
}
