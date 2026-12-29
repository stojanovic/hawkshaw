//! The virtualized diff body (pseudocode §4).
//!
//! The invariant that makes the 10k-line target cheap: only enough rows to fill
//! the viewport are ever turned into styled output. With soft-wrapping, "enough
//! rows" means accumulating wrapped lines until `height` is reached, so a 10k
//! row file costs the same as a screenful.

use ratatui::layout::Rect;
use ratatui::text::Line;
use ratatui::widgets::Paragraph;
use ratatui::Frame;

use super::cell::{MARGIN_WIDTH, MIN_GUTTER};
use super::highlight::Highlighter;
use super::{comments, inline, side};
use crate::model::{App, DiffRow, FileEntry, FlatRow, RowKind, ViewMode};

/// Draw the body region: the visible window of the current file's rows, laid
/// out side by side with syntax highlighting.
pub fn draw_body(frame: &mut Frame, area: Rect, app: &App, highlighter: &Highlighter) {
    let lines = visible_lines(app, area.width as usize, area.height as usize, highlighter);
    frame.render_widget(Paragraph::new(lines), area);
}

/// Build styled lines for just enough rows to fill a `height`-row viewport,
/// starting at the clamped scroll position. Rows are walked lazily hunk by hunk —
/// no full per-file row list is materialized, so cost is O(viewport + hunks
/// skipped + the size of any change run on screen), not O(file rows). Only the
/// block-comment scan looks at every row, and only of the hunks on screen.
///
/// Scroll is measured in the active view's units (visual rows for split, inline
/// sub-lines for inline — a modified row is two), so the inline view's regrouped
/// content stays fully reachable.
fn visible_lines(
    app: &App,
    width: usize,
    height: usize,
    highlighter: &Highlighter,
) -> Vec<Line<'static>> {
    let Some(file) = app.current_file() else {
        return Vec::new();
    };
    let total = file.scroll_units(app.view);
    if height == 0 || total == 0 {
        return Vec::new();
    }
    // Syntax token: the extension, or the bare file name for extension-less
    // files (syntect matches e.g. "Makefile" by name).
    let ext = file
        .path
        .extension()
        .and_then(|e| e.to_str())
        .or_else(|| file.path.file_name().and_then(|n| n.to_str()))
        .unwrap_or("");
    let gutter_w = gutter_width(file);
    let col_width = col_width_for(app, file, width);
    let scroll = app.scroll.min(max_scroll(app, width, height));

    let mut lines = Vec::new();
    // Running scroll-unit index (visual rows for split, inline sub-lines for
    // inline), kept in step with `scroll_units` so the window math lines up.
    let mut unit = 0;
    'outer: for (hunk_idx, hunk) in file.hunks.iter().enumerate() {
        let hunk_units = match app.view {
            ViewMode::Split => hunk.rows.len(),
            ViewMode::Inline => hunk.rows.iter().map(DiffRow::inline_subs).sum(),
        };
        // Skip whole hunks that lie entirely above the window.
        if unit + hunk_units <= scroll {
            unit += hunk_units;
            continue;
        }
        if lines.len() >= height {
            break;
        }
        let on_cursor = hunk_idx == app.cur_hunk;
        // A comment may open far above the window, so the hunk is tracked from
        // its first row: cheap substring searches, not a syntax parse.
        let rows: Vec<FlatRow<'_>> = hunk
            .rows
            .iter()
            .zip(comments::track(highlighter, ext, hunk))
            .zip(app.margins(hunk))
            .map(|((row, in_comment), (margin, margin_above))| FlatRow {
                hunk_idx,
                row,
                in_comment,
                margin,
                margin_above,
            })
            .collect();
        match app.view {
            ViewMode::Split => {
                for fr in &rows {
                    if unit >= scroll {
                        if lines.len() >= height {
                            break 'outer;
                        }
                        lines.extend(side::row_lines(
                            fr,
                            col_width,
                            on_cursor,
                            highlighter,
                            ext,
                            gutter_w,
                            &app.palette,
                        ));
                    }
                    unit += 1;
                }
            }
            // Inline regroups each run of changed rows (every removal, then every
            // addition); context rows pass through one at a time, keeping the walk
            // lazy across the long context blocks of a big file.
            ViewMode::Inline => {
                let mut i = 0;
                while i < rows.len() {
                    let fr = &rows[i];
                    if fr.row.kind == RowKind::Context {
                        if unit >= scroll {
                            if lines.len() >= height {
                                break 'outer;
                            }
                            lines.extend(inline::row_lines(
                                fr,
                                col_width,
                                on_cursor,
                                highlighter,
                                ext,
                                gutter_w,
                                &app.palette,
                            ));
                        }
                        unit += 1;
                        i += 1;
                    } else {
                        let mut j = i;
                        while j < rows.len() && rows[j].row.kind != RowKind::Context {
                            j += 1;
                        }
                        let run = &rows[i..j];
                        let run_units: usize = run.iter().map(|fr| fr.row.inline_subs()).sum();
                        if unit + run_units > scroll {
                            if lines.len() >= height {
                                break 'outer;
                            }
                            let window = inline::RunWindow {
                                skip: scroll.saturating_sub(unit),
                                budget: height - lines.len(),
                            };
                            lines.extend(inline::run_lines(
                                run,
                                col_width,
                                on_cursor,
                                highlighter,
                                ext,
                                gutter_w,
                                window,
                                &app.palette,
                            ));
                        }
                        unit += run_units;
                        i = j;
                    }
                }
            }
        }
    }
    // A row near the bottom may have wrapped past the edge; clip to the window.
    lines.truncate(height);
    lines
}

