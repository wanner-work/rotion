//! SQLite schema and migrations, versioned through PRAGMA user_version.

use rusqlite::Connection;

/// Current schema version. Bump when the schema changes and add a migration step below.
pub const SCHEMA_VERSION: i32 = 1;

/// Brings conn up to SCHEMA_VERSION. Idempotent; safe to run on every open.
pub fn migrate(conn: &Connection) -> rusqlite::Result<()> {
    let version = user_version(conn)?;
    // A database written by a newer build is left alone.
    if version >= SCHEMA_VERSION {
        return Ok(());
    }
    if version < 1 {
        conn.execute_batch(SCHEMA_V1)?;
    }
    // Future migrations go here, each guarded by version < N.
    set_user_version(conn, SCHEMA_VERSION)?;
    Ok(())
}

pub fn user_version(conn: &Connection) -> rusqlite::Result<i32> {
    conn.query_row("PRAGMA user_version", [], |row| row.get(0))
}

fn set_user_version(conn: &Connection, version: i32) -> rusqlite::Result<()> {
    conn.execute_batch(&format!("PRAGMA user_version = {version}"))
}

/// Tables for schema version 1. CREATE TABLE IF NOT EXISTS keeps a partially-applied migration
/// (a crash between a CREATE and the version bump) idempotent.
const SCHEMA_V1: &str = r#"
CREATE TABLE IF NOT EXISTS records (
    table_name TEXT NOT NULL,
    id         TEXT NOT NULL,
    space_id   TEXT,
    version    INTEGER NOT NULL,
    value_json TEXT NOT NULL,
    updated_at INTEGER NOT NULL,
    PRIMARY KEY (table_name, id)
);
CREATE INDEX IF NOT EXISTS idx_records_table_name ON records (table_name);

CREATE TABLE IF NOT EXISTS write_queue (
    seq        INTEGER PRIMARY KEY,
    tx_json    TEXT NOT NULL,
    created_at INTEGER NOT NULL,
    attempts   INTEGER NOT NULL DEFAULT 0,
    last_error TEXT,
    state      TEXT NOT NULL DEFAULT 'pending'
);

CREATE TABLE IF NOT EXISTS kv (
    key        TEXT PRIMARY KEY,
    value_json TEXT NOT NULL
);

CREATE TABLE IF NOT EXISTS toggle_state (
    block_id TEXT PRIMARY KEY,
    open     INTEGER NOT NULL
);

CREATE TABLE IF NOT EXISTS image_cache (
    key         TEXT PRIMARY KEY,
    path        TEXT NOT NULL,
    bytes       INTEGER NOT NULL,
    last_access INTEGER NOT NULL
);
"#;
