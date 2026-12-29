//! Applying verdicts to git — the spec's highest-risk area (pseudocode §3).
//!
//! Staging a hunk applies its patch to the **index** only, leaving the working
//! tree untouched. Discarding a hunk reverse-applies its patch to the **working
//! tree**. Whole-file and untracked/deleted cases are handled specially because
//! a single-hunk patch is not the right tool for them.

use std::path::Path;

use anyhow::{bail, Context, Result};
use git2::{ApplyLocation, Diff, Repository};

use crate::model::{FileEntry, FileStatus, Hunk};

/// Conflicts have no single right side to stage or go back to, so they only go
/// through [`super::conflict`].
const CONFLICTED: &str = "a conflicted file must be resolved, not staged or discarded";

/// Stage `hunk` of `file` into the index.
pub fn stage_hunk(repo: &Repository, file: &FileEntry, hunk: &Hunk) -> Result<()> {
    let path = path_str(&file.path)?;
    match file.status {
        // Whole new file → just track it.
        FileStatus::Untracked => add_path(repo, path),
        // The file is gone → stage the deletion.
        FileStatus::Deleted => remove_path(repo, path),
        // Apply this hunk's patch to the index, working tree untouched.
        FileStatus::Modified => {
            if hunk.raw_patch.is_empty() {
                return add_path(repo, path);
            }
            let patch = forward_patch(path, &hunk.raw_patch);
            apply(repo, &patch, ApplyLocation::Index)
        }
        FileStatus::Conflicted => bail!(CONFLICTED),
    }
}

/// Discard `hunk` of `file` from the working tree.
pub fn discard_hunk(repo: &Repository, file: &FileEntry, hunk: &Hunk) -> Result<()> {
    let path = path_str(&file.path)?;
    match file.status {
        // Untracked content exists nowhere else → deleting the file is the
        // discard (the caller confirms first).
        FileStatus::Untracked => delete_file(repo, path),
        // Bring a deleted file back from HEAD.
        FileStatus::Deleted => restore_from_head(repo, path),
        // Reverse-apply this hunk to the working tree.
        FileStatus::Modified => {
            if hunk.raw_patch.is_empty() {
                return restore_from_head(repo, path);
            }
            let patch = reverse_patch(path, &hunk.raw_patch);
            apply(repo, &patch, ApplyLocation::WorkDir)
        }
        FileStatus::Conflicted => bail!(CONFLICTED),
    }
}

/// Discard the whole file: delete it (untracked) or restore it to HEAD.
pub fn discard_file(repo: &Repository, file: &FileEntry) -> Result<()> {
    let path = path_str(&file.path)?;
    match file.status {
        FileStatus::Untracked => delete_file(repo, path),
        FileStatus::Modified | FileStatus::Deleted => restore_from_head(repo, path),
        FileStatus::Conflicted => bail!(CONFLICTED),
    }
}

/// Reverse a previous [`stage_hunk`] in the index (for undo). The working tree
/// is not touched.
pub fn unstage_hunk(repo: &Repository, file: &FileEntry, hunk: &Hunk) -> Result<()> {
    let path = path_str(&file.path)?;
    match file.status {
        // Whole untracked file was tracked → untrack it again.
        FileStatus::Untracked => remove_path(repo, path),
        // Staged deletion → restore the index entry from HEAD.
        FileStatus::Deleted => reset_index_to_head(repo, path),
        // Reverse-apply this hunk to the index.
        FileStatus::Modified => {
            if hunk.raw_patch.is_empty() {
                return reset_index_to_head(repo, path);
            }
            let patch = reverse_patch(path, &hunk.raw_patch);
            apply(repo, &patch, ApplyLocation::Index)
        }
        FileStatus::Conflicted => bail!(CONFLICTED),
    }
}

fn reset_index_to_head(repo: &Repository, path: &str) -> Result<()> {
    let head = repo.head()?.peel_to_commit()?;
    repo.reset_default(Some(head.as_object()), [path])?;
    Ok(())
}

pub(super) fn path_str(path: &Path) -> Result<&str> {
    path.to_str().context("path is not valid UTF-8")
}

/// Wrap a single hunk's raw patch in the file headers libgit2's patch parser
/// requires (the `diff --git` line included, or it rejects the hunk header).
fn forward_patch(path: &str, raw_patch: &str) -> String {
    format!("diff --git a/{path} b/{path}\n--- a/{path}\n+++ b/{path}\n{raw_patch}")
}

/// The reverse of [`forward_patch`]: swaps additions and removals (and the hunk
/// header ranges) so applying it undoes the change.
fn reverse_patch(path: &str, raw_patch: &str) -> String {
    let mut body = String::new();
    for line in raw_patch.split_inclusive('\n') {
        if line.starts_with("@@") {
            body.push_str(&reverse_hunk_header(line));
        } else if let Some(rest) = line.strip_prefix('+') {
            body.push('-');
            body.push_str(rest);
        } else if let Some(rest) = line.strip_prefix('-') {
            body.push('+');
            body.push_str(rest);
        } else {
            // Context lines and the "\ No newline" marker pass through.
            body.push_str(line);
        }
    }
    format!("diff --git a/{path} b/{path}\n--- a/{path}\n+++ b/{path}\n{body}")
}

/// Swap the old/new ranges in a hunk header, e.g.
/// `@@ -1,3 +1,4 @@ ctx` → `@@ -1,4 +1,3 @@ ctx`.
fn reverse_hunk_header(line: &str) -> String {
    let newline = if line.ends_with('\n') { "\n" } else { "" };
    let trimmed = line.trim_end_matches('\n');
    let mut parts = trimmed.splitn(4, ' ');
    let at = parts.next().unwrap_or("@@");
    let old = parts.next().unwrap_or("-0,0");
    let new = parts.next().unwrap_or("+0,0");
    let rest = parts.next().unwrap_or("@@");
    let old_range = old.strip_prefix('-').unwrap_or(old);
    let new_range = new.strip_prefix('+').unwrap_or(new);
    format!("{at} -{new_range} +{old_range} {rest}{newline}")
}

fn apply(repo: &Repository, patch_text: &str, location: ApplyLocation) -> Result<()> {
    let diff = Diff::from_buffer(patch_text.as_bytes())?;
    repo.apply(&diff, location, None)?;
    Ok(())
}

fn add_path(repo: &Repository, path: &str) -> Result<()> {
    let mut index = repo.index()?;
    index.add_path(Path::new(path))?;
    index.write()?;
    Ok(())
}

fn remove_path(repo: &Repository, path: &str) -> Result<()> {
    let mut index = repo.index()?;
    index.remove_path(Path::new(path))?;
    index.write()?;
    Ok(())
}

fn delete_file(repo: &Repository, path: &str) -> Result<()> {
    std::fs::remove_file(workdir(repo)?.join(path))?;
    Ok(())
}

pub(super) fn workdir(repo: &Repository) -> Result<&Path> {
    repo.workdir()
        .context("repository has no working directory")
}

fn restore_from_head(repo: &Repository, path: &str) -> Result<()> {
    let mut checkout = git2::build::CheckoutBuilder::new();
    checkout.path(path).force();
    repo.checkout_head(Some(&mut checkout))?;
    Ok(())
}
