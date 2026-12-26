//! Image blocks: fetch, disk cache, decode and the large view.
//!
//! Notion hands out file URLs with a signature that expires, so the disk cache is keyed by
//! what stays the same: the block and its file id (`attachment:<file id>:<name>`, a Notion
//! file URL without its query) or, for any other image, the URL itself. A block whose file
//! changes gets the new picture and its old file is deleted (`StoreHandle::image_replace`);
//! while the file stays the same it shows from the cache, offline too.
use std::cell::RefCell;
use std::collections::HashMap;
use std::path::Path;
use std::sync::atomic::{AtomicU64, Ordering};
use std::sync::Arc;
use std::time::Duration;

use crate::state::AppState;
use notion_editor::HostImage;
use notion_ui::{Pal, TextStyles as T, icons};
use rune::{Color, El, Tx, col, el, row, text};

/// Largest image downloaded (Notion's paid plans allow big uploads).
const MAX_IMAGE_BYTES: u64 = 64 * 1024 * 1024;
/// A picture that failed to load (offline, say) is tried again after this long.
const RETRY_AFTER: Duration = Duration::from_secs(20);
/// A preview that failed (too large, locked, offline) is tried again after this long: each
/// try may download the file.
const PREVIEW_RETRY_AFTER: Duration = Duration::from_secs(300);
/// Largest file downloaded just for a preview (a click still opens larger ones).
const MAX_PREVIEW_BYTES: u64 = 40 * 1024 * 1024;
/// Width in pixels a preview is drawn at: the text column's width at 2×.
const PREVIEW_PX: u32 = crate::preview::PREVIEW_PX;
/// Decoded page pictures kept in memory (drawn ones stay alive anyway).
const MAX_ENTRIES: usize = 48;
/// Device pixels per point the page pictures decode at.
const SCALE: f32 = 2.0;
/// Page pictures decode in steps of this width, so a resized window reuses them.
const WIDTH_STEP: f32 = 256.0;

/// What a picture is decoded for: the page (downsampled to the column) or the large view.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
enum Decode {
    /// Longest side in points.
    Page(u32),
    Full,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum PreviewKind {
    /// An uploaded picture.
    Image,
    /// The first page of a PDF block, drawn with CoreGraphics.
    PdfPage,
    /// A Quick Look thumbnail of a file or video block.
    QuickLook,
    /// A page cover or a cover-picker gallery thumbnail.
    Cover,
}
struct Task {
    key: String,
    generation: u64,
    block_id: String,
    source: String,
    preview: PreviewKind,
    space: String,
    store: Option<notion_store::StoreHandle>,
    client: Option<Arc<notion_api::Client>>,
}
struct Fetched {
    key: String,
    generation: u64,
    bytes: Option<Vec<u8>>,
}
enum Status {
    Pending,
    Decoding(rune::Image),
    Ready(rune::Image),
    Failed(std::time::Instant),
}
struct Entry {
    status: Status,
    used: u64,
    decode: Decode,
}

pub struct ImageBlocks {
    cache: rune::ImageCache,
    entries: RefCell<HashMap<String, Entry>>,
    /// Offline scene pictures by disk cache key: any decode width is served from these.
    fixtures: RefCell<HashMap<String, Vec<u8>>>,
    clock: RefCell<u64>,
    generation: Arc<AtomicU64>,
    tasks: Option<crossbeam_channel::Sender<Task>>,
    results: Option<crossbeam_channel::Receiver<Fetched>>,
}
impl Default for ImageBlocks {
    fn default() -> Self {
        Self {
            cache: rune::ImageCache::new(Arc::new(|| {})),
            entries: RefCell::new(HashMap::new()),
            fixtures: RefCell::new(HashMap::new()),
            clock: RefCell::new(0),
            generation: Arc::new(AtomicU64::new(0)),
            tasks: None,
            results: None,
        }
    }
}

impl ImageBlocks {
    pub fn setup(&mut self, wake: rune::Waker) {
        self.cache = rune::ImageCache::new(wake.clone());
        let (tx, rx) = crossbeam_channel::unbounded::<Task>();
        let (done_tx, done_rx) = crossbeam_channel::unbounded();
        for _ in 0..3 {
            let rx = rx.clone();
            let done = done_tx.clone();
            let wake = wake.clone();
            let generation = self.generation.clone();
            std::thread::Builder::new()
                .name("notion-images".into())
                .spawn(move || {
                    let config = ureq::config::Config::builder()
                        .timeout_global(Some(Duration::from_secs(60)))
                        .build();
                    let agent = ureq::Agent::new_with_config(config);
                    while let Ok(task) = rx.recv() {
                        if task.generation != generation.load(Ordering::Relaxed) {
                            continue;
                        }
                        let bytes = load(&agent, &task);
                        let fetched = Fetched { key: task.key, generation: task.generation, bytes };
                        if fetched.generation == generation.load(Ordering::Relaxed) && done.send(fetched).is_ok() {
                            wake();
                        }
                    }
                })
                .expect("image worker");
        }
        self.tasks = Some(tx);
        self.results = Some(done_rx);
    }

