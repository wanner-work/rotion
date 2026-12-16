//! The page content area adapter between the app shell and notion-editor.
//!
//! The editor contract (docs/editor-contract.md) owns everything inside the
//! page content area. EDITOR below flips between the real editor view and
//! the temporary read-only layout renderer; the signatures on both sides
//! are exactly the contract's, so this is a one-line switch.

use crate::state::AppState;
use crate::tabs::Location;
use notion_ui::{EditorMetrics, Pal, TextStyles, icons, widgets};
use rune::{Color, Cx, El, Span, col, el, rich, row, text};

/// Use the real notion-editor page view. The editor crate is being built in
/// parallel; its stub renders an empty column, so until it lands the
/// read-only renderer below keeps pages visible.
const EDITOR: bool = true;

/// The page content area for the active tab: the editor (or the fallback
/// renderer) plus nothing else; breadcrumbs live in the shell's page header.
pub fn page_view(s: &AppState, cx: &mut Cx<AppState>, pal: &'static Pal) -> El {
    let Some(tab) = s.tabs.active_tab() else { return empty(pal) };
    let Some(entry) = tab.current() else {
        return empty_tab(pal);
    };
    let page_id = entry.location.page_id();
    let missing_block = s.records.get("block", page_id).is_none();
    let missing_db = matches!(&entry.location, Location::Db(_)) && s.db.get(page_id).is_some_and(|db| db.rows.is_empty());
    if missing_block || missing_db {
        if let Some(error) = s.page_errors.get(page_id) {
            let id = page_id.to_owned();
            return col().w_full().h_full().center().gap(10.0)
                .child(text(error.clone()).font(TextStyles::CHROME).color(pal.text_muted))
                .child(row().h(32.0).px(12.0).center().radius(6.0).hover_fill(pal.hover)
                    .role("button").label("Retry").focusable(true).press_on_return()
                    .cursor(rune::Cursor::Pointer).on_press_tx(move |s: &mut AppState, tx| {
                        s.page_errors.remove(&id);
                        s.db.remove(&id);
                        s.open_current_page(tx);
                        tx.instant();
                    }).child(text("Retry").font(TextStyles::CHROME_MEDIUM).color(pal.text)));
        }
        if missing_block || s.db.get(page_id).is_some_and(|db| db.loading) { return loading(pal); }
    }
    match &entry.location {
        Location::Page(page_id) => {
            if EDITOR {
                let records = &*s.records;
                let ctx = s.edit_context();
                let env = notion_editor::EditorEnv {
                    ctx: &ctx,
                    toggles_open: &s.toggles_open,
                    read_only: s.editor_read_only(),
                };
                INLINE_PAL.with(|cell| cell.set(Some(pal)));
                tab.editor.view_with_hooks(records, &env, pal, cx, AppState::editor_lens, notion_editor::EditorHooks {
                    embed: Some(inline_db),
                    properties: Some(entry_properties),
                    icon: Some(crate::icon_view::editor_image),
                    image: Some(crate::image_blocks::editor_image),
                    file: Some(crate::file_blocks::editor_file),
                    cover: Some(crate::covers::editor_cover),
                    menus_at_root: true,
                })
            } else {
                fallback_page(s, page_id, pal)
            }
        }
        Location::Db(block_id) => db_page(s, block_id, pal),
    }
}

thread_local! {
    /// The palette of the frame being built, for the editor's inline-database embed hook
    /// (a plain fn pointer cannot capture it).
    static INLINE_PAL: std::cell::Cell<Option<&'static Pal>> = const { std::cell::Cell::new(None) };
}

/// Editor header hook for database entry pages opened in normal tabs.
pub fn entry_properties(s: &AppState, page_id: &str) -> Option<El> {
    let pal = INLINE_PAL.with(|cell| cell.get())?;
    crate::db::properties::page_properties(s, page_id, pal)
}

