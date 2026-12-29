//! Core data model — the shared contract every later module builds on.
//!
//! Mirrors §1 of `roadmap/triage-pseudocode.md`. These are pure types plus pure
//! navigation/verdict helpers: no git, no terminal, no I/O. The diff data types
//! (`Span`, `DiffRow`, `Hunk`, `FileEntry`) are frozen here; later steps add
//! fields to [`App`] (an undo stack in the undo step, a syntax cache in the
//! highlighting step) but do not reshape these.

use std::ops::RangeInclusive;
use std::path::{Path, PathBuf};

use serde::Deserialize;

use crate::config::Config;
use crate::decisions::{self, Class, Decision, Log, Place};
use crate::git::Resolution;
use crate::theme::{self, Palette, Theme};

/// The git status of a file in scope for review. Already-staged files are out
/// of scope and never represented here (see spec "Scope of files shown").
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum FileStatus {
    Modified,
    Untracked,
    Deleted,
    /// Left unmerged by a merge, rebase, cherry-pick, or stash pop.
    Conflicted,
}

/// The decision recorded against a single hunk.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Verdict {
    Pending,
    Staged,
    Skipped,
    Discarded,
    /// A conflict that was settled.
    Resolved,
}

impl Verdict {
    /// Whether this hunk still awaits a decision. Drives advance/quit logic.
    pub fn is_pending(self) -> bool {
        matches!(self, Verdict::Pending)
    }
}

/// A half-open char-offset range `[start, end)` into a line, marking the
/// substring that actually changed (for intra-line highlighting).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Span {
    pub start: usize,
    pub end: usize,
}

impl Span {
    pub fn new(start: usize, end: usize) -> Span {
        Span { start, end }
    }

    /// Number of chars covered. Zero-width spans render nothing.
    pub fn len(self) -> usize {
        self.end.saturating_sub(self.start)
    }

    pub fn is_empty(self) -> bool {
        self.end <= self.start
    }
}

/// The visual class of a side-by-side row, controlling its line tint.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum RowKind {
    Context,
    Removed,
    Added,
    Modified,
}

/// One visual row of the side-by-side view. Either side may be blank: a pure
/// addition leaves the left blank, a pure removal leaves the right blank.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct DiffRow {
    pub kind: RowKind,
    pub old_lineno: Option<u32>,
    pub new_lineno: Option<u32>,
    pub old_text: Option<String>,
    pub new_text: Option<String>,
    /// Changed char spans on the old side; empty for non-`Modified` rows.
    pub old_spans: Vec<Span>,
    /// Changed char spans on the new side; empty for non-`Modified` rows.
    pub new_spans: Vec<Span>,
}

impl DiffRow {
    /// An unchanged line present on both sides.
    pub fn context(old_lineno: u32, new_lineno: u32, text: impl Into<String>) -> DiffRow {
        let text = text.into();
        DiffRow {
            kind: RowKind::Context,
            old_lineno: Some(old_lineno),
            new_lineno: Some(new_lineno),
            old_text: Some(text.clone()),
            new_text: Some(text),
            old_spans: Vec::new(),
            new_spans: Vec::new(),
        }
    }

    /// A line removed (present only on the old/left side).
    pub fn removed(old_lineno: u32, text: impl Into<String>) -> DiffRow {
        DiffRow {
            kind: RowKind::Removed,
            old_lineno: Some(old_lineno),
            new_lineno: None,
            old_text: Some(text.into()),
            new_text: None,
            old_spans: Vec::new(),
            new_spans: Vec::new(),
        }
    }

    /// A line added (present only on the new/right side).
    pub fn added(new_lineno: u32, text: impl Into<String>) -> DiffRow {
        DiffRow {
            kind: RowKind::Added,
            old_lineno: None,
            new_lineno: Some(new_lineno),
            old_text: None,
            new_text: Some(text.into()),
            old_spans: Vec::new(),
            new_spans: Vec::new(),
        }
    }

    /// A paired change: old on the left, new on the right, with the changed
    /// char spans on each side for intra-line emphasis.
    pub fn modified(
        old_lineno: u32,
        new_lineno: u32,
        old_text: impl Into<String>,
        new_text: impl Into<String>,
        old_spans: Vec<Span>,
        new_spans: Vec<Span>,
    ) -> DiffRow {
        DiffRow {
            kind: RowKind::Modified,
            old_lineno: Some(old_lineno),
            new_lineno: Some(new_lineno),
            old_text: Some(old_text.into()),
            new_text: Some(new_text.into()),
            old_spans,
            new_spans,
        }
    }

    /// How many inline sub-lines this row occupies: two for a `Modified` row
    /// (shown as a removal stacked with an addition), one otherwise. Drives
    /// inline-view scroll accounting so every sub-line is reachable.
    pub fn inline_subs(&self) -> usize {
        match self.kind {
            RowKind::Modified => 2,
            _ => 1,
        }
    }
}

/// A contiguous block of change within a file — the unit of decision. Carries
/// its own `raw_patch` so applying/reverting hands git exactly that text rather
/// than reconstructing it later (see pseudocode §1).
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Hunk {
    pub old_start: u32,
    pub new_start: u32,
    pub rows: Vec<DiffRow>,
    pub verdict: Verdict,
    pub raw_patch: String,
}

impl Hunk {
    pub fn new(
        old_start: u32,
        new_start: u32,
        rows: Vec<DiffRow>,
        raw_patch: impl Into<String>,
    ) -> Hunk {
        Hunk {
            old_start,
            new_start,
            rows,
            verdict: Verdict::Pending,
            raw_patch: raw_patch.into(),
        }
    }
}

/// A file in scope, with its parsed hunks.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct FileEntry {
    pub path: PathBuf,
    pub status: FileStatus,
    pub hunks: Vec<Hunk>,
}

/// A row of a file's flattened row list, tagged with the hunk it belongs to so
/// the renderer can mark the cursor's hunk.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct FlatRow<'a> {
    pub hunk_idx: usize,
    pub row: &'a DiffRow,
    pub in_comment: InComment,
    /// What the margin beside this row shows.
    pub margin: Margin,
    /// The margin beside removed lines shown above this row. They are in no
    /// range, but one that goes on below them is not to look broken.
    pub margin_above: Margin,
}

/// The margin at the far left of the diff, where decisions are bookmarked.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum Margin {
    /// No decision log, so no margin either: the diff gets the whole width.
    #[default]
    Absent,
    /// Nothing was decided about this line.
    Blank,
    /// The most serious decision about this line starts here.
    Bookmark(Class),
    /// It started on a line above.
    Run(Class),
}

