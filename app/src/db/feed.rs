//! Feed view: one large card per row, author line, title, properties, content preview.

use super::chrome::{self, ViewCtx};
use crate::state::AppState;
use notion_editor::HostImage;
use notion_model::{Mark, RecordMap, Segment};
use notion_ui::{Pal, TextStyles as T, icons};
use rune::{Color, El, Span, TextStyle, col, el, rich, row, text, tok::Family};
use serde_json::Value;

/// The feed column is centred without an outer frame at Notion's narrow feed width.
const FEED_MAX_WIDTH: f32 = 440.0;
/// Vertical gap between cards.
const CARD_GAP: f32 = 24.0;
const CARD_PAD_X: f32 = 20.0;
const CARD_PAD_Y: f32 = 18.0;
const AVATAR: f32 = 20.0;
const PAGE_ICON: f32 = 22.0;
/// How many page content blocks a card previews.
const PREVIEW_BLOCKS: usize = 8;
/// Width of a bookmark preview image inside the feed column.
const BOOKMARK_IMAGE_W: f32 = 96.0;
const BOOKMARK_IMAGE_H: f32 = 72.0;

/// The large card title.
const FEED_TITLE: TextStyle = TextStyle::new(24.0, 700.0)
    .family(Family::Named("Inter"))
    .lh(32.0)
    .tracking(-0.04);

/// The feed view body (frame included).
pub fn body(s: &AppState, ctx: &ViewCtx) -> El {
    let pal = ctx.pal;
    let rows = ctx.rows(s);
    let state = ctx.state(s);
    let loading = state.is_some_and(|state| state.loading) && rows.is_empty();
    let has_more = state.is_some_and(|state| state.has_more);
    let busy = state.is_some_and(|state| state.loading_more);
    let format = ctx.format(s);
    let show_author = show_author(&format);
    let properties = super::view_properties(&s.records, ctx.block_id, ctx.view_id, "feed_properties");

    let column = col()
        .key(ctx.key("feed-column"))
        .w_full()
        .max_w(FEED_MAX_WIDTH)
        .gap(CARD_GAP);

    let column = if rows.is_empty() {
        let card = chrome::card(ctx.key("feed-card"), pal).w_full();
        column.child(if loading {
            card.child(chrome::loading(pal))
        } else {
            card.child(chrome::note(
                &icons::NEWSPAPER,
                "No pages yet",
                "Use New to add the first entry",
                pal,
            ))
        })
    } else {
        let cards = rows.iter().map(|row_id| {
            feed_card(s, ctx, row_id, &properties, show_author)
        });
        let column = column.children(cards);
        if has_more { column.child(load_more_row(ctx, busy)) } else { column }
    };

    // Notion's feed sits directly on the page: no tinted/bordered outer frame.
    let frame = col()
        .key(ctx.key("feed-frame"))
        .w_full()
        .items_center()
        .child(column);

    chrome::body(ctx, frame, false)
}

/// One feed card: author byline, page icon and title, visible properties, content preview.
fn feed_card(
    s: &AppState,
    ctx: &ViewCtx,
    row_id: &str,
    properties: &[super::Column],
    show_author: bool,
) -> El {
    let pal = ctx.pal;
    let mut card = chrome::card(ctx.key(format!("feed-card-{row_id}")), pal)
        .w_full()
        .px(CARD_PAD_X)
        .py(CARD_PAD_Y)
        .gap(10.0)
        .hover_fill(pal.hover)
        .hover_motion(notion_ui::style::HOVER_FADE, notion_ui::style::HOVER_FADE);

    if show_author {
        card = card.child(author_row(s, ctx, row_id));
    }

    let raw_title = super::row_title(&s.records, row_id);
    let empty_title = raw_title.trim().is_empty();
    let title = if empty_title { String::new() } else { raw_title };
    let title_row = row()
        .key(ctx.key(format!("feed-title-{row_id}")))
        .w_full()
        .gap(8.0)
        .center_y()
        .children(chrome::has_icon(s, row_id).then(|| chrome::row_icon(s, row_id, PAGE_ICON, pal)))
        .child(
            text(title)
                .font(FEED_TITLE)
                .color(if empty_title { pal.text_faint } else { pal.text })
                .wrap()
                .grow(1.0)
                .min_w(0.0),
        );
    card = card.child(title_row);

    let values: Vec<El> = properties
        .iter()
        .filter_map(|column| chrome::value_el_avatars_only(s, row_id, column, pal))
        .collect();
    if !values.is_empty() {
        card = card.child(
            row()
                .key(ctx.key(format!("feed-props-{row_id}")))
                .w_full()
                .gap(8.0)
                .flex_wrap()
                .children(values),
        );
    }

    if let Some(content) = feed_content(s, ctx, row_id, pal) {
        card = card.child(content);
    }

    chrome::row_menu(chrome::opens_row(card, row_id, pal), row_id, ctx.block_id)
}

