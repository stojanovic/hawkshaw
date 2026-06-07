//! Side-by-side row rendering: dual line-number gutters, old/new columns, and
//! soft-wrap with blank-gutter continuation lines (pseudocode §4).
//!
//! One [`FlatRow`] becomes one *or more* visual [`Line`]s (when a column wraps).
//! The body's virtualization accounts for this by filling the viewport with
//! wrapped lines rather than a fixed row count.

use ratatui::style::{Color, Style};
use ratatui::text::{Line, Span};

use crate::model::{FlatRow, RowKind};

/// Fixed horizontal overhead: cursor bar (1) + two 5-col gutters + " │ " (3).
const OVERHEAD: usize = 1 + 5 + 3 + 5;

/// Width available to each text column for a given total terminal width.
pub fn column_width(total_width: usize) -> usize {
    (total_width.saturating_sub(OVERHEAD) / 2).max(1)
}

/// Render one diff row as side-by-side visual lines.
pub fn row_lines(fr: &FlatRow, col_width: usize, on_cursor_hunk: bool) -> Vec<Line<'static>> {
    let row = fr.row;
    let (old_tint, new_tint) = match row.kind {
        RowKind::Context => (dim(), dim()),
        RowKind::Added => (dim(), Style::default().fg(Color::Green)),
        RowKind::Removed => (Style::default().fg(Color::Red), dim()),
        RowKind::Modified => (
            Style::default().fg(Color::Red),
            Style::default().fg(Color::Green),
        ),
    };
    let old_chunks = wrap(row.old_text.as_deref().unwrap_or(""), col_width);
    let new_chunks = wrap(row.new_text.as_deref().unwrap_or(""), col_width);

    let line_count = old_chunks.len().max(new_chunks.len());
    let mut lines = Vec::with_capacity(line_count);
    for i in 0..line_count {
        let first = i == 0;
        let cursor = if on_cursor_hunk && first { "▌" } else { " " };
        let old_gutter = if first {
            gutter(row.old_lineno)
        } else {
            blank_gutter()
        };
        let new_gutter = if first {
            gutter(row.new_lineno)
        } else {
            blank_gutter()
        };
        let old_cell = pad(old_chunks.get(i).map_or("", String::as_str), col_width);
        let new_cell = pad(new_chunks.get(i).map_or("", String::as_str), col_width);
        lines.push(Line::from(vec![
            Span::styled(cursor.to_string(), Style::default().fg(Color::Cyan)),
            Span::styled(old_gutter, gutter_style()),
            Span::styled(old_cell, old_tint),
            Span::styled(" │ ".to_string(), gutter_style()),
            Span::styled(new_gutter, gutter_style()),
            Span::styled(new_cell, new_tint),
        ]));
    }
    lines
}

fn dim() -> Style {
    Style::default().fg(Color::Gray)
}

fn gutter_style() -> Style {
    Style::default().fg(Color::DarkGray)
}

/// A 5-char line-number gutter ("NNNN "), or blank when the side is absent.
fn gutter(lineno: Option<u32>) -> String {
    match lineno {
        Some(n) => format!("{n:>4} "),
        None => blank_gutter(),
    }
}

fn blank_gutter() -> String {
    "     ".to_string()
}

/// Soft-wrap text into char-chunks of `width`. Empty text yields one empty
/// chunk so the row still renders a (blank) line on that side.
fn wrap(text: &str, width: usize) -> Vec<String> {
    let chars: Vec<char> = text.chars().collect();
    if chars.is_empty() {
        return vec![String::new()];
    }
    chars
        .chunks(width.max(1))
        .map(|c| c.iter().collect())
        .collect()
}

/// Right-pad `s` with spaces to exactly `width` columns (char count).
fn pad(s: &str, width: usize) -> String {
    let len = s.chars().count();
    if len >= width {
        s.to_string()
    } else {
        format!("{s}{}", " ".repeat(width - len))
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::model::{DiffRow, Hunk, Span as ModelSpan};

    fn flat(row: DiffRow) -> (Hunk, ()) {
        (Hunk::new(1, 1, vec![row], "p"), ())
    }

    fn render(row: DiffRow, width: usize, cursor: bool) -> Vec<Line<'static>> {
        let (hunk, _) = flat(row);
        let fr = FlatRow {
            hunk_idx: 0,
            row: &hunk.rows[0],
        };
        row_lines(&fr, width, cursor)
    }

    fn text(line: &Line) -> String {
        line.spans.iter().map(|s| s.content.as_ref()).collect()
    }

    #[test]
    fn column_width_splits_after_overhead_and_floors_at_one() {
        assert_eq!(column_width(120), (120 - OVERHEAD) / 2);
        assert_eq!(column_width(0), 1); // tiny terminals still get a column
    }

    #[test]
    fn context_row_shows_both_gutters_and_text() {
        let lines = render(DiffRow::context(7, 9, "same text"), 40, false);
        assert_eq!(lines.len(), 1);
        let t = text(&lines[0]);
        assert!(t.contains("   7 ")); // old gutter
        assert!(t.contains("   9 ")); // new gutter
        assert!(t.contains("same text"));
        assert!(t.starts_with(' ')); // no cursor bar
    }

    #[test]
    fn added_row_blanks_the_old_side() {
        let lines = render(DiffRow::added(3, "fresh"), 40, false);
        let t = text(&lines[0]);
        assert!(t.contains("   3 ")); // new gutter present
        assert!(t.contains("fresh"));
        // No old line number rendered (old side blank gutter of 5 spaces).
    }

    #[test]
    fn removed_row_blanks_the_new_side() {
        let lines = render(DiffRow::removed(4, "gone"), 40, false);
        let t = text(&lines[0]);
        assert!(t.contains("   4 "));
        assert!(t.contains("gone"));
    }

    #[test]
    fn modified_row_shows_both_old_and_new() {
        let lines = render(
            DiffRow::modified(2, 2, "old side", "new side", vec![ModelSpan::new(0, 3)], vec![]),
            60,
            false,
        );
        let t = text(&lines[0]);
        assert!(t.contains("old side"));
        assert!(t.contains("new side"));
    }

    #[test]
    fn cursor_bar_only_on_first_wrapped_line() {
        // A long line forces wrapping at a narrow column width.
        let long = "abcdefghijklmnopqrstuvwxyz0123456789";
        let lines = render(DiffRow::context(1, 1, long), 24, true);
        assert!(lines.len() >= 2); // wrapped
        assert!(text(&lines[0]).starts_with('▌')); // cursor on first line
        assert!(text(&lines[1]).starts_with(' ')); // continuation, no cursor
        // Continuation lines have blank gutters (no line number repeated).
        assert!(!text(&lines[1]).contains("   1 "));
    }

    #[test]
    fn wrap_handles_empty_and_exact_width() {
        assert_eq!(wrap("", 5), vec![String::new()]);
        assert_eq!(wrap("abcdef", 3), vec!["abc".to_string(), "def".to_string()]);
    }

    #[test]
    fn pad_extends_short_and_leaves_full() {
        assert_eq!(pad("ab", 5), "ab   ");
        assert_eq!(pad("abcde", 5), "abcde");
    }

    #[test]
    fn gutter_blanks_when_absent() {
        assert_eq!(gutter(Some(42)), "  42 ");
        assert_eq!(gutter(None), "     ");
    }
}
