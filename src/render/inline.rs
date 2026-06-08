//! Inline (unified) row rendering: a single text column behind a sign gutter
//! (`-`/`+`/space) and old & new line-number gutters, with soft wrap, syntax
//! highlighting, and intra-line emphasis.
//!
//! Where the split view ([`super::side`]) places old and new side by side, the
//! inline view stacks them: a `Modified` row becomes a removed line immediately
//! followed by an added line, the familiar unified-diff shape. Per-line colour —
//! including the focused hunk's red/green band — is shared via [`super::cell`].

use ratatui::style::Style;
use ratatui::text::{Line, Span};

use super::cell::{self, CellTint};
use super::highlight::Highlighter;
use crate::model::{DiffRow, FlatRow, RowKind, Span as ChangeSpan};
use crate::theme;

/// Horizontal overhead: cursor bar (1) + old & new gutters (each `gutter_w`+1) +
/// the sign column ("- ", "+ ", or "  " → 2).
fn overhead(gutter_w: usize) -> usize {
    1 + (gutter_w + 1) + (gutter_w + 1) + 2
}

/// Width available to the single text column for a given gutter width.
pub fn text_width(total_width: usize, gutter_w: usize) -> usize {
    total_width.saturating_sub(overhead(gutter_w)).max(1)
}

/// One stacked sub-line of an inline row (a `Modified` row yields two).
struct Sub<'a> {
    sign: char,
    old_lineno: Option<u32>,
    new_lineno: Option<u32>,
    text: &'a str,
    tint: CellTint,
    emphasis: &'a [ChangeSpan],
}

/// Decompose a diff row into its inline sub-lines, in display order.
fn subs(row: &DiffRow, on_cursor: bool) -> Vec<Sub<'_>> {
    let old_text = row.old_text.as_deref().unwrap_or("");
    let new_text = row.new_text.as_deref().unwrap_or("");
    match row.kind {
        RowKind::Context => vec![Sub {
            sign: ' ',
            old_lineno: row.old_lineno,
            new_lineno: row.new_lineno,
            text: old_text,
            tint: CellTint::plain(),
            emphasis: &[],
        }],
        RowKind::Added => vec![Sub {
            sign: '+',
            old_lineno: None,
            new_lineno: row.new_lineno,
            text: new_text,
            tint: CellTint::added(on_cursor),
            emphasis: &row.new_spans,
        }],
        RowKind::Removed => vec![Sub {
            sign: '-',
            old_lineno: row.old_lineno,
            new_lineno: None,
            text: old_text,
            tint: CellTint::removed(on_cursor),
            emphasis: &row.old_spans,
        }],
        // A modification reads as a removal stacked above an addition.
        RowKind::Modified => vec![
            Sub {
                sign: '-',
                old_lineno: row.old_lineno,
                new_lineno: None,
                text: old_text,
                tint: CellTint::removed(on_cursor),
                emphasis: &row.old_spans,
            },
            Sub {
                sign: '+',
                old_lineno: None,
                new_lineno: row.new_lineno,
                text: new_text,
                tint: CellTint::added(on_cursor),
                emphasis: &row.new_spans,
            },
        ],
    }
}

/// Render one diff row as inline (unified) visual lines.
pub fn row_lines(
    fr: &FlatRow,
    text_w: usize,
    on_cursor_hunk: bool,
    highlighter: &Highlighter,
    ext: &str,
    gutter_w: usize,
) -> Vec<Line<'static>> {
    let mut lines = Vec::new();
    for sub in subs(fr.row, on_cursor_hunk) {
        let cells = cell::cell_lines(sub.text, sub.tint, sub.emphasis, highlighter, ext, text_w);
        for (i, cell) in cells.into_iter().enumerate() {
            let sub_first = i == 0;
            // The cursor bar marks only the very first visual line of the row.
            let cursor = if on_cursor_hunk && lines.is_empty() {
                "▌"
            } else {
                " "
            };
            // Gutters and the sign show on the first visual line of each sub.
            let old_gutter = if sub_first {
                cell::gutter(sub.old_lineno, gutter_w)
            } else {
                cell::blank_gutter(gutter_w)
            };
            let new_gutter = if sub_first {
                cell::gutter(sub.new_lineno, gutter_w)
            } else {
                cell::blank_gutter(gutter_w)
            };
            let sign = if sub_first { sub.sign } else { ' ' };

            let mut spans = vec![
                Span::styled(cursor.to_string(), Style::default().fg(theme::CURSOR)),
                Span::styled(old_gutter, cell::gutter_style()),
                Span::styled(new_gutter, cell::gutter_style()),
                sign_span(sign, sub.tint),
            ];
            spans.extend(cell);
            lines.push(Line::from(spans));
        }
    }
    lines
}

