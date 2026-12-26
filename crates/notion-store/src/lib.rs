//! Local persistent storage for Rotion.
//!
//! A single SQLite database per user (notion.sqlite, WAL mode, synchronous = NORMAL) holds:
//!
//! - records: the Notion record map (block, space, collection, ...) as JSON text plus a version;
//! - write_queue: transactions waiting to be sent to the server (durable, ordered by seq);
//! - kv: small UI state (tabs, history, scroll positions, active space, session expiry, ...);
//! - toggle_state: per-user block toggle (open/collapsed) state;
//! - image_cache: an on-disk image cache indexed by key with LRU eviction.
//!
//! # Threading
//!
//! A dedicated writer thread owns the single read-write connection. The public StoreHandle
//! (cheap to clone, Send) sends commands to it over a channel; writes are coalesced and flushed
//! in transactions every ~200 ms or after 500 commands. Reads (load_all_records, pending_queue,
//! kv_get, toggle_all) run on a separate read connection and block the calling thread, so they
//! are meant to be called from worker threads at startup, never from the UI thread.
//!
//! Methods that need an answer (enqueue_tx, flush, wipe_all) wait on a reply channel; everything
//! else is fire-and-forget.
//!
//! # Lifecycle
//!
//! Store owns the writer thread. It should outlive every cloned StoreHandle; dropping it flushes
//! and stops the writer.

mod schema;
mod types;
mod writer;

pub use types::{QueueRow, RecordInput, RecordRow, ToggleEntry};

use std::path::{Path, PathBuf};
use std::sync::{Arc, Mutex, MutexGuard};
use std::thread::JoinHandle;

use crossbeam_channel::{bounded, unbounded, Sender};
use directories::ProjectDirs;
use rusqlite::{Connection, OptionalExtension};

use crate::writer::Cmd;

/// The database file name inside a per-user directory.
pub const DB_FILE: &str = "notion.sqlite";
/// The directory (inside a per-user directory) that holds cached image files.
pub const IMAGES_DIR: &str = "images";
/// Default image-cache byte budget (1 GiB).
pub const DEFAULT_IMAGE_BUDGET_BYTES: u64 = 1 << 30;

