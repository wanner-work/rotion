//! Shared look of every database view: the tinted frame with the white card inside it (the
//! table's look, also used by board columns, galleries, calendars, ...), and the small
//! building blocks the views share (row titles, property values, "New page" rows).
//!
//! Every view body gets a [`ViewCtx`] and returns one element that fills the width the
//! table would (the page's text column inline, the panel minus page margins full-page).

use super::{Cell, Column, ColumnKind, ViewKind};
use crate::state::AppState;
use crate::tabs::Location;
use notion_ui::{Pal, TextStyles as T, icons, widgets};
use rune::{Color, El, Span, col, rich, row, text};

/// Height of one table row (header, rows, "New page", "Load more").
pub const ROW_H: f32 = 36.0;
/// Inner horizontal padding of every cell, header cells included, so text lines up.
pub const CELL_PX: f32 = 12.0;
/// The body card sits this far inside the frame; the header is shifted by it too.
pub const CARD_INSET: f32 = 2.0;
/// Corner radius of the outer frame and of the cards inside it.
pub const FRAME_RADIUS: f32 = 10.0;
pub const CARD_RADIUS: f32 = 8.0;

/// What a view body needs to know about where it is drawn.
pub struct ViewCtx<'a> {
    /// The `collection_view` / `collection_view_page` block.
    pub block_id: &'a str,
    /// The shown view (`collection_view` record id).
    pub view_id: &'a str,
    pub kind: ViewKind,
    /// Element key prefix: several inline databases can share a page, so every key a view
    /// creates must start with it (`format!("{}gallery-card-{row}", ctx.kp)`).
    pub kp: &'a str,
    /// Embedded in a page (no own scroll area, no page margins) or a full database page.
    pub inline: bool,
    /// Page margin left and right of the body when full-page (0 inline).
    pub side: f32,
    pub pal: &'static Pal,
}

impl ViewCtx<'_> {
    /// An element key unique to this database: `ctx.key("board-col-High")`.
    pub fn key(&self, name: impl std::fmt::Display) -> String {
        format!("{}{name}", self.kp)
    }

    /// The view's database state (rows, groups, month, ...).
    pub fn state<'s>(&self, s: &'s AppState) -> Option<&'s super::DbState> {
        s.db.get(self.block_id)
    }

    /// Rows in display order (server order unless local edits need optimistic placement).
    pub fn rows(&self, s: &AppState) -> Vec<String> {
        match s.db.get(self.block_id) {
            Some(state) => super::sorted_rows(&s.records, state, self.block_id, self.view_id),
            None => Vec::new(),
        }
    }

    /// The view's format (`collection_view.format`).
    pub fn format(&self, s: &AppState) -> serde_json::Value {
        super::view_format(&s.records, self.view_id)
    }

    /// Whether the user may change the database.
    pub fn read_only(&self, s: &AppState) -> bool {
        s.read_only()
    }
}

/// The tinted outer frame every view sits in (same as the table's): rounded, hairline
/// border, light tint. Children go inside; pad them by [`CARD_INSET`] like the table.
pub fn frame(key: String, pal: &'static Pal) -> El {
    col()
        .key(key)
        .w_full()
        .radius(FRAME_RADIUS)
        .border(1.0, pal.table_frame_border)
        .fill(pal.table_frame_bg)
}

/// The white card inside the frame (the table's row card, a board card, a gallery card):
/// rounded, hairline border, soft shadow, clips its children.
pub fn card(key: String, pal: &'static Pal) -> El {
    col()
        .key(key)
        .radius(CARD_RADIUS)
        .border(1.0, pal.table_card_border)
        .fill(pal.table_card_bg)
        .shadow(1.0, 1.0, pal.table_card_shadow)
        .clip_rounded(CARD_RADIUS)
}

/// Wraps a view body like the table: page margins and bottom space when full-page, a
/// vertical scroll area filling the panel when full-page. `scroll_x` adds sideways
/// scrolling (wide boards, timelines) inline and full-page.
pub fn body(ctx: &ViewCtx, content: El, scroll_x: bool) -> El {
    let inner = col()
        .w_full()
        .px(ctx.side)
        .pb(if ctx.inline { 8.0 } else { 64.0 })
        .child(content);
    let base = col().key(ctx.key("db-body")).w_full();
    if ctx.inline {
        let base = base.child(inner);
        if scroll_x { base.scroll_x() } else { base }
    } else {
        let base = base.grow(1.0).min_h(0.0).child(inner);
        if scroll_x {
            base.scroll(rune::ScrollSpec { stick_bottom: false }).scroll_xy()
        } else {
            base.scroll(rune::ScrollSpec { stick_bottom: false })
        }
    }
}