/// A full-page database page: optional cover, page icon before the title, collection
/// description, then the database views. Covers and icons use the same host image path as
/// regular pages.
fn db_page(s: &AppState, block_id: &str, pal: &'static Pal) -> El {
    let fallback_w = s.tabs.active_tab().map_or(900.0, |tab| tab.editor.viewport_width());
    let fallback_w = if fallback_w > 1.0 { fallback_w } else { 900.0 };
    let [viewport_w, viewport_h] = rune::memo::layout_with("db-page", |rect| [rect[2], rect[3]])
        .filter(|[w, h]| *w > 1.0 && *h > 1.0)
        .unwrap_or([fallback_w, 840.0]);
    let block_format = s
        .records
        .get("block", block_id)
        .map(|record| record.value["format"].clone())
        .unwrap_or(serde_json::Value::Null);
    let collection = crate::db::collection_id(&s.records, block_id)
        .and_then(|id| s.records.get("collection", &id).map(|record| record.value.clone()));
    let nonempty = |value: Option<&str>| {
        value
            .map(str::trim)
            .filter(|value| !value.is_empty())
            .map(str::to_owned)
    };
    let cover = nonempty(block_format["page_cover"].as_str())
        .or_else(|| nonempty(collection.as_ref().and_then(|c| c["cover"].as_str())));
    let icon = nonempty(block_format["page_icon"].as_str())
        .or_else(|| nonempty(collection.as_ref().and_then(|c| c["icon"].as_str())));
    let description = collection
        .as_ref()
        .and_then(|c| rich_text(&c["description"]))
        .or_else(|| {
            s.records.get("block", block_id).and_then(|record| {
                rich_text(&record.value["properties"]["description"])
                    .or_else(|| rich_text(&record.value["format"]["description"]))
            })
        });

    let mut header = col().w_full().px(EditorMetrics::SIDE_PADDING).pb(12.0);
    match (&cover, &icon) {
        (Some(_), Some(_)) => header = header.mt(-41.0),
        (Some(_), None) => header = header.pt(40.0),
        (None, Some(_)) => header = header.pt(48.0),
        (None, None) => header = header.pt(48.0),
    }
    if let Some(icon) = &icon {
        header = header.child(db_page_icon(s, icon, block_id, pal)).child(el().h(10.0));
    }
    header = header.child(db_title_without_icon(s, block_id, pal, 32.0));
    if let Some(description) = description {
        header = header.child(
            col()
                .key("db-description")
                .w_full()
                .max_w(EditorMetrics::CONTENT_MAX_WIDTH)
                .mt(8.0)
                .child(text(description).font(TextStyles::BODY).color(pal.text).wrap()),
        );
    }

    let mut page = col().key("db-page").w_full().h_full();
    if let Some(cover) = &cover {
        let position = notion_editor::cover_position(&block_format);
        page = page.child(db_cover(s, block_id, cover, position, pal, viewport_w, notion_editor::cover_height(viewport_h)));
    }
    page
        .child(header)
        .child(crate::db::view::db_view(s, block_id, pal).grow(1.0))
}

/// Plain text from a Notion rich-text array (or a plain string).
fn rich_text(value: &serde_json::Value) -> Option<String> {
    let text = match value {
        serde_json::Value::String(text) => text.clone(),
        serde_json::Value::Array(segments) => segments
            .iter()
            .filter_map(|segment| {
                segment.as_str().or_else(|| segment.get(0).and_then(serde_json::Value::as_str))
            })
            .collect::<String>(),
        _ => String::new(),
    };
    (!text.trim().is_empty()).then_some(text)
}

/// The 78 pt database page icon, emoji or Notion image/icon, like a regular page header.
fn db_page_icon(s: &AppState, icon: &str, block_id: &str, pal: &'static Pal) -> El {
    const SIZE: f32 = 78.0;
    let emoji = !icon.starts_with("https://")
        && !icon.starts_with("http://")
        && !icon.starts_with("/icons/")
        && !icon.starts_with("attachment:");
    let content = if emoji {
        text(icon.to_owned())
            .font(rune::TextStyle::new(SIZE, 400.0).lh(SIZE * 1.1))
            .color(pal.text)
    } else {
        crate::icon_view::page(s, Some(icon), block_id, pal, SIZE)
    };
    row().key("db-page-icon").size(SIZE, SIZE).center().child(content)
}