impl Margin {
    /// The margin beside the rest of a line too long for one row.
    pub fn wrapped(self) -> Margin {
        match self {
            Margin::Bookmark(class) => Margin::Run(class),
            other => other,
        }
    }
}

/// Whether each side of a row starts inside a block comment opened on an earlier
/// line. Worked out by the renderer; `false` on both sides until then.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub struct InComment {
    pub old: bool,
    pub new: bool,
}

impl FileEntry {
    pub fn new(path: impl Into<PathBuf>, status: FileStatus, hunks: Vec<Hunk>) -> FileEntry {
        FileEntry {
            path: path.into(),
            status,
            hunks,
        }
    }

    /// The first row of a hunk that shows any of `lines` of the working tree.
    fn row_showing(&self, hunk: &Hunk, lines: &RangeInclusive<u32>) -> Option<usize> {
        let within = |lineno: Option<u32>| lineno.is_some_and(|n| lines.contains(&n));
        // In a conflict our side is in the working tree too, on the left.
        let ours = self.status == FileStatus::Conflicted;
        hunk.rows
            .iter()
            .position(|row| within(row.new_lineno) || ours && within(row.old_lineno))
    }

    /// The hunks that show any of `lines`, each with the first row that does.
    pub fn locate(&self, lines: RangeInclusive<u32>) -> Vec<(usize, usize)> {
        self.hunks
            .iter()
            .enumerate()
            .filter_map(|(h, hunk)| Some(h).zip(self.row_showing(hunk, &lines)))
            .collect()
    }

    /// The scroll-unit offset of a row's new side, in the given view's units.
    pub fn row_scroll_offset(&self, view: ViewMode, hunk_idx: usize, row_idx: usize) -> usize {
        let start = self.hunk_scroll_offset(view, hunk_idx);
        let rows = &self.hunks[hunk_idx].rows;
        if view == ViewMode::Split || rows[row_idx].kind == RowKind::Context {
            let before = rows[..row_idx].iter();
            return start
                + match view {
                    ViewMode::Split => row_idx,
                    ViewMode::Inline => before.map(DiffRow::inline_subs).sum(),
                };
        }
        // Inline shows a run of changes as every removal, then every addition.
        let context = |row: &DiffRow| row.kind == RowKind::Context;
        let run = rows[..row_idx]
            .iter()
            .rposition(context)
            .map_or(0, |i| i + 1);
        let removals = rows[run..]
            .iter()
            .take_while(|row| !context(row))
            .filter(|row| row.old_text.is_some())
            .count();
        let additions = rows[run..row_idx]
            .iter()
            .filter(|row| row.new_text.is_some());
        let above: usize = rows[..run].iter().map(DiffRow::inline_subs).sum();
        start + above + removals + additions.count()
    }

    /// All rows across all hunks, in order, each tagged with its hunk index.
    /// Returns references — no row data is copied (drives virtualization).
    pub fn flattened_rows(&self) -> Vec<FlatRow<'_>> {
        let mut out = Vec::new();
        for (hunk_idx, hunk) in self.hunks.iter().enumerate() {
            for row in &hunk.rows {
                out.push(FlatRow {
                    hunk_idx,
                    row,
                    in_comment: InComment::default(),
                    margin: Margin::Absent,
                    margin_above: Margin::Absent,
                });
            }
        }
        out
    }

    /// Total number of visual rows in this file.
    pub fn total_rows(&self) -> usize {
        self.hunks.iter().map(|h| h.rows.len()).sum()
    }

    /// The flattened-row offset at which the given hunk's rows begin. Used to
    /// scroll a hunk into view. Clamped to the row count for out-of-range idx.
    pub fn hunk_row_offset(&self, hunk_idx: usize) -> usize {
        self.hunks.iter().take(hunk_idx).map(|h| h.rows.len()).sum()
    }

    /// Total scroll units for a view: visual rows for split, inline sub-lines
    /// (modified rows counting twice) for inline. Scroll, clamping and hunk jumps
    /// are all measured in these so each view's content is fully reachable.
    pub fn scroll_units(&self, view: ViewMode) -> usize {
        match view {
            ViewMode::Split => self.total_rows(),
            ViewMode::Inline => self
                .hunks
                .iter()
                .flat_map(|h| &h.rows)
                .map(DiffRow::inline_subs)
                .sum(),
        }
    }

    /// The scroll-unit offset at which a hunk begins, in the given view's units.
    /// Clamped to the file's units for an out-of-range index.
    pub fn hunk_scroll_offset(&self, view: ViewMode, hunk_idx: usize) -> usize {
        match view {
            ViewMode::Split => self.hunk_row_offset(hunk_idx),
            ViewMode::Inline => self
                .hunks
                .iter()
                .take(hunk_idx)
                .flat_map(|h| &h.rows)
                .map(DiffRow::inline_subs)
                .sum(),
        }
    }
}

/// An action awaiting confirmation in [`Mode::Confirm`].
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum PendingAction {
    DiscardHunk,
    DiscardFile,
    /// Quit while `usize` hunks remain undecided.
    QuitWithPending(usize),
}

/// The app's interaction mode. `Confirm` is the single gate for every
/// destructive or risky action (see pseudocode §5).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Mode {
    Review,
    Confirm(PendingAction),
    Help,
    /// The decisions panel is open.
    Decisions,
}

/// How a diff is *laid out* on screen: `Split` is the side-by-side view (old
/// left, new right); `Inline` is a unified, single-column view (`-`/`+`
/// stacked). This is the effective/resolved layout — the user's preference is
/// [`ViewPref`], which `Auto` resolves to one of these from the terminal width.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ViewMode {
    Split,
    Inline,
}

impl ViewMode {
    /// A short label for the header/status line.
    pub fn label(self) -> &'static str {
        match self {
            ViewMode::Split => "split",
            ViewMode::Inline => "inline",
        }
    }
}

/// Terminal width (columns) at and above which [`ViewPref::Auto`] chooses the
/// side-by-side split layout; below it, the unified inline layout. Matches the
/// ">=120 columns recommended for split" guidance.
pub const SPLIT_MIN_WIDTH: usize = 120;

/// The user's configured view *preference* (config `view = "…"`, and the `t`
/// key). `Auto` adapts the layout to the current terminal/pane width; `Split`
/// and `Inline` pin it. Resolved to a concrete [`ViewMode`] per frame.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum ViewPref {
    #[default]
    Auto,
    Split,
    Inline,
}

