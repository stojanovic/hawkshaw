//! Syntax highlighting via `syntect` (pseudocode §4).
//!
//! Highlighting is done **per line, statelessly**: each visible line is parsed
//! on its own. This keeps highlighting compatible with virtualization (we never
//! parse from the top of a 10k-line file) at the cost of not tracking
//! multi-line constructs such as block comments — an accepted v1 trade-off.

use ratatui::style::Color;
use syntect::easy::HighlightLines;
use syntect::highlighting::{Theme, ThemeSet};
use syntect::parsing::SyntaxSet;

/// Owns the syntax/theme sets used to colour diff lines.
pub struct Highlighter {
    syntaxes: SyntaxSet,
    theme: Theme,
}

impl Highlighter {
    pub fn new() -> Self {
        let syntaxes = SyntaxSet::load_defaults_newlines();
        let theme = ThemeSet::load_defaults().themes["base16-ocean.dark"].clone();
        Self { syntaxes, theme }
    }

    /// One foreground colour per character of `line` for the given file
    /// extension. An unknown extension (or a line that fails to highlight)
    /// yields no colours, so the caller falls back to a default.
    pub fn char_colors(&self, ext: &str, line: &str) -> Vec<Option<Color>> {
        let char_count = line.chars().count();
        let Some(syntax) = self.syntaxes.find_syntax_by_extension(ext) else {
            return vec![None; char_count];
        };
        let mut highlighter = HighlightLines::new(syntax, &self.theme);
        let ranges = highlighter
            .highlight_line(line, &self.syntaxes)
            .unwrap_or_default();
        let mut colors = Vec::with_capacity(char_count);
        for (style, piece) in ranges {
            let fg = style.foreground;
            let color = Color::Rgb(fg.r, fg.g, fg.b);
            colors.extend(std::iter::repeat_n(Some(color), piece.chars().count()));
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
