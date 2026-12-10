//! Blocking HTTP transport abstraction.
//!
//! Everything the Client does goes through the Transport trait, so tests can
//! drive the full request pipeline (headers, retries, fanout following) with
//! a scripted fake instead of the network. The production implementation is
//! ureq; all calls are blocking and must happen on worker threads.

use crate::Error;

/// One plain HTTP request. Headers are applied in the given order; names are
/// sent verbatim.
#[derive(Debug, Clone)]
pub struct HttpRequest {
    pub url: String,
    pub method: Method,
    pub headers: Vec<(String, String)>,
    /// None for GET, Some(bytes) for POST/PUT.
    pub body: Option<Vec<u8>>,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Method {
    Get,
    Post,
    Put,
}

impl Method {
    pub fn as_str(&self) -> &'static str {
        match self {
            Method::Get => "GET",
            Method::Post => "POST",
            Method::Put => "PUT",
        }
    }
}

/// One plain HTTP response. Header names are lowercased when collected from
/// the real transport; 'set-cookie' can appear multiple times.
#[derive(Debug, Clone)]
pub struct HttpResponse {
    pub status: u16,
    pub headers: Vec<(String, String)>,
    pub body: Vec<u8>,
}

impl HttpResponse {
    /// First value of the named header (case-insensitive).
    pub fn header(&self, name: &str) -> Option<&str> {
        self.headers
            .iter()
            .find(|(k, _)| k.eq_ignore_ascii_case(name))
            .map(|(_, v)| v.as_str())
    }

    /// All values of the named header (case-insensitive).
    pub fn headers_all(&self, name: &str) -> Vec<&str> {
        self.headers
            .iter()
            .filter(|(k, _)| k.eq_ignore_ascii_case(name))
            .map(|(_, v)| v.as_str())
            .collect()
    }

    /// All 'set-cookie' header values.
    pub fn set_cookies(&self) -> Vec<&str> {
        self.headers_all("set-cookie")
    }

    /// The body as lossy UTF-8 text.
    pub fn text(&self) -> String {
        String::from_utf8_lossy(&self.body).into_owned()
    }

    pub fn json(&self) -> Result<serde_json::Value, Error> {
        serde_json::from_slice(&self.body)
            .map_err(|e| Error::BadResponse(format!("invalid JSON body: {e}")))
    }
}

/// A blocking HTTP transport. Implementations must be usable from any thread.
pub trait Transport: Send + Sync {
    /// Performs the request once. Retries, rate limits and status mapping are
    /// the caller's (Client's) job.
    fn send(&self, request: HttpRequest) -> Result<HttpResponse, Error>;
}

/// ureq-based production transport.
///
/// Uses one shared agent (connection pooling, gzip transparent). Status
/// codes are passed through as-is; 4xx/5xx do NOT become errors here.
pub struct UreqTransport {
    agent: ureq::Agent,
}

impl UreqTransport {
    pub fn new() -> UreqTransport {
        // Keep 429/401/... as statuses; the Client decides how to react.
        let config = ureq::config::Config::builder()
            .http_status_as_error(false)
            .build();
        UreqTransport {
            agent: ureq::Agent::new_with_config(config),
        }
    }
}

impl Default for UreqTransport {
    fn default() -> Self {
        Self::new()
    }
}

impl Transport for UreqTransport {
    fn send(&self, request: HttpRequest) -> Result<HttpResponse, Error> {
        // GET, POST and PUT builders are different types; branch per method.
        let response = match request.method {
            Method::Get => {
                let mut builder = self.agent.get(&request.url);
                for (name, value) in &request.headers {
                    builder = builder.header(name, value);
                }
                builder.call()
            }
            Method::Post => {
                let mut builder = self.agent.post(&request.url);
                for (name, value) in &request.headers {
                    builder = builder.header(name, value);
                }
                builder.send(request.body.as_deref().unwrap_or_default())
            }
            Method::Put => {
                let mut builder = self.agent.put(&request.url);
                for (name, value) in &request.headers {
                    builder = builder.header(name, value);
                }
                builder.send(request.body.as_deref().unwrap_or_default())
            }
        }
        .map_err(|e| Error::Network(e.to_string()))?;

        let status = response.status().as_u16();
        let headers = response
            .headers()
            .iter()
            .map(|(name, value)| {
                (
                    name.as_str().to_ascii_lowercase(),
                    value.to_str().unwrap_or_default().to_string(),
                )
            })
            .collect();
        let body = response
            .into_body()
            .read_to_vec()
            .map_err(|e| Error::Network(e.to_string()))?;
        Ok(HttpResponse {
            status,
            headers,
            body,
        })
    }
}

/// Encodes a multipart/form-data body for an S3 presigned POST upload.
///
/// The form fields come first in the given order and the file part LAST --
/// S3 rejects uploads where the file is not the final part.
pub fn encode_multipart_form_data(
    fields: &[(String, String)],
    file_field: &str,
    file_name: &str,
    data: &[u8],
    boundary: &str,
) -> Vec<u8> {
    let mut out = Vec::with_capacity(data.len() + 512);
    for (name, value) in fields {
        out.extend_from_slice(format!("--{boundary}\r\n").as_bytes());
        out.extend_from_slice(
            format!("content-disposition: form-data; name=\"{name}\"\r\n\r\n")
                .as_bytes(),
        );
        out.extend_from_slice(value.as_bytes());
        out.extend_from_slice(b"\r\n");
    }
    out.extend_from_slice(format!("--{boundary}\r\n").as_bytes());
    out.extend_from_slice(
        format!(
            "content-disposition: form-data; name=\"{file_field}\"; filename=\"{file_name}\"\r\n\r\n"
        )
        .as_bytes(),
    );
    out.extend_from_slice(data);
    out.extend_from_slice(format!("\r\n--{boundary}--\r\n").as_bytes());
    out
}

#[cfg(test)]
#[path = "fake.rs"]
pub(crate) mod fake;