/// Errors returned by the store.
#[derive(Debug, thiserror::Error)]
pub enum Error {
    #[error("io error: {0}")]
    Io(#[from] std::io::Error),
    #[error("sqlite error: {0}")]
    Sqlite(#[from] rusqlite::Error),
    #[error("store is closed")]
    Closed,
}

/// The application-support data directory: ~/Library/Application Support/com.wanner.rotion.
pub fn data_dir() -> Option<PathBuf> {
    // Headless live snapshots run on a copy of the data (app/src/live.rs).
    if let Some(dir) = std::env::var_os("ROTION_DATA_DIR").filter(|d| !d.is_empty()) {
        return Some(PathBuf::from(dir));
    }
    ProjectDirs::from("com", "wanner", "rotion").map(|dirs| dirs.data_dir().to_path_buf())
}

/// The per-user data directory: data_dir()/users/<user_id>.
pub fn user_dir(user_id: &str) -> Option<PathBuf> {
    data_dir().map(|dirs| dirs.join("users").join(user_id))
}

/// Owns the writer thread and the public handle. Created with Store::open.
pub struct Store {
    handle: StoreHandle,
    writer: Option<JoinHandle<()>>,
}

impl Store {
    /// Opens (creating and migrating if needed) dir/notion.sqlite and starts the writer thread.
    /// The image cache uses DEFAULT_IMAGE_BUDGET_BYTES.
    pub fn open(dir: impl AsRef<Path>) -> Result<Self, Error> {
        Self::open_with_image_budget(dir, DEFAULT_IMAGE_BUDGET_BYTES)
    }

    /// Like Store::open, with an explicit image-cache byte budget.
    pub fn open_with_image_budget(dir: impl AsRef<Path>, image_budget: u64) -> Result<Self, Error> {
        let dir = dir.as_ref().to_path_buf();
        std::fs::create_dir_all(&dir)?;
        let db_path = dir.join(DB_FILE);
        let images_dir = dir.join(IMAGES_DIR);
        std::fs::create_dir_all(&images_dir)?;

        let conn = Connection::open(&db_path)?;
        configure(&conn)?;
        schema::migrate(&conn)?;

        let read = Connection::open(&db_path)?;
        configure(&read)?;

        let (tx, rx) = unbounded();
        let writer = writer::Writer::new(conn, rx, images_dir, image_budget)?;
        let join = std::thread::Builder::new()
            .name("notion-store-writer".to_string())
            .spawn(move || writer.run())?;

        let handle = StoreHandle {
            inner: Arc::new(Inner {
                tx,
                read: Mutex::new(read),
            }),
        };
        Ok(Self {
            handle,
            writer: Some(join),
        })
    }

    /// The cloneable handle used to read from and write to the store.
    pub fn handle(&self) -> &StoreHandle {
        &self.handle
    }

    /// Blocks until every queued write has been committed. For shutdown and tests.
    pub fn flush(&self) -> Result<(), Error> {
        self.handle.flush()
    }

    /// Deletes everything: all tables and cached image files. Used on logout.
    pub fn wipe_all(&self) -> Result<(), Error> {
        self.handle.wipe_all()
    }
}

impl Drop for Store {
    fn drop(&mut self) {
        if let Some(join) = self.writer.take() {
            let _ = self.handle.inner.tx.send(Cmd::Shutdown);
            let _ = join.join();
        }
    }
}

/// A cheaply cloneable, Send handle to the store. See the crate docs for the threading model.
#[derive(Clone)]
pub struct StoreHandle {
    inner: Arc<Inner>,
}

struct Inner {
    tx: Sender<Cmd>,
    read: Mutex<Connection>,
}

impl StoreHandle {
    /// Queues a batch of records to upsert. Records are coalesced by (table_name, id); an
    /// incoming record only replaces an existing one when its version is greater than or equal
    /// to the stored version. Fire-and-forget; committed on the next flush.
    pub fn put_records(&self, records: Vec<RecordInput>) {
        if records.is_empty() {
            return;
        }
        let _ = self.send(Cmd::PutRecords(records));
    }

    /// Queues records that replace the stored ones whatever their version (a cache rebuild
    /// from the server). Fire-and-forget; committed on the next flush.
    pub fn replace_records(&self, records: Vec<RecordInput>) {
        if records.is_empty() {
            return;
        }
        let _ = self.send(Cmd::ReplaceRecords(records));
    }

    /// Appends a transaction to the durable write queue and returns its sequence number. Blocks
    /// until the writer has assigned the sequence.
    pub fn enqueue_tx(&self, json: String) -> Result<i64, Error> {
        let (reply, rx) = bounded(1);
        self.send(Cmd::EnqueueTx { json, reply })?;
        rx.recv().map_err(|_| Error::Closed)?
    }

    /// Removes an acknowledged transaction from the write queue.
    pub fn ack_tx(&self, seq: i64) {
        let _ = self.send(Cmd::AckTx(seq));
    }

    /// Marks a transaction as failed, recording the error and incrementing its attempt count.
    pub fn fail_tx(&self, seq: i64, err: impl Into<String>) {
        let _ = self.send(Cmd::FailTx {
            seq,
            err: err.into(),
        });
    }

    /// Stores a small piece of UI state under key (tabs, history, scroll position, ...).
    pub fn kv_set(&self, key: &str, value_json: &str) {
        let _ = self.send(Cmd::KvSet {
            key: key.to_string(),
            value: value_json.to_string(),
        });
    }

    /// Removes a key from the kv table.
    pub fn kv_delete(&self, key: &str) {
        let _ = self.send(Cmd::KvDelete(key.to_string()));
    }

    /// Stores a block's toggle (open/collapsed) state.
    pub fn toggle_set(&self, block_id: &str, open: bool) {
        let _ = self.send(Cmd::ToggleSet {
            block_id: block_id.to_string(),
            open,
        });
    }

    /// Caches image bytes under key (typically <block_id>@<version>), writing the file and
    /// recording its size. May trigger LRU eviction on the next flush.
    pub fn image_insert(&self, key: &str, bytes: Vec<u8>) {
        let _ = self.send(Cmd::ImageInsert {
            key: key.to_string(),
            bytes,
            replaces: None,
        });
    }

    /// Like [`StoreHandle::image_insert`], deleting every other cached image whose key starts
    /// with `prefix` (files and rows): a block's image keyed `<prefix><file id>` replaces the
    /// one it showed before.
    pub fn image_replace(&self, key: &str, prefix: &str, bytes: Vec<u8>) {
        let _ = self.send(Cmd::ImageInsert {
            key: key.to_string(),
            bytes,
            replaces: Some(prefix.to_string()),
        });
    }

    /// Marks a cached image as recently used, refreshing its LRU position.
    pub fn image_touch(&self, key: &str) {
        let _ = self.send(Cmd::ImageTouch(key.to_string()));
    }

    /// Blocks until every queued write is committed.
    pub fn flush(&self) -> Result<(), Error> {
        let (reply, rx) = bounded(1);
        self.send(Cmd::Flush(reply))?;
        rx.recv().map_err(|_| Error::Closed)?
    }

    /// Deletes everything: all tables and cached image files. Used on logout.
    pub fn wipe_all(&self) -> Result<(), Error> {
        let (reply, rx) = bounded(1);
        self.send(Cmd::WipeAll(reply))?;
        rx.recv().map_err(|_| Error::Closed)?
    }

    /// Loads every stored record. Blocks the calling thread: call from a worker thread at
    /// startup, not from the UI thread.
    pub fn load_all_records(&self) -> Result<Vec<RecordRow>, Error> {
        let conn = self.read_conn();
        let mut stmt = conn.prepare_cached(
            "SELECT table_name, id, space_id, version, value_json, updated_at FROM records ORDER BY table_name, id",
        )?;
        let rows = stmt
            .query_map([], |r| {
                Ok(RecordRow {
                    table_name: r.get(0)?,
                    id: r.get(1)?,
                    space_id: r.get(2)?,
                    version: r.get(3)?,
                    value_json: r.get(4)?,
                    updated_at: r.get(5)?,
                })
            })?
            .collect::<rusqlite::Result<Vec<_>>>()?;
        Ok(rows)
    }

    /// Loads every unacknowledged write-queue transaction, ordered by sequence. Blocks the
    /// calling thread: call from a worker thread at startup.
    pub fn pending_queue(&self) -> Result<Vec<QueueRow>, Error> {
        let conn = self.read_conn();
        let mut stmt = conn.prepare_cached(
            "SELECT seq, tx_json, created_at, attempts, last_error, state FROM write_queue ORDER BY seq",
        )?;
        let rows = stmt
            .query_map([], |r| {
                Ok(QueueRow {
                    seq: r.get(0)?,
                    tx_json: r.get(1)?,
                    created_at: r.get(2)?,
                    attempts: r.get(3)?,
                    last_error: r.get(4)?,
                    state: r.get(5)?,
                })
            })?
            .collect::<rusqlite::Result<Vec<_>>>()?;
        Ok(rows)
    }

    /// Reads one kv value (JSON text), if present.
    pub fn kv_get(&self, key: &str) -> Result<Option<String>, Error> {
        let conn = self.read_conn();
        let mut stmt = conn.prepare_cached("SELECT value_json FROM kv WHERE key = ?1")?;
        let value = stmt.query_row([key], |r| r.get::<_, String>(0)).optional()?;
        Ok(value)
    }

    /// Loads every block toggle state.
    pub fn toggle_all(&self) -> Result<Vec<ToggleEntry>, Error> {
        let conn = self.read_conn();
        let mut stmt =
            conn.prepare_cached("SELECT block_id, open FROM toggle_state ORDER BY block_id")?;
        let rows = stmt
            .query_map([], |r| {
                Ok(ToggleEntry {
                    block_id: r.get(0)?,
                    open: r.get::<_, i64>(1)? != 0,
                })
            })?
            .collect::<rusqlite::Result<Vec<_>>>()?;
        Ok(rows)
    }

    /// The on-disk path of a cached image, if it is present in the index.
    pub fn image_path(&self, key: &str) -> Result<Option<PathBuf>, Error> {
        let conn = self.read_conn();
        let mut stmt = conn.prepare_cached("SELECT path FROM image_cache WHERE key = ?1")?;
        let path: Option<String> = stmt.query_row([key], |r| r.get(0)).optional()?;
        Ok(path.map(PathBuf::from))
    }

    fn send(&self, cmd: Cmd) -> Result<(), Error> {
        self.inner.tx.send(cmd).map_err(|_| Error::Closed)
    }

    fn read_conn(&self) -> MutexGuard<'_, Connection> {
        self.inner
            .read
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner)
    }
}

fn configure(conn: &Connection) -> Result<(), Error> {
    let _mode: String = conn.query_row("PRAGMA journal_mode = WAL", [], |r| r.get(0))?;
    conn.execute_batch(
        "PRAGMA synchronous = NORMAL; PRAGMA busy_timeout = 5000; PRAGMA temp_store = MEMORY;",
    )?;
    Ok(())
}

#[cfg(test)]
mod tests;
