use rusqlite::Connection;
use sqlite_update::app_loop::{apply_action, response::apply_db_response, SideEffect};
use sqlite_update::db::request::*;
use sqlite_update::db::worker;
use sqlite_update::event::actions::Action;
use sqlite_update::model::app::{App, ButtonId, Focus, Modal, SavePromptNext};
use sqlite_update::persist::state::State;
use std::time::Duration;
use tempfile::NamedTempFile;

fn create_db() -> (NamedTempFile, Connection) {
    let f = NamedTempFile::new().unwrap();
    let c = Connection::open(f.path()).unwrap();
    c.execute_batch(
        r#"
        PRAGMA journal_mode=WAL;
        CREATE TABLE users (id INTEGER PRIMARY KEY, name TEXT NOT NULL, email TEXT);
        INSERT INTO users VALUES
            (1, 'Alice', 'a@x.com'), (2, 'Bob', 'b@x.com'), (3, 'Carol', 'c@x.com');
        CREATE TABLE zz_notes (id INTEGER PRIMARY KEY, body TEXT);
        INSERT INTO zz_notes VALUES (1, 'one'), (2, 'two');
    "#,
    )
    .unwrap();
    (f, c)
}

fn dispatch(h: &worker::WorkerHandles, fx: Vec<SideEffect>) {
    for f in fx {
        if let SideEffect::DbRequest(r) = f {
            h.tx_req.send(r).unwrap();
        }
    }
}

fn drain_until<F: Fn(&App) -> bool>(
    app: &mut App,
    h: &worker::WorkerHandles,
    state: &State,
    gen: &ReqIdGen,
    cond: F,
) {
    let deadline = std::time::Instant::now() + Duration::from_secs(3);
    while !cond(app) {
        let resp = h
            .rx_resp
            .recv_timeout(Duration::from_secs(1))
            .expect("worker stopped responding");
        let fx = apply_db_response(app, state, "", resp, gen);
        dispatch(h, fx);
        if std::time::Instant::now() > deadline {
            panic!("drain_until: never met");
        }
    }
}

fn bootstrap(db_path: &std::path::Path) -> (worker::WorkerHandles, App, ReqIdGen, State) {
    let conn = Connection::open(db_path).unwrap();
    let h = worker::spawn(conn);
    let app = App::new(db_path.to_path_buf());
    let gen = ReqIdGen::new();
    h.tx_req
        .send(DbRequest::ListTables { req_id: gen.next() })
        .unwrap();
    let state = State::default();
    (h, app, gen, state)
}

#[test]
fn e2e_filter_edit_save() {
    let (db_file, verify_conn) = create_db();
    let (h, mut app, gen, state) = bootstrap(db_file.path());
    drain_until(&mut app, &h, &state, &gen, |a| !a.rows.is_empty());
    assert_eq!(app.rows.len(), 3);

    // Type into the "name" selector.
    app.focus = Focus::Selector(1);
    let fx = apply_action(&mut app, Action::EnterEdit, &gen);
    dispatch(&h, fx);
    for c in "Alice".chars() {
        apply_action(&mut app, Action::InsertChar(c), &gen);
    }
    let _ = apply_action(&mut app, Action::CommitEdit, &gen);

    // Fire the filter (skipping the debounce timer the main loop would honour).
    let req_id = gen.next();
    app.latest_filter_req = req_id;
    h.worker.interrupt.interrupt();
    h.tx_req
        .send(DbRequest::FilterQuery {
            req_id,
            epoch: app.epoch,
            table: "users".into(),
            columns: app.columns.iter().map(|c| c.name.clone()).collect(),
            selectors: app.selectors.clone(),
        })
        .unwrap();
    drain_until(&mut app, &h, &state, &gen, |a| a.rows.len() == 1);
    assert_eq!(app.rows[0].rowid, 1);

    // Edit "Alice" -> "Alicia"
    app.focus = Focus::Grid { row: 0, col: 1 };
    apply_action(&mut app, Action::EnterEdit, &gen);
    for _ in 0..5 {
        apply_action(&mut app, Action::Backspace, &gen);
    }
    for c in "Alicia".chars() {
        apply_action(&mut app, Action::InsertChar(c), &gen);
    }
    apply_action(&mut app, Action::CommitEdit, &gen);
    assert_eq!(app.dirty.dirty_count(), 1);

    // Save.
    let fx = apply_action(&mut app, Action::Press(ButtonId::Save), &gen);
    dispatch(&h, fx);
    drain_until(&mut app, &h, &state, &gen, |a| a.dirty.dirty_count() == 0);

    let v: String = verify_conn
        .query_row("SELECT name FROM users WHERE id = 1", [], |r| r.get(0))
        .unwrap();
    assert_eq!(v, "Alicia");
    h.tx_req.send(DbRequest::Shutdown).ok();
}

