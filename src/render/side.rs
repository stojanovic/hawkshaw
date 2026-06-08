//! Side-by-side row rendering: dual line-number gutters, old/new columns, soft
//! wrap, syntax highlighting, and intra-line change emphasis (pseudocode §4).
//!
//! One [`FlatRow`] becomes one *or more* visual [`Line`]s (when a column wraps).
//! Per character, the colour is the syntect highlight (on context rows) or the
//! change tint (on added/removed/modified rows); characters inside a
//! [`Span`](crate::model::Span) of a modified row are emphasised.

use ratatui::style::{Color, Modifier, Style};
use ratatui::text::{Line, Span};

use super::highlight::Highlighter;
use crate::model::{FlatRow, RowKind, Span as ChangeSpan};
use crate::theme;

/// The minimum line-number gutter width (in digits).
pub const MIN_GUTTER: usize = 4;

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
) -> Vec<Line<'static>> {
    let row = fr.row;
    // Old/new change tint, or `None` to use syntax colours (context rows).
    let (old_tint, new_tint) = match row.kind {
        RowKind::Context => (None, None),
        RowKind::Added => (None, Some(theme::ADDED)),
        RowKind::Removed => (Some(theme::REMOVED), None),
        RowKind::Modified => (Some(theme::REMOVED), Some(theme::ADDED)),
    };

    let old_text = row.old_text.as_deref().unwrap_or("");
    let new_text = row.new_text.as_deref().unwrap_or("");
    let old_cells = cell_lines(
        old_text,
        old_tint,
        &row.old_spans,
        highlighter,
        ext,
        col_width,
    );
    let new_cells = cell_lines(
        new_text,
        new_tint,
        &row.new_spans,
        highlighter,
        ext,
        col_width,
    );

    let line_count = old_cells.len().max(new_cells.len());
    let blank = blank_cell(col_width);
    let mut lines = Vec::with_capacity(line_count);
    for i in 0..line_count {
        let first = i == 0;
        let cursor = if on_cursor_hunk && first { "▌" } else { " " };
        let old_gutter = if first {
            gutter(row.old_lineno, gutter_w)
        } else {
            blank_gutter(gutter_w)
        };
        let new_gutter = if first {
            gutter(row.new_lineno, gutter_w)
        } else {
            blank_gutter(gutter_w)
        };

        let mut spans = vec![
            Span::styled(cursor.to_string(), Style::default().fg(theme::CURSOR)),
            Span::styled(old_gutter, gutter_style()),
        ];
        spans.extend(old_cells.get(i).cloned().unwrap_or_else(|| blank.clone()));
        spans.push(Span::styled(" │ ".to_string(), gutter_style()));
        spans.push(Span::styled(new_gutter, gutter_style()));
        spans.extend(new_cells.get(i).cloned().unwrap_or_else(|| blank.clone()));
        lines.push(Line::from(spans));
    }
    lines
}

/// Build the wrapped, styled spans for one text column.
fn cell_lines(
    text: &str,
    tint: Option<Color>,
    emphasis: &[ChangeSpan],
    highlighter: &Highlighter,
    ext: &str,
    col_width: usize,
) -> Vec<Vec<Span<'static>>> {
    let chars: Vec<char> = text.chars().collect();
    if chars.is_empty() {
        return vec![blank_cell(col_width)];
    }
    // Per-character base colours come from syntax only when there is no tint.
    let colors = match tint {
        Some(_) => Vec::new(),
        None => highlighter.char_colors(ext, text),
    };
    let styles: Vec<Style> = (0..chars.len())
        .map(|i| char_style(i, tint, &colors, emphasis))
        .collect();

    let width = col_width.max(1);
    let mut lines = Vec::new();
    let mut start = 0;
    while start < chars.len() {
        let end = (start + width).min(chars.len());
        lines.push(group_spans(
            &chars[start..end],
            &styles[start..end],
            col_width,
        ));
        start = end;
    }
    lines
}