    /// The picture of `block_id` showing `source` (a picture, a PDF page or a Quick Look
    /// preview), decoded for `decode`; queues the load.
    fn picture(&self, s: &AppState, block_id: &str, source: &str, decode: Decode, preview: PreviewKind) -> HostImage {
        let cache_key = match preview {
            PreviewKind::Image => disk_key(block_id, source),
            PreviewKind::PdfPage => crate::preview::pdf_disk_key(block_id, source),
            PreviewKind::QuickLook => crate::preview::preview_disk_key(block_id, source),
            PreviewKind::Cover => cover_disk_key(block_id, source),
        };
        let key = format!("{cache_key}\0{decode:?}");
        let retry = if matches!(preview, PreviewKind::Image | PreviewKind::Cover) { RETRY_AFTER } else { PREVIEW_RETRY_AFTER };
        let mut now = self.clock.borrow_mut();
        *now += 1;
        let mut entries = self.entries.borrow_mut();
        if let Some(entry) = entries.get_mut(&key) {
            entry.used = *now;
            match &entry.status {
                Status::Ready(image) => return HostImage::Ready(image.clone()),
                Status::Failed(at) if at.elapsed() < retry => return HostImage::Failed,
                Status::Failed(_) => {
                    entries.remove(&key);
                }
                _ => return HostImage::Loading,
            }
        }
        // Headless scenes: decode an offline fixture on demand for whatever width the
        // layout drew at (wide and full-width images change with the window and resize).
        if matches!(preview, PreviewKind::Image) {
            let fixture = self.fixtures.borrow().get(&cache_key).cloned();
            if let Some(bytes) = fixture {
                let image = match decode {
                    Decode::Page(side) => self.cache.load_scaled(bytes, side as f32, SCALE),
                    Decode::Full => self.cache.load(bytes),
                };
                if image.wait().is_ok() && image.error().is_none() {
                    entries.insert(key.clone(), Entry { status: Status::Ready(image.clone()), used: *now, decode });
                    return HostImage::Ready(image);
                }
            }
        }
        let Some(tasks) = &self.tasks else { return HostImage::Loading };
        if entries.len() >= MAX_ENTRIES {
            // In-flight work stays: dropping it would queue it again on the next frame.
            let oldest = entries
                .iter()
                .filter(|(_, e)| !matches!(e.status, Status::Pending | Status::Decoding(_)))
                .min_by_key(|(_, e)| e.used)
                .map(|(k, _)| k.clone());
            match oldest {
                Some(oldest) => {
                    entries.remove(&oldest);
                }
                None => return HostImage::Loading,
            }
        }
        let task = Task {
            key: key.clone(),
            generation: self.generation.load(Ordering::Relaxed),
            block_id: block_id.to_owned(),
            source: source.to_owned(),
            preview,
            space: space_of(s, block_id),
            store: s.store.as_ref().map(|store| store.handle().clone()),
            client: s.sync.client.clone(),
        };
        if tasks.send(task).is_ok() {
            entries.insert(key, Entry { status: Status::Pending, used: *now, decode });
        }
        HostImage::Loading
    }

    /// A decoded page picture of the block, whatever width it was decoded for.
    fn page_picture(&self, block_id: &str, source: &str) -> Option<rune::Image> {
        let prefix = format!("{}\0Page", disk_key(block_id, source));
        self.entries.borrow().iter().find_map(|(key, entry)| match &entry.status {
            Status::Ready(image) if key.starts_with(&prefix) => Some(image.clone()),
            _ => None,
        })
    }

    /// Whether a picture is still downloading or decoding (live snapshots wait for it).
    pub fn busy(&self) -> bool {
        self.entries.borrow().values().any(|entry| matches!(entry.status, Status::Pending | Status::Decoding(_)))
    }

    /// Applies finished downloads and decodes; true when a picture changed.
    pub fn poll(&self) -> bool {
        let mut changed = false;
        let mut entries = self.entries.borrow_mut();
        if let Some(rx) = &self.results {
            while let Ok(fetched) = rx.try_recv() {
                if fetched.generation != self.generation.load(Ordering::Relaxed) {
                    continue;
                }
                if let Some(entry) = entries.get_mut(&fetched.key) {
                    entry.status = match fetched.bytes {
                        Some(bytes) => Status::Decoding(match entry.decode {
                            Decode::Page(side) => self.cache.load_scaled(bytes, side as f32, SCALE),
                            Decode::Full => self.cache.load(bytes),
                        }),
                        None => Status::Failed(std::time::Instant::now()),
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
                    Status::Failed(std::time::Instant::now())
                };
                changed = true;
            }
        }
        // The large view holds one full-size picture: drop the others once decoded.
        let full: Vec<String> = entries
            .iter()
            .filter(|(_, e)| e.decode == Decode::Full && matches!(e.status, Status::Ready(_) | Status::Failed(_)))
            .map(|(k, _)| k.clone())
            .collect();
        if full.len() > 1 {
            let newest = full.iter().max_by_key(|k| entries[*k].used).cloned();
            for key in full.into_iter().filter(|k| Some(k) != newest.as_ref()) {
                entries.remove(&key);
            }
        }
        changed
    }

    /// Forgets every picture (logout, another account); downloads in flight are dropped.
    pub fn clear(&self) {
        self.generation.fetch_add(1, Ordering::Relaxed);
        self.entries.borrow_mut().clear();
    }

    /// Headless scenes: a PDF block's first page, from PDF bytes.
    pub fn fixture_pdf(&self, block_id: &str, source: &str, pdf: &[u8], width: f32) {
        let Some(png) = crate::preview::first_page_png(pdf, PREVIEW_PX) else { return };
        self.fixture_page(crate::preview::pdf_disk_key(block_id, source), png, width);
    }

    /// Headless scenes: a file or video block's preview picture, from PNG bytes.
    pub fn fixture_preview(&self, block_id: &str, source: &str, png: &[u8], width: f32) {
        self.fixture_page(crate::preview::preview_disk_key(block_id, source), png.to_vec(), width);
    }

    fn fixture_page(&self, key: String, png: Vec<u8>, width: f32) {
        let decode = Decode::Page((width * 1.6).ceil() as u32);
        let image = self.cache.load_scaled(png, width * 1.6, SCALE);
        if image.wait().is_ok() {
            self.entries.borrow_mut().insert(
                format!("{key}\0{decode:?}"),
                Entry { status: Status::Ready(image), used: 0, decode },
            );
        }
    }

    /// A page cover or gallery thumbnail decoded for a longest side of `side` points.
    pub(crate) fn cover_picture(&self, s: &AppState, owner: &str, source: &str, side: f32) -> HostImage {
        let side = side.round().clamp(64.0, 1440.0) as u32;
        self.picture(s, owner, source, Decode::Page(side), PreviewKind::Cover)
    }

    /// Headless scenes: offline cover pictures decoded once and shared across `sides`
    /// (the cover asks for a width-dependent step; thumbnails ask for their fixed side).
    pub fn fixture_cover(&self, owner: &str, source: &str, bytes: &[u8], sides: &[f32]) {
        let max = sides.iter().copied().filter(|side| side.is_finite()).fold(0.0f32, f32::max);
        if max <= 0.0 {
            return;
        }
        let image = self.cache.load_scaled(bytes.to_vec(), max, SCALE);
        if image.wait().is_ok() {
            let mut entries = self.entries.borrow_mut();
            for &side in sides {
                let decode = Decode::Page(side.round().clamp(64.0, 1440.0) as u32);
                entries.insert(
                    format!("{}\0{decode:?}", cover_disk_key(owner, source)),
                    Entry { status: Status::Ready(image.clone()), used: 0, decode },
                );
            }
        }
    }

    /// Deterministic, offline picture for headless scenes.
    pub fn fixture(&self, block_id: &str, source: &str, bytes: &[u8], width: f32, aspect: Option<f32>) {
        self.fixtures.borrow_mut().insert(disk_key(block_id, source), bytes.to_vec());
        for decode in [page_decode(width, aspect), Decode::Full] {
            let image = match decode {
                Decode::Page(side) => self.cache.load_scaled(bytes.to_vec(), side as f32, SCALE),
                Decode::Full => self.cache.load(bytes.to_vec()),
            };
            if image.wait().is_ok() {
                self.entries.borrow_mut().insert(
                    format!("{}\0{decode:?}", disk_key(block_id, source)),
                    Entry { status: Status::Ready(image), used: 0, decode },
                );
            }
        }
    }
}

/// Widest image block width decoded in points: enough for a 1400 pt picture at 2× (rounded
/// to the 256 pt step) without decoding huge images at full source resolution.
const MAX_IMAGE_DECODE_WIDTH: f32 = 1800.0;
/// Longest side of an image block's decode in points (4096 px at 2×), keeping tall photos'
/// memory sane while staying sharp at normal window widths.
const MAX_IMAGE_DECODE_SIDE: u32 = 2048;

/// The decode for an image block's picture at its drawn width and aspect.
fn image_decode(width: f32, aspect: Option<f32>) -> Decode {
    match page_decode(width.min(MAX_IMAGE_DECODE_WIDTH), aspect) {
        Decode::Page(side) => Decode::Page(side.min(MAX_IMAGE_DECODE_SIDE)),
        Decode::Full => Decode::Full,
    }
}

/// The page decode for a column `width` points wide: tall pictures need a longer side.
fn page_decode(width: f32, aspect: Option<f32>) -> Decode {
    let width = (width.max(1.0) / WIDTH_STEP).ceil() * WIDTH_STEP;
    let tall = aspect.unwrap_or(1.0).clamp(1.0, 4.0);
    Decode::Page((width * tall).ceil() as u32)
}

pub(crate) fn space_of(s: &AppState, block_id: &str) -> String {
    s.records
        .get("block", base_block_id(block_id))
        .and_then(|record| record.space_id())
        .or(s.active_space.as_deref())
        .unwrap_or_default()
        .to_owned()
}

/// The real block id behind a picture role id: a web bookmark loads its favicon and cover,
/// and a generic embed its favicon, under `<block>:<role>` keys so their disk-cache entries
/// replace independently instead of deleting each other.
pub(crate) fn base_block_id(block_id: &str) -> &str {
    block_id
        .strip_suffix(":bookmark-icon")
        .or_else(|| block_id.strip_suffix(":bookmark-cover"))
        .or_else(|| block_id.strip_suffix(":embed-icon"))
        .unwrap_or(block_id)
}

#[cfg(test)]
mod role_tests {
    use super::*;