/// Digits needed for the file's largest line number (min [`MIN_GUTTER`]), so
/// the gutter never overflows for files with >=10000 lines.
fn gutter_width(file: &FileEntry) -> usize {
    let max_lineno = file
        .hunks
        .iter()
        .map(|h| h.old_start.max(h.new_start) + h.rows.len() as u32)
        .max()
        .unwrap_or(1);
    max_lineno.to_string().len().max(MIN_GUTTER)
}

/// Visual lines one soft-wrapped string occupies in a `width`-wide column. An
/// empty string still takes one line (the blank cell), matching [`cell`].
fn wrapped(text: &str, width: usize) -> usize {
    let n = text.chars().count();
    if n == 0 {
        1
    } else {
        n.div_ceil(width.max(1))
    }
}

/// The wrapped visual height of every scroll unit in the current file, in the
/// order the body emits them: one entry per row (split, the taller of the two
/// columns) or per rendered sub-line (inline, in the grouped removals-then-
/// additions order [`super::inline`] uses). The length equals
/// [`FileEntry::scroll_units`], so positions line up with `app.scroll`.
fn unit_heights(file: &FileEntry, view: ViewMode, col_width: usize) -> Vec<usize> {
    let text_h = |t: &Option<String>| wrapped(t.as_deref().unwrap_or(""), col_width);
    let mut heights = Vec::new();
    for hunk in &file.hunks {
        match view {
            ViewMode::Split => {
                for row in &hunk.rows {
                    heights.push(text_h(&row.old_text).max(text_h(&row.new_text)));
                }
            }
            // Mirror the inline body's walk: context rows pass through one at a
            // time; a run of changed rows emits every removal, then every addition.
            ViewMode::Inline => {
                let rows = &hunk.rows;
                let mut i = 0;
                while i < rows.len() {
                    if rows[i].kind == RowKind::Context {
                        heights.push(text_h(&rows[i].old_text));
                        i += 1;
                    } else {
                        let mut j = i;
                        while j < rows.len() && rows[j].kind != RowKind::Context {
                            j += 1;
                        }
                        let run = &rows[i..j];
                        for row in run {
                            if matches!(row.kind, RowKind::Removed | RowKind::Modified) {
                                heights.push(text_h(&row.old_text));
                            }
                        }
                        for row in run {
                            if matches!(row.kind, RowKind::Added | RowKind::Modified) {
                                heights.push(text_h(&row.new_text));
                            }
                        }
                        i = j;
                    }
                }
            }
        }
    }
    heights
}

/// The text-column width for the active view at terminal width `width`. Split
/// shares the width between two columns; inline gives it all to one.
fn col_width_for(app: &App, file: &FileEntry, width: usize) -> usize {
    let gutter_w = gutter_width(file);
    let margin = if app.decisions.is_empty() {
        0
    } else {
        MARGIN_WIDTH
    };
    let width = width.saturating_sub(margin);
    match app.view {
        ViewMode::Split => side::column_width(width, gutter_w),
        ViewMode::Inline => inline::text_width(width, gutter_w),
    }
}