/// The author byline: round initial avatar, author name and relative creation time.
fn author_row(s: &AppState, ctx: &ViewCtx, row_id: &str) -> El {
    let pal = ctx.pal;
    let name = author_name(&s.records, row_id);
    let initial = name
        .trim()
        .chars()
        .find(|c| c.is_alphanumeric())
        .and_then(|c| c.to_uppercase().next())
        .map(|c| c.to_string())
        .unwrap_or_else(|| "?".to_owned());
    let colors = pal.color_pair("gray");
    let avatar = row()
        .w(AVATAR)
        .h(AVATAR)
        .min_w(AVATAR)
        .center()
        .radius(AVATAR / 2.0)
        .fill(colors.background)
        .child(text(initial).font(T::CHROME_SMALL).color(colors.text));

    let created = created_ms(&s.records, row_id);
    let when = created.map(|ms| relative_time(ms, crate::state::now_ms() as i64));

    row()
        .key(ctx.key(format!("feed-author-{row_id}")))
        .w_full()
        .gap(8.0)
        .center_y()
        .child(avatar)
        .child(
            text(name)
                .font(T::CHROME_MEDIUM)
                .color(pal.text)
                .truncate(),
        )
        .children(when.map(|when| {
            text(when)
                .font(T::CHROME_SMALL)
                .color(pal.text_faint)
                .w_fit()
        }))
}

/// The quiet "Load more" row under the cards when the server has more rows.
fn load_more_row(ctx: &ViewCtx, busy: bool) -> El {
    let pal = ctx.pal;
    let block = ctx.block_id.to_owned();
    row()
        .key(ctx.key("feed-load-more"))
        .label("Load more")
        .w_full()
        .h(chrome::ROW_H)
        .gap(6.0)
        .center_y()
        .justify_center()
        .radius(6.0)
        .hover_fill(pal.hover)
        .hover_motion(notion_ui::style::HOVER_FADE, notion_ui::style::HOVER_FADE)
        .cursor(rune::Cursor::Pointer)
        .focusable(true)
        .press_on_return()
        .focus_ring(1.0, 1.0, pal.accent.alpha(0.36))
        .on_press_tx(move |s: &mut AppState, tx| {
            s.load_more_db_rows(&block);
            tx.instant();
        })
        .child(icons::ic(&icons::ARROW_DOWN, 15.0, pal.text_faint))
        .child(
            text(if busy { "Loading…" } else { "Load more" })
                .font(T::CHROME)
                .color(pal.text_faint),
        )
}

/// Whether the feed shows the author byline (Notion's "Show author" format flag).
fn show_author(format: &Value) -> bool {
    let flag = |value: Option<&Value>| match value {
        Some(Value::Bool(show)) => Some(*show),
        Some(Value::String(value)) if value == "show" || value == "true" => Some(true),
        Some(Value::String(value)) if value == "hide" || value == "false" => Some(false),
        _ => None,
    };
    for key in ["show_author", "show_author_byline", "feed_show_author"] {
        if let Some(show) = flag(format.get(key)) {
            return show;
        }
    }
    for key in ["hide_author", "hide_author_byline"] {
        if flag(format.get(key)) == Some(true) {
            return false;
        }
    }
    true
}

/// The author name of a row (its `created_by_id` user).
fn author_name(records: &RecordMap, row_id: &str) -> String {
    let Some(row) = records.get("block", row_id) else { return "Unknown".to_owned() };
    let table = row.value["created_by_table"].as_str().unwrap_or("notion_user");
    let Some(user_id) = row.value["created_by_id"].as_str() else { return "Unknown".to_owned() };
    let Some(user) = records.get(table, user_id) else { return "Unknown".to_owned() };
    if let Some(name) = user.value["name"].as_str().filter(|name| !name.is_empty()) {
        return name.to_owned();
    }
    let full = [
        user.value["given_name"].as_str().unwrap_or_default(),
        user.value["family_name"].as_str().unwrap_or_default(),
    ]
    .into_iter()
    .filter(|part| !part.is_empty())
    .collect::<Vec<_>>()
    .join(" ");
    if full.is_empty() { "Unknown".to_owned() } else { full }
}

/// The row's creation time in milliseconds since the epoch.
fn created_ms(records: &RecordMap, row_id: &str) -> Option<i64> {
    records.get("block", row_id).and_then(|row| row.value["created_time"].as_i64())
}

