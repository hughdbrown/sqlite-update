# sqlite-update

A terminal application for interactively editing rows of a sqlite database.

## Install

```bash
cargo install --path .
```

Requires Rust 1.95+. The crate uses `rusqlite`'s `bundled` feature, so no system `libsqlite3` is needed.

## Usage

```bash
sqlite-update <DB_PATH>
```

`DB_PATH` must point to an existing sqlite database file. The file is opened read-write; changes only persist when you press Save.

## How it works

1. **Pick a table.** On the table-picker focus (initial state), press Enter to open a popup of all user tables. Use ↑↓ to highlight, Enter to select, Esc to cancel.

2. **Filter rows.** Each column has a per-column selector at the top of the screen. Type in a selector to filter:
   - **TEXT columns** match partially (`%value%`, case-insensitive for ASCII).
   - **INTEGER columns** match exactly.
   - **DATE columns** (declared `DATE` or `DATETIME` in `CREATE TABLE`) match exactly on an ISO8601 value (`YYYY-MM-DD` or `YYYY-MM-DDTHH:MM:SS[Z]`).
   The filter re-runs after ~150 ms of typing pause. The status bar shows `N of M matches`.

3. **Edit a cell.** Tab into the data grid, use arrow keys to navigate, press Enter on a TEXT/INTEGER/DATE cell to enter edit mode. Type to modify, Enter to commit (or Esc to cancel). Edits are tracked by ROWID — they survive re-filters and table reorders. The status bar shows `K dirty`.

4. **Set NULL.** In edit mode, press Ctrl-N to set the cell to SQL NULL (distinct from empty string).

5. **Save.** Tab to the Save button and press Enter. All dirty rows commit in a single transaction. On any constraint violation, the whole batch rolls back and the dirty state is preserved.

6. **Clear.** Tab to the Clear button to discard all unsaved edits without touching the database.

7. **Create a row.** When the current filter matches 0 rows AND at least one selector has a parseable value, press Ctrl-N to insert a row using those selector values. The filter re-runs and the new row appears as the only match, ready to edit further.

8. **Delete a row.** With focus on a grid cell, press Ctrl-D to delete that row. If the row has unsaved dirty edits, a confirmation prompt appears (`Y` to proceed, `N`/`Esc` to cancel). Otherwise the delete is immediate.

9. **Reorder columns.** With focus on a selector, press Ctrl-← / Ctrl-→ to swap it with its neighbor. The new order propagates to the grid and persists to `~/.config/sqlite-update/state.json` (per DB file, per table).

10. **Exit.** Ctrl-Q or Ctrl-C. If there are unsaved dirty edits, you'll get a Save / Discard / Cancel prompt first.

## Key bindings

| Key | Action |
|---|---|
| Tab / Shift-Tab | Cycle focus: table picker → selectors → grid → Save → Clear → Exit |
| ← ↑ → ↓ | Move within the focused zone (selectors or grid) |
| Ctrl-← / Ctrl-→ | (selector focus) swap column left / right |
| Enter | Context-sensitive: open table picker / enter edit / press button / commit edit / confirm modal |
| Esc | Cancel edit / close popup |
| Ctrl-N | Set NULL (edit mode); create row from filter (when filter is empty and a value is set) |
| Ctrl-D | Delete focused grid row (confirms if dirty) |
| Ctrl-C / Ctrl-Q | Exit |

A dim 1-line **help bar** at the bottom of the screen always shows the keys available in the current context.

## Architecture

Two threads, communicating through `crossbeam-channel`:

- **UI thread**: ratatui rendering, crossterm input, all App state, dirty map, focus, debounce timers. Never blocks on database I/O.
- **DB worker thread**: owns the single `rusqlite::Connection`, processes a serial queue of `DbRequest` messages.

The UI holds an `InterruptHandle` (from `Connection::get_interrupt_handle()`), so when the user retypes the filter mid-query, the in-flight SQL is cancelled instantly.

A filter returns **every matching row in one response** — no paging, no lazy fetch. Memory scales linearly with table size; the UI stays responsive because the worker is doing the load. Pagination is deferred to v1.1+ (see `docs/superpowers/specs/2026-05-18-sqlite-update-design.md` §14).

Row identity for UPDATE/DELETE is sqlite's hidden `ROWID`. Tables declared `WITHOUT ROWID` are excluded from the table picker.

## Common tasks (justfile)

```bash
just            # list recipes
just check      # cargo check --all-targets
just test       # cargo test --all
just fmt        # cargo fmt
just clippy     # cargo clippy --all-targets -- -D warnings
just gate       # fmt-check + clippy + test (CI gate)
just sample-db  # create /tmp/sqlite-update-sample.db
just smoke      # build sample DB and run the app against it
just run <DB>   # release-build and run against an existing DB
just install    # cargo install --path .
```

## Files

- `src/` — application source.
- `tests/` — integration and end-to-end tests.
- `docs/design/prompt.md` — original requirements.
- `docs/superpowers/specs/2026-05-18-sqlite-update-design.md` — design spec.
- `docs/superpowers/plans/2026-05-18-sqlite-update.md` — implementation plan (executed via subagent-driven-development).

## Status

- 123 tests passing across unit, integration, and end-to-end suites.
- `just gate` (fmt + clippy + test) is green.
- v1 feature scope is complete; three post-v1 features (help bar, Ctrl-N create, Ctrl-D delete) ship on `main`.

## License

(none declared)
