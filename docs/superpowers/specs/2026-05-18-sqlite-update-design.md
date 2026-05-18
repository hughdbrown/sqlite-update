# sqlite-update — Design Spec

**Date:** 2026-05-18
**Status:** Approved for planning (revised 2026-05-18: removed result paging; load all matching rows up front. See §15 decision #6 and §13.5.)
**Source requirements:** `docs/design/prompt.md`

## 1. Summary

A terminal application for interactively editing rows of a sqlite database. The user picks a table, narrows the result set with per-column filter selectors, edits cell values inline, and persists changes with a Save button. The UI must remain responsive at all times, including during slow database queries on large tables.

## 2. Scope and non-goals

**In scope (v1, including post-v1 additions through 2026-05-18):**
- Open an existing sqlite database file passed on the command line.
- Read schema for all tables.
- Edit rows of one table at a time.
- Filter by per-column selectors (TEXT partial match, INTEGER/DATE exact match).
- Inline cell editing with dirty-row tracking.
- Save (transactional UPDATE), Clear (drop unsaved edits), Exit.
- Reorder columns interactively; persist ordering per (DB file, table) to `~/.config/sqlite-update/state.json`.
- NULL handling (display + explicit set).
- **Context-sensitive help bar** at the bottom of the screen.
- **Ctrl-N create row** from current filter selector values (only when filter returns 0 rows).
- **Ctrl-D delete focused row** (with confirmation when the row has unsaved edits).

**Out of scope (v1):**
- Arbitrary INSERT (beyond Ctrl-N create-from-filter) and arbitrary DELETE (beyond Ctrl-D focused-row delete).
- BLOB and REAL editing (read-only, displayed).
- Tables WITHOUT ROWID, virtual tables.
- Multi-table joins or views.
- Concurrent access (single-user assumption; sqlite locking is best-effort).
- Filtering on NULL.
- Schema migrations.

## 3. Stack

- Rust 1.95.
- [`ratatui`](https://crates.io/crates/ratatui) for the TUI.
- [`crossterm`](https://crates.io/crates/crossterm) for input/terminal.
- [`rusqlite`](https://crates.io/crates/rusqlite) with the `bundled` feature.
- [`crossbeam-channel`](https://crates.io/crates/crossbeam-channel) for UI ↔ worker channels.
- [`clap`](https://crates.io/crates/clap) (derive API) for CLI parsing.
- [`serde`](https://crates.io/crates/serde) + [`serde_json`](https://crates.io/crates/serde_json) for `state.json`.
- [`directories`](https://crates.io/crates/directories) for resolving the user config dir.
- Dev: [`tempfile`](https://crates.io/crates/tempfile), `ratatui::backend::TestBackend`.

## 4. CLI

```
sqlite-update <DB_PATH>
```

- Single positional argument: path to an existing sqlite database file.
- Exit 1 with a stderr message if the file does not exist or cannot be opened read-write.
- `--help` / `--version` provided by clap derive.

## 5. Architecture

Two threads communicating over crossbeam channels.

### 5.1 Threads

| Thread | Owns | Never touches |
|---|---|---|
| **UI** | ratatui terminal, crossterm input, App state, dirty map, column order, debounce timer | `rusqlite::Connection` |
| **DB worker** | `rusqlite::Connection`, transaction state | App state, ratatui |

### 5.2 Channels

- `Sender<DbRequest>` (UI → worker), unbounded.
- `Sender<DbResponse>` (worker → UI), unbounded.
- UI polls responses non-blocking each frame; worker blocks on `recv`.

### 5.3 Request / response shape

```rust
pub enum DbRequest {
    ListTables { req_id: u64 },
    LoadSchema { req_id: u64, table: String },
    FilterQuery {
        req_id: u64, epoch: u64,
        table: String, columns: Vec<String>, selectors: Vec<Selector>,
    },
    Save { req_id: u64, table: String, edits: Vec<RowEdit> },
    Insert { req_id: u64, table: String, values: Vec<(String, Value)> },
    Delete { req_id: u64, table: String, rowid: i64 },
    Shutdown,
}

pub enum DbResponse {
    Tables { req_id: u64, tables: Vec<String> },
    Schema { req_id: u64, table: String, columns: Vec<ColumnMeta> },
    /// One-shot full result for a filter query — all matching rows in memory.
    FilterResult { req_id: u64, epoch: u64, rows: Vec<Row> },
    SaveResult { req_id: u64, result: Result<(), String> },
    /// Returns the new ROWID on success.
    InsertResult { req_id: u64, result: Result<i64, String> },
    /// Echoes rowid back so the UI can clean up its dirty-map entry on success.
    DeleteResult { req_id: u64, rowid: i64, result: Result<(), String> },
    Error { req_id: u64, msg: String },
}
```

- `req_id`: monotonic per request kind. UI keeps a `latest_filter_id` etc. and discards responses whose `req_id` is stale.
- `epoch`: bumped on table switch. UI discards any response whose `epoch != current_epoch`.
- **No paging.** A `FilterQuery` returns every matching row, fully materialised. See §7.5 and decision #6.

### 5.4 Cancellation

UI holds the `InterruptHandle` returned by `Connection::get_interrupt_handle()` (which is `Send`). On a new filter request (debounce fire), UI:
1. Bumps `latest_filter_id`.
2. Calls `interrupt()` to abort whatever the worker is doing.
3. Sends the new `FilterQuery`.

The worker receives `rusqlite::Error::SqliteFailure(SQLITE_INTERRUPT)`, drops the in-flight result, sends nothing, and loops to the next request. (Chosen explicitly over emitting an Error response: keeps the response stream free of expected-cancellation noise.)

Saves are not interrupted by the UI (user-initiated).

### 5.5 UI event loop

```
loop:
    timeout = min(16ms, debounce_remaining or 16ms)
    if crossterm::poll(timeout)?:
        handle_event(event)
    drain DbResponse channel (try_recv)
    if debounce_due:
        dispatch FilterQuery, reset debounce
    if persist_due:
        write state.json, reset persist debounce
    render()
```

Frame budget is ~16ms regardless of DB activity. No DB calls happen on this thread.

## 6. Module layout

```
src/
  main.rs             # clap, open DB, spawn worker, run UI
  db/
    mod.rs            # re-exports
    worker.rs         # worker entry, request loop, panic capture
    request.rs        # DbRequest / DbResponse / RowEdit / Selector / ColumnMeta / Value / ReqIdGen
    schema.rs         # PRAGMA table_info, type-affinity classification
    query.rs          # SQL builders (pure fns) for filter / update; quote_ident / escape_like / iso8601
  model/
    mod.rs
    app.rs            # App struct: tables, current table, columns, order, selectors, rows, dirty, status
    dirty.rs          # DirtyMap keyed by rowid -> column edits
    column_order.rs   # reorder + reconcile against schema
  app_loop/
    mod.rs            # SideEffect enum, top-level dispatch
    buttons.rs        # press_button (Save/Clear/Exit)
    create.rs         # Ctrl-N: request_create, is_eligible (post-v1)
    delete.rs         # Ctrl-D: request_delete, resolve_confirm (post-v1)
    edit.rs           # start_edit, commit_edit, parse_for_kind, set_edit_null, insert/backspace
    focus.rs          # focus_next/prev, move_in_focus, render-window clamp
    response.rs       # apply_db_response (testable seam mirroring apply_action)
    table_switch.rs   # switch_table (resets state, bumps epoch)
  ui/
    mod.rs            # top-level render dispatch
    buttons.rs        # Save / Clear / Exit button row
    grid.rs           # data grid with dirty highlight, NULL marker, edit cursor
    header.rs         # "sqlite-update — <db_path>" + current table
    help.rs           # context-sensitive keypress hint bar (post-v1)
    layout.rs         # compute Rect layout (6 zones: header, selectors, grid, buttons, status, help)
    modals.rs         # table picker popup, save-prompt, delete-confirm, fatal-error
    selectors.rs      # filter selector row + horizontal scroll
    status.rs         # bottom bar: match count, dirty count, errors
  event/
    mod.rs
    actions.rs        # high-level Action enum
    keymap.rs         # crossterm KeyEvent -> Action
    debounce.rs       # both timers live here: filter debounce (~150ms), persist debounce (~500ms)
  persist/
    mod.rs
    state.rs          # serde load/save of state.json
tests/
  worker_integration.rs
  end_to_end.rs
```

## 7. Data model

### 7.1 `ColumnMeta`

```rust
pub struct ColumnMeta {
    pub name: String,
    pub declared_type: String,     // raw text from PRAGMA table_info
    pub kind: ColumnKind,          // classified
    pub notnull: bool,
    pub pk_index: i32,             // 0 if not PK, else 1-based column order in PK
}

pub enum ColumnKind {
    Text,
    Integer,
    Real,           // read-only in v1
    Blob,           // read-only, displayed as <BLOB n bytes>
    Date,           // declared_type contains DATE or DATETIME
    Unknown,        // treated as Text
}
```

Classification rules (run on `declared_type.to_ascii_uppercase()`):
1. If contains `DATE` or `DATETIME` → `Date`.
2. Else if contains `INT` → `Integer`.
3. Else if contains `CHAR`, `CLOB`, or `TEXT` → `Text`.
4. Else if contains `BLOB` or empty → `Blob` (empty → `Unknown`).
5. Else if contains `REAL`, `FLOA`, `DOUB` → `Real`.
6. Else → `Unknown` (treated as Text).

This mirrors sqlite's own type-affinity rules with the DATE addition layered on top.

### 7.2 `Value`

```rust
pub enum Value {
    Null,
    Integer(i64),
    Real(f64),
    Text(String),
    Blob(usize),    // length only; bytes never loaded into UI
}
```

### 7.3 `Row`

```rust
pub struct Row {
    pub rowid: i64,
    pub values: Vec<Value>,    // schema order, indexed by ColumnMeta index
}
```

### 7.4 Dirty map and edit mode

```rust
pub struct DirtyMap {
    edits: HashMap<i64, HashMap<usize, Value>>,  // rowid -> col_index -> new value
}

pub enum EditMode {
    None,
    /// Cell edit. Carries the row's ROWID — not its index in `app.rows` —
    /// so a re-filter or row reorder mid-edit cannot retarget the commit.
    Cell { rowid: i64, col: usize, buffer: String, error: Option<String> },
    /// Selector value being typed. `col` is the schema column index (invariant
    /// under column reorder).
    SelectorValue { col: usize, buffer: String },
}
```

- Editable kinds: `Text`, `Integer`, `Date`. Others reject edits at the UI layer.
- `DATE` edits accept ISO8601 strings (`YYYY-MM-DD` or `YYYY-MM-DDTHH:MM:SS[Z]`), validated before commit.
- `Integer` edits parsed via `str::parse::<i64>`; failure keeps the cell in edit mode with a red border.
- Explicit NULL: `Ctrl+N` in edit mode sets `Value::Null`.
- Empty string commit: TEXT → `Value::Text(String::new())`; INTEGER → `Value::Integer(0)`. (Distinct from Null.)

### 7.4.1 Modal variants (updated post-v1)

```rust
pub enum Modal {
    None,
    TablePicker { highlighted: usize },
    SavePrompt { next: SavePromptNext },
    /// Confirms DELETE on a row that has unsaved dirty edits.
    DeleteConfirm { rowid: i64 },
    Fatal(String),
}
```

### 7.5 Result rows

All matching rows for the current filter are held in memory:

```rust
pub rows: Vec<Row>,
```

A `FilterQuery` returns every matching row, fully materialised. There is no page cache, no truncation flag, no lazy fetching. The render window is purely a UI concern (`render_start: usize`, `render_rows: usize` derived from terminal height) and never triggers DB work.

Memory cost: a row with 10 small TEXT columns averages ~300 bytes; 1M matching rows ≈ 300 MB resident. Users hitting tables larger than this should narrow with filter selectors. Pagination is deliberately deferred to v1.1+ (see §14) — this v1 keeps the read path radically simple.

The worker thread still performs the load, so the UI remains responsive while a slow query is running; if the user types a new selector, the previous query is `interrupt()`ed and discarded.

### 7.6 Column order

- `order: Vec<usize>` — permutation of column indices. Drives both the selector row order and the grid column order.
- Ctrl+Left / Ctrl+Right on a focused selector swaps adjacent entries.
- On reorder, schedule a persist write after 500ms idle.

## 8. SQL

### 8.1 Schema discovery

```sql
SELECT name FROM sqlite_master WHERE type='table' AND name NOT LIKE 'sqlite_%' ORDER BY name;
```

For each table:

```sql
PRAGMA table_info(<table>);
```

(Use bound-parameter-safe quoting; sqlite has no parameter binding for identifiers, so identifiers are escaped via `"…"` with internal `"` doubled. A reusable `quote_ident` helper is defined in `db/query.rs`.)

Tables WITHOUT ROWID are detected via `sqlite_master.sql LIKE '%WITHOUT ROWID%'` (case-insensitive) and excluded from the table picker with a one-line note in the popup.

### 8.2 Filter query (full row fetch)

```sql
SELECT ROWID, "<col1>", "<col2>", ... FROM "<table>" WHERE 1=1
  [AND "<col>" LIKE ? ESCAPE '\']    -- Text selector with value
  [AND "<col>" = ?];                 -- Integer/Date selector with value
```

- Projection lists ROWID followed by every column in schema order. (Display ordering is a UI concern; the worker never sees the user's column permutation.)
- No `LIMIT`. Every matching row is returned (see §7.5).
- TEXT parameter wrapped as `%value%` with `%`, `_`, and `\` escaped via `\`. sqlite's default `LIKE` is case-insensitive for ASCII (the v1 expected behavior); non-ASCII case folding is not supported and is out of scope.
- DATE selector value validated to ISO8601 before query; otherwise selector renders red and no query fires.

**Deliberate deviation from `prompt.md`:** the prompt specifies the query runs "on every key press". The spec debounces ~150ms (see Decisions Log #7) to keep the worker thread useful on multi-million-row tables; the user-visible behavior is still "live filter" because the debounce window is below the perception threshold.

### 8.3 Update (save)

```
BEGIN IMMEDIATE;
UPDATE "<table>" SET "<col_a>" = ?, "<col_b>" = ? WHERE ROWID = ?;
... (one statement per dirty row, only dirty columns set) ...
COMMIT;   -- or ROLLBACK on any error
```

Prepared statements are not cached across saves in v1 (saves are user-initiated and rare).

## 9. Event loop and key bindings

| Key | Action |
|---|---|
| Tab / Shift-Tab | Move focus between zones: table-picker button → selector row → grid → button row |
| Left / Right | In selector row: move focus to prev/next selector. In grid: move cell left/right. |
| Up / Down | In grid: move cell up/down (adjusts the render window if cursor leaves it). In selector value: no-op. |
| Ctrl-Left / Ctrl-Right | In selector row: swap focused selector left/right; updates grid order. |
| Enter | On table-picker button: open popup. On grid cell (Text/Integer/Date): enter edit mode. On Save/Clear/Exit buttons: trigger. In edit mode: commit. |
| Esc | In edit mode: cancel. In popup: close. In confirmation modal: cancel. |
| Ctrl-N | In edit mode: set Null on focused cell. **In normal mode when current filter returns 0 rows AND at least one selector has a parseable value:** create a new row using the selector values, then re-fire the filter so the new row appears as the only match. |
| Ctrl-D | **In normal mode with focus on a grid cell:** delete that row. If the row has unsaved dirty edits, prompts `Delete row N with unsaved edits? [Y]es [N]o` first. After deletion, re-fires current filter and clamps focus if it now points past the end. |
| Char keys | In selector value or edit mode: insert character. In SavePrompt modal: `S` save, `D` discard, `C` cancel. |
| Backspace | In selector value or edit mode: delete previous character. |
| Ctrl-C / Ctrl-Q | Trigger Exit flow (with dirty-confirm if applicable). |

Mouse support is deferred to v1.1 (see §14). v1 is keyboard-only.

A context-sensitive **help bar** at the very bottom of the screen shows the keypresses available in the current state. Precedence: edit mode → modal → focus. See §10.

## 10. UI layout

```
┌─ sqlite-update ─ <db_path> ────────────────────────────┐
│ Table: [users ▼]                                       │  <- header (1 line + 1 border)
├────────────────────────────────────────────────────────┤
│ [id      ] [name        ] [email       ] [created_at ] │  <- selector row (2 lines + scrollbar if needed)
│ [       ] [             ] [             ] [          ] │
├────────────────────────────────────────────────────────┤
│  ROWID │ id │ name      │ email           │ created…   │  <- grid header
│      1 │  1 │ Alice     │ alice@x.com     │ 2024-01-01 │
│      2 │  2 │ NULL      │ bob@x.com       │ 2024-02-…  │
│      3 │  3 │ Carol     │ carol@x.com     │ 2024-03-…  │
│  ...                                                   │  <- grid (flexes)
├────────────────────────────────────────────────────────┤
│ [ Save ] [ Clear ] [ Exit ]                            │  <- buttons (1 line + 1 border)
│ 2 of 3 matches │ 0 dirty                               │  <- status bar (1 line)
│ ←↑→↓ navigate  Enter edit  Ctrl-D delete  ...          │  <- help bar (1 line, dim)
└────────────────────────────────────────────────────────┘
```

Resize rules (per spec):
- Header, selector row, button row, status bar, **help bar**: fixed height. Never shrink.
- Grid: takes all remaining vertical space.
- If selectors do not fit horizontally: a horizontal scrollbar appears within the selector zone; the grid scrolls in lock-step (same column order, same horizontal offset).

## 11. State persistence

File: resolved via `directories::ProjectDirs::from("", "", "sqlite-update")` then `.config_dir().join("state.json")`. Concrete platform paths:
- Linux: `~/.config/sqlite-update/state.json`
- macOS: `~/Library/Application Support/sqlite-update/state.json`
- Windows: `%APPDATA%\sqlite-update\config\state.json`

```json
{
  "version": 1,
  "tables": {
    "<canonicalized_db_path>": {
      "<table_name>": { "column_order": ["id", "email", "name", "created_at"] }
    }
  }
}
```

The outer key is the **canonicalized** DB path (`std::fs::canonicalize`) so that `./foo.db`, `foo.db`, and `/abs/foo.db` resolve to a single entry. Canonicalization happens once at startup and is cached.

Reconciliation on load: drop columns no longer in schema, append any new columns at the end. Lives in `model::column_order::reconcile` (unit-tested there) and is called from `app_loop::response::apply_db_response` on `DbResponse::Schema`.

Write strategy: write to `state.json.tmp` then atomic `rename` to `state.json` to avoid corruption on crash mid-write.

On parse failure: log warning to stderr, treat as empty, overwrite on next reorder.

## 12. Error handling

| Source | Behavior |
|---|---|
| DB file missing / unreadable at startup | Print error to stderr, exit 1. |
| Worker thread panic | UI shows fatal modal with panic message and `Press any key to exit`. Worker entry uses `catch_unwind` to capture. |
| Filter query error (non-interrupt) | Status bar shows message in red. Result set becomes empty until next successful query. |
| Interrupt error | Silent. Expected during typing. |
| Save error | Status bar shows message in red. Transaction rolled back. Dirty map preserved. |
| DATE / INT parse on cell commit | Cell stays in edit mode with red border. Status bar shows hint. |
| `state.json` corruption | Stderr warning. Use defaults. Overwrite on next reorder. |
| Selector value invalid for column type | Selector renders red. No query fires until corrected. |

Code conventions:
- **No `.unwrap()` in production code paths.** Use `?` with typed errors (`thiserror` recommended for the `db::Error` and `app::Error` enums) or render the error.
- `debug_assert!` for internal invariants (e.g., dirty map ROWID exists in result set when displayed).
- `expect("…")` allowed only for genuinely unreachable cases with a written justification.

## 13. Testing strategy

| Layer | Approach |
|---|---|
| `db/query.rs` SQL builders | Pure-function unit tests: given schema + selectors, assert exact SQL and parameter vector. |
| `db/schema.rs` type classification | Table-driven unit tests over declared-type strings. |
| `db/worker.rs` | Integration tests with `rusqlite::Connection::open_in_memory()`, fixture data, drive worker via channels, assert responses. Cover: TEXT LIKE vs INT/DATE exact, ROWID UPDATE round-trip, transaction rollback on constraint violation, interrupt during a slow query (large fixture + `SELECT count(*) FROM big_table CROSS JOIN big_table`). |
| `model/` | Unit tests for dirty map ops, column-reorder, persisted-order reconciliation. |
| `app_loop/` | Unit tests for `apply_action` and `apply_db_response` — pure functions of `(App, input) -> (App', Vec<SideEffect>)`. No terminal, no worker. |
| `persist/` | Round-trip tests using `tempfile::tempdir`. Includes corruption and missing-table cases. |
| `ui/` rendering | `TestBackend` snapshot tests: empty grid, populated grid, dirty highlight, NULL display, status bar variants, table-picker popup, save-prompt modal. |
| End-to-end smoke | Integration tests against a tempfile DB, driving the App through scripted event streams. Concrete scenarios for v1: (a) **filter-edit-save**: select a table, set a TEXT selector, edit two cells across two rows, Save, assert on-disk values match and dirty count is 0; (b) **edit-then-clear**: edit a cell, click Clear, assert dirty count is 0 and the on-disk value is unchanged; (c) **table-switch-with-dirty-prompt**: edit a cell, attempt to switch tables, assert the confirmation modal appears, choose Discard, assert the new table loads and the prior dirty edits are gone; (d) **save-error-rollback**: trigger a NOT NULL violation in one of several dirty rows, Save, assert no rows on disk changed and the dirty map is preserved. |

CI runs `cargo check` then `cargo test --all`. Pre-commit (when set up) runs `cargo fmt --check`, `cargo clippy -- -D warnings`, and `cargo test`.

## 13.5 Scope extensions beyond `prompt.md`

These are additions the spec makes that the source `prompt.md` did not explicitly request. Each is justified in the decisions log and is in scope for v1:

- **DATE column type** (decision #2, #3): the prompt only enumerates TEXT (partial match) and INTEGER (exact match). DATE was added at the user's request as a distinct kind with exact match and ISO8601 validation.
- **Explicit NULL handling** (decision #11): the prompt does not mention NULL. The spec adds a dimmed `NULL` display and `Ctrl+N` to set NULL in edit mode.
- **Column-order persistence to disk** (decision #10): the prompt says reordering "affects the display" but does not require persistence; the spec persists per (DB, table).
- **150ms filter debounce** (decision #7): the prompt says "on every key press"; the spec debounces. See section 8.2 for the rationale.
- **Worker thread for DB I/O** (decision #13): the prompt does not specify a threading model; the spec uses a worker thread to guarantee no UI lockup.
- **Canonicalized DB path as persistence key** (§11): the prompt does not specify persistence at all; the spec canonicalizes to avoid duplicate entries.

## 13.6 Revision history

- **2026-05-18 (initial):** decisions #1–#13 captured; `PAGE_SIZE = 200` / `RESULT_CAP = 100_000` windowed reads with `LoadPage` round-trips.
- **2026-05-18 (post-v1, constrained INSERT):** added Ctrl-N create-row from filter selectors. Only fires when current filter returns 0 rows and at least one selector has a valid value. Inserts row with the selector values, then re-fires the filter so the new row is the only visible result. NOT NULL violations surface as DB errors in the status bar. Fully arbitrary INSERT and DELETE remain deferred to v1.1+ (see §14).
- **2026-05-18 (revised):** dropped result paging entirely. `FilterQuery` now returns every matching row in one `FilterResult`. Rationale: complexity of the page cache, in-flight tracking, and `viewport::missing_pages` was disproportionate to the benefit for the expected table sizes; pathological large tables can be filtered by the user. Removed: `LoadPage` request, `PageResult` response, `RESULT_CAP`, `PAGE_SIZE`, `truncated` flag, `pages_in_flight`, `model/viewport.rs`. Added: explicit `EditMode::Cell { rowid }` (no row-index), canonicalized path key, `app_loop/` directory split, `ui/buttons.rs`, mouse support deferred to v1.1.
- **2026-05-18 (post-v1, help bar):** added context-sensitive keypress hint bar as a 1-line zone at the very bottom of the screen, below status. Layout grew from 5 to 6 zones. Hint content adapts to current edit/modal/focus.
- **2026-05-18 (post-v1, constrained INSERT):** added Ctrl-N create-row from filter selectors. Only fires when current filter returns 0 rows and at least one selector has a parseable value. Inserts row with the selector values, then re-fires the filter so the new row is the only visible result. NOT NULL violations surface as DB errors in the status bar.
- **2026-05-18 (post-v1, focused-row DELETE):** added Ctrl-D delete-focused-row. Immediate when the row is clean; opens `Modal::DeleteConfirm { rowid }` first when the row has unsaved dirty edits. After deletion, dirty entry for that ROWID is dropped, current filter is re-fired, and `Focus::Grid { row }` is clamped if `row >= app.rows.len()` (falls back to `Focus::TablePicker` when empty).

## 14. Open items deferred to v1.1+

- **Arbitrary INSERT** beyond Ctrl-N create-from-filter (e.g., insert a row from scratch without pre-populating via filter selectors).
- **Arbitrary DELETE** beyond Ctrl-D focused-row delete (e.g., multi-row delete, "delete all matching" command).
- BLOB / REAL editing.
- WITHOUT ROWID tables (require composite-PK identification).
- Filtering by NULL (e.g., a "null" sentinel mode on selectors).
- **Result paging / streaming** — for tables larger than memory. Reintroduces `PAGE_SIZE`, page cache, and `LoadPage` round-trips deliberately omitted from v1.
- **Mouse support** — click-to-focus selectors / cells, wheel scroll. v1 is keyboard-only.
- Worker-thread query plan caching for repeated filters.
- Undo / redo of cell edits.

## 15. Decisions log (from brainstorming on 2026-05-18)

| # | Decision | Rationale |
|---|---|---|
| 1 | ROWID for UPDATE | Works for all ROWID tables regardless of PK shape. |
| 2 | Editable: TEXT, INTEGER, DATE | Matches user's domain; REAL/BLOB excluded to limit v1 scope. |
| 3 | DATE detected by declared affinity | Simple and predictable; avoids heuristic content sniffing. |
| 4 | Inline edit on Enter | Lowest visual clutter; familiar for spreadsheet-style TUIs. |
| 5 | All-or-nothing transaction on Save | Safest; aligns with sqlite's strengths. |
| 6 | ~~Windowed streaming reads~~ → **Load all matching rows up front** (revised) | Page cache + multi-page round-trip complexity was disproportionate; users narrow with filter selectors. Pagination deferred to v1.1. |
| 7 | ~150ms debounce on filter | Smooth typing without DB churn. |
| 8 | Dirty edits keyed by ROWID; prompt on table switch | ROWID-keyed dirty map survives any re-filter or row reordering. Switching tables clears dirty (with confirm) since ROWIDs are not portable across tables. |
| 9 | Popup list for table picker | Best discoverability; matches "dropdown" mental model. |
| 10 | Persist column order per (DB, table) | User-friendly; small JSON state file. |
| 11 | Explicit NULL via Ctrl+N; empty = empty | Distinguishes the two states unambiguously. |
| 12 | `rusqlite` (bundled) | Mature, synchronous, fits the worker-thread model. |
| 13 | UI thread + DB worker thread | Guarantees no UI lockup, even momentarily, regardless of query duration. |
