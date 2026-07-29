//! Integration tests for the apply layer — the spec's highest-risk area.
//! Each verdict is checked against BOTH the index and the working tree, across
//! the modified / untracked / deleted file statuses.

mod support;

use hawkshaw::git::{Repo, VerdictApply};
use hawkshaw::model::FileStatus;
use support::Scratch;

// 16 lines so two edits (lines 2 and 14) sit in separate hunks under the
// default 3-line context (their context windows do not touch).
const BASE: &str = "line1\nline2\nline3\nline4\nline5\nline6\nline7\nline8\n\
line9\nline10\nline11\nline12\nline13\nline14\nline15\nline16\n";
const EDITED: &str = "line1\nLINE2\nline3\nline4\nline5\nline6\nline7\nline8\n\
line9\nline10\nline11\nline12\nline13\nLINE14\nline15\nline16\n";
// BASE with only the first edit (line 2) applied.
const ONLY_FIRST: &str = "line1\nLINE2\nline3\nline4\nline5\nline6\nline7\nline8\n\
line9\nline10\nline11\nline12\nline13\nline14\nline15\nline16\n";

fn modified_repo() -> Scratch {
    let s = Scratch::new();
    s.write("f.txt", BASE);
    s.commit_all("init");
    s.write("f.txt", EDITED);
    s
}

#[test]
fn stage_hunk_updates_index_only_leaving_worktree_untouched() {
    let s = modified_repo();
    let repo = Repo::open(s.path()).unwrap();
    let file = repo.snapshot().unwrap().into_iter().next().unwrap();
    assert_eq!(file.status, FileStatus::Modified);
    assert_eq!(file.hunks.len(), 2);

    // Stage only the first hunk (line 2 → LINE2).
    repo.stage_hunk(&file, &file.hunks[0]).unwrap();

    // Index reflects hunk 0 only; hunk 1 (line 14) is NOT staged yet.
    assert_eq!(s.index_content("f.txt").unwrap(), ONLY_FIRST);
    // Working tree is unchanged — both edits still present on disk.
    assert_eq!(s.worktree("f.txt").unwrap(), EDITED);
}

#[test]
fn staging_both_hunks_sequentially_stages_the_whole_change() {
    let s = modified_repo();
    let repo = Repo::open(s.path()).unwrap();
    let file = repo.snapshot().unwrap().into_iter().next().unwrap();

    repo.stage_hunk(&file, &file.hunks[0]).unwrap();
    repo.stage_hunk(&file, &file.hunks[1]).unwrap();

    assert_eq!(s.index_content("f.txt").unwrap(), EDITED);
    assert_eq!(s.worktree("f.txt").unwrap(), EDITED);
}

#[test]
fn binary_change_can_be_staged_undone_and_discarded_as_a_whole_file() {
    let s = Scratch::new();
    s.write("image.bin", "\0original");
    s.commit_all("init");
    s.write("image.bin", "\0changed");
    let repo = Repo::open(s.path()).unwrap();
    let file = repo.snapshot().unwrap().into_iter().next().unwrap();
    let hunk = &file.hunks[0];

    repo.stage_hunk(&file, hunk).unwrap();
    assert_eq!(s.index_content("image.bin").unwrap(), "\0changed");
    assert_eq!(s.worktree("image.bin").unwrap(), "\0changed");

    repo.unstage_hunk(&file, hunk).unwrap();
    assert_eq!(s.index_content("image.bin").unwrap(), "\0original");

    repo.discard_hunk(&file, hunk).unwrap();
    assert_eq!(s.worktree("image.bin").unwrap(), "\0original");
}

#[test]
fn staging_a_hunk_that_shifts_line_numbers_then_a_later_hunk() {
    // hunk 0 inserts lines (shifting hunk 1's position) to stress offset
    // handling when applying the second hunk to an already-modified index.
    let s = Scratch::new();
    s.write("f.txt", BASE);
    s.commit_all("init");
    let shifted = "line1\nline2\nINSERTED_A\nINSERTED_B\nline3\nline4\nline5\n\
line6\nline7\nline8\nline9\nline10\nline11\nline12\nline13\nLINE14\nline15\nline16\n";
    s.write("f.txt", shifted);
    let repo = Repo::open(s.path()).unwrap();
    let file = repo.snapshot().unwrap().into_iter().next().unwrap();
    assert_eq!(file.hunks.len(), 2);

    repo.stage_hunk(&file, &file.hunks[0]).unwrap();
    repo.stage_hunk(&file, &file.hunks[1]).unwrap();

    assert_eq!(s.index_content("f.txt").unwrap(), shifted);
}

#[test]
fn discard_hunk_reverts_that_hunk_in_the_worktree_only() {
    let s = modified_repo();
    let repo = Repo::open(s.path()).unwrap();
    let file = repo.snapshot().unwrap().into_iter().next().unwrap();

    // Discard the second hunk (LINE14 → line14); first hunk (LINE2) stays.
    repo.discard_hunk(&file, &file.hunks[1]).unwrap();

    assert_eq!(s.worktree("f.txt").unwrap(), ONLY_FIRST);
    // Index was never touched (still the committed base).
    assert_eq!(s.index_content("f.txt").unwrap(), BASE);
}

