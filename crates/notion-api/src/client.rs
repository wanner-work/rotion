//! The blocking Notion API client.
//!
//! Owns the session, the active workspace (space id) and the read-only kill
//! switch, and runs every endpoint through the Transport with the exact
//! header set the web client sends (spec 3.3 + capture 21-headers).
//!
//! All methods block; call them from worker threads (see worker.rs).

use std::sync::atomic::{AtomicBool, AtomicU64, Ordering};
use std::sync::{Arc, Mutex};
use std::time::Duration;

use serde_json::Value;

use crate::error::Error;
use crate::session::Session;
use crate::transport::{HttpRequest, HttpResponse, Method, Transport, UreqTransport};

/// Base URL of the internal API (all endpoints are POSTs below this).
pub const BASE_URL: &str = "https://app.notion.com/api/v3/";
/// Origin header value sent with every API request.
pub const ORIGIN: &str = "https://app.notion.com";
/// Browser-like Chrome/macOS user agent; mandatory since 08/2026 (spec 3.3).
pub const USER_AGENT: &str = "Mozilla/5.0 (Macintosh; Intel Mac OS X 10_15_7)     AppleWebKit/537.36 (KHTML, like Gecko) Chrome/141.0.0.0 Safari/537.36";
/// Client version used when fetching the real one failed (spec 3.5).
pub const FALLBACK_CLIENT_VERSION: &str = "23.13.20261130.0654";

/// Endpoints that mutate records; blocked when the kill switch is on.
pub(crate) const WRITE_ENDPOINTS: &[&str] = &[
    "saveTransactionsFanout",
    "saveTransactionsMain",
    "setBookmarkMetadata",
    "getUploadSpaceFileUrl",
];

const MAX_429_RETRIES: u32 = 3;
/// Longest we ever sleep between retries, even if Retry-After says more.
const MAX_RETRY_SLEEP: Duration = Duration::from_secs(5);
const BASE_BACKOFF: Duration = Duration::from_millis(500);

/// Parses a Retry-After header value (integer seconds, or an HTTP-date).
/// Returns None when unparseable.
pub fn parse_retry_after(value: &str) -> Option<Duration> {
    let trimmed = value.trim();
    if let Ok(secs) = trimmed.parse::<u64>() {
        return Some(Duration::from_secs(secs));
    }
    // Retry-After: <http-date> (rare in practice). Approximate to now.
    if let Some(date) = httpdate_to_unix(trimmed) {
        let now = std::time::SystemTime::now()
            .duration_since(std::time::UNIX_EPOCH)
            .ok()?
            .as_secs() as i64;
        return Some(Duration::from_secs((date - now).max(0) as u64));
    }
    None
}

/// Minimal RFC 7231 date parser (IMF-fixdate: "Mon, 30 Nov 2026 10:54:00 GMT").
fn httpdate_to_unix(value: &str) -> Option<i64> {
    let parts: Vec<&str> = value.split_whitespace().collect();
    if parts.len() < 5 {
        return None;
    }
    let day: i64 = parts[1].parse().ok()?;
    const MONTHS: [&str; 12] = [
        "Jan", "Feb", "Mar", "Apr", "May", "Jun", "Jul", "Aug", "Sep", "Oct", "Nov", "Dec",
    ];
    let month = MONTHS.iter().position(|m| *m == parts[2])? as i64 + 1;
    let year: i64 = parts[3].parse().ok()?;
    let hms: Vec<i64> = parts[4].split(':').filter_map(|p| p.parse().ok()).collect();
    if hms.len() != 3 {
        return None;
    }
    // Days since epoch, using the civil-date algorithm (Howard Hinnant).
    let y = if month <= 2 { year - 1 } else { year };
    let era = y.div_euclid(400);
    let yoe = y.rem_euclid(400);
    let doy = (153 * (if month > 2 { month - 3 } else { month + 9 }) + 2) / 5 + day - 1;
    let doe = yoe * 365 + yoe / 4 - yoe / 100 + doy;
    let days = era * 146_097 + doe - 719_468;
    Some(days * 86_400 + hms[0] * 3_600 + hms[1] * 60 + hms[2])
}

