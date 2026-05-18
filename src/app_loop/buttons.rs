use crate::app_loop::SideEffect;
use crate::db::request::*;
use crate::model::app::{App, ButtonId, Modal, SavePromptNext};

pub fn press(app: &mut App, b: ButtonId, gen: &ReqIdGen, fx: &mut Vec<SideEffect>) {
    match b {
        ButtonId::Save => {
            if app.dirty.dirty_count() == 0 {
                return;
            }
            let table = match &app.current_table {
                Some(t) => t.clone(),
                None => return,
            };
            let col_names: Vec<String> = app.columns.iter().map(|c| c.name.clone()).collect();
            let edits = app.dirty.to_edits(&col_names);
            app.saving = true;
            fx.push(SideEffect::DbRequest(DbRequest::Save {
                req_id: gen.next(),
                table,
                edits,
            }));
        }
        ButtonId::Clear => app.dirty.clear(),
        ButtonId::Exit => {
            if app.dirty.dirty_count() > 0 {
                app.modal = Modal::SavePrompt {
                    next: SavePromptNext::Exit,
                };
            } else {
                fx.push(SideEffect::Quit);
            }
        }
    }
}
