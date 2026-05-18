use rusqlite::Connection;
use sqlite_update::db::request::*;
use sqlite_update::db::worker;
use std::time::Duration;

fn fixture() -> Connection {
    let c = Connection::open_in_memory().unwrap();
    c.execute_batch(
        r#"
        CREATE TABLE users (
            id INTEGER PRIMARY KEY,
            name TEXT NOT NULL,
            email TEXT,
            created_at DATE
        );
        INSERT INTO users VALUES
            (1, 'Alice', 'a@x.com', '2024-01-01'),
            (2, 'Bob',   'b@x.com', '2024-02-15'),
            (3, 'Carol', NULL,      '2024-03-30');
        CREATE TABLE zz_notes (id INTEGER PRIMARY KEY, body TEXT);
        INSERT INTO zz_notes VALUES (1, 'one'), (2, 'two');
    "#,
    )
    .unwrap();
    c
}

fn sel(col: &str, k: ColumnKind, v: Option<&str>) -> Selector {
    Selector {
        column: col.into(),
        kind: k,
        value: v.map(String::from),
    }
}

fn send_recv(h: &worker::WorkerHandles, req: DbRequest) -> DbResponse {
    h.tx_req.send(req).unwrap();
    h.rx_resp.recv_timeout(Duration::from_secs(2)).unwrap()
}

#[test]
fn list_tables_excludes_internal_and_sorts() {
    let h = worker::spawn(fixture());
    match send_recv(&h, DbRequest::ListTables { req_id: 1 }) {
        DbResponse::Tables { tables, .. } => assert_eq!(tables, vec!["users", "zz_notes"]),
        o => panic!("{o:?}"),
    }
    h.tx_req.send(DbRequest::Shutdown).ok();
}

#[test]
fn load_schema_returns_kinds() {
    let h = worker::spawn(fixture());
    match send_recv(
        &h,
        DbRequest::LoadSchema {
            req_id: 1,
            table: "users".into(),
        },
    ) {
        DbResponse::Schema { columns, .. } => {
            assert_eq!(columns[0].kind, ColumnKind::Integer);
            assert_eq!(columns[1].kind, ColumnKind::Text);
            assert_eq!(columns[3].kind, ColumnKind::Date);
            assert!(columns[1].notnull);
        }
        o => panic!("{o:?}"),
    }
    h.tx_req.send(DbRequest::Shutdown).ok();
}

#[test]
fn filter_text_partial_returns_full_rows() {
    let h = worker::spawn(fixture());
    let cols = vec![
        "id".into(),
        "name".into(),
        "email".into(),
        "created_at".into(),
    ];
    match send_recv(
        &h,
        DbRequest::FilterQuery {
            req_id: 1,
            epoch: 0,
            table: "users".into(),
            columns: cols,
            selectors: vec![sel("name", ColumnKind::Text, Some("a"))],
        },
    ) {
        DbResponse::FilterResult { rows, .. } => {
            assert_eq!(rows.len(), 2); // Alice + Carol
            assert_eq!(rows[0].values[1], Value::Text("Alice".into()));
        }
        o => panic!("{o:?}"),
    }
    h.tx_req.send(DbRequest::Shutdown).ok();
}

#[test]
fn filter_integer_exact() {
    let h = worker::spawn(fixture());
    match send_recv(
        &h,
        DbRequest::FilterQuery {
            req_id: 1,
            epoch: 0,
            table: "users".into(),
            columns: vec!["id".into()],
            selectors: vec![sel("id", ColumnKind::Integer, Some("2"))],
        },
    ) {
        DbResponse::FilterResult { rows, .. } => {
            assert_eq!(rows.len(), 1);
            assert_eq!(rows[0].rowid, 2);
        }
        o => panic!("{o:?}"),
    }
    h.tx_req.send(DbRequest::Shutdown).ok();
}