#[test]
fn discard_file_restores_the_whole_file_to_head() {
    let s = modified_repo();
    let repo = Repo::open(s.path()).unwrap();
    let file = repo.snapshot().unwrap().into_iter().next().unwrap();

    repo.discard_file(&file).unwrap();

    assert_eq!(s.worktree("f.txt").unwrap(), BASE);
}

#[test]
fn stage_untracked_adds_the_file_to_the_index() {
    let s = Scratch::new();
    s.write("seed.txt", "seed\n");
    s.commit_all("init");
    s.write("new.txt", "hello\nworld\n");
    let repo = Repo::open(s.path()).unwrap();
    let file = repo
        .snapshot()
        .unwrap()
        .into_iter()
        .find(|f| f.path.to_str() == Some("new.txt"))
        .unwrap();
    assert_eq!(file.status, FileStatus::Untracked);

    repo.stage_hunk(&file, &file.hunks[0]).unwrap();

    assert!(s.index_has("new.txt"));
    assert_eq!(s.index_content("new.txt").unwrap(), "hello\nworld\n");
}

#[test]
fn discard_untracked_deletes_the_file() {
    let s = Scratch::new();
    s.write("seed.txt", "seed\n");
    s.commit_all("init");
    s.write("junk.txt", "junk\n");
    let repo = Repo::open(s.path()).unwrap();
    let file = repo
        .snapshot()
        .unwrap()
        .into_iter()
        .find(|f| f.path.to_str() == Some("junk.txt"))
        .unwrap();

    repo.discard_hunk(&file, &file.hunks[0]).unwrap();
    assert!(!s.exists("junk.txt"));
}

#[test]
fn discard_untracked_via_discard_file_deletes_the_file() {
    let s = Scratch::new();
    s.write("seed.txt", "seed\n");
    s.commit_all("init");
    s.write("junk.txt", "junk\n");
    let repo = Repo::open(s.path()).unwrap();
    let file = repo
        .snapshot()
        .unwrap()
        .into_iter()
        .find(|f| f.path.to_str() == Some("junk.txt"))
        .unwrap();

    repo.discard_file(&file).unwrap();
    assert!(!s.exists("junk.txt"));
}

#[test]
fn stage_deleted_stages_the_deletion() {
    let s = Scratch::new();
    s.write("gone.txt", "bye\n");
    s.commit_all("init");
    s.remove("gone.txt");
    let repo = Repo::open(s.path()).unwrap();
    let file = repo.snapshot().unwrap().into_iter().next().unwrap();
    assert_eq!(file.status, FileStatus::Deleted);

    repo.stage_hunk(&file, &file.hunks[0]).unwrap();

    // Deletion is staged: the path is gone from the index.
    assert!(!s.index_has("gone.txt"));
}

#[test]
fn resnapshot_rereads_the_working_tree() {
    let s = modified_repo();
    let repo = Repo::open(s.path()).unwrap();
    let snap = repo.resnapshot().unwrap();
    assert_eq!(snap.len(), 1);
    assert_eq!(snap[0].status, FileStatus::Modified);
    // Staging everything, a fresh resnapshot has no unstaged changes left.
    let file = snap.into_iter().next().unwrap();
    for hunk in &file.hunks {
        repo.stage_hunk(&file, hunk).unwrap();
    }
    assert!(repo.resnapshot().unwrap().is_empty());
}

#[test]
fn ignore_file_appends_a_rooted_pattern_and_refreshes() {
    let s = Scratch::new();
    s.write("seed.txt", "seed\n");
    s.commit_all("init");
    s.write("tmp/report[1].png", "image");
    let repo = Repo::open(s.path()).unwrap();
    let file = repo.snapshot().unwrap().into_iter().next().unwrap();

    let refreshed = repo.ignore(&file, false).unwrap();

    assert!(!refreshed.iter().any(|entry| entry.path == file.path));
    assert_eq!(
        s.worktree(".gitignore").unwrap(),
        "/tmp/report\\[1\\].png\n"
    );
}

#[test]
fn ignore_directory_preserves_existing_gitignore_and_refreshes() {
    let s = Scratch::new();
    s.write(".gitignore", "target/");
    s.write("seed.txt", "seed\n");
    s.commit_all("init");
    s.write("artifacts/icons/logo.png", "image");
    let repo = Repo::open(s.path()).unwrap();
    let file = repo.snapshot().unwrap().into_iter().next().unwrap();

    let refreshed = repo.ignore(&file, true).unwrap();

    assert!(!refreshed.iter().any(|entry| entry.path == file.path));
    assert_eq!(
        s.worktree(".gitignore").unwrap(),
        "target/\n/artifacts/icons/\n"
    );
}