/// The Notion API client. Cheap to clone the Arc around; one instance is
/// shared between the worker pool and the write sender.
pub struct Client {
    transport: Box<dyn Transport>,
    session: Mutex<Session>,
    client_version: String,
    active_space_id: Mutex<Option<String>>,
    pub(crate) space_cells: Mutex<std::collections::HashMap<String, String>>,
    /// Kill switch: when true, every write endpoint returns Error::ReadOnly.
    read_only: Arc<AtomicBool>,
    /// token_v2 renewed via a Set-Cookie response header, for persistence.
    renewed_token_v2: Mutex<Option<String>>,
    search_flow_counter: AtomicU64,
}

impl Client {
    /// Creates a client with the real (ureq) transport.
    pub fn new(session: Session, client_version: impl Into<String>) -> Client {
        Client::with_transport(session, client_version, Box::new(UreqTransport::new()))
    }

    /// Creates a client over an injected transport (tests, fakes).
    pub fn with_transport(
        session: Session,
        client_version: impl Into<String>,
        transport: Box<dyn Transport>,
    ) -> Client {
        Client {
            transport,
            session: Mutex::new(session),
            client_version: client_version.into(),
            active_space_id: Mutex::new(None),
            space_cells: Mutex::new(std::collections::HashMap::new()),
            read_only: Arc::new(AtomicBool::new(false)),
            renewed_token_v2: Mutex::new(None),
            search_flow_counter: AtomicU64::new(0),
        }
    }

    /// A snapshot of the current session.
    pub fn session(&self) -> Session {
        self.session.lock().unwrap().clone()
    }

    /// Replaces the token (manual token paste fallback, spec 3.3 Auth).
    pub fn set_token_v2(&self, token_v2: impl Into<String>) {
        self.session.lock().unwrap().token_v2 = token_v2.into();
    }

    /// The most recent token_v2 the server renewed via Set-Cookie, if any.
    /// Callers should persist it (spec 3.5 "Session-Erneuerung").
    pub fn renewed_token_v2(&self) -> Option<String> {
        self.renewed_token_v2.lock().unwrap().clone()
    }

    pub fn client_version(&self) -> &str {
        &self.client_version
    }

    /// Sets the active workspace (spec 4: one workspace is always active).
    pub fn set_space_id(&self, space_id: Option<String>) {
        *self.active_space_id.lock().unwrap() = space_id;
    }

    pub fn space_id(&self) -> Option<String> {
        self.active_space_id.lock().unwrap().clone()
    }

    pub(crate) fn space_id_or_err(&self) -> Result<String, Error> {
        self.space_id().ok_or(Error::NoActiveSpace)
    }

    /// Engages/release the read-only kill switch. The Arc is shared so
    /// clones of the flag (e.g. in the app state) see the same value.
    pub fn read_only_flag(&self) -> Arc<AtomicBool> {
        self.read_only.clone()
    }

    pub fn set_read_only(&self, on: bool) {
        self.read_only.store(on, Ordering::SeqCst);
    }

    pub fn is_read_only(&self) -> bool {
        self.read_only.load(Ordering::SeqCst)
    }

    /// Per-call search session flow number (the web client keeps a counter).
    pub(crate) fn next_search_flow_number(&self) -> u64 {
        self.search_flow_counter.fetch_add(1, Ordering::SeqCst) + 1
    }

    /// The exact header set every API call sends (spec 3.3, capture
    /// 21-headers-and-delete.json). Extra headers (x-notion-cell for fanout
    /// calls) are appended.
    pub(crate) fn api_headers(&self, extra: &[(&str, String)]) -> Vec<(String, String)> {
        let session = self.session.lock().unwrap();
        let mut headers: Vec<(String, String)> = vec![
            ("content-type".into(), "application/json".into()),
            ("cookie".into(), session.cookie_header()),
            ("notion-client-version".into(), self.client_version.clone()),
            ("notion-audit-log-platform".into(), "web".into()),
            (
                "x-notion-active-user-header".into(),
                session.user_id.clone(),
            ),
            ("origin".into(), ORIGIN.into()),
            ("user-agent".into(), USER_AGENT.into()),
        ];
        if let Some(space_id) = self.active_space_id.lock().unwrap().as_ref() {
            headers.push(("x-notion-space-id".into(), space_id.clone()));
            // Cell hint: value uncertain in the captures (redacted); the
            // source says "space-id-mapping", so the hint is the space id.
            headers.push(("x-notion-cell-hint".into(), space_id.clone()));
            headers.push((
                "x-notion-cell-hint-source".into(),
                "space-id-mapping".into(),
            ));
        }
        for (name, value) in extra {
            headers.retain(|(existing, _)| !existing.eq_ignore_ascii_case(name));
            headers.push(((*name).into(), value.clone()));
        }
        headers
    }

