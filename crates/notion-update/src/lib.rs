//! Over-the-air updates, after opencode-rune's updater (`features/updater`), cut down to what
//! this app needs: one channel, GitHub Releases as the feed, macOS only.
//!
//! The feed is the `latest.json` asset of the repository's latest GitHub release
//! (`https://github.com/<repo>/releases/latest/download/latest.json`). It names the version, the
//! archive (a zipped `.app`), its size and SHA-256, and an Ed25519 signature over
//! `notion-rune-update:v1\n<version>\n<sha256>\n<size>` made with the release key (CI secret
//! `NOTION_UPDATE_SIGNING_KEY`). The app checks the signature against [`PUBLIC_KEY_HEX`], compiled
//! in, so neither a changed manifest nor a swapped archive can install: the builds are only
//! ad-hoc signed, so this signature is what the trust rests on (opencode's Developer ID team
//! check plays this part there).
//!
//! | Variable | What it does |
//! | --- | --- |
//! | `NOTION_RUNE_UPDATE_FEED` | Another manifest URL (`https://`, or loopback `http://` for a local test). The signature is still checked. |
//! | `NOTION_RUNE_UPDATE_INITIAL_DELAY_MS` | How long after launch the first check waits (10 s). |
//! | `NOTION_RUNE_DISABLE_UPDATES` | `1`: never check. |

use std::cmp::Ordering;
use std::io::{Read as _, Write as _};
use std::path::Path;
use std::time::Duration;

use ed25519_dalek::{Signature, Verifier as _, VerifyingKey};
use serde::{Deserialize, Serialize};
use sha2::{Digest as _, Sha256};

#[cfg(target_os = "macos")]
pub mod mac;
#[cfg(target_os = "macos")]
pub mod move_app;
pub mod notes;

/// The GitHub repository releases are published to.
pub const REPO: &str = "wanner-work/rotion";
/// The release asset the app reads.
pub const MANIFEST_ASSET: &str = "latest.json";
/// The Ed25519 public key release manifests are signed with (hex). Its private half is the
/// repository secret `NOTION_UPDATE_SIGNING_KEY`.
pub const PUBLIC_KEY_HEX: &str = "78df85fbb62afdae0bf79804bbc7cb395257ad5cd78a9b8fc597b548f4cecfca";
/// The first check waits this long after launch, so it never competes with the first frames.
pub const INITIAL_DELAY: Duration = Duration::from_secs(10);
/// Then every two hours.
pub const INTERVAL: Duration = Duration::from_secs(2 * 3600);

const MANIFEST_TIMEOUT: Duration = Duration::from_secs(30);
const DOWNLOAD_TIMEOUT: Duration = Duration::from_secs(1800);
const MAX_MANIFEST_BYTES: u64 = 64 * 1024;

/// What `latest.json` holds.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct Manifest {
    pub schema: u32,
    /// The release's version without a leading `v` (`0.2.0`).
    pub version: String,
    /// Release notes (Markdown), shown nowhere yet but kept for the UI.
    #[serde(default)]
    pub notes: String,
    /// The zipped `.app` (`ditto -c -k --keepParent`).
    pub url: String,
    pub size: u64,
    pub sha256: String,
    /// Ed25519 signature over [`signed_message`] (hex).
    pub signature: String,
}

/// The bytes the release key signs: binds the version to the exact archive. The prefix keeps
/// the project's former name; changing it would invalidate every signature already published.
pub fn signed_message(version: &str, sha256: &str, size: u64) -> Vec<u8> {
    format!("notion-rune-update:v1\n{version}\n{sha256}\n{size}").into_bytes()
}

pub fn manifest_url() -> String {
    env("NOTION_RUNE_UPDATE_FEED").unwrap_or_else(|| format!("https://github.com/{REPO}/releases/latest/download/{MANIFEST_ASSET}"))
}

pub fn initial_delay() -> Duration {
    env("NOTION_RUNE_UPDATE_INITIAL_DELAY_MS").and_then(|v| v.parse::<u64>().ok()).map_or(INITIAL_DELAY, Duration::from_millis)
}

pub fn disabled() -> bool {
    env("NOTION_RUNE_DISABLE_UPDATES").as_deref() == Some("1")
}

