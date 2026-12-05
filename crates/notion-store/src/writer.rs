//! The writer thread: the only owner of the read-write connection.
//!
//! The public handle sends commands over an unbounded channel. The writer coalesces record
//! upserts, batches all mutations into a single transaction, and flushes every FLUSH_INTERVAL
//! or after MAX_COMMANDS commands. Reads use a separate connection (see StoreHandle) and never
//! touch this thread.

use std::collections::BTreeMap;
use std::path::PathBuf;
use std::time::{Duration, SystemTime, UNIX_EPOCH};

use crossbeam_channel::{Receiver, RecvTimeoutError, Sender, TryRecvError};
use rusqlite::{Connection, TransactionBehavior};

use crate::types::RecordInput;
use crate::Error;

const FLUSH_INTERVAL: Duration = Duration::from_millis(200);
const MAX_COMMANDS: usize = 500;

const RECORD_UPSERT: &str = "INSERT INTO records (table_name, id, space_id, version, value_json, updated_at) VALUES (?1, ?2, ?3, ?4, ?5, ?6) ON CONFLICT (table_name, id) DO UPDATE SET space_id = excluded.space_id, version = excluded.version, value_json = excluded.value_json, updated_at = excluded.updated_at WHERE excluded.version >= records.version";

/// A command sent from a StoreHandle to the writer thread.
pub(crate) enum Cmd {
    PutRecords(Vec<RecordInput>),
    /// Like PutRecords, but replaces stored records whatever their version (cache rebuild).
    ReplaceRecords(Vec<RecordInput>),
    EnqueueTx {
        json: String,
        reply: Sender<Result<i64, Error>>,
    },
    AckTx(i64),
    FailTx {
        seq: i64,
        err: String,
    },
    KvSet {
        key: String,
        value: String,
    },
    KvDelete(String),
    ToggleSet {
        block_id: String,
        open: bool,
    },
    ImageInsert {
        key: String,
        bytes: Vec<u8>,
        /// Other cached images whose key starts with this are deleted (an older version).
        replaces: Option<String>,
    },
    ImageTouch(String),
    Flush(Sender<Result<(), Error>>),
    WipeAll(Sender<Result<(), Error>>),
    Shutdown,
}

/// Coalesced writes waiting for the next flush.
#[derive(Default)]
struct Pending {
    records: BTreeMap<(String, String), RecordInput>,
    /// Keys in `records` that replace the stored row regardless of its version.
    replaced: std::collections::BTreeSet<(String, String)>,
    kv: BTreeMap<String, Option<String>>,
    toggles: BTreeMap<String, bool>,
    acks: Vec<i64>,
    fails: Vec<(i64, String)>,
    image_inserts: Vec<(String, Vec<u8>, Option<String>)>,
    image_touches: Vec<String>,
    commands: usize,
}

impl Pending {
    fn is_empty(&self) -> bool {
        self.records.is_empty()
            && self.kv.is_empty()
            && self.toggles.is_empty()
            && self.acks.is_empty()
            && self.fails.is_empty()
            && self.image_inserts.is_empty()
            && self.image_touches.is_empty()
    }
}

pub(crate) struct Writer {
    conn: Connection,
    rx: Receiver<Cmd>,
    images_dir: PathBuf,
    image_budget: u64,
    next_seq: i64,
    pending: Pending,
}

impl Writer {
    pub(crate) fn new(
        conn: Connection,
        rx: Receiver<Cmd>,
        images_dir: PathBuf,
        image_budget: u64,
    ) -> Result<Self, Error> {
        let next_seq = conn.query_row(
            "SELECT COALESCE(MAX(seq), 0) + 1 FROM write_queue",
            [],
            |row| row.get(0),
        )?;
        Ok(Self {
            conn,
            rx,
            images_dir,
            image_budget,
            next_seq,
            pending: Pending::default(),
        })
    }

    pub(crate) fn run(mut self) {
        loop {
            match self.rx.recv_timeout(FLUSH_INTERVAL) {
                Ok(cmd) => {
                    let mut stop = self.apply(cmd);
                    while !stop {
                        match self.rx.try_recv() {
                            Ok(c) => stop = self.apply(c),
                            Err(TryRecvError::Empty) => break,
                            Err(TryRecvError::Disconnected) => {
                                stop = true;
                                break;
                            }
                        }
                    }
                    if stop || self.pending.commands >= MAX_COMMANDS {
                        self.flush_logged();
                    }
                    if stop {
                        return;
                    }
                }
                Err(RecvTimeoutError::Timeout) => self.flush_logged(),
                Err(RecvTimeoutError::Disconnected) => {
                    self.flush_logged();
                    return;
                }
            }
        }
    }

    fn flush_logged(&mut self) {
        if let Err(e) = self.flush_now() {
            log::error!("notion-store: flush failed: {e}");
        }
    }

