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

use crossterm::event::{Event, KeyCode, KeyEvent, KeyEventKind};
use ratatui::backend::Backend;
use ratatui::layout::Alignment;
use ratatui::widgets::{Block, Borders, Paragraph};
use ratatui::{Frame, Terminal};

use crate::model::App;

/// Source of input events. Abstracted so tests can script a fixed sequence and
/// inject I/O errors; the real implementation wraps `crossterm::event::read`.
pub trait EventSource {
    fn next_event(&mut self) -> io::Result<Event>;
}

/// What a key press means for the loop.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Outcome {
    Continue,
    Quit,
}

/// Run the event loop until a quit is requested or the event source errors.
pub fn run<B: Backend, E: EventSource>(
    terminal: &mut Terminal<B>,
    events: &mut E,
    app: &mut App,
) -> io::Result<()> {
    loop {
        terminal.draw(|frame| draw_placeholder(frame, app))?;
        match events.next_event()? {
            // Resize re-renders on the next iteration; nothing else to do.
            Event::Resize(_, _) => continue,
            Event::Key(key) => {
                if handle_key(app, key) == Outcome::Quit {
                    break;
                }
            }
            // Mouse, focus, paste — ignored in v1.
            _ => {}
        }
    }
    Ok(())
}

/// Map a key event to a loop outcome. Step 3 handles only quit; later steps
/// replace this with full dispatch over navigation and verdicts.
fn handle_key(_app: &mut App, key: KeyEvent) -> Outcome {
    // Ignore key-release events (some terminals report them).
    if key.kind == KeyEventKind::Release {
        return Outcome::Continue;
    }
    match key.code {
        KeyCode::Char('q') => Outcome::Quit,
        _ => Outcome::Continue,
    }
}

/// Placeholder frame: a bordered box naming the tool and the file count. The
/// real virtualized diff renderer replaces this in the rendering step.
fn draw_placeholder(frame: &mut Frame, app: &App) {
    let area = frame.area();
    let body = format!("{} file(s) to triage — press q to quit", app.files.len());
    let widget = Paragraph::new(body)
        .alignment(Alignment::Center)
        .block(Block::default().borders(Borders::ALL).title("triage"));
    frame.render_widget(widget, area);
}

#[cfg(test)]
mod tests {
    use super::*;
    use crossterm::event::KeyModifiers;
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
        run(&mut term, &mut events, &mut app).unwrap();
        // The placeholder was drawn at least once.
        let buf = term.backend().buffer().clone();
        let text: String = buf.content().iter().map(|c| c.symbol()).collect();
        assert!(text.contains("triage"));
        assert!(text.contains("0 file(s)"));
    }

    #[test]
    fn ignores_unhandled_events_then_quits() {
        let mut term = terminal();
        let mut app = App::new(vec![]);
        let mut events = Scripted::new(vec![Ok(Event::FocusGained), Ok(press('q'))]);
        run(&mut term, &mut events, &mut app).unwrap();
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
        let err = run(&mut term, &mut events, &mut app).unwrap_err();
        assert_eq!(err.to_string(), "read failed");
    }

    #[test]
    fn key_release_is_ignored() {
        let mut app = App::new(vec![]);
        let release_q = KeyEvent::new_with_kind(
            KeyCode::Char('q'),
            KeyModifiers::NONE,
            KeyEventKind::Release,
        );
        assert_eq!(handle_key(&mut app, release_q), Outcome::Continue);
    }

    #[test]
    fn handle_key_maps_q_to_quit_and_others_to_continue() {
        let mut app = App::new(vec![]);
        let q = KeyEvent::new(KeyCode::Char('q'), KeyModifiers::NONE);
        assert_eq!(handle_key(&mut app, q), Outcome::Quit);
        let j = KeyEvent::new(KeyCode::Char('j'), KeyModifiers::NONE);
        assert_eq!(handle_key(&mut app, j), Outcome::Continue);
    }

    #[test]
    fn outcome_derives_are_exercised() {
        let copied = Outcome::Quit;
        let alias = copied; // Copy
        assert_eq!(copied, alias);
        assert_ne!(Outcome::Quit, Outcome::Continue);
        assert!(!format!("{:?}", Outcome::Continue).is_empty());
    }
}
