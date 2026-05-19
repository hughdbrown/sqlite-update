use crate::model::app::{App, EditMode, Focus};
use ratatui::{
    layout::{Constraint, Direction, Layout, Rect},
    style::{Color, Modifier, Style},
    widgets::{Block, Borders, Paragraph},
    Frame,
};

pub fn render(f: &mut Frame, area: Rect, app: &App) {
    let cols = app.current_columns_in_order();
    if cols.is_empty() {
        f.render_widget(
            Block::default().borders(Borders::ALL).title("Selectors"),
            area,
        );
        return;
    }
    let constraints: Vec<Constraint> = cols.iter().map(|_| Constraint::Min(8)).collect();
    let cells = Layout::default()
        .direction(Direction::Horizontal)
        .constraints(constraints)
        .split(area);
    let zone_focused = matches!(app.focus, Focus::Selector(_));
    for (i, c) in cols.iter().enumerate() {
        let col_idx = app.order[i];
        let val = match &app.edit {
            EditMode::SelectorValue { col, buffer } if *col == col_idx => buffer.clone(),
            _ => app
                .selectors
                .get(col_idx)
                .and_then(|s| s.value.clone())
                .unwrap_or_default(),
        };
        let mut block = Block::default().borders(Borders::ALL).title(c.name.clone());
        let mut border_style = Style::default();
        if zone_focused {
            border_style = border_style.fg(Color::Red);
        }
        if matches!(app.focus, Focus::Selector(p) if p == i) {
            border_style = border_style.add_modifier(Modifier::BOLD);
        }
        block = block.border_style(border_style);
        f.render_widget(Paragraph::new(val).block(block), cells[i]);
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::db::request::{ColumnKind, ColumnMeta, Selector};
    use crate::model::app::App;
    use ratatui::{backend::TestBackend, layout::Rect, Terminal};

    fn app_with_one_column() -> App {
        let mut a = App::new("/tmp/x.db".into());
        a.current_table = Some("users".into());
        a.columns = vec![ColumnMeta {
            name: "id".into(),
            declared_type: "INTEGER".into(),
            kind: ColumnKind::Integer,
            notnull: true,
            pk_index: 1,
        }];
        a.order = vec![0];
        a.selectors = vec![Selector {
            column: "id".into(),
            kind: ColumnKind::Integer,
            value: None,
        }];
        a
    }

    fn render_selectors_with_focus(focus_set: bool) -> ratatui::buffer::Buffer {
        let mut a = app_with_one_column();
        if focus_set {
            a.focus = Focus::Selector(0);
        } else {
            a.focus = Focus::Grid { row: 0, col: 0 };
        }
        let mut t = Terminal::new(TestBackend::new(40, 5)).unwrap();
        t.draw(|f| render(f, Rect::new(0, 0, 40, 3), &a)).unwrap();
        t.backend().buffer().clone()
    }

    #[test]
    fn border_is_red_when_focused() {
        let buf = render_selectors_with_focus(true);
        let cell = buf.cell((0, 0)).unwrap();
        assert_eq!(cell.fg, ratatui::style::Color::Red);
    }

    #[test]
    fn border_is_default_when_unfocused() {
        let buf = render_selectors_with_focus(false);
        let cell = buf.cell((0, 0)).unwrap();
        assert_ne!(cell.fg, ratatui::style::Color::Red);
    }
}
