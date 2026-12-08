//! PDF and file blocks: a click downloads the file (once; later from the disk cache, offline
//! too) and shows it in Quick Look over the window.
//!
//! The bytes live in the store's file cache keyed like pictures (`file-<block>@<file id hash>`,
//! never the signed URL); Quick Look gets a copy named like the file in the temp folder.
use std::cell::RefCell;
use std::collections::HashMap;
use std::io::Read;
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicU64, Ordering};
use std::sync::Arc;
use std::time::Duration;

use crate::state::AppState;
use notion_editor::HostFile;
use rune::Tx;

/// Largest file downloaded.
const MAX_FILE_BYTES: u64 = 512 * 1024 * 1024;

/// A download's progress: bytes read and the size (0 while unknown).
#[derive(Default)]
struct Progress {
    done: AtomicU64,
    total: AtomicU64,
}
struct Finished {
    block_id: String,
    generation: u64,
    file: Result<PathBuf, String>,
}

#[derive(Default)]
pub struct FileBlocks {
    /// Files being fetched, by block.
    opening: RefCell<HashMap<String, Arc<Progress>>>,
    /// The block clicked last: its file shows when it arrives (earlier ones only cache).
    wanted: RefCell<Option<String>>,
    generation: Arc<AtomicU64>,
    results: Option<(crossbeam_channel::Sender<Finished>, crossbeam_channel::Receiver<Finished>)>,
    waker: Option<rune::Waker>,
}

impl FileBlocks {
    pub fn setup(&mut self, wake: rune::Waker) {
        self.results = Some(crossbeam_channel::unbounded());
        self.waker = Some(wake);
    }

    /// The editor's state for a block (`EditorHooks::file`).
    fn state(&self, block_id: &str) -> HostFile {
        match self.opening.borrow().get(block_id) {
            None => HostFile::Idle,
            Some(progress) => {
                let total = progress.total.load(Ordering::Relaxed);
                let done = progress.done.load(Ordering::Relaxed);
                HostFile::Opening((total > 0).then(|| (done as f32 / total as f32).min(1.0)))
            }
        }
    }

    /// Forgets downloads in flight and removes the Quick Look copies (logout, another account).
    pub fn clear(&self) {
        self.generation.fetch_add(1, Ordering::Relaxed);
        self.opening.borrow_mut().clear();
        self.wanted.borrow_mut().take();
        crate::quick_look::close();
        let _ = std::fs::remove_dir_all(preview_root());
    }

    /// Headless scenes: a block shown mid-download.
    pub fn fixture_opening(&self, block_id: &str, done: u64, total: u64) {
        let progress = Arc::new(Progress::default());
        progress.done.store(done, Ordering::Relaxed);
        progress.total.store(total, Ordering::Relaxed);
        self.opening.borrow_mut().insert(block_id.to_owned(), progress);
    }
}

/// The editor hook (`notion_editor::EditorHooks::file`).
pub fn editor_file(s: &AppState, block_id: &str) -> HostFile {
    s.files.state(block_id)
}

/// A file block's source (`format.display_source`, else `properties.source`) and its name.
fn file_of(s: &AppState, block_id: &str) -> Option<(String, String)> {
    let block = s.records.block(block_id)?;
    let source = block.format()["display_source"]
        .as_str()
        .or_else(|| block.properties()["source"][0][0].as_str())
        .filter(|source| !source.is_empty())?
        .to_owned();
    let title = block.properties()["title"]
        .as_array()
        .map(|parts| parts.iter().filter_map(|p| p[0].as_str()).collect::<String>())
        .unwrap_or_default();
    let name = if title.trim().is_empty() { notion_editor::file_name_of(&source) } else { title.trim().to_owned() };
    let fallback = if block.block_type() == "pdf" { "Document.pdf" } else { "File" };
    Some((source, safe_name(&name, fallback)))
}

