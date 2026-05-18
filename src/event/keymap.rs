use crate::event::actions::Action;
use crate::model::app::{App, EditMode, Focus, Modal};
use crossterm::event::{KeyCode, KeyEvent, KeyModifiers};

pub fn translate(app: &App, key: KeyEvent) -> Action {
    if !matches!(app.edit, EditMode::None) {
        return translate_edit_mode(key);
    }
    if !matches!(app.modal, Modal::None) {
        return translate_modal(app, key);
    }
    translate_normal(app, key)
}

fn translate_edit_mode(key: KeyEvent) -> Action {
    use Action::*;
    match (key.code, key.modifiers) {
        (KeyCode::Esc, _) => CancelEdit,
        (KeyCode::Enter, _) => CommitEdit,
        (KeyCode::Char('n'), KeyModifiers::CONTROL) => SetEditNull,
        (KeyCode::Char(c), m) if !m.contains(KeyModifiers::CONTROL) => InsertChar(c),
        (KeyCode::Backspace, _) => Backspace,
        _ => None,
    }
}

fn translate_modal(app: &App, key: KeyEvent) -> Action {
    use Action::*;
    match &app.modal {
        Modal::SavePrompt { .. } => match (key.code, key.modifiers) {
            (KeyCode::Char('s') | KeyCode::Char('S'), _) => ResolveSavePrompt { save: true },
            (KeyCode::Char('d') | KeyCode::Char('D'), _) => ResolveSavePrompt { save: false },
            (KeyCode::Char('c') | KeyCode::Char('C') | KeyCode::Esc, _) => ClosePopup,
            _ => None,
        },
        Modal::TablePicker { .. } => match (key.code, key.modifiers) {
            (KeyCode::Esc, _) => ClosePopup,
            (KeyCode::Up, _) => MoveUp,
            (KeyCode::Down, _) => MoveDown,
            (KeyCode::Enter, _) => ConfirmModal,
            _ => None,
        },
        Modal::DeleteConfirm { .. } => match (key.code, key.modifiers) {
            (KeyCode::Char('y') | KeyCode::Char('Y'), _) => ResolveDeleteConfirm { confirm: true },
            (KeyCode::Char('n') | KeyCode::Char('N') | KeyCode::Esc, _) => {
                ResolveDeleteConfirm { confirm: false }
            }
            _ => None,
        },
        Modal::Fatal(_) => Quit,
        Modal::None => None,
    }
}

