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
/// Comments in context lines — dimmed below the surrounding code so they recede.
pub const COMMENT: Color = Color::Indexed(240);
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
/// Accent for the current hunk's added side: a darker green than [`ADDED_BG`],
/// painted onto the line-number gutter and the inline `+` sign.
pub const ADDED_BORDER: Color = Color::Indexed(22);
/// Accent for the current hunk's removed side: a darker red than [`REMOVED_BG`],
/// painted onto the line-number gutter and the inline `-` sign.
pub const REMOVED_BORDER: Color = Color::Indexed(88);
/// Background patch marking the intra-line changed characters ("the actual
/// change") on an added line — a darker green than [`ADDED_BG`], under neutral
/// text, so the change reads as a highlight rather than coloured/underlined text.
pub const ADDED_EMPHASIS: Color = Color::Indexed(22);
/// The removed-side counterpart: a darker red patch under the changed characters.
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
