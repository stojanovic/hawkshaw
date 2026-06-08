//! Git layer: reading the working tree into the model, and (in the apply step)
//! writing verdicts back to the index and working tree.
//!
//! Wraps `git2` (libgit2). The spec scopes hawkshaw to **unstaged** work only:
//! modified, untracked, and deleted files; already-staged files are ignored
//! entirely.

mod apply;
mod excludes;
mod snapshot;

use std::path::Path;

use anyhow::Result;
use git2::Repository;

use crate::model::{FileEntry, Hunk};

/// A handle to an opened git repository.
pub struct Repo {
    inner: Repository,
}

impl Repo {
    /// Open the repository at (or above) `path`.
    pub fn open<P: AsRef<Path>>(path: P) -> Result<Repo> {
        let inner = Repository::open(path)?;
        // Load the user's global ignore rules once, up front, so every snapshot
        // (initial and refresh) excludes the same files git would.
        excludes::load_global(&inner)?;
        Ok(Repo { inner })
    }

    /// Snapshot the working tree: the unstaged modified, untracked, and deleted
    /// files, each parsed into hunks. See [`snapshot::snapshot`].
    pub fn snapshot(&self) -> Result<Vec<FileEntry>> {
        snapshot::snapshot(&self.inner)
    }
}

/// The repository operations the event layer depends on. Injecting this
/// (rather than a concrete `Repo`) keeps dispatch testable with a fake that
/// records calls and never touches a real repository. Callers bring the trait
/// into scope.
pub trait VerdictApply {
    /// Stage `hunk` of `file` into the index, leaving the working tree as-is.
    fn stage_hunk(&self, file: &FileEntry, hunk: &Hunk) -> Result<()>;
    /// Discard `hunk` of `file` from the working tree (destructive).
    fn discard_hunk(&self, file: &FileEntry, hunk: &Hunk) -> Result<()>;
    /// Discard the whole `file`: delete it (untracked) or restore it to HEAD.
    fn discard_file(&self, file: &FileEntry) -> Result<()>;
    /// Reverse a previous `stage_hunk` in the index (for undo).
    fn unstage_hunk(&self, file: &FileEntry, hunk: &Hunk) -> Result<()>;
    /// Re-read the working tree (the `r` refresh).
    fn resnapshot(&self) -> Result<Vec<FileEntry>>;
}

impl VerdictApply for Repo {
    fn stage_hunk(&self, file: &FileEntry, hunk: &Hunk) -> Result<()> {
        apply::stage_hunk(&self.inner, file, hunk)
    }
    fn discard_hunk(&self, file: &FileEntry, hunk: &Hunk) -> Result<()> {
        apply::discard_hunk(&self.inner, file, hunk)
    }
    fn discard_file(&self, file: &FileEntry) -> Result<()> {
        apply::discard_file(&self.inner, file)
    }
    fn unstage_hunk(&self, file: &FileEntry, hunk: &Hunk) -> Result<()> {
        apply::unstage_hunk(&self.inner, file, hunk)
    }
    fn resnapshot(&self) -> Result<Vec<FileEntry>> {
        self.snapshot()
    }
}
