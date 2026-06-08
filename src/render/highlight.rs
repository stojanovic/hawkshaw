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
/// a sibling syntax — keeping JSX and modern Node.js extensions highlighted as
/// JavaScript.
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
}

impl Highlighter {
    pub fn new() -> Self {
        // `two-face` extends syntect's default pack with languages it ships
        // without — TypeScript/TSX, SCSS, and many others.
        let syntaxes = two_face::syntax::extra_newlines();
        let theme = ThemeSet::load_defaults().themes["base16-ocean.dark"].clone();
        let comment_fg = {
            let scope = Scope::new("comment").expect("\"comment\" is a valid scope");
            let fg = ThemeHighlighter::new(&theme)
                .style_for_stack(&[scope])
                .foreground;
            Color::Rgb(fg.r, fg.g, fg.b)
        };
        Self {
            syntaxes,
            theme,
            comment_fg,
        }
    }

    /// One foreground colour per character of `line` for the given file
    /// extension. An unknown extension (or a line that fails to highlight)
    /// yields no colours, so the caller falls back to a default. Comment text is
    /// dimmed to [`theme::COMMENT`] so it recedes behind the code it annotates.
    pub fn char_colors(&self, ext: &str, line: &str) -> Vec<Option<Color>> {
        let char_count = line.chars().count();
        let Some(syntax) = self
            .syntaxes
            .find_syntax_by_extension(alias_extension(ext))
        else {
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
                theme::COMMENT
            } else {
                rgb
            };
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
    fn highlights_the_supported_languages() {
        let h = Highlighter::new();
        // syntect's default pack covers Rust, Python, JavaScript, CSS, JSON,
        // YAML, TOML, Markdown, HTML, Bash, Go, Java, C/C++, Ruby, SQL, etc.
        // `two-face` adds TypeScript/TSX, SCSS, Dockerfile, GraphQL, Vue,
        // Svelte, Protobuf, Terraform, Kotlin, Swift, Zig, Dart, Elixir and
        // more. The remaining extensions are aliased to a sibling syntax so
        // Node.js (.mjs/.cjs), JSX, and JSON-with-comments still highlight.
        for (ext, line) in [
            ("rs", "let x = 1;"),
            ("py", "x = 1"),
            ("js", "const x = 1;"),
            ("mjs", "export const x = 1;"),
            ("cjs", "module.exports = 1;"),
            ("jsx", "const x = <div/>;"),
            ("ts", "const x: number = 1;"),
            ("tsx", "const x: JSX.Element = <div/>;"),
            ("css", ".a { color: red; }"),
            ("scss", "$c: red; .a { color: $c; }"),
            ("json", "{ \"a\": 1 }"),
            ("jsonc", "{ \"a\": 1 } // note"),
            ("yaml", "a: 1"),
            ("yml", "a: 1"),
            ("toml", "a = 1"),
            ("md", "# heading"),
            ("html", "<div class=\"a\">x</div>"),
            ("xml", "<a b=\"c\"/>"),
            ("sh", "echo hi"),
            ("bash", "echo hi"),
            ("go", "package main"),
            ("java", "class A {}"),
            ("c", "int main(void){return 0;}"),
            ("cpp", "int main(){return 0;}"),
            ("rb", "def a; end"),
            ("sql", "SELECT 1;"),
            ("kt", "fun a() {}"),
            ("swift", "let x = 1"),
            ("graphql", "type A { id: ID! }"),
            ("vue", "<template><div/></template>"),
            ("svelte", "<script>let x = 1;</script>"),
            ("proto", "message A { int32 id = 1; }"),
            ("tf", "resource \"a\" \"b\" {}"),
            ("lua", "local a = 1"),
            ("dart", "void main() {}"),
            ("ex", "defmodule A do end"),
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