    #[test]
    fn picture_roles_use_the_real_block_for_space_and_signing() {
        assert_eq!(base_block_id("block-1:bookmark-icon"), "block-1");
        assert_eq!(base_block_id("block-1:bookmark-cover"), "block-1");
        assert_eq!(base_block_id("block-1:embed-icon"), "block-1");
        assert_eq!(base_block_id("block-1"), "block-1");
        // The role stays part of the cache key, so the icon and cover never replace each other.
        assert_ne!(
            disk_key("block-1:bookmark-icon", "https://example.com/icon.png"),
            disk_key("block-1:bookmark-cover", "https://example.com/cover.png")
        );
    }
}

/// The part of a source that names the file, without a signature or other query: Notion's
/// file id for its own files, else the URL.
pub(crate) fn stable_id(source: &str) -> String {
    if let Some(rest) = source.strip_prefix("attachment:") {
        return format!("attachment:{}", rest.split(':').next().unwrap_or(rest));
    }
    if is_notion_file(source) {
        return source.split(['?', '#']).next().unwrap_or(source).to_owned();
    }
    source.to_owned()
}
fn is_notion_file(url: &str) -> bool {
    let host = url
        .strip_prefix("https://")
        .or_else(|| url.strip_prefix("http://"))
        .and_then(|rest| rest.split('/').next())
        .unwrap_or_default();
    host.ends_with("amazonaws.com")
        || host.ends_with("notion-static.com")
        || host == "file.notion.so"
        || host == "file.notion.com"
        || host == "img.notionusercontent.com"
}

/// Notion's own hosts (`notion.so`, `notion.com` and their subdomains), which may get the
/// session cookie.
pub(crate) fn is_notion_host(url: &str) -> bool {
    let Some(rest) = url.strip_prefix("https://") else { return false };
    let host = rest.split(['/', '?', '#']).next().unwrap_or_default();
    let host = host.rsplit_once('@').map_or(host, |(_, h)| h);
    let host = host.split(':').next().unwrap_or_default().to_ascii_lowercase();
    ["notion.so", "notion.com"].iter().any(|d| host == *d || host.ends_with(&format!(".{d}")))
}

/// `img-<block>@`: every cached version of a block's picture starts with it.
fn disk_prefix(block_id: &str) -> String {
    format!("img-{block_id}@")
}
/// The disk cache key of a block's picture: the block and its file, never a signature.
fn disk_key(block_id: &str, source: &str) -> String {
    let hash = blake3::hash(stable_id(source).as_bytes()).to_hex();
    format!("{}{}", disk_prefix(block_id), &hash[..24])
}
/// `cover-<owner>@`: every cached version of a page cover (or a gallery thumbnail) starts
/// with it, so a new cover replaces the old one on disk.
pub(crate) fn cover_disk_prefix(owner: &str) -> String {
    format!("cover-{owner}@")
}
/// The disk cache key of a page cover: the page (or thumbnail owner) and its source without
/// a signature.
pub(crate) fn cover_disk_key(owner: &str, source: &str) -> String {
    let hash = blake3::hash(stable_id(source).as_bytes()).to_hex();
    format!("{}{}", cover_disk_prefix(owner), &hash[..24])
}

/// The picture's bytes: from the disk cache, else downloaded (signed first when Notion
/// keeps the file private) and cached, replacing the block's older picture.
fn load(agent: &ureq::Agent, task: &Task) -> Option<Vec<u8>> {
    match task.preview {
        PreviewKind::PdfPage => return load_pdf_page(task),
        PreviewKind::QuickLook => return load_quick_look_preview(task),
        PreviewKind::Image | PreviewKind::Cover => {}
    }
    let (key, prefix) = match task.preview {
        PreviewKind::Cover => (
            cover_disk_key(&task.block_id, &task.source),
            cover_disk_prefix(&task.block_id),
        ),
        _ => (disk_key(&task.block_id, &task.source), disk_prefix(&task.block_id)),
    };
    if let Some(store) = &task.store
        && let Some(path) = store.image_path(&key).ok().flatten()
        && let Ok(bytes) = std::fs::read(path)
    {
        store.image_touch(&key);
        return Some(bytes);
    }
    let url = if crate::icon_view::needs_signature(&task.source) {
        let client = task.client.as_ref()?;
        let request = notion_api::bodies::signed_file_url_request(&task.source, "block", base_block_id(&task.block_id), &task.space);
        let response = client.get_signed_file_urls_for_space(&task.space, &[request]).ok()?;
        crate::icon_view::signed_url(&response)?.to_owned()
    } else if task.source.starts_with("https://") || task.source.starts_with("http://") {
        task.source.clone()
    } else {
        return None;
    };
    let mut request = agent.get(&url);
    // Notion's own file host answers its signed URLs only with the session's cookies
    // (`file_token`); no other host ever gets them.
    if is_notion_host(&url)
        && let Some(client) = &task.client
    {
        request = request.header("cookie", client.session().cookie_header());
    }
    let mut response = match request.call() {
        Ok(response) => response,
        Err(e) => {
            log::error!("image {}: {e}", task.block_id);
            return None;
        }
    };
    let bytes = response.body_mut().with_config().limit(MAX_IMAGE_BYTES).read_to_vec().ok()?;
    if bytes.is_empty() {
        return None;
    }
    if let Some(store) = &task.store {
        store.image_replace(&key, &prefix, bytes.clone());
    }
    Some(bytes)
}

/// A cached preview picture, when the store has it.
fn cached_preview(task: &Task, key: &str) -> Option<Vec<u8>> {
    let store = task.store.as_ref()?;
    let path = store.image_path(key).ok().flatten()?;
    let bytes = std::fs::read(path).ok()?;
    store.image_touch(key);
    Some(bytes)
}

/// The block's file bytes, downloaded (and cached) only when it is small enough for a preview.
fn preview_file(task: &Task) -> Option<Vec<u8>> {
    let file = crate::file_blocks::FileRef {
        block_id: &task.block_id,
        source: &task.source,
        space: &task.space,
        store: task.store.as_ref(),
        client: task.client.as_ref(),
    };
    match file.bytes(MAX_PREVIEW_BYTES) {
        Ok(bytes) => Some(bytes),
        Err(e) => {
            log::warn!("preview {}: {e}", task.block_id);
            None
        }
    }
}

/// A PDF block's first page as a PNG: cached, else drawn from its file (cached or downloaded,
/// when it isn't too large for a preview).
fn load_pdf_page(task: &Task) -> Option<Vec<u8>> {
    let key = crate::preview::pdf_disk_key(&task.block_id, &task.source);
    if let Some(bytes) = cached_preview(task, &key) {
        return Some(bytes);
    }
    let pdf = preview_file(task)?;
    let png = crate::preview::first_page_png(&pdf, PREVIEW_PX)?;
    if let Some(store) = &task.store {
        store.image_replace(&key, &crate::preview::pdf_disk_prefix(&task.block_id), png.clone());
    }
    Some(png)
}

/// A file or video block's Quick Look thumbnail as a PNG: cached, else generated from its
/// file (cached or downloaded, when it isn't too large for a preview).
fn load_quick_look_preview(task: &Task) -> Option<Vec<u8>> {
    let key = crate::preview::preview_disk_key(&task.block_id, &task.source);
    if let Some(bytes) = cached_preview(task, &key) {
        return Some(bytes);
    }
    let bytes = preview_file(task)?;
    let png = quick_look_bytes(task, &bytes)?;
    if let Some(store) = &task.store {
        store.image_replace(&key, &crate::preview::preview_disk_prefix(&task.block_id), png.clone());
    }
    Some(png)
}

/// Writes the file under its own name in a temp folder (Quick Look reads the type from the
/// extension), asks Quick Look for a thumbnail and removes the copy again.
fn quick_look_bytes(task: &Task, bytes: &[u8]) -> Option<Vec<u8>> {
    let name = crate::file_blocks::safe_name(&notion_editor::file_name_of(&task.source), "Preview");
    let folder = std::env::temp_dir()
        .join("rotion-previews")
        .join(format!("{}-{}", quick_look_tag(&task.block_id), quick_look_tag(&task.key)));
    let path = folder.join(&name);
    let generated = (|| {
        std::fs::create_dir_all(&folder).ok()?;
        std::fs::write(&path, bytes).ok()?;
        crate::preview::quick_look_png(&path, PREVIEW_PX)
    })();
    let _ = std::fs::remove_file(&path);
    let _ = std::fs::remove_dir(&folder);
    generated
}

fn quick_look_tag(text: &str) -> String {
    text.chars().map(|c| if c.is_ascii_alphanumeric() || c == '-' { c } else { '_' }).collect()
}

/// An image block's source (`format.display_source`, else `properties.source`).
fn source_of(s: &AppState, block_id: &str) -> Option<String> {
    let block = s.records.block(block_id)?;
    block.format()["display_source"]
        .as_str()
        .or_else(|| block.properties()["source"][0][0].as_str())
        .filter(|source| !source.is_empty())
        .map(str::to_owned)
}

/// The preview decode for a column `width` points wide: page-like previews are at most 1.6
/// times as tall as wide; a Quick Look page can be slightly taller.
fn preview_decode(width: f32) -> Decode {
    Decode::Page((width * 1.6).ceil() as u32)
}

/// The image hook (`notion_editor::EditorHooks::image`): an image block's picture, a PDF
/// block's first page, a Quick Look preview of a file block, a video block's thumbnail or a
/// web bookmark's favicon/cover or generic embed's favicon.
pub fn editor_image(s: &AppState, block_id: &str, source: &str, width: f32) -> HostImage {
    let bookmark_role = block_id
        .strip_suffix(":bookmark-icon")
        .map(|_| "bookmark-icon")
        .or_else(|| block_id.strip_suffix(":bookmark-cover").map(|_| "bookmark-cover"))
        .or_else(|| block_id.strip_suffix(":embed-icon").map(|_| "embed-icon"));
    if matches!(bookmark_role, Some("bookmark-icon" | "embed-icon")) {
        // Favicons are drawn at 16–20 pt: a small decode keeps the cache light.
        return s.images.picture(s, block_id, source, Decode::Page(64), PreviewKind::Image);
    }
    let block = s.records.block(base_block_id(block_id));
    match block.map(|b| b.block_type()) {
        Some("pdf") => {
            // A page is at most 1.6 times as tall as wide (`preview`); `width` is the column's.
            return s.images.picture(s, block_id, source, preview_decode(width), PreviewKind::PdfPage);
        }
        Some("file") => {
            return s.images.picture(s, block_id, source, preview_decode(width), PreviewKind::QuickLook);
        }
        Some("video") => {
            let has_thumbnail = block.is_some_and(|b| {
                b.format()["video_thumbnail"].as_str().is_some_and(|s| !s.is_empty())
            });
            // A YouTube external video has no stored thumbnail but its preview source is
            // YouTube's hqdefault.jpg; both are ordinary picture URLs.
            let youtube_thumbnail = source.contains("img.youtube.com/vi/");
            if !has_thumbnail && !youtube_thumbnail {
                // No stored thumbnail: Quick Look's frame of the downloaded video.
                return s.images.picture(s, block_id, source, preview_decode(width), PreviewKind::QuickLook);
            }
            return s.images.picture(s, block_id, source, page_decode(width, Some(9.0 / 16.0)), PreviewKind::Image);
        }
        _ => {}
    }
    let aspect = block.and_then(|block| {
        let format = block.format();
        format["block_aspect_ratio"]
            .as_f64()
            .map(|a| a as f32)
            .or_else(|| {
                let width = format["block_width"].as_f64()?;
                let height = format["block_height"].as_f64()?;
                (width > 0.0).then(|| (height / width) as f32)
            })
    });
    s.images.picture(s, block_id, source, image_decode(width, aspect), PreviewKind::Image)
}

// ----------------------------------------------------------------------
// The large view
// ----------------------------------------------------------------------

impl AppState {
    /// An image block was clicked: show it large.
    pub fn open_image(&mut self, block_id: &str, tx: &mut Tx) {
        if source_of(self, block_id).is_some() {
            self.image_viewer = Some(block_id.to_owned());
            tx.instant();
        }
    }
}

/// The picture's file name: Notion's name for its files, else the URL's last segment, with
/// an extension from the bytes when it has none.
fn file_name(source: &str, bytes: &[u8]) -> String {
    let raw = match source.strip_prefix("attachment:") {
        Some(rest) => rest.split_once(':').map_or("", |(_, name)| name).to_owned(),
        None => source
            .split(['?', '#'])
            .next()
            .unwrap_or_default()
            .rsplit('/')
            .next()
            .unwrap_or_default()
            .to_owned(),
    };
    let decoded = percent_decode(&raw);
    let mut name: String = decoded
        .chars()
        .map(|c| if matches!(c, '/' | ':' | '\\') || c.is_control() { '_' } else { c })
        .collect();
    name = name.trim().trim_start_matches('.').to_owned();
    if name.is_empty() {
        name = "Image".into();
    }
    let has_extension = Path::new(&name).extension().is_some_and(|e| (1..=5).contains(&e.len()));
    if !has_extension && let Some(ext) = sniff_extension(bytes) {
        name = format!("{name}.{ext}");
    }
    name
}
fn percent_decode(s: &str) -> String {
    let bytes = s.as_bytes();
    let mut out = Vec::with_capacity(bytes.len());
    let mut i = 0;
    while i < bytes.len() {
        if bytes[i] == b'%'
            && i + 2 < bytes.len()
            && let Ok(b) = u8::from_str_radix(std::str::from_utf8(&bytes[i + 1..i + 3]).unwrap_or("zz"), 16)
        {
            out.push(b);
            i += 3;
        } else {
            out.push(bytes[i]);
            i += 1;
        }
    }
    String::from_utf8_lossy(&out).into_owned()
}
fn sniff_extension(bytes: &[u8]) -> Option<&'static str> {
    let starts = |magic: &[u8]| bytes.starts_with(magic);
    Some(if starts(b"\x89PNG") {
        "png"
    } else if starts(&[0xFF, 0xD8, 0xFF]) {
        "jpg"
    } else if starts(b"GIF8") {
        "gif"
    } else if starts(b"RIFF") && bytes.get(8..12) == Some(b"WEBP") {
        "webp"
    } else if bytes.get(4..8) == Some(b"ftyp") {
        match bytes.get(8..12) {
            Some(b"avif") | Some(b"avis") => "avif",
            _ => "heic",
        }
    } else if starts(b"BM") {
        "bmp"
    } else if starts(b"II*\0") || starts(b"MM\0*") {
        "tiff"
    } else if bytes[..bytes.len().min(512)].windows(4).any(|w| w == b"<svg") {
        "svg"
    } else {
        return None;
    })
}

/// The large view of `s.image_viewer` over the whole window: the picture fitted, its name
/// and caption, and close. A click anywhere but the buttons, or Esc, closes.
pub fn viewer(s: &AppState, pal: &'static Pal) -> Option<El> {
    let block_id = s.image_viewer.clone()?;
    let source = source_of(s, &block_id)?;
    let picture = match s.images.picture(s, &block_id, &source, Decode::Full, PreviewKind::Image) {
        HostImage::Ready(image) => Some(image),
        // The page's picture stands in while the full size decodes.
        _ => s.images.page_picture(&block_id, &source),
    };
    let caption = s
        .records
        .block(&block_id)
        .and_then(|block| block.properties()["caption"].as_array().map(|parts| parts.iter().filter_map(|p| p[0].as_str()).collect::<String>()))
        .unwrap_or_default();
    let name = file_name(&source, &[]);
    let close = |s: &mut AppState, tx: &mut Tx| {
        s.image_viewer = None;
        tx.instant();
    };
    let fg = Color::WHITE;
    let button = |key: &str, label: &str, help: &str, icon: &'static rune::Icon, on: fn(&mut AppState, &mut Tx)| {
        row()
            .key(key.to_owned())
            .h(30.0)
            .px(if label.is_empty() { 7.0 } else { 11.0 })
            .gap(6.0)
            .center_y()
            .radius(8.0)
            .fill(fg.alpha(0.12))
            .hover_fill(fg.alpha(0.2))
            .cursor(rune::Cursor::Pointer)
            .role("button")
            .label(help.to_owned())
            .help(help.to_owned())
            .child(icons::ic(icon, 15.0, fg.alpha(0.9)))
            .children((!label.is_empty()).then(|| text(label.to_owned()).font(T::CHROME_MEDIUM).color(fg.alpha(0.9))))
            .on_press_tx(on)
    };
    // A window title: the name centred on the traffic lights' line, close at the right.
    let lights_y = crate::titlebar::CHROME_INSET + 7.0;
    let header = row()
        .key("image-viewer-header")
        .w_full()
        .h(lights_y * 2.0)
        .pr(10.0)
        .center_y()
        .justify_end()
        .child(
            row()
                .pin(Some(0.0), Some(0.0), Some(0.0), Some(0.0))
                // Clear of the traffic lights and the close button on both sides.
                .px(crate::titlebar::LIGHTS_X + 80.0)
                .center()
                .child(text(name).font(T::CHROME).color(fg.alpha(0.6)).truncate().shrink().min_w(0.0)),
        )
        .child(button("image-viewer-close", "", "Close (Esc)", &icons::X, |s, tx| {
            s.image_viewer = None;
            tx.instant();
        }));
    let stage = match picture {
        // Fitted to the window, never larger than the picture itself.
        Some(image) => {
            let [w, h] = image.intrinsic_size().filter(|[w, h]| *w > 0.0 && *h > 0.0).unwrap_or([1600.0, 900.0]);
            el().key("image-viewer-picture")
                .aspect_fit(w / h)
                .max_w(w)
                .max_h(h)
                .radius(4.0)
                .pixels_fit(image.pixels(), rune::SurfaceFit::Fill)
        }
        None => row().key("image-viewer-loading").size(48.0, 48.0).center().child(crate::loading::spinner(22.0, fg.alpha(0.7))),
    };
    // The caption sits right under the picture; both centred in the room below the header.
    let body = col()
        .w_full()
        .grow(1.0)
        .min_h(0.0)
        .px(40.0)
        .pb(40.0)
        .center()
        .child(stage)
        .children((!caption.is_empty()).then(|| {
            text(caption).font(T::BODY).color(fg.alpha(0.8)).wrap().max_w(720.0).pt(14.0)
        }));
    let _ = pal;
    Some(
        col()
            .key("image-viewer")
            .pin(Some(0.0), Some(0.0), Some(0.0), Some(0.0))
            .fill(Color::BLACK.alpha(0.92))
            .role("dialog")
            .label("Image")
            .on_press_tx(close)
            .modal_tx(false, close)
            .child(header)
            .child(body),
    )
}

