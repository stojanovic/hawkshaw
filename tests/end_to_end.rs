//! End-to-end: drive the real run loop with scripted keys against a real
//! scratch repo, asserting the resulting git state.

mod support;

use std::collections::VecDeque;
use std::io;

use crossterm::event::{Event, KeyCode, KeyEvent, KeyModifiers};
use ratatui::backend::TestBackend;
use ratatui::Terminal;

use hawkshaw::app_loop::{run, summary_line, EventSource};
use hawkshaw::git::Repo;
use hawkshaw::model::App;
use support::{Scratch, TestClipboard};

struct Script(VecDeque<Event>);

impl EventSource for Script {
    fn next_event(&mut self) -> io::Result<Event> {
        self.0
            .pop_front()
            .ok_or_else(|| io::Error::other("end of script"))
    }
}

/// Each char becomes a key press.
fn script(keys: &str) -> Script {
    Script(
        keys.chars()
            .map(|c| Event::Key(KeyEvent::new(KeyCode::Char(c), KeyModifiers::NONE)))
            .collect(),
    )
}

fn terminal() -> Terminal<TestBackend> {
    Terminal::new(TestBackend::new(120, 30)).unwrap()
}

#[test]
fn full_session_stages_a_file_and_exits_clean() {
    let s = Scratch::new();
    s.write("f.txt", "a\nb\nc\n");
    s.commit_all("init");
    s.write("f.txt", "a\nB\nc\n");

    let repo = Repo::open(s.path()).unwrap();
    let mut app = App::new(repo.snapshot().unwrap());
    let mut term = terminal();

    // Y stages the whole file; q quits (nothing left undecided).
    run(
        &mut term,
        &mut script("Yq"),
        &mut app,
        &repo,
        &mut TestClipboard::new(),
    )
    .unwrap();

    assert_eq!(s.index_content("f.txt").unwrap(), "a\nB\nc\n");
    assert_eq!(s.worktree("f.txt").unwrap(), "a\nB\nc\n");
    assert_eq!(summary_line(&app), "1 staged · 0 skipped · 0 discarded");
}

#[test]
fn full_session_discards_a_hunk_in_the_worktree() {
    let s = Scratch::new();
    s.write("f.txt", "a\nb\nc\n");
    s.commit_all("init");
    s.write("f.txt", "a\nB\nc\n");

    let repo = Repo::open(s.path()).unwrap();
    let mut app = App::new(repo.snapshot().unwrap());
    let mut term = terminal();

    // dd arms+confirms a hunk discard, y confirms, q quits.
    run(
        &mut term,
        &mut script("ddyq"),
        &mut app,
        &repo,
        &mut TestClipboard::new(),
    )
    .unwrap();

    // The working tree is reverted to HEAD; the index was never touched.
    assert_eq!(s.worktree("f.txt").unwrap(), "a\nb\nc\n");
    assert_eq!(summary_line(&app), "0 staged · 0 skipped · 1 discarded");
}

#[test]
fn quitting_with_undecided_hunks_requires_confirmation() {
    let s = Scratch::new();
    s.write("f.txt", "a\nb\nc\n");
    s.commit_all("init");
    s.write("f.txt", "a\nB\nc\n");

    let repo = Repo::open(s.path()).unwrap();
    let mut app = App::new(repo.snapshot().unwrap());
    let mut term = terminal();

    // First q opens the confirm prompt (hunk still pending); y then quits.
    run(
        &mut term,
        &mut script("qy"),
        &mut app,
        &repo,
        &mut TestClipboard::new(),
    )
    .unwrap();

    // Nothing was staged or discarded — we just quit.
    assert_eq!(summary_line(&app), "0 staged · 0 skipped · 0 discarded");
}

#[test]
fn copy_places_file_path_and_hunk_diff_on_the_clipboard() {
    let s = Scratch::new();
    s.write("f.txt", "a\nb\nc\n");
    s.commit_all("init");
    s.write("f.txt", "a\nB\nc\n");

    let repo = Repo::open(s.path()).unwrap();
    let mut app = App::new(repo.snapshot().unwrap());
    let mut term = terminal();
    let mut clip = TestClipboard::new();

    // c copies the current file + hunk; q then y confirm-quit past the hunk.
    run(&mut term, &mut script("cqy"), &mut app, &repo, &mut clip).unwrap();

    assert_eq!(clip.copies.len(), 1);
    let payload = &clip.copies[0];
    assert!(payload.starts_with("f.txt\n"));
    assert!(payload.contains("@@"));
    assert!(payload.contains("-b"));
    assert!(payload.contains("+B"));
}
