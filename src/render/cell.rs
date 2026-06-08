//! Shared cell primitives for the diff body: line-number gutters, soft-wrapped
//! styled text columns, syntax highlighting, and intra-line emphasis.
//!
//! Both the split ([`super::side`]) and inline ([`super::inline`]) layouts build
//! their rows from these primitives, so wrapping, colouring, and emphasis behave
//! identically in either view. The [`CellTint`] carried by a column is what
//! distinguishes the *current* hunk — rendered as a red/green colour band — from
//! the rest of the diff, which keeps plain coloured text.

use ratatui::style::{Color, Style};
use ratatui::text::Span;

use super::highlight::Highlighter;
use crate::model::{RowKind, Span as ChangeSpan};
use crate::theme;

/// The minimum line-number gutter width (in digits).
pub const MIN_GUTTER: usize = 4;

/// How one text column is coloured. `fg = None` means "use syntax colours"
/// (context rows). `bg = Some` fills the whole column — text *and* trailing
/// padding — which is how the current hunk's changed lines become a band rather
/// than just coloured text. `gutter_bg`/`gutter_fg`, when set, paint the
/// line-number gutter (and, inline, the `-`/`+` sign) as a darker band beside
/// the line. `emphasis = Some` is the background patch that marks the intra-line
/// changed characters — "the actual change" — under neutral text.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct CellTint {
    pub fg: Option<Color>,
    pub bg: Option<Color>,
    pub gutter_bg: Option<Color>,
    pub gutter_fg: Option<Color>,
    pub emphasis: Option<Color>,
}

impl CellTint {
    /// Context text: syntax-coloured, no band, no gutter accent, nothing to
    /// emphasise.
    pub fn plain() -> CellTint {
        CellTint {
            fg: None,
            bg: None,
            gutter_bg: None,
            gutter_fg: None,
            emphasis: None,
        }
    }

    /// An added cell. In the focused hunk the line is a green band with neutral
    /// text, the gutter+sign sit on a darker green band with a very light green
    /// number/sign, and the changed characters take the added emphasis patch.
    /// Off-cursor it keeps the plain green-on-default text of the wider diff,
    /// still emphasising its changed characters.
    pub fn added(on_cursor: bool) -> CellTint {
        if on_cursor {
            CellTint {
                fg: Some(theme::HIGHLIGHT_FG),
                bg: Some(theme::ADDED_BG),
                gutter_bg: Some(theme::ADDED_GUTTER_BG),
                gutter_fg: Some(theme::ADDED_GUTTER_FG),
                emphasis: Some(theme::ADDED_EMPHASIS),
            }
        } else {
            CellTint {
                fg: Some(theme::ADDED),
                bg: None,
                gutter_bg: None,
                gutter_fg: None,
                emphasis: Some(theme::ADDED_EMPHASIS),
            }
        }
    }

    /// A removed cell — the red counterpart of [`CellTint::added`].
    pub fn removed(on_cursor: bool) -> CellTint {
        if on_cursor {
            CellTint {
                fg: Some(theme::HIGHLIGHT_FG),
                bg: Some(theme::REMOVED_BG),
                gutter_bg: Some(theme::REMOVED_GUTTER_BG),
                gutter_fg: Some(theme::REMOVED_GUTTER_FG),
                emphasis: Some(theme::REMOVED_EMPHASIS),
            }
        } else {
            CellTint {
                fg: Some(theme::REMOVED),
                bg: None,
                gutter_bg: None,
                gutter_fg: None,
                emphasis: Some(theme::REMOVED_EMPHASIS),
            }
        }
    }
}

/// The `(old_side, new_side)` column tints for a row, given its kind and whether
/// it sits in the focused hunk.
pub fn row_tints(kind: RowKind, on_cursor: bool) -> (CellTint, CellTint) {
    match kind {
        RowKind::Context => (CellTint::plain(), CellTint::plain()),
        RowKind::Added => (CellTint::plain(), CellTint::added(on_cursor)),
        RowKind::Removed => (CellTint::removed(on_cursor), CellTint::plain()),
        RowKind::Modified => (CellTint::removed(on_cursor), CellTint::added(on_cursor)),
    }
}

/// Build the wrapped, styled spans for one text column. Each returned inner
/// `Vec` is one visual line, already padded to `col_width`.
pub fn cell_lines(
    text: &str,
    tint: CellTint,
    emphasis: &[ChangeSpan],
    highlighter: &Highlighter,
    ext: &str,
    col_width: usize,
) -> Vec<Vec<Span<'static>>> {
    let chars: Vec<char> = text.chars().collect();
    if chars.is_empty() {
        return vec![blank_cell(col_width, tint.bg)];
    }
    // Per-character syntax colours, always — even when the line has a tint, so
    // comment characters can be dimmed below the surrounding code on a band too.
    let colors = highlighter.char_colors(ext, text);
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
            tint.bg,
        ));
        start = end;
    }
    lines
}

