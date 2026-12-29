//! Inline (unified) row rendering: a single text column behind a sign gutter
//! (`-`/`+`/space) and old & new line-number gutters, with soft wrap, syntax
//! highlighting, and intra-line emphasis.
//!
//! Where the split view ([`super::side`]) places old and new side by side, the
//! inline view stacks them. A contiguous run of changed rows is shown **grouped
//! part by part** — every removal first, then every addition (the standard
//! unified-diff block, [`run_lines`]) — rather than removal/addition interleaved
//! row by row, which reads far more easily for a reformatted block. Per-line
//! colour, including the focused hunk's red/green band and left border, is shared
//! via [`super::cell`].

use ratatui::style::Style;
use ratatui::text::{Line, Span};

use super::cell::{self, CellTint};
use super::highlight::Highlighter;
use crate::model::{FlatRow, Margin, RowKind, Span as ChangeSpan};
use crate::theme::Palette;

/// Horizontal overhead: cursor bar (1) + old & new gutters (each `gutter_w`+1) +
/// the sign column ("- ", "+ ", or "  " → 2).
fn overhead(gutter_w: usize) -> usize {
    1 + (gutter_w + 1) + (gutter_w + 1) + 2
}

/// Width available to the single text column for a given gutter width.
pub fn text_width(total_width: usize, gutter_w: usize) -> usize {
    total_width.saturating_sub(overhead(gutter_w)).max(1)
}

/// One sub-line of the inline view: a context line, or one side (`-`/`+`) of a
/// change.
struct Sub<'a> {
    sign: char,
    old_lineno: Option<u32>,
    new_lineno: Option<u32>,
    text: &'a str,
    tint: CellTint,
    emphasis: &'a [ChangeSpan],
    margin: Margin,
}

/// The context sub-line of a row (present on both sides, no band).
fn context_sub<'a>(fr: &FlatRow<'a>) -> Sub<'a> {
    let row = fr.row;
    Sub {
        sign: ' ',
        old_lineno: row.old_lineno,
        new_lineno: row.new_lineno,
        text: row.old_text.as_deref().unwrap_or(""),
        tint: CellTint::plain().in_comment(fr.in_comment.new),
        emphasis: &[],
        margin: fr.margin,
    }
}

/// The removed (`-`) side of a row — used for `Removed` and `Modified` rows.
fn removed_sub<'a>(
    fr: &FlatRow<'a>,
    margin: Margin,
    on_cursor: bool,
    palette: &Palette,
) -> Sub<'a> {
    let row = fr.row;
    Sub {
        sign: '-',
        old_lineno: row.old_lineno,
        new_lineno: None,
        text: row.old_text.as_deref().unwrap_or(""),
        tint: CellTint::removed(on_cursor, palette).in_comment(fr.in_comment.old),
        emphasis: &row.old_spans,
        margin,
    }
}

/// The added (`+`) side of a row — used for `Added` and `Modified` rows.
fn added_sub<'a>(fr: &FlatRow<'a>, on_cursor: bool, palette: &Palette) -> Sub<'a> {
    let row = fr.row;
    Sub {
        sign: '+',
        old_lineno: None,
        new_lineno: row.new_lineno,
        text: row.new_text.as_deref().unwrap_or(""),
        tint: CellTint::added(on_cursor, palette).in_comment(fr.in_comment.new),
        emphasis: &row.new_spans,
        margin: fr.margin,
    }
}

/// Decompose a single diff row into its inline sub-lines, in display order: a
/// `Modified` row reads as a removal stacked above an addition.
fn subs<'a>(fr: &FlatRow<'a>, on_cursor: bool, palette: &Palette) -> Vec<Sub<'a>> {
    match fr.row.kind {
        RowKind::Context => vec![context_sub(fr)],
        RowKind::Removed => vec![removed_sub(fr, fr.margin_above, on_cursor, palette)],
        RowKind::Added => vec![added_sub(fr, on_cursor, palette)],
        RowKind::Modified => vec![
            removed_sub(fr, fr.margin_above, on_cursor, palette),
            added_sub(fr, on_cursor, palette),
        ],
    }
}

