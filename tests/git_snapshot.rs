//! Integration tests for the git snapshot layer, against real scratch repos.

mod support;

use hawkshaw::git::Repo;
use hawkshaw::model::{FileStatus, RowKind};
use support::{entry, paths_of, Scratch};

#[test]
fn clean_tree_yields_empty_snapshot() {
    let s = Scratch::new();
    s.write("a.txt", "one\ntwo\n");
    s.commit_all("init");

    let repo = Repo::open(s.path()).unwrap();
    assert!(repo.snapshot().unwrap().is_empty());
}

#[test]
fn classifies_modified_untracked_deleted_and_ignores_staged() {
    let s = Scratch::new();
    s.write("keep.txt", "a\nb\nc\n");
    s.write("del.txt", "x\ny\n");
    s.write("stay_staged.txt", "1\n");
    s.commit_all("init");

    // Unstaged modification.
    s.write("keep.txt", "a\nB\nc\n");
    // Working-tree deletion.
    s.remove("del.txt");
    // Untracked file.
    s.write("new.txt", "hello\nworld\n");
    // Fully-staged change (no further working-tree edit) → out of scope.
    s.write("stay_staged.txt", "2\n");
    s.stage("stay_staged.txt");

    let repo = Repo::open(s.path()).unwrap();
    let entries = repo.snapshot().unwrap();

    let paths = paths_of(&entries);
    assert!(paths.contains(&"keep.txt".to_string()));
    assert!(paths.contains(&"del.txt".to_string()));
    assert!(paths.contains(&"new.txt".to_string()));
    assert!(
        !paths.iter().any(|p| p.contains("stay_staged")),
        "fully-staged files must be excluded, got {paths:?}"
    );

    assert_eq!(entry(&entries, "keep.txt").status, FileStatus::Modified);
    assert_eq!(entry(&entries, "del.txt").status, FileStatus::Deleted);
    assert_eq!(entry(&entries, "new.txt").status, FileStatus::Untracked);
}

#[test]
fn modified_file_has_hunk_with_raw_patch_and_rows() {
    let s = Scratch::new();
    s.write("code.rs", "fn a() {}\nfn b() {}\nfn c() {}\n");
    s.commit_all("init");
    s.write("code.rs", "fn a() {}\nfn B() {}\nfn c() {}\n");

    let repo = Repo::open(s.path()).unwrap();
    let entries = repo.snapshot().unwrap();
    let e = entry(&entries, "code.rs");

    assert_eq!(e.hunks.len(), 1);
    let h = &e.hunks[0];
    // The raw patch is the unified-diff text for just this hunk.
    assert!(h.raw_patch.starts_with("@@"));
    assert!(h.raw_patch.contains("-fn b() {}"));
    assert!(h.raw_patch.contains("+fn B() {}"));
    // The b()→B() line is similar enough to pair into a single Modified row
    // with intra-line highlight spans; context rows remain.
    let kinds: Vec<RowKind> = h.rows.iter().map(|r| r.kind).collect();
    assert!(kinds.contains(&RowKind::Modified));
    assert!(kinds.contains(&RowKind::Context));
    let modified = h.rows.iter().find(|r| r.kind == RowKind::Modified).unwrap();
    assert!(!modified.old_spans.is_empty());
    assert!(!modified.new_spans.is_empty());
}

#[test]
fn untracked_file_renders_as_all_additions() {
    let s = Scratch::new();
    s.write("seed.txt", "seed\n");
    s.commit_all("init");
    s.write("fresh.txt", "alpha\nbeta\ngamma\n");

    let repo = Repo::open(s.path()).unwrap();
    let entries = repo.snapshot().unwrap();
    let e = entry(&entries, "fresh.txt");

    assert_eq!(e.status, FileStatus::Untracked);
    assert_eq!(e.hunks.len(), 1);
    let rows = &e.hunks[0].rows;
    assert_eq!(rows.len(), 3);
    assert!(rows.iter().all(|r| r.kind == RowKind::Added));
    assert_eq!(rows[0].new_text.as_deref(), Some("alpha"));
    assert_eq!(rows[0].new_lineno, Some(1));
    assert_eq!(rows[2].new_lineno, Some(3));
    assert!(rows.iter().all(|r| r.old_text.is_none()));
}

