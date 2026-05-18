pub mod buttons;
pub mod create;
pub mod delete;
pub mod edit;
pub mod focus;
pub mod response;
pub mod table_switch;

use crate::db::request::*;
use crate::event::actions::Action;
use crate::model::app::{App, ButtonId, Modal, SavePromptNext};

#[derive(Debug, PartialEq)]
pub enum SideEffect {
    DbRequest(DbRequest),
    ArmFilterDebounce,
    ArmPersistDebounce,
    Quit,
}

pub fn apply_action(app: &mut App, action: Action, gen: &ReqIdGen) -> Vec<SideEffect> {
    use Action::*;
    let mut fx = Vec::new();
    match action {
        None => {}
        Quit => {
            if app.dirty.dirty_count() > 0 {
                app.modal = Modal::SavePrompt {
                    next: SavePromptNext::Exit,
                };
            } else {
                fx.push(SideEffect::Quit);
            }
        }
        FocusNext => app.focus = focus::next(&app.focus, app.order.len()),
        FocusPrev => app.focus = focus::prev(&app.focus, app.order.len()),
        MoveLeft => focus::move_in_focus(app, -1, 0),
        MoveRight => focus::move_in_focus(app, 1, 0),
        MoveUp => focus::move_in_focus(app, 0, -1),
        MoveDown => focus::move_in_focus(app, 0, 1),
        SwapColumnLeft => focus::swap_column(app, -1, &mut fx),
        SwapColumnRight => focus::swap_column(app, 1, &mut fx),
        OpenTablePicker => {
            let h = app
                .tables
                .iter()
                .position(|t| Some(t) == app.current_table.as_ref())
                .unwrap_or(0);
            app.modal = Modal::TablePicker { highlighted: h };
        }
        ClosePopup => {
            app.modal = Modal::None;
        }
        ConfirmModal => {
            if let Modal::TablePicker { highlighted } = app.modal.clone() {
                let t = app.tables.get(highlighted).cloned();
                app.modal = Modal::None;
                if let Some(t) = t {
                    table_switch::request_switch(app, t, gen, &mut fx);
                }
            }
        }
        SelectTable(t) => table_switch::request_switch(app, t, gen, &mut fx),
        EnterEdit => edit::start(app),
        CancelEdit => {
            app.edit = crate::model::app::EditMode::None;
        }
        CommitEdit => edit::commit(app, &mut fx),
        SetEditNull => edit::set_null(app),
        InsertChar(c) => edit::insert(app, c),
        Backspace => edit::backspace(app),
        Press(b) => buttons::press(app, b, gen, &mut fx),
        ResolveSavePrompt { save } => resolve_save_prompt(app, save, gen, &mut fx),
        CreateRow => create::request_create(app, gen, &mut fx),
        DeleteRow => delete::request_delete(app, gen, &mut fx),
        ResolveDeleteConfirm { confirm } => delete::resolve_confirm(app, confirm, gen, &mut fx),
    }
    fx
}

fn resolve_save_prompt(app: &mut App, save: bool, gen: &ReqIdGen, fx: &mut Vec<SideEffect>) {
    let next = match app.modal.clone() {
        Modal::SavePrompt { next } => next,
        _ => return,
    };
    if save {
        // Fire Save; the response handler will then perform `next`.
        buttons::press(app, ButtonId::Save, gen, fx);
        app.modal = Modal::SavePrompt { next }; // keep modal until SaveResult arrives
    } else {
        // Discard dirty and perform next immediately.
        app.dirty.clear();
        app.modal = Modal::None;
        match next {
            SavePromptNext::SwitchTable(t) => table_switch::request_switch(app, t, gen, fx),
            SavePromptNext::Exit => fx.push(SideEffect::Quit),
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::model::app::App;

    fn setup() -> App {
        let mut a = App::new("/tmp/x.db".into());
        a.tables = vec!["users".into(), "zz_notes".into()];
        a.current_table = Some("users".into());
        a.columns = vec![
            ColumnMeta {
                name: "id".into(),
                declared_type: "INTEGER".into(),
                kind: ColumnKind::Integer,
                notnull: true,
                pk_index: 1,
            },
            ColumnMeta {
                name: "name".into(),
                declared_type: "TEXT".into(),
                kind: ColumnKind::Text,
                notnull: false,
                pk_index: 0,
            },
        ];
        a.order = vec![0, 1];
        a.selectors = vec![
            Selector {
                column: "id".into(),
                kind: ColumnKind::Integer,
                value: None,
            },
            Selector {
                column: "name".into(),
                kind: ColumnKind::Text,
                value: None,
            },
        ];
        a.rows = vec![
            Row {
                rowid: 1,
                values: vec![Value::Integer(1), Value::Text("Alice".into())],
            },
            Row {
                rowid: 2,
                values: vec![Value::Integer(2), Value::Text("Bob".into())],
            },
        ];
        a.render_rows = 5;
        a
    }

    #[test]
    fn quit_with_dirty_opens_save_prompt() {
        let g = ReqIdGen::new();
        let mut a = setup();
        a.dirty.set(1, 1, Value::Text("X".into()));
        let fx = apply_action(&mut a, Action::Quit, &g);
        assert!(matches!(
            a.modal,
            Modal::SavePrompt {
                next: SavePromptNext::Exit
            }
        ));
        assert!(!fx.contains(&SideEffect::Quit));
    }

    #[test]
    fn save_prompt_discard_then_exit_emits_quit() {
        let g = ReqIdGen::new();
        let mut a = setup();
        a.dirty.set(1, 1, Value::Text("X".into()));
        apply_action(&mut a, Action::Quit, &g);
        let fx = apply_action(&mut a, Action::ResolveSavePrompt { save: false }, &g);
        assert_eq!(a.dirty.dirty_count(), 0);
        assert_eq!(a.modal, Modal::None);
        assert!(fx.contains(&SideEffect::Quit));
    }

    #[test]
    fn save_prompt_discard_then_switch_table_does_switch() {
        let g = ReqIdGen::new();
        let mut a = setup();
        a.dirty.set(1, 1, Value::Text("X".into()));
        apply_action(&mut a, Action::SelectTable("zz_notes".into()), &g);
        assert!(matches!(a.modal, Modal::SavePrompt { .. }));
        let fx = apply_action(&mut a, Action::ResolveSavePrompt { save: false }, &g);
        assert_eq!(a.current_table.as_deref(), Some("zz_notes"));
        assert_eq!(a.dirty.dirty_count(), 0);
        // request_switch dispatches a LoadSchema.
        assert!(fx
            .iter()
            .any(|f| matches!(f, SideEffect::DbRequest(DbRequest::LoadSchema { .. }))));
    }
}