/// The two-cell sign column ("- ", "+ ", "  "), styled to sit inside the row's
/// band (on the focused hunk) or to match its plain text colour otherwise.
fn sign_span(sign: char, tint: CellTint) -> Span<'static> {
    let mut style = Style::default().fg(tint.fg.unwrap_or(theme::GUTTER));
    if let Some(bg) = tint.bg {
        style = style.bg(bg);
    }
    Span::styled(format!("{sign} "), style)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::model::{Hunk, Span as ModelSpan};
    use crate::render::cell::MIN_GUTTER;
    use ratatui::style::Color;

    fn render(row: DiffRow, width: usize, cursor: bool) -> Vec<Line<'static>> {
        let hunk = Hunk::new(1, 1, vec![row], "p");
        let fr = FlatRow {
            hunk_idx: 0,
            row: &hunk.rows[0],
        };
        row_lines(&fr, width, cursor, &Highlighter::new(), "rs", MIN_GUTTER)
    }

    fn text(line: &Line) -> String {
        line.spans.iter().map(|s| s.content.as_ref()).collect()
    }

    fn has_bg(line: &Line, bg: Color) -> bool {
        line.spans.iter().any(|s| s.style.bg == Some(bg))
    }

    #[test]
    fn text_width_subtracts_overhead_and_floors_at_one() {
        assert_eq!(text_width(80, MIN_GUTTER), 80 - overhead(MIN_GUTTER));
        assert_eq!(text_width(0, MIN_GUTTER), 1);
    }

    #[test]
    fn context_row_is_one_line_with_both_gutters_and_a_blank_sign() {
        let lines = render(DiffRow::context(7, 9, "let x = 1;"), 60, false);
        assert_eq!(lines.len(), 1);
        let t = text(&lines[0]);
        assert!(t.contains("   7 ")); // old gutter
        assert!(t.contains("   9 ")); // new gutter
        assert!(t.contains("let x = 1;"));
        // Context has no band.
        assert!(!has_bg(&lines[0], theme::ADDED_BG));
    }

    #[test]
    fn added_row_carries_a_plus_sign_and_only_the_new_gutter() {
        let lines = render(DiffRow::added(5, "fresh"), 60, false);
        assert_eq!(lines.len(), 1);
        let t = text(&lines[0]);
        assert!(t.contains("+ fresh"));
        assert!(t.contains("   5 ")); // new gutter present
                                      // Off-cursor: green text, no band.
        assert!(!has_bg(&lines[0], theme::ADDED_BG));
    }

    #[test]
    fn removed_row_carries_a_minus_sign_and_only_the_old_gutter() {
        let lines = render(DiffRow::removed(4, "gone"), 60, false);
        let t = text(&lines[0]);
        assert!(t.contains("- gone"));
        assert!(t.contains("   4 "));
    }

    #[test]
    fn modified_row_stacks_removed_above_added() {
        let row = DiffRow::modified(
            2,
            2,
            "val 1",
            "val 2",
            vec![ModelSpan::new(4, 5)],
            vec![ModelSpan::new(4, 5)],
        );
        let lines = render(row, 60, false);
        assert_eq!(lines.len(), 2);
        assert!(text(&lines[0]).contains("- val 1"));
        assert!(text(&lines[1]).contains("+ val 2"));
    }

    #[test]
    fn focused_hunk_bands_added_and_removed_lines() {
        let lines = render(DiffRow::added(5, "fresh"), 60, true);
        assert!(has_bg(&lines[0], theme::ADDED_BG));
        let lines = render(DiffRow::removed(4, "gone"), 60, true);
        assert!(has_bg(&lines[0], theme::REMOVED_BG));
        // The sign column joins the band.
        let plus = &render(DiffRow::added(5, "fresh"), 60, true)[0];
        assert!(plus
            .spans
            .iter()
            .any(|s| s.content.as_ref() == "+ " && s.style.bg == Some(theme::ADDED_BG)));
    }

    #[test]
    fn cursor_bar_marks_only_the_first_line_of_a_modified_row() {
        let row = DiffRow::modified(2, 2, "old", "new", vec![], vec![]);
        let lines = render(row, 60, true);
        assert!(text(&lines[0]).starts_with('▌'));
        assert!(text(&lines[1]).starts_with(' '));
    }

    #[test]
    fn long_lines_wrap_with_blank_continuation_gutters_and_sign() {
        let long = "abcdefghijklmnopqrstuvwxyz0123456789";
        let lines = render(DiffRow::added(5, long), 24, true);
        assert!(lines.len() >= 2);
        // The continuation line repeats neither the gutter number nor the sign,
        // and drops the cursor bar — but still extends the green band.
        let cont = text(&lines[1]);
        assert!(!cont.contains("   5 "));
        assert!(!cont.contains('+'));
        assert!(cont.starts_with(' '));
        assert!(has_bg(&lines[1], theme::ADDED_BG));
    }

    #[test]
    fn sign_span_styles_band_text_and_neutral() {
        // Banded (focused added): "+ " on a green background.
        let s = sign_span('+', CellTint::added(true));
        assert_eq!(s.content.as_ref(), "+ ");
        assert_eq!(s.style.bg, Some(theme::ADDED_BG));
        // Off-cursor added: green text, no background.
        let s = sign_span('+', CellTint::added(false));
        assert_eq!(s.style.fg, Some(theme::ADDED));
        assert_eq!(s.style.bg, None);
        // Context: neutral gutter colour.
        let s = sign_span(' ', CellTint::plain());
        assert_eq!(s.style.fg, Some(theme::GUTTER));
    }

    #[test]
    fn unknown_extension_falls_back_without_panicking() {
        let lines = render(DiffRow::context(1, 1, "plain text"), 40, false);
        assert!(text(&lines[0]).contains("plain text"));
    }
}
