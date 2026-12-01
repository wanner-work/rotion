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
    Resume,
    Discard,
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
            // Recovered queue rows have no structural flag; creates must
            // still be acknowledged before a dependent text request.
            let creates = transaction["operations"].as_array().into_iter().flatten()
                .any(|op| op["command"] == "set" && op["pointer"]["table"] == "block");
            let _ = tx.send(Msg::Transaction(transaction, creates));
        }
    }

    /// Queues a structural transaction (Enter/Backspace/Tab/...).
    /// Flushes immediately, exactly like the web client.
    pub fn queue_structural(&self, transaction: Value) {
        if let Some(tx) = self.tx() {
            let _ = tx.send(Msg::Transaction(transaction, true));
        }
    }

    /// Resume a paused sender after its durable queue is ready.
    pub fn resume(&self) {
        if let Some(tx) = self.tx() { let _ = tx.send(Msg::Resume); }
    }

    /// Drop buffered requests after the durable queue is explicitly discarded.
    pub fn discard(&self) {
        if let Some(tx) = self.tx() { let _ = tx.send(Msg::Discard); }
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

const MAX_BATCH_COUNT: usize = 50;
const MAX_BATCH_BYTES: usize = 200_000;

fn write_loop(client: Arc<Client>, mut ack: Box<dyn WriteAck>, rx: Receiver<Msg>, interval: Duration) {
    use std::collections::VecDeque;
    let mut pending: VecDeque<(Value, bool)> = VecDeque::new();
    let mut paused = false;
    let mut force = false;
    let mut deadline = None;
    let mut rejected_creates = std::collections::HashSet::<String>::new();
    loop {
        let msg = if paused || pending.is_empty() {
            rx.recv().ok()
        } else if force || pending.front().is_some_and(|(_, structural)| *structural) {
            None
        } else {
            let until = *deadline.get_or_insert_with(|| std::time::Instant::now() + interval);
            match rx.recv_timeout(until.saturating_duration_since(std::time::Instant::now())) {
                Ok(msg) => Some(msg),
                Err(crossbeam_channel::RecvTimeoutError::Timeout) => None,
                Err(crossbeam_channel::RecvTimeoutError::Disconnected) => { force = true; None }
            }
        };
        if let Some(msg) = msg {
            match msg {
                Msg::Transaction(v, structural) => { pending.push_back((v, structural)); force |= structural && !paused; }
                Msg::Flush => force = true,
                Msg::Resume => { paused = false; force = true; deadline = None; }
                Msg::Discard => { pending.clear(); force = false; deadline = None; }
            }
        } else if paused || pending.is_empty() {
            break;
        } else {
            force = true;
        }
        if !paused && force && !pending.is_empty() {
            let space = pending.front().and_then(|(tx, _)| tx["spaceId"].as_str()).map(str::to_owned);
            let first_structural = pending.front().is_some_and(|(_, structural)| *structural);
            let mut batch = Vec::new();
            let mut bytes = 128usize;
            while let Some((value, structural)) = pending.front() {
                if !batch.is_empty() && (first_structural || *structural || value["spaceId"].as_str() != space.as_deref() || batch.len() >= MAX_BATCH_COUNT) { break; }
                let size = serde_json::to_vec(value).map_or(MAX_BATCH_BYTES + 1, |v| v.len() + 1);
                if !batch.is_empty() && bytes.saturating_add(size) > MAX_BATCH_BYTES { break; }
                bytes = bytes.saturating_add(size);
                batch.push(pending.pop_front().expect("front exists"));
            }
            let consumed = if client.is_read_only() { 0 } else {
                send_ordered(&client, &mut ack, &batch.iter().map(|(v, _)| v.clone()).collect::<Vec<_>>(), &mut rejected_creates)
            };
            if consumed < batch.len() {
                for item in batch.into_iter().skip(consumed).rev() { pending.push_front(item); }
                paused = true;
            }
            force = !pending.is_empty() && !paused;
            deadline = None;
        }
    }
}

/// Recursively isolate oversized or rejected batches, preserving their order.
/// Returns the consumed prefix length; no later transaction is sent on failure.
fn send_ordered(client: &Client, ack: &mut Box<dyn WriteAck>, transactions: &[Value], rejected: &mut std::collections::HashSet<String>) -> usize {
    if transactions.is_empty() { return 0; }
    fn references(value: &Value, rejected: &std::collections::HashSet<String>) -> bool {
        match value { Value::String(s) => rejected.contains(s), Value::Array(a) => a.iter().any(|v| references(v, rejected)),
            Value::Object(o) => o.values().any(|v| references(v, rejected)), _ => false }
    }
    if transactions.iter().any(|tx| references(tx, rejected)) {
        if transactions.len() > 1 {
            let first = send_ordered(client, ack, &transactions[..1], rejected);
            return if first == 0 { 0 } else { first + send_ordered(client, ack, &transactions[1..], rejected) };
        }
        let error = Error::Http { status: 400, body: serde_json::json!({"name":"ValidationError","debugMessage":"A change depended on a page that could not be created"}).to_string() };
        ack.on_failed(transactions, &error);
        return 1;
    }
    match client.save_transactions_fanout(transactions_envelope(transactions.to_vec())) {
        Ok(_) => { ack.on_acked(transactions); transactions.len() }
        Err(e) if transactions.len() > 1 && (matches!(&e, Error::Http { status: 413, .. }) || e.rejection_message().is_some()) => {
            let middle = transactions.len() / 2;
            // Send one by one after a structured rejection: the server's
            // failed envelope does not identify the offending operation.
            let first = send_ordered(client, ack, &transactions[..middle], rejected);
            if first < middle { first } else { first + send_ordered(client, ack, &transactions[middle..], rejected) }
        }
        Err(e) if e.rejection_message().is_some() || matches!(&e, Error::Http { status: 413, .. }) => {
            for tx in transactions {
                for op in tx["operations"].as_array().into_iter().flatten() {
                    if op["command"] == "set" && op["pointer"]["table"] == "block" {
                        if let Some(id) = op["pointer"]["id"].as_str() { rejected.insert(id.to_owned()); }
                    }
                }
            }
            ack.on_failed(transactions, &e);
            transactions.len()
        }
        Err(e) => { ack.on_failed(transactions, &e); 0 }
    }
}

#[cfg(test)]
#[path = "write_sender_tests.rs"]
mod tests;
