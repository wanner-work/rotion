//! Unit tests for Session (spec-driven cookie header shape).

use super::Session;

#[test]
fn cookie_header_minimal() {
    let s = Session::new("tok", "user-1");
    assert_eq!(s.cookie_header(), "token_v2=tok; notion_user_id=user-1");
}

#[test]
fn cookie_header_all_optional_cookies() {
    let s = Session {
        notion_users: Some("multi".into()),
        device_id: Some("dev-1".into()),
        file_token: Some("filetok".into()),
        ..Session::new("tok", "user-1")
    };
    assert_eq!(
        s.cookie_header(),
        "token_v2=tok; notion_user_id=user-1; notion_users=multi; device_id=dev-1; file_token=filetok"
    );
}

#[test]
fn session_json_roundtrip() {
    // The same JSON blob is what gets stored in the keychain item.
    let s = Session {
        expires_at: Some(1_800_000_000),
        notion_users: Some("n".into()),
        ..Session::new("tok", "user-1")
    };
    let json = serde_json::to_string(&s).unwrap();
    let back: Session = serde_json::from_str(&json).unwrap();
    assert_eq!(back.token_v2, "tok");
    assert_eq!(back.user_id, "user-1");
    assert_eq!(back.expires_at, Some(1_800_000_000));
    assert_eq!(back.notion_users.as_deref(), Some("n"));
    assert_eq!(back.device_id, None);
}

#[test]
fn expiry_helpers() {
    let mut s = Session::new("t", "u");
    assert!(!s.is_expired_at(1_000));
    s.expires_at = Some(1_000_000);
    assert!(s.is_expired_at(1_000_001));
    assert!(!s.is_expired_at(999_999));
    // 14-day re-login window (spec 3.5).
    assert!(s.expires_within(1_000_000 - 13 * 24 * 3600, 14 * 24 * 3600));
    assert!(!s.expires_within(1_000_000 - 16 * 24 * 3600, 14 * 24 * 3600));
}
