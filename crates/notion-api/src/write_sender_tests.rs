//! WriteSender batching tests (tiny interval + fake transport).

use std::sync::Arc;
use std::sync::mpsc;
use std::time::Duration;

use serde_json::{Value, json};

use super::AckFn;
use crate::client::Client;
use crate::error::Error;
use crate::session::Session;
use crate::transport::{HttpRequest, HttpResponse, Transport, fake};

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

fn setup(
    interval: Duration,
) -> (
    Arc<fake::FakeTransport>,
    Arc<Client>,
    super::WriteSender,
    AckRx,
) {
    let t = Arc::new(fake::FakeTransport::new());
    let client = Client::with_transport(
        Session::new("tok", "user-1"),
        "23.13.20261130.0654",
        Box::new(Shim(t.clone())),
    );
    client.set_space_id(Some("space-1".into()));
    let (ack_tx, ack_rx) = mpsc::channel();
    let client = Arc::new(client);
    let sender =
        super::WriteSender::with_interval(client.clone(), Box::new(AckCollector(ack_tx)), interval);
    (t, client, sender, ack_rx)
}

#[test]
fn typing_transactions_batch_within_the_interval() {
    let (t, _client, sender, ack_rx) = setup(Duration::from_millis(120));
    t.push_json(200, json!({}));

    // Three keystroke transactions land inside one window...
    sender.queue(json!({"id": "t-1", "spaceId": "space-1"}));
    sender.queue(json!({"id": "t-2", "spaceId": "space-1"}));
    sender.queue(json!({"id": "t-3", "spaceId": "space-1"}));

    let (acked, err) = ack_rx.recv_timeout(Duration::from_secs(5)).unwrap();
    assert!(err.is_none());
    assert_eq!(acked.len(), 3);

    // ...and leave as ONE request.
    let seen = t.seen();
    assert_eq!(seen.len(), 1);
    let body = fake::body_of(&seen[0]);
    assert_eq!(
        body["transactions"],
        json!([{"id": "t-1", "spaceId": "space-1"}, {"id": "t-2", "spaceId": "space-1"}, {"id": "t-3", "spaceId": "space-1"}])
    );
    assert!(body["requestId"].as_str().unwrap().len() == 36);
    assert_eq!(fake::url_of("saveTransactionsFanout"), seen[0].url);
}

#[test]
fn structural_transaction_flushes_immediately() {
    let (t, _client, sender, ack_rx) = setup(Duration::from_millis(60_000));
    t.push_json(200, json!({}));
    t.push_json(200, json!({}));

    sender.queue(json!({"id": "typing-1", "spaceId": "space-1"}));
    // Enter is structural: the batch goes out without waiting 60 seconds.
    sender.queue_structural(json!({"id": "enter-1", "spaceId": "space-1"}));

    let (acked, err) = ack_rx.recv_timeout(Duration::from_secs(5)).unwrap();
    assert!(err.is_none());
    assert_eq!(acked.len(), 1);
    let (acked, err) = ack_rx.recv_timeout(Duration::from_secs(5)).unwrap();
    assert!(err.is_none());
    assert_eq!(acked.len(), 1);
    assert_eq!(t.seen().len(), 2);
}

#[test]
fn explicit_flush_sends_now() {
    let (t, _client, sender, ack_rx) = setup(Duration::from_millis(60_000));
    t.push_json(200, json!({}));
    sender.queue(json!({"id": "t-1", "spaceId": "space-1"}));
    sender.flush();
    let (acked, _) = ack_rx.recv_timeout(Duration::from_secs(5)).unwrap();
    assert_eq!(acked.len(), 1);
    assert_eq!(t.seen().len(), 1);
}

#[test]
fn failures_are_reported_with_the_batch() {
    let (t, _client, sender, ack_rx) = setup(Duration::from_millis(80));
    t.push(401, Vec::new(), "{}");

    sender.queue(json!({"id": "t-1", "spaceId": "space-1"}));
    let (acked, err) = ack_rx.recv_timeout(Duration::from_secs(5)).unwrap();
    assert_eq!(acked.len(), 1);
    assert!(err.unwrap_or_default().contains("unauthorized"));
}

#[test]
fn read_only_kill_switch_pauses_batches() {
    let (t, client, sender, ack_rx) = setup(Duration::from_millis(80));
    client.set_read_only(true);
    sender.queue(json!({"id": "t-1", "spaceId": "space-1"}));
    assert!(ack_rx.recv_timeout(Duration::from_millis(200)).is_err());
    // Nothing left the client.
    assert!(t.seen().is_empty());
}

