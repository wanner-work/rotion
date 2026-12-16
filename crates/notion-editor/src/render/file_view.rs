//! PDF, file, video and audio blocks. A previewable file shows the first page, slide or sheet
//! of its file above a line with its name and size; a video shows a 16:9 frame with its
//! thumbnail and a play glyph; an audio block is a compact player card. A click asks the host
//! to open the file (`EditorEffect::OpenFile`); while it downloads, a spinner replaces the
//! icon and a thin bar fills along the bottom.
use super::*;
use crate::HostFile;
use notion_ui::icons;

/// How much of a page or slide preview shows: its top, at most this tall.
const PREVIEW_HEIGHT: f32 = 240.0;
/// The line with the name and size.
const LINE_HEIGHT: f32 = 36.0;
/// File cards and the audio player.
const RADIUS: f32 = 6.0;
/// Video frames have Notion's image corners.
const VIDEO_RADIUS: f32 = 4.0;
/// Notion's video frame ratio, width over height.
const VIDEO_ASPECT: f32 = 16.0 / 9.0;
/// Height of the compact audio player card.
const AUDIO_HEIGHT: f32 = 52.0;
const NAME: rune::TextStyle = rune::TextStyle::new(14.0, 400.0).lh(20.0);
const META: rune::TextStyle = rune::TextStyle::new(12.0, 400.0).lh(16.0);

/// Extensions accepted by an image block's file picker and drop target.
pub(crate) const IMAGE_EXTENSIONS: &[&str] = &["png", "jpg", "jpeg", "gif", "webp", "svg", "avif", "bmp", "tif", "tiff"];
/// Extensions accepted by a video block's file picker and drop target.
pub(crate) const VIDEO_EXTENSIONS: &[&str] = &["mp4", "mov", "m4v", "webm", "mkv", "avi"];
/// Extensions accepted by an audio block's file picker and drop target.
pub(crate) const AUDIO_EXTENSIONS: &[&str] = &["mp3", "m4a", "wav", "aac", "ogg", "flac"];

/// The notional block kind whose file a row shows.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum Media {
    Pdf,
    File,
    Video,
    Audio,
}

/// What a `pdf`, `file`, `video` or `audio` block shows and where its file comes from.
#[derive(Clone, Debug, PartialEq)]
pub(crate) struct FileBlock {
    /// `attachment:<file id>:<name>`, a Notion file URL or any URL.
    pub source: String,
    pub name: String,
    /// The extension in capitals (`PDF`, `DOCX`), when the name has a short one.
    pub extension: Option<String>,
    /// Notion's `properties.size` (`2.4MB`), spaced like `2.4 MB`.
    pub size: Option<String>,
    pub media: Media,
    /// `format.video_thumbnail`: Notion's stored JPEG frame of a video.
    pub thumbnail: Option<String>,
    /// `format.block_width` in points, when set.
    pub width: Option<f32>,
    /// Whether a `file` block's type has a useful Quick Look preview (no document icon).
    pub previewable: bool,
}
impl FileBlock {
    pub(crate) fn of(block: notion_model::Block<'_>) -> Option<Self> {
        let media = match block.block_type() {
            "pdf" => Media::Pdf,
            "file" => Media::File,
            "video" => Media::Video,
            "audio" => Media::Audio,
            _ => return None,
        };
        let properties = block.properties();
        let format = block.format();
        let source = format["display_source"]
            .as_str()
            .or_else(|| properties["source"][0][0].as_str())
            .filter(|s| !s.is_empty())?
            .to_owned();
        let title = properties["title"]
            .as_array()
            .map(|parts| parts.iter().filter_map(|p| p[0].as_str()).collect::<String>())
            .unwrap_or_default();
        let name = if title.trim().is_empty() { name_of(&source) } else { title.trim().to_owned() };
        let fallback = match media {
            Media::Pdf => "PDF",
            Media::File => "File",
            Media::Video => "Video",
            Media::Audio => "Audio",
        };
        let name = if name.is_empty() { fallback.to_owned() } else { name };
        let extension = extension_of(&name).or_else(|| extension_of(&name_of(&source)));
        let previewable = media == Media::Pdf || extension.as_deref().is_some_and(has_preview);
        let width = format["block_width"]
            .as_f64()
            .map(|w| w as f32)
            .filter(|w| w.is_finite() && *w > 0.0);
        Some(Self {
            previewable,
            media,
            extension,
            size: properties["size"][0][0].as_str().map(spaced_size).filter(|s| !s.is_empty()),
            thumbnail: format["video_thumbnail"].as_str().filter(|s| !s.is_empty()).map(str::to_owned),
            width,
            source,
            name,
        })
    }

