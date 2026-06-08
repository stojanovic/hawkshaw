//! Building the working-tree snapshot (pseudocode §3).
//!
//! Tracked files (modified and deleted) are parsed from libgit2's
//! index→workdir diff via [`git2::Patch`], which yields valid per-hunk patch
//! text alongside structured line data — this is what the apply step hands back
//! to git. Untracked files have no index version, so they are read directly and
//! rendered as all-additions.

use anyhow::{Context, Result};
use git2::{DiffOptions, Patch, Repository, StatusOptions};

use crate::model::{DiffRow, FileEntry, FileStatus, Hunk};

/// Collect every in-scope file from the working tree.
pub fn snapshot(repo: &Repository) -> Result<Vec<FileEntry>> {
    let mut opts = StatusOptions::new();
    opts.include_untracked(true)
        .recurse_untracked_dirs(true)
        .include_ignored(false);
    let statuses = repo.statuses(Some(&mut opts))?;

    let mut entries = Vec::new();
    for st in statuses.iter() {
        let status = st.status();
        let Some(path) = st.path() else { continue };
        if status.is_wt_new() {
            entries.push(build_untracked(repo, path)?);
        } else if status.is_wt_deleted() {
            entries.push(build_tracked(repo, path, FileStatus::Deleted)?);
        } else if status.is_wt_modified() {
            entries.push(build_tracked(repo, path, FileStatus::Modified)?);
        }
        // Anything else (staged-only, ignored, conflicted) is out of scope.
    }
    Ok(entries)
}

/// Build a tracked file's entry from its index→workdir diff. Works for both
/// modifications (mixed hunks) and deletions (a single all-removal hunk).
fn build_tracked(repo: &Repository, path: &str, status: FileStatus) -> Result<FileEntry> {
    let mut opts = DiffOptions::new();
    opts.pathspec(path).context_lines(3);
    let diff = repo.diff_index_to_workdir(None, Some(&mut opts))?;

    // Binary deltas yield a patch with zero hunks; the rarer `None` patch is
    // discarded by `transpose().filter_map`. Either way: parse what's present.
    let mut hunks = Vec::new();
    for patch in (0..diff.deltas().len()).filter_map(|i| Patch::from_diff(&diff, i).transpose()) {
        parse_patch(&patch?, &mut hunks)?;
    }
    Ok(FileEntry::new(path, status, hunks))
}

/// Build an untracked file's entry: no index/HEAD version exists, so the whole
/// file is one hunk of additions.
fn build_untracked(repo: &Repository, path: &str) -> Result<FileEntry> {
    let workdir = repo
        .workdir()
        .context("repository has no working directory")?;
    let bytes = std::fs::read(workdir.join(path))?;
    let content = String::from_utf8_lossy(&bytes);
    let rows: Vec<DiffRow> = content
        .lines()
        .enumerate()
        .map(|(i, line)| DiffRow::added((i + 1) as u32, line))
        .collect();
    // Staging an untracked file uses `index.add_path`, not a patch, so the
    // raw patch is left empty here.
    let hunk = Hunk::new(0, 1, rows, String::new());
    Ok(FileEntry::new(path, FileStatus::Untracked, vec![hunk]))
}

/// Parse every hunk of a single-file patch into [`Hunk`]s, reconstructing each
/// hunk's unified-diff text (`raw_patch`) alongside the visual rows.
fn parse_patch(patch: &Patch, hunks: &mut Vec<Hunk>) -> Result<()> {
    for hunk_idx in 0..patch.num_hunks() {
        let (diff_hunk, _) = patch.hunk(hunk_idx)?;
        let header = String::from_utf8_lossy(diff_hunk.header()).into_owned();
        let mut hunk = Hunk::new(
            diff_hunk.old_start(),
            diff_hunk.new_start(),
            Vec::new(),
            header,
        );

        for line_idx in 0..patch.num_lines_in_hunk(hunk_idx)? {
            let line = patch.line_in_hunk(hunk_idx, line_idx)?;
            let origin = line.origin();
            let text = String::from_utf8_lossy(line.content());
            let visible = text.strip_suffix('\n').unwrap_or(&text).to_string();
            match origin {
                ' ' => hunk.rows.push(DiffRow::context(
                    line.old_lineno().unwrap_or(0),
                    line.new_lineno().unwrap_or(0),
                    visible,
                )),
                '-' => hunk
                    .rows
                    .push(DiffRow::removed(line.old_lineno().unwrap_or(0), visible)),
                '+' => hunk
                    .rows
                    .push(DiffRow::added(line.new_lineno().unwrap_or(0), visible)),
                // EOFNL markers ('=', '>', '<'): no row, but keep the
                // "\ No newline at end of file" text so the patch stays valid.
                _ => {}
            }
            // Reconstruct the patch text: origin char for content lines, then
            // the raw line. EOFNL markers carry their own marker text.
            if matches!(origin, ' ' | '-' | '+') {
                hunk.raw_patch.push(origin);
            }
            hunk.raw_patch.push_str(&text);
        }
        // Pair adjacent removed/added runs into side-by-side Modified rows. The
        // raw patch text above is left untouched — it is what apply hands back
        // to git.
        hunk.rows = crate::diff::pair_rows(hunk.rows);
        hunks.push(hunk);
    }
    Ok(())
}