/// A file name that is safe in a folder of its own: no separators, no leading dot.
fn safe_name(name: &str, fallback: &str) -> String {
    let name: String = name.chars().map(|c| if matches!(c, '/' | ':' | '\\') || c.is_control() { '_' } else { c }).collect();
    let name = name.trim().trim_start_matches('.').to_owned();
    // APFS allows 255 bytes per name; keep the extension when shortening.
    let name = if name.len() > 200 {
        let (stem, ext) = name.rsplit_once('.').filter(|(_, e)| e.len() <= 8).unwrap_or((&name, ""));
        let mut stem = stem.to_owned();
        while stem.len() > 190 {
            stem.pop();
        }
        if ext.is_empty() { stem } else { format!("{stem}.{ext}") }
    } else {
        name
    };
    if name.is_empty() { fallback.to_owned() } else { name }
}

fn preview_root() -> PathBuf {
    std::env::temp_dir().join("rotion-files")
}
fn disk_prefix(block_id: &str) -> String {
    format!("file-{block_id}@")
}
fn file_hash(source: &str) -> String {
    blake3::hash(crate::image_blocks::stable_id(source).as_bytes()).to_hex()[..24].to_owned()
}
/// The cache key of a block's file: the block and its file, never a signature.
fn disk_key(block_id: &str, source: &str) -> String {
    format!("{}{}", disk_prefix(block_id), file_hash(source))
}
/// Where Quick Look reads the file: a folder per block and file, the file under its own name.
fn preview_path(block_id: &str, source: &str, name: &str) -> PathBuf {
    preview_root().join(format!("{}-{}", sanitize(block_id), file_hash(source))).join(name)
}
fn sanitize(s: &str) -> String {
    s.chars().map(|c| if c.is_ascii_alphanumeric() || c == '-' { c } else { '_' }).collect()
}

impl AppState {
    /// A PDF or file block was clicked: show its file, fetching it first when needed.
    pub fn open_file(&mut self, block_id: &str, tx: &mut Tx) {
        let Some((source, name)) = file_of(self, block_id) else { return };
        let path = preview_path(block_id, &source, &name);
        if path.metadata().is_ok_and(|m| m.len() > 0) {
            self.files.wanted.borrow_mut().take();
            if !crate::quick_look::show(&path) {
                self.file_error(&name, &block_id, "Quick Look didn't show the cached file", tx);
            }
            return;
        }
        *self.files.wanted.borrow_mut() = Some(block_id.to_owned());
        if self.files.opening.borrow().contains_key(block_id) {
            return;
        }
        let Some((done_tx, _)) = self.files.results.clone() else { return };
        let progress = Arc::new(Progress::default());
        self.files.opening.borrow_mut().insert(block_id.to_owned(), progress.clone());
        let job = Job {
            block_id: block_id.to_owned(),
            source,
            path,
            space: crate::image_blocks::space_of(self, block_id),
            store: self.store.as_ref().map(|store| store.handle().clone()),
            client: self.sync.client.clone(),
            progress,
        };
        let generation = self.files.generation.load(Ordering::Relaxed);
        let current = self.files.generation.clone();
        let wake = self.files.waker.clone();
        let spawned = std::thread::Builder::new().name("notion-file".into()).spawn(move || {
            let file = fetch(&job, wake.as_ref(), &current, generation).map(|()| job.path.clone());
            if let Err(e) = &file {
                log::error!("file {}: {e}", job.block_id);
            }
            let _ = done_tx.send(Finished { block_id: job.block_id, generation, file });
            if let Some(wake) = wake {
                wake();
            }
        });
        if spawned.is_err() {
            self.files.opening.borrow_mut().remove(block_id);
        }
        tx.instant();
    }

    /// "Couldn't open <name>": the toast names the file, its report doesn't (only the block).
    fn file_error(&mut self, name: &str, block_id: &str, why: &str, tx: &mut Tx) {
        let report = crate::report::Report::capture("Files", &format!("Couldn't open file block {}: {why}", crate::activity::short(block_id)));
        self.toasts.report(format!("Couldn't open {name}"), report, tx.clock());
        tx.instant();
    }

