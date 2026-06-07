//! The virtualized diff body (pseudocode §4).
//!
//! The invariant that makes the 10k-line target cheap: only the visible window
//! of rows is ever turned into styled output. `visible_lines` returns at most
//! `height` lines regardless of how many rows the file has.
//!
//! This step renders a single-column *unified* view; the side-by-side layout
//! replaces [`unified_line`] in a later step.

use ratatui::layout::Rect;
use ratatui::style::{Color, Style};
use ratatui::text::{Line, Span};
use ratatui::widgets::Paragraph;
use ratatui::Frame;

use crate::model::{App, FlatRow, RowKind};

/// Draw the body region: the visible window of the current file's rows.
pub fn draw_body(frame: &mut Frame, area: Rect, app: &App) {
    let lines = visible_lines(app, area.height as usize);
    frame.render_widget(Paragraph::new(lines), area);
}

/// Build styled lines for only the rows visible in a `height`-row viewport.
/// Returns at most `height` lines — this is the virtualization.
fn visible_lines(app: &App, height: usize) -> Vec<Line<'static>> {
    let Some(file) = app.current_file() else {
        return Vec::new();
    };
    let rows = file.flattened_rows();
    if height == 0 || rows.is_empty() {
        return Vec::new();
    }
    let max_scroll = rows.len().saturating_sub(height);
    let scroll = app.scroll.min(max_scroll);
    let end = (scroll + height).min(rows.len());
    rows[scroll..end]
        .iter()
        .map(|fr| unified_line(fr, fr.hunk_idx == app.cur_hunk))
        .collect()
}

/// Render one row as a unified-diff line: cursor bar, line-number gutter, a
/// +/-/~ marker, and the text, tinted by row kind.
fn unified_line(fr: &FlatRow, on_cursor_hunk: bool) -> Line<'static> {
    let row = fr.row;
    let (marker, tint) = match row.kind {
        RowKind::Context => (' ', Style::default().fg(Color::Gray)),
        RowKind::Added => ('+', Style::default().fg(Color::Green)),
        RowKind::Removed => ('-', Style::default().fg(Color::Red)),
        RowKind::Modified => ('~', Style::default().fg(Color::Yellow)),
    };
    let text = match row.kind {
        RowKind::Removed => row.old_text.as_deref().unwrap_or(""),
        _ => row.new_text.as_deref().unwrap_or(""),
    };
    // Either side's number works; Removed rows only have the old one.
    let lineno = row.new_lineno.or(row.old_lineno).unwrap_or(0);
    let cursor = if on_cursor_hunk { "▌" } else { " " };
    Line::from(vec![
        Span::styled(cursor.to_string(), Style::default().fg(Color::Cyan)),
        Span::styled(format!("{lineno:>4} "), Style::default().fg(Color::DarkGray)),
        Span::styled(format!("{marker}{text}"), tint),
    ])
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::model::{DiffRow, FileEntry, FileStatus, Hunk, Span as ModelSpan};

    fn file_with(rows: Vec<DiffRow>) -> App {
        let hunk = Hunk::new(1, 1, rows, "patch");
        App::new(vec![FileEntry::new("f.txt", FileStatus::Modified, vec![hunk])])
    }

    fn line_text(line: &Line) -> String {
        line.spans.iter().map(|s| s.content.as_ref()).collect()
    }

    #[test]
    fn empty_app_renders_no_lines() {
        let app = App::new(vec![]);
        assert!(visible_lines(&app, 10).is_empty());
    }

    #[test]
    fn zero_height_or_no_rows_render_no_lines() {
        let app = file_with(vec![DiffRow::context(1, 1, "x")]);
        assert!(visible_lines(&app, 0).is_empty());

        let empty = App::new(vec![FileEntry::new("e.txt", FileStatus::Untracked, vec![])]);
        assert!(visible_lines(&empty, 5).is_empty());
    }

    #[test]
    fn window_is_capped_at_height_regardless_of_row_count() {
        let rows: Vec<DiffRow> = (0..10_000)
            .map(|i| DiffRow::context(i + 1, i + 1, format!("line {i}")))
            .collect();
        let app = file_with(rows);
        // Only 20 lines built for a 20-row viewport over a 10k-row file.
        assert_eq!(visible_lines(&app, 20).len(), 20);
    }

    #[test]
    fn scroll_moves_the_window_and_clamps_at_the_end() {
        let rows: Vec<DiffRow> = (0..100)
            .map(|i| DiffRow::context(i + 1, i + 1, format!("line {i}")))
            .collect();
        let mut app = file_with(rows);

        app.scroll = 0;
        let top = visible_lines(&app, 10);
        assert!(line_text(&top[0]).contains("line 0"));

        app.scroll = 50;
        let mid = visible_lines(&app, 10);
        assert!(line_text(&mid[0]).contains("line 50"));

        // Scroll past the end clamps so the last window stays full.
        app.scroll = 1_000;
        let bottom = visible_lines(&app, 10);
        assert_eq!(bottom.len(), 10);
        assert!(line_text(&bottom[0]).contains("line 90"));
    }

    #[test]
    fn each_row_kind_gets_its_marker_and_text() {
        let rows = vec![
            DiffRow::context(1, 1, "ctx"),
            DiffRow::added(2, "added"),
            DiffRow::removed(2, "removed"),
            DiffRow::modified(3, 3, "old", "new", vec![ModelSpan::new(0, 3)], vec![ModelSpan::new(0, 3)]),
        ];
        let app = file_with(rows);
        let lines = visible_lines(&app, 10);
        assert!(line_text(&lines[0]).contains(" ctx"));
        assert!(line_text(&lines[1]).contains("+added"));
        assert!(line_text(&lines[2]).contains("-removed"));
        // Removed shows the OLD text; Modified shows the NEW text.
        assert!(line_text(&lines[3]).contains("~new"));
    }

    #[test]
    fn cursor_bar_marks_only_the_current_hunk() {
        let h0 = Hunk::new(1, 1, vec![DiffRow::context(1, 1, "a")], "p0");
        let h1 = Hunk::new(2, 2, vec![DiffRow::context(2, 2, "b")], "p1");
        let mut app = App::new(vec![FileEntry::new("f.txt", FileStatus::Modified, vec![h0, h1])]);
        app.cur_hunk = 1;
        let lines = visible_lines(&app, 10);
        assert!(!line_text(&lines[0]).starts_with('▌')); // hunk 0, not current
        assert!(line_text(&lines[1]).starts_with('▌')); // hunk 1, current
    }

    #[test]
    fn draw_body_writes_into_the_buffer() {
        use ratatui::backend::TestBackend;
        use ratatui::Terminal;
        let app = file_with(vec![DiffRow::added(1, "hello body")]);
        let mut term = Terminal::new(TestBackend::new(40, 5)).unwrap();
        term.draw(|f| {
            let area = f.area();
            draw_body(f, area, &app);
        })
        .unwrap();
        let text: String = term
            .backend()
            .buffer()
            .content()
            .iter()
            .map(|c| c.symbol())
            .collect();
        assert!(text.contains("hello body"));
    }
}
