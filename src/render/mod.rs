//! Rendering: header + virtualized body + footer (pseudocode §4). Overlays
//! (help / confirm) and the side-by-side body are layered in by later steps.

mod body;
mod cell;
mod comments;
mod decisions;
mod highlight;
mod inline;
mod overlay;
mod side;

pub use body::{max_scroll, scroll_down, scroll_up};
pub use decisions::max_scroll as max_decision_scroll;
pub use highlight::Highlighter;

use ratatui::layout::{Constraint, Layout, Rect};
use ratatui::style::{Modifier, Style};
use ratatui::widgets::Paragraph;
use ratatui::Frame;

use crate::model::{App, FileStatus, Mode, ViewPref};

/// Rows around the body: the header, the footer, and, when there is a decision
/// log, the strip that says what was decided on the focused hunk.
pub fn chrome_height(app: &App) -> u16 {
    2 + strip_height(app)
}

fn strip_height(app: &App) -> u16 {
    u16::from(!app.decisions.is_empty())
}

/// Draw a full frame: header, body, footer, and any active modal overlay.
pub fn render(frame: &mut Frame, app: &App, highlighter: &Highlighter) {
    let chunks = Layout::vertical([
        Constraint::Length(1),
        Constraint::Min(0),
        Constraint::Length(strip_height(app)),
        Constraint::Length(1),
    ])
    .split(frame.area());
    draw_header(frame, chunks[0], app);
    body::draw_body(frame, chunks[1], app, highlighter);
    if !app.decisions.is_empty() {
        decisions::draw_strip(frame, chunks[2], app);
    }
    draw_footer(frame, chunks[3], app);

    match app.mode {
        Mode::Help => overlay::draw_help(frame, &app.palette),
        Mode::Confirm(action) => {
            let status = app
                .current_file()
                .map_or(FileStatus::Modified, |f| f.status);
            overlay::draw_confirm(frame, action, status, &app.palette);
        }
        Mode::Decisions => decisions::draw_panel(frame, chunks[1].union(chunks[2]), app),
        Mode::Review => {}
    }
}

fn draw_header(frame: &mut Frame, area: Rect, app: &App) {
    // Show the preference; for `auto`, also show which layout it resolved to.
    let view = match app.view_pref {
        ViewPref::Auto => format!("auto:{}", app.view.label()),
        _ => app.view.label().to_string(),
    };
    let text = match app.current_file() {
        Some(file) => format!(
            " {}  [{}]   file {}/{}   ·   hunk {}/{}   ·   {}",
            file.path.display(),
            status_label(file.status),
            app.cur_file + 1,
            app.files.len(),
            app.cur_hunk + 1,
            file.hunks.len().max(1),
            view,
        ),
        None => " hawkshaw - working tree clean".to_string(),
    };
    let style = Style::default()
        .fg(app.palette.header_fg)
        .bg(app.palette.header_bg)
        .add_modifier(Modifier::BOLD);
    frame.render_widget(Paragraph::new(text).style(style), area);
}

fn draw_footer(frame: &mut Frame, area: Rect, app: &App) {
    // A transient flash (the copy confirmation) takes over the footer; otherwise
    // it shows the standing key hint.
    let (text, style) = match &app.flash {
        Some(msg) => (
            format!(" {msg}"),
            Style::default()
                .fg(app.palette.confirm_fg)
                .add_modifier(Modifier::BOLD),
        ),
        None => (
            key_hint(app).to_string(),
            Style::default().fg(app.palette.gutter),
        ),
    };
    frame.render_widget(Paragraph::new(text).style(style), area);
}

/// The standing key hint: the keys that decide something depend on the file.
fn key_hint(app: &App) -> &'static str {
    if app.mode == Mode::Decisions {
        return decisions::HINT;
    }
    match app.current_file().map(|file| file.status) {
        Some(FileStatus::Conflicted) => {
            " 1 ours · 2 theirs · 3 both · n skip · u undo · j/k scroll · J/K hunk · h/l file · ? help · q quit"
        }
        _ => {
            " j/k scroll · J/K hunk · h/l file · y stage · n skip · i/I ignore · dd discard · u undo · ? help · q quit"
        }
    }
}

