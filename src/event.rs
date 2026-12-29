//! Key dispatch: navigation, verdicts, destructive confirms, help and quit
//! (pseudocode §5).
//!
//! Dispatch mutates [`App`] state and, for verdicts, calls the injected
//! [`VerdictApply`] (the git layer in production, a fake in tests). When a modal
//! mode is active, every key is routed to that mode's handler first.

use anyhow::Result;
use crossterm::event::{KeyCode, KeyEvent, KeyEventKind, KeyModifiers};

use crate::git::{Choice, VerdictApply};
use crate::model::{App, FileStatus, Mode, PendingAction, Verdict};

/// What a key press means for the event loop.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Outcome {
    Continue,
    Quit,
}

/// Handle one key event against the app and the verdict sink.
pub fn dispatch(
    app: &mut App,
    apply: &dyn VerdictApply,
    key: KeyEvent,
    body_height: usize,
    body_width: usize,
) -> Result<Outcome> {
    if key.kind == KeyEventKind::Release {
        return Ok(Outcome::Continue);
    }
    let outcome = match app.mode {
        Mode::Confirm(action) => handle_confirm(app, apply, action, key)?,
        Mode::Help => {
            handle_help(app, key);
            Outcome::Continue
        }
        Mode::Decisions => {
            handle_decisions(app, key, body_height, body_width);
            Outcome::Continue
        }
        Mode::Review => review(app, apply, key, body_height, body_width)?,
    };
    // Auto-finish: the instant the last pending hunk is decided, end the session
    // so the caller can print the success summary. Only an explicit verdict can
    // bring the pending count to zero, so this never fires before the user acts.
    if outcome == Outcome::Continue && app.all_reviewed() {
        return Ok(Outcome::Quit);
    }
    Ok(outcome)
}

/// Dispatch in the normal review mode.
fn review(
    app: &mut App,
    apply: &dyn VerdictApply,
    key: KeyEvent,
    body_height: usize,
    body_width: usize,
) -> Result<Outcome> {
    // Any key consumes a pending chord; only `d`/`D` re-arm it below.
    let armed = app.armed.take();
    // A transient flash (e.g. the copy confirmation) lasts until the next key.
    app.flash = None;
    let ctrl = key.modifiers.contains(KeyModifiers::CONTROL);
    let half = (body_height / 2).max(1);
    let page = body_height.max(1);

    match key.code {
        // --- conflicts: pick a side; `y` only accepts a file without markers.
        //     Staging a region or discarding has no meaning here, so say what
        //     does rather than do nothing. ---
        KeyCode::Char('1') => resolve_current(app, apply, Choice::Ours),
        KeyCode::Char('2') => resolve_current(app, apply, Choice::Theirs),
        KeyCode::Char('3') => resolve_current(app, apply, Choice::Both),
        KeyCode::Char('y' | 'Y') if in_conflict(app) => {
            resolve_current(app, apply, Choice::Working)
        }
        KeyCode::Char('d' | 'D') if in_conflict(app) && !ctrl => {
            app.flash = Some("conflicts are not discarded: 1 ours, 2 theirs, 3 both".to_string());
        }

        // --- within-file scroll (vim-style) ---
        KeyCode::Char('j') | KeyCode::Down => app.scroll += 1,
        KeyCode::Char('k') | KeyCode::Up => app.scroll = app.scroll.saturating_sub(1),
        // Page / half-page jumps are measured in *visual* lines (soft-wrap aware,
        // see crate::render::scroll_down/up) so a "page" is one screenful even
        // when rows wrap in a narrow pane — counting logical units would overshoot.
        // Full page: F forward (down), B back (up) — capital keys like J/K for
        // hunks. They avoid tmux's Ctrl-b prefix and need no Fn on a Mac laptop.
        KeyCode::Char('F') => {
            app.scroll = crate::render::scroll_down(app, body_width, app.scroll, page)
        }
        KeyCode::Char('B') => {
            app.scroll = crate::render::scroll_up(app, body_width, app.scroll, page)
        }
        // Half page: Ctrl-d down, Ctrl-u up (Space / b are unchanged aliases).
        KeyCode::Char('d') if ctrl => {
            app.scroll = crate::render::scroll_down(app, body_width, app.scroll, half)
        }
        KeyCode::Char(' ') => {
            app.scroll = crate::render::scroll_down(app, body_width, app.scroll, half)
        }
        KeyCode::Char('u') if ctrl => {
            app.scroll = crate::render::scroll_up(app, body_width, app.scroll, half)
        }
        KeyCode::Char('b') => {
            app.scroll = crate::render::scroll_up(app, body_width, app.scroll, half)
        }
        KeyCode::Char('g') | KeyCode::Home => app.scroll = 0,
        KeyCode::Char('G') | KeyCode::End => app.scroll = usize::MAX, // clamped below

        // --- hunk / file navigation ---
        KeyCode::Char('J') => {
            let next = app.cur_hunk + 1;
            app.goto_hunk(next);
        }
        KeyCode::Char('K') => {
            let prev = app.cur_hunk.saturating_sub(1);
            app.goto_hunk(prev);
        }
        KeyCode::Char('l') | KeyCode::Right => {
            let next = app.cur_file + 1;
            app.goto_file(next);
        }
        KeyCode::Char('h') | KeyCode::Left => {
            let prev = app.cur_file.saturating_sub(1);
            app.goto_file(prev);
        }

        // --- hunk-level verdicts (only a *pending* hunk can be decided) ---
        KeyCode::Char('y') => {
            if pending_here(app) {
                stage_current(app, apply)?;
                crate::undo::record_stage(app, Verdict::Pending);
                app.advance();
            }
        }
        KeyCode::Char('n') => {
            if pending_here(app) {
                set_current(app, Verdict::Skipped);
                crate::undo::record_skip(app, Verdict::Pending);
                app.advance();
            }
        }

        // --- undo ---
        KeyCode::Char('u') => crate::undo::undo_last(app, apply)?,

        // --- refresh: re-read the working tree ---
        KeyCode::Char('r') => refresh(app, apply)?,

        // Ignore an untracked file, or its containing directory, then refresh.
        KeyCode::Char('i') => ignore_current(app, apply, false)?,
        KeyCode::Char('I') => ignore_current(app, apply, true)?,

        // --- whole-file verdicts ---
        KeyCode::Char('Y') => {
            stage_remaining(app, apply)?;
            advance_file(app);
        }
        KeyCode::Char('N') => {
            skip_remaining(app);
            advance_file(app);
        }

        // --- destructive (two-key chord → confirm) ---
        KeyCode::Char('d') => {
            if armed == Some('d') {
                arm_discard_hunk(app);
            } else {
                app.armed = Some('d');
            }
        }
        KeyCode::Char('D') => {
            if armed == Some('D') {
                arm_discard_file(app);
            } else {
                app.armed = Some('D');
            }
        }

        // --- view: cycle Auto → Split → Inline → Auto (resolves to the layout
        //     for the current width) ---
        KeyCode::Char('t') => app.cycle_view(body_width),

        // --- copy current file + hunk to the clipboard ---
        KeyCode::Char('c') => copy_current_hunk(app),

        // --- why: the decisions behind the change ---
        KeyCode::Char('w') => {
            if app.decisions.is_empty() {
                app.flash = Some(format!("no decisions in {}", app.decisions_path.display()));
            } else {
                app.open_decisions();
            }
        }

        // --- misc ---
        KeyCode::Char('?') => app.mode = Mode::Help,
        KeyCode::Char('q') => return Ok(try_quit(app)),

        _ => {}
    }

    // Clamp scroll to the content. The maximum is wrapping-aware (see
    // [`crate::render::max_scroll`]): counting logical units alone would leave
    // soft-wrapped bottom rows unreachable, most visibly in the narrow split
    // columns.
    app.scroll = app
        .scroll
        .min(crate::render::max_scroll(app, body_width, body_height));
    Ok(Outcome::Continue)
}

