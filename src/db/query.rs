use crate::db::request::{ColumnKind, Selector, Value};
use rusqlite::types::Value as SqlValue;

pub fn quote_ident(name: &str) -> String {
    let mut s = String::with_capacity(name.len() + 2);
    s.push('"');
    for c in name.chars() {
        if c == '"' {
            s.push('"');
        }
        s.push(c);
    }
    s.push('"');
    s
}

pub fn escape_like(value: &str) -> String {
    let mut s = String::with_capacity(value.len());
    for c in value.chars() {
        match c {
            '%' | '_' | '\\' => {
                s.push('\\');
                s.push(c);
            }
            _ => s.push(c),
        }
    }
    s
}

/// Accepts `YYYY-MM-DD`, `YYYY-MM-DDTHH:MM:SS`, or `YYYY-MM-DDTHH:MM:SSZ`.
/// Rejects offsets (`+HH:MM`) and space separators — deliberate v1 scope.
pub fn validate_iso8601(s: &str) -> bool {
    let b = s.as_bytes();
    let date_ok = b.len() >= 10
        && b[0..4].iter().all(|c| c.is_ascii_digit())
        && b[4] == b'-'
        && b[5..7].iter().all(|c| c.is_ascii_digit())
        && b[7] == b'-'
        && b[8..10].iter().all(|c| c.is_ascii_digit());
    if !date_ok {
        return false;
    }
    if b.len() == 10 {
        return true;
    }
    let mid_ok = b.len() >= 19
        && b[10] == b'T'
        && b[11..13].iter().all(|c| c.is_ascii_digit())
        && b[13] == b':'
        && b[14..16].iter().all(|c| c.is_ascii_digit())
        && b[16] == b':'
        && b[17..19].iter().all(|c| c.is_ascii_digit());
    if !mid_ok {
        return false;
    }
    if b.len() == 19 {
        return true;
    }
    b.len() == 20 && b[19] == b'Z'
}

/// Builds `SELECT ROWID, "col1", ... FROM "table" WHERE 1=1 [AND ...]`.
/// Caller passes `columns` in schema order.
pub fn build_filter_sql(
    table: &str,
    columns: &[String],
    selectors: &[Selector],
) -> (String, Vec<SqlValue>) {
    let cols_sql = std::iter::once("ROWID".to_string())
        .chain(columns.iter().map(|c| quote_ident(c)))
        .collect::<Vec<_>>()
        .join(", ");
    let mut sql = format!("SELECT {} FROM {} WHERE 1=1", cols_sql, quote_ident(table));
    let mut params: Vec<SqlValue> = Vec::new();
    for sel in selectors {
        let raw = match sel.value.as_deref() {
            Some(v) if !v.trim().is_empty() => v,
            _ => continue,
        };
        match sel.kind {
            ColumnKind::Text | ColumnKind::Unknown => {
                sql.push_str(&format!(
                    " AND {} LIKE ? ESCAPE '\\'",
                    quote_ident(&sel.column)
                ));
                params.push(SqlValue::Text(format!("%{}%", escape_like(raw))));
            }
            ColumnKind::Integer => {
                if let Ok(n) = raw.trim().parse::<i64>() {
                    sql.push_str(&format!(" AND {} = ?", quote_ident(&sel.column)));
                    params.push(SqlValue::Integer(n));
                }
            }
            ColumnKind::Date => {
                if validate_iso8601(raw.trim()) {
                    sql.push_str(&format!(" AND {} = ?", quote_ident(&sel.column)));
                    params.push(SqlValue::Text(raw.trim().to_string()));
                }
            }
            ColumnKind::Real | ColumnKind::Blob => {}
        }
    }
    (sql, params)
}

fn to_sql_value(v: &Value) -> SqlValue {
    match v {
        Value::Null => SqlValue::Null,
        Value::Integer(i) => SqlValue::Integer(*i),
        Value::Real(f) => SqlValue::Real(*f),
        Value::Text(s) => SqlValue::Text(s.clone()),
        // Defensive: blobs are read-only in v1; if one leaks into a dirty map,
        // treat as Null rather than panic (per CLAUDE.md #4).
        Value::Blob(_) => SqlValue::Null,
    }
}