/// A row's page icon (emoji, Notion icon or image; the page glyph without one).
pub fn row_icon(s: &AppState, row_id: &str, size: f32, pal: &'static Pal) -> El {
    crate::icon_view::page(
        s,
        s.records.get("block", row_id).and_then(|r| r.value["format"]["page_icon"].as_str()),
        row_id,
        pal,
        size,
    )
}

/// Whether the row has its own icon (views without one show no placeholder glyph).
pub fn has_icon(s: &AppState, row_id: &str) -> bool {
    s.records
        .get("block", row_id)
        .and_then(|r| r.value["format"]["page_icon"].as_str())
        .is_some_and(|icon| !icon.is_empty())
}

/// A row's title; empty rows stay empty like Notion (the page editor shows its own
/// placeholder while editing).
pub fn row_title(s: &AppState, row_id: &str) -> String {
    let title = super::row_title(&s.records, row_id);
    if title.trim().is_empty() { String::new() } else { title }
}

/// Make `el` open the row's page: click opens it (⌘-click in a new tab), middle click in
/// a background tab, Return when focused. Adds the pointer cursor and focus ring.
pub fn opens_row(el: El, row_id: &str, pal: &'static Pal) -> El {
    let open_page = row_id.to_owned();
    let background = row_id.to_owned();
    el.cursor(rune::Cursor::Pointer)
        .focusable(true)
        .press_on_return()
        .focus_ring(1.0, 1.0, pal.accent.alpha(0.36))
        .on_press_tx(move |s: &mut AppState, tx| {
            s.open_location(Location::Page(open_page.clone()), tx.mods().cmd, tx);
        })
        .on_middle_press(move |s: &mut AppState, tx| s.open_location_background(Location::Page(background.clone()), tx))
}

/// Right-click on `el` opens the row menu (open, delete) like table rows.
pub fn row_menu(el: El, row_id: &str, block_id: &str) -> El {
    let page = row_id.to_owned();
    let block = block_id.to_owned();
    el.on_secondary_press(move |s: &mut AppState, _, tx| {
        s.db_menu = Some(super::interactions::Menu { page: page.clone(), block: block.clone() });
        tx.instant();
    })
}

/// A URL as Notion shows it: scheme-less host in the primary colour and a dimmed path.
pub fn url_el(url: &str, style: rune::TextStyle, host_color: Color, path_color: Color) -> El {
    let short = super::format::shorten_url(url);
    let mut line = row().min_w(0.0).gap(0.0).center_y();
    if !short.host.is_empty() {
        line = line.child(text(short.host).font(style).color(host_color).truncate());
    }
    if !short.path.is_empty() {
        line = line.child(text(short.path).font(style).color(path_color).truncate());
    }
    line
}

/// Notion rich text segments rendered with their marks (bold, italic, code, colours, links).
pub fn rich_text_el(
    segments: &[notion_model::Segment],
    style: rune::TextStyle,
    pal: &'static Pal,
    color: Color,
    wrap: bool,
) -> El {
    let mut content = String::new();
    let mut spans: Vec<Span> = Vec::new();
    for segment in segments {
        let start = content.len();
        content.push_str(&segment.text);
        let end = content.len();
        if start == end {
            continue;
        }
        let mut span = Span::new(start, end);
        let mut text_color = None;
        for mark in &segment.marks {
            match mark {
                notion_model::Mark::Bold => span.weight = Some(600.0),
                notion_model::Mark::Italic => span.italic = true,
                notion_model::Mark::Underline => span.underline = Some(color),
                notion_model::Mark::Strikethrough => {}
                notion_model::Mark::Code => {
                    span.mono = true;
                    span.bg = Some(pal.hover);
                    span.bg_pad = 2.0;
                }
                notion_model::Mark::Color(name) => text_color = Some(pal.notion_color(name)),
                notion_model::Mark::Link(_) => span.underline = Some(pal.accent),
                _ => {}
            }
        }
        span.color = text_color;
        spans.push(span);
    }
    let base = if spans.is_empty() { text(content) } else { rich(content, spans) };
    let styled = base.font(style).color(color);
    if wrap { styled.wrap().grow(1.0).shrink().min_w(0.0) } else { styled.truncate() }
}

