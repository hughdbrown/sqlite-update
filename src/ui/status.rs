use crate::model::app::{App, StatusLevel};
use ratatui::{
    layout::Rect,
    style::{Color, Style},
    widgets::Paragraph,
    Frame,
};

pub fn render(f: &mut Frame, area: Rect, app: &App) {
    let total = app.rows.len();
    let in_view = if total == 0 {
        0
    } else {
        (app.render_rows.saturating_sub(1)).min(total - app.render_start)
    };
    let dirty = app.dirty.dirty_count();
    let saving = if app.saving { " │ Saving…" } else { "" };
    let base = format!("{in_view} of {total} matches │ {dirty} dirty{saving}");
    let text = match &app.status_msg {
        Some((msg, _)) => format!("{base} │ {msg}"),
        None => base,
    };
    let style = match app.status_msg {
        Some((_, StatusLevel::Error)) => Style::default().fg(Color::Red),
        Some((_, StatusLevel::Warning)) => Style::default().fg(Color::Yellow),
        _ => Style::default(),
    };
    f.render_widget(Paragraph::new(text).style(style), area);
}