/// Build an INSERT for a single row. Returns None if `values` is empty
/// (caller should not fire — nothing to insert).
pub fn build_insert_sql(
    table: &str,
    values: &[(String, Value)],
) -> Option<(String, Vec<SqlValue>)> {
    if values.is_empty() {
        return None;
    }
    let cols = values
        .iter()
        .map(|(c, _)| quote_ident(c))
        .collect::<Vec<_>>()
        .join(", ");
    let placeholders = std::iter::repeat_n("?", values.len())
        .collect::<Vec<_>>()
        .join(", ");
    let sql = format!(
        "INSERT INTO {} ({}) VALUES ({})",
        quote_ident(table),
        cols,
        placeholders
    );
    let params: Vec<SqlValue> = values.iter().map(|(_, v)| to_sql_value(v)).collect();
    Some((sql, params))
}

pub fn build_delete_sql(table: &str, rowid: i64) -> (String, Vec<SqlValue>) {
    let sql = format!("DELETE FROM {} WHERE ROWID = ?", quote_ident(table));
    (sql, vec![SqlValue::Integer(rowid)])
}

/// Returns None for empty `set` — caller must skip the row.
pub fn build_update_sql(
    table: &str,
    set: &[(String, Value)],
    rowid: i64,
) -> Option<(String, Vec<SqlValue>)> {
    if set.is_empty() {
        return None;
    }
    let assignments = set
        .iter()
        .map(|(c, _)| format!("{} = ?", quote_ident(c)))
        .collect::<Vec<_>>()
        .join(", ");
    let sql = format!(
        "UPDATE {} SET {} WHERE ROWID = ?",
        quote_ident(table),
        assignments
    );
    let mut params: Vec<SqlValue> = set.iter().map(|(_, v)| to_sql_value(v)).collect();
    params.push(SqlValue::Integer(rowid));
    Some((sql, params))
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::db::request::{ColumnKind, Selector};

    fn sel(col: &str, k: ColumnKind, v: Option<&str>) -> Selector {
        Selector {
            column: col.into(),
            kind: k,
            value: v.map(String::from),
        }
    }

    #[test]
    fn quote_ident_basic() {
        assert_eq!(quote_ident("users"), "\"users\"");
    }
    #[test]
    fn quote_ident_with_quote() {
        assert_eq!(quote_ident("we\"ird"), "\"we\"\"ird\"");
    }
    #[test]
    fn escape_like_basics() {
        assert_eq!(escape_like("abc"), "abc");
        assert_eq!(escape_like("100%"), "100\\%");
        assert_eq!(escape_like("a_b"), "a\\_b");
        assert_eq!(escape_like("c:\\path"), "c:\\\\path");
    }
    #[test]
    fn iso8601_forms() {
        for ok in ["2024-01-31", "2024-01-31T00:00:00", "2024-01-31T23:59:59Z"] {
            assert!(validate_iso8601(ok));
        }
        for bad in [
            "",
            "2024",
            "2024-1-31",
            "31-01-2024",
            "2024-01-31 00:00:00",
            "2024-01-31T00:00",
            "2024-01-31T00:00:00+00:00",
        ] {
            assert!(!validate_iso8601(bad));
        }
    }

    #[test]
    fn filter_no_selectors() {
        let (sql, p) = build_filter_sql("users", &["id".into(), "name".into()], &[]);
        assert_eq!(
            sql,
            "SELECT ROWID, \"id\", \"name\" FROM \"users\" WHERE 1=1"
        );
        assert!(p.is_empty());
    }
    #[test]
    fn filter_text_partial() {
        let (sql, p) = build_filter_sql(
            "u",
            &["name".into()],
            &[sel("name", ColumnKind::Text, Some("a%b"))],
        );
        assert!(sql.ends_with("AND \"name\" LIKE ? ESCAPE '\\'"));
        assert_eq!(p, vec![SqlValue::Text("%a\\%b%".into())]);
    }
    #[test]
    fn filter_int_exact() {
        let (sql, p) = build_filter_sql(
            "u",
            &["id".into()],
            &[sel("id", ColumnKind::Integer, Some("42"))],
        );
        assert!(sql.ends_with("AND \"id\" = ?"));
        assert_eq!(p, vec![SqlValue::Integer(42)]);
    }
    #[test]
    fn filter_int_unparseable_skipped() {
        let (sql, p) = build_filter_sql(
            "u",
            &["id".into()],
            &[sel("id", ColumnKind::Integer, Some("oops"))],
        );
        assert!(!sql.contains("AND"));
        assert!(p.is_empty());
    }
    #[test]
    fn filter_empty_value_skipped() {
        let (sql, p) = build_filter_sql(
            "u",
            &["name".into()],
            &[sel("name", ColumnKind::Text, Some(""))],
        );
        assert!(!sql.contains("AND"));
        assert!(p.is_empty());
    }
    #[test]
    fn filter_date_exact() {
        let (sql, p) = build_filter_sql(
            "e",
            &["d".into()],
            &[sel("d", ColumnKind::Date, Some("2024-01-01"))],
        );
        assert!(sql.ends_with("AND \"d\" = ?"));
        assert_eq!(p, vec![SqlValue::Text("2024-01-01".into())]);
    }
    #[test]
    fn filter_date_invalid_skipped() {
        let (sql, _) = build_filter_sql(
            "e",
            &["d".into()],
            &[sel("d", ColumnKind::Date, Some("nope"))],
        );
        assert!(!sql.contains("AND"));
    }
    #[test]
    fn insert_basic() {
        let (sql, p) = build_insert_sql(
            "users",
            &[
                ("name".into(), Value::Text("Alice".into())),
                ("age".into(), Value::Integer(30)),
            ],
        )
        .unwrap();
        assert_eq!(
            sql,
            "INSERT INTO \"users\" (\"name\", \"age\") VALUES (?, ?)"
        );
        assert_eq!(
            p,
            vec![SqlValue::Text("Alice".into()), SqlValue::Integer(30)]
        );
    }
    #[test]
    fn insert_with_null_value() {
        let (_, p) = build_insert_sql("u", &[("note".into(), Value::Null)]).unwrap();
        assert_eq!(p, vec![SqlValue::Null]);
    }
    #[test]
    fn insert_empty_values_returns_none() {
        assert!(build_insert_sql("u", &[]).is_none());
    }

    #[test]
    fn delete_basic() {
        let (sql, p) = build_delete_sql("users", 7);
        assert_eq!(sql, "DELETE FROM \"users\" WHERE ROWID = ?");
        assert_eq!(p, vec![SqlValue::Integer(7)]);
    }

    #[test]
    fn update_basic() {
        let r = build_update_sql(
            "u",
            &[
                ("name".into(), Value::Text("B".into())),
                ("age".into(), Value::Integer(30)),
            ],
            7,
        );
        let (sql, p) = r.unwrap();
        assert_eq!(
            sql,
            "UPDATE \"u\" SET \"name\" = ?, \"age\" = ? WHERE ROWID = ?"
        );
        assert_eq!(
            p,
            vec![
                SqlValue::Text("B".into()),
                SqlValue::Integer(30),
                SqlValue::Integer(7)
            ]
        );
    }
    #[test]
    fn update_with_null() {
        let (_, p) = build_update_sql("u", &[("note".into(), Value::Null)], 1).unwrap();
        assert_eq!(p, vec![SqlValue::Null, SqlValue::Integer(1)]);
    }
    #[test]
    fn update_empty_set_returns_none() {
        assert!(build_update_sql("u", &[], 1).is_none());
    }
}
