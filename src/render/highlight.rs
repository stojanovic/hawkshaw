//! Syntax highlighting via `syntect` (pseudocode §4).
//!
//! Highlighting is done **per line, statelessly**: each visible line is parsed
//! on its own. This keeps highlighting compatible with virtualization (we never
//! parse from the top of a 10k-line file) at the cost of not tracking
//! multi-line constructs such as block comments — an accepted v1 trade-off.

use ratatui::style::Color;
use syntect::easy::HighlightLines;
use syntect::highlighting::{Highlighter as ThemeHighlighter, Theme, ThemeSet};
use syntect::parsing::{Scope, SyntaxSet};

use crate::theme;

/// Map extensions syntect (even with `two-face`'s extras) doesn't recognise to
/// a sibling syntax: Node.js (`.mjs`, `.cjs`) and JSX (`.jsx`) → JavaScript,
/// TypeScript Node module variants (`.mts`, `.cts`) → TypeScript, and JSON
/// dialects (`jsonc`, `json5`) → JSON.
fn alias_extension(ext: &str) -> &str {
    match ext {
        "mjs" | "cjs" | "jsx" => "js",
        "mts" | "cts" => "ts",
        "jsonc" | "json5" => "json",
        other => other,
    }
}

/// Owns the syntax/theme sets used to colour diff lines.
pub struct Highlighter {
    syntaxes: SyntaxSet,
    theme: Theme,
    /// The colour the active theme resolves comments to, captured once so we can
    /// recognise comment text and dim it.
    comment_fg: Color,
    /// When set (only under [`crate::theme::Theme::Noir`]), non-comment text is
    /// left uncoloured so the renderer falls back to its own greyscale palette,
    /// keeping the whole tool monochrome.
    monochrome: bool,
}

impl Highlighter {
    pub fn new() -> Self {
        Self::for_theme(crate::theme::Theme::Default)
    }

    /// Build a highlighter for the active UI theme. All themes share the same
    /// syntect theme and comment colour; only [`crate::theme::Theme::Noir`]
    /// suppresses syntax colours (rendering monochrome).
    pub fn for_theme(theme: crate::theme::Theme) -> Self {
        // `two-face` extends syntect's default pack with languages it ships
        // without — TypeScript/TSX, SCSS, and many others.
        let syntaxes = two_face::syntax::extra_newlines();
        let syntect_theme = ThemeSet::load_defaults().themes["base16-ocean.dark"].clone();
        let comment_fg = {
            let scope = Scope::new("comment").expect("\"comment\" is a valid scope");
            let fg = ThemeHighlighter::new(&syntect_theme)
                .style_for_stack(&[scope])
                .foreground;
            Color::Rgb(fg.r, fg.g, fg.b)
        };
        let monochrome = matches!(theme, crate::theme::Theme::Noir);
        Self {
            syntaxes,
            theme: syntect_theme,
            comment_fg,
            monochrome,
        }
    }

    /// One foreground colour per character of `line` for the given file
    /// extension. An unknown extension (or a line that fails to highlight)
    /// yields no colours, so the caller falls back to a default. Comment text is
    /// dimmed to [`theme::COMMENT`] so it recedes behind the code it annotates.
    pub fn char_colors(&self, ext: &str, line: &str) -> Vec<Option<Color>> {
        let char_count = line.chars().count();
        let Some(syntax) = self.syntaxes.find_syntax_by_extension(alias_extension(ext)) else {
            return vec![None; char_count];
        };
        let mut highlighter = HighlightLines::new(syntax, &self.theme);
        let ranges = highlighter
            .highlight_line(line, &self.syntaxes)
            .unwrap_or_default();
        let mut colors = Vec::with_capacity(char_count);
        for (style, piece) in ranges {
            let fg = style.foreground;
            let rgb = Color::Rgb(fg.r, fg.g, fg.b);
            let color = if rgb == self.comment_fg {
                Some(theme::COMMENT)
            } else if self.monochrome {
                None
            } else {
                Some(rgb)
            };
            colors.extend(std::iter::repeat_n(color, piece.chars().count()));
        }
        colors
    }
}