/// Headless scenes: a page with image blocks (`images`) and one shown large (`image-viewer`).
pub mod scene {
    use super::*;
    use crate::tabs::Location;
    use serde_json::json;

    const LANDSCAPE: &str = r##"<svg xmlns="http://www.w3.org/2000/svg" width="1200" height="675" viewBox="0 0 1200 675"><defs><linearGradient id="sky" x1="0" y1="0" x2="0" y2="1"><stop offset="0" stop-color="#7fb7e8"/><stop offset="1" stop-color="#f6d9a8"/></linearGradient></defs><rect width="1200" height="675" fill="url(#sky)"/><circle cx="880" cy="190" r="70" fill="#fff4c8"/><path d="M0 470 L230 300 L420 450 L640 250 L900 470 L1200 330 L1200 675 L0 675 Z" fill="#4f7a5a"/><path d="M0 560 L300 450 L600 560 L900 470 L1200 560 L1200 675 L0 675 Z" fill="#355944"/></svg>"##;
    const PORTRAIT: &str = r##"<svg xmlns="http://www.w3.org/2000/svg" width="600" height="800" viewBox="0 0 600 800"><rect width="600" height="800" fill="#f2efe9"/><rect x="60" y="60" width="480" height="300" rx="18" fill="#477adc"/><rect x="60" y="400" width="300" height="24" rx="12" fill="#c9c4ba"/><rect x="60" y="444" width="420" height="24" rx="12" fill="#dcd8cf"/><rect x="60" y="488" width="360" height="24" rx="12" fill="#dcd8cf"/><circle cx="460" cy="660" r="70" fill="#f35c02"/></svg>"##;

