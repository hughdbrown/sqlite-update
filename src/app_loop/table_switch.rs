use crate::app_loop::SideEffect;
use crate::db::request::*;
use crate::model::app::{App, EditMode, Focus, Modal, SavePromptNext};

pub fn request_switch(app: &mut App, table: String, gen: &ReqIdGen, fx: &mut Vec<SideEffect>) {
    if Some(&table) == app.current_table.as_ref() {
        return;
    }
    if app.dirty.dirty_count() > 0 {
        app.modal = Modal::SavePrompt {
            next: SavePromptNext::SwitchTable(table),
        };
        return;
    }
    do_switch(app, table, gen, fx);
}

pub fn do_switch(app: &mut App, table: String, gen: &ReqIdGen, fx: &mut Vec<SideEffect>) {
    app.current_table = Some(table.clone());
    app.columns.clear();
    app.order.clear();
    app.selectors.clear();
    app.rows.clear();
    app.render_start = 0;
    app.dirty.clear();
    app.edit = EditMode::None;
    app.modal = Modal::None;
    app.focus = Focus::Selector(0);
    app.epoch += 1;
    fx.push(SideEffect::DbRequest(DbRequest::LoadSchema {
        req_id: gen.next(),
        table,
    }));
}