    /// Applies one command. Returns true when the writer should stop (Shutdown).
    fn apply(&mut self, cmd: Cmd) -> bool {
        match cmd {
            Cmd::Shutdown => true,
            Cmd::PutRecords(records) => {
                self.pending.commands += 1;
                for rec in records {
                    self.pending
                        .records
                        .entry((rec.table_name.clone(), rec.id.clone()))
                        .and_modify(|e| {
                            if rec.version >= e.version {
                                *e = rec.clone();
                            }
                        })
                        .or_insert(rec);
                }
                false
            }
            Cmd::ReplaceRecords(records) => {
                self.pending.commands += 1;
                for rec in records {
                    let key = (rec.table_name.clone(), rec.id.clone());
                    self.pending.replaced.insert(key.clone());
                    self.pending.records.insert(key, rec);
                }
                false
            }
            Cmd::EnqueueTx { json, reply } => {
                // Enqueueing is the one write that must be durable and visible immediately: the
                // caller waits for the returned sequence number.
                let result = self.enqueue(json);
                let _ = reply.send(result);
                false
            }
            Cmd::AckTx(seq) => {
                self.pending.commands += 1;
                self.pending.acks.push(seq);
                false
            }
            Cmd::FailTx { seq, err } => {
                self.pending.commands += 1;
                self.pending.fails.push((seq, err));
                false
            }
            Cmd::KvSet { key, value } => {
                self.pending.commands += 1;
                self.pending.kv.insert(key, Some(value));
                false
            }
            Cmd::KvDelete(key) => {
                self.pending.commands += 1;
                self.pending.kv.insert(key, None);
                false
            }
            Cmd::ToggleSet { block_id, open } => {
                self.pending.commands += 1;
                self.pending.toggles.insert(block_id, open);
                false
            }
            Cmd::ImageInsert { key, bytes, replaces } => {
                self.pending.commands += 1;
                self.pending.image_inserts.push((key, bytes, replaces));
                false
            }
            Cmd::ImageTouch(key) => {
                self.pending.commands += 1;
                self.pending.image_touches.push(key);
                false
            }
            Cmd::Flush(reply) => {
                let result = self.flush_now();
                let _ = reply.send(result);
                false
            }
            Cmd::WipeAll(reply) => {
                let result = self.wipe_all();
                let _ = reply.send(result);
                false
            }
        }
    }

    fn enqueue(&mut self, json: String) -> Result<i64, Error> {
        let seq = self.next_seq;
        self.next_seq += 1;
        let now = now_ms();
        self.conn.execute(
            "INSERT INTO write_queue (seq, tx_json, created_at, attempts, state) VALUES (?1, ?2, ?3, 0, 'pending')",
            rusqlite::params![seq, json, now],
        )?;
        Ok(seq)
    }

    fn wipe_all(&mut self) -> Result<(), Error> {
        self.pending = Pending::default();
        self.next_seq = 1;
        let tx = self.conn.transaction_with_behavior(TransactionBehavior::Immediate)?;
        tx.execute_batch(
            r#"DELETE FROM records;
DELETE FROM write_queue;
DELETE FROM kv;
DELETE FROM toggle_state;
DELETE FROM image_cache;"#,
        )?;
        tx.commit()?;
        for entry in std::fs::read_dir(&self.images_dir).into_iter().flatten().flatten() {
            let _ = std::fs::remove_file(entry.path());
        }
        Ok(())
    }

