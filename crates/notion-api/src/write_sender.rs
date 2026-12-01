//! WriteSender: the Notion-style write batching loop.
//!
//! The web client queues one transaction per keystroke and sends a request
//! with all pending transactions roughly every 750 ms; structural actions
//! (Enter, Backspace, Tab, ...) go out immediately (capture 02-type-hello
//! and SUMMARY.md "Batching wie Notion").
//!
//! This loop is storage-independent: whether a transaction is persisted
//! locally is the caller's business. Acked/failed batches are reported
//! through the WriteAck trait; on failure the caller decides whether to
//! re-queue (the persistent write queue lives in notion-store).

use std::sync::Arc;
use std::time::Duration;

use crossbeam_channel::{Receiver, Sender, unbounded};
use serde_json::Value;

use crate::bodies::transactions_envelope;
use crate::client::Client;
use crate::error::Error;

/// The batching window the web client uses (~700-800 ms).
pub const BATCH_INTERVAL: Duration = Duration::from_millis(750);

/// Reports the outcome of a batched send. Runs on the sender thread:
/// keep it quick, marshal elsewhere if heavier work is needed.
pub trait WriteAck: Send + 'static {
    /// The batch was accepted by saveTransactionsFanout (200 {}).
    fn on_acked(&mut self, transactions: &[Value]);
    /// The batch failed; 'transactions' is the exact batch slice.
    fn on_failed(&mut self, transactions: &[Value], error: &Error);
}

/// Adapter so closures can implement WriteAck.
pub struct AckFn<F: FnMut(&[Value], Option<&Error>) + Send + 'static>(pub F);

impl<F: FnMut(&[Value], Option<&Error>) + Send + 'static> WriteAck for AckFn<F> {
    fn on_acked(&mut self, transactions: &[Value]) {
        (self.0)(transactions, None)
    }
    fn on_failed(&mut self, transactions: &[Value], error: &Error) {
        (self.0)(transactions, Some(error))
    }
}

enum Msg {
    /// Queue a transaction; 'true' marks structural (flush immediately).
    Transaction(Value, bool),
    /// Flush everything queued right now.
    Flush,
}

/// The batching write loop bound to one Client. Clone the Arc and keep it
/// on the UI side; the loop itself runs on its own thread.
pub struct WriteSender {
    tx: Option<Sender<Msg>>,
    handle: Option<std::thread::JoinHandle<()>>,
}

impl WriteSender {
    /// Batching loop with the default ~750 ms interval.
    pub fn new(client: Arc<Client>, ack: Box<dyn WriteAck>) -> WriteSender {
        WriteSender::with_interval(client, ack, BATCH_INTERVAL)
    }

    /// Batching loop with a custom interval (tests use small values).
    pub fn with_interval(
        client: Arc<Client>,
        ack: Box<dyn WriteAck>,
        interval: Duration,
    ) -> WriteSender {
        let (tx, rx) = unbounded::<Msg>();
        let handle = std::thread::spawn(move || {
            write_loop(client, ack, rx, interval);
        });
        WriteSender {
            tx: Some(tx),
            handle: Some(handle),
        }
    }

    fn tx(&self) -> Option<&Sender<Msg>> {
        self.tx.as_ref()
    }

    /// Queues a normal transaction (typing). Sent with the next batch, at
    /// the latest one interval after the first queued transaction.
    pub fn queue(&self, transaction: Value) {
        if let Some(tx) = self.tx() {
            let _ = tx.send(Msg::Transaction(transaction, false));
        }
    }

    /// Queues a structural transaction (Enter/Backspace/Tab/...).
    /// Flushes immediately, exactly like the web client.
    pub fn queue_structural(&self, transaction: Value) {
        if let Some(tx) = self.tx() {
            let _ = tx.send(Msg::Transaction(transaction, true));
        }
    }

    /// Forces the queued transactions out now.
    pub fn flush(&self) {
        if let Some(tx) = self.tx() {
            let _ = tx.send(Msg::Flush);
        }
    }
}

impl Drop for WriteSender {
    fn drop(&mut self) {
        // Dropping the sender closes the channel; the loop drains what is
        // left and joins.
        self.tx.take();
        if let Some(handle) = self.handle.take() {
            let _ = handle.join();
        }
    }
}

fn write_loop(
    client: Arc<Client>,
    mut ack: Box<dyn WriteAck>,
    rx: Receiver<Msg>,
    interval: Duration,
) {
    let mut batch: Vec<Value> = Vec::new();
    let mut flush_now = false;
    loop {
        if !batch.is_empty() && !flush_now {
            // A batch is open: collect for up to one interval, then send.
            match rx.recv_timeout(interval) {
                Ok(Msg::Transaction(v, structural)) => {
                    batch.push(v);
                    flush_now = structural;
                }
                Ok(Msg::Flush) => flush_now = true,
                Err(crossbeam_channel::RecvTimeoutError::Timeout) => flush_now = true,
                Err(crossbeam_channel::RecvTimeoutError::Disconnected) => break,
            }
        } else {
            // Idle: block until something arrives. A structural first item
            // goes out immediately.
            match rx.recv() {
                Ok(Msg::Transaction(v, structural)) => {
                    batch.push(v);
                    flush_now = structural;
                }
                Ok(Msg::Flush) => {} // nothing queued: no-op
                Err(_) => break,
            }
        }
        if !batch.is_empty() && flush_now {
            send_batch(&client, &mut ack, &mut batch);
            flush_now = false;
        }
    }
    // Shutdown: flush anything still buffered.
    while let Ok(msg) = rx.try_recv() {
        if let Msg::Transaction(v, _) = msg {
            batch.push(v);
        }
    }
    send_batch(&client, &mut ack, &mut batch);
}

fn send_batch(client: &Arc<Client>, ack: &mut Box<dyn WriteAck>, batch: &mut Vec<Value>) {
    if batch.is_empty() {
        return;
    }
    let transactions = std::mem::take(batch);
    // A paused queue remains durable in the caller's store. Never turn the
    // kill switch itself into another failure/retry loop.
    if client.is_read_only() {
        return;
    }
    // Preserve order, including when the user switches between workspaces.
    let mut start = 0;
    while start < transactions.len() {
        let space = transactions[start]["spaceId"].as_str();
        let mut end = start + 1;
        while end < transactions.len() && transactions[end]["spaceId"].as_str() == space {
            end += 1;
        }
        let group = &transactions[start..end];
        match client.save_transactions_fanout(transactions_envelope(group.to_vec())) {
            Ok(_) => ack.on_acked(group),
            Err(e) if group.len() > 1 && e.rejection_message().is_some() => {
                // Isolate the offending transaction so unrelated edits survive.
                for tx in group {
                    let one = std::slice::from_ref(tx);
                    match client.save_transactions_fanout(transactions_envelope(one.to_vec())) {
                        Ok(_) => ack.on_acked(one),
                        Err(error) => ack.on_failed(one, &error),
                    }
                }
            }
            Err(e) => ack.on_failed(group, &e),
        }
        start = end;
    }
}

#[cfg(test)]
#[path = "write_sender_tests.rs"]
mod tests;
