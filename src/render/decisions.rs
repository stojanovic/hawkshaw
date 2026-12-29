//! Decisions on screen: the one-line strip for the focused hunk, and the panel
//! that lists every decision with the reasoning behind the selected one.

use ratatui::layout::Rect;
use ratatui::style::{Color, Modifier, Style};
use ratatui::text::{Line, Span};
use ratatui::widgets::{Block, Borders, Clear, Paragraph};
use ratatui::Frame;

use crate::decisions::{Class, Decision, Place};
use crate::model::App;
use crate::theme::Palette;

/// The footer's key hint while the panel is open.
pub const HINT: &str =
    " j/k decision · h/l place · Enter go to place · Space/b scroll · w or Esc close";

pub fn class_color(class: Class, palette: &Palette) -> Color {
    match class {
        Class::Answer => palette.answer,
        Class::Migrate => palette.migrate,
        Class::Repair | Class::Unknown => palette.repair,
        Class::Undo => palette.undo,
    }
}

/// Text on a patch of the class's colour.
pub fn filled_style(class: Class, palette: &Palette) -> Style {
    let fg = match class {
        Class::Undo => palette.undo_fg,
        _ => palette.header_fg,
    };
    Style::default()
        .fg(fg)
        .bg(class_color(class, palette))
        .add_modifier(Modifier::BOLD)
}

/// The style of a class wherever it is named. Flat themes paint no backgrounds
/// behind text.
fn class_style(class: Class, palette: &Palette) -> Style {
    if palette.flat {
        Style::default()
            .fg(class_color(class, palette))
            .add_modifier(Modifier::BOLD)
    } else {
        filled_style(class, palette)
    }
}

/// A class name as a badge, all of one width so that lists line up.
fn badge(class: Class, palette: &Palette) -> Span<'static> {
    let label = class.label().to_uppercase();
    Span::styled(format!(" {label:<7} "), class_style(class, palette))
}

/// The strip above the footer: the most serious decision on the focused hunk, or
/// a tally of the whole log.
pub fn draw_strip(frame: &mut Frame, area: Rect, app: &App) {
    let palette = &app.palette;
    let mut here = app.decisions_here();
    let mut spans = Vec::new();
    if let Some(first) = here.next() {
        let decision = &app.decisions[first];
        spans.push(badge(decision.class, palette));
        spans.push(Span::styled(
            format!(" {} {}", decision.id, decision.title),
            Style::default().fg(palette.context),
        ));
        let more = here.count();
        let more = if more > 0 {
            format!(" · {more} more here")
        } else {
            String::new()
        };
        // Ahead of the title, which may run off the edge.
        spans.insert(
            1,
            Span::styled(
                format!(" w why{more} ·"),
                Style::default().fg(palette.gutter),
            ),
        );
    } else {
        let mut text = " w decisions".to_string();
        for class in Class::REVIEW_ORDER {
            let count = app.decisions.iter().filter(|d| d.class == class).count();
            if count > 0 {
                text.push_str(&format!(" · {count} {}", class.label()));
            }
        }
        text.push_str(" · none on this hunk");
        spans.push(Span::styled(text, Style::default().fg(palette.gutter)));
    }
    frame.render_widget(Paragraph::new(Line::from(spans)), area);
}

/// How the panel divides its height, for a body `body_height` rows tall: rows for
/// the list, and rows for the details below it.
fn split_height(count: usize, body_height: usize) -> (usize, usize) {
    // The panel covers the body and the strip; two rows go to its border and one
    // to the rule between list and details.
    let inner = (body_height + 1).saturating_sub(3);
    let list = count.min((inner / 3).max(3)).min(inner);
    (list, inner - list)
}

/// The furthest the details can scroll and still fill their part of the panel.
pub fn max_scroll(app: &App, body_width: usize, body_height: usize) -> usize {
    let (_, height) = split_height(app.decisions.len(), body_height);
    details(app, body_width.saturating_sub(2))
        .len()
        .saturating_sub(height)
}