/// Group a chunk's characters into spans of equal style, padded to `col_width`.
/// The padding carries the column's band background so it stays rectangular.
fn group_spans(
    chars: &[char],
    styles: &[Style],
    col_width: usize,
    bg: Option<Color>,
) -> Vec<Span<'static>> {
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
            pad_style(bg),
        ));
    }
    spans
}

fn char_style(
    i: usize,
    tint: CellTint,
    colors: &[Option<Color>],
    emphasis: &[ChangeSpan],
) -> Style {
    // The intra-line change is marked by a darker background patch (the column's
    // emphasis colour) under neutral text — not a foreground colour or underline.
    if in_span(i, emphasis) {
        if let Some(patch) = tint.emphasis {
            return Style::default().fg(theme::HIGHLIGHT_FG).bg(patch);
        }
    }
    let syntax = colors.get(i).copied().flatten();
    // Comments are dimmed below the surrounding code, on context *and* tinted
    // lines (so they recede on green/red bands too).
    let color = if syntax == Some(theme::COMMENT) {
        theme::COMMENT
    } else {
        match tint.fg {
            Some(c) => c,
            None => syntax.unwrap_or(theme::CONTEXT),
        }
    };
    let mut style = Style::default().fg(color);
    if let Some(bg) = tint.bg {
        style = style.bg(bg);
    }
    style
}

fn in_span(i: usize, spans: &[ChangeSpan]) -> bool {
    spans.iter().any(|s| i >= s.start && i < s.end)
}

/// A full-width blank column, optionally carrying a band background.
pub fn blank_cell(col_width: usize, bg: Option<Color>) -> Vec<Span<'static>> {
    vec![Span::styled(" ".repeat(col_width), pad_style(bg))]
}

/// Style for padding/blank space: the band background when present, else the
/// neutral gutter colour.
fn pad_style(bg: Option<Color>) -> Style {
    match bg {
        Some(b) => Style::default().bg(b),
        None => gutter_style(),
    }
}

/// The neutral style for gutters, separators, and padding.
pub fn gutter_style() -> Style {
    Style::default().fg(theme::GUTTER)
}

/// Style for a line-number gutter. On the focused hunk's changed sides the
/// gutter sits on its own darker band (`gutter_bg`) with a light number
/// (`gutter_fg`); elsewhere it is the neutral gutter colour. `gutter_bg` with
/// no `gutter_fg` falls back to a light, readable foreground.
pub fn gutter_band_style(gutter_bg: Option<Color>, gutter_fg: Option<Color>) -> Style {
    match gutter_bg {
        Some(b) => Style::default()
            .fg(gutter_fg.unwrap_or(theme::HIGHLIGHT_FG))
            .bg(b),
        None => gutter_style(),
    }
}

/// A line-number gutter ("…NNNN "), or blank when the side is absent. Width is
/// `gutter_w` digits plus a trailing space, sized to the file's largest number.
pub fn gutter(lineno: Option<u32>, gutter_w: usize) -> String {
    match lineno {
        Some(n) => format!("{n:>gutter_w$} "),
        None => blank_gutter(gutter_w),
    }
}