    fn image(id: &str, source: &str, format: serde_json::Value, caption: &str) -> (String, serde_json::Value) {
        let mut properties = json!({"source": [[source]], "title": [["photo.png"]]});
        if !caption.is_empty() {
            properties["caption"] = json!([[caption]]);
        }
        let mut format = format;
        format["display_source"] = json!(source);
        (id.to_owned(), json!({"value": {"value": {
            "id": id, "type": "image", "version": 1, "alive": true, "space_id": "space-1",
            "parent_id": "images-page", "parent_table": "block", "properties": properties, "format": format,
        }}}))
    }
    fn text_block(id: &str, title: &str) -> (String, serde_json::Value) {
        (id.to_owned(), json!({"value": {"value": {
            "id": id, "type": "text", "version": 1, "alive": true, "space_id": "space-1",
            "parent_id": "images-page", "parent_table": "block", "properties": {"title": [[title]]},
        }}}))
    }

    /// Seed the editor viewport from `--size` (headless frame 0 has no layout rect yet).
    fn seed_viewport(s: &mut AppState) {
        let mut size = (1280.0f32, 800.0f32);
        let args: Vec<String> = std::env::args().collect();
        let mut i = 0;
        while i < args.len() {
            let value = if args[i] == "--size" {
                i += 1;
                args.get(i).map(String::as_str)
            } else {
                args[i].strip_prefix("--size=")
            };
            if let Some((w, h)) = value.and_then(|v| v.split_once('x'))
                && let (Ok(w), Ok(h)) = (w.parse::<f32>(), h.parse::<f32>())
            {
                size = (w, h);
            }
            i += 1;
        }
        let gutter = notion_ui::style::SHELL_GUTTER;
        let x = crate::sidebar::SIDEBAR_W + gutter * 2.0;
        let y = crate::titlebar::TITLEBAR_H + gutter + 48.0;
        let width = (size.0 - crate::sidebar::SIDEBAR_W - gutter * 3.0).max(0.0);
        let height = (size.1 - crate::titlebar::TITLEBAR_H - gutter * 2.0 - 48.0).max(0.0);
        if let Some(tab) = s.tabs.active_tab_mut() {
            tab.editor.set_viewport_for_scene([x, y, width, height]);
        }
    }

