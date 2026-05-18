use crate::model::app::{App, Modal};
use ratatui::{
    layout::{Constraint, Direction, Layout, Rect},
    style::{Modifier, Style},
    widgets::{Block, Borders, Clear, List, ListItem, Paragraph},
    Frame,
};

pub fn render(f: &mut Frame, area: Rect, app: &App) {
    match &app.modal {
        Modal::None => {}
        Modal::TablePicker { highlighted } => render_table_picker(f, area, app, *highlighted),
        Modal::SavePrompt { .. } => render_save_prompt(f, area),
        Modal::DeleteConfirm { rowid } => render_delete_confirm(f, area, *rowid),
        Modal::Fatal(msg) => render_fatal(f, area, msg),
    }
}

fn centered(area: Rect, w: u16, h: u16) -> Rect {
    let v = Layout::default()
        .direction(Direction::Vertical)
        .constraints([
            Constraint::Min(0),
            Constraint::Length(h),
            Constraint::Min(0),
        ])
        .split(area);
    Layout::default()
        .direction(Direction::Horizontal)
        .constraints([
            Constraint::Min(0),
            Constraint::Length(w),
            Constraint::Min(0),
        ])
        .split(v[1])[1]
}

fn render_table_picker(f: &mut Frame, area: Rect, app: &App, highlighted: usize) {
    let rect = centered(area, 40, (app.tables.len() as u16 + 2).min(20));
    let items: Vec<ListItem> = app
        .tables
        .iter()
        .enumerate()
        .map(|(i, t)| {
            let mut item = ListItem::new(t.clone());
            if i == highlighted {
                item = item.style(Style::default().add_modifier(Modifier::REVERSED));
            }
            item
        })
        .collect();
    f.render_widget(Clear, rect);
    f.render_widget(
        List::new(items).block(Block::default().borders(Borders::ALL).title("Select table")),
        rect,
    );
}

fn render_save_prompt(f: &mut Frame, area: Rect) {
    let rect = centered(area, 50, 5);
    f.render_widget(Clear, rect);
    f.render_widget(
        Paragraph::new("You have unsaved changes. [S]ave  [D]iscard  [C]ancel").block(
            Block::default()
                .borders(Borders::ALL)
                .title("Unsaved changes"),
        ),
        rect,
    );
}

fn render_delete_confirm(f: &mut Frame, area: Rect, rowid: i64) {
    let rect = centered(area, 60, 5);
    f.render_widget(Clear, rect);
    f.render_widget(
        Paragraph::new(format!(
            "Delete row {rowid} with unsaved edits?  [Y]es  [N]o"
        ))
        .block(
            Block::default()
                .borders(Borders::ALL)
                .title("Confirm delete"),
        ),
        rect,
    );
}

fn render_fatal(f: &mut Frame, area: Rect, msg: &str) {
    let rect = centered(area, 60, 7);
    f.render_widget(Clear, rect);
    f.render_widget(
        Paragraph::new(format!("{msg}\n\nPress any key to exit"))
            .style(Style::default().add_modifier(Modifier::BOLD))
            .block(Block::default().borders(Borders::ALL).title("Fatal error")),
        rect,
    );
}