/// The largest scroll offset (in the active view's units) that still shows the
/// file's last visual line. Scroll is counted in logical units but the body
/// renders soft-wrapped visual lines, so the naive `units - height` bound leaves
/// wrapped bottom rows unreachable (acutely in the narrow split columns). This
/// walks the wrapped heights of the tail until the viewport is full and caps the
/// scroll there, so the last line is always reachable. Work is bounded by the
/// viewport: the walk stops once `height` visual lines are accounted for.
pub fn max_scroll(app: &App, width: usize, height: usize) -> usize {
    let Some(file) = app.current_file() else {
        return 0;
    };
    let heights = unit_heights(file, app.view, col_width_for(app, file, width));
    // Include tail units until one more would overflow the viewport; the last
    // unit is always included so something stays on screen even if it is taller
    // than the viewport on its own.
    let mut acc = 0;
    let mut fitted = 0;
    for &h in heights.iter().rev() {
        if fitted > 0 && acc + h > height {
            break;
        }
        acc += h;
        fitted += 1;
    }
    heights.len() - fitted
}

/// The scroll offset `lines` visual lines below `from` (soft-wrap aware), for
/// page / half-page scrolling. Advancing by logical units instead would overshoot
/// when rows wrap into several visual lines each — acute in a narrow (e.g.
/// tmux-split) pane — so a "page" stays a screenful of *visual* lines. Not capped
/// to the bottom; the caller clamps with [`max_scroll`]. Work is bounded by
/// `lines` (it stops once that many visual lines are covered).
pub fn scroll_down(app: &App, width: usize, from: usize, lines: usize) -> usize {
    let Some(file) = app.current_file() else {
        return from;
    };
    let heights = unit_heights(file, app.view, col_width_for(app, file, width));
    let mut u = from.min(heights.len());
    let mut acc = 0;
    while u < heights.len() && acc < lines {
        acc += heights[u];
        u += 1;
    }
    u
}

