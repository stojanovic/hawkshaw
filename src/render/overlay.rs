//! Modal overlays: the help screen and the confirm prompt (pseudocode §5).

use ratatui::layout::{Constraint, Flex, Layout, Rect};
use ratatui::style::{Modifier, Style};
use ratatui::text::{Line, Text};
use ratatui::widgets::{Block, Borders, Clear, Paragraph};
use ratatui::Frame;

use crate::model::{FileStatus, PendingAction};
use crate::theme::Palette;

const HELP: &[&str] = &[
    "hawkshaw - keys",
    "",
    "  j / k        scroll line          J / K   prev/next hunk",
    "  F / B        full page            h / l   prev/next file",
    "  Ctrl-d / u   half page            g / G   top / bottom",
    "  t            cycle view (auto / split / inline)",
    "",
    "  y / n        stage / skip hunk",
    "  Y / N        stage / skip whole file",
    "  dd / DD      discard hunk / file   (confirm)",
    "  1 / 2 / 3    conflict: keep ours / theirs / both",
    "  u            undo last verdict",
    "  c            copy file + hunk to clipboard",
    "  i / I        ignore untracked file / containing directory",
    "  w            why: the decisions behind the change",
    "",
    "  r            refresh        ?   this help        q   quit",
];

/// Draw the centred help overlay.
pub fn draw_help(frame: &mut Frame, palette: &Palette) {
    let lines: Vec<Line> = HELP.iter().map(|s| Line::from(*s)).collect();
    let area = centered(frame.area(), 64, (HELP.len() + 2) as u16);
    let block = Block::default()
        .borders(Borders::ALL)
        .title(" help ")
        .style(Style::default().bg(palette.overlay_bg).fg(palette.help_fg));
    frame.render_widget(Clear, area);
    frame.render_widget(Paragraph::new(Text::from(lines)).block(block), area);
}

/// Draw the centred confirm prompt for a pending destructive/quit action.
pub fn draw_confirm(
    frame: &mut Frame,
    action: PendingAction,
    status: FileStatus,
    palette: &Palette,
) {
    let prompt = confirm_prompt(action, status);
    let area = centered(frame.area(), prompt.len() as u16 + 6, 3);
    let block = Block::default().borders(Borders::ALL).style(
        Style::default()
            .bg(palette.overlay_bg)
            .fg(palette.confirm_fg)
            .add_modifier(Modifier::BOLD),
    );
    frame.render_widget(Clear, area);
    frame.render_widget(Paragraph::new(prompt).block(block), area);
}

/// The confirm text for an action (untracked discards warn about data loss).
pub fn confirm_prompt(action: PendingAction, status: FileStatus) -> String {
    match action {
        PendingAction::DiscardHunk => "Discard this hunk? (y/N)".to_string(),
        PendingAction::DiscardFile => match status {
            FileStatus::Untracked => "Delete this untracked file? (y/N)".to_string(),
            _ => "Discard all changes to this file? (y/N)".to_string(),
        },
        PendingAction::QuitWithPending(n) => {
            format!("{n} hunk(s) undecided. Quit anyway? (y/N)")
        }
    }
}

/// A centred rectangle of at most `width`×`height`, clipped to `area`.
fn centered(area: Rect, width: u16, height: u16) -> Rect {
    let [h] = Layout::horizontal([Constraint::Length(width.min(area.width))])
        .flex(Flex::Center)
        .areas(area);
    let [v] = Layout::vertical([Constraint::Length(height.min(area.height))])
        .flex(Flex::Center)
        .areas(h);
    v
}

#[cfg(test)]
mod tests {
    use super::*;
    use ratatui::backend::TestBackend;
    use ratatui::Terminal;

    fn buffer(draw: impl Fn(&mut Frame)) -> String {
        let mut term = Terminal::new(TestBackend::new(80, 24)).unwrap();
        term.draw(|f| draw(f)).unwrap();
        term.backend()
            .buffer()
            .content()
            .iter()
            .map(|c| c.symbol())
            .collect()
    }

    #[test]
    fn help_overlay_lists_keys() {
        let text = buffer(|f| draw_help(f, &Palette::default()));
        assert!(text.contains("help"));
        assert!(text.contains("stage / skip hunk"));
        assert!(text.contains("undo last verdict"));
        assert!(text.contains("keep ours / theirs / both"));
    }

    #[test]
    fn confirm_overlay_shows_the_prompt() {
        let text = buffer(|f| {
            draw_confirm(
                f,
                PendingAction::DiscardHunk,
                FileStatus::Modified,
                &Palette::default(),
            )
        });
        assert!(text.contains("Discard this hunk?"));
    }

    #[test]
    fn confirm_prompts_cover_every_action_and_status() {
        assert!(confirm_prompt(PendingAction::DiscardHunk, FileStatus::Modified).contains("hunk"));
        assert!(
            confirm_prompt(PendingAction::DiscardFile, FileStatus::Untracked)
                .contains("Delete this untracked")
        );
        assert!(
            confirm_prompt(PendingAction::DiscardFile, FileStatus::Modified)
                .contains("all changes")
        );
        assert!(
            confirm_prompt(PendingAction::QuitWithPending(3), FileStatus::Deleted)
                .contains("3 hunk(s) undecided")
        );
    }

    #[test]
    fn centered_clips_to_small_areas() {
        // Larger-than-area request is clamped to the area.
        let r = centered(Rect::new(0, 0, 10, 4), 100, 100);
        assert!(r.width <= 10 && r.height <= 4);
    }
}