/// A blank gutter of the same width as [`gutter`].
pub fn blank_gutter(gutter_w: usize) -> String {
    " ".repeat(gutter_w + 1)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::model::Span as ModelSpan;
    use ratatui::style::Modifier;

    fn text(spans: &[Span]) -> String {
        spans.iter().map(|s| s.content.as_ref()).collect()
    }

    #[test]
    fn row_tints_map_kind_and_focus() {
        // Off-cursor: changed cells are plain coloured text (no band).
        let (o, n) = row_tints(RowKind::Modified, false);
        assert_eq!(o.fg, Some(theme::REMOVED));
        assert_eq!(o.bg, None);
        assert_eq!(n.fg, Some(theme::ADDED));
        assert_eq!(n.bg, None);

        // On-cursor: changed cells become red/green bands with neutral text.
        let (o, n) = row_tints(RowKind::Modified, true);
        assert_eq!(o.bg, Some(theme::REMOVED_BG));
        assert_eq!(n.bg, Some(theme::ADDED_BG));
        assert_eq!(o.fg, Some(theme::HIGHLIGHT_FG));

        // Added/removed blank the opposite side; context is plain both sides.
        assert_eq!(row_tints(RowKind::Added, true).0, CellTint::plain());
        assert_eq!(row_tints(RowKind::Removed, true).1, CellTint::plain());
        let (o, n) = row_tints(RowKind::Context, true);
        assert_eq!((o, n), (CellTint::plain(), CellTint::plain()));
    }

    #[test]
    fn empty_text_yields_a_single_blank_line_carrying_the_band() {
        let hl = Highlighter::new();
        // Plain empty cell → neutral padding.
        let plain = cell_lines("", CellTint::plain(), &[], &hl, "rs", 5);
        assert_eq!(plain.len(), 1);
        assert_eq!(text(&plain[0]), "     ");
        assert_eq!(plain[0][0].style.bg, None);
        // A banded empty cell (e.g. a blank added line in the focused hunk)
        // still paints its full-width background.
        let banded = cell_lines("", CellTint::added(true), &[], &hl, "rs", 5);
        assert_eq!(banded[0][0].style.bg, Some(theme::ADDED_BG));
    }

    #[test]
    fn banded_cell_backs_text_and_padding() {
        let hl = Highlighter::new();
        let lines = cell_lines("hi", CellTint::removed(true), &[], &hl, "rs", 6);
        assert_eq!(lines.len(), 1);
        // Every span on the line carries the removed band background.
        assert!(lines[0]
            .iter()
            .all(|s| s.style.bg == Some(theme::REMOVED_BG)));
        assert!(text(&lines[0]).starts_with("hi"));
    }

    #[test]
    fn context_cell_is_syntax_coloured_without_a_band() {
        let hl = Highlighter::new();
        let lines = cell_lines("let x = 1;", CellTint::plain(), &[], &hl, "rs", 20);
        assert!(lines[0].iter().all(|s| s.style.bg.is_none()));
        assert!(text(&lines[0]).contains("let x = 1;"));
    }

    #[test]
    fn emphasis_marks_the_change_with_a_background_patch() {
        let hl = Highlighter::new();
        // The "b" is the changed character: it gets a darker background patch in
        // the added-emphasis colour, neutral text, and no bold/underline.
        let added = cell_lines(
            "abc",
            CellTint::added(false),
            &[ModelSpan::new(1, 2)],
            &hl,
            "rs",
            8,
        );
        let b = added[0]
            .iter()
            .find(|s| s.content.as_ref() == "b")
            .expect("changed char sits in its own span");
        assert_eq!(b.style.bg, Some(theme::ADDED_EMPHASIS));
        assert_eq!(b.style.fg, Some(theme::HIGHLIGHT_FG));
        assert!(!b.style.add_modifier.contains(Modifier::UNDERLINED));
        assert!(!b.style.add_modifier.contains(Modifier::BOLD));
        // Surrounding (unchanged) characters keep the plain added text colour and
        // carry no patch.
        let a = added[0].iter().find(|s| s.content.as_ref() == "a").unwrap();
        assert_eq!(a.style.fg, Some(theme::ADDED));
        assert_eq!(a.style.bg, None);
    }

    #[test]
    fn emphasis_patch_overrides_the_band_and_works_off_cursor() {
        let hl = Highlighter::new();
        // Removed side: the patch is the removed-emphasis colour.
        let removed = cell_lines(
            "abc",
            CellTint::removed(false),
            &[ModelSpan::new(1, 2)],
            &hl,
            "rs",
            8,
        );
        let b = removed[0]
            .iter()
            .find(|s| s.content.as_ref() == "b")
            .unwrap();
        assert_eq!(b.style.bg, Some(theme::REMOVED_EMPHASIS));

        // In the focused band the patch replaces the band background under the
        // changed char, while neighbouring chars keep the band.
        let banded = cell_lines(
            "abc",
            CellTint::added(true),
            &[ModelSpan::new(1, 2)],
            &hl,
            "rs",
            8,
        );
        let b = banded[0]
            .iter()
            .find(|s| s.content.as_ref() == "b")
            .unwrap();
        assert_eq!(b.style.bg, Some(theme::ADDED_EMPHASIS));
        assert_eq!(b.style.fg, Some(theme::HIGHLIGHT_FG));
        let a = banded[0]
            .iter()
            .find(|s| s.content.as_ref() == "a")
            .unwrap();
        assert_eq!(a.style.bg, Some(theme::ADDED_BG));
    }

    #[test]
    fn emphasis_span_on_a_context_cell_is_ignored() {
        // Defensive: a context cell carries no emphasis colour, so an emphasis
        // span (which never occurs there in practice) paints no patch.
        let hl = Highlighter::new();
        let lines = cell_lines(
            "abc",
            CellTint::plain(),
            &[ModelSpan::new(1, 2)],
            &hl,
            "rs",
            8,
        );
        assert!(lines[0].iter().all(|s| s.style.bg.is_none()));
    }

    #[test]
    fn long_text_wraps_into_multiple_padded_lines() {
        let hl = Highlighter::new();
        let lines = cell_lines("abcdefghij", CellTint::plain(), &[], &hl, "rs", 4);
        assert_eq!(lines.len(), 3); // 4 + 4 + 2
        assert_eq!(text(&lines[0]).chars().count(), 4);
        assert_eq!(text(&lines[2]).chars().count(), 4); // "ij" + 2 pad
    }

    #[test]
    fn gutter_renders_number_or_blank() {
        assert_eq!(gutter(Some(42), MIN_GUTTER), "  42 ");
        assert_eq!(gutter(None, MIN_GUTTER), "     ");
        assert_eq!(blank_gutter(MIN_GUTTER), "     ");
    }

    #[test]
    fn blank_cell_paints_band_or_neutral() {
        assert_eq!(blank_cell(3, None)[0].style.bg, None);
        assert_eq!(
            blank_cell(3, Some(theme::ADDED_BG))[0].style.bg,
            Some(theme::ADDED_BG)
        );
    }

    #[test]
    fn cell_tint_traits_are_exercised() {
        let t = CellTint::added(true);
        assert_eq!(t, t);
        assert_ne!(t, CellTint::plain());
        assert!(!format!("{t:?}").is_empty());
    }

    #[test]
    fn focused_tints_carry_a_gutter_band_and_accent() {
        // On the focused hunk the changed cells gain a darker gutter band with a
        // light number/sign foreground; off-cursor and context cells carry none.
        assert_eq!(
            CellTint::added(true).gutter_bg,
            Some(theme::ADDED_GUTTER_BG)
        );
        assert_eq!(
            CellTint::added(true).gutter_fg,
            Some(theme::ADDED_GUTTER_FG)
        );
        assert_eq!(
            CellTint::removed(true).gutter_bg,
            Some(theme::REMOVED_GUTTER_BG)
        );
        assert_eq!(
            CellTint::removed(true).gutter_fg,
            Some(theme::REMOVED_GUTTER_FG)
        );
        for off in [
            CellTint::added(false),
            CellTint::removed(false),
            CellTint::plain(),
        ] {
            assert_eq!(off.gutter_bg, None);
            assert_eq!(off.gutter_fg, None);
        }
        // The emphasis colour rides along on changed cells regardless of focus;
        // context cells have nothing to emphasise.
        assert_eq!(CellTint::added(true).emphasis, Some(theme::ADDED_EMPHASIS));
        assert_eq!(CellTint::added(false).emphasis, Some(theme::ADDED_EMPHASIS));
        assert_eq!(
            CellTint::removed(true).emphasis,
            Some(theme::REMOVED_EMPHASIS)
        );
        assert_eq!(
            CellTint::removed(false).emphasis,
            Some(theme::REMOVED_EMPHASIS)
        );
        assert_eq!(CellTint::plain().emphasis, None);
    }

    #[test]
    fn gutter_band_style_tracks_the_band() {
        // No band → neutral gutter colour.
        let neutral = gutter_band_style(None, None);
        assert_eq!(neutral.fg, Some(theme::GUTTER));
        assert_eq!(neutral.bg, None);
        // A gutter band → the gutter foreground over the gutter background, so
        // the line number reads on its own darker band beside the line band.
        let banded = gutter_band_style(Some(theme::ADDED_GUTTER_BG), Some(theme::ADDED_GUTTER_FG));
        assert_eq!(banded.fg, Some(theme::ADDED_GUTTER_FG));
        assert_eq!(banded.bg, Some(theme::ADDED_GUTTER_BG));
        // A band with no fg falls back to a light, readable foreground.
        let no_accent = gutter_band_style(Some(theme::REMOVED_GUTTER_BG), None);
        assert_eq!(no_accent.fg, Some(theme::HIGHLIGHT_FG));
    }

    #[test]
    fn comments_recede_on_a_focused_band() {
        // A focused added line whose entire text is a comment: the comment chars
        // are dimmed to COMMENT (not HIGHLIGHT_FG), still on the added band.
        let hl = Highlighter::new();
        let lines = cell_lines(
            "// banded comment",
            CellTint::added(true),
            &[],
            &hl,
            "rs",
            30,
        );
        let textual: Vec<_> = lines[0]
            .iter()
            .filter(|s| !s.content.trim().is_empty())
            .collect();
        assert!(textual.iter().all(|s| s.style.fg == Some(theme::COMMENT)));
        assert!(textual.iter().all(|s| s.style.bg == Some(theme::ADDED_BG)));
        // An off-cursor removed comment is also dimmed (instead of all-red).
        let lines = cell_lines("// drifting", CellTint::removed(false), &[], &hl, "rs", 30);
        let textual: Vec<_> = lines[0]
            .iter()
            .filter(|s| !s.content.trim().is_empty())
            .collect();
        assert!(textual.iter().all(|s| s.style.fg == Some(theme::COMMENT)));
    }
}
