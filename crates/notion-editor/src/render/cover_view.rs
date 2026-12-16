//! The page cover ("hero image"): the full-width picture at the top of the page, its hover
//! controls ("Change cover" | "Reposition"), the cover picker (Gallery, Upload, Link, Remove)
//! and the reposition mode ("Save position" | "Cancel", "Drag image to reposition").
use super::*;
use crate::{CoverHook, EditorEffect, HostImage};
use notion_ui::icons;

/// The hook owner for gallery thumbnails (the app caches each thumbnail separately).
pub(crate) const GALLERY_OWNER: &str = "gallery";
/// Decode side in points gallery thumbnails are requested at.
pub(crate) const THUMB_SIDE: f32 = 192.0;
/// The cover's minimum height at the top of the page.
const COVER_MIN_HEIGHT: f32 = 120.0;
/// Notion's default vertical crop when `format.page_cover_position` is missing: the picture is
/// drawn with CSS object-position `50% 60%`, i.e. 60% from the top.
pub(crate) const DEFAULT_POSITION: f32 = 0.4;
/// Cover height: 30% of the editor viewport (Notion's 30vh), at least 120 pt.
pub fn cover_height(viewport_height: f32) -> f32 {
    (viewport_height * 0.3).max(COVER_MIN_HEIGHT)
}
/// The cover's vertical crop: `format.page_cover_position` (0..1), else Notion's default.
pub fn cover_position(format: &serde_json::Value) -> f32 {
    format["page_cover_position"]
        .as_f64()
        .map(|p| p as f32)
        .filter(|p| p.is_finite())
        .map(|p| p.clamp(0.0, 1.0))
        .unwrap_or(DEFAULT_POSITION)
}

/// Where the picture sits inside the cover frame (CSS `object-fit: cover` with vertical
/// object-position `(1 - position)`): `rect` is `[x, y, w, h]` relative to the frame and
/// `overflow` is how far the picture is taller than the frame (the room a drag moves it).
#[derive(Clone, Copy, Debug, PartialEq)]
pub(crate) struct CoverGeometry {
    pub rect: [f32; 4],
    pub overflow: f32,
}
pub(crate) fn cover_geometry(frame: [f32; 2], image: [f32; 2], position: f32) -> CoverGeometry {
    let [fw, fh] = [frame[0].max(1.0), frame[1].max(1.0)];
    let [iw, ih] = [image[0].max(1.0), image[1].max(1.0)];
    let scale = (fw / iw).max(fh / ih);
    let (dw, dh) = (iw * scale, ih * scale);
    let position = if position.is_finite() { position.clamp(0.0, 1.0) } else { DEFAULT_POSITION };
    let x = (fw - dw) * 0.5;
    let y = (fh - dh) * (1.0 - position);
    CoverGeometry { rect: [x, y, dw, dh], overflow: (dh - fh).max(0.0) }
}
/// A vertical drag of `dy` points moves the visible part proportionally to the overflow:
/// dragging down reveals more of the top (a larger position). Without overflow it does nothing.
pub(crate) fn dragged_position(start: f32, dy: f32, overflow: f32) -> f32 {
    if overflow <= 0.001 || !dy.is_finite() {
        return start;
    }
    (start + dy / overflow).clamp(0.0, 1.0)
}

/// The decode side in points for the page cover: about the drawn width, in 256 pt steps, at
/// most 1440 pt (2880 px at 2x).
pub(crate) fn cover_decode_side(width: f32) -> f32 {
    ((width.max(1.0) / 256.0).ceil() * 256.0).clamp(256.0, 1440.0)
}

/// One image of Notion's cover gallery.
#[derive(Clone, Copy, Debug)]
pub struct GalleryItem {
    pub section: &'static str,
    pub name: &'static str,
    pub path: &'static str,
}
const fn item(section: &'static str, name: &'static str, path: &'static str) -> GalleryItem {
    GalleryItem { section, name, path }
}
/// Notion's cover gallery (the sections and pictures the picker shows).
pub const GALLERY: &[GalleryItem] = &[
    item("Color & Gradient", "Red", "/images/page-cover/solid_red.png"),
    item("Color & Gradient", "Yellow", "/images/page-cover/solid_yellow.png"),
    item("Color & Gradient", "Blue", "/images/page-cover/solid_blue.png"),
    item("Color & Gradient", "Beige", "/images/page-cover/solid_beige.png"),
    item("Color & Gradient", "Gradient 8", "/images/page-cover/gradients_8.png"),
    item("Color & Gradient", "Gradient 4", "/images/page-cover/gradients_4.png"),
    item("Color & Gradient", "Gradient 2", "/images/page-cover/gradients_2.png"),
    item("Color & Gradient", "Gradient 11", "/images/page-cover/gradients_11.jpg"),
    item("Color & Gradient", "Gradient 10", "/images/page-cover/gradients_10.jpg"),
    item("Color & Gradient", "Gradient 5", "/images/page-cover/gradients_5.png"),
    item("Color & Gradient", "Gradient 3", "/images/page-cover/gradients_3.png"),
    item("Texturelabs", "Frosted Glass", "/images/page-cover/texturelabs_glass_132S.jpg"),
    item("Texturelabs", "Army Green Painted Metal", "/images/page-cover/texturelabs_metal_126S.jpg"),
    item("Texturelabs", "Aqua Color Old Paint", "/images/page-cover/texturelabs_metal_261S.jpg"),
    item("Texturelabs", "Hazy Glass", "/images/page-cover/texturelabs_glass_125S.jpg"),
    item("Texturelabs", "Abstract Paint Canvas", "/images/page-cover/texturelabs_fabric_169S.jpg"),
    item("Texturelabs", "Hazy Frosted Glass", "/images/page-cover/texturelabs_glass_124S.jpg"),
    item("Texturelabs", "Oxidized Rusted Metal", "/images/page-cover/texturelabs_metal_212S.jpg"),
    item("Texturelabs", "Matte Aged Copper", "/images/page-cover/texturelabs_metal_285S.jpg"),
    item("Texturelabs", "Ice Surface", "/images/page-cover/texturelabs_water_135S.jpg"),
    item("Texturelabs", "Weathered Concrete", "/images/page-cover/texturelabs_concrete_146S.jpg"),
    item("Texturelabs", "Black Painted Age Wood", "/images/page-cover/texturelabs_wood_244S.jpg"),
    item("Texturelabs", "Blue Vintage Paper", "/images/page-cover/texturelabs_paper_253S.jpg"),
    item("NASA / Webb", "Cosmic Cliffs", "/images/page-cover/webb1.jpg"),
    item("NASA / Webb", "Southern Ring", "/images/page-cover/webb2.jpg"),
    item("NASA / Webb", "Stephan's Quintet", "/images/page-cover/webb3.jpg"),
    item("NASA / Webb", "Carina Nebula", "/images/page-cover/webb4.jpg"),
    item("NASA / Webb", "Blue Marble", "/images/page-cover/nasa_the_blue_marble.jpg"),
    item("NASA / Webb", "Orion Nebula", "/images/page-cover/nasa_orion_nebula.jpg"),
    item("NASA / Webb", "Carina Nebula", "/images/page-cover/nasa_carina_nebula.jpg"),
    item("NASA / Webb", "Earth Grid", "/images/page-cover/nasa_earth_grid.jpg"),
    item("Museum", "William Morris", "/images/page-cover/met_william_morris_1877_willow.jpg"),
    item("Museum", "The Milkmaid", "/images/page-cover/rijksmuseum_vermeer_the_milkmaid.jpg"),
    item("Museum", "Woodcut 1", "/images/page-cover/woodcuts_1.jpg"),
    item("Museum", "Woodcut 2", "/images/page-cover/woodcuts_2.jpg"),
    item("Museum", "Woodcut 3", "/images/page-cover/woodcuts_3.jpg"),
    item("Museum", "Irises", "/images/page-cover/met_vincent_van_gogh_irises.jpg"),
    item("Museum", "Gustav Klimt", "/images/page-cover/met_klimt_1912.jpg"),
    item("Museum", "Mountain Mist", "/images/page-cover/nationalMuseumOfAsianArt_mountainMistSpringMorning.jpg"),
];