/// Notion's compact relative time ("5m", "3h", "2d"); older entries show a date.
fn relative_time(created_ms: i64, now_ms: i64) -> String {
    let zone = super::properties::TIMEZONE.get().copied().unwrap_or(chrono_tz::UTC);
    relative_time_in(created_ms, now_ms, zone)
}

fn relative_time_in(created_ms: i64, now_ms: i64, zone: chrono_tz::Tz) -> String {
    let diff = (now_ms - created_ms).max(0);
    let seconds = diff / 1000;
    if seconds < 60 {
        return "Just now".to_owned();
    }
    if seconds < 3600 {
        return format!("{}m", seconds / 60);
    }
    if seconds < 86_400 {
        return format!("{}h", seconds / 3600);
    }
    if seconds < 7 * 86_400 {
        return format!("{}d", seconds / 86_400);
    }
    match chrono::DateTime::<chrono::Utc>::from_timestamp_millis(created_ms) {
        Some(time) => time
            .with_timezone(&zone)
            .format("%b %-d, %Y")
            .to_string(),
        None => String::new(),
    }
}

/// The first part of a page's content rendered like Notion's feed cards: text with marks,
/// headings, lists, quotes, coloured callouts and bookmarks with preview images.
fn feed_content(s: &AppState, ctx: &ViewCtx, row_id: &str, pal: &'static Pal) -> Option<El> {
    let page = s.records.get("block", row_id)?;
    let ids: Vec<String> = page.value["content"]
        .as_array()?
        .iter()
        .filter_map(Value::as_str)
        .map(str::to_owned)
        .collect();
    if ids.is_empty() {
        return None;
    }
    let mut count = 0usize;
    let blocks = render_block_list(s, ctx, row_id, &ids, 0, &mut count, pal);
    if blocks.is_empty() {
        return None;
    }
    Some(
        col()
            .key(ctx.key(format!("feed-content-{row_id}")))
            .w_full()
            .gap(4.0)
            .children(blocks),
    )
}

fn block_children(value: &Value) -> Vec<String> {
    value["content"]
        .as_array()
        .into_iter()
        .flatten()
        .filter_map(Value::as_str)
        .map(str::to_owned)
        .collect()
}

fn render_block_list(
    s: &AppState,
    ctx: &ViewCtx,
    page_id: &str,
    ids: &[String],
    depth: usize,
    count: &mut usize,
    pal: &'static Pal,
) -> Vec<El> {
    let mut out = Vec::new();
    let mut number = 1u32;
    let mut previous_numbered = false;
    for id in ids {
        if *count >= PREVIEW_BLOCKS || depth > 3 {
            break;
        }
        let Some(record) = s.records.get("block", id) else { continue };
        if record.value["alive"].as_bool() == Some(false) {
            continue;
        }
        let kind = record.value["type"].as_str().unwrap_or_default().to_owned();
        if kind == "numbered_list" {
            if !previous_numbered {
                number = 1;
            }
        } else {
            previous_numbered = false;
        }
        if let Some(el) = render_block(s, ctx, page_id, id, &record.value, &kind, depth, count, number, pal) {
            out.push(el);
        }
        if kind == "numbered_list" {
            previous_numbered = true;
            number += 1;
        }
    }
    out
}