/// Whether the current file is conflicted.
fn in_conflict(app: &App) -> bool {
    app.current_file()
        .is_some_and(|file| file.status == FileStatus::Conflicted)
}

/// Settle the current conflict, if it is still pending. A refusal (the file was
/// edited meanwhile, the choice makes no sense here) changed nothing, so it is
/// shown as a message and the session goes on.
fn resolve_current(app: &mut App, apply: &dyn VerdictApply, choice: Choice) {
    if !in_conflict(app) || !pending_here(app) {
        return;
    }
    match apply.resolve(&app.files[app.cur_file], app.cur_hunk, choice) {
        Ok(resolution) => {
            set_current(app, Verdict::Resolved);
            crate::undo::record_resolve(app, resolution);
            app.advance();
        }
        Err(error) => app.flash = Some(error.to_string()),
    }
}

/// Whether the focused hunk is still awaiting a decision.
fn pending_here(app: &App) -> bool {
    current_verdict(app).is_some_and(|v| v.is_pending())
}

/// Stash the current file path + hunk (as a unified diff) for the event loop to
/// put on the clipboard, and flash a confirmation. A no-op with no focused hunk.
fn copy_current_hunk(app: &mut App) {
    let payload = match (app.current_file(), app.current_hunk()) {
        (Some(file), Some(hunk)) => crate::clip::hunk_payload(file, hunk),
        _ => return,
    };
    app.pending_copy = Some(payload);
    app.flash = Some("copied file + current hunk to clipboard".to_string());
}

/// Re-read the working tree, rebuilding the app. Indices and the undo stack are
/// reset (they refer to the old snapshot); the file position is kept if valid.
fn refresh(app: &mut App, apply: &dyn VerdictApply) -> Result<()> {
    app.reload(apply.resnapshot()?);
    app.set_decisions(apply.decisions(&app.decisions_path));
    Ok(())
}

fn ignore_current(app: &mut App, apply: &dyn VerdictApply, directory: bool) -> Result<()> {
    let Some(file) = app.current_file() else {
        return Ok(());
    };
    if file.status != FileStatus::Untracked {
        app.flash = Some("only untracked files can be ignored".to_string());
        return Ok(());
    }
    if directory
        && file
            .path
            .parent()
            .is_none_or(|path| path.as_os_str().is_empty())
    {
        app.flash = Some("file is already at the repository root".to_string());
        return Ok(());
    }
    let files = apply.ignore(file, directory)?;
    app.reload(files);
    app.set_decisions(apply.decisions(&app.decisions_path));
    Ok(())
}

/// Confirm discarding the current hunk — only meaningful for a pending hunk.
fn arm_discard_hunk(app: &mut App) {
    if pending_here(app) {
        app.mode = Mode::Confirm(PendingAction::DiscardHunk);
    }
}

/// Confirm discarding the whole current file (allowed regardless of per-hunk
/// verdicts, and for files with no hunks such as binaries).
fn arm_discard_file(app: &mut App) {
    if app.current_file().is_some() {
        app.mode = Mode::Confirm(PendingAction::DiscardFile);
    }
}

/// `q`: quit immediately if nothing is undecided, else ask for confirmation.
fn try_quit(app: &mut App) -> Outcome {
    let pending = app.verdict_counts().pending;
    if pending == 0 {
        Outcome::Quit
    } else {
        app.mode = Mode::Confirm(PendingAction::QuitWithPending(pending));
        Outcome::Continue
    }
}

/// Handle a key while a confirm prompt is showing. `y` confirms; anything else
/// cancels back to review.
fn handle_confirm(
    app: &mut App,
    apply: &dyn VerdictApply,
    action: PendingAction,
    key: KeyEvent,
) -> Result<Outcome> {
    if !matches!(key.code, KeyCode::Char('y')) {
        app.mode = Mode::Review;
        return Ok(Outcome::Continue);
    }
    let outcome = match action {
        PendingAction::DiscardHunk => {
            discard_current_hunk(app, apply)?;
            app.advance();
            Outcome::Continue
        }
        PendingAction::DiscardFile => {
            discard_current_file(app, apply)?;
            advance_file(app);
            Outcome::Continue
        }
        PendingAction::QuitWithPending(_) => Outcome::Quit,
    };
    app.mode = Mode::Review;
    Ok(outcome)
}