fn mix(seed: f64) -> u64 {
    let mut x = seed.to_bits() ^ 0x9E37_79B9_7F4A_7C15;
    x ^= x >> 33;
    x = x.wrapping_mul(0xff51_afd7_ed55_8ccd);
    x ^ (x >> 33)
}
/// A random gallery cover, like Notion's "Add cover".
pub(crate) fn random_gallery_path(seed: f64) -> &'static str {
    GALLERY[(mix(seed) % GALLERY.len() as u64) as usize].path
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum CoverTab {
    Gallery,
    Upload,
    Link,
}
/// The open cover picker.
#[derive(Clone, Debug)]
pub(crate) struct CoverPicker {
    pub tab: CoverTab,
    pub link: rune_edit::TextEdit,
}
impl CoverPicker {
    pub fn new() -> Self {
        Self { tab: CoverTab::Gallery, link: rune_edit::TextEdit::new("") }
    }
}
/// The active reposition mode: the picture is dragged vertically until Save or Cancel.
#[derive(Clone, Debug, Default, PartialEq)]
pub(crate) struct CoverReposition {
    /// The position the current drag started from.
    pub base: f32,
    /// The position shown while repositioning (`None`: the page's stored position).
    pub current: Option<f32>,
}
impl CoverReposition {
    pub fn new() -> Self {
        Self::default()
    }
}

/// A snapshot of the cover's editor state, taken before the cover is built inside the scroll
/// view's row builder (which is where the host state is available to the hook).
pub(crate) struct CoverModel {
    pub page: String,
    pub source: String,
    pub stored_position: f32,
    pub viewport: [f32; 4],
    /// Notion sizes the cover from the whole window (30% of the window height).
    pub window_height: f32,
    pub picker: Option<CoverPicker>,
    pub reposition: Option<CoverReposition>,
    pub hint: bool,
}
impl CoverModel {
    pub(crate) fn of(editor: &Editor, records: &RecordMap) -> Option<Self> {
        let page = records.block(&editor.page_id)?;
        let source = page.cover().filter(|cover| !cover.trim().is_empty())?.to_owned();
        Some(Self {
            page: editor.page_id.clone(),
            source,
            stored_position: cover_position(page.format()),
            viewport: editor.viewport,
            window_height: editor.viewport[3],
            picker: editor.cover_picker.clone(),
            reposition: editor.cover_reposition.clone(),
            hint: editor.cover_hint,
        })
    }
}

/// Sets the cover (or removes it with `None`), undoable, and closes the picker.
pub(crate) fn set_cover(mut state: EditorMut<'_>, page: &str, cover: Option<&str>, now: f64) {
    state.editor.cover_picker = None;
    state.editor.cover_reposition = None;
    if state.env.read_only {
        return;
    }
    let current = state.records.block(page).and_then(|b| b.cover()).map(str::to_owned);
    let target = cover.map(str::trim).filter(|c| !c.is_empty()).map(str::to_owned);
    if current == target {
        return;
    }
    let action = notion_model::actions::set_page_cover(state.records, &state.env.ctx, page, target.as_deref());
    crate::input::run_action(&mut state, action, now);
}

/// "Add cover": a random gallery cover at once, like Notion.
pub(crate) fn add_random(state: EditorMut<'_>, page: &str, now: f64) {
    set_cover(state, page, Some(random_gallery_path(now)), now);
}

/// The Link tab's Submit: an image URL as the cover.
pub(crate) fn submit_link(mut state: EditorMut<'_>, now: f64) {
    let Some(picker) = state.editor.cover_picker.clone() else { return };
    let url = picker.link.text.trim().to_owned();
    if !(url.starts_with("https://") || url.starts_with("http://")) {
        state
            .editor
            .effects
            .push(EditorEffect::Toast("Paste a link to an image (https://…)".into()));
        return;
    }
    let page = state.editor.page_id.clone();
    set_cover(state.reborrow(), &page, Some(&url), now);
}