#[cfg(unix)]
#[test]
fn untracked_directory_symlink_uses_link_target_as_content() {
    use std::os::unix::fs::symlink;

    let s = Scratch::new();
    s.write("seed.txt", "seed\n");
    s.commit_all("init");
    std::fs::create_dir(s.path().join("packages")).unwrap();
    symlink("packages", s.path().join("package-link")).unwrap();

    let repo = Repo::open(s.path()).unwrap();
    let entries = repo.snapshot().unwrap();
    let e = entry(&entries, "package-link");

    assert_eq!(e.status, FileStatus::Untracked);
    assert_eq!(e.hunks.len(), 1);
    assert_eq!(e.hunks[0].rows.len(), 1);
    assert_eq!(e.hunks[0].rows[0].new_text.as_deref(), Some("packages"));
}

#[cfg(unix)]
#[test]
fn untracked_broken_symlink_uses_link_target_as_content() {
    use std::os::unix::fs::symlink;

    let s = Scratch::new();
    s.write("seed.txt", "seed\n");
    s.commit_all("init");
    symlink("missing-target", s.path().join("broken-link")).unwrap();

    let repo = Repo::open(s.path()).unwrap();
    let entries = repo.snapshot().unwrap();
    let e = entry(&entries, "broken-link");

    assert_eq!(e.status, FileStatus::Untracked);
    assert_eq!(
        e.hunks[0].rows[0].new_text.as_deref(),
        Some("missing-target")
    );
}

#[test]
fn empty_untracked_file_yields_a_hunk_with_no_rows() {
    let s = Scratch::new();
    s.write("seed.txt", "seed\n");
    s.commit_all("init");
    s.write("empty.txt", "");

    let repo = Repo::open(s.path()).unwrap();
    let entries = repo.snapshot().unwrap();
    let e = entry(&entries, "empty.txt");
    assert_eq!(e.status, FileStatus::Untracked);
    assert_eq!(e.hunks.len(), 1);
    assert!(e.hunks[0].rows.is_empty());
}

#[test]
fn deleted_file_renders_as_all_removals() {
    let s = Scratch::new();
    s.write("gone.txt", "first\nsecond\n");
    s.commit_all("init");
    s.remove("gone.txt");

    let repo = Repo::open(s.path()).unwrap();
    let entries = repo.snapshot().unwrap();
    let e = entry(&entries, "gone.txt");

    assert_eq!(e.status, FileStatus::Deleted);
    assert_eq!(e.hunks.len(), 1);
    let rows = &e.hunks[0].rows;
    assert_eq!(rows.len(), 2);
    assert!(rows.iter().all(|r| r.kind == RowKind::Removed));
    assert_eq!(rows[0].old_text.as_deref(), Some("first"));
    assert!(rows.iter().all(|r| r.new_text.is_none()));
}

#[test]
fn handles_files_without_trailing_newline() {
    let s = Scratch::new();
    s.write("nonl.txt", "alpha\nbeta"); // no trailing newline
    s.commit_all("init");
    s.write("nonl.txt", "alpha\nBETA"); // still no trailing newline

    let repo = Repo::open(s.path()).unwrap();
    let entries = repo.snapshot().unwrap();
    let e = entry(&entries, "nonl.txt");
    // The "\ No newline at end of file" marker is preserved in the raw patch.
    assert!(e.hunks[0]
        .raw_patch
        .contains("\\ No newline at end of file"));
    assert!(e.hunks[0].rows.iter().any(|r| r.kind == RowKind::Added));
}

#[test]
fn binary_file_change_produces_a_whole_file_hunk() {
    let s = Scratch::new();
    // A file with a NUL byte is treated as binary by git.
    s.write("blob.bin", "\u{0}\u{1}\u{2}seed\n");
    s.commit_all("init");
    s.write("blob.bin", "\u{0}\u{1}\u{2}changed\n");

    let repo = Repo::open(s.path()).unwrap();
    let entries = repo.snapshot().unwrap();
    let e = entry(&entries, "blob.bin");
    assert_eq!(e.status, FileStatus::Modified);
    assert_eq!(e.hunks.len(), 1);
    assert!(e.hunks[0].raw_patch.is_empty());
    assert_eq!(e.hunks[0].rows.len(), 1);
    assert!(e.hunks[0].rows[0]
        .new_text
        .as_deref()
        .unwrap()
        .contains("whole-file verdict"));
}

