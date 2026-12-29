//! Shared cell primitives for the diff body: line-number gutters, soft-wrapped
//! styled text columns, syntax highlighting, and intra-line emphasis.
//!
//! Both the split ([`super::side`]) and inline ([`super::inline`]) layouts build
//! their rows from these primitives, so wrapping, colouring, and emphasis behave
//! identically in either view. The [`CellTint`] carried by a column is what
//! distinguishes the *current* hunk — rendered as a red/green colour band — from
//! the rest of the diff, which keeps plain coloured text. Every colour is drawn
//! from the active [`Palette`] threaded in by the caller, so the same code paints
//! any theme.

use ratatui::style::{Color, Modifier, Style};
use ratatui::text::Span;

use super::decisions::{class_accent, class_style};
use super::highlight::Highlighter;
use crate::model::{Margin, RowKind, Span as ChangeSpan};
use crate::theme::{self, Palette};

/// The minimum line-number gutter width (in digits).
pub const MIN_GUTTER: usize = 4;

/// How one text column is coloured. `fg = None` means "use syntax colours"
/// (context rows). `bg = Some` fills the whole column — text *and* trailing
/// padding — which is how the current hunk's changed lines become a band rather
/// than just coloured text. `gutter_bg`/`gutter_fg`, when set, paint the
/// line-number gutter (and, inline, the `-`/`+` sign) as a darker band beside
/// the line. `emphasis = Some` is the background patch that marks the intra-line
/// changed characters — "the actual change" — while keeping syntax text above it.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct CellTint {
    pub fg: Option<Color>,
    pub bg: Option<Color>,
    pub gutter_bg: Option<Color>,
    pub gutter_fg: Option<Color>,
    pub emphasis: Option<Color>,
    /// The line starts inside a block comment opened on an earlier line.
    pub in_comment: bool,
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
            in_comment: false,
        }
    }

    /// Mark the column's line as starting inside a block comment (or not).
    pub fn in_comment(self, in_comment: bool) -> CellTint {
        CellTint { in_comment, ..self }
    }

    /// An added cell. Banded themes use a dark green line background with syntax
    /// colours left intact above it only on the focused hunk; non-focused hunks
    /// keep the text unbanded and mark just the gutter/sign, carrying no
    /// per-character emphasis. Changed characters on the focused hunk take a
    /// lighter green emphasis patch.
    ///
    /// Under a `flat` palette (the `minimal` theme) there are no bands or patches:
    /// just coloured text. The focused hunk reads as the brighter `added_emphasis`
    /// shade with bold + underline on its changed chars (the `emphasis` marker,
    /// applied in [`char_style`]); a non-focused hunk is the dimmer `added` shade,
    /// flat. Focus is reinforced by the cursor bar.
    pub fn added(on_cursor: bool, palette: &Palette) -> CellTint {
        if palette.flat {
            return CellTint {
                fg: Some(if on_cursor {
                    palette.added_emphasis
                } else {
                    palette.added
                }),
                bg: None,
                gutter_bg: None,
                gutter_fg: None,
                emphasis: on_cursor.then_some(palette.added_emphasis),
                in_comment: false,
            };
        }
        if on_cursor {
            CellTint {
                fg: None,
                bg: Some(palette.added_bg),
                gutter_bg: Some(palette.added_gutter_bg),
                gutter_fg: Some(palette.added_gutter_fg),
                emphasis: Some(palette.added_emphasis),
                in_comment: false,
            }
        } else {
            CellTint {
                fg: None,
                bg: None,
                gutter_bg: Some(palette.added_gutter_bg),
                gutter_fg: Some(palette.added_gutter_fg),
                // No patch: the word-level emphasis rides on the line band, and
                // a non-focused hunk has none.
                emphasis: None,
                in_comment: false,
            }
        }
    }

    /// A removed cell — the red counterpart of [`CellTint::added`].
    pub fn removed(on_cursor: bool, palette: &Palette) -> CellTint {
        if palette.flat {
            return CellTint {
                fg: Some(if on_cursor {
                    palette.removed_emphasis
                } else {
                    palette.removed
                }),
                bg: None,
                gutter_bg: None,
                gutter_fg: None,
                emphasis: on_cursor.then_some(palette.removed_emphasis),
                in_comment: false,
            };
        }
        if on_cursor {
            CellTint {
                fg: None,
                bg: Some(palette.removed_bg),
                gutter_bg: Some(palette.removed_gutter_bg),
                gutter_fg: Some(palette.removed_gutter_fg),
                emphasis: Some(palette.removed_emphasis),
                in_comment: false,
            }
        } else {
            CellTint {
                fg: None,
                bg: None,
                gutter_bg: Some(palette.removed_gutter_bg),
                gutter_fg: Some(palette.removed_gutter_fg),
                // No patch, as on the added side.
                emphasis: None,
                in_comment: false,
            }
        }
    }
}