/// The full-width database page cover, cropped like a regular page cover.
fn db_cover(
    s: &AppState,
    block_id: &str,
    source: &str,
    position: f32,
    pal: &'static Pal,
    width: f32,
    height: f32,
) -> El {
    let width = width.max(1.0);
    let side = ((width / 256.0).ceil() * 256.0).clamp(256.0, 1440.0);
    let picture = crate::covers::editor_cover(s, block_id, source, side);
    let frame = el().key("db-page-cover-image").size(width, height);
    let frame = match picture {
        notion_editor::HostImage::Ready(image) => {
            let [iw, ih] = image
                .intrinsic_size()
                .filter(|[w, h]| *w > 0.0 && *h > 0.0)
                .unwrap_or([16.0, 9.0]);
            let scale = (width / iw).max(height / ih);
            let (dw, dh) = (iw * scale, ih * scale);
            let rect = [(width - dw) * 0.5, (height - dh) * (1.0 - position), dw, dh];
            frame.pixels_wrap(image.pixels(), rect, rune::PixelsWrap::Extend).clip_soft(0.0)
        }
        notion_editor::HostImage::Loading | notion_editor::HostImage::Failed => frame.fill(pal.hover),
    };
    col().key("db-page-cover").w_full().child(frame)
}

/// Database title like Notion: the database icon and collection name (database blocks
/// carry no title of their own; a custom block title wins when present).
fn db_title(s: &AppState, block_id: &str, pal: &'static Pal, size: f32) -> El {
    db_title_with_icon(s, block_id, pal, size, true)
}

/// A database title without the inline icon, for full-page headers that already show a
/// dedicated page icon above the title.
fn db_title_without_icon(s: &AppState, block_id: &str, pal: &'static Pal, size: f32) -> El {
    db_title_with_icon(s, block_id, pal, size, false)
}

fn db_title_with_icon(s: &AppState, block_id: &str, pal: &'static Pal, size: f32, show_icon: bool) -> El {
    let name = s.records.display_title(block_id);
    let name = if name.is_empty() { "New page".to_owned() } else { name };
    let icon = crate::db::collection_icon(&s.records, block_id).filter(|_| show_icon);
    let icon = icon.map(|icon| {
        let emoji = icon.chars().any(|c| (c as u32) >= 0x2000) && !icon.chars().any(char::is_whitespace);
        if emoji {
            text(icon)
                .font(rune::TextStyle::new(size * 0.95, 400.0).lh(size * 1.25))
                .color(pal.text)
        } else {
            crate::icon_view::page(s, Some(&icon), block_id, pal, size)
        }
    });
    row()
        .w_full()
        .gap(10.0)
        .center_y()
        .children(icon)
        .child(
            text(name)
                .font(rune::TextStyle::new(size, 700.0).lh(size * 1.25))
                .color(pal.text),
        )
}

/// Inline database (`collection_view` block inside a page): the same table view as a
/// full-page database, with the database title above it, as in Notion. Top-level inline
/// databases may use the page's full width (beyond the text column) and scroll sideways.
fn inline_db(s: &AppState, block_id: &str) -> Option<El> {
    let pal = INLINE_PAL.with(|cell| cell.get())?;
    let hide_title = s
        .records
        .get("block", block_id)
        .is_some_and(|r| r.value["format"]["hide_inline_collection_name"].as_bool() == Some(true));
    let content = col()
        .w_full()
        .gap(6.0)
        .children((!hide_title).then(|| db_title(s, block_id, pal, 20.0)))
        .child(crate::db::view::db_view_inline(s, block_id, pal));
    let page_id = s.current_page().unwrap_or_default();
    let top_level = s.records.get("block", block_id).is_some_and(|record| {
        record.value["parent_id"].as_str() == Some(page_id)
            && record.value["parent_table"].as_str().is_none_or(|table| table == "block")
    });
    let viewport = s.tabs.active_tab().map_or(0.0, |tab| tab.editor.viewport_width());
    if !top_level || viewport <= 0.0 {
        return Some(content);
    }
    let column = notion_editor::page_content_width(&s.records, page_id, viewport);
    let full = (viewport - 2.0 * EditorMetrics::SIDE_PADDING).max(column);
    let extra = full - column;
    if extra <= 0.5 {
        Some(content)
    } else {
        Some(content.ml(-extra / 2.0).w(full).min_w(full))
    }
}