fn status_label(status: FileStatus) -> &'static str {
    match status {
        FileStatus::Modified => "modified",
        FileStatus::Untracked => "untracked",
        FileStatus::Deleted => "deleted",
        FileStatus::Conflicted => "conflicted",
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::model::{DiffRow, FileEntry, Hunk, Mode, PendingAction};
    use ratatui::backend::TestBackend;
    use ratatui::Terminal;

    fn buffer_text(app: &App, w: u16, h: u16) -> String {
        let hl = Highlighter::new();
        let mut term = Terminal::new(TestBackend::new(w, h)).unwrap();
        term.draw(|f| render(f, app, &hl)).unwrap();
        term.backend()
            .buffer()
            .content()
            .iter()
            .map(|c| c.symbol())
            .collect()
    }

    fn modified_app() -> App {
        let hunk = Hunk::new(1, 1, vec![DiffRow::added(1, "new line here")], "patch");
        App::new(vec![FileEntry::new(
            "src/x.rs",
            FileStatus::Modified,
            vec![hunk],
        )])
    }

    #[test]
    fn header_shows_path_status_and_counts() {
        let text = buffer_text(&modified_app(), 80, 6);
        assert!(text.contains("src/x.rs"));
        assert!(text.contains("modified"));
        assert!(text.contains("file 1/1"));
        assert!(text.contains("hunk 1/1"));
    }

    #[test]
    fn header_view_label_reflects_the_preference() {
        use crate::model::{ViewMode, ViewPref};
        let mut app = modified_app();
        // Auto shows "auto:" plus the resolved layout.
        app.view_pref = ViewPref::Auto;
        app.view = ViewMode::Split;
        assert!(buffer_text(&app, 120, 6).contains("auto:split"));
        // A pinned preference shows just the layout name (no "auto").
        app.view_pref = ViewPref::Inline;
        app.view = ViewMode::Inline;
        let text = buffer_text(&app, 120, 6);
        assert!(text.contains("inline"));
        assert!(!text.contains("auto"));
    }

    #[test]
    fn body_and_footer_are_drawn() {
        let text = buffer_text(&modified_app(), 120, 6);
        assert!(text.contains("new line here")); // body
        assert!(text.contains("q quit")); // footer (needs the wide layout)
    }

    #[test]
    fn footer_shows_flash_message_when_set() {
        let mut app = modified_app();
        app.flash = Some("copied to clipboard".to_string());
        let text = buffer_text(&app, 80, 6);
        assert!(text.contains("copied to clipboard"));
        // The flash replaces the standing key hint while it is showing.
        assert!(!text.contains("j/k scroll"));
    }

    #[test]
    fn empty_app_shows_clean_tree_header() {
        let text = buffer_text(&App::new(vec![]), 60, 4);
        assert!(text.contains("working tree clean"));
    }

    #[test]
    fn help_mode_draws_the_help_overlay() {
        let mut app = modified_app();
        app.mode = Mode::Help;
        assert!(buffer_text(&app, 80, 24).contains("help"));
    }

    #[test]
    fn confirm_mode_draws_the_prompt() {
        let mut app = modified_app();
        app.mode = Mode::Confirm(PendingAction::DiscardHunk);
        assert!(buffer_text(&app, 80, 24).contains("Discard this hunk?"));
    }

    #[test]
    fn confirm_mode_with_no_file_uses_a_default_status() {
        let mut app = App::new(vec![]);
        app.mode = Mode::Confirm(PendingAction::QuitWithPending(2));
        assert!(buffer_text(&app, 80, 24).contains("undecided"));
    }

    #[test]
    fn status_labels_cover_every_variant() {
        assert_eq!(status_label(FileStatus::Modified), "modified");
        assert_eq!(status_label(FileStatus::Untracked), "untracked");
        assert_eq!(status_label(FileStatus::Deleted), "deleted");
        assert_eq!(status_label(FileStatus::Conflicted), "conflicted");
    }

    #[test]
    fn footer_offers_the_conflict_keys_in_a_conflicted_file() {
        let mut app = modified_app();
        assert!(!buffer_text(&app, 120, 6).contains("1 ours"));
        app.files[0].status = FileStatus::Conflicted;
        assert!(buffer_text(&app, 120, 6).contains("1 ours · 2 theirs · 3 both"));
    }
}