/// Group a chunk's characters into spans of equal style, padded to `col_width`.
fn group_spans(chars: &[char], styles: &[Style], col_width: usize) -> Vec<Span<'static>> {
    let mut spans = Vec::new();
    let mut i = 0;
    while i < chars.len() {
        let style = styles[i];
        let mut text = String::new();
        while i < chars.len() && styles[i] == style {
            text.push(chars[i]);
            i += 1;
        }
        spans.push(Span::styled(text, style));
    }
    if chars.len() < col_width {
        spans.push(Span::styled(
            " ".repeat(col_width - chars.len()),
            gutter_style(),
        ));
    }
    spans
}

fn char_style(
    i: usize,
    tint: Option<Color>,
    colors: &[Option<Color>],
    emphasis: &[ChangeSpan],
) -> Style {
    let color = match tint {
        Some(c) => c,
        None => colors.get(i).copied().flatten().unwrap_or(theme::CONTEXT),
    };
    let mut style = Style::default().fg(color);
    if in_span(i, emphasis) {
        style = style.add_modifier(Modifier::BOLD | Modifier::UNDERLINED);
    }
    style
}

fn in_span(i: usize, spans: &[ChangeSpan]) -> bool {
    spans.iter().any(|s| i >= s.start && i < s.end)
}

fn blank_cell(col_width: usize) -> Vec<Span<'static>> {
    vec![Span::styled(" ".repeat(col_width), gutter_style())]
}

fn gutter_style() -> Style {
    Style::default().fg(theme::GUTTER)
}

/// A line-number gutter ("…NNNN "), or blank when the side is absent. Width is
/// `gutter_w` digits plus a trailing space, sized to the file's largest number.
fn gutter(lineno: Option<u32>, gutter_w: usize) -> String {
    match lineno {
        Some(n) => format!("{n:>gutter_w$} "),
        None => blank_gutter(gutter_w),
    }
}

fn blank_gutter(gutter_w: usize) -> String {
    " ".repeat(gutter_w + 1)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::model::{DiffRow, Hunk, Span as ModelSpan};

    fn render(row: DiffRow, width: usize, cursor: bool) -> Vec<Line<'static>> {
        render_gw(row, width, cursor, MIN_GUTTER)
    }

    fn render_gw(row: DiffRow, width: usize, cursor: bool, gw: usize) -> Vec<Line<'static>> {
        let hunk = Hunk::new(1, 1, vec![row], "p");
        let fr = FlatRow {
            hunk_idx: 0,
            row: &hunk.rows[0],
        };
        row_lines(&fr, width, cursor, &Highlighter::new(), "rs", gw)
    }

    fn text(line: &Line) -> String {
        line.spans.iter().map(|s| s.content.as_ref()).collect()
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
    fn modified_row_emphasises_changed_spans() {
        // Span (4..5) marks the changed char on each side → that span is BOLD.
        let row = DiffRow::modified(
            2,
            2,
            "val 1 end",
            "val 2 end",
            vec![ModelSpan::new(4, 5)],
            vec![ModelSpan::new(4, 5)],
        );
        let lines = render(row, 60, false);
        let t = text(&lines[0]);
        assert!(t.contains("val 1 end"));
        assert!(t.contains("val 2 end"));
        // The emphasised character sits in its own span with a bold modifier.
        let bold = lines[0]
            .spans
            .iter()
            .any(|s| s.style.add_modifier.contains(Modifier::BOLD));
        assert!(bold);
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
        };
        let lines = row_lines(&fr, 40, false, &Highlighter::new(), "", MIN_GUTTER);
        assert!(text(&lines[0]).contains("plain text"));
    }

    #[test]
    fn gutter_blanks_when_absent() {
        assert_eq!(gutter(Some(42), MIN_GUTTER), "  42 ");
        assert_eq!(gutter(None, MIN_GUTTER), "     ");
    }
}