#[test]
fn e2e_clear_does_not_persist() {
    let (db_file, verify_conn) = create_db();
    let (h, mut app, gen, state) = bootstrap(db_file.path());
    drain_until(&mut app, &h, &state, &gen, |a| !a.rows.is_empty());

    app.focus = Focus::Grid { row: 0, col: 1 };
    apply_action(&mut app, Action::EnterEdit, &gen);
    apply_action(&mut app, Action::Backspace, &gen);
    apply_action(&mut app, Action::CommitEdit, &gen);
    assert_eq!(app.dirty.dirty_count(), 1);

    apply_action(&mut app, Action::Press(ButtonId::Clear), &gen);
    assert_eq!(app.dirty.dirty_count(), 0);
    let v: String = verify_conn
        .query_row("SELECT name FROM users WHERE id = 1", [], |r| r.get(0))
        .unwrap();
    assert_eq!(v, "Alice");
    h.tx_req.send(DbRequest::Shutdown).ok();
}

#[test]
fn e2e_table_switch_with_dirty_prompt_discard() {
    let (db_file, _verify) = create_db();
    let (h, mut app, gen, state) = bootstrap(db_file.path());
    drain_until(&mut app, &h, &state, &gen, |a| !a.rows.is_empty());

    // Dirty edit on users.
    app.focus = Focus::Grid { row: 0, col: 1 };
    apply_action(&mut app, Action::EnterEdit, &gen);
    apply_action(&mut app, Action::InsertChar('!'), &gen);
    apply_action(&mut app, Action::CommitEdit, &gen);
    assert_eq!(app.dirty.dirty_count(), 1);

    // Attempt table switch -> modal opens.
    apply_action(&mut app, Action::SelectTable("zz_notes".into()), &gen);
    assert!(matches!(app.modal, Modal::SavePrompt {
        next: SavePromptNext::SwitchTable(ref t) } if t == "zz_notes"));

    // Discard -> switch proceeds, dirty cleared.
    let fx = apply_action(&mut app, Action::ResolveSavePrompt { save: false }, &gen);
    dispatch(&h, fx);
    drain_until(&mut app, &h, &state, &gen, |a| {
        a.current_table.as_deref() == Some("zz_notes") && !a.rows.is_empty()
    });
    assert_eq!(app.dirty.dirty_count(), 0);
    h.tx_req.send(DbRequest::Shutdown).ok();
}

#[test]
fn e2e_create_row_from_filter() {
    let (db_file, verify_conn) = create_db();
    let (h, mut app, gen, state) = bootstrap(db_file.path());
    drain_until(&mut app, &h, &state, &gen, |a| !a.rows.is_empty());
    assert_eq!(app.rows.len(), 3);

    // Set a filter that matches no existing user.
    app.focus = Focus::Selector(1); // "name"
    apply_action(&mut app, Action::EnterEdit, &gen);
    for c in "Zeke".chars() {
        apply_action(&mut app, Action::InsertChar(c), &gen);
    }
    apply_action(&mut app, Action::CommitEdit, &gen);

    // Fire the filter directly (skipping debounce).
    let req_id = gen.next();
    app.latest_filter_req = req_id;
    h.worker.interrupt.interrupt();
    h.tx_req
        .send(DbRequest::FilterQuery {
            req_id,
            epoch: app.epoch,
            table: "users".into(),
            columns: app.columns.iter().map(|c| c.name.clone()).collect(),
            selectors: app.selectors.clone(),
        })
        .unwrap();
    drain_until(&mut app, &h, &state, &gen, |a| a.rows.is_empty());

    // Trigger create-row.
    let fx = apply_action(&mut app, Action::CreateRow, &gen);
    dispatch(&h, fx);
    drain_until(&mut app, &h, &state, &gen, |a| a.rows.len() == 1);

    // Verify on disk.
    let name: String = verify_conn
        .query_row("SELECT name FROM users WHERE name = 'Zeke'", [], |r| {
            r.get(0)
        })
        .unwrap();
    assert_eq!(name, "Zeke");
    h.tx_req.send(DbRequest::Shutdown).ok();
}