/// The control bar's rounded segmented style.
fn control_button<S: 'static>(
    key: &str,
    label: &str,
    p: &Pal,
    lens: fn(&mut S) -> EditorMut<'_>,
    on: impl for<'a, 'b> Fn(EditorMut<'a>, &'b mut rune::Tx) + 'static,
) -> El {
    let label = label.to_owned();
    row()
        .key(key.to_owned())
        .h(28.0)
        .px(10.0)
        .center()
        .radius(5.0)
        .hover_fill(p.hover)
        .cursor(rune::Cursor::Pointer)
        .role("button")
        .label(label.clone())
        .child(text(label).font(T::CHROME_SMALL).color(p.text_muted))
        .on_press_tx(move |s: &mut S, tx| {
            on(lens(s), tx);
            tx.instant();
        })
}

fn cover_control<S: 'static>(
    model: &CoverModel,
    p: &Pal,
    lens: fn(&mut S) -> EditorMut<'_>,
) -> El {
    let mut bar = row()
        .key("page-cover-controls")
        .h(30.0)
        .center_y()
        .radius(6.0)
        .fill(p.bg.alpha(0.95))
        .border(1.0, p.border)
        .shadow(2.0, 8.0, Pal::new(p.dark).shadow.alpha(0.35))
        .shadow(0.0, 1.0, Pal::new(p.dark).shadow.alpha(0.2));
    if model.reposition.is_some() {
        let page = model.page.clone();
        let stored = model.stored_position;
        bar = bar
            .child(control_button("cover-save-position", "Save position", p, lens, move |mut state, tx| {
                let root = format!("editor-scroll-{page}");
                let Some(rp) = state.editor.cover_reposition.take() else { return };
                let position = rp.current.unwrap_or(stored);
                if (position - stored).abs() > 0.0005 {
                    let action = notion_model::actions::set_page_cover_position(
                        state.records,
                        &state.env.ctx,
                        &page,
                        position as f64,
                    );
                    crate::input::run_action(&mut state, action, tx.clock());
                }
                tx.focus(root, false);
            }))
            .child(el().w(1.0).h(16.0).fill(p.border))
            .child(control_button("cover-cancel", "Cancel", p, lens, |state, tx| {
                let root = format!("editor-scroll-{}", state.editor.page_id);
                state.editor.cover_reposition = None;
                tx.focus(root, false);
            }));
    } else {
        bar = bar
            .child(control_button("cover-change", "Change cover", p, lens, move |state, _| {
                state.editor.cover_reposition = None;
                state.editor.cover_picker = Some(CoverPicker::new());
            }))
            .child(el().w(1.0).h(16.0).fill(p.border))
            .child(control_button("cover-reposition", "Reposition", p, lens, move |state, tx| {
                let root = format!("editor-scroll-{}", state.editor.page_id);
                state.editor.cover_picker = None;
                state.editor.cover_reposition = Some(CoverReposition::new());
                tx.focus(root, false);
            }));
    }
    bar
}

fn picker_tab<S: 'static>(
    p: &Pal,
    lens: fn(&mut S) -> EditorMut<'_>,
    label: &str,
    which: CoverTab,
    current: CoverTab,
) -> El {
    let active = which == current;
    col()
        .key(format!("cover-tab-{label}"))
        .h(44.0)
        .justify_end()
        .cursor(rune::Cursor::Pointer)
        .role("button")
        .label(label.to_owned())
        .on_press_tx(move |s: &mut S, tx| {
            if let Some(picker) = lens(s).editor.cover_picker.as_mut() {
                picker.tab = which;
            }
            if which == CoverTab::Link {
                tx.focus("cover-link-input", false);
            }
            tx.instant();
        })
        .child(
            row()
                .h(32.0)
                .px(4.0)
                .center()
                .child(text(label.to_owned()).font(T::CHROME).color(if active { p.text } else { p.text_muted })),
        )
        .child(el().w_full().h(2.0).fill(if active { p.text } else { rune::Color::TRANSPARENT }))
}

const PICKER_W: f32 = 540.0;
const PICKER_H: f32 = 420.0;
const GALLERY_PAD: f32 = 16.0;
const THUMB_GAP: f32 = 10.0;
const THUMB_COLS: usize = 4;
const THUMB_H: f32 = 64.0;
fn thumb_width() -> f32 {
    (PICKER_W - GALLERY_PAD * 2.0 - THUMB_GAP * (THUMB_COLS as f32 - 1.0)) / THUMB_COLS as f32
}

fn gallery_tab<S: 'static>(
    state: &S,
    p: &Pal,
    lens: fn(&mut S) -> EditorMut<'_>,
    hook: Option<CoverHook<S>>,
    page: &str,
) -> El {
    let cell_w = thumb_width();
    let mut list = col().key("cover-gallery-scroll").w_full().grow(1.0).min_h(0.0)
        .scroll(ScrollSpec { stick_bottom: false });
    let mut body = col().w_full().px(GALLERY_PAD).pt(6.0).pb(14.0).gap(THUMB_GAP);
    let mut sections: Vec<&'static str> = Vec::new();
    for item in GALLERY {
        if !sections.contains(&item.section) {
            sections.push(item.section);
        }
    }
    for section in sections {
        let items: Vec<&GalleryItem> = GALLERY.iter().filter(|i| i.section == section).collect();
            let mut rows = col().w_full().gap(THUMB_GAP);
        for chunk in items.chunks(THUMB_COLS) {
            let mut line = row().w_full().gap(THUMB_GAP);
            for item in chunk {
                let picture = hook
                    .map(|f| f(state, GALLERY_OWNER, item.path, THUMB_SIDE))
                    .unwrap_or(HostImage::Loading);
                let mut thumb = row()
                    .key(format!("cover-thumb-{}", item.path))
                    .size(cell_w, THUMB_H)
                    .radius(3.0)
                    .border(1.5, rune::Color::TRANSPARENT)
                    .hover_border(p.accent)
                    .cursor(rune::Cursor::Pointer)
                    .role("button")
                    .label(item.name.to_owned());
                thumb = match picture {
                    HostImage::Ready(image) => thumb
                        .pixels_fit(image.pixels(), rune::SurfaceFit::Fill)
                        .clip_soft(3.0),
                    HostImage::Loading | HostImage::Failed => thumb.fill(p.hover),
                };
                let page = page.to_owned();
                let path = item.path;
                thumb = thumb.on_press_tx(move |s: &mut S, tx| {
                    let page = page.clone();
                    let root = format!("editor-scroll-{page}");
                    set_cover(lens(s), &page, Some(path), tx.clock());
                    tx.focus(root, false);
                    tx.instant();
                });
                line = line.child(thumb);
            }
            rows = rows.child(line);
        }
        body = body
            .child(
                row()
                    .key(format!("cover-section-{}", section))
                    .w_full()
                    .h(26.0)
                    .pt(8.0)
                    .center_y()
                    .child(text(section.to_owned()).font(T::CHROME_SMALL).color(p.text_muted)),
            )
            .child(rows);
    }
    list = list.child(body);
    list
}

