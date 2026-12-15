//! Feed view: one large card per row, author line, title, properties, content preview.

use super::chrome::{self, ViewCtx};
use crate::state::AppState;
use notion_model::RecordMap;
use notion_ui::{TextStyles as T, icons};
use rune::{El, TextStyle, col, row, text, tok::Family};
use serde_json::Value;

/// The feed column is centred in the frame at this width (Notion's feed width).
const FEED_MAX_WIDTH: f32 = 720.0;
/// Vertical gap between cards.
const CARD_GAP: f32 = 24.0;
/// Padding between the frame and the feed column.
const FRAME_PAD: f32 = 8.0;
const CARD_PAD_X: f32 = 20.0;
const CARD_PAD_Y: f32 = 18.0;
const AVATAR: f32 = 20.0;
const PAGE_ICON: f32 = 22.0;
/// How many page content blocks a card previews.
const PREVIEW_BLOCKS: usize = 3;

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

    let frame = chrome::frame(ctx.key("feed-frame"), pal)
        .w_full()
        .padding(FRAME_PAD)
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
    let title = if empty_title { "New page".to_owned() } else { raw_title };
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
        .filter_map(|column| chrome::value_el(s, row_id, column, pal))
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

    let lines = page_preview(&s.records, row_id, PREVIEW_BLOCKS);
    if !lines.is_empty() {
        card = card.child(
            col()
                .key(ctx.key(format!("feed-preview-{row_id}")))
                .w_full()
                .gap(4.0)
                .children(lines.into_iter().map(|line| {
                    text(line)
                        .font(T::CHROME)
                        .color(pal.text_muted)
                        .wrap()
                        .max_lines(2)
                })),
        );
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

/// The first text lines of a row page, when its content blocks are in the record map.
fn page_preview(records: &RecordMap, row_id: &str, max_blocks: usize) -> Vec<String> {
    let Some(page) = records.get("block", row_id) else { return Vec::new() };
    let children: Vec<&str> = page.value["content"]
        .as_array()
        .into_iter()
        .flatten()
        .filter_map(Value::as_str)
        .collect();
    let mut lines = Vec::new();
    for child in children {
        if lines.len() >= max_blocks {
            break;
        }
        let Some(block) = records.get("block", child) else { continue };
        if block.value["alive"].as_bool() == Some(false) {
            continue;
        }
        let kind = block.value["type"].as_str().unwrap_or_default();
        if !matches!(
            kind,
            "text"
                | "header"
                | "sub_header"
                | "sub_sub_header"
                | "header_4"
                | "bulleted_list"
                | "numbered_list"
                | "to_do"
                | "toggle"
                | "quote"
                | "callout"
                | "code"
        ) {
            continue;
        }
        let line = plain_segments(&block.value["properties"]["title"]);
        let line = line.trim();
        if line.is_empty() {
            continue;
        }
        lines.push(line.chars().take(280).collect());
    }
    lines
}

fn plain_segments(segments: &Value) -> String {
    segments
        .as_array()
        .into_iter()
        .flatten()
        .filter_map(|segment| segment[0].as_str())
        .collect()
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
        assert!(frame[2] > 720.0 && frame[2] < 1440.0);
        let mut previous_bottom = f32::NAN;
        for row in ["pt-1", "pt-2", "pt-3", "pt-4", "pt-5", "pt-6", "pt-7", "pt-8", "pt-9", "pt-10"] {
            let card = rect(&rt, &format!("feed-card-{row}"));
            assert!((card[2] - 720.0).abs() < 0.5, "{row} card width: {}", card[2]);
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
        assert!(page_preview(&s.records, "pt-1", 3).is_empty());
    }
}
