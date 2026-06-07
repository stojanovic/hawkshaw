//! Git layer: reading the working tree into the model, and (in the apply step)
//! writing verdicts back to the index and working tree.
//!
//! Wraps `git2` (libgit2). The spec scopes triage to **unstaged** work only:
//! modified, untracked, and deleted files; already-staged files are ignored
//! entirely.

mod apply;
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
        Ok(Repo { inner })
    }

    /// Snapshot the working tree: the unstaged modified, untracked, and deleted
    /// files, each parsed into hunks. See [`snapshot::snapshot`].
    pub fn snapshot(&self) -> Result<Vec<FileEntry>> {
        snapshot::snapshot(&self.inner)
    }

    /// Stage `hunk` of `file` into the index, leaving the working tree as-is.
    pub fn stage_hunk(&self, file: &FileEntry, hunk: &Hunk) -> Result<()> {
        apply::stage_hunk(&self.inner, file, hunk)
    }

    /// Discard `hunk` of `file` from the working tree (destructive).
    pub fn discard_hunk(&self, file: &FileEntry, hunk: &Hunk) -> Result<()> {
        apply::discard_hunk(&self.inner, file, hunk)
    }

    /// Discard the whole `file`: delete it (untracked) or restore it to HEAD.
    pub fn discard_file(&self, file: &FileEntry) -> Result<()> {
        apply::discard_file(&self.inner, file)
    }
}
