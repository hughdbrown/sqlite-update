use crate::model::app::{App, ButtonId, EditMode, Focus, Modal};
use ratatui::{
    layout::Rect,
    style::{Modifier, Style},
    widgets::Paragraph,
    Frame,
};

pub fn render(f: &mut Frame, area: Rect, app: &App) {
    let text = hint_for(app);
    let p = Paragraph::new(text).style(Style::default().add_modifier(Modifier::DIM));
    f.render_widget(p, area);
}

/// Pick the keypress hint string based on the app's current mode.
/// Precedence: edit mode > modal > focus.
fn hint_for(app: &App) -> &'static str {
    // Edit mode takes precedence over everything.
    match &app.edit {
        EditMode::Cell { error: Some(_), .. } => {
            return "Type to fix  Enter retry  Esc cancel  Ctrl-N NULL"
        }
        EditMode::Cell { .. } => return "Type to edit  Enter commit  Esc cancel  Ctrl-N NULL",
        EditMode::SelectorValue { .. } => return "Type to filter  Enter apply  Esc cancel",
        EditMode::None => {}
    }
    // Modal next.
    match &app.modal {
        Modal::TablePicker { .. } => return "↑↓ choose  Enter select  Esc cancel",
        Modal::SavePrompt { .. } => return "S save  D discard  C cancel",
        Modal::Fatal(_) => return "Press any key to exit",
        Modal::None => {}
    }
    // Normal mode — branch on focus.
    match app.focus {
        Focus::TablePicker => "Enter open picker  Tab next  Ctrl-Q quit",
        Focus::Selector(_) => {
            "Enter to type  Ctrl-←/→ reorder  ←→ next selector  Tab next  Ctrl-Q quit"
        }
        Focus::Grid { .. } => "←↑→↓ navigate  Enter edit  Tab next  Ctrl-Q quit",
        Focus::Button(ButtonId::Save) => "Enter save  Tab next  Ctrl-Q quit",
        Focus::Button(ButtonId::Clear) => "Enter clear all edits  Tab next  Ctrl-Q quit",
        Focus::Button(ButtonId::Exit) => "Enter exit  Tab next  Ctrl-Q quit",
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn app() -> App {
        App::new("/tmp/x.db".into())
    }

    #[test]
    fn default_focus_is_table_picker_hint() {
        assert!(hint_for(&app()).contains("open picker"));
    }

    #[test]
    fn grid_focus_shows_arrow_navigation() {
        let mut a = app();
        a.focus = Focus::Grid { row: 0, col: 0 };
        assert!(hint_for(&a).contains("navigate"));
        assert!(hint_for(&a).contains("Enter edit"));
    }

    #[test]
    fn cell_edit_mode_shows_commit_cancel_null() {
        let mut a = app();
        a.edit = EditMode::Cell {
            rowid: 1,
            col: 0,
            buffer: "x".into(),
            error: None,
        };
        let h = hint_for(&a);
        assert!(h.contains("Enter commit"));
        assert!(h.contains("Esc cancel"));
        assert!(h.contains("Ctrl-N NULL"));
    }

    #[test]
    fn cell_edit_error_shows_retry() {
        let mut a = app();
        a.edit = EditMode::Cell {
            rowid: 1,
            col: 0,
            buffer: "bad".into(),
            error: Some("not an integer".into()),
        };
        assert!(hint_for(&a).contains("Enter retry"));
    }

    #[test]
    fn selector_value_edit_shows_apply() {
        let mut a = app();
        a.edit = EditMode::SelectorValue {
            col: 0,
            buffer: "x".into(),
        };
        assert!(hint_for(&a).contains("Enter apply"));
    }

    #[test]
    fn save_prompt_modal_shows_sdc() {
        let mut a = app();
        a.modal = Modal::SavePrompt {
            next: crate::model::app::SavePromptNext::Exit,
        };
        let h = hint_for(&a);
        assert!(h.contains("S save"));
        assert!(h.contains("D discard"));
        assert!(h.contains("C cancel"));
    }

    #[test]
    fn table_picker_modal_shows_choose_select() {
        let mut a = app();
        a.modal = Modal::TablePicker { highlighted: 0 };
        let h = hint_for(&a);
        assert!(h.contains("choose"));
        assert!(h.contains("Enter select"));
    }

    #[test]
    fn edit_mode_takes_precedence_over_modal_over_focus() {
        let mut a = app();
        a.focus = Focus::Grid { row: 0, col: 0 };
        a.modal = Modal::TablePicker { highlighted: 0 };
        a.edit = EditMode::Cell {
            rowid: 1,
            col: 0,
            buffer: "x".into(),
            error: None,
        };
        // Cell edit should win.
        assert!(hint_for(&a).contains("Enter commit"));
    }
}