fn upload_tab<S: 'static>(p: &Pal, lens: fn(&mut S) -> EditorMut<'_>) -> El {
    let button = row()
        .key("cover-upload-button")
        .h(36.0)
        .px(12.0)
        .gap(8.0)
        .center_y()
        .radius(6.0)
        .fill(p.bg)
        .border(1.0, p.border)
        .hover_fill(p.hover)
        .cursor(rune::Cursor::Pointer)
        .role("button")
        .label("Upload file")
        .child(icons::ic(&icons::IMAGE, 16.0, p.text_muted))
        .child(text("Upload file".to_owned()).font(T::CHROME_MEDIUM).color(p.text))
        .on_press_tx(move |s: &mut S, tx| {
            let state = lens(s);
            if state.env.read_only {
                return;
            }
            let origin = state.editor.page_id.clone();
            state.editor.cover_picker = None;
            let options = rune::FileDialogOptions { title: "Choose a cover image".into(), ..Default::default() }
                .filter("Images", &["png", "jpg", "jpeg", "gif", "webp", "svg", "avif", "bmp", "tif", "tiff"]);
            tx.open_file(options, move |s: &mut S, answer, tx| {
                let state = lens(s);
                if state.editor.page_id != origin || state.env.read_only {
                    return;
                }
                match answer {
                    Ok(Some(path)) => {
                        let page = state.editor.page_id.clone();
                        state.editor.effects.push(EditorEffect::UploadCover { page_id: page, path });
                    }
                    Ok(None) => {}
                    Err(e) => state.editor.effects.push(EditorEffect::Toast(e.to_string())),
                }
                tx.instant();
            });
        });
    col()
        .w_full()
        .px(GALLERY_PAD)
        .pt(16.0)
        .gap(10.0)
        .child(button)
        .child(
            text("Choose an image from your computer, or drop one here.".to_owned())
                .font(T::CHROME_SMALL)
                .color(p.text_muted),
        )
}

fn picker_link(picker: &mut CoverPicker) -> &mut rune_edit::TextEdit {
    &mut picker.link
}
fn link_tab<S: 'static>(picker: &CoverPicker, p: &Pal, lens: fn(&mut S) -> EditorMut<'_>, root: &str) -> El {
    let root = root.to_owned();
    let input_root = root.clone();
    let field = rune::text_input(&picker.link, T::CHROME)
        .key("cover-link-input")
        .label("Paste image link…".to_owned())
        .single_line()
        .align_y(rune::Align::Center)
        .grow(1.0)
        .shrink()
        .min_w(0.0)
        .h(32.0)
        .px(10.0)
        .color(p.text)
        .caret(p.caret, p.text_selection)
        .placeholder("Paste image link…".to_owned(), p.text_faint)
        .fill(p.bg)
        .radius(6.0)
        .border(1.0, p.border)
        .on_edit(move |s: &mut S| picker_link(lens(s).editor.cover_picker.as_mut().expect("open cover picker")))
        .on_input_key(move |s: &mut S, ev, tx| match ev.key {
            rune::Key::Enter => {
                submit_link(lens(s), tx.clock());
                if lens(s).editor.cover_picker.is_none() {
                    tx.focus(input_root.clone(), false);
                }
                tx.instant();
                true
            }
            rune::Key::Escape => {
                lens(s).editor.cover_picker = None;
                tx.focus(input_root.clone(), false);
                tx.instant();
                true
            }
            _ => false,
        });
    let submit_root = root.clone();
    let submit = row()
        .key("cover-link-submit")
        .h(32.0)
        .px(12.0)
        .center()
        .radius(6.0)
        .fill(p.accent)
        .cursor(rune::Cursor::Pointer)
        .role("button")
        .label("Submit")
        .child(text("Submit".to_owned()).font(T::CHROME_MEDIUM).color(rune::Color::WHITE))
        .on_press_tx(move |s: &mut S, tx| {
            let root = submit_root.clone();
            submit_link(lens(s), tx.clock());
            tx.focus(root, false);
            tx.instant();
        });
    col()
        .w_full()
        .px(GALLERY_PAD)
        .pt(16.0)
        .gap(10.0)
        .child(row().w_full().gap(8.0).center_y().child(field).child(submit))
        .child(
            text("Works with any image from the web.".to_owned())
                .font(T::CHROME_SMALL)
                .color(p.text_muted),
        )
}

