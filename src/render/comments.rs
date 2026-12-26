//! Block-comment tracking across the lines of a hunk.
//!
//! Lines are highlighted one at a time ([`super::highlight`]), so on its own a
//! line inside a `/* … */` block looks like code. This module works out, for
//! each row, whether each side *starts* inside such a block. It needs only
//! substring searches for nearly every line; the syntax parser is consulted just
//! for the rare delimiter that may sit in a string or a line comment.
//!
//! The old and new sides are tracked separately, since a change can open or
//! close a comment on one side only.

use super::highlight::Highlighter;
use crate::model::{DiffRow, Hunk, InComment};

const OPEN: &str = "/*";
const CLOSE: &str = "*/";

/// For every row of `hunk`, whether its old and new text start inside a block
/// comment. All `false` for languages without `/* … */` comments.
pub fn track(highlighter: &Highlighter, ext: &str, hunk: &Hunk) -> Vec<InComment> {
    if !highlighter.has_block_comments(ext) {
        return vec![InComment::default(); hunk.rows.len()];
    }
    let old = track_side(highlighter, ext, hunk.old_start, &hunk.rows, |r| {
        r.old_text.as_deref()
    });
    let new = track_side(highlighter, ext, hunk.new_start, &hunk.rows, |r| {
        r.new_text.as_deref()
    });
    old.into_iter()
        .zip(new)
        .map(|(old, new)| InComment { old, new })
        .collect()
}

fn track_side(
    highlighter: &Highlighter,
    ext: &str,
    start_line: u32,
    rows: &[DiffRow],
    text: impl Fn(&DiffRow) -> Option<&str>,
) -> Vec<bool> {
    // A hunk at the top of the file has nothing above it to be inside of.
    let mut inside =
        start_line > 1 && starts_inside(highlighter, ext, rows.iter().filter_map(&text));
    rows.iter()
        .map(|row| {
            let at_start = inside;
            if let Some(line) = text(row) {
                inside = ends_inside(highlighter, ext, line, inside);
            }
            at_start
        })
        .collect()
}

/// Whether a hunk's first line is already inside a comment opened above the
/// hunk, where we cannot see. Two signs give it away: the hunk opens with a run
/// of JSDoc-style ` * ` lines, or a comment closes before any has opened.
fn starts_inside<'a>(
    highlighter: &Highlighter,
    ext: &str,
    lines: impl Iterator<Item = &'a str>,
) -> bool {
    let mut leading_stars = 0;
    for (i, line) in lines.enumerate() {
        let trimmed = line.trim();
        if trimmed.starts_with(CLOSE) {
            return true;
        }
        let starred = trimmed == "*" || trimmed.starts_with("* ");
        if starred && trimmed.ends_with(CLOSE) {
            return true;
        }
        if starred && leading_stars == i {
            leading_stars += 1;
            // One such line could be a multiplication or a CSS `* {` rule.
            if leading_stars == 2 {
                return true;
            }
        }
        if trimmed.contains(OPEN) {
            return false;
        }
        // Elsewhere on a line `*/` may be part of a glob or a regex, so it only
        // counts at the very end, and not as the end of a regex literal.
        if trimmed.ends_with(CLOSE) {
            return !highlighter.ends_in_string(ext, trimmed);
        }
    }
    false
}

/// Whether the line after `line` starts inside a block comment.
fn ends_inside(highlighter: &Highlighter, ext: &str, line: &str, inside: bool) -> bool {
    let code = if inside {
        match line.split_once(CLOSE) {
            Some((_, after)) => after,
            None => return true,
        }
    } else {
        line
    };
    let Some(open) = code.rfind(OPEN) else {
        return false;
    };
    if code[open + OPEN.len()..].contains(CLOSE) {
        return false;
    }
    // The usual shape, a line that begins with the opener, needs no parsing. That
    // matters: this runs on every row of the hunk, every frame.
    if code.trim_start().starts_with(OPEN) && !code.contains(CLOSE) {
        return true;
    }
    // Unclosed. It is a real comment unless it sits in a string (a glob such as
    // "src/**/*.ts") or behind `//`, which only the parser can tell.
    highlighter.ends_in_block_comment(ext, code)
}