#[test]
fn untracked_binary_file_produces_a_whole_file_hunk() {
    let s = Scratch::new();
    s.write("seed.txt", "seed\n");
    s.commit_all("init");
    std::fs::write(s.path().join("image.png"), b"\x89PNG\r\n\x1a\n\0binary").unwrap();

    let repo = Repo::open(s.path()).unwrap();
    let entries = repo.snapshot().unwrap();
    let e = entry(&entries, "image.png");

    assert_eq!(e.status, FileStatus::Untracked);
    assert_eq!(e.hunks.len(), 1);
    assert_eq!(e.hunks[0].rows.len(), 1);
    assert!(e.hunks[0].rows[0]
        .new_text
        .as_deref()
        .unwrap()
        .contains("whole-file verdict"));
}

#[test]
fn gitignored_unstaged_files_are_excluded() {
    let s = Scratch::new();
    s.write(".gitignore", "ignored.txt\nbuild/\n");
    s.write("seed.txt", "seed\n");
    s.commit_all("init");

    // An unstaged, git-ignored file (and a whole ignored directory) must not
    // appear in the snapshot, while a normal untracked file still does.
    s.write("ignored.txt", "secret\n");
    s.write("build/artifact.o", "binary-ish\n");
    s.write("tracked_new.txt", "review me\n");

    let repo = Repo::open(s.path()).unwrap();
    let paths = paths_of(&repo.snapshot().unwrap());

    assert!(
        !paths.iter().any(|p| p.contains("ignored.txt")),
        "git-ignored files must be excluded, got {paths:?}"
    );
    assert!(
        !paths.iter().any(|p| p.contains("build/")),
        "files under an ignored directory must be excluded, got {paths:?}"
    );
    assert!(
        paths.iter().any(|p| p == "tracked_new.txt"),
        "non-ignored untracked files must still appear, got {paths:?}"
    );
}

#[test]
fn global_excludesfile_files_are_excluded() {
    let s = Scratch::new();
    s.write("seed.txt", "seed\n");
    s.commit_all("init");

    // A global ignore file kept outside the work tree, wired via
    // `core.excludesfile` (absolute path) the way a user's `~/.gitconfig` would.
    let home = tempfile::tempdir().unwrap();
    let global = home.path().join("gitignore_global");
    std::fs::write(&global, "*.log\ncache/\n").unwrap();
    s.repo
        .config()
        .unwrap()
        .set_str("core.excludesfile", global.to_str().unwrap())
        .unwrap();

    s.write("debug.log", "noisy\n");
    s.write("cache/blob", "junk\n");
    s.write("review_me.txt", "real change\n");

    let repo = Repo::open(s.path()).unwrap();
    let paths = paths_of(&repo.snapshot().unwrap());

    assert!(
        !paths.iter().any(|p| p.contains("debug.log")),
        "globally-ignored files must be excluded, got {paths:?}"
    );
    assert!(
        !paths.iter().any(|p| p.contains("cache/")),
        "files under a globally-ignored directory must be excluded, got {paths:?}"
    );
    assert!(
        paths.iter().any(|p| p == "review_me.txt"),
        "non-ignored files must still appear, got {paths:?}"
    );
}

#[test]
fn open_rejects_a_non_repo_directory() {
    // The search walks upward, so a temp dir inside some repository would be
    // found as part of it. Bound the search at the temp dir itself.
    let dir = tempfile::tempdir().unwrap();
    let start = dir.path().join("work/deeper");
    std::fs::create_dir_all(&start).unwrap();
    assert!(Repo::open_within(&start, dir.path()).is_err());
}

#[test]
fn open_within_still_finds_a_repository_below_the_ceiling() {
    let s = Scratch::new();
    s.write("nested/a.txt", "one\n");
    s.commit_all("init");
    let repo = Repo::open_within(s.path().join("nested"), s.path().parent().unwrap());
    assert!(repo.is_ok());
}