/// A status pill with Notion's coloured dot before the label.
pub fn status_pill(pal: &'static Pal, label: &str, name: &str) -> El {
    let colors = pal.color_pair(name);
    let bg = if colors.background.a == 0.0 { pal.hover } else { colors.background };
    row()
        .h(20.0)
        .px(7.0)
        .gap(5.0)
        .center_y()
        .w_fit()
        .radius(5.0)
        .fill(bg)
        .child(rune::el().size(8.0, 8.0).radius(4.0).fill(colors.text))
        .child(text(label).font(T::CHROME_SMALL).color(colors.text).truncate())
}

/// A round initial avatar for a person property.
pub fn avatar(name: &str, pal: &'static Pal, size: f32) -> El {
    let initial = name
        .trim()
        .chars()
        .find(|ch| ch.is_alphanumeric())
        .and_then(|ch| ch.to_uppercase().next())
        .map(|ch| ch.to_string())
        .unwrap_or_else(|| "?".to_owned());
    let colors = pal.color_pair("gray");
    row()
        .size(size, size)
        .min_w(size)
        .center()
        .radius(size / 2.0)
        .fill(colors.background)
        .child(text(initial).font(T::CHROME_SMALL).color(colors.text))
}

/// Person values as initial avatar + name, like Notion.
pub fn persons_el(
    names: &[String],
    style: rune::TextStyle,
    pal: &'static Pal,
    color: Color,
    avatar_size: f32,
) -> El {
    row().gap(10.0).flex_wrap().children(names.iter().map(|name| {
        row()
            .gap(5.0)
            .center_y()
            .child(avatar(name, pal, avatar_size))
            .child(text(name.clone()).font(style).color(color).truncate())
    }))
}

/// Relation values with the target page icon before each title.
pub fn relations_el(
    s: &AppState,
    relations: &[super::RelationValue],
    style: rune::TextStyle,
    pal: &'static Pal,
    color: Color,
    wrap: bool,
) -> El {
    let mut line = row().gap(8.0).min_w(0.0);
    if wrap {
        line = line.flex_wrap();
    }
    line.children(relations.iter().map(|relation| {
        row()
            .gap(4.0)
            .center_y()
            .child(row_icon(s, &relation.id, 16.0, pal))
            .child(text(relation.title.clone()).font(style).color(color).truncate())
    }))
}

/// File-property chips: image thumbnail when available, otherwise a file-type icon + name.
pub fn files_el(
    s: &AppState,
    row_id: &str,
    files: &[super::format::FileValue],
    pal: &'static Pal,
    wrap: bool,
) -> El {
    let mut line = row().gap(6.0).center_y();
    if wrap {
        line = line.flex_wrap();
    }
    line.children(files.iter().map(|file| file_chip(s, row_id, file, pal)))
}

fn file_chip(
    s: &AppState,
    row_id: &str,
    file: &super::format::FileValue,
    pal: &'static Pal,
) -> El {
    let previewable = super::format::is_image_file(&file.name)
        && (file.source.starts_with("http://")
            || file.source.starts_with("https://")
            || file.source.starts_with("attachment:"));
    let preview = previewable
        .then(|| crate::image_blocks::editor_image(s, row_id, &file.source, 20.0))
        .and_then(|image| match image {
            notion_editor::HostImage::Ready(image) => Some(
                rune::el()
                    .size(20.0, 20.0)
                    .radius(3.0)
                    .clip_rounded(3.0)
                    .pixels_fit(image.pixels(), rune::SurfaceFit::Fill),
            ),
            _ => None,
        });
    let icon = preview.unwrap_or_else(|| icons::ic(file_icon(&file.name), 15.0, pal.text_muted));
    row()
        .h(24.0)
        .max_w(220.0)
        .px(4.0)
        .gap(6.0)
        .center_y()
        .radius(4.0)
        .fill(pal.surface)
        .border(1.0, pal.border)
        .child(row().size(20.0, 20.0).center().child(icon))
        .child(text(file.name.clone()).font(T::CHROME_SMALL).color(pal.text_muted).truncate())
}

