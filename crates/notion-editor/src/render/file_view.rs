//! PDF and file blocks: a PDF shows the top of its first page over a line with its name and
//! size, any other file only that line. A click asks the host to open the file
//! (`EditorEffect::OpenFile`); while it downloads, a spinner replaces the icon and a thin bar
//! fills along the bottom.
use super::*;
use crate::HostFile;
use notion_ui::icons;

/// How much of a PDF's first page shows: its top, at most this tall.
const PREVIEW_HEIGHT: f32 = 240.0;
/// The line with the name and size.
const LINE_HEIGHT: f32 = 36.0;
const RADIUS: f32 = 6.0;
const NAME: rune::TextStyle = rune::TextStyle::new(14.0, 400.0).lh(20.0);
const META: rune::TextStyle = rune::TextStyle::new(12.0, 400.0).lh(16.0);

/// What a `pdf` or `file` block shows and where its file comes from.
#[derive(Clone, Debug, PartialEq)]
pub(crate) struct FileBlock {
    /// `attachment:<file id>:<name>`, a Notion file URL or any URL.
    pub source: String,
    pub name: String,
    /// The extension in capitals (`PDF`, `DOCX`), when the name has a short one.
    pub kind: Option<String>,
    /// Notion's `properties.size` (`2.4MB`), spaced like `2.4 MB`.
    pub size: Option<String>,
}
impl FileBlock {
    pub(crate) fn of(block: notion_model::Block<'_>) -> Option<Self> {
        let kind = block.block_type();
        if kind != "pdf" && kind != "file" {
            return None;
        }
        let properties = block.properties();
        let source = block.format()["display_source"]
            .as_str()
            .or_else(|| properties["source"][0][0].as_str())
            .filter(|s| !s.is_empty())?
            .to_owned();
        let title = properties["title"]
            .as_array()
            .map(|parts| parts.iter().filter_map(|p| p[0].as_str()).collect::<String>())
            .unwrap_or_default();
        let name = if title.trim().is_empty() { name_of(&source) } else { title.trim().to_owned() };
        let name = if name.is_empty() { if kind == "pdf" { "PDF".to_owned() } else { "File".to_owned() } } else { name };
        let extension = name
            .rsplit_once('.')
            .map(|(_, ext)| ext)
            .filter(|ext| (1..=4).contains(&ext.len()) && ext.chars().all(|c| c.is_ascii_alphanumeric()))
            .map(str::to_ascii_uppercase);
        Some(Self {
            source,
            kind: extension.or_else(|| (kind == "pdf").then(|| "PDF".to_owned())),
            size: properties["size"][0][0].as_str().map(spaced_size).filter(|s| !s.is_empty()),
            name,
        })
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

/// A PDF block: the top of its first page over a line with its name and size. Other files
/// (and a PDF whose page can't be drawn): only that line.
pub(super) fn view<S: 'static>(
    r: &Row,
    state: &HostFile,
    first_page: Option<&crate::HostImage>,
    p: &Pal,
    lens: fn(&mut S) -> EditorMut<'_>,
) -> El {
    let Some(file) = r.file.as_ref() else { return el() };
    let opening = matches!(state, HostFile::Opening(_));
    let preview = match first_page {
        Some(crate::HostImage::Ready(image)) => {
            let [w, h] = image.intrinsic_size().filter(|[w, h]| *w > 0.0 && *h > 0.0).unwrap_or([1.0, 1.414]);
            let page = el().w_full().aspect_ratio(w / h).pixels_fit(image.pixels(), rune::SurfaceFit::Fill);
            // The page's top, at most PREVIEW_HEIGHT tall (a short page shows whole).
            Some(col().key(format!("file-page-{}", r.id)).w_full().max_h(PREVIEW_HEIGHT).clip_rounded(0.0).fill(rune::Color::WHITE).child(page))
        }
        Some(crate::HostImage::Loading) => Some(el().w_full().h(PREVIEW_HEIGHT).fill(p.hover)),
        _ => None,
    };
    let icon = if opening {
        spinner(14.0, p.text_muted)
    } else {
        icons::ic(if r.kind == "pdf" || file.kind.as_deref() == Some("PDF") { &icons::FILE_TEXT } else { &icons::FILE }, 16.0, p.text_muted)
    };
    let detail = if opening { Some("Opening…".to_owned()) } else { file.size.clone() };
    let line = row()
        .w_full()
        .h(LINE_HEIGHT)
        .px(10.0)
        .gap(8.0)
        .center_y()
        .child(row().size(16.0, 16.0).center().child(icon))
        .child(text(file.name.clone()).font(NAME).color(p.text).truncate().grow(1.0).shrink().min_w(0.0))
        .children(detail.map(|detail| text(detail).font(META).color(p.text_muted)));
    let line = if preview.is_some() { line.border_sides([1.0, 0.0, 0.0, 0.0], p.border) } else { line };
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
        .children(preview)
        .child(line)
        .on_press(move |s: &mut S| lens(s).editor.effects.push(EditorEffect::OpenFile { block_id: id.clone() }));
    // The frame on top, so the page's white edge doesn't cover it.
    card = card.child(el().pin(Some(0.0), Some(0.0), Some(0.0), Some(0.0)).radius(RADIUS).border(1.0, p.border));
    if let HostFile::Opening(Some(progress)) = state {
        let done = progress.clamp(0.0, 1.0);
        card = card.child(
            row()
                .pin(Some(0.0), None, Some(0.0), Some(0.0))
                .h(2.0)
                .child(el().h_full().grow(done).fill(p.text_faint))
                .child(el().h_full().grow(1.0 - done)),
        );
    }
    row().w_full().child(card)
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
}