/// A variable's trimmed value, when set and not empty.
pub fn env(name: &str) -> Option<String> {
    std::env::var(name).ok().map(|v| v.trim().to_owned()).filter(|v| !v.is_empty())
}

/// `https://` everywhere, plus `http://` to loopback (a local test feed).
pub fn allowed_url(url: &str) -> bool {
    if url.starts_with("https://") {
        return true;
    }
    let Some(rest) = url.strip_prefix("http://") else { return false };
    let authority = rest.split(['/', '?', '#']).next().unwrap_or_default();
    if authority.contains('@') {
        return false;
    }
    let host = match authority.strip_prefix('[') {
        Some(after) => after.split(']').next().unwrap_or_default(),
        None => authority.split(':').next().unwrap_or_default(),
    };
    matches!(host, "127.0.0.1" | "localhost" | "::1")
}

/// Semantic version order (`major.minor.patch[-pre]`); a pre-release sorts before its release.
/// `None` when either side doesn't parse.
pub fn compare_versions(a: &str, b: &str) -> Option<Ordering> {
    fn parse(v: &str) -> Option<(Vec<u64>, Option<&str>)> {
        let v = v.trim().trim_start_matches('v');
        let v = v.split('+').next()?;
        let (core, pre) = match v.split_once('-') {
            Some((core, pre)) => (core, Some(pre)),
            None => (v, None),
        };
        let mut nums = core.split('.').map(|p| p.parse::<u64>().ok()).collect::<Option<Vec<_>>>()?;
        if nums.is_empty() || nums.len() > 3 {
            return None;
        }
        nums.resize(3, 0);
        Some((nums, pre))
    }
    let (an, ap) = parse(a)?;
    let (bn, bp) = parse(b)?;
    Some(an.cmp(&bn).then_with(|| match (ap, bp) {
        (None, None) => Ordering::Equal,
        (None, Some(_)) => Ordering::Greater,
        (Some(_), None) => Ordering::Less,
        (Some(x), Some(y)) => x.cmp(y),
    }))
}

fn hex_decode(s: &str) -> Option<Vec<u8>> {
    if s.len() % 2 != 0 {
        return None;
    }
    (0..s.len()).step_by(2).map(|i| u8::from_str_radix(s.get(i..i + 2)?, 16).ok()).collect()
}

pub fn hex_encode(bytes: &[u8]) -> String {
    bytes.iter().map(|b| format!("{b:02x}")).collect()
}

fn is_sha256_hex(s: &str) -> bool {
    s.len() == 64 && s.bytes().all(|b| b.is_ascii_hexdigit())
}

/// Parses and checks a manifest: schema, fields, URL, and its signature against `public_key_hex`.
pub fn parse_manifest(text: &str, public_key_hex: &str) -> Result<Manifest, String> {
    let mut m: Manifest = serde_json::from_str(text).map_err(|e| format!("malformed manifest: {e}"))?;
    if m.schema != 1 {
        return Err(format!("unsupported manifest schema {}", m.schema));
    }
    m.version = m.version.trim().trim_start_matches('v').to_owned();
    m.sha256 = m.sha256.to_ascii_lowercase();
    if compare_versions(&m.version, "0.0.0").is_none() {
        return Err(format!("manifest version {:?} is not a version", m.version));
    }
    if !is_sha256_hex(&m.sha256) {
        return Err("manifest sha256 must be 64 hex chars".into());
    }
    if m.size == 0 {
        return Err("manifest size is 0".into());
    }
    if !allowed_url(&m.url) {
        return Err(format!("refusing insecure download URL {}", m.url));
    }
    verify_signature(&m, public_key_hex)?;
    Ok(m)
}

pub fn verify_signature(m: &Manifest, public_key_hex: &str) -> Result<(), String> {
    let key: [u8; 32] = hex_decode(public_key_hex).and_then(|k| k.try_into().ok()).ok_or("the built-in update key is invalid")?;
    let key = VerifyingKey::from_bytes(&key).map_err(|e| format!("the built-in update key is invalid: {e}"))?;
    let sig: [u8; 64] = hex_decode(m.signature.trim()).and_then(|s| s.try_into().ok()).ok_or("manifest signature must be 128 hex chars")?;
    key.verify(&signed_message(&m.version, &m.sha256, m.size), &Signature::from_bytes(&sig))
        .map_err(|_| "the update's signature does not match the release key".to_owned())
}

