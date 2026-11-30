//! Client-version extraction tests against a fake transport.

use super::{extract_client_version, fetch_client_version_with};
use crate::transport::{HttpRequest, HttpResponse, Transport};

struct Canned(Vec<HttpResponse>);
impl Transport for Canned {
    fn send(&self, _request: HttpRequest) -> Result<HttpResponse, crate::Error> {
        Ok(self.0.first().cloned().unwrap())
    }
}

#[test]
fn extracts_plain_json_pattern() {
    let html = r#"<html> window.config = {"clientVersion":"23.13.20261130.0654"} </html>"#;
    assert_eq!(
        extract_client_version(html).as_deref(),
        Some("23.13.20261130.0654")
    );
}

#[test]
fn extracts_escaped_pattern_from_bundled_js() {
    let js = "window.__init = {\"clientVersion\":\"23.99.20991231.0102\"}";
    assert_eq!(
        extract_client_version(js).as_deref(),
        Some("23.99.20991231.0102")
    );
}

#[test]
fn extracts_with_whitespace() {
    let text = r#"clientVersion:  "23.13.20261130.0654""#;
    assert_eq!(
        extract_client_version(text).as_deref(),
        Some("23.13.20261130.0654")
    );
}

#[test]
fn no_version_yields_none() {
    assert!(extract_client_version("<html>hello</html>").is_none());
}

#[test]
fn falls_back_when_transport_fails() {
    struct Failing;
    impl Transport for Failing {
        fn send(&self, _request: HttpRequest) -> Result<HttpResponse, crate::Error> {
            Err(crate::Error::Network("down".into()))
        }
    }
    assert_eq!(
        fetch_client_version_with(&Failing),
        crate::client::FALLBACK_CLIENT_VERSION
    );
}

#[test]
fn finds_version_in_followed_script() {
    // The HTML has no version but references a script that does.
    struct Scripted;
    impl Transport for Scripted {
        fn send(&self, request: HttpRequest) -> Result<HttpResponse, crate::Error> {
            if request.url.ends_with("/") && request.url.starts_with("https://app.notion.com") {
                Ok(HttpResponse {
                    status: 200,
                    headers: vec![],
                    body: br#"<html><script src="/app-bundle.js"></script></html>"#.to_vec(),
                })
            } else if request.url.ends_with("app-bundle.js") {
                Ok(HttpResponse {
                    status: 200,
                    headers: vec![],
                    body: br#"CONFIG={clientVersion:"23.13.20991101.0102"}"#.to_vec(),
                })
            } else {
                Err(crate::Error::Network("unexpected url".into()))
            }
        }
    }
    assert_eq!(
        fetch_client_version_with(&Scripted),
        "23.13.20991101.0102"
    );
}

#[test]
fn inline_version_wins_without_following_scripts() {
    let canned = Canned(vec![HttpResponse {
        status: 200,
        headers: vec![],
        body: br#"<script>var v = "clientVersion":"23.13.20261130.0654";</script>"#.to_vec(),
    }]);
    assert_eq!(
        fetch_client_version_with(&canned),
        "23.13.20261130.0654"
    );
}
