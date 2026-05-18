use crate::model::app::{App, EditMode, Focus};
use ratatui::{
    layout::{Constraint, Direction, Layout, Rect},
    style::{Modifier, Style},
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
        if matches!(app.focus, Focus::Selector(p) if p == i) {
            block = block.border_style(Style::default().add_modifier(Modifier::BOLD));
        }
        f.render_widget(Paragraph::new(val).block(block), cells[i]);
    }
}