#[allow(clippy::too_many_arguments)]
fn render_block(
    s: &AppState,
    ctx: &ViewCtx,
    _page_id: &str,
    id: &str,
    value: &Value,
    kind: &str,
    depth: usize,
    count: &mut usize,
    number: u32,
    pal: &'static Pal,
) -> Option<El> {
    let indent = depth as f32 * 18.0;
    let key = ctx.key(format!("feed-block-{id}"));
    let el = match kind {
        "text" => {
            let content = rich_from_value(s, value, T::BODY, pal);
            if content_is_empty(value) { return None; }
            col().key(key).w_full().pl(indent).child(content)
        }
        "header" | "sub_header" | "sub_sub_header" | "header_4" => {
            if content_is_empty(value) { return None; }
            let style = match kind {
                "header" => T::H2,
                "sub_header" => T::H3,
                "sub_sub_header" => T::H4,
                _ => T::CHROME_LARGE,
            };
            let top = match kind {
                "header" => 12.0,
                "sub_header" => 10.0,
                _ => 8.0,
            };
            col().key(key).w_full().pl(indent).pt(top).pb(2.0)
                .child(rich_from_value(s, value, style, pal))
        }
        "bulleted_list" | "numbered_list" | "to_do" | "toggle" => {
            if content_is_empty(value) && kind != "to_do" && kind != "toggle" { return None; }
            let marker: El = match kind {
                "bulleted_list" => row().size(5.0, 5.0).radius(2.5).fill(pal.text_muted),
                "numbered_list" => text(format!("{number}.")).font(T::CHROME).color(pal.text_muted),
                "to_do" => {
                    let checked = value["properties"]["checked"][0][0].as_str() == Some("Yes");
                    if checked {
                        row().size(15.0, 15.0).radius(3.0).fill(pal.accent).center()
                            .child(icons::ic(&icons::CHECK, 10.0, Color::WHITE))
                    } else {
                        row().size(15.0, 15.0).radius(3.0).border(1.5, pal.text_muted)
                    }
                }
                _ => icons::ic(&icons::CHEVRON_RIGHT, 13.0, pal.text_muted),
            };
            let body = rich_from_value(s, value, T::BODY, pal);
            row().key(key).w_full().pl(indent).gap(6.0).items_start()
                .child(row().w(18.0).h(24.0).center().child(marker))
                .child(body.grow(1.0).min_w(0.0))
        }
        "quote" => {
            if content_is_empty(value) { return None; }
            row().key(key).w_full().pl(indent)
                .border_sides([3.0, 0.0, 0.0, 0.0], pal.border)
                .child(row().pl(12.0).grow(1.0).min_w(0.0).child(rich_from_value(s, value, T::QUOTE, pal)))
        }
        "callout" => {
            let format = &value["format"];
            let color_name = format["block_color"].as_str().unwrap_or("default");
            let (fill, border_color) = callout_colors(pal, color_name);
            let icon = format["page_icon"]
                .as_str()
                .filter(|icon| !icon.is_empty())
                .unwrap_or("💡");
            let mut body = col().grow(1.0).min_w(0.0).gap(4.0);
            if !content_is_empty(value) {
                body = body.child(rich_from_value(s, value, T::CALLOUT, pal));
            }
            let children = block_children(value);
            if !children.is_empty() {
                *count += 1;
                let nested = render_block_list(s, ctx, id, &children, depth + 1, count, pal);
                body = body.children(nested);
            }
            let mut card = row()
                .key(key)
                .w_full()
                .pl(indent)
                .py(8.0)
                .px(12.0)
                .gap(8.0)
                .items_start()
                .radius(8.0);
            card = if fill.a > 0.0 { card.fill(fill) } else { card };
            if border_color.a > 0.0 {
                card = card.border(1.0, border_color);
            }
            card.child(text(icon).font(T::BODY).color(pal.text))
                .child(body.grow(1.0).min_w(0.0))
        }
        "code" => {
            let code = plain_block_text(value);
            if code.trim().is_empty() { return None; }
            col().key(key).w_full().pl(indent).px(12.0).py(10.0).radius(6.0)
                .fill(pal.surface)
                .child(text(code).font(T::CODE).color(pal.text).wrap())
        }
        "divider" => col().key(key).w_full().pl(indent).py(6.0)
            .child(row().w_full().h(1.0).fill(pal.border)),
        "bookmark" => bookmark_block(s, ctx, id, value, indent, pal),
        "image" => image_block(s, ctx, id, value, indent, pal)?,
        "page" | "child_page" => {
            let title = plain_block_text(value);
            let title = if title.trim().is_empty() { "New page".to_owned() } else { title };
            let page = id.to_owned();
            row().key(key).w_full().pl(indent).h(26.0).gap(6.0).center_y()
                .radius(4.0).hover_fill(pal.hover)
                .cursor(rune::Cursor::Pointer)
                .on_press_tx(move |s: &mut AppState, tx| {
                    s.open_location(crate::tabs::Location::Page(page.clone()), tx.mods().cmd, tx);
                })
                .child(chrome::row_icon(s, id, 16.0, pal))
                .child(text(title).font(T::CHROME).color(pal.text).truncate().grow(1.0))
        }
        "column_list" | "column" | "synced_block" => {
            let children = block_children(value);
            if children.is_empty() { return None; }
            let nested = render_block_list(s, ctx, id, &children, depth, count, pal);
            if nested.is_empty() { return None; }
            col().key(key).w_full().gap(4.0).children(nested)
        }
        _ => return None,
    };
    *count += 1;
    Some(el)
}

fn content_is_empty(value: &Value) -> bool {
    let Some(segments) = value["properties"]["title"].as_array() else { return true };
    segments.iter().all(|segment| segment[0].as_str().is_none_or(|text| text.trim().is_empty()))
}

fn plain_block_text(value: &Value) -> String {
    let Some(segments) = value["properties"]["title"].as_array() else { return String::new() };
    segments
        .iter()
        .filter_map(|segment| segment[0].as_str())
        .collect::<Vec<_>>()
        .join("")
}

