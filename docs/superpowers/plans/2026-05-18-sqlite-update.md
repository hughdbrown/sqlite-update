# sqlite-update Implementation Plan

> **For agentic workers:** REQUIRED: Use superpowers:subagent-driven-development (if subagents available) or superpowers:executing-plans to implement this plan. Steps use checkbox (`- [ ]`) syntax for tracking.

**Goal:** Build a Rust terminal app (`sqlite-update`) for interactively editing rows of a sqlite database file, per spec at `docs/superpowers/specs/2026-05-18-sqlite-update-design.md` (revised — no paging).

**Architecture:** Two threads. The UI thread owns ratatui, crossterm input, and all App state. A DB worker thread owns a single `rusqlite::Connection` and processes `DbRequest` messages from a `crossbeam-channel`, returning `DbResponse` messages. The UI never blocks on database I/O; in-flight queries can be cancelled via `Connection::get_interrupt_handle()`. A `FilterQuery` returns **every matching row in one response** — there is no page cache and no `LoadPage` round-trip. Writes are wrapped in a single transaction per Save.

**Tech Stack:** Rust 1.95, ratatui, crossterm, rusqlite (bundled), crossbeam-channel, clap (derive), serde + serde_json, directories, thiserror. Dev: tempfile, ratatui `TestBackend`.

**Revision history:** Initial plan included page-cache logic (`PAGE_SIZE = 200`, `RESULT_CAP = 100_000`, `LoadPage` round-trips, `viewport::missing_pages`). The plan was simplified to load all matching rows up front; ~150 lines and one module (`viewport.rs`) were removed. Spec decision #6 was revised accordingly.

---

## File Structure

```
Cargo.toml
justfile                            # common build/dev actions (check, test, fmt, clippy, smoke)
src/
  main.rs                           # clap entry, open DB, spawn worker, run UI loop
  error.rs                          # AppError / DbError (thiserror)
  db/
    mod.rs
    request.rs                      # DbRequest, DbResponse, RowEdit, Selector, ColumnMeta, Value, ColumnKind, ReqIdGen
    schema.rs                       # list_tables, table_info, classify_type
    query.rs                        # quote_ident, escape_like, validate_iso8601, build_filter_sql, build_update_sql
    worker.rs                       # worker thread loop, handle each request
  model/
    mod.rs
    app.rs                          # App struct + cell_display + simple helpers (~150 lines)
    dirty.rs                        # DirtyMap (rowid -> col_index -> Value)
    column_order.rs                 # swap_left, swap_right, reconcile
  app_loop/                         # action + response handlers (the testable seam)
    mod.rs                          # SideEffect enum, top-level apply_action dispatch
    focus.rs                        # focus_next, focus_prev, move_in_focus, clamp_render_window
    edit.rs                         # start_edit, commit_edit, parse_for_kind, set_edit_null, insert/backspace
    buttons.rs                      # press_button (Save/Clear/Exit)
    table_switch.rs                 # switch_table (reset state, bump epoch)
    response.rs                     # apply_db_response (worker -> App state, returns SideEffects)
  ui/
    mod.rs                          # top-level render dispatch
    layout.rs                       # compute Rect layout
    header.rs                       # "sqlite-update — <db_path>" + current table
    selectors.rs                    # filter selector row
    grid.rs                         # data grid (NULL, dirty, edit cursor)
    buttons.rs                      # Save / Clear / Exit button row
    status.rs                       # bottom bar ("N of N matches │ M dirty │ ...")
    modals.rs                       # table picker, save-prompt, fatal-error
  event/
    mod.rs
    actions.rs                      # Action enum (incl. ConfirmModal, ResolveSavePrompt)
    keymap.rs                       # KeyEvent -> Action
    debounce.rs                     # Debouncer (filter ~150ms, persist ~500ms)
  persist/
    mod.rs
    state.rs                        # State, load, save (atomic rename), canonicalize_path
tests/
  worker_integration.rs             # in-memory DB integration tests for the worker
  end_to_end.rs                     # scripted-event scenarios from spec §13
```

---

## Chunks

1. **Chunk 1** — Repository setup, Cargo manifest, CLI skeleton, error types.
2. **Chunk 2** — `db/request.rs`, `db/schema.rs`, `db/query.rs` (pure helpers with unit tests).
3. **Chunk 3** — `db/worker.rs` + worker integration tests.
4. **Chunk 4** — `model/` (app, dirty, column_order).
5. **Chunk 5** — `persist/state.rs` with path canonicalization.
6. **Chunk 6** — `event/` (actions, keymap, debounce).
7. **Chunk 7** — `ui/` (layout + per-zone render fns + TestBackend snapshot tests, including `buttons.rs`).
8. **Chunk 8** — `app_loop/` split into submodules + `main.rs` wiring + scripted end-to-end tests.

---

## Chunk 1: Project setup and CLI skeleton

**Files:** `.gitignore`, `Cargo.toml`, `rust-toolchain.toml`, `src/main.rs`, `src/error.rs`

### Task 1.1: Initialize git repo

- [ ] **Step 1: Init repo** — `git init && git branch -M main`
- [ ] **Step 2: Add `.gitignore`** with `/target`, `**/*.rs.bk`, `.DS_Store`.
- [ ] **Step 3: First commit (existing docs)**
```bash
git add docs/ .gitignore
git commit -m "chore: initial commit with spec and plan"
```

### Task 1.2: Cargo manifest

- [ ] **Step 1: Create `Cargo.toml`**

```toml
[package]
name = "sqlite-update"
version = "0.1.0"
edition = "2021"
rust-version = "1.95"

[dependencies]
ratatui = "0.28"
crossterm = "0.28"
rusqlite = { version = "0.32", features = ["bundled"] }
crossbeam-channel = "0.5"
clap = { version = "4", features = ["derive"] }
serde = { version = "1", features = ["derive"] }
serde_json = "1"
directories = "5"
thiserror = "1"

[dev-dependencies]
tempfile = "3"

[profile.release]
lto = "thin"
codegen-units = 1
```

- [ ] **Step 2: Create `rust-toolchain.toml`** with `channel = "1.95.0"`, components rustfmt + clippy.
- [ ] **Step 3: Verify build** — Run `cargo check`. Expect: "no targets specified" warning (file targets land next).

### Task 1.3: Error types

- [ ] **Step 1: Create `src/error.rs`** (with tests for `From<rusqlite::Error>` and Display)

```rust
use thiserror::Error;

#[derive(Debug, Error)]
pub enum AppError {
    #[error("database error: {0}")]
    Db(#[from] DbError),
    #[error("config error: {0}")]
    Config(String),
    #[error("io error: {0}")]
    Io(#[from] std::io::Error),
}

#[derive(Debug, Error)]
pub enum DbError {
    #[error("sqlite error: {0}")]
    Sqlite(#[from] rusqlite::Error),
    #[error("table {0:?} not found")]
    NoSuchTable(String),
    #[error("column {0:?} not found in table {1:?}")]
    NoSuchColumn(String, String),
    #[error("query interrupted")]
    Interrupted,
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test] fn db_from_rusqlite() {
        let e: DbError = rusqlite::Error::QueryReturnedNoRows.into();
        assert!(matches!(e, DbError::Sqlite(_)));
    }
    #[test] fn display_works() {
        let e = AppError::Db(DbError::NoSuchTable("users".into()));
        assert_eq!(e.to_string(), "database error: table \"users\" not found");
    }
}
```

- [ ] **Step 2: Create `src/main.rs`** with `mod error;` and a trivial `fn main`.
- [ ] **Step 3: Run tests** — `cargo test`. Expect: 2 tests pass.
- [ ] **Step 4: Commit**
```bash
git add Cargo.toml Cargo.lock rust-toolchain.toml src/main.rs src/error.rs
git commit -m "feat: crate skeleton with error types"
```

### Task 1.4: CLI parsing

- [ ] **Step 1: Add `Cli` struct and three `cargo test`-friendly tests** to `src/main.rs`. (Tests: `cli_requires_db_path`, `cli_accepts_db_path`, `cli_command_is_valid`.) Note: Chunk 1's `main` only checks `db_path.exists()`; the actual `Connection::open` with read-write validation lands in Chunk 8 when the worker is wired.

```rust
mod error;

use clap::Parser;
use std::path::PathBuf;

#[derive(Parser, Debug)]
#[command(name = "sqlite-update", version)]
pub struct Cli { pub db_path: PathBuf }

fn main() -> std::process::ExitCode {
    let cli = Cli::parse();
    if !cli.db_path.exists() {
        eprintln!("error: database file not found: {}", cli.db_path.display());
        return std::process::ExitCode::from(1);
    }
    eprintln!("opened: {}", cli.db_path.display());
    std::process::ExitCode::SUCCESS
}

#[cfg(test)]
mod tests {
    use super::*;
    use clap::CommandFactory;
    #[test] fn cli_requires_db_path() { assert!(Cli::try_parse_from(["sqlite-update"]).is_err()); }
    #[test] fn cli_accepts_db_path() {
        let cli = Cli::try_parse_from(["sqlite-update", "/tmp/foo.db"]).unwrap();
        assert_eq!(cli.db_path, PathBuf::from("/tmp/foo.db"));
    }
    #[test] fn cli_command_is_valid() { Cli::command().debug_assert(); }
}
```

- [ ] **Step 2: Run tests** — `cargo test`. Expect: 5 tests pass total (2 error + 3 cli).
- [ ] **Step 3: Manual smoke**
```bash
cargo run -- /tmp/nope.db ; echo $?    # expect: stderr "not found", exit 1
touch /tmp/empty.db && cargo run -- /tmp/empty.db ; echo $?   # expect: stderr "opened: ...", exit 0
```
- [ ] **Step 4: Commit**
```bash
git add src/main.rs
git commit -m "feat: clap CLI with db-path existence check"
```

### Task 1.5: justfile for common actions

