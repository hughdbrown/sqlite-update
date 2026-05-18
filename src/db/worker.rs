use crate::db::request::*;
use crate::db::{query, schema};
use crossbeam_channel::{Receiver, Sender};
use rusqlite::{Connection, InterruptHandle};

pub struct Worker {
    pub handle: std::thread::JoinHandle<()>,
    pub interrupt: InterruptHandle,
}

pub struct WorkerHandles {
    pub tx_req: Sender<DbRequest>,
    pub rx_resp: Receiver<DbResponse>,
    pub worker: Worker,
}

pub fn spawn(conn: Connection) -> WorkerHandles {
    let (tx_req, rx_req) = crossbeam_channel::unbounded::<DbRequest>();
    let (tx_resp, rx_resp) = crossbeam_channel::unbounded::<DbResponse>();
    let interrupt = conn.get_interrupt_handle();
    let handle = std::thread::Builder::new()
        .name("sqlite-worker".to_string())
        .spawn(move || run(conn, rx_req, tx_resp))
        .expect("spawn worker thread");
    WorkerHandles {
        tx_req,
        rx_resp,
        worker: Worker { handle, interrupt },
    }
}

fn run(conn: Connection, rx: Receiver<DbRequest>, tx: Sender<DbResponse>) {
    while let Ok(req) = rx.recv() {
        match req {
            DbRequest::Shutdown => break,
            DbRequest::ListTables { req_id } => {
                send_result(&tx, req_id, schema::list_tables(&conn), |tables| {
                    DbResponse::Tables { req_id, tables }
                });
            }
            DbRequest::LoadSchema { req_id, table } => {
                send_result(&tx, req_id, schema::table_info(&conn, &table), |columns| {
                    DbResponse::Schema {
                        req_id,
                        table,
                        columns,
                    }
                });
            }
            DbRequest::FilterQuery {
                req_id,
                epoch,
                table,
                columns,
                selectors,
            } => {
                handle_filter(&tx, &conn, req_id, epoch, &table, &columns, &selectors);
            }
            DbRequest::Save {
                req_id,
                table,
                edits,
            } => {
                handle_save(&tx, &conn, req_id, &table, &edits);
            }
            DbRequest::Insert {
                req_id,
                table,
                values,
            } => {
                handle_insert(&tx, &conn, req_id, &table, &values);
            }
            DbRequest::Delete {
                req_id,
                table,
                rowid,
            } => {
                handle_delete(&tx, &conn, req_id, &table, rowid);
            }
        }
    }
}

fn send_result<T>(
    tx: &Sender<DbResponse>,
    req_id: u64,
    result: rusqlite::Result<T>,
    ok: impl FnOnce(T) -> DbResponse,
) {
    let resp = match result {
        Ok(v) => ok(v),
        Err(e) => DbResponse::Error {
            req_id,
            msg: e.to_string(),
        },
    };
    let _ = tx.send(resp);
}

fn handle_filter(
    tx: &Sender<DbResponse>,
    conn: &Connection,
    req_id: u64,
    epoch: u64,
    table: &str,
    columns: &[String],
    selectors: &[Selector],
) {
    let (sql, params) = query::build_filter_sql(table, columns, selectors);
    let mut stmt = match conn.prepare(&sql) {
        Ok(s) => s,
        Err(e) => {
            let _ = tx.send(DbResponse::Error {
                req_id,
                msg: e.to_string(),
            });
            return;
        }
    };
    let params_refs: Vec<&dyn rusqlite::ToSql> =
        params.iter().map(|p| p as &dyn rusqlite::ToSql).collect();
    let n_cols = columns.len();
    let rows_iter = stmt.query_map(params_refs.as_slice(), |r| {
        let rowid: i64 = r.get(0)?;
        let mut values = Vec::with_capacity(n_cols);
        for i in 0..n_cols {
            let raw: rusqlite::types::Value = r.get(i + 1)?;
            values.push(from_sql_value(raw));
        }
        Ok(Row { rowid, values })
    });
    match rows_iter.and_then(|it| it.collect::<rusqlite::Result<Vec<Row>>>()) {
        Ok(rows) => {
            let _ = tx.send(DbResponse::FilterResult {
                req_id,
                epoch,
                rows,
            });
        }
        Err(e) if is_interrupt(&e) => {} // silent on cancellation
        Err(e) => {
            let _ = tx.send(DbResponse::Error {
                req_id,
                msg: e.to_string(),
            });
        }
    }
}

fn handle_save(
    tx: &Sender<DbResponse>,
    conn: &Connection,
    req_id: u64,
    table: &str,
    edits: &[RowEdit],
) {
    let outcome = (|| -> rusqlite::Result<()> {
        conn.execute_batch("BEGIN IMMEDIATE")?;
        for edit in edits {
            let Some((sql, params)) = query::build_update_sql(table, &edit.set, edit.rowid) else {
                continue; // empty set: nothing to do for this row
            };
            let params_refs: Vec<&dyn rusqlite::ToSql> =
                params.iter().map(|p| p as &dyn rusqlite::ToSql).collect();
            if let Err(e) = conn.execute(&sql, params_refs.as_slice()) {
                let _ = conn.execute_batch("ROLLBACK");
                return Err(e);
            }
        }
        conn.execute_batch("COMMIT")
    })();
    let _ = tx.send(DbResponse::SaveResult {
        req_id,
        result: outcome.map_err(|e| e.to_string()),
    });
}

fn handle_insert(
    tx: &Sender<DbResponse>,
    conn: &Connection,
    req_id: u64,
    table: &str,
    values: &[(String, Value)],
) {
    let Some((sql, params)) = query::build_insert_sql(table, values) else {
        let _ = tx.send(DbResponse::InsertResult {
            req_id,
            result: Err("no values to insert".into()),
        });
        return;
    };
    let params_refs: Vec<&dyn rusqlite::ToSql> =
        params.iter().map(|p| p as &dyn rusqlite::ToSql).collect();
    let result = conn
        .execute(&sql, params_refs.as_slice())
        .map(|_| conn.last_insert_rowid())
        .map_err(|e| e.to_string());
    let _ = tx.send(DbResponse::InsertResult { req_id, result });
}

fn handle_delete(tx: &Sender<DbResponse>, conn: &Connection, req_id: u64, table: &str, rowid: i64) {
    let (sql, params) = query::build_delete_sql(table, rowid);
    let params_refs: Vec<&dyn rusqlite::ToSql> =
        params.iter().map(|p| p as &dyn rusqlite::ToSql).collect();
    let result = conn
        .execute(&sql, params_refs.as_slice())
        .map(|_| ())
        .map_err(|e| e.to_string());
    let _ = tx.send(DbResponse::DeleteResult {
        req_id,
        rowid,
        result,
    });
}

fn from_sql_value(v: rusqlite::types::Value) -> Value {
    use rusqlite::types::Value as V;
    match v {
        V::Null => Value::Null,
        V::Integer(i) => Value::Integer(i),
        V::Real(f) => Value::Real(f),
        V::Text(s) => Value::Text(s),
        V::Blob(b) => Value::Blob(b.len()),
    }
}

fn is_interrupt(e: &rusqlite::Error) -> bool {
    matches!(e, rusqlite::Error::SqliteFailure(err, _)
        if err.code == rusqlite::ErrorCode::OperationInterrupted)
}
