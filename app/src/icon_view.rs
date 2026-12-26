//! Workspace and page icons: asynchronous, bounded fetch and decoded LRU.
use std::cell::RefCell;
use std::collections::HashMap;
use std::sync::Arc;
use std::sync::atomic::{AtomicU64, Ordering};
use std::time::Duration;

use crate::state::AppState;
use notion_ui::{Pal, TextStyles as T, icons};
use rune::{El, el, row, text};

/// Decoded icons kept (the Icons tab of the page icon picker alone shows hundreds).
const MAX_ENTRIES: usize = 1024;
const MAX_IMAGE_BYTES: u64 = 4 * 1024 * 1024;

#[derive(Debug, PartialEq, Eq)]
enum IconKind<'a> {
    Emoji(&'a str),
    Url,
    Builtin,
    Attachment,
    /// A workspace's custom emoji: `notion://custom_emoji/<space_id>/<emoji_id>`.
    CustomEmoji,
    None,
}

const CUSTOM_EMOJI: &str = "notion://custom_emoji/";

/// `notion://custom_emoji/<space_id>/<emoji_id>` → (space, emoji).
fn custom_emoji(icon: &str) -> Option<(&str, &str)> {
    let (space, emoji) = icon.strip_prefix(CUSTOM_EMOJI)?.split_once('/')?;
    let id = |s: &str| !s.is_empty() && s.chars().all(|c| c.is_ascii_hexdigit() || c == '-');
    (id(space) && id(emoji)).then_some((space, emoji))
}

/// Whether `icon` is drawn as an image (and not as emoji text).
pub(crate) fn is_image(icon: &str) -> bool {
    matches!(
        classify(Some(icon)),
        IconKind::Url | IconKind::Builtin | IconKind::Attachment | IconKind::CustomEmoji
    ) || icon.starts_with("notion://")
}

fn classify(icon: Option<&str>) -> IconKind<'_> {
    let Some(icon) = icon.filter(|s| !s.is_empty()) else {
        return IconKind::None;
    };
    if icon.starts_with("https://") || icon.starts_with("http://") {
        IconKind::Url
    } else if icon.starts_with("/icons/") && !icon.contains("..") {
        IconKind::Builtin
    } else if icon.starts_with("attachment:") {
        IconKind::Attachment
    } else if custom_emoji(icon).is_some() {
        IconKind::CustomEmoji
    } else if icon.chars().any(|c| (c as u32) >= 0x2000) && !icon.chars().any(char::is_whitespace) {
        IconKind::Emoji(icon)
    } else {
        IconKind::None
    }
}

struct Task {
    key: String,
    generation: u64,
    url: String,
    table: String,
    id: String,
    space: String,
    store: notion_store::StoreHandle,
    client: Arc<notion_api::Client>,
}
struct ResultBytes {
    key: String,
    generation: u64,
    bytes: Option<Vec<u8>>,
}
enum Status {
    Pending,
    Decoding(rune::Image),
    Ready(rune::Image),
    Failed,
}
struct Entry {
    status: Status,
    used: u64,
    /// Decode size in points (small for chrome, large for the page header).
    decode: f32,
}

/// Images decode at one of two sizes: chrome rows (≤ 32 pt) and the 78 pt page icon.
fn decode_size(size: f32) -> f32 {
    if size > 32.0 { 80.0 } else { 24.0 }
}