#[test]
fn save_commits_changes() {
    let h = worker::spawn(fixture());
    match send_recv(
        &h,
        DbRequest::Save {
            req_id: 1,
            table: "users".into(),
            edits: vec![RowEdit {
                rowid: 1,
                set: vec![("name".into(), Value::Text("Alicia".into()))],
            }],
        },
    ) {
        DbResponse::SaveResult { result: Ok(()), .. } => {}
        o => panic!("{o:?}"),
    }
    // Read back via a new filter.
    match send_recv(
        &h,
        DbRequest::FilterQuery {
            req_id: 2,
            epoch: 0,
            table: "users".into(),
            columns: vec!["name".into()],
            selectors: vec![sel("id", ColumnKind::Integer, Some("1"))],
        },
    ) {
        DbResponse::FilterResult { rows, .. } => {
            assert_eq!(rows[0].values[0], Value::Text("Alicia".into()))
        }
        o => panic!("{o:?}"),
    }
    h.tx_req.send(DbRequest::Shutdown).ok();
}

#[test]
fn save_rolls_back_on_constraint_violation() {
    let h = worker::spawn(fixture());
    match send_recv(
        &h,
        DbRequest::Save {
            req_id: 1,
            table: "users".into(),
            edits: vec![
                RowEdit {
                    rowid: 1,
                    set: vec![("email".into(), Value::Text("new@x.com".into()))],
                },
                RowEdit {
                    rowid: 2,
                    set: vec![("name".into(), Value::Null)],
                }, // NOT NULL violation
            ],
        },
    ) {
        DbResponse::SaveResult { result: Err(_), .. } => {}
        o => panic!("{o:?}"),
    }
    // Row 1 must be unchanged.
    match send_recv(
        &h,
        DbRequest::FilterQuery {
            req_id: 2,
            epoch: 0,
            table: "users".into(),
            columns: vec!["email".into()],
            selectors: vec![sel("id", ColumnKind::Integer, Some("1"))],
        },
    ) {
        DbResponse::FilterResult { rows, .. } => assert_eq!(
            rows[0].values[0],
            Value::Text("a@x.com".into()),
            "rollback failed"
        ),
        o => panic!("{o:?}"),
    }
    h.tx_req.send(DbRequest::Shutdown).ok();
}

#[test]
fn interrupt_does_not_wedge_worker() {
    // Build a CROSS JOIN view that takes a measurable time to execute, then interrupt mid-flight
    // and confirm follow-up requests still respond. The test tolerates the slow query completing
    // on very fast machines (the assertion is only "worker still alive").
    let c = Connection::open_in_memory().unwrap();
    c.execute_batch(
        r#"
        CREATE TABLE big (x INTEGER);
        WITH RECURSIVE c(n) AS (SELECT 1 UNION ALL SELECT n+1 FROM c WHERE n<5000)
        INSERT INTO big SELECT n FROM c;
        CREATE VIEW slow AS SELECT a.x AS x FROM big a, big b WHERE a.x = b.x;
    "#,
    )
    .unwrap();
    let h = worker::spawn(c);

    h.tx_req
        .send(DbRequest::FilterQuery {
            req_id: 1,
            epoch: 0,
            table: "slow".into(),
            columns: vec!["x".into()],
            selectors: vec![sel("x", ColumnKind::Integer, Some("1"))],
        })
        .unwrap();
    std::thread::sleep(Duration::from_millis(20));
    h.worker.interrupt.interrupt();

    h.tx_req.send(DbRequest::ListTables { req_id: 2 }).unwrap();
    // Drain up to 3 responses; at least one of them must be the Tables { req_id: 2 } reply,
    // proving the worker is unblocked.
    let mut saw_tables = false;
    for _ in 0..3 {
        match h.rx_resp.recv_timeout(Duration::from_secs(2)) {
            Ok(DbResponse::Tables { req_id: 2, .. }) => {
                saw_tables = true;
                break;
            }
            Ok(_) => continue,
            Err(_) => break,
        }
    }
    assert!(saw_tables, "worker did not respond after interrupt");
    h.tx_req.send(DbRequest::Shutdown).ok();
}