impl ViewPref {
    /// The layout this preference yields for a body `width` columns wide.
    pub fn resolve(self, width: usize) -> ViewMode {
        match self {
            ViewPref::Auto if width >= SPLIT_MIN_WIDTH => ViewMode::Split,
            ViewPref::Auto => ViewMode::Inline,
            ViewPref::Split => ViewMode::Split,
            ViewPref::Inline => ViewMode::Inline,
        }
    }

    /// The next preference for the `t` key: Auto → Split → Inline → Auto.
    pub fn cycle(self) -> ViewPref {
        match self {
            ViewPref::Auto => ViewPref::Split,
            ViewPref::Split => ViewPref::Inline,
            ViewPref::Inline => ViewPref::Auto,
        }
    }

    /// A short label for the header/status line.
    pub fn label(self) -> &'static str {
        match self {
            ViewPref::Auto => "auto",
            ViewPref::Split => "split",
            ViewPref::Inline => "inline",
        }
    }
}

/// Tally of verdicts across all hunks, for the exit summary and quit check.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub struct VerdictCounts {
    pub pending: usize,
    pub staged: usize,
    pub skipped: usize,
    pub discarded: usize,
    pub resolved: usize,
}

/// How a recorded verdict is reversed by undo.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum UndoEffect {
    /// A stage happened; reverse it in git (status-dependent) on undo.
    Unstage,
    /// A skip happened; only the verdict needs resetting, no git effect.
    ResetVerdictOnly,
    /// A conflict was settled; bring it back.
    Unresolve(Resolution),
}

/// One reversible verdict: enough to restore the hunk's prior verdict and undo
/// its git effect (pseudocode §5).
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct UndoEntry {
    pub file_idx: usize,
    pub hunk_idx: usize,
    pub prev_verdict: Verdict,
    pub effect: UndoEffect,
}

/// Where the reader is in the decisions panel.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub struct DecisionView {
    /// Index into [`App::decisions`].
    pub selected: usize,
    /// Index into the selected decision's places.
    pub place: usize,
    /// Lines of the details scrolled off the top.
    pub scroll: usize,
}

/// The whole application state. The syntax cache is added by a later step; the
/// fields present here are the navigation/undo contract the render and event
/// layers depend on.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct App {
    pub files: Vec<FileEntry>,
    /// Index into `files`.
    pub cur_file: usize,
    /// Index into `files[cur_file].hunks`.
    pub cur_hunk: usize,
    /// Top visible flattened-row within the current file.
    pub scroll: usize,
    pub mode: Mode,
    /// The effective layout (split or inline), resolved each frame from
    /// [`App::view_pref`] and the body width. Read by the renderer and the
    /// scroll/navigation logic.
    pub view: ViewMode,
    /// The user's view preference (config `view`, cycled by the `t` key). `Auto`
    /// adapts `view` to the terminal width; `Split`/`Inline` pin it.
    pub view_pref: ViewPref,
    /// Active colour scheme, read by the renderer. Defaults to the original
    /// palette; [`App::apply_config`] swaps it for the configured theme.
    pub palette: Palette,
    /// The selected theme. Carried alongside `palette` (which it resolves to) so
    /// the syntax highlighter, built separately, can match its colouring to it.
    pub theme: Theme,
    /// Reversible verdict history (most recent last).
    pub undo_stack: Vec<UndoEntry>,
    /// First key of a pending two-key chord (`d`/`D` for `dd`/`DD`).
    pub armed: Option<char>,
    /// Text awaiting a copy to the clipboard, drained by the event loop.
    pub pending_copy: Option<String>,
    /// A transient one-line confirmation shown in the footer until the next key.
    pub flash: Option<String>,
    /// The decision log in review order, most serious class first.
    pub decisions: Vec<Decision>,
    /// Where the log is read from, relative to the repository root.
    pub decisions_path: PathBuf,
    pub decision_view: DecisionView,
}

impl App {
    /// Build an app positioned at the first file's first hunk. `files` is
    /// assumed non-empty by callers (main exits early on a clean tree); an
    /// empty list yields a valid-but-inert app that all accessors guard.
    pub fn new(files: Vec<FileEntry>) -> App {
        App {
            files,
            cur_file: 0,
            cur_hunk: 0,
            scroll: 0,
            mode: Mode::Review,
            // `view` is a placeholder until the loop resolves it from `view_pref`
            // and the body width before the first render.
            view: ViewMode::Split,
            view_pref: ViewPref::Auto,
            palette: Palette::default(),
            theme: Theme::Default,
            undo_stack: Vec::new(),
            armed: None,
            pending_copy: None,
            flash: None,
            decisions: Vec::new(),
            decisions_path: decisions::DEFAULT_PATH.into(),
            decision_view: DecisionView::default(),
        }
    }

    /// Apply user configuration: the view preference and colour scheme. The
    /// effective `view` is resolved from `view_pref` by [`App::resolve_view`].
    pub fn apply_config(&mut self, config: &Config) {
        self.view_pref = config.view;
        self.theme = config.theme;
        self.palette = config.theme.palette();
        self.decisions_path.clone_from(&config.decisions);
        if config.powerline {
            self.palette.bookmark_tip = theme::POWERLINE_TIP;
        }
    }

    /// Swap in a fresh snapshot, keeping the file position if it is still valid
    /// and the user's theme and view. Verdicts and the undo stack refer to the
    /// old snapshot, so they are dropped.
    pub fn reload(&mut self, files: Vec<FileEntry>) {
        let prev = std::mem::replace(self, App::new(files));
        self.view = prev.view;
        self.view_pref = prev.view_pref;
        self.theme = prev.theme;
        self.palette = prev.palette;
        self.decisions_path = prev.decisions_path;
        self.goto_file(prev.cur_file);
    }

    /// Take in a decision log, tying each place to the hunk that shows it. The
    /// ties hold for the whole snapshot: staging moves no line, and a discard
    /// leaves the rows on screen as they were.
    pub fn set_decisions(&mut self, log: Log) {
        self.decisions = log.decisions;
        self.decision_view = DecisionView::default();
        for place in self.decisions.iter_mut().flat_map(|d| &mut d.places) {
            let file = self
                .files
                .iter()
                .position(|f| f.path == Path::new(&place.file));
            if let Some((file, lines)) = file.zip(place.range()) {
                let hunks = self.files[file].locate(lines);
                place.hunks = hunks.into_iter().map(|(hunk, _)| (file, hunk)).collect();
            }
        }
        if log.notice.is_some() {
            self.flash = log.notice;
        }
    }

