use crate::app_loop::SideEffect;
use crate::db::query::validate_iso8601;
use crate::db::request::*;
use crate::model::app::{App, EditMode, Focus, StatusLevel};

pub fn start(app: &mut App) {
    match app.focus {
        Focus::Grid { row, col } => {
            let col_idx = app.order[col];
            if !app.columns[col_idx].kind.is_editable() {
                return;
            }
            let row_data = match app.rows.get(row) {
                Some(r) => r,
                None => return,
            };
            let rowid = row_data.rowid;
            // Prefer the dirty value if present (continues an in-flight edit).
            let buf = match app.dirty.get(rowid, col_idx) {
                Some(v) => render_for_edit(v),
                None => row_data
                    .values
                    .get(col_idx)
                    .map(render_for_edit)
                    .unwrap_or_default(),
            };
            app.edit = EditMode::Cell {
                rowid,
                col: col_idx,
                buffer: buf,
                error: None,
            };
        }
        Focus::Selector(p) => {
            let col_idx = app.order[p];
            let buf = app.selectors[col_idx].value.clone().unwrap_or_default();
            app.edit = EditMode::SelectorValue {
                col: col_idx,
                buffer: buf,
            };
        }
        _ => {}
    }
}

fn render_for_edit(v: &Value) -> String {
    match v {
        Value::Null => String::new(),
        Value::Integer(i) => i.to_string(),
        Value::Real(f) => f.to_string(),
        Value::Text(s) => s.clone(),
        Value::Blob(_) => String::new(),
    }
}

pub fn commit(app: &mut App, fx: &mut Vec<SideEffect>) {
    let edit = std::mem::replace(&mut app.edit, EditMode::None);
    match edit {
        EditMode::Cell {
            rowid, col, buffer, ..
        } => {
            let kind = app.columns[col].kind;
            match parse_for_kind(kind, &buffer) {
                Ok(v) => {
                    app.dirty.set(rowid, col, v);
                }
                Err(e) => {
                    app.edit = EditMode::Cell {
                        rowid,
                        col,
                        buffer,
                        error: Some(e),
                    };
                }
            }
        }
        EditMode::SelectorValue { col, buffer } => {
            let kind = app.columns[col].kind;
            if matches!(kind, ColumnKind::Date)
                && !buffer.trim().is_empty()
                && !validate_iso8601(buffer.trim())
            {
                app.status_msg = Some(("invalid date".into(), StatusLevel::Warning));
                return;
            }
            app.selectors[col].value = if buffer.trim().is_empty() {
                None
            } else {
                Some(buffer)
            };
            fx.push(SideEffect::ArmFilterDebounce);
        }
        EditMode::None => {}
    }
}

fn parse_for_kind(kind: ColumnKind, buf: &str) -> Result<Value, String> {
    match kind {
        ColumnKind::Text | ColumnKind::Unknown => Ok(Value::Text(buf.to_string())),
        ColumnKind::Integer => buf
            .trim()
            .parse::<i64>()
            .map(Value::Integer)
            .map_err(|e| format!("not an integer: {e}")),
        ColumnKind::Date => {
            if validate_iso8601(buf.trim()) {
                Ok(Value::Text(buf.trim().to_string()))
            } else {
                Err("not a valid ISO8601 date".into())
            }
        }
        ColumnKind::Real | ColumnKind::Blob => Err("not editable".into()),
    }
}

pub fn set_null(app: &mut App) {
    if let EditMode::Cell { rowid, col, .. } = app.edit.clone() {
        app.dirty.set(rowid, col, Value::Null);
        app.edit = EditMode::None;
    }
}

pub fn insert(app: &mut App, c: char) {
    match &mut app.edit {
        EditMode::Cell { buffer, error, .. } => {
            buffer.push(c);
            *error = None;
        }
        EditMode::SelectorValue { buffer, .. } => {
            buffer.push(c);
        }
        EditMode::None => {}
    }
}

pub fn backspace(app: &mut App) {
    match &mut app.edit {
        EditMode::Cell { buffer, error, .. } => {
            buffer.pop();
            *error = None;
        }
        EditMode::SelectorValue { buffer, .. } => {
            buffer.pop();
        }
        EditMode::None => {}
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn app_with_one_row() -> App {
        let mut a = App::new("/tmp/x.db".into());
        a.columns = vec![ColumnMeta {
            name: "name".into(),
            declared_type: "TEXT".into(),
            kind: ColumnKind::Text,
            notnull: false,
            pk_index: 0,
        }];
        a.order = vec![0];
        a.selectors = vec![Selector {
            column: "name".into(),
            kind: ColumnKind::Text,
            value: None,
        }];
        a.rows = vec![Row {
            rowid: 99,
            values: vec![Value::Text("orig".into())],
        }];
        a.focus = Focus::Grid { row: 0, col: 0 };
        a
    }

    #[test]
    fn edit_rowid_survives_row_removal() {
        let mut a = app_with_one_row();
        start(&mut a);
        // Simulate a re-filter that drops the visible row.
        a.rows.clear();
        let mut fx = Vec::new();
        insert(&mut a, 'X');
        commit(&mut a, &mut fx);
        // Dirty edit is still recorded against rowid 99, even though the row is gone.
        assert_eq!(a.dirty.get(99, 0), Some(&Value::Text("origX".into())));
    }

    #[test]
    fn integer_parse_error_keeps_edit_mode() {
        let mut a = app_with_one_row();
        a.columns[0].kind = ColumnKind::Integer;
        start(&mut a);
        insert(&mut a, 'x');
        let mut fx = Vec::new();
        commit(&mut a, &mut fx);
        assert!(matches!(a.edit, EditMode::Cell { error: Some(_), .. }));
        assert_eq!(a.dirty.dirty_count(), 0);
    }
}
