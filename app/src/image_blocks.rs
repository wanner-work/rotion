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
/// A PDF's page that failed (too large, locked, offline) is tried again after this long: each
/// try may download the file.
const PDF_RETRY_AFTER: Duration = Duration::from_secs(300);
/// Largest PDF downloaded just for its preview (a click still opens larger ones).
const MAX_PREVIEW_PDF_BYTES: u64 = 40 * 1024 * 1024;
/// Width in pixels the first page of a PDF is drawn at: the text column's width at 2×.
const PDF_PAGE_PX: u32 = 1440;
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

struct Task {
    key: String,
    generation: u64,
    block_id: String,
    source: String,
    /// The first page of a PDF block's file, not a picture.
    pdf: bool,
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

    /// The picture of `block_id` showing `source` (for a PDF, its first page), decoded for
    /// `decode`; queues the load.
    fn picture(&self, s: &AppState, block_id: &str, source: &str, decode: Decode, pdf: bool) -> HostImage {
        let key = format!("{}\0{decode:?}", if pdf { pdf_disk_key(block_id, source) } else { disk_key(block_id, source) });
        let retry = if pdf { PDF_RETRY_AFTER } else { RETRY_AFTER };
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
            pdf,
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
        let Some(png) = crate::pdf_page::first_page_png(pdf, PDF_PAGE_PX) else { return };
        let decode = Decode::Page((width * 1.6).ceil() as u32);
        let image = self.cache.load_scaled(png, width * 1.6, SCALE);
        if image.wait().is_ok() {
            self.entries.borrow_mut().insert(
                format!("{}\0{decode:?}", pdf_disk_key(block_id, source)),
                Entry { status: Status::Ready(image), used: 0, decode },
            );
        }
    }

    /// Deterministic, offline picture for headless scenes.
    pub fn fixture(&self, block_id: &str, source: &str, bytes: &[u8], width: f32, aspect: Option<f32>) {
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

/// The page decode for a column `width` points wide: tall pictures need a longer side.
fn page_decode(width: f32, aspect: Option<f32>) -> Decode {
    let width = (width.max(1.0) / WIDTH_STEP).ceil() * WIDTH_STEP;
    let tall = aspect.unwrap_or(1.0).clamp(1.0, 4.0);
    Decode::Page((width * tall).ceil() as u32)
}

pub(crate) fn space_of(s: &AppState, block_id: &str) -> String {
    s.records
        .get("block", block_id)
        .and_then(|record| record.space_id())
        .or(s.active_space.as_deref())
        .unwrap_or_default()
        .to_owned()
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
/// `pdfpage-<block>@`: every cached first page of a PDF block starts with it.
fn pdf_disk_prefix(block_id: &str) -> String {
    format!("pdfpage-{block_id}@")
}
/// The disk cache key of a PDF block's first page (and the width it was drawn at, so a sharper
/// drawing replaces an older one).
fn pdf_disk_key(block_id: &str, source: &str) -> String {
    let hash = blake3::hash(format!("{}@{PDF_PAGE_PX}", stable_id(source)).as_bytes()).to_hex();
    format!("{}{}", pdf_disk_prefix(block_id), &hash[..24])
}
/// The disk cache key of a block's picture: the block and its file, never a signature.
fn disk_key(block_id: &str, source: &str) -> String {
    let hash = blake3::hash(stable_id(source).as_bytes()).to_hex();
    format!("{}{}", disk_prefix(block_id), &hash[..24])
}

/// The picture's bytes: from the disk cache, else downloaded (signed first when Notion
/// keeps the file private) and cached, replacing the block's older picture.
fn load(agent: &ureq::Agent, task: &Task) -> Option<Vec<u8>> {
    if task.pdf {
        return load_pdf_page(task);
    }
    let key = disk_key(&task.block_id, &task.source);
    if let Some(store) = &task.store
        && let Some(path) = store.image_path(&key).ok().flatten()
        && let Ok(bytes) = std::fs::read(path)
    {
        store.image_touch(&key);
        return Some(bytes);
    }
    let url = if crate::icon_view::needs_signature(&task.source) {
        let client = task.client.as_ref()?;
        let request = notion_api::bodies::signed_file_url_request(&task.source, "block", &task.block_id, &task.space);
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
        store.image_replace(&key, &disk_prefix(&task.block_id), bytes.clone());
    }
    Some(bytes)
}

/// A PDF block's first page as a PNG: cached, else drawn from its file (cached or downloaded,
/// when it isn't too large for a preview).
fn load_pdf_page(task: &Task) -> Option<Vec<u8>> {
    let key = pdf_disk_key(&task.block_id, &task.source);
    if let Some(store) = &task.store
        && let Some(path) = store.image_path(&key).ok().flatten()
        && let Ok(bytes) = std::fs::read(path)
    {
        store.image_touch(&key);
        return Some(bytes);
    }
    let file = crate::file_blocks::FileRef {
        block_id: &task.block_id,
        source: &task.source,
        space: &task.space,
        store: task.store.as_ref(),
        client: task.client.as_ref(),
    };
    let pdf = match file.bytes(MAX_PREVIEW_PDF_BYTES) {
        Ok(pdf) => pdf,
        Err(e) => {
            log::warn!("pdf preview {}: {e}", task.block_id);
            return None;
        }
    };
    let png = crate::pdf_page::first_page_png(&pdf, PDF_PAGE_PX)?;
    if let Some(store) = &task.store {
        store.image_replace(&key, &pdf_disk_prefix(&task.block_id), png.clone());
    }
    Some(png)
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

/// The image block hook (`notion_editor::EditorHooks::image`).
/// For a PDF block, its first page (`width` is the block's width then).
pub fn editor_image(s: &AppState, block_id: &str, source: &str, width: f32) -> HostImage {
    let block = s.records.block(block_id);
    if block.is_some_and(|block| block.block_type() == "pdf") {
        // A page is at most 1.6 times as tall as wide (`pdf_page`); `width` is the column's.
        return s.images.picture(s, block_id, source, Decode::Page((width * 1.6).ceil() as u32), true);
    }
    let aspect = block.and_then(|block| block.format()["block_aspect_ratio"].as_f64()).map(|a| a as f32);
    s.images.picture(s, block_id, source, page_decode(width, aspect), false)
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
    let picture = match s.images.picture(s, &block_id, &source, Decode::Full, false) {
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
        let width = notion_ui::EditorMetrics::CONTENT_MAX_WIDTH;
        s.images.fixture("img-wide", "attachment:file-wide:Mountains.png", LANDSCAPE.as_bytes(), width, Some(0.5625));
        s.images.fixture("img-small", "https://example.com/sketch.svg", PORTRAIT.as_bytes(), width, Some(1.3333));
        crate::flows::set_tab_location(s, Location::Page("images-page".into()));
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
}
