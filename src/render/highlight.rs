//! Syntax highlighting via `syntect` (pseudocode §4).
//!
//! Highlighting is done **per line**: each visible line is parsed on its own.
//! This keeps highlighting compatible with virtualization (we never parse from
//! the top of a 10k-line file). The one multi-line construct followed across
//! lines is the `/* … */` block comment: [`super::comments`] works out which
//! lines start inside one, and [`Highlighter::char_colors`] is told so. Others,
//! such as template literals, are not tracked.

use ratatui::style::Color;
use syntect::easy::HighlightLines;
use syntect::highlighting::{Highlighter as ThemeHighlighter, Theme, ThemeSet};
use syntect::parsing::{ParseState, Scope, ScopeStack, SyntaxReference, SyntaxSet};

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
    ///
    /// `in_comment` says the line starts inside a block comment, in which case
    /// everything up to and including the closing `*/` is comment text.
    pub fn char_colors(&self, ext: &str, line: &str, in_comment: bool) -> Vec<Option<Color>> {
        if in_comment {
            let end = line.find("*/").map_or(line.len(), |i| i + 2);
            let (comment, code) = line.split_at(end);
            let mut colors = vec![Some(theme::COMMENT); comment.chars().count()];
            colors.extend(self.char_colors(ext, code, false));
            return colors;
        }
        let char_count = line.chars().count();
        let Some(syntax) = self.syntax(ext) else {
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

    /// Whether this file type writes block comments as `/* … */`.
    pub fn has_block_comments(&self, ext: &str) -> bool {
        self.ends_in_block_comment(ext, "/*")
    }

    /// Whether `line`, parsed on its own, leaves a block comment open.
    pub fn ends_in_block_comment(&self, ext: &str, line: &str) -> bool {
        self.ends_in(ext, line, "comment.block")
    }

    /// Whether the last character of `line`, parsed on its own, belongs to a
    /// string or a regular expression literal.
    pub fn ends_in_string(&self, ext: &str, line: &str) -> bool {
        self.ends_in(ext, line, "string")
    }

    /// Whether the last character of `line` carries a scope under `prefix`.
    fn ends_in(&self, ext: &str, line: &str, prefix: &str) -> bool {
        let Some(syntax) = self.syntax(ext) else {
            return false;
        };
        let prefix = Scope::new(prefix).expect("a valid scope");
        let ops = ParseState::new(syntax)
            .parse_line(line, &self.syntaxes)
            .unwrap_or_default();
        let mut stack = ScopeStack::new();
        // Ops at the very end of the line pop what the last character was in.
        for (_, op) in ops.iter().filter(|(at, _)| *at < line.len()) {
            // An op that does not apply leaves the stack as it was.
            let _ = stack.apply(op);
        }
        stack.scopes.iter().any(|s| prefix.is_prefix_of(*s))
    }

    fn syntax(&self, ext: &str) -> Option<&SyntaxReference> {
        self.syntaxes.find_syntax_by_extension(alias_extension(ext))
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
        let colors = h.char_colors("rs", "let x = 1;", false);
        assert_eq!(colors.len(), "let x = 1;".chars().count());
        // At least some characters got a concrete colour.
        assert!(colors.iter().any(|c| c.is_some()));
        // None of this (comment-free) line is dimmed to the comment colour.
        assert!(colors.iter().all(|c| *c != Some(theme::COMMENT)));
    }

    #[test]
    fn comments_are_dimmed_to_the_comment_colour() {
        let h = Highlighter::new();
        let colors = h.char_colors("rs", "// a comment", false);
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
            let colors = h.char_colors(ext, line, false);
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
        let colors = h.char_colors("rs", "let x = 1;", false);
        assert_eq!(colors.len(), "let x = 1;".chars().count());
        // Monochrome: every non-comment character falls back to the renderer's
        // own greyscale palette, so no concrete colours are emitted.
        assert!(colors.iter().all(|c| c.is_none()));
    }

    #[test]
    fn noir_still_dims_comments() {
        let h = Highlighter::for_theme(crate::theme::Theme::Noir);
        let colors = h.char_colors("rs", "// a comment", false);
        // Comments stay dimmed to the comment colour even under noir.
        assert!(colors.iter().all(|c| *c == Some(theme::COMMENT)));
    }

    #[test]
    fn non_noir_themes_keep_syntax_colours() {
        // Only noir suppresses syntax colours; minimal (like default) keeps them.
        let h = Highlighter::for_theme(crate::theme::Theme::Minimal);
        let colors = h.char_colors("rs", "let x = 1;", false);
        assert!(colors.iter().any(|c| c.is_some()));
    }

    #[test]
    fn unknown_extension_yields_no_colours() {
        let h = Highlighter::default();
        let colors = h.char_colors("", "anything goes", false);
        assert_eq!(colors.len(), "anything goes".chars().count());
        assert!(colors.iter().all(|c| c.is_none()));
    }

    #[test]
    fn empty_line_yields_empty_colours() {
        let h = Highlighter::new();
        assert!(h.char_colors("rs", "", false).is_empty());
    }

    #[test]
    fn a_line_inside_a_comment_is_dimmed_up_to_the_close() {
        let h = Highlighter::new();
        // Words that would otherwise be coloured as code, and an apostrophe that
        // would otherwise open a string.
        let colors = h.char_colors("ts", " * import the vendor's class", true);
        assert!(colors.iter().all(|c| *c == Some(theme::COMMENT)));

        // Code after the close is coloured as usual. "é" checks that colours are
        // counted in characters, not bytes.
        let line = "é */ const x = 1;";
        let colors = h.char_colors("ts", line, true);
        assert_eq!(colors.len(), line.chars().count());
        assert!(colors[..4].iter().all(|c| *c == Some(theme::COMMENT)));
        assert!(colors[4..].iter().all(|c| *c != Some(theme::COMMENT)));
    }
}