fn loading(pal: &'static Pal) -> El {
    let bar = |width, height, key| crate::loading::skeleton(width, height, pal.hover, key);
    col().key("page-loading").transition(rune::Transition::opacity()).w_full().h_full().px(80.0).pt(100.0).child(
        col().w_full().max_w(600.0).gap(14.0)
            .child(bar(260.0, 28.0, "load-title")).child(row().h(12.0))
            .child(bar(520.0, 12.0, "load-line-1")).child(bar(470.0, 12.0, "load-line-2"))
            .child(bar(500.0, 12.0, "load-line-3")).child(bar(350.0, 12.0, "load-line-4")).child(bar(420.0, 12.0, "load-line-5"))
    )
}

fn empty(pal: &'static Pal) -> El {
    col().w_full().h_full().fill(pal.bg)
}

/// Nothing open: a large arrow toward the sidebar and what to do next.
fn empty_tab(pal: &'static Pal) -> El {
    col().key("empty-tab").w_full().h_full().center().child(
        col()
            .gap(14.0)
            .center()
            .child(notion_ui::icons::ic(&notion_ui::icons::ARROW_LEFT, 56.0, pal.text_faint))
            .child(
                text("Open a page from the sidebar or create a new one")
                    .font(TextStyles::CHROME_LARGE)
                    .color(pal.text_muted),
            )
            .child(
                text("Press ⌘K to search")
                    .font(TextStyles::CHROME)
                    .color(pal.text_faint),
            ),
    )
}

// ----------------------------------------------------------------------
// The temporary read-only layout renderer (P1): title plus blocks from the
// record map, virtualised, Notion metrics.
// ----------------------------------------------------------------------

/// One flattened block row for the virtual list.
#[derive(Clone)]
pub struct FlatBlock {
    pub id: String,
    pub depth: usize,
    /// Derived list number for numbered_list rows.
    pub number: Option<u32>,
}

/// The page blocks of the active tab, flattened for the virtual list.
/// Recomputed per frame (cheap: only mounted rows build elements).
pub fn flattened_blocks(s: &AppState) -> Vec<FlatBlock> {
    let Some(page_id) = s.current_page().map(str::to_owned) else {
        return Vec::new();
    };
    let mut out = Vec::new();
    if let Some(page) = s.records.get("block", &page_id) {
        for child in page.value["content"].as_array().into_iter().flatten() {
            let Some(id) = child.as_str() else { continue };
            flatten_into(s, id, 0, &mut out);
        }
    }
    out
}

fn flatten_into(s: &AppState, id: &str, depth: usize, out: &mut Vec<FlatBlock>) {
    let Some(record) = s.records.get("block", id) else { return };
    if !record.value["alive"].as_bool().unwrap_or(true) {
        return;
    }
    let kind = record.value["type"].as_str().unwrap_or_default().to_owned();
    // Numbered-list runs share a counter per depth.
    let number = numbered(s, id, depth, kind.as_str());
    out.push(FlatBlock { id: id.to_owned(), depth, number });
    let descend = (kind == "toggle" && s.toggles_open.contains(id))
        || matches!(kind.as_str(), "column_list" | "synced_block");
    if descend {
        for child in record.value["content"].as_array().into_iter().flatten() {
            let Some(child_id) = child.as_str() else { continue };
            flatten_into(s, child_id, depth + 1, out);
        }
    }
}