    /// The picture source the host loads for this block's preview, when it has one.
    pub(crate) fn preview_source(&self) -> Option<&str> {
        match self.media {
            Media::Pdf => Some(&self.source),
            Media::File if self.previewable => Some(&self.source),
            Media::Video => Some(self.thumbnail.as_deref().unwrap_or(&self.source)),
            _ => None,
        }
    }
}

/// The short upper-case extension of a file name (`PDF`, `DOCX`).
fn extension_of(name: &str) -> Option<String> {
    name.rsplit_once('.')
        .map(|(_, ext)| ext)
        .filter(|ext| (1..=4).contains(&ext.len()) && ext.chars().all(|c| c.is_ascii_alphanumeric()))
        .map(str::to_ascii_uppercase)
}

/// File types Quick Look can render as a real page, slide, sheet, picture or text preview.
fn has_preview(extension: &str) -> bool {
    let extension = extension.to_ascii_lowercase();
    matches!(
        extension.as_str(),
        "pdf" | "pptx" | "ppt" | "key"
            | "docx" | "doc" | "pages" | "rtf" | "rtfd"
            | "xlsx" | "xls" | "numbers" | "csv" | "tsv"
            | "txt" | "md" | "markdown" | "html" | "htm" | "webarchive"
            | "png" | "jpg" | "jpeg" | "gif" | "webp" | "heic" | "heif" | "tif" | "tiff" | "bmp" | "svg" | "avif"
            | "odt" | "ods" | "odp" | "epub" | "eps" | "psd"
    )
}

/// The lucide icon for a file's type, in muted ink.
fn file_icon(file: &FileBlock) -> &'static rune::Icon {
    let ext = file.extension.as_deref().unwrap_or("");
    match ext {
        "PPT" | "PPTX" | "KEY" | "ODP" => &icons::PRESENTATION,
        "XLS" | "XLSX" | "CSV" | "TSV" | "NUMBERS" | "ODS" => &icons::SHEET,
        "PNG" | "JPG" | "JPEG" | "GIF" | "WEBP" | "SVG" | "AVIF" | "BMP" | "TIF" | "TIFF" | "HEIC" | "HEIF" => &icons::IMAGE,
        "MP4" | "MOV" | "M4V" | "WEBM" | "MKV" | "AVI" => &icons::FILE_VIDEO,
        "MP3" | "M4A" | "WAV" | "AAC" | "OGG" | "FLAC" | "AIFF" => &icons::FILE_AUDIO,
        "ZIP" | "RAR" | "7Z" | "GZ" | "TAR" | "BZ2" | "XZ" => &icons::FILE_ARCHIVE,
        "PDF" | "DOC" | "DOCX" | "RTF" | "RTFD" | "PAGES" | "TXT" | "MD" | "MARKDOWN" | "HTML" | "HTM" | "ODT" | "EPUB" => {
            &icons::FILE_TEXT
        }
        _ => match file.media {
            Media::Pdf => &icons::FILE_TEXT,
            Media::Video => &icons::FILE_VIDEO,
            Media::Audio => &icons::FILE_AUDIO,
            Media::File => &icons::FILE,
        },
    }
}

