use crate::db::request::Value;
use crate::model::app::{App, CellDisplay, Focus};
use ratatui::{
    layout::Rect,
    style::{Color, Modifier, Style},
    widgets::{Block, Borders, Cell, Row as TR, Table},
    Frame,
};

pub fn render(f: &mut Frame, area: Rect, app: &App) {
    let cols = app.current_columns_in_order();
    let header_cells: Vec<Cell> = std::iter::once(Cell::from("ROWID"))
        .chain(cols.iter().map(|c| Cell::from(c.name.clone())))
        .collect();
    let header = TR::new(header_cells).style(Style::default().add_modifier(Modifier::BOLD));

    let end = (app.render_start + app.render_rows.saturating_sub(1)).min(app.rows.len());
    let mut rows: Vec<TR> = Vec::new();
    for r in app.render_start..end {
        let rowid = app.rows[r].rowid.to_string();
        let mut cells = vec![Cell::from(rowid)];
        for (display_col, _meta) in cols.iter().enumerate() {
            let col_idx = app.order[display_col];
            let (text, style) = match app.cell_display(r, col_idx) {
                Some(CellDisplay::Clean(v)) => (render_value(v), value_style(v)),
                Some(CellDisplay::Dirty(v)) => (
                    render_value(v),
                    Style::default()
                        .fg(Color::Yellow)
                        .add_modifier(Modifier::BOLD),
                ),
                None => (String::new(), Style::default()),
            };
            let mut cell = Cell::from(text).style(style);
            if matches!(app.focus, Focus::Grid { row, col }
                if row == r && col == display_col)
            {
                cell = cell.style(style.add_modifier(Modifier::REVERSED));
            }
            cells.push(cell);
        }
        rows.push(TR::new(cells));
    }
    let widths: Vec<ratatui::layout::Constraint> =
        std::iter::once(ratatui::layout::Constraint::Length(7))
            .chain(cols.iter().map(|_| ratatui::layout::Constraint::Min(8)))
            .collect();
    let mut block = Block::default().borders(Borders::ALL);
    if matches!(app.focus, Focus::Grid { .. }) {
        block = block.border_style(Style::default().fg(Color::Red));
    }
    f.render_widget(Table::new(rows, widths).header(header).block(block), area);
}

fn render_value(v: &Value) -> String {
    match v {
        Value::Null => "NULL".into(),
        Value::Integer(i) => i.to_string(),
        Value::Real(f) => f.to_string(),
        Value::Text(s) => s.clone(),
        Value::Blob(n) => format!("<BLOB {n} bytes>"),
    }
}
fn value_style(v: &Value) -> Style {
    if matches!(v, Value::Null) {
        Style::default()
            .fg(Color::DarkGray)
            .add_modifier(Modifier::DIM)
    } else {
        Style::default()
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::model::app::App;
    use ratatui::{backend::TestBackend, layout::Rect, Terminal};

    fn render_grid_with_focus(focus_set: bool) -> ratatui::buffer::Buffer {
        let mut a = App::new("/tmp/x.db".into());
        if focus_set {
            a.focus = Focus::Grid { row: 0, col: 0 };
        } else {
            a.focus = Focus::TablePicker;
        }
        let mut t = Terminal::new(TestBackend::new(40, 10)).unwrap();
        t.draw(|f| render(f, Rect::new(0, 0, 40, 8), &a)).unwrap();
        t.backend().buffer().clone()
    }

    #[test]
    fn border_is_red_when_focused() {
        let buf = render_grid_with_focus(true);
        let cell = buf.cell((0, 0)).unwrap();
        assert_eq!(cell.fg, ratatui::style::Color::Red);
    }

    #[test]
    fn border_is_default_when_unfocused() {
        let buf = render_grid_with_focus(false);
        let cell = buf.cell((0, 0)).unwrap();
        assert_ne!(cell.fg, ratatui::style::Color::Red);
    }
}