fn callout_colors(pal: &'static Pal, name: &str) -> (Color, Color) {
    match name {
        "default" | "default_background" | "" => (pal.hover, Color::TRANSPARENT),
        name if name.ends_with("_background") => (pal.notion_color(name), Color::TRANSPARENT),
        name => (Color::TRANSPARENT, pal.notion_color(name)),
    }
}

fn resolve_segments(s: &AppState, value: &Value) -> Vec<Segment> {
    let mut segments = notion_model::parse_segments(&value["properties"]["title"]);
    for segment in &mut segments {
        for mark in &segment.marks {
            match mark {
                Mark::Page { id, .. } => {
                    let title = s.records.display_title(id);
                    if !title.is_empty() {
                        segment.text = title;
                    }
                }
                Mark::User(id) => {
                    if let Some(user) = s.records.get("notion_user", id) {
                        let name = user.value["name"]
                            .as_str()
                            .filter(|name| !name.is_empty())
                            .map(str::to_owned)
                            .or_else(|| {
                                let full = [
                                    user.value["given_name"].as_str().unwrap_or_default(),
                                    user.value["family_name"].as_str().unwrap_or_default(),
                                ]
                                .into_iter()
                                .filter(|part| !part.is_empty())
                                .collect::<Vec<_>>()
                                .join(" ");
                                (!full.is_empty()).then_some(full)
                            });
                        if let Some(name) = name {
                            segment.text = format!("@{name}");
                        }
                    }
                }
                Mark::Date(date) => {
                    let text = super::properties::format_date(date);
                    if !text.is_empty() {
                        segment.text = format!("@{text}");
                    }
                }
                _ => {}
            }
        }
    }
    segments
}

fn rich_from_value(s: &AppState, value: &Value, style: TextStyle, pal: &'static Pal) -> El {
    let segments = resolve_segments(s, value);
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
        for mark in &segment.marks {
            match mark {
                Mark::Bold => span.weight = Some(600.0),
                Mark::Italic => span.italic = true,
                Mark::Underline | Mark::Link(_) => span.underline = Some(pal.text_muted),
                Mark::Code => {
                    span.mono = true;
                    span.bg = Some(pal.hover);
                    span.bg_pad = 2.0;
                }
                Mark::Color(name) if name.ends_with("_background") => span.bg = Some(pal.notion_color(name)),
                Mark::Color(name) => span.color = Some(pal.notion_color(name)),
                _ => {}
            }
        }
        spans.push(span);
    }
    if content.trim().is_empty() {
        return text(" ").font(style).color(pal.text).wrap();
    }
    rich(content, spans).font(style).color(pal.text).wrap()
}

fn normalize_image_source(source: &str) -> Option<String> {
    let source = source.trim();
    if source.is_empty() {
        return None;
    }
    if source.starts_with("https://") || source.starts_with("http://") || source.starts_with("attachment:") {
        Some(source.to_owned())
    } else if source.starts_with('/') {
        Some(format!("https://www.notion.so{source}"))
    } else {
        None
    }
}