    pub fn page(s: &mut AppState) {
        crate::scene::install_world(s);
        let content = ["img-text", "img-wide", "img-small", "img-loading", "img-text-2"];
        let mut blocks = serde_json::Map::new();
        blocks.insert("images-page".into(), json!({"value": {"value": {
            "id": "images-page", "type": "page", "version": 1, "alive": true, "space_id": "space-1",
            "parent_id": "space-1", "parent_table": "space", "properties": {"title": [["Trip photos"]]},
            "content": content, "format": {"page_icon": "🏔️"},
        }}}));
        for (id, value) in [
            text_block("img-text", "Pictures from the weekend, cached on disk by file id."),
            image("img-wide", "attachment:file-wide:Mountains.png", json!({"block_width": 1200, "block_aspect_ratio": 0.5625}), "Sunset over the ridge"),
            image("img-small", "https://example.com/sketch.svg", json!({"block_width": 300, "block_aspect_ratio": 1.3333}), ""),
            image("img-loading", "attachment:file-slow:Slow.png", json!({"block_width": 500, "block_aspect_ratio": 0.4}), ""),
            text_block("img-text-2", "Click a picture to see it large."),
        ] {
            blocks.insert(id, value);
        }
        s.merge_records(&json!({"recordMap": {"block": blocks}}));
        let width = notion_editor::page_content_width(&s.records, "images-page", 0.0);
        s.images.fixture("img-wide", "attachment:file-wide:Mountains.png", LANDSCAPE.as_bytes(), width, Some(0.5625));
        s.images.fixture("img-small", "https://example.com/sketch.svg", PORTRAIT.as_bytes(), width, Some(1.3333));
        crate::flows::set_tab_location(s, Location::Page("images-page".into()));
        seed_viewport(s);
        s.flattened = crate::page_host::flattened_blocks(s);
    }

