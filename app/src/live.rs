//! Live snapshots: a headless run (`--snap`) that signs in with a real session, opens one real
//! page and captures it, so Rotion can be compared with Notion page by page.
//!
//! ```sh
//! ROTION_DATA_DIR=/copy/of/data ROTION_LIVE_SESSION=session.json ROTION_LIVE_PAGE=<id> \
//!   ./target/debug/rotion --realtime --at 12 --settle --snap out.png --theme dark
//! ```
//!
//! Only active together with `--snap` or `--tree`, so the real app never reads these variables.
//! Point `ROTION_DATA_DIR` at a copy of the app's data: the run is read-only towards Notion (no
//! write pump, pending writes are never sent) but it does save tabs and records to its store.

use std::path::PathBuf;
use std::sync::OnceLock;
use std::sync::atomic::{AtomicBool, Ordering};

use crate::state::{AppState, Phase};

struct Live {
    page: String,
    session: Option<PathBuf>,
}

fn live() -> Option<&'static Live> {
    static LIVE: OnceLock<Option<Live>> = OnceLock::new();
    LIVE.get_or_init(|| {
        let capture = std::env::args().any(|arg| arg.starts_with("--snap") || arg.starts_with("--tree"));
        let page = std::env::var("ROTION_LIVE_PAGE").ok().filter(|p| !p.trim().is_empty())?;
        capture.then(|| Live {
            page: normalize_id(page.trim()),
            session: std::env::var_os("ROTION_LIVE_SESSION").map(PathBuf::from),
        })
    })
    .as_ref()
}

/// Accepts a dashed id, a bare 32-hex id or a Notion URL ending in one.
fn normalize_id(raw: &str) -> String {
    let tail = raw.rsplit(['/', '-', '?', '#']).find(|part| part.len() == 32 && part.chars().all(|c| c.is_ascii_hexdigit()));
    let hex: String = match tail {
        Some(hex) => hex.to_owned(),
        None => raw.chars().filter(|c| c.is_ascii_hexdigit()).collect(),
    };
    if hex.len() != 32 {
        return raw.to_owned();
    }
    let hex = hex.to_ascii_lowercase();
    format!("{}-{}-{}-{}-{}", &hex[..8], &hex[8..12], &hex[12..16], &hex[16..20], &hex[20..])
}

/// A live snapshot run is active.
pub fn active() -> bool {
    live().is_some()
}

/// The page this run opens.
pub fn page() -> Option<&'static str> {
    live().map(|l| l.page.as_str())
}

/// The session from `ROTION_LIVE_SESSION` (the keychain JSON), instead of the keychain.
pub fn session() -> Option<Result<notion_api::Session, String>> {
    let path = live()?.session.as_ref()?;
    Some(
        std::fs::read_to_string(path)
            .map_err(|e| format!("ROTION_LIVE_SESSION: {e}"))
            .and_then(|json| serde_json::from_str(json.trim()).map_err(|e| format!("ROTION_LIVE_SESSION: {e}"))),
    )
}

static OPENED: AtomicBool = AtomicBool::new(false);

/// Startup finished: replace the restored tabs with one tab on the live page.
pub fn open(s: &mut AppState, tx: &mut rune::Tx) {
    let Some(page) = page() else { return };
    // The page's own workspace, so sidebar and breadcrumbs match Notion.
    let space = std::env::var("ROTION_LIVE_SPACE")
        .ok()
        .filter(|space| !space.is_empty())
        .or_else(|| s.records.get("block", page).and_then(|record| record.space_id()).map(str::to_owned));
    if let Some(space) = space {
        crate::flows::switch_space(s, &space, tx);
    }
    s.tabs = crate::tabs::Tabs::default();
    s.open_location(crate::tabs::Location::Page(page.to_owned()), true, tx);
    OPENED.store(true, Ordering::SeqCst);
}

/// `ROTION_LIVE_SCROLL=<points>`: capture further down a long page.
fn scroll_target() -> Option<f32> {
    std::env::var("ROTION_LIVE_SCROLL").ok().and_then(|y| y.parse::<f32>().ok()).filter(|y| *y > 0.0)
}

static SCROLLED: AtomicBool = AtomicBool::new(false);

/// From the app's poll: once the page has loaded, scroll it (pages and full-page databases).
pub fn poll(s: &mut AppState, tx: &mut rune::Tx) -> bool {
    let Some(y) = scroll_target().filter(|_| active()) else { return false };
    if SCROLLED.load(Ordering::SeqCst) || !idle(s) {
        return false;
    }
    SCROLLED.store(true, Ordering::SeqCst);
    if let Some(tab) = s.tabs.active_tab_mut() {
        tab.editor.set_scroll_y(y);
        tab.editor.restore_scroll_now(tx);
    }
    tx.scroll_to_y("page-scroll", y);
    tx.scroll_to_y("db-table", y);
    // Scrolling reveals new rows and pictures: wait for those too.
    *BUSY_AT.lock().unwrap_or_else(std::sync::PoisonError::into_inner) = Some(std::time::Instant::now());
    true
}

fn idle(s: &AppState) -> bool {
    s.phase == Phase::Ready && OPENED.load(Ordering::SeqCst) && s.sync.jobs.is_empty() && !s.images.busy()
}

static BUSY_AT: std::sync::Mutex<Option<std::time::Instant>> = std::sync::Mutex::new(None);

/// How long nothing may load before the capture: follow-up requests (a database query after its
/// page arrived) start a moment after the previous answer.
const QUIET: std::time::Duration = std::time::Duration::from_millis(400);

/// `--settle` readiness: the page is open and nothing has loaded for `QUIET`.
pub fn ready(s: &AppState) -> bool {
    if !active() {
        return true;
    }
    let idle = idle(s) && (scroll_target().is_none() || SCROLLED.load(Ordering::SeqCst));
    let mut busy_at = BUSY_AT.lock().unwrap_or_else(std::sync::PoisonError::into_inner);
    let now = std::time::Instant::now();
    if !idle {
        *busy_at = Some(now);
        return false;
    }
    let since = *busy_at.get_or_insert(now);
    now.duration_since(since) >= QUIET
}

#[cfg(test)]
mod tests {
    use super::normalize_id;

    #[test]
    fn ids_from_urls_and_bare_hex() {
        let want = "7f08c89c-5c07-4735-9255-5b4b4da7a8d1";
        assert_eq!(normalize_id("https://app.notion.com/p/Willkommen-bei-Alpenglow-7f08c89c5c07473592555b4b4da7a8d1"), want);
        assert_eq!(normalize_id("7f08c89c5c07473592555b4b4da7a8d1"), want);
        assert_eq!(normalize_id(want), want);
    }
}