fn bookmark_block(
    s: &AppState,
    ctx: &ViewCtx,
    id: &str,
    value: &Value,
    indent: f32,
    pal: &'static Pal,
) -> El {
    let link = |name: &str| value["properties"][name][0][0].as_str().filter(|text| !text.is_empty()).map(str::to_owned);
    let url = link("link").or_else(|| link("source")).or_else(|| link("url"));
    let host = url
        .as_deref()
        .map(|url| url.split("://").nth(1).unwrap_or(url).trim_end_matches('/').to_owned());
    let title = link("title").or_else(|| host.clone()).unwrap_or_else(|| "Bookmark".to_owned());
    let description = link("description");
    let mut info = col().grow(1.0).min_w(0.0).gap(3.0);
    info = info.child(
        text(title)
            .font(TextStyle::new(14.0, 530.0).family(Family::Named("Inter")).lh(18.0))
            .color(pal.text)
            .truncate(),
    );
    if let Some(description) = description {
        info = info.child(
            text(description)
                .font(T::CHROME_SMALL)
                .color(pal.text_muted)
                .wrap()
                .max_lines(2),
        );
    }
    if let Some(url) = url.clone() {
        info = info.child(
            row().gap(5.0).pt(2.0).center_y()
                .child(icons::ic(&icons::GLOBE, 12.0, pal.text_muted))
                .child(text(url.clone()).font(T::CHROME_SMALL).color(pal.text_muted).truncate()),
        );
    }
    let mut card = row()
        .key(ctx.key(format!("feed-bookmark-{id}")))
        .w_full()
        .pl(indent)
        .padding(10.0)
        .gap(10.0)
        .items_center()
        .radius(8.0)
        .border(1.0, pal.border)
        .fill(pal.surface.mix(pal.bg, 0.5))
        .child(info);
    let image_source = ["bookmark_cover", "page_cover", "cover"]
        .iter()
        .find_map(|key| value["format"][key].as_str())
        .or_else(|| value["properties"]["image"][0][0].as_str())
        .and_then(normalize_image_source);
    let image = match image_source {
        Some(source) => match crate::image_blocks::editor_image(s, id, &source, BOOKMARK_IMAGE_W) {
            HostImage::Ready(picture) => Some(
                el().w(BOOKMARK_IMAGE_W)
                    .h(BOOKMARK_IMAGE_H)
                    .clip_rounded(4.0)
                    .pixels_fit(picture.pixels(), rune::SurfaceFit::Fill),
            ),
            HostImage::Loading | HostImage::Failed => Some(
                el().w(BOOKMARK_IMAGE_W)
                    .h(BOOKMARK_IMAGE_H)
                    .radius(4.0)
                    .fill(pal.hover),
            ),
        },
        None => None,
    };
    if let Some(image) = image {
        card = card.child(image);
    }
    if let Some(url) = url {
        card = card
            .cursor(rune::Cursor::Pointer)
            .hover_fill(pal.hover)
            .hover_motion(notion_ui::style::HOVER_FADE, notion_ui::style::HOVER_FADE)
            .on_press_tx(move |_s: &mut AppState, tx| {
                let _ = tx.open_url(&url);
            });
    }
    card
}