/// Network and disk access run on a fixed worker pool. The UI holds only
/// bounded decoded handles; Rune's own decoder runs off the UI thread too.
pub struct IconCache {
    cache: rune::ImageCache,
    entries: RefCell<HashMap<String, Entry>>,
    clock: RefCell<u64>,
    generation: Arc<AtomicU64>,
    tasks: Option<crossbeam_channel::Sender<Task>>,
    results: Option<crossbeam_channel::Receiver<ResultBytes>>,
}
impl Default for IconCache {
    fn default() -> Self {
        Self {
            cache: rune::ImageCache::new(Arc::new(|| {})),
            entries: RefCell::new(HashMap::new()),
            clock: RefCell::new(0),
            generation: Arc::new(AtomicU64::new(0)),
            tasks: None,
            results: None,
        }
    }
}
impl IconCache {
    pub fn setup(&mut self, wake: rune::Waker) {
        self.cache = rune::ImageCache::new(wake.clone());
        let (tx, rx) = crossbeam_channel::unbounded::<Task>();
        let (done_tx, done_rx) = crossbeam_channel::unbounded();
        for _ in 0..3 {
            let rx = rx.clone();
            let tx = done_tx.clone();
            let wake = wake.clone();
            let generation = self.generation.clone();
            std::thread::Builder::new()
                .name("notion-icons".into())
                .spawn(move || {
                    let config = ureq::config::Config::builder()
                        .timeout_global(Some(Duration::from_secs(20)))
                        .build();
                    let agent = ureq::Agent::new_with_config(config);
                    while let Ok(task) = rx.recv() {
                        if task.generation != generation.load(Ordering::Relaxed) {
                            continue;
                        }
                        let bytes = fetch(&agent, &task);
                        if task.generation == generation.load(Ordering::Relaxed)
                            && tx
                                .send(ResultBytes {
                                    key: task.key,
                                    generation: task.generation,
                                    bytes,
                                })
                                .is_ok()
                        {
                            wake();
                        }
                    }
                })
                .expect("icon worker");
        }
        self.tasks = Some(tx);
        self.results = Some(done_rx);
    }

    fn image(
        &self,
        s: &AppState,
        icon: &str,
        table: &str,
        id: &str,
        space: &str,
        size: f32,
    ) -> Option<rune::Image> {
        let decode = decode_size(size);
        let key = cache_key(icon, table, id, space, decode);
        let mut now = self.clock.borrow_mut();
        *now += 1;
        let mut entries = self.entries.borrow_mut();
        if let Some(entry) = entries.get_mut(&key) {
            entry.used = *now;
            return match &entry.status {
                Status::Ready(image) => Some(image.clone()),
                _ => None,
            };
        }
        let (Some(tasks), Some(store), Some(client)) =
            (&self.tasks, s.store.as_ref(), &s.sync.client)
        else {
            return None;
        };
        let task = Task {
            key: key.clone(),
            generation: self.generation.load(Ordering::Relaxed),
            url: icon.to_owned(),
            table: table.to_owned(),
            id: id.to_owned(),
            space: space.to_owned(),
            store: store.handle().clone(),
            client: client.clone(),
        };
        if entries.len() >= MAX_ENTRIES {
            // Do not evict in-flight work: it would be submitted repeatedly on each view.
            if let Some(oldest) = entries
                .iter()
                .filter(|(_, e)| !matches!(e.status, Status::Pending | Status::Decoding(_)))
                .min_by_key(|(_, e)| e.used)
                .map(|(k, _)| k.clone())
            {
                entries.remove(&oldest);
            } else {
                return None;
            }
        }
        if tasks.send(task).is_ok() {
            entries.insert(
                key,
                Entry {
                    status: Status::Pending,
                    used: *now,
                    decode,
                },
            );
        }
        None
    }

    pub fn poll(&self) -> bool {
        let mut changed = false;
        let mut entries = self.entries.borrow_mut();
        if let Some(rx) = &self.results {
            while let Ok(result) = rx.try_recv() {
                if result.generation != self.generation.load(Ordering::Relaxed) {
                    continue;
                }
                if let Some(entry) = entries.get_mut(&result.key) {
                    entry.status = match result.bytes {
                        Some(bytes) => Status::Decoding(self.cache.load_scaled(bytes, entry.decode, 2.0)),
                        None => Status::Failed,
                    };
                    changed = true;
                }
            }
        }
        for entry in entries.values_mut() {
            if let Status::Decoding(image) = &entry.status
                && image.is_ready()
            {
                entry.status = if image.error().is_none() {
                    Status::Ready(image.clone())
                } else {
                    Status::Failed
                };
                changed = true;
            }
        }
        changed
    }

    pub fn clear(&self) {
        self.generation.fetch_add(1, Ordering::Relaxed);
        self.entries.borrow_mut().clear();
    }

