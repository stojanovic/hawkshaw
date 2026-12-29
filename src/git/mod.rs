//! Git layer: reading the working tree into the model, and (in the apply step)
//! writing verdicts back to the index and working tree.
//!
//! Wraps `git2` (libgit2). The spec scopes hawkshaw to **unstaged** work only:
//! modified, untracked, deleted, and conflicted files; already-staged files are
//! ignored entirely.

mod apply;
mod conflict;
mod excludes;
mod snapshot;

use std::path::Path;

use anyhow::{bail, Context, Result};
use git2::{Repository, RepositoryOpenFlags};

use crate::decisions::{self, Log};
use crate::model::{FileEntry, Hunk};

pub use conflict::{Choice, Resolution};

/// A handle to an opened git repository.
pub struct Repo {
    inner: Repository,
}

impl Repo {
    /// Open the repository containing `path`, searching upward from it the way
    /// `git` does, so hawkshaw works from any sub-directory of the work tree.
    pub fn open<P: AsRef<Path>>(path: P) -> Result<Repo> {
        Repo::open_ext(path, &[])
    }

    /// The directory that holds the working tree, unless the repository is bare.
    pub fn root(&self) -> Option<&Path> {
        self.inner.workdir()
    }

    /// [`Repo::open`], but the upward search never enters `ceiling` or any
    /// directory above it (git's `GIT_CEILING_DIRECTORIES`). Lets a test say
    /// "not a repository" without depending on where its temp dir lives.
    pub fn open_within<P: AsRef<Path>>(path: P, ceiling: &Path) -> Result<Repo> {
        Repo::open_ext(path, &[ceiling])
    }

    fn open_ext<P: AsRef<Path>>(path: P, ceilings: &[&Path]) -> Result<Repo> {
        let inner = Repository::open_ext(path, RepositoryOpenFlags::empty(), ceilings)?;
        // Load the user's global ignore rules once, up front, so every snapshot
        // (initial and refresh) excludes the same files git would.
        excludes::load_global(&inner)?;
        Ok(Repo { inner })
    }

    /// Snapshot the working tree: the conflicted, unstaged modified, untracked,
    /// and deleted files, each parsed into hunks. See [`snapshot::snapshot`].
    pub fn snapshot(&self) -> Result<Vec<FileEntry>> {
        snapshot::snapshot(&self.inner)
    }

    fn ignore(&self, file: &FileEntry, directory: bool) -> Result<Vec<FileEntry>> {
        if file.status != crate::model::FileStatus::Untracked {
            bail!("only untracked files can be added to .gitignore");
        }
        let target = if directory {
            file.path
                .parent()
                .filter(|path| !path.as_os_str().is_empty())
                .context("this file is already at the repository root")?
        } else {
            file.path.as_path()
        };
        // `.gitignore` is line-based and has no escape for a line break, so a
        // path containing one cannot be expressed as a pattern at all: writing
        // it would silently split into two rules (the tail an unrooted pattern
        // matching that name anywhere). Refuse rather than corrupt the file.
        if target.to_string_lossy().contains(['\n', '\r']) {
            bail!("cannot ignore a path whose name contains a line break");
        }
        let pattern = format!(
            "/{}{}",
            escape_ignore_pattern(target),
            if directory { "/" } else { "" }
        );
        let workdir = self
            .inner
            .workdir()
            .context("repository has no working directory")?;
        let ignore_path = workdir.join(".gitignore");
        let needs_newline = std::fs::read(&ignore_path)
            .is_ok_and(|contents| !contents.is_empty() && !contents.ends_with(b"\n"));
        use std::io::Write;
        let mut ignore = std::fs::OpenOptions::new()
            .create(true)
            .append(true)
            .open(ignore_path)?;
        if needs_newline {
            writeln!(ignore)?;
        }
        writeln!(ignore, "{pattern}")?;
        self.snapshot()
    }
}

