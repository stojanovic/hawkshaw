//! The colour palettes. Three themes ship — `default`, `minimal`, and `noir` —
//! each a [`Palette`] of the same named slots. The renderer reads its colours
//! from a runtime `Palette` (carried by the app), so swapping themes is a data
//! change, not a code change. The standalone `const`s below define the `default`
//! scheme — a bright, high-contrast palette — and are the values
//! [`Palette::default`] is built from. [`COMMENT`] additionally doubles as the
//! sentinel the highlighter tags comment text with (an `Indexed` colour syntect
//! never emits, so it never collides), recoloured to the active palette's
//! comment slot at render time.

use ratatui::style::Color;
use serde::Deserialize;

/// Which of the shipped colour schemes is active. Selected via the config file
/// (`theme = "…"`); deserialises from the kebab-case names users write.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default, Deserialize)]
#[serde(rename_all = "kebab-case")]
pub enum Theme {
    /// The bright, high-contrast scheme: vivid red/green with colour bands on the
    /// focused hunk. `high-contrast` is accepted as an alias for this name.
    #[default]
    #[serde(alias = "high-contrast")]
    Default,
    /// High-contrast *text* with no background fills: coloured text only, the
    /// focused hunk marked by the cursor bar and intra-line changes by bold.
    Minimal,
    /// Black-and-white, film-noir styling: a greyscale ramp where the added /
    /// removed bands read by brightness rather than hue.
    Noir,
}

impl Theme {
    /// The concrete colour set for this theme.
    pub fn palette(self) -> Palette {
        match self {
            Theme::Default => Palette::default(),
            Theme::Minimal => Palette::minimal(),
            Theme::Noir => Palette::noir(),
        }
    }
}

/// A complete colour scheme: one [`Color`] per styling slot the renderer uses.
/// The field documentation mirrors the `const`s below; see those for the role
/// each slot plays. `flat` is the one non-colour knob: when set, the renderer
/// paints no background bands or emphasis patches — changed lines are coloured
/// text only (the `minimal` theme).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Palette {
    /// When `true`, suppress all diff background fills (line bands, gutter bands,
    /// intra-line emphasis patches); the renderer uses coloured text + bold
    /// instead. The header bar and overlays keep their backgrounds regardless.
    pub flat: bool,
    pub cursor: Color,
    pub gutter: Color,
    pub context: Color,
    pub comment: Color,
    /// Comments on the focused hunk's line band; unused under `flat`.
    pub comment_on_band: Color,
    /// Comments on the intra-line emphasis patch; unused under `flat`.
    pub comment_on_emphasis: Color,
    /// Non-focused changed-line text; read only under `flat` (see [`ADDED`]).
    pub added: Color,
    /// Non-focused changed-line text; read only under `flat` (see [`REMOVED`]).
    pub removed: Color,
    pub added_bg: Color,
    pub removed_bg: Color,
    pub added_gutter_bg: Color,
    pub added_gutter_fg: Color,
    pub removed_gutter_bg: Color,
    pub removed_gutter_fg: Color,
    pub added_emphasis: Color,
    pub removed_emphasis: Color,
    pub highlight_fg: Color,
    pub header_fg: Color,
    pub header_bg: Color,
    pub overlay_bg: Color,
    pub help_fg: Color,
    pub confirm_fg: Color,
    /// Decision classes, from the one that matters most to the least.
    pub answer: Accent,
    pub migrate: Accent,
    pub repair: Accent,
    pub undo: Accent,
    /// The point of a bookmark, drawn in the colour of its class.
    pub bookmark_tip: char,
}

