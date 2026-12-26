//! Integration tests for merge conflicts, against real mid-merge repositories.

mod support;

use hawkshaw::git::{Choice, Repo, VerdictApply};
use hawkshaw::model::{App, FileEntry, FileStatus, RowKind, Verdict};
use support::{entry, paths_of, Scratch};

const BASE: &str = "1\n2\n3\n4\n5\n6\n7\n8\n9\n";
const OURS: &str = "1\n2 ours\n3\n4\n5\n6\n7\n8 ours\n9\n";
const THEIRS: &str = "1\n2 theirs\n3\n4\n5\n6\n7\n8 theirs\n9\n";

/// A file with two conflicts in it.
fn two_conflicts() -> (Scratch, Repo, FileEntry) {
    let s = Scratch::new();
    s.conflict("f.txt", Some(BASE), Some(OURS), Some(THEIRS));
    let repo = Repo::open(s.path()).unwrap();
    let file = entry(&repo.snapshot().unwrap(), "f.txt").clone();
    (s, repo, file)
}

/// A conflict over a whole file, with a side missing where `None`.
fn whole(
    base: Option<&str>,
    ours: Option<&str>,
    theirs: Option<&str>,
) -> (Scratch, Repo, FileEntry) {
    let s = Scratch::new();
    s.conflict("dir/f.txt", base, ours, theirs);
    let repo = Repo::open(s.path()).unwrap();
    let file = entry(&repo.snapshot().unwrap(), "dir/f.txt").clone();
    (s, repo, file)
}

fn label(file: &FileEntry) -> &str {
    file.hunks[0].rows[0].new_text.as_deref().unwrap()
}

fn error<T: std::fmt::Debug>(result: anyhow::Result<T>) -> String {
    result.unwrap_err().to_string()
}

#[test]
fn a_conflicted_file_comes_first_with_a_hunk_per_conflict() {
    let s = Scratch::new();
    s.conflict("f.txt", Some(BASE), Some(OURS), Some(THEIRS));
    s.write("a-new.txt", "new\n");
    let files = Repo::open(s.path()).unwrap().snapshot().unwrap();
    // Listed once, ahead of other changes; what merged cleanly is staged.
    assert_eq!(paths_of(&files), ["f.txt", "a-new.txt"]);

    let file = &files[0];
    assert_eq!(file.status, FileStatus::Conflicted);
    assert_eq!(file.hunks.len(), 2);
    let changed: Vec<_> = file.hunks[0]
        .rows
        .iter()
        .filter(|r| r.kind != RowKind::Context)
        .collect();
    assert!(changed[0]
        .old_text
        .as_deref()
        .unwrap()
        .contains("1 ours: HEAD"));
    assert!(changed[0]
        .new_text
        .as_deref()
        .unwrap()
        .contains("2 theirs: "));
    // Our text on the old side, theirs on the new.
    assert!(changed
        .iter()
        .any(|r| r.old_text.as_deref() == Some("2 ours")));
    assert!(changed
        .iter()
        .any(|r| r.new_text.as_deref() == Some("2 theirs")));
}

#[test]
fn the_file_is_staged_when_its_last_conflict_is_settled() {
    let (s, repo, mut file) = two_conflicts();
    // Last one first: positions must not depend on the order of decisions.
    repo.resolve(&file, 1, Choice::Theirs).unwrap();
    file.hunks[1].verdict = Verdict::Resolved;
    assert!(s.conflicted("f.txt"));
    repo.resolve(&file, 0, Choice::Both).unwrap();

    let expected = "1\n2 ours\n2 theirs\n3\n4\n5\n6\n7\n8 theirs\n9\n";
    assert_eq!(s.worktree("f.txt").unwrap(), expected);
    assert_eq!(s.index_content("f.txt").unwrap(), expected);
    assert!(!s.conflicted("f.txt"));
}

#[test]
fn a_later_conflict_is_found_after_an_earlier_one_is_settled() {
    let (s, repo, mut file) = two_conflicts();
    repo.resolve(&file, 0, Choice::Ours).unwrap();
    file.hunks[0].verdict = Verdict::Resolved;
    repo.resolve(&file, 1, Choice::Ours).unwrap();
    assert_eq!(s.worktree("f.txt").unwrap(), OURS);
}

