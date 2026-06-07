//! The virtualized diff body (pseudocode §4).
//!
//! The invariant that makes the 10k-line target cheap: only enough rows to fill
//! the viewport are ever turned into styled output. With soft-wrapping, "enough
//! rows" means accumulating wrapped lines until `height` is reached, so a 10k
//! row file costs the same as a screenful.

use ratatui::layout::Rect;
use ratatui::text::Line;
use ratatui::widgets::Paragraph;
use ratatui::Frame;

use super::side::{column_width, row_lines};
use crate::model::App;

/// Draw the body region: the visible window of the current file's rows, laid
/// out side by side.
pub fn draw_body(frame: &mut Frame, area: Rect, app: &App) {
    let lines = visible_lines(app, area.width as usize, area.height as usize);
    frame.render_widget(Paragraph::new(lines), area);
}

/// Build styled side-by-side lines for just enough rows to fill a `height`-row
/// viewport, starting at the clamped scroll position.
fn visible_lines(app: &App, width: usize, height: usize) -> Vec<Line<'static>> {
    let Some(file) = app.current_file() else {
        return Vec::new();
    };
    let rows = file.flattened_rows();
    if height == 0 || rows.is_empty() {
        return Vec::new();
    }
    let max_scroll = rows.len().saturating_sub(height);
    let scroll = app.scroll.min(max_scroll);
    let col_width = column_width(width);

    let mut lines = Vec::new();
    for fr in &rows[scroll..] {
        if lines.len() >= height {
            break;
        }
        lines.extend(row_lines(fr, col_width, fr.hunk_idx == app.cur_hunk));
    }
    // A row near the bottom may have wrapped past the edge; clip to the window.
    lines.truncate(height);
    lines
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::model::{DiffRow, FileEntry, FileStatus, Hunk};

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
        assert!(visible_lines(&app, 80, 10).is_empty());
    }

    #[test]
    fn zero_height_or_no_rows_render_no_lines() {
        let app = file_with(vec![DiffRow::context(1, 1, "x")]);
        assert!(visible_lines(&app, 80, 0).is_empty());
        let empty = App::new(vec![FileEntry::new("e.txt", FileStatus::Untracked, vec![])]);
        assert!(visible_lines(&empty, 80, 5).is_empty());
    }

    #[test]
    fn window_is_capped_at_height_over_a_huge_file() {
        let rows: Vec<DiffRow> = (0..10_000)
            .map(|i| DiffRow::context(i + 1, i + 1, "short"))
            .collect();
        let app = file_with(rows);
        assert_eq!(visible_lines(&app, 120, 20).len(), 20);
    }

    #[test]
    fn wrapping_still_fills_exactly_the_viewport() {
        // Narrow width forces each row to wrap to 2+ lines; the window must
        // still cap at `height` and not run past it.
        let rows: Vec<DiffRow> = (0..100)
            .map(|i| DiffRow::context(i + 1, i + 1, "a fairly long line of text here"))
            .collect();
        let app = file_with(rows);
        assert_eq!(visible_lines(&app, 30, 10).len(), 10);
    }

    #[test]
    fn scroll_moves_and_clamps_the_window() {
        let rows: Vec<DiffRow> = (0..100)
            .map(|i| DiffRow::context(i + 1, i + 1, format!("L{i}")))
            .collect();
        let mut app = file_with(rows);

        app.scroll = 0;
        assert!(line_text(&visible_lines(&app, 120, 10)[0]).contains("L0"));

        app.scroll = 40;
        assert!(line_text(&visible_lines(&app, 120, 10)[0]).contains("L40"));

        app.scroll = 1_000; // clamps
        let bottom = visible_lines(&app, 120, 10);
        assert_eq!(bottom.len(), 10);
        assert!(line_text(&bottom[0]).contains("L90"));
    }

    #[test]
    fn draw_body_writes_side_by_side_into_the_buffer() {
        use ratatui::backend::TestBackend;
        use ratatui::Terminal;
        let app = file_with(vec![DiffRow::modified(
            1,
            1,
            "left old",
            "right new",
            vec![],
            vec![],
        )]);
        let mut term = Terminal::new(TestBackend::new(80, 4)).unwrap();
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
        assert!(text.contains("left old"));
        assert!(text.contains("right new"));
    }
}