/// The file's name from its source: Notion's name for its files, else the URL's last segment.
pub fn name_of(source: &str) -> String {
    let raw = match source.strip_prefix("attachment:") {
        Some(rest) => rest.split_once(':').map_or("", |(_, name)| name),
        None => source.split(['?', '#']).next().unwrap_or_default().trim_end_matches('/').rsplit('/').next().unwrap_or_default(),
    };
    percent_decode(raw).trim().to_owned()
}
fn percent_decode(s: &str) -> String {
    let bytes = s.as_bytes();
    let mut out = Vec::with_capacity(bytes.len());
    let mut i = 0;
    while i < bytes.len() {
        let hex = bytes.get(i + 1..i + 3).and_then(|h| std::str::from_utf8(h).ok()).and_then(|h| u8::from_str_radix(h, 16).ok());
        match (bytes[i], hex) {
            (b'%', Some(b)) => {
                out.push(b);
                i += 3;
            }
            (b, _) => {
                out.push(b);
                i += 1;
            }
        }
    }
    String::from_utf8_lossy(&out).into_owned()
}
/// `2.4MB` → `2.4 MB`; anything else stays as Notion wrote it.
fn spaced_size(size: &str) -> String {
    let size = size.trim();
    match size.find(|c: char| c.is_ascii_alphabetic()) {
        Some(at) if at > 0 && size[..at].trim().parse::<f64>().is_ok() => format!("{} {}", size[..at].trim(), &size[at..]),
        _ => size.to_owned(),
    }
}

/// The host's state for a row's version (it redraws while the download progresses).
pub(super) fn state_key(state: &HostFile) -> String {
    match state {
        HostFile::Idle => String::new(),
        HostFile::Opening(progress) => format!("opening{:?}", progress.map(|p| (p * 40.0).round() as u32)),
    }
}

/// A previewable file: the top of its first page/slide/sheet over a line with its name and
/// size. Files without a useful preview (and pages that can't be drawn): only that line.
pub(super) fn view<S: 'static>(
    r: &Row,
    state: &HostFile,
    preview: Option<&crate::HostImage>,
    p: &Pal,
    lens: fn(&mut S) -> EditorMut<'_>,
    avail: f32,
) -> El {
    let Some(file) = r.file.as_ref() else { return el() };
    match file.media {
        Media::Video => video_view(r, file, state, preview, p, lens, avail),
        Media::Audio => audio_view(r, file, state, p, lens),
        Media::Pdf | Media::File => card_view(r, file, state, preview, p, lens),
    }
}

/// The file card: an optional preview above the name/size line.
fn card_view<S: 'static>(
    r: &Row,
    file: &FileBlock,
    state: &HostFile,
    preview: Option<&crate::HostImage>,
    p: &Pal,
    lens: fn(&mut S) -> EditorMut<'_>,
) -> El {
    let opening = matches!(state, HostFile::Opening(_));
    let page = match preview {
        Some(crate::HostImage::Ready(image)) => {
            let [w, h] = image.intrinsic_size().filter(|[w, h]| *w > 0.0 && *h > 0.0).unwrap_or([1.0, 1.414]);
            let page = el().w_full().aspect_ratio(w / h).pixels_fit(image.pixels(), rune::SurfaceFit::Fill);
            // The page's top, at most PREVIEW_HEIGHT tall (a short page shows whole).
            Some(col().key(format!("file-page-{}", r.id)).w_full().max_h(PREVIEW_HEIGHT).clip_rounded(0.0).fill(rune::Color::WHITE).child(page))
        }
        Some(crate::HostImage::Loading) => Some(el().w_full().h(PREVIEW_HEIGHT).fill(p.hover)),
        _ => None,
    };
    let line = name_line(file, opening, if opening { &icons::FILE } else { file_icon(file) }, p);
    let line = if page.is_some() { line.border_sides([1.0, 0.0, 0.0, 0.0], p.border) } else { line };
    let id = r.id.clone();
    let mut card = col()
        .key(format!("file-{}", r.id))
        .w_full()
        .radius(RADIUS)
        .clip_rounded(RADIUS)
        .hover_fill(p.hover)
        .cursor(rune::Cursor::Pointer)
        .role("button")
        .label(format!("Open {}", file.name))
        .help(file.name.clone())
        .children(page)
        .child(line)
        .on_press(move |s: &mut S| lens(s).editor.effects.push(EditorEffect::OpenFile { block_id: id.clone() }));
    // The frame on top, so the page's white edge doesn't cover it.
    card = card.child(el().pin(Some(0.0), Some(0.0), Some(0.0), Some(0.0)).radius(RADIUS).border(1.0, p.border));
    if let Some(bar) = download_bar(state, p) {
        card = card.child(bar);
    }
    row().w_full().child(card)
}