    /// Deterministic, offline image fixture for headless scenes.
    pub fn fixture(&self, url: &str, bytes: &[u8]) {
        // Both decode sizes: chrome rows and the page header.
        for decode in [24.0, 80.0] {
            let image = self.cache.load_scaled(bytes.to_vec(), decode, 2.0);
            if image.wait().is_ok() {
                self.entries.borrow_mut().insert(
                    cache_key(url, "space", "space-2", "space-2", decode),
                    Entry {
                        status: Status::Ready(image),
                        used: 0,
                        decode,
                    },
                );
            }
        }
    }
}

fn cache_key(url: &str, table: &str, id: &str, space: &str, decode: f32) -> String {
    format!("{}\0{decode}", request_key(url, table, id, space))
}
fn request_key(url: &str, table: &str, id: &str, space: &str) -> String {
    if needs_signature(url) {
        format!("{url}\0{table}\0{id}\0{space}")
    } else {
        url.to_owned()
    }
}
pub(crate) fn needs_signature(url: &str) -> bool {
    url.starts_with("attachment:")
        || url.contains("prod-files-secure")
        || url.contains("secure.notion-static.com")
        || url.contains("secure.notion-static")
        || url.contains("s3.us-west-2.amazonaws.com/secure")
        || url.contains("s3-us-west-2.amazonaws.com/secure")
}
pub(crate) fn signed_url(value: &serde_json::Value) -> Option<&str> {
    value
        .as_str()
        .filter(|s| s.starts_with("https://"))
        .or_else(|| value.get("signedUrl").and_then(signed_url))
        .or_else(|| value.get("url").and_then(signed_url))
        .or_else(|| value.get("signedUrls").and_then(signed_url))
        .or_else(|| {
            value
                .as_array()
                .and_then(|a| a.first())
                .and_then(signed_url)
        })
        .or_else(|| {
            value
                .as_object()
                .and_then(|m| (m.len() == 1).then(|| m.values().next()).flatten())
                .and_then(signed_url)
        })
}
fn fetch(agent: &ureq::Agent, task: &Task) -> Option<Vec<u8>> {
    let cache_key = blake3::hash(task.url.as_bytes()).to_hex().to_string();
    if let Some(path) = task.store.image_path(&cache_key).ok().flatten() {
        if let Ok(bytes) = std::fs::read(path) {
            task.store.image_touch(&cache_key);
            return Some(bytes);
        }
    }
    // A custom emoji resolves to its record's image, signed against that record.
    let (source, table, id, space) = match custom_emoji(&task.url) {
        Some((space, emoji)) => (
            task.client.custom_emoji_url(space, emoji).ok().flatten()?,
            "custom_emoji",
            emoji,
            space,
        ),
        None => (task.url.clone(), task.table.as_str(), task.id.as_str(), task.space.as_str()),
    };
    let url = if needs_signature(&source) {
        let req = notion_api::bodies::signed_file_url_request(&source, table, id, space);
        let response = task
            .client
            .get_signed_file_urls_for_space(space, &[req])
            .ok()?;
        signed_url(&response)?.to_owned()
    } else if source.starts_with("/icons/") {
        format!("https://www.notion.so{source}")
    } else if source.starts_with("https://") || source.starts_with("http://") {
        source
    } else {
        return None;
    };
    let mut request = agent.get(&url);
    // Notion's file host wants the session's cookies with its signed URLs (only Notion's hosts get them).
    if crate::image_blocks::is_notion_host(&url) {
        request = request.header("cookie", task.client.session().cookie_header());
    }
    let mut response = request.call().ok()?;
    let bytes = response
        .body_mut()
        .with_config()
        .limit(MAX_IMAGE_BYTES)
        .read_to_vec()
        .ok()?;
    if bytes.is_empty() {
        return None;
    }
    task.store.image_insert(&cache_key, bytes.clone());
    Some(bytes)
}
fn rendered(s: &AppState, icon: &str, table: &str, id: &str, space: &str, size: f32) -> Option<El> {
    let image = s.icons.image(s, icon, table, id, space, size)?;
    Some(
        el().size(size, size)
            .radius(4.0)
            .pixels_fit(image.pixels(), rune::SurfaceFit::Fit),
    )
}