    /// A flat landscape banner SVG with the exact aspect a wide-image fixture wants.
    fn banner(w: u32, h: u32, sky: &str, sun: &str, hill1: &str, hill2: &str) -> String {
        let (wf, hf) = (w as f32, h as f32);
        format!(
            r##"<svg xmlns="http://www.w3.org/2000/svg" width="{w}" height="{h}" viewBox="0 0 {w} {h}"><rect width="{w}" height="{h}" fill="{sky}"/><circle cx="{:.1}" cy="{:.1}" r="{:.1}" fill="{sun}"/><path d="M0 {h:.0} L{:.1} {:.1} L{:.1} {:.1} L{:.1} {:.1} L{w} {h:.0} Z" fill="{hill1}"/><path d="M0 {h:.0} L{:.1} {:.1} L{:.1} {:.1} L{w} {h:.0} Z" fill="{hill2}"/></svg>"##,
            wf * 0.76, hf * 0.30, hf * 0.13,
            wf * 0.18, hf * 0.42, wf * 0.36, hf * 0.70, wf * 0.58, hf * 0.35,
            wf * 0.42, hf * 0.80, wf * 0.72, hf * 0.55,
        )
    }

    /// Notion's wide, full-width, narrow left-aligned and callout-contained images.
    pub fn wide(s: &mut AppState) {
        crate::scene::install_world(s);
        let mut blocks = serde_json::Map::new();
        blocks.insert("images-page".into(), json!({"value": {"value": {
            "id": "images-page", "type": "page", "version": 1, "alive": true, "space_id": "space-1",
            "parent_id": "space-1", "parent_table": "space", "properties": {"title": [["Wide images"]]},
            "content": ["wide-normal", "wide-over", "wide-full", "wide-left", "wide-callout"],
            "format": {},
        }}}));
        let callout = |id: &str, kind: &str, parent: &str, title: &str, content: &[&str], format: serde_json::Value| {
            (id.to_owned(), json!({"value": {"value": {
                "id": id, "type": kind, "version": 1, "alive": true, "space_id": "space-1",
                "parent_id": parent, "parent_table": "block", "properties": {"title": [[title]]},
                "content": content, "format": format,
            }}}))
        };
        let mut items = vec![
            image("wide-normal", "attachment:file-normal:Trail.png", json!({"block_width": 360, "block_aspect_ratio": 0.18}), "A normal image stays in the text column."),
            image("wide-over", "attachment:file-over:Ridge.png", json!({"block_width": 1100, "block_aspect_ratio": 0.1}), "1100 pt wide, centred over the text column and its margins."),
            image("wide-full", "attachment:file-full:Valley.png", json!({"block_full_width": true, "block_page_width": false, "block_width": 1400, "block_aspect_ratio": 0.075}), "Full width: edge to edge of the editor viewport."),
            image("wide-left", "attachment:file-left:Cabin.png", json!({"block_width": 180, "block_aspect_ratio": 0.3, "block_alignment": "left"}), "Left-aligned, narrow."),
            callout("wide-callout", "callout", "images-page", "", &["wide-callout-text", "wide-callout-img"], json!({"callout_version": 2, "page_icon": "💡", "block_color": "gray_background"})),
            callout("wide-callout-text", "text", "wide-callout", "Inside a callout", &[], json!({})),
        ];
        let (callout_img_id, mut callout_img) = image(
            "wide-callout-img",
            "attachment:file-callout:Sketch.png",
            json!({"block_width": 1000, "block_aspect_ratio": 0.1}),
            "",
        );
        callout_img["value"]["value"]["parent_id"] = json!("wide-callout");
        items.push((callout_img_id, callout_img));
        for (id, value) in items {
            blocks.insert(id, value);
        }
        s.merge_records(&json!({"recordMap": {"block": blocks}}));
        let sources = [
            ("wide-normal", "attachment:file-normal:Trail.png", 400, 72, ("#9cc6e8", "#fff1c2", "#6d9b6f", "#4f7a56")),
            ("wide-over", "attachment:file-over:Ridge.png", 1200, 120, ("#8fbfe0", "#fde8b0", "#5d8f86", "#3f6b64")),
            ("wide-full", "attachment:file-full:Valley.png", 1400, 105, ("#9ed4e6", "#fff0c4", "#d9b07a", "#b48555")),
            ("wide-left", "attachment:file-left:Cabin.png", 300, 90, ("#d8c9a8", "#fff5d8", "#8e8a63", "#6c6848")),
            ("wide-callout-img", "attachment:file-callout:Sketch.png", 900, 90, ("#b9dcd0", "#f4ffb8", "#6ea58d", "#4e806c")),
        ];
        for (id, source, w, h, colors) in sources {
            let svg = banner(w, h, colors.0, colors.1, colors.2, colors.3);
            s.images.fixture(id, source, svg.as_bytes(), w as f32, Some(h as f32 / w as f32));
        }
        crate::flows::set_tab_location(s, Location::Page("images-page".into()));
        seed_viewport(s);
        s.flattened = crate::page_host::flattened_blocks(s);
    }

