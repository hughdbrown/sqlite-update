use crate::app_loop::SideEffect;
use crate::db::request::*;
use crate::model::app::{App, Focus, Modal};

/// Resolve the focused grid cell's ROWID, if any.
fn focused_rowid(app: &App) -> Option<i64> {
    if let Focus::Grid { row, .. } = app.focus {
        return app.rows.get(row).map(|r| r.rowid);
    }
    None
}

pub fn request_delete(app: &mut App, gen: &ReqIdGen, fx: &mut Vec<SideEffect>) {
    let Some(rowid) = focused_rowid(app) else {
        return;
    };
    if app.dirty.row_is_dirty(rowid) {
        app.modal = Modal::DeleteConfirm { rowid };
    } else {
        fire_delete(app, rowid, gen, fx);
    }
}

pub fn resolve_confirm(app: &mut App, confirm: bool, gen: &ReqIdGen, fx: &mut Vec<SideEffect>) {
    let rowid = match app.modal {
        Modal::DeleteConfirm { rowid } => rowid,
        _ => return,
    };
    app.modal = Modal::None;
    if confirm {
        fire_delete(app, rowid, gen, fx);
    }
}

fn fire_delete(app: &mut App, rowid: i64, gen: &ReqIdGen, fx: &mut Vec<SideEffect>) {
    let Some(table) = app.current_table.clone() else {
        return;
    };
    fx.push(SideEffect::DbRequest(DbRequest::Delete {
        req_id: gen.next(),
        table,
        rowid,
    }));
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::model::app::App;

    fn setup() -> App {
        let mut a = App::new("/tmp/x.db".into());
        a.current_table = Some("users".into());
        a.columns = vec![ColumnMeta {
            name: "name".into(),
            declared_type: "TEXT".into(),
            kind: ColumnKind::Text,
            notnull: false,
            pk_index: 0,
        }];
        a.order = vec![0];
        a.rows = vec![
            Row {
                rowid: 10,
                values: vec![Value::Text("Alice".into())],
            },
            Row {
                rowid: 20,
                values: vec![Value::Text("Bob".into())],
            },
        ];
        a.focus = Focus::Grid { row: 0, col: 0 };
        a
    }

    #[test]
    fn ignores_when_focus_not_on_grid() {
        let mut a = setup();
        a.focus = Focus::TablePicker;
        let g = ReqIdGen::new();
        let mut fx = Vec::new();
        request_delete(&mut a, &g, &mut fx);
        assert!(fx.is_empty());
        assert!(matches!(a.modal, Modal::None));
    }

    #[test]
    fn clean_row_fires_delete_immediately() {
        let mut a = setup();
        let g = ReqIdGen::new();
        let mut fx = Vec::new();
        request_delete(&mut a, &g, &mut fx);
        match &fx[..] {
            [SideEffect::DbRequest(DbRequest::Delete { table, rowid, .. })] => {
                assert_eq!(table, "users");
                assert_eq!(*rowid, 10);
            }
            other => panic!("unexpected: {other:?}"),
        }
        assert!(matches!(a.modal, Modal::None));
    }

    #[test]
    fn dirty_row_opens_confirm_modal() {
        let mut a = setup();
        a.dirty.set(10, 0, Value::Text("Alicia".into()));
        let g = ReqIdGen::new();
        let mut fx = Vec::new();
        request_delete(&mut a, &g, &mut fx);
        assert!(fx.is_empty(), "no db request until confirmed");
        assert!(matches!(a.modal, Modal::DeleteConfirm { rowid: 10 }));
    }

    #[test]
    fn resolve_confirm_yes_fires_delete() {
        let mut a = setup();
        a.dirty.set(10, 0, Value::Text("Alicia".into()));
        a.modal = Modal::DeleteConfirm { rowid: 10 };
        let g = ReqIdGen::new();
        let mut fx = Vec::new();
        resolve_confirm(&mut a, true, &g, &mut fx);
        assert!(matches!(a.modal, Modal::None));
        assert!(matches!(
            &fx[..],
            [SideEffect::DbRequest(DbRequest::Delete { rowid: 10, .. })]
        ));
    }

    #[test]
    fn resolve_confirm_no_closes_modal_and_keeps_dirty() {
        let mut a = setup();
        a.dirty.set(10, 0, Value::Text("Alicia".into()));
        a.modal = Modal::DeleteConfirm { rowid: 10 };
        let g = ReqIdGen::new();
        let mut fx = Vec::new();
        resolve_confirm(&mut a, false, &g, &mut fx);
        assert!(matches!(a.modal, Modal::None));
        assert!(fx.is_empty());
        assert_eq!(a.dirty.dirty_count(), 1, "dirty preserved");
    }
}
