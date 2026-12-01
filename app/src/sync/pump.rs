//! The write pump: durable-queue bookkeeping between the UI, the store and
//! the WriteSender.
//!
//! The UI thread never touches sqlite: it serializes a transaction and
//! hands it to the pump thread. The pump makes it durable first
//! (`StoreHandle::enqueue_tx` blocks here, not on the UI thread), then
//! forwards it to the batching WriteSender. Ack/failure callbacks run on
//! the sender's own thread and only touch the shared tx-id→seq mapping, the
//! store handle and the UI event channel.

use crossbeam_channel::{Receiver, Sender, unbounded};
use notion_api::write_sender::AckFn;
use notion_api::{Client, WriteSender};
use notion_store::StoreHandle;
use rune::Waker;
use rustc_hash::FxHashMap;
use serde_json::Value;
use std::sync::{Arc, Mutex};

/// What the pump tells the UI thread.
#[derive(Debug)]
pub enum PumpEvent {
    Queued,
    Acked {
        count: usize,
        ids: Vec<String>,
        affected: Vec<(String, String)>,
        space_id: Option<String>,
    },
    Failed {
        count: usize,
        retryable: bool,
        unauthorized: bool,
        rate_limited: bool,
        rejection: Option<String>,
        ids: Vec<String>,
        /// (table, id) touched by the failed transactions, for a rollback
        /// resync.
        affected: Vec<(String, String)>,
    },
}

// Runs on the sender thread, never on the UI thread. Keep one rotated file.
fn log_error(error: &notion_api::Error) {
    use std::io::Write;
    let Some(dir) = notion_store::data_dir() else {
        return;
    };
    if std::fs::create_dir_all(&dir).is_err() {
        return;
    }
    let path = dir.join("write-errors.log");
    if std::fs::metadata(&path).is_ok_and(|m| m.len() >= 1_048_576) {
        let _ = std::fs::rename(&path, dir.join("write-errors.log.1"));
    }
    if let Ok(mut file) = std::fs::OpenOptions::new()
        .create(true)
        .append(true)
        .open(path)
    {
        let _ = writeln!(file, "{:?} {:?}", std::time::SystemTime::now(), error);
    }
}

type SeqMap = Arc<Mutex<FxHashMap<String, i64>>>;

enum Msg {
    /// A serialized transaction: durable first, then handed to the sender.
    Tx {
        value: Value,
        structural: bool,
    },
    /// Re-send everything still in the durable queue (startup, retry,
    /// re-login).
    ResendPending,
    DiscardPending,
}

pub struct Pump {
    tx: Sender<Msg>,
    events: Receiver<PumpEvent>,
}

