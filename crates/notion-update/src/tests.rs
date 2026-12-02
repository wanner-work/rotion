use super::*;
use ed25519_dalek::{Signer as _, SigningKey};

fn key() -> SigningKey {
    SigningKey::from_bytes(&[7u8; 32])
}

fn manifest(version: &str, sk: &SigningKey) -> Manifest {
    let sha = "ab".repeat(32);
    let sig = sk.sign(&signed_message(version, &sha, 1234));
    Manifest {
        schema: 1,
        version: version.into(),
        notes: String::new(),
        url: "https://github.com/x/y/releases/download/v1/a.zip".into(),
        size: 1234,
        sha256: sha,
        signature: hex_encode(&sig.to_bytes()),
    }
}

fn pk(sk: &SigningKey) -> String {
    hex_encode(sk.verifying_key().as_bytes())
}

#[test]
fn versions_order_semver() {
    assert_eq!(compare_versions("0.2.0", "0.1.9"), Some(Ordering::Greater));
    assert_eq!(compare_versions("v1.0", "1.0.0"), Some(Ordering::Equal));
    assert_eq!(compare_versions("1.0.0-beta.1", "1.0.0"), Some(Ordering::Less));
    assert_eq!(compare_versions("0.10.0", "0.9.0"), Some(Ordering::Greater));
    assert_eq!(compare_versions("abc", "1.0.0"), None);
}

#[test]
fn signed_manifest_parses() {
    let sk = key();
    let text = serde_json::to_string(&manifest("0.2.0", &sk)).unwrap();
    let m = parse_manifest(&text, &pk(&sk)).unwrap();
    assert_eq!(m.version, "0.2.0");
}

#[test]
fn tampered_manifest_is_refused() {
    let sk = key();
    let mut m = manifest("0.2.0", &sk);
    m.version = "0.3.0".into();
    let err = parse_manifest(&serde_json::to_string(&m).unwrap(), &pk(&sk)).unwrap_err();
    assert!(err.contains("signature"), "{err}");
    let mut m = manifest("0.2.0", &sk);
    m.sha256 = "cd".repeat(32);
    assert!(parse_manifest(&serde_json::to_string(&m).unwrap(), &pk(&sk)).is_err());
}

#[test]
fn other_key_is_refused() {
    let m = manifest("0.2.0", &key());
    let other = SigningKey::from_bytes(&[9u8; 32]);
    assert!(parse_manifest(&serde_json::to_string(&m).unwrap(), &pk(&other)).is_err());
}

#[test]
fn insecure_urls_are_refused() {
    let sk = key();
    let mut m = manifest("0.2.0", &sk);
    m.url = "http://example.com/a.zip".into();
    assert!(parse_manifest(&serde_json::to_string(&m).unwrap(), &pk(&sk)).is_err());
    assert!(allowed_url("http://127.0.0.1:8000/latest.json"));
    assert!(allowed_url("http://[::1]:8000/x"));
    assert!(!allowed_url("http://user@127.0.0.1/x"));
    assert!(!allowed_url("http://localhost.evil.com/x"));
}

#[test]
fn built_in_key_is_valid() {
    let key: [u8; 32] = hex_decode(PUBLIC_KEY_HEX).unwrap().try_into().unwrap();
    VerifyingKey::from_bytes(&key).unwrap();
}

#[cfg(target_os = "macos")]
#[test]
fn bundle_root_needs_contents_macos() {
    use std::path::Path;
    assert_eq!(
        mac::bundle_root_from_exe(Path::new("/Applications/A.app/Contents/MacOS/a")).as_deref(),
        Some(Path::new("/Applications/A.app"))
    );
    assert_eq!(mac::bundle_root_from_exe(Path::new("/x/target/release/a")), None);
}