fn translate_normal(app: &App, key: KeyEvent) -> Action {
    use Action::*;
    match (key.code, key.modifiers) {
        (KeyCode::Char('d'), KeyModifiers::CONTROL) => DeleteRow,
        (KeyCode::Char('n'), KeyModifiers::CONTROL) => CreateRow,
        (KeyCode::Char('c'), KeyModifiers::CONTROL)
        | (KeyCode::Char('q'), KeyModifiers::CONTROL) => Quit,
        (KeyCode::Tab, KeyModifiers::NONE) => FocusNext,
        (KeyCode::BackTab, _) => FocusPrev,
        (KeyCode::Left, KeyModifiers::CONTROL) => SwapColumnLeft,
        (KeyCode::Right, KeyModifiers::CONTROL) => SwapColumnRight,
        (KeyCode::Left, _) => MoveLeft,
        (KeyCode::Right, _) => MoveRight,
        (KeyCode::Up, _) => MoveUp,
        (KeyCode::Down, _) => MoveDown,
        (KeyCode::Enter, _) => match app.focus {
            Focus::TablePicker => OpenTablePicker,
            Focus::Grid { .. } | Focus::Selector(_) => EnterEdit,
            Focus::Button(b) => Press(b),
        },
        _ => None,
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::model::app::{App, ButtonId, SavePromptNext};
    use crossterm::event::{KeyEventKind, KeyEventState};

    fn k(code: KeyCode, m: KeyModifiers) -> KeyEvent {
        KeyEvent {
            code,
            modifiers: m,
            kind: KeyEventKind::Press,
            state: KeyEventState::empty(),
        }
    }
    fn app() -> App {
        App::new("/tmp/x.db".into())
    }

    #[test]
    fn ctrl_c_quits() {
        assert_eq!(
            translate(&app(), k(KeyCode::Char('c'), KeyModifiers::CONTROL)),
            Action::Quit
        );
    }
    #[test]
    fn tab_focus_next() {
        assert_eq!(
            translate(&app(), k(KeyCode::Tab, KeyModifiers::NONE)),
            Action::FocusNext
        );
    }
    #[test]
    fn ctrl_left_swaps_columns() {
        assert_eq!(
            translate(&app(), k(KeyCode::Left, KeyModifiers::CONTROL)),
            Action::SwapColumnLeft
        );
    }
    #[test]
    fn enter_on_table_picker_opens() {
        assert_eq!(
            translate(&app(), k(KeyCode::Enter, KeyModifiers::NONE)),
            Action::OpenTablePicker
        );
    }
    #[test]
    fn enter_on_grid_starts_edit() {
        let mut a = app();
        a.focus = Focus::Grid { row: 0, col: 0 };
        assert_eq!(
            translate(&a, k(KeyCode::Enter, KeyModifiers::NONE)),
            Action::EnterEdit
        );
    }
    #[test]
    fn enter_on_button_presses_it() {
        let mut a = app();
        a.focus = Focus::Button(ButtonId::Save);
        assert_eq!(
            translate(&a, k(KeyCode::Enter, KeyModifiers::NONE)),
            Action::Press(ButtonId::Save)
        );
    }
    #[test]
    fn ctrl_n_in_edit_sets_null() {
        let mut a = app();
        a.edit = EditMode::Cell {
            rowid: 1,
            col: 0,
            buffer: String::new(),
            error: None,
        };
        assert_eq!(
            translate(&a, k(KeyCode::Char('n'), KeyModifiers::CONTROL)),
            Action::SetEditNull
        );
    }
    #[test]
    fn char_in_edit_inserts() {
        let mut a = app();
        a.edit = EditMode::Cell {
            rowid: 1,
            col: 0,
            buffer: String::new(),
            error: None,
        };
        assert_eq!(
            translate(&a, k(KeyCode::Char('x'), KeyModifiers::NONE)),
            Action::InsertChar('x')
        );
    }
    #[test]
    fn s_in_save_prompt_resolves_save() {
        let mut a = app();
        a.modal = Modal::SavePrompt {
            next: SavePromptNext::Exit,
        };
        assert_eq!(
            translate(&a, k(KeyCode::Char('S'), KeyModifiers::NONE)),
            Action::ResolveSavePrompt { save: true }
        );
    }
    #[test]
    fn d_in_save_prompt_resolves_discard() {
        let mut a = app();
        a.modal = Modal::SavePrompt {
            next: SavePromptNext::Exit,
        };
        assert_eq!(
            translate(&a, k(KeyCode::Char('d'), KeyModifiers::NONE)),
            Action::ResolveSavePrompt { save: false }
        );
    }
    #[test]
    fn enter_in_table_picker_confirms() {
        let mut a = app();
        a.modal = Modal::TablePicker { highlighted: 0 };
        assert_eq!(
            translate(&a, k(KeyCode::Enter, KeyModifiers::NONE)),
            Action::ConfirmModal
        );
    }
    #[test]
    fn ctrl_n_in_normal_mode_creates_row() {
        assert_eq!(
            translate(&app(), k(KeyCode::Char('n'), KeyModifiers::CONTROL)),
            Action::CreateRow
        );
    }
    #[test]
    fn ctrl_d_in_normal_mode_deletes_row() {
        assert_eq!(
            translate(&app(), k(KeyCode::Char('d'), KeyModifiers::CONTROL)),
            Action::DeleteRow
        );
    }
    #[test]
    fn y_in_delete_confirm_confirms() {
        let mut a = app();
        a.modal = Modal::DeleteConfirm { rowid: 1 };
        assert_eq!(
            translate(&a, k(KeyCode::Char('y'), KeyModifiers::NONE)),
            Action::ResolveDeleteConfirm { confirm: true }
        );
    }
    #[test]
    fn n_in_delete_confirm_cancels() {
        let mut a = app();
        a.modal = Modal::DeleteConfirm { rowid: 1 };
        assert_eq!(
            translate(&a, k(KeyCode::Char('n'), KeyModifiers::NONE)),
            Action::ResolveDeleteConfirm { confirm: false }
        );
    }
}