/// Render one diff row as inline visual lines (a `Modified` row yields two). The
/// body uses this for context rows; runs of changed rows go through
/// [`run_lines`], which regroups them part by part.
pub fn row_lines(
    fr: &FlatRow,
    text_w: usize,
    on_cursor_hunk: bool,
    highlighter: &Highlighter,
    ext: &str,
    gutter_w: usize,
    palette: &Palette,
) -> Vec<Line<'static>> {
    let mut lines = Vec::new();
    for sub in subs(fr, on_cursor_hunk, palette) {
        lines.extend(sub_lines(
            &sub,
            text_w,
            on_cursor_hunk,
            highlighter,
            ext,
            gutter_w,
            palette,
        ));
    }
    lines
}

/// The visible slice of a grouped run: `skip` leading grouped sub-lines are
/// dropped (the portion scrolled above the viewport) and rendering stops once
/// `budget` visual lines have been produced. `budget` is a soft cap that bounds
/// the work — a final soft-wrapped sub-line may carry a few lines past it, and
/// the body then clips to the exact viewport height.
pub struct RunWindow {
    pub skip: usize,
    pub budget: usize,
}

/// Render a contiguous run of changed rows **grouped part by part**: every
/// removal first, then every addition (the standard unified-diff block), instead
/// of removal/addition interleaved row by row.
// The layout invariants (highlighter, ext, gutter width, palette) are threaded
// positionally like the rest of this module; grouping them into a context type
// is deferred to a future cleanup.
#[allow(clippy::too_many_arguments)]
pub fn run_lines(
    run: &[FlatRow<'_>],
    text_w: usize,
    on_cursor_hunk: bool,
    highlighter: &Highlighter,
    ext: &str,
    gutter_w: usize,
    window: RunWindow,
    palette: &Palette,
) -> Vec<Line<'static>> {
    let mut grouped: Vec<Sub<'_>> = Vec::new();
    // Every removal goes above the run's first addition.
    let margin = run.first().map(|fr| fr.margin_above).unwrap_or_default();
    for fr in run {
        if matches!(fr.row.kind, RowKind::Removed | RowKind::Modified) {
            grouped.push(removed_sub(fr, margin, on_cursor_hunk, palette));
        }
    }
    for fr in run {
        if matches!(fr.row.kind, RowKind::Added | RowKind::Modified) {
            grouped.push(added_sub(fr, on_cursor_hunk, palette));
        }
    }
    let mut lines = Vec::new();
    for sub in grouped.into_iter().skip(window.skip) {
        if lines.len() >= window.budget {
            break;
        }
        lines.extend(sub_lines(
            &sub,
            text_w,
            on_cursor_hunk,
            highlighter,
            ext,
            gutter_w,
            palette,
        ));
    }
    lines
}

/// Render one inline sub-line, soft-wrapping its text. On the focused hunk the
/// cursor bar marks the sub-line's first visual row in the cursor colour, while
/// the line-number gutters and sign column pick up the band and its accent.
fn sub_lines(
    sub: &Sub<'_>,
    text_w: usize,
    on_cursor_hunk: bool,
    highlighter: &Highlighter,
    ext: &str,
    gutter_w: usize,
    palette: &Palette,
) -> Vec<Line<'static>> {
    let cells = cell::cell_lines(
        sub.text,
        sub.tint,
        sub.emphasis,
        highlighter,
        ext,
        text_w,
        palette,
    );
    let gut_style = cell::gutter_band_style(sub.tint.gutter_bg, sub.tint.gutter_fg, palette);
    let mut lines = Vec::with_capacity(cells.len());
    for (i, cell) in cells.into_iter().enumerate() {
        let first = i == 0;
        // The cursor bar marks only the first visual line of each sub-line; the
        // red/green accent lives on the gutters and the sign, not the bar.
        let bar = if on_cursor_hunk && first { "▌" } else { " " };
        let mut bar_style = Style::default().fg(palette.cursor);
        if let Some(bg) = sub.tint.bg {
            bar_style = bar_style.bg(bg);
        }
        // Gutters and the sign show on the first visual line only.
        let old_gutter = if first {
            cell::gutter(sub.old_lineno, gutter_w)
        } else {
            cell::blank_gutter(gutter_w)
        };
        let new_gutter = if first {
            cell::gutter(sub.new_lineno, gutter_w)
        } else {
            cell::blank_gutter(gutter_w)
        };
        let sign = if first { sub.sign } else { ' ' };

        let margin = if first {
            sub.margin
        } else {
            sub.margin.wrapped()
        };
        let mut spans = cell::margin_spans(margin, palette);
        spans.extend([
            Span::styled(bar.to_string(), bar_style),
            Span::styled(old_gutter, gut_style),
            Span::styled(new_gutter, gut_style),
            sign_span(sign, sub.tint, palette),
        ]);
        spans.extend(cell);
        lines.push(Line::from(spans));
    }
    lines
}