    /// Applies finished downloads (Quick Look for the one clicked last, a toast when it failed);
    /// true while one is in flight or one finished, so its progress redraws.
    pub fn poll_files(&mut self, tx: &mut Tx) -> bool {
        let mut changed = !self.files.opening.borrow().is_empty();
        let finished: Vec<Finished> = match &self.files.results {
            Some((_, rx)) => rx.try_iter().collect(),
            None => return false,
        };
        for done in finished {
            if done.generation != self.files.generation.load(Ordering::Relaxed) {
                continue;
            }
            changed = true;
            self.files.opening.borrow_mut().remove(&done.block_id);
            let wanted = self.files.wanted.borrow().as_deref() == Some(done.block_id.as_str());
            if !wanted {
                continue;
            }
            self.files.wanted.borrow_mut().take();
            let why = match done.file.as_deref() {
                Ok(path) if crate::quick_look::show(path) => None,
                Ok(_) => Some("Quick Look didn't show the downloaded file".to_owned()),
                Err(e) => Some(format!("download failed: {e}")),
            };
            if let Some(why) = why {
                let name = file_of(self, &done.block_id).map_or_else(|| "the file".to_owned(), |(_, name)| name);
                self.file_error(&name, &done.block_id, &why, tx);
            }
        }
        changed
    }
}

struct Job {
    block_id: String,
    source: String,
    path: PathBuf,
    space: String,
    store: Option<notion_store::StoreHandle>,
    client: Option<Arc<notion_api::Client>>,
    progress: Arc<Progress>,
}

/// Puts the block's file at `job.path`: from the cache, else downloaded and cached.
fn fetch(job: &Job, wake: Option<&rune::Waker>, current: &AtomicU64, generation: u64) -> Result<(), String> {
    let dir = job.path.parent().ok_or("no folder")?;
    std::fs::create_dir_all(dir).map_err(|e| e.to_string())?;
    let file = FileRef { block_id: &job.block_id, source: &job.source, space: &job.space, store: job.store.as_ref(), client: job.client.as_ref() };
    if let Some(cached) = file.cached() {
        let _ = std::fs::remove_file(&job.path);
        if std::fs::hard_link(&cached, &job.path).is_err() {
            std::fs::copy(&cached, &job.path).map_err(|e| e.to_string())?;
        }
        return Ok(());
    }
    let mut shown = 0u64;
    let bytes = file.download(MAX_FILE_BYTES, &mut |done, total| {
        job.progress.total.store(total, Ordering::Relaxed);
        job.progress.done.store(done, Ordering::Relaxed);
        // Redraw the bar in steps of 2.5 %.
        let step = (done * 40).checked_div(total).unwrap_or(0);
        if step != shown {
            shown = step;
            if let Some(wake) = wake {
                wake();
            }
        }
        current.load(Ordering::Relaxed) == generation
    })?;
    write_atomically(&job.path, &bytes)
}

/// A block's file and what fetching it needs.
pub(crate) struct FileRef<'a> {
    pub block_id: &'a str,
    pub source: &'a str,
    pub space: &'a str,
    pub store: Option<&'a notion_store::StoreHandle>,
    pub client: Option<&'a Arc<notion_api::Client>>,
}
impl FileRef<'_> {
    /// The cached file, when the store has it.
    fn cached(&self) -> Option<PathBuf> {
        let store = self.store?;
        let key = disk_key(self.block_id, self.source);
        let path = store.image_path(&key).ok().flatten().filter(|p| p.metadata().is_ok_and(|m| m.len() > 0))?;
        store.image_touch(&key);
        Some(path)
    }

    /// The file's bytes: cached, else downloaded when it is at most `limit` bytes (and cached).
    pub(crate) fn bytes(&self, limit: u64) -> Result<Vec<u8>, String> {
        if let Some(path) = self.cached()
            && let Ok(bytes) = std::fs::read(path)
        {
            return Ok(bytes);
        }
        self.download(limit, &mut |_, _| true)
    }

    /// Downloads the file (signed first when Notion keeps it private) and caches it, replacing
    /// the block's older file. `progress` gets (bytes read, size or 0) and stops it with false.
    fn download(&self, limit: u64, progress: &mut dyn FnMut(u64, u64) -> bool) -> Result<Vec<u8>, String> {
        let url = if crate::icon_view::needs_signature(self.source) {
            let client = self.client.ok_or("offline")?;
            let request = notion_api::bodies::signed_file_url_request(self.source, "block", self.block_id, self.space);
            let response = client.get_signed_file_urls_for_space(self.space, &[request]).map_err(|e| e.to_string())?;
            crate::icon_view::signed_url(&response).ok_or("no signed URL")?.to_owned()
        } else if self.source.starts_with("https://") || self.source.starts_with("http://") {
            self.source.to_owned()
        } else {
            return Err(format!("unsupported source {}", self.source));
        };
        let config = ureq::config::Config::builder().timeout_connect(Some(Duration::from_secs(20))).build();
        let agent = ureq::Agent::new_with_config(config);
        let mut request = agent.get(&url);
        // Notion's own file host answers its signed URLs only with the session's cookies.
        if crate::image_blocks::is_notion_host(&url)
            && let Some(client) = self.client
        {
            request = request.header("cookie", client.session().cookie_header());
        }
        let mut response = request.call().map_err(|e| e.to_string())?;
        let total = response.body().content_length().unwrap_or(0);
        if total > limit {
            return Err(format!("{total} bytes is over the limit"));
        }
        let mut reader = response.body_mut().with_config().limit(limit).reader();
        let mut bytes = Vec::with_capacity(total as usize);
        let mut chunk = vec![0u8; 64 * 1024];
        loop {
            let n = reader.read(&mut chunk).map_err(|e| e.to_string())?;
            if n == 0 {
                break;
            }
            bytes.extend_from_slice(&chunk[..n]);
            if !progress(bytes.len() as u64, total) {
                return Err("cancelled".into());
            }
        }
        if bytes.is_empty() {
            return Err("empty file".into());
        }
        if let Some(store) = self.store {
            store.image_replace(&disk_key(self.block_id, self.source), &disk_prefix(self.block_id), bytes.clone());
        }
        Ok(bytes)
    }
}