    fn flush_now(&mut self) -> Result<(), Error> {
        if self.pending.is_empty() {
            return Ok(());
        }
        let now = now_ms();

        // Image bytes are written to disk before the transaction that indexes them.
        let mut image_rows: Vec<(String, String, i64, Option<String>)> =
            Vec::with_capacity(self.pending.image_inserts.len());
        for (key, bytes, replaces) in &self.pending.image_inserts {
            let path = self.images_dir.join(sanitize_key(key));
            if let Err(e) = std::fs::write(&path, bytes) {
                log::error!("notion-store: image write failed for {key}: {e}");
                continue;
            }
            image_rows.push((
                key.clone(),
                path.to_string_lossy().into_owned(),
                bytes.len() as i64,
                replaces.clone(),
            ));
        }
        // Files of replaced images, deleted once the transaction that unindexes them commits.
        let mut stale_files: Vec<String> = Vec::new();

        let tx = self.conn.transaction_with_behavior(TransactionBehavior::Immediate)?;
        {
            let mut delete = tx.prepare_cached("DELETE FROM records WHERE table_name = ?1 AND id = ?2")?;
            for (table, id) in &self.pending.replaced {
                if self.pending.records.contains_key(&(table.clone(), id.clone())) {
                    delete.execute(rusqlite::params![table, id])?;
                }
            }
            let mut stmt = tx.prepare_cached(RECORD_UPSERT)?;
            for ((table, id), rec) in &self.pending.records {
                stmt.execute(rusqlite::params![
                    table,
                    id,
                    rec.space_id,
                    rec.version,
                    rec.value_json,
                    now
                ])?;
            }
        }
        {
            let mut upsert = tx.prepare_cached(
                "INSERT INTO kv (key, value_json) VALUES (?1, ?2) ON CONFLICT (key) DO UPDATE SET value_json = excluded.value_json",
            )?;
            let mut delete = tx.prepare_cached("DELETE FROM kv WHERE key = ?1")?;
            for (key, value) in &self.pending.kv {
                match value {
                    Some(v) => {
                        upsert.execute(rusqlite::params![key, v])?;
                    }
                    None => {
                        delete.execute([key])?;
                    }
                }
            }
        }
        {
            let mut stmt = tx.prepare_cached(
                "INSERT INTO toggle_state (block_id, open) VALUES (?1, ?2) ON CONFLICT (block_id) DO UPDATE SET open = excluded.open",
            )?;
            for (block_id, open) in &self.pending.toggles {
                stmt.execute(rusqlite::params![block_id, i64::from(*open)])?;
            }
        }
        {
            let mut stmt = tx.prepare_cached("DELETE FROM write_queue WHERE seq = ?1")?;
            for seq in &self.pending.acks {
                stmt.execute([seq])?;
            }
        }
        {
            let mut stmt = tx.prepare_cached(
                "UPDATE write_queue SET attempts = attempts + 1, last_error = ?2, state = 'failed' WHERE seq = ?1",
            )?;
            for (seq, err) in &self.pending.fails {
                stmt.execute(rusqlite::params![seq, err])?;
            }
        }
        {
            let mut stmt = tx.prepare_cached(
                "INSERT INTO image_cache (key, path, bytes, last_access) VALUES (?1, ?2, ?3, ?4) ON CONFLICT (key) DO UPDATE SET path = excluded.path, bytes = excluded.bytes, last_access = excluded.last_access",
            )?;
            let mut stale = tx.prepare_cached(
                "SELECT key, path FROM image_cache WHERE substr(key, 1, length(?1)) = ?1 AND key != ?2",
            )?;
            let mut delete = tx.prepare_cached("DELETE FROM image_cache WHERE key = ?1")?;
            for (key, path, bytes, replaces) in &image_rows {
                if let Some(prefix) = replaces.as_deref().filter(|p| !p.is_empty()) {
                    let rows = stale
                        .query_map(rusqlite::params![prefix, key], |r| {
                            Ok((r.get::<_, String>(0)?, r.get::<_, String>(1)?))
                        })?
                        .collect::<rusqlite::Result<Vec<_>>>()?;
                    for (old_key, old_path) in rows {
                        delete.execute([&old_key])?;
                        if &old_path != path {
                            stale_files.push(old_path);
                        }
                    }
                }
                stmt.execute(rusqlite::params![key, path, bytes, now])?;
            }
        }
        {
            let mut stmt =
                tx.prepare_cached("UPDATE image_cache SET last_access = ?2 WHERE key = ?1")?;
            for key in &self.pending.image_touches {
                stmt.execute(rusqlite::params![key, now])?;
            }
        }
        tx.commit()?;
        for path in stale_files {
            let _ = std::fs::remove_file(path);
        }

        self.pending = Pending::default();
        self.evict_images()
    }

    /// Enforces the byte budget, deleting the least-recently-accessed entries (files and rows).
    fn evict_images(&mut self) -> Result<(), Error> {
        let (total, rows) = {
            let total: i64 = self
                .conn
                .query_row("SELECT COALESCE(SUM(bytes), 0) FROM image_cache", [], |r| {
                    r.get(0)
                })?;
            let mut stmt = self.conn.prepare_cached(
                "SELECT key, path, bytes FROM image_cache ORDER BY last_access ASC, key ASC",
            )?;
            let rows = stmt
                .query_map([], |r| {
                    Ok((
                        r.get::<_, String>(0)?,
                        r.get::<_, String>(1)?,
                        r.get::<_, i64>(2)?,
                    ))
                })?
                .collect::<rusqlite::Result<Vec<_>>>()?;
            (total, rows)
        };

        let mut overflow = total - self.image_budget as i64;
        if overflow <= 0 {
            return Ok(());
        }
        let tx = self.conn.transaction_with_behavior(TransactionBehavior::Immediate)?;
        {
            let mut delete = tx.prepare_cached("DELETE FROM image_cache WHERE key = ?1")?;
            for (key, path, bytes) in rows {
                if overflow <= 0 {
                    break;
                }
                delete.execute([&key])?;
                let _ = std::fs::remove_file(&path);
                overflow -= bytes;
            }
        }
        tx.commit()?;
        Ok(())
    }
}

fn now_ms() -> i64 {
    SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map(|d| d.as_millis() as i64)
        .unwrap_or(0)
}

/// Makes key safe to use as a file name. Notion block ids and versions are already path-safe;
/// this only guards against surprising inputs.
fn sanitize_key(key: &str) -> String {
    let mut out = String::with_capacity(key.len());
    for c in key.chars() {
        if c.is_ascii_alphanumeric() || matches!(c, '-' | '_' | '.' | '@') {
            out.push(c);
        } else {
            out.push('_');
        }
    }
    if out.is_empty() {
        out.push('_');
    }
    out
}