/// A video block: a 16:9 frame as wide as the text column (or `block_width` when smaller)
/// with its thumbnail and a centred play glyph, over the name/size line.
fn video_view<S: 'static>(
    r: &Row,
    file: &FileBlock,
    state: &HostFile,
    frame_image: Option<&crate::HostImage>,
    p: &Pal,
    lens: fn(&mut S) -> EditorMut<'_>,
    avail: f32,
) -> El {
    let opening = matches!(state, HostFile::Opening(_));
    let width = file.width.map_or(avail, |w| w.min(avail)).max(1.0);
    let height = width / VIDEO_ASPECT;
    let mut frame = col()
        .key(format!("video-frame-{}", r.id))
        .w(width)
        .h(height)
        .fill(p.hover)
        .clip_rounded(0.0);
    if let Some(crate::HostImage::Ready(image)) = frame_image {
        frame = frame.child(
            el()
                .pin(Some(0.0), Some(0.0), Some(0.0), Some(0.0))
                .pixels_fit(image.pixels(), rune::SurfaceFit::Fill),
        );
    }
    frame = frame.child(row().pin(Some(0.0), Some(0.0), Some(0.0), Some(0.0)).center().child(play_glyph()));
    let line = name_line(file, opening, if opening { &icons::FILE } else { file_icon(file) }, p)
        .border_sides([1.0, 0.0, 0.0, 0.0], p.border);
    let id = r.id.clone();
    let mut card = col()
        .key(format!("file-{}", r.id))
        .w(width)
        .radius(VIDEO_RADIUS)
        .clip_soft(VIDEO_RADIUS)
        .hover_fill(p.hover)
        .cursor(rune::Cursor::Pointer)
        .role("button")
        .label(format!("Open {}", file.name))
        .help(file.name.clone())
        .child(frame)
        .child(line)
        .on_press(move |s: &mut S| lens(s).editor.effects.push(EditorEffect::OpenFile { block_id: id.clone() }));
    card = card.child(el().pin(Some(0.0), Some(0.0), Some(0.0), Some(0.0)).radius(VIDEO_RADIUS).border(1.0, p.border));
    if let Some(bar) = download_bar(state, p) {
        card = card.child(bar);
    }
    row().w_full().child(card)
}

/// An audio block: a compact player card with a play icon, the name and the size.
fn audio_view<S: 'static>(
    r: &Row,
    file: &FileBlock,
    state: &HostFile,
    p: &Pal,
    lens: fn(&mut S) -> EditorMut<'_>,
) -> El {
    let opening = matches!(state, HostFile::Opening(_));
    let icon = if opening {
        spinner(14.0, p.text_muted)
    } else {
        icons::ic(&icons::PLAY, 16.0, p.text_muted)
    };
    let detail = if opening { Some("Opening…".to_owned()) } else { file.size.clone() };
    let id = r.id.clone();
    let mut card = row()
        .key(format!("file-{}", r.id))
        .w_full()
        .h(AUDIO_HEIGHT)
        .px(12.0)
        .gap(10.0)
        .center_y()
        .radius(RADIUS)
        .clip_rounded(RADIUS)
        .border(1.0, p.border)
        .hover_fill(p.hover)
        .cursor(rune::Cursor::Pointer)
        .role("button")
        .label(format!("Open {}", file.name))
        .help(file.name.clone())
        .child(row().size(18.0, 18.0).center().child(icon))
        .child(text(file.name.clone()).font(NAME).color(p.text).truncate().grow(1.0).shrink().min_w(0.0))
        .children(detail.map(|detail| text(detail).font(META).color(p.text_muted)))
        .on_press(move |s: &mut S| lens(s).editor.effects.push(EditorEffect::OpenFile { block_id: id.clone() }));
    if let Some(bar) = download_bar(state, p) {
        card = card.child(bar);
    }
    row().w_full().child(card)
}

