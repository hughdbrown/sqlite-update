use crate::app_loop::SideEffect;
use crate::db::request::*;
use crate::model::app::{App, StatusLevel};
use crate::model::column_order;
use crate::persist::state::State;

pub fn apply_db_response(
    app: &mut App,
    state: &State,
    state_key: &str,
    resp: DbResponse,
    gen: &ReqIdGen,
) -> Vec<SideEffect> {
    let mut fx = Vec::new();
    match resp {
        DbResponse::Tables { tables, .. } => {
            app.tables = tables;
            if app.current_table.is_none() {
                if let Some(t) = app.tables.first().cloned() {
                    app.current_table = Some(t.clone());
                    fx.push(SideEffect::DbRequest(DbRequest::LoadSchema {
                        req_id: gen.next(),
                        table: t,
                    }));
                }
            }
        }
        DbResponse::Schema { table, columns, .. } => {
            if Some(&table) != app.current_table.as_ref() {
                return fx;
            }
            let n = columns.len();
            app.columns = columns;
            // Apply persisted column order (with reconciliation) if available.
            app.order = match state.get_order(state_key, &table) {
                Some(persisted) => column_order::reconcile(persisted, &app.columns),
                None => (0..n).collect(),
            };
            app.selectors = app
                .columns
                .iter()
                .map(|c| Selector {
                    column: c.name.clone(),
                    kind: c.kind,
                    value: None,
                })
                .collect();
            let col_names: Vec<String> = app.columns.iter().map(|c| c.name.clone()).collect();
            let req_id = gen.next();
            app.latest_filter_req = req_id;
            fx.push(SideEffect::DbRequest(DbRequest::FilterQuery {
                req_id,
                epoch: app.epoch,
                table: table.clone(),
                columns: col_names,
                selectors: app.selectors.clone(),
            }));
        }
        DbResponse::FilterResult {
            req_id,
            epoch,
            rows,
        } => {
            if epoch != app.epoch || req_id < app.latest_filter_req {
                return fx;
            }
            app.rows = rows;
            app.render_start = 0;
        }
        DbResponse::SaveResult { result, .. } => {
            app.saving = false;
            match result {
                Ok(()) => {
                    app.dirty.clear();
                    app.status_msg = Some(("Saved.".into(), StatusLevel::Info));
                    // If the save was triggered by a SavePrompt, resolve `next` now.
                    if let crate::model::app::Modal::SavePrompt { next } = app.modal.clone() {
                        app.modal = crate::model::app::Modal::None;
                        match next {
                            crate::model::app::SavePromptNext::SwitchTable(t) => {
                                crate::app_loop::table_switch::do_switch(app, t, gen, &mut fx)
                            }
                            crate::model::app::SavePromptNext::Exit => fx.push(SideEffect::Quit),
                        }
                    }
                }
                Err(msg) => app.status_msg = Some((msg, StatusLevel::Error)),
            }
        }
        DbResponse::InsertResult { result, .. } => {
            match result {
                Ok(_rowid) => {
                    // Re-fire the current filter so the new row appears.
                    if let Some(table) = app.current_table.clone() {
                        let cols: Vec<String> =
                            app.columns.iter().map(|c| c.name.clone()).collect();
                        let req_id = gen.next();
                        app.latest_filter_req = req_id;
                        fx.push(SideEffect::DbRequest(DbRequest::FilterQuery {
                            req_id,
                            epoch: app.epoch,
                            table,
                            columns: cols,
                            selectors: app.selectors.clone(),
                        }));
                        app.status_msg =
                            Some(("Row created.".into(), crate::model::app::StatusLevel::Info));
                    }
                }
                Err(msg) => {
                    app.status_msg = Some((msg, crate::model::app::StatusLevel::Error));
                }
            }
        }
        DbResponse::Error { msg, .. } => {
            app.status_msg = Some((msg, StatusLevel::Error));
        }
    }
    fx
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::model::app::App;

    #[test]
    fn schema_applies_persisted_order() {
        let mut a = App::new("/tmp/x.db".into());
        a.current_table = Some("users".into());
        let gen = ReqIdGen::new();
        let mut state = State::default();
        state.set_order(
            "/tmp/x.db",
            "users",
            vec!["email".into(), "id".into(), "name".into()],
        );
        let columns = vec![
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
            ColumnMeta {
                name: "email".into(),
                declared_type: "TEXT".into(),
                kind: ColumnKind::Text,
                notnull: false,
                pk_index: 0,
            },
        ];
        let _ = apply_db_response(
            &mut a,
            &state,
            "/tmp/x.db",
            DbResponse::Schema {
                req_id: 1,
                table: "users".into(),
                columns,
            },
            &gen,
        );
        // Persisted order had email, id, name — schema has id, name, email -> indices [2, 0, 1]
        assert_eq!(a.order, vec![2, 0, 1]);
    }

    #[test]
    fn stale_filter_result_is_dropped() {
        let mut a = App::new("/tmp/x.db".into());
        a.current_table = Some("users".into());
        a.latest_filter_req = 5;
        let gen = ReqIdGen::new();
        let _ = apply_db_response(
            &mut a,
            &State::default(),
            "",
            DbResponse::FilterResult {
                req_id: 3,
                epoch: 0,
                rows: vec![Row {
                    rowid: 1,
                    values: vec![],
                }],
            },
            &gen,
        );
        assert!(a.rows.is_empty(), "stale result must be ignored");
    }

    #[test]
    fn save_ok_with_save_prompt_auto_resolves_switch() {
        let mut a = App::new("/tmp/x.db".into());
        a.tables = vec!["users".into(), "zz_notes".into()];
        a.current_table = Some("users".into());
        a.columns = vec![ColumnMeta {
            name: "id".into(),
            declared_type: "INTEGER".into(),
            kind: ColumnKind::Integer,
            notnull: true,
            pk_index: 1,
        }];
        a.order = vec![0];
        a.saving = true;
        a.modal = crate::model::app::Modal::SavePrompt {
            next: crate::model::app::SavePromptNext::SwitchTable("zz_notes".into()),
        };
        let gen = ReqIdGen::new();
        let fx = apply_db_response(
            &mut a,
            &State::default(),
            "",
            DbResponse::SaveResult {
                req_id: 0,
                result: Ok(()),
            },
            &gen,
        );
        assert!(!a.saving);
        assert_eq!(a.current_table.as_deref(), Some("zz_notes"));
        assert_eq!(a.modal, crate::model::app::Modal::None);
        assert!(fx
            .iter()
            .any(|f| matches!(f, SideEffect::DbRequest(DbRequest::LoadSchema { .. }))));
    }

    #[test]
    fn insert_ok_refires_filter_and_sets_status() {
        let mut a = App::new("/tmp/x.db".into());
        a.current_table = Some("users".into());
        a.columns = vec![ColumnMeta {
            name: "id".into(),
            declared_type: "INTEGER".into(),
            kind: ColumnKind::Integer,
            notnull: false,
            pk_index: 1,
        }];
        a.selectors = vec![Selector {
            column: "id".into(),
            kind: ColumnKind::Integer,
            value: Some("42".into()),
        }];
        let gen = ReqIdGen::new();
        let fx = apply_db_response(
            &mut a,
            &State::default(),
            "",
            DbResponse::InsertResult {
                req_id: 0,
                result: Ok(123),
            },
            &gen,
        );
        assert!(fx
            .iter()
            .any(|f| matches!(f, SideEffect::DbRequest(DbRequest::FilterQuery { .. }))));
        assert!(matches!(
            a.status_msg,
            Some((_, crate::model::app::StatusLevel::Info))
        ));
    }

    #[test]
    fn insert_error_sets_error_status() {
        let mut a = App::new("/tmp/x.db".into());
        let gen = ReqIdGen::new();
        let _ = apply_db_response(
            &mut a,
            &State::default(),
            "",
            DbResponse::InsertResult {
                req_id: 0,
                result: Err("NOT NULL constraint failed: users.name".into()),
            },
            &gen,
        );
        assert!(matches!(
            a.status_msg,
            Some((_, crate::model::app::StatusLevel::Error))
        ));
    }

    #[test]
    fn save_error_preserves_dirty_and_modal() {
        let mut a = App::new("/tmp/x.db".into());
        a.saving = true;
        a.dirty.set(1, 0, Value::Text("X".into()));
        a.modal = crate::model::app::Modal::SavePrompt {
            next: crate::model::app::SavePromptNext::Exit,
        };
        let gen = ReqIdGen::new();
        let fx = apply_db_response(
            &mut a,
            &State::default(),
            "",
            DbResponse::SaveResult {
                req_id: 0,
                result: Err("constraint failed".into()),
            },
            &gen,
        );
        assert!(!a.saving);
        assert_eq!(a.dirty.dirty_count(), 1);
        assert!(matches!(
            a.modal,
            crate::model::app::Modal::SavePrompt { .. }
        ));
        assert!(fx.is_empty());
    }
}
