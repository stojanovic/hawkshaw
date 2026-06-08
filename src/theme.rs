//! The single, restrained colour palette (spec: "one well-chosen colour
//! scheme shipped"). Centralised here so palette tuning is one edit, not a
//! hunt through the renderer.

use ratatui::style::Color;

/// Cursor bar marking the current hunk.
pub const CURSOR: Color = Color::Cyan;
/// Line-number gutters and column padding.
pub const GUTTER: Color = Color::DarkGray;
/// Unchanged (context) text.
pub const CONTEXT: Color = Color::Indexed(250);
/// Added lines / the new side of a modified line (off-cursor: text colour).
pub const ADDED: Color = Color::Indexed(64);
/// Removed lines / the old side of a modified line (off-cursor: text colour).
pub const REMOVED: Color = Color::Indexed(124);

/// Background fill for the *current* hunk's added lines / new side. The focused
/// hunk is highlighted with a colour band — running across its line-number
/// gutters as well as the text — so the change you are deciding on stands out
/// from the surrounding diff.
pub const ADDED_BG: Color = Color::Indexed(28);
/// Background fill for the current hunk's removed lines / old side.
pub const REMOVED_BG: Color = Color::Indexed(124);
/// Left-margin border accent for the current hunk's added lines: a darker green
/// than [`ADDED_BG`], drawn as the vertical bar at the very left of the row.
pub const ADDED_BORDER: Color = Color::Indexed(22);
/// Left-margin border accent for the current hunk's removed lines: a darker red
/// than [`REMOVED_BG`].
pub const REMOVED_BORDER: Color = Color::Indexed(88);
/// Foreground for the intra-line changed characters on an added line — the
/// darkest green in the palette, so "the actual change" reads distinctly from
/// the rest of its line, whether the line is a band (focused hunk) or plain
/// coloured text (the surrounding diff).
pub const ADDED_EMPHASIS: Color = Color::Indexed(22);
/// The removed-side counterpart: the darkest red, marking the changed
/// characters on a removed line.
pub const REMOVED_EMPHASIS: Color = Color::Indexed(88);
/// Foreground for text sitting on a highlight background — a light neutral that
/// reads on both the added and removed bands.
pub const HIGHLIGHT_FG: Color = Color::Rgb(228, 228, 230);

/// Header bar foreground/background.
pub const HEADER_FG: Color = Color::Black;
pub const HEADER_BG: Color = Color::Cyan;

/// Overlay backdrop and accents.
pub const OVERLAY_BG: Color = Color::Black;
pub const HELP_FG: Color = Color::Gray;
pub const CONFIRM_FG: Color = Color::Yellow;