/// The `(old_side, new_side)` column tints for a row, given its kind and whether
/// it sits in the focused hunk.
pub fn row_tints(kind: RowKind, on_cursor: bool, palette: &Palette) -> (CellTint, CellTint) {
    match kind {
        RowKind::Context => (CellTint::plain(), CellTint::plain()),
        RowKind::Added => (CellTint::plain(), CellTint::added(on_cursor, palette)),
        RowKind::Removed => (CellTint::removed(on_cursor, palette), CellTint::plain()),
        RowKind::Modified => (
            CellTint::removed(on_cursor, palette),
            CellTint::added(on_cursor, palette),
        ),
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
    palette: &Palette,
) -> Vec<Vec<Span<'static>>> {
    let chars: Vec<char> = text.chars().collect();
    if chars.is_empty() {
        return vec![blank_cell(col_width, tint.bg, palette)];
    }
    // Per-character syntax colours, always — even when the line has a tint, so
    // comment characters can be dimmed below the surrounding code on a band too.
    let colors = highlighter.char_colors(ext, text, tint.in_comment);
    let styles: Vec<Style> = (0..chars.len())
        .map(|i| char_style(i, tint, &colors, emphasis, palette))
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
            palette,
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
    palette: &Palette,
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
            pad_style(bg, palette),
        ));
    }
    spans
}

fn char_style(
    i: usize,
    tint: CellTint,
    colors: &[Option<Color>],
    emphasis: &[ChangeSpan],
    palette: &Palette,
) -> Style {
    let emphasized = in_span(i, emphasis);
    let syntax = colors.get(i).copied().flatten();
    // Comments are dimmed below the surrounding code (the highlighter marks them
    // with the [`theme::COMMENT`] sentinel). They recede to the comment colour on
    // context lines and — for the banded themes — on tinted lines too, where the
    // band still carries the diff signal; there they take lighter shades, since
    // the context grey sinks into the band and vanishes on the patch. Under a `flat` palette there is no band,
    // so a comment on a changed line takes the line's diff colour instead of
    // greying out (otherwise a comment-only add/remove would read as context).
    let color = if syntax == Some(theme::COMMENT) {
        if palette.flat {
            tint.fg.unwrap_or(palette.comment)
        } else if tint.bg.is_none() {
            palette.comment
        } else if emphasized {
            palette.comment_on_emphasis
        } else {
            palette.comment_on_band
        }
    } else {
        match tint.fg {
            Some(c) => c,
            None => syntax.unwrap_or(palette.context),
        }
    };
    let mut style = Style::default().fg(color);
    if let Some(bg) = tint.bg {
        style = style.bg(bg);
    }
    // Banded themes keep syntax colours above both the line band and the
    // slightly lighter word-level emphasis patch.
    if emphasized && !palette.flat {
        if let Some(accent) = tint.emphasis {
            if tint.bg.is_some() {
                style = style.bg(accent);
            }
        }
    }
    // Flat themes mark the changed characters with underline + bold in place of
    // an emphasis patch — but only on the focused hunk (where `emphasis` is set),
    // so a non-focused hunk stays one flat colour.
    if emphasized && palette.flat && tint.emphasis.is_some() {
        style = style.add_modifier(Modifier::BOLD | Modifier::UNDERLINED);
    }
    style
}

fn in_span(i: usize, spans: &[ChangeSpan]) -> bool {
    spans.iter().any(|s| i >= s.start && i < s.end)
}

/// A full-width blank column, optionally carrying a band background.
pub fn blank_cell(col_width: usize, bg: Option<Color>, palette: &Palette) -> Vec<Span<'static>> {
    vec![Span::styled(" ".repeat(col_width), pad_style(bg, palette))]
}

/// Style for padding/blank space: the band background when present, else the
/// neutral gutter colour.
fn pad_style(bg: Option<Color>, palette: &Palette) -> Style {
    match bg {
        Some(b) => Style::default().bg(b),
        None => gutter_style(palette),
    }
}