#[test]
fn undo_brings_back_the_markers_and_the_conflict() {
    let (s, repo, mut file) = two_conflicts();
    let original = s.worktree("f.txt").unwrap();
    let first = repo.resolve(&file, 0, Choice::Ours).unwrap();
    file.hunks[0].verdict = Verdict::Resolved;
    let second = repo.resolve(&file, 1, Choice::Ours).unwrap();
    assert!(!s.conflicted("f.txt"));

    repo.unresolve(&file, &second).unwrap();
    assert!(s.conflicted("f.txt"));
    assert!(!s.index_has("f.txt"));
    repo.unresolve(&file, &first).unwrap();
    assert_eq!(s.worktree("f.txt").unwrap(), original);
    // As good as new: git sees the same conflict again.
    assert_eq!(repo.snapshot().unwrap()[0].hunks.len(), 2);
}

#[test]
fn undo_refuses_to_overwrite_a_later_edit() {
    let (s, repo, file) = two_conflicts();
    let resolution = repo.resolve(&file, 0, Choice::Ours).unwrap();
    s.write("f.txt", "edited\n");
    assert!(error(repo.unresolve(&file, &resolution)).contains("edited since"));
    assert_eq!(s.worktree("f.txt").unwrap(), "edited\n");
}

#[test]
fn a_file_that_changed_on_disk_is_left_alone() {
    let (s, repo, file) = two_conflicts();
    s.write("f.txt", "<<<<<<< a\nx\n=======\ny\n>>>>>>> b\n");
    assert!(error(repo.resolve(&file, 0, Choice::Ours)).contains("press r"));
    s.remove("f.txt");
    assert!(error(repo.resolve(&file, 0, Choice::Ours)).contains("press r"));
    assert!(!s.exists("f.txt"));
    // Settled elsewhere, with `git add`.
    s.write("f.txt", "done\n");
    s.stage("f.txt");
    assert!(error(repo.resolve(&file, 0, Choice::Ours)).contains("press r"));
    assert_eq!(s.worktree("f.txt").unwrap(), "done\n");
}

#[test]
fn a_region_needs_a_side() {
    let (_s, repo, file) = two_conflicts();
    assert!(error(repo.resolve(&file, 0, Choice::Working)).contains("choose a side"));
}

#[test]
fn a_failure_to_stage_puts_the_file_back() {
    let s = Scratch::new();
    s.conflict("f.txt", Some("a\n"), Some("b\n"), Some("c\n"));
    let repo = Repo::open(s.path()).unwrap();
    let file = repo.snapshot().unwrap()[0].clone();
    let original = s.worktree("f.txt").unwrap();
    // Another git process holds the index.
    s.write(".git/index.lock", "");
    repo.resolve(&file, 0, Choice::Ours).unwrap_err();
    assert_eq!(s.worktree("f.txt").unwrap(), original);
    s.remove(".git/index.lock");
    repo.resolve(&file, 0, Choice::Ours).unwrap();
    assert_eq!(s.index_content("f.txt").unwrap(), "b\n");
}

#[test]
fn an_ambiguous_region_is_left_to_an_editor() {
    let s = Scratch::new();
    s.conflict("f.md", Some("a\n"), Some("Title\n=======\n"), Some("c\n"));
    let repo = Repo::open(s.path()).unwrap();
    let file = repo.snapshot().unwrap()[0].clone();
    let original = s.worktree("f.md").unwrap();
    assert!(error(repo.resolve(&file, 0, Choice::Ours)).contains("more than one ======="));
    assert_eq!(s.worktree("f.md").unwrap(), original);
}

#[test]
fn text_that_is_not_utf8_survives() {
    let s = Scratch::new();
    s.conflict("f.txt", Some("a\n"), Some("b\n"), Some("c\n"));
    let mut bytes = b"caf\xe9\n".to_vec();
    bytes.extend(b"<<<<<<< HEAD\nna\xefve\n=======\ny\n>>>>>>> b\n");
    std::fs::write(s.path().join("f.txt"), bytes).unwrap();
    let repo = Repo::open(s.path()).unwrap();
    let file = repo.snapshot().unwrap()[0].clone();
    repo.resolve(&file, 0, Choice::Ours).unwrap();
    assert_eq!(
        std::fs::read(s.path().join("f.txt")).unwrap(),
        b"caf\xe9\nna\xefve\n"
    );
}