fn image_block(
    s: &AppState,
    ctx: &ViewCtx,
    id: &str,
    value: &Value,
    indent: f32,
    pal: &'static Pal,
) -> Option<El> {
    let source = value["format"]["display_source"]
        .as_str()
        .or_else(|| value["properties"]["source"][0][0].as_str())
        .and_then(normalize_image_source)?;
    let picture = match crate::image_blocks::editor_image(s, id, &source, FEED_MAX_WIDTH - 64.0) {
        HostImage::Ready(picture) => picture,
        HostImage::Loading | HostImage::Failed => {
            return Some(
                el().key(ctx.key(format!("feed-block-{id}")))
                    .w_full()
                    .pl(indent)
                    .h(120.0)
                    .radius(4.0)
                    .fill(pal.hover),
            );
        }
    };
    Some(
        el().key(ctx.key(format!("feed-block-{id}")))
            .w_full()
            .pl(indent)
            .clip_rounded(4.0)
            .pixels_fit(picture.pixels(), rune::SurfaceFit::Fit),
    )
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::state::AppState;
    use serde_json::json;

    fn scene(inline: bool) -> AppState {
        let mut s = AppState::default();
        super::super::views_scene::install(&mut s, "feed", inline);
        s
    }

    fn runtime(s: AppState) -> rune::Runtime<AppState> {
        let mut rt = rune::Runtime::new(s, crate::shell::root_view, (1440.0, 900.0), rune::Env::new(true, 1.0));
        rt.frame(0.0);
        rt
    }

    fn rect(rt: &rune::Runtime<AppState>, key: &str) -> [f32; 4] {
        rt.elements()
            .into_iter()
            .find(|element| element.key.as_deref() == Some(key))
            .map(|element| element.rect)
            .unwrap_or_else(|| panic!("missing {key}"))
    }

    #[test]
    fn feed_renders_a_card_for_every_row() {
        let rt = runtime(scene(false));
        let frame = rect(&rt, "feed-frame");
        assert!(frame[2] > FEED_MAX_WIDTH && frame[2] < 1440.0);
        let mut previous_bottom = f32::NAN;
        for row in ["pt-1", "pt-2", "pt-3", "pt-4", "pt-5", "pt-6", "pt-7", "pt-8", "pt-9", "pt-10"] {
            let card = rect(&rt, &format!("feed-card-{row}"));
            assert!((card[2] - FEED_MAX_WIDTH).abs() < 0.5, "{row} card width: {}", card[2]);
            // The column is centred in the frame.
            let card_center = card[0] + card[2] / 2.0;
            let frame_center = frame[0] + frame[2] / 2.0;
            assert!((card_center - frame_center).abs() < 1.0, "{row} not centred");
            if !previous_bottom.is_nan() {
                assert!((card[1] - previous_bottom - 24.0).abs() < 0.75, "{row} gap {}", card[1] - previous_bottom);
            }
            previous_bottom = card[1] + card[3];
        }
        let elements = rt.elements();
        assert!(elements.iter().any(|e| e.text.as_deref() == Some("Team offsite")));
        assert!(elements.iter().any(|e| e.text.as_deref() == Some("Alex Morgan")));
        assert!(elements.iter().any(|e| e.text.as_deref() == Some("A")));
    }

    #[test]
    fn inline_feed_fits_the_page_column() {
        let rt = runtime(scene(true));
        let frame = rect(&rt, "db-pt:feed-frame");
        assert!(frame[2] <= notion_ui::EditorMetrics::CONTENT_MAX_WIDTH + 0.5, "inline width {}", frame[2]);
        let card = rect(&rt, "db-pt:feed-card-pt-1");
        assert!(card[0] > 0.0 && card[0] + card[2] <= frame[0] + frame[2]);
        assert_eq!(card[1] + card[3] + 24.0, rect(&rt, "db-pt:feed-card-pt-2")[1]);
    }

    #[test]
    fn clicking_a_card_opens_its_page() {
        let mut rt = runtime(scene(false));
        let card = rect(&rt, "feed-card-pt-2");
        let (x, y) = (card[0] + card[2] / 2.0, card[1] + card[3] / 2.0);
        rt.pointer_down(x, y);
        rt.pointer_up(x, y);
        rt.frame(0.1);
        assert_eq!(rt.state.current_page(), Some("pt-2"));
    }

    #[test]
    fn load_more_row_appears_only_when_more_rows_exist() {
        let rt = runtime(scene(false));
        assert!(rt.find("feed-load-more").is_none());
        let mut s = scene(false);
        s.db.get_mut("db-pt").unwrap().has_more = true;
        let rt = runtime(s);
        let row = rect(&rt, "feed-load-more");
        let last = rect(&rt, "feed-card-pt-10");
        assert!(row[1] >= last[1] + last[3]);
        assert!(rt.elements().iter().any(|e| e.text.as_deref() == Some("Load more")));
    }

    #[test]
    fn properties_and_content_preview_render_when_available() {
        let mut s = scene(false);
        s.merge_records(&json!({"recordMap": {
            "collection_view": {"v-feed": {"value": {"value": {
                "id": "v-feed", "version": 4, "type": "feed", "alive": true,
                "parent_id": "db-pt", "parent_table": "block", "space_id": "space-1",
                "format": {
                    "collection_pointer": {"id": "col-pt", "table": "collection", "spaceId": "space-1"},
                    "show_author_byline": false,
                    "feed_properties": [
                        {"property": "f[]]", "visible": true},
                        {"property": "v@LW", "visible": true}
                    ]
                }
            }}}},
            "block": {
                "pt-1": {"value": {"value": {
                    "id": "pt-1", "version": 8, "type": "page", "alive": true,
                    "properties": {
                        "title": [["Team offsite"]],
                        "f[]]": [["Not started"]],
                        "v@LW": [["Low"]]
                    },
                    "created_time": 1797365027060_u64,
                    "created_by_id": "user-1", "created_by_table": "notion_user",
                    "parent_id": "col-pt", "parent_table": "collection", "space_id": "space-1",
                    "content": ["pt-1-a", "pt-1-b"]
                }}},
            },
            "block-extra": {}
        }}));
        s.merge_records(&json!({"recordMap": {"block": {
            "pt-1-a": {"value": {"value": {
                "id": "pt-1-a", "version": 1, "type": "text", "alive": true,
                "parent_id": "pt-1", "parent_table": "block",
                "properties": {"title": [["First line of the page."]]}
            }}},
            "pt-1-b": {"value": {"value": {
                "id": "pt-1-b", "version": 1, "type": "text", "alive": true,
                "parent_id": "pt-1", "parent_table": "block",
                "properties": {"title": [["Second line."]]}
            }}}
        }}}));
        let rt = runtime(s);
        let elements = rt.elements();
        assert!(!elements.iter().any(|e| e.key.as_deref() == Some("feed-author-pt-1")));
        assert!(elements.iter().any(|e| e.key.as_deref() == Some("feed-props-pt-1")));
        assert!(elements.iter().any(|e| e.text.as_deref() == Some("Not started")));
        assert!(elements.iter().any(|e| e.text.as_deref() == Some("Low")));
        assert!(elements.iter().any(|e| e.text.as_deref() == Some("First line of the page.")));
        assert!(elements.iter().any(|e| e.text.as_deref() == Some("Second line.")));
    }

    #[test]
    fn feed_content_renders_callouts_bookmarks_and_avatars_only_for_people() {
        let mut s = scene(false);
        s.merge_records(&json!({"recordMap": {
            "collection_view": {"v-feed": {"value": {"value": {
                "id": "v-feed", "version": 5, "type": "feed", "alive": true,
                "parent_id": "db-pt", "parent_table": "block", "space_id": "space-1",
                "format": {
                    "collection_pointer": {"id": "col-pt", "table": "collection", "spaceId": "space-1"},
                    "show_author_byline": false,
                    "feed_properties": [{"property": "[u}q", "visible": true}]
                }
            }}}},
            "block": {
                "pt-1": {"value": {"value": {
                    "id": "pt-1", "version": 9, "type": "page", "alive": true,
                    "properties": {
                        "title": [["Team offsite"]],
                        "[u}q": [["‣", [["u", "user-2"]]]]
                    },
                    "created_time": 1797365027060_u64,
                    "created_by_id": "user-1", "created_by_table": "notion_user",
                    "parent_id": "col-pt", "parent_table": "collection", "space_id": "space-1",
                    "content": ["text-1", "callout-1", "bookmark-1"]
                }}},
                "text-1": {"value": {"value": {
                    "id": "text-1", "version": 1, "type": "text", "alive": true,
                    "parent_id": "pt-1", "parent_table": "block",
                    "properties": {"title": [["Welcome ", [["b"]]], ["everyone"]]}
                }}},
                "callout-1": {"value": {"value": {
                    "id": "callout-1", "version": 1, "type": "callout", "alive": true,
                    "parent_id": "pt-1", "parent_table": "block",
                    "format": {"page_icon": "🎄", "block_color": "green_background", "callout_version": 2},
                    "content": ["callout-text"]
                }}},
                "callout-text": {"value": {"value": {
                    "id": "callout-text", "version": 1, "type": "text", "alive": true,
                    "parent_id": "callout-1", "parent_table": "block",
                    "properties": {"title": [["Christmas dinner"]]}
                }}},
                "bookmark-1": {"value": {"value": {
                    "id": "bookmark-1", "version": 1, "type": "bookmark", "alive": true,
                    "parent_id": "pt-1", "parent_table": "block",
                    "format": {"bookmark_cover": "https://example.com/cover.png"},
                    "properties": {
                        "title": [["Gipfelbuch"]],
                        "description": [["Alle Beiträge"]],
                        "link": [["https://example.com/gipfelbuch"]]
                    }
                }}}
            },
            "notion_user": {
                "user-2": {"value": {"value": {"id": "user-2", "version": 1, "name": "Chloé Dubois"}}}
            }
        }}));
        let rt = runtime(s);
        let elements = rt.elements();
        assert!(elements.iter().any(|e| e.text.as_deref() == Some("Welcome everyone")));
        assert!(elements.iter().any(|e| e.text.as_deref() == Some("Christmas dinner")));
        assert!(elements.iter().any(|e| e.text.as_deref() == Some("Gipfelbuch")));
        assert!(elements.iter().any(|e| e.text.as_deref() == Some("Alle Beiträge")));
        assert!(elements.iter().any(|e| e.key.as_deref() == Some("feed-bookmark-bookmark-1")));
        // Person properties in feed cards show only the avatar initial, not the name.
        assert!(elements.iter().all(|e| e.text.as_deref() != Some("Chloé Dubois")));
        assert!(elements.iter().any(|e| e.text.as_deref() == Some("C")));
    }

    #[test]
    fn relative_time_uses_compact_units_then_dates() {
        let zone = chrono_tz::UTC;
        let now = 1_800_000_000_000_i64;
        assert_eq!(relative_time_in(now - 20_000, now, zone), "Just now");
        assert_eq!(relative_time_in(now - 5 * 60_000, now, zone), "5m");
        assert_eq!(relative_time_in(now - 3 * 3_600_000, now, zone), "3h");
        assert_eq!(relative_time_in(now - 2 * 86_400_000, now, zone), "2d");
        assert_eq!(relative_time_in(now - 30 * 86_400_000, now, zone), "Dec 16, 2026");
    }

    #[test]
    fn author_flag_and_preview_helpers() {
        assert!(show_author(&json!({})));
        assert!(!show_author(&json!({"show_author": false})));
        assert!(!show_author(&json!({"show_author_byline": false})));
        assert!(show_author(&json!({"show_author": true})));
        let s = scene(false);
        assert_eq!(author_name(&s.records, "pt-1"), "Alex Morgan");
        assert_eq!(
            normalize_image_source("/images/page-cover/gradients_2.png").as_deref(),
            Some("https://www.notion.so/images/page-cover/gradients_2.png")
        );
        assert_eq!(normalize_image_source(" "), None);
    }
}