#[test]
fn ack_fn_adapter_works_for_closures() {
    let (tx, rx) = mpsc::channel();
    let transport = Arc::new(fake::FakeTransport::new());
    transport.push_json(200, json!({}));
    let client = Arc::new(Client::with_transport(Session::new("x", "y"), "v", Box::new(Shim(transport))));
    let sender = super::WriteSender::with_interval(
        client,
        Box::new(AckFn(move |txs: &[Value], _err| {
            tx.send(txs.len()).unwrap();
        })),
        Duration::from_millis(10),
    );
    sender.queue(json!({"id": "1", "spaceId": "space-1"}));
    assert_eq!(rx.recv_timeout(Duration::from_secs(5)).unwrap(), 1);
    drop(sender);
}

#[test]
fn dropping_the_sender_flushes_the_last_batch() {
    let (t, _client, sender, ack_rx) = setup(Duration::from_millis(60_000));
    t.push_json(200, json!({}));
    sender.queue(json!({"id": "final", "spaceId": "space-1"}));
    drop(sender);
    let (acked, err) = ack_rx.recv_timeout(Duration::from_secs(5)).unwrap();
    assert!(err.is_none());
    assert_eq!(acked.len(), 1);
    assert_eq!(t.seen().len(), 1);
}

#[test]
fn batches_are_routed_by_transaction_space() {
    let (t, _client, sender, rx) = setup(Duration::from_millis(60_000));
    t.push_json(200, json!({}));
    t.push_json(200, json!({}));
    sender.queue(json!({"id":"a", "spaceId":"space-a"}));
    sender.queue_structural(json!({"id":"b", "spaceId":"space-b"}));
    rx.recv_timeout(Duration::from_secs(5)).unwrap();
    rx.recv_timeout(Duration::from_secs(5)).unwrap();
    let requests = t.seen();
    assert_eq!(
        fake::header_of(&requests[0], "x-notion-space-id").as_deref(),
        Some("space-a")
    );
    assert_eq!(
        fake::header_of(&requests[1], "x-notion-space-id").as_deref(),
        Some("space-b")
    );
    assert_eq!(fake::header_of(&requests[0], "x-notion-cell-hint"), None);
}

#[test]
fn permanent_server_error_is_classified() {
    let e = Error::Http { status: 500, body: json!({"name":"CrdtAssertionError", "retryable":false, "debugMessage":"bad id", "errorId":"err-1"}).to_string() };
    assert_eq!(e.rejection_message().as_deref(), Some("bad id"));
    let e = Error::Http {
        status: 500,
        body: "{}".into(),
    };
    assert_eq!(e.rejection_message(), None);
}

#[derive(Default)]
struct RuleState {
    online: std::sync::atomic::AtomicBool,
    created: std::sync::atomic::AtomicBool,
    text: std::sync::Mutex<String>,
    requests: std::sync::Mutex<Vec<Vec<String>>>,
    oversized: std::sync::atomic::AtomicUsize,
}
struct Rules(Arc<RuleState>);
impl Transport for Rules {
    fn send(&self, request: HttpRequest) -> Result<HttpResponse, Error> {
        use std::sync::atomic::Ordering;
        if !self.0.online.load(Ordering::SeqCst) { return Err(Error::Network("offline".into())); }
        let bytes = request.body.unwrap_or_default();
        if bytes.len() > 1500 {
            self.0.oversized.fetch_add(1, Ordering::SeqCst);
            return Ok(HttpResponse { status: 413, headers: vec![], body: b"{}".to_vec() });
        }
        let value: Value = serde_json::from_slice(&bytes).unwrap();
        let txs = value["transactions"].as_array().unwrap();
        self.0.requests.lock().unwrap().push(txs.iter().map(|v| v["id"].as_str().unwrap().to_owned()).collect());
        for tx in txs {
            for op in tx["operations"].as_array().into_iter().flatten() {
                if op["command"] == "set" && op["pointer"]["id"] == "new-page" {
                    self.0.created.store(true, Ordering::SeqCst);
                }
                if op["command"] == "insertText" && op["pointer"]["id"] == "new-page" {
                    if !self.0.created.load(Ordering::SeqCst) {
                        return Ok(HttpResponse { status: 400, headers: vec![], body: json!({"isNotionError":true,"name":"ValidationError","debugMessage":"Unsaved transactions: Block for text operation is missing.","retryable":false}).to_string().into_bytes() });
                    }
                    self.0.text.lock().unwrap().push_str(op["args"]["content"].as_str().unwrap());
                }
            }
        }
        Ok(HttpResponse { status: 200, headers: vec![], body: b"{}".to_vec() })
    }
}