impl Default for Palette {
    /// The `default` scheme — value-for-value the standalone `const`s (a bright,
    /// high-contrast palette with colour bands on the focused hunk).
    fn default() -> Palette {
        Palette {
            flat: false,
            cursor: CURSOR,
            gutter: GUTTER,
            context: CONTEXT,
            comment: COMMENT,
            comment_on_band: COMMENT_ON_BAND,
            comment_on_emphasis: COMMENT_ON_EMPHASIS,
            added: ADDED,
            removed: REMOVED,
            added_bg: ADDED_BG,
            removed_bg: REMOVED_BG,
            added_gutter_bg: ADDED_GUTTER_BG,
            added_gutter_fg: ADDED_GUTTER_FG,
            removed_gutter_bg: REMOVED_GUTTER_BG,
            removed_gutter_fg: REMOVED_GUTTER_FG,
            added_emphasis: ADDED_EMPHASIS,
            removed_emphasis: REMOVED_EMPHASIS,
            highlight_fg: HIGHLIGHT_FG,
            header_fg: HEADER_FG,
            header_bg: HEADER_BG,
            overlay_bg: OVERLAY_BG,
            help_fg: HELP_FG,
            confirm_fg: CONFIRM_FG,
            answer: ANSWER,
            migrate: MIGRATE,
            repair: REPAIR,
            undo: UNDO,
            bookmark_tip: TIP,
        }
    }
}

impl Palette {
    /// The `minimal` scheme: high-contrast *text* with no background fills. The
    /// `flat` flag tells the renderer to skip every band and emphasis patch, so
    /// changed lines are coloured text only. Focus is shown without a background:
    /// the **focused** hunk uses the brighter `*_emphasis` shade with bold +
    /// underline on the changed chars (plus the cursor bar), while a non-focused
    /// hunk uses the dimmer `added`/`removed` shade, flat. The `*_bg`/`*_gutter`
    /// slots are unused under `flat`; the header/overlay chrome is kept.
    pub fn minimal() -> Palette {
        Palette {
            flat: true,
            cursor: Color::Rgb(0, 255, 255),
            gutter: Color::Rgb(150, 150, 150),
            context: Color::Rgb(235, 235, 235),
            comment: Color::Rgb(150, 150, 150),
            // Unused under `flat`.
            comment_on_band: Color::Rgb(150, 150, 150),
            comment_on_emphasis: Color::Rgb(150, 150, 150),
            // Non-focused (dim) changed-line text.
            added: Color::Rgb(0, 150, 0),
            removed: Color::Rgb(190, 90, 90),
            // Unused under `flat`.
            added_bg: Color::Rgb(0, 150, 0),
            removed_bg: Color::Rgb(190, 90, 90),
            added_gutter_bg: Color::Rgb(0, 150, 0),
            added_gutter_fg: Color::Rgb(0, 150, 0),
            removed_gutter_bg: Color::Rgb(190, 90, 90),
            removed_gutter_fg: Color::Rgb(190, 90, 90),
            // Focused (bright) changed-line text.
            added_emphasis: Color::Rgb(60, 255, 60),
            removed_emphasis: Color::Rgb(255, 120, 120),
            highlight_fg: Color::Rgb(255, 255, 255),
            header_fg: Color::Black,
            header_bg: Color::Rgb(0, 255, 255),
            overlay_bg: Color::Black,
            help_fg: Color::Rgb(230, 230, 230),
            confirm_fg: Color::Rgb(255, 255, 0),
            answer: ANSWER,
            migrate: MIGRATE,
            repair: REPAIR,
            undo: UNDO,
            bookmark_tip: TIP,
        }
    }

