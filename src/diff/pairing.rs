//! Row pairing + intra-line highlighting (pseudocode §3, "the looks polished
//! part").
//!
//! Raw diff parsing emits a flat sequence of `Context` / `Removed` / `Added`
//! rows. Here, a run of removals immediately followed by a run of additions is
//! aligned line-by-line; sufficiently-similar pairs collapse into a single
//! `Modified` row carrying the changed character spans, while dissimilar pairs
//! stay as separate removed/added rows to avoid fake "modified" noise.

use similar::{ChangeTag, TextDiff};

use crate::model::{DiffRow, RowKind, Span};

/// Lines below this character-similarity ratio are not paired.
const PAIR_THRESHOLD: f32 = 0.5;

/// Transform a hunk's raw rows, pairing adjacent removed/added runs.
pub fn pair_rows(rows: Vec<DiffRow>) -> Vec<DiffRow> {
    let mut out = Vec::new();
    let mut i = 0;
    while i < rows.len() {
        if rows[i].kind == RowKind::Removed {
            let removed_start = i;
            while i < rows.len() && rows[i].kind == RowKind::Removed {
                i += 1;
            }
            let added_start = i;
            while i < rows.len() && rows[i].kind == RowKind::Added {
                i += 1;
            }
            pair_runs(
                &rows[removed_start..added_start],
                &rows[added_start..i],
                &mut out,
            );
        } else {
            // Context, lone Added runs, or already-Modified rows pass through.
            out.push(rows[i].clone());
            i += 1;
        }
    }
    out
}

/// Align one run of removed rows with the immediately-following run of added
/// rows, emitting `Modified` rows where similar and separate rows otherwise.
fn pair_runs(removed: &[DiffRow], added: &[DiffRow], out: &mut Vec<DiffRow>) {
    let paired = removed.len().min(added.len());
    for k in 0..paired {
        let old_text = removed[k].old_text.as_deref().unwrap_or("");
        let new_text = added[k].new_text.as_deref().unwrap_or("");
        let (ratio, old_spans, new_spans) = char_diff(old_text, new_text);
        if ratio >= PAIR_THRESHOLD {
            out.push(DiffRow::modified(
                removed[k].old_lineno.unwrap_or(0),
                added[k].new_lineno.unwrap_or(0),
                old_text,
                new_text,
                old_spans,
                new_spans,
            ));
        } else {
            out.push(removed[k].clone());
            out.push(added[k].clone());
        }
    }
    // Any unmatched tail (more removed than added, or vice versa) stays as-is.
    out.extend(removed[paired..].iter().cloned());
    out.extend(added[paired..].iter().cloned());
}

/// Character-level diff of two lines: returns the similarity ratio and the
/// changed char-spans on each side (adjacent changes coalesced).
fn char_diff(old: &str, new: &str) -> (f32, Vec<Span>, Vec<Span>) {
    let diff = TextDiff::from_chars(old, new);
    let ratio = diff.ratio();
    let mut old_spans = Vec::new();
    let mut new_spans = Vec::new();
    let mut old_off = 0;
    let mut new_off = 0;
    for change in diff.iter_all_changes() {
        let len = change.value().chars().count();
        match change.tag() {
            ChangeTag::Equal => {
                old_off += len;
                new_off += len;
            }
            ChangeTag::Delete => {
                extend_span(&mut old_spans, old_off, len);
                old_off += len;
            }
            ChangeTag::Insert => {
                extend_span(&mut new_spans, new_off, len);
                new_off += len;
            }
        }
    }
    (ratio, old_spans, new_spans)
}

/// Append a `[start, start+len)` span, merging it into the previous span when
/// they are contiguous.
fn extend_span(spans: &mut Vec<Span>, start: usize, len: usize) {
    match spans.last_mut() {
        Some(last) if last.end == start => last.end += len,
        _ => spans.push(Span::new(start, start + len)),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn kinds(rows: &[DiffRow]) -> Vec<RowKind> {
        rows.iter().map(|r| r.kind).collect()
    }

    #[test]
    fn context_and_lone_runs_pass_through() {
        let rows = vec![
            DiffRow::context(1, 1, "ctx"),
            DiffRow::added(2, "only added"),
            DiffRow::context(3, 3, "more"),
        ];
        let out = pair_rows(rows);
        assert_eq!(
            kinds(&out),
            vec![RowKind::Context, RowKind::Added, RowKind::Context]
        );
    }

    #[test]
    fn pure_removals_stay_removed() {
        let rows = vec![DiffRow::removed(1, "gone a"), DiffRow::removed(2, "gone b")];
        let out = pair_rows(rows);
        assert_eq!(kinds(&out), vec![RowKind::Removed, RowKind::Removed]);
    }

    #[test]
    fn similar_replacement_becomes_modified_with_spans() {
        let rows = vec![
            DiffRow::removed(1, "let value = 1;"),
            DiffRow::added(1, "let value = 2;"),
        ];
        let out = pair_rows(rows);
        assert_eq!(out.len(), 1);
        assert_eq!(out[0].kind, RowKind::Modified);
        assert_eq!(out[0].old_text.as_deref(), Some("let value = 1;"));
        assert_eq!(out[0].new_text.as_deref(), Some("let value = 2;"));
        // The changed character ("1" vs "2") is highlighted on each side.
        assert!(!out[0].old_spans.is_empty());
        assert!(!out[0].new_spans.is_empty());
    }

    #[test]
    fn dissimilar_replacement_stays_separate() {
        let rows = vec![
            DiffRow::removed(1, "alpha"),
            DiffRow::added(1, "zzzzz zzzzz totally different"),
        ];
        let out = pair_rows(rows);
        assert_eq!(kinds(&out), vec![RowKind::Removed, RowKind::Added]);
    }

    #[test]
    fn asymmetric_runs_pair_what_they_can_and_keep_the_tail() {
        // 3 removed, 2 added (all similar) → 2 Modified + 1 leftover Removed.
        let rows = vec![
            DiffRow::removed(1, "value 10"),
            DiffRow::removed(2, "value 20"),
            DiffRow::removed(3, "value 30"),
            DiffRow::added(1, "value 11"),
            DiffRow::added(2, "value 21"),
        ];
        let out = pair_rows(rows);
        assert_eq!(
            kinds(&out),
            vec![RowKind::Modified, RowKind::Modified, RowKind::Removed]
        );

        // And the mirror: 1 removed, 2 added → 1 Modified + 1 leftover Added.
        let rows = vec![
            DiffRow::removed(1, "value 10"),
            DiffRow::added(1, "value 11"),
            DiffRow::added(2, "value 21"),
        ];
        let out = pair_rows(rows);
        assert_eq!(kinds(&out), vec![RowKind::Modified, RowKind::Added]);
    }

    #[test]
    fn char_diff_coalesces_adjacent_changes_and_keeps_separate_regions() {
        // "abcXYef" vs "abcZZef": middle region changes → one coalesced span.
        let (_ratio, old_spans, new_spans) = char_diff("abcXYef", "abcZZef");
        assert_eq!(old_spans, vec![Span::new(3, 5)]);
        assert_eq!(new_spans, vec![Span::new(3, 5)]);

        // Two separate changed regions → two spans on the old side.
        let (_r, old_spans, _n) = char_diff("aXbYc", "abc");
        assert_eq!(old_spans, vec![Span::new(1, 2), Span::new(3, 4)]);

        // Identical strings → no spans, perfect ratio.
        let (ratio, old_spans, new_spans) = char_diff("same", "same");
        assert_eq!(ratio, 1.0);
        assert!(old_spans.is_empty() && new_spans.is_empty());
    }
}