/// The scroll offset `lines` visual lines above `from` (soft-wrap aware) — the
/// counterpart of [`scroll_down`]. Saturates at the top.
pub fn scroll_up(app: &App, width: usize, from: usize, lines: usize) -> usize {
    let Some(file) = app.current_file() else {
        return from;
    };
    let heights = unit_heights(file, app.view, col_width_for(app, file, width));
    let mut u = from.min(heights.len());
    let mut acc = 0;
    while u > 0 && acc < lines {
        u -= 1;
        acc += heights[u];
    }
    u
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::model::{DiffRow, FileEntry, FileStatus, Hunk, ViewMode};

    fn file_with(rows: Vec<DiffRow>) -> App {
        let hunk = Hunk::new(1, 1, rows, "patch");
        App::new(vec![FileEntry::new(
            "f.rs",
            FileStatus::Modified,
            vec![hunk],
        )])
    }

    fn line_text(line: &Line) -> String {
        line.spans.iter().map(|s| s.content.as_ref()).collect()
    }

    fn lines(app: &App, w: usize, h: usize) -> Vec<Line<'static>> {
        visible_lines(app, w, h, &Highlighter::new())
    }

    #[test]
    fn empty_app_renders_no_lines() {
        let app = App::new(vec![]);
        assert!(lines(&app, 80, 10).is_empty());
    }

    #[test]
    fn zero_height_or_no_rows_render_no_lines() {
        let app = file_with(vec![DiffRow::context(1, 1, "x")]);
        assert!(lines(&app, 80, 0).is_empty());
        let empty = App::new(vec![FileEntry::new("e.rs", FileStatus::Untracked, vec![])]);
        assert!(lines(&empty, 80, 5).is_empty());
    }

    #[test]
    fn window_is_capped_at_height_over_a_huge_file() {
        let rows: Vec<DiffRow> = (0..10_000)
            .map(|i| DiffRow::context(i + 1, i + 1, "short"))
            .collect();
        let app = file_with(rows);
        assert_eq!(lines(&app, 120, 20).len(), 20);
    }

    #[test]
    fn wrapping_still_fills_exactly_the_viewport() {
        let rows: Vec<DiffRow> = (0..100)
            .map(|i| DiffRow::context(i + 1, i + 1, "a fairly long line of text here"))
            .collect();
        let app = file_with(rows);
        assert_eq!(lines(&app, 30, 10).len(), 10);
    }

    #[test]
    fn skips_whole_hunks_above_the_scroll_window() {
        let h0 = Hunk::new(
            1,
            1,
            (0..30)
                .map(|i| DiffRow::context(i + 1, i + 1, format!("a{i}")))
                .collect(),
            "p0",
        );
        let h1 = Hunk::new(
            40,
            40,
            (0..10)
                .map(|i| DiffRow::context(40 + i, 40 + i, format!("b{i}")))
                .collect(),
            "p1",
        );
        let mut app = App::new(vec![FileEntry::new(
            "f.rs",
            FileStatus::Modified,
            vec![h0, h1],
        )]);
        app.scroll = 35; // row 35 = hunk 1's row 5; hunk 0 is skipped whole
        let out = lines(&app, 120, 3);
        assert_eq!(out.len(), 3);
        assert!(line_text(&out[0]).contains("b5"));
    }

    #[test]
    fn scroll_moves_and_clamps_the_window() {
        let rows: Vec<DiffRow> = (0..100)
            .map(|i| DiffRow::context(i + 1, i + 1, format!("L{i}")))
            .collect();
        let mut app = file_with(rows);

        app.scroll = 0;
        assert!(line_text(&lines(&app, 120, 10)[0]).contains("L0"));
        app.scroll = 40;
        assert!(line_text(&lines(&app, 120, 10)[0]).contains("L40"));
        app.scroll = 1_000;
        let bottom = lines(&app, 120, 10);
        assert_eq!(bottom.len(), 10);
        assert!(line_text(&bottom[0]).contains("L90"));
    }

    #[test]
    fn extension_less_files_fall_back_to_the_file_name() {
        // "Makefile" has no extension; the name is used as the syntax token and
        // still renders (syntect resolves Makefile by name).
        let hunk = Hunk::new(1, 1, vec![DiffRow::context(1, 1, "all: build")], "p");
        let app = App::new(vec![FileEntry::new(
            "Makefile",
            FileStatus::Modified,
            vec![hunk],
        )]);
        let out = lines(&app, 80, 4);
        assert!(line_text(&out[0]).contains("all: build"));
    }

    #[test]
    fn inline_view_stacks_a_modified_row_into_two_lines() {
        let split = file_with(vec![DiffRow::modified(
            1,
            1,
            "old line",
            "new line",
            vec![],
            vec![],
        )]);
        // Split renders the modified row as one wide side-by-side line.
        assert_eq!(lines(&split, 120, 10).len(), 1);

        // Inline renders it as a removed line stacked above an added line.
        let mut inline = split.clone();
        inline.view = ViewMode::Inline;
        let out = lines(&inline, 120, 10);
        assert_eq!(out.len(), 2);
        assert!(line_text(&out[0]).contains("- old line"));
        assert!(line_text(&out[1]).contains("+ new line"));
    }

    #[test]
    fn inline_groups_a_run_of_modified_rows_part_by_part() {
        // Two adjacent modified rows render as both removals, then both additions
        // — not interleaved row by row.
        let rows = vec![
            DiffRow::modified(1, 1, "a old", "a new", vec![], vec![]),
            DiffRow::modified(2, 2, "b old", "b new", vec![], vec![]),
        ];
        let mut app = file_with(rows);
        app.view = ViewMode::Inline;
        let t: Vec<String> = lines(&app, 120, 10).iter().map(line_text).collect();
        assert_eq!(t.len(), 4);
        assert!(t[0].contains("- a old"));
        assert!(t[1].contains("- b old"));
        assert!(t[2].contains("+ a new"));
        assert!(t[3].contains("+ b new"));
    }

    #[test]
    fn inline_walks_context_lazily_then_groups_the_change() {
        // Context above the window is skipped one row at a time; the change run
        // is then grouped from the scrolled position.
        let mut rows: Vec<DiffRow> = (0..5)
            .map(|i| DiffRow::context(i + 1, i + 1, format!("c{i}")))
            .collect();
        rows.push(DiffRow::modified(6, 6, "old", "new", vec![], vec![]));
        let mut app = file_with(rows);
        app.view = ViewMode::Inline;
        app.scroll = 3; // skip c0..c2
        let t: Vec<String> = lines(&app, 120, 4).iter().map(line_text).collect();
        assert!(t[0].contains("c3"));
        assert!(t[1].contains("c4"));
        assert!(t[2].contains("- old"));
        assert!(t[3].contains("+ new"));
    }

    #[test]
    fn inline_skips_a_change_run_scrolled_above_the_window() {
        let rows = vec![
            DiffRow::modified(1, 1, "m old", "m new", vec![], vec![]),
            DiffRow::context(2, 2, "c0"),
            DiffRow::context(3, 3, "c1"),
            DiffRow::added(4, "a0"),
        ];
        let mut app = file_with(rows);
        app.view = ViewMode::Inline;
        app.scroll = 3; // past the modified run (2 sub-lines) and c0
        let t: Vec<String> = lines(&app, 120, 2).iter().map(line_text).collect();
        assert!(t[0].contains("c1"));
        assert!(t.iter().any(|l| l.contains("+ a0")));
        assert!(!t.iter().any(|l| l.contains("m old")));
    }

    #[test]
    fn inline_additions_are_reachable_by_scrolling_a_tall_run() {
        // A change run taller than the viewport: scrolling past the removals
        // reveals the additions — only possible because scroll counts sub-lines.
        let rows: Vec<DiffRow> = (0..10)
            .map(|i| {
                DiffRow::modified(
                    i + 1,
                    i + 1,
                    format!("o{i}"),
                    format!("n{i}"),
                    vec![],
                    vec![],
                )
            })
            .collect();
        let mut app = file_with(rows);
        app.view = ViewMode::Inline;
        // 10 modified rows → 20 sub-lines: 10 removals then 10 additions.
        app.scroll = 12; // past all removals, into the additions
        let t: Vec<String> = lines(&app, 120, 4).iter().map(line_text).collect();
        assert!(
            t.iter().all(|l| l.contains('+')),
            "only additions remain: {t:?}"
        );
        assert!(t[0].contains("+ n2"));
    }

    #[test]
    fn inline_caps_a_context_block_at_the_viewport_height() {
        let rows: Vec<DiffRow> = (0..20)
            .map(|i| DiffRow::context(i + 1, i + 1, format!("c{i}")))
            .collect();
        let mut app = file_with(rows);
        app.view = ViewMode::Inline;
        assert_eq!(lines(&app, 120, 5).len(), 5);
    }

    #[test]
    fn inline_stops_before_a_change_that_starts_below_the_viewport() {
        let rows = vec![
            DiffRow::context(1, 1, "c0"),
            DiffRow::context(2, 2, "c1"),
            DiffRow::added(3, "a0"),
        ];
        let mut app = file_with(rows);
        app.view = ViewMode::Inline;
        let t: Vec<String> = lines(&app, 120, 2).iter().map(line_text).collect();
        assert_eq!(t.len(), 2);
        assert!(t[1].contains("c1"));
    }

    #[test]
    fn inline_stops_at_height_when_a_later_run_would_overflow() {
        let h0 = Hunk::new(
            1,
            1,
            (0..8)
                .map(|i| DiffRow::added(i + 1, format!("a{i}")))
                .collect(),
            "p0",
        );
        let h1 = Hunk::new(20, 20, vec![DiffRow::added(20, "later")], "p1");
        let mut app = App::new(vec![FileEntry::new(
            "f.rs",
            FileStatus::Modified,
            vec![h0, h1],
        )]);
        app.view = ViewMode::Inline;
        assert_eq!(lines(&app, 120, 5).len(), 5);
    }

    #[test]
    fn split_max_scroll_reaches_the_wrapped_bottom() {
        // The regression this fixes: when bottom rows wrap in the narrow split
        // columns, the naive `rows - height` bound leaves the last lines
        // unreachable. The wrapping-aware max must exceed it and actually reveal
        // the final row. (Also exercises wrapped()'s empty-side branch via the
        // added/removed rows.)
        let long = "y".repeat(120);
        let rows = vec![
            DiffRow::added(1, "a"),        // new side only
            DiffRow::removed(2, "b"),      // old side only
            DiffRow::context(3, 3, &long), // wraps in the ~33-col split column
            DiffRow::context(4, 4, "LASTLINE"),
        ];
        let mut app = file_with(rows);
        let (w, h) = (80, 3);
        let naive = 4usize.saturating_sub(h);
        assert!(
            max_scroll(&app, w, h) > naive,
            "wrapping-aware max must exceed the naive bound"
        );
        // Rendering past the max (G sets usize::MAX) reveals the genuine last row.
        app.scroll = usize::MAX;
        let text: String = lines(&app, w, h)
            .iter()
            .flat_map(|l| l.spans.iter())
            .map(|s| s.content.as_ref())
            .collect();
        assert!(text.contains("LASTLINE"), "last row must be reachable");
    }

    #[test]
    fn inline_max_scroll_accounts_for_grouped_wrapped_subs() {
        // Inline counts sub-lines (grouped removals then additions); each wrapped
        // sub adds visual lines. Exercises the context arm and both grouped arms.
        let long = "z".repeat(200);
        let rows = vec![
            DiffRow::context(1, 1, "c"),
            DiffRow::modified(2, 2, &long, &long, vec![], vec![]),
            DiffRow::added(3, &long),
            DiffRow::removed(4, &long),
        ];
        let mut app = file_with(rows);
        app.view = ViewMode::Inline;
        // 5 scroll units (ctx 1 + modified 2 + added 1 + removed 1); the changed
        // subs each wrap, so the reachable max exceeds the naive `units - height`.
        let (w, h) = (80, 4);
        assert!(max_scroll(&app, w, h) > 5usize.saturating_sub(h));
    }

    #[test]
    fn paging_counts_visual_lines_not_logical_units() {
        // Each row wraps to 4 visual lines in the ~33-col split column, so a
        // "page" of N visual lines must advance ~N/4 rows — not N rows (the old
        // overshoot that made paging "weird" in a narrow tmux pane).
        let long = "y".repeat(120);
        let rows: Vec<DiffRow> = (0..20)
            .map(|i| DiffRow::context(i + 1, i + 1, &long))
            .collect();
        let app = file_with(rows);
        let w = 80;
        // 8 visual lines down from the top = 2 wrapped rows.
        assert_eq!(scroll_down(&app, w, 0, 8), 2);
        // …and 8 back up returns to the top.
        assert_eq!(scroll_up(&app, w, 2, 8), 0);
        // A partial jump (4 lines = 1 row) up from the middle.
        assert_eq!(scroll_up(&app, w, 10, 4), 9);
        // A jump past the end stops at the last unit.
        assert_eq!(scroll_down(&app, w, 18, 100), 20);
        // No current file: the position is returned unchanged.
        assert_eq!(scroll_down(&App::new(vec![]), w, 5, 8), 5);
        assert_eq!(scroll_up(&App::new(vec![]), w, 5, 8), 5);
    }

    #[test]
    fn max_scroll_is_zero_when_everything_fits_or_no_file() {
        // Content shorter than the viewport never scrolls…
        let app = file_with(vec![
            DiffRow::context(1, 1, "a"),
            DiffRow::context(2, 2, "b"),
        ]);
        assert_eq!(max_scroll(&app, 80, 10), 0);
        // …and an empty app has nothing to scroll.
        assert_eq!(max_scroll(&App::new(vec![]), 80, 10), 0);
    }

    #[test]
    fn draw_body_writes_side_by_side_into_the_buffer() {
        use ratatui::backend::TestBackend;
        use ratatui::Terminal;
        let app = file_with(vec![DiffRow::modified(
            1,
            1,
            "left old",
            "right new",
            vec![],
            vec![],
        )]);
        let hl = Highlighter::new();
        let mut term = Terminal::new(TestBackend::new(80, 4)).unwrap();
        term.draw(|f| {
            let area = f.area();
            draw_body(f, area, &app, &hl);
        })
        .unwrap();
        let text: String = term
            .backend()
            .buffer()
            .content()
            .iter()
            .map(|c| c.symbol())
            .collect();
        assert!(text.contains("left old"));
        assert!(text.contains("right new"));
    }

    #[test]
    fn block_comment_lines_are_coloured_as_comments_in_both_views() {
        // The opener is scrolled off the top; its comment still shows as one,
        // and the code after it does not.
        let rows = vec![
            DiffRow::added(1, "/**"),
            DiffRow::added(2, " * import the vendor's class"),
            DiffRow::added(3, " */"),
            DiffRow::added(4, "const x = 1;"),
        ];
        let mut app = App::new(vec![FileEntry::new(
            "f.ts",
            FileStatus::Untracked,
            vec![Hunk::new(0, 1, rows, "")],
        )]);
        app.scroll = 1;
        for view in [ViewMode::Split, ViewMode::Inline] {
            app.view = view;
            let out = lines(&app, 120, 3);
            let is_comment = |line: &Line, text: &str| {
                line.spans.iter().any(|s| {
                    s.content.contains(text) && s.style.fg == Some(app.palette.comment_on_band)
                })
            };
            assert!(is_comment(&out[0], " * import the vendor's class"));
            assert!(is_comment(&out[1], " */"));
            assert!(!is_comment(&out[2], "const"));
        }
    }
}