/// Handle a key while the decisions panel is open.
fn handle_decisions(app: &mut App, key: KeyEvent, body_height: usize, body_width: usize) {
    app.flash = None;
    let ctrl = key.modifiers.contains(KeyModifiers::CONTROL);
    let half = (body_height / 2).max(1);
    let view = app.decision_view;
    let places = app.decisions[view.selected].places.len();
    match key.code {
        KeyCode::Char('j') | KeyCode::Down => app.select_decision(view.selected + 1),
        KeyCode::Char('k') | KeyCode::Up => app.select_decision(view.selected.saturating_sub(1)),
        KeyCode::Char('g') | KeyCode::Home => app.select_decision(0),
        KeyCode::Char('G') | KeyCode::End => app.select_decision(usize::MAX),
        KeyCode::Char('l') | KeyCode::Right => {
            app.decision_view.place = (view.place + 1).min(places.saturating_sub(1))
        }
        KeyCode::Char('h') | KeyCode::Left => {
            app.decision_view.place = view.place.saturating_sub(1)
        }
        KeyCode::Char(' ') => app.decision_view.scroll += half,
        KeyCode::Char('b') => app.decision_view.scroll = view.scroll.saturating_sub(half),
        KeyCode::Char('d') if ctrl => app.decision_view.scroll += half,
        KeyCode::Char('u') if ctrl => app.decision_view.scroll = view.scroll.saturating_sub(half),
        KeyCode::Enter => {
            if app.goto_selected_place() {
                app.scroll =
                    app.scroll
                        .min(crate::render::max_scroll(app, body_width, body_height));
            } else {
                app.flash = Some("no hunk shows that line".to_string());
            }
        }
        KeyCode::Char('w' | 'q') | KeyCode::Esc => app.mode = Mode::Review,
        _ => {}
    }
    app.decision_view.scroll = app
        .decision_view
        .scroll
        .min(crate::render::max_decision_scroll(
            app,
            body_width,
            body_height,
        ));
}

/// Handle a key while the help overlay is showing.
fn handle_help(app: &mut App, key: KeyEvent) {
    if matches!(
        key.code,
        KeyCode::Char('?') | KeyCode::Char('q') | KeyCode::Esc
    ) {
        app.mode = Mode::Review;
    }
}

/// Discard the current hunk in the working tree and mark it discarded. The
/// confirm path guarantees a focused hunk.
fn discard_current_hunk(app: &mut App, apply: &dyn VerdictApply) -> Result<()> {
    let (fi, hi) = (app.cur_file, app.cur_hunk);
    apply.discard_hunk(&app.files[fi], &app.files[fi].hunks[hi])?;
    app.files[fi].hunks[hi].verdict = Verdict::Discarded;
    Ok(())
}

/// Discard the whole current file and mark every hunk discarded. `discard_file`
/// restores the file to HEAD (index included), so any earlier stage of this
/// file is undone in git — drop its now-stale undo entries.
fn discard_current_file(app: &mut App, apply: &dyn VerdictApply) -> Result<()> {
    let fi = app.cur_file;
    apply.discard_file(&app.files[fi])?;
    for hunk in &mut app.files[fi].hunks {
        hunk.verdict = Verdict::Discarded;
    }
    app.undo_stack.retain(|entry| entry.file_idx != fi);
    Ok(())
}

/// The current hunk's verdict, or `None` if no hunk is focused.
fn current_verdict(app: &App) -> Option<Verdict> {
    app.current_hunk().map(|h| h.verdict)
}

/// Stage the current hunk, then mark it staged. Callers guarantee a hunk is
/// focused (the `y` arm guards on [`current_verdict`]).
fn stage_current(app: &mut App, apply: &dyn VerdictApply) -> Result<()> {
    let (fi, hi) = (app.cur_file, app.cur_hunk);
    apply.stage_hunk(&app.files[fi], &app.files[fi].hunks[hi])?;
    app.files[fi].hunks[hi].verdict = Verdict::Staged;
    Ok(())
}

/// Set the current hunk's verdict (no git effect). Callers guarantee a hunk.
fn set_current(app: &mut App, verdict: Verdict) {
    let (fi, hi) = (app.cur_file, app.cur_hunk);
    app.files[fi].hunks[hi].verdict = verdict;
}

/// Stage every still-pending hunk in the current file.
fn stage_remaining(app: &mut App, apply: &dyn VerdictApply) -> Result<()> {
    let fi = app.cur_file;
    let Some(file) = app.files.get(fi) else {
        return Ok(());
    };
    let pending: Vec<usize> = file
        .hunks
        .iter()
        .enumerate()
        .filter(|(_, h)| h.verdict.is_pending())
        .map(|(i, _)| i)
        .collect();
    for hi in pending {
        apply.stage_hunk(&app.files[fi], &app.files[fi].hunks[hi])?;
        app.files[fi].hunks[hi].verdict = Verdict::Staged;
        // Each bulk-staged hunk is individually undoable (prev was Pending).
        crate::undo::record_stage_at(app, fi, hi, Verdict::Pending);
    }
    Ok(())
}

/// Skip every still-pending hunk in the current file.
fn skip_remaining(app: &mut App) {
    let fi = app.cur_file;
    let pending: Vec<usize> = match app.files.get(fi) {
        Some(file) => file
            .hunks
            .iter()
            .enumerate()
            .filter(|(_, h)| h.verdict.is_pending())
            .map(|(i, _)| i)
            .collect(),
        None => return,
    };
    for hi in pending {
        app.files[fi].hunks[hi].verdict = Verdict::Skipped;
        crate::undo::record_skip_at(app, fi, hi, Verdict::Pending);
    }
}