/// The line with a file icon, its name and its size (or "Opening…").
fn name_line(file: &FileBlock, opening: bool, icon: &'static rune::Icon, p: &Pal) -> El {
    let icon = if opening { spinner(14.0, p.text_muted) } else { icons::ic(icon, 16.0, p.text_muted) };
    let detail = if opening { Some("Opening…".to_owned()) } else { file.size.clone() };
    row()
        .w_full()
        .h(LINE_HEIGHT)
        .px(10.0)
        .gap(8.0)
        .center_y()
        .child(row().size(16.0, 16.0).center().child(icon))
        .child(text(file.name.clone()).font(NAME).color(p.text).truncate().grow(1.0).shrink().min_w(0.0))
        .children(detail.map(|detail| text(detail).font(META).color(p.text_muted)))
}

/// The thin progress bar along the bottom while a download runs.
fn download_bar(state: &HostFile, p: &Pal) -> Option<El> {
    let HostFile::Opening(Some(progress)) = state else { return None };
    let done = progress.clamp(0.0, 1.0);
    Some(
        row()
            .pin(Some(0.0), None, Some(0.0), Some(0.0))
            .h(2.0)
            .child(el().h_full().grow(done).fill(p.text_faint))
            .child(el().h_full().grow(1.0 - done)),
    )
}

/// The play glyph over a video frame: a 44 pt dark disc with a white triangle.
fn play_glyph() -> El {
    static TRIANGLE: rune::Icon = rune::Icon {
        name: "play-solid",
        view: 24.0,
        body: r#"<path d="M8 5.4v13.2L19.2 12z" fill="currentColor"/>"#,
    };
    row()
        .size(44.0, 44.0)
        .radius(22.0)
        .fill(rune::Color::BLACK.alpha(0.45))
        .center()
        .child(rune::icon(&TRIANGLE, 18.0).color(rune::Color::WHITE).icon_stroke_scale(1.0))
}

/// A turning arc while a file uploads or downloads.
pub(super) fn spinner(size: f32, color: rune::Color) -> El {
    static ARC: rune::Icon = rune::Icon {
        name: "file-loading-arc",
        view: 16.0,
        body: r#"<path d="M8 2 A6 6 0 1 1 2 8" fill="none" stroke="currentColor" stroke-width="1.8" stroke-linecap="round"/>"#,
    };
    rune::icon(&ARC, size)
        .size(size, size)
        .color(color)
        .icon_stroke_scale(notion_ui::icons::stroke_scale(size, ARC.view, 1.8))
        .role("progressbar").label("Opening").looping(rune::LoopSpec::rotation(0.9))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn file_names_and_sizes() {
        assert_eq!(name_of("attachment:f1:Jahres%20bericht.pdf"), "Jahres bericht.pdf");
        assert_eq!(name_of("https://prod-files-secure.s3.amazonaws.com/s/f/Report%202025.pdf?X-Amz-Signature=1"), "Report 2025.pdf");
        assert_eq!(name_of("https://example.com/docs/"), "docs");
        assert_eq!(spaced_size("2.4MB"), "2.4 MB");
        assert_eq!(spaced_size("512KB"), "512 KB");
        assert_eq!(spaced_size("1.1 GB"), "1.1 GB");
        assert_eq!(spaced_size("big"), "big");
    }

    #[test]
    fn previewable_types_and_icons() {
        for ext in ["PDF", "PPTX", "KEY", "DOCX", "PAGES", "RTF", "XLSX", "NUMBERS", "CSV", "TXT", "MD", "HTML", "PNG", "JPG"] {
            assert!(has_preview(ext), "{ext} has a preview");
        }
        for ext in ["ZIP", "RAR", "7Z", "BIN", "EXE"] {
            assert!(!has_preview(ext), "{ext} has no preview");
        }
        assert_eq!(extension_of("Meeting Notes.docx").as_deref(), Some("DOCX"));
        assert_eq!(extension_of("no extension"), None);
        assert_eq!(extension_of("a.toolongext"), None);
    }
}