    /// POSTs one JSON body to an endpoint and returns the parsed JSON.
    ///
    /// Handles 429 (+Retry-After, bounded retries with backoff), maps
    /// 401/403 to Error::Unauthorized, other statuses to Error::Http, and
    /// captures token_v2 renewals from Set-Cookie.
    pub(crate) fn post_json(
        &self,
        endpoint: &str,
        body: &Value,
        extra_headers: &[(&str, String)],
    ) -> Result<Value, Error> {
        let write = WRITE_ENDPOINTS.contains(&endpoint);
        if write && self.is_read_only() {
            return Err(Error::ReadOnly);
        }
        let payload = serde_json::to_vec(body).map_err(|e| Error::BadResponse(e.to_string()))?;
        let url = format!("{BASE_URL}{endpoint}");
        let mut headers = self.api_headers(extra_headers);
        if matches!(endpoint, "saveTransactionsFanout" | "saveTransactionsMain") {
            headers.retain(|(name, _)| {
                !name.eq_ignore_ascii_case("x-notion-cell-hint")
                    && !name.eq_ignore_ascii_case("x-notion-cell-hint-source")
            });
            if let Some(space) = headers
                .iter()
                .find(|(name, _)| name.eq_ignore_ascii_case("x-notion-space-id"))
                .map(|(_, value)| value)
                && let Some(cell) = self.space_cells.lock().unwrap().get(space)
            {
                headers.push(("x-notion-cell-hint".into(), cell.clone()));
            }
        }
        self.request_with_retries(url, Method::Post, headers, Some(payload))
    }

    /// One request through the transport with 429/Retry-After handling.
    fn request_with_retries(
        &self,
        url: String,
        method: Method,
        headers: Vec<(String, String)>,
        body: Option<Vec<u8>>,
    ) -> Result<Value, Error> {
        let mut attempt: u32 = 0;
        loop {
            let request = HttpRequest {
                url: url.clone(),
                method,
                headers: headers.clone(),
                body: body.clone(),
            };
            let response = self.transport.send(request)?;
            match response.status {
                200..=299 => {
                    self.capture_renewed_token(&response);
                    return response.json();
                }
                401 => return Err(Error::Unauthorized),
                403 => {
                    let error = Error::Http {
                        status: 403,
                        body: response.text(),
                    };
                    if error.rejection_message().is_some() {
                        return Err(error);
                    }
                    return Err(Error::Unauthorized);
                }
                429 => {
                    attempt += 1;
                    if attempt > MAX_429_RETRIES {
                        return Err(Error::RateLimited);
                    }
                    let wait = response
                        .header("retry-after")
                        .and_then(parse_retry_after)
                        .unwrap_or_else(|| {
                            // Exponential backoff when the header is absent.
                            BASE_BACKOFF.saturating_mul(1u32 << (attempt - 1).min(4))
                        });
                    std::thread::sleep(wait.min(MAX_RETRY_SLEEP));
                }
                status => {
                    return Err(Error::Http {
                        status,
                        body: response.text(),
                    });
                }
            }
        }
    }

    /// A raw (non-JSON) request through the transport, used by the S3
    /// upload and the client-version fetch. No retries: those are one-shot.
    pub(crate) fn raw_request(
        &self,
        url: &str,
        method: Method,
        headers: Vec<(String, String)>,
        body: Option<Vec<u8>>,
    ) -> Result<HttpResponse, Error> {
        let request = HttpRequest {
            url: url.to_string(),
            method,
            headers,
            body,
        };
        // Transport errors are retryable by the caller if needed.
        self.transport.send(request)
    }

    /// Records a token_v2 renewal from a Set-Cookie response header and
    /// applies it to the in-flight session (spec 3.5 Session-Erneuerung).
    fn capture_renewed_token(&self, response: &HttpResponse) {
        for cookie in response.set_cookies() {
            if let Some((name, value)) = cookie.split_once('=')
                && name.trim() == "token_v2"
                && let Some(value) = value.split(';').next()
                && !value.is_empty()
            {
                self.session.lock().unwrap().token_v2 = value.to_string();
                *self.renewed_token_v2.lock().unwrap() = Some(value.to_string());
            }
        }
    }
}