impl Pump {
    /// Starts the pump thread and the batching WriteSender bound to
    /// `client`. `waker` wakes the app after every event.
    pub fn new(store: StoreHandle, client: Arc<Client>, waker: Waker) -> Pump {
        let (msg_tx, msg_rx) = unbounded::<Msg>();
        let (event_tx, event_rx) = unbounded::<PumpEvent>();
        let pump_event_tx = event_tx.clone();
        let seqs: SeqMap = Arc::new(Mutex::new(FxHashMap::default()));

        // The sender's ack/failure callback: map transactions back to queue
        // rows and report to the UI.
        let ack_store = store.clone();
        let ack_seqs = seqs.clone();
        let ack_waker = waker.clone();
        let ack = AckFn(
            move |transactions: &[Value], error: Option<&notion_api::Error>| {
                let count = transactions.len();
                let ids = transactions.iter().filter_map(|tx| tx["id"].as_str().map(str::to_owned)).collect::<Vec<_>>();
                let mut affected = Vec::new();
                let mut seqs = ack_seqs
                    .lock()
                    .unwrap_or_else(std::sync::PoisonError::into_inner);
                for transaction in transactions {
                    let Some(tx_id) = transaction["id"].as_str() else {
                        continue;
                    };
                    let Some(&seq) = seqs.get(tx_id) else {
                        continue;
                    };
                    match error {
                        None => {
                            ack_store.ack_tx(seq);
                            seqs.remove(tx_id);
                        }
                        Some(err) if err.rejection_message().is_some() => {
                            ack_store.ack_tx(seq);
                            seqs.remove(tx_id);
                        }
                        Some(err) => ack_store.fail_tx(seq, err.to_string()),
                    }
                    for op in transaction["operations"].as_array().into_iter().flatten() {
                        if let (Some(table), Some(id)) = (
                            op["pointer"]["table"].as_str(),
                            op["pointer"]["id"].as_str(),
                        ) {
                            let entry = (table.to_owned(), id.to_owned());
                            if !affected.contains(&entry) {
                                affected.push(entry);
                            }
                        }
                    }
                }
                drop(seqs);
                if let Some(err) = error {
                    log_error(err);
                }
                let _ = match error {
                    None => event_tx.send(PumpEvent::Acked { count, ids, affected, space_id: transactions.first().and_then(|tx| tx["spaceId"].as_str()).map(str::to_owned) }),
                    Some(err) => event_tx.send(PumpEvent::Failed {
                        count,
                        retryable: err.is_retryable_transport(),
                        unauthorized: matches!(err, notion_api::Error::Unauthorized),
                        rate_limited: matches!(err, notion_api::Error::RateLimited),
                        rejection: err.rejection_message(),
                        ids,
                        affected,
                    }),
                };
                ack_waker();
            },
        );

        // The WriteSender owns its batching loop on its own thread, with
        // the callback above wired in at construction.
        let sender = WriteSender::new(client.clone(), Box::new(ack));

        let pump_store = store;
        let pump_waker = waker;
        std::thread::Builder::new()
            .name("notion-write-pump".into())
            .spawn(move || {
                while let Ok(msg) = msg_rx.recv() {
                    match msg {
                        Msg::Tx { value, structural } => {
                            let tx_id = value["id"].as_str().unwrap_or_default().to_owned();
                            let json = serde_json::to_string(&value).unwrap_or_default();
                            if let Ok(seq) = pump_store.enqueue_tx(json) {
                                seqs.lock().unwrap_or_else(std::sync::PoisonError::into_inner)
                                    .insert(tx_id, seq);
                            }
                            if structural {
                                sender.queue_structural(value);
                            } else {
                                sender.queue(value);
                            }
                            let _ = pump_event_tx.send(PumpEvent::Queued);
                            pump_waker();
                        }
                        Msg::DiscardPending => {
                            sender.discard();
                            if let Ok(rows) = pump_store.pending_queue() {
                                for row in rows {
                                    if let Ok(value) = serde_json::from_str::<Value>(&row.tx_json) {
                                        let affected = value["operations"].as_array().into_iter().flatten().filter_map(|op| {
                                            Some((op["pointer"]["table"].as_str()?.to_owned(), op["pointer"]["id"].as_str()?.to_owned()))
                                        }).collect();
                                        let _ = pump_event_tx.send(PumpEvent::Failed { count: 1, retryable: false, unauthorized: false, rate_limited: false,
                                            rejection: Some("Changes discarded".into()), ids: value["id"].as_str().map(|v| vec![v.to_owned()]).unwrap_or_default(), affected });
                                    }
                                    pump_store.ack_tx(row.seq);
                                }
                                seqs.lock().unwrap_or_else(std::sync::PoisonError::into_inner).clear();
                                pump_waker();
                            }
                        }
                        Msg::ResendPending => {
                            if client.is_read_only() { continue; }
                            let Ok(rows) = pump_store.pending_queue() else { continue };
                            let mut seqs = seqs.lock().unwrap_or_else(std::sync::PoisonError::into_inner);
                            for row in rows {
                                let Ok(value) = serde_json::from_str::<Value>(&row.tx_json) else { continue };
                                // Earlier clients created blocks with embedded CRDT data;
                                // those sets were not persisted by Notion.
                                let invalid_create = value["operations"].as_array().into_iter().flatten().any(|op| {
                                    op["command"] == "set" && op["pointer"]["table"] == "block"
                                        && op["args"].get("crdt_data").is_some()
                                });
                                let known_error = row.last_error.as_deref().is_some_and(|e| {
                                    e.contains("ValidationError") || e.contains("CrdtAssertionError")
                                        || ["http 400", "http 404", "http 409", "http 422"].iter().any(|status| e.contains(status))
                                });
                                if row.state == "failed" && (invalid_create || known_error) {
                                    pump_store.ack_tx(row.seq);
                                    let affected = value["operations"].as_array().into_iter().flatten().filter_map(|op| {
                                        Some((op["pointer"]["table"].as_str()?.to_owned(), op["pointer"]["id"].as_str()?.to_owned()))
                                    }).collect();
                                    let _ = pump_event_tx.send(PumpEvent::Failed { count: 1, retryable: false, unauthorized: false, rate_limited: false,
                                        rejection: Some("Discarded an invalid failed write from a previous session".into()), ids: value["id"].as_str().map(|v| vec![v.to_owned()]).unwrap_or_default(), affected });
                                    pump_waker();
                                    continue;
                                }
                                let tx_id = value["id"].as_str().unwrap_or_default().to_owned();
                                if seqs.contains_key(&tx_id) { continue; }
                                seqs.insert(tx_id, row.seq);
                                // Re-sends batch like typing; the rows arrive
                                // ordered by seq.
                                sender.queue(value);
                            }
                            drop(seqs);
                            sender.resume();
                        }
                    }
                }
            })
            .expect("write pump thread");

        Pump {
            tx: msg_tx,
            events: event_rx,
        }
    }

    /// Queues one transaction; `structural` flushes immediately.
    pub fn queue(&self, value: Value, structural: bool) {
        let _ = self.tx.send(Msg::Tx { value, structural });
    }

    /// Re-sends every pending/failed queue row, in order.
    pub fn resend_pending(&self) {
        let _ = self.tx.send(Msg::ResendPending);
    }

    pub fn discard_pending(&self) {
        let _ = self.tx.send(Msg::DiscardPending);
    }

    pub fn events(&self) -> &Receiver<PumpEvent> {
        &self.events
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn pump_types_are_sendable() {
        fn assert_send<T: Send>() {}
        assert_send::<PumpEvent>();
        assert_send::<Msg>();
    }
}
