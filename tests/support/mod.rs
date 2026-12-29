//! Shared test fixture: a throwaway on-disk git repository built with `git2`,
//! used by the git-layer integration tests. Lives under `tests/support/` so it
//! is compiled as a submodule of each test crate, not as its own test binary.

#![allow(dead_code)] // not every helper is used by every test file

use std::fs;
use std::path::{Path, PathBuf};

use git2::{Repository, Signature};

/// A temporary git repo that cleans itself up when dropped.
pub struct Scratch {
    dir: tempfile::TempDir,
    pub repo: Repository,
}

impl Scratch {
    /// Initialise an empty repo with a deterministic identity configured.
    pub fn new() -> Scratch {
        let dir = tempfile::tempdir().expect("tempdir");
        let repo = Repository::init(dir.path()).expect("git init");
        Scratch { dir, repo }
    }

    /// Absolute path to the working directory.
    pub fn path(&self) -> &Path {
        self.dir.path()
    }

    fn abs(&self, rel: &str) -> PathBuf {
        self.dir.path().join(rel)
    }

    /// Write (creating parent dirs) a working-tree file.
    pub fn write(&self, rel: &str, contents: &str) {
        let p = self.abs(rel);
        if let Some(parent) = p.parent() {
            fs::create_dir_all(parent).expect("mkdir -p");
        }
        fs::write(p, contents).expect("write file");
    }

    /// Delete a working-tree file.
    pub fn remove(&self, rel: &str) {
        fs::remove_file(self.abs(rel)).expect("remove file");
    }

    /// Stage a single path into the index.
    pub fn stage(&self, rel: &str) {
        let mut index = self.repo.index().expect("index");
        index.add_path(Path::new(rel)).expect("add_path");
        index.write().expect("index write");
    }

    /// Stage a deletion of a path in the index.
    pub fn stage_removal(&self, rel: &str) {
        let mut index = self.repo.index().expect("index");
        index.remove_path(Path::new(rel)).expect("remove_path");
        index.write().expect("index write");
    }

    /// Stage every change and create a commit.
    pub fn commit_all(&self, message: &str) {
        let mut index = self.repo.index().expect("index");
        index
            .add_all(["*"], git2::IndexAddOption::DEFAULT, None)
            .expect("add_all");
        index.write().expect("index write");
        let tree_id = index.write_tree().expect("write_tree");
        let tree = self.repo.find_tree(tree_id).expect("find_tree");
        let sig = Signature::now("Hawkshaw Test", "test@example.com").expect("signature");
        let parents = match self.repo.head().ok().and_then(|h| h.target()) {
            Some(oid) => vec![self.repo.find_commit(oid).expect("parent commit")],
            None => vec![],
        };
        let parent_refs: Vec<&git2::Commit> = parents.iter().collect();
        self.repo
            .commit(Some("HEAD"), &sig, &sig, message, &tree, &parent_refs)
            .expect("commit");
    }

    /// Merge two branches that each changed `rel` away from `base`, leaving the
    /// repository mid-merge. `None` means the file does not exist on that side.
    pub fn conflict(
        &self,
        rel: &str,
        base: Option<&str>,
        ours: Option<&str>,
        theirs: Option<&str>,
    ) {
        let set = |content: Option<&str>| match content {
            Some(text) => self.write(rel, text),
            None if self.exists(rel) => self.remove(rel),
            None => {}
        };
        let head = || self.repo.head().unwrap().peel_to_commit().unwrap();
        self.write("other.txt", "other\n");
        set(base);
        self.commit_all("base");
        let base_commit = head();
        set(theirs);
        self.write("theirs.txt", "theirs\n");
        self.commit_all("theirs");
        let their_commit = head();
        self.repo.branch("feature", &their_commit, true).unwrap();
        self.repo
            .reset(base_commit.as_object(), git2::ResetType::Hard, None)
            .unwrap();
        set(ours);
        self.write("ours.txt", "ours\n");
        self.commit_all("ours");

        let branch = self.repo.find_reference("refs/heads/feature").unwrap();
        let annotated = self.repo.reference_to_annotated_commit(&branch).unwrap();
        let mut checkout = git2::build::CheckoutBuilder::new();
        checkout
            .safe()
            .allow_conflicts(true)
            .conflict_style_merge(true);
        self.repo
            .merge(&[&annotated], None, Some(&mut checkout))
            .unwrap();
        assert!(self.conflicted(rel), "the merge should conflict");
    }

    /// Whether the on-disk index still holds a conflict for a path.
    pub fn conflicted(&self, rel: &str) -> bool {
        let mut index = self.repo.index().expect("index");
        index.read(true).expect("reload index");
        let conflicted = index.conflict_get(Path::new(rel)).is_ok();
        conflicted
    }

    /// Read a working-tree file, or `None` if it is absent.
    pub fn worktree(&self, rel: &str) -> Option<String> {
        fs::read_to_string(self.abs(rel)).ok()
    }

    /// Whether a working-tree file exists.
    pub fn exists(&self, rel: &str) -> bool {
        self.abs(rel).exists()
    }

    /// The staged (index) content of a path, reading the on-disk index fresh.
    pub fn index_content(&self, rel: &str) -> Option<String> {
        let mut index = self.repo.index().expect("index");
        index.read(true).expect("reload index");
        let entry = index.get_path(Path::new(rel), 0)?;
        let blob = self.repo.find_blob(entry.id).expect("blob");
        Some(String::from_utf8_lossy(blob.content()).into_owned())
    }

    /// Whether the index has an entry for the path (i.e. it is tracked/staged).
    pub fn index_has(&self, rel: &str) -> bool {
        self.index_content(rel).is_some()
    }
}

impl Default for Scratch {
    fn default() -> Self {
        Scratch::new()
    }
}

/// A clipboard sink for end-to-end tests: records each copied payload.
pub struct TestClipboard {
    pub copies: Vec<String>,
}

impl TestClipboard {
    pub fn new() -> TestClipboard {
        TestClipboard { copies: Vec::new() }
    }
}

impl Default for TestClipboard {
    fn default() -> Self {
        TestClipboard::new()
    }
}

impl hawkshaw::clip::Clipboard for TestClipboard {
    fn copy(&mut self, text: &str) -> anyhow::Result<()> {
        self.copies.push(text.to_string());
        Ok(())
    }
}

/// Convenience: the relative paths of a snapshot's entries.
pub fn paths_of(entries: &[hawkshaw::model::FileEntry]) -> Vec<String> {
    entries
        .iter()
        .map(|e| e.path.to_string_lossy().into_owned())
        .collect()
}

/// Convenience: find the entry for a given relative path.
pub fn entry<'a>(
    entries: &'a [hawkshaw::model::FileEntry],
    rel: &str,
) -> &'a hawkshaw::model::FileEntry {
    entries
        .iter()
        .find(|e| e.path.to_string_lossy() == rel)
        .unwrap_or_else(|| panic!("no entry for {rel}"))
}
