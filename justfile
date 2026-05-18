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