fn picker_view<S: 'static>(
    model: &CoverModel,
    picker: &CoverPicker,
    state: &S,
    p: &Pal,
    lens: fn(&mut S) -> EditorMut<'_>,
    hook: Option<CoverHook<S>>,
    root: &str,
) -> El {
    let page = model.page.clone();
    let mut header = row()
        .w_full()
        .h(44.0)
        .px(12.0)
        .gap(18.0)
        .center_y()
        .border_sides([0.0, 0.0, 1.0, 0.0], p.border)
        .child(picker_tab(p, lens, "Gallery", CoverTab::Gallery, picker.tab))
        .child(picker_tab(p, lens, "Upload", CoverTab::Upload, picker.tab))
        .child(picker_tab(p, lens, "Link", CoverTab::Link, picker.tab))
        .child(el().grow(1.0));
    let remove_page = page.clone();
    header = header.child(
        row()
            .key("cover-remove")
            .h(28.0)
            .px(8.0)
            .center()
            .radius(5.0)
            .hover_fill(p.hover)
            .cursor(rune::Cursor::Pointer)
            .role("button")
            .label("Remove")
            .child(text("Remove".to_owned()).font(T::CHROME).color(p.text_muted))
            .on_press_tx(move |s: &mut S, tx| {
                let page = remove_page.clone();
                let root = format!("editor-scroll-{page}");
                set_cover(lens(s), &page, None, tx.clock());
                tx.focus(root, false);
                tx.instant();
            }),
    );
    let body = match picker.tab {
        CoverTab::Gallery => gallery_tab(state, p, lens, hook, &page),
        CoverTab::Upload => upload_tab(p, lens).grow(1.0).min_h(0.0),
        CoverTab::Link => link_tab(picker, p, lens, root).grow(1.0).min_h(0.0),
    };
    let mut popover = notion_ui::widgets::floating(p, col().radius(12.0))
        .key("cover-picker")
        .w(PICKER_W)
        .h(PICKER_H)
        .pin(None, Some(48.0), Some(12.0), None)
        .raise()
        .modal_tx(true, move |s: &mut S, tx| {
            lens(s).editor.cover_picker = None;
            tx.instant();
        })
        .child(header)
        .child(body);
    let drop_page = page.clone();
    popover = popover.on_drop_files(move |s: &mut S, files, tx| {
        let state = lens(s);
        if state.env.read_only {
            return;
        }
        let Some(path) = files.first().cloned() else { return };
        state.editor.cover_picker = None;
        let page = drop_page.clone();
        state.editor.effects.push(EditorEffect::UploadCover { page_id: page, path });
        tx.instant();
    });
    popover
}