impl Default for Highlighter {
    fn default() -> Self {
        Self::new()
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn known_extension_colours_each_character() {
        let h = Highlighter::new();
        let colors = h.char_colors("rs", "let x = 1;");
        assert_eq!(colors.len(), "let x = 1;".chars().count());
        // At least some characters got a concrete colour.
        assert!(colors.iter().any(|c| c.is_some()));
        // None of this (comment-free) line is dimmed to the comment colour.
        assert!(colors.iter().all(|c| *c != Some(theme::COMMENT)));
    }

    #[test]
    fn comments_are_dimmed_to_the_comment_colour() {
        let h = Highlighter::new();
        let colors = h.char_colors("rs", "// a comment");
        // The comment text is recoloured to the dim comment colour.
        assert!(colors.iter().all(|c| *c == Some(theme::COMMENT)));
    }

    #[test]
    fn highlights_extensions_this_module_is_responsible_for() {
        // Scope: extensions whose support is added by this module — TypeScript
        // and TSX (gained by switching to `two-face`'s syntax pack) and the
        // aliases mapped in `alias_extension`. A Rust baseline guards the
        // shared highlighting path. Coverage of unrelated syntaxes that just
        // happen to be in syntect/two-face's pack is intentionally not tested
        // here — that would couple this test to dependency contents.
        let h = Highlighter::new();
        for (ext, line) in [
            ("rs", "let x = 1;"),
            ("ts", "const x: number = 1;"),
            ("tsx", "const x: JSX.Element = <div/>;"),
            ("mjs", "export const x = 1;"),
            ("cjs", "module.exports = 1;"),
            ("jsx", "const x = <div/>;"),
            ("mts", "export const x: number = 1;"),
            ("cts", "export const x: number = 1;"),
            ("jsonc", "{ \"a\": 1 } // note"),
            ("json5", "{ a: 1 }"),
        ] {
            let colors = h.char_colors(ext, line);
            assert_eq!(colors.len(), line.chars().count(), "{ext} length");
            assert!(
                colors.iter().any(|c| c.is_some()),
                "{ext} produced no colours"
            );
        }
    }

    #[test]
    fn noir_leaves_code_uncoloured() {
        let h = Highlighter::for_theme(crate::theme::Theme::Noir);
        let colors = h.char_colors("rs", "let x = 1;");
        assert_eq!(colors.len(), "let x = 1;".chars().count());
        // Monochrome: every non-comment character falls back to the renderer's
        // own greyscale palette, so no concrete colours are emitted.
        assert!(colors.iter().all(|c| c.is_none()));
    }

    #[test]
    fn noir_still_dims_comments() {
        let h = Highlighter::for_theme(crate::theme::Theme::Noir);
        let colors = h.char_colors("rs", "// a comment");
        // Comments stay dimmed to the comment colour even under noir.
        assert!(colors.iter().all(|c| *c == Some(theme::COMMENT)));
    }

    #[test]
    fn non_noir_themes_keep_syntax_colours() {
        // Only noir suppresses syntax colours; minimal (like default) keeps them.
        let h = Highlighter::for_theme(crate::theme::Theme::Minimal);
        let colors = h.char_colors("rs", "let x = 1;");
        assert!(colors.iter().any(|c| c.is_some()));
    }

    #[test]
    fn unknown_extension_yields_no_colours() {
        let h = Highlighter::default();
        let colors = h.char_colors("", "anything goes");
        assert_eq!(colors.len(), "anything goes".chars().count());
        assert!(colors.iter().all(|c| c.is_none()));
    }

    #[test]
    fn empty_line_yields_empty_colours() {
        let h = Highlighter::new();
        assert!(h.char_colors("rs", "").is_empty());
    }
}