/// An image page icon for the editor (`notion_editor::EditorHooks::icon`): `None` while it
/// loads or when `icon` is not an image.
pub fn editor_image(s: &AppState, icon: &str, block_id: &str, size: f32, dark: bool) -> Option<El> {
    if !matches!(classify(Some(icon)), IconKind::Url | IconKind::Builtin | IconKind::Attachment | IconKind::CustomEmoji) {
        return None;
    }
    let space = s
        .records
        .get("block", block_id)
        .and_then(|record| record.space_id())
        .or(s.active_space.as_deref())
        .unwrap_or_default();
    rendered(s, &themed(icon, dark), "block", block_id, space, size)
}

/// Notion draws its built-in icons lighter in dark mode (`?mode=dark` on notion.so).
fn themed(icon: &str, dark: bool) -> std::borrow::Cow<'_, str> {
    if dark && icon.starts_with("/icons/") && !icon.contains('?') {
        format!("{icon}?mode=dark").into()
    } else {
        icon.into()
    }
}

pub fn page(s: &AppState, icon: Option<&str>, page_id: &str, pal: &'static Pal, size: f32) -> El {
    record(s, icon, "block", page_id, pal, size)
}
pub fn record(
    s: &AppState,
    icon: Option<&str>,
    table: &str,
    page_id: &str,
    pal: &'static Pal,
    size: f32,
) -> El {
    let content = match classify(icon) {
        IconKind::Emoji(icon) => text(icon.to_owned()).font(T::CHROME),
        IconKind::Url | IconKind::Builtin | IconKind::Attachment | IconKind::CustomEmoji => rendered(
            s,
            &themed(icon.unwrap_or_default(), pal.dark),
            table,
            page_id,
            s.records
                .get(table, page_id)
                .and_then(|record| record.space_id())
                .or(s.active_space.as_deref())
                .unwrap_or_default(),
            size,
        )
        .unwrap_or_else(|| icons::ic(&icons::FILE_TEXT, size - 3.0, pal.text_muted)),
        IconKind::None => icons::ic(&icons::FILE_TEXT, size - 3.0, pal.text_muted),
    };
    row().size(size, size).center().child(content)
}
pub fn workspace(
    s: &AppState,
    icon: Option<&str>,
    name: &str,
    space_id: &str,
    pal: &'static Pal,
    size: f32,
) -> El {
    badge(s, icon, name, "space", space_id, space_id, pal, size)
}

/// A teamspace badge in a breadcrumb: its emoji/image icon, or its initial.
pub fn team(
    s: &AppState,
    icon: Option<&str>,
    name: &str,
    team_id: &str,
    pal: &'static Pal,
    size: f32,
) -> El {
    let space_id = s
        .records
        .get("team", team_id)
        .and_then(|record| record.space_id())
        .or(s.active_space.as_deref())
        .unwrap_or_default();
    badge(s, icon, name, "team", team_id, space_id, pal, size)
}

