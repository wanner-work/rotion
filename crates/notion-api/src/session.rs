//! Notion session (cookies) and its serialization.

use serde::{Deserialize, Serialize};

/// A signed-in Notion session.
///
/// Mirrors the cookies the web client keeps for 'app.notion.com' (capture
/// H-session-cookies.json): 'token_v2' (HttpOnly, ~1 year, sliding) and
/// 'notion_user_id' are the required pair; the rest are optional extras that
/// are sent along when present.
#[derive(Clone, Debug, Serialize, Deserialize)]
pub struct Session {
    /// 'token_v2' cookie value.
    pub token_v2: String,
    /// 'notion_user_id' cookie value (the active user id).
    pub user_id: String,
    /// Unix seconds when 'token_v2' expires (from the cookie's expiry date).
    /// None for session-only cookies.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub expires_at: Option<i64>,
    /// 'notion_users' cookie value (account switcher).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub notion_users: Option<String>,
    /// 'device_id' cookie value.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub device_id: Option<String>,
    /// 'file_token' cookie value (HttpOnly, needed for some file URLs).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub file_token: Option<String>,
}

impl Session {
    /// Creates a session from the two required cookie values.
    pub fn new(token_v2: impl Into<String>, user_id: impl Into<String>) -> Session {
        Session {
            token_v2: token_v2.into(),
            user_id: user_id.into(),
            expires_at: None,
            notion_users: None,
            device_id: None,
            file_token: None,
        }
    }

    /// The 'cookie' header value to send with every API request.
    ///
    /// Order matches the captures: token_v2 and notion_user_id always, the
    /// optional cookies after them.
    pub fn cookie_header(&self) -> String {
        let mut parts = Vec::with_capacity(5);
        parts.push(format!("token_v2={}", self.token_v2));
        parts.push(format!("notion_user_id={}", self.user_id));
        if let Some(v) = &self.notion_users {
            parts.push(format!("notion_users={v}"));
        }
        if let Some(v) = &self.device_id {
            parts.push(format!("device_id={v}"));
        }
        if let Some(v) = &self.file_token {
            parts.push(format!("file_token={v}"));
        }
        parts.join("; ")
    }

    /// True when 'token_v2' expires within 'within_secs' from 'now' (unix
    /// seconds). Used for the "re-login 14 days before expiry" hint (spec 3.5).
    pub fn expires_within(&self, now: i64, within_secs: i64) -> bool {
        match self.expires_at {
            Some(at) => at - now <= within_secs,
            None => false,
        }
    }

    /// True when the token is already expired at 'now' (unix seconds).
    pub fn is_expired_at(&self, now: i64) -> bool {
        match self.expires_at {
            Some(at) => at <= now,
            None => false,
        }
    }
}