/// The neutral style for gutters, separators, and padding.
pub fn gutter_style(palette: &Palette) -> Style {
    Style::default().fg(palette.gutter)
}

/// Style for a line-number gutter. On the focused hunk's changed sides the
/// gutter sits on its own darker band (`gutter_bg`) with a light number
/// (`gutter_fg`); elsewhere it is the neutral gutter colour. `gutter_bg` with
/// no `gutter_fg` falls back to a light, readable foreground.
pub fn gutter_band_style(
    gutter_bg: Option<Color>,
    gutter_fg: Option<Color>,
    palette: &Palette,
) -> Style {
    match gutter_bg {
        Some(b) => Style::default()
            .fg(gutter_fg.unwrap_or(palette.highlight_fg))
            .bg(b),
        None => gutter_style(palette),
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

/// Cells a present margin takes: a bookmark's letter, spaced, and its tip.
pub const MARGIN_WIDTH: usize = 4;

/// The margin beside one visual line. A bookmark is a filled arrow, pointing at
/// the line, with the letter of its class on it. A bar below it runs along the
/// other lines the decision covers.
pub fn margin_spans(margin: Margin, palette: &Palette) -> Vec<Span<'static>> {
    match margin {
        Margin::Absent => Vec::new(),
        Margin::Blank => vec![Span::raw(" ".repeat(MARGIN_WIDTH))],
        Margin::Run(class) => vec![
            Span::styled("▌", Style::default().fg(class_accent(class, palette).bg)),
            Span::raw(" ".repeat(MARGIN_WIDTH - 1)),
        ],
        Margin::Bookmark(class) => {
            vec![
                Span::styled(format!(" {} ", class.mark()), class_style(class, palette)),
                Span::styled(
                    palette.bookmark_tip.to_string(),
                    Style::default().fg(class_accent(class, palette).bg),
                ),
            ]
        }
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
        let pal = Palette::default();
        // Off-cursor: changed cells keep syntax-coloured text unbanded, with
        // only the gutters/signs tinted so they recede behind the focused hunk.
        let (o, n) = row_tints(RowKind::Modified, false, &pal);
        assert_eq!(o.fg, None);
        assert_eq!(o.bg, None);
        assert_eq!(o.gutter_bg, Some(theme::REMOVED_GUTTER_BG));
        assert_eq!(n.fg, None);
        assert_eq!(n.bg, None);
        assert_eq!(n.gutter_bg, Some(theme::ADDED_GUTTER_BG));

        // On-cursor: changed cells use syntax-over-band treatment.
        let (o, n) = row_tints(RowKind::Modified, true, &pal);
        assert_eq!(o.bg, Some(theme::REMOVED_BG));
        assert_eq!(n.bg, Some(theme::ADDED_BG));
        assert_eq!(o.fg, None);

        // Added/removed blank the opposite side; context is plain both sides.
        assert_eq!(row_tints(RowKind::Added, true, &pal).0, CellTint::plain());
        assert_eq!(row_tints(RowKind::Removed, true, &pal).1, CellTint::plain());
        let (o, n) = row_tints(RowKind::Context, true, &pal);
        assert_eq!((o, n), (CellTint::plain(), CellTint::plain()));
    }

    #[test]
    fn empty_text_yields_a_single_blank_line_carrying_the_band() {
        let pal = Palette::default();
        let hl = Highlighter::new();
        // Plain empty cell → neutral padding.
        let plain = cell_lines("", CellTint::plain(), &[], &hl, "rs", 5, &pal);
        assert_eq!(plain.len(), 1);
        assert_eq!(text(&plain[0]), "     ");
        assert_eq!(plain[0][0].style.bg, None);
        // A banded empty cell (e.g. a blank added line in the focused hunk)
        // still paints its full-width background.
        let banded = cell_lines("", CellTint::added(true, &pal), &[], &hl, "rs", 5, &pal);
        assert_eq!(banded[0][0].style.bg, Some(theme::ADDED_BG));
    }

    #[test]
    fn banded_cell_backs_text_and_padding() {
        let pal = Palette::default();
        let hl = Highlighter::new();
        let lines = cell_lines("hi", CellTint::removed(true, &pal), &[], &hl, "rs", 6, &pal);
        assert_eq!(lines.len(), 1);
        // Every span on the line carries the removed band background.
        assert!(lines[0]
            .iter()
            .all(|s| s.style.bg == Some(theme::REMOVED_BG)));
        assert!(text(&lines[0]).starts_with("hi"));
    }

    #[test]
    fn context_cell_is_syntax_coloured_without_a_band() {
        let pal = Palette::default();
        let hl = Highlighter::new();
        let lines = cell_lines("let x = 1;", CellTint::plain(), &[], &hl, "rs", 20, &pal);
        assert!(lines[0].iter().all(|s| s.style.bg.is_none()));
        assert!(text(&lines[0]).contains("let x = 1;"));
    }

    #[test]
    fn nonfocused_change_keeps_syntax_unbanded() {
        let pal = Palette::default();
        let hl = Highlighter::new();
        // On a NON-focused added line, syntax remains visible without a line
        // band or word patch so the focused hunk is easier to find.
        let added = cell_lines(
            "abc",
            CellTint::added(false, &pal),
            &[ModelSpan::new(1, 2)],
            &hl,
            "rs",
            8,
            &pal,
        );
        let textual: Vec<_> = added[0]
            .iter()
            .filter(|s| !s.content.trim().is_empty())
            .collect();
        assert!(textual.iter().all(|s| s.style.bg.is_none()));
        assert!(textual.iter().any(|s| s.style.fg.is_some()));
        assert!(textual
            .iter()
            .all(|s| !s.style.add_modifier.contains(Modifier::UNDERLINED)));
        assert!(textual
            .iter()
            .all(|s| !s.style.add_modifier.contains(Modifier::BOLD)));
    }

    #[test]
    fn emphasis_shows_only_on_the_focused_band() {
        let pal = Palette::default();
        let hl = Highlighter::new();
        // Non-focused removed side: syntax remains unbanded and unpatched.
        let removed = cell_lines(
            "abc",
            CellTint::removed(false, &pal),
            &[ModelSpan::new(1, 2)],
            &hl,
            "rs",
            8,
            &pal,
        );
        let textual: Vec<_> = removed[0]
            .iter()
            .filter(|s| !s.content.trim().is_empty())
            .collect();
        assert!(textual.iter().all(|s| s.style.bg.is_none()));
        assert!(textual.iter().any(|s| s.style.fg.is_some()));

        // In the focused band the patch replaces the band background under the
        // changed char, while neighbouring chars keep the band.
        let banded = cell_lines(
            "abc",
            CellTint::added(true, &pal),
            &[ModelSpan::new(1, 2)],
            &hl,
            "rs",
            8,
            &pal,
        );
        let b = banded[0]
            .iter()
            .find(|s| s.content.as_ref() == "b")
            .unwrap();
        assert_eq!(b.style.bg, Some(theme::ADDED_EMPHASIS));
        assert_ne!(b.style.fg, Some(theme::HIGHLIGHT_FG));
        assert!(b.style.fg.is_some());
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
        let pal = Palette::default();
        let hl = Highlighter::new();
        let lines = cell_lines(
            "abc",
            CellTint::plain(),
            &[ModelSpan::new(1, 2)],
            &hl,
            "rs",
            8,
            &pal,
        );
        assert!(lines[0].iter().all(|s| s.style.bg.is_none()));
    }

    #[test]
    fn long_text_wraps_into_multiple_padded_lines() {
        let pal = Palette::default();
        let hl = Highlighter::new();
        let lines = cell_lines("abcdefghij", CellTint::plain(), &[], &hl, "rs", 4, &pal);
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
        let pal = Palette::default();
        assert_eq!(blank_cell(3, None, &pal)[0].style.bg, None);
        assert_eq!(
            blank_cell(3, Some(theme::ADDED_BG), &pal)[0].style.bg,
            Some(theme::ADDED_BG)
        );
    }

    #[test]
    fn cell_tint_traits_are_exercised() {
        let pal = Palette::default();
        let t = CellTint::added(true, &pal);
        assert_eq!(t, t);
        assert_ne!(t, CellTint::plain());
        assert!(!format!("{t:?}").is_empty());
    }

    #[test]
    fn focused_tints_carry_a_gutter_band_and_accent() {
        let pal = Palette::default();
        // Changed cells gain a darker gutter band with a light number/sign
        // foreground. Focused cells also carry a full line band; off-cursor
        // cells keep only this gutter/sign accent.
        assert_eq!(
            CellTint::added(true, &pal).gutter_bg,
            Some(theme::ADDED_GUTTER_BG)
        );
        assert_eq!(
            CellTint::added(true, &pal).gutter_fg,
            Some(theme::ADDED_GUTTER_FG)
        );
        assert_eq!(
            CellTint::removed(true, &pal).gutter_bg,
            Some(theme::REMOVED_GUTTER_BG)
        );
        assert_eq!(
            CellTint::removed(true, &pal).gutter_fg,
            Some(theme::REMOVED_GUTTER_FG)
        );
        assert_eq!(CellTint::added(false, &pal).bg, None);
        assert_eq!(
            CellTint::added(false, &pal).gutter_bg,
            Some(theme::ADDED_GUTTER_BG)
        );
        assert_eq!(
            CellTint::removed(false, &pal).gutter_bg,
            Some(theme::REMOVED_GUTTER_BG)
        );
        assert_eq!(CellTint::plain().gutter_bg, None);
        assert_eq!(CellTint::plain().gutter_fg, None);
        // Under a banded palette the emphasis patch rides on the line band, so
        // only the focused hunk carries one; non-focused and context cells have
        // nothing to emphasise.
        assert_eq!(
            CellTint::added(true, &pal).emphasis,
            Some(theme::ADDED_EMPHASIS)
        );
        assert_eq!(CellTint::added(false, &pal).emphasis, None);
        assert_eq!(
            CellTint::removed(true, &pal).emphasis,
            Some(theme::REMOVED_EMPHASIS)
        );
        assert_eq!(CellTint::removed(false, &pal).emphasis, None);
        assert_eq!(CellTint::plain().emphasis, None);
    }

    #[test]
    fn gutter_band_style_tracks_the_band() {
        let pal = Palette::default();
        // No band → neutral gutter colour.
        let neutral = gutter_band_style(None, None, &pal);
        assert_eq!(neutral.fg, Some(theme::GUTTER));
        assert_eq!(neutral.bg, None);
        // A gutter band → the gutter foreground over the gutter background, so
        // the line number reads on its own darker band beside the line band.
        let banded = gutter_band_style(
            Some(theme::ADDED_GUTTER_BG),
            Some(theme::ADDED_GUTTER_FG),
            &pal,
        );
        assert_eq!(banded.fg, Some(theme::ADDED_GUTTER_FG));
        assert_eq!(banded.bg, Some(theme::ADDED_GUTTER_BG));
        // A band with no fg falls back to a light, readable foreground.
        let no_accent = gutter_band_style(Some(theme::REMOVED_GUTTER_BG), None, &pal);
        assert_eq!(no_accent.fg, Some(theme::HIGHLIGHT_FG));
    }

    #[test]
    fn comments_recede_on_a_focused_band() {
        let pal = Palette::default();
        // A focused added line whose entire text is a comment: the comment chars
        // take the band's comment shade, and a lighter one on the changed word.
        let hl = Highlighter::new();
        let lines = cell_lines(
            "// banded comment",
            CellTint::added(true, &pal),
            &[ModelSpan::new(3, 9)],
            &hl,
            "rs",
            30,
            &pal,
        );
        let textual: Vec<_> = lines[0]
            .iter()
            .filter(|s| !s.content.trim().is_empty())
            .collect();
        let styles: Vec<_> = textual.iter().map(|s| (s.style.fg, s.style.bg)).collect();
        let band = (Some(theme::COMMENT_ON_BAND), Some(theme::ADDED_BG));
        let patch = (
            Some(theme::COMMENT_ON_EMPHASIS),
            Some(theme::ADDED_EMPHASIS),
        );
        assert_eq!(styles, [band, patch, band]);
        // An off-cursor removed comment is also dimmed (instead of all-red).
        let lines = cell_lines(
            "// drifting",
            CellTint::removed(false, &pal),
            &[],
            &hl,
            "rs",
            30,
            &pal,
        );
        let textual: Vec<_> = lines[0]
            .iter()
            .filter(|s| !s.content.trim().is_empty())
            .collect();
        assert!(textual.iter().all(|s| s.style.fg == Some(theme::COMMENT)));
    }

    #[test]
    fn a_non_default_palette_recolours_the_same_geometry() {
        // The noir palette repaints context text and the focused added band in
        // its greys, proving colours come from the threaded palette, not consts.
        let pal = Palette::noir();
        let hl = Highlighter::new();
        let added = cell_lines("hi", CellTint::added(true, &pal), &[], &hl, "rs", 6, &pal);
        assert!(added[0].iter().all(|s| s.style.bg == Some(pal.added_bg)));
        assert_ne!(pal.added_bg, theme::ADDED_BG);
    }

    #[test]
    fn flat_palette_differentiates_focused_and_unfocused_hunks() {
        // The minimal (flat) theme paints no backgrounds. It still distinguishes
        // the focused hunk: brighter text with bold + underline on the changed
        // chars; a non-focused hunk is the dimmer shade, flat.
        let pal = Palette::minimal();
        assert!(pal.flat);
        let hl = Highlighter::new();

        // Focused: the brighter shade, emphasis marker set, no backgrounds.
        let foc = CellTint::added(true, &pal);
        assert_eq!(foc.fg, Some(pal.added_emphasis));
        assert_eq!((foc.bg, foc.gutter_bg, foc.gutter_fg), (None, None, None));
        assert!(foc.emphasis.is_some());
        // (removed side mirrors it.)
        let foc_rem = CellTint::removed(true, &pal);
        assert_eq!(foc_rem.fg, Some(pal.removed_emphasis));
        assert!(foc_rem.emphasis.is_some());

        let lines = cell_lines("abc", foc, &[ModelSpan::new(1, 2)], &hl, "rs", 8, &pal);
        assert!(lines[0].iter().all(|s| s.style.bg.is_none()));
        let b = lines[0].iter().find(|s| s.content.as_ref() == "b").unwrap();
        assert_eq!(b.style.fg, Some(pal.added_emphasis));
        assert!(b.style.add_modifier.contains(Modifier::BOLD));
        assert!(b.style.add_modifier.contains(Modifier::UNDERLINED));
        let a = lines[0].iter().find(|s| s.content.as_ref() == "a").unwrap();
        assert!(!a.style.add_modifier.contains(Modifier::BOLD));

        // Non-focused: dimmer shade, flat — the changed char is NOT singled out,
        // so the run collapses to one plain span with no bold/underline.
        let unf = CellTint::removed(false, &pal);
        assert_eq!(unf.fg, Some(pal.removed));
        assert_eq!(
            (unf.bg, unf.gutter_bg, unf.gutter_fg, unf.emphasis),
            (None, None, None, None)
        );
        let lines = cell_lines("abc", unf, &[ModelSpan::new(1, 2)], &hl, "rs", 8, &pal);
        let textual: Vec<_> = lines[0]
            .iter()
            .filter(|s| !s.content.trim().is_empty())
            .collect();
        assert_eq!(textual.len(), 1);
        assert_eq!(textual[0].style.fg, Some(pal.removed));
        assert!(!textual[0].style.add_modifier.contains(Modifier::BOLD));
        assert!(!textual[0].style.add_modifier.contains(Modifier::UNDERLINED));
    }

    #[test]
    fn flat_comments_recede_on_context_but_take_the_diff_colour_on_changes() {
        // Under the flat (minimal) theme a comment greys out on a context line,
        // but on a changed line — where there is no band — it takes the line's
        // diff colour so the change is still visible.
        let pal = Palette::minimal();
        let hl = Highlighter::new();
        let nonblank = |spans: &[Span<'static>]| -> Vec<Span<'static>> {
            spans
                .iter()
                .filter(|s| !s.content.trim().is_empty())
                .cloned()
                .collect()
        };

        let ctx = cell_lines("// c", CellTint::plain(), &[], &hl, "rs", 8, &pal);
        assert!(nonblank(&ctx[0])
            .iter()
            .all(|s| s.style.fg == Some(pal.comment)));

        let added = cell_lines(
            "// c",
            CellTint::added(false, &pal),
            &[],
            &hl,
            "rs",
            8,
            &pal,
        );
        assert!(nonblank(&added[0])
            .iter()
            .all(|s| s.style.fg == Some(pal.added)));
    }

    #[test]
    fn emphasis_without_a_line_band_adds_no_patch() {
        // The banded themes only set `emphasis` on a banded line, but a tint
        // with an emphasis and no band must not paint a lone patch either.
        let pal = Palette::default();
        let tint = CellTint {
            emphasis: Some(pal.added_emphasis),
            ..CellTint::plain()
        };
        let style = char_style(0, tint, &[], &[ModelSpan::new(0, 1)], &pal);
        assert_eq!(style.bg, None);
    }
}