fn escape_ignore_pattern(path: &Path) -> String {
    let mut escaped = String::new();
    for c in path.to_string_lossy().chars() {
        if matches!(c, '\\' | '!' | '#' | '[' | ']' | '*' | '?') {
            escaped.push('\\');
        }
        escaped.push(c);
    }
    // Git drops trailing spaces from a pattern unless they are backslash-quoted,
    // so a name ending in one would produce a rule that never matches it — the
    // ignore would silently do nothing. Quote them.
    let trailing = escaped.len() - escaped.trim_end_matches(' ').len();
    if trailing > 0 {
        let keep = escaped.len() - trailing;
        let mut quoted = escaped[..keep].to_string();
        for _ in 0..trailing {
            quoted.push_str("\\ ");
        }
        return quoted;
    }
    escaped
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
    /// Add an untracked file (or its parent directory) to the root `.gitignore`
    /// and return a refreshed snapshot.
    fn ignore(&self, _file: &FileEntry, _directory: bool) -> Result<Vec<FileEntry>> {
        bail!("ignore is not supported by this verdict sink")
    }
    /// Settle conflict `hunk_idx` of `file` in the working tree, and stage the
    /// file once no conflict is left in it.
    fn resolve(&self, _file: &FileEntry, _hunk_idx: usize, _choice: Choice) -> Result<Resolution> {
        bail!("resolving conflicts is not supported by this verdict sink")
    }
    /// Read the decision log at `path`. Most sinks have none.
    fn decisions(&self, _path: &Path) -> Log {
        Log::default()
    }
    /// Reverse a previous `resolve` (for undo).
    fn unresolve(&self, _file: &FileEntry, _resolution: &Resolution) -> Result<()> {
        bail!("resolving conflicts is not supported by this verdict sink")
    }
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
    fn ignore(&self, file: &FileEntry, directory: bool) -> Result<Vec<FileEntry>> {
        Repo::ignore(self, file, directory)
    }
    fn resolve(&self, file: &FileEntry, hunk_idx: usize, choice: Choice) -> Result<Resolution> {
        conflict::resolve(&self.inner, file, hunk_idx, choice)
    }
    fn decisions(&self, path: &Path) -> Log {
        self.root()
            .map(|root| decisions::load(root, path))
            .unwrap_or_default()
    }
    fn unresolve(&self, file: &FileEntry, resolution: &Resolution) -> Result<()> {
        conflict::unresolve(&self.inner, file, resolution)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::model::FileStatus;

    /// A sink implementing only the *required* trait methods, so `ignore` falls
    /// through to the default body. `Repo` and the event-layer fake both
    /// override it, so nothing else exercises that path.
    struct NoIgnore;

    impl VerdictApply for NoIgnore {
        fn stage_hunk(&self, _file: &FileEntry, _hunk: &Hunk) -> Result<()> {
            Ok(())
        }
        fn discard_hunk(&self, _file: &FileEntry, _hunk: &Hunk) -> Result<()> {
            Ok(())
        }
        fn discard_file(&self, _file: &FileEntry) -> Result<()> {
            Ok(())
        }
        fn unstage_hunk(&self, _file: &FileEntry, _hunk: &Hunk) -> Result<()> {
            Ok(())
        }
        fn resnapshot(&self) -> Result<Vec<FileEntry>> {
            Ok(Vec::new())
        }
    }

    #[test]
    fn a_sink_without_ignore_support_says_so() {
        let file = FileEntry::new("a.txt", FileStatus::Untracked, Vec::new());
        let hunk = Hunk::new(1, 1, Vec::new(), String::new());
        let sink = NoIgnore;

        let err = sink.ignore(&file, false).unwrap_err();
        assert!(
            err.to_string().contains("not supported"),
            "unexpected message: {err}"
        );
        assert_eq!(sink.decisions(Path::new("")), Log::default());
        // Likewise for conflicts.
        let err = sink.resolve(&file, 0, Choice::Ours).unwrap_err();
        assert!(err.to_string().contains("not supported"));
        let err = sink.unresolve(&file, &Resolution::default()).unwrap_err();
        assert!(err.to_string().contains("not supported"));

        // The required methods are inert here; call them so this stand-in sink
        // is fully exercised rather than becoming uncovered itself.
        sink.stage_hunk(&file, &hunk).unwrap();
        sink.discard_hunk(&file, &hunk).unwrap();
        sink.discard_file(&file).unwrap();
        sink.unstage_hunk(&file, &hunk).unwrap();
        assert!(sink.resnapshot().unwrap().is_empty());
    }
}