    pub fn viewer(s: &mut AppState) {
        page(s);
        s.image_viewer = Some("img-wide".into());
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn cache_keys_ignore_the_signature() {
        let a = "https://prod-files-secure.s3.us-west-2.amazonaws.com/space/file-1/shot.png?X-Amz-Signature=aaa&X-Amz-Expires=3600";
        let b = "https://prod-files-secure.s3.us-west-2.amazonaws.com/space/file-1/shot.png?X-Amz-Signature=bbb&X-Amz-Expires=3600";
        assert_eq!(disk_key("b1", a), disk_key("b1", b));
        // Another file in the same block is another key, with the block's prefix.
        let c = "https://prod-files-secure.s3.us-west-2.amazonaws.com/space/file-2/shot.png?X-Amz-Signature=aaa";
        assert_ne!(disk_key("b1", a), disk_key("b1", c));
        assert!(disk_key("b1", c).starts_with(&disk_prefix("b1")));
        // Attachments: the file id, not the name.
        assert_eq!(disk_key("b1", "attachment:f1:a.png"), disk_key("b1", "attachment:f1:renamed.png"));
        assert_ne!(disk_key("b1", "attachment:f1:a.png"), disk_key("b1", "attachment:f2:a.png"));
        // Other images keep their query (it can pick the picture).
        assert_ne!(
            disk_key("b1", "https://images.unsplash.com/photo?w=200"),
            disk_key("b1", "https://images.unsplash.com/photo?w=800")
        );
        // The same file in two blocks is cached per block.
        assert_ne!(disk_key("b1", "attachment:f1:a.png"), disk_key("b2", "attachment:f1:a.png"));
    }

    #[test]
    fn cookies_only_for_notion_hosts() {
        assert!(is_notion_host("https://file.notion.com/f/f/s/f/a.png?signature=x"));
        assert!(is_notion_host("https://file.notion.so/f/f/s/f/a.png"));
        assert!(is_notion_host("https://www.notion.so/icons/x.svg"));
        assert!(!is_notion_host("http://file.notion.com/a.png"));
        assert!(!is_notion_host("https://notion.com.evil.example/a.png"));
        assert!(!is_notion_host("https://evilnotion.com/a.png"));
        assert!(!is_notion_host("https://prod-files-secure.s3.us-west-2.amazonaws.com/a.png"));
        assert!(!is_notion_host("https://file.notion.com@evil.example/a.png"));
    }

    #[test]
    fn file_names_for_preview() {
        assert_eq!(file_name("attachment:f1:Screen Shot.png", b""), "Screen Shot.png");
        assert_eq!(file_name("attachment:f1:a:b.png", b""), "a_b.png");
        assert_eq!(
            file_name("https://prod-files-secure.s3.us-west-2.amazonaws.com/s/f/My%20Photo.jpeg?sig=1", b""),
            "My Photo.jpeg"
        );
        assert_eq!(file_name("https://images.unsplash.com/photo-123?w=800", b"\x89PNG\r\n"), "photo-123.png");
        assert_eq!(file_name("https://example.com/", &[0xFF, 0xD8, 0xFF, 0xE0]), "Image.jpg");
    }

    #[test]
    fn page_decode_covers_tall_pictures() {
        assert_eq!(page_decode(700.0, None), Decode::Page(768));
        assert_eq!(page_decode(700.0, Some(0.5)), Decode::Page(768));
        assert_eq!(page_decode(700.0, Some(2.0)), Decode::Page(1536));
        assert_eq!(page_decode(700.0, Some(40.0)), Decode::Page(3072));
    }

    #[test]
    fn wide_scene_respects_widths_stored_aspects_and_caption_edges() {
        let mut s = AppState::default();
        scene::wide(&mut s);
        let mut rt = rune::Runtime::new(s, crate::shell::root_view, (1280.0, 1400.0), rune::Env::new(true, 1.0));
        rt.frame(0.0);
        let rect = |key: &str| {
            rt.elements()
                .into_iter()
                .find(|e| e.key.as_deref() == Some(key))
                .map(|e| e.rect)
                .unwrap_or_else(|| panic!("missing {key}"))
        };
        // block_width 360 with its stored aspect 0.18, not the column's 708.
        let normal = rect("image-wide-normal");
        assert!((normal[2] - 360.0).abs() < 1.0, "normal width {}", normal[2]);
        assert!((normal[3] - 65.0).abs() < 1.5, "normal height {} from stored aspect", normal[3]);
        let normal_caption = rect("image-caption-text-wide-normal");
        assert!((normal_caption[0] - normal[0]).abs() < 1.0, "caption starts at the image's left edge");
        // A full-width image is Notion's full page width (wider than the 708 pt column) and
        // its caption aligns with the image edge, not the text column.
        let full = rect("image-wide-full");
        assert!(full[2] > 708.0, "full width {} wider than the column", full[2]);
        assert!(full[2] < 1016.0 - 100.0, "full width {} stays inside the page padding", full[2]);
        let full_caption = rect("image-caption-text-wide-full");
        assert!((full_caption[0] - full[0]).abs() < 1.0, "full caption left {} vs image {}", full_caption[0], full[0]);
        // Left alignment puts a narrow image at the text column's left edge, left of a
        // centred one.
        let left = rect("image-wide-left");
        assert!((left[2] - 180.0).abs() < 1.0, "left width {}", left[2]);
        assert!(left[0] < normal[0] - 100.0, "left-aligned image at the column edge");
    }

    #[test]
    fn image_decode_keeps_wide_pictures_sharp_and_caps_memory() {
        // A 1400 pt landscape image needs 1400 pt (2800 px at 2×); the 256 pt step gives 1536.
        assert_eq!(image_decode(1400.0, Some(0.5625)), Decode::Page(1536));
        // Wider than the cap and very tall pictures stop at 2048 pt (4096 px at 2×).
        assert_eq!(image_decode(3000.0, Some(0.5625)), Decode::Page(2048));
        assert_eq!(image_decode(700.0, Some(40.0)), Decode::Page(2048));
        assert_eq!(image_decode(700.0, Some(2.0)), Decode::Page(1536));
    }
}