#[test]
fn e2e_delete_clean_row_immediate() {
    let (db_file, verify_conn) = create_db();
    let (h, mut app, gen, state) = bootstrap(db_file.path());
    drain_until(&mut app, &h, &state, &gen, |a| !a.rows.is_empty());
    assert_eq!(app.rows.len(), 3);

    // Focus on row 1 (Bob).
    app.focus = Focus::Grid { row: 1, col: 1 };
    let bob_rowid = app.rows[1].rowid;

    let fx = apply_action(&mut app, Action::DeleteRow, &gen);
    dispatch(&h, fx);

    // Should be no modal — clean row deletes immediately.
    assert!(matches!(app.modal, Modal::None));

    drain_until(&mut app, &h, &state, &gen, |a| a.rows.len() == 2);
    let count: i64 = verify_conn
        .query_row(
            &format!("SELECT count(*) FROM users WHERE id = {bob_rowid}"),
            [],
            |r| r.get(0),
        )
        .unwrap();
    assert_eq!(count, 0);
    h.tx_req.send(DbRequest::Shutdown).ok();
}

#[test]
fn e2e_delete_dirty_row_with_confirm() {
    let (db_file, verify_conn) = create_db();
    let (h, mut app, gen, state) = bootstrap(db_file.path());
    drain_until(&mut app, &h, &state, &gen, |a| !a.rows.is_empty());

    // Dirty row 0 (Alice).
    app.focus = Focus::Grid { row: 0, col: 1 };
    apply_action(&mut app, Action::EnterEdit, &gen);
    apply_action(&mut app, Action::InsertChar('!'), &gen);
    apply_action(&mut app, Action::CommitEdit, &gen);
    assert_eq!(app.dirty.dirty_count(), 1);
    let alice_rowid = app.rows[0].rowid;

    // Ctrl-D should open the confirm modal, not fire a DELETE yet.
    let fx = apply_action(&mut app, Action::DeleteRow, &gen);
    assert!(fx.is_empty(), "no db request until confirmed");
    assert!(matches!(app.modal, Modal::DeleteConfirm { rowid } if rowid == alice_rowid));

    // Confirm.
    let fx = apply_action(
        &mut app,
        Action::ResolveDeleteConfirm { confirm: true },
        &gen,
    );
    dispatch(&h, fx);
    drain_until(&mut app, &h, &state, &gen, |a| a.rows.len() == 2);

    let count: i64 = verify_conn
        .query_row(
            &format!("SELECT count(*) FROM users WHERE id = {alice_rowid}"),
            [],
            |r| r.get(0),
        )
        .unwrap();
    assert_eq!(count, 0);
    assert_eq!(app.dirty.dirty_count(), 0, "dirty entry dropped");
    h.tx_req.send(DbRequest::Shutdown).ok();
}

#[test]
fn e2e_save_rollback_preserves_all_rows() {
    let (db_file, verify_conn) = create_db();
    let (h, mut app, gen, state) = bootstrap(db_file.path());
    drain_until(&mut app, &h, &state, &gen, |a| !a.rows.is_empty());

    // Legal edit + illegal edit (NOT NULL violation on row 2's name).
    app.dirty.set(1, 2, Value::Text("new@x.com".into()));
    app.dirty.set(2, 1, Value::Null);

    let fx = apply_action(&mut app, Action::Press(ButtonId::Save), &gen);
    dispatch(&h, fx);
    let resp = h.rx_resp.recv_timeout(Duration::from_secs(2)).unwrap();
    let _ = apply_db_response(&mut app, &state, "", resp, &gen);
    assert!(matches!(
        app.status_msg,
        Some((_, sqlite_update::model::app::StatusLevel::Error))
    ));

    // Both rows on disk unchanged.
    let email: String = verify_conn
        .query_row("SELECT email FROM users WHERE id = 1", [], |r| r.get(0))
        .unwrap();
    assert_eq!(email, "a@x.com");
    let name: String = verify_conn
        .query_row("SELECT name FROM users WHERE id = 2", [], |r| r.get(0))
        .unwrap();
    assert_eq!(name, "Bob");
    assert_eq!(app.dirty.dirty_count(), 2);
    h.tx_req.send(DbRequest::Shutdown).ok();
}
