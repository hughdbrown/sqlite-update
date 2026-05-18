use crate::app_loop::SideEffect;
use crate::db::query::validate_iso8601;
use crate::db::request::*;
use crate::model::app::App;

/// Build an Insert request from the currently-set selector values.
/// No-op (no side effect) if eligibility doesn't hold.
pub fn request_create(app: &mut App, gen: &ReqIdGen, fx: &mut Vec<SideEffect>) {
    if !is_eligible(app) {
        return;
    }
    let Some(table) = app.current_table.clone() else {
        return;
    };
    let values = values_from_selectors(app);
    if values.is_empty() {
        return;
    }
    fx.push(SideEffect::DbRequest(DbRequest::Insert {
        req_id: gen.next(),
        table,
        values,
    }));
}

/// Eligible when: a table is selected, no rows in current result, and at least one selector
/// has a non-empty, valid value.
pub fn is_eligible(app: &App) -> bool {
    app.current_table.is_some() && app.rows.is_empty() && !values_from_selectors(app).is_empty()
}

fn values_from_selectors(app: &App) -> Vec<(String, Value)> {
    let mut out = Vec::new();
    for (idx, sel) in app.selectors.iter().enumerate() {
        let Some(raw) = sel.value.as_deref() else {
            continue;
        };
        let trimmed = raw.trim();
        if trimmed.is_empty() {
            continue;
        }
        let col_meta = match app.columns.get(idx) {
            Some(c) => c,
            None => continue,
        };
        let parsed = match col_meta.kind {
            ColumnKind::Text | ColumnKind::Unknown => Some(Value::Text(trimmed.to_string())),
            ColumnKind::Integer => trimmed.parse::<i64>().ok().map(Value::Integer),
            ColumnKind::Date => {
                if validate_iso8601(trimmed) {
                    Some(Value::Text(trimmed.to_string()))
                } else {
                    None
                }
            }
            ColumnKind::Real | ColumnKind::Blob => None,
        };
        if let Some(v) = parsed {
            out.push((col_meta.name.clone(), v));
        }
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::model::app::App;

    fn setup() -> App {
        let mut a = App::new("/tmp/x.db".into());
        a.current_table = Some("users".into());
        a.columns = vec![
            ColumnMeta {
                name: "id".into(),
                declared_type: "INTEGER".into(),
                kind: ColumnKind::Integer,
                notnull: false,
                pk_index: 1,
            },
            ColumnMeta {
                name: "name".into(),
                declared_type: "TEXT".into(),
                kind: ColumnKind::Text,
                notnull: true,
                pk_index: 0,
            },
        ];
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
        a
    }

    #[test]
    fn ineligible_when_rows_nonempty() {
        let mut a = setup();
        a.rows = vec![Row {
            rowid: 1,
            values: vec![Value::Integer(1), Value::Text("X".into())],
        }];
        a.selectors[1].value = Some("Bob".into());
        assert!(!is_eligible(&a));
    }
    #[test]
    fn ineligible_when_no_selector_values() {
        let a = setup();
        assert!(!is_eligible(&a));
    }
    #[test]
    fn ineligible_when_no_table() {
        let mut a = setup();
        a.current_table = None;
        a.selectors[1].value = Some("Bob".into());
        assert!(!is_eligible(&a));
    }
    #[test]
    fn eligible_when_zero_rows_and_a_filter() {
        let mut a = setup();
        a.selectors[1].value = Some("Bob".into());
        assert!(is_eligible(&a));
    }
    #[test]
    fn request_emits_insert_with_text_value() {
        let mut a = setup();
        a.selectors[1].value = Some("Bob".into());
        let g = ReqIdGen::new();
        let mut fx = Vec::new();
        request_create(&mut a, &g, &mut fx);
        match &fx[..] {
            [SideEffect::DbRequest(DbRequest::Insert { table, values, .. })] => {
                assert_eq!(table, "users");
                assert_eq!(values, &vec![("name".into(), Value::Text("Bob".into()))]);
            }
            other => panic!("unexpected fx: {other:?}"),
        }
    }
    #[test]
    fn integer_selector_value_inserted_as_integer() {
        let mut a = setup();
        a.selectors[0].value = Some("42".into());
        a.selectors[1].value = Some("Bob".into());
        let g = ReqIdGen::new();
        let mut fx = Vec::new();
        request_create(&mut a, &g, &mut fx);
        match &fx[..] {
            [SideEffect::DbRequest(DbRequest::Insert { values, .. })] => {
                assert!(values.contains(&("id".into(), Value::Integer(42))));
                assert!(values.contains(&("name".into(), Value::Text("Bob".into()))));
            }
            other => panic!("unexpected fx: {other:?}"),
        }
    }
    #[test]
    fn invalid_integer_selector_skipped() {
        let mut a = setup();
        a.selectors[0].value = Some("oops".into());
        a.selectors[1].value = Some("Bob".into());
        let g = ReqIdGen::new();
        let mut fx = Vec::new();
        request_create(&mut a, &g, &mut fx);
        // Only name was inserted; id was skipped because "oops" isn't an integer.
        match &fx[..] {
            [SideEffect::DbRequest(DbRequest::Insert { values, .. })] => {
                assert_eq!(values.len(), 1);
                assert_eq!(values[0], ("name".into(), Value::Text("Bob".into())));
            }
            other => panic!("unexpected fx: {other:?}"),
        }
    }
}
