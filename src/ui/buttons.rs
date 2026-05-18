use crate::model::app::{App, ButtonId, Focus};
use ratatui::{
    layout::{Constraint, Direction, Layout, Rect},
    style::{Modifier, Style},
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
    for (idx, (label, id)) in [
        (" Save ", ButtonId::Save),
        (" Clear ", ButtonId::Clear),
        (" Exit ", ButtonId::Exit),
    ]
    .iter()
    .enumerate()
    {
        let mut block = Block::default().borders(Borders::ALL);
        if matches!(app.focus, Focus::Button(b) if b == *id) {
            block = block.border_style(Style::default().add_modifier(Modifier::REVERSED));
        }
        f.render_widget(Paragraph::new(*label).block(block), cells[idx]);
    }
}