/// Draw the panel over `area`, which spans the body and the strip.
pub fn draw_panel(frame: &mut Frame, area: Rect, app: &App) {
    let palette = &app.palette;
    let width = area.width.saturating_sub(2) as usize;
    let (list_height, details_height) =
        split_height(app.decisions.len(), area.height.saturating_sub(1) as usize);
    let selected = app.decision_view.selected;

    // Keep the selection in the middle of the list where there is room.
    let first = selected
        .saturating_sub(list_height / 2)
        .min(app.decisions.len() - list_height);
    let here: Vec<usize> = app.decisions_here().collect();
    let mut lines: Vec<Line> = (first..first + list_height)
        .map(|i| list_line(&app.decisions[i], here.contains(&i), i == selected, app))
        .collect();
    lines.push(Line::styled(
        "─".repeat(width),
        Style::default().fg(palette.gutter),
    ));
    lines.extend(
        details(app, width)
            .into_iter()
            .skip(app.decision_view.scroll)
            .take(details_height),
    );

    let title = format!(" decisions {}/{} ", selected + 1, app.decisions.len());
    let block = Block::default()
        .borders(Borders::ALL)
        .title(title)
        .style(Style::default().bg(palette.overlay_bg).fg(palette.help_fg));
    frame.render_widget(Clear, area);
    frame.render_widget(Paragraph::new(lines).block(block), area);
}

fn list_line(decision: &Decision, here: bool, selected: bool, app: &App) -> Line<'static> {
    let palette = &app.palette;
    let mut style = Style::default();
    if selected {
        style = style.fg(palette.header_fg).bg(palette.header_bg);
    }
    // The cursor bar, as in the diff: this decision is on the focused hunk.
    let bar = Span::styled(if here { "▌" } else { " " }, palette.cursor);
    let note = if decision.places.iter().any(|p| p.hunk.is_some()) {
        ""
    } else if decision.places.iter().any(|p| p.found.is_some()) {
        "  (outside the diff)"
    } else {
        "  (stale)"
    };
    Line::from(vec![
        bar,
        badge(decision.class, palette),
        Span::styled(format!(" {} {}{note} ", decision.id, decision.title), style),
    ])
}

/// The selected decision in full, wrapped to `width`.
fn details(app: &App, width: usize) -> Vec<Line<'static>> {
    let palette = &app.palette;
    let decision = &app.decisions[app.decision_view.selected];
    let heading = Style::default()
        .fg(palette.highlight_fg)
        .add_modifier(Modifier::BOLD);
    let mut lines = Vec::new();
    let title = format!("{} {}", decision.id, decision.title);
    lines.extend(
        wrap(&title, width)
            .into_iter()
            .map(|l| Line::styled(l, heading)),
    );
    for (name, text) in [
        ("Problem", &decision.problem),
        ("Reasoning", &decision.reasoning),
    ] {
        if !text.trim().is_empty() {
            lines.push(Line::default());
            lines.push(Line::styled(name, heading));
            lines.extend(wrap(text, width).into_iter().map(Line::raw));
        }
    }
    if !decision.places.is_empty() {
        lines.push(Line::default());
        lines.push(Line::styled("Places", heading));
    }
    for (i, place) in decision.places.iter().enumerate() {
        let selected = i == app.decision_view.place;
        let bar = if selected { "▌ " } else { "  " };
        lines.push(Line::from(vec![
            Span::styled(bar, palette.cursor),
            Span::raw(place_text(place)),
        ]));
        lines.push(Line::styled(
            format!("    {}", place.text),
            Style::default().fg(palette.gutter),
        ));
    }
    lines
}

fn place_text(place: &Place) -> String {
    let Place { file, line, .. } = place;
    match (place.found, place.hunk) {
        (Some(now), Some(_)) => format!("{file}:{now}"),
        (Some(now), None) => format!("{file}:{now}  (outside the diff)"),
        (None, _) => format!("{file}:{line}  (stale: the line is gone)"),
    }
}