fn write_atomically(path: &Path, bytes: &[u8]) -> Result<(), String> {
    let part = path.with_extension("rotion-part");
    std::fs::write(&part, bytes).map_err(|e| e.to_string())?;
    std::fs::rename(&part, path).map_err(|e| e.to_string())
}

/// Headless scene: a page with a PDF, another file and a PDF mid-download (`files`).
pub mod scene {
    use super::*;
    use crate::tabs::Location;
    use serde_json::json;

    fn block(id: &str, kind: &str, properties: serde_json::Value, source: &str) -> (String, serde_json::Value) {
        (id.to_owned(), json!({"value": {"value": {
            "id": id, "type": kind, "version": 1, "alive": true, "space_id": "space-1",
            "parent_id": "files-page", "parent_table": "block", "properties": properties,
            "format": if source.is_empty() { json!({}) } else { json!({"display_source": source}) },
        }}}))
    }

    /// An A4 page with a title, a heading and lines of text (drawn as grey bars).
    pub(crate) fn sample_pdf() -> Vec<u8> {
        let mut content = String::from("BT /F1 22 Tf 56 770 Td (Annual Report 2025) Tj ET\nBT /F1 11 Tf 56 744 Td (Wanner Lab  -  Board of directors) Tj ET\n0.85 0.85 0.85 rg\n");
        let mut y = 700.0;
        for (i, len) in [480.0, 470.0, 482.0, 300.0, 0.0, 476.0, 468.0, 480.0, 455.0, 230.0, 0.0, 480.0, 474.0, 340.0].iter().enumerate() {
            if *len > 0.0 {
                content.push_str(&format!("56 {y} {len} 7 re f\n"));
            }
            y -= if i % 5 == 4 { 26.0 } else { 16.0 };
        }
        content.push_str("BT 0 0 0 rg /F1 14 Tf 56 430 Td (1. Overview) Tj ET\n");
        let objects = [
            "<< /Type /Catalog /Pages 2 0 R >>".to_owned(),
            "<< /Type /Pages /Kids [3 0 R] /Count 1 >>".to_owned(),
            "<< /Type /Page /Parent 2 0 R /MediaBox [0 0 595 842] /Contents 4 0 R /Resources << /Font << /F1 5 0 R >> >> >>".to_owned(),
            format!("<< /Length {} >>\nstream\n{content}\nendstream", content.len()),
            "<< /Type /Font /Subtype /Type1 /BaseFont /Helvetica >>".to_owned(),
        ];
        let mut pdf = b"%PDF-1.4\n".to_vec();
        let mut offsets = Vec::new();
        for (i, body) in objects.iter().enumerate() {
            offsets.push(pdf.len());
            pdf.extend_from_slice(format!("{} 0 obj\n{body}\nendobj\n", i + 1).as_bytes());
        }
        let xref = pdf.len();
        pdf.extend_from_slice(format!("xref\n0 {}\n0000000000 65535 f \n", objects.len() + 1).as_bytes());
        for offset in offsets {
            pdf.extend_from_slice(format!("{offset:010} 00000 n \n").as_bytes());
        }
        pdf.extend_from_slice(format!("trailer\n<< /Size {} /Root 1 0 R >>\nstartxref\n{xref}\n%%EOF\n", objects.len() + 1).as_bytes());
        pdf
    }