#[cfg(test)]
mod tests {
    use super::*;

    /// The new-side flags for a hunk of context lines starting at `start`.
    fn flags(ext: &str, start: u32, lines: &[&str]) -> Vec<bool> {
        let rows = lines
            .iter()
            .enumerate()
            .map(|(i, l)| DiffRow::context(start + i as u32, start + i as u32, *l))
            .collect();
        let hunk = Hunk::new(start, start, rows, "");
        let tracked = track(&Highlighter::new(), ext, &hunk);
        assert!(tracked.iter().all(|c| c.old == c.new));
        tracked.into_iter().map(|c| c.new).collect()
    }

    #[test]
    fn follows_a_comment_from_open_to_close() {
        for ext in ["ts", "tsx", "js", "jsx", "mts", "rs", "css"] {
            assert_eq!(
                flags(ext, 1, &["/**", " * the vendor's realm", " */", "x"]),
                [false, true, true, false],
                "{ext}"
            );
        }
    }

    #[test]
    fn follows_comments_that_open_or_reopen_mid_line() {
        assert_eq!(
            flags("ts", 1, &["f(); /* a", "b */ g(); /* c", "d */", "h();"]),
            [false, true, true, false]
        );
        assert_eq!(flags("ts", 1, &["f(/* a */ 1);", "g();"]), [false, false]);
    }

    #[test]
    fn ignores_openers_in_strings_and_line_comments() {
        assert_eq!(
            flags("ts", 1, &["const g = \"src/**/*.ts\";", "f();"]),
            [false, false]
        );
        assert_eq!(flags("ts", 1, &["// see src/*", "f();"]), [false, false]);
    }

    #[test]
    fn languages_without_block_comments_are_left_alone() {
        assert_eq!(flags("sh", 1, &["ls /*", "pwd"]), [false, false]);
        assert_eq!(flags("unknown", 1, &["/*", "x"]), [false, false]);
    }

    #[test]
    fn recognises_a_hunk_that_begins_inside_a_comment() {
        // A run of starred lines, with no delimiter in sight.
        assert_eq!(flags("ts", 40, &[" * one", " *", " * two"]), [true; 3]);
        // A close before any open, in each of the shapes it takes.
        assert_eq!(
            flags("ts", 40, &["prose", " */", "f();"]),
            [true, true, false]
        );
        assert_eq!(flags("ts", 40, &[" * end */", "f();"]), [true, false]);
        assert_eq!(
            flags("ts", 40, &["prose", "end */", "f();"]),
            [true, true, false]
        );
    }

    #[test]
    fn does_not_mistake_code_for_the_inside_of_a_comment() {
        // An opener comes first, so the close belongs to it.
        assert_eq!(
            flags("ts", 40, &["f();", "/* a", "b */"]),
            [false, false, true]
        );
        // A lone starred line, a glob, and a regex ending in `*/`.
        assert_eq!(flags("css", 40, &["* {", "  margin: 0;"]), [false, false]);
        assert_eq!(
            flags("ts", 40, &["f();", "glob(\"**/x\");"]),
            [false, false]
        );
        assert_eq!(flags("ts", 40, &["f();", "const r = /a*/"]), [false, false]);
        // Nothing sits above the first line of a file.
        assert_eq!(flags("ts", 1, &["* a", "* b"]), [false, false]);
    }

    #[test]
    fn sides_are_tracked_independently() {
        // The new side drops the opener, so only the old side is a comment.
        let rows = vec![
            DiffRow::removed(1, "/*"),
            DiffRow::context(2, 1, "f();"),
            DiffRow::removed(3, "*/"),
            DiffRow::added(2, "g();"),
        ];
        let tracked = track(&Highlighter::new(), "ts", &Hunk::new(1, 1, rows, ""));
        let old: Vec<bool> = tracked.iter().map(|c| c.old).collect();
        assert_eq!(old, [false, true, true, false]);
        assert!(tracked.iter().all(|c| !c.new));
    }
}
