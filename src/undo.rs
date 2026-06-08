//! Undo of the last verdict (pseudocode §5).
//!
//! Staging and skipping push a reversible [`UndoEntry`] onto `app.undo_stack`;
//! `u` pops the most recent and reverses it — unstaging in git for a stage,
//! resetting the verdict for a skip — then moves the cursor back to that hunk.
//! Discards are destructive and confirmed; they are intentionally not recorded.

use anyhow::Result;

use crate::git::VerdictApply;
use crate::model::{App, UndoEffect, UndoEntry, Verdict};

/// Record that the current hunk was just staged (reversible by unstaging).
pub fn record_stage(app: &mut App, prev_verdict: Verdict) {
    record_stage_at(app, app.cur_file, app.cur_hunk, prev_verdict);
}

/// Record that the current hunk was just skipped (reversible by resetting).
pub fn record_skip(app: &mut App, prev_verdict: Verdict) {
    record_skip_at(app, app.cur_file, app.cur_hunk, prev_verdict);
}

/// Record a stage of a specific hunk (used by the whole-file `Y` action).
pub fn record_stage_at(app: &mut App, file_idx: usize, hunk_idx: usize, prev_verdict: Verdict) {
    push(app, file_idx, hunk_idx, prev_verdict, UndoEffect::Unstage);
}

/// Record a skip of a specific hunk (used by the whole-file `N` action).
pub fn record_skip_at(app: &mut App, file_idx: usize, hunk_idx: usize, prev_verdict: Verdict) {
    push(
        app,
        file_idx,
        hunk_idx,
        prev_verdict,
        UndoEffect::ResetVerdictOnly,
    );
}

fn push(
    app: &mut App,
    file_idx: usize,
    hunk_idx: usize,
    prev_verdict: Verdict,
    effect: UndoEffect,
) {
    app.undo_stack.push(UndoEntry {
        file_idx,
        hunk_idx,
        prev_verdict,
        effect,
    });
}

/// Reverse the most recent recorded verdict. No-op with an empty stack.
pub fn undo_last(app: &mut App, apply: &dyn VerdictApply) -> Result<()> {
    // Peek, not pop: if the git reversal fails, the entry stays on the stack so
    // the undo remains retryable and the stack keeps matching reality.
    let Some(entry) = app.undo_stack.last().copied() else {
        return Ok(());
    };
    if entry.effect == UndoEffect::Unstage {
        let file = &app.files[entry.file_idx];
        let hunk = &file.hunks[entry.hunk_idx];
        apply.unstage_hunk(file, hunk)?;
    }
    app.undo_stack.pop();
    app.files[entry.file_idx].hunks[entry.hunk_idx].verdict = entry.prev_verdict;
    // Return the cursor to the restored hunk so the undo is visible.
    app.cur_file = entry.file_idx;
    app.goto_hunk(entry.hunk_idx);
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::model::{DiffRow, FileEntry, FileStatus, Hunk};
    use std::cell::RefCell;

    struct FakeApply {
        unstaged: RefCell<usize>,
        fail: bool,
    }
    impl FakeApply {
        fn new() -> Self {
            Self {
                unstaged: RefCell::new(0),
                fail: false,
            }
        }
    }
    impl VerdictApply for FakeApply {
        fn stage_hunk(&self, _f: &FileEntry, _h: &Hunk) -> Result<()> {
            Ok(())
        }
        fn discard_hunk(&self, _f: &FileEntry, _h: &Hunk) -> Result<()> {
            Ok(())
        }
        fn discard_file(&self, _f: &FileEntry) -> Result<()> {
            Ok(())
        }
        fn unstage_hunk(&self, _f: &FileEntry, _h: &Hunk) -> Result<()> {
            *self.unstaged.borrow_mut() += 1;
            if self.fail {
                anyhow::bail!("unstage failed");
            }
            Ok(())
        }
        fn resnapshot(&self) -> Result<Vec<FileEntry>> {
            Ok(Vec::new())
        }
    }

    fn app() -> App {
        let file = FileEntry::new(
            "a.txt",
            FileStatus::Modified,
            vec![
                Hunk::new(1, 1, vec![DiffRow::added(1, "x")], "p0"),
                Hunk::new(2, 2, vec![DiffRow::added(2, "y")], "p1"),
            ],
        );
        App::new(vec![file])
    }

    #[test]
    fn fake_apply_other_methods_are_inert() {
        let f = FileEntry::new("x.txt", FileStatus::Modified, vec![]);
        let h = Hunk::new(1, 1, vec![], "p");
        let a = FakeApply::new();
        a.stage_hunk(&f, &h).unwrap();
        a.discard_hunk(&f, &h).unwrap();
        a.discard_file(&f).unwrap();
        assert!(a.resnapshot().unwrap().is_empty());
    }

    #[test]
    fn undo_of_a_stage_unstages_and_restores_verdict() {
        let mut app = app();
        app.cur_hunk = 0;
        record_stage(&mut app, Verdict::Pending);
        app.files[0].hunks[0].verdict = Verdict::Staged;
        app.cur_hunk = 1; // move away

        let apply = FakeApply::new();
        undo_last(&mut app, &apply).unwrap();

        assert_eq!(*apply.unstaged.borrow(), 1);
        assert_eq!(app.files[0].hunks[0].verdict, Verdict::Pending);
        assert_eq!(app.cur_hunk, 0); // cursor returned to the restored hunk
        assert!(app.undo_stack.is_empty());
    }

    #[test]
    fn undo_of_a_skip_resets_verdict_without_git() {
        let mut app = app();
        record_skip(&mut app, Verdict::Pending);
        app.files[0].hunks[0].verdict = Verdict::Skipped;

        let apply = FakeApply::new();
        undo_last(&mut app, &apply).unwrap();

        assert_eq!(*apply.unstaged.borrow(), 0); // no git effect for a skip
        assert_eq!(app.files[0].hunks[0].verdict, Verdict::Pending);
    }

    #[test]
    fn undo_on_empty_stack_is_a_no_op() {
        let mut app = app();
        let apply = FakeApply::new();
        undo_last(&mut app, &apply).unwrap();
        assert_eq!(*apply.unstaged.borrow(), 0);
    }

    #[test]
    fn undo_is_a_stack_most_recent_first() {
        let mut app = app();
        app.cur_hunk = 0;
        record_stage(&mut app, Verdict::Pending);
        app.cur_hunk = 1;
        record_skip(&mut app, Verdict::Pending);
        assert_eq!(app.undo_stack.len(), 2);

        let apply = FakeApply::new();
        undo_last(&mut app, &apply).unwrap(); // undoes the skip (hunk 1)
        assert_eq!(app.cur_hunk, 1);
        undo_last(&mut app, &apply).unwrap(); // undoes the stage (hunk 0)
        assert_eq!(app.cur_hunk, 0);
        assert_eq!(*apply.unstaged.borrow(), 1);
    }

    #[test]
    fn unstage_error_propagates() {
        let mut app = app();
        record_stage(&mut app, Verdict::Pending);
        app.files[0].hunks[0].verdict = Verdict::Staged;
        let apply = FakeApply {
            fail: true,
            ..FakeApply::new()
        };
        let err = undo_last(&mut app, &apply).unwrap_err();
        assert_eq!(err.to_string(), "unstage failed");
        // The entry is kept so the undo can be retried; verdict is unchanged.
        assert_eq!(app.undo_stack.len(), 1);
        assert_eq!(app.files[0].hunks[0].verdict, Verdict::Staged);
    }
}