fn file_icon(name: &str) -> &'static rune::Icon {
    let extension = name.rsplit_once('.').map(|(_, ext)| ext.to_ascii_uppercase()).unwrap_or_default();
    match extension.as_str() {
        "PPT" | "PPTX" | "KEY" | "ODP" => &icons::PRESENTATION,
        "XLS" | "XLSX" | "CSV" | "TSV" | "NUMBERS" | "ODS" => &icons::SHEET,
        "PNG" | "JPG" | "JPEG" | "GIF" | "WEBP" | "SVG" | "AVIF" | "BMP" | "TIF" | "TIFF" | "HEIC" | "HEIF" => &icons::IMAGE,
        "MP4" | "MOV" | "M4V" | "WEBM" | "MKV" | "AVI" => &icons::FILE_VIDEO,
        "MP3" | "M4A" | "WAV" | "AAC" | "OGG" | "FLAC" | "AIFF" => &icons::FILE_AUDIO,
        "ZIP" | "RAR" | "7Z" | "GZ" | "TAR" | "BZ2" | "XZ" => &icons::FILE_ARCHIVE,
        "PDF" | "DOC" | "DOCX" | "RTF" | "RTFD" | "PAGES" | "TXT" | "MD" | "MARKDOWN" | "HTML" | "HTM" | "ODT" | "EPUB" => &icons::FILE_TEXT,
        _ => &icons::FILE,
    }
}

/// The row's value of one property, compact (cards, list rows, gallery, calendar, feed):
/// status dots, avatars for people, page icons for relations, muted text for dates, computed
/// formula text, a checkbox glyph, shortened links. None when the value is empty.
pub fn value_el(s: &AppState, row_id: &str, column: &Column, pal: &'static Pal) -> Option<El> {
    value_el_with(s, row_id, column, pal, false)
}

/// Like [value_el], but person properties show only the avatars (Notion's feed cards).
pub fn value_el_avatars_only(s: &AppState, row_id: &str, column: &Column, pal: &'static Pal) -> Option<El> {
    value_el_with(s, row_id, column, pal, true)
}

fn value_el_with(
    s: &AppState,
    row_id: &str,
    column: &Column,
    pal: &'static Pal,
    avatars_only: bool,
) -> Option<El> {
    let value = super::cell(&s.records, row_id, column);
    Some(match (&value, column.kind) {
        (Cell::Checkbox(checked), _) => row().gap(6.0).center_y()
            .child(widgets::checkbox(pal, *checked, 14.0))
            .child(text(column.name.clone()).font(T::CHROME_SMALL).color(pal.text_muted).truncate()),
        (Cell::Pills(pills), ColumnKind::Person) => {
            let users = super::person_users(&s.records, row_id, &column.id);
            let people: Vec<(String, String)> = if users.is_empty() {
                pills.iter().map(|(name, _)| (String::new(), name.clone())).collect()
            } else {
                users
            };
            if people.is_empty() {
                return None;
            }
            if avatars_only {
                row().gap(4.0).children(people.iter().map(|(_, name)| avatar(name, pal, 18.0)))
            } else {
                row().gap(8.0).flex_wrap().children(people.iter().map(|(_, name)| {
                    row().gap(4.0).center_y()
                        .child(avatar(name, pal, 18.0))
                        .child(text(name.clone()).font(T::CHROME_SMALL).color(pal.text_muted).truncate())
                }))
            }
        }
        (Cell::Pills(pills), ColumnKind::Status) if pills.is_empty() => return None,
        (Cell::Pills(pills), ColumnKind::Status) => row().gap(4.0).flex_wrap().children(
            pills.iter().map(|(label, color)| status_pill(pal, label, color)),
        ),
        (Cell::Pills(pills), _) if pills.is_empty() => return None,
        (Cell::Pills(pills), _) => row().gap(4.0).flex_wrap().children(pills.iter().map(|(label, color)| widgets::pill(pal, label, color))),
        (_, ColumnKind::Relation) => {
            let pages = super::relation_pages(&s.records, row_id, &column.id);
            if pages.is_empty() {
                return None;
            }
            row().gap(8.0).flex_wrap().children(pages.into_iter().map(|(page_id, title)| {
                let icon = s
                    .records
                    .get("block", &page_id)
                    .and_then(|row| row.value["format"]["page_icon"].as_str());
                row().gap(4.0).center_y()
                    .child(crate::icon_view::page(s, icon, &page_id, pal, 16.0))
                    .child(text(title).font(T::CHROME_SMALL).color(pal.text_muted).truncate())
            }))
        }
        (Cell::Url(url), _) if url.is_empty() => return None,
        (Cell::Url(url), _) => url_el(url, T::CHROME_SMALL, pal.text_muted, pal.text_faint),
        (Cell::Date(date), _) if date.is_empty() => return None,
        (Cell::Date(date), _) => text(date.clone()).font(T::CHROME_SMALL).color(pal.text_muted).truncate(),
        (Cell::Number(number), _) if number.is_empty() => return None,
        (Cell::Number(number), _) => text(number.clone()).font(T::CHROME_SMALL).color(pal.text_muted).truncate(),
        (Cell::RichText(segments), _) if segments.iter().all(|segment| segment.text.is_empty()) => return None,
        (Cell::RichText(segments), _) => rich_text_el(segments, T::CHROME_SMALL, pal, pal.text_muted, false),
        (Cell::Files(files), _) if files.is_empty() => return None,
        (Cell::Files(files), _) => files_el(s, row_id, files, pal, true),
        (Cell::Persons(names), _) if names.is_empty() => return None,
        (Cell::Persons(names), _) if avatars_only => {
            row().gap(4.0).children(names.iter().map(|name| avatar(name, pal, 18.0)))
        }
        (Cell::Persons(names), _) => persons_el(names, T::CHROME_SMALL, pal, pal.text_muted, 18.0),
        (Cell::Relations(relations), _) if relations.is_empty() => return None,
        (Cell::Relations(relations), _) => relations_el(s, relations, T::CHROME_SMALL, pal, pal.text_muted, true),
        (Cell::UniqueId(id), _) if id.is_empty() => return None,
        (Cell::UniqueId(id), _) => text(id.clone()).font(T::CHROME_SMALL).color(pal.text_muted).truncate(),
        (Cell::Text(t), ColumnKind::Formula) if t.is_empty() => return None,
        (Cell::Text(t), ColumnKind::Formula) => text(t.clone()).font(T::CHROME_SMALL).color(pal.text_muted).truncate(),
        (Cell::Text(t), _) if t.is_empty() => return None,
        (Cell::Text(t), ColumnKind::Title) => text(t.clone()).font(T::CHROME).color(pal.text).truncate(),
        (Cell::Text(t), _) => text(t.clone()).font(T::CHROME_SMALL).color(pal.text_muted).truncate(),
    })
}