fn agent(timeout: Duration, url: &str) -> ureq::Agent {
    ureq::Agent::config_builder()
        .timeout_global(Some(timeout))
        .http_status_as_error(false)
        .https_only(url.starts_with("https://"))
        .build()
        .into()
}

fn user_agent(version: &str) -> String {
    format!("rotion/{version}")
}

/// The latest release's manifest, checked.
pub fn fetch_manifest(running_version: &str) -> Result<Manifest, String> {
    let url = manifest_url();
    if !allowed_url(&url) {
        return Err(format!("refusing insecure manifest URL {url}"));
    }
    let mut resp = agent(MANIFEST_TIMEOUT, &url)
        .get(&url)
        .header("User-Agent", &user_agent(running_version))
        .header("Accept", "application/json, application/octet-stream")
        .call()
        .map_err(|e| format!("could not reach the update server: {e}"))?;
    match resp.status().as_u16() {
        200..300 => {}
        404 => return Err("no release published yet".into()),
        code => return Err(format!("update server answered HTTP {code}")),
    }
    let text = resp.body_mut().with_config().limit(MAX_MANIFEST_BYTES).read_to_string().map_err(|e| format!("could not read the manifest: {e}"))?;
    parse_manifest(&text, PUBLIC_KEY_HEX)
}

/// The latest release when it is newer than `running_version`, else `None`.
pub fn check(running_version: &str) -> Result<Option<Manifest>, String> {
    let m = fetch_manifest(running_version)?;
    match compare_versions(&m.version, running_version) {
        Some(Ordering::Greater) => Ok(Some(m)),
        Some(_) => Ok(None),
        None => Err(format!("cannot compare versions {} and {running_version}", m.version)),
    }
}

/// Streams the manifest's archive to `dest`, checking its size and SHA-256 as it lands;
/// `progress` hears the bytes so far and the total. A failed download leaves no file.
pub fn download(m: &Manifest, running_version: &str, dest: &Path, progress: &dyn Fn(u64, u64)) -> Result<(), String> {
    let result = download_inner(m, running_version, dest, progress);
    if result.is_err() {
        std::fs::remove_file(dest).ok();
    }
    result
}

fn download_inner(m: &Manifest, running_version: &str, dest: &Path, progress: &dyn Fn(u64, u64)) -> Result<(), String> {
    if !allowed_url(&m.url) {
        return Err("refusing insecure download URL".into());
    }
    let mut resp = agent(DOWNLOAD_TIMEOUT, &m.url)
        .get(&m.url)
        .header("User-Agent", &user_agent(running_version))
        .call()
        .map_err(|e| format!("download failed: {e}"))?;
    let code = resp.status().as_u16();
    if !(200..300).contains(&code) {
        return Err(format!("download returned HTTP {code}"));
    }
    let mut file = std::fs::File::create(dest).map_err(|e| format!("could not write the update: {e}"))?;
    let mut reader = resp.body_mut().with_config().limit(m.size + 1).reader();
    let mut hasher = Sha256::new();
    let mut buf = vec![0u8; 64 * 1024];
    let mut written: u64 = 0;
    progress(0, m.size);
    loop {
        let n = reader.read(&mut buf).map_err(|e| format!("download interrupted: {e}"))?;
        if n == 0 {
            break;
        }
        written += n as u64;
        if written > m.size {
            return Err("download is larger than the manifest says".into());
        }
        hasher.update(&buf[..n]);
        file.write_all(&buf[..n]).map_err(|e| format!("disk write failed: {e}"))?;
        progress(written, m.size);
    }
    file.sync_all().map_err(|e| format!("sync failed: {e}"))?;
    if written != m.size {
        return Err(format!("downloaded {written} bytes, expected {}", m.size));
    }
    if hex_encode(&hasher.finalize()) != m.sha256 {
        return Err("the update's SHA-256 does not match the manifest".into());
    }
    Ok(())
}

#[cfg(test)]
mod tests;