use crate::db::request::{ColumnKind, ColumnMeta};
use rusqlite::Connection;

pub fn classify_type(declared: &str) -> ColumnKind {
    let up = declared.to_ascii_uppercase();
    if up.contains("DATE") || up.contains("DATETIME") {
        return ColumnKind::Date;
    }
    if up.contains("INT") {
        return ColumnKind::Integer;
    }
    if up.contains("CHAR") || up.contains("CLOB") || up.contains("TEXT") {
        return ColumnKind::Text;
    }
    if up.is_empty() {
        return ColumnKind::Unknown;
    }
    if up.contains("BLOB") {
        return ColumnKind::Blob;
    }
    if up.contains("REAL") || up.contains("FLOA") || up.contains("DOUB") {
        return ColumnKind::Real;
    }
    ColumnKind::Unknown
}

pub fn list_tables(conn: &Connection) -> rusqlite::Result<Vec<String>> {
    let mut stmt = conn.prepare(
        "SELECT name, sql FROM sqlite_master
         WHERE type='table' AND name NOT LIKE 'sqlite_%'
         ORDER BY name",
    )?;
    let rows = stmt.query_map([], |r| {
        Ok((r.get::<_, String>(0)?, r.get::<_, Option<String>>(1)?))
    })?;
    let mut out = Vec::new();
    for row in rows {
        let (name, sql) = row?;
        if let Some(s) = sql {
            if s.to_ascii_uppercase().contains("WITHOUT ROWID") {
                continue;
            }
        }
        out.push(name);
    }
    Ok(out)
}

pub fn table_info(conn: &Connection, table: &str) -> rusqlite::Result<Vec<ColumnMeta>> {
    let sql = format!(
        "PRAGMA table_info({})",
        crate::db::query::quote_ident(table)
    );
    let mut stmt = conn.prepare(&sql)?;
    let rows = stmt.query_map([], |r| {
        let name: String = r.get(1)?;
        let declared: String = r.get(2)?;
        let notnull: i32 = r.get(3)?;
        let pk: i32 = r.get(5)?;
        Ok(ColumnMeta {
            name,
            kind: classify_type(&declared),
            declared_type: declared,
            notnull: notnull != 0,
            pk_index: pk,
        })
    })?;
    rows.collect()
}

#[cfg(test)]
mod tests {
    use super::*;
    use ColumnKind::*;
    #[test]
    fn classification_table() {
        let cases = [
            ("INTEGER", Integer),
            ("INT", Integer),
            ("BIGINT", Integer),
            ("TEXT", Text),
            ("VARCHAR(255)", Text),
            ("CLOB", Text),
            ("DATE", Date),
            ("DATETIME", Date),
            ("BLOB", Blob),
            ("BLOBINT", Integer), // INT wins precedence (rule order)
            ("REAL", Real),
            ("FLOAT", Real),
            ("DOUBLE PRECISION", Real),
            ("", Unknown),
            ("WEIRD_CUSTOM", Unknown),
            ("DATEINT", Date), // DATE wins
        ];
        for (input, expected) in cases {
            assert_eq!(classify_type(input), expected, "input = {input:?}");
        }
    }
}