#[test]
fn deleted_binary_file_produces_a_whole_file_hunk() {
    let s = Scratch::new();
    // A file with a NUL byte is treated as binary by git.
    s.write("blob.bin", "\u{0}\u{1}\u{2}seed\n");
    s.commit_all("init");
    std::fs::remove_file(s.path().join("blob.bin")).unwrap();

    let repo = Repo::open(s.path()).unwrap();
    let entries = repo.snapshot().unwrap();
    let e = entry(&entries, "blob.bin");

    assert_eq!(e.status, FileStatus::Deleted);
    assert_eq!(e.hunks.len(), 1);
    assert!(e.hunks[0].raw_patch.is_empty());
    assert_eq!(e.hunks[0].rows.len(), 1);
    // A deletion is rendered as a removed row, so the placeholder text sits on
    // the old side rather than the new.
    assert_eq!(e.hunks[0].rows[0].kind, RowKind::Removed);
    assert!(e.hunks[0].rows[0]
        .old_text
        .as_deref()
        .unwrap()
        .contains("whole-file verdict"));
}

#[test]
fn opens_the_repository_from_a_sub_directory() {
    let s = Scratch::new();
    s.write("a.txt", "one\n");
    s.write("nested/deeper/b.txt", "two\n");
    s.commit_all("init");
    s.write("a.txt", "ONE\n");
    s.write("nested/deeper/new.txt", "fresh\n");

    let repo = Repo::open(s.path().join("nested/deeper")).unwrap();
    let paths = paths_of(&repo.snapshot().unwrap());
    // Paths stay relative to the work-tree root, and the whole tree is in
    // scope, exactly as `git status` reports it from a sub-directory.
    assert!(paths.contains(&"a.txt".to_string()), "{paths:?}");
    assert!(
        paths.contains(&"nested/deeper/new.txt".to_string()),
        "{paths:?}"
    );
}

/// Make `rel` a nested git repository holding one committed file.
fn nested_repo(s: &Scratch, rel: &str, contents: &str) -> git2::Repository {
    let inner = git2::Repository::init(s.path().join(rel)).unwrap();
    commit_in(&inner, "logo.svg", contents);
    inner
}

fn commit_in(repo: &git2::Repository, file: &str, contents: &str) {
    std::fs::write(repo.workdir().unwrap().join(file), contents).unwrap();
    let mut index = repo.index().unwrap();
    index.add_path(std::path::Path::new(file)).unwrap();
    index.write().unwrap();
    let tree = repo.find_tree(index.write_tree().unwrap()).unwrap();
    let sig = git2::Signature::now("T", "t@example.com").unwrap();
    let parent = repo.head().ok().and_then(|h| h.peel_to_commit().ok());
    let parents: Vec<&git2::Commit> = parent.iter().collect();
    repo.commit(Some("HEAD"), &sig, &sig, "c", &tree, &parents)
        .unwrap();
}

#[test]
fn skips_an_untracked_nested_repository() {
    let s = Scratch::new();
    s.write("a.txt", "one\n");
    s.commit_all("init");
    s.write("a.txt", "ONE\n");
    // A cloned-but-uncommitted submodule: git reports it as `?? brand/`.
    nested_repo(&s, "brand", "<svg/>\n");

    let repo = Repo::open(s.path()).unwrap();
    let paths = paths_of(&repo.snapshot().unwrap());
    assert_eq!(paths, vec!["a.txt".to_string()]);
}

#[test]
fn skips_a_committed_submodule_with_new_commits() {
    let s = Scratch::new();
    s.write("a.txt", "one\n");
    s.commit_all("init");
    let inner = nested_repo(&s, "brand", "<svg/>\n");
    // Record `brand` as a gitlink (mode 160000), as `git submodule add` does.
    let head = inner.head().unwrap().target().unwrap();
    let mut index = s.repo.index().unwrap();
    let mut gitlink = index.get_path(std::path::Path::new("a.txt"), 0).unwrap();
    gitlink.path = b"brand".to_vec();
    gitlink.mode = 0o160000;
    gitlink.id = head;
    gitlink.flags = 5; // path length, no stage bits
    index.add(&gitlink).unwrap();
    index.write().unwrap();
    s.commit_all("add submodule");
    s.write("a.txt", "ONE\n");
    // Move the submodule on: git reports `modified: brand (new commits)`.
    commit_in(&inner, "logo.svg", "<svg></svg>\n");

    let repo = Repo::open(s.path()).unwrap();
    let paths = paths_of(&repo.snapshot().unwrap());
    assert_eq!(paths, vec!["a.txt".to_string()]);
}
