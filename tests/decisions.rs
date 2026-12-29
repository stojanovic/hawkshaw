//! The decision log end to end: a real repository, a real log, real keys.

mod support;

use crossterm::event::{KeyCode, KeyEvent, KeyModifiers};
use hawkshaw::decisions::{mark_reviewed, remove};
use hawkshaw::event::dispatch;
use hawkshaw::git::{Repo, VerdictApply};
use hawkshaw::model::{App, Mode, ViewMode};
use hawkshaw::render::{render, Highlighter};
use ratatui::{backend::TestBackend, Terminal};
use support::Scratch;

const LOG: &str = r#"{"version":1,"decisions":[
  {"id":"D-1","title":"Undo one","class":"undo","problem":"p","reasoning":"r",
   "places":[{"file":"b.txt","line":1,"text":"new file"}]},
  {"id":"D-2","title":"Answer one","class":"answer","problem":"p","reasoning":"r",
   "places":[{"file":"a.txt","line":18,"text":"changed late"},
             {"file":"b.txt","line":1,"text":"new file"}]},
  {"id":"D-3","title":"Repair one","class":"repair","problem":"p","reasoning":"r",
   "places":[{"file":"a.txt","line":10,"text":"10"},{"file":"a.txt","line":3,"text":"gone"}]}
]}"#;

fn setup() -> (Scratch, Repo, App) {
    let s = Scratch::new();
    let lines: Vec<String> = (1..=30).map(|n| n.to_string()).collect();
    s.write("a.txt", &(lines.join("\n") + "\n"));
    s.write(".gitignore", ".hawkshaw/\n");
    s.commit_all("init");
    let changed = lines.join("\n") + "\n";
    let changed = changed.replace("\n2\n", "\nchanged early\n");
    s.write("a.txt", &changed.replace("\n20\n", "\nchanged late\n"));
    s.write("b.txt", "new file\n");
    s.write(".hawkshaw/decisions-log.json", LOG);
    let repo = Repo::open(s.path()).unwrap();
    let app = open(&repo);
    (s, repo, app)
}

fn open(repo: &Repo) -> App {
    let mut app = App::new(repo.snapshot().unwrap());
    app.set_decisions(repo.decisions(&app.decisions_path));
    app
}

fn press(app: &mut App, repo: &Repo, code: KeyCode) {
    let key = KeyEvent::new(code, KeyModifiers::NONE);
    dispatch(app, repo, key, 20, 120).unwrap();
}

fn screen(app: &App) -> Vec<String> {
    let mut term = Terminal::new(TestBackend::new(120, 24)).unwrap();
    term.draw(|f| render(f, app, &Highlighter::new())).unwrap();
    let cells = term.backend().buffer().content();
    cells
        .chunks(120)
        .map(|row| row.iter().map(|c| c.symbol()).collect())
        .collect()
}

#[test]
fn decisions_are_walked_from_answer_to_undo() {
    let (_s, repo, mut app) = setup();
    // The first hunk has no decision, so the panel opens at the top: the answer.
    press(&mut app, &repo, KeyCode::Char('w'));
    press(&mut app, &repo, KeyCode::Enter);
    assert_eq!(app.mode, Mode::Review);
    assert_eq!((app.cur_file, app.cur_hunk), (0, 1));

    // Its second place is in another file.
    press(&mut app, &repo, KeyCode::Char('w'));
    press(&mut app, &repo, KeyCode::Char('l'));
    press(&mut app, &repo, KeyCode::Enter);
    assert_eq!((app.cur_file, app.cur_hunk), (1, 0));

    // Next comes the repair, which no hunk shows: a message, and it stays open.
    press(&mut app, &repo, KeyCode::Char('w'));
    press(&mut app, &repo, KeyCode::Char('j'));
    press(&mut app, &repo, KeyCode::Enter);
    assert_eq!(app.mode, Mode::Decisions);
    assert!(app.flash.as_deref().unwrap().contains("no hunk"));
    let text = screen(&app).join("\n");
    assert!(text.contains("a.txt:10  (outside the diff)"));

    // The undo is last.
    press(&mut app, &repo, KeyCode::Char('j'));
    press(&mut app, &repo, KeyCode::Char('j'));
    press(&mut app, &repo, KeyCode::Enter);
    assert_eq!((app.cur_file, app.cur_hunk), (1, 0));
}