    /// Black-and-white film noir: a greyscale ramp. Added reads brighter,
    /// removed dimmer; the focused bands are lighter/darker greys rather than
    /// green/red, so the whole tool stays monochrome.
    pub fn noir() -> Palette {
        Palette {
            flat: false,
            cursor: Color::Rgb(230, 230, 230),
            gutter: Color::Rgb(110, 110, 110),
            context: Color::Rgb(200, 200, 200),
            comment: Color::Rgb(120, 120, 120),
            comment_on_band: Color::Rgb(180, 180, 180),
            comment_on_emphasis: Color::Rgb(245, 245, 245),
            // Unused off the `flat` path; kept greyscale and ordered by
            // brightness so the slot stays consistent with the rest of the ramp.
            added: Color::Rgb(245, 245, 245),
            removed: Color::Rgb(140, 140, 140),
            added_bg: Color::Rgb(70, 70, 70),
            removed_bg: Color::Rgb(35, 35, 35),
            added_gutter_bg: Color::Rgb(92, 92, 92),
            added_gutter_fg: Color::Rgb(245, 245, 245),
            removed_gutter_bg: Color::Rgb(52, 52, 52),
            removed_gutter_fg: Color::Rgb(180, 180, 180),
            added_emphasis: Color::Rgb(110, 110, 110),
            removed_emphasis: Color::Rgb(72, 72, 72),
            highlight_fg: Color::Rgb(245, 245, 245),
            header_fg: Color::Black,
            header_bg: Color::Rgb(220, 220, 220),
            overlay_bg: Color::Black,
            help_fg: Color::Rgb(200, 200, 200),
            confirm_fg: Color::Rgb(245, 245, 245),
            // Without hues, brightness ranks the classes, in even steps.
            answer: accent(255, 255, 255, BLACK),
            migrate: accent(195, 195, 195, BLACK),
            repair: accent(135, 135, 135, BLACK),
            undo: accent(75, 75, 75, WHITE),
            bookmark_tip: TIP,
        }
    }
}

/// Cursor bar marking the current hunk.
pub const CURSOR: Color = Color::Rgb(0, 255, 255);
/// Line-number gutters and column padding.
pub const GUTTER: Color = Color::Rgb(176, 176, 176);
/// Unchanged (context) text.
pub const CONTEXT: Color = Color::Rgb(255, 255, 255);
/// Comments in context lines — dimmed below the surrounding code so they recede.
/// Also the highlighter's comment sentinel: an `Indexed` colour syntect never
/// emits, so tagging comments with it can never collide with real syntax colours
/// (it is recoloured to the palette's `comment` slot at render time).
pub const COMMENT: Color = Color::Indexed(240);
/// Comments on the focused hunk's band. Lighter than [`COMMENT`], which is too
/// close to the dark green and red to read, yet still dimmer than code.
pub const COMMENT_ON_BAND: Color = Color::Rgb(150, 150, 150);
/// Comments on the intra-line change patch, whose lighter green and red need a
/// lighter text again.
pub const COMMENT_ON_EMPHASIS: Color = Color::Rgb(205, 205, 205);
/// Changed-line text for a *non-focused* hunk under a `flat` palette — the
/// dimmer shade the focused hunk's `*_emphasis` brightens against. Read only on
/// the `flat` path: the banded themes (`default`, `noir`) leave the cell
/// foreground unset so syntax colours show through, over a band on the focused
/// hunk and unbanded elsewhere, so this slot never reaches them. Kept in the
/// palette because every theme fills the same set of slots.
pub const ADDED: Color = Color::Rgb(210, 245, 210);
/// The removed-side counterpart of [`ADDED`], with the same `flat`-only role.
pub const REMOVED: Color = Color::Rgb(245, 210, 210);