/// The page cover at the top of the page: the picture edge to edge, the hover controls,
/// the picker popover and the reposition hint.
pub(crate) fn page_cover<S: 'static>(
    model: &CoverModel,
    state: &S,
    p: &Pal,
    lens: fn(&mut S) -> EditorMut<'_>,
    read_only: bool,
    hook: Option<CoverHook<S>>,
    root: &str,
) -> El {
    let height = cover_height(model.window_height);
    let width = if model.viewport[2] > 1.0 { model.viewport[2] } else { 900.0 };
    let reposition = (!read_only).then_some(model.reposition.as_ref()).flatten();
    let shown = reposition.and_then(|r| r.current).unwrap_or(model.stored_position);
    let picture = hook
        .map(|f| f(state, &model.page, &model.source, cover_decode_side(width)))
        .unwrap_or(HostImage::Loading);
    let geometry = match &picture {
        HostImage::Ready(image) => {
            let [iw, ih] = image
                .intrinsic_size()
                .filter(|[w, h]| *w > 0.0 && *h > 0.0)
                .unwrap_or([16.0, 9.0]);
            Some(cover_geometry([width, height], [iw, ih], shown))
        }
        HostImage::Loading | HostImage::Failed => None,
    };
    let overflow = geometry.map_or(0.0, |g| g.overflow);
    let mut frame = el()
        .key("page-cover-image")
        .size(width, height);
    frame = match (&picture, geometry) {
        (HostImage::Ready(image), Some(geometry)) => frame
            .pixels_wrap(image.pixels(), geometry.rect, rune::PixelsWrap::Extend)
            .clip_soft(0.0),
        _ => frame.fill(p.hover),
    };
    let mut cover = col()
        .key("page-cover")
        .w(width)
        .h(height)
        .hover_group()
        .child(frame);
    if read_only {
        return cover;
    }
    let active = reposition.is_some();
    if active {
        let page = model.page.clone();
        cover = cover
            .cursor(rune::Cursor::Grab)
            .drag_threshold(0.0)
            .on_drag(move |s: &mut S, ev, tx| {
                let state = lens(s);
                let Some(mut rp) = state.editor.cover_reposition.clone() else { return };
                let stored = state
                    .records
                    .block(&page)
                    .map(|b| cover_position(b.format()))
                    .unwrap_or(DEFAULT_POSITION);
                let shown = rp.current.unwrap_or(stored);
                match ev.phase {
                    rune::Phase::Down => {
                        rp.base = shown;
                        rp.current = Some(shown);
                    }
                    rune::Phase::Move => {
                        rp.current = Some(dragged_position(rp.base, ev.dy, overflow));
                    }
                    rune::Phase::Up => {
                        if ev.cancelled() {
                            rp.current = Some(rp.base);
                        }
                    }
                }
                state.editor.cover_reposition = Some(rp);
                tx.instant();
            });
    }
    let force = model.hint || model.picker.is_some() || active;
    let controls = cover_control(model, p, lens)
        .pin(None, Some(12.0), Some(12.0), None)
        .group_opacity(if force { 1.0 } else { 0.0 }, 1.0);
    cover = cover.child(controls);
    if active {
        let hint = row()
            .pin(Some(0.0), Some(0.0), Some(0.0), Some(0.0))
            .center()
            .child(
                row()
                    .key("cover-reposition-hint")
                    .h(26.0)
                    .px(10.0)
                    .center()
                    .radius(4.0)
                    .fill(rune::Color::BLACK.alpha(0.6))
                    .child(
                        text("Drag image to reposition".to_owned())
                            .font(T::CHROME)
                            .color(rune::Color::WHITE.alpha(0.95)),
                    ),
            );
        cover = cover.child(hint);
    }
    if let Some(picker) = model.picker.as_ref().filter(|_| !read_only) {
        cover = cover.child(picker_view(model, picker, state, p, lens, hook, root));
    }
    cover
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::{Editor, EditorEnv, EditorEnvOwned, EditorMut};
    use notion_model::{ClientId, CrdtText, EditContext, Pointer, Record, RecordMap};
    use rune::{Env, Key, KeyEvent, Mods, Runtime};
    use serde_json::json;

    struct State {
        editor: Editor,
        records: RecordMap,
        env: EditorEnvOwned,
        picture: Option<rune::Image>,
    }
    fn page_with(format: serde_json::Value) -> State {
        let mut records = RecordMap::new();
        let mut crdt = CrdtText::empty();
        crdt.insert_text(&ClientId::new(), 0, "Title").unwrap();
        records.insert(
            Pointer::block("page", "space"),
            Record::new(
                json!({"id":"page","type":"page","space_id":"space","parent_id":"space","parent_table":"space","alive":true,"properties":{"title":[["Title"]]},"content":["block"],"format":format,"crdt_data":crdt.to_data(),"crdt_format_version":1}),
                None,
            ),
        );
        let mut body = CrdtText::empty();
        body.insert_text(&ClientId::new(), 0, "abc").unwrap();
        records.insert(
            Pointer::block("block", "space"),
            Record::new(
                json!({"id":"block","type":"text","space_id":"space","parent_id":"page","parent_table":"block","alive":true,"properties":{"title":[["abc"]]},"content":[],"crdt_data":body.to_data(),"crdt_format_version":1}),
                None,
            ),
        );
        State {
            editor: Editor::new("page"),
            records,
            env: EditorEnvOwned {
                ctx: EditContext::new("space", "user", ClientId::new(), 0),
                toggles_open: FxHashSet::default(),
                read_only: false,
            },
            picture: None,
        }
    }
    fn lens(s: &mut State) -> EditorMut<'_> {
        EditorMut { editor: &mut s.editor, records: &mut s.records, env: s.env.clone() }
    }
    fn cover_hook(s: &State, _owner: &str, _source: &str, _side: f32) -> HostImage {
        match &s.picture {
            Some(image) => HostImage::Ready(image.clone()),
            None => HostImage::Failed,
        }
    }
    fn view(s: &State, cx: &mut rune::Cx<State>) -> El {
        let env = EditorEnv { ctx: &s.env.ctx, toggles_open: &s.env.toggles_open, read_only: s.env.read_only };
        let hooks = crate::EditorHooks { cover: Some(cover_hook), ..crate::EditorHooks::default() };
        s.editor.view_with_hooks(&s.records, &env, notion_ui::Pal::from_cx(cx), cx, lens, hooks)
    }
    fn ready_picture() -> rune::Image {
        let cache = rune::ImageCache::new(std::sync::Arc::new(|| {}));
        let svg = br##"<svg xmlns="http://www.w3.org/2000/svg" width="1600" height="900"><rect width="1600" height="900" fill="#123b54"/></svg>"##;
        let image = cache.load_scaled(svg.to_vec(), 800.0, 2.0);
        image.wait().unwrap();
        image
    }
    fn runtime(state: State) -> Runtime<State> {
        let mut rt = Runtime::new(state, view, (1000.0, 800.0), Env::new(false, 1.0));
        for _ in 0..3 {
            rt.frame(0.02);
        }
        rt
    }
    fn tap(rt: &mut Runtime<State>, key: &str) {
        let (x, y) = rt.find(key).unwrap_or_else(|| panic!("no element {key}"));
        rt.pointer_down(x, y);
        rt.pointer_up(x, y);
        rt.frame(0.05);
    }
    fn cover(s: &State) -> Option<String> {
        s.records.block("page").unwrap().cover().map(str::to_owned)
    }
    fn position(s: &State) -> Option<f64> {
        s.records.block("page").unwrap().format()["page_cover_position"].as_f64()
    }
    fn committed(s: &State, check: impl Fn(&serde_json::Value) -> bool) -> bool {
        s.editor.effects.iter().any(|e| matches!(e, crate::EditorEffect::Commit { transactions, .. }
            if transactions.iter().flat_map(|t| &t.operations).any(|o| o.path == ["format"] && check(&o.args))))
    }

    #[test]
    fn add_cover_sets_a_random_gallery_cover() {
        let mut rt = runtime(page_with(json!({})));
        assert!(rt.find("page-cover").is_none());
        tap(&mut rt, "page-add-cover");
        let set = cover(&rt.state).expect("a cover");
        assert!(set.starts_with("/images/page-cover/"));
        assert!(committed(&rt.state, |args| args["page_cover"] == json!(set)));
        assert!(rt.find("page-cover-image").is_some(), "the cover shows after Add cover");
    }

    #[test]
    fn picker_gallery_link_and_remove_are_undoable() {
        let mut rt = runtime(page_with(json!({"page_cover": "/images/page-cover/solid_red.png"})));
        rt.update(|s, tx| { s.editor.cover_picker_for_scene(); tx.instant(); });
        rt.frame(0.02);
        assert!(rt.find("cover-picker").is_some());
        tap(&mut rt, "cover-thumb-/images/page-cover/solid_blue.png");
        assert_eq!(cover(&rt.state).as_deref(), Some("/images/page-cover/solid_blue.png"));
        assert!(rt.state.editor.cover_picker.is_none());
        rt.key(KeyEvent { key: Key::Command('z'), mods: Mods { cmd: true, ..Mods::default() } });
        rt.frame(0.02);
        assert_eq!(cover(&rt.state).as_deref(), Some("/images/page-cover/solid_red.png"), "undo restores the old cover");

        // The Link tab submits an image URL.
        rt.update(|s, tx| { s.editor.cover_picker = Some(CoverPicker { tab: CoverTab::Link, link: rune_edit::TextEdit::new("https://example.com/cover.jpg") }); tx.instant(); });
        rt.frame(0.02);
        tap(&mut rt, "cover-link-submit");
        assert_eq!(cover(&rt.state).as_deref(), Some("https://example.com/cover.jpg"));
        assert!(rt.state.editor.cover_picker.is_none());
        assert!(committed(&rt.state, |args| args["page_cover"] == json!("https://example.com/cover.jpg")));

        // Remove clears the cover and its position; undo brings both back.
        rt.update(|s, tx| { s.editor.cover_picker = Some(CoverPicker::new()); tx.instant(); });
        rt.frame(0.02);
        tap(&mut rt, "cover-remove");
        assert_eq!(cover(&rt.state), None);
        assert!(rt.state.editor.cover_picker.is_none());
        // Undo the removal: the cover and its position come back.
        rt.key(KeyEvent { key: Key::Command('z'), mods: Mods { cmd: true, ..Mods::default() } });
        rt.frame(0.02);
        assert_eq!(cover(&rt.state).as_deref(), Some("https://example.com/cover.jpg"), "undo restores the removed cover");

        // An invalid link shows a toast and stays open.
        rt.update(|s, tx| { s.editor.cover_picker = Some(CoverPicker { tab: CoverTab::Link, link: rune_edit::TextEdit::new("not a link") }); tx.instant(); });
        rt.frame(0.02);
        tap(&mut rt, "cover-link-submit");
        assert!(rt.state.editor.cover_picker.is_some());
        assert!(rt.state.editor.effects.iter().any(|e| matches!(e, crate::EditorEffect::Toast(t) if t.contains("Paste a link"))));
    }

    #[test]
    fn picker_closes_on_escape() {
        let mut rt = runtime(page_with(json!({"page_cover": "/images/page-cover/solid_red.png"})));
        rt.update(|s, tx| { s.editor.cover_picker = Some(CoverPicker::new()); tx.instant(); });
        rt.frame(0.02);
        assert!(rt.find("cover-picker").is_some());
        rt.key(KeyEvent { key: Key::Escape, mods: Mods::default() });
        rt.frame(0.02);
        assert!(rt.state.editor.cover_picker.is_none());
        assert!(rt.find("cover-picker").is_none());
    }

    #[test]
    fn reposition_save_cancel_and_escape() {
        let mut rt = runtime(page_with(json!({"page_cover": "/images/page-cover/solid_red.png", "page_cover_position": 0.5})));
        rt.update(|s, tx| { s.editor.cover_reposition = Some(CoverReposition { base: 0.5, current: Some(0.25) }); tx.instant(); });
        rt.frame(0.02);
        assert!(rt.find("cover-reposition-hint").is_some());
        tap(&mut rt, "cover-save-position");
        assert_eq!(position(&rt.state), Some(0.25));
        assert!(rt.state.editor.cover_reposition.is_none());
        assert!(committed(&rt.state, |args| args["page_cover_position"] == json!(0.25)));
        rt.key(KeyEvent { key: Key::Command('z'), mods: Mods { cmd: true, ..Mods::default() } });
        rt.frame(0.02);
        assert_eq!(position(&rt.state), Some(0.5), "undo restores the old position");

        rt.update(|s, tx| { s.editor.cover_reposition = Some(CoverReposition { base: 0.5, current: Some(0.9) }); tx.instant(); });
        rt.frame(0.02);
        tap(&mut rt, "cover-cancel");
        assert!(rt.state.editor.cover_reposition.is_none());
        assert_eq!(position(&rt.state), Some(0.5), "cancel restores without writing");

        rt.update(|s, tx| { s.editor.cover_reposition = Some(CoverReposition { base: 0.5, current: Some(0.9) }); tx.instant(); });
        rt.frame(0.02);
        rt.key(KeyEvent { key: Key::Escape, mods: Mods::default() });
        rt.frame(0.02);
        assert!(rt.state.editor.cover_reposition.is_none(), "Esc cancels repositioning");
        assert_eq!(position(&rt.state), Some(0.5));
    }

    #[test]
    fn dragging_moves_the_picture_and_save_writes_the_position() {
        let mut state = page_with(json!({"page_cover": "/images/page-cover/webb1.jpg", "page_cover_position": 0.5}));
        state.picture = Some(ready_picture());
        state.editor.cover_reposition = Some(CoverReposition::new());
        let mut rt = runtime(state);
        let (x, y) = rt.find("page-cover-image").expect("cover frame");
        // The frame is 1000 pt wide; a 16:9 picture is drawn 562.5 tall over a 30% (240 pt) frame,
        // so 322.5 pt is hidden and dragging 32.25 pt down moves the crop by 0.1.
        let start = 0.5f32;
        rt.pointer_down(x, y);
        rt.pointer_move(x, y + 32.25);
        rt.frame(0.02);
        let current = rt.state.editor.cover_reposition.as_ref().and_then(|r| r.current).expect("dragged position");
        assert!((current - (start + 0.1)).abs() < 0.02, "dragged to {current}");
        rt.pointer_up(x, y + 32.25);
        rt.frame(0.02);
        assert_eq!(position(&rt.state), Some(0.5), "the stored position waits for Save");
        tap(&mut rt, "cover-save-position");
        let saved = position(&rt.state).expect("saved position");
        assert!((saved - 0.6).abs() < 0.02, "saved {saved}");
        assert!(rt.state.editor.cover_reposition.is_none());
    }

    #[test]
    fn upload_tab_opens_the_picker_and_asks_the_host_to_upload() {
        let mut rt = runtime(page_with(json!({"page_cover": "/images/page-cover/solid_red.png"})));
        rt.update(|s, tx| {
            s.editor.cover_picker = Some(CoverPicker { tab: CoverTab::Upload, link: rune_edit::TextEdit::new("") });
            tx.instant();
        });
        rt.frame(0.02);
        assert!(rt.find("cover-picker").is_some());
        tap(&mut rt, "cover-upload-button");
        let (kind, options) = rt.file_dialog().expect("native file picker");
        assert_eq!(kind, rune::FileDialogKind::Open);
        assert_eq!(options.filters.len(), 1, "images only");
        let path = std::env::temp_dir().join("rotion-cover.png");
        rt.resolve_file_dialog(Some(path.clone())).unwrap();
        rt.frame(0.02);
        assert!(rt.state.editor.cover_picker.is_none());
        assert!(rt.state.editor.effects.iter().any(|e| matches!(
            e,
            crate::EditorEffect::UploadCover { page_id, path: chosen } if page_id == "page" && chosen == &path
        )));
    }

    #[test]
    fn cover_scrolls_with_the_page() {
        let mut state = page_with(json!({"page_cover": "/images/page-cover/solid_red.png"}));
        // Enough blocks below to scroll.
        let ids: Vec<String> = (0..40).map(|i| format!("row-{i}")).collect();
        let refs: Vec<serde_json::Value> = ids.iter().map(|id| json!(id)).collect();
        if let Some(record) = state.records.get("block", "page").cloned() {
            let mut value = record.value.clone();
            value["content"] = json!(refs);
            state.records.insert(Pointer::block("page", "space"), Record::new(value, None));
        }
        for id in &ids {
            let mut text = CrdtText::empty();
            text.insert_text(&ClientId::new(), 0, "Row text").unwrap();
            state.records.insert(
                Pointer::block(id.as_str(), "space"),
                Record::new(
                    json!({"id":id,"type":"text","space_id":"space","parent_id":"page","parent_table":"block","alive":true,"properties":{"title":[["Row text"]]},"content":[],"crdt_data":text.to_data(),"crdt_format_version":1}),
                    None,
                ),
            );
        }
        let mut rt = runtime(state);
        let before = rt.presented("page-cover-image").expect("cover mounted").0;
        rt.set_wheel_glide(false);
        rt.wheel(500.0, 300.0, -180.0);
        rt.frame(0.05);
        rt.wheel(500.0, 300.0, -180.0);
        for _ in 0..4 {
            rt.frame(0.05);
        }
        let after = rt.presented("page-cover-image").map(|(rect, _)| rect);
        assert!(after.is_none_or(|rect| rect[1] < before[1] - 50.0), "the cover moves up with the page: {before:?} → {after:?}");
    }

    #[test]
    fn read_only_shows_the_cover_without_controls_or_add() {
        let mut state = page_with(json!({"page_cover": "/images/page-cover/solid_red.png"}));
        state.env.read_only = true;
        let rt = runtime(state);
        assert!(rt.find("page-cover-image").is_some());
        assert!(rt.find("page-cover-controls").is_none());
        assert!(rt.find("cover-picker").is_none());
        assert!(rt.find("page-add-cover").is_none());
        assert!(rt.find("page-add-icon").is_none());
    }

    #[test]
    fn default_position_is_sixty_percent_from_the_top() {
        assert_eq!(cover_position(&serde_json::json!({})), 0.4);
        let geometry = cover_geometry([1000.0, 300.0], [1600.0, 900.0], 0.4);
        // 1000/1600 = 0.625 → drawn 1000×562.5, overflow 262.5; 60% from the top shows 60% of the overflow above the frame.
        assert!((geometry.rect[2] - 1000.0).abs() < 0.01);
        assert!((geometry.rect[3] - 562.5).abs() < 0.01);
        assert!((geometry.overflow - 262.5).abs() < 0.01);
        assert!((geometry.rect[1] - (300.0 - 562.5) * 0.6).abs() < 0.01);
        assert_eq!(cover_position(&serde_json::json!({"page_cover_position": 0.5})), 0.5);
        assert_eq!(cover_position(&serde_json::json!({"page_cover_position": 9})), 1.0);
        assert_eq!(cover_position(&serde_json::json!({"page_cover_position": -2})), 0.0);
        // 0 shows the bottom of the picture, 1 the top.
        assert_eq!(cover_geometry([1000.0, 300.0], [1600.0, 900.0], 0.0).rect[1], 300.0 - 562.5);
        assert_eq!(cover_geometry([1000.0, 300.0], [1600.0, 900.0], 1.0).rect[1], 0.0);
    }

    #[test]
    fn cover_height_is_thirty_percent_of_the_window_not_only_the_page_panel() {
        // Like the app shell: a 48 pt header above the editor, inside a 900 pt window.
        fn window_view(s: &State, cx: &mut rune::Cx<State>) -> El {
            col()
                .key("root")
                .w_full()
                .h_full()
                .child(el().w_full().h(48.0))
                .child(col().grow(1.0).min_h(0.0).child(view(s, cx)))
        }
        let state = page_with(json!({"page_cover": "/images/page-cover/solid_red.png"}));
        let mut rt = rune::Runtime::new(state, window_view, (1000.0, 900.0), Env::new(false, 1.0));
        for _ in 0..3 {
            rt.frame(0.02);
        }
        let rect = rt.presented("page-cover-image").expect("cover mounted").0;
        assert!((rect[3] - 270.0).abs() < 0.5, "cover height {} should be 30% of the 900 pt window", rect[3]);
    }

    #[test]
    fn geometry_covers_a_portrait_picture() {
        // scale = max(1000/600, 300/900) = 1.6667 → drawn 1000×1500, vertically overflowing by 1200.
        let geometry = cover_geometry([1000.0, 300.0], [600.0, 900.0], 0.5);
        assert!((geometry.rect[2] - 1000.0).abs() < 0.01);
        assert!((geometry.rect[3] - 1500.0).abs() < 0.01);
        assert!((geometry.overflow - 1200.0).abs() < 0.01);
    }

    #[test]
    fn dragging_moves_proportionally_to_overflow() {
        // Dragging down 52.5 pt (20% of 262.5) increases the position by 0.2.
        assert!((dragged_position(0.4, 52.5, 262.5) - 0.6).abs() < 0.001);
        assert!((dragged_position(0.4, -52.5, 262.5) - 0.2).abs() < 0.001);
        assert_eq!(dragged_position(0.4, 999.0, 262.5), 1.0);
        assert_eq!(dragged_position(0.4, -999.0, 262.5), 0.0);
        assert_eq!(dragged_position(0.4, 80.0, 0.0), 0.4, "no overflow: dragging does nothing");
        assert_eq!(cover_height(875.0), 262.5);
        assert_eq!(cover_height(200.0), 120.0);
        assert_eq!(cover_decode_side(1100.0), 1280.0);
        assert_eq!(cover_decode_side(4000.0), 1440.0);
        assert_eq!(cover_decode_side(100.0), 256.0);
    }

    #[test]
    fn gallery_has_the_required_sections_and_covers() {
        let sections: Vec<&str> = GALLERY.iter().map(|i| i.section).fold(Vec::new(), |mut out, s| {
            if !out.contains(&s) {
                out.push(s);
            }
            out
        });
        assert_eq!(sections, ["Color & Gradient", "Texturelabs", "NASA / Webb", "Museum"]);
        for path in [
            "/images/page-cover/solid_red.png",
            "/images/page-cover/gradients_2.png",
            "/images/page-cover/texturelabs_glass_132S.jpg",
            "/images/page-cover/webb1.jpg",
            "/images/page-cover/met_klimt_1912.jpg",
        ] {
            assert!(GALLERY.iter().any(|i| i.path == path), "missing {path}");
        }
        assert!(GALLERY.iter().any(|i| i.path == random_gallery_path(1.5)));
    }
}