#[test]
fn ignore_rejects_tracked_files_and_root_directory_requests() {
    let s = modified_repo();
    let repo = Repo::open(s.path()).unwrap();
    let tracked = repo.snapshot().unwrap().into_iter().next().unwrap();
    assert!(repo.ignore(&tracked, false).is_err());

    s.write("root.tmp", "temporary");
    let root = repo
        .snapshot()
        .unwrap()
        .into_iter()
        .find(|file| file.path == std::path::Path::new("root.tmp"))
        .unwrap();
    assert!(repo.ignore(&root, true).is_err());
}

#[test]
fn unstage_modified_hunk_reverses_the_index() {
    let s = modified_repo();
    let repo = Repo::open(s.path()).unwrap();
    let file = repo.snapshot().unwrap().into_iter().next().unwrap();
    repo.stage_hunk(&file, &file.hunks[0]).unwrap();
    assert_eq!(s.index_content("f.txt").unwrap(), ONLY_FIRST);

    // Undo the stage: index returns to the committed base, worktree untouched.
    repo.unstage_hunk(&file, &file.hunks[0]).unwrap();
    assert_eq!(s.index_content("f.txt").unwrap(), BASE);
    assert_eq!(s.worktree("f.txt").unwrap(), EDITED);
}

#[test]
fn unstage_untracked_untracks_the_file() {
    let s = Scratch::new();
    s.write("seed.txt", "seed\n");
    s.commit_all("init");
    s.write("new.txt", "hi\n");
    let repo = Repo::open(s.path()).unwrap();
    let file = repo
        .snapshot()
        .unwrap()
        .into_iter()
        .find(|f| f.path.to_str() == Some("new.txt"))
        .unwrap();
    repo.stage_hunk(&file, &file.hunks[0]).unwrap();
    assert!(s.index_has("new.txt"));

    repo.unstage_hunk(&file, &file.hunks[0]).unwrap();
    assert!(!s.index_has("new.txt"));
}

#[test]
fn unstage_deleted_restores_the_index_entry() {
    let s = Scratch::new();
    s.write("gone.txt", "bye\n");
    s.commit_all("init");
    s.remove("gone.txt");
    let repo = Repo::open(s.path()).unwrap();
    let file = repo.snapshot().unwrap().into_iter().next().unwrap();
    repo.stage_hunk(&file, &file.hunks[0]).unwrap();
    assert!(!s.index_has("gone.txt"));

    // Undo the staged deletion: the index entry comes back from HEAD.
    repo.unstage_hunk(&file, &file.hunks[0]).unwrap();
    assert_eq!(s.index_content("gone.txt").unwrap(), "bye\n");
}

#[test]
fn discard_deleted_restores_the_file() {
    let s = Scratch::new();
    s.write("gone.txt", "bye\n");
    s.commit_all("init");
    s.remove("gone.txt");
    let repo = Repo::open(s.path()).unwrap();
    let file = repo.snapshot().unwrap().into_iter().next().unwrap();

    repo.discard_hunk(&file, &file.hunks[0]).unwrap();
    assert_eq!(s.worktree("gone.txt").unwrap(), "bye\n");
}

#[test]
fn ignore_refuses_paths_containing_a_line_break() {
    let s = Scratch::new();
    s.write("seed.txt", "seed\n");
    s.commit_all("init");
    // Git permits newlines in filenames on POSIX platforms, but `.gitignore` is
    // line-based: writing one verbatim would split into two rules, the second an
    // unrooted pattern matching that name anywhere in the tree.
    s.write("evil\nnotes.txt", "x");
    let repo = Repo::open(s.path()).unwrap();
    let file = repo
        .snapshot()
        .unwrap()
        .into_iter()
        .find(|f| f.path.to_string_lossy().contains('\n'))
        .expect("the newline-named file must reach the snapshot");

    assert!(repo.ignore(&file, false).is_err());
    // Nothing was appended, so no stray rule can leak in.
    assert!(s.worktree(".gitignore").is_none());
}

#[test]
fn ignore_quotes_trailing_spaces_so_the_rule_still_matches() {
    let s = Scratch::new();
    s.write("seed.txt", "seed\n");
    s.commit_all("init");
    s.write("trail ", "x");
    let repo = Repo::open(s.path()).unwrap();
    let file = repo
        .snapshot()
        .unwrap()
        .into_iter()
        .find(|f| f.path.to_string_lossy().ends_with(' '))
        .expect("the space-suffixed file must reach the snapshot");

    let refreshed = repo.ignore(&file, false).unwrap();

    assert_eq!(s.worktree(".gitignore").unwrap(), "/trail\\ \n");
    // The point of the quoting: git must actually honour the rule.
    assert!(
        !refreshed.iter().any(|entry| entry.path == file.path),
        "the ignored file must disappear from the snapshot, got {:?}",
        refreshed
            .iter()
            .map(|f| f.path.to_string_lossy().to_string())
            .collect::<Vec<_>>()
    );
}