/// Background fill for added lines / the new side of a modified line. This is a
/// very dark green so syntax highlighting remains legible above the diff band.
pub const ADDED_BG: Color = Color::Rgb(0, 42, 18);
/// Background fill for removed lines / the old side of a modified line. Kept as
/// dark as the green band so highlighted code remains readable.
pub const REMOVED_BG: Color = Color::Rgb(54, 12, 16);
/// Background of the focused hunk's added-side gutter and `+` sign — a darker
/// green than [`ADDED_BG`], so the line-number column reads as its own band
/// beside the line band.
pub const ADDED_GUTTER_BG: Color = Color::Rgb(0, 58, 24);
/// Foreground for the line number and `+` sign inside [`ADDED_GUTTER_BG`] — a
/// very light green that reads clearly against the darker gutter band.
pub const ADDED_GUTTER_FG: Color = Color::Rgb(180, 255, 180);
/// Background of the focused hunk's removed-side gutter and `-` sign — a darker
/// red than [`REMOVED_BG`].
pub const REMOVED_GUTTER_BG: Color = Color::Rgb(70, 16, 20);
/// Foreground for the line number and `-` sign inside [`REMOVED_GUTTER_BG`] — a
/// very light red that reads clearly against the darker gutter band.
pub const REMOVED_GUTTER_FG: Color = Color::Rgb(255, 180, 180);
/// The intra-line change patch for added words: only slightly lighter than the
/// line band, so it identifies the changed word without overpowering syntax.
pub const ADDED_EMPHASIS: Color = Color::Rgb(0, 99, 44);
/// The removed-side counterpart: a slightly lighter dark red patch.
pub const REMOVED_EMPHASIS: Color = Color::Rgb(117, 35, 40);
/// Foreground for text sitting on a highlight background — a light neutral that
/// reads on both the added and removed bands.
pub const HIGHLIGHT_FG: Color = Color::Rgb(255, 255, 255);

/// Header bar foreground/background.
pub const HEADER_FG: Color = Color::Black;
pub const HEADER_BG: Color = Color::Rgb(0, 255, 255);

/// Overlay backdrop and accents.
pub const OVERLAY_BG: Color = Color::Black;
pub const HELP_FG: Color = Color::Rgb(230, 230, 230);
pub const CONFIRM_FG: Color = Color::Rgb(255, 255, 0);

/// The point of a bookmark. Any font has the first; the second fills its cell, so
/// that the bookmark is one solid arrow, but needs a font (or a terminal) with the
/// Powerline symbols, and shows as an empty box without.
pub const TIP: char = '▶';
pub const POWERLINE_TIP: char = '\u{e0b0}';

/// The colour of a decision class, and that of the text on it.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Accent {
    pub bg: Color,
    pub fg: Color,
}

const fn accent(r: u8, g: u8, b: u8, fg: Color) -> Accent {
    Accent {
        bg: Color::Rgb(r, g, b),
        fg,
    }
}

const BLACK: Color = Color::Rgb(0, 0, 0);
const WHITE: Color = Color::Rgb(255, 255, 255);