/// Wrap plain text at spaces, breaking only words longer than a whole line.
fn wrap(text: &str, width: usize) -> Vec<String> {
    let width = width.max(1);
    let mut lines = Vec::new();
    for paragraph in text.trim().lines() {
        let mut line = String::new();
        let mut used = 0;
        for word in paragraph.split_whitespace() {
            let word: Vec<char> = word.chars().collect();
            if used > 0 && used + 1 + word.len() > width {
                lines.push(std::mem::take(&mut line));
                used = 0;
            }
            if used > 0 {
                line.push(' ');
                used += 1;
            }
            for c in word {
                if used == width {
                    lines.push(std::mem::take(&mut line));
                    used = 0;
                }
                line.push(c);
                used += 1;
            }
        }
        lines.push(line);
    }
    lines
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::decisions::{Id, Log};
    use crate::model::{DecisionView, DiffRow, FileEntry, FileStatus, Hunk, Mode, ViewMode};
    use crate::render::{render, Highlighter};
    use crate::theme::Theme;
    use ratatui::backend::TestBackend;
    use ratatui::Terminal;

    fn place(file: &str, line: u32, found: Option<u32>) -> Place {
        Place {
            file: file.to_string(),
            line,
            text: format!("text {line}"),
            found,
            hunk: None,
        }
    }

    fn decision(id: u64, class: Class, places: Vec<Place>) -> Decision {
        Decision {
            id: Id::Number(id),
            title: format!("title-{id}"),
            class,
            problem: "the problem".to_string(),
            reasoning: "the reasoning".to_string(),
            places,
        }
    }

    /// One file with two hunks. The first hunk holds two decisions.
    fn app() -> App {
        let hunks = vec![
            Hunk::new(
                1,
                1,
                vec![DiffRow::added(1, "a"), DiffRow::added(2, "b")],
                "",
            ),
            Hunk::new(9, 9, vec![DiffRow::added(9, "c")], ""),
        ];
        let mut app = App::new(vec![FileEntry::new("f.rs", FileStatus::Modified, hunks)]);
        app.set_decisions(Log {
            decisions: vec![
                decision(1, Class::Answer, vec![place("f.rs", 1, Some(1))]),
                decision(2, Class::Repair, vec![place("f.rs", 2, Some(2))]),
                decision(3, Class::Repair, vec![place("g.rs", 5, Some(5))]),
                decision(4, Class::Undo, vec![place("f.rs", 7, None)]),
                decision(5, Class::Undo, vec![]),
            ],
            notice: None,
        });
        app
    }

    fn screen(app: &App, width: u16, height: u16) -> Vec<String> {
        let mut term = Terminal::new(TestBackend::new(width, height)).unwrap();
        term.draw(|f| render(f, app, &Highlighter::new())).unwrap();
        let cells = term.backend().buffer().content();
        cells
            .chunks(width as usize)
            .map(|row| row.iter().map(|c| c.symbol()).collect())
            .collect()
    }

    #[test]
    fn strip_names_the_most_serious_decision_on_the_hunk() {
        let mut app = app();
        let strip = &screen(&app, 100, 12)[10];
        assert!(strip.contains("ANSWER"), "{strip}");
        assert!(strip.contains("1 more here"));
        assert!(strip.contains("1 title-1"));

        app.cur_hunk = 1;
        let strip = &screen(&app, 100, 12)[10];
        assert!(strip.contains("1 answer · 2 repair · 2 undo · none on this hunk"));

        // One decision only: nothing more to announce.
        app.decisions.truncate(1);
        app.cur_hunk = 0;
        assert!(!screen(&app, 100, 12)[10].contains("more here"));
    }

    #[test]
    fn without_decisions_there_is_no_strip() {
        let mut app = app();
        app.decisions.clear();
        assert!(!screen(&app, 100, 12)[10].contains("decision"));
    }

    #[test]
    fn panel_lists_everything_and_details_the_selection() {
        let mut app = app();
        app.mode = Mode::Decisions;
        let text = screen(&app, 100, 40).join("\n");
        for part in [
            "decisions 1/5",
            "Enter go to place",
            "▌ ANSWER   1 title-1",
            "3 title-3  (outside the diff)",
            "4 title-4  (stale)",
            "the problem",
            "the reasoning",
            "▌ f.rs:1 ",
            "text 1",
        ] {
            assert!(text.contains(part), "missing {part:?} in\n{text}");
        }
        for (selected, part) in [
            (2, "g.rs:5  (outside the diff)"),
            (3, "f.rs:7  (stale: the line is gone)"),
        ] {
            app.decision_view.selected = selected;
            assert!(screen(&app, 100, 40).join("\n").contains(part));
        }
        // Nothing to say about places that do not exist.
        app.decision_view.selected = 4;
        assert!(!screen(&app, 100, 40).join("\n").contains("Places"));
    }

    #[test]
    fn a_short_panel_scrolls_its_list_and_details() {
        let mut app = app();
        app.mode = Mode::Decisions;
        app.decision_view = DecisionView {
            selected: 4,
            ..DecisionView::default()
        };
        // Only three rows for the list, so the selection must scroll into view.
        let text = screen(&app, 60, 14).join("\n");
        assert!(text.contains("5 title-5") && !text.contains("1 title-1"));

        app.decision_view.selected = 0;
        let (width, body_height) = (60, 14 - 3);
        app.decision_view.scroll = max_scroll(&app, width, body_height);
        assert!(app.decision_view.scroll > 0);
        assert!(screen(&app, 60, 14).join("\n").contains("text 1"));
        // Even a hopelessly small terminal must not panic.
        for height in 0..8 {
            screen(&app, 3, height);
        }
    }

    #[test]
    fn flat_themes_colour_classes_without_a_background() {
        let flat = Theme::Minimal.palette();
        let banded = Theme::Default.palette();
        for class in Class::REVIEW_ORDER {
            assert_eq!(class_style(class, &flat).bg, None);
            assert!(class_style(class, &banded).bg.is_some());
        }
    }

    #[test]
    fn wrap_breaks_at_spaces_and_inside_overlong_words() {
        assert_eq!(wrap("one two three", 7), ["one two", "three"]);
        assert_eq!(wrap("a abcdef", 4), ["a", "abcd", "ef"]);
        assert_eq!(wrap("one\n\ntwo", 9), ["one", "", "two"]);
        assert!(wrap(" ", 9).is_empty());
    }

    #[test]
    fn a_bookmark_marks_only_the_first_line_of_a_wrapped_row() {
        let long = "x".repeat(60);
        let hunk = Hunk::new(1, 1, vec![DiffRow::added(1, &long)], "");
        let mut app = App::new(vec![FileEntry::new(
            "f.rs",
            FileStatus::Modified,
            vec![hunk],
        )]);
        let plain = screen(&app, 50, 12);
        assert!(plain[1].starts_with('▌'), "no log, no margin: {}", plain[1]);
        app.set_decisions(Log {
            decisions: vec![decision(1, Class::Repair, vec![place("f.rs", 1, Some(1))])],
            notice: None,
        });
        for view in [ViewMode::Split, ViewMode::Inline] {
            app.view = view;
            let lines = screen(&app, 50, 12);
            assert!(lines[1].starts_with("R▶▌"), "{}", lines[1]);
            assert!(lines[2].starts_with("    ") && lines[2].contains('x'));
            // The margin came out of the text's width: nothing is cut off.
            let shown: usize = lines.iter().map(|l| l.matches('x').count()).sum();
            assert_eq!(shown, 60);
        }
    }

    #[test]
    fn noir_ranks_classes_from_bright_to_dark() {
        let noir = Theme::Noir.palette();
        let shades = [Class::Answer, Class::Migrate, Class::Repair, Class::Undo]
            .map(|class| format!("{:?}", class_color(class, &noir)));
        let expected = [255, 195, 135, 75].map(|v| format!("Rgb({v}, {v}, {v})"));
        assert_eq!(shades, expected);
        // The letter stays readable at the dark end.
        assert_ne!(
            filled_style(Class::Undo, &noir).fg,
            filled_style(Class::Answer, &noir).fg
        );
    }
}