Adds a `justfile` (via the [`just`](https://github.com/casey/just) command runner) so developers and CI can use the same one-liners.

- [ ] **Step 1: Create `justfile`** at the repo root

```just
# Default: print the recipe list
default:
    @just --list

# Fast compile check
check:
    cargo check --all-targets

# Build release binary
build:
    cargo build --release

# Run the full test suite
test:
    cargo test --all

# Run tests matching a pattern: `just test-one app_loop`
test-one PATTERN:
    cargo test {{PATTERN}}

# Format the workspace in place
fmt:
    cargo fmt

# Verify formatting without modifying files (CI gate)
fmt-check:
    cargo fmt --check

# Lint with denied warnings (CI gate)
clippy:
    cargo clippy --all-targets -- -D warnings

# Full pre-commit / CI gate
gate: fmt-check clippy test

# Run the app against an existing DB file: `just run /path/to/file.db`
run DB:
    cargo run --release -- {{DB}}

# Create a small fixture DB at PATH (default /tmp/sqlite-update-sample.db)
sample-db PATH="/tmp/sqlite-update-sample.db":
    rm -f {{PATH}}
    sqlite3 {{PATH}} "CREATE TABLE u(id INTEGER PRIMARY KEY, name TEXT, email TEXT, created_at DATE); INSERT INTO u VALUES (1,'Alice','a@x.com','2024-01-01'),(2,'Bob','b@x.com','2024-02-15'),(3,'Carol',NULL,'2024-03-30');"
    @echo "wrote {{PATH}}"

# Build a sample DB and run the app against it
smoke: sample-db
    cargo run --release -- /tmp/sqlite-update-sample.db

# Install the binary to ~/.cargo/bin
install:
    cargo install --path .

# Remove build artifacts
clean:
    cargo clean
```

- [ ] **Step 2: Manual smoke** — Run `just` and confirm a recipe list prints. If `just` is not installed, skip with a note in the commit message; the recipes are still readable as documentation.

```bash
just         # prints recipe list
just check   # cargo check --all-targets
```

- [ ] **Step 3: Commit**
```bash
git add justfile
git commit -m "chore: add justfile for common build/test/run recipes"
```

---

## Chunk 2: db pure helpers (request types, schema, query builders)

All code in this chunk is pure unit-testable Rust; schema introspection functions take `&rusqlite::Connection` but are exercised in Chunk 3's integration tests.

**Files:** `src/db/mod.rs`, `src/db/request.rs`, `src/db/schema.rs`, `src/db/query.rs`

### Task 2.1: `db/mod.rs` + request types

- [ ] **Step 1: Create `src/db/mod.rs`** with `pub mod request; pub mod schema; pub mod query;`
- [ ] **Step 2: Wire** `mod db;` into `src/main.rs` (above `mod error;`).
- [ ] **Step 3: Create `src/db/request.rs`** with all message types. **Note the simplified shape: no `LoadPage`, no `PageResult`, no `truncated`.**

```rust
use std::sync::atomic::{AtomicU64, Ordering};

pub struct ReqIdGen(AtomicU64);
impl ReqIdGen {
    pub const fn new() -> Self { Self(AtomicU64::new(0)) }
    pub fn next(&self) -> u64 { self.0.fetch_add(1, Ordering::Relaxed) }
}
impl Default for ReqIdGen { fn default() -> Self { Self::new() } }

#[derive(Debug, Clone, PartialEq)]
pub enum Value { Null, Integer(i64), Real(f64), Text(String), Blob(usize) }

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ColumnKind { Text, Integer, Real, Blob, Date, Unknown }
impl ColumnKind {
    pub fn is_editable(self) -> bool {
        matches!(self, Self::Text | Self::Integer | Self::Date)
    }
}

#[derive(Debug, Clone, PartialEq)]
pub struct ColumnMeta {
    pub name: String, pub declared_type: String, pub kind: ColumnKind,
    pub notnull: bool, pub pk_index: i32,
}

#[derive(Debug, Clone, PartialEq)]
pub struct Selector {
    pub column: String, pub kind: ColumnKind,
    /// Empty or whitespace-only is treated as None (no filter on this column).
    pub value: Option<String>,
}

#[derive(Debug, Clone, PartialEq)]
pub struct Row { pub rowid: i64, pub values: Vec<Value> }

#[derive(Debug, Clone, PartialEq)]
pub struct RowEdit { pub rowid: i64, pub set: Vec<(String, Value)> }

#[derive(Debug)]
pub enum DbRequest {
    ListTables { req_id: u64 },
    LoadSchema { req_id: u64, table: String },
    FilterQuery {
        req_id: u64, epoch: u64,
        table: String, columns: Vec<String>, selectors: Vec<Selector>,
    },
    Save { req_id: u64, table: String, edits: Vec<RowEdit> },
    Shutdown,
}

#[derive(Debug)]
pub enum DbResponse {
    Tables { req_id: u64, tables: Vec<String> },
    Schema { req_id: u64, table: String, columns: Vec<ColumnMeta> },
    /// All rows matching the filter — full materialisation.
    FilterResult { req_id: u64, epoch: u64, rows: Vec<Row> },
    SaveResult { req_id: u64, result: Result<(), String> },
    Error { req_id: u64, msg: String },
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test] fn req_id_gen_is_monotonic() {
        let g = ReqIdGen::new();
        assert_eq!(g.next(), 0); assert_eq!(g.next(), 1); assert_eq!(g.next(), 2);
    }
}
```

- [ ] **Step 4: Build + 1 test** — `cargo test db::request`. Expect: 1 test passes.
- [ ] **Step 5: Commit**
```bash
git add src/db/mod.rs src/db/request.rs src/main.rs
git commit -m "feat: db request/response types (no paging)"
```

### Task 2.2: `db/schema.rs` — type classification

- [ ] **Step 1: Create `src/db/schema.rs`** with `classify_type` + tests.

```rust
use crate::db::request::ColumnKind;

pub fn classify_type(declared: &str) -> ColumnKind {
    let up = declared.to_ascii_uppercase();
    if up.contains("DATE") || up.contains("DATETIME") { return ColumnKind::Date; }
    if up.contains("INT")  { return ColumnKind::Integer; }
    if up.contains("CHAR") || up.contains("CLOB") || up.contains("TEXT") { return ColumnKind::Text; }
    if up.is_empty() { return ColumnKind::Unknown; }
    if up.contains("BLOB") { return ColumnKind::Blob; }
    if up.contains("REAL") || up.contains("FLOA") || up.contains("DOUB") { return ColumnKind::Real; }
    ColumnKind::Unknown
}

#[cfg(test)]
mod tests {
    use super::*;
    use ColumnKind::*;
    #[test] fn classification_table() {
        let cases = [
            ("INTEGER", Integer), ("INT", Integer), ("BIGINT", Integer),
            ("TEXT", Text), ("VARCHAR(255)", Text), ("CLOB", Text),
            ("DATE", Date), ("DATETIME", Date),
            ("BLOB", Blob), ("BLOBINT", Integer), // INT wins precedence (rule order)
            ("REAL", Real), ("FLOAT", Real), ("DOUBLE PRECISION", Real),
            ("", Unknown), ("WEIRD_CUSTOM", Unknown),
            ("DATEINT", Date),   // DATE wins
        ];
        for (input, expected) in cases {
            assert_eq!(classify_type(input), expected, "input = {input:?}");
        }
    }
}
```

- [ ] **Step 2: Add `list_tables` and `table_info`** (queried via `&Connection`; tested in Chunk 3).

```rust
use crate::db::request::ColumnMeta;
use rusqlite::Connection;

pub fn list_tables(conn: &Connection) -> rusqlite::Result<Vec<String>> {
    let mut stmt = conn.prepare(
        "SELECT name, sql FROM sqlite_master
         WHERE type='table' AND name NOT LIKE 'sqlite_%'
         ORDER BY name",
    )?;
    let rows = stmt.query_map([], |r| Ok((r.get::<_, String>(0)?, r.get::<_, Option<String>>(1)?)))?;
    let mut out = Vec::new();
    for row in rows {
        let (name, sql) = row?;
        if let Some(s) = sql {
            if s.to_ascii_uppercase().contains("WITHOUT ROWID") { continue; }
        }
        out.push(name);
    }
    Ok(out)
}

pub fn table_info(conn: &Connection, table: &str) -> rusqlite::Result<Vec<ColumnMeta>> {
    let sql = format!("PRAGMA table_info({})", crate::db::query::quote_ident(table));
    let mut stmt = conn.prepare(&sql)?;
    let rows = stmt.query_map([], |r| {
        let name: String = r.get(1)?;
        let declared: String = r.get(2)?;
        let notnull: i32 = r.get(3)?;
        let pk: i32 = r.get(5)?;
        Ok(ColumnMeta { name, kind: classify_type(&declared),
            declared_type: declared, notnull: notnull != 0, pk_index: pk })
    })?;
    rows.collect()
}
```

- [ ] **Step 3: Run tests** — `cargo test db::schema`. Expect: 1 test passes.
- [ ] **Step 4: Commit**
```bash
git add src/db/schema.rs
git commit -m "feat: type classification + schema introspection"
```

### Task 2.3: `db/query.rs` — SQL builders

- [ ] **Step 1: Create `src/db/query.rs`** with all helpers + tests in one file (~250 lines). Quote/escape:

```rust
use crate::db::request::{ColumnKind, Selector, Value};
use rusqlite::types::Value as SqlValue;

pub fn quote_ident(name: &str) -> String {
    let mut s = String::with_capacity(name.len() + 2);
    s.push('"');
    for c in name.chars() { if c == '"' { s.push('"'); } s.push(c); }
    s.push('"');
    s
}

pub fn escape_like(value: &str) -> String {
    let mut s = String::with_capacity(value.len());
    for c in value.chars() {
        match c { '%' | '_' | '\\' => { s.push('\\'); s.push(c); } _ => s.push(c) }
    }
    s
}

/// Accepts `YYYY-MM-DD`, `YYYY-MM-DDTHH:MM:SS`, or `YYYY-MM-DDTHH:MM:SSZ`.
/// Rejects offsets (`+HH:MM`) and space separators — deliberate v1 scope.
pub fn validate_iso8601(s: &str) -> bool {
    let b = s.as_bytes();
    let date_ok = b.len() >= 10
        && b[0..4].iter().all(|c| c.is_ascii_digit()) && b[4] == b'-'
        && b[5..7].iter().all(|c| c.is_ascii_digit()) && b[7] == b'-'
        && b[8..10].iter().all(|c| c.is_ascii_digit());
    if !date_ok { return false; }
    if b.len() == 10 { return true; }
    let mid_ok = b.len() >= 19 && b[10] == b'T'
        && b[11..13].iter().all(|c| c.is_ascii_digit()) && b[13] == b':'
        && b[14..16].iter().all(|c| c.is_ascii_digit()) && b[16] == b':'
        && b[17..19].iter().all(|c| c.is_ascii_digit());
    if !mid_ok { return false; }
    if b.len() == 19 { return true; }
    b.len() == 20 && b[19] == b'Z'
}
```

- [ ] **Step 2: Append `build_filter_sql`** — **no LIMIT, no RESULT_CAP**. Returns full rows.

```rust
/// Builds `SELECT ROWID, "col1", ... FROM "table" WHERE 1=1 [AND ...]`.
/// Caller passes `columns` in schema order.
pub fn build_filter_sql(table: &str, columns: &[String], selectors: &[Selector])
    -> (String, Vec<SqlValue>)
{
    let cols_sql = std::iter::once("ROWID".to_string())
        .chain(columns.iter().map(|c| quote_ident(c)))
        .collect::<Vec<_>>().join(", ");
    let mut sql = format!("SELECT {} FROM {} WHERE 1=1", cols_sql, quote_ident(table));
    let mut params: Vec<SqlValue> = Vec::new();
    for sel in selectors {
        let raw = match sel.value.as_deref() {
            Some(v) if !v.trim().is_empty() => v, _ => continue,
        };
        match sel.kind {
            ColumnKind::Text | ColumnKind::Unknown => {
                sql.push_str(&format!(" AND {} LIKE ? ESCAPE '\\'", quote_ident(&sel.column)));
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
```

- [ ] **Step 3: Append `build_update_sql`** with safety: empty `set` returns an error sentinel rather than producing invalid SQL.

```rust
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

/// Returns None for empty `set` — caller must skip the row.
pub fn build_update_sql(table: &str, set: &[(String, Value)], rowid: i64)
    -> Option<(String, Vec<SqlValue>)>
{
    if set.is_empty() { return None; }
    let assignments = set.iter()
        .map(|(c, _)| format!("{} = ?", quote_ident(c)))
        .collect::<Vec<_>>().join(", ");
    let sql = format!("UPDATE {} SET {} WHERE ROWID = ?", quote_ident(table), assignments);
    let mut params: Vec<SqlValue> = set.iter().map(|(_, v)| to_sql_value(v)).collect();
    params.push(SqlValue::Integer(rowid));
    Some((sql, params))
}
```

- [ ] **Step 4: Append tests** for `quote_ident`, `escape_like`, `validate_iso8601`, `build_filter_sql` (no-selectors, text, int, int-unparseable, empty-skipped, date), `build_update_sql` (basic, NULL, **empty returns None**).

```rust
#[cfg(test)]
mod tests {
    use super::*;
    use crate::db::request::{ColumnKind, Selector};

    fn sel(col: &str, k: ColumnKind, v: Option<&str>) -> Selector {
        Selector { column: col.into(), kind: k, value: v.map(String::from) }
    }

    #[test] fn quote_ident_basic() { assert_eq!(quote_ident("users"), "\"users\""); }
    #[test] fn quote_ident_with_quote() { assert_eq!(quote_ident("we\"ird"), "\"we\"\"ird\""); }
    #[test] fn escape_like_basics() {
        assert_eq!(escape_like("abc"), "abc");
        assert_eq!(escape_like("100%"), "100\\%");
        assert_eq!(escape_like("a_b"), "a\\_b");
        assert_eq!(escape_like("c:\\path"), "c:\\\\path");
    }
    #[test] fn iso8601_forms() {
        for ok in ["2024-01-31", "2024-01-31T00:00:00", "2024-01-31T23:59:59Z"] {
            assert!(validate_iso8601(ok));
        }
        for bad in ["", "2024", "2024-1-31", "31-01-2024",
                    "2024-01-31 00:00:00", "2024-01-31T00:00",
                    "2024-01-31T00:00:00+00:00"] {
            assert!(!validate_iso8601(bad));
        }
    }

    #[test] fn filter_no_selectors() {
        let (sql, p) = build_filter_sql("users", &["id".into(), "name".into()], &[]);
        assert_eq!(sql, "SELECT ROWID, \"id\", \"name\" FROM \"users\" WHERE 1=1");
        assert!(p.is_empty());
    }
    #[test] fn filter_text_partial() {
        let (sql, p) = build_filter_sql("u", &["name".into()],
            &[sel("name", ColumnKind::Text, Some("a%b"))]);
        assert!(sql.ends_with("AND \"name\" LIKE ? ESCAPE '\\'"));
        assert_eq!(p, vec![SqlValue::Text("%a\\%b%".into())]);
    }
    #[test] fn filter_int_exact() {
        let (sql, p) = build_filter_sql("u", &["id".into()],
            &[sel("id", ColumnKind::Integer, Some("42"))]);
        assert!(sql.ends_with("AND \"id\" = ?"));
        assert_eq!(p, vec![SqlValue::Integer(42)]);
    }
    #[test] fn filter_int_unparseable_skipped() {
        let (sql, p) = build_filter_sql("u", &["id".into()],
            &[sel("id", ColumnKind::Integer, Some("oops"))]);
        assert!(!sql.contains("AND"));
        assert!(p.is_empty());
    }
    #[test] fn filter_empty_value_skipped() {
        let (sql, p) = build_filter_sql("u", &["name".into()],
            &[sel("name", ColumnKind::Text, Some(""))]);
        assert!(!sql.contains("AND"));
        assert!(p.is_empty());
    }
    #[test] fn filter_date_exact() {
        let (sql, p) = build_filter_sql("e", &["d".into()],
            &[sel("d", ColumnKind::Date, Some("2024-01-01"))]);
        assert!(sql.ends_with("AND \"d\" = ?"));
        assert_eq!(p, vec![SqlValue::Text("2024-01-01".into())]);
    }
    #[test] fn filter_date_invalid_skipped() {
        let (sql, _) = build_filter_sql("e", &["d".into()],
            &[sel("d", ColumnKind::Date, Some("nope"))]);
        assert!(!sql.contains("AND"));
    }
    #[test] fn update_basic() {
        let r = build_update_sql("u",
            &[("name".into(), Value::Text("B".into())), ("age".into(), Value::Integer(30))], 7);
        let (sql, p) = r.unwrap();
        assert_eq!(sql, "UPDATE \"u\" SET \"name\" = ?, \"age\" = ? WHERE ROWID = ?");
        assert_eq!(p, vec![SqlValue::Text("B".into()), SqlValue::Integer(30), SqlValue::Integer(7)]);
    }
    #[test] fn update_with_null() {
        let (_, p) = build_update_sql("u", &[("note".into(), Value::Null)], 1).unwrap();
        assert_eq!(p, vec![SqlValue::Null, SqlValue::Integer(1)]);
    }
    #[test] fn update_empty_set_returns_none() {
        assert!(build_update_sql("u", &[], 1).is_none());
    }
}
```

- [ ] **Step 5: Run tests** — `cargo test db::query`. Expect: 12 tests pass.
- [ ] **Step 6: Commit**
```bash
git add src/db/query.rs
git commit -m "feat: pure SQL builders for filter and update (no paging)"
```

---

## Chunk 3: DB worker thread + integration tests

Worker owns the `Connection` and serves `DbRequest` messages. Tests use `Connection::open_in_memory()`.

**Files:** `src/lib.rs` (new), `src/db/worker.rs`, `tests/worker_integration.rs`; modify `src/db/mod.rs`, `src/main.rs`.

### Task 3.1: Promote crate to lib + binary

The library target is needed so integration tests can import. The binary's behaviour from Chunk 1 is **preserved unchanged**.

- [ ] **Step 1: Create `src/lib.rs`**
```rust
pub mod db;
pub mod error;
```
- [ ] **Step 2: Modify `src/main.rs`** — replace `mod db;` and `mod error;` with `use sqlite_update::{db, error};`. Keep `Cli` struct, `fn main`, and tests exactly as in Chunk 1 Task 1.4. Do not drop any error handling.
- [ ] **Step 3: Verify build + tests** — Run `cargo check && cargo test`. Expect: 5 tests pass (same as Chunk 1).
- [ ] **Step 4: Commit**
```bash
git add src/lib.rs src/main.rs
git commit -m "refactor: promote crate to lib+binary for integration tests"
```

### Task 3.2: Worker scaffold (no LoadPage handler)

- [ ] **Step 1: Add `pub mod worker;`** to `src/db/mod.rs`.
- [ ] **Step 2: Create `src/db/worker.rs`** — simpler than the original draft because there's no page handler.

```rust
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
    WorkerHandles { tx_req, rx_resp, worker: Worker { handle, interrupt } }
}

fn run(conn: Connection, rx: Receiver<DbRequest>, tx: Sender<DbResponse>) {
    while let Ok(req) = rx.recv() {
        match req {
            DbRequest::Shutdown => break,
            DbRequest::ListTables { req_id } => {
                send_result(&tx, req_id, schema::list_tables(&conn),
                    |tables| DbResponse::Tables { req_id, tables });
            }
            DbRequest::LoadSchema { req_id, table } => {
                send_result(&tx, req_id, schema::table_info(&conn, &table),
                    |columns| DbResponse::Schema { req_id, table, columns });
            }
            DbRequest::FilterQuery { req_id, epoch, table, columns, selectors } => {
                handle_filter(&tx, &conn, req_id, epoch, &table, &columns, &selectors);
            }
            DbRequest::Save { req_id, table, edits } => {
                handle_save(&tx, &conn, req_id, &table, &edits);
            }
        }
    }
}

fn send_result<T>(tx: &Sender<DbResponse>, req_id: u64,
    result: rusqlite::Result<T>, ok: impl FnOnce(T) -> DbResponse)
{
    let resp = match result {
        Ok(v) => ok(v),
        Err(e) => DbResponse::Error { req_id, msg: e.to_string() },
    };
    let _ = tx.send(resp);
}

fn handle_filter(tx: &Sender<DbResponse>, conn: &Connection,
    req_id: u64, epoch: u64, table: &str, columns: &[String], selectors: &[Selector])
{
    let (sql, params) = query::build_filter_sql(table, columns, selectors);
    let mut stmt = match conn.prepare(&sql) {
        Ok(s) => s,
        Err(e) => { let _ = tx.send(DbResponse::Error { req_id, msg: e.to_string() }); return; }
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
        Ok(rows) => { let _ = tx.send(DbResponse::FilterResult { req_id, epoch, rows }); }
        Err(e) if is_interrupt(&e) => {} // silent on cancellation
        Err(e) => { let _ = tx.send(DbResponse::Error { req_id, msg: e.to_string() }); }
    }
}

fn handle_save(tx: &Sender<DbResponse>, conn: &Connection,
    req_id: u64, table: &str, edits: &[RowEdit])
{
    let outcome = (|| -> rusqlite::Result<()> {
        conn.execute_batch("BEGIN IMMEDIATE")?;
        for edit in edits {
            let Some((sql, params)) = query::build_update_sql(table, &edit.set, edit.rowid) else {
                continue; // empty set: nothing to do for this row
            };
            let params_refs: Vec<&dyn rusqlite::ToSql> =
                params.iter().map(|p| p as &dyn rusqlite::ToSql).collect();
            if let Err(e) = conn.execute(&sql, params_refs.as_slice()) {
                let _ = conn.execute_batch("ROLLBACK"); return Err(e);
            }
        }
        conn.execute_batch("COMMIT")
    })();
    let _ = tx.send(DbResponse::SaveResult {
        req_id, result: outcome.map_err(|e| e.to_string()),
    });
}

fn from_sql_value(v: rusqlite::types::Value) -> Value {
    use rusqlite::types::Value as V;
    match v {
        V::Null => Value::Null, V::Integer(i) => Value::Integer(i),
        V::Real(f) => Value::Real(f), V::Text(s) => Value::Text(s),
        V::Blob(b) => Value::Blob(b.len()),
    }
}

fn is_interrupt(e: &rusqlite::Error) -> bool {
    matches!(e, rusqlite::Error::SqliteFailure(err, _)
        if err.code == rusqlite::ErrorCode::OperationInterrupted)
}
```

- [ ] **Step 3: Verify build** — `cargo check`. Expect: clean (deadcode warnings on `Worker.handle` until Chunk 8 uses it — acceptable).
- [ ] **Step 4: Commit**
```bash
git add src/db/mod.rs src/db/worker.rs
git commit -m "feat: db worker thread with single-shot FilterResult"
```

### Task 3.3: Worker integration tests

- [ ] **Step 1: Create `tests/worker_integration.rs`** with fixture + all integration tests in one file.

```rust
use rusqlite::Connection;
use sqlite_update::db::request::*;
use sqlite_update::db::worker;
use std::time::Duration;

fn fixture() -> Connection {
    let c = Connection::open_in_memory().unwrap();
    c.execute_batch(r#"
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
    "#).unwrap();
    c
}

fn sel(col: &str, k: ColumnKind, v: Option<&str>) -> Selector {
    Selector { column: col.into(), kind: k, value: v.map(String::from) }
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
    match send_recv(&h, DbRequest::LoadSchema { req_id: 1, table: "users".into() }) {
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
    let cols = vec!["id".into(), "name".into(), "email".into(), "created_at".into()];
    match send_recv(&h, DbRequest::FilterQuery {
        req_id: 1, epoch: 0, table: "users".into(),
        columns: cols, selectors: vec![sel("name", ColumnKind::Text, Some("a"))],
    }) {
        DbResponse::FilterResult { rows, .. } => {
            assert_eq!(rows.len(), 2);  // Alice + Carol
            assert_eq!(rows[0].values[1], Value::Text("Alice".into()));
        }
        o => panic!("{o:?}"),
    }
    h.tx_req.send(DbRequest::Shutdown).ok();
}

#[test]
fn filter_integer_exact() {
    let h = worker::spawn(fixture());
    match send_recv(&h, DbRequest::FilterQuery {
        req_id: 1, epoch: 0, table: "users".into(),
        columns: vec!["id".into()],
        selectors: vec![sel("id", ColumnKind::Integer, Some("2"))],
    }) {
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
    match send_recv(&h, DbRequest::Save {
        req_id: 1, table: "users".into(),
        edits: vec![RowEdit { rowid: 1,
            set: vec![("name".into(), Value::Text("Alicia".into()))] }],
    }) {
        DbResponse::SaveResult { result: Ok(()), .. } => {}
        o => panic!("{o:?}"),
    }
    // Read back via a new filter.
    match send_recv(&h, DbRequest::FilterQuery {
        req_id: 2, epoch: 0, table: "users".into(),
        columns: vec!["name".into()],
        selectors: vec![sel("id", ColumnKind::Integer, Some("1"))],
    }) {
        DbResponse::FilterResult { rows, .. } =>
            assert_eq!(rows[0].values[0], Value::Text("Alicia".into())),
        o => panic!("{o:?}"),
    }
    h.tx_req.send(DbRequest::Shutdown).ok();
}

#[test]
fn save_rolls_back_on_constraint_violation() {
    let h = worker::spawn(fixture());
    match send_recv(&h, DbRequest::Save {
        req_id: 1, table: "users".into(),
        edits: vec![
            RowEdit { rowid: 1, set: vec![("email".into(), Value::Text("new@x.com".into()))] },
            RowEdit { rowid: 2, set: vec![("name".into(), Value::Null)] },  // NOT NULL violation
        ],
    }) {
        DbResponse::SaveResult { result: Err(_), .. } => {}
        o => panic!("{o:?}"),
    }
    // Row 1 must be unchanged.
    match send_recv(&h, DbRequest::FilterQuery {
        req_id: 2, epoch: 0, table: "users".into(),
        columns: vec!["email".into()],
        selectors: vec![sel("id", ColumnKind::Integer, Some("1"))],
    }) {
        DbResponse::FilterResult { rows, .. } =>
            assert_eq!(rows[0].values[0], Value::Text("a@x.com".into()), "rollback failed"),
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
    c.execute_batch(r#"
        CREATE TABLE big (x INTEGER);
        WITH RECURSIVE c(n) AS (SELECT 1 UNION ALL SELECT n+1 FROM c WHERE n<5000)
        INSERT INTO big SELECT n FROM c;
        CREATE VIEW slow AS SELECT a.x AS x FROM big a, big b WHERE a.x = b.x;
    "#).unwrap();
    let h = worker::spawn(c);

    h.tx_req.send(DbRequest::FilterQuery {
        req_id: 1, epoch: 0, table: "slow".into(),
        columns: vec!["x".into()],
        selectors: vec![sel("x", ColumnKind::Integer, Some("1"))],
    }).unwrap();
    std::thread::sleep(Duration::from_millis(20));
    h.worker.interrupt.interrupt();

    h.tx_req.send(DbRequest::ListTables { req_id: 2 }).unwrap();
    // Drain up to 3 responses; at least one of them must be the Tables { req_id: 2 } reply,
    // proving the worker is unblocked.
    let mut saw_tables = false;
    for _ in 0..3 {
        match h.rx_resp.recv_timeout(Duration::from_secs(2)) {
            Ok(DbResponse::Tables { req_id: 2, .. }) => { saw_tables = true; break; }
            Ok(_) => continue,
            Err(_) => break,
        }
    }
    assert!(saw_tables, "worker did not respond after interrupt");
    h.tx_req.send(DbRequest::Shutdown).ok();
}
```

- [ ] **Step 2: Run** — `cargo test --test worker_integration`. Expect: 7 tests pass.
- [ ] **Step 3: Commit**
```bash
git add tests/worker_integration.rs
git commit -m "test: worker integration tests incl. interrupt"
```

---

## Chunk 4: Model (App state, dirty map, column order)

**No `viewport.rs`.** Render-window math (`render_start`, `render_rows`) is a pure UI/focus concern handled in `app_loop/focus.rs` later.

**Files:** `src/model/mod.rs`, `src/model/dirty.rs`, `src/model/column_order.rs`, `src/model/app.rs`; modify `src/lib.rs`.

### Task 4.1: `DirtyMap`

- [ ] **Step 1: Create `src/model/mod.rs`** with `pub mod app; pub mod column_order; pub mod dirty;`
- [ ] **Step 2: Append `pub mod model;`** to `src/lib.rs`.
- [ ] **Step 3: Create `src/model/dirty.rs`** with the impl + tests. Caller passes column names indexed by schema position.

```rust
use crate::db::request::{RowEdit, Value};
use std::collections::HashMap;

#[derive(Debug, Default)]
pub struct DirtyMap {
    edits: HashMap<i64, HashMap<usize, Value>>,
}

impl DirtyMap {
    pub fn new() -> Self { Self::default() }
    pub fn set(&mut self, rowid: i64, col: usize, v: Value) {
        self.edits.entry(rowid).or_default().insert(col, v);
    }
    pub fn clear_cell(&mut self, rowid: i64, col: usize) {
        if let Some(cells) = self.edits.get_mut(&rowid) {
            cells.remove(&col);
            if cells.is_empty() { self.edits.remove(&rowid); }
        }
    }
    pub fn get(&self, rowid: i64, col: usize) -> Option<&Value> {
        self.edits.get(&rowid).and_then(|c| c.get(&col))
    }
    pub fn row_is_dirty(&self, rowid: i64) -> bool { self.edits.contains_key(&rowid) }
    pub fn dirty_count(&self) -> usize { self.edits.len() }
    pub fn clear(&mut self) { self.edits.clear(); }
    /// `columns` indexed by schema position.
    pub fn to_edits(&self, columns: &[String]) -> Vec<RowEdit> {
        let mut out: Vec<RowEdit> = self.edits.iter().map(|(rowid, cells)| {
            let mut set: Vec<(String, Value)> = cells.iter()
                .map(|(idx, v)| (columns[*idx].clone(), v.clone())).collect();
            set.sort_by(|a, b| a.0.cmp(&b.0));   // stable column order for deterministic SQL
            RowEdit { rowid: *rowid, set }
        }).collect();
        out.sort_by_key(|e| e.rowid);
        out
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use Value::*;

    #[test] fn set_and_get() {
        let mut m = DirtyMap::new();
        m.set(1, 0, Integer(5));
        m.set(1, 2, Text("hi".into()));
        m.set(2, 0, Null);
        assert_eq!(m.get(1, 0), Some(&Integer(5)));
        assert_eq!(m.get(1, 2), Some(&Text("hi".into())));
        assert_eq!(m.get(2, 0), Some(&Null));
        assert_eq!(m.get(3, 0), None);
        assert_eq!(m.dirty_count(), 2);
    }
    #[test] fn clear_cell_removes_row_when_empty() {
        let mut m = DirtyMap::new();
        m.set(1, 0, Integer(5));
        m.clear_cell(1, 0);
        assert!(!m.row_is_dirty(1));
        assert_eq!(m.dirty_count(), 0);
    }
    #[test] fn to_edits_emits_stable_order() {
        let mut m = DirtyMap::new();
        m.set(2, 1, Integer(1));
        m.set(1, 0, Integer(2));
        let cols = vec!["a".into(), "b".into()];
        let edits = m.to_edits(&cols);
        assert_eq!(edits[0].rowid, 1);
        assert_eq!(edits[1].rowid, 2);
        assert_eq!(edits[0].set, vec![("a".into(), Integer(2))]);
        assert_eq!(edits[1].set, vec![("b".into(), Integer(1))]);
    }
}
```
- [ ] **Step 4: Stub** `src/model/column_order.rs` and `src/model/app.rs` with `// implemented in following tasks` so the crate still builds.
- [ ] **Step 5: Run tests** — `cargo test model::dirty`. Expect: 3 tests pass.
- [ ] **Step 6: Commit**
```bash
git add src/model/ src/lib.rs
git commit -m "feat: DirtyMap"
```

### Task 4.2: `column_order`

- [ ] **Step 1: Replace `src/model/column_order.rs`** with `swap_left`, `swap_right`, `reconcile` and tests.

```rust
use crate::db::request::ColumnMeta;

/// Swap `order[pos]` with `order[pos-1]`. No-op if pos == 0 or out of range. Returns true on success.
pub fn swap_left(order: &mut [usize], pos: usize) -> bool {
    if pos == 0 || pos >= order.len() { return false; }
    order.swap(pos - 1, pos); true
}

/// Swap `order[pos]` with `order[pos+1]`. No-op if out of range.
pub fn swap_right(order: &mut [usize], pos: usize) -> bool {
    if pos + 1 >= order.len() { return false; }
    order.swap(pos, pos + 1); true
}

/// Given a persisted ordering by column name and the current schema, return a fresh
/// ordering: keep persisted names that still exist (in persisted order), then append
/// any new columns in schema order.
pub fn reconcile(persisted: &[String], schema: &[ColumnMeta]) -> Vec<usize> {
    let mut out: Vec<usize> = Vec::with_capacity(schema.len());
    let mut placed: std::collections::HashSet<usize> = std::collections::HashSet::new();
    for name in persisted {
        if let Some(idx) = schema.iter().position(|c| c.name == *name) {
            if placed.insert(idx) { out.push(idx); }
        }
    }
    for i in 0..schema.len() {
        if placed.insert(i) { out.push(i); }
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::db::request::ColumnKind;
    fn col(name: &str) -> ColumnMeta {
        ColumnMeta { name: name.into(), declared_type: "TEXT".into(),
            kind: ColumnKind::Text, notnull: false, pk_index: 0 }
    }
    #[test] fn swap_left_at_zero_is_noop() {
        let mut o = vec![0, 1, 2];
        assert!(!swap_left(&mut o, 0));
        assert_eq!(o, vec![0, 1, 2]);
    }
    #[test] fn swap_left_swaps() {
        let mut o = vec![0, 1, 2];
        assert!(swap_left(&mut o, 2));
        assert_eq!(o, vec![0, 2, 1]);
    }
    #[test] fn swap_right_at_end_is_noop() {
        let mut o = vec![0, 1, 2];
        assert!(!swap_right(&mut o, 2));
    }
    #[test] fn reconcile_preserves_persisted_then_appends_new() {
        let schema = vec![col("a"), col("b"), col("c"), col("d")];
        let persisted = vec!["c".into(), "a".into(), "x".into()]; // "x" no longer exists
        let order = reconcile(&persisted, &schema);
        assert_eq!(order, vec![2, 0, 1, 3]);  // c, a, then b, d in schema order
    }
}
```
- [ ] **Step 2: Run** — `cargo test model::column_order`. Expect: 4 tests pass.
- [ ] **Step 3: Commit**
```bash
git add src/model/column_order.rs
git commit -m "feat: column reorder + schema reconciliation"
```

### Task 4.3: `App` state

`EditMode::Cell` carries a **ROWID** (not a row index) so the commit cannot retarget after a re-filter or row reorder.

- [ ] **Step 1: Replace `src/model/app.rs`** with the App struct, enums, and helpers.

```rust
use crate::db::request::*;
use crate::model::dirty::DirtyMap;

#[derive(Debug, Clone, PartialEq)]
pub enum Focus {
    TablePicker,
    Selector(usize),          // index into the visible (ordered) selector row
    Grid { row: usize, col: usize },
    Button(ButtonId),
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ButtonId { Save, Clear, Exit }

#[derive(Debug, Clone, PartialEq)]
pub enum Modal {
    None,
    TablePicker { highlighted: usize },
    SavePrompt { next: SavePromptNext },
    Fatal(String),
}

#[derive(Debug, Clone, PartialEq)]
pub enum SavePromptNext { SwitchTable(String), Exit }

#[derive(Debug, Clone, PartialEq)]
pub enum EditMode {
    None,
    /// ROWID, NOT row index — survives re-filter / scroll.
    Cell { rowid: i64, col: usize, buffer: String, error: Option<String> },
    /// `col` is the schema column index (not the display position).
    SelectorValue { col: usize, buffer: String },
}

#[derive(Debug, Clone, Copy, PartialEq)]
pub enum StatusLevel { Info, Warning, Error }

pub struct App {
    pub db_path: std::path::PathBuf,            // canonicalized at startup
    pub tables: Vec<String>,
    pub current_table: Option<String>,
    pub columns: Vec<ColumnMeta>,
    pub order: Vec<usize>,                       // permutation of column indices
    pub selectors: Vec<Selector>,                // indexed by schema column index
    pub rows: Vec<Row>,                          // ALL matching rows (no paging)
    pub render_start: usize,                     // first row visible in grid
    pub render_rows: usize,                      // updated each frame from terminal size
    pub dirty: DirtyMap,
    pub focus: Focus,
    pub modal: Modal,
    pub edit: EditMode,
    pub epoch: u64,                              // bumped on table switch
    pub latest_filter_req: u64,                  // discard stale FilterResult
    pub status_msg: Option<(String, StatusLevel)>,
    pub saving: bool,
}

impl App {
    pub fn new(db_path: std::path::PathBuf) -> Self {
        Self { db_path, tables: vec![], current_table: None, columns: vec![],
            order: vec![], selectors: vec![], rows: vec![],
            render_start: 0, render_rows: 0, dirty: DirtyMap::new(),
            focus: Focus::TablePicker, modal: Modal::None, edit: EditMode::None,
            epoch: 0, latest_filter_req: 0,
            status_msg: None, saving: false }
    }

    pub fn cell_display(&self, row_idx: usize, col_idx: usize) -> Option<CellDisplay<'_>> {
        let row = self.rows.get(row_idx)?;
        if let Some(v) = self.dirty.get(row.rowid, col_idx) {
            return Some(CellDisplay::Dirty(v));
        }
        Some(CellDisplay::Clean(row.values.get(col_idx)?))
    }

    pub fn current_columns_in_order(&self) -> Vec<&ColumnMeta> {
        self.order.iter().filter_map(|i| self.columns.get(*i)).collect()
    }
}

pub enum CellDisplay<'a> { Clean(&'a Value), Dirty(&'a Value) }

#[cfg(test)]
mod tests {
    use super::*;
    use crate::db::request::ColumnKind;
    fn meta(name: &str, k: ColumnKind) -> ColumnMeta {
        ColumnMeta { name: name.into(), declared_type: "".into(),
            kind: k, notnull: false, pk_index: 0 }
    }
    #[test] fn new_app_is_empty() {
        let a = App::new("/tmp/x.db".into());
        assert!(a.rows.is_empty()); assert_eq!(a.dirty.dirty_count(), 0);
    }
    #[test] fn columns_in_order_respects_permutation() {
        let mut a = App::new("/tmp/x.db".into());
        a.columns = vec![meta("a", ColumnKind::Text), meta("b", ColumnKind::Text),
            meta("c", ColumnKind::Text)];
        a.order = vec![2, 0, 1];
        let names: Vec<&str> = a.current_columns_in_order().iter().map(|c| c.name.as_str()).collect();
        assert_eq!(names, vec!["c", "a", "b"]);
    }
    #[test] fn cell_display_returns_dirty_when_present() {
        let mut a = App::new("/tmp/x.db".into());
        a.columns = vec![meta("a", ColumnKind::Text)];
        a.order = vec![0];
        a.rows = vec![Row { rowid: 7, values: vec![Value::Text("orig".into())] }];
        a.dirty.set(7, 0, Value::Text("new".into()));
        match a.cell_display(0, 0).unwrap() {
            CellDisplay::Dirty(Value::Text(s)) => assert_eq!(s, "new"),
            _ => panic!(),
        }
    }
    #[test] fn cell_display_returns_clean_when_not_dirty() {
        let mut a = App::new("/tmp/x.db".into());
        a.columns = vec![meta("a", ColumnKind::Text)];
        a.order = vec![0];
        a.rows = vec![Row { rowid: 9, values: vec![Value::Text("orig".into())] }];
        match a.cell_display(0, 0).unwrap() {
            CellDisplay::Clean(Value::Text(s)) => assert_eq!(s, "orig"),
            _ => panic!(),
        }
    }
    #[test] fn cell_display_out_of_range_is_none() {
        let a = App::new("/tmp/x.db".into());
        assert!(a.cell_display(0, 0).is_none());
    }
}
```

- [ ] **Step 2: Run** — `cargo test model::app`. Expect: 5 tests pass.
- [ ] **Step 3: Commit**
```bash
git add src/model/app.rs
git commit -m "feat: App state struct with ROWID-keyed EditMode"
```

---

## Chunk 5: Persistence with path canonicalization

**Files:** `src/persist/mod.rs`, `src/persist/state.rs`; modify `src/lib.rs`.

### Task 5.1: State + canonicalize

- [ ] **Step 1: Create `src/persist/mod.rs`** with `pub mod state;`. Append `pub mod persist;` to `src/lib.rs`.
- [ ] **Step 2: Create `src/persist/state.rs`** with `canonicalize_path` helper used as the persistence key.

```rust
use serde::{Deserialize, Serialize};
use std::collections::BTreeMap;
use std::path::{Path, PathBuf};

#[derive(Debug, Default, Clone, Serialize, Deserialize, PartialEq)]
pub struct State {
    #[serde(default = "default_version")] pub version: u32,
    pub tables: BTreeMap<String, BTreeMap<String, TableState>>,
}
fn default_version() -> u32 { 1 }

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq)]
pub struct TableState { pub column_order: Vec<String> }

/// Canonicalize and stringify a path for use as a state.json key.
/// Falls back to the original lossy string if canonicalize fails (e.g. file deleted).
pub fn canonicalize_path(p: &Path) -> String {
    std::fs::canonicalize(p)
        .unwrap_or_else(|_| p.to_path_buf())
        .to_string_lossy()
        .to_string()
}

impl State {
    pub fn get_order(&self, key: &str, table: &str) -> Option<&Vec<String>> {
        self.tables.get(key)?.get(table).map(|t| &t.column_order)
    }
    pub fn set_order(&mut self, key: &str, table: &str, order: Vec<String>) {
        self.tables.entry(key.to_string()).or_default()
            .insert(table.to_string(), TableState { column_order: order });
    }
}

pub fn state_file_path() -> Option<PathBuf> {
    let pd = directories::ProjectDirs::from("", "", "sqlite-update")?;
    Some(pd.config_dir().join("state.json"))
}

pub fn load(path: &Path) -> std::io::Result<State> {
    let bytes = match std::fs::read(path) {
        Ok(b) => b,
        Err(e) if e.kind() == std::io::ErrorKind::NotFound => return Ok(State::default()),
        Err(e) => return Err(e),
    };
    match serde_json::from_slice::<State>(&bytes) {
        Ok(s) => Ok(s),
        Err(e) => {
            eprintln!("warning: failed to parse {}: {e}; using defaults", path.display());
            Ok(State::default())
        }
    }
}

pub fn save(path: &Path, state: &State) -> std::io::Result<()> {
    if let Some(parent) = path.parent() { std::fs::create_dir_all(parent)?; }
    let tmp = path.with_extension("json.tmp");
    let bytes = serde_json::to_vec_pretty(state)
        .map_err(|e| std::io::Error::new(std::io::ErrorKind::Other,
            format!("serializing state.json: {e}")))?;
    std::fs::write(&tmp, bytes)?;
    std::fs::rename(&tmp, path)
}

#[cfg(test)]
mod tests {
    use super::*;
    use tempfile::tempdir;

    #[test] fn load_missing_returns_default() {
        let d = tempdir().unwrap();
        assert_eq!(load(&d.path().join("state.json")).unwrap(), State::default());
    }
    #[test] fn save_then_load_roundtrip() {
        let d = tempdir().unwrap();
        let p = d.path().join("state.json");
        let mut s = State::default();
        s.set_order("/abs/foo.db", "users",
            vec!["id".into(), "email".into(), "name".into()]);
        save(&p, &s).unwrap();
        assert_eq!(load(&p).unwrap().get_order("/abs/foo.db", "users"),
            Some(&vec!["id".into(), "email".into(), "name".into()]));
    }
    #[test] fn corrupt_file_yields_default() {
        let d = tempdir().unwrap();
        let p = d.path().join("state.json");
        std::fs::write(&p, b"{not json").unwrap();
        assert_eq!(load(&p).unwrap(), State::default());
    }
    #[test] fn atomic_save_leaves_no_tmp() {
        let d = tempdir().unwrap();
        let p = d.path().join("state.json");
        save(&p, &State::default()).unwrap();
        assert!(!p.with_extension("json.tmp").exists());
    }
    #[cfg(unix)]
    #[test] fn canonicalize_path_collapses_symlinks() {
        // Two different spellings (a file and a symlink to it) must produce the same key.
        // Avoids `std::env::set_current_dir`, which would race other parallel tests.
        let d = tempdir().unwrap();
        let real = d.path().join("real.db");
        std::fs::write(&real, b"x").unwrap();
        let link = d.path().join("link.db");
        std::os::unix::fs::symlink(&real, &link).unwrap();
        assert_eq!(canonicalize_path(&real), canonicalize_path(&link));
    }
}
```

- [ ] **Step 3: Run** — `cargo test persist`. Expect: 5 tests pass on Unix (4 on Windows; `canonicalize_path_collapses_symlinks` is `#[cfg(unix)]`).
- [ ] **Step 4: Commit**
```bash
git add src/persist/ src/lib.rs
git commit -m "feat: state.json load/save with canonicalized path key"
```

---

## Chunk 6: Event handling (actions, keymap, debounce)

**Files:** `src/event/mod.rs`, `src/event/actions.rs`, `src/event/keymap.rs`, `src/event/debounce.rs`; modify `src/lib.rs`.

### Task 6.1: `Action` enum (with `ConfirmModal` and `ResolveSavePrompt`)

- [ ] **Step 1: Create `src/event/actions.rs`**

```rust
use crate::model::app::ButtonId;

#[derive(Debug, Clone, PartialEq)]
pub enum Action {
    Quit,
    FocusNext, FocusPrev,
    MoveLeft, MoveRight, MoveUp, MoveDown,
    SwapColumnLeft, SwapColumnRight,
    OpenTablePicker,
    /// Generic close for any popup (Esc).
    ClosePopup,
    /// Used in TablePicker modal to commit the highlighted entry.
    ConfirmModal,
    SelectTable(String),
    EnterEdit, CommitEdit, CancelEdit, SetEditNull,
    InsertChar(char), Backspace,
    Press(ButtonId),
    /// Used by the SavePrompt modal to resolve the queued action.
    ResolveSavePrompt { save: bool },
    None,
}
```

- [ ] **Step 2: Create `src/event/mod.rs`** — `pub mod actions; pub mod debounce; pub mod keymap;`. Append `pub mod event;` to `src/lib.rs`.

### Task 6.2: Keymap

- [ ] **Step 1: Create `src/event/keymap.rs`** with the dispatch and tests.

```rust
use crate::event::actions::Action;
use crate::model::app::{App, EditMode, Focus, Modal};
use crossterm::event::{KeyCode, KeyEvent, KeyModifiers};

pub fn translate(app: &App, key: KeyEvent) -> Action {
    if !matches!(app.edit, EditMode::None) { return translate_edit_mode(key); }
    if !matches!(app.modal, Modal::None)   { return translate_modal(app, key); }
    translate_normal(app, key)
}

fn translate_edit_mode(key: KeyEvent) -> Action {
    use Action::*;
    match (key.code, key.modifiers) {
        (KeyCode::Esc, _) => CancelEdit,
        (KeyCode::Enter, _) => CommitEdit,
        (KeyCode::Char('n'), KeyModifiers::CONTROL) => SetEditNull,
        (KeyCode::Char(c), m) if !m.contains(KeyModifiers::CONTROL) => InsertChar(c),
        (KeyCode::Backspace, _) => Backspace,
        _ => None,
    }
}

fn translate_modal(app: &App, key: KeyEvent) -> Action {
    use Action::*;
    match &app.modal {
        Modal::SavePrompt { .. } => match (key.code, key.modifiers) {
            (KeyCode::Char('s') | KeyCode::Char('S'), _) => ResolveSavePrompt { save: true },
            (KeyCode::Char('d') | KeyCode::Char('D'), _) => ResolveSavePrompt { save: false },
            (KeyCode::Char('c') | KeyCode::Char('C') | KeyCode::Esc, _) => ClosePopup,
            _ => None,
        },
        Modal::TablePicker { .. } => match (key.code, key.modifiers) {
            (KeyCode::Esc, _) => ClosePopup,
            (KeyCode::Up, _) => MoveUp,
            (KeyCode::Down, _) => MoveDown,
            (KeyCode::Enter, _) => ConfirmModal,
            _ => None,
        },
        Modal::Fatal(_) => Quit,
        Modal::None => None,
    }
}

fn translate_normal(app: &App, key: KeyEvent) -> Action {
    use Action::*;
    match (key.code, key.modifiers) {
        (KeyCode::Char('c'), KeyModifiers::CONTROL)
            | (KeyCode::Char('q'), KeyModifiers::CONTROL) => Quit,
        (KeyCode::Tab, KeyModifiers::NONE) => FocusNext,
        (KeyCode::BackTab, _) => FocusPrev,
        (KeyCode::Left, KeyModifiers::CONTROL)  => SwapColumnLeft,
        (KeyCode::Right, KeyModifiers::CONTROL) => SwapColumnRight,
        (KeyCode::Left, _) => MoveLeft,
        (KeyCode::Right, _) => MoveRight,
        (KeyCode::Up, _) => MoveUp,
        (KeyCode::Down, _) => MoveDown,
        (KeyCode::Enter, _) => match app.focus {
            Focus::TablePicker => OpenTablePicker,
            Focus::Grid { .. } | Focus::Selector(_) => EnterEdit,
            Focus::Button(b) => Press(b),
        },
        _ => None,
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crossterm::event::{KeyEventKind, KeyEventState};
    use crate::model::app::{App, ButtonId, SavePromptNext};

    fn k(code: KeyCode, m: KeyModifiers) -> KeyEvent {
        KeyEvent { code, modifiers: m, kind: KeyEventKind::Press, state: KeyEventState::empty() }
    }
    fn app() -> App { App::new("/tmp/x.db".into()) }

    #[test] fn ctrl_c_quits() {
        assert_eq!(translate(&app(), k(KeyCode::Char('c'), KeyModifiers::CONTROL)), Action::Quit);
    }
    #[test] fn tab_focus_next() {
        assert_eq!(translate(&app(), k(KeyCode::Tab, KeyModifiers::NONE)), Action::FocusNext);
    }
    #[test] fn ctrl_left_swaps_columns() {
        assert_eq!(translate(&app(), k(KeyCode::Left, KeyModifiers::CONTROL)), Action::SwapColumnLeft);
    }
    #[test] fn enter_on_table_picker_opens() {
        assert_eq!(translate(&app(), k(KeyCode::Enter, KeyModifiers::NONE)), Action::OpenTablePicker);
    }
    #[test] fn enter_on_grid_starts_edit() {
        let mut a = app(); a.focus = Focus::Grid { row: 0, col: 0 };
        assert_eq!(translate(&a, k(KeyCode::Enter, KeyModifiers::NONE)), Action::EnterEdit);
    }
    #[test] fn enter_on_button_presses_it() {
        let mut a = app(); a.focus = Focus::Button(ButtonId::Save);
        assert_eq!(translate(&a, k(KeyCode::Enter, KeyModifiers::NONE)), Action::Press(ButtonId::Save));
    }
    #[test] fn ctrl_n_in_edit_sets_null() {
        let mut a = app();
        a.edit = EditMode::Cell { rowid: 1, col: 0, buffer: String::new(), error: None };
        assert_eq!(translate(&a, k(KeyCode::Char('n'), KeyModifiers::CONTROL)), Action::SetEditNull);
    }
    #[test] fn char_in_edit_inserts() {
        let mut a = app();
        a.edit = EditMode::Cell { rowid: 1, col: 0, buffer: String::new(), error: None };
        assert_eq!(translate(&a, k(KeyCode::Char('x'), KeyModifiers::NONE)), Action::InsertChar('x'));
    }
    #[test] fn s_in_save_prompt_resolves_save() {
        let mut a = app();
        a.modal = Modal::SavePrompt { next: SavePromptNext::Exit };
        assert_eq!(translate(&a, k(KeyCode::Char('S'), KeyModifiers::NONE)),
            Action::ResolveSavePrompt { save: true });
    }
    #[test] fn d_in_save_prompt_resolves_discard() {
        let mut a = app();
        a.modal = Modal::SavePrompt { next: SavePromptNext::Exit };
        assert_eq!(translate(&a, k(KeyCode::Char('d'), KeyModifiers::NONE)),
            Action::ResolveSavePrompt { save: false });
    }
    #[test] fn enter_in_table_picker_confirms() {
        let mut a = app();
        a.modal = Modal::TablePicker { highlighted: 0 };
        assert_eq!(translate(&a, k(KeyCode::Enter, KeyModifiers::NONE)), Action::ConfirmModal);
    }
}
```

- [ ] **Step 2: Run** — `cargo test event::keymap`. Expect: 11 tests pass.
- [ ] **Step 3: Commit**
```bash
git add src/event/
git commit -m "feat: action enum + key translation (incl. SavePrompt)"
```

### Task 6.3: `Debouncer`

- [ ] **Step 1: Create `src/event/debounce.rs`** with `Debouncer`, `arm`, `is_armed`, `take_if_due`, `remaining`, constants. **Doc comment for `take_if_due` says "Returns true and disarms when due"** (corrected from the original "Returns Some(elapsed)" mistake).

```rust
use std::time::{Duration, Instant};

pub struct Debouncer { delay: Duration, armed_at: Option<Instant> }
impl Debouncer {
    pub fn new(delay: Duration) -> Self { Self { delay, armed_at: None } }
    pub fn arm(&mut self, now: Instant) { self.armed_at = Some(now); }
    pub fn is_armed(&self) -> bool { self.armed_at.is_some() }
    /// Returns true and disarms if `now - armed_at >= delay`.
    pub fn take_if_due(&mut self, now: Instant) -> bool {
        match self.armed_at {
            Some(t) if now.duration_since(t) >= self.delay => { self.armed_at = None; true }
            _ => false,
        }
    }
    pub fn remaining(&self, now: Instant) -> Option<Duration> {
        let t = self.armed_at?;
        Some(self.delay.checked_sub(now.duration_since(t)).unwrap_or_default())
    }
}
pub const FILTER_DEBOUNCE: Duration = Duration::from_millis(150);
pub const PERSIST_DEBOUNCE: Duration = Duration::from_millis(500);

#[cfg(test)]
mod tests {
    use super::*;
    #[test] fn unarmed_is_not_due() { assert!(!Debouncer::new(Duration::from_millis(100)).take_if_due(Instant::now())); }
    #[test] fn fires_after_delay() {
        let mut d = Debouncer::new(Duration::from_millis(100));
        let t0 = Instant::now(); d.arm(t0);
        assert!(!d.take_if_due(t0 + Duration::from_millis(50)));
        assert!(d.take_if_due(t0 + Duration::from_millis(150)));
        assert!(!d.take_if_due(t0 + Duration::from_millis(300)));
    }
    #[test] fn rearming_resets_clock() {
        let mut d = Debouncer::new(Duration::from_millis(100));
        let t0 = Instant::now(); d.arm(t0); d.arm(t0 + Duration::from_millis(80));
        assert!(!d.take_if_due(t0 + Duration::from_millis(150)));
        assert!(d.take_if_due(t0 + Duration::from_millis(180)));
    }
}
```

- [ ] **Step 2: Run** — `cargo test event::debounce`. Expect: 3 tests pass.
- [ ] **Step 3: Commit**
```bash
git add src/event/debounce.rs
git commit -m "feat: Debouncer"
```

---

## Chunk 7: UI rendering (incl. buttons + header with db_path)

**Files:** `src/ui/{mod,layout,header,selectors,grid,buttons,status,modals}.rs`; modify `src/lib.rs`.

### Task 7.1: Layout and module wiring

- [ ] **Step 1: Create `src/ui/mod.rs`**

```rust
pub mod buttons; pub mod grid; pub mod header;
pub mod layout; pub mod modals; pub mod selectors; pub mod status;

use crate::model::app::App;
use ratatui::Frame;

pub fn render(f: &mut Frame, app: &App) {
    let r = layout::compute(f.area());
    header::render(f, r.header, app);
    selectors::render(f, r.selectors, app);
    grid::render(f, r.grid, app);
    buttons::render(f, r.buttons, app);
    status::render(f, r.status, app);
    modals::render(f, f.area(), app);
}
```

- [ ] **Step 2: Create `src/ui/layout.rs`** — fixed heights for header/selectors/buttons/status; grid flexes.

```rust
use ratatui::layout::{Constraint, Direction, Layout, Rect};

pub struct Layouts {
    pub header: Rect, pub selectors: Rect, pub grid: Rect,
    pub buttons: Rect, pub status: Rect,
}

pub fn compute(area: Rect) -> Layouts {
    let rows = Layout::default().direction(Direction::Vertical)
        .constraints([
            Constraint::Length(3), Constraint::Length(4), Constraint::Min(1),
            Constraint::Length(3), Constraint::Length(1),
        ]).split(area);
    Layouts { header: rows[0], selectors: rows[1], grid: rows[2],
        buttons: rows[3], status: rows[4] }
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test] fn fixed_heights_grid_flexes() {
        let l = compute(Rect::new(0, 0, 80, 24));
        assert_eq!(l.header.height, 3);
        assert_eq!(l.selectors.height, 4);
        assert_eq!(l.buttons.height, 3);
        assert_eq!(l.status.height, 1);
        assert_eq!(l.grid.height, 24 - 3 - 4 - 3 - 1);
    }
    #[test] fn small_terminal_grid_min_one() {
        let l = compute(Rect::new(0, 0, 80, 12));
        assert!(l.grid.height >= 1);
    }
}
```
- [ ] **Step 3: Append `pub mod ui;`** to `src/lib.rs`.
- [ ] **Step 4: Run** — `cargo test ui::layout`. Expect: 2 tests pass.

### Task 7.2: Per-zone renders

- [ ] **Step 1: Create `src/ui/header.rs`** — includes `app.db_path` in the title per spec §10.

```rust
use crate::model::app::App;
use ratatui::{Frame, layout::Rect, widgets::{Block, Borders, Paragraph}};

pub fn render(f: &mut Frame, area: Rect, app: &App) {
    let table = app.current_table.as_deref().unwrap_or("(no table)");
    let title = format!("sqlite-update — {}", app.db_path.display());
    let body = format!("Table: {table}");
    f.render_widget(
        Paragraph::new(body).block(Block::default().borders(Borders::ALL).title(title)),
        area);
}
```

- [ ] **Step 2: Create `src/ui/selectors.rs`**

```rust
use crate::model::app::{App, EditMode, Focus};
use ratatui::{Frame, layout::{Constraint, Direction, Layout, Rect},
    style::{Modifier, Style}, widgets::{Block, Borders, Paragraph}};

pub fn render(f: &mut Frame, area: Rect, app: &App) {
    let cols = app.current_columns_in_order();
    if cols.is_empty() {
        f.render_widget(Block::default().borders(Borders::ALL).title("Selectors"), area);
        return;
    }
    let constraints: Vec<Constraint> = cols.iter().map(|_| Constraint::Min(8)).collect();
    let cells = Layout::default().direction(Direction::Horizontal)
        .constraints(constraints).split(area);
    for (i, c) in cols.iter().enumerate() {
        let col_idx = app.order[i];
        let val = match &app.edit {
            EditMode::SelectorValue { col, buffer } if *col == col_idx => buffer.clone(),
            _ => app.selectors.get(col_idx).and_then(|s| s.value.clone()).unwrap_or_default(),
        };
        let mut block = Block::default().borders(Borders::ALL).title(c.name.clone());
        if matches!(app.focus, Focus::Selector(p) if p == i) {
            block = block.border_style(Style::default().add_modifier(Modifier::BOLD));
        }
        f.render_widget(Paragraph::new(val).block(block), cells[i]);
    }
}
```
- [ ] **Step 3: Create `src/ui/grid.rs`** — same shape as prior plan but reads from `app.rows` (no page cache):

```rust
use crate::db::request::Value;
use crate::model::app::{App, CellDisplay, Focus};
use ratatui::{Frame, layout::Rect, style::{Color, Modifier, Style},
    widgets::{Block, Borders, Cell, Row as TR, Table}};

pub fn render(f: &mut Frame, area: Rect, app: &App) {
    let cols = app.current_columns_in_order();
    let header_cells: Vec<Cell> = std::iter::once(Cell::from("ROWID"))
        .chain(cols.iter().map(|c| Cell::from(c.name.clone()))).collect();
    let header = TR::new(header_cells).style(Style::default().add_modifier(Modifier::BOLD));

    let end = (app.render_start + app.render_rows.saturating_sub(1)).min(app.rows.len());
    let mut rows: Vec<TR> = Vec::new();
    for r in app.render_start..end {
        let rowid = app.rows[r].rowid.to_string();
        let mut cells = vec![Cell::from(rowid)];
        for (display_col, _meta) in cols.iter().enumerate() {
            let col_idx = app.order[display_col];
            let (text, style) = match app.cell_display(r, col_idx) {
                Some(CellDisplay::Clean(v)) => (render_value(v), value_style(v)),
                Some(CellDisplay::Dirty(v)) => (render_value(v),
                    Style::default().fg(Color::Yellow).add_modifier(Modifier::BOLD)),
                None => (String::new(), Style::default()),
            };
            let mut cell = Cell::from(text).style(style);
            if matches!(app.focus, Focus::Grid { row, col }
                if row == r && col == display_col)
            {
                cell = cell.style(style.add_modifier(Modifier::REVERSED));
            }
            cells.push(cell);
        }
        rows.push(TR::new(cells));
    }
    let widths: Vec<ratatui::layout::Constraint> = std::iter::once(
            ratatui::layout::Constraint::Length(7))
        .chain(cols.iter().map(|_| ratatui::layout::Constraint::Min(8))).collect();
    f.render_widget(Table::new(rows, widths).header(header)
        .block(Block::default().borders(Borders::ALL)), area);
}

fn render_value(v: &Value) -> String {
    match v {
        Value::Null => "NULL".into(),
        Value::Integer(i) => i.to_string(),
        Value::Real(f) => f.to_string(),
        Value::Text(s) => s.clone(),
        Value::Blob(n) => format!("<BLOB {n} bytes>"),
    }
}
fn value_style(v: &Value) -> Style {
    if matches!(v, Value::Null) {
        Style::default().fg(Color::DarkGray).add_modifier(Modifier::DIM)
    } else { Style::default() }
}
```

- [ ] **Step 4: Create `src/ui/buttons.rs`**

```rust
use crate::model::app::{App, ButtonId, Focus};
use ratatui::{Frame, layout::{Constraint, Direction, Layout, Rect},
    style::{Modifier, Style}, widgets::{Block, Borders, Paragraph}};

pub fn render(f: &mut Frame, area: Rect, app: &App) {
    let cells = Layout::default().direction(Direction::Horizontal)
        .constraints([Constraint::Length(10), Constraint::Length(11),
                      Constraint::Length(10), Constraint::Min(0)])
        .split(area);
    for (idx, (label, id)) in [(" Save ", ButtonId::Save), (" Clear ", ButtonId::Clear),
                               (" Exit ", ButtonId::Exit)].iter().enumerate() {
        let mut block = Block::default().borders(Borders::ALL);
        if matches!(app.focus, Focus::Button(b) if b == *id) {
            block = block.border_style(Style::default().add_modifier(Modifier::REVERSED));
        }
        f.render_widget(Paragraph::new(*label).block(block), cells[idx]);
    }
}
```

- [ ] **Step 5: Create `src/ui/status.rs`** — format matches spec §10.

```rust
use crate::model::app::{App, StatusLevel};
use ratatui::{Frame, layout::Rect, style::{Color, Style}, widgets::Paragraph};

pub fn render(f: &mut Frame, area: Rect, app: &App) {
    let total = app.rows.len();
    let in_view = if total == 0 { 0 }
        else { (app.render_rows.saturating_sub(1)).min(total - app.render_start) };
    let dirty = app.dirty.dirty_count();
    let saving = if app.saving { " │ Saving…" } else { "" };
    let base = format!("{in_view} of {total} matches │ {dirty} dirty{saving}");
    let text = match &app.status_msg {
        Some((msg, _)) => format!("{base} │ {msg}"),
        None => base,
    };
    let style = match app.status_msg {
        Some((_, StatusLevel::Error)) => Style::default().fg(Color::Red),
        Some((_, StatusLevel::Warning)) => Style::default().fg(Color::Yellow),
        _ => Style::default(),
    };
    f.render_widget(Paragraph::new(text).style(style), area);
}
```

- [ ] **Step 6: Create `src/ui/modals.rs`** — TablePicker, SavePrompt, Fatal. `ui::mod::render` calls this last so popups overlay.

```rust
use crate::model::app::{App, Modal};
use ratatui::{Frame, layout::{Constraint, Direction, Layout, Rect},
    style::{Modifier, Style}, widgets::{Block, Borders, Clear, List, ListItem, Paragraph}};

pub fn render(f: &mut Frame, area: Rect, app: &App) {
    match &app.modal {
        Modal::None => {}
        Modal::TablePicker { highlighted } => render_table_picker(f, area, app, *highlighted),
        Modal::SavePrompt { .. } => render_save_prompt(f, area),
        Modal::Fatal(msg) => render_fatal(f, area, msg),
    }
}

fn centered(area: Rect, w: u16, h: u16) -> Rect {
    let v = Layout::default().direction(Direction::Vertical)
        .constraints([Constraint::Min(0), Constraint::Length(h), Constraint::Min(0)])
        .split(area);
    Layout::default().direction(Direction::Horizontal)
        .constraints([Constraint::Min(0), Constraint::Length(w), Constraint::Min(0)])
        .split(v[1])[1]
}

fn render_table_picker(f: &mut Frame, area: Rect, app: &App, highlighted: usize) {
    let rect = centered(area, 40, (app.tables.len() as u16 + 2).min(20));
    let items: Vec<ListItem> = app.tables.iter().enumerate().map(|(i, t)| {
        let mut item = ListItem::new(t.clone());
        if i == highlighted { item = item.style(Style::default().add_modifier(Modifier::REVERSED)); }
        item
    }).collect();
    f.render_widget(Clear, rect);
    f.render_widget(List::new(items)
        .block(Block::default().borders(Borders::ALL).title("Select table")), rect);
}

fn render_save_prompt(f: &mut Frame, area: Rect) {
    let rect = centered(area, 50, 5);
    f.render_widget(Clear, rect);
    f.render_widget(Paragraph::new("You have unsaved changes. [S]ave  [D]iscard  [C]ancel")
        .block(Block::default().borders(Borders::ALL).title("Unsaved changes")), rect);
}

fn render_fatal(f: &mut Frame, area: Rect, msg: &str) {
    let rect = centered(area, 60, 7);
    f.render_widget(Clear, rect);
    f.render_widget(Paragraph::new(format!("{msg}\n\nPress any key to exit"))
        .style(Style::default().add_modifier(Modifier::BOLD))
        .block(Block::default().borders(Borders::ALL).title("Fatal error")), rect);
}
```
- [ ] **Step 7: Verify build** — `cargo check`. Expect: clean.
- [ ] **Step 8: Commit**
```bash
git add src/ui/
git commit -m "feat: ui zones (header w/ db_path, selectors, grid, buttons, status, modals)"
```

### Task 7.3: Snapshot tests

- [ ] **Step 1: Append to `src/ui/mod.rs`** — three snapshot tests: empty app, populated app, app with dirty cell + status format.

```rust
#[cfg(test)]
mod tests {
    use super::*;
    use ratatui::{backend::TestBackend, Terminal};
    use crate::db::request::*;
    use crate::model::app::App;

    fn render_to_string(app: &App, w: u16, h: u16) -> String {
        let mut t = Terminal::new(TestBackend::new(w, h)).unwrap();
        t.draw(|f| render(f, app)).unwrap();
        let buf = t.backend().buffer().clone();
        let mut s = String::new();
        for y in 0..buf.area.height {
            for x in 0..buf.area.width {
                s.push_str(buf.cell((x, y)).unwrap().symbol());
            }
            s.push('\n');
        }
        s
    }

    fn populated() -> App {
        let mut a = App::new("/tmp/x.db".into());
        a.tables = vec!["users".into()];
        a.current_table = Some("users".into());
        a.columns = vec![
            ColumnMeta { name: "id".into(), declared_type: "INTEGER".into(),
                kind: ColumnKind::Integer, notnull: true, pk_index: 1 },
            ColumnMeta { name: "name".into(), declared_type: "TEXT".into(),
                kind: ColumnKind::Text, notnull: false, pk_index: 0 },
        ];
        a.order = vec![0, 1];
        a.selectors = vec![
            Selector { column: "id".into(), kind: ColumnKind::Integer, value: None },
            Selector { column: "name".into(), kind: ColumnKind::Text, value: None },
        ];
        a.rows = vec![
            Row { rowid: 1, values: vec![Value::Integer(1), Value::Text("Alice".into())] },
            Row { rowid: 2, values: vec![Value::Integer(2), Value::Null] },
        ];
        a.render_rows = 5;
        a
    }

    #[test] fn empty_app_renders_placeholder() {
        let out = render_to_string(&App::new("/tmp/x.db".into()), 60, 20);
        assert!(out.contains("(no table)"), "{out}");
        assert!(out.contains("0 of 0 matches"));
        assert!(out.contains("0 dirty"));
    }
    #[test] fn populated_app_shows_rows_and_null() {
        let out = render_to_string(&populated(), 60, 20);
        assert!(out.contains("Table: users"));
        assert!(out.contains("Alice"));
        assert!(out.contains("NULL"));
        assert!(out.contains("of 2 matches"));
    }
    #[test] fn dirty_count_shows_in_status() {
        let mut a = populated();
        a.dirty.set(1, 1, Value::Text("Alicia".into()));
        let out = render_to_string(&a, 60, 20);
        assert!(out.contains("1 dirty"));
        assert!(out.contains("Alicia"));   // dirty value rendered
    }
}
```

- [ ] **Step 2: Run** — `cargo test ui`. Expect: 5 tests (2 layout + 3 snapshot).
- [ ] **Step 3: Commit**
```bash
git add src/ui/mod.rs
git commit -m "test: ui snapshot tests"
```

---

## Chunk 8: `app_loop/` split + `main.rs` wiring + e2e

`app_loop/` is split into focused submodules so no single file holds multiple responsibilities. `apply_db_response` lives here too (not in `main.rs`) so it's unit-testable.

### Task 8.1: `app_loop` skeleton + `SideEffect` enum + dispatch

- [ ] **Step 1: Create `src/app_loop/mod.rs`**

```rust
pub mod focus; pub mod edit; pub mod buttons; pub mod table_switch; pub mod response;

use crate::db::request::*;
use crate::event::actions::Action;
use crate::model::app::{App, ButtonId, Modal, SavePromptNext};

#[derive(Debug, PartialEq)]
pub enum SideEffect {
    DbRequest(DbRequest),
    ArmFilterDebounce,
    ArmPersistDebounce,
    Quit,
}

pub fn apply_action(app: &mut App, action: Action, gen: &ReqIdGen) -> Vec<SideEffect> {
    use Action::*;
    let mut fx = Vec::new();
    match action {
        None => {}
        Quit => {
            if app.dirty.dirty_count() > 0 {
                app.modal = Modal::SavePrompt { next: SavePromptNext::Exit };
            } else { fx.push(SideEffect::Quit); }
        }
        FocusNext => app.focus = focus::next(&app.focus, app.order.len()),
        FocusPrev => app.focus = focus::prev(&app.focus, app.order.len()),
        MoveLeft  => focus::move_in_focus(app, -1, 0),
        MoveRight => focus::move_in_focus(app,  1, 0),
        MoveUp    => focus::move_in_focus(app, 0, -1),
        MoveDown  => focus::move_in_focus(app, 0,  1),
        SwapColumnLeft  => focus::swap_column(app, -1, &mut fx),
        SwapColumnRight => focus::swap_column(app,  1, &mut fx),
        OpenTablePicker => {
            let h = app.tables.iter().position(|t| Some(t) == app.current_table.as_ref()).unwrap_or(0);
            app.modal = Modal::TablePicker { highlighted: h };
        }
        ClosePopup => { app.modal = Modal::None; }
        ConfirmModal => match app.modal.clone() {
            Modal::TablePicker { highlighted } => {
                let t = app.tables.get(highlighted).cloned();
                app.modal = Modal::None;
                if let Some(t) = t { table_switch::request_switch(app, t, gen, &mut fx); }
            }
            _ => {}
        },
        SelectTable(t) => table_switch::request_switch(app, t, gen, &mut fx),
        EnterEdit => edit::start(app),
        CancelEdit => { app.edit = crate::model::app::EditMode::None; }
        CommitEdit => edit::commit(app, &mut fx),
        SetEditNull => edit::set_null(app),
        InsertChar(c) => edit::insert(app, c),
        Backspace => edit::backspace(app),
        Press(b) => buttons::press(app, b, gen, &mut fx),
        ResolveSavePrompt { save } => resolve_save_prompt(app, save, gen, &mut fx),
    }
    fx
}

fn resolve_save_prompt(app: &mut App, save: bool, gen: &ReqIdGen, fx: &mut Vec<SideEffect>) {
    let next = match app.modal.clone() {
        Modal::SavePrompt { next } => next,
        _ => return,
    };
    if save {
        // Fire Save; the response handler will then perform `next`.
        buttons::press(app, ButtonId::Save, gen, fx);
        app.modal = Modal::SavePrompt { next };   // keep modal until SaveResult arrives
    } else {
        // Discard dirty and perform next immediately.
        app.dirty.clear();
        app.modal = Modal::None;
        match next {
            SavePromptNext::SwitchTable(t) => table_switch::request_switch(app, t, gen, fx),
            SavePromptNext::Exit => fx.push(SideEffect::Quit),
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::model::app::App;
    use crate::db::request::*;

    fn setup() -> App {
        let mut a = App::new("/tmp/x.db".into());
        a.tables = vec!["users".into(), "zz_notes".into()];
        a.current_table = Some("users".into());
        a.columns = vec![
            ColumnMeta { name: "id".into(), declared_type: "INTEGER".into(),
                kind: ColumnKind::Integer, notnull: true, pk_index: 1 },
            ColumnMeta { name: "name".into(), declared_type: "TEXT".into(),
                kind: ColumnKind::Text, notnull: false, pk_index: 0 },
        ];
        a.order = vec![0, 1];
        a.selectors = vec![
            Selector { column: "id".into(),   kind: ColumnKind::Integer, value: None },
            Selector { column: "name".into(), kind: ColumnKind::Text,    value: None },
        ];
        a.rows = vec![
            Row { rowid: 1, values: vec![Value::Integer(1), Value::Text("Alice".into())] },
            Row { rowid: 2, values: vec![Value::Integer(2), Value::Text("Bob".into())] },
        ];
        a.render_rows = 5;
        a
    }

    #[test] fn quit_with_dirty_opens_save_prompt() {
        let g = ReqIdGen::new();
        let mut a = setup();
        a.dirty.set(1, 1, Value::Text("X".into()));
        let fx = apply_action(&mut a, Action::Quit, &g);
        assert!(matches!(a.modal, Modal::SavePrompt { next: SavePromptNext::Exit }));
        assert!(!fx.contains(&SideEffect::Quit));
    }

    #[test] fn save_prompt_discard_then_exit_emits_quit() {
        let g = ReqIdGen::new();
        let mut a = setup();
        a.dirty.set(1, 1, Value::Text("X".into()));
        apply_action(&mut a, Action::Quit, &g);
        let fx = apply_action(&mut a, Action::ResolveSavePrompt { save: false }, &g);
        assert_eq!(a.dirty.dirty_count(), 0);
        assert_eq!(a.modal, Modal::None);
        assert!(fx.contains(&SideEffect::Quit));
    }

    #[test] fn save_prompt_discard_then_switch_table_does_switch() {
        let g = ReqIdGen::new();
        let mut a = setup();
        a.dirty.set(1, 1, Value::Text("X".into()));
        apply_action(&mut a, Action::SelectTable("zz_notes".into()), &g);
        assert!(matches!(a.modal, Modal::SavePrompt { .. }));
        let fx = apply_action(&mut a, Action::ResolveSavePrompt { save: false }, &g);
        assert_eq!(a.current_table.as_deref(), Some("zz_notes"));
        assert_eq!(a.dirty.dirty_count(), 0);
        // request_switch dispatches a LoadSchema.
        assert!(fx.iter().any(|f| matches!(f,
            SideEffect::DbRequest(DbRequest::LoadSchema { .. }))));
    }
}
```

- [ ] **Step 2: Append `pub mod app_loop;`** to `src/lib.rs`.

### Task 8.2: `focus.rs`

- [ ] **Step 1: Create `src/app_loop/focus.rs`** — focus_next/prev, move_in_focus, swap_column, clamp_render_window (extracted from inline `move_in_focus`). Include unit tests for the clamp.

```rust
use crate::app_loop::SideEffect;
use crate::model::app::{App, ButtonId, Focus};
use crate::model::column_order;

pub fn next(focus: &Focus, n_cols: usize) -> Focus {
    let f = match focus {
        Focus::TablePicker => Focus::Selector(0),
        Focus::Selector(_) => Focus::Grid { row: 0, col: 0 },
        Focus::Grid { .. } => Focus::Button(ButtonId::Save),
        Focus::Button(ButtonId::Save)  => Focus::Button(ButtonId::Clear),
        Focus::Button(ButtonId::Clear) => Focus::Button(ButtonId::Exit),
        Focus::Button(ButtonId::Exit)  => Focus::TablePicker,
    };
    normalize(f, n_cols)
}
pub fn prev(focus: &Focus, n_cols: usize) -> Focus {
    let f = match focus {
        Focus::TablePicker             => Focus::Button(ButtonId::Exit),
        Focus::Selector(_)             => Focus::TablePicker,
        Focus::Grid { .. }             => Focus::Selector(0),
        Focus::Button(ButtonId::Save)  => Focus::Grid { row: 0, col: 0 },
        Focus::Button(ButtonId::Clear) => Focus::Button(ButtonId::Save),
        Focus::Button(ButtonId::Exit)  => Focus::Button(ButtonId::Clear),
    };
    normalize(f, n_cols)
}
fn normalize(f: Focus, n_cols: usize) -> Focus {
    match f {
        Focus::Selector(_) if n_cols == 0 => Focus::TablePicker,
        Focus::Selector(p) if p >= n_cols => Focus::Selector(n_cols.saturating_sub(1)),
        Focus::Grid { col, row } if n_cols == 0 => Focus::Grid { row, col: 0 },
        other => other,
    }
}

pub fn move_in_focus(app: &mut App, dx: i32, dy: i32) {
    match app.focus {
        Focus::Selector(p) => {
            let n = app.order.len();
            if n == 0 { return; }
            let new = (p as i32 + dx).clamp(0, n as i32 - 1) as usize;
            app.focus = Focus::Selector(new);
        }
        Focus::Grid { row, col } => {
            let n_cols = app.order.len();
            let n_rows = app.rows.len();
            if n_cols == 0 || n_rows == 0 { return; }
            let new_col = (col as i32 + dx).clamp(0, n_cols as i32 - 1) as usize;
            let new_row = (row as i32 + dy).clamp(0, n_rows as i32 - 1) as usize;
            app.focus = Focus::Grid { row: new_row, col: new_col };
            app.render_start = clamp_render_window(app.render_start, app.render_rows, new_row);
        }
        _ => {}
    }
}

/// Returns a new `render_start` such that `target_row` is visible.
pub fn clamp_render_window(start: usize, rows: usize, target: usize) -> usize {
    if rows == 0 { return start; }
    if target < start { return target; }
    if target >= start + rows { return target + 1 - rows; }
    start
}

pub fn swap_column(app: &mut App, dir: i32, fx: &mut Vec<SideEffect>) {
    let Focus::Selector(p) = app.focus else { return; };
    let moved = if dir < 0 { column_order::swap_left(&mut app.order, p) }
                else        { column_order::swap_right(&mut app.order, p) };
    if moved {
        app.focus = Focus::Selector(if dir < 0 { p - 1 } else { p + 1 });
        fx.push(SideEffect::ArmPersistDebounce);
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test] fn clamp_does_nothing_when_visible() {
        assert_eq!(clamp_render_window(10, 5, 12), 10);
    }
    #[test] fn clamp_scrolls_up_when_target_above() {
        assert_eq!(clamp_render_window(10, 5, 3), 3);
    }
    #[test] fn clamp_scrolls_down_when_target_below() {
        assert_eq!(clamp_render_window(10, 5, 20), 16);  // start = 20 + 1 - 5
    }
    #[test] fn clamp_zero_rows_is_noop() {
        assert_eq!(clamp_render_window(7, 0, 20), 7);
    }
}
```

### Task 8.3: `edit.rs`

- [ ] **Step 1: Create `src/app_loop/edit.rs`** — `start`, `commit`, `set_null`, `insert`, `backspace`, `parse_for_kind`. **`EditMode::Cell` uses `rowid`** — no `app.pages` lookup.

```rust
use crate::app_loop::SideEffect;
use crate::db::query::validate_iso8601;
use crate::db::request::*;
use crate::model::app::{App, EditMode, Focus, StatusLevel};

pub fn start(app: &mut App) {
    match app.focus {
        Focus::Grid { row, col } => {
            let col_idx = app.order[col];
            if !app.columns[col_idx].kind.is_editable() { return; }
            let row_data = match app.rows.get(row) { Some(r) => r, None => return };
            let rowid = row_data.rowid;
            // Prefer the dirty value if present (continues an in-flight edit).
            let buf = match app.dirty.get(rowid, col_idx) {
                Some(v) => render_for_edit(v),
                None => row_data.values.get(col_idx).map(render_for_edit).unwrap_or_default(),
            };
            app.edit = EditMode::Cell { rowid, col: col_idx, buffer: buf, error: None };
        }
        Focus::Selector(p) => {
            let col_idx = app.order[p];
            let buf = app.selectors[col_idx].value.clone().unwrap_or_default();
            app.edit = EditMode::SelectorValue { col: col_idx, buffer: buf };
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
        EditMode::Cell { rowid, col, buffer, .. } => {
            let kind = app.columns[col].kind;
            match parse_for_kind(kind, &buffer) {
                Ok(v) => { app.dirty.set(rowid, col, v); }
                Err(e) => {
                    app.edit = EditMode::Cell { rowid, col, buffer, error: Some(e) };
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
            app.selectors[col].value =
                if buffer.trim().is_empty() { None } else { Some(buffer) };
            fx.push(SideEffect::ArmFilterDebounce);
        }
        EditMode::None => {}
    }
}

fn parse_for_kind(kind: ColumnKind, buf: &str) -> Result<Value, String> {
    match kind {
        ColumnKind::Text | ColumnKind::Unknown => Ok(Value::Text(buf.to_string())),
        ColumnKind::Integer => buf.trim().parse::<i64>().map(Value::Integer)
            .map_err(|e| format!("not an integer: {e}")),
        ColumnKind::Date => {
            if validate_iso8601(buf.trim()) { Ok(Value::Text(buf.trim().to_string())) }
            else { Err("not a valid ISO8601 date".into()) }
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
        EditMode::Cell { buffer, error, .. } => { buffer.push(c); *error = None; }
        EditMode::SelectorValue { buffer, .. } => { buffer.push(c); }
        EditMode::None => {}
    }
}

pub fn backspace(app: &mut App) {
    match &mut app.edit {
        EditMode::Cell { buffer, error, .. } => { buffer.pop(); *error = None; }
        EditMode::SelectorValue { buffer, .. } => { buffer.pop(); }
        EditMode::None => {}
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn app_with_one_row() -> App {
        let mut a = App::new("/tmp/x.db".into());
        a.columns = vec![
            ColumnMeta { name: "name".into(), declared_type: "TEXT".into(),
                kind: ColumnKind::Text, notnull: false, pk_index: 0 },
        ];
        a.order = vec![0];
        a.selectors = vec![
            Selector { column: "name".into(), kind: ColumnKind::Text, value: None },
        ];
        a.rows = vec![Row { rowid: 99, values: vec![Value::Text("orig".into())] }];
        a.focus = Focus::Grid { row: 0, col: 0 };
        a
    }

    #[test] fn edit_rowid_survives_row_removal() {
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

    #[test] fn integer_parse_error_keeps_edit_mode() {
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
```

### Task 8.4: `buttons.rs` and `table_switch.rs`

- [ ] **Step 1: Create `src/app_loop/buttons.rs`**

```rust
use crate::app_loop::SideEffect;
use crate::db::request::*;
use crate::model::app::{App, ButtonId, Modal, SavePromptNext};

pub fn press(app: &mut App, b: ButtonId, gen: &ReqIdGen, fx: &mut Vec<SideEffect>) {
    match b {
        ButtonId::Save => {
            if app.dirty.dirty_count() == 0 { return; }
            let table = match &app.current_table { Some(t) => t.clone(), None => return };
            let col_names: Vec<String> = app.columns.iter().map(|c| c.name.clone()).collect();
            let edits = app.dirty.to_edits(&col_names);
            app.saving = true;
            fx.push(SideEffect::DbRequest(DbRequest::Save {
                req_id: gen.next(), table, edits,
            }));
        }
        ButtonId::Clear => app.dirty.clear(),
        ButtonId::Exit => {
            if app.dirty.dirty_count() > 0 {
                app.modal = Modal::SavePrompt { next: SavePromptNext::Exit };
            } else { fx.push(SideEffect::Quit); }
        }
    }
}
```

- [ ] **Step 2: Create `src/app_loop/table_switch.rs`**

```rust
use crate::app_loop::SideEffect;
use crate::db::request::*;
use crate::model::app::{App, EditMode, Focus, Modal, SavePromptNext};

pub fn request_switch(app: &mut App, table: String, gen: &ReqIdGen, fx: &mut Vec<SideEffect>) {
    if Some(&table) == app.current_table.as_ref() { return; }
    if app.dirty.dirty_count() > 0 {
        app.modal = Modal::SavePrompt { next: SavePromptNext::SwitchTable(table) };
        return;
    }
    do_switch(app, table, gen, fx);
}

pub fn do_switch(app: &mut App, table: String, gen: &ReqIdGen, fx: &mut Vec<SideEffect>) {
    app.current_table = Some(table.clone());
    app.columns.clear(); app.order.clear(); app.selectors.clear();
    app.rows.clear(); app.render_start = 0;
    app.dirty.clear();
    app.edit = EditMode::None;
    app.modal = Modal::None;
    app.focus = Focus::Selector(0);
    app.epoch += 1;
    fx.push(SideEffect::DbRequest(DbRequest::LoadSchema { req_id: gen.next(), table }));
}
```

### Task 8.5: `response.rs` — `apply_db_response` (the testable seam)

- [ ] **Step 1: Create `src/app_loop/response.rs`** — applies persisted column order on schema load. Returns side effects, not raw channel sends, so it's unit-testable.

```rust
use crate::app_loop::SideEffect;
use crate::db::request::*;
use crate::model::app::{App, StatusLevel};
use crate::model::column_order;
use crate::persist::state::State;

pub fn apply_db_response(app: &mut App, state: &State, state_key: &str,
    resp: DbResponse, gen: &ReqIdGen) -> Vec<SideEffect>
{
    let mut fx = Vec::new();
    match resp {
        DbResponse::Tables { tables, .. } => {
            app.tables = tables;
            if app.current_table.is_none() {
                if let Some(t) = app.tables.first().cloned() {
                    app.current_table = Some(t.clone());
                    fx.push(SideEffect::DbRequest(DbRequest::LoadSchema {
                        req_id: gen.next(), table: t,
                    }));
                }
            }
        }
        DbResponse::Schema { table, columns, .. } => {
            if Some(&table) != app.current_table.as_ref() { return fx; }
            let n = columns.len();
            app.columns = columns;
            // Apply persisted column order (with reconciliation) if available.
            app.order = match state.get_order(state_key, &table) {
                Some(persisted) => column_order::reconcile(persisted, &app.columns),
                None => (0..n).collect(),
            };
            app.selectors = app.columns.iter().map(|c| Selector {
                column: c.name.clone(), kind: c.kind, value: None,
            }).collect();
            let col_names: Vec<String> = app.columns.iter().map(|c| c.name.clone()).collect();
            let req_id = gen.next();
            app.latest_filter_req = req_id;
            fx.push(SideEffect::DbRequest(DbRequest::FilterQuery {
                req_id, epoch: app.epoch,
                table: table.clone(), columns: col_names,
                selectors: app.selectors.clone(),
            }));
        }
        DbResponse::FilterResult { req_id, epoch, rows } => {
            if epoch != app.epoch || req_id < app.latest_filter_req { return fx; }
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
                            crate::model::app::SavePromptNext::SwitchTable(t) =>
                                crate::app_loop::table_switch::do_switch(app, t, gen, &mut fx),
                            crate::model::app::SavePromptNext::Exit =>
                                fx.push(SideEffect::Quit),
                        }
                    }
                }
                Err(msg) => app.status_msg = Some((msg, StatusLevel::Error)),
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

    #[test] fn schema_applies_persisted_order() {
        let mut a = App::new("/tmp/x.db".into());
        a.current_table = Some("users".into());
        let gen = ReqIdGen::new();
        let mut state = State::default();
        state.set_order("/tmp/x.db", "users",
            vec!["email".into(), "id".into(), "name".into()]);
        let columns = vec![
            ColumnMeta { name: "id".into(), declared_type: "INTEGER".into(),
                kind: ColumnKind::Integer, notnull: true, pk_index: 1 },
            ColumnMeta { name: "name".into(), declared_type: "TEXT".into(),
                kind: ColumnKind::Text, notnull: false, pk_index: 0 },
            ColumnMeta { name: "email".into(), declared_type: "TEXT".into(),
                kind: ColumnKind::Text, notnull: false, pk_index: 0 },
        ];
        let _ = apply_db_response(&mut a, &state, "/tmp/x.db",
            DbResponse::Schema { req_id: 1, table: "users".into(), columns }, &gen);
        // Persisted order had email, id, name — schema has id, name, email -> indices [2, 0, 1]
        assert_eq!(a.order, vec![2, 0, 1]);
    }

    #[test] fn stale_filter_result_is_dropped() {
        let mut a = App::new("/tmp/x.db".into());
        a.current_table = Some("users".into());
        a.latest_filter_req = 5;
        let gen = ReqIdGen::new();
        let _ = apply_db_response(&mut a, &State::default(), "",
            DbResponse::FilterResult { req_id: 3, epoch: 0,
                rows: vec![Row { rowid: 1, values: vec![] }] }, &gen);
        assert!(a.rows.is_empty(), "stale result must be ignored");
    }

    #[test] fn save_ok_with_save_prompt_auto_resolves_switch() {
        let mut a = App::new("/tmp/x.db".into());
        a.tables = vec!["users".into(), "zz_notes".into()];
        a.current_table = Some("users".into());
        a.columns = vec![
            ColumnMeta { name: "id".into(), declared_type: "INTEGER".into(),
                kind: ColumnKind::Integer, notnull: true, pk_index: 1 },
        ];
        a.order = vec![0];
        a.saving = true;
        a.modal = crate::model::app::Modal::SavePrompt {
            next: crate::model::app::SavePromptNext::SwitchTable("zz_notes".into()),
        };
        let gen = ReqIdGen::new();
        let fx = apply_db_response(&mut a, &State::default(), "",
            DbResponse::SaveResult { req_id: 0, result: Ok(()) }, &gen);
        assert!(!a.saving);
        assert_eq!(a.current_table.as_deref(), Some("zz_notes"));
        assert_eq!(a.modal, crate::model::app::Modal::None);
        assert!(fx.iter().any(|f| matches!(f,
            SideEffect::DbRequest(DbRequest::LoadSchema { .. }))));
    }

    #[test] fn save_error_preserves_dirty_and_modal() {
        let mut a = App::new("/tmp/x.db".into());
        a.saving = true;
        a.dirty.set(1, 0, Value::Text("X".into()));
        a.modal = crate::model::app::Modal::SavePrompt {
            next: crate::model::app::SavePromptNext::Exit,
        };
        let gen = ReqIdGen::new();
        let fx = apply_db_response(&mut a, &State::default(), "",
            DbResponse::SaveResult { req_id: 0, result: Err("constraint failed".into()) },
            &gen);
        assert!(!a.saving);
        assert_eq!(a.dirty.dirty_count(), 1);
        assert!(matches!(a.modal, crate::model::app::Modal::SavePrompt { .. }));
        assert!(fx.is_empty());
    }
}
```

- [ ] **Step 2: Run all app_loop tests** — `cargo test app_loop`. Expect: 13 tests pass (3 dispatch + 4 focus + 2 edit + 4 response).
- [ ] **Step 3: Commit**
```bash
git add src/app_loop/ src/lib.rs
git commit -m "feat: app_loop split into focus/edit/buttons/table_switch/response"
```

### Task 8.6: `main.rs` event loop

- [ ] **Step 1: Replace `src/main.rs`** body with the full event loop. **The loop dispatches all `DbResponse`s through `app_loop::response::apply_db_response`** so production logic equals tested logic.

```rust
use clap::Parser;
use crossterm::event::{self, Event};
use crossterm::execute;
use crossterm::terminal::{disable_raw_mode, enable_raw_mode,
    EnterAlternateScreen, LeaveAlternateScreen};
use ratatui::backend::CrosstermBackend;
use ratatui::Terminal;
use rusqlite::Connection;
use sqlite_update::{app_loop, db, event::{debounce, keymap}, persist, ui};
use sqlite_update::model::app::App;
use std::io;
use std::path::PathBuf;
use std::time::{Duration, Instant};

#[derive(Parser, Debug)]
#[command(name = "sqlite-update", version)]
pub struct Cli { pub db_path: PathBuf }

fn main() -> std::process::ExitCode {
    let cli = Cli::parse();
    if !cli.db_path.exists() {
        eprintln!("error: database file not found: {}", cli.db_path.display());
        return std::process::ExitCode::from(1);
    }
    if let Err(e) = run(cli.db_path) {
        eprintln!("error: {e}");
        return std::process::ExitCode::from(1);
    }
    std::process::ExitCode::SUCCESS
}

fn run(db_path: PathBuf) -> io::Result<()> {
    let conn = Connection::open(&db_path)
        .map_err(|e| io::Error::new(io::ErrorKind::Other, e.to_string()))?;
    let canon_path = std::fs::canonicalize(&db_path).unwrap_or_else(|_| db_path.clone());
    let state_key = persist::state::canonicalize_path(&db_path);
    let state_path = persist::state::state_file_path();
    let mut state = state_path.as_deref().map(persist::state::load)
        .transpose()?.unwrap_or_default();

    let handles = db::worker::spawn(conn);

    enable_raw_mode()?;
    let mut stdout = io::stdout();
    execute!(stdout, EnterAlternateScreen)?;
    let mut terminal = Terminal::new(CrosstermBackend::new(stdout))?;

    let mut app = App::new(canon_path);
    let gen = db::request::ReqIdGen::new();
    handles.tx_req.send(db::request::DbRequest::ListTables { req_id: gen.next() }).ok();

    let mut filter_debounce = debounce::Debouncer::new(debounce::FILTER_DEBOUNCE);
    let mut persist_debounce = debounce::Debouncer::new(debounce::PERSIST_DEBOUNCE);
    let mut quit = false;

    while !quit {
        // Update render_rows from current terminal size.
        if let Ok(size) = terminal.size() {
            let layout = ui::layout::compute(ratatui::layout::Rect::new(
                0, 0, size.width, size.height));
            app.render_rows = layout.grid.height.saturating_sub(2) as usize;
        }

        terminal.draw(|f| ui::render(f, &app))?;

        // Drain worker responses through the tested seam.
        while let Ok(resp) = handles.rx_resp.try_recv() {
            let fx = app_loop::response::apply_db_response(&mut app, &state, &state_key, resp, &gen);
            dispatch_fx(&handles, &mut filter_debounce, &mut persist_debounce, &mut quit, fx);
        }

        let now = Instant::now();
        let timeout = filter_debounce.remaining(now).into_iter()
            .chain(persist_debounce.remaining(now))
            .min().unwrap_or(Duration::from_millis(16))
            .min(Duration::from_millis(16));

        if event::poll(timeout)? {
            if let Event::Key(k) = event::read()? {
                let action = keymap::translate(&app, k);
                let fx = app_loop::apply_action(&mut app, action, &gen);
                dispatch_fx(&handles, &mut filter_debounce, &mut persist_debounce, &mut quit, fx);
            }
        }

        if filter_debounce.take_if_due(Instant::now()) {
            if let Some(table) = app.current_table.clone() {
                let cols: Vec<String> = app.columns.iter().map(|c| c.name.clone()).collect();
                let req_id = gen.next();
                app.latest_filter_req = req_id;
                handles.worker.interrupt.interrupt();
                handles.tx_req.send(db::request::DbRequest::FilterQuery {
                    req_id, epoch: app.epoch, table, columns: cols,
                    selectors: app.selectors.clone(),
                }).ok();
            }
        }
        if persist_debounce.take_if_due(Instant::now()) {
            if let (Some(path), Some(table)) = (state_path.as_ref(), app.current_table.as_ref()) {
                let names: Vec<String> = app.order.iter()
                    .map(|i| app.columns[*i].name.clone()).collect();
                state.set_order(&state_key, table, names);
                let _ = persist::state::save(path, &state);
            }
        }
    }

    handles.tx_req.send(db::request::DbRequest::Shutdown).ok();
    let _ = handles.worker.handle.join();
    disable_raw_mode()?;
    execute!(terminal.backend_mut(), LeaveAlternateScreen)?;
    Ok(())
}

fn dispatch_fx(
    handles: &db::worker::WorkerHandles,
    filter: &mut debounce::Debouncer,
    persist_d: &mut debounce::Debouncer,
    quit: &mut bool,
    fx: Vec<app_loop::SideEffect>,
) {
    for f in fx {
        match f {
            app_loop::SideEffect::DbRequest(r) => {
                if matches!(r, db::request::DbRequest::FilterQuery { .. }) {
                    handles.worker.interrupt.interrupt();
                }
                handles.tx_req.send(r).ok();
            }
            app_loop::SideEffect::ArmFilterDebounce  => filter.arm(Instant::now()),
            app_loop::SideEffect::ArmPersistDebounce => persist_d.arm(Instant::now()),
            app_loop::SideEffect::Quit => *quit = true,
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use clap::CommandFactory;
    #[test] fn cli_requires_db_path() { assert!(Cli::try_parse_from(["sqlite-update"]).is_err()); }
    #[test] fn cli_accepts_db_path() {
        let cli = Cli::try_parse_from(["sqlite-update", "/tmp/foo.db"]).unwrap();
        assert_eq!(cli.db_path, PathBuf::from("/tmp/foo.db"));
    }
    #[test] fn cli_command_is_valid() { Cli::command().debug_assert(); }
}
```

- [ ] **Step 2: Run all tests** — `cargo test`. Expect: every test from every chunk passes (rough total: 5 cli/error + 1 req + 1 schema + 12 query + 7 worker integration + 3 dirty + 4 column_order + 5 app + 5 persist + 11 keymap + 3 debounce + 2 layout + 3 ui-snapshot + 3 dispatch + 4 focus + 2 edit + 4 response = **75 tests**, plus 4 end-to-end from Task 8.7 = **79 total**).
- [ ] **Step 3: Manual smoke**
```bash
sqlite3 /tmp/su-smoke.db "CREATE TABLE u(id INTEGER PRIMARY KEY, name TEXT); INSERT INTO u VALUES (1,'Alice'),(2,'Bob');"
cargo run --release -- /tmp/su-smoke.db
```
Expected: header `sqlite-update — /tmp/su-smoke.db`, table `u` with two rows. Status `2 of 2 matches │ 0 dirty`. Tab to Save button, edit a name, press the Save button: status returns to `0 dirty`. Ctrl-Q exits.
- [ ] **Step 4: Commit**
```bash
git add src/main.rs
git commit -m "feat: event loop wiring (UI + worker + debounce + persist + canonicalization)"
```

### Task 8.7: End-to-end scripted tests (all 4 spec §13 scenarios)

The e2e tests drive `apply_action` and `apply_db_response` against a real in-memory worker.

- [ ] **Step 1: Create `tests/end_to_end.rs`**

```rust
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
    c.execute_batch(r#"
        PRAGMA journal_mode=WAL;
        CREATE TABLE users (id INTEGER PRIMARY KEY, name TEXT NOT NULL, email TEXT);
        INSERT INTO users VALUES
            (1, 'Alice', 'a@x.com'), (2, 'Bob', 'b@x.com'), (3, 'Carol', 'c@x.com');
        CREATE TABLE zz_notes (id INTEGER PRIMARY KEY, body TEXT);
        INSERT INTO zz_notes VALUES (1, 'one'), (2, 'two');
    "#).unwrap();
    (f, c)
}

fn dispatch(h: &worker::WorkerHandles, fx: Vec<SideEffect>) {
    for f in fx {
        if let SideEffect::DbRequest(r) = f { h.tx_req.send(r).unwrap(); }
    }
}

fn drain_until<F: Fn(&App) -> bool>(app: &mut App, h: &worker::WorkerHandles,
    state: &State, gen: &ReqIdGen, cond: F)
{
    let deadline = std::time::Instant::now() + Duration::from_secs(3);
    while !cond(app) {
        let resp = h.rx_resp.recv_timeout(Duration::from_secs(1))
            .expect("worker stopped responding");
        let fx = apply_db_response(app, state, "", resp, gen);
        dispatch(h, fx);
        if std::time::Instant::now() > deadline { panic!("drain_until: never met"); }
    }
}

fn bootstrap(db_path: &std::path::Path) -> (worker::WorkerHandles, App, ReqIdGen, State) {
    let conn = Connection::open(db_path).unwrap();
    let h = worker::spawn(conn);
    let app = App::new(db_path.to_path_buf());
    let gen = ReqIdGen::new();
    h.tx_req.send(DbRequest::ListTables { req_id: gen.next() }).unwrap();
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
    let fx = apply_action(&mut app, Action::EnterEdit, &gen); dispatch(&h, fx);
    for c in "Alice".chars() { apply_action(&mut app, Action::InsertChar(c), &gen); }
    let _ = apply_action(&mut app, Action::CommitEdit, &gen);

    // Fire the filter (skipping the debounce timer the main loop would honour).
    let req_id = gen.next();
    app.latest_filter_req = req_id;
    h.worker.interrupt.interrupt();
    h.tx_req.send(DbRequest::FilterQuery {
        req_id, epoch: app.epoch, table: "users".into(),
        columns: app.columns.iter().map(|c| c.name.clone()).collect(),
        selectors: app.selectors.clone(),
    }).unwrap();
    drain_until(&mut app, &h, &state, &gen, |a| a.rows.len() == 1);
    assert_eq!(app.rows[0].rowid, 1);

    // Edit "Alice" -> "Alicia"
    app.focus = Focus::Grid { row: 0, col: 1 };
    apply_action(&mut app, Action::EnterEdit, &gen);
    for _ in 0..5 { apply_action(&mut app, Action::Backspace, &gen); }
    for c in "Alicia".chars() { apply_action(&mut app, Action::InsertChar(c), &gen); }
    apply_action(&mut app, Action::CommitEdit, &gen);
    assert_eq!(app.dirty.dirty_count(), 1);

    // Save.
    let fx = apply_action(&mut app, Action::Press(ButtonId::Save), &gen);
    dispatch(&h, fx);
    drain_until(&mut app, &h, &state, &gen, |a| a.dirty.dirty_count() == 0);

    let v: String = verify_conn.query_row(
        "SELECT name FROM users WHERE id = 1", [], |r| r.get(0)).unwrap();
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
    let v: String = verify_conn.query_row(
        "SELECT name FROM users WHERE id = 1", [], |r| r.get(0)).unwrap();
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
    drain_until(&mut app, &h, &state, &gen,
        |a| a.current_table.as_deref() == Some("zz_notes") && !a.rows.is_empty());
    assert_eq!(app.dirty.dirty_count(), 0);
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
    assert!(matches!(app.status_msg, Some((_, sqlite_update::model::app::StatusLevel::Error))));

    // Both rows on disk unchanged.
    let email: String = verify_conn.query_row(
        "SELECT email FROM users WHERE id = 1", [], |r| r.get(0)).unwrap();
    assert_eq!(email, "a@x.com");
    let name: String = verify_conn.query_row(
        "SELECT name FROM users WHERE id = 2", [], |r| r.get(0)).unwrap();
    assert_eq!(name, "Bob");
    assert_eq!(app.dirty.dirty_count(), 2);
    h.tx_req.send(DbRequest::Shutdown).ok();
}
```

- [ ] **Step 2: Run** — `cargo test --test end_to_end`. Expect: 4 tests pass.
- [ ] **Step 3: Run the full suite** — `cargo test`. Expect: ~79 tests pass (75 unit/integration + 4 e2e).
- [ ] **Step 4: Final commit**
```bash
git add tests/end_to_end.rs
git commit -m "test: end-to-end scenarios (filter-edit-save, clear, table-switch, rollback)"
```

---

## Done

After all chunks:

```bash
cargo fmt --check
cargo clippy -- -D warnings
cargo test --all
```

All three should pass. Manually smoke-test against a real sqlite file as in Task 8.6 Step 3.

## Deliberately deferred to v1.1+

These items appeared in reviewer feedback but were classified as out-of-scope for v1:

- **Mouse support.** Spec §14 lists it as v1.1+. v1 is keyboard-only.
- **Pagination.** Spec decision #6 revised — all matching rows load up front. Users on very large tables narrow with filter selectors. v1.1+ adds `PAGE_SIZE` + page cache + `LoadPage`/`PageResult` if needed.
- **Snapshot tests of cell styles.** v1 snapshot tests check text content only; style-cell snapshotting (color, modifier) is deferred.
- **Horizontal scrollbar in selector zone.** Spec §10 mentions it; v1 lets ratatui auto-shrink columns instead. Add scrollbar in v1.1 if usability suffers.
- **Prepared-statement caching across saves.** Saves are user-initiated and rare; the per-save `prepare` cost is fine for v1.
