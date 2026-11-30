//! Scripted transport for tests (cfg(test) only). Never talks to the network.

use std::sync::Mutex;

use super::{HttpRequest, HttpResponse, Method, Transport};
use crate::Error;

/// Serves queued responses in order and records every request.
///
/// Each entry is a closure that inspects the request and produces the next
/// response; tests script 429s, fanout redirects, etc. here.
pub struct FakeTransport {
    pub requests: Mutex<Vec<HttpRequest>>,
    responders: Mutex<Vec<Box<dyn Fn(&HttpRequest) -> HttpResponse + Send + Sync>>>,
}

impl FakeTransport {
    pub fn new() -> FakeTransport {
        FakeTransport {
            requests: Mutex::new(Vec::new()),
            responders: Mutex::new(Vec::new()),
        }
    }

    /// Queues one response: always the given status/body, headers included.
    pub fn push(&self, status: u16, headers: Vec<(String, String)>, body: &str) {
        let body = body.to_string();
        self.push_fn(move |_| HttpResponse {
            status,
            headers: headers.clone(),
            body: body.clone().into_bytes(),
        });
    }

    /// Queues one JSON response.
    pub fn push_json(&self, status: u16, body: serde_json::Value) {
        self.push(status, Vec::new(), &body.to_string());
    }

    /// Queues a response computed from the incoming request.
    pub fn push_fn(&self, f: impl Fn(&HttpRequest) -> HttpResponse + Send + Sync + 'static) {
        self.responders.lock().unwrap().push(Box::new(f));
    }

    /// All requests seen so far, in order.
    pub fn seen(&self) -> Vec<HttpRequest> {
        self.requests.lock().unwrap().clone()
    }

    /// Nth request seen.
    pub fn seen_at(&self, i: usize) -> HttpRequest {
        self.seen()[i].clone()
    }
}

impl Default for FakeTransport {
    fn default() -> Self {
        Self::new()
    }
}

impl Transport for FakeTransport {
    fn send(&self, request: HttpRequest) -> Result<HttpResponse, Error> {
        self.requests.lock().unwrap().push(request.clone());
        let mut responders = self.responders.lock().unwrap();
        match responders.len() {
            0 => panic!("FakeTransport: no more scripted responses for {request:?}"),
            _ => {
                let r = responders.remove(0);
                Ok(r(&request))
            }
        }
    }
}

/// Convenience: a canned 200 JSON response.
pub fn ok_json(body: serde_json::Value) -> HttpResponse {
    HttpResponse {
        status: 200,
        headers: Vec::new(),
        body: body.to_string().into_bytes(),
    }
}

/// Builds a full URL as the client does (base + endpoint).
pub fn url_of(endpoint: &str) -> String {
    format!("{}{endpoint}", crate::BASE_URL)
}

/// Assert helper: header value of a fake-recorded request.
pub fn header_of(req: &HttpRequest, name: &str) -> Option<String> {
    let lower = name.to_ascii_lowercase();
    req.headers
        .iter()
        .find(|(k, _)| k.eq_ignore_ascii_case(&lower))
        .map(|(_, v)| v.clone())
}

/// Parse the JSON body of a recorded request.
pub fn body_of(req: &HttpRequest) -> serde_json::Value {
    serde_json::from_slice(req.body.as_deref().unwrap_or_default()).unwrap()
}

/// Method of a recorded request.
pub fn method_of(req: &HttpRequest) -> Method {
    req.method
}