#[test]
fn deleted_by_them_keeps_or_deletes_the_file() {
    let (s, repo, file) = whole(Some("a\nb\n"), Some("a\nB\n"), None);
    assert!(label(&file).contains("only our side"));
    // The change that deleting would lose is on show.
    assert!(file.hunks[0]
        .rows
        .iter()
        .any(|r| r.new_text.as_deref() == Some("B")));

    let deleted = repo.resolve(&file, 0, Choice::Theirs).unwrap();
    assert!(!s.exists("dir/f.txt") && !s.conflicted("dir/f.txt") && !s.index_has("dir/f.txt"));

    // Undo brings it back even though its directory may be gone too.
    std::fs::remove_dir(s.path().join("dir")).unwrap();
    repo.unresolve(&file, &deleted).unwrap();
    assert_eq!(s.worktree("dir/f.txt").unwrap(), "a\nB\n");
    assert!(s.conflicted("dir/f.txt"));

    repo.resolve(&file, 0, Choice::Ours).unwrap();
    assert_eq!(s.index_content("dir/f.txt").unwrap(), "a\nB\n");
}

#[test]
fn deleted_by_us_keeps_or_deletes_the_file() {
    let (s, repo, file) = whole(Some("a\nb\n"), None, Some("a\nB\n"));
    assert!(label(&file).contains("only their side"));
    let kept = repo.resolve(&file, 0, Choice::Theirs).unwrap();
    assert_eq!(s.index_content("dir/f.txt").unwrap(), "a\nB\n");
    repo.unresolve(&file, &kept).unwrap();
    repo.resolve(&file, 0, Choice::Ours).unwrap();
    assert!(!s.exists("dir/f.txt") && !s.conflicted("dir/f.txt"));
}

#[test]
fn a_file_edited_by_hand_is_accepted_or_replaced() {
    let (s, repo, _) = two_conflicts();
    s.write("f.txt", "by hand\n");
    let file = repo.snapshot().unwrap()[0].clone();
    assert!(label(&file).contains("no conflict markers"));
    assert!(file.hunks[0]
        .rows
        .iter()
        .any(|r| r.new_text.as_deref() == Some("by hand")));

    assert!(error(repo.resolve(&file, 0, Choice::Both)).contains("whole file"));
    let taken = repo.resolve(&file, 0, Choice::Theirs).unwrap();
    assert_eq!(s.index_content("f.txt").unwrap(), THEIRS);
    repo.unresolve(&file, &taken).unwrap();
    let taken = repo.resolve(&file, 0, Choice::Ours).unwrap();
    assert_eq!(s.index_content("f.txt").unwrap(), OURS);
    repo.unresolve(&file, &taken).unwrap();

    repo.resolve(&file, 0, Choice::Working).unwrap();
    assert_eq!(s.index_content("f.txt").unwrap(), "by hand\n");
    assert!(!s.conflicted("f.txt"));
}

#[test]
fn broken_markers_are_never_staged() {
    let (s, repo, _) = two_conflicts();
    s.write("f.txt", "<<<<<<< HEAD\nx\n");
    let file = repo.snapshot().unwrap()[0].clone();
    assert!(label(&file).contains("cannot read"));
    assert!(error(repo.resolve(&file, 0, Choice::Working)).contains("still has conflict markers"));

    // Nor when a proper region next to them is settled.
    s.write(
        "f.txt",
        "<<<<<<< a\nx\n=======\ny\n>>>>>>> b\n>>>>>>> stray\n",
    );
    let file = repo.snapshot().unwrap()[0].clone();
    assert!(error(repo.resolve(&file, 0, Choice::Ours)).contains("stray"));
    assert!(s.worktree("f.txt").unwrap().contains("======="));
    assert!(s.conflicted("f.txt"));
}

#[test]
fn a_path_that_neither_side_has_is_confirmed_away() {
    let (s, repo, _) = whole(Some("a\nb\n"), Some("a\nB\n"), None);
    // What a rename on both sides leaves behind: only the ancestor's entry.
    let mut index = s.repo.index().unwrap();
    index.read(true).unwrap();
    index.remove(std::path::Path::new("dir/f.txt"), 2).unwrap();
    index.write().unwrap();
    s.remove("dir/f.txt");
    let file = repo.snapshot().unwrap()[0].clone();
    assert!(label(&file).contains("neither side"));
    repo.resolve(&file, 0, Choice::Working).unwrap();
    assert!(!s.conflicted("dir/f.txt"));
}

