use crate::model::app::App;
use ratatui::{
    layout::Rect,
    widgets::{Block, Borders, Paragraph},
    Frame,
};

pub fn render(f: &mut Frame, area: Rect, app: &App) {
    let table = app.current_table.as_deref().unwrap_or("(no table)");
    let title = format!("sqlite-update — {}", app.db_path.display());
    let body = format!("Table: {table}");
    f.render_widget(
        Paragraph::new(body).block(Block::default().borders(Borders::ALL).title(title)),
        area,
    );
}