    /// The decisions about the focused hunk, most serious first.
    pub fn decisions_here(&self) -> impl Iterator<Item = usize> + '_ {
        let here = (self.cur_file, self.cur_hunk);
        self.decisions
            .iter()
            .enumerate()
            .filter(move |(_, d)| d.places.iter().any(|p| p.hunks.contains(&here)))
            .map(|(i, _)| i)
    }

    /// The decisions this review dealt with: the code of each is staged, resolved
    /// or discarded. Skipped code is still to be reviewed. Once nothing is left,
    /// that goes for the decisions no hunk shows as well.
    pub fn reviewed_decisions(&self) -> Vec<Decision> {
        let settled = |hunk: &Hunk| !matches!(hunk.verdict, Verdict::Pending | Verdict::Skipped);
        let all = self.files.iter().flat_map(|f| &f.hunks).all(settled);
        let dealt_with = |d: &&Decision| {
            let mut hunks = d.places.iter().flat_map(|p| &p.hunks).peekable();
            all || hunks.peek().is_some() && hunks.all(|&(f, h)| settled(&self.files[f].hunks[h]))
        };
        self.decisions.iter().filter(dealt_with).cloned().collect()
    }

    /// Take out the decisions an earlier review dealt with, and return them. One
    /// whose code is among the changes again stays.
    pub fn clear_reviewed(&mut self) -> Vec<Decision> {
        let files = &self.files;
        let changed = |p: &Place| {
            let mut rows = p.hunks.iter().flat_map(|&(f, h)| &files[f].hunks[h].rows);
            rows.any(|r| r.kind != RowKind::Context && r.new_lineno.is_some_and(|n| p.covers(n)))
        };
        let (cleared, kept) = std::mem::take(&mut self.decisions)
            .into_iter()
            .partition(|d| d.reviewed && !d.places.iter().any(changed));
        self.decisions = kept;
        cleared
    }

    /// The margins of a hunk of the current file, for each row as
    /// [`FlatRow::margin`] and [`FlatRow::margin_above`].
    pub fn margins(&self, hunk: &Hunk) -> Vec<(Margin, Margin)> {
        if self.decisions.is_empty() {
            return vec![(Margin::Absent, Margin::Absent); hunk.rows.len()];
        }
        // In review order, so the most serious come first.
        let places: Vec<(Class, &Place)> = self
            .decisions
            .iter()
            .flat_map(|d| d.places.iter().map(|p| (d.class, p)))
            .filter(|(_, p)| p.hunks.iter().any(|(file, _)| *file == self.cur_file))
            .collect();
        let beside = |line: u32| {
            let mut covering = places.iter().filter(|(_, p)| p.covers(line)).peekable();
            let Some((top, _)) = covering.peek().copied() else {
                return Margin::Blank;
            };
            // Of several in one class, one that starts here is worth its arrow.
            if covering.any(|(class, p)| class == top && p.found == Some(line)) {
                Margin::Bookmark(*top)
            } else {
                Margin::Run(*top)
            }
        };
        let between = |line: u32| {
            let on = |p: &Place| p.covers(line) && p.covers(line + 1);
            let top = places.iter().find(|(_, p)| on(p));
            top.map_or(Margin::Blank, |(class, _)| Margin::Run(*class))
        };
        let mut last = hunk.new_start.saturating_sub(1);
        hunk.rows
            .iter()
            .map(|row| {
                let above = between(last);
                last = row.new_lineno.unwrap_or(last);
                (row.new_lineno.map_or(above, beside), above)
            })
            .collect()
    }

    /// Open the decisions panel, on a decision about the focused hunk if there is
    /// one and otherwise where the reader left off.
    pub fn open_decisions(&mut self) {
        let selected = self.decision_view.selected;
        let here: Vec<usize> = self.decisions_here().collect();
        if let Some(first) = here.first().filter(|_| !here.contains(&selected)) {
            self.select_decision(*first);
        }
        self.mode = Mode::Decisions;
    }

    /// Select a decision in the panel, clamped to the last one.
    pub fn select_decision(&mut self, index: usize) {
        self.decision_view = DecisionView {
            selected: index.min(self.decisions.len().saturating_sub(1)),
            ..DecisionView::default()
        };
    }

    /// Move the cursor to the selected place and close the panel. `false`, and
    /// nothing moves, when no hunk shows that place.
    pub fn goto_selected_place(&mut self) -> bool {
        let view = self.decision_view;
        let target = self
            .decisions
            .get(view.selected)
            .and_then(|d| d.places.get(view.place))
            .and_then(|p| {
                let (file, _) = *p.hunks.first()?;
                let (hunk, row) = *self.files[file].locate(p.range()?).first()?;
                Some((file, hunk, row))
            });
        let Some((file, hunk, row)) = target else {
            return false;
        };
        self.goto_file(file);
        self.goto_hunk(hunk);
        // A few lines of what leads up to it, but not of the hunk before.
        let target = self.files[file].row_scroll_offset(self.view, hunk, row);
        self.scroll = self.scroll.max(target.saturating_sub(3));
        self.mode = Mode::Review;
        true
    }

    /// Resolve the effective `view` from the preference and current body
    /// `width`. Called each frame so an `Auto` preference follows pane resizes.
    pub fn resolve_view(&mut self, width: usize) {
        self.view = self.view_pref.resolve(width);
    }

    /// Advance the view preference (the `t` key: Auto → Split → Inline → Auto)
    /// and re-resolve the effective layout for the current body `width`.
    pub fn cycle_view(&mut self, width: usize) {
        self.view_pref = self.view_pref.cycle();
        self.resolve_view(width);
    }

    /// The currently focused file, if any (`None` only for an empty app).
    pub fn current_file(&self) -> Option<&FileEntry> {
        self.files.get(self.cur_file)
    }

    /// The currently focused hunk, if any.
    pub fn current_hunk(&self) -> Option<&Hunk> {
        self.current_file().and_then(|f| f.hunks.get(self.cur_hunk))
    }

    /// Mutable access to the currently focused hunk, if any.
    pub fn current_hunk_mut(&mut self) -> Option<&mut Hunk> {
        let (cur_file, cur_hunk) = (self.cur_file, self.cur_hunk);
        self.files
            .get_mut(cur_file)
            .and_then(|f| f.hunks.get_mut(cur_hunk))
    }

    /// Number of flattened rows in the current file (0 for an empty app).
    pub fn current_total_rows(&self) -> usize {
        self.current_file().map_or(0, FileEntry::total_rows)
    }

    // Scroll clamping lives in the renderer ([`crate::render::max_scroll`]):
    // the maximum scroll depends on how rows soft-wrap into visual lines, which
    // is a layout concern (it needs the column width), so it cannot be computed
    // from the model's logical units alone.

    /// Move focus to `hunk_idx` in the current file and scroll it to the top of
    /// the viewport. Out-of-range indices are clamped to the last hunk.
    pub fn goto_hunk(&mut self, hunk_idx: usize) {
        let Some(file) = self.files.get(self.cur_file) else {
            return;
        };
        if file.hunks.is_empty() {
            return;
        }
        let idx = hunk_idx.min(file.hunks.len() - 1);
        let offset = file.hunk_scroll_offset(self.view, idx);
        self.cur_hunk = idx;
        self.scroll = offset;
    }

    /// Move focus to `file_idx`, resetting to its first hunk and top of file.
    /// Out-of-range indices are clamped to the last file.
    pub fn goto_file(&mut self, file_idx: usize) {
        if self.files.is_empty() {
            return;
        }
        self.cur_file = file_idx.min(self.files.len() - 1);
        self.cur_hunk = 0;
        self.scroll = 0;
    }

    /// The next `(file_idx, hunk_idx)` with a pending verdict, searching from
    /// just after the current hunk forward through the current file, then
    /// through later files. `None` when nothing is left pending. Does not wrap.
    pub fn next_pending(&self) -> Option<(usize, usize)> {
        // Remainder of the current file, after the current hunk.
        if let Some(file) = self.files.get(self.cur_file) {
            for (h, hunk) in file.hunks.iter().enumerate().skip(self.cur_hunk + 1) {
                if hunk.verdict.is_pending() {
                    return Some((self.cur_file, h));
                }
            }
        }
        // Later files, from their first hunk.
        for (f, file) in self.files.iter().enumerate().skip(self.cur_file + 1) {
            for (h, hunk) in file.hunks.iter().enumerate() {
                if hunk.verdict.is_pending() {
                    return Some((f, h));
                }
            }
        }
        None
    }

    /// Advance to the next pending hunk (pseudocode `advance_hunk`). If none
    /// remain, park on the current position rather than auto-quitting.
    pub fn advance(&mut self) {
        if let Some((f, h)) = self.next_pending() {
            if f != self.cur_file {
                self.goto_file(f);
            }
            self.goto_hunk(h);
        }
    }

    /// Tally verdicts across every hunk, for the quit check and exit summary.
    pub fn verdict_counts(&self) -> VerdictCounts {
        let mut c = VerdictCounts::default();
        for file in &self.files {
            for hunk in &file.hunks {
                match hunk.verdict {
                    Verdict::Pending => c.pending += 1,
                    Verdict::Staged => c.staged += 1,
                    Verdict::Skipped => c.skipped += 1,
                    Verdict::Discarded => c.discarded += 1,
                    Verdict::Resolved => c.resolved += 1,
                }
            }
        }
        c
    }

    /// Whether every hunk in scope has been decided — nothing pending, and at
    /// least one hunk existed to review. Drives the auto-finish and success
    /// summary when the user reviews everything (an empty/hunkless tree is not
    /// "reviewed", so it does not finish on its own).
    pub fn all_reviewed(&self) -> bool {
        let c = self.verdict_counts();
        let total = c.pending + c.staged + c.skipped + c.discarded + c.resolved;
        total > 0 && c.pending == 0
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn sample_file() -> FileEntry {
        let h0 = Hunk::new(
            1,
            1,
            vec![
                DiffRow::context(1, 1, "fn main() {"),
                DiffRow::removed(2, "    old();"),
                DiffRow::added(2, "    new();"),
            ],
            "@@ -1,2 +1,2 @@",
        );
        let h1 = Hunk::new(
            10,
            10,
            vec![DiffRow::added(11, "    extra();")],
            "@@ -10 +10,1 @@",
        );
        FileEntry::new("src/main.rs", FileStatus::Modified, vec![h0, h1])
    }

    #[test]
    fn verdict_pending_predicate() {
        assert!(Verdict::Pending.is_pending());
        assert!(!Verdict::Staged.is_pending());
        assert!(!Verdict::Skipped.is_pending());
        assert!(!Verdict::Discarded.is_pending());
    }

    #[test]
    fn span_geometry() {
        let s = Span::new(2, 5);
        assert_eq!(s.len(), 3);
        assert!(!s.is_empty());
        let empty = Span::new(4, 4);
        assert!(empty.is_empty());
        assert_eq!(empty.len(), 0);
        // Inverted span is treated as empty, not a panic.
        let inverted = Span::new(5, 2);
        assert!(inverted.is_empty());
        assert_eq!(inverted.len(), 0);
    }

    #[test]
    fn diffrow_constructors_set_sides() {
        let ctx = DiffRow::context(3, 4, "same");
        assert_eq!(ctx.kind, RowKind::Context);
        assert_eq!(ctx.old_lineno, Some(3));
        assert_eq!(ctx.new_lineno, Some(4));
        assert_eq!(ctx.old_text.as_deref(), Some("same"));
        assert_eq!(ctx.new_text.as_deref(), Some("same"));
        assert!(ctx.old_spans.is_empty() && ctx.new_spans.is_empty());

        let rem = DiffRow::removed(7, "gone");
        assert_eq!(rem.kind, RowKind::Removed);
        assert_eq!(rem.old_lineno, Some(7));
        assert_eq!(rem.new_lineno, None);
        assert_eq!(rem.old_text.as_deref(), Some("gone"));
        assert_eq!(rem.new_text, None);

        let add = DiffRow::added(9, "fresh");
        assert_eq!(add.kind, RowKind::Added);
        assert_eq!(add.old_lineno, None);
        assert_eq!(add.new_lineno, Some(9));
        assert_eq!(add.old_text, None);
        assert_eq!(add.new_text.as_deref(), Some("fresh"));

        let m = DiffRow::modified(
            2,
            2,
            "a x b",
            "a y b",
            vec![Span::new(2, 3)],
            vec![Span::new(2, 3)],
        );
        assert_eq!(m.kind, RowKind::Modified);
        assert_eq!(m.old_text.as_deref(), Some("a x b"));
        assert_eq!(m.new_text.as_deref(), Some("a y b"));
        assert_eq!(m.old_spans, vec![Span::new(2, 3)]);
        assert_eq!(m.new_spans, vec![Span::new(2, 3)]);
    }

    #[test]
    fn hunk_starts_pending() {
        let h = Hunk::new(1, 1, vec![], "patch");
        assert_eq!(h.verdict, Verdict::Pending);
        assert_eq!(h.old_start, 1);
        assert_eq!(h.new_start, 1);
        assert_eq!(h.raw_patch, "patch");
    }

    #[test]
    fn flattened_rows_tag_hunk_index_and_offsets() {
        let f = sample_file();
        let flat = f.flattened_rows();
        assert_eq!(flat.len(), 4);
        assert_eq!(flat[0].hunk_idx, 0);
        assert_eq!(flat[2].hunk_idx, 0);
        assert_eq!(flat[3].hunk_idx, 1);
        assert_eq!(flat[3].row.new_text.as_deref(), Some("    extra();"));

        assert_eq!(f.total_rows(), 4);
        assert_eq!(f.hunk_row_offset(0), 0);
        assert_eq!(f.hunk_row_offset(1), 3);
        // Out-of-range hunk index sums all rows.
        assert_eq!(f.hunk_row_offset(99), 4);
    }

    #[test]
    fn inline_subs_count_modified_rows_twice() {
        assert_eq!(DiffRow::context(1, 1, "x").inline_subs(), 1);
        assert_eq!(DiffRow::added(1, "x").inline_subs(), 1);
        assert_eq!(DiffRow::removed(1, "x").inline_subs(), 1);
        assert_eq!(
            DiffRow::modified(1, 1, "a", "b", vec![], vec![]).inline_subs(),
            2
        );
    }

    #[test]
    fn scroll_units_and_offsets_differ_between_views() {
        // h0: a context row + a modified row (two inline sub-lines); h1: an add.
        let h0 = Hunk::new(
            1,
            1,
            vec![
                DiffRow::context(1, 1, "ctx"),
                DiffRow::modified(2, 2, "old", "new", vec![], vec![]),
            ],
            "p0",
        );
        let h1 = Hunk::new(10, 10, vec![DiffRow::added(11, "extra")], "p1");
        let file = FileEntry::new("m.rs", FileStatus::Modified, vec![h0, h1]);

        // Split counts rows; inline counts the modified row as two sub-lines.
        assert_eq!(file.scroll_units(ViewMode::Split), 3);
        assert_eq!(file.scroll_units(ViewMode::Inline), 4);

        // Hunk 1 begins after h0: 2 rows (split) but 3 sub-lines (inline).
        assert_eq!(file.hunk_scroll_offset(ViewMode::Split, 1), 2);
        assert_eq!(file.hunk_scroll_offset(ViewMode::Inline, 1), 3);
        // Offset 0 is the top in either view.
        assert_eq!(file.hunk_scroll_offset(ViewMode::Inline, 0), 0);
    }

    #[test]
    fn scroll_accounting_is_view_aware_on_the_app() {
        let h0 = Hunk::new(
            1,
            1,
            vec![DiffRow::modified(1, 1, "old", "new", vec![], vec![])],
            "p0",
        );
        let h1 = Hunk::new(5, 5, vec![DiffRow::added(5, "extra")], "p1");
        let mut app = App::new(vec![FileEntry::new(
            "m.rs",
            FileStatus::Modified,
            vec![h0, h1],
        )]);

        // Split: 2 rows total; inline: 3 sub-lines total (the modified row → 2).
        let file = app.current_file().unwrap();
        assert_eq!(file.scroll_units(ViewMode::Split), 2);
        assert_eq!(file.scroll_units(ViewMode::Inline), 3);

        // goto_hunk in inline lands on the hunk's sub-line offset (modified = 2).
        app.view = ViewMode::Inline;
        app.goto_hunk(1);
        assert_eq!(app.scroll, 2);
    }

    #[test]
    fn app_accessors_on_populated_state() {
        let app = App::new(vec![sample_file()]);
        assert_eq!(app.cur_file, 0);
        assert_eq!(app.cur_hunk, 0);
        assert_eq!(app.scroll, 0);
        assert_eq!(app.mode, Mode::Review);
        assert!(app.current_file().is_some());
        assert_eq!(app.current_hunk().unwrap().old_start, 1);
        assert_eq!(app.current_total_rows(), 4);
    }

    #[test]
    fn app_accessors_on_empty_state_are_inert() {
        let mut app = App::new(vec![]);
        assert!(app.current_file().is_none());
        assert!(app.current_hunk().is_none());
        assert!(app.current_hunk_mut().is_none());
        assert_eq!(app.current_total_rows(), 0);
        // Navigation on empty state is a no-op, not a panic.
        app.goto_file(3);
        app.goto_hunk(3);
        app.advance();
        assert!(app.next_pending().is_none());
    }

    #[test]
    fn current_hunk_mut_edits_in_place() {
        let mut app = App::new(vec![sample_file()]);
        app.current_hunk_mut().unwrap().verdict = Verdict::Staged;
        assert_eq!(app.current_hunk().unwrap().verdict, Verdict::Staged);
    }

    #[test]
    fn goto_hunk_scrolls_into_view_and_clamps() {
        let mut app = App::new(vec![sample_file()]);
        app.goto_hunk(1);
        assert_eq!(app.cur_hunk, 1);
        assert_eq!(app.scroll, 3); // offset of hunk 1
                                   // Out-of-range clamps to last hunk.
        app.goto_hunk(99);
        assert_eq!(app.cur_hunk, 1);

        // A file with no hunks: goto_hunk is a no-op.
        let mut empty_hunks = App::new(vec![FileEntry::new(
            "empty.txt",
            FileStatus::Untracked,
            vec![],
        )]);
        empty_hunks.goto_hunk(0);
        assert_eq!(empty_hunks.cur_hunk, 0);
        assert_eq!(empty_hunks.scroll, 0);
    }

    #[test]
    fn goto_file_resets_position_and_clamps() {
        let mut app = App::new(vec![sample_file(), sample_file()]);
        app.cur_hunk = 1;
        app.scroll = 3;
        app.goto_file(1);
        assert_eq!(app.cur_file, 1);
        assert_eq!(app.cur_hunk, 0);
        assert_eq!(app.scroll, 0);
        // Out-of-range clamps to last file.
        app.goto_file(99);
        assert_eq!(app.cur_file, 1);
    }

    #[test]
    fn next_pending_walks_within_then_across_files() {
        let mut app = App::new(vec![sample_file(), sample_file()]);
        // From file 0 hunk 0, next pending is file 0 hunk 1.
        assert_eq!(app.next_pending(), Some((0, 1)));
        // Decide both hunks of file 0; next pending crosses to file 1.
        app.files[0].hunks[0].verdict = Verdict::Staged;
        app.files[0].hunks[1].verdict = Verdict::Skipped;
        assert_eq!(app.next_pending(), Some((1, 0)));
        // Decide everything: no pending left.
        app.files[1].hunks[0].verdict = Verdict::Staged;
        app.files[1].hunks[1].verdict = Verdict::Discarded;
        assert_eq!(app.next_pending(), None);
    }

    #[test]
    fn advance_moves_across_files_then_parks() {
        let mut app = App::new(vec![sample_file(), sample_file()]);
        // Decide both hunks in file 0 so advancing must cross files.
        app.files[0].hunks[0].verdict = Verdict::Staged;
        app.files[0].hunks[1].verdict = Verdict::Staged;
        app.advance();
        assert_eq!(app.cur_file, 1);
        assert_eq!(app.cur_hunk, 0);

        // Advancing within a file moves to the next pending hunk.
        let mut app2 = App::new(vec![sample_file()]);
        app2.advance();
        assert_eq!(app2.cur_hunk, 1);
        assert_eq!(app2.scroll, 3);

        // With nothing pending, advance parks (no movement).
        app2.files[0].hunks[0].verdict = Verdict::Staged;
        app2.files[0].hunks[1].verdict = Verdict::Staged;
        let before = (app2.cur_file, app2.cur_hunk);
        app2.advance();
        assert_eq!((app2.cur_file, app2.cur_hunk), before);
    }

    #[test]
    fn verdict_counts_tally_every_class() {
        let mut app = App::new(vec![sample_file(), sample_file()]);
        app.files[0].hunks[0].verdict = Verdict::Staged;
        app.files[0].hunks[1].verdict = Verdict::Skipped;
        app.files[1].hunks[0].verdict = Verdict::Discarded;
        // file[1].hunks[1] stays Pending.
        let c = app.verdict_counts();
        assert_eq!(
            c,
            VerdictCounts {
                pending: 1,
                staged: 1,
                skipped: 1,
                discarded: 1,
                resolved: 0
            }
        );
    }

    #[test]
    fn all_reviewed_only_when_every_hunk_decided() {
        // Nothing to review never counts as a finished review.
        assert!(!App::new(vec![]).all_reviewed());
        assert!(
            !App::new(vec![FileEntry::new("b.bin", FileStatus::Modified, vec![])]).all_reviewed(),
            "a hunkless (e.g. binary) file is not, by itself, a finished review"
        );

        let mut app = App::new(vec![sample_file()]); // two pending hunks
        assert!(!app.all_reviewed());
        app.files[0].hunks[0].verdict = Verdict::Staged;
        assert!(!app.all_reviewed(), "one hunk still pending");
        app.files[0].hunks[1].verdict = Verdict::Skipped;
        assert!(app.all_reviewed(), "every hunk decided");
    }

    #[test]
    fn view_pref_resolves_cycles_and_labels() {
        // Auto adapts to width (split when wide, inline when narrow); the others
        // pin a layout regardless of width.
        assert_eq!(ViewPref::Auto.resolve(SPLIT_MIN_WIDTH), ViewMode::Split);
        assert_eq!(
            ViewPref::Auto.resolve(SPLIT_MIN_WIDTH - 1),
            ViewMode::Inline
        );
        assert_eq!(ViewPref::Split.resolve(1), ViewMode::Split);
        assert_eq!(ViewPref::Inline.resolve(9999), ViewMode::Inline);
        // The `t` cycle: Auto → Split → Inline → Auto.
        assert_eq!(ViewPref::Auto.cycle(), ViewPref::Split);
        assert_eq!(ViewPref::Split.cycle(), ViewPref::Inline);
        assert_eq!(ViewPref::Inline.cycle(), ViewPref::Auto);
        // Labels.
        assert_eq!(ViewPref::Auto.label(), "auto");
        assert_eq!(ViewPref::Split.label(), "split");
        assert_eq!(ViewPref::Inline.label(), "inline");
        assert_eq!(ViewMode::Split.label(), "split");
        assert_eq!(ViewMode::Inline.label(), "inline");
        assert_ne!(ViewMode::Split, ViewMode::Inline);
        assert!(!format!("{:?}", ViewPref::Auto).is_empty());
    }

    #[test]
    fn cycle_view_and_resolve_view_track_width() {
        let mut app = App::new(vec![sample_file()]); // default pref Auto
        assert_eq!(app.view_pref, ViewPref::Auto);
        // Auto resolves to split on a wide body, inline on a narrow one.
        app.resolve_view(140);
        assert_eq!(app.view, ViewMode::Split);
        app.resolve_view(80);
        assert_eq!(app.view, ViewMode::Inline);
        // `t` cycles the preference and re-resolves immediately for the width.
        app.cycle_view(80); // Auto → Split (pinned, ignores width)
        assert_eq!(app.view_pref, ViewPref::Split);
        assert_eq!(app.view, ViewMode::Split);
        app.cycle_view(80); // Split → Inline
        assert_eq!(app.view_pref, ViewPref::Inline);
        assert_eq!(app.view, ViewMode::Inline);
        app.cycle_view(140); // Inline → Auto, re-resolves to split at 140
        assert_eq!(app.view_pref, ViewPref::Auto);
        assert_eq!(app.view, ViewMode::Split);
    }

    #[test]
    fn apply_config_sets_pref_theme_and_palette() {
        use crate::config::Config;
        use crate::theme::{Palette, Theme};

        let mut app = App::new(vec![sample_file()]);
        // Defaults before any config is applied.
        assert_eq!(app.view_pref, ViewPref::Auto);
        assert_eq!(app.theme, Theme::Default);
        assert_eq!(app.palette, Palette::default());

        app.apply_config(&Config {
            theme: Theme::Noir,
            view: ViewPref::Inline,
            decisions: "docs/log.json".into(),
            ..Config::default()
        });
        assert_eq!(app.view_pref, ViewPref::Inline);
        assert_eq!(app.theme, Theme::Noir);
        assert_eq!(app.palette, Palette::noir());
        assert_eq!(app.decisions_path, Path::new("docs/log.json"));
        // It outlives a refresh.
        app.reload(vec![sample_file()]);
        assert_eq!(app.decisions_path, Path::new("docs/log.json"));

        // A Powerline font changes the bookmark and nothing else.
        app.apply_config(&Config {
            powerline: true,
            ..Config::default()
        });
        assert_eq!(app.palette.bookmark_tip, theme::POWERLINE_TIP);
        app.palette.bookmark_tip = theme::TIP;
        assert_eq!(app.palette, Palette::default());

        // An all-defaults config restores the default pref, theme, and palette.
        app.apply_config(&Config::default());
        assert_eq!(app.view_pref, ViewPref::Auto);
        assert_eq!(app.theme, Theme::Default);
        assert_eq!(app.palette, Palette::default());
    }

    #[test]
    fn derived_traits_are_exercised() {
        // Debug + Clone + PartialEq across the public types (keeps the derives
        // from showing as uncovered and guards their behavior).
        let f = sample_file();
        let f2 = f.clone();
        assert_eq!(f, f2);
        assert_ne!(f.status, FileStatus::Deleted);
        assert_ne!(f.hunks[0], f.hunks[1]);
        assert_ne!(f.hunks[0].rows[0], f.hunks[0].rows[1]);

        let app = App::new(vec![f]);
        let app2 = app.clone();
        assert_eq!(app, app2);
        assert_ne!(app.mode, Mode::Help);
        assert_ne!(
            Mode::Confirm(PendingAction::DiscardHunk),
            Mode::Confirm(PendingAction::DiscardFile)
        );
        assert_ne!(
            PendingAction::QuitWithPending(1),
            PendingAction::QuitWithPending(2)
        );
        assert_ne!(UndoEffect::Unstage, UndoEffect::ResetVerdictOnly);

        // Debug formatting touches every Debug impl.
        for s in [
            format!("{:?}", FileStatus::Untracked),
            format!("{:?}", Verdict::Pending),
            format!("{:?}", RowKind::Modified),
            format!("{:?}", Span::new(0, 1)),
            format!("{:?}", PendingAction::QuitWithPending(3)),
            format!("{:?}", Mode::Review),
            format!("{:?}", VerdictCounts::default()),
            format!("{:?}", UndoEffect::Unstage),
            format!(
                "{:?}",
                UndoEntry {
                    file_idx: 0,
                    hunk_idx: 0,
                    prev_verdict: Verdict::Pending,
                    effect: UndoEffect::ResetVerdictOnly,
                }
            ),
            format!("{:?}", app.current_hunk().unwrap()),
            format!("{:?}", app.flattened_first_flatrow()),
            format!("{:?}", app),
        ] {
            assert!(!s.is_empty());
        }
    }

    impl App {
        // Test-only helper to surface a FlatRow for Debug coverage.
        fn flattened_first_flatrow(&self) -> Option<FlatRow<'_>> {
            self.current_file()?.flattened_rows().into_iter().next()
        }
    }

    #[test]
    fn row_scroll_offset_follows_the_order_of_each_view() {
        let rows = vec![
            DiffRow::context(1, 1, "c"),
            DiffRow::modified(2, 2, "a", "b", vec![], vec![]),
            DiffRow::removed(3, "r"),
            DiffRow::added(3, "n"),
            DiffRow::context(4, 4, "c"),
        ];
        let one = Hunk::new(1, 1, vec![DiffRow::context(1, 1, "c")], "");
        let file = FileEntry::new(
            "f",
            FileStatus::Modified,
            vec![one, Hunk::new(1, 1, rows, "")],
        );
        let offsets = |view| [0, 1, 3, 4].map(|row| file.row_scroll_offset(view, 1, row));
        assert_eq!(offsets(ViewMode::Split), [1, 2, 4, 5]);
        // Inline: c, -a, -r, +b, +n, c, after the first hunk's one line.
        assert_eq!(offsets(ViewMode::Inline), [1, 4, 5, 6]);
    }

    #[test]
    fn our_side_of_a_conflict_is_located_by_its_line() {
        let rows = vec![DiffRow::removed(5, "ours"), DiffRow::added(7, "theirs")];
        let mut file = FileEntry::new("f", FileStatus::Conflicted, vec![Hunk::new(4, 4, rows, "")]);
        assert_eq!(file.locate(5..=5), [(0, 0)]);
        assert_eq!(file.locate(6..=9), [(0, 1)]);
        // Elsewhere the old side is not in the working tree at all.
        file.status = FileStatus::Modified;
        assert!(file.locate(5..=5).is_empty());
    }

    #[test]
    fn margins_show_ranges_and_the_most_serious_class() {
        use crate::decisions::Id;
        let rows = vec![
            DiffRow::context(1, 1, "a"),
            DiffRow::added(2, "b"),
            DiffRow::removed(2, "gone"),
            DiffRow::added(3, "c"),
            DiffRow::added(4, "d"),
            DiffRow::added(5, "e"),
            DiffRow::removed(3, "gone"),
            DiffRow::added(6, "f"),
        ];
        let hunk = Hunk::new(1, 1, rows, "");
        let mut app = App::new(vec![FileEntry::new(
            "f",
            FileStatus::Modified,
            vec![hunk.clone()],
        )]);
        assert_eq!(app.margins(&hunk)[0], (Margin::Absent, Margin::Absent));

        let decision = |class, places: &[(u32, u32)]| Decision {
            id: Id::Number(1),
            title: String::new(),
            class,
            problem: String::new(),
            reasoning: String::new(),
            reviewed: false,
            places: places
                .iter()
                .map(|&(line, lines)| Place {
                    file: "f".to_string(),
                    line,
                    text: String::new(),
                    lines,
                    found: Some(line),
                    hunks: Vec::new(),
                })
                .collect(),
        };
        app.set_decisions(Log {
            decisions: vec![
                decision(Class::Answer, &[(4, 1)]),
                decision(Class::Repair, &[(2, 4)]),
                decision(Class::Repair, &[(3, 1)]),
                decision(Class::Undo, &[(5, 1)]),
            ],
            notice: None,
        });
        let (repair, answer) = (Class::Repair, Class::Answer);
        let margins: Vec<Margin> = app.margins(&hunk).iter().map(|m| m.0).collect();
        let expected = [
            Margin::Blank,
            Margin::Bookmark(repair),
            // A removed line inside the range does not break it.
            Margin::Run(repair),
            // Another of the same class starts here.
            Margin::Bookmark(repair),
            // A more serious one interrupts.
            Margin::Bookmark(answer),
            // The undo that starts here ranks below the repair still going on.
            Margin::Run(repair),
            // Past the end of the range.
            Margin::Blank,
            Margin::Blank,
        ];
        assert_eq!(margins, expected);
    }
}
