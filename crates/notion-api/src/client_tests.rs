//! Header building, retry behavior, kill switch, cookie capture.

use std::time::Duration;

use serde_json::json;

use super::client::{parse_retry_after, Client, USER_AGENT};
use super::error::Error;
use super::session::Session;
use super::transport::{fake, HttpRequest, HttpResponse, Method, Transport};

fn test_client() -> (Client, std::sync::Arc<fake::FakeTransport>) {
    let transport = std::sync::Arc::new(fake::FakeTransport::new());
    let session = Session::new("tok-1", "user-9");
    let client = Client::with_transport(
        session,
        "23.13.20261130.0654",
        Box::new(TransportShim(transport.clone())),
    );
    (client, transport)
}

// The FakeTransport is used through Box<dyn Transport>; wrap an Arc clone.
struct TransportShim(std::sync::Arc<fake::FakeTransport>);
impl Transport for TransportShim {
    fn send(&self, request: HttpRequest) -> Result<HttpResponse, Error> {
        self.0.send(request)
    }
}

fn get_header(req: &HttpRequest, name: &str) -> String {
    req.headers
        .iter()
        .find(|(k, _)| k.eq_ignore_ascii_case(name))
        .map(|(_, v)| v.clone())
        .unwrap_or_default()
}

#[test]
fn headers_match_spec_without_space() {
    let (client, t) = test_client();
    t.push_json(200, json!({}));

    client
        .post_json("getSpacesInitial", &json!({}), &[])
        .unwrap();

    let req = t.seen_at(0);
    assert_eq!(req.method, Method::Post);
    assert_eq!(req.url, "https://app.notion.com/api/v3/getSpacesInitial");
    assert_eq!(get_header(&req, "content-type"), "application/json");
    assert_eq!(get_header(&req, "cookie"), "token_v2=tok-1; notion_user_id=user-9");
    assert_eq!(
        get_header(&req, "notion-client-version"),
        "23.13.20261130.0654"
    );
    assert_eq!(get_header(&req, "notion-audit-log-platform"), "web");
    assert_eq!(get_header(&req, "x-notion-active-user-header"), "user-9");
    assert_eq!(get_header(&req, "origin"), "https://app.notion.com");
    assert_eq!(get_header(&req, "user-agent"), USER_AGENT);
    // Space headers only appear when a space is active.
    assert_eq!(get_header(&req, "x-notion-space-id"), "");
}

#[test]
fn headers_match_spec_with_space() {
    let (client, t) = test_client();
    client.set_space_id(Some("space-7".into()));
    t.push_json(200, json!({}));

    client
        .post_json("getSidebarSections", &json!({"spaceId": "space-7"}), &[])
        .unwrap();

    let req = t.seen_at(0);
    assert_eq!(get_header(&req, "x-notion-space-id"), "space-7");
    assert_eq!(get_header(&req, "x-notion-cell-hint"), "space-7");
    assert_eq!(
        get_header(&req, "x-notion-cell-hint-source"),
        "space-id-mapping"
    );
}

#[test]
fn unauthorized_on_401_and_403() {
    for status in [401u16, 403] {
        let (client, t) = test_client();
        t.push(status, Vec::new(), "{}");
        let err = client
            .post_json("getSpacesInitial", &json!({}), &[])
            .unwrap_err();
        assert!(matches!(err, Error::Unauthorized), "status {status}");
    }
}

#[test]
fn rate_limited_after_bounded_retries() {
    let (client, t) = test_client();
    // Four 429s in a row exhaust the budget of three retries.
    for _ in 0..4 {
        t.push(429, vec![("Retry-After".into(), "0".into())], "{}");
    }
    let result = client.post_json("getSpacesInitial", &json!({}), &[]);
    assert!(matches!(result, Err(Error::RateLimited)));
    assert_eq!(t.seen().len(), 4);

    // ...and a successful retry after one 429 works.
    let (client, t) = test_client();
    t.push(429, vec![("Retry-After".into(), "0".into())], "{}");
    t.push_json(200, json!({"ok": true}));
    let result = client.post_json("getSpacesInitial", &json!({}), &[]);
    assert_eq!(result.unwrap(), json!({"ok": true}));
    assert_eq!(t.seen().len(), 2);
}

#[test]
fn other_statuses_become_http_error() {
    let (client, t) = test_client();
    t.push(500, Vec::new(), "boom");
    let err = client
        .post_json("getSpacesInitial", &json!({}), &[])
        .unwrap_err();
    match err {
        Error::Http { status, body } => {
            assert_eq!(status, 500);
            assert_eq!(body, "boom");
        }
        other => panic!("wrong error {other:?}"),
    }
}

#[test]
fn read_only_blocks_writes_but_not_reads() {
    let (client, t) = test_client();
    client.set_read_only(true);
    t.push_json(200, json!({}));

    for endpoint in ["saveTransactionsFanout", "saveTransactionsMain", "setBookmarkMetadata"] {
        let err = client.post_json(endpoint, &json!({}), &[]).unwrap_err();
        assert!(matches!(err, Error::ReadOnly), "{endpoint}");
    }
    // Reads still work and no request left the client.
    assert!(t.seen().is_empty());
    client
        .post_json("getSpacesInitial", &json!({}), &[])
        .unwrap();
    assert_eq!(t.seen().len(), 1);
}

#[test]
fn set_cookie_token_renewal_is_captured_and_applied() {
    let (client, t) = test_client();
    t.push(
        200,
        vec![(
            "Set-Cookie".into(),
            "token_v2=tok-2; Domain=app.notion.com; Path=/; Expires=Wed, 30 Nov 2027 10:54:00 GMT".into(),
        )],
        "{}",
    );
    client
        .post_json("getSpacesInitial", &json!({}), &[])
        .unwrap();

    assert_eq!(client.renewed_token_v2().as_deref(), Some("tok-2"));
    assert_eq!(client.session().token_v2, "tok-2");
    // The renewal is visible to later requests without extra plumbing.
    t.push_json(200, json!({}));
    client
        .post_json("getSpacesInitial", &json!({}), &[])
        .unwrap();
    let req = t.seen_at(1);
    assert!(get_header(&req, "cookie").contains("token_v2=tok-2"));
}

#[test]
fn retry_after_parsing() {
    assert_eq!(parse_retry_after("3"), Some(Duration::from_secs(3)));
    assert_eq!(parse_retry_after(" 120 "), Some(Duration::from_secs(120)));
    assert_eq!(parse_retry_after("bogus"), None);
    // An HTTP-date in the future yields a plausible positive duration; the
    // exact second count depends on now, so only sanity-check the bounds.
    let d = parse_retry_after("Mon, 30 Nov 2099 10:54:00 GMT");
    assert!(d.is_some());
    let secs = d.unwrap().as_secs();
    assert!(secs > 0 && secs < 100 * 365 * 24 * 3600);
    // A date already in the past clamps to zero.
    assert_eq!(
        parse_retry_after("Mon, 30 Nov 1999 10:54:00 GMT"),
        Some(Duration::ZERO)
    );
}
