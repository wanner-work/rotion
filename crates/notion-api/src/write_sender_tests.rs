//! WriteSender batching tests (tiny interval + fake transport).

use std::sync::mpsc;
use std::sync::Arc;
use std::time::Duration;

use serde_json::{json, Value};

use super::AckFn;
use crate::client::Client;
use crate::error::Error;
use crate::session::Session;
use crate::transport::{fake, HttpRequest, HttpResponse, Transport};

struct Shim(Arc<fake::FakeTransport>);
impl Transport for Shim {
    fn send(&self, request: HttpRequest) -> Result<HttpResponse, Error> {
        self.0.send(request)
    }
}

struct AckCollector(mpsc::Sender<(Vec<Value>, Option<String>)>);
impl crate::write_sender::WriteAck for AckCollector {
    fn on_acked(&mut self, transactions: &[Value]) {
        self.0.send((transactions.to_vec(), None)).unwrap();
    }
    fn on_failed(&mut self, transactions: &[Value], error: &Error) {
        // Error is not Clone; the tests only need to identify the variant.
        self.0
            .send((transactions.to_vec(), Some(error.to_string())))
            .unwrap();
    }
}

/// (transactions, error description) as reported by the AckCollector.
type AckRx = mpsc::Receiver<(Vec<Value>, Option<String>)>;

fn setup(interval: Duration) -> (Arc<fake::FakeTransport>, Arc<Client>, super::WriteSender, AckRx) {
    let t = Arc::new(fake::FakeTransport::new());
    let client = Client::with_transport(
        Session::new("tok", "user-1"),
        "23.13.20261130.0654",
        Box::new(Shim(t.clone())),
    );
    client.set_space_id(Some("space-1".into()));
    let (ack_tx, ack_rx) = mpsc::channel();
    let client = Arc::new(client);
    let sender = super::WriteSender::with_interval(
        client.clone(),
        Box::new(AckCollector(ack_tx)),
        interval,
    );
    (t, client, sender, ack_rx)
}

#[test]
fn typing_transactions_batch_within_the_interval() {
    let (t, _client, sender, ack_rx) = setup(Duration::from_millis(120));
    t.push_json(200, json!({}));

    // Three keystroke transactions land inside one window...
    sender.queue(json!({"id": "t-1"}));
    sender.queue(json!({"id": "t-2"}));
    sender.queue(json!({"id": "t-3"}));

    let (acked, err) = ack_rx.recv_timeout(Duration::from_secs(5)).unwrap();
    assert!(err.is_none());
    assert_eq!(acked.len(), 3);

    // ...and leave as ONE request.
    let seen = t.seen();
    assert_eq!(seen.len(), 1);
    let body = fake::body_of(&seen[0]);
    assert_eq!(
        body["transactions"],
        json!([{"id": "t-1"}, {"id": "t-2"}, {"id": "t-3"}])
    );
    assert!(body["requestId"].as_str().unwrap().len() == 36);
    assert_eq!(fake::url_of("saveTransactionsFanout"), seen[0].url);
}

#[test]
fn structural_transaction_flushes_immediately() {
    let (t, _client, sender, ack_rx) = setup(Duration::from_millis(60_000));
    t.push_json(200, json!({}));

    sender.queue(json!({"id": "typing-1"}));
    // Enter is structural: the batch goes out without waiting 60 seconds.
    sender.queue_structural(json!({"id": "enter-1"}));

    let (acked, err) = ack_rx.recv_timeout(Duration::from_secs(5)).unwrap();
    assert!(err.is_none());
    assert_eq!(acked.len(), 2);
    assert_eq!(t.seen().len(), 1);
}

#[test]
fn explicit_flush_sends_now() {
    let (t, _client, sender, ack_rx) = setup(Duration::from_millis(60_000));
    t.push_json(200, json!({}));
    sender.queue(json!({"id": "t-1"}));
    sender.flush();
    let (acked, _) = ack_rx.recv_timeout(Duration::from_secs(5)).unwrap();
    assert_eq!(acked.len(), 1);
    assert_eq!(t.seen().len(), 1);
}

#[test]
fn failures_are_reported_with_the_batch() {
    let (t, _client, sender, ack_rx) = setup(Duration::from_millis(80));
    t.push(401, Vec::new(), "{}");

    sender.queue(json!({"id": "t-1"}));
    let (acked, err) = ack_rx.recv_timeout(Duration::from_secs(5)).unwrap();
    assert_eq!(acked.len(), 1);
    assert!(err.unwrap_or_default().contains("unauthorized"));
}

#[test]
fn read_only_kill_switch_reports_batches_as_failed() {
    let (t, client, sender, ack_rx) = setup(Duration::from_millis(80));
    client.set_read_only(true);
    sender.queue(json!({"id": "t-1"}));
    let (acked, err) = ack_rx.recv_timeout(Duration::from_secs(5)).unwrap();
    assert_eq!(acked.len(), 1);
    assert!(err.unwrap_or_default().contains("read-only"));
    // Nothing left the client.
    assert!(t.seen().is_empty());
}

#[test]
fn ack_fn_adapter_works_for_closures() {
    let (tx, rx) = mpsc::channel();
    let client = Arc::new(Client::new(Session::new("x", "y"), "v"));
    let sender = super::WriteSender::with_interval(
        client,
        Box::new(AckFn(move |txs: &[Value], _err| {
            tx.send(txs.len()).unwrap();
        })),
        Duration::from_millis(10),
    );
    sender.queue(json!({"id": "1"}));
    assert_eq!(rx.recv_timeout(Duration::from_secs(5)).unwrap(), 1);
    drop(sender);
}

#[test]
fn dropping_the_sender_flushes_the_last_batch() {
    let (t, _client, sender, ack_rx) = setup(Duration::from_millis(60_000));
    t.push_json(200, json!({}));
    sender.queue(json!({"id": "final"}));
    drop(sender);
    let (acked, err) = ack_rx.recv_timeout(Duration::from_secs(5)).unwrap();
    assert!(err.is_none());
    assert_eq!(acked.len(), 1);
    assert_eq!(t.seen().len(), 1);
}
