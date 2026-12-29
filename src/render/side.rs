//! Side-by-side (split) row rendering: dual line-number gutters, old/new
//! columns separated by a rule, soft wrap, syntax highlighting, and intra-line
//! change emphasis (pseudocode §4).
//!
//! One [`FlatRow`] becomes one *or more* visual [`Line`]s (when a column wraps).
//! The per-column styling — syntax colour on context rows, a change tint or
//! (for the focused hunk) a colour band on changed rows — is handled by
//! [`super::cell`]; this module only lays the two columns out side by side.

use ratatui::style::Style;
use ratatui::text::{Line, Span};

use super::cell;
use super::highlight::Highlighter;
use crate::model::FlatRow;
use crate::theme::Palette;

/// Horizontal overhead for a given gutter width: cursor bar (1) + two
/// `gutter_w`-digit gutters each with a trailing space + " │ " (3).
fn overhead(gutter_w: usize) -> usize {
    1 + (gutter_w + 1) + 3 + (gutter_w + 1)
}

/// Width available to each text column, given the total width and the gutter
/// width the file needs.
pub fn column_width(total_width: usize, gutter_w: usize) -> usize {
    (total_width.saturating_sub(overhead(gutter_w)) / 2).max(1)
}

/// Render one diff row as side-by-side visual lines.
pub fn row_lines(
    fr: &FlatRow,
    col_width: usize,
    on_cursor_hunk: bool,
    highlighter: &Highlighter,
    ext: &str,
    gutter_w: usize,
    palette: &Palette,
) -> Vec<Line<'static>> {
    let row = fr.row;
    let (old_tint, new_tint) = cell::row_tints(row.kind, on_cursor_hunk, palette);
    let old_tint = old_tint.in_comment(fr.in_comment.old);
    let new_tint = new_tint.in_comment(fr.in_comment.new);

    let old_text = row.old_text.as_deref().unwrap_or("");
    let new_text = row.new_text.as_deref().unwrap_or("");
    let old_cells = cell::cell_lines(
        old_text,
        old_tint,
        &row.old_spans,
        highlighter,
        ext,
        col_width,
        palette,
    );
    let new_cells = cell::cell_lines(
        new_text,
        new_tint,
        &row.new_spans,
        highlighter,
        ext,
        col_width,
        palette,
    );

    let line_count = old_cells.len().max(new_cells.len());
    // Continuation/filler lines for the shorter column keep that side's band.
    let old_blank = cell::blank_cell(col_width, old_tint.bg, palette);
    let new_blank = cell::blank_cell(col_width, new_tint.bg, palette);
    // The focused hunk is marked by a cursor-coloured left bar across the whole
    // hunk; the red/green accent rides on the line-number gutters (and, inline,
    // the sign), not the bar. The bar's background tracks the old column so it
    // sits flush with the (banded) old line.
    let bar_bg = old_tint.bg;
    let old_gutter_style = cell::gutter_band_style(old_tint.gutter_bg, old_tint.gutter_fg, palette);
    let new_gutter_style = cell::gutter_band_style(new_tint.gutter_bg, new_tint.gutter_fg, palette);
    let mut lines = Vec::with_capacity(line_count);
    for i in 0..line_count {
        let first = i == 0;
        let cursor = if on_cursor_hunk && first { "▌" } else { " " };
        let old_gutter = if first {
            cell::gutter(row.old_lineno, gutter_w)
        } else {
            cell::blank_gutter(gutter_w)
        };
        let new_gutter = if first {
            cell::gutter(row.new_lineno, gutter_w)
        } else {
            cell::blank_gutter(gutter_w)
        };
        let mut bar_style = Style::default().fg(palette.cursor);
        if let Some(bg) = bar_bg {
            bar_style = bar_style.bg(bg);
        }

        let margin = if first {
            fr.margin
        } else {
            fr.margin.wrapped()
        };
        let mut spans = cell::margin_spans(margin, palette);
        spans.push(Span::styled(cursor.to_string(), bar_style));
        spans.push(Span::styled(old_gutter, old_gutter_style));
        spans.extend(
            old_cells
                .get(i)
                .cloned()
                .unwrap_or_else(|| old_blank.clone()),
        );
        spans.push(Span::styled(" │ ".to_string(), cell::gutter_style(palette)));
        spans.push(Span::styled(new_gutter, new_gutter_style));
        spans.extend(
            new_cells
                .get(i)
                .cloned()
                .unwrap_or_else(|| new_blank.clone()),
        );
        lines.push(Line::from(spans));
    }
    lines
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::model::{DiffRow, Hunk, Span as ModelSpan};
    use crate::render::cell::MIN_GUTTER;
    use crate::theme;
    use ratatui::style::Color;

    fn render(row: DiffRow, width: usize, cursor: bool) -> Vec<Line<'static>> {
        render_gw(row, width, cursor, MIN_GUTTER)
    }

    fn render_gw(row: DiffRow, width: usize, cursor: bool, gw: usize) -> Vec<Line<'static>> {
        let hunk = Hunk::new(1, 1, vec![row], "p");
        let fr = FlatRow {
            hunk_idx: 0,
            row: &hunk.rows[0],
            in_comment: Default::default(),
            margin: Default::default(),
            margin_above: Default::default(),
        };
        row_lines(
            &fr,
            width,
            cursor,
            &Highlighter::new(),
            "rs",
            gw,
            &Palette::default(),
        )
    }

    fn text(line: &Line) -> String {
        line.spans.iter().map(|s| s.content.as_ref()).collect()
    }

    fn has_bg(line: &Line, bg: Color) -> bool {
        line.spans.iter().any(|s| s.style.bg == Some(bg))
    }

    #[test]
    fn column_width_splits_after_overhead_and_floors_at_one() {
        assert_eq!(
            column_width(120, MIN_GUTTER),
            (120 - overhead(MIN_GUTTER)) / 2
        );
        assert_eq!(column_width(0, MIN_GUTTER), 1);
        // A wider gutter (5-digit line numbers) eats into the text columns.
        assert!(column_width(120, 6) < column_width(120, MIN_GUTTER));
    }

    #[test]
    fn gutter_widens_for_large_line_numbers_keeping_alignment() {
        // With a 6-wide gutter, line 12345 fits in its column ("12345 " = 6+1).
        let lines = render_gw(DiffRow::context(12345, 12345, "x"), 40, false, 6);
        let t = text(&lines[0]);
        assert!(t.contains(" 12345 "));
    }

    #[test]
    fn context_row_shows_both_gutters_and_text() {
        let lines = render(DiffRow::context(7, 9, "let x = 1;"), 60, false);
        assert_eq!(lines.len(), 1);
        let t = text(&lines[0]);
        assert!(t.contains("   7 "));
        assert!(t.contains("   9 "));
        assert!(t.contains("let x = 1;"));
        assert!(t.starts_with(' '));
    }

    #[test]
    fn added_row_blanks_the_old_side() {
        let lines = render(DiffRow::added(3, "fresh"), 40, false);
        let t = text(&lines[0]);
        assert!(t.contains("   3 "));
        assert!(t.contains("fresh"));
    }

    #[test]
    fn removed_row_blanks_the_new_side() {
        let lines = render(DiffRow::removed(4, "gone"), 40, false);
        let t = text(&lines[0]);
        assert!(t.contains("   4 "));
        assert!(t.contains("gone"));
    }

    #[test]
    fn modified_row_emphasises_changed_spans_on_the_focused_hunk() {
        // Span (4..5) marks the changed char on each side. On the *focused* hunk
        // that char takes the emphasis background patch: red on the old side,
        // green on the new. (Non-focused hunks carry no per-char emphasis.)
        let row = DiffRow::modified(
            2,
            2,
            "val 1 end",
            "val 2 end",
            vec![ModelSpan::new(4, 5)],
            vec![ModelSpan::new(4, 5)],
        );
        let lines = render(row, 60, true);
        let t = text(&lines[0]);
        assert!(t.contains("val 1 end"));
        assert!(t.contains("val 2 end"));
        assert!(lines[0]
            .spans
            .iter()
            .any(|s| s.style.bg == Some(theme::REMOVED_EMPHASIS)));
        assert!(lines[0]
            .spans
            .iter()
            .any(|s| s.style.bg == Some(theme::ADDED_EMPHASIS)));
    }

    #[test]
    fn off_cursor_changed_rows_only_tint_gutters() {
        // The non-focused hunk removes the full add/remove line backgrounds so
        // it recedes, leaving only line-number gutters accented.
        let lines = render(DiffRow::added(3, "fresh"), 40, false);
        assert!(!has_bg(&lines[0], theme::ADDED_BG));
        assert!(has_bg(&lines[0], theme::ADDED_GUTTER_BG));
        let lines = render(DiffRow::removed(3, "gone"), 40, false);
        assert!(!has_bg(&lines[0], theme::REMOVED_BG));
        assert!(has_bg(&lines[0], theme::REMOVED_GUTTER_BG));
    }

    #[test]
    fn focused_hunk_paints_red_and_green_bands() {
        // Added → green band on the new side; removed → red band on the old.
        assert!(has_bg(
            &render(DiffRow::added(3, "fresh"), 40, true)[0],
            theme::ADDED_BG
        ));
        assert!(has_bg(
            &render(DiffRow::removed(3, "gone"), 40, true)[0],
            theme::REMOVED_BG
        ));
        // A modified row bands both sides at once.
        let row = DiffRow::modified(2, 2, "old", "new", vec![], vec![]);
        let line = &render(row, 60, true)[0];
        assert!(has_bg(line, theme::REMOVED_BG));
        assert!(has_bg(line, theme::ADDED_BG));
    }

    #[test]
    fn focused_hunk_bands_the_gutter_with_its_own_darker_colours() {
        // Removed row on the cursor: the left bar is the cursor colour, and the
        // old gutter (the span right after the bar) sits on its own darker red
        // band with the light red number.
        let lines = render(DiffRow::removed(4, "gone"), 40, true);
        let bar = &lines[0].spans[0];
        assert_eq!(bar.content.as_ref(), "▌");
        assert_eq!(bar.style.fg, Some(theme::CURSOR));
        let old_gutter = &lines[0].spans[1];
        assert!(old_gutter.content.contains('4'));
        assert_eq!(old_gutter.style.bg, Some(theme::REMOVED_GUTTER_BG));
        assert_eq!(old_gutter.style.fg, Some(theme::REMOVED_GUTTER_FG));

        // Added row: the bar still reads as the cursor colour, and the new gutter
        // carries the darker green band with the light green number.
        let added = render(DiffRow::added(3, "fresh"), 40, true);
        assert_eq!(added[0].spans[0].style.fg, Some(theme::CURSOR));
        let new_gutter = added[0]
            .spans
            .iter()
            .find(|s| s.style.bg == Some(theme::ADDED_GUTTER_BG) && s.content.contains('3'))
            .expect("the new gutter sits on its own darker green band");
        assert_eq!(new_gutter.style.fg, Some(theme::ADDED_GUTTER_FG));

        // Modified row: bar is the cursor colour; each gutter takes its side's
        // gutter band (red on the old side, green on the new).
        let modified = render(
            DiffRow::modified(2, 2, "old", "new", vec![], vec![]),
            60,
            true,
        );
        assert_eq!(modified[0].spans[0].style.fg, Some(theme::CURSOR));
        assert_eq!(
            modified[0].spans[1].style.bg,
            Some(theme::REMOVED_GUTTER_BG)
        );
        assert_eq!(
            modified[0].spans[1].style.fg,
            Some(theme::REMOVED_GUTTER_FG)
        );
    }

    #[test]
    fn focused_context_row_keeps_the_cursor_coloured_bar() {
        // A context row inside the focused hunk still shows the bar, in the
        // cursor colour (it carries no red/green band).
        let lines = render(DiffRow::context(7, 9, "let x = 1;"), 60, true);
        let bar = &lines[0].spans[0];
        assert_eq!(bar.content.as_ref(), "▌");
        assert_eq!(bar.style.fg, Some(theme::CURSOR));
        assert_eq!(bar.style.bg, None);
    }

    #[test]
    fn asymmetric_wrapping_pads_the_shorter_column() {
        let long = "aaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaa";
        // New side wraps more than old → old side padded on continuation lines.
        let lines = render(
            DiffRow::modified(1, 1, "x", long, vec![], vec![]),
            24,
            false,
        );
        assert!(lines.len() >= 2);
        // Old side wraps more than new → new side padded on continuation lines.
        let lines2 = render(
            DiffRow::modified(1, 1, long, "y", vec![], vec![]),
            24,
            false,
        );
        assert!(lines2.len() >= 2);
    }

    #[test]
    fn focused_modified_band_extends_to_continuation_lines() {
        // The new side wraps onto a second line; that filler keeps the green
        // band so the focused hunk reads as a solid block.
        let long = "aaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaa";
        let lines = render(DiffRow::modified(1, 1, "x", long, vec![], vec![]), 24, true);
        assert!(lines.len() >= 2);
        // Old side's continuation filler carries the removed band.
        assert!(has_bg(&lines[1], theme::REMOVED_BG));
    }

    #[test]
    fn cursor_bar_only_on_first_wrapped_line() {
        let long = "abcdefghijklmnopqrstuvwxyz0123456789";
        let lines = render(DiffRow::context(1, 1, long), 24, true);
        assert!(lines.len() >= 2);
        assert!(text(&lines[0]).starts_with('▌'));
        assert!(text(&lines[1]).starts_with(' '));
        assert!(!text(&lines[1]).contains("   1 "));
    }

    #[test]
    fn unknown_extension_falls_back_without_panicking() {
        let hunk = Hunk::new(1, 1, vec![DiffRow::context(1, 1, "plain text")], "p");
        let fr = FlatRow {
            hunk_idx: 0,
            row: &hunk.rows[0],
            in_comment: Default::default(),
            margin: Default::default(),
            margin_above: Default::default(),
        };
        let lines = row_lines(
            &fr,
            40,
            false,
            &Highlighter::new(),
            "",
            MIN_GUTTER,
            &Palette::default(),
        );
        assert!(text(&lines[0]).contains("plain text"));
    }
}
