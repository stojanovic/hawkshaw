//! The single, restrained colour palette (spec: "one well-chosen colour
//! scheme shipped"). Centralised here so palette tuning is one edit, not a
//! hunt through the renderer.

use ratatui::style::Color;

/// Cursor bar marking the current hunk.
pub const CURSOR: Color = Color::Cyan;
/// Line-number gutters and column padding.
pub const GUTTER: Color = Color::DarkGray;
/// Unchanged (context) text.
pub const CONTEXT: Color = Color::Gray;
/// Added lines / the new side of a modified line.
pub const ADDED: Color = Color::Green;
/// Removed lines / the old side of a modified line.
pub const REMOVED: Color = Color::Red;

/// Header bar foreground/background.
pub const HEADER_FG: Color = Color::Black;
pub const HEADER_BG: Color = Color::Cyan;

/// Overlay backdrop and accents.
pub const OVERLAY_BG: Color = Color::Black;
pub const HELP_FG: Color = Color::Gray;
pub const CONFIRM_FG: Color = Color::Yellow;