/// The faint "+ New page" row at the end of a list, a board column or a gallery.
pub fn new_page_row(key: String, block_id: &str, view_id: &str, pal: &'static Pal) -> El {
    let block = block_id.to_owned();
    let view = view_id.to_owned();
    row()
        .key(key)
        .w_full()
        .h(ROW_H)
        .px(CELL_PX)
        .gap(6.0)
        .center_y()
        .radius(6.0)
        .hover_fill(pal.hover)
        .hover_motion(notion_ui::style::HOVER_FADE, notion_ui::style::HOVER_FADE)
        .cursor(rune::Cursor::Pointer)
        .focusable(true)
        .press_on_return()
        .focus_ring(1.0, 1.0, pal.accent.alpha(0.36))
        .on_press_tx(move |s: &mut AppState, tx| s.add_db_page(&block, &view, true, tx))
        .child(icons::ic(&icons::PLUS, 15.0, pal.text_faint))
        .child(text("New page").font(T::CHROME).color(pal.text_faint))
}

/// A quiet centred note in a card (empty views, unsupported content).
pub fn note(icon: &'static rune::Icon, title: &str, detail: &str, pal: &'static Pal) -> El {
    col()
        .w_full()
        .py(40.0)
        .center()
        .gap(8.0)
        .child(icons::ic(icon, 24.0, pal.text_faint))
        .child(text(title.to_owned()).font(T::CHROME_LARGE).color(pal.text_muted))
        .children((!detail.is_empty()).then(|| text(detail.to_owned()).font(T::CHROME_SMALL).color(pal.text_faint)))
}

/// "Loading database…" while the first query of a view runs.
pub fn loading(pal: &'static Pal) -> El {
    row().w_full().py(12.0).center().child(text("Loading database…").font(T::CHROME).color(pal.text_faint))
}

/// A subtle transparent colour helper for bars and highlights.
pub fn tint(color: Color, alpha: f32) -> Color {
    color.alpha(alpha)
}
