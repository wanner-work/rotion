//! Error types for the Notion API client.

/// Errors returned by the API client.
///
/// Transport failures (network down, TLS errors) become Error::Network;
/// the caller is expected to keep queued writes and retry later (offline mode
/// in the spec, section 3.5).
#[derive(Debug, thiserror::Error)]
#[non_exhaustive]
pub enum Error {
    /// The server answered 401/403: the session token is invalid or expired.
    /// The app should reopen the login window (spec 3.5, "Session abgelaufen").
    #[error("unauthorized: session is invalid or expired")]
    Unauthorized,

    /// The server answered 429 and the bounded retry budget was exhausted.
    #[error("rate limited: retries exhausted")]
    RateLimited,

    /// The read-only kill switch blocked a write endpoint (spec 3.5).
    #[error("read-only kill switch is engaged")]
    ReadOnly,

    /// The endpoint needs an active space id and none was set on the client.
    #[error("no active space id set on the client")]
    NoActiveSpace,

    /// Any other non-success status code.
    #[error("http {status}")]
    Http {
        /// HTTP status code.
        status: u16,
        /// Truncated response body (helps diagnosing API changes).
        body: String,
    },

    /// DNS/connect/TLS/socket failure. Retryable by the caller.
    #[error("network error: {0}")]
    Network(String),

    /// The response body was not the expected JSON shape.
    #[error("bad response: {0}")]
    BadResponse(String),

    /// Keychain access failed.
    #[error("keychain error: {0}")]
    Keychain(String),

    /// The login window failed or was canceled.
    #[error(transparent)]
    Login(#[from] LoginError),
}

impl Error {
    /// A structured, permanent server rejection; unlike unknown failures it
    /// must not trip the global kill switch.
    pub fn rejection_message(&self) -> Option<String> {
        let Error::Http { status, body } = self else {
            return None;
        };
        if *status == 413 { return Some("A single change is too large to sync".into()); }
        let value: serde_json::Value = serde_json::from_str(body).ok()?;
        fn find<'a>(value: &'a serde_json::Value, key: &str) -> Option<&'a serde_json::Value> {
            match value {
                serde_json::Value::Object(map) => map
                    .get(key)
                    .or_else(|| map.values().find_map(|v| find(v, key))),
                serde_json::Value::Array(values) => values.iter().find_map(|v| find(v, key)),
                _ => None,
            }
        }
        let name = find(&value, "name").and_then(|v| v.as_str()).unwrap_or("");
        let message = find(&value, "debugMessage").and_then(|v| v.as_str());
        let permanent = (find(&value, "isNotionError").and_then(|v| v.as_bool()) == Some(true))
            || (find(&value, "retryable").and_then(|v| v.as_bool()) == Some(false))
            || name == "ValidationError"
            || name == "CrdtAssertionError"
            || (*status >= 500 && message.is_some())
            || ((400..500).contains(status) && *status != 429 && message.is_some());
        permanent.then(|| message.unwrap_or(name).to_owned())
    }

    /// True when the app should keep the pending queue and retry later
    /// (offline / flaky network), as opposed to a hard failure.
    pub fn is_retryable_transport(&self) -> bool {
        matches!(self, Error::Network(_)) || matches!(self, Error::Http { status: 500..=599, .. } if self.rejection_message().is_none())
    }
}

/// Failure modes of the native login window.
#[derive(Debug, thiserror::Error)]
#[non_exhaustive]
pub enum LoginError {
    /// The user closed the login window before signing in.
    #[error("login canceled")]
    Canceled,

    /// The window or web view could not be created.
    #[error("login window failed: {0}")]
    Failed(String),
}