/// Move to the next file (clamped), resetting to its first hunk.
fn advance_file(app: &mut App) {
    let next = app.cur_file + 1;
    app.goto_file(next);
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::git::Resolution;
    use crate::model::{DiffRow, FileEntry, FileStatus, Hunk};
    use std::cell::RefCell;

    /// Records verdict calls; can be made to fail to test error propagation.
    struct FakeApply {
        staged: RefCell<usize>,
        unstaged: RefCell<usize>,
        discarded_hunks: RefCell<usize>,
        discarded_files: RefCell<usize>,
        ignored: RefCell<Vec<bool>>,
        resolved: RefCell<Vec<(usize, Choice)>>,
        resnapshot_to: Vec<FileEntry>,
        fail: bool,
    }

    impl FakeApply {
        fn new() -> Self {
            Self {
                staged: RefCell::new(0),
                unstaged: RefCell::new(0),
                discarded_hunks: RefCell::new(0),
                discarded_files: RefCell::new(0),
                ignored: RefCell::new(Vec::new()),
                resolved: RefCell::new(Vec::new()),
                resnapshot_to: Vec::new(),
                fail: false,
            }
        }
        fn failing() -> Self {
            Self {
                fail: true,
                ..Self::new()
            }
        }
        fn staged(&self) -> usize {
            *self.staged.borrow()
        }
    }

    impl VerdictApply for FakeApply {
        fn stage_hunk(&self, _f: &FileEntry, _h: &Hunk) -> Result<()> {
            *self.staged.borrow_mut() += 1;
            if self.fail {
                anyhow::bail!("stage failed");
            }
            Ok(())
        }
        fn discard_hunk(&self, _f: &FileEntry, _h: &Hunk) -> Result<()> {
            *self.discarded_hunks.borrow_mut() += 1;
            Ok(())
        }
        fn discard_file(&self, _f: &FileEntry) -> Result<()> {
            *self.discarded_files.borrow_mut() += 1;
            Ok(())
        }
        fn unstage_hunk(&self, _f: &FileEntry, _h: &Hunk) -> Result<()> {
            *self.unstaged.borrow_mut() += 1;
            Ok(())
        }
        fn resnapshot(&self) -> Result<Vec<FileEntry>> {
            Ok(self.resnapshot_to.clone())
        }
        fn ignore(&self, _file: &FileEntry, directory: bool) -> Result<Vec<FileEntry>> {
            self.ignored.borrow_mut().push(directory);
            Ok(self.resnapshot_to.clone())
        }
        fn resolve(&self, _f: &FileEntry, hunk: usize, choice: Choice) -> Result<Resolution> {
            if self.fail {
                anyhow::bail!("resolve failed");
            }
            self.resolved.borrow_mut().push((hunk, choice));
            Ok(Resolution::default())
        }
    }

    fn key(c: char) -> KeyEvent {
        KeyEvent::new(KeyCode::Char(c), KeyModifiers::NONE)
    }
    fn ctrl(c: char) -> KeyEvent {
        KeyEvent::new(KeyCode::Char(c), KeyModifiers::CONTROL)
    }
    fn code(c: KeyCode) -> KeyEvent {
        KeyEvent::new(c, KeyModifiers::NONE)
    }

    fn many_rows(n: u32) -> Vec<DiffRow> {
        (0..n)
            .map(|i| DiffRow::context(i + 1, i + 1, "x"))
            .collect()
    }

    fn app_two_files() -> App {
        let f0 = FileEntry::new(
            "a.txt",
            FileStatus::Modified,
            vec![
                Hunk::new(1, 1, many_rows(40), "p0"),
                Hunk::new(50, 50, many_rows(5), "p1"),
            ],
        );
        let f1 = FileEntry::new(
            "b.txt",
            FileStatus::Modified,
            vec![Hunk::new(1, 1, many_rows(5), "p2")],
        );
        App::new(vec![f0, f1])
    }

    fn run_key(app: &mut App, k: KeyEvent) -> Outcome {
        dispatch(app, &FakeApply::new(), k, 20, 120).unwrap()
    }

    #[test]
    fn release_events_are_ignored() {
        let mut app = app_two_files();
        let release = KeyEvent::new_with_kind(
            KeyCode::Char('q'),
            KeyModifiers::NONE,
            KeyEventKind::Release,
        );
        assert_eq!(run_key(&mut app, release), Outcome::Continue);
    }

    #[test]
    fn vertical_scroll_keys_move_and_clamp() {
        let mut app = app_two_files(); // file 0 has 45 rows
        run_key(&mut app, key('j'));
        assert_eq!(app.scroll, 1);
        run_key(&mut app, code(KeyCode::Down));
        assert_eq!(app.scroll, 2);
        run_key(&mut app, key('k'));
        assert_eq!(app.scroll, 1);
        // k at top saturates at 0.
        run_key(&mut app, key('k'));
        run_key(&mut app, code(KeyCode::Up));
        assert_eq!(app.scroll, 0);
    }

    #[test]
    fn half_page_and_jump_keys() {
        let mut app = app_two_files(); // 45 rows, body 20 → half 10, max_scroll 25
        run_key(&mut app, ctrl('d'));
        assert_eq!(app.scroll, 10);
        run_key(&mut app, key(' '));
        assert_eq!(app.scroll, 20);
        run_key(&mut app, ctrl('u'));
        assert_eq!(app.scroll, 10);
        run_key(&mut app, key('b'));
        assert_eq!(app.scroll, 0);
        run_key(&mut app, key('G'));
        assert_eq!(app.scroll, 25); // clamped to max
        run_key(&mut app, key('g'));
        assert_eq!(app.scroll, 0);
        run_key(&mut app, code(KeyCode::End));
        assert_eq!(app.scroll, 25);
        run_key(&mut app, code(KeyCode::Home));
        assert_eq!(app.scroll, 0);
    }

    #[test]
    fn full_page_keys_scroll_a_whole_screen() {
        // file 0: 45 rows, body 20 → page 20, max_scroll 25.
        let mut app = app_two_files();
        run_key(&mut app, key('F'));
        assert_eq!(app.scroll, 20); // F: forward one full page
        run_key(&mut app, key('F'));
        assert_eq!(app.scroll, 25); // would be 40; clamped to the bottom
        run_key(&mut app, key('B'));
        assert_eq!(app.scroll, 5); // B: back one full page (25 − 20)
        run_key(&mut app, key('B'));
        assert_eq!(app.scroll, 0); // saturates at the top
    }

    #[test]
    fn hunk_navigation() {
        let mut app = app_two_files();
        run_key(&mut app, key('J'));
        assert_eq!(app.cur_hunk, 1);
        // Hunk 1 starts at row 40, but scroll clamps to max (45 rows − 20 body)
        // so the last screenful stays full; the hunk is still on screen.
        assert_eq!(app.scroll, 25);
        run_key(&mut app, key('K'));
        assert_eq!(app.cur_hunk, 0);
    }

    #[test]
    fn file_navigation() {
        let mut app = app_two_files();
        run_key(&mut app, key('l'));
        assert_eq!(app.cur_file, 1);
        run_key(&mut app, key('h'));
        assert_eq!(app.cur_file, 0);
        run_key(&mut app, code(KeyCode::Right));
        assert_eq!(app.cur_file, 1);
        run_key(&mut app, code(KeyCode::Left));
        assert_eq!(app.cur_file, 0);
    }

    #[test]
    fn stage_hunk_verdict_applies_and_advances() {
        let mut app = app_two_files();
        let apply = FakeApply::new();
        dispatch(&mut app, &apply, key('y'), 20, 120).unwrap();
        assert_eq!(apply.staged(), 1);
        assert_eq!(app.files[0].hunks[0].verdict, Verdict::Staged);
        // Advanced to the next pending hunk (file 0, hunk 1).
        assert_eq!(app.cur_hunk, 1);
    }

    #[test]
    fn skip_hunk_verdict_advances_without_git() {
        let mut app = app_two_files();
        let apply = FakeApply::new();
        dispatch(&mut app, &apply, key('n'), 20, 120).unwrap();
        assert_eq!(apply.staged(), 0);
        assert_eq!(app.files[0].hunks[0].verdict, Verdict::Skipped);
        assert_eq!(app.cur_hunk, 1);
    }

    #[test]
    fn stage_all_remaining_in_file_then_advance_file() {
        let mut app = app_two_files();
        let apply = FakeApply::new();
        dispatch(&mut app, &apply, key('Y'), 20, 120).unwrap();
        assert_eq!(apply.staged(), 2); // both hunks of file 0
        assert!(app.files[0]
            .hunks
            .iter()
            .all(|h| h.verdict == Verdict::Staged));
        assert_eq!(app.cur_file, 1);
    }

    #[test]
    fn skip_all_remaining_in_file_then_advance_file() {
        let mut app = app_two_files();
        let apply = FakeApply::new();
        dispatch(&mut app, &apply, key('N'), 20, 120).unwrap();
        assert!(app.files[0]
            .hunks
            .iter()
            .all(|h| h.verdict == Verdict::Skipped));
        assert_eq!(app.cur_file, 1);
    }

    #[test]
    fn undo_key_reverses_the_last_stage() {
        let mut app = app_two_files();
        let apply = FakeApply::new();
        dispatch(&mut app, &apply, key('y'), 20, 120).unwrap(); // stage hunk 0
        assert_eq!(app.files[0].hunks[0].verdict, Verdict::Staged);
        dispatch(&mut app, &apply, key('u'), 20, 120).unwrap(); // undo it
        assert_eq!(*apply.unstaged.borrow(), 1);
        assert_eq!(app.files[0].hunks[0].verdict, Verdict::Pending);
        assert_eq!(app.cur_hunk, 0);
    }

    #[test]
    fn quit_with_no_pending_returns_quit() {
        let mut app = app_two_files();
        // Decide every hunk so nothing is pending.
        for file in &mut app.files {
            for hunk in &mut file.hunks {
                hunk.verdict = Verdict::Skipped;
            }
        }
        assert_eq!(run_key(&mut app, key('q')), Outcome::Quit);
    }

    #[test]
    fn quit_with_pending_asks_for_confirmation_then_quits() {
        let mut app = app_two_files(); // 3 hunks pending
        assert_eq!(run_key(&mut app, key('q')), Outcome::Continue);
        assert_eq!(app.mode, Mode::Confirm(PendingAction::QuitWithPending(3)));
        // Confirm with y → quit.
        assert_eq!(run_key(&mut app, key('y')), Outcome::Quit);
    }

    #[test]
    fn quit_confirmation_can_be_cancelled() {
        let mut app = app_two_files();
        run_key(&mut app, key('q'));
        assert_eq!(run_key(&mut app, key('n')), Outcome::Continue);
        assert_eq!(app.mode, Mode::Review);
    }

    #[test]
    fn help_overlay_opens_and_closes() {
        let mut app = app_two_files();
        run_key(&mut app, key('?'));
        assert_eq!(app.mode, Mode::Help);
        // A non-dismiss key stays in help.
        run_key(&mut app, key('j'));
        assert_eq!(app.mode, Mode::Help);
        // Esc closes it.
        run_key(&mut app, code(KeyCode::Esc));
        assert_eq!(app.mode, Mode::Review);
        // q also closes help (without quitting).
        run_key(&mut app, key('?'));
        run_key(&mut app, key('q'));
        assert_eq!(app.mode, Mode::Review);
    }

    #[test]
    fn dd_chord_confirms_then_discards_the_hunk() {
        let mut app = app_two_files();
        let apply = FakeApply::new();
        // First d arms; mode unchanged.
        dispatch(&mut app, &apply, key('d'), 20, 120).unwrap();
        assert_eq!(app.armed, Some('d'));
        assert_eq!(app.mode, Mode::Review);
        // Second d → confirm.
        dispatch(&mut app, &apply, key('d'), 20, 120).unwrap();
        assert_eq!(app.mode, Mode::Confirm(PendingAction::DiscardHunk));
        // y → discard.
        dispatch(&mut app, &apply, key('y'), 20, 120).unwrap();
        assert_eq!(*apply.discarded_hunks.borrow(), 1);
        assert_eq!(app.files[0].hunks[0].verdict, Verdict::Discarded);
        assert_eq!(app.mode, Mode::Review);
    }

    #[test]
    fn a_lone_d_is_cancelled_by_another_key() {
        let mut app = app_two_files();
        run_key(&mut app, key('d'));
        assert_eq!(app.armed, Some('d'));
        run_key(&mut app, key('j')); // any other key cancels the chord
        assert_eq!(app.armed, None);
        assert_eq!(app.mode, Mode::Review);
    }

    #[test]
    fn dd_chord_is_a_no_op_without_a_focused_hunk() {
        let mut app = App::new(vec![]);
        let apply = FakeApply::new();
        dispatch(&mut app, &apply, key('d'), 20, 120).unwrap();
        dispatch(&mut app, &apply, key('d'), 20, 120).unwrap();
        assert_eq!(app.mode, Mode::Review); // never entered confirm
    }

    #[test]
    fn capital_dd_chord_is_a_no_op_without_a_file() {
        let mut app = App::new(vec![]);
        let apply = FakeApply::new();
        dispatch(&mut app, &apply, key('D'), 20, 120).unwrap();
        dispatch(&mut app, &apply, key('D'), 20, 120).unwrap();
        assert_eq!(app.mode, Mode::Review); // never entered confirm
    }

    #[test]
    fn capital_dd_chord_discards_the_whole_file() {
        let mut app = app_two_files();
        let apply = FakeApply::new();
        dispatch(&mut app, &apply, key('D'), 20, 120).unwrap();
        assert_eq!(app.armed, Some('D'));
        dispatch(&mut app, &apply, key('D'), 20, 120).unwrap();
        assert_eq!(app.mode, Mode::Confirm(PendingAction::DiscardFile));
        dispatch(&mut app, &apply, key('y'), 20, 120).unwrap();
        assert_eq!(*apply.discarded_files.borrow(), 1);
        assert!(app.files[0]
            .hunks
            .iter()
            .all(|h| h.verdict == Verdict::Discarded));
        assert_eq!(app.cur_file, 1); // advanced to next file
    }

    #[test]
    fn discard_confirmation_can_be_cancelled() {
        let mut app = app_two_files();
        let apply = FakeApply::new();
        app.mode = Mode::Confirm(PendingAction::DiscardHunk);
        dispatch(&mut app, &apply, key('n'), 20, 120).unwrap();
        assert_eq!(*apply.discarded_hunks.borrow(), 0);
        assert_eq!(app.mode, Mode::Review);
        assert_eq!(app.files[0].hunks[0].verdict, Verdict::Pending);
    }

    #[test]
    fn verdicts_only_apply_to_a_pending_hunk() {
        let mut app = app_two_files();
        let apply = FakeApply::new();
        // Stage hunk 0 (Pending → Staged), cursor advances to hunk 1.
        dispatch(&mut app, &apply, key('y'), 20, 120).unwrap();
        assert_eq!(app.files[0].hunks[0].verdict, Verdict::Staged);
        // Navigate back to the now-Staged hunk 0 and press y again — no-op.
        app.cur_hunk = 0;
        dispatch(&mut app, &apply, key('y'), 20, 120).unwrap();
        assert_eq!(apply.staged(), 1); // not re-staged
                                       // n on a decided hunk is likewise a no-op.
        dispatch(&mut app, &apply, key('n'), 20, 120).unwrap();
        assert_eq!(app.files[0].hunks[0].verdict, Verdict::Staged);
    }

    #[test]
    fn cannot_discard_an_already_decided_hunk() {
        let mut app = app_two_files();
        app.files[0].hunks[0].verdict = Verdict::Staged;
        let apply = FakeApply::new();
        dispatch(&mut app, &apply, key('d'), 20, 120).unwrap();
        dispatch(&mut app, &apply, key('d'), 20, 120).unwrap();
        assert_eq!(app.mode, Mode::Review); // never entered confirm
    }

    #[test]
    fn stage_all_records_per_hunk_undo() {
        let mut app = app_two_files(); // file 0 has 2 hunks
        let apply = FakeApply::new();
        dispatch(&mut app, &apply, key('Y'), 20, 120).unwrap();
        assert_eq!(app.undo_stack.len(), 2);
        // Undo reverses them one at a time.
        dispatch(&mut app, &apply, key('u'), 20, 120).unwrap();
        assert_eq!(*apply.unstaged.borrow(), 1);
        assert_eq!(app.undo_stack.len(), 1);
    }

    #[test]
    fn skip_all_records_per_hunk_undo() {
        let mut app = app_two_files();
        let apply = FakeApply::new();
        dispatch(&mut app, &apply, key('N'), 20, 120).unwrap();
        assert_eq!(app.undo_stack.len(), 2);
        dispatch(&mut app, &apply, key('u'), 20, 120).unwrap();
        // Skip undo has no git effect, just resets the verdict.
        assert_eq!(*apply.unstaged.borrow(), 0);
        assert!(app.files[0]
            .hunks
            .iter()
            .any(|h| h.verdict == Verdict::Pending));
    }

    #[test]
    fn discarding_a_file_drops_its_stale_undo_entries() {
        let mut app = app_two_files();
        let apply = FakeApply::new();
        // Stage hunk 0 (records an undo entry for file 0)...
        dispatch(&mut app, &apply, key('y'), 20, 120).unwrap();
        assert_eq!(app.undo_stack.len(), 1);
        // ...then DD the file: its undo entry must be pruned (checkout reset it).
        app.cur_hunk = 0;
        dispatch(&mut app, &apply, key('D'), 20, 120).unwrap();
        dispatch(&mut app, &apply, key('D'), 20, 120).unwrap();
        dispatch(&mut app, &apply, key('y'), 20, 120).unwrap(); // confirm
                                                                // The only undo entry referenced file 0, so the stack is now empty.
        assert!(app.undo_stack.is_empty());
    }

    #[test]
    fn refresh_rebuilds_from_a_fresh_snapshot() {
        let mut app = app_two_files();
        // Stage something and record undo, to prove refresh resets state.
        let apply_stage = FakeApply::new();
        dispatch(&mut app, &apply_stage, key('y'), 20, 120).unwrap();
        assert!(!app.undo_stack.is_empty());

        // Refresh to a single clean file.
        let fresh = FileEntry::new(
            "fresh.txt",
            FileStatus::Untracked,
            vec![Hunk::new(1, 1, many_rows(3), "p")],
        );
        let apply = FakeApply {
            resnapshot_to: vec![fresh],
            ..FakeApply::new()
        };
        dispatch(&mut app, &apply, key('r'), 20, 120).unwrap();
        assert_eq!(app.files.len(), 1);
        assert_eq!(app.files[0].path.to_str(), Some("fresh.txt"));
        assert!(app.undo_stack.is_empty());
        assert_eq!(app.cur_file, 0);
    }

    #[test]
    fn refresh_to_a_clean_tree_yields_an_empty_app() {
        let mut app = app_two_files();
        let apply = FakeApply::new(); // resnapshot_to is empty
        dispatch(&mut app, &apply, key('r'), 20, 120).unwrap();
        assert!(app.files.is_empty());
    }

    #[test]
    fn ignore_file_and_directory_refresh_the_view() {
        let fresh = FileEntry::new(
            ".gitignore",
            FileStatus::Modified,
            vec![Hunk::new(1, 1, many_rows(1), "p")],
        );
        for (key_code, directory) in [('i', false), ('I', true)] {
            let mut app = app_two_files();
            app.files[0].status = FileStatus::Untracked;
            app.files[0].path = "tmp/a.txt".into();
            let apply = FakeApply {
                resnapshot_to: vec![fresh.clone()],
                ..FakeApply::new()
            };

            dispatch(&mut app, &apply, key(key_code), 20, 120).unwrap();

            assert_eq!(&*apply.ignored.borrow(), &[directory]);
            assert_eq!(app.files.len(), 1);
            assert_eq!(app.files[0].path.to_str(), Some(".gitignore"));
        }
    }

    #[test]
    fn ignore_guards_reject_what_cannot_be_ignored() {
        // No focused file: nothing to ignore, and no flash to explain a no-op.
        let mut app = App::new(vec![]);
        let apply = FakeApply::new();
        dispatch(&mut app, &apply, key('i'), 20, 120).unwrap();
        assert!(apply.ignored.borrow().is_empty());
        assert!(app.flash.is_none());

        // Only untracked files can be ignored — a tracked one flashes instead.
        let mut app = app_two_files();
        app.files[0].status = FileStatus::Modified;
        dispatch(&mut app, &apply, key('i'), 20, 120).unwrap();
        assert!(apply.ignored.borrow().is_empty());
        assert_eq!(
            app.flash.as_deref(),
            Some("only untracked files can be ignored")
        );

        // `I` ignores the containing directory, so a root-level file has none.
        let mut app = app_two_files();
        app.files[0].status = FileStatus::Untracked;
        app.files[0].path = "root.txt".into();
        dispatch(&mut app, &apply, key('I'), 20, 120).unwrap();
        assert!(apply.ignored.borrow().is_empty());
        assert_eq!(
            app.flash.as_deref(),
            Some("file is already at the repository root")
        );
    }

    #[test]
    fn unhandled_key_continues() {
        let mut app = app_two_files();
        assert_eq!(run_key(&mut app, key('z')), Outcome::Continue);
    }

    fn app_one_hunk() -> App {
        App::new(vec![FileEntry::new(
            "only.txt",
            FileStatus::Modified,
            vec![Hunk::new(1, 1, many_rows(3), "p")],
        )])
    }

    #[test]
    fn deciding_the_last_hunk_auto_finishes() {
        // Staging the only pending hunk leaves nothing to review → quit.
        let mut app = app_one_hunk();
        let apply = FakeApply::new();
        assert_eq!(
            dispatch(&mut app, &apply, key('y'), 20, 120).unwrap(),
            Outcome::Quit
        );
        assert!(app.all_reviewed());
    }

    #[test]
    fn discarding_the_last_hunk_auto_finishes() {
        // The same auto-finish must fire from the confirm path, not just review.
        let mut app = app_one_hunk();
        let apply = FakeApply::new();
        dispatch(&mut app, &apply, key('d'), 20, 120).unwrap();
        dispatch(&mut app, &apply, key('d'), 20, 120).unwrap();
        assert_eq!(app.mode, Mode::Confirm(PendingAction::DiscardHunk));
        assert_eq!(
            dispatch(&mut app, &apply, key('y'), 20, 120).unwrap(),
            Outcome::Quit
        );
    }

    #[test]
    fn deciding_a_non_final_hunk_does_not_finish() {
        // With work still pending, the same key keeps the session going.
        let mut app = app_two_files(); // three hunks
        let apply = FakeApply::new();
        assert_eq!(
            dispatch(&mut app, &apply, key('y'), 20, 120).unwrap(),
            Outcome::Continue
        );
        assert!(!app.all_reviewed());
    }

    #[test]
    fn view_key_cycles_the_preference() {
        use crate::model::{ViewMode, ViewPref};
        // run_key dispatches with body_width 120 (== SPLIT_MIN_WIDTH), so Auto
        // resolves to the split layout.
        let mut app = app_two_files();
        assert_eq!(app.view_pref, ViewPref::Auto);
        run_key(&mut app, key('t')); // Auto → Split
        assert_eq!(app.view_pref, ViewPref::Split);
        assert_eq!(app.view, ViewMode::Split);
        run_key(&mut app, key('t')); // Split → Inline
        assert_eq!(app.view_pref, ViewPref::Inline);
        assert_eq!(app.view, ViewMode::Inline);
        run_key(&mut app, key('t')); // Inline → Auto (→ split at this width)
        assert_eq!(app.view_pref, ViewPref::Auto);
        assert_eq!(app.view, ViewMode::Split);
    }

    #[test]
    fn copy_key_stashes_payload_and_flashes() {
        let mut app = app_two_files();
        run_key(&mut app, key('c'));
        let payload = app.pending_copy.as_deref().expect("payload stashed");
        assert!(payload.starts_with("a.txt\n"));
        assert!(payload.contains("@@"));
        assert!(app.flash.is_some());
        // The flash is transient: the next key clears it.
        run_key(&mut app, key('j'));
        assert!(app.flash.is_none());
    }

    #[test]
    fn copy_key_with_no_focused_hunk_is_a_no_op() {
        let mut app = App::new(vec![]);
        run_key(&mut app, key('c'));
        assert!(app.pending_copy.is_none());
        assert!(app.flash.is_none());
        // A file with no hunks (e.g. binary) likewise yields nothing to copy.
        let mut binary = App::new(vec![FileEntry::new("b.bin", FileStatus::Modified, vec![])]);
        run_key(&mut binary, key('c'));
        assert!(binary.pending_copy.is_none());
    }

    #[test]
    fn verdicts_on_empty_app_are_no_ops() {
        let mut app = App::new(vec![]);
        let apply = FakeApply::new();
        // Exercises the empty-path guards in every verdict helper.
        dispatch(&mut app, &apply, key('y'), 20, 120).unwrap();
        dispatch(&mut app, &apply, key('n'), 20, 120).unwrap();
        dispatch(&mut app, &apply, key('Y'), 20, 120).unwrap();
        dispatch(&mut app, &apply, key('N'), 20, 120).unwrap();
        assert_eq!(apply.staged(), 0);
    }

    #[test]
    fn verdict_on_file_with_no_hunks_is_a_no_op() {
        let mut app = App::new(vec![FileEntry::new("e.txt", FileStatus::Untracked, vec![])]);
        let apply = FakeApply::new();
        dispatch(&mut app, &apply, key('y'), 20, 120).unwrap();
        assert_eq!(apply.staged(), 0);
    }

    #[test]
    fn stage_error_propagates() {
        let mut app = app_two_files();
        let apply = FakeApply::failing();
        let err = dispatch(&mut app, &apply, key('y'), 20, 120).unwrap_err();
        assert_eq!(err.to_string(), "stage failed");
    }

    #[test]
    fn fake_apply_records_discards() {
        let f = FileEntry::new("x.txt", FileStatus::Modified, vec![]);
        let h = Hunk::new(1, 1, vec![], "p");
        let a = FakeApply::new();
        a.discard_hunk(&f, &h).unwrap();
        a.discard_file(&f).unwrap();
        assert_eq!(*a.discarded_hunks.borrow(), 1);
        assert_eq!(*a.discarded_files.borrow(), 1);
    }

    #[test]
    fn outcome_derives() {
        let a = Outcome::Quit;
        assert_eq!(a, Outcome::Quit);
        assert_ne!(Outcome::Quit, Outcome::Continue);
        assert!(!format!("{a:?}").is_empty());
    }

    /// Two conflicts in a file, then an ordinary change.
    fn app_with_conflicts() -> App {
        let mut app = app_two_files();
        app.files[0].status = FileStatus::Conflicted;
        app
    }

    #[test]
    fn conflict_keys_settle_a_conflict_and_move_on() {
        let mut app = app_with_conflicts();
        let apply = FakeApply::new();
        dispatch(&mut app, &apply, key('1'), 20, 120).unwrap();
        assert_eq!(app.files[0].hunks[0].verdict, Verdict::Resolved);
        assert_eq!((app.cur_file, app.cur_hunk), (0, 1));
        assert_eq!(app.undo_stack.len(), 1);

        // A decided conflict is not settled again.
        dispatch(&mut app, &apply, key('K'), 20, 120).unwrap();
        dispatch(&mut app, &apply, key('2'), 20, 120).unwrap();
        dispatch(&mut app, &apply, key('J'), 20, 120).unwrap();
        dispatch(&mut app, &apply, key('3'), 20, 120).unwrap();
        // Now on the ordinary file, where the keys do nothing.
        assert_eq!(app.cur_file, 1);
        dispatch(&mut app, &apply, key('2'), 20, 120).unwrap();
        assert!(app.files[1].hunks[0].verdict.is_pending());

        assert_eq!(
            *apply.resolved.borrow(),
            [(0, Choice::Ours), (1, Choice::Both)]
        );
    }

    #[test]
    fn stage_keys_accept_the_working_file_in_a_conflict() {
        for k in ['y', 'Y'] {
            let mut app = app_with_conflicts();
            let apply = FakeApply::new();
            dispatch(&mut app, &apply, key(k), 20, 120).unwrap();
            assert_eq!(*apply.resolved.borrow(), [(0, Choice::Working)]);
            assert_eq!(apply.staged(), 0);
        }
    }

    #[test]
    fn a_refused_resolution_is_a_message_and_leaves_the_conflict_pending() {
        let mut app = app_with_conflicts();
        dispatch(&mut app, &FakeApply::failing(), key('1'), 20, 120).unwrap();
        assert_eq!(app.flash.as_deref(), Some("resolve failed"));
        assert!(app.files[0].hunks[0].verdict.is_pending());
        assert!(app.undo_stack.is_empty());
    }

    #[test]
    fn conflicts_cannot_be_discarded_but_ctrl_d_still_scrolls() {
        for k in ['d', 'D'] {
            let mut app = app_with_conflicts();
            run_key(&mut app, key(k));
            run_key(&mut app, key(k));
            assert_eq!(app.mode, Mode::Review);
            assert!(app.flash.as_deref().unwrap().contains("1 ours"));
        }
        let mut app = app_with_conflicts();
        run_key(&mut app, ctrl('d'));
        assert_eq!(app.scroll, 10);
    }

    #[test]
    fn refresh_keeps_the_theme_and_view() {
        use crate::model::ViewPref;
        use crate::theme::Theme;
        let mut app = app_two_files();
        app.theme = Theme::Noir;
        app.palette = Theme::Noir.palette();
        app.view_pref = ViewPref::Inline;
        let apply = FakeApply {
            resnapshot_to: app.files.clone(),
            ..FakeApply::new()
        };
        app.cur_file = 1;
        dispatch(&mut app, &apply, key('r'), 20, 120).unwrap();
        assert_eq!(app.theme, Theme::Noir);
        assert_eq!(app.palette, Theme::Noir.palette());
        assert_eq!(app.view_pref, ViewPref::Inline);
        assert_eq!(app.cur_file, 1);
    }

    /// Two decisions, the first about line 30 of the 40-line first hunk and the
    /// second about nothing on screen.
    fn app_with_decisions() -> App {
        use crate::decisions::{Class, Decision, Id, Log, Place};
        let mut app = app_two_files();
        let place = |line| Place {
            file: "a.txt".to_string(),
            line,
            text: "x".to_string(),
            found: Some(line),
            lines: 1,
            hunks: Vec::new(),
        };
        let decision = |class, places| Decision {
            id: Id::Number(1),
            title: "t".to_string(),
            class,
            problem: "word ".repeat(2000),
            reasoning: String::new(),
            reviewed: false,
            places,
        };
        app.set_decisions(Log {
            decisions: vec![
                decision(Class::Answer, vec![place(30), place(51)]),
                decision(Class::Undo, vec![]),
            ],
            notice: None,
        });
        app
    }

    #[test]
    fn decisions_panel_keys_move_and_clamp() {
        let mut app = app_with_decisions();
        run_key(&mut app, key('w'));
        assert_eq!(app.mode, Mode::Decisions);
        // Places: right, clamped, and left again.
        for (k, place) in [('l', 1), ('l', 1), ('h', 0), ('h', 0)] {
            run_key(&mut app, key(k));
            assert_eq!(app.decision_view.place, place);
        }
        // The details scroll by half a body, and no further than their end.
        for (k, scroll) in [
            (key(' '), 10),
            (ctrl('d'), 20),
            (ctrl('u'), 10),
            (key('b'), 0),
        ] {
            run_key(&mut app, k);
            assert_eq!(app.decision_view.scroll, scroll);
        }
        for _ in 0..50 {
            run_key(&mut app, key(' '));
        }
        let end = crate::render::max_decision_scroll(&app, 120, 20);
        assert_eq!(app.decision_view.scroll, end);
        // Choosing another decision starts it from the top.
        for (k, selected) in [('j', 1), ('j', 1), ('k', 0), ('G', 1), ('g', 0)] {
            run_key(&mut app, key(k));
            assert_eq!(app.decision_view.selected, selected);
            assert_eq!(app.decision_view.scroll, 0);
        }
        // A decision without a place to go to says so and stays open.
        run_key(&mut app, key('j'));
        run_key(&mut app, code(KeyCode::Enter));
        assert_eq!(app.mode, Mode::Decisions);
        assert!(app.flash.as_deref().unwrap().contains("no hunk"));
        // Verdict keys do nothing here.
        run_key(&mut app, key('y'));
        assert!(app.files[0].hunks[0].verdict.is_pending());
        for close in [key('w'), key('q'), code(KeyCode::Esc)] {
            app.mode = Mode::Decisions;
            run_key(&mut app, close);
            assert_eq!(app.mode, Mode::Review);
        }
    }

    #[test]
    fn going_to_a_place_brings_its_line_into_view() {
        let mut app = app_with_decisions();
        run_key(&mut app, key('w'));
        run_key(&mut app, code(KeyCode::Enter));
        // Line 30 is row 29, shown with three lines above it, clamped to the
        // last full screen (45 rows, 20 high).
        assert_eq!((app.cur_hunk, app.scroll), (0, 25));
    }

    #[test]
    fn the_panel_opens_on_the_focused_hunk() {
        let mut app = app_with_decisions();
        app.decision_view.selected = 1;
        run_key(&mut app, key('w'));
        assert_eq!(app.decision_view.selected, 0);
        // Reopened there, it is as the reader left it.
        run_key(&mut app, key('l'));
        run_key(&mut app, key('w'));
        run_key(&mut app, key('w'));
        assert_eq!(app.decision_view.place, 1);

        let mut without = app_two_files();
        run_key(&mut without, key('w'));
        assert_eq!(without.mode, Mode::Review);
        assert!(without.flash.unwrap().contains("no decisions"));
    }
}
