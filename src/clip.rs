//! Copying the current hunk to the system clipboard.
//!
//! Two concerns live here: building the *payload* (the file path followed by the
//! current hunk rendered as a unified diff, ready to paste into an AI assistant)
//! and the *transport* (an OSC 52 terminal escape, which sets the clipboard with
//! no extra dependency and keeps working over SSH). The actual byte-write to the
//! terminal is injected as a [`Clipboard`] so the event loop stays testable.

use anyhow::Result;

use crate::model::{FileEntry, Hunk, RowKind};

/// A sink that puts `text` on the system clipboard. Implemented by the binary
/// (OSC 52 to stdout) and by a recording fake in tests.
pub trait Clipboard {
    fn copy(&mut self, text: &str) -> Result<()>;
}

/// The payload copied for a hunk: the file path, then the hunk as a unified
/// diff. Pasting this into a chat gives an assistant both *where* and *what*.
pub fn hunk_payload(file: &FileEntry, hunk: &Hunk) -> String {
    format!("{}\n{}", file.path.display(), unified_hunk(hunk))
}

/// Render a hunk as a unified-diff fragment: an `@@` header sized from the rows,
/// then one `+`/`-`/space-prefixed line per row (a `Modified` row expands to a
/// removed line above an added line, the familiar unified shape).
fn unified_hunk(hunk: &Hunk) -> String {
    let mut old_count = 0u32;
    let mut new_count = 0u32;
    for row in &hunk.rows {
        match row.kind {
            RowKind::Context => {
                old_count += 1;
                new_count += 1;
            }
            RowKind::Removed => old_count += 1,
            RowKind::Added => new_count += 1,
            RowKind::Modified => {
                old_count += 1;
                new_count += 1;
            }
        }
    }

    let mut out = format!(
        "@@ -{},{} +{},{} @@\n",
        hunk.old_start, old_count, hunk.new_start, new_count
    );
    for row in &hunk.rows {
        let old = row.old_text.as_deref().unwrap_or("");
        let new = row.new_text.as_deref().unwrap_or("");
        match row.kind {
            RowKind::Context => push_line(&mut out, ' ', new),
            RowKind::Removed => push_line(&mut out, '-', old),
            RowKind::Added => push_line(&mut out, '+', new),
            RowKind::Modified => {
                push_line(&mut out, '-', old);
                push_line(&mut out, '+', new);
            }
        }
    }
    out
}

fn push_line(out: &mut String, sign: char, text: &str) {
    out.push(sign);
    out.push_str(text);
    out.push('\n');
}

/// Wrap `text` in an OSC 52 clipboard-set escape (`ESC ] 52 ; c ; <base64> BEL`).
/// Terminals that understand it (iTerm2, kitty, WezTerm, Alacritty, foot, tmux
/// with `set-clipboard on`, …) place the payload on the system clipboard.
pub fn osc52(text: &str) -> String {
    format!("\x1b]52;c;{}\x07", base64(text.as_bytes()))
}

/// Standard (padded) base64 — small enough to inline, sparing a dependency.
fn base64(input: &[u8]) -> String {
    const TABLE: &[u8; 64] = b"ABCDEFGHIJKLMNOPQRSTUVWXYZabcdefghijklmnopqrstuvwxyz0123456789+/";
    let mut out = String::with_capacity(input.len().div_ceil(3) * 4);
    for chunk in input.chunks(3) {
        let b0 = chunk[0] as u32;
        let b1 = *chunk.get(1).unwrap_or(&0) as u32;
        let b2 = *chunk.get(2).unwrap_or(&0) as u32;
        let n = (b0 << 16) | (b1 << 8) | b2;
        out.push(TABLE[(n >> 18 & 63) as usize] as char);
        out.push(TABLE[(n >> 12 & 63) as usize] as char);
        out.push(if chunk.len() > 1 {
            TABLE[(n >> 6 & 63) as usize] as char
        } else {
            '='
        });
        out.push(if chunk.len() > 2 {
            TABLE[(n & 63) as usize] as char
        } else {
            '='
        });
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::model::{DiffRow, FileStatus};

    #[test]
    fn payload_is_path_then_unified_hunk_over_every_row_kind() {
        let hunk = Hunk::new(
            10,
            10,
            vec![
                DiffRow::context(10, 10, "ctx"),
                DiffRow::removed(11, "old only"),
                DiffRow::added(11, "new only"),
                DiffRow::modified(12, 12, "was here", "now here", vec![], vec![]),
            ],
            "raw patch is ignored",
        );
        let file = FileEntry::new("src/x.rs", FileStatus::Modified, vec![hunk.clone()]);
        let payload = hunk_payload(&file, &hunk);
        assert_eq!(
            payload,
            "src/x.rs\n\
             @@ -10,3 +10,3 @@\n\
             \x20ctx\n\
             -old only\n\
             +new only\n\
             -was here\n\
             +now here\n"
        );
    }

    #[test]
    fn new_file_hunk_reads_as_an_all_additions_diff() {
        let hunk = Hunk::new(
            0,
            1,
            vec![DiffRow::added(1, "first"), DiffRow::added(2, "second")],
            String::new(),
        );
        let file = FileEntry::new("new.txt", FileStatus::Untracked, vec![hunk.clone()]);
        assert_eq!(
            hunk_payload(&file, &hunk),
            "new.txt\n@@ -0,0 +1,2 @@\n+first\n+second\n"
        );
    }

    #[test]
    fn base64_matches_known_vectors_including_padding() {
        assert_eq!(base64(b""), "");
        assert_eq!(base64(b"f"), "Zg==");
        assert_eq!(base64(b"fo"), "Zm8=");
        assert_eq!(base64(b"foo"), "Zm9v");
        assert_eq!(base64(b"foob"), "Zm9vYg==");
        assert_eq!(base64(b"hello"), "aGVsbG8=");
    }

    #[test]
    fn osc52_wraps_the_base64_payload() {
        assert_eq!(osc52("hi"), "\x1b]52;c;aGk=\x07");
        let seq = osc52("src/x.rs\n@@ -1 +1 @@\n+x\n");
        assert!(seq.starts_with("\x1b]52;c;"));
        assert!(seq.ends_with('\x07'));
    }
}