fn badge(
    s: &AppState,
    icon: Option<&str>,
    name: &str,
    table: &str,
    id: &str,
    space_id: &str,
    pal: &'static Pal,
    size: f32,
) -> El {
    let fallback = || {
        text(
            name.chars()
                .next()
                .unwrap_or('N')
                .to_uppercase()
                .to_string(),
        )
        .font(T::CHROME_MEDIUM)
        .color(pal.text_muted)
    };
    let content = match classify(icon) {
        IconKind::Emoji(icon) => text(icon.to_owned()).font(T::CHROME),
        IconKind::Url | IconKind::Builtin | IconKind::Attachment | IconKind::CustomEmoji => rendered(
            s,
            icon.unwrap_or_default(),
            table,
            id,
            space_id,
            size,
        )
        .unwrap_or_else(fallback),
        IconKind::None => fallback(),
    };
    row()
        .size(size, size)
        .center()
        .radius(4.0)
        .fill(pal.surface)
        .border(1.0, pal.border)
        .child(content)
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn icon_kinds() {
        assert_eq!(classify(Some("🌻")), IconKind::Emoji("🌻"));
        assert_eq!(classify(Some("https://example.com/a.png")), IconKind::Url);
        assert_eq!(classify(Some("/icons/music_gray.svg")), IconKind::Builtin);
        assert_eq!(classify(Some("attachment:id:name")), IconKind::Attachment);
        let custom = "notion://custom_emoji/0dd972c4-057d-413e-abaa-dfb4a161d119/18fb710a-2ac4-80e3-88d7-007a9c6ce4a4";
        assert_eq!(classify(Some(custom)), IconKind::CustomEmoji);
        assert_eq!(
            custom_emoji(custom),
            Some(("0dd972c4-057d-413e-abaa-dfb4a161d119", "18fb710a-2ac4-80e3-88d7-007a9c6ce4a4"))
        );
        assert_eq!(classify(Some("notion://custom_emoji/a/../b")), IconKind::None);
        assert!(is_image(custom) && is_image("notion://unknown/x") && !is_image("🌻"));
        assert_eq!(classify(Some("unexpected")), IconKind::None);
        assert_eq!(classify(Some("")), IconKind::None);
    }
    #[test]
    fn signed_file_detection_and_responses() {
        assert!(needs_signature("attachment:abc:test.png"));
        assert!(needs_signature(
            "https://s3.us-west-2.amazonaws.com/secure.notion-static.com/x"
        ));
        assert!(!needs_signature(
            "https://s3-us-west-2.amazonaws.com/public.notion-static.com/x"
        ));
        assert_eq!(
            signed_url(&serde_json::json!({"signedUrls":["https://example.org/a"]})),
            Some("https://example.org/a")
        );
    }
    #[test]
    fn fetches_and_persists_image_bytes_offline() {
        use std::io::{Read, Write};
        let listener = std::net::TcpListener::bind("127.0.0.1:0").unwrap();
        let url = format!("http://{}/image", listener.local_addr().unwrap());
        let server = std::thread::spawn(move || {
            let (mut stream, _) = listener.accept().unwrap();
            let mut request = [0; 1024];
            let _ = stream.read(&mut request);
            stream
                .write_all(b"HTTP/1.1 200 OK\r\nContent-Length: 4\r\nConnection: close\r\n\r\ntest")
                .unwrap();
        });
        let dir = tempfile::tempdir().unwrap();
        let store = notion_store::Store::open(dir.path()).unwrap();
        let task = Task {
            key: url.clone(),
            generation: 0,
            url: url.clone(),
            table: "block".into(),
            id: "p".into(),
            space: "s".into(),
            store: store.handle().clone(),
            client: Arc::new(notion_api::Client::new(
                notion_api::Session::new("fake", "u"),
                "fake",
            )),
        };
        let agent = ureq::Agent::new_with_defaults();
        assert_eq!(fetch(&agent, &task), Some(b"test".to_vec()));
        server.join().unwrap();
        task.store.flush().unwrap();
        let key = blake3::hash(url.as_bytes()).to_hex().to_string();
        assert!(task.store.image_path(&key).unwrap().is_some());
        // The listener is gone; this succeeds only via the persistent cache.
        assert_eq!(fetch(&agent, &task), Some(b"test".to_vec()));
    }

    #[test]
    fn fixture_decodes_and_clear_removes_it() {
        let cache = IconCache::default();
        let svg = br##"<svg xmlns="http://www.w3.org/2000/svg" width="16" height="16"><rect width="16" height="16" fill="#fc0"/></svg>"##;
        cache.fixture("https://example.com/a.svg", svg);
        assert!(matches!(
            cache
                .entries
                .borrow()
                .get(&cache_key("https://example.com/a.svg", "space", "space-2", "space-2", 24.0))
                .map(|e| &e.status),
            Some(Status::Ready(_))
        ));
        cache.clear();
        assert!(cache.entries.borrow().is_empty());
    }
}