/// Decision classes: one magenta, brightest for the class that matters most, and
/// grey for the one that hardly does.
pub const ANSWER: Accent = accent(255, 110, 220, BLACK);
pub const MIGRATE: Accent = accent(205, 70, 170, BLACK);
pub const REPAIR: Accent = accent(125, 40, 105, WHITE);
pub const UNDO: Accent = accent(90, 90, 90, WHITE);

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn default_palette_mirrors_the_constants() {
        let p = Palette::default();
        // A representative spread across the slot kinds — text, bands, gutters,
        // header, overlay — pinned to the standalone constants so the default
        // theme is value-for-value the pre-theming palette.
        assert_eq!(p.cursor, CURSOR);
        assert_eq!(p.gutter, GUTTER);
        assert_eq!(p.context, CONTEXT);
        assert_eq!(p.comment, COMMENT);
        assert_eq!(p.added, ADDED);
        assert_eq!(p.removed, REMOVED);
        assert_eq!(p.added_bg, ADDED_BG);
        assert_eq!(p.removed_bg, REMOVED_BG);
        assert_eq!(p.added_gutter_bg, ADDED_GUTTER_BG);
        assert_eq!(p.added_gutter_fg, ADDED_GUTTER_FG);
        assert_eq!(p.removed_gutter_bg, REMOVED_GUTTER_BG);
        assert_eq!(p.removed_gutter_fg, REMOVED_GUTTER_FG);
        assert_eq!(p.added_emphasis, ADDED_EMPHASIS);
        assert_eq!(p.removed_emphasis, REMOVED_EMPHASIS);
        assert_eq!(p.highlight_fg, HIGHLIGHT_FG);
        assert_eq!(p.header_fg, HEADER_FG);
        assert_eq!(p.header_bg, HEADER_BG);
        assert_eq!(p.overlay_bg, OVERLAY_BG);
        assert_eq!(p.help_fg, HELP_FG);
        assert_eq!(p.confirm_fg, CONFIRM_FG);
    }

    #[test]
    fn theme_resolves_to_its_palette() {
        assert_eq!(Theme::Default.palette(), Palette::default());
        assert_eq!(Theme::Minimal.palette(), Palette::minimal());
        assert_eq!(Theme::Noir.palette(), Palette::noir());
    }

    #[test]
    fn the_three_palettes_are_distinct() {
        let d = Palette::default();
        let m = Palette::minimal();
        let n = Palette::noir();
        assert_ne!(d, m);
        assert_ne!(d, n);
        assert_ne!(m, n);
    }

    #[test]
    fn only_minimal_is_flat() {
        // `flat` drives the no-background rendering path: minimal opts in, the
        // banded themes do not.
        assert!(Palette::minimal().flat);
        assert!(!Palette::default().flat);
        assert!(!Palette::noir().flat);
    }

    #[test]
    fn noir_changed_text_is_monochrome_and_ordered_by_brightness() {
        // Film-noir: added/removed carry no hue (equal RGB channels) and "added"
        // reads brighter than "removed" so the two sides separate by lightness
        // alone. Values pinned, like the default-theme assertions above.
        // Both pinned to pure greys (equal channels); added is the lighter of
        // the two, so the sides read apart by brightness alone.
        let n = Palette::noir();
        assert_eq!(n.added, Color::Rgb(245, 245, 245));
        assert_eq!(n.removed, Color::Rgb(140, 140, 140));
    }

    #[test]
    fn theme_default_is_the_default_variant() {
        assert_eq!(Theme::default(), Theme::Default);
    }

    /// WCAG contrast ratio between two RGB colours.
    fn contrast(a: Color, b: Color) -> f64 {
        let luminance = |c: Color| {
            // Displays as "#RRGGBB"; anything but an RGB colour fails to parse.
            let hex = u32::from_str_radix(&c.to_string()[1..], 16).expect("an RGB colour");
            let [_, r, g, b] = hex.to_be_bytes();
            let [r, g, b] = [r, g, b].map(|v| {
                let v = f64::from(v) / 255.0;
                if v <= 0.04045 {
                    v / 12.92
                } else {
                    ((v + 0.055) / 1.055).powf(2.4)
                }
            });
            0.2126 * r + 0.7152 * g + 0.0722 * b
        };
        let (a, b) = (luminance(a), luminance(b));
        (a.max(b) + 0.05) / (a.min(b) + 0.05)
    }

    #[test]
    fn comments_are_readable_on_every_diff_background() {
        // 4.5 is the WCAG AA threshold for body text.
        for p in [Palette::default(), Palette::noir()] {
            for (fg, bg) in [
                (p.comment_on_band, p.added_bg),
                (p.comment_on_band, p.removed_bg),
                (p.comment_on_emphasis, p.added_emphasis),
                (p.comment_on_emphasis, p.removed_emphasis),
            ] {
                let ratio = contrast(fg, bg);
                assert!(ratio >= 4.5, "{fg:?} on {bg:?} is only {ratio:.2}");
            }
        }
    }

    #[test]
    fn decision_labels_are_readable_in_every_theme() {
        for theme in [Theme::Default, Theme::Minimal, Theme::Noir] {
            let p = theme.palette();
            for accent in [p.answer, p.migrate, p.repair, p.undo] {
                assert!(
                    contrast(accent.fg, accent.bg) >= 4.5,
                    "{theme:?} {accent:?}"
                );
            }
        }
    }
}
