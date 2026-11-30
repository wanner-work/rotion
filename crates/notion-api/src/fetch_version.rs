//! Fetching the current notion-client-version (spec 3.5).
//!
//! GETs https://app.notion.com/ (HTML), scans for the clientVersion string,
//! follows up to a handful of same-origin script URLs when the HTML itself
//! does not contain it, and falls back to the pinned constant. Blocking:
//! run it off the UI thread (e.g. via ApiWorker::submit).

use crate::client::{FALLBACK_CLIENT_VERSION, USER_AGENT};
use crate::transport::{Method, Transport};

/// How many script URLs to try when the HTML alone does not reveal the
/// version.
const MAX_SCRIPTS: usize = 8;

/// Fetches the current client version with the real transport, blocking.
/// Never fails: falls back to FALLBACK_CLIENT_VERSION.
pub fn fetch_client_version() -> String {
    fetch_client_version_with(&*crate_default_transport())
}

fn crate_default_transport() -> Box<crate::transport::UreqTransport> {
    Box::new(crate::transport::UreqTransport::new())
}

/// Fetches the current client version over an injected transport (tests).
pub fn fetch_client_version_with(transport: &dyn Transport) -> String {
    let headers = vec![("user-agent".to_string(), USER_AGENT.to_string())];
    let Ok(response) = transport.send(
        crate::transport::HttpRequest {
            url: "https://app.notion.com/".into(),
            method: Method::Get,
            headers,
            body: None,
        },
    ) else {
        return FALLBACK_CLIENT_VERSION.into();
    };
    let html = response.text();
    if let Some(version) = extract_client_version(&html) {
        return version;
    }
    // Not inline: scan the same-origin scripts referenced by the page.
    for script in script_urls(&html).into_iter().take(MAX_SCRIPTS) {
        let Ok(script_response) = transport.send(crate::transport::HttpRequest {
            url: script,
            method: Method::Get,
            headers: vec![("user-agent".to_string(), USER_AGENT.to_string())],
            body: None,
        }) else {
            continue;
        };
        if let Some(version) = extract_client_version(&script_response.text()) {
            return version;
        }
    }
    FALLBACK_CLIENT_VERSION.into()
}

/// Extracts the client version from HTML/JS text.
///
/// Matches patterns like "clientVersion":"23.13.20261130.0654" (raw and with
/// escaped quotes, as found inside JSON-in-HTML and JS bundles).
pub fn extract_client_version(text: &str) -> Option<String> {
    let mut search_from = 0;
    while let Some(idx) = text[search_from..].find("clientVersion") {
        let after = search_from + idx + "clientVersion".len();
        let rest = &text[after..];
        // Expect: optional whitespace, a colon, then a quoted string
        // (possibly escaped: \"23.13...\").
        let Some(colon) = rest.find(':') else {
            search_from = after;
            continue;
        };
        let mut chars = rest[colon + 1..].char_indices();
        let mut open = None;
        for (i, c) in chars.by_ref() {
            if c.is_whitespace() || c == '\\' {
                continue;
            }
            if c == '"' {
                open = Some(i);
                break;
            }
            // Some other shape (e.g. clientVersion: 23); give up on this hit.
            break;
        }
        if let Some(open) = open {
            let tail = &rest[colon + 1 + open + 1..];
            if let Some(end) = tail.find('"') {
                let version = &tail[..end];
                if !version.is_empty() && version.len() < 64 {
                    return Some(version.to_string());
                }
            }
        }
        search_from = after;
    }
    None
}

/// Collects script src URLs from HTML, absolutized against app.notion.com.
fn script_urls(html: &str) -> Vec<String> {
    let mut urls = Vec::new();
    let mut search_from = 0;
    while let Some(idx) = html[search_from..].find("<script") {
        let tag_start = search_from + idx;
        let Some(tag_end_rel) = html[tag_start..].find('>') else { break };
        let tag = &html[tag_start..tag_start + tag_end_rel];
        if let Some(src_start) = tag.find("src=\"") {
            let after = &tag[src_start + 5..];
            if let Some(end) = after.find('"') {
                let src = &after[..end];
                if !src.is_empty() && !urls.iter().any(|u| u == src) {
                    urls.push(absolute_url(src));
                }
            }
        }
        search_from = tag_start + tag_end_rel;
    }
    urls
}

fn absolute_url(src: &str) -> String {
    if src.starts_with("http://") || src.starts_with("https://") {
        src.to_string()
    } else {
        format!("https://app.notion.com/{}", src.trim_start_matches('/'))
    }
}

#[cfg(test)]
#[path = "fetch_version_tests.rs"]
mod tests;