fn numbered(s: &AppState, id: &str, _depth: usize, kind: &str) -> Option<u32> {
    if kind != "numbered_list" {
        return None;
    }
    let Some(record) = s.records.get("block", id) else { return Some(1) };
    let Some(parent_id) = record.value["parent_id"].as_str().map(str::to_owned) else { return Some(1) };
    let Some(parent) = s.records.get("block", &parent_id) else { return Some(1) };
    let mut number = 1u32;
    for sibling in parent.value["content"].as_array().into_iter().flatten() {
        let Some(sibling_id) = sibling.as_str() else { continue };
        if sibling_id == id {
            return Some(number);
        }
        let is_list = s
            .records
            .get("block", sibling_id)
            .is_some_and(|record| record.value["type"].as_str() == Some("numbered_list"));
        if is_list {
            number += 1;
        } else {
            number = 1;
        }
    }
    Some(number)
}

fn fallback_page(s: &AppState, page_id: &str, pal: &'static Pal) -> El {
    let Some(page) = s.records.get("block", page_id) else {
        return col().w_full().h_full().fill(pal.bg).center().child(
            text("Loading…").font(TextStyles::CHROME).color(pal.text_faint),
        );
    };
    let title = plain(&page.value);
    let title = if title.is_empty() { "New page".to_owned() } else { title };
    let icon = page
        .value
        .get("format")
        .and_then(|format| format["page_icon"].as_str())
        .map(str::to_owned);

    let blocks = s.flattened.clone();
    let block_count = blocks.len();
    let viewport = s.tabs.active_tab().map_or(0.0, |tab| tab.editor.viewport_width());
    let content_width = notion_editor::page_content_width(&s.records, page_id, viewport);

    let title_area = col()
        .key("page-title")
        .w_full()
        .pt(EditorMetrics::TITLE_TOP_PADDING)
        .pb(8.0)
        .gap(6.0)
        .children(icon.map(|icon| text(icon).font(TextStyles::TITLE).color(pal.text).w_fit()))
        .child(
            text(title)
                .key("page-title-text")
                .font(TextStyles::TITLE)
                .color(pal.text)
                .wrap(),
        );

    col()
        .key("page-scroll")
        .w_full()
        .grow(1.0)
        .min_h(0.0)
        .fill(pal.bg)
        .scroll(rune::ScrollSpec { stick_bottom: false })
        // Fade the top/bottom edge only while content is hidden behind it (like the sidebar).
        .scroll_edge_fade(24.0)
        .child(
            col()
                .w_full()
                .px(EditorMetrics::SIDE_PADDING)
                .pb(96.0)
                .items_center()
                .child(
                    col()
                        .key("page-column")
                        .w_full()
                        .max_w(content_width)
                        .gap(4.0)
                        .child(title_area)
                        .child(
                            col()
                                .key("page-blocks")
                                .w_full()
                                .grow(1.0)
                                .min_h(0.0)
                                .growth(rune::GrowthSpec::default())
                                .virtual_rows(
                                    block_count,
                                    30.0,
                                    |s: &AppState, index| s.flattened[index].id.as_str().into(),
                                    move |s: &AppState, index| block_view(s, &s.flattened[index], pal),
                                ),
                        ),
                ),
        )
}