#[test]
fn serialized_create_typing_413_and_offline_recovery() {
    use std::sync::atomic::Ordering;
    let server = Arc::new(RuleState::default());
    let client = Arc::new(Client::with_transport(Session::new("token", "user"), "v", Box::new(Rules(server.clone()))));
    let (ack_tx, ack_rx) = mpsc::channel();
    let sender = super::WriteSender::with_interval(client, Box::new(AckCollector(ack_tx)), Duration::from_millis(30));
    let create = json!({"id":"create","spaceId":"space-1","operations":[{"command":"set","pointer":{"table":"block","id":"new-page"}}]});
    sender.queue_structural(create);
    let (_, error) = ack_rx.recv_timeout(Duration::from_secs(3)).unwrap();
    assert!(error.unwrap().contains("network"));
    for i in 0..30 {
        sender.queue(json!({"id":format!("t-{i}"),"spaceId":"space-1","padding":"x".repeat(150),"operations":[{"command":"insertText","pointer":{"table":"block","id":"new-page"},"args":{"content":"x"}}]}));
    }
    server.online.store(true, Ordering::SeqCst);
    sender.resume();
    let mut count = 0;
    while count < 31 {
        let (acked, error) = ack_rx.recv_timeout(Duration::from_secs(5)).unwrap();
        assert!(error.is_none(), "{error:?}");
        count += acked.len();
    }
    assert_eq!(*server.text.lock().unwrap(), "x".repeat(30));
    assert!(server.oversized.load(Ordering::SeqCst) > 0);
    let ids: Vec<String> = server.requests.lock().unwrap().iter().flatten().cloned().collect();
    assert_eq!(ids[0], "create");
    assert_eq!(ids[1..], (0..30).map(|i| format!("t-{i}")).collect::<Vec<_>>());
}

#[test]
fn rejection_drops_dependents_but_continues_unrelated_transactions() {
    let (transport, _client, sender, rx) = setup(Duration::from_millis(60_000));
    transport.push_json(400, json!({"isNotionError":true,"name":"ValidationError","retryable":false,"debugMessage":"bad create"}));
    transport.push_json(200, json!({}));
    sender.queue_structural(json!({"id":"create","spaceId":"space-1","operations":[{"command":"set","pointer":{"table":"block","id":"bad"}}]}));
    sender.queue(json!({"id":"dependent","spaceId":"space-1","operations":[{"command":"insertText","pointer":{"table":"block","id":"bad"}}]}));
    sender.queue_structural(json!({"id":"unrelated","spaceId":"space-1","operations":[{"command":"update","pointer":{"table":"block","id":"good"}}]}));
    let (first, error) = rx.recv_timeout(Duration::from_secs(5)).unwrap();
    assert_eq!(first[0]["id"], "create"); assert!(error.is_some());
    let (second, error) = rx.recv_timeout(Duration::from_secs(5)).unwrap();
    assert_eq!(second[0]["id"], "dependent"); assert!(error.is_some());
    let (third, error) = rx.recv_timeout(Duration::from_secs(5)).unwrap();
    assert_eq!(third[0]["id"], "unrelated"); assert!(error.is_none());
    assert_eq!(transport.seen().len(), 2);
}

#[test]
fn large_recovered_queue_is_bounded_and_drains_in_order() {
    let (transport, _client, sender, rx) = setup(Duration::from_millis(60_000));
    for _ in 0..3 { transport.push_json(200, json!({})); }
    for i in 0..120 { sender.queue(json!({"id":format!("t-{i}"),"spaceId":"space-1"})); }
    sender.flush();
    let mut count = 0;
    while count < 120 { let (txs, error) = rx.recv_timeout(Duration::from_secs(5)).unwrap(); assert!(error.is_none()); count += txs.len(); }
    let requests = transport.seen();
    assert_eq!(requests.len(), 3);
    let ids: Vec<String> = requests.iter().flat_map(|r| fake::body_of(r)["transactions"].as_array().unwrap().iter().map(|v| v["id"].as_str().unwrap().to_owned()).collect::<Vec<_>>()).collect();
    assert_eq!(ids, (0..120).map(|i| format!("t-{i}")).collect::<Vec<_>>());
    assert!(requests.iter().all(|r| fake::body_of(r)["transactions"].as_array().unwrap().len() <= 50 && r.body.as_ref().unwrap().len() <= 200_000));
}

#[test]
fn split_batch_retries_only_the_unacknowledged_suffix() {
    let (transport, _client, sender, rx) = setup(Duration::from_millis(60_000));
    transport.push_json(413, json!({}));
    transport.push_json(200, json!({}));
    transport.push_json(503, json!({}));
    transport.push_json(200, json!({}));
    for i in 0..4 { sender.queue(json!({"id":format!("t-{i}"),"spaceId":"space-1"})); }
    sender.flush();
    let (first, error) = rx.recv_timeout(Duration::from_secs(5)).unwrap();
    assert!(error.is_none()); assert_eq!(first.len(), 2);
    let (failed, error) = rx.recv_timeout(Duration::from_secs(5)).unwrap();
    assert!(error.is_some()); assert_eq!(failed.len(), 2);
    sender.resume();
    let (last, error) = rx.recv_timeout(Duration::from_secs(5)).unwrap();
    assert!(error.is_none()); assert_eq!(last.len(), 2);
    let calls = transport.seen();
    assert_eq!(fake::body_of(&calls[3])["transactions"], json!([{"id":"t-2","spaceId":"space-1"},{"id":"t-3","spaceId":"space-1"}]));
}