#[test]
fn lines_are_marked_in_both_views_and_stay_marked_once_staged() {
    let (_s, repo, mut app) = setup();
    for view in [ViewMode::Split, ViewMode::Inline] {
        app.view = view;
        let marked: Vec<String> = screen(&app)
            .into_iter()
            .filter(|l| l.contains("changed late"))
            .collect();
        // The log said line 18; the text is what found it.
        let bookmarked = |l: &String| l.starts_with(" A ▶") && l.contains(" 20 ");
        assert!(marked.iter().any(bookmarked), "{marked:?}");
    }
    press(&mut app, &repo, KeyCode::Char('Y'));
    app.goto_file(0);
    app.goto_hunk(1);
    assert!(screen(&app).iter().any(|l| l.starts_with(" A ▶")));
    // Two decisions on one line: the more serious one marks it.
    app.goto_file(1);
    assert!(screen(&app).iter().any(|l| l.starts_with(" A ▶")));
    // The half that is still unstaged keeps its marks in a new session too.
    let app = open(&repo);
    assert_eq!(app.files.len(), 1);
    assert_eq!(app.decisions_here().count(), 2);
}

#[test]
fn refresh_reads_the_log_again() {
    let (s, repo, mut app) = setup();
    s.write(".hawkshaw/decisions-log.json", "{");
    press(&mut app, &repo, KeyCode::Char('r'));
    assert!(app.decisions.is_empty());
    assert!(app
        .flash
        .as_deref()
        .unwrap()
        .contains("decisions not shown"));
    // Nothing to open.
    press(&mut app, &repo, KeyCode::Char('w'));
    assert_eq!(app.mode, Mode::Review);
    assert!(app.flash.as_deref().unwrap().contains("no decisions"));
}

#[test]
fn a_range_is_shown_along_all_its_lines() {
    let (s, repo, _) = setup();
    let log = r#"{"version":1,"decisions":[{"id":1,"title":"t","class":"migrate",
        "places":[{"file":"a.txt","line":1,"text":"1","lines":18}]}]}"#;
    s.write(".hawkshaw/decisions-log.json", log);
    let mut app = open(&repo);
    // It reaches into both hunks, and past the change in the first.
    assert_eq!(app.decisions[0].places[0].hunks, [(0, 0), (0, 1)]);
    for view in [ViewMode::Split, ViewMode::Inline] {
        app.view = view;
        let lines = screen(&app);
        let bars = lines.iter().filter(|l| l.starts_with("▌   ")).count();
        assert!(lines[1].starts_with(" M ▶"), "{}", lines[1]);
        // The removed line 2, lines 2 to 5, and 17 and 18.
        assert_eq!(bars, 7, "{lines:#?}");
    }
}

#[test]
fn reviewed_decisions_are_cleared_by_the_next_review() {
    let (s, repo, mut app) = setup();
    let path = app.decisions_path.clone();
    let ids =
        |app: &App| -> Vec<String> { app.decisions.iter().map(|d| d.id.to_string()).collect() };
    let finish = |app: &App| mark_reviewed(s.path(), &path, &app.reviewed_decisions()).unwrap();

    // The answer has code in both files, so staging one is not enough for it. The
    // repair is on no hunk, so it waits until nothing is left.
    app.goto_file(1);
    press(&mut app, &repo, KeyCode::Char('y'));
    app.goto_file(0);
    press(&mut app, &repo, KeyCode::Char('n'));
    let reviewed = app.reviewed_decisions();
    assert_eq!(reviewed.len(), 1);
    assert_eq!(reviewed[0].id.to_string(), "D-1");
    finish(&app);

    // The next review starts without it, and settles the rest.
    let mut app = open(&repo);
    remove(s.path(), &path, &app.clear_reviewed()).unwrap();
    assert_eq!(ids(&app), ["D-2", "D-3"]);
    press(&mut app, &repo, KeyCode::Char('Y'));
    assert_eq!(app.reviewed_decisions().len(), 2);
    finish(&app);

    // Unstaged again, the answer's code is back, and so is the answer.
    let index = git2::Repository::open(s.path()).unwrap();
    let head = index
        .head()
        .unwrap()
        .peel(git2::ObjectType::Commit)
        .unwrap();
    index.reset_default(Some(&head), ["a.txt"]).unwrap();
    let mut app = open(&repo);
    remove(s.path(), &path, &app.clear_reviewed()).unwrap();
    assert_eq!(ids(&app), ["D-2"]);
    assert_eq!(ids(&open(&repo)), ["D-2"]);
}