/// One block row. Memoised on (record version, theme, toggle state, depth).
fn block_view(s: &AppState, block: &FlatBlock, pal: &'static Pal) -> El {
    let id = block.id.as_str();
    let record = s.records.get("block", id);
    let open = s.toggles_open.contains(id);
    let version = record.map(|record| record.version).unwrap_or(0);
    let dark = pal.dark;
    let depth = block.depth;
    let number = block.number;
    let owned = id.to_owned();
    rune::memo(
        format!("pb-{id}"),
        (version, dark, open, depth, number),
        move || {
            let Some(record) = s.records.get("block", &owned) else {
                return loading_row(pal);
            };
            let value = &record.value;
            let kind = value["type"].as_str().unwrap_or_default().to_owned();
            let indent = EditorMetrics::LIST_INDENT * depth as f32;
            let base = col().w_full().pl(indent);
            let row = match kind.as_str() {
                "text" => text_row(value, TextStyles::BODY, pal, " "),
                "header" => text_row(value, TextStyles::H1, pal, "Heading 1")
                    .pt(30.0)
                    .pb(4.0),
                "sub_header" => text_row(value, TextStyles::H2, pal, "Heading 2")
                    .pt(26.0)
                    .pb(2.0),
                "sub_sub_header" => text_row(value, TextStyles::H3, pal, "Heading 3")
                    .pt(22.0)
                    .pb(2.0),
                "header_4" => text_row(value, TextStyles::H4, pal, "Heading 4")
                    .pt(18.0)
                    .pb(2.0),
                "bulleted_list" => marker_row(bullet_marker(pal), value, pal),
                "numbered_list" => {
                    let label = match number {
                        Some(1) => "1.".to_owned(),
                        Some(2) => "a.".to_owned(),
                        Some(3) => "i.".to_owned(),
                        Some(n) => format!("{n}."),
                        None => "1.".to_owned(),
                    };
                    marker_row(number_marker(&label, pal), value, pal)
                }
                "to_do" => {
                    let checked = value["properties"]["checked"][0][0].as_str() == Some("Yes");
                    marker_row(marker_box(widgets::checkbox(pal, checked, 16.0)), value, pal)
                }
                "toggle" => marker_row(
                    marker_box(icons::ic(
                        if open { &icons::CHEVRON_DOWN } else { &icons::CHEVRON_RIGHT },
                        14.0,
                        pal.text_muted,
                    )),
                    value,
                    pal,
                ),
                "quote" => col()
                    .w_full()
                    .pl(EditorMetrics::QUOTE_PADDING_LEFT)
                    .border_sides([EditorMetrics::QUOTE_BORDER, 0.0, 0.0, 0.0], pal.border)
                    .child(text_row(value, TextStyles::QUOTE, pal, "Empty quote")),
                "callout" => {
                    let emoji = value["format"]["page_icon"].as_str().unwrap_or("💡");
                    row()
                        .w_full()
                        .py(EditorMetrics::CALLOUT_PADDING)
                        .px(12.0)
                        .gap(8.0)
                        .radius(4.0)
                        .fill(pal.hover)
                        .child(text(emoji).font(TextStyles::BODY).color(pal.text))
                        .child(text_row(value, TextStyles::CALLOUT, pal, " "))
                }
                "code" => col()
                    .w_full()
                    .px(EditorMetrics::CODE_PADDING_X)
                    .py(EditorMetrics::CODE_PADDING_Y)
                    .radius(4.0)
                    .fill(pal.surface)
                    .child(text(plain(value)).font(TextStyles::CODE).color(pal.text).wrap()),
                "divider" => col()
                    .w_full()
                    .py(EditorMetrics::DIVIDER_HEIGHT / 2.0)
                    .child(row().w_full().h(1.0).fill(pal.border)),
                "page" | "collection_view_page" => child_page_row(value, pal, &owned),
                "collection_view" => db_card(s, value, pal, &owned),
                other => placeholder_row(pal, &format!("Unsupported block ({other})")),
            };
            base.child(row)
        },
    )
}

fn plain(value: &serde_json::Value) -> String {
    value["properties"]["title"]
        .as_array()
        .map(|segments| {
            segments
                .iter()
                .filter_map(|segment| segment[0].as_str())
                .collect::<String>()
        })
        .unwrap_or_default()
}

