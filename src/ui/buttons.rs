use crate::model::app::{App, ButtonId, Focus};
use ratatui::{
    layout::{Constraint, Direction, Layout, Rect},
    style::{Color, Modifier, Style},
    widgets::{Block, Borders, Paragraph},
    Frame,
};

pub fn render(f: &mut Frame, area: Rect, app: &App) {
    let cells = Layout::default()
        .direction(Direction::Horizontal)
        .constraints([
            Constraint::Length(10),
            Constraint::Length(11),
            Constraint::Length(10),
            Constraint::Min(0),
        ])
        .split(area);
    let zone_focused = matches!(app.focus, Focus::Button(_));
    for (idx, (label, id)) in [
        (" Save ", ButtonId::Save),
        (" Clear ", ButtonId::Clear),
        (" Exit ", ButtonId::Exit),
    ]
    .iter()
    .enumerate()
    {
        let mut block = Block::default().borders(Borders::ALL);
        let mut border_style = Style::default();
        if zone_focused {
            border_style = border_style.fg(Color::Red);
        }
        if matches!(app.focus, Focus::Button(b) if b == *id) {
            border_style = border_style.add_modifier(Modifier::REVERSED);
        }
        block = block.border_style(border_style);
        f.render_widget(Paragraph::new(*label).block(block), cells[idx]);
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::model::app::App;
    use ratatui::{backend::TestBackend, layout::Rect, Terminal};

    fn render_buttons_with_focus(focus_set: bool) -> ratatui::buffer::Buffer {
        let mut a = App::new("/tmp/x.db".into());
        if focus_set {
            a.focus = Focus::Button(ButtonId::Save);
        } else {
            a.focus = Focus::Grid { row: 0, col: 0 };
        }
        let mut t = Terminal::new(TestBackend::new(40, 5)).unwrap();
        t.draw(|f| render(f, Rect::new(0, 0, 40, 3), &a)).unwrap();
        t.backend().buffer().clone()
    }

    #[test]
    fn border_is_red_when_focused() {
        let buf = render_buttons_with_focus(true);
        let cell = buf.cell((0, 0)).unwrap();
        assert_eq!(cell.fg, ratatui::style::Color::Red);
    }

    #[test]
    fn border_is_default_when_unfocused() {
        let buf = render_buttons_with_focus(false);
        let cell = buf.cell((0, 0)).unwrap();
        assert_ne!(cell.fg, ratatui::style::Color::Red);
    }
}