/// The two-cell sign column ("- ", "+ ", "  "). On the focused hunk the sign
/// sits on its own darker gutter band, with the light sign foreground;
/// off-cursor it uses the gutter-only band and readable diff sign colour; on
/// context rows it is the neutral gutter colour.
fn sign_span(sign: char, tint: CellTint, palette: &Palette) -> Span<'static> {
    let fg = tint.gutter_fg.or(tint.fg).unwrap_or(palette.gutter);
    let mut style = Style::default().fg(fg);
    if let Some(bg) = tint.gutter_bg.or(tint.bg) {
        style = style.bg(bg);
    }
    Span::styled(format!("{sign} "), style)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::model::DiffRow;

    /// Tag bare rows for [`run_lines`], none of them inside a comment.
    fn flat(rows: &[DiffRow]) -> Vec<FlatRow<'_>> {
        rows.iter()
            .map(|row| FlatRow {
                hunk_idx: 0,
                row,
                in_comment: Default::default(),
                margin: Margin::Absent,
                margin_above: Margin::Absent,
            })
            .collect()
    }
    use crate::model::{Hunk, Span as ModelSpan};
    use crate::render::cell::MIN_GUTTER;
    use crate::theme;
    use ratatui::style::Color;

    fn render(row: DiffRow, width: usize, cursor: bool) -> Vec<Line<'static>> {
        let hunk = Hunk::new(1, 1, vec![row], "p");
        let fr = FlatRow {
            hunk_idx: 0,
            row: &hunk.rows[0],
            in_comment: Default::default(),
            margin: Margin::Absent,
            margin_above: Margin::Absent,
        };
        row_lines(
            &fr,
            width,
            cursor,
            &Highlighter::new(),
            "rs",
            MIN_GUTTER,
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
                                      // Off-cursor: only the gutter/sign band remains visible.
        assert!(!has_bg(&lines[0], theme::ADDED_BG));
        assert!(has_bg(&lines[0], theme::ADDED_GUTTER_BG));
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
        // The sign column sits on its own darker gutter band, not the line band.
        let plus = &render(DiffRow::added(5, "fresh"), 60, true)[0];
        assert!(plus
            .spans
            .iter()
            .any(|s| s.content.as_ref() == "+ " && s.style.bg == Some(theme::ADDED_GUTTER_BG)));
    }

    #[test]
    fn focused_inline_lines_carry_a_cursor_bar_and_gutter_bands() {
        // On the focused hunk every displayed line gets a cursor-coloured left
        // bar, and its gutters sit on the side's darker gutter band with a light
        // number: red for a removal, green for an addition.
        let row = DiffRow::modified(2, 2, "old", "new", vec![], vec![]);
        let lines = render(row, 60, true);
        assert_eq!(lines[0].spans[0].content.as_ref(), "▌");
        assert_eq!(lines[0].spans[0].style.fg, Some(theme::CURSOR));
        assert_eq!(lines[1].spans[0].content.as_ref(), "▌");
        assert_eq!(lines[1].spans[0].style.fg, Some(theme::CURSOR));
        // spans[1] is the old gutter, on the dark-red band with the light number.
        assert_eq!(lines[0].spans[1].style.bg, Some(theme::REMOVED_GUTTER_BG));
        assert_eq!(lines[0].spans[1].style.fg, Some(theme::REMOVED_GUTTER_FG));
        assert_eq!(lines[1].spans[1].style.bg, Some(theme::ADDED_GUTTER_BG));
        assert_eq!(lines[1].spans[1].style.fg, Some(theme::ADDED_GUTTER_FG));
    }

    #[test]
    fn run_lines_group_removals_before_additions() {
        // A run of modified rows is shown as every removal, then every addition —
        // not interleaved row by row.
        let run = vec![
            DiffRow::modified(1, 1, "a old", "a new", vec![], vec![]),
            DiffRow::modified(2, 2, "b old", "b new", vec![], vec![]),
        ];
        let lines = run_lines(
            &flat(&run),
            40,
            false,
            &Highlighter::new(),
            "rs",
            MIN_GUTTER,
            RunWindow {
                skip: 0,
                budget: 100,
            },
            &Palette::default(),
        );
        let texts: Vec<String> = lines.iter().map(text).collect();
        assert_eq!(texts.len(), 4);
        assert!(texts[0].contains("- a old"));
        assert!(texts[1].contains("- b old"));
        assert!(texts[2].contains("+ a new"));
        assert!(texts[3].contains("+ b new"));
    }

    #[test]
    fn run_lines_sort_removed_added_and_modified_into_two_groups() {
        // Pure removals, pure additions and modifications all sort into the two
        // groups (removals first), exercising each side's selector.
        let run = vec![
            DiffRow::removed(1, "drop me"),
            DiffRow::added(1, "fresh"),
            DiffRow::modified(2, 2, "was", "now", vec![], vec![]),
        ];
        let lines = run_lines(
            &flat(&run),
            40,
            false,
            &Highlighter::new(),
            "rs",
            MIN_GUTTER,
            RunWindow {
                skip: 0,
                budget: 100,
            },
            &Palette::default(),
        );
        let texts: Vec<String> = lines.iter().map(text).collect();
        assert!(texts[0].contains("- drop me"));
        assert!(texts[1].contains("- was"));
        assert!(texts[2].contains("+ fresh"));
        assert!(texts[3].contains("+ now"));
    }

    #[test]
    fn run_lines_skip_and_budget_bound_the_output() {
        let run = vec![
            DiffRow::removed(1, "r0"),
            DiffRow::removed(2, "r1"),
            DiffRow::added(1, "a0"),
            DiffRow::added(2, "a1"),
        ];
        // skip drops leading grouped sub-lines; budget caps how many are emitted.
        let lines = run_lines(
            &flat(&run),
            40,
            false,
            &Highlighter::new(),
            "rs",
            MIN_GUTTER,
            RunWindow { skip: 1, budget: 2 },
            &Palette::default(),
        );
        let texts: Vec<String> = lines.iter().map(text).collect();
        assert_eq!(texts.len(), 2);
        assert!(texts[0].contains("- r1")); // r0 skipped
        assert!(texts[1].contains("+ a0")); // budget stops before a1
    }

    #[test]
    fn focused_run_paints_the_gutter_band_with_its_accent() {
        // On the focused hunk a grouped removal carries the dark-red gutter band
        // across both gutters (the spans between the bar and the sign), with the
        // light-red number, and a cursor-coloured left bar.
        let run = vec![DiffRow::removed(4, "gone")];
        let lines = run_lines(
            &flat(&run),
            40,
            true,
            &Highlighter::new(),
            "rs",
            MIN_GUTTER,
            RunWindow {
                skip: 0,
                budget: 100,
            },
            &Palette::default(),
        );
        assert_eq!(lines[0].spans[0].style.fg, Some(theme::CURSOR)); // bar
        assert_eq!(lines[0].spans[1].style.bg, Some(theme::REMOVED_GUTTER_BG));
        assert_eq!(lines[0].spans[1].style.fg, Some(theme::REMOVED_GUTTER_FG));
        assert_eq!(lines[0].spans[2].style.bg, Some(theme::REMOVED_GUTTER_BG));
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
        let pal = Palette::default();
        // Banded (focused added): "+ " on the darker green gutter band, in the
        // light green sign foreground — distinct from the line band.
        let s = sign_span('+', CellTint::added(true, &pal), &pal);
        assert_eq!(s.content.as_ref(), "+ ");
        assert_eq!(s.style.fg, Some(theme::ADDED_GUTTER_FG));
        assert_eq!(s.style.bg, Some(theme::ADDED_GUTTER_BG));
        // Off-cursor added: readable green sign over the gutter band only.
        let s = sign_span('+', CellTint::added(false, &pal), &pal);
        assert_eq!(s.style.fg, Some(theme::ADDED_GUTTER_FG));
        assert_eq!(s.style.bg, Some(theme::ADDED_GUTTER_BG));
        // Context: neutral gutter colour.
        let s = sign_span(' ', CellTint::plain(), &pal);
        assert_eq!(s.style.fg, Some(theme::GUTTER));
    }

    #[test]
    fn unknown_extension_falls_back_without_panicking() {
        let lines = render(DiffRow::context(1, 1, "plain text"), 40, false);
        assert!(text(&lines[0]).contains("plain text"));
    }
}