/// Rich text from the legacy properties.title, Notion colors mapped
/// through the palette. Shows Notion placeholders for empty blocks.
fn text_row(value: &serde_json::Value, style: rune::TextStyle, pal: &'static Pal, placeholder: &str) -> El {
    let segments = notion_model::parse_segments(&value["properties"]["title"]);
    if segments.iter().all(|segment| segment.text.is_empty()) {
        let shown = if placeholder.is_empty() { " " } else { placeholder };
        return text(shown).font(style).color(pal.text_faint).wrap();
    }
    let mut content = String::new();
    let mut spans: Vec<Span> = Vec::new();
    for segment in &segments {
        let start = content.len();
        content.push_str(&segment.text);
        let end = content.len();
        if start == end {
            continue;
        }
        let mut span = Span::new(start, end);
        let mut color: Option<Color> = None;
        for mark in &segment.marks {
            match mark {
                notion_model::Mark::Bold => span.weight = Some(600.0),
                notion_model::Mark::Italic => span.italic = true,
                notion_model::Mark::Code => {
                    span.mono = true;
                    span.bg = Some(pal.hover);
                    span.bg_pad = 2.0;
                }
                notion_model::Mark::Color(name) => color = Some(pal.notion_color(name)),
                notion_model::Mark::Underline => span.underline = Some(pal.text),
                notion_model::Mark::Link(_) => span.underline = Some(pal.accent),
                _ => {}
            }
        }
        span.color = color;
        spans.push(span);
    }
    rich(content, spans).font(style).color(pal.text).wrap()
}

/// A fixed marker cell, as wide as the list marker column.
fn marker_box(child: El) -> El {
    row()
        .w(EditorMetrics::MARKER_WIDTH - 6.0)
        .h(24.0)
        .center()
        .child(child)
}

/// A bullet: Notion's small filled disc, drawn rather than typed.
fn bullet_marker(pal: &'static Pal) -> El {
    marker_box(el().size(5.0, 5.0).radius(2.5).fill(pal.text_muted))
}

fn number_marker(label: &str, pal: &'static Pal) -> El {
    marker_box(text(label).font(TextStyles::BODY).color(pal.text_muted))
}

/// A list row with its marker column.
fn marker_row(marker: El, value: &serde_json::Value, pal: &'static Pal) -> El {
    let body = text_row(value, TextStyles::BODY, pal, "");
    row()
        .w_full()
        .gap(4.0)
        .items_start()
        .child(marker)
        .child(body.grow(1.0))
}

/// A child page row: clickable.
fn child_page_row(value: &serde_json::Value, pal: &'static Pal, id: &str) -> El {
    let title = plain(value);
    let title = if title.is_empty() { "New page".to_owned() } else { title };
    let icon = value["format"]["page_icon"].as_str().map(str::to_owned);
    let owned = id.to_owned();
    row()
        .w_full()
        .h(30.0)
        .gap(8.0)
        .center_y()
        .radius(4.0)
        .hover_fill(pal.hover)
        .cursor(rune::Cursor::Pointer)
        .cursor(rune::Cursor::Pointer).on_press_tx(move |s: &mut AppState, tx| {
            s.open_location(Location::Page(owned.clone()), tx.mods().cmd, tx);
        })
        .on_middle_press({
            let owned = id.to_owned();
            move |s: &mut AppState, tx| s.open_location_background(Location::Page(owned.clone()), tx)
        })
        .child(match icon {
            Some(icon) => text(icon).font(TextStyles::BODY).color(pal.text),
            None => icons::ic(&icons::FILE_TEXT, 16.0, pal.text_muted),
        })
        .child(
            text(title)
                .font(TextStyles::BODY)
                .color(pal.text)
                .truncate()
                .grow(1.0),
        )
}