    pub fn page(s: &mut AppState) {
        crate::scene::install_world(s);
        let content = ["file-text", "file-pdf", "file-docx", "file-text-2", "file-loading", "file-long"];
        let mut blocks = serde_json::Map::new();
        blocks.insert("files-page".into(), json!({"value": {"value": {
            "id": "files-page", "type": "page", "version": 1, "alive": true, "space_id": "space-1",
            "parent_id": "space-1", "parent_table": "space", "properties": {"title": [["Documents"]]},
            "content": content, "format": {"page_icon": "📄"},
        }}}));
        for (id, value) in [
            block("file-text", "text", json!({"title": [["The annual report and the minutes, as PDFs."]]}), ""),
            block("file-pdf", "pdf", json!({"source": [["https://prod-files-secure.s3.us-west-2.amazonaws.com/s/f/Annual%20Report%202025.pdf"]], "size": [["2.4MB"]]}), "attachment:file-report:Annual Report 2025.pdf"),
            block("file-docx", "file", json!({"title": [["Minutes 14 November.docx"]], "size": [["86KB"]], "source": [["attachment:file-minutes:Minutes 14 November.docx"]]}), ""),
            block("file-text-2", "text", json!({"title": [["Click one to open it in Quick Look."]]}), ""),
            block("file-loading", "pdf", json!({"source": [["attachment:file-budget:Budget.pdf"]], "size": [["12MB"]]}), ""),
            block("file-long", "pdf", json!({"source": [["attachment:file-long:Protokoll der ausserordentlichen Gemeindeversammlung vom 30. November 2025 (Entwurf, vertraulich).pdf"]], "size": [["640KB"]]}), ""),
        ] {
            blocks.insert(id, value);
        }
        s.merge_records(&json!({"recordMap": {"block": blocks}}));
        s.files.fixture_opening("file-loading", 5_000_000, 12_000_000);
        let width = notion_ui::EditorMetrics::CONTENT_MAX_WIDTH;
        s.images.fixture_pdf("file-pdf", "attachment:file-report:Annual Report 2025.pdf", &sample_pdf(), width);
        s.images.fixture_pdf("file-long", "attachment:file-long:Protokoll der ausserordentlichen Gemeindeversammlung vom 30. November 2025 (Entwurf, vertraulich).pdf", &sample_pdf(), width);
        crate::flows::set_tab_location(s, Location::Page("files-page".into()));
        s.flattened = crate::page_host::flattened_blocks(s);
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn keys_ignore_the_signature_and_names_are_safe() {
        let a = "https://prod-files-secure.s3.us-west-2.amazonaws.com/s/file-1/a.pdf?X-Amz-Signature=aaa";
        let b = "https://prod-files-secure.s3.us-west-2.amazonaws.com/s/file-1/a.pdf?X-Amz-Signature=bbb";
        assert_eq!(disk_key("b1", a), disk_key("b1", b));
        assert!(disk_key("b1", a).starts_with(&disk_prefix("b1")));
        assert_ne!(disk_key("b1", "attachment:f1:a.pdf"), disk_key("b1", "attachment:f2:a.pdf"));
        assert_eq!(preview_path("b1", a, "a.pdf"), preview_path("b1", b, "a.pdf"));
        assert_eq!(safe_name("../etc/passwd", "File"), "_etc_passwd");
        assert_eq!(safe_name("  ", "Document.pdf"), "Document.pdf");
        let long = format!("{}.pdf", "x".repeat(300));
        let short = safe_name(&long, "File");
        assert!(short.len() <= 200 && short.ends_with(".pdf"));
        assert!(preview_path("../b", a, "a.pdf").starts_with(preview_root()));
    }
}