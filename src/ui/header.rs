use crate::model::app::{App, Focus};
use ratatui::{
    layout::Rect,
    style::{Color, Style},
    widgets::{Block, Borders, Paragraph},
    Frame,
};

pub fn render(f: &mut Frame, area: Rect, app: &App) {
    let table = app.current_table.as_deref().unwrap_or("(no table)");
    let title = format!("sqlite-update — {}", app.db_path.display());
    let body = format!("Table: {table}");
    let mut block = Block::default().borders(Borders::ALL).title(title);
    if matches!(app.focus, Focus::TablePicker) {
        block = block.border_style(Style::default().fg(Color::Red));
    }
    f.render_widget(Paragraph::new(body).block(block), area);
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::model::app::App;
    use ratatui::{backend::TestBackend, layout::Rect, Terminal};

    fn render_header_with_focus(focus_set: bool) -> ratatui::buffer::Buffer {
        let mut a = App::new("/tmp/x.db".into());
        if focus_set {
            a.focus = Focus::TablePicker;
        } else {
            a.focus = Focus::Grid { row: 0, col: 0 };
        }
        let mut t = Terminal::new(TestBackend::new(40, 5)).unwrap();
        t.draw(|f| render(f, Rect::new(0, 0, 40, 3), &a)).unwrap();
        t.backend().buffer().clone()
    }

    #[test]
    fn border_is_red_when_focused() {
        let buf = render_header_with_focus(true);
        let cell = buf.cell((0, 0)).unwrap();
        assert_eq!(cell.fg, ratatui::style::Color::Red);
    }

    #[test]
    fn border_is_default_when_unfocused() {
        let buf = render_header_with_focus(false);
        let cell = buf.cell((0, 0)).unwrap();
        assert_ne!(cell.fg, ratatui::style::Color::Red);
    }
}