/// An inline database: a card that opens as a full page.
fn db_card(s: &AppState, value: &serde_json::Value, pal: &'static Pal, id: &str) -> El {
    let collection_id = value["collection_id"].as_str().unwrap_or_default().to_owned();
    let name = s
        .records
        .get("collection", &collection_id)
        .map(|collection| plain(&collection.value))
        .unwrap_or_default();
    let name = if name.is_empty() { "Database".to_owned() } else { name };
    let owned = id.to_owned();
    row()
        .w_full()
        .py(12.0)
        .px(14.0)
        .gap(10.0)
        .center_y()
        .radius(6.0)
        .border(1.0, pal.border)
        .fill(pal.surface)
        .hover_fill(pal.hover)
        .cursor(rune::Cursor::Pointer)
        .cursor(rune::Cursor::Pointer).on_press_tx(move |s: &mut AppState, tx| {
            s.open_location(Location::Db(owned.clone()), tx.mods().cmd, tx);
        })
        .on_middle_press({
            let owned = id.to_owned();
            move |s: &mut AppState, tx| s.open_location_background(Location::Db(owned.clone()), tx)
        })
        .child(icons::ic(&icons::DATABASE, 16.0, pal.text_muted))
        .child(
            text(name)
                .font(TextStyles::CHROME_MEDIUM)
                .color(pal.text)
                .truncate()
                .grow(1.0),
        )
        .child(text("Open").font(TextStyles::CHROME_SMALL).color(pal.accent))
}

fn placeholder_row(pal: &'static Pal, label: &str) -> El {
    row().w_full().py(6.0).child(
        text(label)
            .font(TextStyles::CHROME_SMALL)
            .color(pal.text_faint)
            .radius(4.0)
            .border(1.0, pal.border)
            .px(8.0)
            .py(4.0)
            .w_fit(),
    )
}

fn loading_row(pal: &'static Pal) -> El {
    row().w_full().py(4.0).child(text("Loading…").font(TextStyles::BODY).color(pal.text_faint))
}




#[cfg(test)]
mod page_header_tests {
    use super::*;
    use serde_json::json;

    fn db_scene() -> rune::Runtime<AppState> {
        let mut s = AppState::default();
        crate::db::views_scene::install(&mut s, "timeline", false);
        s.records
            .apply_operations(&[
                notion_model::Operation::update(
                    notion_model::Pointer::new("block", "db-pt", None),
                    json!({
                        "type": "collection_view_page",
                        "format": {
                            "page_icon": "🗺️",
                            "page_cover": "/images/page-cover/gradients_2.png",
                            "page_cover_position": 0.5
                        }
                    }),
                ),
                notion_model::Operation::update(
                    notion_model::Pointer::new("collection", "col-pt", None),
                    json!({
                        "description": [["Alle Projekte der Gipfel-App – von der Idee bis zum Launch."]]
                    }),
                ),
            ])
            .unwrap();
        crate::flows::set_tab_location(&mut s, Location::Db("db-pt".into()));
        let mut rt = rune::Runtime::new(s, crate::shell::root_view, (1440.0, 900.0), rune::Env::new(true, 1.0));
        for _ in 0..3 {
            rt.frame(0.05);
        }
        rt
    }

    #[test]
    fn full_page_database_header_shows_cover_icon_and_description() {
        let rt = db_scene();
        assert!(rt.find("db-page-cover").is_some(), "database page shows its cover");
        assert!(rt.find("db-page-icon").is_some(), "database page shows its icon");
        assert!(rt.find("db-description").is_some(), "database page shows its description");
        let elements = rt.elements();
        assert!(elements.iter().any(|element| element.text.as_deref() == Some("🗺️")));
        assert!(elements.iter().any(|element| {
            element.text.as_deref() == Some("Alle Projekte der Gipfel-App – von der Idee bis zum Launch.")
        }));
    }

    #[test]
    fn database_page_without_header_extras_renders_only_the_title() {
        let mut s = AppState::default();
        crate::db::views_scene::install(&mut s, "timeline", false);
        crate::flows::set_tab_location(&mut s, Location::Db("db-pt".into()));
        let mut rt = rune::Runtime::new(s, crate::shell::root_view, (1440.0, 900.0), rune::Env::new(true, 1.0));
        for _ in 0..3 {
            rt.frame(0.05);
        }
        assert!(rt.find("db-page-cover").is_none());
        assert!(rt.find("db-page-icon").is_none());
        assert!(rt.find("db-description").is_none());
        assert!(rt.elements().iter().any(|element| element.text.as_deref() == Some("Project Tracker")));
    }
}