#[test]
fn a_file_without_an_ancestor_is_shown_whole() {
    let (s, repo, _) = whole(Some("a\nb\n"), Some("a\nB\n"), None);
    // What a rename to different names leaves at our name: only our entry.
    let mut index = s.repo.index().unwrap();
    index.read(true).unwrap();
    index.remove(std::path::Path::new("dir/f.txt"), 1).unwrap();
    index.write().unwrap();
    let file = repo.snapshot().unwrap()[0].clone();
    let added = file.hunks[0]
        .rows
        .iter()
        .filter(|r| r.kind == RowKind::Added);
    assert_eq!(added.count(), 2);
    repo.resolve(&file, 0, Choice::Ours).unwrap();
    assert_eq!(s.index_content("dir/f.txt").unwrap(), "a\nB\n");
}

#[cfg(unix)]
#[test]
fn a_symlink_conflict_is_left_to_git() {
    use std::os::unix::fs::symlink;
    let (s, repo, _) = whole(Some("a\n"), Some("b\n"), None);
    let mut index = s.repo.index().unwrap();
    index.read(true).unwrap();
    let mut link = index
        .get_path(std::path::Path::new("dir/f.txt"), 2)
        .unwrap();
    link.mode = 0o120000;
    index.add(&link).unwrap();
    index.write().unwrap();
    s.remove("dir/f.txt");
    symlink("../other.txt", s.path().join("dir/f.txt")).unwrap();
    let file = repo.snapshot().unwrap()[0].clone();
    assert!(error(repo.resolve(&file, 0, Choice::Theirs)).contains("resolve it with git"));
    assert_eq!(s.worktree("other.txt").unwrap(), "other\n");
}

#[test]
fn staging_and_discarding_refuse_a_conflicted_file() {
    let (s, repo, file) = two_conflicts();
    let original = s.worktree("f.txt");
    let hunk = &file.hunks[0];
    for result in [
        repo.stage_hunk(&file, hunk),
        repo.unstage_hunk(&file, hunk),
        repo.discard_hunk(&file, hunk),
        repo.discard_file(&file),
    ] {
        assert!(error(result).contains("must be resolved"));
    }
    assert_eq!(s.worktree("f.txt"), original);
}

mod session {
    //! Whole sessions, driven by keys through the real loop.
    use super::*;
    use crossterm::event::{Event, KeyCode, KeyEvent, KeyModifiers};
    use hawkshaw::app_loop::{completion_message, run, EventSource};
    use ratatui::{backend::TestBackend, Terminal};

    struct Keys(std::str::Chars<'static>);

    impl EventSource for Keys {
        fn next_event(&mut self) -> std::io::Result<Event> {
            let key = self.0.next().expect("the session should have ended");
            Ok(Event::Key(KeyEvent::new(
                KeyCode::Char(key),
                KeyModifiers::NONE,
            )))
        }
    }

    fn session(repo: &Repo, keys: &'static str) -> App {
        let mut app = App::new(repo.snapshot().unwrap());
        run(
            &mut Terminal::new(TestBackend::new(120, 30)).unwrap(),
            &mut Keys(keys.chars()),
            &mut app,
            repo,
            &mut support::TestClipboard::new(),
        )
        .unwrap();
        app
    }

    #[test]
    fn settling_every_conflict_ends_the_session() {
        let (s, repo, _) = two_conflicts();
        // Take ours, think again, take theirs; then keep both.
        let app = session(&repo, "1u23");
        let expected = "1\n2 theirs\n3\n4\n5\n6\n7\n8 ours\n8 theirs\n9\n";
        assert_eq!(s.index_content("f.txt").unwrap(), expected);
        assert!(completion_message(&app).unwrap().contains("2 resolved"));
    }

    #[test]
    fn a_skipped_conflict_stays_a_conflict() {
        let (s, repo, _) = two_conflicts();
        session(&repo, "n1");
        assert!(s.conflicted("f.txt"));
        assert!(s.worktree("f.txt").unwrap().contains("<<<<<<<"));
    }

    #[test]
    fn an_undo_that_is_refused_keeps_the_session_going() {
        let (s, repo, _) = two_conflicts();
        let mut app = App::new(repo.snapshot().unwrap());
        let mut press = |c| {
            let key = KeyEvent::new(KeyCode::Char(c), KeyModifiers::NONE);
            hawkshaw::event::dispatch(&mut app, &repo, key, 20, 120).unwrap();
        };
        press('1');
        s.write("f.txt", "edited\n");
        press('u');
        assert!(app.flash.unwrap().contains("edited since"));
        assert_eq!(app.files[0].hunks[0].verdict, Verdict::Resolved);
    }
}
